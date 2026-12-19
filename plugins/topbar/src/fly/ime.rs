//! Inline composition for the owner-drawn Start search field. Keep unconfirmed
//! text out of QUERY so Escape can cancel it without changing the results.
use super::*;
use windows_sys::Win32::UI::Input::Ime::*;

thread_local! {
    static PREEDIT: RefCell<String> = const { RefCell::new(String::new()) };
    static CURSOR: Cell<usize> = const { Cell::new(0) }; // UTF-16 units
    static ANCHOR: Cell<Option<(i32, i32, i32)>> = const { Cell::new(None) };
}

pub(super) fn reset() {
    PREEDIT.set(String::new());
    ANCHOR.set(None);
}

unsafe fn read(ctx: HIMC, kind: IME_COMPOSITION_STRING) -> Option<String> {
    let bytes = ImmGetCompositionStringW(ctx, kind, null_mut(), 0);
    if bytes < 0 || bytes % 2 != 0 { return None }
    if bytes == 0 { return Some(String::new()) }
    let mut buf = vec![0u16; bytes as usize / 2];
    let n = ImmGetCompositionStringW(ctx, kind, buf.as_mut_ptr().cast(), bytes as u32);
    if n < 0 || n > bytes || n % 2 != 0 { return None }
    Some(String::from_utf16_lossy(&buf[..n as usize / 2]))
}

unsafe fn position(hw: HWND) {
    let Some((x, y, bottom)) = ANCHOR.get() else { return };
    if hw.is_null() || GetFocus() != hw { return }
    SetCaretPos(x, y);
    let ctx = ImmGetContext(hw);
    if ctx.is_null() { return }
    let pt = POINT { x, y };
    let area = RECT { left: x, top: y, right: x + 1, bottom };
    ImmSetCompositionWindow(ctx, &COMPOSITIONFORM { dwStyle: CFS_POINT, ptCurrentPos: pt, rcArea: area });
    ImmSetCandidateWindow(ctx, &CANDIDATEFORM { dwIndex: 0, dwStyle: CFS_EXCLUDE, ptCurrentPos: pt, rcArea: area });
    ImmReleaseContext(hw, ctx);
}

fn compose(result: Option<String>, preedit: String, cursor: i32) -> bool {
    CURSOR.set(usize::try_from(cursor).unwrap_or(usize::MAX));
    PREEDIT.set(preedit);
    let Some(result) = result.filter(|s| !s.is_empty()) else { return false };
    QUERY.with_borrow_mut(|q| {
        if SELALL.replace(false) { q.clear() }
        q.push_str(&result);
    });
    true
}

pub(super) unsafe fn message(hw: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    match msg {
        WM_SETFOCUS => {
            // A hidden system caret gives TSF clients the same position we paint.
            CreateCaret(hw, null_mut(), 1, sc(if crate::mac() { 24 } else { 20 }));
            position(hw);
            return None;
        }
        WM_KILLFOCUS => {
            DestroyCaret();
            reset();
            return None;
        }
        WM_IME_SETCONTEXT => return Some(DefWindowProcW(hw, msg, wp, lp & !(ISC_SHOWUICOMPOSITIONWINDOW as isize))),
        WM_IME_STARTCOMPOSITION => {
            PREEDIT.set(String::new());
            position(hw);
        }
        WM_IME_COMPOSITION => {
            let ctx = ImmGetContext(hw);
            if ctx.is_null() { return None }
            let flags = lp as u32;
            let result = (flags & GCS_RESULTSTR != 0).then(|| read(ctx, GCS_RESULTSTR)).flatten();
            let preedit = if flags & (GCS_COMPSTR | GCS_CURSORPOS | GCS_COMPATTR | GCS_COMPCLAUSE) != 0 {
                read(ctx, GCS_COMPSTR).unwrap_or_default()
            } else { String::new() };
            let cursor = ImmGetCompositionStringW(ctx, GCS_CURSORPOS, null_mut(), 0);
            ImmReleaseContext(hw, ctx);
            if flags & GCS_RESULTSTR != 0 && result.is_none() { return None }
            if compose(result, preedit, cursor) {
                query_changed(hw);
                repaint_bar();
            }
            // Consumed the result here. DefWindowProc would send it again as WM_CHAR.
        }
        WM_IME_ENDCOMPOSITION => PREEDIT.set(String::new()),
        _ => return None,
    }
    InvalidateRect(hw, null(), 0);
    Some(0)
}

