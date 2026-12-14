//! Disks, partitions and volumes; open, rename and re-letter a volume (the last two need administrator).
//! Deliberately no format, delete, shrink or create: a bug there costs the user their data.
use crate::gui::*;
use std::cell::{Cell, RefCell};
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE},
    Storage::FileSystem::*,
    System::{IO::DeviceIoControl, Ioctl::*},
    UI::Shell::ShellExecuteW,
};
use winrust_common::{t, tf};

#[derive(Clone, Default)]
struct Volume {
    guid: String, // \\?\Volume{..}\
    mount: String, // "C:\" or empty
    label: String,
    fs: String,
    free: u64,
    disk: Option<(u32, i64)>, // disk number, starting offset
}

thread_local! {
    static ROWS: RefCell<Vec<Option<Volume>>> = const { RefCell::new(Vec::new()) }; // one per list row
    static LIST: Cell<isize> = const { Cell::new(0) };
}

fn list_h() -> HWND {
    LIST.get() as HWND
}

pub fn size_text(n: u64) -> String {
    let units = ["B", "KB", "MB", "GB", "TB", "PB"];
    let mut v = n as f64;
    let mut u = 0;
    while v >= 1024.0 && u < units.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 { format!("{n} B") } else { format!("{v:.1} {}", units[u]) }
}

/// Opened with no access rights: the queries below need none, so no administrator either.
fn device(path: &str) -> Option<HANDLE> {
    let h = unsafe { CreateFileW(w(path).as_ptr(), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, null(), OPEN_EXISTING, 0, null_mut()) };
    (h != INVALID_HANDLE_VALUE).then_some(h)
}

/// The result of an ioctl in a buffer aligned for its structures.
fn ioctl(h: HANDLE, code: u32, input: &[u8]) -> Option<Vec<u64>> {
    let mut out = vec![0u64; 4096];
    let mut n = 0;
    let ok = unsafe { DeviceIoControl(h, code, input.as_ptr().cast(), input.len() as u32, out.as_mut_ptr().cast(), (out.len() * 8) as u32, &mut n, null_mut()) };
    (ok != 0).then_some(out)
}

fn volumes() -> Vec<Volume> {
    let mut all = vec![];
    let mut name = [0u16; 64];
    let find = unsafe { FindFirstVolumeW(name.as_mut_ptr(), 64) };
    if find == INVALID_HANDLE_VALUE {
        return all;
    }
    loop {
        let mut v = Volume { guid: from_w(&name), ..Default::default() };
        let mut paths = [0u16; 1024];
        let mut n = 0;
        if unsafe { GetVolumePathNamesForVolumeNameW(name.as_ptr(), paths.as_mut_ptr(), 1024, &mut n) } != 0 {
            v.mount = from_w(&paths);
        }
        let (mut label, mut fs) = ([0u16; 261], [0u16; 261]);
        if unsafe { GetVolumeInformationW(name.as_ptr(), label.as_mut_ptr(), 261, null_mut(), null_mut(), null_mut(), fs.as_mut_ptr(), 261) } != 0 {
            (v.label, v.fs) = (from_w(&label), from_w(&fs));
        }
        unsafe { GetDiskFreeSpaceExW(name.as_ptr(), &mut v.free, null_mut(), null_mut()) };
        if let Some(h) = device(v.guid.trim_end_matches('\\')) {
            if let Some(b) = ioctl(h, IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, &[]) {
                let e = unsafe { &*(b.as_ptr() as *const VOLUME_DISK_EXTENTS) };
                if e.NumberOfDiskExtents > 0 {
                    v.disk = Some((e.Extents[0].DiskNumber, e.Extents[0].StartingOffset));
                }
            }
            unsafe { CloseHandle(h) };
        }
        all.push(v);
        if unsafe { FindNextVolumeW(find, name.as_mut_ptr(), 64) } == 0 {
            break;
        }
    }
    unsafe { FindVolumeClose(find) };
    all
}

