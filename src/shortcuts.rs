//! Kullanıcının verdiği kısayollar: her işe istediği tuşlar. Tuşları Windows'un
//! kendi kısayol kaydı dinler; klavye kancası yalnızca tuş seçilirken çalışır.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::Path;

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

use crate::layout::KEYS;
use crate::lang::tr;
use crate::store::Store;
use crate::widgets::Kind;
use crate::{App, ShortcutRow, cards, keys, tuck};

/// Birlikte basılan tuşlar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Combo {
    pub mods: u8,
    pub key: u16,
}

pub const ALT: u8 = 1;
pub const CTRL: u8 = 2;
pub const SHIFT: u8 = 4;
pub const WIN: u8 = 8;
const MODS: [(u8, &str); 4] = [(WIN, "win"), (CTRL, "ctrl"), (ALT, "alt"), (SHIFT, "shift")];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Job {
    Widget(Kind),
    Next,
    Previous,
}

/// Kısayol verilebilen işler, listedeki sırasıyla.
fn jobs() -> Vec<Job> {
    use Kind::*;
    let first = [Start, QuickPanel, Edit, Desktop, Volume, Mic, Music].map(Job::Widget);
    // Sonucu yalnızca kendi düğmesinde görünenler kısayolla işe yaramaz.
    let rest = KEYS.iter().filter(|kind| !matches!(kind, Dice | Coin | Decide)).map(|kind| Job::Widget(*kind));
    first.into_iter().chain([Job::Next, Job::Previous]).chain(rest).collect()
}

impl Job {
    /// Dosyadaki adı.
    fn id(self) -> String {
        match self {
            Self::Widget(kind) => format!("{kind:?}").to_lowercase(),
            Self::Next => "next".into(),
            Self::Previous => "previous".into(),
        }
    }

    fn face(self) -> (&'static str, &'static str) {
        match self {
            Self::Widget(Kind::Volume) => ("\u{E995}", tr("Sesi kapat veya aç")),
            Self::Widget(Kind::Mic) => ("\u{E720}", tr("Mikrofonu kapat veya aç")),
            Self::Widget(Kind::Music) => ("\u{E768}", tr("Müziği oynat veya duraklat")),
            Self::Widget(Kind::Desktop) => ("\u{E7F4}", tr("Masaüstünü göster")),
            Self::Widget(Kind::Edit) => ("\u{E70F}", tr("Barı düzenle")),
            Self::Widget(kind) => (kind.info().glyph, kind.info().title),
            Self::Next => ("\u{E893}", tr("Sonraki parça")),
            Self::Previous => ("\u{E892}", tr("Önceki parça")),
        }
    }

    fn run(self, app: &App) {
        app.twins.sit_by_pointer(app);
        if self == Self::Widget(Kind::Start) { tuck::summon(app, app.here()) } else { tuck::reveal(app, app.here()) }
        match self {
            Self::Widget(Kind::Start) => app.search.toggle(app, true),
            Self::Widget(Kind::QuickPanel) => {
                let center = app.board.center_of(Kind::QuickPanel).unwrap_or(app.bar_length() / 2.0);
                app.quick.toggle(app, center);
            }
            Self::Widget(Kind::Volume) => app.quick.mute_by_key(app),
            Self::Widget(kind) => _ = app.tiles.key(app, kind),
            Self::Next => app.island.skip_music(true),
            Self::Previous => app.island.skip_music(false),
        }
    }
}

impl Combo {
    pub fn parse(text: &str) -> Option<Self> {
        let mut combo = Self { mods: 0, key: 0 };
        for part in text.to_lowercase().split('+').map(str::trim) {
            if let Some((bit, _)) = MODS.iter().find(|(_, name)| *name == part) {
                combo.mods |= bit;
            } else if combo.key != 0 {
                return None;
            } else if let [c @ (b'a'..=b'z' | b'0'..=b'9')] = part.as_bytes() {
                combo.key = c.to_ascii_uppercase() as u16;
            } else if let Some(code) = part.strip_prefix("vk") {
                combo.key = u16::from_str_radix(code, 16).ok().filter(|code| (1..255).contains(code))?;
            } else {
                let number: u16 = part.strip_prefix('f')?.parse().ok()?;
                combo.key = VK_F1.0 + (1..=24).contains(&number).then_some(number)? - 1;
            }
        }
        (combo.key != 0).then_some(combo)
    }

    fn id(self) -> String {
        let key = match self.key {
            0x30..=0x39 | 0x41..=0x5A => (self.key as u8 as char).to_ascii_lowercase().to_string(),
            code if (VK_F1.0..=VK_F24.0).contains(&code) => format!("f{}", code - VK_F1.0 + 1),
            code => format!("vk{code:02x}"),
        };
        MODS.iter().filter(|(bit, _)| self.mods & bit != 0).map(|(_, name)| name.to_string()).chain([key]).collect::<Vec<_>>().join("+")
    }

