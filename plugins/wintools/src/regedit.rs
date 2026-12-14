//! Keys on the left, values on the right. Every change asks or takes explicit input; every delete is backed up to .reg first.
//! HKLM needs "run as administrator" (the File menu restarts elevated).
use crate::gui::*;
use std::cell::{Cell, RefCell};
use std::os::windows::process::CommandExt;
use std::ptr::{null, null_mut};
use windows_sys::Win32::System::Registry::*;
use winrust_common::{reg, t, tf};

const ROOTS: [(&str, HKEY); 5] = [
    ("HKEY_CLASSES_ROOT", HKEY_CLASSES_ROOT),
    ("HKEY_CURRENT_USER", HKEY_CURRENT_USER),
    ("HKEY_LOCAL_MACHINE", HKEY_LOCAL_MACHINE),
    ("HKEY_USERS", HKEY_USERS),
    ("HKEY_CURRENT_CONFIG", HKEY_CURRENT_CONFIG),
];

thread_local! {
    static TREE: Cell<isize> = const { Cell::new(0) };
    static LIST: Cell<isize> = const { Cell::new(0) };
    static PATH: Cell<isize> = const { Cell::new(0) };
    static SHOWN: RefCell<Vec<(String, u32, Vec<u8>)>> = const { RefCell::new(Vec::new()) };
}

fn tree_h() -> HWND {
    TREE.get() as HWND
}
fn list_h() -> HWND {
    LIST.get() as HWND
}

/// The full path of a tree node; the labels are the key names, so no side table is kept.
fn path_of(mut item: HTREEITEM) -> String {
    let mut parts = vec![];
    while item != 0 {
        let mut b = [0u16; 260];
        let mut it: TVITEMW = unsafe { std::mem::zeroed() };
        it.mask = TVIF_TEXT;
        it.hItem = item;
        it.pszText = b.as_mut_ptr();
        it.cchTextMax = b.len() as i32;
        send(tree_h(), TVM_GETITEMW, 0, &mut it as *mut _ as isize);
        parts.push(from_w(&b));
        item = tree_next(tree_h(), TVGN_PARENT, item);
    }
    parts.reverse();
    parts.join("\\")
}

fn current() -> (HTREEITEM, String) {
    let item = tree_next(tree_h(), TVGN_CARET, 0);
    (item, path_of(item))
}

fn split(path: &str) -> Option<(HKEY, Vec<u16>)> {
    let (root, sub) = path.split_once('\\').unwrap_or((path, ""));
    ROOTS.iter().find(|r| r.0 == root).map(|r| (r.1, w(sub)))
}

struct Key(HKEY);
impl Drop for Key {
    fn drop(&mut self) {
        unsafe { RegCloseKey(self.0) };
    }
}

fn open(path: &str, access: u32) -> Result<Key, u32> {
    let (root, sub) = split(path).ok_or(2u32)?;
    let mut k = null_mut();
    match unsafe { RegOpenKeyExW(root, sub.as_ptr(), 0, access, &mut k) } {
        0 => Ok(Key(k)),
        e => Err(e),
    }
}

/// common::reg knows four roots; HKEY_CURRENT_CONFIG is listed through its HKLM home.
fn readable(path: &str) -> String {
    path.replacen("HKEY_CURRENT_CONFIG", r"HKEY_LOCAL_MACHINE\SYSTEM\CurrentControlSet\Hardware Profiles\Current", 1)
}

fn kind(ty: u32) -> &'static str {
    ["REG_NONE", "REG_SZ", "REG_EXPAND_SZ", "REG_BINARY", "REG_DWORD", "REG_DWORD_BIG_ENDIAN", "REG_LINK", "REG_MULTI_SZ", "REG_RESOURCE_LIST", "REG_FULL_RESOURCE_DESCRIPTOR", "REG_RESOURCE_REQUIREMENTS_LIST", "REG_QWORD"].get(ty as usize).copied().unwrap_or("?")
}

fn units(b: &[u8]) -> Vec<u16> {
    b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect()
}

