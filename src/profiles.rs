//! Kullanıma göre ayrı bar düzenleri: iş, oyun, okul. Her profil kendi
//! widget'larını, panelini ve görünüşünü hatırlar.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::lang::tr;
use crate::cards::line;
use crate::config::{Align, Config};
use crate::layout::Layout;
use crate::store::{Store, drop_row};
use crate::themes::{Accent, Shape, Style, Surface, Theme};
use crate::widgets::Card;
use crate::{App, CardState, Line, change_config};

const MOST: usize = 12;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    theme: Theme,
    accent: Accent,
    shape: Shape,
    surface: Surface,
    #[serde(default)]
    style: Style,
    #[serde(default)]
    align: Align,
    solid: u32,
    height: u32,
    layout: Layout,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Book {
    /// Şu an barda olan profil.
    active: String,
    profiles: Vec<Profile>,
}

impl Profile {
    fn of(name: &str, layout: Layout, c: Config) -> Self {
        Self { name: name.into(), theme: c.theme, accent: c.accent, shape: c.shape, surface: c.surface, style: c.style, align: c.align, solid: c.solid, height: c.height, layout: Layout { classic: false, ..layout } }
    }

    /// Profil yalnızca görünüşü değiştirir; tuşlar ve başlangıç gibi ayarlar herkeste aynı kalır.
    fn dress(&self, c: &mut Config) {
        (c.theme, c.accent, c.shape, c.surface, c.style, c.align, c.solid, c.height) = (self.theme, self.accent, self.shape, self.surface, self.style, self.align, self.solid, self.height);
    }
}

impl Book {
    /// Barda yapılan değişiklikler, ayrılmadan önce açık profile yazılır.
    fn keep(&mut self, layout: Layout, config: Config) {
        if let Some(profile) = self.profiles.iter_mut().find(|p| p.name == self.active) {
            *profile = Profile::of(&profile.name, layout, config);
        }
    }

    /// Barın şu anki hali yeni profil olur.
    fn add(&mut self, name: &str, layout: Layout, config: Config) -> bool {
        if name.is_empty() || self.profiles.len() >= MOST || self.profiles.iter().any(|p| p.name == name) {
            return false;
        }
        self.keep(layout.clone(), config);
        self.profiles.push(Profile::of(name, layout, config));
        self.active = name.into();
        true
    }

    fn switch(&mut self, row: usize, layout: Layout, config: Config) -> Option<Profile> {
        let name = self.profiles.get(row)?.name.clone();
        if name == self.active {
            return None;
        }
        self.keep(layout, config);
        self.active = name;
        self.profiles.get(row).cloned()
    }
}

pub struct Profiles(Store<Book>);

/// Dosyadaki ayarlar. Bar yenisini biraz sonra uygular; art arda iki geçişte
/// bardakini okumak, bir profilin renklerini ötekine yazardı.
fn now(app: &App) -> (Layout, Config) {
    let config = Config::load(&app.config_path).unwrap_or_else(|_| app.bar.config());
    app.board.dress(&config);
    (app.board.layout(), config)
}

impl Profiles {
    pub fn new(dir: &Path) -> Self {
        Self(Store::new(dir, "profiles.toml", "profiller"))
    }

    pub fn reload(&self) -> bool {
        self.0.reload()
    }

    /// Adı ve açık olup olmadığı.
    pub fn names(&self) -> Vec<(String, bool)> {
        let book = self.0.get();
        book.profiles.iter().map(|p| (p.name.clone(), p.name == book.active)).collect()
    }

    pub fn active(&self) -> Option<String> {
        self.names().into_iter().find(|(_, on)| *on).map(|(name, _)| name)
    }

    /// Aynı adda profil varsa ona geçilir.
    pub fn add(&self, app: &App, name: &str) {
        let name = name.trim();
        if let Some(row) = self.names().iter().position(|(n, _)| n == name) {
            return self.switch(app, row);
        }
        let (layout, config) = now(app);
        if !self.0.change(|book| book.add(name, layout, config)) && !name.is_empty() {
            crate::cards::tell(app, tr("Profil eklenemedi"), trf!("En çok {} profil olabilir", MOST));
        }
        self.changed(app);
    }

    pub fn remove(&self, app: &App, row: usize) {
        self.0.change(|book| drop_row(&mut book.profiles, row));
        self.changed(app);
    }

    pub fn switch(&self, app: &App, row: usize) {
        let (layout, config) = now(app);
        let profile = self.0.change(|book| book.switch(row, layout, config));
        if let Some(profile) = profile {
            app.board.replace(profile.layout.clone(), profile.surface.is_classic());
            change_config(app, |config| profile.dress(config));
            // Geri alma, bir profilin düzenini ötekine taşımasın.
            app.studio.forget_steps();
        }
        self.changed(app);
    }

    /// Bardaki widget'a dönen tekerlek sıradaki profile geçer.
    pub fn step(&self, app: &App, by: i32) {
        let names = self.names();
        match names.iter().position(|(_, on)| *on) {
            Some(at) => self.switch(app, crate::cards::step(at, by, names.len())),
            // Açık olan silinmişti.
            None => self.switch(app, 0),
        }
    }

    fn changed(&self, app: &App) {
        app.tiles.show_profile(app);
        app.cards.refresh_only(app, &[Card::Profiles]);
    }

    pub fn card(&self) -> (CardState, Vec<Line>) {
        let lines = self.names().into_iter().map(|(name, on)| Line { on, detail: if on { tr("Açık") } else { "" }.into(), ..line("\u{E748}", name) }).collect();
        let state = CardState {
            ask: tr("Barı yeni adla kaydet, Enter").into(),
            note: tr("Barın şu anki hali ilk profilin olur. Sonra ikinciyi ekle, barı değiştir; her profil kendi halini hatırlar.").into(),
            value: -1.0,
            ..Default::default()
        };
        (state, lines)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::Kind;

    #[test]
    fn every_profile_remembers_its_own_bar() {
        let (plain, mut busy) = (Layout::default(), Layout::default());
        busy.left.push(Kind::Ram);
        let config = Config::default();
        let tall = Config { height: 60, ..config };
        let mut book = Book::default();
        assert!(book.add("İş", plain.clone(), config));
        assert!(!book.add("İş", plain.clone(), config) && !book.add("", plain.clone(), config));
        assert!(book.add("Oyun", plain.clone(), config));
        // Oyundayken bar değişti; işe dönünce eski hal gelir, oyun yenisini saklar.
        let work = book.switch(0, busy.clone(), tall).unwrap();
        assert_eq!((work.layout, work.height), (plain.clone(), config.height));
        assert!(book.switch(0, plain.clone(), config).is_none());
        let game = book.switch(1, plain, config).unwrap();
        let mut dressed = Config { start_with_windows: false, ..config };
        game.dress(&mut dressed);
        assert_eq!((game.layout, dressed.height, dressed.start_with_windows), (busy, 60, false));
        assert_eq!(toml::from_str::<Book>(&toml::to_string(&book).unwrap()).unwrap(), book);
    }
}
