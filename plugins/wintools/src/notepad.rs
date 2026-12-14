use crate::gui::*;
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
};
use windows_sys::Win32::{
    Globalization::{CP_ACP, MultiByteToWideChar, WideCharToMultiByte},
    UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP},
};
use winrust_common::{t, tf};

const MAX: u64 = 50 << 20; // the EDIT control gets unusable far before this

/// How the file was stored; saving keeps it, so opening and saving changes nothing else.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Enc {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    Ansi,
}

fn ansi_to_string(b: &[u8]) -> String {
    if b.is_empty() {
        return String::new();
    }
    unsafe {
        let n = MultiByteToWideChar(CP_ACP, 0, b.as_ptr(), b.len() as i32, std::ptr::null_mut(), 0);
        let mut u = vec![0u16; n.max(0) as usize];
        MultiByteToWideChar(CP_ACP, 0, b.as_ptr(), b.len() as i32, u.as_mut_ptr(), n);
        String::from_utf16_lossy(&u)
    }
}

/// None when the ANSI code page cannot hold the text.
fn string_to_ansi(s: &str) -> Option<Vec<u8>> {
    if s.is_empty() {
        return Some(vec![]);
    }
    let u: Vec<u16> = s.encode_utf16().collect();
    let mut b = vec![0u8; u.len() * 4];
    let n = unsafe { WideCharToMultiByte(CP_ACP, 0, u.as_ptr(), u.len() as i32, b.as_mut_ptr(), b.len() as i32, std::ptr::null(), std::ptr::null_mut()) };
    b.truncate(n.max(0) as usize);
    // a UTF-8 system code page forbids the used-default flag, so compare the way back instead
    (n > 0 && ansi_to_string(&b) == s).then_some(b)
}

/// None = not a text file.
pub fn decode(b: &[u8]) -> Option<(String, Enc)> {
    let utf16 = |b: &[u8], f: fn([u8; 2]) -> u16| {
        (b.len() % 2 == 0).then(|| String::from_utf16(&b.chunks(2).map(|c| f([c[0], c[1]])).collect::<Vec<_>>()).ok()).flatten()
    };
    let r = match b {
        [0xEF, 0xBB, 0xBF, rest @ ..] => (String::from_utf8(rest.to_vec()).ok()?, Enc::Utf8Bom),
        [0xFF, 0xFE, rest @ ..] => (utf16(rest, u16::from_le_bytes)?, Enc::Utf16Le),
        [0xFE, 0xFF, rest @ ..] => (utf16(rest, u16::from_be_bytes)?, Enc::Utf16Be),
        _ => match std::str::from_utf8(b) {
            Ok(s) => (s.to_string(), Enc::Utf8),
            Err(_) => (ansi_to_string(b), Enc::Ansi),
        },
    };
    (!r.0.contains('\0')).then_some(r)
}

pub fn encode(s: &str, e: Enc) -> Option<Vec<u8>> {
    Some(match e {
        Enc::Utf8 => s.as_bytes().to_vec(),
        Enc::Utf8Bom => [&[0xEF, 0xBB, 0xBF], s.as_bytes()].concat(),
        Enc::Utf16Le => [0xFF, 0xFE].into_iter().chain(s.encode_utf16().flat_map(u16::to_le_bytes)).collect(),
        Enc::Utf16Be => [0xFE, 0xFF].into_iter().chain(s.encode_utf16().flat_map(u16::to_be_bytes)).collect(),
        Enc::Ansi => string_to_ansi(s)?,
    })
}

#[derive(Clone)]
struct Doc {
    path: Option<PathBuf>,
    enc: Enc,
    lf: bool, // the file used bare \n
}

thread_local! {
    static DOC: RefCell<Doc> = const { RefCell::new(Doc { path: None, enc: Enc::Utf8, lf: false }) };
    static EDIT: Cell<isize> = const { Cell::new(0) };
    static FIND: RefCell<String> = const { RefCell::new(String::new()) };
}

fn edit() -> HWND {
    EDIT.get() as HWND
}

fn modified() -> bool {
    send(edit(), EM_GETMODIFY, 0, 0) != 0
}

