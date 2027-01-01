//! Ayar yedeği ve tema kodu. Yedek, barın bütün kurulumunu tek dosyada taşır;
//! posta hesabı, kopyalananlar ve kullanım süreleri içine hiç girmez. Tema kodu
//! yalnızca renkleri ve biçimi anlatır, kişisel bir şey taşımaz.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{FOS_FORCEFILESYSTEM, FileOpenDialog, FileSaveDialog, IFileDialog, SIGDN_FILESYSPATH};
use windows::core::{HSTRING, PCWSTR, w};

use crate::config::{self, Config};
use crate::lang::tr;
use crate::notice::News;
use crate::ramp::{Dot, MOST, Ramp};
use crate::themes::{Accent, Shape, Style, Surface, Theme};
use crate::{App, catalog, clipboard, on_app};

/// Yedeğe giren dosyalar; başka ad taşıyan yedekten okunmaz.
const FILES: [&str; 17] = [
    "looks.toml", "tools.toml",
    "config.toml", "layout.toml", "layout-classic.toml", "pins.toml", "profiles.toml", "shortcuts.toml", "snippets.toml", "start.toml", "windows.toml", "screens.toml", "widgets.toml", "weather.toml", "todos.toml",
    "notes.toml", "emoji.toml",
];
const LARGEST: u64 = 64 << 20;
/// Kendi düğme resimlerinin klasörü.
const BUTTONS: &str = "start-buttons";
/// Yedek geri yüklenmeden hemen önceki ayarlar.
const BEFORE: &str = "onceki-ayarlar.solis";

#[derive(Serialize, Deserialize)]
struct Pack {
    solis: u32,
    files: BTreeMap<String, String>,
    /// Düğme resimleri, on altılık yazıyla.
    #[serde(default)]
    images: BTreeMap<String, String>,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if text.len() % 2 != 0 || !text.is_ascii() {
        return None;
    }
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok()).collect()
}

/// Yalnız düz dosya adı; yedek başka klasöre yazdıramaz.
fn plain(name: &str) -> bool {
    !name.contains(['/', '\\', ':']) && Path::new(name).file_name().is_some_and(|file| file == name)
}

/// Güncellemeden önce ayarların klasör kopyası.
pub fn copy(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::create_dir_all(to)?;
    for name in FILES {
        if from.join(name).is_file() {
            std::fs::copy(from.join(name), to.join(name))?;
        }
    }
    if from.join(BUTTONS).is_dir() {
        std::fs::create_dir_all(to.join(BUTTONS))?;
        for entry in std::fs::read_dir(from.join(BUTTONS))? {
            let entry = entry?;
            if entry.file_type()?.is_file() {
                std::fs::copy(entry.path(), to.join(BUTTONS).join(entry.file_name()))?;
            }
        }
    }
    Ok(())
}

pub fn pack(dir: &Path) -> io::Result<String> {
    let files = FILES.iter().filter_map(|name| Some(((*name).to_owned(), std::fs::read_to_string(dir.join(name)).ok()?))).collect();
    let images = std::fs::read_dir(dir.join(BUTTONS))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| Some((entry.file_name().into_string().ok()?, hex(&std::fs::read(entry.path()).ok()?))))
        .collect();
    serde_json::to_string_pretty(&Pack { solis: 1, files, images }).map_err(io::Error::other)
}

/// Yedekteki dosyalar; biri bile bozuksa hiçbiri alınmaz.
fn unpack(text: &str) -> Result<Pack, String> {
    let bad = || tr("Bu dosya bir Solis yedeği değil").to_owned();
    let pack: Pack = serde_json::from_str(text).ok().filter(|pack: &Pack| pack.solis == 1).ok_or_else(bad)?;
    let files: BTreeMap<String, String> = pack.files.into_iter().filter(|(name, _)| FILES.contains(&name.as_str())).collect();
    let config = files.get("config.toml").ok_or_else(bad)?;
    Config::parse(config).map_err(|_| bad())?;
    if files.values().any(|text| toml::from_str::<toml::Table>(text).is_err()) {
        return Err(bad());
    }
    let images = pack.images.into_iter().filter(|(name, data)| plain(name) && unhex(data).is_some()).collect();
    Ok(Pack { solis: 1, files, images })
}

