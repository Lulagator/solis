//! Bara sabitlenen klasör, sürücü ya da paylaşım: tıklayınca içindekiler listelenir.
//! Uyuyan bir ağ sürücüsü barı bekletmesin diye okuma ayrı iş parçacığındadır.

use std::os::windows::fs::MetadataExt;

use crate::lang::tr;
use crate::menu::{Item, header, item, separator};
use crate::{App, catalog, launch, on_app};

/// Sabitlenen klasörün program adının başı.
pub const PREFIX: &str = "dir:";
/// Listede duran en çok kayıt; gerisi Gezgin'de.
const SHOWN: usize = 15;
/// `FILE_ATTRIBUTE_HIDDEN` ve `FILE_ATTRIBUTE_SYSTEM`.
const UNSEEN: u32 = 0x2 | 0x4;

/// `D:\` gibi bir sürücünün dosya adı yoktur, adı yoludur.
pub fn name(path: &str) -> String {
    path.trim_end_matches('\\').rsplit('\\').next().unwrap_or(path).to_owned()
}

/// Önce klasörler, sonra dosyalar, ikisi de ada göre.
fn sort(entries: &mut [(bool, String)]) {
    entries.sort_by_cached_key(|(folder, name)| (!folder, name.to_lowercase()));
}

fn read(path: &str) -> std::io::Result<Vec<(bool, String)>> {
    let mut entries: Vec<(bool, String)> = std::fs::read_dir(path)?
        .flatten()
        .filter_map(|entry| {
            let info = entry.metadata().ok()?;
            (info.file_attributes() & UNSEEN == 0).then(|| (info.is_dir(), entry.file_name().to_string_lossy().into_owned()))
        })
        .collect();
    sort(&mut entries);
    Ok(entries)
}

/// Seçtirip bara sabitler.
pub fn pin() {
    catalog::worker(|| {
        let Some(path) = crate::looks::choose(true) else { return };
        let path = path.to_string_lossy().into_owned();
        on_app(move |app| {
            let program = format!("{PREFIX}{path}");
            if !app.apps.is_pinned(&program) {
                app.apps.toggle_pin(&program, &name(&path));
            }
        });
    });
}

pub fn open(path: String) {
    catalog::worker(move || {
        let found = read(&path);
        on_app(move |app| match found {
            Ok(entries) => app.menu.open(app, items(&path, entries)),
            Err(e) => {
                crate::log(&format!("klasör okunamadı ({e}): {path}"));
                app.notice.show(app, crate::notice::News { glyph: "\u{E783}", name: tr("Açılamadı").into(), detail: name(&path), ..Default::default() });
            }
        });
    });
}

fn items(path: &str, entries: Vec<(bool, String)>) -> Vec<Item> {
    let mut items = vec![header(Default::default(), "\u{E8B7}", name(path))];
    for (folder, entry) in entries.into_iter().take(SHOWN) {
        let full = format!("{}\\{entry}", path.trim_end_matches('\\'));
        items.push(item(if folder { "\u{E8B7}" } else { "\u{E8A5}" }, entry, move |_| launch(&full)));
    }
    items.push(separator());
    items.push(explore(path));
    items
}

fn explore(path: &str) -> Item {
    let path = path.to_owned();
    item("\u{E838}", tr("Explorer'da aç"), move |_| launch(&path))
}

/// Sabitlenen klasöre sağ tıklanınca.
pub fn pin_items(_app: &App, program: &str, path: &str) -> Vec<Item> {
    let program = program.to_owned();
    vec![explore(path), item("\u{E77A}", tr("Sabitlemeyi kaldır"), move |app| app.apps.toggle_pin(&program, ""))]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_come_first_by_name() {
        let mut entries = vec![(false, "a.txt".to_owned()), (true, "Zoo".to_owned()), (false, "B.txt".to_owned()), (true, "apps".to_owned())];
        sort(&mut entries);
        assert_eq!(entries.iter().map(|e| e.1.as_str()).collect::<Vec<_>>(), ["apps", "Zoo", "a.txt", "B.txt"]);
    }

    #[test]
    fn drives_and_shares_are_named() {
        assert_eq!(name("C:\\Users\\x\\Downloads"), "Downloads");
        assert_eq!(name("D:\\"), "D:");
        assert_eq!(name("\\\\nas\\media"), "media");
    }
}
