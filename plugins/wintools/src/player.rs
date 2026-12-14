//! Audio and video through Media Foundation (MFPlay), so whatever codecs Windows has. The folder is the playlist.
use crate::gui::*;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use windows::{
    Win32::{
        Media::MediaFoundation::*,
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, StructuredStorage::PROPVARIANT},
    },
    core::{GUID, PCWSTR},
};
use windows_sys::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP};
use winrust_common::{t, tf};

const EXTS: [&str; 16] = ["mp3", "wav", "wma", "m4a", "aac", "flac", "ogg", "opus", "mp4", "m4v", "mkv", "avi", "wmv", "mov", "webm", "3gp"];
const FILTER: &str = "Media|*.mp3;*.wav;*.wma;*.m4a;*.aac;*.flac;*.ogg;*.opus;*.mp4;*.m4v;*.mkv;*.avi;*.wmv;*.mov;*.webm;*.3gp|*.*|*.*|";
const TBM_GETPOS: u32 = WM_USER;
const TBM_SETPOS: u32 = WM_USER + 5;
const TBM_SETRANGEMAX: u32 = WM_USER + 8;
const TICKS: i64 = 10_000_000; // MFPlay times are in 100 ns

thread_local! {
    static PLAYER: RefCell<Option<IMFPMediaPlayer>> = const { RefCell::new(None) };
    static FILE: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    static CTL: Cell<[isize; 8]> = const { Cell::new([0; 8]) }; // video, seek, open, prev, play, next, volume, time
    static DRAG: Cell<bool> = const { Cell::new(false) };
    static WAIT: Cell<u32> = const { Cell::new(0) }; // timer ticks since open with nothing loaded
}

fn ctl_h(i: usize) -> HWND {
    CTL.get()[i] as HWND
}

fn player() -> Option<IMFPMediaPlayer> {
    PLAYER.with_borrow(Clone::clone) // COM calls may pump messages: never call under the borrow
}

