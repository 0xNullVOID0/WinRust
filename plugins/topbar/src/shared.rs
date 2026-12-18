//! topbar: the look files in %ProgramData%\WinRust. The bar runs elevated, so the ones it creates are read-only to the
//! user's other programs; Settings (rust-settings) changes the look too, so users may write them (write only: not delete).
const FILES: [&str; 15] = ["style.txt", "colors.txt", "side.txt", "autohide.txt", "bar-size.txt", "icon-size.txt", "bar-opacity.txt", "align-left.txt", "start-left.txt", "floating.txt", "themes.txt", "lang.txt", "glass.txt", "dock-apps.txt", "oxid-welcome.txt"];

pub(crate) fn let_users_write() {
    use std::os::windows::process::CommandExt;
    let Some(dir) = std::env::var_os("ProgramData").map(|p| std::path::PathBuf::from(p).join("WinRust")) else { return };
    let icacls = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_default()).join(r"System32\icacls.exe");
    std::thread::spawn(move || {
        for f in FILES.map(|f| dir.join(f)) {
            // a plain file only, never through a link
            if std::fs::symlink_metadata(&f).is_ok_and(|m| m.is_file()) {
                let _ = std::process::Command::new(&icacls).arg(&f).args(["/grant", "*S-1-5-32-545:(W)"]).creation_flags(0x0800_0000 /* CREATE_NO_WINDOW */).output();
            }
        }
    });
}
