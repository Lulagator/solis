//! Son açılan dosyalar ve son indirilenler. Yavaş olabilir, arayüz iş
//! parçacığında çağrılmaz.

use crate::lang::tr;
use std::fs;
use std::path::PathBuf;
use std::time::SystemTime;

use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::*;
use windows::core::GUID;

#[derive(Clone, Debug, PartialEq)]
pub struct File {
    pub name: String,
    pub path: String,
    pub changed: SystemTime,
}

pub fn known(id: &GUID) -> Option<PathBuf> {
    unsafe {
        let path = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let text = path.to_string().ok();
        CoTaskMemFree(Some(path.0.cast()));
        text.map(PathBuf::from)
    }
}

fn list(folder: PathBuf, keep: impl Fn(&str) -> Option<String>, limit: usize) -> Vec<File> {
    let mut files: Vec<File> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let info = entry.metadata().ok()?;
            let name = keep(&entry.file_name().to_string_lossy()).filter(|_| info.is_file())?;
            Some(File { name, path: entry.path().to_string_lossy().into_owned(), changed: info.modified().ok()? })
        })
        .collect();
    files.sort_by_key(|f| std::cmp::Reverse(f.changed));
    files.truncate(limit);
    files
}

pub fn downloads(limit: usize) -> Vec<File> {
    known(&FOLDERID_Downloads).map(|folder| finished_in(folder, limit)).unwrap_or_default()
}

/// Klasördeki inmesi bitmiş dosyalar, en yenisi başta.
pub fn finished_in(folder: PathBuf, limit: usize) -> Vec<File> {
    list(folder, finished_download, limit)
}

/// Windows her açılan dosya için bir kısayol bırakır; kısayolu açmak dosyayı açar.
pub fn opened(limit: usize) -> Vec<File> {
    known(&FOLDERID_Recent).map(|folder| list(folder, shortcut_name, limit)).unwrap_or_default()
}

fn finished_download(name: &str) -> Option<String> {
    let lower = name.to_lowercase();
    let unfinished = [".crdownload", ".part", ".partial", ".tmp", ".opdownload", ".ini"].iter().any(|end| lower.ends_with(end));
    (!unfinished && !name.starts_with('.')).then(|| name.to_owned())
}

/// Klasör ve ayar kısayollarının adında uzantı olmaz, onlar listeye girmez.
fn shortcut_name(name: &str) -> Option<String> {
    let name = name.strip_suffix(".lnk")?;
    let (stem, end) = name.rsplit_once('.')?;
    (!stem.is_empty() && !stem.contains("://") && (1..=5).contains(&end.len()) && end.chars().all(|c| c.is_ascii_alphanumeric()))
        .then(|| name.to_owned())
}

/// "3 dk önce", "2 sa önce", "4 gün önce".
pub fn ago(at: SystemTime) -> String {
    let minutes = at.elapsed().map_or(0, |d| d.as_secs() / 60);
    match minutes {
        0 => tr("Az önce").into(),
        1..60 => trf!("{} dk önce", minutes),
        60..1440 => trf!("{} sa önce", minutes / 60),
        _ => trf!("{} gün önce", minutes / 1440),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_finished_files_are_listed() {
        assert_eq!(finished_download("rapor.pdf"), Some("rapor.pdf".into()));
        assert_eq!(finished_download("film.mkv.crdownload"), None);
        assert_eq!(finished_download("desktop.ini"), None);
        assert_eq!(shortcut_name("ödev.docx.lnk"), Some("ödev.docx".into()));
        assert_eq!(shortcut_name("Belgeler.lnk"), None);
        assert_eq!(shortcut_name("ms-settings:display.lnk"), None);
    }
}
