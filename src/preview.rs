//! Bardaki simgenin üstünde durunca pencerenin canlı görüntüsü.

use std::cell::{Cell, RefCell};
use std::error::Error;
use std::time::Duration;

use slint::{ComponentHandle, Timer, TimerMode};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

use crate::switcher::{HEADER, Place, SIDE, Thumbnail, limit};
use crate::geometry::{Rect, Spot};
use crate::{App, Preview, apps, monitors, popup, scenes, with_app};

/// Fare simgeden karta geçerken aradaki boşlukta kart kapanmasın.
const LINGER: Duration = Duration::from_millis(220);
const PICTURE: f32 = 150.0;
const GAP: f32 = 6.0;
/// Sürüklenen pencere başlık çubuğundan tutulmuş gibi durur.
const GRIP: f32 = 16.0;

pub struct PreviewBox {
    pub ui: Preview,
    hwnd: HWND,
    source: Cell<Option<HWND>>,
    thumbnail: RefCell<Option<Thumbnail>>,
    leave_timer: Timer,
    /// Sürüklenirken farenin kartın sol üst köşesine uzaklığı, fiziksel piksel.
    grab: Cell<Option<(i32, i32)>>,
    corner: Cell<(i32, i32)>,
}

impl PreviewBox {
    pub async fn new() -> Result<Self, Box<dyn Error>> {
        let ui = Preview::new()?;
        ui.global::<crate::Resize>().on_at(crate::icon::sized);
        let hwnd = popup::hwnd(ui.window()).await?;
        popup::prepare(hwnd, false);
        crate::glass::watch(hwnd, &ui);
        ui.on_hovered(|on| {
            with_app(|app| if on { app.preview.leave_timer.stop() } else { app.preview.leave() });
        });
        // Kart kendi tıklamasının içindeyken gizlenmesin.
        ui.on_chosen(|| {
            crate::on_app(|app| {
                if let Some(hwnd) = app.preview.source.get() {
                    app.hide_tooltip();
                    app.make_way();
                    popup::focus(hwnd);
                }
            });
        });
        ui.on_closed(|| {
            crate::on_app(|app| {
                if app.preview.source.get().is_some_and(apps::close) {
                    app.hide_tooltip();
                }
            });
        });
        ui.on_dragged(|| _ = with_app(|app| app.preview.follow()));
        ui.on_dropped(|share| crate::on_app(move |app| app.preview.drop_window(app, share)));
        ui.on_closed_quietly(|| crate::on_app(|app| app.preview.close()));
        Ok(Self {
            ui,
            hwnd,
            source: Cell::default(),
            thumbnail: RefCell::default(),
            leave_timer: Timer::default(),
            grab: Cell::default(),
            corner: Cell::default(),
        })
    }

    pub fn is_open(&self) -> bool {
        self.source.get().is_some()
    }

    /// Pencerenin görüntüsü alınamıyorsa yanlış döner ve kart açılmaz.
    pub fn show(&self, app: &App, source: HWND, center: f32) -> bool {
        self.leave_timer.stop();
        // Sürüklenen kart barın üstünden geçerken başka pencereye dönmesin.
        if self.source.get() == Some(source) || self.grab.get().is_some() {
            return true;
        }
        let scale = app.scale();
        let Some(thumbnail) = Thumbnail::of(self.hwnd, source, scale) else {
            self.close();
            return false;
        };
        let (width, height) = board(thumbnail.width, thumbnail.height);
        let (title, icon) = app.apps.describe(source);
        self.ui.set_name(title);
        self.ui.set_picture(icon);
        self.ui.set_board_width(width);
        self.ui.set_board_height(height);
        thumbnail.draw(Place { x: 0.0, y: 0.0, width, height }, scale);
        // Eskisi bırakılınca Windows onu hemen siler.
        self.thumbnail.replace(Some(thumbnail));
        self.source.set(Some(source));

        self.ui.window().set_size(slint::LogicalSize::new(width, height));
        let Spot { x, y, .. } = app.beside_middle(center, (width, height), GAP);
        self.corner.set((x, y));
        let place = || popup::place(self.hwnd, x, y);
        place();
        popup::show_quietly(self.hwnd);
        if let Err(e) = self.ui.show() {
            crate::log(&format!("önizleme açılamadı: {e}"));
        }
        // İlk açılışta winit pencereyi kendi bildiği yere koyabilir.
        place();
        true
    }

