//! rust-explorer: search, folder sizes and network drives.
//! (split out of main.rs; shares its items through `super::*`).

use super::*;

/// Server of a bare `\\server` (or `\\server\`) UNC path: no share part. Such a path lists the server's shares.
pub(super) fn unc_server(p: &Path) -> Option<String> {
    let s = p.to_string_lossy();
    let rest = s.strip_prefix(r"\\")?;
    if rest.starts_with('?') || rest.starts_with('.') { return None; }
    let rest = rest.trim_end_matches('\\');
    if rest.is_empty() || rest.contains(['\\', '/']) { return None; }
    Some(rest.to_string())
}

/// Server of a `\\server\share` root (not a folder inside the share): the parent of such a root is `\\server`.
pub(super) fn unc_root_server(p: &Path) -> Option<String> {
    let s = p.to_string_lossy();
    let rest = s.trim_end_matches('\\').strip_prefix(r"\\")?;
    if rest.starts_with('?') || rest.starts_with('.') { return None; }
    let (server, share) = rest.split_once('\\')?;
    if server.is_empty() || share.is_empty() || share.contains(['\\', '/']) { return None; }
    Some(server.to_string())
}

/// Shares of `server` as rows of `\\server` (hidden and admin shares left out). None = the server did not answer.
pub(super) fn shares_of(server: &str) -> Option<Vec<String>> {
    use windows_sys::Win32::Foundation::ERROR_MORE_DATA;
    use windows_sys::Win32::NetworkManagement::NetManagement::{MAX_PREFERRED_LENGTH, NetApiBufferFree};
    use windows_sys::Win32::Storage::FileSystem::{NetShareEnum, SHARE_INFO_1, STYPE_DISKTREE, STYPE_MASK, STYPE_SPECIAL};
    let name = w(&format!(r"\\{server}"));
    let mut out = Vec::new();
    let mut resume = 0u32;
    loop {
        let mut buf: *mut u8 = ptr::null_mut();
        let (mut read, mut total) = (0u32, 0u32);
        let rc = unsafe { NetShareEnum(name.as_ptr(), 1, &mut buf, MAX_PREFERRED_LENGTH, &mut read, &mut total, &mut resume) };
        if !buf.is_null() {
            if rc == 0 || rc == ERROR_MORE_DATA {
                let items = unsafe { std::slice::from_raw_parts(buf as *const SHARE_INFO_1, read as usize) };
                for it in items {
                    let ty = it.shi1_type;
                    if ty & STYPE_MASK != STYPE_DISKTREE || ty & STYPE_SPECIAL != 0 || it.shi1_netname.is_null() { continue; }
                    let n = wstr(it.shi1_netname);
                    if !n.is_empty() && !n.ends_with('$') { out.push(n); }
                }
            }
            unsafe { NetApiBufferFree(buf as _); }
        }
        if rc == 0 { break; }
        if rc != ERROR_MORE_DATA { return None; }
    }
    out.sort_by_key(|a| a.to_lowercase());
    Some(out)
}

/// Last share list seen for a server: `\\server` is listed again on reload and when going up from a share root.
static SHARES: std::sync::Mutex<Option<(String, Vec<String>)>> = std::sync::Mutex::new(None);

pub(super) fn clear_shares() {
    if let Ok(mut g) = SHARES.lock() { *g = None; }
}

/// Cached `shares_of`: the worker has just enumerated the server when the folder is loaded.
pub(super) fn shares_of_cached(server: &str) -> Option<Vec<String>> {
    if let Ok(g) = SHARES.lock() {
        if let Some((s, v)) = g.as_ref() {
            if s.eq_ignore_ascii_case(server) { return Some(v.clone()); }
        }
    }
    let v = shares_of(server)?;
    if let Ok(mut g) = SHARES.lock() { *g = Some((server.to_string(), v.clone())); }
    Some(v)
}

/// Connects to `\\server` (IPC$, which asks for a login when the server wants one) and lists its shares.
/// Blocks while the server answers and the login box is open: call it on a thread of its own.
pub(super) fn net_list_shares(h: HWND, server: &str) -> Option<Vec<String>> {
    use windows_sys::Win32::NetworkManagement::WNet::{CONNECT_INTERACTIVE, CONNECT_TEMPORARY, NETRESOURCEW, RESOURCETYPE_ANY, WNetAddConnection3W};
    let mut name = w(&format!(r"\\{server}\IPC$"));
    let mut rn: NETRESOURCEW = unsafe { std::mem::zeroed() };
    rn.dwType = RESOURCETYPE_ANY;
    rn.lpRemoteName = name.as_mut_ptr();
    let rc = unsafe { WNetAddConnection3W(h as _, &rn, ptr::null(), ptr::null(), CONNECT_INTERACTIVE | CONNECT_TEMPORARY) };
    if rc != 0 && rc != 1219 { return None; } // 1219 ERROR_SESSION_CREDENTIAL_CONFLICT: an older login may still work
    let v = shares_of(server)?;
    if let Ok(mut g) = SHARES.lock() { *g = Some((server.to_string(), v.clone())); }
    Some(v)
}

