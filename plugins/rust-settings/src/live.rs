//! rust-settings: video wallpapers: the user's own (Videos\WinRust Wallpapers) and the Wallpaper Engine subscriptions in
//! Steam (a new one shows up the next time Settings opens); rs-wallpaper.exe next to this exe plays the choice.

use super::*;
use std::{cell::Cell, path::Path, path::PathBuf};
use winrust_common::live_wallpaper::{Live, displays};

/// Wallpaper Engine's Steam app id.
const APP_ID: &str = "431960";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_NAME: &str = "WinRustWallpaper";
const VOLUMES: [u32; 5] = [0, 25, 50, 75, 100];
const SPEEDS: [u32; 6] = [50, 75, 100, 125, 150, 200];
/// What Media Foundation plays without extra codecs.
const EXTS: [&str; 4] = ["mp4", "m4v", "mov", "wmv"];
pub const FILTER: &str = "Video\0*.mp4;*.m4v;*.mov;*.wmv";

thread_local! { static SCREEN: Cell<usize> = const { Cell::new(0) } } // 0 = every display, n = the n-th

#[derive(Clone)]
pub struct Video {
    pub title: String,
    pub path: String,
    pub preview: Option<PathBuf>,
}

/// The `"path"  "D:\\SteamLibrary"` lines of libraryfolders.vdf.
fn libraries(vdf: &str) -> Vec<String> {
    vdf.lines()
        .filter_map(|l| l.trim().strip_prefix("\"path\"")?.trim().strip_prefix('"')?.strip_suffix('"'))
        .map(|p| p.replace(r"\\", r"\"))
        .collect()
}

/// A Workshop folder that holds a video wallpaper (scenes and web pages need Wallpaper Engine itself).
fn video(dir: &Path) -> Option<Video> {
    use windows::{Data::Json::JsonObject, core::HSTRING};
    let text = std::fs::read_to_string(dir.join("project.json")).ok()?;
    let json = JsonObject::Parse(&HSTRING::from(text.trim_start_matches('\u{feff}'))).ok()?;
    let get = |k: &str| json.GetNamedString(&HSTRING::from(k)).ok().map(|s| s.to_string());
    if !get("type")?.eq_ignore_ascii_case("video") {
        return None;
    }
    // a file name only: the folder is Workshop content, somebody else's data
    let inside = |k: &str| get(k).filter(|n| Path::new(n).file_name().is_some_and(|f| f == n.as_str())).map(|n| dir.join(n)).filter(|p| p.is_file());
    let path = inside("file")?;
    Some(Video { title: get("title").unwrap_or_default(), path: path.to_string_lossy().into_owned(), preview: inside("preview") })
}

pub fn is_video(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| EXTS.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

fn own_dir() -> Option<PathBuf> {
    use windows::Win32::UI::Shell::{FOLDERID_Videos, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Videos, KF_FLAG_DEFAULT, None).ok()?;
        let dir = p.to_string().ok().map(PathBuf::from);
        windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as _));
        Some(dir?.join("WinRust Wallpapers"))
    }
}

/// The videos in the user's own folder, named after their files.
fn own(dir: &Path) -> Vec<Video> {
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file() && is_video(p));
    let mut v: Vec<Video> = files.map(|p| Video { title: p.file_stem().unwrap_or_default().to_string_lossy().into_owned(), path: p.to_string_lossy().into_owned(), preview: Some(p) }).collect();
    v.sort_by_key(|v| v.title.to_lowercase());
    v
}

/// Copies `src` into `dir` (the original may be moved or deleted later). A file already there is reused when it is the
/// same, else the copy gets a number.
fn keep(src: &Path, dir: &Path) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let (stem, ext) = (src.file_stem().unwrap_or_default().to_string_lossy(), src.extension().unwrap_or_default().to_string_lossy());
    let mut n = 1;
    loop {
        let dst = dir.join(if n == 1 { format!("{stem}.{ext}") } else { format!("{stem} ({n}).{ext}") });
        if !dst.exists() {
            // shortcut: copied on the UI thread; wallpaper videos are tens of MB, a progress window when someone adds GBs
            std::fs::copy(src, &dst).inspect_err(|_| { let _ = std::fs::remove_file(&dst); })?;
            return Ok(dst);
        }
        if std::fs::read(&dst)? == std::fs::read(src)? {
            return Ok(dst);
        }
        n += 1;
    }
}

