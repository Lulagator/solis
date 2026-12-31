//! Ayarları bir klasöre kopyalar ve geri alır: görünüş, yerleşim, sabitlenen ve
//! gizlenen uygulamalar, düğme resimleri. Parolalar ve kopyalama geçmişi gitmez.

use std::path::{Path, PathBuf};
use std::{fs, io};

use crate::config::Config;

/// Dışa aktarılan klasörün adı.
const FOLDER: &str = "Solis settings";
const FILES: [&str; 9] = ["config.toml", "layout.toml", "layout-classic.toml", "pins.toml", "looks.toml", "start.toml", "weather.toml", "widgets.toml", "tools.toml"];
const BUTTONS: &str = "start-buttons";

pub fn copy(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for name in FILES {
        if from.join(name).is_file() {
            fs::copy(from.join(name), to.join(name))?;
        }
    }
    if from.join(BUTTONS).is_dir() {
        fs::create_dir_all(to.join(BUTTONS))?;
        for entry in fs::read_dir(from.join(BUTTONS))? {
            let entry = entry?;
            if entry.file_type()?.is_file() {
                fs::copy(entry.path(), to.join(BUTTONS).join(entry.file_name()))?;
            }
        }
    }
    Ok(())
}

/// `chosen` içine kopyalar; oluşan klasör döner.
pub fn export(dir: &Path, chosen: &Path) -> io::Result<PathBuf> {
    let to = chosen.join(FOLDER);
    copy(dir, &to)?;
    Ok(to)
}

/// Seçilen klasördeki (ya da içindeki dışa aktarılmış) ayarları alır. Önce
/// şimdikiler `before-import`a saklanır. Ayar yoksa hiçbir şeye dokunmaz.
pub fn import(dir: &Path, chosen: &Path) -> io::Result<()> {
    let from = [chosen.to_owned(), chosen.join(FOLDER)]
        .into_iter()
        .find(|from| from.join("config.toml").is_file() && Config::load(&from.join("config.toml")).is_ok())
        .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    copy(dir, &dir.join("before-import"))?;
    copy(&from, dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_go_out_and_come_back_and_the_rest_stays() {
        let root = std::env::temp_dir().join(format!("solis-backup-{}", std::process::id()));
        let (dir, out) = (root.join("dir"), root.join("out"));
        fs::create_dir_all(dir.join(BUTTONS)).unwrap();
        Config::default().save(&dir.join("config.toml")).unwrap();
        fs::write(dir.join("pins.toml"), "old").unwrap();
        fs::write(dir.join(BUTTONS).join("a.png"), "a").unwrap();
        fs::write(dir.join("solis.log"), "log").unwrap();
        let made = export(&dir, &out).unwrap();
        assert!(made.join(BUTTONS).join("a.png").is_file() && !made.join("solis.log").exists());
        fs::write(dir.join("pins.toml"), "new").unwrap();
        assert!(import(&dir, &root.join("yok")).is_err());
        import(&dir, &out).unwrap();
        assert_eq!(fs::read_to_string(dir.join("pins.toml")).unwrap(), "old");
        assert_eq!(fs::read_to_string(dir.join("before-import").join("pins.toml")).unwrap(), "new");
        fs::remove_dir_all(root).unwrap();
    }
}
