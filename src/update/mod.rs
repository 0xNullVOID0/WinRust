//! Automatic updates without a UAC prompt: a scheduled task runs `WinRust.exe autoupdate` as SYSTEM at boot and once a day.
//! It reads the latest release's signed manifest (manifest.rs), downloads only the exes whose hash differs from the
//! installed copy, checks each against the manifest and swaps it in. Nothing new is installed and no setting is changed:
//! only files that are already in Program Files get replaced.
//!
//! A running exe cannot be overwritten but can be renamed: the old one becomes `<name>.exe.old` (deleted on the next run)
//! and the new one is used from the program's next start (sign-in, reboot, or when rs-shell restarts it).
use crate::*;
mod engine;
mod manifest;
mod swap;
use engine::{ReleaseConfig, ReleaseTransport, apply_targets, check_release, latest_newer_version, needs_update};
use i18n::install::{ARP_KEY as ARP, autoupdate_enabled, home, self_exe, version_file};
use manifest::{marker_outdated, sha256_hex, ver};

/// The owner's ed25519 public key (`winrust-sign keygen`). The private half never enters the repository.
const KEY: &str = include_str!("../../update-key.pub");
pub(crate) const BASE: &str = "https://github.com/Lemxy/WinRust/releases";
const TASK: &str = "WinRust-update";

/// Where a released file lives once installed (debloat.exe in two places). Names are the ones in payload.txt.
fn targets(name: &str) -> Vec<PathBuf> {
    let pf = program_files();
    match name {
        "WinRust.exe" => vec![self_exe()],
        "rs.exe" | "rs-launcher.exe" => vec![prog_dir().join(name)],
        "Task manager.exe" => vec![tm_dir().join("rtaskmgr-win32.exe")],
        "rs-du.exe" => vec![tm_dir().join(name)],
        "debloat.exe" => vec![tm_dir().join(name), db_dir().join(name)],
        "topbar.exe" | "reshell.exe" | "oxid-settings.exe" => vec![bar_dir().join(name)],
        "rust-explorer.exe" => vec![rx_dir().join(name), files_dir().join(FILES_EXE)],
        "rs-shell.exe" => vec![rx_dir().join(name)],
        "rs-wallpaper.exe" => vec![st_dir().join(name)],
        "wintools.exe" => vec![wt_dir().join(name)],
        "wiztree.exe" => vec![wz_dir().join(name)], // never Program Files\wiztree: that path is also the real WizTree.exe (#410)
        "photoview.exe" | "rust-settings.exe" | "rust-shortcuts.exe" | "purge.exe" => vec![pf.join(name.trim_end_matches(".exe")).join(name)],
        _ => vec![],
    }
}

/// curl.exe ships with Windows 10 1803+ and Windows 11 (schannel TLS, the system's certificates).
/// shortcut: no proxy from the user's settings (the task runs as SYSTEM); switch to WinHTTP if someone needs one.
struct CurlTransport;

impl ReleaseTransport for CurlTransport {
    fn fetch(&self, url: &str, dst: &Path) -> Result<(), String> {
        let curl = PathBuf::from(env::var("SystemRoot").unwrap_or(r"C:\Windows".into())).join(r"System32\curl.exe");
        run(&curl.to_string_lossy(), &["-fsSL", "--retry", "2", "--max-time", "600", "-o", &dst.to_string_lossy(), url])
    }
}

/// Leftovers of earlier swaps whose program has exited since.
fn sweep() {
    let names = PAYLOAD.iter().map(|(n, _)| *n).chain(["WinRust.exe"]);
    let dirs: Vec<PathBuf> = names.flat_map(targets).filter_map(|t| t.parent().map(Path::to_path_buf)).collect();
    for d in dirs {
        for e in fs::read_dir(&d).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().to_lowercase();
            if n.contains(".exe.old") || n.ends_with(".exe.new") {
                let _ = fs::remove_file(e.path());
            }
        }
    }
}