/// `\\server\share` of a UNC path (no `\\?\` or `\\.\` forms): the part Windows connects to.
pub(super) fn unc_share(p: &Path) -> Option<PathBuf> {
    use std::path::{Component, Prefix};
    match p.components().next()? {
        Component::Prefix(pf) => match pf.kind() {
            Prefix::UNC(server, share) => {
                let share = share.to_string_lossy();
                let share = share.trim_end_matches('\\');
                if share.is_empty() { None } else { Some(PathBuf::from(format!(r"\\{}\{}", server.to_string_lossy(), share))) }
            }
            _ => None,
        },
        _ => None,
    }
}

/// Opens the share of `unc` (`\\server\share`), asking for a login when needed. Blocks while the server answers and
/// the login box is open: call it on a thread of its own. True when `unc` is a folder afterwards.
pub(super) fn net_connect(h: HWND, unc: &Path) -> bool {
    use windows_sys::Win32::NetworkManagement::WNet::{CONNECT_INTERACTIVE, CONNECT_TEMPORARY, NETRESOURCEW, RESOURCETYPE_DISK, WNetAddConnection3W};
    let Some(share) = unc_share(unc) else { return false };
    let mut name = w(&share.to_string_lossy());
    let mut rn: NETRESOURCEW = unsafe { std::mem::zeroed() };
    rn.dwType = RESOURCETYPE_DISK;
    rn.lpRemoteName = name.as_mut_ptr();
    // deviceless connection (no drive letter): the folder opens by its UNC path
    unsafe { WNetAddConnection3W(h as _, &rn, ptr::null(), ptr::null(), CONNECT_INTERACTIVE | CONNECT_TEMPORARY); }
    unc.is_dir()
}

/// The system "Map network drive" dialog, owned by `h`. Blocks until it is closed: call it on a thread of its own.
/// The dialog is the shell's wizard, so this thread needs COM; true when a drive was connected.
pub(super) fn map_drive_dialog(h: HWND) -> bool {
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
    use windows_sys::Win32::NetworkManagement::WNet::{RESOURCETYPE_DISK, WNetConnectionDialog};
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let ok = WNetConnectionDialog(h as _, RESOURCETYPE_DISK) == 0;
        if com { CoUninitialize(); }
        ok
    }
}

/// Asks the rust-search service of drive `d` (see plugins/rust-search): terms in, one path per line out.
/// None = no service for that drive or no access (its pipe is admin-only unless started with --allow).
pub(super) fn ask(d: char, q: &str) -> Option<String> {
    use std::{fs::OpenOptions, io::{Read, Write}};
    let mut p = OpenOptions::new().read(true).write(true).open(format!(r"\\.\pipe\rs-search-{d}")).ok()?;
    p.write_all(q.as_bytes()).ok()?;
    let (mut out, mut chunk) = (Vec::new(), [0u8; 1 << 16]);
    // the server ends its reply by hanging up, which surfaces as a read error: treat any error as EOF
    while let Ok(n @ 1..) = p.read(&mut chunk) { out.extend_from_slice(&chunk[..n]); }
    Some(String::from_utf8_lossy(&out).into_owned())
}

