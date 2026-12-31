//! Başlat'ın sağ tık menüsünden uygulama kaldırma. Mağaza uygulamasını Windows
//! kaldırır, ötekilerde uygulamanın kendi kaldırma programı açılır.

use windows::Management::Deployment::PackageManager;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
use windows::core::{HSTRING, Result};

use crate::lang::tr;
use crate::matching::fold;
use crate::{App, catalog, on_app, registry};

const PLACES: [&str; 2] = ["Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall", "Software\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall"];
const INSTALLED_APPS: &str = "ms-settings:appsfeatures";

/// Windows'un kurulu programlar listesindeki bir kayıt.
#[derive(Clone, Debug, Default, PartialEq)]
struct Entry {
    name: String,
    folder: String,
    icon: String,
    command: String,
}

/// Mağaza uygulamasının paket ailesi.
pub fn family(id: &str) -> Option<&str> {
    let (family, app) = id.split_once('!')?;
    (!app.is_empty() && family.contains('_') && !family.contains(['\\', '/', ':'])).then_some(family)
}

/// Windows'un kaldırılamayan parçaları.
pub fn is_part_of_windows(id: &str) -> bool {
    let id = id.to_lowercase();
    ["microsoft.windows.", "windows.immersivecontrolpanel", "microsoft.windowsstore_", "microsoft.sechealthui"].iter().any(|start| id.starts_with(start))
        || ["{1ac14e77-02e7-4e5d-b744-2eb1ae5198b7}", "{d65231b0-b2f1-4857-a4ce-a8e7c6ea7d27}", "{f38bf404-1d43-42f2-9305-67de0b28fc23}"].iter().any(|folder| id.starts_with(folder))
}

/// Kaldırmayı başlatır; kaldırma yolu bulunamazsa Windows'un kendi listesi açılır.
pub fn start(id: String, name: String) {
    catalog::worker(move || {
        if let Some(family) = family(&id) {
            if let Err(e) = remove_package(family) {
                crate::log(&format!("uygulama kaldırılamadı: {}", e.code()));
                on_app(move |app| tell(app, name));
            }
            return;
        }
        let program = catalog::program_of(&id);
        match find(&entries(), &name, &program).and_then(|entry| split(&entry.command)) {
            Some((file, arguments)) => crate::search::open_with(&file, &arguments),
            None => on_app(|_| crate::launch(INSTALLED_APPS)),
        }
    });
}

fn tell(app: &App, name: String) {
    let action: crate::notice::Action = Box::new(|_| crate::launch(INSTALLED_APPS));
    app.notice.show(app, crate::notice::News { glyph: "\u{E74D}", name, detail: tr("Windows bu uygulamayı kaldırmadı").into(), action: Some((tr("Ayarlar"), action)), ..Default::default() });
}

fn remove_package(family: &str) -> Result<()> {
    let manager = PackageManager::new()?;
    // Boş kimlik: yalnızca bu kullanıcı.
    for package in manager.FindPackagesByUserSecurityIdPackageFamilyName(&HSTRING::new(), &HSTRING::from(family))? {
        manager.RemovePackageAsync(&package.Id()?.FullName()?)?.join()?.ExtendedErrorCode()?.ok()?;
    }
    Ok(())
}

fn entries() -> Vec<Entry> {
    let mut found = Vec::new();
    for (root, places) in [(HKEY_CURRENT_USER, &PLACES[..1]), (HKEY_LOCAL_MACHINE, &PLACES[..])] {
        for place in places {
            for key in registry::children_of(root, place) {
                let read = |name: &str| registry::text_of(root, &format!("{place}\\{key}"), name).unwrap_or_default();
                let entry = Entry { name: read("DisplayName"), folder: read("InstallLocation"), icon: read("DisplayIcon"), command: read("UninstallString") };
                if !entry.name.is_empty() && !entry.command.is_empty() {
                    found.push(entry);
                }
            }
        }
    }
    found
}

/// Uygulamanın kaydı. Yanlış programı kaldırmaktansa hiç bulmamak yeğdir: adı
/// aynı olmalı, ad bir sürümle sürmeli ya da kayıt programın dosyasını göstermeli.
fn find(entries: &[Entry], name: &str, program: &str) -> Option<Entry> {
    let (name, program) = (fold(name.trim()), program.to_lowercase());
    let versioned = |entry: &Entry| fold(&entry.name).strip_prefix(&name).is_some_and(|rest| is_version(rest));
    let icon = |entry: &Entry| entry.icon.trim_matches('"').rsplit_once(',').map_or(entry.icon.as_str(), |(path, _)| path).trim_matches('"').to_lowercase();
    // "C:\Program Files" gibi ortak bir klasör kimseyi göstermez.
    let inside = |entry: &Entry| {
        let folder = entry.folder.trim_matches('"').trim_end_matches('\\').to_lowercase();
        folder.matches('\\').count() >= 2 && program.strip_prefix(&folder).is_some_and(|rest| rest.starts_with('\\') && rest.matches('\\').count() <= 2)
    };
    let only = |fits: &dyn Fn(&Entry) -> bool| {
        let mut all = entries.iter().filter(|e| fits(e));
        // Birden çok kayıt uyuyorsa hangisi olduğu bilinemez.
        all.next().filter(|first| all.all(|other| other.command == first.command)).cloned()
    };
    if name.is_empty() {
        return None;
    }
    only(&|e| fold(e.name.trim()) == name).or_else(|| only(&|e| program.ends_with(".exe") && icon(e) == program)).or_else(|| only(&inside)).or_else(|| only(&versioned))
}

