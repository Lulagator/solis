//! Uygulama içinden güncelleme. Kullanıcı "Denetle"ye basınca, ayar açıksa da
//! haftada bir GitHub'a sorar; hiçbir bilgi göndermez, kendiliğinden kurmaz.
//! İnen dosyanın özeti GitHub'ın yayındaki özetiyle aynı değilse kurulmaz.

use std::cell::{Cell, RefCell};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};
use std::{fs, io};

use serde_json::Value;
use windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
use slint::{Timer, TimerMode};
use windows::Win32::System::SystemInformation::IMAGE_FILE_MACHINE_ARM64;
use windows::Win32::System::Threading::{CREATE_NO_WINDOW, GetCurrentProcess, IsWow64Process2, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};

use crate::lang::tr;
use crate::http::Call;
use crate::{App, autostart, backup, catalog, config, on_app, with_app};

/// Kodun ve yayınların durduğu herkese açık depo.
const RELEASES: &str = "/repos/Lulagator/solis/releases/latest";
const DOWNLOADS: &str = "https://github.com/Lulagator/solis/releases/download/";
/// Yayındaki dosyalar: ARM64 işlemcili bilgisayarlarınki ayrıdır.
const FILE: &str = "solis.exe";
const ARM: &str = "solis-arm64.exe";
const PACKAGE: &str = "Solis.msi";
const PREVIOUS: &str = "solis-previous.exe";
/// Kendiliğinden bakılan son anın tutulduğu dosya.
const CHECKED: &str = "update.checked";
const WEEK: Duration = Duration::from_secs(7 * 24 * 60 * 60);
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Eski bar kapanırken görev çubuğunu geri verir; yenisi onu bekler.
const AFTER: &str = "--after";

#[derive(Clone, Debug, PartialEq)]
struct Release {
    version: String,
    path: String,
    digest: String,
}

#[derive(Default)]
pub struct Updater {
    found: RefCell<Option<Release>>,
    busy: Cell<bool>,
    first: Timer,
    hourly: Timer,
}

impl Updater {
    /// Açılıştan biraz sonra ve sonra her saat: hafta dolduysa sorulur.
    pub fn start(&self) {
        let tick = || _ = with_app(|app| app.updater.quietly(app));
        self.first.start(TimerMode::SingleShot, Duration::from_secs(5 * 60), tick);
        self.hourly.start(TimerMode::Repeated, Duration::from_secs(60 * 60), tick);
    }

    fn quietly(&self, app: &App) {
        if !app.bar.config().check_updates || self.busy.get() || self.found.borrow().is_some() || crate::packaged::on() || autostart::testing() {
            return;
        }
        let Ok(mark) = config::dir().map(|dir| dir.join(CHECKED)) else { return };
        let since = fs::metadata(&mark).and_then(|m| m.modified()).ok().and_then(|at| SystemTime::now().duration_since(at).ok());
        if since.is_some_and(|since| since < WEEK) {
            return;
        }
        catalog::worker(move || {
            // Ulaşılamadıysa damga yazılmaz, bir saat sonra yeniden denenir.
            let Ok(release) = latest() else { return };
            let _ = fs::write(&mark, "");
            if is_newer(&release.version, VERSION) {
                on_app(move |app| app.updater.checked(app, Ok(release)));
            }
        });
    }

    /// Güncellemeden önceki sürümle yer değiştirir.
    pub fn restore(&self, app: &App) {
        if self.busy.get() {
            return;
        }
        match swap_previous() {
            Ok(()) => {
                if let Err(e) = restart() {
                    self.work(app, &e.to_string(), false);
                }
            }
            Err(e) => {
                crate::log(&format!("önceki sürüme dönülemedi: {e}"));
                self.work(app, tr("Önceki sürüme dönülemedi"), false);
            }
        }
    }

    /// Önce sorar; yeni sürüm bulunduysa ikinci basışta indirip kurar.
    pub fn press(&self, app: &App) {
        if self.busy.get() {
            return;
        }
        let Some(release) = self.found.borrow().clone() else {
            self.work(app, tr("Bakılıyor…"), true);
            catalog::worker(|| {
                let latest = latest();
                on_app(move |app| app.updater.checked(app, latest));
            });
            return;
        };
        self.work(app, tr("İndiriliyor…"), true);
        catalog::worker(move || {
            let result = install(&release);
            on_app(move |app| match result {
                Ok(()) if installed_by_package() => _ = slint::quit_event_loop(),
                Ok(()) => {
                    app.updater.work(app, tr("Kuruldu, yeniden başlatılıyor"), false);
                    if let Err(e) = restart() {
                        app.updater.work(app, &e.to_string(), false);
                    }
                }
                Err(e) => {
                    crate::log(&format!("güncelleme kurulamadı: {e}"));
                    app.updater.work(app, &e, false);
                }
            });
        });
    }

    fn checked(&self, app: &App, latest: Result<Release, String>) {
        let text = match latest {
            Ok(release) if is_newer(&release.version, VERSION) => {
                let text = trf!("{} hazır", release.version);
                self.found.replace(Some(release));
                app.each_data(|data| data.set_update_waiting(true));
                text
            }
            Ok(_) => tr("En yeni sürümü kullanıyorsun").into(),
            Err(e) => e,
        };
        self.work(app, &text, false);
    }

