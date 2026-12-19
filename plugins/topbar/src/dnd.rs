//! topbar: files and folders dragged over the bars. Held over an app's button they bring that app's window forward after a
//! moment, the way Windows' own taskbar does, on every bar (#265 polled this once a second, on the main bar only). A drop
//! on an app button opens the files in that app.
use super::*;
use windows::{
    Win32::{
        Foundation::POINTL,
        System::{
            Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL},
            Ole::{DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_NONE, IDropTarget, IDropTarget_Impl, OleInitialize, RegisterDragDrop, ReleaseStgMedium, RevokeDragDrop},
            SystemServices::MODIFIERKEYS_FLAGS,
        },
    },
    core::{Ref, implement},
};

/// How long a drag rests on a button before its window comes forward (Windows' own taskbar: about the same).
const HOLD_MS: u64 = 650;

thread_local! {
    // the bar and button the drag is over and since when; 0 = already brought forward (once per rest)
    static HOVER: Cell<(isize, i32, u64)> = const { Cell::new((0, NONE, 0)) };
    // A held click on the second bar has no BUTTON_DRAG capture. It must not also switch windows on the 80 ms tick.
    static OWN_PRESS: Cell<bool> = const { Cell::new(false) };
    // Top-level foreground windows, oldest first. The button order can differ, particularly after minimizing.
    static RECENT: RefCell<Vec<HWND>> = const { RefCell::new(Vec::new()) };
    // some bar is no drop target (an elevated bar refuses drags from normal-rights apps): `poll` watches the mouse for it
    static POLL: Cell<bool> = const { Cell::new(false) };
}

#[implement(IDropTarget)]
struct Target {
    hwnd: isize,
    second: bool,
}

impl Target {
    /// The button under the pointer, in the lookup of this bar. The pointer is read here, in the bar's own pixels: what OLE
    /// hands over is in screen coordinates of whatever DPI awareness the dragging side had.
    unsafe fn button(&self) -> i32 {
        let hwnd = self.hwnd as HWND;
        if self.second {
            return second::button_at_cursor(hwnd);
        }
        let mut p = POINT { x: 0, y: 0 };
        GetCursorPos(&mut p);
        ScreenToClient(hwnd, &mut p);
        hit(hwnd, p.x, p.y)
    }

    /// Cursor feedback, and the rest timer: a drag held over one button for `HOLD_MS` brings that app's window forward.
    unsafe fn over(&self, effect: *mut DROPEFFECT) {
        if !effect.is_null() {
            let allowed = *effect;
            *effect = if allowed.contains(DROPEFFECT_LINK) { DROPEFFECT_LINK } else if allowed.contains(DROPEFFECT_COPY) { DROPEFFECT_COPY } else { DROPEFFECT_NONE };
        }
        dwell(self.hwnd, self.button());
    }
}

pub(super) fn note_window(w: HWND, active: bool) {
    RECENT.with_borrow_mut(|v| {
        v.retain(|&x| x != w);
        if active {
            v.push(w);
        }
    });
}

pub(super) fn bar_press(down: bool) {
    OWN_PRESS.set(down);
    if down { HOVER.set((0, NONE, 0)); }
}

fn hover_window<T: Copy + Eq>(windows: &[T], front: T, recent: &[T]) -> Option<T> {
    recent.iter().rev().copied().find(|&w| w != front && windows.contains(&w))
        .or_else(|| windows.iter().copied().find(|&w| w != front))
}

/// A drag at rest on the button `h` of the bar `bar`: after `HOLD_MS` that app's window comes forward, once per rest.
unsafe fn dwell(bar: isize, h: i32) {
    let now = GetTickCount64();
    let (was_bar, was, since) = HOVER.get();
    if was_bar != bar || h != was {
        HOVER.set((bar, h, now));
    } else if since != 0 && now.saturating_sub(since) >= HOLD_MS {
        HOVER.set((bar, h, 0));
        if button_key(h).is_some() {
            // The foreground window may be the source of a drag onto its own group. Skip it once, never cycle
            // while the drag stays put. Before any activation history exists, fall back to the button order.
            let front = GetForegroundWindow();
            let w = BTNS.with_borrow(|b| b.get(h as usize).and_then(|b| RECENT.with_borrow(|v| hover_window(&b.wins, front, v))));
            if let Some(w) = w.filter(|&w| IsWindow(w) != 0) {
                bring(w);
            }
        }
    }
}

