//! topbar: the look files in %ProgramData%\WinRust. The bar runs elevated, so the ones it creates are read-only to the
//! user's other programs; Settings (rust-settings) changes the look too, so users may write them (write only: not delete).

pub(crate) fn let_users_write() {
    use std::os::windows::process::CommandExt;
    let Some(dir) = winrust_common::style::data_dir() else { return };
    let icacls = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_default()).join(r"System32\icacls.exe");
    std::thread::spawn(move || {
        for name in winrust_common::style::SHARED_FILES {
            let f = dir.join(name);
            // a plain file only, never through a link
            if std::fs::symlink_metadata(&f).is_ok_and(|m| m.is_file()) {
                let _ = std::process::Command::new(&icacls).arg(&f).args(["/grant", "*S-1-5-32-545:(W)"]).creation_flags(0x0800_0000 /* CREATE_NO_WINDOW */).output();
            }
        }
    });
}