/// Data as the text the edit box takes back (see `parse`).
pub fn show(ty: u32, b: &[u8]) -> String {
    match ty {
        1 | 2 => reg::text(ty, b).unwrap_or_default(),
        7 => String::from_utf16_lossy(&units(b)).trim_end_matches('\0').replace('\0', "|"),
        4 if b.len() == 4 => format!("0x{:x}", u32::from_le_bytes(b.try_into().unwrap())),
        11 if b.len() == 8 => format!("0x{:x}", u64::from_le_bytes(b.try_into().unwrap())),
        _ => b.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" "),
    }
}

/// The typed text back to bytes. Numbers: decimal or 0x..; binary: hex pairs; multi-string: lines split by |.
pub fn parse(ty: u32, s: &str) -> Option<Vec<u8>> {
    let num = |s: &str| {
        let s = s.trim();
        s.strip_prefix("0x").map_or_else(|| s.parse::<u64>().ok(), |h| u64::from_str_radix(h, 16).ok())
    };
    let utf16 = |s: &str| s.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
    Some(match ty {
        1 | 2 => utf16(&format!("{s}\0")),
        7 if s.is_empty() => vec![0, 0],
        7 => utf16(&format!("{}\0\0", s.replace('|', "\0"))),
        4 => u32::try_from(num(s)?).ok()?.to_le_bytes().to_vec(),
        11 => num(s)?.to_le_bytes().to_vec(),
        _ => {
            let h: String = s.split_whitespace().collect();
            if h.len() % 2 != 0 || !h.is_ascii() {
                return None;
            }
            (0..h.len()).step_by(2).map(|i| u8::from_str_radix(&h[i..i + 2], 16)).collect::<Result<_, _>>().ok()?
        }
    })
}

fn fill_children(item: HTREEITEM) {
    if tree_next(tree_h(), TVGN_CHILD, item) != 0 {
        return;
    }
    let mut names = reg::subkeys(&readable(&path_of(item)));
    names.sort_by_key(|n| n.to_lowercase());
    for n in names {
        node(tree_h(), item, &n, 0, true); // shortcut: every key shows [+]; asking each one for subkeys is slow
    }
}

fn show_values() {
    let (item, path) = current();
    set_text(PATH.get() as HWND, &path);
    clear(list_h());
    let mut v = if item == 0 { vec![] } else { reg::values(&readable(&path)) };
    v.sort_by_key(|v| v.0.to_lowercase());
    for (name, ty, data) in &v {
        let mut shown: String = show(*ty, data).chars().take(300).collect();
        if *ty == 7 {
            shown = shown.replace('|', " ");
        }
        row(list_h(), &[if name.is_empty() { t!("(по умолчанию)", "(Default)") } else { name }, kind(*ty), &shown]);
    }
    SHOWN.set(v);
}

fn set_value(h: HWND, path: &str, name: &str, ty: u32, data: &[u8]) {
    let r = open(path, KEY_SET_VALUE).map(|k| unsafe { RegSetValueExW(k.0, w(name).as_ptr(), 0, ty, data.as_ptr(), data.len() as u32) });
    match r {
        Ok(0) => show_values(),
        Ok(e) | Err(e) => os_error(h, path, e),
    }
}

fn edit_value(h: HWND) {
    let (_, path) = current();
    let Some((name, ty, data)) = selected(list_h()).and_then(|i| SHOWN.with_borrow(|v| v.get(i).cloned())) else { return };
    let title = format!("{} ({})", if name.is_empty() { "@" } else { &name }, kind(ty));
    let Some(s) = prompt(h, &title, &show(ty, &data)) else { return };
    match parse(ty, &s) {
        Some(d) => set_value(h, &path, &name, ty, &d),
        None => info(h, t!("Не похоже на значение этого типа", "That is not a value of this type")),
    }
}

fn new_value(h: HWND, ty: u32) {
    let (item, path) = current();
    if item == 0 {
        return;
    }
    let Some(name) = prompt(h, t!("Имя нового значения", "New value name"), "") else { return };
    // never overwrite by accident
    if SHOWN.with_borrow(|v| v.iter().any(|v| v.0.eq_ignore_ascii_case(&name))) {
        return info(h, t!("Такое значение уже есть", "That value already exists"));
    }
    let empty = match ty {
        4 => vec![0; 4],
        11 => vec![0; 8],
        3 => vec![],
        _ => vec![0; 2],
    };
    set_value(h, &path, &name, ty, &empty);
}

