//! The newest events of a log, the message of the selected one below. Read only.
use crate::gui::*;
use std::cell::{Cell, RefCell};
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::{FILETIME, SYSTEMTIME},
    System::{EventLog::*, Time::*},
};
use winrust_common::t;

const COUNT: usize = 1000; // shortcut: newest 1000 per log, add paging when someone needs older ones
const LOGS: [&str; 4] = ["System", "Application", "Security", "Setup"];

struct Evt {
    h: EVT_HANDLE,
    provider: String,
    xml: String,
}

impl Drop for Evt {
    fn drop(&mut self) {
        unsafe { EvtClose(self.h) };
    }
}

thread_local! {
    static EVENTS: RefCell<Vec<Evt>> = const { RefCell::new(Vec::new()) };
    static CTL: Cell<[isize; 3]> = const { Cell::new([0; 3]) }; // log combo, list, message
}

fn ctl_h(i: usize) -> HWND {
    CTL.get()[i] as HWND
}

/// The first `<tag ...>` element: its attribute `attr`, or its text when `attr` is None.
pub fn field<'a>(xml: &'a str, tag: &str, attr: Option<&str>) -> Option<&'a str> {
    let open = format!("<{tag}");
    let at = xml.match_indices(&open).map(|m| m.0 + open.len()).find(|&i| matches!(xml.as_bytes().get(i), Some(b' ' | b'>' | b'/')))?;
    let rest = &xml[at..];
    let end = rest.find('>')?;
    match attr {
        Some(a) => {
            let key = format!(" {a}='");
            let v = &rest[..end][rest[..end].find(&key)? + key.len()..];
            v.split('\'').next()
        }
        None => rest[end + 1..].split('<').next(),
    }
}

/// "2026-12-14T10:11:12.5Z" (UTC) -> local "2026-12-14 13:11:12".
fn local_time(s: &str) -> String {
    let n: Vec<u16> = s.split(['-', 'T', ':', '.', 'Z']).filter_map(|p| p.parse().ok()).take(6).collect();
    let [y, mo, d, h, mi, sec] = n[..] else { return s.to_string() };
    let utc = SYSTEMTIME { wYear: y, wMonth: mo, wDayOfWeek: 0, wDay: d, wHour: h, wMinute: mi, wSecond: sec, wMilliseconds: 0 };
    let (mut ft, mut l): (FILETIME, SYSTEMTIME) = unsafe { std::mem::zeroed() };
    unsafe {
        if SystemTimeToFileTime(&utc, &mut ft) == 0 || SystemTimeToTzSpecificLocalTime(null(), &utc, &mut l) == 0 {
            return s.to_string();
        }
    }
    format!("{}-{:02}-{:02} {:02}:{:02}:{:02}", l.wYear, l.wMonth, l.wDay, l.wHour, l.wMinute, l.wSecond)
}

fn level(n: &str) -> &'static str {
    match n {
        "1" => t!("Критический", "Critical"),
        "2" => t!("Ошибка", "Error"),
        "3" => t!("Предупреждение", "Warning"),
        "5" => t!("Подробно", "Verbose"),
        _ => t!("Сведения", "Information"),
    }
}

fn render_xml(h: EVT_HANDLE) -> String {
    let (mut used, mut props) = (0, 0);
    unsafe {
        EvtRender(0, h, EvtRenderEventXml, 0, null_mut(), &mut used, &mut props);
        let mut b = vec![0u16; used as usize / 2 + 1];
        if EvtRender(0, h, EvtRenderEventXml, (b.len() * 2) as u32, b.as_mut_ptr().cast(), &mut used, &mut props) == 0 {
            return String::new();
        }
        from_w(&b)
    }
}

/// The publisher's text for the event; the raw XML when the publisher has none.
fn message(e: &Evt) -> String {
    unsafe {
        let meta = EvtOpenPublisherMetadata(0, w(&e.provider).as_ptr(), null(), 0, 0);
        if meta != 0 {
            let mut used = 0;
            EvtFormatMessage(meta, e.h, 0, 0, null(), EvtFormatMessageEvent, 0, null_mut(), &mut used);
            let mut b = vec![0u16; used as usize + 1];
            let ok = used > 0 && EvtFormatMessage(meta, e.h, 0, 0, null(), EvtFormatMessageEvent, b.len() as u32, b.as_mut_ptr(), &mut used) != 0;
            EvtClose(meta);
            if ok {
                return format!("{}\n\n{}", from_w(&b), e.xml);
            }
        }
    }
    e.xml.clone()
}