    /// Ekranda görünen adı; tuşun adı klavye düzeninden gelir.
    fn name(self) -> String {
        let key = match self.key {
            0x30..=0x39 => (self.key as u8 as char).to_string(),
            code if (VK_F1.0..=VK_F24.0).contains(&code) => format!("F{}", code - VK_F1.0 + 1),
            code => key_name(code),
        };
        let mods = [(WIN, "Win"), (CTRL, "Ctrl"), (ALT, "Alt"), (SHIFT, "Shift")];
        mods.iter().filter(|(bit, _)| self.mods & bit != 0).map(|(_, name)| name.to_string()).chain([key]).collect::<Vec<_>>().join(" + ")
    }

    /// Bu tuşlar kısayol olamıyorsa sebebi. `writes`: AltGr ile yazdığı harf.
    fn trouble(self, writes: Option<char>) -> Option<String> {
        let strong = self.mods & (CTRL | ALT | WIN) != 0;
        let volume = matches!(VIRTUAL_KEY(self.key), VK_VOLUME_MUTE | VK_VOLUME_DOWN | VK_VOLUME_UP);
        let lone = !volume && ((VK_F13.0..=VK_F24.0).contains(&self.key) || (VK_BROWSER_BACK.0..=VK_LAUNCH_APP2.0).contains(&self.key));
        if !strong && !lone {
            return Some(tr("Yanında Ctrl, Alt veya Win de basılı olsun").into());
        }
        let key = VIRTUAL_KEY(self.key);
        let daily = self.mods == CTRL && matches!(key, VK_A | VK_C | VK_V | VK_X | VK_Z | VK_Y | VK_S | VK_F)
            || self.mods == ALT && matches!(key, VK_F4 | VK_TAB | VK_ESCAPE | VK_SPACE);
        if daily {
            return Some(tr("Bu tuşlar her programda gerekli").into());
        }
        // AltGr, Ctrl ve Alt'ın birlikte basılmasıdır: Türkçe klavyede @ böyle yazılır.
        writes.filter(|_| self.mods & (CTRL | ALT) == CTRL | ALT && self.mods & WIN == 0).map(|c| trf!("Bu tuşlar {} yazıyor, başka bir tuş seç", c))
    }

    fn writes(self) -> Option<char> {
        let mut state = [0u8; 256];
        for key in [VK_CONTROL, VK_MENU] {
            state[key.0 as usize] = 0x80;
        }
        if self.mods & SHIFT != 0 {
            state[VK_SHIFT.0 as usize] = 0x80;
        }
        let mut out = [0u16; 4];
        // 4: klavyenin bekleyen aksan durumuna dokunma.
        let count = unsafe { ToUnicodeEx(self.key as u32, MapVirtualKeyW(self.key as u32, MAPVK_VK_TO_VSC), &state, &mut out, 4, Some(GetKeyboardLayout(0))) };
        (count != 0).then(|| char::from_u32(out[0] as u32)).flatten().filter(|c| !c.is_control())
    }
}

fn key_name(key: u16) -> String {
    let scan = unsafe { MapVirtualKeyW(key as u32, MAPVK_VK_TO_VSC_EX) };
    let extended = scan >> 8 == 0xE0;
    let mut text = [0u16; 40];
    let len = unsafe { GetKeyNameTextW(((scan & 0xFF) << 16 | (extended as u32) << 24) as i32, &mut text) };
    if len > 0 { String::from_utf16_lossy(&text[..len as usize]) } else { format!("{key:02X}") }
}

pub struct Shortcuts {
    kept: Store<BTreeMap<String, String>>,
    jobs: Vec<Job>,
    /// Windows'a kayıtlı işler; sıra numaraları kaydın da numarasıdır.
    live: RefCell<Vec<usize>>,
    /// Tuş bekleyen iş.
    waiting: Cell<Option<usize>>,
    /// Bir işin yanında duran uyarı.
    notes: RefCell<BTreeMap<usize, String>>,
}

impl Shortcuts {
    pub fn new(dir: &Path) -> Self {
        Self { kept: Store::new(dir, "shortcuts.toml", "kısayollar"), jobs: jobs(), live: RefCell::default(), waiting: Cell::default(), notes: RefCell::default() }
    }

    pub fn reload(&self) -> bool {
        self.kept.reload()
    }

    fn combo(&self, row: usize) -> Option<Combo> {
        Combo::parse(self.kept.get().get(&self.jobs.get(row)?.id())?)
    }

