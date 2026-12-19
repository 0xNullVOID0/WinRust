//! topbar: the power button, its menus and the keys in front of the pins.
//! (split out of main.rs; shares its items through `super::*`).

use super::*;

pub(super) fn power_off_marker() -> PathBuf {
    appdata_file("topbar-no-power.txt")
}

/// The buttons of the pill; none when switched off in the bar's settings (#208), and the pill takes no room then.
pub(super) fn power_keys() -> &'static [i32] {
    match (opt(Opt::Keyboard) != 0, power_shown()) {
        (true, true) => &[KEYB, POW_R, POW_S],
        (true, false) => &[KEYB],
        (false, true) => &[POW_R, POW_S],
        (false, false) => &[],
    }
}

pub(crate) fn power_shown() -> bool {
    !power_off_marker().exists()
}

pub(crate) fn set_power_shown(on: bool) {
    let _ = if on { std::fs::remove_file(power_off_marker()) } else { std::fs::write(power_off_marker(), "1") };
}

/// The question that comes before a power action; `p` is the Start flyout's power index: 0 lock, 1 sleep, 2 restart,
/// 3 shut down, 4 hibernate.
pub(crate) fn power_question(p: u8) -> &'static str {
    match p {
        0 => t!("Заблокировать компьютер?", "Lock the computer?", ja: "コンピューターをロックしますか?", pt: "Bloquear o computador?", zh: "要锁定计算机吗？", es: "¿Bloquear el equipo?", de: "Computer sperren?", fr: "Verrouiller l’ordinateur ?", tr: "Bilgisayar kilitlensin mi?", tw: "要鎖定電腦嗎？"),
        1 => t!("Перевести компьютер в спящий режим?", "Put the computer to sleep?", ja: "コンピューターをスリープにしますか?", pt: "Suspender o computador?", zh: "要让计算机睡眠吗？", es: "¿Suspender el equipo?", de: "Computer in den Energiesparmodus versetzen?", fr: "Mettre l’ordinateur en veille ?", tr: "Bilgisayar uyku moduna alınsın mı?", tw: "要讓電腦進入睡眠嗎？"),
        2 => t!("Перезагрузить компьютер?", "Restart the computer?", ja: "コンピューターを再起動しますか?", pt: "Reiniciar o computador?", zh: "要重启计算机吗？", es: "¿Reiniciar el equipo?", de: "Computer neu starten?", fr: "Redémarrer l’ordinateur ?", tr: "Bilgisayar yeniden başlatılsın mı?", tw: "要重新啟動電腦嗎？"),
        3 => t!("Выключить компьютер?", "Shut down the computer?", ja: "コンピューターをシャットダウンしますか?", pt: "Desligar o computador?", zh: "要关闭计算机吗？", es: "¿Apagar el equipo?", de: "Computer herunterfahren?", fr: "Arrêter l’ordinateur ?", tr: "Bilgisayar kapatılsın mı?", tw: "要關閉電腦嗎？"),
        _ => t!("Перевести компьютер в режим гибернации?", "Hibernate the computer?", ja: "コンピューターを休止状態にしますか?", pt: "Hibernar o computador?", zh: "要让计算机休眠吗？", es: "¿Hibernar el equipo?", de: "Computer in den Ruhezustand versetzen?", fr: "Mettre l’ordinateur en veille prolongée ?", tr: "Bilgisayar hazırda bekletilsin mi?", tw: "要讓電腦休眠嗎？"),
    }
}

/// The question as a Yes / No box on top of everything: for the ways to the power actions that have no question of their
/// own (Win+X and its letter keys, the right-click menus of Restart and Sleep).
pub(crate) unsafe fn ask_power(p: u8) -> bool {
    MessageBoxW(BAR.load(Relaxed) as HWND, wide(power_question(p)).as_ptr(), wide("WinRust").as_ptr(), MB_YESNO | MB_ICONQUESTION | MB_TOPMOST | MB_SETFOREGROUND) == IDYES
}

