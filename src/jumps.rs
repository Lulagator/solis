//! Uygulamaların hızlı menüsü: son açılan dosyaları ve "yeni gizli pencere"
//! gibi kendi kısayolları. Windows'un sağ tık menüsünde gösterdikleriyle aynı
//! kayıtlardan, yalnızca menü açılırken okunur; hiçbir yere yazılmaz.
//! Yavaş olabilir, arayüz iş parçacığında çağrılmaz.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{LazyLock, Mutex};

use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Storage::EnhancedStorage::{PKEY_AppUserModel_ID, PKEY_AppUserModel_IsDestListSeparator, PKEY_Link_Arguments, PKEY_Link_TargetParsingPath, PKEY_Title};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, IPersistStream};
use windows::Win32::UI::Shell::Common::IObjectArray;
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, Interface, PCWSTR, Result};

use crate::lang::tr;
use crate::{catalog, icon, recent};

/// Menüde ayrı bir sayfada gösterilebilecek en çok satır.
const RECENT: u32 = 8;
const TASKS: usize = 8;
/// Kısayol nesnesinin numarası, ardından kısayolun kendi başlığı: boyu ve aynı numara.
const START: [u8; 36] = [
    1, 0x14, 2, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46, //
    0x4C, 0, 0, 0, 1, 0x14, 2, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46,
];
/// `System.AppUserModel.ActivationContext`.
const ACTIVATION: PROPERTYKEY = PROPERTYKEY { fmtid: PKEY_AppUserModel_ID.fmtid, pid: 20 };

