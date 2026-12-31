//! Ekranla ilgili anahtarlar: gece ışığı, uyanık tutma, kapatma, yansıtma ve
//! masaüstü simgeleri; bir de güç modu.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::{fs, io};

use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::{HLOCAL, HWND, LPARAM, LocalFree, WPARAM};
use windows::Win32::Graphics::Gdi::{CreateDCW, DeleteDC, HDC};
use windows::Win32::System::Power::*;
use windows::Win32::UI::ColorSystem::{GetDeviceGammaRamp, SetDeviceGammaRamp};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{GUID, HSTRING, PCWSTR, w};

use crate::monitors;

/// Kırmızı, yeşil ve mavi için 256'şar değer.
type Ramp = [[u16; 256]; 3];

/// Bir ekranın kimliği ve gece ışığı açılmadan önceki renkleri. Adı değil, çünkü
/// `DISPLAY2` gibi adlar takıp çıkarınca başka ekrana geçebilir.
type Saved = (String, Ramp);

/// Gece ışığı açılmadan önceki renk ayarları burada durur. Bar çökerse bekçi
/// ekranları buradan eski haline getirir.
fn ramp_file() -> io::Result<PathBuf> {
    Ok(crate::config::dir()?.join("screen.state"))
}

/// Takılı ekranların kimlikleri ve adları.
fn plugged() -> Vec<(String, String)> {
    monitors::all().into_iter().map(|m| (monitors::identity(&m.name), m.name)).collect()
}

/// Her ekranın rengi ayrıdır; hepsini birden anlatan `GetDC(None)` iki ekranda cevap vermez.
fn on_screen<T>(name: &str, action: impl FnOnce(HDC) -> Option<T>) -> Option<T> {
    unsafe {
        let dc = CreateDCW(PCWSTR::null(), &HSTRING::from(name), PCWSTR::null(), None);
        if dc.is_invalid() {
            return None;
        }
        let result = action(dc);
        let _ = DeleteDC(dc);
        result
    }
}

fn write_ramp(name: &str, ramp: &Ramp) -> bool {
    on_screen(name, |dc| unsafe { SetDeviceGammaRamp(dc, ramp.as_ptr().cast()) }.as_bool().then_some(())).is_some()
}

fn read_ramp(name: &str) -> Option<Ramp> {
    let mut ramp: Ramp = [[0; 256]; 3];
    on_screen(name, |dc| unsafe { GetDeviceGammaRamp(dc, ramp.as_mut_ptr().cast()) }.as_bool().then_some(()))?;
    Some(ramp)
}

/// Mavi ve biraz yeşil kısılır.
fn warm(ramp: &Ramp) -> Ramp {
    let mut out = *ramp;
    for (channel, share) in out.iter_mut().zip([1.0f32, 0.86, 0.66]) {
        for value in channel {
            *value = (*value as f32 * share) as u16;
        }
    }
    out
}

pub fn is_warm() -> bool {
    ramp_file().is_ok_and(|file| file.exists())
}

pub fn toggle_warm() {
    if is_warm() {
        return restore();
    }
    let result = ramp_file().and_then(|file| {
        let plugged = plugged();
        let before: Vec<Saved> = plugged.iter().filter_map(|(id, name)| Some((id.clone(), read_ramp(name)?))).collect();
        if before.is_empty() {
            return Err(io::Error::other("ekranın rengi okunamadı"));
        }
        // Yarım kalan dosya ekranı sararmış bırakırdı.
        crate::config::write_bytes(&file, &pack(&before))?;
        let done = paint(&plugged, &before, warm);
        if done == 0 {
            fs::remove_file(&file)?;
            return Err(io::Error::other("ekran renk değişikliğini kabul etmedi"));
        }
        if done < before.len() {
            crate::log(&format!("gece ışığı {} ekrandan {done} tanesinde açıldı", before.len()));
        }
        Ok(())
    });
    if let Err(e) = result {
        crate::log(&format!("gece ışığı açılamadı: {e}"));
    }
}

/// Takılı ekranlara saklanan renklerini `tone`dan geçirip verir; kaçının kabul ettiğini döndürür.
fn paint(plugged: &[(String, String)], saved: &[Saved], tone: fn(&Ramp) -> Ramp) -> usize {
    let ramp = |id: &str| saved.iter().find(|(of, _)| of == id).map(|(_, ramp)| tone(ramp));
    plugged.iter().filter(|(id, name)| ramp(id).is_some_and(|ramp| write_ramp(name, &ramp))).count()
}

