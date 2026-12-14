#![windows_subsystem = "windows"]
// wintools <notepad|calc|regedit|events|devices|disks|player|notify> [args]
// Small replacements of the Windows accessories, one exe. Nothing of Windows is replaced or hooked.
mod calc;
mod devices;
mod disks;
mod events;
mod gui;
mod notepad;
mod notify;
mod player;
mod regedit;
mod theme;

fn main() {
    let mut args = std::env::args_os().skip(1);
    let tool = args.next().and_then(|a| a.into_string().ok()).unwrap_or_default();
    let rest: Vec<std::ffi::OsString> = args.collect();
    let file = rest.first().map(std::path::PathBuf::from);
    match tool.as_str() {
        "notepad" => notepad::run(file),
        "calc" => calc::run(),
        "regedit" => regedit::run(),
        "events" => events::run(),
        "devices" => devices::run(),
        "disks" => disks::run(),
        "player" => player::run(file),
        "notify" => notify::run(&rest.iter().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>()),
        _ => gui::info(std::ptr::null_mut(), "wintools notepad | calc | regedit | events | devices | disks | player | notify <title> <text>"),
    }
}