/// Keeps a copy of the user's video and plays it.
pub fn add(src: &Path) -> Result<(), String> {
    if !is_video(src) {
        return Err(t!("Нужно видео: mp4, m4v, mov или wmv", "A video is needed: mp4, m4v, mov or wmv", ja: "動画が必要です: mp4、m4v、mov、wmv", pt: "É preciso um vídeo: mp4, m4v, mov ou wmv", zh: "需要视频文件：mp4、m4v、mov 或 wmv", es: "Se necesita un vídeo: mp4, m4v, mov o wmv", de: "Ein Video wird benötigt: mp4, m4v, mov oder wmv", fr: "Il faut une vidéo : mp4, m4v, mov ou wmv", tr: "Video gerekli: mp4, m4v, mov veya wmv", tw: "需要影片：mp4、m4v、mov 或 wmv", ko: "동영상이 필요합니다: mp4, m4v, mov, wmv").into());
    }
    let dir = own_dir().ok_or_else(|| "Videos?".to_string())?;
    let dst = keep(src, &dir).map_err(|e| e.to_string())?;
    play(Some(&dst.to_string_lossy()))
}

/// The frame Windows shows for a video in a folder.
pub fn thumbnail(path: &Path, size: i32) -> Option<HBITMAP> {
    use windows::Win32::{Foundation::SIZE, UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_THUMBNAILONLY}};
    use windows::core::HSTRING;
    unsafe {
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(path), None).ok()?;
        item.GetImage(SIZE { cx: size, cy: size }, SIIGBF_THUMBNAILONLY).ok().map(|b| b.0 as HBITMAP)
    }
}

fn videos() -> Vec<Video> {
    let mut all = own_dir().map(|d| own(&d)).unwrap_or_default();
    all.extend(workshop());
    all
}

fn workshop() -> Vec<Video> {
    let Some(steam) = sys::string_long(HKEY_CURRENT_USER, r"Software\Valve\Steam", "SteamPath") else { return vec![] };
    let steam = steam.replace('/', r"\");
    let mut libs = libraries(&std::fs::read_to_string(format!(r"{steam}\steamapps\libraryfolders.vdf")).unwrap_or_default());
    libs.push(steam);
    libs.iter_mut().for_each(|l| *l = l.to_lowercase());
    libs.sort();
    libs.dedup();
    let mut v: Vec<Video> = libs.iter().flat_map(|l| std::fs::read_dir(format!(r"{l}\steamapps\workshop\content\{APP_ID}")).into_iter().flatten().flatten()).filter_map(|e| video(&e.path())).collect();
    v.sort_by_key(|v| v.title.to_lowercase());
    v
}

/// The key of the display the rows act on; None = all of them.
fn screen() -> Option<String> {
    displays().into_iter().nth(SCREEN.get().checked_sub(1)?).map(|d| d.key)
}

pub fn chosen(live: &Live, path: &str) -> bool {
    screen().map_or(live.video == path, |m| live.video_for(&m) == Some(path))
}

/// The still picture standing for the video that plays, for the preview box. None = no video.
pub fn shown(live: &Live) -> Option<(Option<PathBuf>, Option<std::time::SystemTime>)> {
    let path = match screen() {
        Some(m) => live.video_for(&m)?,
        None => Some(live.video.as_str()).filter(|v| !v.is_empty()).or_else(|| live.per.iter().map(|(_, v)| v.as_str()).find(|v| !v.is_empty()))?,
    };
    let dir = Path::new(path).parent()?;
    // a video of the user's own has no preview file: the video stands for itself
    let preview = ["preview.jpg", "preview.gif", "preview.png"].iter().map(|n| dir.join(n)).find(|p| p.is_file()).or_else(|| Some(path.into()));
    Some((preview, None))
}

/// Plays `video` on the chosen display (None: stops it), starts the player and keeps it starting at sign-in.
pub fn play(video: Option<&str>) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?.with_file_name("rs-wallpaper.exe");
    if video.is_some() && !exe.is_file() {
        return Err(t!("Нет rs-wallpaper.exe: переустановите «Параметры» через WinRust", "rs-wallpaper.exe is missing: reinstall Settings with WinRust", ja: "rs-wallpaper.exe がありません。WinRust で設定を再インストールしてください", pt: "Falta rs-wallpaper.exe: reinstale as Configurações pelo WinRust", zh: "缺少 rs-wallpaper.exe：请用 WinRust 重新安装“设置”", es: "Falta rs-wallpaper.exe: reinstala Configuración con WinRust", de: "rs-wallpaper.exe fehlt: Einstellungen mit WinRust neu installieren", fr: "rs-wallpaper.exe est absent : réinstallez Paramètres avec WinRust", tr: "rs-wallpaper.exe yok: Ayarlar’ı WinRust ile yeniden kurun", tw: "缺少 rs-wallpaper.exe：請用 WinRust 重新安裝「設定」", ko: "rs-wallpaper.exe가 없습니다. WinRust로 설정을 다시 설치하세요").into());
    }
    let mut live = Live::load();
    live.set_video(screen().as_deref(), video.unwrap_or_default());
    live.save().map_err(|e| e.to_string())?;
    let run = if live.active() { format!("\"{}\"", exe.display()) } else { String::new() };
    sys::set_hkcu_string(RUN, RUN_NAME, &run);
    if video.is_some() {
        // a second copy exits at once: the running one follows the file
        winrust_common::launch::executable_args(&exe, &[]);
    }
    Ok(())
}