/// Kısayolu seçince yapılacak iş.
#[derive(Clone, Debug, PartialEq)]
pub enum Open {
    /// `with` programıyla, yoksa dosyanın kendi programıyla.
    File { path: String, with: Option<String> },
    Program { path: String, arguments: String, folder: String },
    /// Mağaza uygulaması.
    Package { id: String, arguments: String },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Jump {
    pub name: String,
    pub open: Open,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Jumps {
    pub recent: Vec<Jump>,
    pub tasks: Vec<Jump>,
}

impl Jumps {
    pub fn is_empty(&self) -> bool {
        self.recent.is_empty() && self.tasks.is_empty()
    }
}

/// `window_id`: pencerenin kendi söylediği kimlik, varsa.
pub fn read(program: &str, window_id: Option<String>) -> Jumps {
    let Some(id) = window_id.or_else(|| id_of(program)) else { return Jumps::default() };
    // Klasörü Gezgin zaten kendisi açar.
    let with = (!program.starts_with("shell:") && !is_explorer(program)).then(|| program.to_owned());
    Jumps { recent: recent_of(&id, with).unwrap_or_default(), tasks: tasks_of(&id) }
}

fn is_explorer(program: &str) -> bool {
    program.to_lowercase().ends_with("\\windows\\explorer.exe")
}

/// Programın Windows'taki kimliği. Başlat menüsünde kısayolu yoksa bilinmez.
fn id_of(program: &str) -> Option<String> {
    static KNOWN: LazyLock<Mutex<HashMap<String, Option<String>>>> = LazyLock::new(Mutex::default);
    if let Some(id) = program.strip_prefix("shell:AppsFolder\\") {
        return Some(id.to_owned());
    }
    if is_explorer(program) {
        return Some("Microsoft.Windows.Explorer".into());
    }
    if let Some(id) = KNOWN.lock().ok()?.get(program) {
        return id.clone();
    }
    // Başlat menüsünü taramak yarım saniyeye yakın sürer; kısayolu olmayan da hatırlanır.
    let id = catalog::id_of(program);
    KNOWN.lock().ok()?.insert(program.to_owned(), id.clone());
    id
}

fn recent_of(id: &str, with: Option<String>) -> Result<Vec<Jump>> {
    unsafe {
        let lists: IApplicationDocumentLists = CoCreateInstance(&ApplicationDocumentLists, None, CLSCTX_INPROC_SERVER)?;
        lists.SetAppID(&HSTRING::from(id))?;
        let items: IObjectArray = lists.GetList(ADLT_RECENT, RECENT)?;
        let found = (0..items.GetCount()?).filter_map(|i| {
            if let Ok(item) = items.GetAt::<IShellItem>(i) {
                let path = catalog::name(&item, SIGDN_FILESYSPATH)?;
                let name = catalog::name(&item, SIGDN_NORMALDISPLAY)?;
                return Some(Jump { name, open: Open::File { path, with: with.clone() } });
            }
            shortcut(&items.GetAt::<IShellLinkW>(i).ok()?)
        });
        Ok(found.collect())
    }
}

/// Uygulamanın kendi eklediği kısayollar. Okumanın belgelenmiş bir yolu yok;
/// dosya, kimliğin özetiyle adlandırılmış bir kısayol dizisidir.
fn tasks_of(id: &str) -> Vec<Jump> {
    let Some(folder) = recent::known(&FOLDERID_Recent) else { return Vec::new() };
    let file = folder.join("CustomDestinations").join(format!("{:x}.customDestinations-ms", digest(id)));
    let Ok(bytes) = std::fs::read(file) else { return Vec::new() };
    let mut tasks: Vec<Jump> = Vec::new();
    for start in shortcuts_in(&bytes) {
        if let Some(jump) = load(&bytes[start..]).and_then(|link| shortcut(&link))
            && !tasks.contains(&jump)
        {
            tasks.push(jump);
        }
        if tasks.len() == TASKS {
            break;
        }
    }
    tasks
}

/// Dosyadaki kısayolların başladığı yerler: her biri kendi sınıf numarasını
/// taşır. Önce uygulamanın görevleri, sonra "son kapatılanlar" gibi grupları.
fn shortcuts_in(bytes: &[u8]) -> Vec<usize> {
    let mut starts: Vec<usize> = bytes.windows(START.len()).enumerate().filter(|(_, w)| **w == START).map(|(at, _)| at + 16).collect();
    // Görevler dosyanın sonunda durur.
    let tasks = tasks_start(bytes, &starts);
    starts.rotate_left(tasks);
    starts
}

/// Görev bölümünün ilk kısayolunun sırası: hemen önünde bölüm türü 2 ve sayısı yazar.
fn tasks_start(bytes: &[u8], starts: &[usize]) -> usize {
    let word = |at: usize| bytes.get(at..at + 4).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes);
    starts
        .iter()
        .enumerate()
        .position(|(i, start)| start.checked_sub(24).is_some_and(|at| word(at) == Some(2) && word(at + 4) == Some((starts.len() - i) as u32)))
        .unwrap_or(0)
}

/// Windows'un kimlikten dosya adı türettiği özet: CRC-64.
fn digest(id: &str) -> u64 {
    id.to_uppercase().encode_utf16().flat_map(u16::to_le_bytes).fold(u64::MAX, |sum, byte| {
        (0..8).fold(sum ^ byte as u64, |sum, _| if sum & 1 == 1 { sum >> 1 ^ 0x92C6_4265_D321_39A4 } else { sum >> 1 })
    })
}

fn load(bytes: &[u8]) -> Option<IShellLinkW> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let stream = SHCreateMemStream(Some(bytes))?;
        link.cast::<IPersistStream>().ok()?.Load(&stream).ok()?;
        Some(link)
    }
}

/// Ayraçların ve açılacak bir yeri olmayanların karşılığı yoktur.
fn shortcut(link: &IShellLinkW) -> Option<Jump> {
    let store: IPropertyStore = link.cast().ok()?;
    let read = |key| icon::property(&store, key);
    if read(&PKEY_AppUserModel_IsDestListSeparator).is_some_and(|v| v != "0") {
        return None;
    }
    let mut path = [0u16; 1024];
    let mut arguments = [0u16; 4096];
    let mut folder = [0u16; 1024];
    unsafe {
        let _ = link.GetPath(&mut path, std::ptr::null_mut(), 0);
        let _ = link.GetArguments(&mut arguments);
        let _ = link.GetWorkingDirectory(&mut folder);
    }
    let [path, arguments, folder] = [&path[..], &arguments, &folder].map(text);
    let name = read(&PKEY_Title).map(resolve).or_else(|| Some(Path::new(&path).file_stem()?.to_string_lossy().into_owned()))?;
    // Mağaza uygulamasının dosya yolu yerine kimliği yazar, söyleyeceği de ayrı durur.
    // Windows onu masaüstündeki bir dosya sanıp önüne klasör ekleyebilir.
    let last = path.rsplit('\\').next().unwrap_or_default();
    let open = if !path.is_empty() && !is_package(last) {
        Open::Program { path, arguments, folder }
    } else {
        let id = Some(last.to_owned()).filter(|id| !id.is_empty()).or_else(|| read(&PKEY_AppUserModel_ID)).filter(|id| is_package(id))?;
        let arguments = if arguments.is_empty() { read(&ACTIVATION).unwrap_or_default() } else { arguments };
        Open::Package { id, arguments }
    };
    Some(Jump { name, open })
}