fn is_media(p: &Path) -> bool {
    p.extension().is_some_and(|e| EXTS.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// The neighbour of `cur` in the sorted media files, wrapping around.
pub fn neighbour(mut files: Vec<PathBuf>, cur: &Path, step: isize) -> Option<PathBuf> {
    files.retain(|f| is_media(f));
    files.sort_by_key(|f| f.to_string_lossy().to_lowercase());
    let i = files.iter().position(|f| f == cur)?;
    Some(files[(i as isize + step).rem_euclid(files.len() as isize) as usize].clone())
}

fn volume() -> f32 {
    send(ctl_h(6), TBM_GETPOS, 0, 0) as f32 / 100.0
}

fn open(h: HWND, p: PathBuf) {
    let Ok(p) = std::path::absolute(&p) else { return };
    if let Some(old) = PLAYER.take() {
        unsafe {
            let _ = old.Shutdown();
        }
    }
    let url = w(&p.display().to_string());
    let mut new = None;
    let r = unsafe { MFPCreateMediaPlayer(PCWSTR(url.as_ptr()), true, MFP_OPTION_NONE, None, Some(windows::Win32::Foundation::HWND(ctl_h(0).cast())), Some(&mut new)) };
    if let Err(e) = r {
        return info(h, &format!("{}: {e}", p.display()));
    }
    if let Some(n) = &new {
        unsafe {
            let _ = n.SetVolume(volume());
        }
    }
    PLAYER.set(new);
    set_text(h, &format!("{} — {}", p.file_name().unwrap_or_default().to_string_lossy(), t!("Плеер", "Player")));
    WAIT.set(1);
    FILE.set(Some(p));
}

fn step(h: HWND, by: isize) {
    let Some(cur) = FILE.with_borrow(Clone::clone) else { return };
    let files = cur.parent().and_then(|d| std::fs::read_dir(d).ok()).map(|r| r.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    if let Some(p) = neighbour(files, &cur, by) {
        open(h, p);
    }
}

fn state(p: &IMFPMediaPlayer) -> MFP_MEDIAPLAYER_STATE {
    unsafe { p.GetState() }.unwrap_or(MFP_MEDIAPLAYER_STATE_EMPTY)
}

fn toggle() {
    if let Some(p) = player() {
        unsafe {
            let _ = if state(&p) == MFP_MEDIAPLAYER_STATE_PLAYING { p.Pause() } else { p.Play() };
        }
    }
}

fn time(get: windows::core::Result<PROPVARIANT>) -> i64 {
    get.ok().and_then(|v| i64::try_from(&v).ok()).unwrap_or(0)
}

fn position_and_duration(p: &IMFPMediaPlayer) -> (i64, i64) {
    let t100ns: *const GUID = &MFP_POSITIONTYPE_100NS;
    unsafe { (time(p.GetPosition(t100ns)), time(p.GetDuration(t100ns))) }
}

pub fn clock(ticks: i64) -> String {
    let s = ticks / TICKS;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

fn tick(h: HWND) {
    let Some(p) = player() else { return };
    let (pos, len) = position_and_duration(&p);
    set_text(ctl_h(7), &format!("{} / {}", clock(pos), clock(len)));
    if len > 0 && !DRAG.get() {
        send(ctl_h(1), TBM_SETPOS, 1, (pos * 1000 / len) as isize);
    }
    set_text(ctl_h(4), if state(&p) == MFP_MEDIAPLAYER_STATE_PLAYING { "⏸" } else { "▶" });
    // MFPlay reports a bad file only through a callback; nothing loaded after 5 s means the same
    if WAIT.get() > 0 {
        if state(&p) != MFP_MEDIAPLAYER_STATE_EMPTY || len > 0 {
            WAIT.set(0);
        } else {
            WAIT.set(WAIT.get() + 1);
            if WAIT.get() > 20 {
                WAIT.set(0);
                info(h, &tf!("Не получается воспроизвести этот файл (нет кодека?)", "This file cannot be played (missing codec?)"));
            }
        }
    } else if len > 0 && pos >= len - TICKS / 4 && state(&p) == MFP_MEDIAPLAYER_STATE_STOPPED {
        step(h, 1);
    }
}

fn seek() {
    let Some(p) = player() else { return };
    let len = position_and_duration(&p).1;
    let to = len * send(ctl_h(1), TBM_GETPOS, 0, 0) as i64 / 1000;
    if len > 0 {
        unsafe {
            let _ = p.SetPosition(&MFP_POSITIONTYPE_100NS, &PROPVARIANT::from(to));
        }
    }
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            let video = ctl(h, "STATIC", "", 0x4 /* SS_BLACKRECT */, 0, 1);
            let seek = ctl(h, "msctls_trackbar32", "", TBS_NOTICKS, 0, 2);
            send(seek, TBM_SETRANGEMAX, 1, 1000);
            let open = ctl(h, "BUTTON", t!("Открыть…", "Open…"), 0, 0, 3);
            let prev = ctl(h, "BUTTON", "⏮", 0, 0, 4);
            let play = ctl(h, "BUTTON", "▶", 0, 0, 5);
            let next = ctl(h, "BUTTON", "⏭", 0, 0, 6);
            let vol = ctl(h, "msctls_trackbar32", "", TBS_NOTICKS, 0, 7);
            send(vol, TBM_SETRANGEMAX, 1, 100);
            send(vol, TBM_SETPOS, 1, 80);
            let label = ctl(h, "STATIC", "0:00 / 0:00", 0, 0, 8);
            CTL.set([video, seek, open, prev, play, next, vol, label].map(|h| h as isize));
            unsafe {
                DragAcceptFiles(h, 1);
                SetTimer(h, 1, 250, None);
            }
        }
        WM_SIZE => {
            let (cx, cy) = client(h);
            let bar = cy - px(36);
            place(ctl_h(0), 0, 0, cx, bar - px(28));
            place(ctl_h(1), 0, bar - px(28), cx, px(28));
            let mut x = px(4);
            for (i, width) in [(2, 80), (3, 40), (4, 40), (5, 40), (6, 130), (7, 130)] {
                place(ctl_h(i), x, bar + px(4) + if i == 7 { px(6) } else { 0 }, px(width), px(28));
                x += px(width + 4);
            }
            if let Some(p) = player() {
                unsafe {
                    let _ = p.UpdateVideo();
                }
            }
        }
        WM_TIMER => tick(h),
        WM_HSCROLL if lp == ctl_h(1) as isize => {
            let done = (wp & 0xffff) as u32 == SB_ENDSCROLL as u32;
            DRAG.set(!done);
            if done {
                seek();
            }
        }
        WM_HSCROLL if lp == ctl_h(6) as isize => {
            if let Some(p) = player() {
                unsafe {
                    let _ = p.SetVolume(volume());
                }
            }
        }
        WM_COMMAND => match wp & 0xffff {
            3 => {
                if let Some(p) = open_file(h, FILTER) {
                    open(h, p);
                }
            }
            4 => step(h, -1),
            5 => toggle(),
            6 => step(h, 1),
            _ => {}
        },
        WM_DROPFILES => {
            let mut b = vec![0u16; 32768];
            let n = unsafe { DragQueryFileW(wp as HDROP, 0, b.as_mut_ptr(), b.len() as u32) };
            unsafe { DragFinish(wp as HDROP) };
            if n > 0 {
                open(h, from_w(&b).into());
            }
        }
        WM_DESTROY => unsafe {
            if let Some(p) = PLAYER.take() {
                let _ = p.Shutdown();
            }
            PostQuitMessage(0)
        },
        _ => return unsafe { DefWindowProcW(h, msg, wp, lp) },
    }
    0
}

pub fn run(path: Option<PathBuf>) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let h = window("wintools-player", t!("Плеер", "Player"), 720, 480, proc, MAIN, 0);
    if let Some(p) = path {
        open(h, p);
    }
    crate::gui::run(h, &[(false, VK_SPACE, 5), (true, b'O' as u16, 3), (false, VK_PRIOR, 4), (false, VK_NEXT, 6)]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playlist_wraps_and_skips_other_files() {
        let f = |n: &str| PathBuf::from(n);
        let all = vec![f("b.MP3"), f("a.mp4"), f("c.txt")];
        assert_eq!(neighbour(all.clone(), &f("b.MP3"), 1), Some(f("a.mp4")));
        assert_eq!(neighbour(all.clone(), &f("a.mp4"), -1), Some(f("b.MP3")));
        assert_eq!(neighbour(all, &f("c.txt"), 1), None);
        assert_eq!(clock(3723 * TICKS), "1:02:03");
    }
}