/// Gece ışığı açıksa ekranları eski rengine döndürür.
pub fn restore() {
    let Ok(file) = ramp_file() else { return };
    paint(&plugged(), &saved(&file), |ramp| *ramp);
    let _ = fs::remove_file(file);
}

/// Her ekran için adının uzunluğu, adı ve renkleri.
fn pack(screens: &[Saved]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for (name, ramp) in screens {
        bytes.push(name.len() as u8);
        bytes.extend(name.as_bytes());
        bytes.extend(ramp.iter().flatten().flat_map(|v| v.to_le_bytes()));
    }
    bytes
}

/// Eski sürümün dosyasında yalnızca renkler vardır, ekranının adı boş kalır.
fn unpack(mut bytes: &[u8]) -> Option<Vec<Saved>> {
    let ramp_of = |bytes: &[u8]| {
        let mut ramp: Ramp = [[0; 256]; 3];
        for (value, pair) in ramp.iter_mut().flatten().zip(bytes.as_chunks::<2>().0) {
            *value = u16::from_le_bytes(*pair);
        }
        ramp
    };
    if bytes.len() == size_of::<Ramp>() {
        return Some(vec![(String::new(), ramp_of(bytes))]);
    }
    let mut screens = Vec::new();
    while let Some((size, rest)) = bytes.split_first() {
        let (name, rest) = rest.split_at_checked(*size as usize)?;
        let (ramp, rest) = rest.split_at_checked(size_of::<Ramp>())?;
        screens.push((String::from_utf8(name.to_vec()).ok()?, ramp_of(ramp)));
        bytes = rest;
    }
    Some(screens)
}

/// Gece ışığı açılmadan önceki renkler; kapalıysa boş.
fn saved(file: &std::path::Path) -> Vec<Saved> {
    let mut screens = fs::read(file).ok().and_then(|bytes| unpack(&bytes)).unwrap_or_default();
    for (name, _) in screens.iter_mut().filter(|(name, _)| name.is_empty()) {
        *name = monitors::primary().map(|m| monitors::identity(&m.name)).unwrap_or_default();
    }
    screens
}

/// Çözünürlük değişince veya uykudan uyanınca Windows rengi sıfırlar. Sonradan
/// takılan ekran da ısınır.
pub fn refresh_warm() {
    let Ok(file) = ramp_file() else { return };
    let mut screens = saved(&file);
    if screens.is_empty() {
        return;
    }
    let known = screens.len();
    let plugged = plugged();
    for (id, name) in &plugged {
        if !screens.iter().any(|(of, _)| of == id)
            && let Some(ramp) = read_ramp(name)
        {
            screens.push((id.clone(), ramp));
        }
    }
    // Eski rengi saklanamayan ekrana dokunulmaz.
    if screens.len() > known && let Err(e) = crate::config::write_bytes(&file, &pack(&screens)) {
        crate::log(&format!("yeni ekranın rengi saklanamadı: {e}"));
        screens.truncate(known);
    }
    paint(&plugged, &screens, warm);
}

/// Hep aynı iş parçacığından çağrılmalı; istek ona bağlıdır.
pub fn keep_awake(on: bool) {
    let flags = if on { ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED } else { ES_CONTINUOUS };
    unsafe { SetThreadExecutionState(flags) };
}

/// Fare veya klavyeye dokununca açılır.
pub fn turn_off(hwnd: HWND) {
    let _ = unsafe { PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(SC_MONITORPOWER as usize), LPARAM(2)) };
}

fn desktop_view() -> Option<HWND> {
    unsafe {
        let view = |parent: HWND| FindWindowExW(Some(parent), None, w!("SHELLDLL_DefView"), PCWSTR::null()).ok();
        if let Some(found) = FindWindowW(w!("Progman"), PCWSTR::null()).ok().and_then(view) {
            return Some(found);
        }
        // Hareketli duvar kağıdı varken simgeler WorkerW pencerelerinden birine taşınır.
        let mut last = None;
        while let Ok(worker) = FindWindowExW(None, last, w!("WorkerW"), PCWSTR::null()) {
            if let Some(found) = view(worker) {
                return Some(found);
            }
            last = Some(worker);
        }
        None
    }
}