fn put(dir: &Path, taken: &Pack) -> io::Result<()> {
    let files = &taken.files;
    let before = pack(dir)?;
    config::write(&dir.join(BEFORE), &before)?;
    let write = |files: &BTreeMap<String, String>| files.iter().try_for_each(|(name, text)| config::write(&dir.join(name), text));
    // Yarıda kalırsa eskisi geri konur, iki kurulum karışmaz.
    let pictures = || {
        for (name, data) in &taken.images {
            std::fs::create_dir_all(dir.join(BUTTONS))?;
            std::fs::write(dir.join(BUTTONS).join(name), unhex(data).unwrap_or_default())?;
        }
        Ok(())
    };
    write(files).and_then(|()| pictures()).inspect_err(|_: &io::Error| {
        let Ok(old) = serde_json::from_str::<Pack>(&before) else { return };
        for name in files.keys() {
            _ = match old.files.get(name) {
                Some(text) => config::write(&dir.join(name), text),
                None => std::fs::remove_file(dir.join(name)),
            };
        }
    })
}

/// Windows'un dosya penceresi. Kapanana kadar bekler; biri açıkken ikincisi açılmaz.
fn ask(save: bool) -> Option<PathBuf> {
    static OPEN: AtomicBool = AtomicBool::new(false);
    if OPEN.swap(true, Ordering::Relaxed) {
        return None;
    }
    let path = dialog(save).ok();
    OPEN.store(false, Ordering::Relaxed);
    path
}

fn dialog(save: bool) -> windows::core::Result<PathBuf> {
    unsafe {
        let dialog: IFileDialog = CoCreateInstance(if save { &FileSaveDialog } else { &FileOpenDialog }, None, CLSCTX_INPROC_SERVER)?;
        let kind = HSTRING::from(tr("Solis yedeği"));
        dialog.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: PCWSTR(kind.as_ptr()), pszSpec: w!("*.solis") }])?;
        dialog.SetDefaultExtension(w!("solis"))?;
        dialog.SetOptions(dialog.GetOptions()? | FOS_FORCEFILESYSTEM)?;
        if save {
            dialog.SetFileName(&HSTRING::from(tr("Solis ayarlarım")))?;
        }
        dialog.Show(None)?;
        let path = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let text = path.to_string();
        CoTaskMemFree(Some(path.0.cast()));
        Ok(PathBuf::from(text?))
    }
}

fn say(name: &'static str, detail: String) {
    on_app(move |app| app.notice.show(app, News { glyph: "\u{E8F7}", name: name.into(), detail, hue: 210.0, ..Default::default() }));
}

pub fn save() {
    catalog::worker(|| {
        // Vazgeçilirse sessizce biter.
        let Some(path) = ask(true) else { return };
        match config::dir().and_then(|dir| pack(&dir)).and_then(|text| std::fs::write(&path, text)) {
            Ok(()) => say(tr("Ayarların yedeklendi"), path.file_name().unwrap_or_default().to_string_lossy().into_owned()),
            Err(e) => say(tr("Yedek alınamadı"), e.to_string()),
        }
    });
}

pub fn load() {
    catalog::worker(|| {
        let Some(path) = ask(false) else { return };
        let read = || {
            if std::fs::metadata(&path).map_err(|e| e.to_string())?.len() > LARGEST {
                return Err(tr("Bu dosya bir Solis yedeği değil").to_owned());
            }
            unpack(&std::fs::read_to_string(&path).map_err(|_| tr("Bu dosya bir Solis yedeği değil").to_owned())?)
        };
        match read() {
            // Yazılınca bar baştan açılır; açık olanlar üstüne eskisini yazmasın.
            Ok(taken) => on_app(move |_| match config::dir().and_then(|dir| put(&dir, &taken)) {
                Ok(()) => _ = crate::update::restart(),
                Err(e) => say(tr("Yedek yüklenemedi"), e.to_string()),
            }),
            Err(e) => say(tr("Yedek yüklenemedi"), e),
        }
    });
}

// Tema kodu

const LETTERS: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const HEAD: &str = "SOLIS";
const VERSION: u8 = 1;