fn title(main: HWND) {
    let name = DOC.with_borrow(|d| d.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()));
    let name = name.unwrap_or_else(|| t!("Без имени", "Untitled").into());
    set_text(main, &format!("{}{name} — {}", if modified() { "*" } else { "" }, t!("Блокнот", "Notepad")));
}

/// true = the current text may be thrown away (saved, or the user said so).
fn may_discard(main: HWND) -> bool {
    if !modified() {
        return true;
    }
    match msg_box(main, t!("Сохранить изменения?", "Save changes?"), MB_YESNOCANCEL | MB_ICONQUESTION) {
        IDYES => save(main, false),
        IDNO => true,
        _ => false,
    }
}

/// Writes beside the target and renames over it: a failed write leaves the old file whole.
pub fn write_atomic(p: &Path, b: &[u8]) -> std::io::Result<()> {
    let mut tmp = p.as_os_str().to_owned();
    tmp.push(format!(".{}.tmp", std::process::id()));
    let r = std::fs::write(&tmp, b).and_then(|_| std::fs::rename(&tmp, p));
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
}

fn save(main: HWND, ask: bool) -> bool {
    let mut d = DOC.with_borrow(Clone::clone);
    if ask || d.path.is_none() {
        let initial = d.path.as_ref().map_or(String::new(), |p| p.display().to_string());
        let Some(p) = save_file(main, &initial, "*.txt|*.txt|*.*|*.*|") else { return false };
        d.path = Some(p);
    }
    let mut s = text(edit());
    if d.lf {
        s = s.replace("\r\n", "\n");
    }
    let bytes = match encode(&s, d.enc) {
        Some(b) => b,
        None => {
            if !confirm(main, t!("Часть символов не помещается в кодировку ANSI. Сохранить в UTF-8?", "Some characters do not fit the ANSI code page. Save as UTF-8?")) {
                return false;
            }
            d.enc = Enc::Utf8;
            s.into_bytes()
        }
    };
    let p = d.path.clone().unwrap();
    if let Err(e) = write_atomic(&p, &bytes) {
        info(main, &format!("{}: {e}", p.display()));
        return false;
    }
    DOC.set(d);
    send(edit(), EM_SETMODIFY, 0, 0);
    title(main);
    true
}

fn open(main: HWND, p: PathBuf) {
    let read = std::fs::metadata(&p).and_then(|m| if m.len() > MAX { Err(std::io::Error::other("> 50 MB")) } else { std::fs::read(&p) });
    let bytes = match read {
        Ok(b) => b,
        Err(e) => return info(main, &format!("{}: {e}", p.display())),
    };
    let Some((s, enc)) = decode(&bytes) else {
        return info(main, &tf!("{}: это не текстовый файл", "{}: not a text file", p.display()));
    };
    let lf = s.contains('\n') && !s.contains("\r\n");
    set_text(edit(), &if lf { s.replace('\n', "\r\n") } else { s });
    DOC.set(Doc { path: Some(p), enc, lf });
    send(edit(), EM_SETMODIFY, 0, 0);
    title(main);
}