pub fn icons_shown() -> bool {
    desktop_view().is_some_and(|view| unsafe {
        FindWindowExW(Some(view), None, w!("SysListView32"), PCWSTR::null()).is_ok_and(|list| IsWindowVisible(list).as_bool())
    })
}

/// Masaüstünün sağ tık menüsündeki "Masaüstü simgelerini göster" ile aynı.
pub fn toggle_icons() {
    const TOGGLE_ICONS: usize = 0x7402;
    if let Some(view) = desktop_view() {
        let _ = unsafe { PostMessageW(Some(view), WM_COMMAND, WPARAM(TOGGLE_ICONS), LPARAM(0)) };
    }
}

pub const PROJECTIONS: [(&str, &str); 4] = [
    ("Yalnızca bu ekran", "\u{E7F8}"),
    ("Yinele", "\u{E8C8}"),
    ("Genişlet", "\u{E740}"),
    ("Yalnızca ikinci ekran", "\u{E7F4}"),
];

/// Kabloyla bağlı ekran sayısı, kapalı olanlar da dahil.
pub fn connected_screens() -> usize {
    unsafe {
        let (mut paths, mut modes) = (0, 0);
        if GetDisplayConfigBufferSizes(QDC_ALL_PATHS, &mut paths, &mut modes).is_err() {
            return 1;
        }
        let mut path = vec![DISPLAYCONFIG_PATH_INFO::default(); paths as usize];
        let mut mode = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
        if QueryDisplayConfig(QDC_ALL_PATHS, &mut paths, path.as_mut_ptr(), &mut modes, mode.as_mut_ptr(), None).is_err() {
            return 1;
        }
        let mut seen: Vec<(u32, i32, u32)> = path[..paths as usize]
            .iter()
            .filter(|p| p.targetInfo.targetAvailable.as_bool())
            .map(|p| (p.targetInfo.adapterId.LowPart, p.targetInfo.adapterId.HighPart, p.targetInfo.id))
            .collect();
        seen.sort_unstable();
        seen.dedup();
        seen.len()
    }
}

pub fn project(which: usize) {
    let topology = [SDC_TOPOLOGY_INTERNAL, SDC_TOPOLOGY_CLONE, SDC_TOPOLOGY_EXTEND, SDC_TOPOLOGY_EXTERNAL][which.min(3)];
    let result = unsafe { SetDisplayConfig(None, None, SDC_APPLY | topology) };
    if result != 0 {
        crate::log(&format!("ekran düzeni değiştirilemedi: {result}"));
    }
}

// Ayarlar'daki "Güç modu". Belgelenmemiş ama Windows 10'dan beri aynı.
windows::core::link!("powrprof.dll" "system" fn PowerSetActiveOverlayScheme(scheme: GUID) -> u32);
windows::core::link!("powrprof.dll" "system" fn PowerGetEffectiveOverlayScheme(scheme: *mut GUID) -> u32);

pub const POWER_MODES: [(&str, &str, GUID); 3] = [
    ("En iyi güç verimliliği", "\u{EC0A}", GUID::from_u128(0x961cc777_2547_4f9d_8174_7d86181b8a7a)),
    ("Dengeli", "\u{EC49}", GUID::zeroed()),
    ("En iyi performans", "\u{EC4A}", GUID::from_u128(0xded574b5_45a0_4f42_8737_46345c09c238)),
];

/// Güç modları yalnızca bu planda işler. Denetim Masası'ndan başka bir plan
/// seçilmişse Windows modu yok sayar.
const BALANCED: GUID = GUID::from_u128(0x381b4222_f694_41f0_9685_ff5bb260df2e);

pub struct Plan {
    pub id: GUID,
    pub name: String,
    pub active: bool,
}

fn active_plan() -> Option<GUID> {
    let mut found = std::ptr::null_mut();
    unsafe {
        if PowerGetActiveScheme(None, &mut found).is_err() || found.is_null() {
            return None;
        }
        let id = *found;
        let _ = LocalFree(Some(HLOCAL(found.cast())));
        Some(id)
    }
}

