//! Uptime Kuma: adresi ve API anahtarı Windows'un kasasında durur, monitörlerin
//! hali `/metrics` sayfasından okunur.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

use crate::http::Call;
use crate::lang::tr;
use crate::vault;

const KEY: &str = "kuma";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Monitor {
    pub name: String,
    /// Bekleyende son görülen hali.
    pub up: bool,
    /// Eskiden görülmüş, son cevapta yok.
    pub waiting: bool,
    /// Kuma'daki numarası; kendi sayfası bununla açılır.
    pub id: Option<u32>,
}

/// Kuma yeniden başlayınca `/metrics` yalnızca o günden beri bakılan monitörleri
/// verir; ötekiler unutulmasın diye dosyada tutulur.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Memory {
    address: String,
    seen: BTreeMap<String, Seen>,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
struct Seen {
    #[serde(default)]
    id: Option<u32>,
    up: bool,
    /// Son görüldüğü an, Unix saniyesi.
    at: u64,
}

/// Haftada bir bakılan monitör de geri dönebilsin.
const KEPT: u64 = 8 * 24 * 60 * 60;

/// Dosyayı hem okuyan iş parçacığı hem arayüz yazar.
static FILE: Mutex<()> = Mutex::new(());

fn path() -> Option<PathBuf> {
    Some(crate::config::dir().ok()?.join("kuma.toml"))
}

fn with_memory<T>(change: impl FnOnce(&mut Memory) -> T) -> T {
    let _turn = FILE.lock().unwrap_or_else(|e| e.into_inner());
    let path = path();
    let mut memory: Memory = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| toml::from_str(&t).ok()).unwrap_or_default();
    let out = change(&mut memory);
    if let Some(path) = path {
        crate::config::save_toml(&path, &memory, "Uptime Kuma monitörleri");
    }
    out
}

impl Memory {
    /// Cevaptaki monitörleri hatırlar, eksik kalanları ekler.
    fn merge(&mut self, address: &str, mut live: Vec<Monitor>, now: u64) -> Vec<Monitor> {
        if self.address != address {
            *self = Memory { address: address.to_owned(), ..Default::default() };
        }
        for monitor in &live {
            self.seen.insert(monitor.name.clone(), Seen { id: monitor.id, up: monitor.up, at: now });
        }
        self.seen.retain(|_, seen| now.saturating_sub(seen.at) <= KEPT);
        let missing: Vec<Monitor> = self.seen.iter().filter(|(name, _)| !live.iter().any(|m| m.name == **name)).map(|(name, seen)| Monitor { name: name.clone(), up: seen.up, waiting: true, id: seen.id }).collect();
        live.extend(missing);
        sort(&mut live);
        live
    }
}

/// Kapalılar, sonra bekleyenler, sonra açıklar.
fn sort(monitors: &mut [Monitor]) {
    monitors.sort_by_key(|m| (m.up, !m.waiting, m.name.to_lowercase()));
}

/// Kuma'dan silinmiş monitör sekiz gün beklemeden unutulur. Duruyorsa bir
/// sonraki bakışında geri gelir.
pub fn remove(name: &str) {
    with_memory(|memory| {
        memory.seen.remove(name);
    });
}

#[derive(Debug, PartialEq, Eq)]
pub struct Server {
    pub plain: bool,
    pub host: String,
    pub port: u16,
    /// Alt yolda duran sunucular için, sondaki eğik çizgi olmadan.
    pub base: String,
}

/// Uptime Kuma'nın kendi simgesi, bir kez açılır.
pub fn logo() -> Image {
    thread_local!(static LOGO: Image = decode(include_bytes!("../ui/art/uptime-kuma.png")));
    LOGO.with(Clone::clone)
}

fn decode(png: &[u8]) -> Image {
    // Barda küçücük durur; büyük halinden doğrudan küçültülünce kenarları bozulur.
    let Ok(logo) = image::load_from_memory(png) else { return Image::default() };
    let logo = logo.resize(96, 96, image::imageops::FilterType::Lanczos3).into_rgba8();
    Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(logo.as_raw(), logo.width(), logo.height()))
}

/// `http://sunucu:3001` gibi. Şema yazılmadıysa, kapı numarası varsa HTTP sayılır.
pub fn server(address: &str) -> Option<Server> {
    let address = address.trim();
    let (scheme, rest) = match address.split_once("://") {
        Some((scheme, rest)) => (Some(scheme.to_ascii_lowercase()), rest),
        None => (None, address),
    };
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (host, Some(port.parse::<u16>().ok()?)),
        None => (authority, None),
    };
    let plain = match scheme.as_deref() {
        Some("http") => true,
        Some("https") => false,
        Some(_) => return None,
        None => port.is_some(),
    };
    if host.is_empty() || host.contains(char::is_whitespace) || host.contains('@') {
        return None;
    }
    // Panonun adresi yapıştırılmış olabilir.
    let path = path.split("dashboard").next().unwrap_or_default().trim_matches('/');
    let base = if path.is_empty() { String::new() } else { format!("/{path}") };
    Some(Server { plain, host: host.to_owned(), port: port.unwrap_or(if plain { 80 } else { 443 }), base })
}