/// `autoupdate`: one check. Each file is on its own: a failed download leaves the others updated and itself as it was.
/// `now`: a person asked, so the switch that turns the daily check off does not apply.
pub(crate) fn autoupdate(now: bool) -> Result<String, String> {
    if !now && !autoupdate_enabled() {
        return Ok(t!("автообновление отключено", "autoupdate: disabled", ja: "自動更新: 無効", pt: "autoupdate: desativado", zh: "自动更新：已禁用").into());
    }
    sweep();
    // an older release left WinRust Disk in the real WizTree's folder (#410): move it to its own before anything else
    if wz_old_install() {
        match wz_install() {
            Ok(()) => log(&format!("autoupdate: WinRust Disk -> {}", wz_dir().display())),
            Err(e) => log(&format!("autoupdate: WinRust Disk: {e}")),
        }
    }
    let work = home().join("update"); // under Program Files: a normal user cannot swap a file between check and copy
    let _ = fs::remove_dir_all(&work);
    fs::create_dir_all(&work).map_err(|e| format!("{}: {e}", work.display()))?;
    let r = check(&work);
    let own = from_self(&work);
    let _ = fs::remove_dir_all(&work);
    for r in [&r, &own] {
        match r {
            Ok(m) if m.is_empty() => {}
            Ok(m) => log(&format!("autoupdate: {m}")),
            Err(e) => log(&tf!("autoupdate: ОШИБКА {e}", "autoupdate: ERROR {e}", ja: "自動更新: エラー {e}", pt: "autoupdate: ERRO {e}", zh: "autoupdate: 错误 {e}", es: "actualización automática: ERROR {e}", de: "autoupdate: FEHLER {e}", fr: "mise à jour automatique : ERREUR {e}", tr: "autoupdate: HATA {e}", tw: "autoupdate：錯誤 {e}")),
        }
    }
    // a new WinRust.exe was swapped in: it brings its plugins now (from_self), not at the next daily run
    if r.as_ref().is_ok_and(|m| m.contains("WinRust.exe")) {
        let _ = std::process::Command::new(self_exe()).arg("autoupdate").spawn();
    }
    r.and(own)
}

/// A release may ship WinRust.exe alone (the plugins ride inside it). Once the auto-updater has put such a release in
/// (version.txt is this copy's own version), this copy replaces installed plugins that differ from the ones it carries,
/// once per version (plugins.txt). A plugin updated by hand afterwards (`update`, a dev build) is left alone.
fn from_self(work: &Path) -> Result<String, String> {
    let own = format!("v{}", env!("CARGO_PKG_VERSION"));
    let read = |f: &str| fs::read_to_string(home().join(f)).map(|s| s.trim().to_string()).unwrap_or_default();
    let me = env::current_exe().ok().and_then(|p| p.canonicalize().ok());
    if read("version.txt") != own || read("plugins.txt") == own || me != self_exe().canonicalize().ok() {
        return Ok(String::new());
    }
    let (mut done, mut errs) = (vec![], vec![]);
    for (name, bytes) in PAYLOAD.iter() {
        let sha = sha256_hex(bytes);
        let stale: Vec<PathBuf> = targets(name).into_iter().filter(|t| needs_update(name, t, &sha)).collect();
        if stale.is_empty() {
            continue;
        }
        let tmp = work.join(name);
        match fs::write(&tmp, bytes).map_err(|e| format!("{name}: {e}")).and_then(|_| apply_targets(&tmp, &stale, &put)) {
            Ok(()) => done.push(*name),
            Err(e) => errs.push(e),
        }
    }
    let msg = if done.is_empty() { String::new() } else { tf!("{own}: обновлено {}", "{own}: updated {}", ja: "{own}: {} を更新しました", pt: "{own}: atualizado {}", zh: "{own}：已更新 {}", es: "{own}: actualizado {}", de: "{own}: {} aktualisiert", fr: "{own} : {} mis à jour", tr: "{own}: {} güncellendi", tw: "{own}：已更新 {}", done.join(", ")) };
    if errs.is_empty() {
        let _ = fs::write(home().join("plugins.txt"), &own); // failed files are retried on the next run
        Ok(msg)
    } else { Err(format!("{msg}; {}", errs.join("; "))) }
}

/// A newer signed release than this one, found by the installer window (None until found, or when up to date).
pub(crate) static NEWER: Mutex<Option<String>> = Mutex::new(None);

/// This build's version. Not the installed one: an old WinRust.exe then called itself new and hid the update (#311).
pub(crate) fn current() -> &'static str {
    concat!("v", env!("CARGO_PKG_VERSION"))
}

/// Asks GitHub for the latest signed manifest (only to compare versions, nothing is installed); remembers a newer one in `NEWER`.
pub(crate) fn look_for_update() -> Option<String> {
    let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let work = env::temp_dir().join(format!("winrust-vercheck-{}-{nonce}", std::process::id()));
    fs::create_dir(&work).ok()?;
    let r = latest_newer_version(BASE, &work, KEY, current(), &CurlTransport);
    let _ = fs::remove_dir_all(&work);
    *NEWER.lock().unwrap() = r.clone();
    r
}