/// Dengeli dışındaki güç planları.
pub fn plans() -> Vec<Plan> {
    let active = active_plan();
    let mut plans = Vec::new();
    for index in 0.. {
        let mut id = GUID::zeroed();
        let mut size = size_of::<GUID>() as u32;
        let result = unsafe { PowerEnumerate(None, None, None, ACCESS_SCHEME, index, Some((&raw mut id).cast()), &mut size) };
        if result.is_err() {
            break;
        }
        if id == BALANCED {
            continue;
        }
        let mut name = [0u16; 128];
        let mut size = size_of_val(&name) as u32;
        let result = unsafe { PowerReadFriendlyName(None, Some(&id), None, None, Some(name.as_mut_ptr().cast()), &mut size) };
        if result.is_ok() {
            let name = String::from_utf16_lossy(&name);
            plans.push(Plan { id, name: name.trim_end_matches('\0').into(), active: active == Some(id) });
        }
    }
    plans
}

pub fn set_plan(id: GUID) {
    let result = unsafe { PowerSetActiveScheme(None, Some(&id)) };
    if result.is_err() {
        crate::log(&format!("güç planı değiştirilemedi: {}", result.0));
    }
}

pub fn power_mode() -> Option<usize> {
    if active_plan() != Some(BALANCED) {
        return None;
    }
    let mut scheme = GUID::zeroed();
    let result = unsafe { PowerGetEffectiveOverlayScheme(&mut scheme) };
    POWER_MODES.iter().position(|(_, _, guid)| result == 0 && *guid == scheme)
}

pub fn set_power_mode(which: usize) {
    if active_plan() != Some(BALANCED) {
        set_plan(BALANCED);
    }
    let result = unsafe { PowerSetActiveOverlayScheme(POWER_MODES[which.min(2)].2) };
    if result != 0 {
        crate::log(&format!("güç modu değiştirilemedi: {result}"));
    }
}

/// Windows'un enerji tasarrufunun hali; ilk haber gelene kadar bilinmez.
static SAVING: AtomicU32 = AtomicU32::new(u32::MAX);
/// GUID_ENERGY_SAVER_STATUS: 0 kapalı, 1 açık, 2 daha çok tasarruf.
pub const SAVER_STATUS: GUID = GUID::from_u128(0x550e8400_e29b_41d4_a716_446655440000);
/// Windows'un kendi hızlı ayarındaki düğmenin yazdığı yer. Belgelenmiş bir yolu
/// yok; yönetici izni istemez, bilgisayar yeniden başlayınca kendiliğinden silinir.
const SAVER_CHOICE: u64 = 0x41c6_013d_a3bc_3075;

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtUpdateWnfStateData(name: *const u64, data: *const u32, size: u32, kind: *const GUID, scope: *const core::ffi::c_void, stamp: u32, check: u32) -> i32;
}

pub fn saver_changed(state: u32) {
    SAVING.store(state, Ordering::Relaxed);
}

pub fn is_saving() -> bool {
    match SAVING.load(Ordering::Relaxed) {
        // Eski Windows yalnızca pil tasarrufunu bildirir.
        u32::MAX => crate::system::saves_battery(),
        state => state != 0,
    }
}

pub fn set_saving(on: bool) {
    let choice = if on { 1 } else { 2 };
    let result = unsafe { NtUpdateWnfStateData(&SAVER_CHOICE, &choice, 4, std::ptr::null(), std::ptr::null(), 0, 0) };
    if result < 0 {
        crate::log(&format!("enerji tasarrufu değiştirilemedi: {result:#x}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warm_light_only_dims_blue_and_green() {
        let ramp: Ramp = [[60000; 256]; 3];
        let out = warm(&ramp);
        assert_eq!(out[0], ramp[0]);
        assert!(out[1][255] < 60000 && out[2][255] < out[1][255]);
        // Windows, çok sapan ayarları reddeder: değerler yarının altına inmesin.
        assert!(out[2][255] > 32768);
    }

    #[test]
    fn every_screen_keeps_its_own_colours() {
        let screens = vec![("\\\\.\\DISPLAY1".to_owned(), [[7; 256]; 3]), ("\\\\.\\DISPLAY2".to_owned(), [[9; 256]; 3])];
        let bytes = pack(&screens);
        assert_eq!(unpack(&bytes), Some(screens));
        assert_eq!(unpack(&bytes[..bytes.len() - 1]), None);
        // Bir önceki sürüm gece ışığı açıkken güncellendiyse.
        let old: Vec<u8> = [5u16; 768].iter().flat_map(|v| v.to_le_bytes()).collect();
        assert_eq!(unpack(&old), Some(vec![(String::new(), [[5; 256]; 3])]));
        assert_eq!(unpack(&[]), Some(vec![]));
    }
}