    /// Fare simgeden ayrıldı; karta geçmediyse birazdan kapanır.
    pub fn leave(&self) {
        if self.is_open() && self.grab.get().is_none() {
            self.leave_timer.start(TimerMode::SingleShot, LINGER, || {
                // Barın "fare ayrıldı" haberi, kartın "fare geldi" haberinden sonra gelebilir.
                with_app(|app| if !app.preview.ui.get_has_hover() { app.preview.close() });
            });
        }
    }

    pub fn close(&self) {
        self.leave_timer.stop();
        self.grab.take();
        self.ui.set_dragging(false);
        if self.source.take().is_some() {
            self.thumbnail.take();
            let _ = self.ui.hide();
        }
    }

    /// Kart farenin altında onunla gezer.
    fn follow(&self) {
        let mut at = POINT::default();
        if unsafe { GetCursorPos(&mut at) }.is_err() {
            return;
        }
        let (left, top) = self.corner.get();
        let (x, y) = self.grab.get().unwrap_or((at.x - left, at.y - top));
        self.grab.set(Some((x, y)));
        self.corner.set((at.x - x, at.y - y));
        popup::place(self.hwnd, at.x - x, at.y - y);
    }

    /// Pencere bırakılan yere gider. `share`: kart eninin neresinden tutuldu.
    /// Barın üstüne bırakmak vazgeçmektir.
    fn drop_window(&self, app: &App, share: f32) {
        let source = self.source.get();
        self.close();
        let (Some(source), mut at) = (source, POINT::default()) else { return };
        if unsafe { GetCursorPos(&mut at) }.is_err() || app.bar.rect().contains(at.x, at.y) || app.twins.covers(at.x, at.y) {
            return;
        }
        let screen = monitors::at(at);
        let grip = (GRIP * screen.scale()) as i32;
        if scenes::carry(source, &screen, |size| landing((at.x, at.y), size, share, grip, screen.work)) {
            app.make_way();
            popup::focus(source);
        }
    }

    /// Penceresi kapanmış ya da adı değişmişse kart da ona uyar.
    pub fn windows_changed(&self, app: &App) {
        let Some(source) = self.source.get() else { return };
        match app.apps.title_of(source) {
            Some(title) => self.ui.set_name(title),
            None => self.close(),
        }
    }
}

/// `size` boyundaki pencerenin sol üst köşesi: fare başlığını tutuyormuş gibi,
/// ama sığıyorsa bütünüyle ekranın boş yerinde.
fn landing((x, y): (i32, i32), (width, height): (i32, i32), share: f32, grip: i32, work: Rect) -> (i32, i32) {
    let inside = |at: i32, size: i32, from: i32, to: i32| at.min(to - size).max(from);
    let left = x - (width as f32 * share.clamp(0.0, 1.0)) as i32;
    (inside(left, width, work.left, work.right), inside(y - grip, height, work.top, work.bottom))
}

/// Görüntünün oranına uyan kartın eni ve boyu.
fn board(width: f32, height: f32) -> (f32, f32) {
    (PICTURE * limit(width, height).max(1.1) + 2.0 * SIDE, PICTURE + HEADER + SIDE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dropped_window_lands_under_the_pointer_but_stays_on_the_screen() {
        let work = Rect { left: 0, top: 0, right: 1920, bottom: 1040 };
        assert_eq!(landing((900, 300), (800, 600), 0.5, 16, work), (500, 284));
        assert_eq!(landing((5, 5), (800, 600), 0.5, 16, work), (0, 0));
        assert_eq!(landing((1900, 1030), (800, 600), 0.1, 16, work), (1120, 440));
        // Sığmayan pencerenin başlığı görünür kalır.
        assert_eq!(landing((900, 300), (2500, 1200), 0.5, 16, work), (0, 0));
    }

    #[test]
    fn the_card_follows_the_window_shape() {
        assert_eq!(board(1600.0, 1000.0), (260.0, 198.0));
        // Çok dar pencerede başlık sığsın, çok geniş olan ekranı kaplamasın.
        assert_eq!(board(300.0, 1000.0).0, 185.0);
        assert_eq!(board(3840.0, 1000.0).0, 350.0);
    }
}