/// Restart or shut down after a confirmation, so a stray click does not end the session.
pub(super) unsafe fn power_click(key: i32) {
    let (q, arg) = if key == POW_R {
        (t!("Перезагрузить компьютер?", "Restart the computer?", ja: "コンピューターを再起動しますか?", pt: "Reiniciar o computador?", zh: "要重启计算机吗？", es: "¿Reiniciar el equipo?", de: "Computer neu starten?", fr: "Redémarrer l’ordinateur ?", tr: "Bilgisayar yeniden başlatılsın mı?", tw: "要重新啟動電腦嗎？"), "/r")
    } else {
        (t!("Выключить компьютер?", "Shut down the computer?", ja: "コンピューターをシャットダウンしますか?", pt: "Desligar o computador?", zh: "要关闭计算机吗？", es: "¿Apagar el equipo?", de: "Computer herunterfahren?", fr: "Arrêter l’ordinateur ?", tr: "Bilgisayar kapatılsın mı?", tw: "要關閉電腦嗎？"), "/s")
    };
    if MessageBoxW(BAR.load(Relaxed) as HWND, wide(q).as_ptr(), wide("WinRust").as_ptr(), MB_YESNO | MB_ICONQUESTION | MB_TOPMOST | MB_SETFOREGROUND) == IDYES {
        let _ = Command::new("shutdown.exe").args([arg, "/t", "0"]).creation_flags(NO_WINDOW).spawn();
    }
}

/// Right click on Restart (#270): Windows' own startup options hold Safe Mode (three kinds) and "disable driver signature
/// enforcement" for one boot, so nothing in the boot configuration has to be changed and put back.
pub(crate) unsafe fn restart_menu(x: i32) {
    let items = vec![
        fly::MItem::new(t!("Особые варианты загрузки", "Advanced startup", ja: "起動オプション", pt: "Inicialização avançada", zh: "高级启动", es: "Inicio avanzado", de: "Erweiterter Start", fr: "Démarrage avancé", tr: "Gelişmiş başlangıç", tw: "進階啟動")),
        fly::MItem::new(t!("Настройки UEFI (BIOS)", "UEFI (BIOS) settings", ja: "UEFI (BIOS) 設定", pt: "Configurações UEFI (BIOS)", zh: "UEFI (BIOS) 设置", es: "Configuración de UEFI (BIOS)", de: "UEFI-/BIOS-Einstellungen", fr: "Paramètres UEFI (BIOS)", tr: "UEFI (BIOS) ayarları", tw: "UEFI (BIOS) 設定")),
    ];
    let sub = t!("Безопасный режим, отключение проверки драйверов", "Safe Mode, driver signature off", ja: "セーフ モード、ドライバー署名の無効化", pt: "Modo de segurança, assinatura de drivers", zh: "安全模式、禁用驱动签名", es: "Modo seguro, sin firma de controladores", de: "Abgesicherter Modus, Treibersignatur aus", fr: "Mode sans échec, signature des pilotes désactivée", tr: "Güvenli Mod, sürücü imzası kapalı", tw: "安全模式，停用驅動程式簽章");
    fly::menu(x, Some((null_mut(), "\u{E777}", t!("Перезагрузить в…", "Restart to…", ja: "再起動先…", pt: "Reiniciar em…", zh: "重启到…", es: "Reiniciar en…", de: "Neu starten in …", fr: "Redémarrer vers…", tr: "Şununla yeniden başlat…", tw: "重新啟動至…").to_string(), sub.to_string())), items, |i| {
        if !ask_power(2) {
            return; // both entries restart the PC
        }
        let args: &[&str] = if i == 0 { &["/r", "/o", "/t", "0"] } else { &["/r", "/fw", "/t", "0"] };
        let ok = Command::new("shutdown.exe").args(args).creation_flags(NO_WINDOW).status().is_ok_and(|s| s.success());
        if !ok {
            let t = t!("Windows отказала в такой перезагрузке (нужны UEFI и права администратора)", "Windows refused this restart (it needs UEFI and administrator rights)", ja: "この再起動は拒否されました (UEFI と管理者権限が必要です)", pt: "O Windows recusou (precisa de UEFI e direitos de administrador)", zh: "Windows 拒绝了此重启（需要 UEFI 和管理员权限）", es: "Windows rechazó este reinicio (necesita UEFI y permisos de administrador)", de: "Windows hat diesen Neustart verweigert (UEFI und Administratorrechte sind nötig)", fr: "Windows a refusé ce redémarrage (UEFI et des droits d’administrateur sont nécessaires)", tr: "Windows yeniden başlatmayı reddetti (UEFI ve yönetici izni gerekiyor)", tw: "Windows 拒絕此重新啟動（需要 UEFI 與系統管理員權限）");
            MessageBoxW(BAR.load(Relaxed) as HWND, wide(t).as_ptr(), wide("WinRust").as_ptr(), MB_ICONWARNING | MB_TOPMOST | MB_SETFOREGROUND);
        }
    });
}