/// `Yayıncı.Uygulama_özet!App` biçiminde mi?
fn is_package(id: &str) -> bool {
    // Özet her zaman 13 harftir.
    id.split_once('!').is_some_and(|(family, _)| family.rsplit_once('_').is_some_and(|(_, hash)| hash.len() == 13))
}

fn text(buffer: &[u16]) -> String {
    String::from_utf16_lossy(&buffer[..buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len())])
}

/// `@dosya,-numara` biçimindeki ad, o dosyadaki yazıya çevrilir.
pub fn resolve(name: String) -> String {
    if !name.starts_with('@') {
        return name;
    }
    let mut buffer = [0u16; 512];
    match unsafe { SHLoadIndirectString(&HSTRING::from(&name), &mut buffer, None) } {
        Ok(()) => text(&buffer),
        Err(_) => name,
    }
}

/// Dosyaları verilen programla açar.
pub fn open_with(program: String, files: Vec<String>) {
    catalog::worker(move || {
        let result = match program.strip_prefix("shell:AppsFolder\\") {
            Some(id) if is_package(id) => give(id, &files),
            _ if is_explorer(&program) || program.ends_with("\\Microsoft.Windows.Explorer") => {
                files.iter().for_each(|file| show_in_explorer(file));
                Ok(())
            }
            // Masaüstü uygulamasının Başlat'taki kaydı asıl programını bilir.
            Some(_) => target_of(&program).and_then(|(path, arguments)| run(&path, format!("{arguments} {}", quoted(&files)).trim_start(), "")),
            None => run(&crate::apps::newest(&program), &quoted(&files), ""),
        };
        if let Err(e) = result {
            crate::log(&format!("dosya bırakılan uygulamayla açılamadı: {e}"));
            crate::on_app(|app| app.notice.show(app, crate::notice::News { glyph: "\u{E783}", name: tr("Bu uygulama dosyayı açamadı").into(), ..Default::default() }));
        }
    });
}

/// Kısayolun programı ve ona verdiği bilgi (ayrı profilli tarayıcı gibi).
fn target_of(program: &str) -> Result<(String, String)> {
    unsafe {
        let item: IShellItem2 = SHCreateItemFromParsingName(&HSTRING::from(program), None)?;
        let read = |key| {
            let text = item.GetString(key)?;
            let owned = text.to_string();
            CoTaskMemFree(Some(text.0.cast()));
            Result::Ok(owned?)
        };
        Ok((read(&PKEY_Link_TargetParsingPath)?, read(&PKEY_Link_Arguments).unwrap_or_default()))
    }
}

/// Klasörü açar, dosyayı bulunduğu yerde seçer.
fn show_in_explorer(file: &str) {
    if std::path::Path::new(file).is_dir() { _ = run(file, "", "") } else { crate::menu::reveal(file) }
}

/// Komut satırındaki dosya listesi. Yolda tırnak olamaz; sondaki ters bölüler
/// ise tırnağı kapatmazdı, ikişer yazılırlar.
fn quoted(files: &[String]) -> String {
    let one = |file: &String| format!("\"{file}{}\"", "\\".repeat(file.len() - file.trim_end_matches('\\').len()));
    files.iter().map(one).collect::<Vec<_>>().join(" ")
}

/// Mağaza uygulamasına dosya verir; desteklemediği türü Windows reddeder.
fn give(id: &str, files: &[String]) -> Result<()> {
    let items = crate::shelf::items_of(files)?;
    unsafe {
        let manager: IApplicationActivationManager = CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_INPROC_SERVER)?;
        manager.ActivateForFile(&HSTRING::from(id), &items, PCWSTR::null())?;
    }
    Ok(())
}