    /// Bütün kısayolları Windows'a baştan kaydeder.
    pub fn sync(&self, app: &App) {
        let hwnd = app.bar.hwnd();
        for row in self.live.take() {
            let _ = unsafe { UnregisterHotKey(Some(hwnd), row as i32 + 1) };
        }
        self.notes.borrow_mut().clear();
        for row in 0..self.jobs.len() {
            let Some(combo) = self.combo(row) else { continue };
            if register(hwnd, row, combo) {
                self.live.borrow_mut().push(row);
            } else {
                self.notes.borrow_mut().insert(row, tr("Bu tuşları Windows ya da başka bir program kullanıyor").into());
            }
        }
        self.show(app);
    }

    pub fn show(&self, app: &App) {
        let notes = self.notes.borrow();
        app.studio.ui.set_shortcuts(cards::list((0..self.jobs.len()).map(|row| {
            let (glyph, name) = self.jobs[row].face();
            ShortcutRow { glyph: glyph.into(), name: name.into(), keys: self.combo(row).map(Combo::name).unwrap_or_default().into(), note: notes.get(&row).map(String::as_str).unwrap_or_default().into() }
        }).collect()));
        app.studio.ui.set_recording(self.waiting.get().map_or(-1, |row| row as i32));
    }

    /// Bu iş için tuş beklenir; `None` beklemeyi bırakır.
    pub fn record(&self, app: &App, row: Option<usize>) {
        if self.waiting.replace(row) == row {
            return;
        }
        if let Some(row) = row {
            self.notes.borrow_mut().remove(&row);
        }
        keys::record(row.is_some());
        self.show(app);
    }

    /// Beklenen tuşlara basıldı.
    pub fn recorded(&self, app: &App, combo: Combo) {
        let Some(row) = self.waiting.get() else { return };
        self.record(app, None);
        let bare = combo.mods == 0;
        if bare && combo.key == VK_ESCAPE.0 {
            return;
        }
        if bare && matches!(VIRTUAL_KEY(combo.key), VK_BACK | VK_DELETE) {
            return self.forget(app, row);
        }
        if let Some(why) = combo.trouble(combo.writes()) {
            self.notes.borrow_mut().insert(row, why);
            return self.show(app);
        }
        let (id, keys) = (self.jobs[row].id(), combo.id());
        self.kept.change(|kept| {
            // Aynı tuşlar iki işe birden verilemez, son seçilen kazanır.
            kept.retain(|_, old| Combo::parse(old) != Some(combo));
            kept.insert(id, keys);
        });
        self.sync(app);
    }

    pub fn forget(&self, app: &App, row: usize) {
        let Some(job) = self.jobs.get(row) else { return };
        self.kept.change(|kept| kept.remove(&job.id()));
        self.sync(app);
    }

    /// Windows kısayola basıldığını haber verdi.
    pub fn fired(&self, app: &App, id: usize) {
        if let Some(job) = id.checked_sub(1).and_then(|row| self.jobs.get(row)) {
            job.run(app);
        }
    }
}

fn register(hwnd: HWND, row: usize, combo: Combo) -> bool {
    let mods = HOT_KEY_MODIFIERS(combo.mods as u32) | MOD_NOREPEAT;
    unsafe { RegisterHotKey(Some(hwnd), row as i32 + 1, mods, combo.key as u32) }.is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_survive_the_file() {
        for text in ["ctrl+alt+s", "win+shift+f13", "win+vk20", "f24", "alt+7"] {
            assert_eq!(Combo::parse(text).unwrap().id(), text);
        }
        assert_eq!(Combo::parse("Shift + CTRL + S").unwrap(), Combo { mods: CTRL | SHIFT, key: 0x53 });
        for text in ["", "ctrl", "ctrl+", "ctrl+a+b", "f25", "f0", "vkzz", "ctrl+ş"] {
            assert_eq!(Combo::parse(text), None, "{text}");
        }
    }

    #[test]
    fn keys_everyone_needs_are_refused() {
        let trouble = |text: &str, writes| Combo::parse(text).unwrap().trouble(writes).is_some();
        for text in ["a", "shift+a", "f5", "ctrl+c", "alt+f4"] {
            assert!(trouble(text, None), "{text}");
        }
        for text in ["f13", "ctrl+shift+c", "win+j", "ctrl+f5"] {
            assert!(!trouble(text, None), "{text}");
        }
        assert!(trouble("ctrl+alt+q", Some('@')));
        assert!(!trouble("ctrl+alt+w", None));
        assert!(!trouble("win+ctrl+alt+q", Some('@')));
    }

    #[test]
    fn every_job_has_its_own_name() {
        let ids: std::collections::BTreeSet<String> = jobs().iter().map(|job| job.id()).collect();
        assert_eq!(ids.len(), jobs().len());
        assert!(jobs().iter().all(|job| !job.face().0.is_empty() && !job.face().1.is_empty()));
    }
}