/// Adın iki baytlık izi: seçeneklerin sırası değişse de eski kodlar geçer.
fn print(id: &str) -> u16 {
    let sum = id.bytes().fold(0x811c_9dc5u32, |sum, b| (sum ^ b as u32).wrapping_mul(0x0100_0193));
    (sum ^ sum >> 16) as u16
}

fn check(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0x5A, |sum: u8, b| sum.rotate_left(3) ^ b)
}

pub fn code(config: &Config) -> String {
    let mut bytes = vec![VERSION];
    for id in [config.theme.id(), config.accent.id(), config.shape.id(), config.surface.id(), config.style.id()] {
        bytes.extend(print(id).to_be_bytes());
    }
    bytes.extend([config.solid as u8, u8::from(config.widget_colors)]);
    if config.theme == Theme::Custom {
        for dot in config.gradient.dots() {
            bytes.push((dot.at / 4) as u8);
            bytes.extend(dot.color);
        }
    }
    bytes.push(check(&bytes));
    let mut letters = Vec::new();
    let (mut held, mut bits) = (0u32, 0);
    for byte in bytes {
        held = held << 8 | byte as u32;
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            letters.push(LETTERS[(held >> bits & 31) as usize]);
        }
        held &= (1 << bits) - 1;
    }
    if bits > 0 {
        letters.push(LETTERS[(held << (5 - bits) & 31) as usize]);
    }
    std::iter::once(HEAD.to_owned()).chain(letters.chunks(5).map(|c| c.iter().map(|b| *b as char).collect())).collect::<Vec<_>>().join("-")
}

/// Kodun anlattığı görünüş, eldeki ayarların üstüne giydirilir.
pub fn wear(text: &str, config: &mut Config) -> bool {
    let plain: String = text.to_uppercase().chars().filter(char::is_ascii_alphanumeric).collect();
    let Some(body) = plain.strip_prefix(HEAD) else { return false };
    let (mut bytes, mut held, mut bits) = (Vec::new(), 0u32, 0);
    for letter in body.bytes() {
        let Some(value) = LETTERS.iter().position(|l| *l == letter) else { return false };
        held = held << 5 | value as u32;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            bytes.push((held >> bits) as u8);
            held &= (1 << bits) - 1;
        }
    }
    let Some((sum, bytes)) = bytes.split_last() else { return false };
    if *sum != check(bytes) || bytes.len() < 13 || bytes[0] != VERSION {
        return false;
    }
    fn pick<T: Copy>(all: &[T], id: fn(T) -> &'static str, bytes: &[u8], at: usize) -> Option<T> {
        let wanted = u16::from_be_bytes([bytes[at], bytes[at + 1]]);
        all.iter().copied().find(|item| print(id(*item)) == wanted)
    }
    let read = || {
        Some((pick(Theme::ALL, Theme::id, bytes, 1)?, pick(Accent::ALL, Accent::id, bytes, 3)?, pick(Shape::ALL, Shape::id, bytes, 5)?, pick(Surface::ALL, Surface::id, bytes, 7)?, pick(Style::ALL, Style::id, bytes, 9)?))
    };
    let Some((theme, accent, shape, surface, style)) = read() else { return false };
    let dots = bytes[13..].as_chunks::<4>().0.iter().take(MOST).map(|d| Dot { at: d[0] as u16 * 4, color: [d[1], d[2], d[3]] });
    match Ramp::of(dots) {
        Some(ramp) if theme == Theme::Custom => config.gradient = ramp,
        None if theme == Theme::Custom => return false,
        _ => {}
    }
    (config.theme, config.accent, config.shape, config.surface, config.style) = (theme, accent, shape, surface, style);
    config.solid = (bytes[11] as u32).clamp(config::MIN_SOLID, 100);
    config.widget_colors = bytes[12] == 1;
    true
}

pub fn copy_code(app: &App) {
    match clipboard::set(&code(&app.bar.config())) {
        Ok(()) => say(tr("Tema kodu kopyalandı"), tr("Arkadaşın Görünüm sayfasına yapıştırsın").into()),
        Err(e) => crate::log(&format!("tema kodu kopyalanamadı: {e}")),
    }
}

