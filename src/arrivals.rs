//! İnen dosyalar: İndirilenler klasörüne bitmiş bir dosya gelince adada belirir.
//! Tıklanınca açılır, tutulup sürüklenince istenen yere bırakılır.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use windows::Win32::Storage::FileSystem::{FILE_SHARE_DELETE, FILE_SHARE_READ};
use windows::Win32::UI::Shell::{AssocIsDangerous, FOLDERID_Downloads};
use windows::core::HSTRING;

use crate::lang::tr;
use crate::notice::News;
use crate::recent::{self, File};
use crate::{App, Flash, catalog, launch, menu, on_app, watch};

/// Bundan önce değişmiş dosya yeni inmemiştir, oraya taşınmıştır.
const FRESH: Duration = Duration::from_secs(120);
const SHOWN: Duration = Duration::from_secs(9);
/// Tıklanınca çalışmak yerine klasöründe gösterilenler; Windows'un tehlikeli
/// saydıklarına ek.
const PROGRAMS: [&str; 34] = [
    "exe", "msi", "msix", "msixbundle", "appx", "appxbundle", "msu", "bat", "cmd", "com", "pif", "ps1", "psm1", "psd1", "vbs", "vbe", "js", "jse", "wsf", "wsh", "jar", "py", "pyw", "scr", "cpl", "msc",
    "reg", "inf", "lnk", "url", "scf", "hta", "appref-ms", "appinstaller",
];

#[derive(Default)]
pub struct Arrivals {
    watching: Cell<bool>,
    known: RefCell<HashSet<String>>,
}

/// Deneme kopyası kullanıcının gerçek indirilenlerine bakmaz.
fn folder() -> Option<PathBuf> {
    if crate::autostart::testing() {
        let own = crate::config::dir().ok()?.join("inenler");
        std::fs::create_dir_all(&own).ok()?;
        return Some(own);
    }
    recent::known(&FOLDERID_Downloads)
}

/// Bitmiş dosyalar. Firefox önce boş bir dosya açar, asıl dosya `.part` ile iner.
fn finished(folder: &Path) -> Vec<File> {
    // Başkası yazarken paylaşmadan okumak istemek geri çevrilir: dosya daha iniyordur.
    let settled = |path: &str| std::fs::OpenOptions::new().read(true).share_mode((FILE_SHARE_READ | FILE_SHARE_DELETE).0).open(path).is_ok();
    let whole = |file: &File| std::fs::metadata(&file.path).is_ok_and(|m| m.len() > 0) && !Path::new(&format!("{}.part", file.path)).exists() && settled(&file.path);
    let mut files = recent::finished_in(folder.to_owned(), 5);
    files.retain(whole);
    files
}

pub fn is_program(path: &str) -> bool {
    Path::new(path).extension().is_some_and(|end| {
        let end = end.to_string_lossy().to_lowercase();
        PROGRAMS.contains(&end.as_str()) || unsafe { AssocIsDangerous(&HSTRING::from(format!(".{end}"))) }.as_bool()
    })
}

impl Arrivals {
    pub fn sync(&self, app: &App) {
        if !app.bar.config().show_downloads || self.watching.replace(true) {
            return;
        }
        let Some(folder) = folder() else { return };
        catalog::worker(move || {
            // Zaten orada olanlar yeni sayılmaz.
            let before = recent::finished_in(folder.clone(), usize::MAX).into_iter().map(|f| f.path).collect();
            on_app(move |app| {
                app.arrivals.known.replace(before);
                let from = folder.clone();
                watch::directory(&folder, |_| true, move || {
                    // Tarayıcı dosyanın adını koyup son satırlarını yazsın.
                    std::thread::sleep(Duration::from_millis(400));
                    let files = finished(&from);
                    on_app(move |app| app.arrivals.look(app, files));
                });
            });
        });
    }

    fn look(&self, app: &App, files: Vec<File>) {
        let mut known = self.known.borrow_mut();
        let fresh: Vec<File> = files.into_iter().filter(|f| known.insert(f.path.clone()) && f.changed.elapsed().is_ok_and(|age| age < FRESH)).collect();
        drop(known);
        if let Some(file) = fresh.into_iter().next().filter(|_| app.bar.config().show_downloads) {
            show(app, file);
        }
    }
}

fn open(path: &str) {
    if is_program(path) { menu::reveal(path) } else { launch(path) }
}

fn show(app: &App, file: File) {
    let hue = 150.0;
    let flash = Flash { glyph: "\u{E896}".into(), title: file.name.as_str().into(), text: tr("İndi. Tıkla aç, tutup sürükle.").into(), hue, drags: true, ..Default::default() };
    let path = file.path.clone();
    if app.live.offer(app, flash, Some(file.path.clone()), Some(Box::new(move |_| open(&path))), SHOWN) {
        return app.live.carry(file.path);
    }
    let (path, name) = (file.path.clone(), if is_program(&file.path) { tr("Göster") } else { tr("Aç") });
    app.notice.show(app, News { glyph: "\u{E896}", program: Some(file.path), name: file.name, detail: tr("Dosya indi").into(), hue, action: Some((name, Box::new(move |_| open(&path)))), ..Default::default() });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unfinished_downloads_wait() {
        let dir = std::env::temp_dir().join(format!("solis-inen-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, text) in [("a.pdf", "x"), ("b.zip", ""), ("c.iso", "x"), ("c.iso.part", "x"), ("d.exe.crdownload", "x")] {
            std::fs::write(dir.join(name), text).unwrap();
        }
        let names: Vec<String> = finished(&dir).into_iter().map(|f| f.name).collect();
        assert_eq!(names, ["a.pdf"]);
        // Yazan program dosyayı kapatana kadar beklenir.
        let writer = std::fs::OpenOptions::new().append(true).open(dir.join("a.pdf")).unwrap();
        assert!(finished(&dir).is_empty());
        drop(writer);
        assert_eq!(finished(&dir).len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(is_program("C:\\x\\Kur.EXE") && !is_program("C:\\x\\resim.png"));
    }
}