/// Fills the list with search hits from every drive's service. Rows hold absolute paths, so joining them
/// onto the current dir still yields the right file. Blocks the UI for the duration of the query (fast).
/// Never call with ST borrowed.
pub(super) fn search(h: HWND, q: &str) {
    let mut rows = vec![];
    let mut more = String::new();
    let mut indexed = false; // some drive had a rust-search service
    for d in 'A'..='Z' {
        let Some(reply) = ask(d, q) else { continue };
        indexed = true;
        for line in reply.lines() {
            if line.starts_with("... ") { more = format!(", {}", line.trim_start_matches("... ")); continue; }
            let m = fs::metadata(line).ok();
            rows.push(row(line.to_string(), m.as_ref()));
        }
    }
    if !indexed {
        // no rust-search installed: look through the current folder and below instead
        let (local, cut, flipped) = local_search(&cur_dir(), q);
        if flipped { more = tf!(" для «{}»", " for \u{201C}{}\u{201D}", ja: "「{}」として", pt: " para \u{201C}{}\u{201D}", zh: "（按「{}」）", es: " para «{}»", de: " für „{}“", fr: " pour « {} »", tr: "  “{}” için", flip_layout(q)); } // typed in the wrong layout: shown what was meant
        rows = local;
        if cut { more += t!(", остановлено: уточните запрос", ", stopped early: narrow the search", ja: "、中断: 検索範囲を狭めてください", pt: ", interrompido: refine a pesquisa", zh: "，已提前停止：请缩小搜索范围", es: ", se detuvo antes: afina la búsqueda", de: ", vorzeitig beendet: Suche eingrenzen", fr: ", arrêtée prématurément : affinez la recherche", tr: " , erken durduruldu: aramayı daralt"); }
    }
    let n = rows.len();
    let where_ = if indexed { "" } else { t!(" в этой папке", " in this folder", ja: "（このフォルダー内）", pt: " nesta pasta", zh: "（仅此文件夹）", es: " en esta carpeta", de: " in diesem Ordner", fr: " dans ce dossier", tr: "  bu klasörde") };
    let title = if n == 0 {
        tf!("поиск: {} - ничего не найдено{}{}", "search: {} - nothing{}{}", ja: "検索: {} - 見つかりません{}{}", pt: "pesquisa: {} - nada encontrado{}{}", zh: "搜索：{} - 无结果{}{}", es: "búsqueda: {} - nada{}{}", de: "Suche: {} - nichts gefunden{}{}", fr: "recherche : {} — aucun résultat{}{}", tr: "arama: {} - sonuç yok{}{}", q, where_, "")
    } else {
        tf!("поиск: {} - совпадений: {}{}{}", "search: {} - {} hits{}{}", ja: "検索: {} - {} 件{}{}", pt: "pesquisa: {} - {} resultados{}{}", zh: "搜索：{} - {} 个结果{}{}", es: "búsqueda: {} - {} resultados{}{}", de: "Suche: {} - {} Treffer{}{}", fr: "recherche : {} — {} résultats{}{}", tr: "arama: {} - {} sonuç{}{}", q, n, where_, more)
    };
    ui::set_search(Some(q.to_string()));
    unsafe { SetWindowTextW(h, w(&title).as_ptr()) };
    // search hits are a flat list on the virtual list, also when the folder behind them is grouped in the icon view
    if ST.with_borrow(|st| st.grouped_icons) {
        sync_group_state();
        let (main_list, glist) = ST.with_borrow(|st| (st.main_list, st.glist));
        unsafe {
            ShowWindow(glist, SW_HIDE);
            ShowWindow(main_list, SW_SHOW);
            if GetFocus() == glist { SetFocus(main_list); }
        }
    }
    reset_thumbs(); // before the rows change, as in load()
    let list = ST.with_borrow_mut(|st| {
        if st.grouped_icons { st.list = st.main_list; st.grouped_icons = false; st.hidden = std::array::from_fn(|_| Vec::new()); }
        st.rows = rows; st.list
    });
    list_view(list, false);
    put(list, LVM_DELETEALLITEMS, 0, 0);
    put(list, LVM_SETITEMCOUNT, n, 0);
}

/// The same keys typed in the other layout (QWERTY <-> ЙЦУКЕН): "сфкпщ" -> "cargo", "ljrevtyns" -> "документы".
pub(super) fn flip_layout(q: &str) -> String {
    let en: Vec<char> = "qwertyuiop[]asdfghjkl;'zxcvbnm,.`QWERTYUIOP{}ASDFGHJKL:\"ZXCVBNM<>~".chars().collect();
    let ru: Vec<char> = "йцукенгшщзхъфывапролджэячсмитьбюёЙЦУКЕНГШЩЗХЪФЫВАПРОЛДЖЭЯЧСМИТЬБЮЁ".chars().collect();
    q.chars().map(|c| en.iter().position(|&x| x == c).map(|i| ru[i]).or_else(|| ru.iter().position(|&x| x == c).map(|i| en[i])).unwrap_or(c)).collect()
}

