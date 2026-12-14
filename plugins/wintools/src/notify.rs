//! `notify <title> <text> [--open <file or link>]` shows a corner popup (with an Open button for the latter) and
//! records it; `notify` alone opens the history. "Do not disturb" there keeps the record and shows nothing.
//! Only its own notifications: reading other apps' toasts needs a Store package identity.
use crate::{gui::*, theme};
use std::cell::Cell;
use std::io::Write;
use std::path::PathBuf;
use std::ptr::null_mut;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use winrust_common::t;

thread_local!(static LIST: Cell<isize> = const { Cell::new(0) });
static OPEN: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// The file whose presence means "do not disturb".
fn quiet_flag() -> Option<PathBuf> {
    Some(history()?.with_file_name("notifications.quiet"))
}

fn quiet() -> bool {
    quiet_flag().is_some_and(|p| p.exists())
}

fn quiet_label() -> &'static str {
    if quiet() { t!("✓ Не беспокоить", "✓ Do not disturb") } else { t!("Не беспокоить", "Do not disturb") }
}

/// (body, what the button opens).
pub fn split_open(args: &[String]) -> (String, Option<String>) {
    match args.iter().position(|a| a == "--open") {
        Some(i) => (args[..i].join(" "), args.get(i + 1).cloned()),
        None => (args.join(" "), None),
    }
}

fn history() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(r"WinRust\notifications.tsv"))
}

/// One history line; tabs and newlines in the texts become spaces.
pub fn line(time: &str, title: &str, text: &str) -> String {
    let clean = |s: &str| s.replace(['\t', '\r', '\n'], " ");
    format!("{}\t{}\t{}\n", clean(time), clean(title), clean(text))
}

fn now() -> String {
    let mut t = unsafe { std::mem::zeroed() };
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
    format!("{}-{:02}-{:02} {:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute)
}

fn fade_out(h: HWND) {
    unsafe {
        KillTimer(h, 1);
        for i in (0..if crate::anim::enabled() { 12 } else { 0 }).rev() {
            SetLayeredWindowAttributes(h, 0, (i * 255 / 12) as u8, LWA_ALPHA);
            std::thread::sleep(std::time::Duration::from_millis(14));
        }
        DestroyWindow(h);
    }
}

unsafe extern "system" fn toast_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER | WM_LBUTTONUP => fade_out(h),
        // the labels cover the window: a click on them closes it too; 3 is the Open button
        WM_COMMAND => {
            if let Some(target) = OPEN.get().filter(|_| wp & 0xffff == 3) {
                unsafe { ShellExecuteW(h, w("open").as_ptr(), w(target).as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOW) };
            }
            fade_out(h)
        }
        WM_DESTROY => unsafe { PostQuitMessage(0) },
        _ => return unsafe { DefWindowProcW(h, msg, wp, lp) },
    }
    0
}

fn toast(title: &str, body: &str) {
    let class = w("wintools-toast");
    let mut open = 0;
    let mut other = null_mut();
    loop {
        other = unsafe { FindWindowExW(null_mut(), other, class.as_ptr(), std::ptr::null()) };
        if other.is_null() {
            break;
        }
        open += 1;
    }
    let h = window("wintools-toast", title, 360, 110, toast_proc, WS_POPUP | WS_BORDER, WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE);
    const SS_NOPREFIX: u32 = 0x80;
    const SS_NOTIFY: u32 = 0x100;
    let head = ctl(h, "STATIC", title, SS_NOPREFIX | SS_NOTIFY, 0, 1);
    send(head, WM_SETFONT, font("Segoe UI Semibold", 11) as usize, 1);
    let text = ctl(h, "STATIC", body, SS_NOPREFIX | SS_NOTIFY, 0, 2);
    let (cx, cy) = client(h);
    place(head, px(14), px(10), cx - px(28), px(24));
    let button = OPEN.get().map(|_| ctl(h, "BUTTON", t!("Открыть", "Open"), 0, 0, 3));
    place(text, px(14), px(38), cx - px(28), cy - px(if button.is_some() { 80 } else { 46 }));
    if let Some(b) = button {
        place(b, cx - px(110), cy - px(36), px(96), px(28));
    }
    theme::attach(h);
    unsafe {
        let mut area: RECT = std::mem::zeroed();
        SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut area as *mut RECT).cast(), 0);
        let slots = ((area.bottom - area.top) / px(122)).max(1);
        let (x, y) = (area.right - px(372), area.bottom - px(122) * (open % slots + 1));
        SetWindowPos(h, HWND_TOPMOST, x, y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
        SetWindowLongPtrW(h, GWL_EXSTYLE, GetWindowLongPtrW(h, GWL_EXSTYLE) | WS_EX_LAYERED as isize);
        SetLayeredWindowAttributes(h, 0, 0, LWA_ALPHA);
        ShowWindow(h, SW_SHOWNOACTIVATE);
        let frames = if crate::anim::enabled() { 20 } else { 1 };
        for i in 1..=frames {
            let t = crate::anim::ease(i as f32 / frames as f32);
            SetWindowPos(h, HWND_TOPMOST, x + ((1.0 - t) * px(120) as f32) as i32, y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
            SetLayeredWindowAttributes(h, 0, (t * 255.0) as u8, LWA_ALPHA);
            std::thread::sleep(std::time::Duration::from_millis(12));
        }
        SetTimer(h, 1, 6000, None);
        let mut m: MSG = std::mem::zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&m);
        }
    }
}

