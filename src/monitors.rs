//! Bilgisayara bağlı ekranlar.

use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::core::BOOL;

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
        assert!(all.contains(&primary) && !primary.name.is_empty() && primary.dpi >= 96);
        assert_eq!(at(POINT { x: primary.area.left + 5, y: primary.area.top + 5 }), primary);
    }
}