/// Right-click on Start's Sleep button: Hibernate, when Windows has it switched on (#509; also in Win+X).
pub(crate) unsafe fn sleep_menu(x: i32) {
    if !winrust_common::power::can_hibernate() {
        return;
    }
    let items = vec![fly::MItem::new(t!("Гибернация", "Hibernate", ja: "休止状態", pt: "Hibernar", zh: "休眠", es: "Hibernar", de: "Ruhezustand", fr: "Mettre en veille prolongée", tr: "Hazırda beklet", tw: "休眠"))];
    fly::menu(x, None, items, |_| {
        if ask_power(4) {
            let _ = Command::new("shutdown").arg("/h").creation_flags(NO_WINDOW).spawn();
        }
    });
}

/// "Close the bar" (#302): under rs-shell the bar came straight back, and without Explorer there was no taskbar to go back to.
pub(crate) fn close_bar() {
    thread::spawn(|| unsafe {
        use winrust_common::{proc, settings};
        let with = |exe: &str, arg: &str| proc::pids(exe).into_iter().filter(|&p| proc::cmdline(p).is_some_and(|c| c.contains(arg))).collect::<Vec<_>>();
        with("rs-shell.exe", "--overlay").into_iter().for_each(proc::kill); // it restarts a missing bar
        if find_other("Shell_TrayWnd").is_null() {
            with("rust-explorer.exe", "--desktop").into_iter().for_each(proc::kill); // Explorer does not become the shell next to it
            settings::mark_autostart_done();
            let _ = proc::start_shell_explorer();
            for _ in 0..100 {
                if !find_other("Shell_TrayWnd").is_null() {
                    break;
                }
                thread::sleep(std::time::Duration::from_millis(100));
            }
        }
        PostMessageW(BAR.load(Relaxed) as HWND, WM_CLOSE, 0, 0);
    });
}

/// Draws the power buttons; `cell(start, len)` is the button's rectangle along the bar.
pub(super) unsafe fn paint_power(dc: HDC, l: &Layout, hot: i32, f_glyph: HFONT, cell: impl Fn(i32, i32) -> RECT) {
    let pill = cell(l.power.0, l.power.1 - l.power.0);
    fill(dc, pill, mix(pal().bg, pal().hover, 0.6), sc(8));
    SelectObject(dc, f_glyph);
    for (i, &k) in power_keys().iter().enumerate() {
        let rc = cell(l.power.0 + i as i32 * sc(32), sc(32));
        glow(dc, k, hot == k, rc, mix(pal().bg, pal().hover, 0.6), mix(pal().hover, pal().accent, 0.35), sc(8));
        text(dc, match k { POW_R => "\u{E777}", POW_S => "\u{E7E8}", _ => "\u{E765}" }, rc, pal().text, DT_CENTER);
    }
}

