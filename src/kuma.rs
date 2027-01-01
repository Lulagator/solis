//! Uptime Kuma: adresi ve API anahtarı Windows'un kasasında durur, monitörlerin
//! hali `/metrics` sayfasından okunur.

use std::collections::HashMap;

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

use crate::http::Call;
use crate::lang::tr;
use crate::vault;

const KEY: &str = "kuma";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Monitor {
    pub name: String,
    pub up: bool,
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

/// Kayıtlı adres; bağlanmadıysa `None`.
pub fn address() -> Option<String> {
    vault::who(KEY)
}

pub fn connect(address: &str, key: &str) -> bool {
    server(address).is_some() && !key.trim().is_empty() && vault::write(KEY, address.trim(), key.trim()).is_ok()
}

pub fn forget() {
    vault::remove(KEY);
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
    if monitors.is_empty() { Err("monitör yok".into()) } else { Ok(monitors) }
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
            Some(Monitor { name: label(labels, "monitor_name")?, up: value.trim() != "0" })
        })
        .collect();
    monitors.sort_by_key(|m| (m.up, m.name.to_lowercase()));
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
    if down == 0 {
        return (tr("Hepsi açık").to_owned(), trf!("{} monitör", all));
    }
    let mut detail = trf!("{} / {} açık", all - down, all);
    if let Some(since) = since {
        detail = format!("{detail}\n{}", trf!("{} beri", since));
    }
    (trf!("{} kapalı", down), detail)
}

/// Barda ve ayarlarda yazan kısa hal.
pub fn summary(monitors: &[Monitor]) -> String {
    match down(monitors) {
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