fn check(work: &Path) -> Result<String, String> {
    let running = env::current_exe().ok().and_then(|p| p.canonicalize().ok()).zip(self_exe().canonicalize().ok());
    let running_own = running.is_some_and(|(running, own)| running == own).then(|| ver(current())).flatten();
    let cfg = ReleaseConfig { base: BASE, work, home: &home(), running_own: running_own.as_deref(), key: KEY };
    check_release(&cfg, &CurlTransport, &targets, &put)
}

/// After install / uninstall: the task and the installer copy exist exactly while at least one plugin is installed.
pub(crate) fn updater_sync() {
    if PLUGINS.iter().any(|p| (p.installed)()) {
        soft(t!("автообновление не включено", "automatic updates were not enabled", ja: "自動更新は有効になりませんでした", pt: "as atualizações automáticas não foram ativadas", zh: "未启用自动更新", es: "no se activaron las actualizaciones automáticas", de: "automatische Updates wurden nicht aktiviert", fr: "les mises à jour automatiques n’étaient pas activées", tr: "otomatik güncellemeler etkinleştirilmedi", tw: "未啟用自動更新"), enable());
    } else {
        let _ = crate::task::delete(TASK);
        let _ = run("reg", &["delete", ARP, "/f"]);
        let _ = fs::remove_dir_all(home()); // fails harmlessly if this very copy is running
    }
}

/// Turns automatic updates on or off: persists `AutoUpdate` in HKLM and enables or disables the scheduled task.
pub(crate) fn set_autoupdate(on: bool) -> Result<String, String> {
    run("reg", &["add", ARP, "/v", "AutoUpdate", "/t", "REG_DWORD", "/d", if on { "1" } else { "0" }, "/f"])?;
    if on {
        let _ = enable();
        let msg = t!("автообновление включено", "automatic updates enabled", ja: "自動更新を有効にしました", pt: "atualizações automáticas ativadas", zh: "已启用自动更新").to_string();
        log(&format!("autoupdate: {msg}"));
        Ok(msg)
    } else {
        let _ = crate::task::set_enabled(TASK, false);
        let msg = t!("автообновление отключено", "automatic updates disabled", ja: "自動更新を無効にしました", pt: "atualizações automáticas desativadas", zh: "已禁用自动更新").to_string();
        log(&format!("autoupdate: {msg}"));
        Ok(msg)
    }
}

fn enable() -> Result<(), String> {
    let me = env::current_exe().map_err(|e| e.to_string())?;
    fs::create_dir_all(home()).map_err(|e| e.to_string())?;
    let same = me.canonicalize().ok().zip(self_exe().canonicalize().ok()).is_some_and(|(a, b)| a == b);
    if !same {
        put(&me, &self_exe())?;
        // installed by hand over an older release: the old marker kept About on it (#836); from_self now brings the other plugins
        let marker = version_file();
        if fs::read_to_string(&marker).is_ok_and(|s| marker_outdated(&s, current())) {
            soft("version.txt", fs::write(&marker, current()).map_err(|e| e.to_string()));
        }
    }
    let exe = self_exe().display().to_string();
    let uninstall = format!("\"{exe}\" rollback --yes");
    let vals = [("DisplayName", "REG_SZ", "WinRust"), ("DisplayVersion", "REG_SZ", env!("CARGO_PKG_VERSION")), ("Publisher", "REG_SZ", "Lemxy"), ("DisplayIcon", "REG_SZ", &exe), ("UninstallString", "REG_SZ", &uninstall), ("NoModify", "REG_DWORD", "1"), ("NoRepair", "REG_DWORD", "1")];
    for (name, kind, data) in vals {
        soft(t!("нет записи в «Установленных приложениях»", "no entry in Installed apps", ja: "インストール済みアプリに登録されませんでした", pt: "sem entrada em Aplicativos instalados", zh: "未添加到“已安装的应用”", es: "no hay entrada en Aplicaciones instaladas", de: "kein Eintrag unter „Installierte Apps“", fr: "aucune entrée dans les applications installées", tr: "Yüklü uygulamalar listesinde kayıt yok", tw: "「已安裝的應用程式」中沒有項目"), run("reg", &["add", ARP, "/v", name, "/t", kind, "/d", data, "/f"]));
    }
    if !autoupdate_enabled() {
        let _ = crate::task::set_enabled(TASK, false);
        return Ok(());
    }
    // SYSTEM: writes Program Files without asking. At boot (after 5 min: the network is up) and daily at a random time.
    crate::task::Task { name: TASK, exe: &self_exe(), args: "autoupdate", user: None, highest: true, when: crate::task::When::BootAndDaily }.register()
}