/// `reg export` of the key before anything in it is deleted. false = no backup, so do not delete.
fn backup(h: HWND, path: &str) -> bool {
    let Some(dir) = std::env::var_os("LOCALAPPDATA").map(|d| std::path::PathBuf::from(d).join(r"WinRust\regedit-backups")) else { return false };
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    let file = dir.join(format!("{stamp}.reg"));
    let ok = std::fs::create_dir_all(&dir).is_ok()
        && std::process::Command::new("reg.exe")
            .args(["export", path])
            .arg(&file)
            .arg("/y")
            .creation_flags(0x0800_0000)
            .output()
            .is_ok_and(|o| o.status.success());
    if !ok {
        info(h, t!("Не удалось сохранить копию, ничего не удалено", "Could not save a backup, nothing was deleted"));
    }
    ok
}

fn delete(h: HWND) {
    let (item, path) = current();
    if item == 0 {
        return;
    }
    if unsafe { GetFocus() } == list_h() {
        let Some(name) = selected(list_h()).and_then(|i| SHOWN.with_borrow(|v| v.get(i).map(|v| v.0.clone()))) else { return };
        if confirm(h, &tf!("Удалить значение «{name}»?", "Delete the value '{name}'?")) && backup(h, &path) {
            match open(&path, KEY_SET_VALUE).map(|k| unsafe { RegDeleteValueW(k.0, w(&name).as_ptr()) }) {
                Ok(0) => show_values(),
                Ok(e) | Err(e) => os_error(h, &path, e),
            }
        }
        return;
    }
    // roots and their first level (SOFTWARE, SYSTEM...) are never deleted
    if path.matches('\\').count() < 2 {
        return info(h, t!("Этот раздел удалять нельзя", "This key cannot be deleted"));
    }
    if confirm(h, &tf!("Удалить раздел со всем содержимым?\n{path}", "Delete the key and everything in it?\n{path}")) && backup(h, &path) {
        let Some((root, sub)) = split(&path) else { return };
        match unsafe { RegDeleteTreeW(root, sub.as_ptr()) } {
            // RegDeleteTreeW leaves the key itself on some builds
            0 => {
                unsafe { RegDeleteKeyW(root, sub.as_ptr()) };
                send(tree_h(), TVM_DELETEITEM, 0, item as isize);
            }
            e => os_error(h, &path, e),
        }
    }
}