fn after(steps: &[u32], now: u32) -> u32 {
    steps.iter().copied().find(|&s| s > now).unwrap_or(steps[0])
}

pub(super) fn change(op: Op) {
    if matches!(op, Op::LiveScreen) {
        SCREEN.set((SCREEN.get() + 1) % (displays().len() + 1));
        return;
    }
    let mut live = Live::load();
    match op {
        Op::LiveVolume => live.volume = after(&VOLUMES, live.volume),
        Op::LiveSpeed => live.speed = after(&SPEEDS, live.speed),
        Op::LiveFit => live.fit = !live.fit,
        Op::LivePause => live.pause = !live.pause,
        _ => return,
    }
    let _ = live.save();
}

fn screen_text() -> String {
    match SCREEN.get() {
        0 => t!("Все", "All", ja: "すべて", pt: "Todas", zh: "全部", es: "Todas", de: "Alle", fr: "Tous", tr: "Tümü", tw: "全部", ko: "모두").into(),
        n => n.to_string(),
    }
}
fn volume_text() -> String { format!("{}%", Live::load().volume) }
fn speed_text() -> String { format!("{}%", Live::load().speed) }
fn fit_text() -> String {
    if Live::load().fit {
        t!("Целиком", "Fit", ja: "全体を表示", pt: "Ajustar", zh: "适应", es: "Ajustar", de: "Anpassen", fr: "Ajuster", tr: "Sığdır", tw: "符合", ko: "맞춤").into()
    } else {
        t!("Заполнение", "Fill", ja: "画面に合わせる", pt: "Preencher", zh: "填充", es: "Rellenar", de: "Ausfüllen", fr: "Remplir", tr: "Doldur", tw: "填滿", ko: "채우기").into()
    }
}
fn pause_on() -> Option<bool> { Some(Live::load().pause) }