/// Next match after the selection, wrapping around; case-insensitive.
fn find_next(main: HWND) {
    // per unit lowering keeps the offsets the EDIT control uses
    let low = |s: &str| -> Vec<u16> {
        s.encode_utf16().map(|c| char::from_u32(c as u32).and_then(|c| c.to_lowercase().next()).map_or(c, |l| u16::try_from(l as u32).unwrap_or(c))).collect()
    };
    let needle = FIND.with_borrow(|f| low(f));
    if needle.is_empty() {
        return;
    }
    let hay = low(&text(edit()));
    let mut end = 0u32;
    send(edit(), EM_GETSEL, 0, &mut end as *mut u32 as isize);
    let at = |from: usize| hay.get(from..).and_then(|h| h.windows(needle.len()).position(|w| w == needle)).map(|i| i + from);
    match at(end as usize).or_else(|| at(0)) {
        Some(i) => {
            send(edit(), EM_SETSEL, i, (i + needle.len()) as isize);
            send(edit(), EM_SCROLLCARET, 0, 0);
            unsafe { SetFocus(edit()) };
        }
        None => info(main, t!("Не найдено", "Not found")),
    }
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            let e = ctl(h, "EDIT", "", WS_VSCROLL | (ES_MULTILINE | ES_AUTOVSCROLL | ES_NOHIDESEL | ES_WANTRETURN) as u32, 0, 1);
            EDIT.set(e as isize);
            send(e, EM_SETLIMITTEXT, 0x7FFF_FFFE, 0);
            send(e, WM_SETFONT, font("Consolas", 11) as usize, 1);
            menu(h, &[
                (t!("Файл", "File"), &[(1, t!("Создать\tCtrl+N", "New\tCtrl+N")), (2, t!("Открыть…\tCtrl+O", "Open…\tCtrl+O")), (3, t!("Сохранить\tCtrl+S", "Save\tCtrl+S")), (4, t!("Сохранить как…", "Save as…")), (0, ""), (5, t!("Выход", "Exit"))]),
                (t!("Правка", "Edit"), &[(6, t!("Найти…\tCtrl+F", "Find…\tCtrl+F")), (7, t!("Найти далее\tF3", "Find next\tF3")), (8, t!("Выделить всё\tCtrl+A", "Select all\tCtrl+A"))]),
            ]);
            unsafe { DragAcceptFiles(h, 1) };
        }
        WM_SIZE => {
            let (cx, cy) = client(h);
            place(edit(), 0, 0, cx, cy);
        }
        WM_SETFOCUS => {
            unsafe { SetFocus(edit()) };
        }
        WM_COMMAND if lp != 0 => {
            if (wp >> 16) as u32 == EN_CHANGE {
                title(h);
            }
        }
        WM_COMMAND => match wp & 0xffff {
            1 if may_discard(h) => {
                set_text(edit(), "");
                DOC.set(Doc { path: None, enc: Enc::Utf8, lf: false });
                send(edit(), EM_SETMODIFY, 0, 0);
                title(h);
            }
            2 if may_discard(h) => {
                if let Some(p) = open_file(h, "*.txt|*.txt|*.*|*.*|") {
                    open(h, p);
                }
            }
            3 => {
                save(h, false);
            }
            4 => {
                save(h, true);
            }
            5 => {
                send(h, WM_CLOSE, 0, 0);
            }
            6 => {
                let last = FIND.with_borrow(Clone::clone);
                if let Some(s) = prompt(h, t!("Найти", "Find"), &last) {
                    FIND.set(s);
                    find_next(h);
                }
            }
            7 => find_next(h),
            8 => {
                send(edit(), EM_SETSEL, 0, -1);
            }
            _ => {}
        },
        WM_DROPFILES => {
            let mut b = vec![0u16; 32768];
            let n = unsafe { DragQueryFileW(wp as HDROP, 0, b.as_mut_ptr(), b.len() as u32) };
            unsafe { DragFinish(wp as HDROP) };
            if n > 0 && may_discard(h) {
                open(h, from_w(&b).into());
            }
        }
        WM_CLOSE => {
            if may_discard(h) {
                unsafe { DestroyWindow(h) };
            }
        }
        WM_QUERYENDSESSION => return may_discard(h) as LRESULT,
        WM_DESTROY => unsafe { PostQuitMessage(0) },
        _ => return unsafe { DefWindowProcW(h, msg, wp, lp) },
    }
    0
}

pub fn run(path: Option<PathBuf>) {
    let h = window("wintools-notepad", "", 800, 560, proc, MAIN, 0);
    title(h);
    if let Some(p) = path {
        // a new file named on the command line is created on first save
        if p.exists() {
            open(h, p);
        } else {
            DOC.with_borrow_mut(|d| d.path = Some(p));
            title(h);
        }
    }
    let ctrl = |k: u8, id| (true, k as u16, id);
    crate::gui::run(h, &[ctrl(b'N', 1), ctrl(b'O', 2), ctrl(b'S', 3), ctrl(b'F', 6), (false, VK_F3, 7), ctrl(b'A', 8)]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_encoding_survives_a_round_trip() {
        for e in [Enc::Utf8, Enc::Utf8Bom, Enc::Utf16Le, Enc::Utf16Be] {
            let b = encode("a\r\nб", e).unwrap();
            assert_eq!(decode(&b), Some(("a\r\nб".to_string(), e)));
        }
        assert_eq!(decode(&[0x4d, 0x5a, 0, 0]), None);
    }
}
