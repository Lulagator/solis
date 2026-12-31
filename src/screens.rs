//! Ekrana göre ayrılan widget'lar. Bütün barlar aynı yerleşimi kullanır; burada
//! hangi ekranda hangilerinin gizlendiği durur. Dosyası `.solis\\screens.toml`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::widgets::Kind;

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Hidden {
    /// Ekranın kimliği ve orada görünmeyen widget'lar.
    #[serde(default)]
    hidden: BTreeMap<String, Vec<String>>,
}

fn name(kind: Kind) -> String {
    format!("{kind:?}").to_lowercase()
}

pub fn file(dir: &Path) -> PathBuf {
    dir.join("screens.toml")
}

impl Hidden {
    pub fn open(dir: &Path) -> Self {
        let file = file(dir);
        match crate::config::read_at_start(&file).and_then(|text| text.map_or_else(|| Ok(Self::default()), |text| toml::from_str(&text).map_err(std::io::Error::other))) {
            Ok(hidden) => hidden,
            Err(e) => {
                crate::log(&format!("ekranlara göre gizlenenler okunamadı: {e}"));
                crate::config::set_aside(&file);
                Self::default()
            }
        }
    }

    pub fn save(&self, dir: &Path) {
        crate::config::save_toml(&file(dir), self, "ekranlara göre gizlenenler");
    }

    /// Bilinmeyen adlar atlanır ama dosyada kalır.
    pub fn on(&self, screen: &str) -> Vec<Kind> {
        let names = self.hidden.get(screen).map(Vec::as_slice).unwrap_or_default();
        Kind::ALL.iter().copied().filter(|kind| names.contains(&name(*kind))).collect()
    }

    pub fn set(&mut self, screen: &str, kind: Kind, hide: bool) {
        let names = self.hidden.entry(screen.to_owned()).or_default();
        names.retain(|n| *n != name(kind));
        if hide {
            names.push(name(kind));
        }
        self.hidden.retain(|_, names| !names.is_empty());
    }

    /// Bardan bütünüyle kaldırılan, geri eklenince her ekranda görünsün.
    pub fn forget(&mut self, kind: Kind) -> bool {
        let before = self.hidden.values().map(Vec::len).sum::<usize>();
        self.hidden.values_mut().for_each(|names| names.retain(|n| *n != name(kind)));
        self.hidden.retain(|_, names| !names.is_empty());
        before != self.hidden.values().map(Vec::len).sum::<usize>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_screen_hides_its_own() {
        let mut hidden = Hidden::default();
        hidden.set("A", Kind::Weather, true);
        hidden.set("A", Kind::Weather, true);
        hidden.set("B", Kind::Clock, true);
        let read: Hidden = toml::from_str(&toml::to_string(&hidden).unwrap()).unwrap();
        assert_eq!(read, hidden);
        assert_eq!((read.on("A"), read.on("B"), read.on("C")), (vec![Kind::Weather], vec![Kind::Clock], vec![]));
        hidden.set("A", Kind::Weather, false);
        assert!(hidden.on("A").is_empty() && !hidden.hidden.contains_key("A"));
        assert!(hidden.forget(Kind::Clock) && !hidden.forget(Kind::Clock) && hidden == Hidden::default());
    }
}