/// Files and folders under `dir` whose name contains `q` (any case), as rows with absolute names. Walks breadth-first and
/// stops after LOCAL_MAX hits or LOCAL_MS so a search from C:\ cannot hang the window. The same walk also matches `q` typed
/// in the other keyboard layout; those hits are used only when `q` itself found nothing.
/// Returns (rows, stopped early, rows are for the other layout).
/// shortcut: blocks the UI while it walks (up to LOCAL_MS); move to a thread if deeper searches are wanted.
pub(super) fn local_search(dir: &Path, q: &str) -> (Vec<Row>, bool, bool) {
    const LOCAL_MAX: usize = 500;
    const LOCAL_MS: u128 = 1500;
    let (q, t0) = (q.to_lowercase(), std::time::Instant::now());
    let alt = flip_layout(&q);
    let (mut out, mut other, mut queue) = (vec![], vec![], std::collections::VecDeque::from([dir.to_path_buf()]));
    let mut cut = false;
    'walk: while let Some(d) = queue.pop_front() {
        for e in fs::read_dir(&d).into_iter().flatten().flatten() {
            if out.len() >= LOCAL_MAX || t0.elapsed().as_millis() > LOCAL_MS { cut = true; break 'walk; }
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() && !ft.is_symlink() { queue.push_back(e.path()); } // no junction loops
            let name = e.file_name().to_string_lossy().to_lowercase();
            let hit = |v: &mut Vec<Row>| v.push(row(e.path().to_string_lossy().into_owned(), e.metadata().ok().as_ref()));
            if name.contains(&q) { hit(&mut out); } else if alt != q && other.len() < LOCAL_MAX && name.contains(&alt) { hit(&mut other); }
        }
    }
    if out.is_empty() && !other.is_empty() { (other, cut, true) } else { (out, cut, false) }
}

/// Drops all thumbnails and invalidates in-flight ones; call whenever the rows are replaced.
pub(super) fn reset_thumbs() {
    GEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let (himl, ghiml) = ST.with_borrow(|st| (st.himl, st.ghiml));
    unsafe {
        ImageList_Remove(himl as _, -1);
        if ghiml != 0 { ImageList_Remove(ghiml as _, -1); }
    }
    THUMB_ICONS.with_borrow_mut(|m| m.clear());
}

/// Walk in small batches. A fast SSD can otherwise drive hundreds of thousands
/// of metadata operations just by pausing on Home. Share the budget across rows.
fn tree_size(p: &Path, stale: impl Fn() -> bool, budget: &mut usize) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::{Foundation::{HANDLE, INVALID_HANDLE_VALUE}, Storage::FileSystem::*};
    struct Search(HANDLE);
    impl Drop for Search {
        fn drop(&mut self) { unsafe { FindClose(self.0) }; }
    }
    if stale() || fs::symlink_metadata(p).ok()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 { return None; }
    // These are local, absolute paths. Use the extended form for deep subfolders.
    const SEP: u16 = b'\\' as u16;
    const DOT: u16 = b'.' as u16;
    let mut root = Vec::new();
    if matches!(p.components().next(), Some(std::path::Component::Prefix(k)) if matches!(k.kind(), std::path::Prefix::Disk(_))) {
        root.extend(r"\\?\".encode_utf16());
    }
    root.extend(p.as_os_str().encode_wide().map(|c| if c == b'/' as u16 { SEP } else { c }));
    let mut dirs = vec![root];
    let mut n = 0u64;
    let mut data: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
    while let Some(mut path) = dirs.pop() {
        if *budget == 0 {
            std::thread::yield_now();
            *budget = 32;
        }
        *budget -= 1;
        if stale() { return None; }
        path.extend([SEP, b'*' as u16, 0]); // \*
        let h = unsafe { FindFirstFileExW(path.as_ptr(), FindExInfoBasic, &mut data as *mut _ as _, FindExSearchNameMatch, std::ptr::null(), 0) };
        if h == INVALID_HANDLE_VALUE { continue; }
        let search = Search(h); // drop the search handle even on cancellation
        path.truncate(path.len() - 2);
        loop {
            if stale() { return None; }
            if data.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT == 0 {
                if data.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY == 0 {
                    n = n.saturating_add((u64::from(data.nFileSizeHigh) << 32) | u64::from(data.nFileSizeLow));
                } else {
                    let name = data.cFileName.split(|&c| c == 0).next()?;
                    if name != [DOT] && name != [DOT, DOT] {
                        let mut child = Vec::with_capacity(path.len() + name.len() + 3);
                        child.extend_from_slice(&path);
                        child.extend_from_slice(name);
                        dirs.push(child);
                    }
                }
            }
            if unsafe { FindNextFileW(search.0, &mut data) } == 0 { break; }
        }
    }
    Some(n)
}