fn new_key(h: HWND) {
    let (item, path) = current();
    if item == 0 {
        return;
    }
    let Some(name) = prompt(h, t!("Имя нового раздела", "New key name"), "") else { return };
    if name.is_empty() || name.contains('\\') {
        return;
    }
    let r = open(&path, KEY_CREATE_SUB_KEY).and_then(|k| {
        let (mut new, mut how) = (null_mut(), 0);
        let e = unsafe { RegCreateKeyExW(k.0, w(&name).as_ptr(), 0, null(), 0, KEY_READ, null(), &mut new, &mut how) };
        if e != 0 {
            return Err(e);
        }
        drop(Key(new));
        Ok(how == REG_CREATED_NEW_KEY)
    });
    match r {
        Ok(true) => {
            expand(tree_h(), item);
            // an unfilled node filled itself with the new key on expand
            let mut c = tree_next(tree_h(), TVGN_CHILD, item);
            while c != 0 && !path_of(c).ends_with(&format!("\\{name}")) {
                c = tree_next(tree_h(), TVGN_NEXT, c);
            }
            if c == 0 {
                node(tree_h(), item, &name, 0, true);
                expand(tree_h(), item);
            }
        }
        Ok(false) => info(h, t!("Такой раздел уже есть", "That key already exists")),
        Err(e) => os_error(h, &path, e),
    }
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            PATH.set(ctl(h, "EDIT", "", (ES_READONLY | ES_AUTOHSCROLL) as u32, WS_EX_CLIENTEDGE, 1) as isize);
            TREE.set(tree(h, 2) as isize);
            LIST.set(list(h, 3, &[(t!("Имя", "Name"), 200), (t!("Тип", "Type"), 130), (t!("Значение", "Data"), 420)]) as isize);
            for (name, _) in ROOTS {
                node(tree_h(), 0, name, 0, true);
            }
            menu(h, &[
                (t!("Файл", "File"), &[(1, t!("Перезапустить от администратора", "Restart as administrator")), (2, t!("Обновить\tF5", "Refresh\tF5"))]),
                (t!("Правка", "Edit"), &[(10, t!("Изменить…\tEnter", "Modify…\tEnter")), (11, t!("Удалить\tDel", "Delete\tDel")), (0, ""), (12, t!("Новый раздел…", "New key…")), (13, t!("Новая строка…", "New string…")), (14, "DWORD…"), (15, "QWORD…"), (16, t!("Новая многострочная…", "New multi-string…")), (17, t!("Новая раскрываемая…", "New expandable string…")), (18, t!("Новое двоичное…", "New binary…"))]),
            ]);
        }
        WM_SIZE => {
            let (cx, cy) = client(h);
            let (top, left) = (px(26), cx / 3);
            place(PATH.get() as HWND, 0, 0, cx, top);
            place(tree_h(), 0, top, left, cy - top);
            place(list_h(), left, top, cx - left, cy - top);
        }
        WM_NOTIFY => {
            let (id, code) = notification(lp);
            if id == 2 && (code == TVN_SELCHANGEDW || code == TVN_ITEMEXPANDINGW) {
                let n = unsafe { &*(lp as *const NMTREEVIEWW) };
                if code == TVN_SELCHANGEDW {
                    show_values();
                } else if n.action == TVE_EXPAND as u32 {
                    fill_children(n.itemNew.hItem);
                }
            } else if id == 3 && code == NM_DBLCLK {
                edit_value(h);
            } else if id == 3 && code == LVN_KEYDOWN {
                let key = unsafe { (*(lp as *const NMLVKEYDOWN)).wVKey };
                match key {
                    VK_DELETE => delete(h),
                    VK_RETURN => edit_value(h),
                    _ => {}
                }
            } else if id == 2 && code == TVN_KEYDOWN && unsafe { (*(lp as *const NMTVKEYDOWN)).wVKey } == VK_DELETE {
                delete(h);
            }
        }
        WM_COMMAND => match wp & 0xffff {
            1 => elevate(h, "regedit"),
            2 => {
                let item = current().0;
                let mut c = tree_next(tree_h(), TVGN_CHILD, item);
                if item != 0 && c != 0 {
                    while c != 0 {
                        send(tree_h(), TVM_DELETEITEM, 0, c as isize);
                        c = tree_next(tree_h(), TVGN_CHILD, item);
                    }
                    fill_children(item);
                }
                show_values();
            }
            10 => edit_value(h),
            11 => delete(h),
            12 => new_key(h),
            13 => new_value(h, 1),
            14 => new_value(h, 4),
            15 => new_value(h, 11),
            16 => new_value(h, 7),
            17 => new_value(h, 2),
            18 => new_value(h, 3),
            _ => {}
        },
        WM_DESTROY => unsafe { PostQuitMessage(0) },
        _ => return unsafe { DefWindowProcW(h, msg, wp, lp) },
    }
    0
}

pub fn run() {
    let h = window("wintools-regedit", t!("Редактор реестра", "Registry Editor"), 960, 600, proc, MAIN, 0);
    crate::gui::run(h, &[(false, VK_F5, 2)]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_values_round_trip() {
        for (ty, s) in [(1, "a b"), (2, "%TEMP%\\x"), (7, "a|b"), (7, ""), (4, "0x1f"), (11, "0xffffffffff"), (3, "00 ff 10")] {
            assert_eq!(show(ty, &parse(ty, s).unwrap()), s);
        }
        assert_eq!(parse(4, "10"), Some(vec![10, 0, 0, 0]));
        assert_eq!(parse(4, "0x100000000"), None);
        assert_eq!(parse(3, "abc"), None);
        assert_eq!(parse(3, "ёё"), None);
    }
}