fn load() {
    let list = LIST.get() as HWND;
    clear(list);
    let all = history().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
    for l in all.lines().rev().take(500) {
        let mut f = l.splitn(3, '\t');
        row(list, &[f.next().unwrap_or(""), f.next().unwrap_or(""), f.next().unwrap_or("")]);
    }
}

unsafe extern "system" fn history_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            LIST.set(list(h, 1, &[(t!("Время", "Time"), 130), (t!("Заголовок", "Title"), 170), (t!("Текст", "Text"), 380)]) as isize);
            ctl(h, "BUTTON", t!("Очистить", "Clear"), 0, 0, 2);
            ctl(h, "BUTTON", quiet_label(), 0, 0, 3);
            load();
        }
        WM_SIZE => {
            let (cx, cy) = client(h);
            place(LIST.get() as HWND, 0, 0, cx, cy - px(36));
            place(unsafe { GetDlgItem(h, 2) }, cx - px(104), cy - px(32), px(100), px(28));
            place(unsafe { GetDlgItem(h, 3) }, px(8), cy - px(30), px(200), px(24));
        }
        WM_ACTIVATE => load(),
        WM_COMMAND if wp & 0xffff == 2 => {
            if let Some(p) = history() {
                let _ = std::fs::remove_file(p);
            }
            load();
        }
        WM_COMMAND if wp & 0xffff == 3 => {
            if let Some(p) = quiet_flag() {
                if quiet() {
                    let _ = std::fs::remove_file(p);
                } else {
                    let _ = p.parent().map(std::fs::create_dir_all);
                    let _ = std::fs::write(p, b"");
                }
                set_text(lp as HWND, quiet_label());
            }
        }
        WM_DESTROY => unsafe { PostQuitMessage(0) },
        _ => return unsafe { DefWindowProcW(h, msg, wp, lp) },
    }
    0
}

pub fn run(args: &[String]) {
    let Some(title) = args.first() else {
        let h = window("wintools-notify", t!("Уведомления", "Notifications"), 720, 440, history_proc, MAIN, 0);
        return crate::gui::run(h, &[]);
    };
    let (body, open) = split_open(&args[1..]);
    if let Some(o) = open {
        let _ = OPEN.set(o);
    }
    if let Some(p) = history() {
        let _ = p.parent().map(std::fs::create_dir_all);
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
            let _ = f.write_all(line(&now(), title, &body).as_bytes());
        }
    }
    if !quiet() {
        toast(title, &body);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_history_line_stays_one_line() {
        assert_eq!(line("t", "a\tb", "c\r\nd"), "t\ta b\tc  d\n");
        let args = |a: &[&str]| split_open(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(args(&["a", "b", "--open", "c:/x"]), ("a b".into(), Some("c:/x".into())));
        assert_eq!(args(&["a", "--open"]), ("a".into(), None));
    }
}
