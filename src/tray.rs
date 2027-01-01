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

    pub fn path(&self) -> &str {
        match self {
            Row::Known(entry) => &entry.path,
            Row::Live(live) => &live.path,
        }
    }
}

/// Bildirilen simgeler, eksikler kayıt defterinden tamamlanarak. Önce
/// Windows'ta görünür yapılmış olanlar gelir. Sıra programın adına göredir, simge yazısı değişince yerinden oynamaz.
pub fn merge(live: &[Live], known: &[Entry]) -> Vec<Row> {
    let shown = |l: &&Live| !l.hidden && l.pixels.is_some() && !is_ours(&l.path, &l.guid, &l.name);
    let mut rows: Vec<Row> = live.iter().filter(shown).cloned().map(Row::Live).collect();
    let missing = known.iter().filter(|e| !live.iter().any(|l| same(&l.path, &e.path)));
    rows.extend(missing.cloned().map(Row::Known));
    let pinned = |path: &str| known.iter().any(|e| e.pinned && same(path, &e.path));
    rows.sort_by_key(|row| (!pinned(row.path()), file_name(row.path()).to_lowercase()));
    rows
}

/// Barda duranları listenin başına alır, `bar`daki sırayla. Kaç tane oldukları döner.
pub fn split(rows: &mut [Row], bar: &[String]) -> usize {
    let place = |row: &Row| bar.iter().position(|p| p.eq_ignore_ascii_case(row.path()));
    rows.sort_by_key(|row| place(row).unwrap_or(bar.len()));
    rows.iter().filter(|row| place(row).is_some()).count()
}

