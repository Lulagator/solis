//! Bilgisayara bağlı ekranlar.

use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::core::{BOOL, HSTRING};

use crate::geometry::Rect;

/// `MONITORINFO`da birincil ekranı gösteren bit.
const PRIMARY: u32 = 1;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Monitor {
    /// `\\.\DISPLAY1` gibi; ekran takılı kaldıkça değişmez.
    pub name: String,
    pub area: Rect,
    /// Görev çubuklarından kalan yer.
    pub work: Rect,
    pub dpi: u32,
    pub primary: bool,
}

impl Monitor {
    fn read(handle: HMONITOR) -> Option<Self> {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        let (mut x, mut y) = (96, 96);
        unsafe {
            if !GetMonitorInfoW(handle, (&raw mut info).cast()).as_bool() {
                return None;
            }
            let _ = GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut x, &mut y);
        }
        let end = info.szDevice.iter().position(|c| *c == 0).unwrap_or(info.szDevice.len());
        Some(Self {
            name: String::from_utf16_lossy(&info.szDevice[..end]),
            area: from_win(info.monitorInfo.rcMonitor),
            work: from_win(info.monitorInfo.rcWork),
            dpi: y,
            primary: info.monitorInfo.dwFlags & PRIMARY != 0,
        })
    }

    pub fn scale(&self) -> f32 {
        self.dpi as f32 / 96.0
    }
}

pub fn from_win(r: RECT) -> Rect {
    Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom }
}

/// Ekranın kendisine ait kimlik. `\\\\.\\DISPLAY2` gibi adlar takma sırasına göre
/// değişir, bu değişmez; bulunamazsa ad kullanılır.
pub fn identity(name: &str) -> String {
    /// Kimliği, ekranın aygıt yolu olarak ister.
    const AS_PATH: u32 = 1;
    let mut device = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
    let found = unsafe { EnumDisplayDevicesW(&HSTRING::from(name), 0, &mut device, AS_PATH) }.as_bool();
    let end = device.DeviceID.iter().position(|c| *c == 0).unwrap_or(device.DeviceID.len());
    let path = String::from_utf16_lossy(&device.DeviceID[..end]);
    // \\?\DISPLAY#DELA0A1#5&1c2d&0&UID4352#{...}
    let parts: Vec<&str> = path.split('#').collect();
    if found && parts.len() > 2 { format!("{}#{}", parts[1], parts[2]) } else { name.to_owned() }
}

pub fn primary() -> Option<Monitor> {
    Monitor::read(unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) })
}

/// Noktanın üstünde olduğu, yoksa ona en yakın ekran.
pub fn at(point: POINT) -> Monitor {
    Monitor::read(unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST) }).unwrap_or_default()
}

/// Pencerenin durduğu ekranın adı; küçültülmüşse küçültülmeden önceki.
pub fn of_window(window: HWND) -> String {
    Monitor::read(unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) }).map(|m| m.name).unwrap_or_default()
}

pub fn all() -> Vec<Monitor> {
    unsafe extern "system" fn add(handle: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
        // Liste, çağrı bitene kadar aşağıdaki işlevde durur.
        let list = unsafe { &mut *(list.0 as *mut Vec<Monitor>) };
        list.extend(Monitor::read(handle));
        true.into()
    }
    let mut list: Vec<Monitor> = Vec::new();
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(add), LPARAM(&raw mut list as isize)) };
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_primary_screen_is_among_them() {
        let all = all();
        assert_eq!(all.iter().filter(|m| m.primary).count(), 1);
        let primary = primary().unwrap();
        assert!(!identity(&primary.name).is_empty() && identity("yok") == "yok");
        assert!(all.contains(&primary) && !primary.name.is_empty() && primary.dpi >= 96);
        assert_eq!(at(POINT { x: primary.area.left + 5, y: primary.area.top + 5 }), primary);
    }
}