fn model(h: HANDLE) -> String {
    let mut q: STORAGE_PROPERTY_QUERY = unsafe { std::mem::zeroed() };
    q.PropertyId = StorageDeviceProperty;
    q.QueryType = PropertyStandardQuery;
    let q = unsafe { std::slice::from_raw_parts(&q as *const _ as *const u8, size_of::<STORAGE_PROPERTY_QUERY>()) };
    let Some(b) = ioctl(h, IOCTL_STORAGE_QUERY_PROPERTY, q) else { return String::new() };
    let off = unsafe { (*(b.as_ptr() as *const STORAGE_DEVICE_DESCRIPTOR)).ProductIdOffset } as usize;
    let bytes = unsafe { std::slice::from_raw_parts(b.as_ptr() as *const u8, b.len() * 8) };
    if off == 0 || off >= bytes.len() {
        return String::new();
    }
    String::from_utf8_lossy(bytes[off..].split(|&c| c == 0).next().unwrap_or(&[])).trim().to_string()
}

fn load() {
    let mut volumes = volumes();
    let mut rows: Vec<Option<Volume>> = vec![];
    clear(list_h());
    let mut add = |cells: [&str; 6], v: Option<Volume>| {
        row(list_h(), &cells);
        rows.push(v);
    };
    let volume_cells = |v: &Volume| (v.mount.clone(), v.label.clone(), v.fs.clone(), if v.fs.is_empty() { String::new() } else { size_text(v.free) });
    for n in 0..64u32 {
        let Some(h) = device(&format!(r"\\.\PhysicalDrive{n}")) else { continue };
        let size = ioctl(h, IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, &[]).map_or(0, |b| unsafe { (*(b.as_ptr() as *const DISK_GEOMETRY_EX)).DiskSize } as u64);
        add([&tf!("Диск {n}: {}", "Disk {n}: {}", model(h)), "", "", "", &size_text(size), ""], None);
        if let Some(b) = ioctl(h, IOCTL_DISK_GET_DRIVE_LAYOUT_EX, &[]) {
            let layout = b.as_ptr() as *const DRIVE_LAYOUT_INFORMATION_EX;
            let count = unsafe { (*layout).PartitionCount as usize }.min(128);
            let first = unsafe { std::ptr::addr_of!((*layout).PartitionEntry) as *const PARTITION_INFORMATION_EX };
            for i in 0..count {
                let p = unsafe { &*first.add(i) };
                if p.PartitionLength == 0 || p.PartitionNumber == 0 {
                    continue;
                }
                let v = volumes.iter().position(|v| v.disk == Some((n, p.StartingOffset))).map(|i| volumes.remove(i));
                let (mount, label, fs, free) = v.as_ref().map(&volume_cells).unwrap_or_default();
                add([&format!("    {} {}", t!("Раздел", "Partition"), p.PartitionNumber), &mount, &label, &fs, &size_text(p.PartitionLength as u64), &free], v);
            }
        }
        unsafe { CloseHandle(h) };
    }
    // optical drives, RAM disks: volumes on no listed disk
    for v in volumes {
        let (mount, label, fs, free) = volume_cells(&v);
        add([t!("Другой том", "Other volume"), &mount, &label, &fs, "", &free], Some(v));
    }
    ROWS.set(rows);
}

fn current(h: HWND) -> Option<Volume> {
    let v = selected(list_h()).and_then(|i| ROWS.with_borrow(|r| r.get(i).cloned().flatten()));
    if v.is_none() {
        info(h, t!("Выберите том", "Select a volume"));
    }
    v
}

fn denied(h: HWND) {
    let e = std::io::Error::last_os_error();
    info(h, &format!("{e}\n\n{}", t!("Нужны права администратора: меню «Действие».", "Administrator rights are needed: see the Action menu.")));
}

fn rename(h: HWND) {
    let Some(v) = current(h) else { return };
    let Some(label) = prompt(h, t!("Новая метка тома", "New volume label"), &v.label) else { return };
    if unsafe { SetVolumeLabelW(w(&v.guid).as_ptr(), w(&label).as_ptr()) } == 0 {
        denied(h);
    }
    load();
}

/// "d", "D:" -> "D:\". A and B are left alone.
pub fn mount_point(s: &str) -> Option<String> {
    let s = s.trim().trim_end_matches(['\\', ':']);
    let c = s.chars().next()?.to_ascii_uppercase();
    (s.len() == 1 && ('C'..='Z').contains(&c)).then(|| format!("{c}:\\"))
}