/// The buttons that share the row with Start and the apps, without the hidden ones (#277).
pub(super) fn lead_keys() -> &'static [i32] {
    if mac_dock() {
        return &[]; // shortcut: no Recycle Bin button in the Oxid dock either, it needs a tile of its own there
    }
    // the wide search field takes four slots (#228)
    let search = match opt(Opt::NoSearch) {
        0 if opt(Opt::SearchPill) != 0 && !vert() => 4,
        0 => 1,
        _ => 0,
    };
    lead_row(search, opt(Opt::NoTaskView) == 0, opt(Opt::RecycleBin) != 0)
}

fn lead_row(search: usize, taskview: bool, trash: bool) -> &'static [i32] {
    const ALL: [i32; 6] = [SEARCH, SEARCH, SEARCH, SEARCH, TASKVIEW, TRASH];
    match (taskview, trash) {
        (true, true) => &ALL[4 - search..],
        (true, false) => &ALL[4 - search..5],
        (false, false) => &ALL[..search],
        (false, true) => [&[TRASH][..], &[SEARCH, TRASH], &[], &[], &[SEARCH, SEARCH, SEARCH, SEARCH, TRASH]][search],
    }
}

/// The gear, search and Task View; `cell(start, len)` is a button's rectangle along the bar.
pub(super) unsafe fn paint_lead(dc: HDC, l: &Layout, hot: i32, f_glyph: HFONT, cell: impl Fn(i32, i32) -> RECT) {
    SelectObject(dc, f_glyph);
    let all = [
        (GEAR, (opt(Opt::NoGear) == 0).then_some(l.gear_x), sc(GEAR_X.1), "\u{E713}"),
        (SEARCH, l.lead_pos(SEARCH), l.bw, "\u{E721}"),
        (TASKVIEW, l.lead_pos(TASKVIEW), l.bw, "\u{E7C4}"),
        (TRASH, l.lead_pos(TRASH), l.bw, "\u{E74D}"),
    ];
    for (k, at, len, glyph) in all {
        let Some(at) = at else { continue };
        let slots = lead_keys().iter().filter(|&&x| x == k).count() as i32;
        if slots > 1 {
            let rc = cell(at, slots * (l.bw + l.gap) - l.gap);
            glow(dc, k, hot == k, rc, mix(pal().bg, pal().hover, 0.7), pal().hover, sc(16));
            text(dc, glyph, RECT { right: rc.left + sc(36), ..rc }, pal().dim, DT_CENTER);
            SelectObject(dc, bar_fonts()[0]);
            let at = RECT { left: rc.left + sc(38), right: rc.right - sc(8), ..rc };
            match fly::typed().filter(|q| !q.is_empty()) {
                Some(q) => text(dc, &pill_text(&q), at, pal().text, DT_LEFT),
                None => text(dc, t!("Поиск", "Search", ja: "検索", pt: "Pesquisar", zh: "搜索", es: "Buscar", de: "Suche", fr: "Recherche", tr: "Ara", tw: "搜尋", ko: "검색"), at, pal().dim, DT_LEFT),
            }
            SelectObject(dc, f_glyph);
            continue;
        }
        let rc = cell(at, len);
        glow(dc, k, hot == k, rc, pal().bg, pal().hover, sc(8));
        text(dc, glyph, rc, if hot == k { pal().text } else { mix(pal().dim, pal().text, 0.5) }, DT_CENTER);
    }
}

#[cfg(test)]
mod tests {
    use super::power_question;

    #[test]
    fn every_power_action_has_its_own_question() {
        let qs: Vec<&str> = (0..=4).map(power_question).collect();
        assert!(qs.iter().all(|q| q.ends_with('?') || q.ends_with('？') || q.ends_with(" ?")), "{qs:?}");
        for (i, a) in qs.iter().enumerate() {
            assert!(qs.iter().skip(i + 1).all(|b| a != b), "two actions share a question: {qs:?}");
        }
    }
}