/// Adın sonunda kalan, `5.1 (64-bit)` ya da `v3` gibi bir sürüm mü? Tek başına bir
/// sayı serinin başka bir ürünü olabilir.
fn is_version(rest: &str) -> bool {
    let marked = rest.trim_start_matches([' ', '(', 'v']);
    let number = marked.trim_start_matches(|c: char| c.is_ascii_digit());
    rest.starts_with([' ', '(']) && number.len() < marked.len() && (number.starts_with('.') || marked.len() + 1 < rest.len())
}

/// Kaldırma komutunun programı ve ona verilenler. Yolu tırnaksız yazanlar da var.
fn split(command: &str) -> Option<(String, String)> {
    let command = command.trim();
    let (file, rest) = match command.strip_prefix('"') {
        Some(inside) => inside.split_once('"')?,
        None => {
            // Adında `.exe` geçen klasörde kesilmesin.
            let ends = |at: &usize| command[*at..].chars().next().is_none_or(char::is_whitespace);
            let end = command.to_ascii_lowercase().match_indices(".exe").map(|(at, _)| at + 4).find(ends)?;
            command.split_at(end)
        }
    };
    let rest = rest.trim();
    // Bazı kurulumlar buraya onarma ekranını yazar.
    let installer = file.to_ascii_lowercase().rsplit('\\').next() == Some("msiexec.exe");
    let rest = if installer { rest.replacen("/I{", "/X{", 1).replacen("/i{", "/X{", 1) } else { rest.to_owned() };
    Some((file.to_owned(), rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, folder: &str, icon: &str, command: &str) -> Entry {
        Entry { name: name.into(), folder: folder.into(), icon: icon.into(), command: command.into() }
    }

    #[test]
    fn store_apps_are_told_apart() {
        assert_eq!(family("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"), Some("Microsoft.WindowsCalculator_8wekyb3d8bbwe"));
        assert_eq!(family("C:\\Oyun!\\a_b.lnk"), None);
        assert_eq!(family("Chrome"), None);
        assert!(is_part_of_windows("Microsoft.Windows.Explorer") && !is_part_of_windows("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"));
    }

    #[test]
    fn only_the_right_program_is_removed() {
        let all = [
            entry("Discord", "C:\\Users\\a\\AppData\\Local\\Discord", "C:\\Users\\a\\AppData\\Local\\Discord\\app.ico", "d"),
            entry("Paint Tool 5.1 (64-bit)", "", "C:\\Araçlar\\Boya\\boya.exe,0", "p"),
            entry("Oyun", "C:\\Oyunlar\\Oyun\\", "", "o1"),
            entry("Oyun Deluxe", "C:\\Oyunlar\\Deluxe", "", "o2"),
            entry("Ortak", "C:\\Program Files", "", "x"),
            entry("Mağaza", "C:\\Oyunlar\\Mağaza", "", "m"),
            entry("Yarış 2 (64-bit)", "", "", "y"),
            entry("İkiz", "", "", "i1"),
            entry("İkiz", "", "", "i2"),
        ];
        let command = |name: &str, program: &str| find(&all, name, program).map(|e| e.command);
        assert_eq!(command("discord", ""), Some("d".into()));
        assert_eq!(command("Paint Tool", ""), Some("p".into()));
        assert_eq!(command("Boya", "c:\\araçlar\\boya\\BOYA.exe"), Some("p".into()));
        assert_eq!(command("Oyun", ""), Some("o1".into()));
        assert_eq!(command("Başlatıcı", "C:\\Oyunlar\\Deluxe\\bin\\a.exe"), Some("o2".into()));
        assert_eq!(command("Başka", "C:\\Program Files\\Başka\\b.exe"), None);
        // Mağazanın indirdiği oyun mağazanın kendisi, birinci oyun da ikincisi değildir.
        assert_eq!(command("Kayıtsız oyun", "C:\\Oyunlar\\Mağaza\\ortak\\oyun\\oyun.exe"), None);
        assert_eq!(command("Yarış", ""), None);
        assert_eq!(command("Paint", ""), None);
        assert_eq!(command("İkiz", ""), None);
        assert_eq!(command("", ""), None);
    }

    #[test]
    fn commands_are_read_in_every_shape() {
        let pair = |a: &str, b: &str| Some((a.to_owned(), b.to_owned()));
        assert_eq!(split("\"C:\\A B\\unins000.exe\" /x"), pair("C:\\A B\\unins000.exe", "/x"));
        assert_eq!(split("C:\\Program Files\\A\\Uninstall.EXE -y"), pair("C:\\Program Files\\A\\Uninstall.EXE", "-y"));
        assert_eq!(split("MsiExec.exe /I{12}"), pair("MsiExec.exe", "/X{12}"));
        assert_eq!(split("C:\\A.exe.d\\kaldir.exe /s"), pair("C:\\A.exe.d\\kaldir.exe", "/s"));
        assert_eq!(split("rundll32 a.dll"), None);
    }

    /// Bu bilgisayardaki kayıtlar okunur, hiçbiri çalıştırılmaz.
    #[test]
    fn installed_programs_are_listed() {
        let all = entries();
        assert!(all.iter().all(|e| !e.name.is_empty()));
        assert!(all.is_empty() || all.iter().any(|e| split(&e.command).is_some()));
    }
}