/// The end of the Personalization page.
pub(super) fn rows() -> Vec<Row> {
    let mut rows = vec![
        Row::Header(t!("Живые обои", "Live wallpapers", ja: "ライブ壁紙", pt: "Planos de fundo animados", zh: "动态壁纸", es: "Fondos animados", de: "Live-Hintergründe", fr: "Fonds animés", tr: "Canlı duvar kâğıtları", tw: "動態桌布", ko: "라이브 배경 화면").into()),
        Row::Item(t!("Добавить видео…", "Add a video…", ja: "動画を追加…", pt: "Adicionar vídeo…", zh: "添加视频…", es: "Añadir un vídeo…", de: "Video hinzufügen …", fr: "Ajouter une vidéo…", tr: "Video ekle…", tw: "新增影片…", ko: "동영상 추가…").into(), String::new(), Cmd::AddVideo),
    ];
    let videos = videos();
    if videos.is_empty() {
        rows.push(Row::Info(t!("Видео", "Videos", ja: "動画", pt: "Vídeos", zh: "视频", es: "Vídeos", de: "Videos", fr: "Vidéos", tr: "Videolar", tw: "影片", ko: "동영상").into(), t!("пока нет", "none yet", ja: "まだありません", pt: "nenhum ainda", zh: "暂无", es: "todavía ninguno", de: "noch keine", fr: "aucune pour l’instant", tr: "henüz yok", tw: "尚無", ko: "아직 없음").into()));
        return rows;
    }
    if displays().len() > 1 {
        rows.push(Row::Cycle(t!("Экран", "Display", ja: "ディスプレイ", pt: "Tela", zh: "显示器", es: "Pantalla", de: "Bildschirm", fr: "Écran", tr: "Ekran", tw: "顯示器", ko: "디스플레이").into(), screen_text, Op::LiveScreen));
    }
    rows.extend([
        Row::Cycle(t!("Громкость", "Volume", ja: "音量", pt: "Volume", zh: "音量", es: "Volumen", de: "Lautstärke", tr: "Ses düzeyi", tw: "音量", ko: "볼륨").into(), volume_text, Op::LiveVolume),
        Row::Cycle(t!("Скорость", "Speed", ja: "速度", pt: "Velocidade", zh: "速度", es: "Velocidad", de: "Geschwindigkeit", fr: "Vitesse", tr: "Hız", tw: "速度", ko: "속도").into(), speed_text, Op::LiveSpeed),
        Row::Cycle(t!("Размещение", "Placement", ja: "表示方法", pt: "Ajuste", zh: "契合度", es: "Ajuste", de: "Anpassung", fr: "Ajustement", tr: "Yerleşim", tw: "顯示方式", ko: "맞춤 방식").into(), fit_text, Op::LiveFit),
        Row::Switch(t!("Пауза в играх и на весь экран", "Pause in games and fullscreen", ja: "ゲームと全画面表示中は一時停止", pt: "Pausar em jogos e tela cheia", zh: "游戏和全屏时暂停", es: "Pausar en juegos y pantalla completa", de: "Bei Spielen und Vollbild anhalten", fr: "Pause en jeu et en plein écran", tr: "Oyunlarda ve tam ekranda duraklat", tw: "遊戲與全螢幕時暫停", ko: "게임 및 전체 화면에서 일시 중지").into(), pause_on, Op::LivePause),
        Row::Item(t!("Выключить живые обои", "Turn live wallpaper off", ja: "ライブ壁紙をオフにする", pt: "Desativar plano de fundo animado", zh: "关闭动态壁纸", es: "Desactivar el fondo animado", de: "Live-Hintergrund ausschalten", fr: "Désactiver le fond animé", tr: "Canlı duvar kâğıdını kapat", tw: "關閉動態桌布", ko: "라이브 배경 화면 끄기").into(), String::new(), Cmd::LiveOff),
    ]);
    rows.extend(videos.into_iter().map(|v| Row::Item(v.title.clone(), String::new(), Cmd::Video(v))));
    rows
}

#[cfg(test)]
mod tests {
    #[test]
    fn steam_libraries_are_read() {
        let vdf = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\Games\\\\Steam\"\n\t\t\"label\"\t\t\"\"\n\t}\n}\n";
        assert_eq!(super::libraries(vdf), [r"D:\Games\Steam"]);
    }

    #[test]
    fn a_click_goes_to_the_next_step_and_around() {
        assert_eq!(super::after(&super::SPEEDS, 100), 125);
        assert_eq!(super::after(&super::SPEEDS, 200), 50);
        assert_eq!(super::after(&super::VOLUMES, 30), 50);
    }

    #[test]
    fn own_videos_are_kept_once_and_listed_by_name() {
        let base = std::env::temp_dir().join(format!("winrust-own-{}", std::process::id()));
        let (from, to) = (base.join("from"), base.join("to"));
        std::fs::create_dir_all(&from).unwrap();
        std::fs::write(from.join("Rain.MP4"), b"a").unwrap();
        let first = super::keep(&from.join("Rain.MP4"), &to).unwrap();
        assert_eq!(super::keep(&from.join("Rain.MP4"), &to).unwrap(), first); // the same file: no second copy
        std::fs::write(from.join("Rain.MP4"), b"b").unwrap();
        assert!(super::keep(&from.join("Rain.MP4"), &to).unwrap().ends_with("Rain (2).MP4"));
        std::fs::write(to.join("note.txt"), b"x").unwrap();
        assert_eq!(super::own(&to).iter().map(|v| v.title.as_str()).collect::<Vec<_>>(), ["Rain", "Rain (2)"]);
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn only_video_projects_with_a_file_inside_the_folder() {
        let dir = std::env::temp_dir().join(format!("winrust-we-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.mp4"), b"x").unwrap();
        let project = |t: &str, f: &str| std::fs::write(dir.join("project.json"), format!(r#"{{"general":{{"properties":{{"type":"color"}}}},"type":"{t}","file":"{f}","title":"T"}}"#)).unwrap();
        project("Video", "a.mp4");
        assert_eq!(super::video(&dir).unwrap().title, "T");
        project("scene", "a.mp4");
        assert!(super::video(&dir).is_none());
        project("video", "..\\\\a.mp4");
        assert!(super::video(&dir).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }
}