/// Monitörün kendi sayfası; numarası bilinmiyorsa panonun kendisi.
pub fn page(address: &str, id: Option<u32>) -> Option<String> {
    let server = server(address)?;
    let scheme = if server.plain { "http" } else { "https" };
    let monitor = id.map(|id| format!("/{id}")).unwrap_or_default();
    Some(format!("{scheme}://{}:{}{}/dashboard{monitor}", server.host, server.port, server.base))
}

/// Kayıtlı adres; bağlanmadıysa `None`.
pub fn address() -> Option<String> {
    vault::who(KEY)
}

pub fn connect(address: &str, key: &str) -> bool {
    server(address).is_some() && !key.trim().is_empty() && vault::write(KEY, address.trim(), key.trim()).is_ok()
}

pub fn forget() {
    vault::remove(KEY);
    let _turn = FILE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(path) = path() {
        let _ = std::fs::remove_file(path);
    }
}

/// Bekletir, ayrı iş parçacığından çağrılmalı.
pub fn fetch() -> Result<Vec<Monitor>, String> {
    let (Some(address), Some(key)) = (address(), vault::read(KEY)) else { return Err("bağlı değil".into()) };
    let server = server(&address).ok_or("adres okunamadı")?;
    let headers = format!("Authorization: Basic {}", base64(format!(":{key}").as_bytes()));
    let path = format!("{}/metrics", server.base);
    let (status, body) = Call { host: &server.host, path: &path, port: server.port, plain: server.plain, headers: &headers, ..Default::default() }.send()?;
    if status != 200 {
        return Err(format!("HTTP {status}"));
    }
    let monitors = read(&body);
    // Monitörsüz cevap "her şey yolunda" gibi görünmesin.
    if monitors.is_empty() {
        return Err("monitör yok".into());
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    Ok(with_memory(|memory| memory.merge(&address, monitors, now)))
}

/// Kapalılar önde. Gruplar sayılmaz; bekleyen ve bakımdaki kapalı sayılmaz.
fn read(metrics: &str) -> Vec<Monitor> {
    let mut monitors: Vec<Monitor> = metrics
        .lines()
        .filter_map(|line| {
            let line = line.strip_prefix("monitor_status{")?;
            let (labels, value) = line.rsplit_once("} ")?;
            if label(labels, "monitor_type").as_deref() == Some("group") {
                return None;
            }
            Some(Monitor { name: label(labels, "monitor_name")?, up: value.trim() != "0", waiting: false, id: label(labels, "monitor_id").and_then(|id| id.parse().ok()) })
        })
        .collect();
    sort(&mut monitors);
    monitors
}

fn label(labels: &str, wanted: &str) -> Option<String> {
    let mut rest = labels;
    loop {
        let (name, after) = rest.split_once("=\"")?;
        let mut value = String::new();
        let mut chars = after.char_indices();
        let end = loop {
            match chars.next()? {
                (at, '"') => break at,
                (_, '\\') => match chars.next()?.1 {
                    'n' => value.push(' '),
                    c => value.push(c),
                },
                (_, c) => value.push(c),
            }
        };
        if name.trim_start_matches(',') == wanted {
            return Some(value);
        }
        rest = &after[end + 1..];
    }
}

pub fn down(monitors: &[Monitor]) -> usize {
    monitors.iter().filter(|m| !m.up).count()
}

/// Kapalı her monitörün ilk görüldüğü an; açılan ya da silinen unutulur.
pub fn track<T: Copy>(since: &mut HashMap<String, T>, monitors: &[Monitor], now: T) {
    since.retain(|name, _| monitors.iter().any(|m| !m.up && m.name == *name));
    for monitor in monitors.iter().filter(|m| !m.up) {
        since.entry(monitor.name.clone()).or_insert(now);
    }
}

/// Kartın sırtındaki büyük yazı ve altı. `since`, en eski kesintinin başı.
pub fn headline(monitors: &[Monitor], since: Option<&str>) -> (String, String) {
    let (all, down) = (monitors.len(), down(monitors));
    let waiting = monitors.iter().filter(|m| m.waiting).count();
    let up = monitors.iter().filter(|m| m.up && !m.waiting).count();
    if down == 0 {
        // Görülmeyen varken "hepsi açık" denmez.
        return match waiting {
            0 => (tr("Hepsi açık").to_owned(), trf!("{} monitör", all)),
            _ => (trf!("{} bekliyor", waiting), trf!("{} / {} açık", up, all)),
        };
    }
    let mut detail = trf!("{} / {} açık", up, all);
    if let Some(since) = since {
        detail = format!("{detail}\n{}", trf!("{} beri", since));
    }
    (trf!("{} kapalı", down), detail)
}

/// Barda ve ayarlarda yazan kısa hal.
pub fn summary(monitors: &[Monitor]) -> String {
    let waiting = monitors.iter().filter(|m| m.waiting).count();
    match down(monitors) {
        0 if waiting > 0 => format!("✓ {}/{}", monitors.len() - waiting, monitors.len()),
        0 => format!("✓ {}", monitors.len()),
        down => format!("✗ {down}"),
    }
}

fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | (*b as u32) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= chunk.len() { ABC[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const METRICS: &str = "# TYPE monitor_status gauge\n\
        monitor_status{monitor_id=\"1\",monitor_name=\"Plex\",monitor_type=\"http\"} 1\n\
        monitor_status{monitor_id=\"2\",monitor_name=\"NAS \\\"big\\\", {old}\",monitor_type=\"ping\"} 0\n\
        monitor_status{monitor_id=\"3\",monitor_name=\"All\",monitor_type=\"group\"} 0\n\
        monitor_status{monitor_id=\"4\",monitor_name=\"Backup\",monitor_type=\"push\"} 3\n\
        monitor_response_time{monitor_name=\"Plex\"} 12\n";

    #[test]
    fn down_monitors_come_first_and_groups_are_left_out() {
        let monitors = read(METRICS);
        let names: Vec<&str> = monitors.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["NAS \"big\", {old}", "Backup", "Plex"]);
        assert_eq!((down(&monitors), summary(&monitors)), (1, "✗ 1".to_owned()));
        assert_eq!(summary(&monitors[1..]), "✓ 2");
    }

    #[test]
    fn an_outage_keeps_its_first_time_until_it_ends() {
        let mut since = HashMap::new();
        let mut monitors = read(METRICS);
        track(&mut since, &monitors, 1);
        track(&mut since, &monitors, 2);
        assert_eq!(since.values().copied().collect::<Vec<_>>(), [1]);
        monitors[0].up = true;
        track(&mut since, &monitors, 3);
        assert!(since.is_empty());
    }

    #[test]
    fn missing_monitors_wait_for_eight_days() {
        let mut memory = Memory::default();
        let all = memory.merge("a", read(METRICS), 100);
        assert_eq!(all.len(), 3);
        let only_plex: Vec<Monitor> = all.iter().filter(|m| m.name == "Plex").cloned().collect();
        let later = memory.merge("a", only_plex.clone(), 100 + KEPT);
        assert_eq!(later.iter().map(|m| (m.up, m.waiting)).collect::<Vec<_>>(), [(false, true), (true, true), (true, false)]);
        assert_eq!((summary(&later), summary(&later[1..])), ("✗ 1".to_owned(), "✓ 1/2".to_owned()));
        assert_eq!(memory.merge("a", only_plex.clone(), 101 + KEPT).len(), 1);
    }

    #[test]
    fn a_removed_monitor_is_forgotten_and_a_new_address_starts_over() {
        let mut memory = Memory::default();
        memory.merge("a", read(METRICS), 1);
        memory.seen.remove("Plex");
        assert_eq!(memory.merge("a", Vec::new(), 2).len(), 2);
        assert_eq!(memory.merge("b", Vec::new(), 3).len(), 0);
    }

    #[test]
    fn a_row_opens_its_own_monitor() {
        assert_eq!(page("192.168.1.5:3001", Some(7)).as_deref(), Some("http://192.168.1.5:3001/dashboard/7"));
        assert_eq!(page("https://example.com/kuma/dashboard/2", Some(9)).as_deref(), Some("https://example.com:443/kuma/dashboard/9"));
        assert_eq!(page("http://nas:3001", None).as_deref(), Some("http://nas:3001/dashboard"));
    }

    #[test]
    fn addresses_are_understood() {
        let lan = Server { plain: true, host: "192.168.1.5".into(), port: 3001, base: String::new() };
        assert_eq!(server("http://192.168.1.5:3001/dashboard/4"), Some(lan));
        assert!(server("192.168.1.5:3001").unwrap().plain);
        let far = server("https://example.com/kuma/").unwrap();
        assert_eq!((far.plain, far.port, far.base.as_str()), (false, 443, "/kuma"));
        assert_eq!(server("ftp://x"), None);
        assert_eq!(server("  "), None);
    }

    #[test]
    fn the_logo_opens() {
        assert_eq!(logo().size().width, 96);
    }

    #[test]
    fn basic_login_is_encoded() {
        assert_eq!(base64(b":uk1_key"), "OnVrMV9rZXk=");
        assert_eq!(base64(b"ab"), "YWI=");
        assert_eq!(base64(b"abc"), "YWJj");
    }
}