/// Fills the Size column of the folders in `dir` in the background, one folder at a time; a new listing stops it.
/// shortcut: walks with read_dir (no MFT, no cache); a drive root or spinning HDD is skipped so navigating folders
/// does not saturate mechanical disks with recursive seeks.
pub(super) fn folder_sizes(h: HWND, dir: PathBuf, names: Vec<String>) {
    if desk() || dir.parent().is_none() || names.is_empty() || this_pc(&dir) || sh::is_portable(&dir)
        || dir.to_string_lossy().starts_with(r"\\") { return; }
    static DIRSIZE_TX: std::sync::OnceLock<std::sync::mpsc::Sender<(u32, usize, PathBuf, Vec<String>)>> = std::sync::OnceLock::new();
    let tx = DIRSIZE_TX.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<(u32, usize, PathBuf, Vec<String>)>();
        std::thread::spawn(move || {
            use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN};
            unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) };
            for (era, hw, dir, names) in rx {
                let stale = || GEN.load(Relaxed) != era;
                if stale() { continue; }
                // Probing the volume can block. Keep it off the UI thread.
                if jobs::seek_penalty(&dir) { continue; }
                let mut budget = 32;
                for name in names {
                    if stale() { break; }
                    let Some(n) = tree_size(&dir.join(&name), stale, &mut budget) else { continue };
                    if stale() { break; }
                    let reply = Box::into_raw(Box::new((era, name, n)));
                    if unsafe { PostMessageW(hw as HWND, WM_DIRSIZE, reply as usize, 0) } == 0 {
                        unsafe { drop(Box::from_raw(reply)) };
                        break;
                    }
                }
            }
        });
        tx
    });
    let _ = tx.send((GEN.load(Relaxed), h as usize, dir, names));
}

#[test]
fn folder_sizes_yield_between_batches_and_drop_cancelled_totals() {
    let root = env::temp_dir().join(format!("rx-totals-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let nested = root.join("音楽".repeat(100));
    fs::create_dir(&nested).unwrap();
    fs::write(root.join("a"), b"abc").unwrap();
    fs::write(nested.join("b"), b"de").unwrap();
    let mut budget = 1;
    let total = tree_size(&root, || false, &mut budget);
    let remaining = budget;
    let calls = std::cell::Cell::new(0);
    let cancelled = tree_size(&root, || calls.replace(calls.get() + 1) > 2, &mut budget);
    fs::remove_file(nested.join("b")).unwrap();
    fs::remove_file(root.join("a")).unwrap();
    fs::remove_dir(nested).unwrap();
    fs::remove_dir(root).unwrap();
    assert_eq!(total, Some(5));
    assert_eq!(remaining, 31);
    assert_eq!(cancelled, None);
}

#[cfg(test)]
mod unc_tests {
    use super::{unc_root_server, unc_server, unc_share};
    use std::path::{Path, PathBuf};

    #[test]
    fn the_share_to_connect_to_is_the_server_and_share_of_a_unc_path() {
        let share = |s: &str| unc_share(Path::new(s));
        assert_eq!(share(r"\\nas\media"), Some(PathBuf::from(r"\\nas\media")));
        assert_eq!(share(r"\\nas\media\films\2020"), Some(PathBuf::from(r"\\nas\media")), "a folder inside: the share is what is connected");
        assert_eq!(share(r"\\NAS\Media\"), Some(PathBuf::from(r"\\NAS\Media")));
        for other in [r"C:\Users", r"D:", r"\\?\C:\Users", r"\\.\COM1", r"\\nas", "", "media", r"/nas/media"] {
            assert_eq!(share(other), None, "{other}");
        }
    }

    #[test]
    fn a_bare_server_lists_its_shares_and_a_share_root_goes_up_to_the_server() {
        assert_eq!(unc_server(Path::new(r"\\nas")), Some("nas".into()));
        assert_eq!(unc_server(Path::new(r"\\192.168.31.248")), Some("192.168.31.248".into()));
        assert_eq!(unc_server(Path::new(r"\\nas\")), Some("nas".into()));
        for other in [r"\\nas\media", r"\\nas\media\films", r"C:\Users", r"\\?\UNC\nas\media", r"\\.\pipe\x", r"\\", "", r"/nas"] {
            assert_eq!(unc_server(Path::new(other)), None, "{other}");
        }
        assert_eq!(unc_root_server(Path::new(r"\\nas\media")), Some("nas".into()));
        assert_eq!(unc_root_server(Path::new(r"\\nas\media\")), Some("nas".into()));
        for other in [r"\\nas", r"\\nas\media\films", r"C:\Users", r"\\?\UNC\nas\media", ""] {
            assert_eq!(unc_root_server(Path::new(other)), None, "{other}");
        }
    }
}