/// Dosya ağda ya da uygulama yavaş olabilir, bar beklemesin.
pub fn open(what: Open) {
    catalog::worker(move || {
        let result = match what {
            Open::File { path, with: Some(program) } => run(&crate::apps::newest(&program), &quoted(&[path]), ""),
            Open::File { path, with: None } => run(&path, "", ""),
            Open::Program { path, arguments, folder } => run(&path, &arguments, &folder),
            Open::Package { id, arguments } => activate(&id, &arguments),
        };
        if let Err(e) = result {
            // Dosya adı kişiye özeldir, günlüğe girmez.
            crate::log(&format!("hızlı menüden açılamadı: {e}"));
        }
    });
}

fn run(path: &str, arguments: &str, folder: &str) -> Result<()> {
    let (path, arguments, folder) = (HSTRING::from(path), HSTRING::from(arguments), HSTRING::from(folder));
    let place = if folder.is_empty() { PCWSTR::null() } else { PCWSTR(folder.as_ptr()) };
    let result = unsafe { ShellExecuteW(None, windows::core::w!("open"), &path, &arguments, place, SW_SHOWNORMAL) };
    if result.0 as usize > 32 { Ok(()) } else { Err(windows::core::Error::from_thread()) }
}

fn activate(id: &str, arguments: &str) -> Result<()> {
    unsafe {
        let manager: IApplicationActivationManager = CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_INPROC_SERVER)?;
        manager.ActivateApplication(&HSTRING::from(id), &HSTRING::from(arguments), AO_NONE)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropped_files_are_quoted_one_by_one() {
        assert_eq!(quoted(&["C:\\a b.txt".into(), "C:\\".into()]), "\"C:\\a b.txt\" \"C:\\\\\"");
        assert!(is_explorer("C:\\Windows\\Explorer.EXE") && !is_explorer("C:\\iexplorer.exe\\a.exe"));
    }

    #[test]
    fn the_file_is_named_after_the_app() {
        assert_eq!(format!("{:x}", digest("Chrome")), "5d696d521de238c3");
        assert_eq!(digest("chrome"), digest("CHROME"));
    }

    #[test]
    fn store_apps_are_told_from_files() {
        assert!(is_package("OpenAI.Codex_2p2nqsd0c76g0!App"));
        assert!(is_package("Microsoft.GamingApp_8wekyb3d8bbwe!Microsoft.Xbox.App"));
        assert!(!is_package("Ne_guzel!oyun.exe") && !is_package("chrome.exe") && !is_package("Chrome"));
    }

    fn entry(tail: &[u8]) -> Vec<u8> {
        [&START, tail].concat()
    }

    #[test]
    fn tasks_come_before_other_groups() {
        let word = |n: u32| n.to_le_bytes().to_vec();
        // Bir gruplu iki kısayol, ardından bir görev.
        let head = [word(2), word(2), word(0), word(0)].concat();
        let file = [head, word(2), entry(b"bir"), entry(b"iki"), word(0xBABF_FBAB), word(2), word(1), entry(b"gorev"), word(0xBABF_FBAB)].concat();
        let starts = shortcuts_in(&file);
        let tails: Vec<&[u8]> = starts.iter().map(|s| &file[s + 20..s + 23]).collect();
        assert_eq!(tails, [&b"gor"[..], b"bir", b"iki"]);
        assert!(shortcuts_in(b"").is_empty());
    }

    #[test]
    #[ignore = "bu bilgisayardaki kayıtları okur; ad yazmaz, yalnızca sayar"]
    fn counts_on_this_computer() {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        let mut seen: Vec<String> = Vec::new();
        for hwnd in crate::apps::by_recency() {
            let Some(path) = crate::icon::exe_path(hwnd) else { continue };
            if seen.contains(&path) {
                continue;
            }
            let start = std::time::Instant::now();
            let id = icon::any_id(hwnd);
            let own = id.is_some();
            let found = read(&path, id);
            let first = start.elapsed();
            let start = std::time::Instant::now();
            read(&path, None);
            let kinds: Vec<&str> = found.tasks.iter().map(|t| match t.open { Open::File { .. } => "dosya", Open::Program { .. } => "program", Open::Package { ref arguments, .. } => if arguments.is_empty() { "paket" } else { "paket+" } }).collect();
            println!("{} kimlik:{own} son:{} görev:{kinds:?} {first:?} sonra {:?}", path.rsplit('\\').next().unwrap(), found.recent.len(), start.elapsed());
            seen.push(path);
        }
        println!("Gezgin son:{}", read("C:\\Windows\\explorer.exe", None).recent.len());
    }
}