    fn work(&self, app: &App, text: &str, busy: bool) {
        self.busy.set(busy);
        app.studio.ui.set_update_note(text.into());
        app.studio.ui.set_update_busy(busy);
        app.studio.ui.set_update_ready(self.found.borrow().is_some());
    }
}

fn latest() -> Result<Release, String> {
    let (status, body) = Call { host: "api.github.com", path: RELEASES, ..Default::default() }.send()?;
    match status {
        200 => read(&body, installed_by_package(), on_arm()).ok_or_else(|| tr("Yayınlanan sürüm okunamadı").into()),
        404 => Err(tr("Henüz yayınlanmış bir sürüm yok").into()),
        _ => Err(trf!("GitHub {} döndürdü", status)),
    }
}

/// İşlemci ARM64 mü? Öykünmeyle çalışan x64 Solis de kendi işlemcisininkine geçer.
fn on_arm() -> bool {
    let (mut process, mut machine) = Default::default();
    let known = unsafe { IsWow64Process2(GetCurrentProcess(), &mut process, Some(&mut machine)) };
    known.is_ok() && machine == IMAGE_FILE_MACHINE_ARM64
}

fn read(body: &str, package: bool, arm: bool) -> Option<Release> {
    let body: Value = serde_json::from_str(body).ok()?;
    let version = body["tag_name"].as_str()?.trim_start_matches('v').to_owned();
    numbers(&version)?;
    let find = |name: &str| body["assets"].as_array()?.iter().find(|a| a["name"] == name);
    // MSI'yle kurulan kopya paketle güncellenir. ARM64 dosyası olmayan yayında
    // öykünmeyle çalışanı da olur.
    let file = if package { find(PACKAGE) } else if arm { find(ARM).or_else(|| find(FILE)) } else { find(FILE) }?;
    let path = file["browser_download_url"].as_str().filter(|url| url.starts_with(DOWNLOADS))?.strip_prefix("https://github.com")?;
    let digest = file["digest"].as_str()?.strip_prefix("sha256:")?;
    (digest.len() == 64).then(|| Release { version, path: path.to_owned(), digest: digest.to_lowercase() })
}

fn numbers(version: &str) -> Option<Vec<u32>> {
    let mut all: Vec<u32> = version.split('.').map(|part| part.parse().ok()).collect::<Option<_>>()?;
    // "0.2" ile "0.2.0" aynı sürümdür.
    all.resize(all.len().max(4), 0);
    Some(all)
}

fn is_newer(new: &str, old: &str) -> bool {
    matches!((numbers(new), numbers(old)), (Some(new), Some(old)) if new > old)
}

fn install(release: &Release) -> Result<(), String> {
    let (status, bytes) = Call { host: "github.com", path: &release.path, most: 128 << 20, patient: true, ..Default::default() }.bytes()?;
    if status != 200 {
        return Err(trf!("GitHub {} döndürdü", status));
    }
    // Yarım inmiş ya da değiştirilmiş dosya çalıştırılmaz.
    let package = installed_by_package();
    let magic: &[u8] = if package { &[0xD0, 0xCF, 0x11, 0xE0] } else { b"MZ" };
    if sha256(&bytes).as_ref() != Some(&release.digest) || !bytes.starts_with(magic) {
        return Err(tr("İnen dosya bozuk, kurulmadı").into());
    }
    // Ayarların güncellemeden önceki hali.
    if let Err(e) = config::dir().and_then(|dir| backup::copy(&dir, &dir.join("before-update"))) {
        crate::log(&format!("ayarlar yedeklenemedi: {e}"));
    }
    if package { run_package(&bytes) } else { replace(&bytes) }.map_err(|e| {
        crate::log(&format!("yeni sürüm yerine konamadı: {e}"));
        tr("Yeni sürüm yerine konamadı").into()
    })
}

fn replace(bytes: &[u8]) -> io::Result<()> {
    let current = std::env::current_exe()?;
    let fresh = current.with_extension("indi");
    fs::write(&fresh, bytes)?;
    // Yeni sürüm açılmazsa dönülecek kopya.
    if let Err(e) = fs::copy(&current, current.with_file_name(PREVIOUS)) {
        crate::log(&format!("eski sürüm saklanamadı: {e}"));
    }
    let result = autostart::put_in_place(&fresh, &current);
    let _ = fs::remove_file(&fresh);
    result
}

/// MSI'yle kurulan kopyanın durduğu klasör.
fn package_dir() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Programs").join("Solis"))
}

pub fn is_in(exe: &Path, dir: &Path) -> bool {
    exe.parent().is_some_and(|parent| parent.as_os_str().eq_ignore_ascii_case(dir.as_os_str()))
}

pub fn installed_by_package() -> bool {
    match (std::env::current_exe(), package_dir()) {
        (Ok(exe), Some(dir)) => is_in(&exe, &dir),
        _ => false,
    }
}