/// Use the selected font and actual field rectangle in both Start styles.
pub(super) unsafe fn paint(dc: HDC, query: &str, field: RECT) -> bool {
    let preedit = PREEDIT.with_borrow(Clone::clone);
    let prefix = if SELALL.get() && !preedit.is_empty() { "" } else { query };
    let mut line: Vec<u16> = prefix.encode_utf16().collect();
    let base = line.len();
    line.extend(preedit.encode_utf16());
    let len = line.len();
    let cursor = base + CURSOR.get().min(len - base);
    let full_str = String::from_utf16_lossy(&line);
    let width = |n: usize| {
        if n == 0 { return 0 }
        let sub = String::from_utf16_lossy(&line[..n]);
        winrust_common::dwrite::measure_text(dc, &sub, 0, DT_SINGLELINE | DT_NOPREFIX).0
    };
    let caret = width(cursor);
    let x = field.left.min(field.right - caret - sc(2));
    if len != 0 {
        let saved = SaveDC(dc);
        IntersectClipRect(dc, field.left, field.top, field.right, field.bottom);
        let rc = RECT { left: x, ..field };
        let col = if SELALL.get() && preedit.is_empty() { pal().accent } else { pal().text };
        winrust_common::dwrite::draw_text_clipped(dc, &full_str, rc, field, col, DT_SINGLELINE | DT_NOPREFIX | DT_VCENTER);
        if !preedit.is_empty() {
            let y = field.bottom - sc(8);
            fill(dc, RECT { left: (x + width(base)).max(field.left), top: y, right: (x + width(len)).min(field.right), bottom: y + 1 }, pal().accent, 0);
        }
        RestoreDC(dc, saved);
    }
    let cx = x + caret + sc(1);
    let top = field.top + sc(8);
    let bottom = field.bottom - sc(8);
    fill(dc, RECT { left: cx, top, right: cx + sc(if crate::mac() { 2 } else { 1 }).max(1), bottom }, pal().accent, 0);
    let anchor = (cx, top, bottom);
    if ANCHOR.replace(Some(anchor)) != Some(anchor) { position(FH.get()); }
    len != 0
}

#[test]
fn selection_survives_cancel_and_is_replaced_only_by_the_result() {
    QUERY.set("old".into());
    SELALL.set(true);
    assert!(!compose(None, "ㄓㄨ".into(), 2));
    reset();
    assert!(SELALL.get());
    assert_eq!(QUERY.with_borrow(Clone::clone), "old");
    assert!(compose(Some("中文".into()), "ㄕ".into(), 1));
    assert_eq!(QUERY.with_borrow(Clone::clone), "中文");
    assert_eq!(PREEDIT.with_borrow(Clone::clone), "ㄕ");
    assert!(!SELALL.get());
    assert!(compose(Some("𠮷".into()), String::new(), 0));
    assert_eq!(QUERY.with_borrow(Clone::clone), "中文𠮷");
}

#[test]
fn preedit_moves_the_caret_inside_the_field_without_committing() {
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        assert!(!dc.is_null());
        let field = r(64, 20, 420, 56);
        assert!(!paint(dc, "", field));
        let start = ANCHOR.get().unwrap();
        assert!(!compose(None, "ㄓㄨㄥ".into(), 2));
        assert!(paint(dc, "", field));
        let mid = ANCHOR.get().unwrap();
        assert!(mid.0 > start.0 && mid.1 == start.1 && mid.2 == start.2);
        assert!(!compose(None, "中文".repeat(80), 160));
        assert!(paint(dc, "", field));
        let end = ANCHOR.get().unwrap();
        assert!(end.0 > mid.0 && end.0 < field.right);
        assert!(QUERY.with_borrow(String::is_empty));
        reset();
        DeleteDC(dc);
    }
}
