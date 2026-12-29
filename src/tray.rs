//! Tepsi simgeleri. Windows, gördüğü her tepsi simgesini kayıt defterinde
//! saklar; uygulaması o an çalışıp da simgesini `trayhost`'a bildirmeyenler
//! buradan gösterilir.

use std::collections::HashSet;

use windows::core::GUID;

use crate::registry;
use crate::trayhost::Live;

const KEY: &str = "Control Panel\\NotifyIconSettings";

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub path: String,
    /// PNG.
    pub icon: Vec<u8>,
    /// Kullanıcı Windows'ta bu simgeyi çubukta görünür yapmış.
    pub pinned: bool,
}

/// Bardaki tepsi simgesi.
#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    /// Uygulamasıyla doğrudan konuşulabilen.
    Live(Live),
    /// Yalnızca kayıt defterinden bilinen.
    Known(Entry),
}

impl Row {
    pub fn name(&self) -> String {
        match self {
            Row::Known(entry) => entry.name.clone(),
            Row::Live(live) => {
                live.name.lines().next().filter(|t| !t.trim().is_empty()).map_or_else(|| file_name(&live.path), str::to_owned)
            }
        }
    }

    fn path(&self) -> &str {
        match self {
            Row::Known(entry) => &entry.path,
            Row::Live(live) => &live.path,
        }
    }
}

/// Bildirilen simgeler, eksikler kayıt defterinden tamamlanarak. Önce
/// Windows'ta görünür yapılmış olanlar gelir. Sıra programın adına göredir, simge yazısı değişince yerinden oynamaz.
pub fn merge(live: &[Live], known: &[Entry]) -> Vec<Row> {
    let shown = |l: &&Live| !l.hidden && l.pixels.is_some() && !is_windows_own(&l.path.to_lowercase());
    let mut rows: Vec<Row> = live.iter().filter(shown).cloned().map(Row::Live).collect();
    let missing = known.iter().filter(|e| !live.iter().any(|l| l.path.eq_ignore_ascii_case(&e.path)));
    rows.extend(missing.cloned().map(Row::Known));
    let pinned = |path: &str| known.iter().any(|e| e.pinned && e.path.eq_ignore_ascii_case(path));
    rows.sort_by_key(|row| (!pinned(row.path()), file_name(row.path()).to_lowercase()));
    rows
}

/// Yavaş olabilir, arayüz iş parçacığında çağrılmaz.
pub fn read() -> Vec<Entry> {
    let running = running();
    let mut seen = HashSet::new();
    let mut entries = Vec::new();
    for child in registry::children(KEY) {
        let key = format!("{KEY}\\{child}");
        let Some(path) = registry::text(&key, "ExecutablePath").map(|p| full_path(&p)) else { continue };
        let lower = path.to_lowercase();
        if !running.contains(&lower) || is_windows_own(&lower) || !seen.insert(lower) {
            continue;
        }
        let Some(icon) = registry::bytes(&key, "IconSnapshot") else { continue };
        let tip = registry::text(&key, "InitialTooltip").unwrap_or_default();
        let name = tip.lines().next().filter(|t| !t.trim().is_empty()).map_or_else(|| file_name(&path), str::to_owned);
        let pinned = registry::number(&key, "IsPromoted") == Some(1);
        entries.push(Entry { name, path, icon, pinned });
    }
    entries
}

fn file_name(path: &str) -> String {
    let name = path.rsplit('\\').next().unwrap_or(path);
    name.strip_suffix(".exe").unwrap_or(name).to_owned()
}

/// Windows'un kendi simgeleri (ses, ağ) hızlı ayarlarda var.
fn is_windows_own(path: &str) -> bool {
    path.contains("\\windows\\") || path.ends_with("\\mwt.exe")
}

/// Yeniden çalıştırmanın ikinci bir kopya açacağı genel programlar.
pub fn is_host(path: &str) -> bool {
    let name = file_name(&path.to_lowercase());
    ["python", "pythonw", "node", "java", "javaw", "powershell", "pwsh", "cmd", "electron"].contains(&name.as_str())
}

/// Kayıtta yolun başı `{klasör kimliği}` olabilir.
fn full_path(path: &str) -> String {
    let known = path.strip_prefix('{').and_then(|rest| rest.split_once('}')).and_then(|(id, rest)| {
        let folder = crate::recent::known(&GUID::try_from(id).ok()?)?;
        Some(format!("{}{rest}", folder.display()))
    });
    known.unwrap_or_else(|| path.to_owned())
}

/// Çalışan programların küçük harfli yolları.
fn running() -> HashSet<String> {
    let pids = crate::apps::processes().into_keys();
    pids.filter_map(crate::icon::process_path).map(|path| path.to_lowercase()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_folders_are_expanded() {
        // Program Files.
        let path = full_path("{6D809377-6AF0-444B-8957-A3773F02200E}\\A\\b.exe");
        assert!(path.ends_with("\\A\\b.exe") && path.contains(':'), "{path}");
        assert_eq!(full_path("C:\\x.exe"), "C:\\x.exe");
    }

    #[test]
    fn this_test_is_among_the_running_programs() {
        let me = std::env::current_exe().unwrap().to_string_lossy().to_lowercase();
        assert!(running().contains(&me));
    }
}
