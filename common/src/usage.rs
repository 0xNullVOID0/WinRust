//! How often each app was started: `%APPDATA%\topbar-usage.txt`, one "name<TAB>count" line per app, by lower-case name
//! (a shortcut's file name, an Apps folder entry's display name). Start (topbar) and the search card (rs-launcher) both
//! rank apps by it and both count launches into it, so each process rereads the file when the other one changed it,
//! counts on top of what is on disk, and replaces the file in one step.
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::Mutex,
    time::{Duration, Instant, SystemTime},
};

const FILE: &str = "topbar-usage.txt";
/// How long a read is trusted before the file's time is checked again: sorting asks for hundreds of counts in a row.
const RECHECK: Duration = Duration::from_secs(1);

pub fn file() -> PathBuf {
    PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join(FILE)
}

/// The counts in the file's text; lines that do not parse are skipped.
pub fn parse(text: &str) -> HashMap<String, u32> {
    text.lines().filter_map(|l| l.rsplit_once('\t')).filter_map(|(k, n)| Some((k.to_string(), n.trim().parse().ok()?))).collect()
}

/// The file's text for `counts`, sorted by name so it does not change order on every write.
pub fn format(counts: &HashMap<String, u32>) -> String {
    let mut v: Vec<_> = counts.iter().collect();
    v.sort();
    v.into_iter().map(|(k, n)| format!("{k}\t{n}\n")).collect()
}

#[derive(Default)]
struct Cache {
    counts: HashMap<String, u32>,
    modified: Option<SystemTime>, // of the file when it was read
    checked: Option<Instant>,
}

impl Cache {
    fn modified() -> Option<SystemTime> {
        std::fs::metadata(file()).and_then(|m| m.modified()).ok()
    }

    fn reload(&mut self) {
        self.modified = Self::modified();
        self.counts = parse(&std::fs::read_to_string(file()).unwrap_or_default());
        self.checked = Some(Instant::now());
    }

    fn fresh(&mut self) -> &HashMap<String, u32> {
        if self.checked.is_none_or(|t| t.elapsed() >= RECHECK) {
            if self.checked.is_none() || Self::modified() != self.modified {
                self.reload();
            }
            self.checked = Some(Instant::now());
        }
        &self.counts
    }
}

static CACHE: Mutex<Option<Cache>> = Mutex::new(None);

/// Runs `f` on the counts (read again if the file changed since).
pub fn with<R>(f: impl FnOnce(&HashMap<String, u32>) -> R) -> R {
    f(CACHE.lock().unwrap().get_or_insert_with(Cache::default).fresh())
}

/// Launches of the app called `name` (lower case).
pub fn count(name: &str) -> u32 {
    with(|m| m.get(name).copied().unwrap_or(0))
}

/// Counts one launch of the app called `name`: on top of the file as it is now (the other program may have counted
/// since), written to a side file and moved over the old one, so a reader never sees half a file.
pub fn bump(name: &str) {
    let name = name.to_lowercase();
    let mut g = CACHE.lock().unwrap();
    let c = g.get_or_insert_with(Cache::default);
    c.reload();
    *c.counts.entry(name).or_insert(0) += 1;
    let (path, tmp) = (file(), file().with_extension("txt.new"));
    if std::fs::write(&tmp, format(&c.counts)).is_ok() && std::fs::rename(&tmp, &path).is_ok() {
        c.modified = Cache::modified();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_format_round_trip() {
        let m = parse("visual studio code\t12\nbroken line\noutlook\t3\nbad\tx\n");
        assert_eq!(m.len(), 2);
        assert_eq!(m["visual studio code"], 12);
        assert_eq!(format(&m), "outlook\t3\nvisual studio code\t12\n");
        assert_eq!(parse(&format(&m)), m);
    }

    #[test]
    fn a_name_may_contain_tabs_the_count_is_after_the_last() {
        assert_eq!(parse("odd\tname\t4\n")["odd\tname"], 4);
    }
}
