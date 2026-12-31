//! Klavye dili: yazılan pencerenin dilini okur ve değiştirir.

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Globalization::{GetLocaleInfoEx, LCIDToLocaleName, LOCALE_SLOCALIZEDDISPLAYNAME};
use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayout, GetKeyboardLayoutList, HKL};
use windows::Win32::UI::WindowsAndMessaging::{GUITHREADINFO, GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId, PostMessageW, WM_INPUTLANGCHANGEREQUEST};
use windows::core::HSTRING;

use crate::registry;

const LAYOUTS: &str = "SYSTEM\\CurrentControlSet\\Control\\Keyboard Layouts";

#[derive(Clone, Debug, PartialEq)]
pub struct Keyboard {
    /// Windows'un verdiği numara: altta dil, üstte klavye düzeni.
    pub id: usize,
    /// Barda görünen kısa ad: `TR`, aynı dilde birkaç klavye varsa `TR 2`.
    pub short: String,
    /// Dilin ve klavyenin tam adı.
    pub name: String,
}

/// Windows'ta ekli klavyeler, Windows'un sırasıyla.
pub fn all() -> Vec<Keyboard> {
    let mut found = [HKL::default(); 64];
    let count = unsafe { GetKeyboardLayoutList(Some(&mut found)) }.max(0) as usize;
    let ids: Vec<usize> = found[..count.min(found.len())].iter().map(|hkl| hkl.0 as usize).collect();
    let locales: Vec<String> = ids.iter().map(|id| locale(*id)).collect();
    let shorts = shorts(&locales);
    ids.into_iter()
        .zip(locales)
        .zip(shorts)
        .map(|((id, locale), short)| {
            let name = [language(&locale), layout(id)].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(", ");
            Keyboard { id, short, name }
        })
        .collect()
}

/// Yazılan pencerenin klavyesi. Öndeki pencere bir an yoksa bilinmez.
pub fn current() -> Option<usize> {
    let thread = unsafe { GetWindowThreadProcessId(typing_in()?, None) };
    // Pencere o an kapandıysa 0 gelir, o da kendi klavyemizi sorardı.
    Some(unsafe { GetKeyboardLayout(thread) }.0 as usize).filter(|id| thread != 0 && *id != 0)
}

/// Yazının gittiği pencere; denetimi ayrı bir iş parçacığında olan uygulamalar var.
fn typing_in() -> Option<HWND> {
    let front = unsafe { GetForegroundWindow() };
    if front.is_invalid() {
        return None;
    }
    let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    let asked = unsafe { GetGUIThreadInfo(GetWindowThreadProcessId(front, None), &mut info) };
    Some(if asked.is_ok() && !info.hwndFocus.is_invalid() { info.hwndFocus } else { front })
}

/// Yazılan pencereden bu klavyeye geçmesini ister.
pub fn choose(id: usize) {
    let Some(hwnd) = typing_in() else { return };
    if let Err(e) = unsafe { PostMessageW(Some(hwnd), WM_INPUTLANGCHANGEREQUEST, WPARAM(0), LPARAM(id as isize)) } {
        crate::log(&format!("klavye dili değiştirilemedi: {e}"));
    }
}

/// Listede `by` kadar ilerler, sonda başa döner.
pub fn step(all: &[Keyboard], now: Option<usize>, by: i32) -> Option<usize> {
    let at = all.iter().position(|k| Some(k.id) == now).unwrap_or(0) as i32;
    let next = (at + by).checked_rem_euclid(all.len() as i32)?;
    (all.len() > 1).then(|| all[next as usize].id)
}

/// Aynı dilin klavyeleri numarayla ayrılır.
fn shorts(locales: &[String]) -> Vec<String> {
    let code = |locale: &String| locale.split('-').next().unwrap_or_default().to_uppercase();
    let codes: Vec<String> = locales.iter().map(code).collect();
    let same = |of: &[String], code: &String| of.iter().filter(|c| *c == code).count();
    codes.iter().enumerate().map(|(i, c)| if same(&codes, c) > 1 { format!("{c} {}", same(&codes[..=i], c)) } else { c.clone() }).collect()
}

/// `tr-TR` gibi.
fn locale(id: usize) -> String {
    let mut name = [0u16; 85];
    let length = unsafe { LCIDToLocaleName((id & 0xFFFF) as u32, Some(&mut name), 0) };
    String::from_utf16_lossy(&name[..(length.max(1) - 1) as usize])
}

/// Dilin Windows'un dilindeki adı.
fn language(locale: &str) -> String {
    if locale.is_empty() {
        return String::new();
    }
    let mut name = [0u16; 128];
    let length = unsafe { GetLocaleInfoEx(&HSTRING::from(locale), LOCALE_SLOCALIZEDDISPLAYNAME, Some(&mut name)) };
    String::from_utf16_lossy(&name[..(length.max(1) - 1) as usize])
}

/// Klavye düzeninin adı: "Türkçe Q" gibi.
fn layout(id: usize) -> String {
    let high = (id >> 16) & 0xFFFF;
    let key = if high & 0xF000 == 0xF000 {
        // Dilin ikinci düzeni gibi özel olanlar kendi numarasıyla kayıtlıdır.
        let number = format!("{:04x}", high & 0xFFF);
        let own = |key: &String| registry::text_of(HKEY_LOCAL_MACHINE, &format!("{LAYOUTS}\\{key}"), "Layout Id").is_some_and(|n| n.eq_ignore_ascii_case(&number));
        registry::children_of(HKEY_LOCAL_MACHINE, LAYOUTS).into_iter().find(own)
    } else {
        Some(format!("{high:08x}"))
    };
    let Some(path) = key.map(|key| format!("{LAYOUTS}\\{key}")) else { return String::new() };
    let read = |name| registry::text_of(HKEY_LOCAL_MACHINE, &path, name).filter(|text| !text.is_empty());
    read("Layout Display Name").map(crate::jumps::resolve).filter(|name| !name.starts_with('@')).or_else(|| read("Layout Text")).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboards_of_one_language_are_numbered() {
        let names = |list: &[&str]| shorts(&list.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(names(&["tr-TR", "en-US", "tr-TR"]), ["TR 1", "EN", "TR 2"]);
        assert_eq!(names(&["zh-Hans-CN"]), ["ZH"]);
    }

    #[test]
    fn stepping_goes_around_and_needs_two() {
        let keyboard = |id| Keyboard { id, short: String::new(), name: String::new() };
        let all = [keyboard(5), keyboard(6), keyboard(7)];
        assert_eq!((step(&all, Some(7), 1), step(&all, Some(5), -1), step(&all, Some(5), 1)), (Some(5), Some(7), Some(6)));
        assert_eq!((step(&all[..1], Some(5), 1), step(&[], None, 1)), (None, None));
    }

    #[test]
    fn windows_names_its_layouts() {
        assert_eq!(locale(0x041F_041F), "tr-TR");
        // Adları Windows'un dilinde gelir.
        assert!(!language("tr-TR").is_empty() && !layout(0x041F_041F).is_empty());
        assert!(all().iter().all(|k| !k.short.is_empty() && !k.name.is_empty()));
    }
}
