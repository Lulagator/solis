//! Duvar kağıdına uyan renkler. Önce masaüstünün gerçekten çizdiği görüntüye
//! bakılır; hareketli duvar kağıdı programları Windows'un kaydında görünmez.

use std::ffi::c_void;

use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

use crate::geometry::Rect;
use crate::icon;
use crate::palette::{self, Tone};

/// Ayarlar'da seçilen vurgu rengi. Windows onu kayıtta kırmızıdan maviye tutar.
pub fn windows_accent() -> [u8; 3] {
    let [r, g, b, _] = crate::registry::number("Software\\Microsoft\\Windows\\DWM", "AccentColor").unwrap_or(0xFFD4_7800).to_le_bytes();
    [r, g, b]
}

/// Renk için her 16 noktadan biri yeter.
const STEP: usize = 16;

/// Yavaş olabilir, arayüz iş parçacığında çağrılmaz.
pub fn from_wallpaper() -> Option<Tone> {
    let whole = |width: usize, _: usize, _: POINT, all: &[[u8; 4]]| {
        let every = all.chunks(width).step_by(STEP).flat_map(|row| row.iter().step_by(STEP));
        Some(palette::from_pixels(every.map(|&[b, g, r, _]| [r, g, b])))
    };
    unsafe { desktop(whole) }.or_else(from_file)
}

/// Duvar kağıdının ekrandaki `area` kadarı: mavi, yeşil, kırmızı sırasıyla.
/// Pencereler görünmez, yalnızca masaüstünün zemini. Yavaş olabilir.
pub fn behind(area: Rect) -> Option<Vec<[u8; 4]>> {
    let part = |width: usize, height: usize, corner: POINT, all: &[[u8; 4]]| {
        let place = |at: i32, most: usize| usize::try_from(at).ok().filter(|at| *at <= most);
        let (left, right) = (place(area.left - corner.x, width)?, place(area.right - corner.x, width)?);
        let (top, bottom) = (place(area.top - corner.y, height)?, place(area.bottom - corner.y, height)?);
        Some(all.chunks(width).take(bottom).skip(top).flat_map(|row| &row[left..right]).copied().collect())
    };
    unsafe { desktop(part) }
}

/// Masaüstünün simgelerin arkasında kalan penceresinin görüntüsü: eni, boyu,
/// ekrandaki köşesi ve pikselleri.
unsafe fn desktop<T>(read: impl FnOnce(usize, usize, POINT, &[[u8; 4]]) -> Option<T>) -> Option<T> {
    unsafe {
        let desktop = FindWindowW(w!("Progman"), None).ok()?;
        let behind = FindWindowExW(Some(desktop), None, w!("WorkerW"), None).unwrap_or(desktop);
        let (mut rect, mut place) = (RECT::default(), RECT::default());
        GetClientRect(behind, &mut rect).ok()?;
        GetWindowRect(behind, &mut place).ok()?;
        let (width, height) = (rect.right, rect.bottom);
        if width <= 0 || height <= 0 {
            return None;
        }
        let info = icon::header(width, height);
        let dc = CreateCompatibleDC(None);
        let mut bits: *mut c_void = std::ptr::null_mut();
        let found = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).ok().and_then(|bitmap| {
            let old = SelectObject(dc, bitmap.into());
            let drawn = PrintWindow(behind, dc, PRINT_WINDOW_FLAGS(PW_RENDERFULLCONTENT)).as_bool();
            let _ = GdiFlush();
            let all = std::slice::from_raw_parts(bits.cast::<[u8; 4]>(), width as usize * height as usize);
            // Simsiyah görüntü, pencerenin çizmediği anlamına gelir.
            let painted = drawn && all.iter().step_by(STEP * STEP + 1).any(|p| p[..3] != [0; 3]);
            let found = painted.then(|| read(width as usize, height as usize, POINT { x: place.left, y: place.top }, all)).flatten();
            SelectObject(dc, old);
            let _ = DeleteObject(bitmap.into());
            found
        });
        let _ = DeleteDC(dc);
        found
    }
}

fn from_file() -> Option<Tone> {
    let mut path = [0u16; 260];
    unsafe {
        SystemParametersInfoW(SPI_GETDESKWALLPAPER, path.len() as u32, Some(path.as_mut_ptr().cast()), Default::default()).ok()?;
    }
    let len = path.iter().position(|c| *c == 0).unwrap_or(path.len());
    if len == 0 {
        return None;
    }
    let picture = icon::thumbnail(&String::from_utf16_lossy(&path[..len]), 96)?;
    Some(palette::from_pixels(picture.as_slice().iter().filter(|p| p.a > 200).map(|p| [p.r, p.g, p.b])))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Elle çalıştırılır: Windows'un hazır resimlerinden çıkan renkleri yazar.
    #[test]
    #[ignore]
    fn print_colors_of_stock_wallpapers() {
        fn visit(dir: &std::path::Path) {
            for path in std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()) {
                if path.is_dir() {
                    visit(&path);
                } else if let Some(picture) = icon::thumbnail(&path.to_string_lossy(), 96) {
                    let c = palette::from_pixels(picture.as_slice().iter().map(|p| [p.r, p.g, p.b])).dark();
                    println!("RENK|{}|{:?}|{:?}|{:?}|{:?}", path.display(), c.board, c.panel, c.accent, c.on_accent);
                }
            }
        }
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
        }
        visit(std::path::Path::new("C:\\Windows\\Web"));
    }
}