/// MSI kendi penceresiyle kurar; bitince (olmasa da) Solis yeniden açılır.
/// Çağıran bunun ardından kapanır.
fn run_package(bytes: &[u8]) -> io::Result<()> {
    let current = std::env::current_exe()?;
    let package = config::dir()?.join(PACKAGE);
    fs::write(&package, bytes)?;
    if let Err(e) = fs::copy(&current, current.with_file_name(PREVIOUS)) {
        crate::log(&format!("eski sürüm saklanamadı: {e}"));
    }
    let line = format!("/c \"msiexec /i \"{}\" /passive /norestart & start \"\" \"{}\"\"", package.display(), current.display());
    Command::new("cmd.exe").raw_arg(line).creation_flags(CREATE_NO_WINDOW.0).spawn()?;
    Ok(())
}

/// Güncellemenin sakladığı önceki sürüm.
pub fn previous() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.with_file_name(PREVIOUS)).filter(|file| file.is_file())
}

/// Şimdiki ile önceki yer değiştirir; aynı düğme geri de döndürür.
fn swap_previous() -> io::Result<()> {
    let current = std::env::current_exe()?;
    let previous = previous().ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    let keep = current.with_extension("takas");
    fs::copy(&current, &keep)?;
    autostart::put_in_place(&previous, &current)?;
    fs::remove_file(&previous)?;
    fs::rename(&keep, &previous)
}

fn sha256(bytes: &[u8]) -> Option<String> {
    let mut out = [0u8; 32];
    let done = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, bytes, &mut out) };
    done.is_ok().then(|| out.iter().map(|b| format!("{b:02x}")).collect())
}

/// Bar kapanır, aynı yerden yeniden açılır.
pub fn restart() -> io::Result<()> {
    let started = std::env::current_exe().and_then(|exe| Command::new(exe).args([AFTER, &std::process::id().to_string()]).spawn());
    match started {
        Ok(_) => _ = slint::quit_event_loop(),
        Err(e) => {
            crate::log(&format!("yeniden başlatılamadı: {e}"));
            return Err(e);
        }
    }
    Ok(())
}

/// Yeniden başlatıldıysa eski kopyanın bitmesini bekler.
pub fn wait_for_old() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [flag, pid] = &args[..]
        && flag == AFTER
        && let Ok(pid) = pid.parse()
        && let Ok(old) = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }
    {
        unsafe {
            WaitForSingleObject(old, 20_000);
            let _ = windows::Win32::Foundation::CloseHandle(old);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_as_numbers() {
        assert!(is_newer("0.10.0", "0.9.9") && is_newer("1.0", "0.9.9"));
        assert!(!is_newer("0.2.0", "0.2") && !is_newer("0.2.0", "0.2.0") && !is_newer("0.1.9", "0.2.0") && !is_newer("beta", "0.2.0"));
    }

    #[test]
    fn a_release_needs_our_file_and_its_digest() {
        let body = |url: &str, digest: &str| {
            format!(r#"{{"tag_name":"v1.2.0","assets":[{{"name":"x.zip"}},{{"name":"solis.exe","browser_download_url":"{url}","digest":"{digest}"}}]}}"#)
        };
        let digest = format!("sha256:{}", "AB".repeat(32));
        let ours = format!("{DOWNLOADS}v1.2.0/solis.exe");
        let release = read(&body(&ours, &digest), false, false).unwrap();
        assert_eq!(release, Release { version: "1.2.0".into(), path: ours["https://github.com".len()..].into(), digest: "ab".repeat(32) });
        assert_eq!(read(&body("https://ornek.com/solis.exe", &digest), false, false), None);
        assert_eq!(read(&body("https://github.com/baska/depo/releases/download/v1.2.0/solis.exe", &digest), false, false), None);
        assert_eq!(read(&body(&ours, ""), false, false), None);
    }

    #[test]
    fn each_processor_gets_its_own_file() {
        let asset = |name: &str| format!(r#"{{"name":"{name}","browser_download_url":"{DOWNLOADS}v2.0.0/{name}","digest":"sha256:{}"}}"#, "ab".repeat(32));
        let path = |assets: &[&str], arm| read(&format!(r#"{{"tag_name":"v2.0.0","assets":[{}]}}"#, assets.iter().map(|a| asset(a)).collect::<Vec<_>>().join(",")), false, arm).unwrap().path;
        assert!(path(&[ARM, FILE], true).ends_with("/solis-arm64.exe") && path(&[ARM, FILE], false).ends_with("/solis.exe"));
        // ARM64 dosyası olmayan yayın.
        assert!(path(&[FILE], true).ends_with("/solis.exe"));
        assert_eq!(on_arm(), cfg!(target_arch = "aarch64"));
    }

    #[test]
    fn digests_match_the_standard() {
        assert_eq!(sha256(b"abc").unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn only_the_packaged_folder_counts_as_packaged() {
        let dir = Path::new("C:\\Users\\a\\AppData\\Local\\Programs\\Solis");
        assert!(is_in(Path::new("c:\\users\\a\\appdata\\local\\programs\\solis\\solis.exe"), dir));
        assert!(!is_in(Path::new("C:\\Users\\a\\.solis\\bin\\solis.exe"), dir));
    }
}