/// Drag hover for a bar that is not an OLE drop target: called by the bar's 80 ms tick, looks at the held mouse button and
/// at what is under the pointer itself, so it works at any integrity level. Our own presses (BUTTON_DRAG) are no drag.
pub(crate) unsafe fn poll() {
    if !POLL.get() {
        return;
    }
    let mut under = None;
    if GetAsyncKeyState(VK_LBUTTON as i32) >= 0 {
        OWN_PRESS.set(false); // the release can happen outside our windows
    } else if !OWN_PRESS.get() && BUTTON_DRAG.with_borrow(|d| d.is_none()) {
        // real pixels, whatever the monitor's scale: the second bar is a per-monitor window
        let ctx = windows_sys::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(-4_isize as _);
        let mut p = POINT { x: 0, y: 0 };
        GetCursorPos(&mut p);
        let w = WindowFromPoint(p);
        windows_sys::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(ctx);
        if w == BAR.load(Relaxed) as HWND {
            under = Some((w, false));
        } else if second::is_bar(w) {
            under = Some((w, true));
        }
    }
    match under {
        Some((w, second)) => dwell(w as isize, Target { hwnd: w as isize, second }.button()),
        None => HOVER.set((0, NONE, 0)),
    }
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(&self, _data: Ref<IDataObject>, _keys: MODIFIERKEYS_FLAGS, _pt: &POINTL, effect: *mut DROPEFFECT) -> windows::core::Result<()> {
        HOVER.set((0, NONE, 0));
        unsafe { self.over(effect) };
        Ok(())
    }

    fn DragOver(&self, _keys: MODIFIERKEYS_FLAGS, _pt: &POINTL, effect: *mut DROPEFFECT) -> windows::core::Result<()> {
        unsafe { self.over(effect) };
        Ok(())
    }

    fn DragLeave(&self) -> windows::core::Result<()> {
        HOVER.set((0, NONE, 0));
        Ok(())
    }

    fn Drop(&self, data: Ref<IDataObject>, _keys: MODIFIERKEYS_FLAGS, _pt: &POINTL, effect: *mut DROPEFFECT) -> windows::core::Result<()> {
        HOVER.set((0, NONE, 0));
        unsafe {
            let files = data.as_ref().map(|d| files_of(d)).unwrap_or_default();
            if !effect.is_null() {
                *effect = if files.is_empty() { DROPEFFECT_NONE } else { DROPEFFECT_LINK };
            }
            if !files.is_empty() {
                pins::drop_files(self.hwnd as HWND, self.button(), files);
            }
        }
        Ok(())
    }
}

/// The paths of a drag's CF_HDROP block (what Explorer, and every other file source, offers).
unsafe fn files_of(data: &IDataObject) -> Vec<String> {
    const CF_HDROP: u16 = 15;
    let fmt = FORMATETC { cfFormat: CF_HDROP, ptd: null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
    let Ok(mut medium) = data.GetData(&fmt) else { return Vec::new() };
    let files = pins::dropped_files(medium.u.hGlobal.0 as HDROP);
    ReleaseStgMedium(&mut medium);
    files
}

/// Register OLE if possible. An elevated bar also needs to receive drops from normal-rights apps.
pub(crate) unsafe fn register(hwnd: HWND, second: bool) {
    if !winrust_common::proc::elevated() {
        let _ = OleInitialize(None); // the thread is an STA already; this adds the drag-and-drop part
        let target: IDropTarget = Target { hwnd: hwnd as isize, second }.into();
        if RegisterDragDrop(windows::Win32::Foundation::HWND(hwnd), &target).is_ok() {
            return;
        }
    }
    POLL.set(true);
    DragAcceptFiles(hwnd, 1);
    for msg in [WM_DROPFILES, 0x49 /* WM_COPYGLOBALDATA */] {
        ChangeWindowMessageFilterEx(hwnd, msg, MSGFLT_ALLOW, null_mut());
    }
}

pub(crate) unsafe fn unregister(hwnd: HWND) {
    let _ = RevokeDragDrop(windows::Win32::Foundation::HWND(hwnd));
}

#[cfg(test)]
mod tests {
    use super::hover_window;

    #[test]
    fn drag_from_a_group_prefers_the_last_other_window_even_if_minimized() {
        let recent = &[2, 3, 1, 9];
        assert_eq!(hover_window(&[1, 2, 3], 1, recent), Some(3));
        assert_eq!(hover_window(&[3, 1, 2], 3, recent), Some(1));
        assert_eq!(hover_window(&[1, 2, 3], 9, recent), Some(1));
        assert_eq!(hover_window(&[1, 2, 3], 1, &[]), Some(2));
    }

    #[test]
    fn no_other_target_means_no_focus_change() {
        assert_eq!(hover_window(&[], 3, &[2, 3]), None);
        assert_eq!(hover_window(&[3], 3, &[3]), None);
        assert_eq!(hover_window(&[3], 1, &[]), Some(3));
    }

    #[test]
    fn holding_a_bar_click_clears_the_drag_timer() {
        super::HOVER.set((1, 2, 3));
        super::bar_press(true);
        assert!(super::OWN_PRESS.get());
        assert_eq!(super::HOVER.get(), (0, super::NONE, 0));
        super::bar_press(false);
        assert!(!super::OWN_PRESS.get());
    }
}