fn letter(h: HWND) {
    let Some(v) = current(h) else { return };
    let system = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()) + "\\";
    if v.mount.eq_ignore_ascii_case(&system) {
        return info(h, t!("Букву системного диска менять нельзя", "The system drive keeps its letter"));
    }
    if !v.mount.is_empty() && v.mount.len() != 3 {
        return info(h, t!("Том подключён в папку, здесь его не переназначить", "The volume is mounted in a folder; it cannot be changed here"));
    }
    let Some(s) = prompt(h, t!("Новая буква (пусто — убрать)", "New letter (empty removes it)"), v.mount.get(..1).unwrap_or("")) else { return };
    let new = if s.trim().is_empty() {
        None
    } else {
        match mount_point(&s) {
            Some(m) if unsafe { GetLogicalDrives() } & (1 << (m.as_bytes()[0] - b'A')) == 0 => Some(m),
            _ => return info(h, t!("Эта буква занята или не подходит", "That letter is taken or not valid")),
        }
    };
    if !v.mount.is_empty() && !confirm(h, &tf!("Программы, которые обращаются к {}, перестанут находить файлы. Продолжить?", "Programs that use {} will no longer find their files. Continue?", v.mount)) {
        return;
    }
    // a volume holds one letter here: free the old one first and give it back if the new one fails
    if !v.mount.is_empty() && unsafe { DeleteVolumeMountPointW(w(&v.mount).as_ptr()) } == 0 {
        return denied(h);
    }
    if let Some(m) = new {
        if unsafe { SetVolumeMountPointW(w(&m).as_ptr(), w(&v.guid).as_ptr()) } == 0 {
            denied(h);
            if !v.mount.is_empty() {
                unsafe { SetVolumeMountPointW(w(&v.mount).as_ptr(), w(&v.guid).as_ptr()) };
            }
        }
    }
    load();
}

fn open(h: HWND) {
    let Some(v) = current(h) else { return };
    if !v.mount.is_empty() {
        unsafe { ShellExecuteW(h, w("open").as_ptr(), w(&v.mount).as_ptr(), null(), null(), SW_SHOW) };
    }
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            LIST.set(list(h, 1, &[(t!("Диск / раздел", "Disk / partition"), 260), (t!("Буква", "Letter"), 60), (t!("Метка", "Label"), 150), (t!("Файловая система", "File system"), 110), (t!("Размер", "Size"), 90), (t!("Свободно", "Free"), 90)]) as isize);
            menu(h, &[(t!("Действие", "Action"), &[
                (1, t!("Открыть", "Open")),
                (2, t!("Изменить метку…", "Change label…")),
                (3, t!("Изменить букву…", "Change letter…")),
                (0, ""),
                (4, t!("Обновить\tF5", "Refresh\tF5")),
                (5, t!("Перезапустить от администратора", "Restart as administrator")),
            ])]);
            load();
        }
        WM_SIZE => {
            let (cx, cy) = client(h);
            place(list_h(), 0, 0, cx, cy);
        }
        WM_NOTIFY => {
            if notification(lp) == (1, NM_DBLCLK) {
                open(h);
            }
        }
        WM_COMMAND => match wp & 0xffff {
            1 => open(h),
            2 => rename(h),
            3 => letter(h),
            4 => load(),
            5 => elevate(h, "disks"),
            _ => {}
        },
        WM_DESTROY => unsafe { PostQuitMessage(0) },
        _ => return unsafe { DefWindowProcW(h, msg, wp, lp) },
    }
    0
}

pub fn run() {
    let h = window("wintools-disks", t!("Управление дисками", "Disk Management"), 840, 480, proc, MAIN, 0);
    crate::gui::run(h, &[(false, VK_F5, 4)]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_letters() {
        assert_eq!(size_text(512), "512 B");
        assert_eq!(size_text(1536), "1.5 KB");
        assert_eq!(size_text(2 << 40), "2.0 TB");
        assert_eq!(mount_point(" d: ").as_deref(), Some("D:\\"));
        for bad in ["", "a", "dd", "1", "ё"] {
            assert_eq!(mount_point(bad), None);
        }
    }
}