fn load(h: HWND) {
    let log = LOGS[send(ctl_h(0), CB_GETCURSEL, 0, 0).max(0) as usize];
    clear(ctl_h(1));
    set_text(ctl_h(2), "");
    EVENTS.set(Vec::new());
    let q = unsafe { EvtQuery(0, w(log).as_ptr(), w("*").as_ptr(), EvtQueryChannelPath | EvtQueryReverseDirection) };
    if q == 0 {
        let code = std::io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32;
        return os_error(h, log, code); // Security needs administrator
    }
    let mut events = Vec::new();
    let mut batch = [0isize; 64];
    let mut n = 0;
    while events.len() < COUNT && unsafe { EvtNext(q, batch.len() as u32, batch.as_mut_ptr(), 2000, 0, &mut n) } != 0 {
        for &eh in &batch[..n as usize] {
            let xml = render_xml(eh);
            let provider = field(&xml, "Provider", Some("Name")).unwrap_or("").to_string();
            events.push(Evt { h: eh, provider, xml });
        }
    }
    unsafe { EvtClose(q) };
    send(ctl_h(1), WM_SETREDRAW, 0, 0);
    for e in &events {
        let time = local_time(field(&e.xml, "TimeCreated", Some("SystemTime")).unwrap_or(""));
        row(ctl_h(1), &[level(field(&e.xml, "Level", None).unwrap_or("")), &time, &e.provider, field(&e.xml, "EventID", None).unwrap_or("")]);
    }
    send(ctl_h(1), WM_SETREDRAW, 1, 0);
    EVENTS.set(events);
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            let combo = ctl(h, "COMBOBOX", "", WS_TABSTOP | CBS_DROPDOWNLIST as u32, 0, 1);
            for l in LOGS {
                send(combo, CB_ADDSTRING, 0, w(l).as_ptr() as isize);
            }
            send(combo, CB_SETCURSEL, 0, 0);
            let list = list(h, 2, &[(t!("Уровень", "Level"), 130), (t!("Время", "Time"), 150), (t!("Источник", "Source"), 340), (t!("Код", "ID"), 70)]);
            let text = ctl(h, "EDIT", "", WS_VSCROLL | (ES_MULTILINE | ES_READONLY) as u32, WS_EX_CLIENTEDGE, 3);
            CTL.set([combo as isize, list as isize, text as isize]);
            menu(h, &[(t!("Действие", "Action"), &[(2, t!("Обновить\tF5", "Refresh\tF5")), (3, t!("Перезапустить от администратора", "Restart as administrator"))])]);
        }
        WM_SIZE => {
            let (cx, cy) = client(h);
            let (top, low) = (px(32), cy / 3);
            place(ctl_h(0), px(4), px(4), px(220), px(200));
            place(ctl_h(1), 0, top, cx, cy - top - low);
            place(ctl_h(2), 0, cy - low, cx, low);
        }
        WM_NOTIFY => {
            let (id, code) = notification(lp);
            if id == 2 && code == LVN_ITEMCHANGED {
                let text = selected(ctl_h(1)).and_then(|i| EVENTS.with_borrow(|v| v.get(i).map(message)));
                if let Some(s) = text {
                    set_text(ctl_h(2), &s.replace("\r\n", "\n").replace('\n', "\r\n"));
                }
            }
        }
        WM_COMMAND => {
            if (wp & 0xffff == 1 && (wp >> 16) as u32 == CBN_SELCHANGE) || wp == 2 {
                load(h);
            } else if wp == 3 {
                elevate(h, "events");
            }
        }
        WM_DESTROY => unsafe { PostQuitMessage(0) },
        _ => return unsafe { DefWindowProcW(h, msg, wp, lp) },
    }
    0
}

pub fn run() {
    let h = window("wintools-events", t!("Просмотр событий", "Event Viewer"), 900, 620, proc, MAIN, 0);
    load(h);
    crate::gui::run(h, &[(false, VK_F5, 2)]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_fields_from_event_xml() {
        let x = "<Event><System><Provider Name='Service Control Manager' Guid='{1}'/><EventID Qualifiers='1'>7036</EventID><Level>4</Level></System></Event>";
        assert_eq!(field(x, "Provider", Some("Name")), Some("Service Control Manager"));
        assert_eq!(field(x, "EventID", None), Some("7036"));
        assert_eq!(field(x, "Level", None), Some("4"));
        assert_eq!(field(x, "Task", None), None);
    }
}
