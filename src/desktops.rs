//! Sanal masaüstleri: kaç tane oldukları ve hangisinde durulduğu Windows'un
//! kaydından okunur, kayıt değişince haber gelir. Geçiş Windows'un kendi
//! kısayoluyla yapılır.

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::core::HSTRING;

use crate::{App, keys, on_app, registry};

const KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\VirtualDesktops";
/// Barda en çok bu kadarı görünür.
pub const MOST: usize = 9;
const SETTLE: Duration = Duration::from_millis(700);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// Adları; adı olmayan boş.
    pub names: Vec<String>,
    pub now: usize,
}

#[derive(Default)]
pub struct Desktops {
    watching: Cell<bool>,
    state: RefCell<State>,
    /// Az önce istenen masaüstü: Windows geçişi biraz sonra yazar.
    asked: Cell<Option<(usize, Instant)>>,
}

fn guid(id: &[u8]) -> String {
    let part = |range: std::ops::Range<usize>, turned: bool| -> String {
        let bytes: Vec<u8> = if turned { id[range].iter().rev().copied().collect() } else { id[range].to_vec() };
        bytes.iter().map(|b| format!("{b:02X}")).collect()
    };
    format!("{{{}-{}-{}-{}-{}}}", part(0..4, true), part(4..6, true), part(6..8, true), part(8..10, false), part(10..16, false))
}

/// `all`: masaüstlerinin 16 baytlık kimlikleri arka arkaya.
fn state_of(all: &[u8], now: &[u8], name: impl Fn(&str) -> Option<String>) -> State {
    let ids = all.as_chunks::<16>().0;
    if ids.is_empty() {
        // İkinci masaüstü hiç açılmadıysa kayıt da yoktur.
        return State { names: vec![String::new()], now: 0 };
    }
    State { names: ids.iter().map(|id| name(&guid(id)).unwrap_or_default()).collect(), now: ids.iter().position(|id| id == now).unwrap_or(0) }
}

fn read() -> State {
    let bytes = |name| registry::bytes(KEY, name).unwrap_or_default();
    state_of(&bytes("VirtualDesktopIDs"), &bytes("CurrentVirtualDesktop"), |id| registry::text(&format!("{KEY}\\Desktops\\{id}"), "Name").filter(|n| !n.trim().is_empty()))
}

/// Kayıt her değiştiğinde `on_change`; anahtar yoksa hiç başlamaz.
fn watch(on_change: impl Fn() + Send + 'static) -> bool {
    let mut key = HKEY::default();
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, &HSTRING::from(KEY), None, KEY_NOTIFY, &mut key) } != ERROR_SUCCESS {
        return false;
    }
    let key = key.0 as usize;
    std::thread::spawn(move || unsafe {
        let key = HKEY(key as *mut _);
        while RegNotifyChangeKeyValue(key, true, REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET, None, false) == ERROR_SUCCESS {
            on_change();
        }
        let _ = RegCloseKey(key);
    });
    true
}

impl Desktops {
    /// Widget barda olduğu sürece çağrılır; dinleme bir kez başlar.
    pub fn sync(&self, app: &App) {
        if !self.watching.get() {
            self.watching.set(watch(|| {
                let state = read();
                on_app(move |app| app.desktops.changed(app, state));
            }));
        }
        self.changed(app, read());
    }

    fn changed(&self, app: &App, state: State) {
        if *self.state.borrow() != state {
            app.tiles.show_desktops(&state);
            self.state.replace(state);
        }
    }

    /// Arka arkaya basışlarda bir öncekinin götüreceği yer.
    fn current(&self) -> usize {
        self.asked.get().filter(|(_, at)| at.elapsed() < SETTLE).map_or(self.state.borrow().now, |(to, _)| to)
    }

    /// `by`: sağa artı, sola eksi. Uçta durur.
    pub fn step(&self, app: &App, by: i32) {
        let to = {
            (self.current() as i32 + by).clamp(0, self.state.borrow().names.len().max(1) as i32 - 1)
        };
        self.go(app, to as usize);
    }

    pub fn go(&self, app: &App, to: usize) {
        let (now, count) = (self.current() as i32, self.state.borrow().names.len());
        app.make_way();
        // Deneme kopyası kullanıcının gerçek masaüstünü değiştirmesin.
        if crate::autostart::testing() {
            return crate::log(&format!("masaüstü {} istendi", to + 1));
        }
        if count < 2 {
            return keys::shortcut(&[VK_LWIN, VK_TAB]);
        }
        let to = to.min(count - 1);
        self.asked.set(Some((to, Instant::now())));
        let by = to as i32 - now;
        for _ in 0..by.abs() {
            keys::shortcut(&[VK_LCONTROL, VK_LWIN, if by > 0 { VK_RIGHT } else { VK_LEFT }]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_record_is_read() {
        let (a, b): ([u8; 16], [u8; 16]) = (std::array::from_fn(|i| i as u8), [7; 16]);
        assert_eq!(guid(&a), "{03020100-0504-0706-0809-0A0B0C0D0E0F}");
        let name = |id: &str| id.starts_with("{0707").then(|| "Oyun".to_owned());
        assert_eq!(state_of(&[a, b].concat(), &b, name), State { names: vec![String::new(), "Oyun".into()], now: 1 });
        assert_eq!(state_of(&[], &[], name), State { names: vec![String::new()], now: 0 });
    }

    #[test]
    fn this_computer_has_at_least_one() {
        let state = read();
        assert!(!state.names.is_empty() && state.now < state.names.len());
    }
}