/// Panodaki kodun görünüşünü giyer.
pub fn wear_copied() {
    catalog::worker(|| {
        let copied = clipboard::read().and_then(|(copied, ..)| if let clipboard::Copied::Text(text, _) = copied { Some(text) } else { None });
        on_app(move |app| {
            let text = copied.unwrap_or_default();
            if wear(&text, &mut app.bar.config()) {
                crate::change_config(app, |config| _ = wear(&text, config));
            } else {
                say(tr("Tema kodu bulunamadı"), tr("Önce arkadaşının gönderdiği kodu kopyala").into());
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_update_copy_takes_settings_and_pictures_only() {
        let root = std::env::temp_dir().join(format!("solis-backup-{}", std::process::id()));
        let (dir, out) = (root.join("dir"), root.join("out"));
        std::fs::create_dir_all(dir.join(BUTTONS)).unwrap();
        std::fs::write(dir.join("config.toml"), "height = 50").unwrap();
        std::fs::write(dir.join(BUTTONS).join("a.png"), [0u8, 255, 16]).unwrap();
        std::fs::write(dir.join("solis.log"), "log").unwrap();
        copy(&dir, &out).unwrap();
        assert!(out.join(BUTTONS).join("a.png").is_file() && !out.join("solis.log").exists());
        // Düğme resimleri tek dosyalık yedekle de gidip gelir.
        let text = pack(&dir).unwrap();
        std::fs::remove_dir_all(dir.join(BUTTONS)).unwrap();
        put(&dir, &unpack(&text).unwrap()).unwrap();
        assert_eq!(std::fs::read(dir.join(BUTTONS).join("a.png")).unwrap(), [0u8, 255, 16]);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_theme_code_brings_the_same_look() {
        let mut seen = std::collections::HashMap::new();
        for id in Theme::ALL.iter().map(|t| t.id()) {
            assert_eq!(seen.insert(print(id), id), None);
        }
        for (i, &theme) in Theme::ALL.iter().enumerate() {
            let config = Config {
                theme,
                accent: Accent::ALL[i % Accent::ALL.len()],
                shape: Shape::ALL[i % 3],
                surface: Surface::ALL[i % 4],
                style: Style::ALL[i % Style::ALL.len()],
                solid: 55,
                widget_colors: i % 2 == 0,
                ..Default::default()
            };
            let mut other = Config::default();
            let code = code(&config);
            assert!(wear(&format!(" {} ", code.to_lowercase()), &mut other), "{code}");
            assert_eq!((other.theme, other.accent, other.shape, other.surface, other.style, other.solid, other.widget_colors), (config.theme, config.accent, config.shape, config.surface, config.style, 55, config.widget_colors));
        }
    }

    #[test]
    fn a_mistyped_code_changes_nothing() {
        let good = code(&Config::default());
        let wrong = good.replacen(good.as_bytes()[8] as char, if good.as_bytes()[8] == b'A' { "B" } else { "A" }, 1);
        for text in ["", "SOLIS", "merhaba", wrong.as_str(), &good[..good.len() - 4]] {
            let mut config = Config { solid: 42, ..Default::default() };
            assert!(!wear(text, &mut config), "{text}");
            assert_eq!(config, Config { solid: 42, ..Default::default() });
        }
    }

    #[test]
    fn a_backup_leaves_private_files_out_and_comes_back() {
        let root = std::env::temp_dir().join(format!("solis-yedek-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("config.toml"), "height = 50").unwrap();
        std::fs::write(root.join("mail.toml"), "address = \"x\"").unwrap();
        let text = pack(&root).unwrap();
        assert!(!text.contains("address"));
        std::fs::write(root.join("config.toml"), "height = 40").unwrap();
        put(&root, &unpack(&text).unwrap()).unwrap();
        assert_eq!(Config::load(&root.join("config.toml")).unwrap().height, 50);
        // Bir önceki hal de duruyor.
        assert!(std::fs::read_to_string(root.join(BEFORE)).unwrap().contains("height = 40"));
        std::fs::remove_dir_all(&root).unwrap();
        for bad in ["", "{}", r#"{"solis":1,"files":{"config.toml":"height = ["}}"#, r#"{"solis":1,"files":{"config.toml":"","pins.toml":"["}}"#] {
            assert!(unpack(bad).is_err(), "{bad}");
        }
        assert!(!unpack(r#"{"solis":1,"files":{"config.toml":"","..\\kotu.exe":""}}"#).unwrap().files.contains_key("..\\kotu.exe"));
    }
}