/// Çalışıp da simgesini bize bildirmemiş programların küçük harfli yolları.
pub fn silent(live: &[Live], known: &[Entry]) -> Vec<String> {
    known.iter().filter(|e| !live.iter().any(|l| same(&l.path, &e.path))).map(|e| e.path.to_lowercase()).collect()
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
        let here = running.contains(&lower) || lower.rsplit('\\').next().is_some_and(|name| running.contains(name));
        // Explorer hep açıktır, simgesinin o an durup durmadığı buradan anlaşılmaz.
        if !here || lower.ends_with("\\explorer.exe") || lower.ends_with("\\solis.exe") || !seen.insert(lower) {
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
    match name.len().checked_sub(4).and_then(|at| name.split_at_checked(at)) {
        Some((bare, end)) if end.eq_ignore_ascii_case(".exe") => bare.to_owned(),
        _ => name.to_owned(),
    }
}

/// Explorer'ın ses, ağ, güç ve bildirim simgelerinin kimlikleri `7820AE73` ile
/// `7820AE76` arasında başlar; hepsi hızlı ayarlarda var.
const IN_QUICK_PANEL: std::ops::RangeInclusive<u32> = 0x7820_AE73..=0x7820_AE76;

/// Solis'te zaten karşılığı olan simge. Explorer'ın adsız simgeleri de sayılır;
/// USB çıkarma gibi geri kalanlar gösterilir.
fn is_ours(path: &str, guid: &[u8; 16], name: &str) -> bool {
    let program = file_name(path).to_lowercase();
    let kind = u32::from_le_bytes([guid[0], guid[1], guid[2], guid[3]]);
    program == "solis" || program == "explorer" && (IN_QUICK_PANEL.contains(&kind) || name.trim().is_empty())
}

/// Aynı program mı? Yolu okunamayanın yalnızca dosya adı bilinir.
fn same(a: &str, b: &str) -> bool {
    let bare = |path: &str| !path.is_empty() && !path.contains('\\');
    a.eq_ignore_ascii_case(b) || (bare(a) || bare(b)) && file_name(a).eq_ignore_ascii_case(&file_name(b))
}

/// Programın yolu. NVIDIA'nınki gibi sistemin çalıştırdıkları yolunu vermez,
/// onların dosya adı döner.
pub fn path_of(pid: u32) -> String {
    crate::icon::process_path(pid).or_else(|| Some(crate::apps::processes().remove(&pid)?.1)).unwrap_or_default()
}

/// Yeniden çalıştırınca penceresi açılmayan, Windows'la gelen program. Yolunu
/// vermeyenleri de sistem çalıştırır, onlar da buradan açılıp kapatılamaz.
pub fn is_part_of_windows(path: &str) -> bool {
    path.to_lowercase().contains("\\windows\\") || !path.is_empty() && !path.contains('\\')
}

/// Yeniden çalıştırmanın ikinci bir kopya açacağı genel programlar.
pub fn is_host(path: &str) -> bool {
    let name = file_name(&path.to_lowercase());
    ["python", "pythonw", "node", "java", "javaw", "powershell", "pwsh", "cmd", "electron", "msedgewebview2", "mmc", "rundll32", "wscript", "mshta"].contains(&name.as_str())
}

/// Kayıtta yolun başı `{klasör kimliği}` olabilir.
fn full_path(path: &str) -> String {
    let known = path.strip_prefix('{').and_then(|rest| rest.split_once('}')).and_then(|(id, rest)| {
        let folder = crate::recent::known(&GUID::try_from(id).ok()?)?;
        Some(format!("{}{rest}", folder.display()))
    });
    known.unwrap_or_else(|| path.to_owned())
}

/// Çalışan programların küçük harfli yolları; yolunu vermeyenlerin dosya adı.
fn running() -> HashSet<String> {
    let programs = crate::apps::processes().into_iter();
    programs.map(|(pid, (_, name))| crate::icon::process_path(pid).unwrap_or(name).to_lowercase()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_on_the_bar_come_first_in_the_chosen_order() {
        let row = |path: &str| Row::Known(Entry { name: path.into(), path: path.into(), icon: Vec::new(), pinned: false });
        let mut rows = vec![row("a"), row("b"), row("c"), row("d")];
        assert_eq!(split(&mut rows, &["C".into(), "gone".into(), "a".into()]), 2);
        assert_eq!(rows.iter().map(Row::path).collect::<Vec<_>>(), ["c", "a", "b", "d"]);
    }

    #[test]
    fn known_folders_are_expanded() {
        // Program Files.
        let path = full_path("{6D809377-6AF0-444B-8957-A3773F02200E}\\A\\b.exe");
        assert!(path.ends_with("\\A\\b.exe") && path.contains(':'), "{path}");
        assert_eq!(full_path("C:\\x.exe"), "C:\\x.exe");
    }

    fn entry(name: &str, path: &str) -> Entry {
        Entry { name: name.into(), path: path.into(), icon: vec![], pinned: false }
    }

    #[test]
    fn only_what_the_quick_panel_has_is_left_out() {
        let guid = |start: u32| {
            let mut guid = [0; 16];
            guid[..4].copy_from_slice(&start.to_le_bytes());
            guid
        };
        let explorer = "C:\\Windows\\explorer.exe";
        assert!(is_ours(explorer, &guid(0x7820AE73), "Hoparlör") && is_ours(explorer, &guid(0x7820AE74), "Ağ"));
        assert!(!is_ours(explorer, &guid(0x7820AE78), "Donanımı güvenle kaldır"));
        assert!(is_ours(explorer, &guid(0), " "));
        assert!(!is_ours("C:\\Windows\\System32\\SecurityHealthSystray.exe", &guid(0xBA82E2DC), ""));
        assert!(is_ours("D:\\solis.exe", &guid(0), "Solis"));
    }

    #[test]
    fn a_program_that_hides_its_path_is_known_by_its_name() {
        let nvidia = "C:\\Windows\\System32\\DriverStore\\NVDisplay.Container.exe";
        assert!(same("NVDisplay.Container.exe", nvidia) && same(nvidia, &nvidia.to_uppercase()));
        assert!(!same("C:\\a\\x.exe", "C:\\b\\x.exe") && !same("", nvidia));
        let rows = merge(&[], &[entry("NVIDIA Ayarları", nvidia)]);
        assert_eq!(rows.iter().map(Row::name).collect::<Vec<_>>(), ["NVIDIA Ayarları"]);
    }

    #[test]
    fn this_test_is_among_the_running_programs() {
        let me = std::env::current_exe().unwrap().to_string_lossy().to_lowercase();
        assert!(running().contains(&me));
    }
}
