//! Ses tuşlarının ekran üstündeki göstergesi. Ada görünürken ses orada
//! yazar; bar gizliyken, tam ekranda ya da ada barda değilken ekranın üst
//! ortasında bu hap açılır.

use std::error::Error;
use std::time::Duration;

use slint::{ComponentHandle, Timer, TimerMode};
use windows::Win32::Foundation::HWND;

use crate::{App, Loudness, popup, with_app};

const WIDTH: f32 = 280.0;
const SHOWN: Duration = Duration::from_millis(1500);
const FADE: Duration = Duration::from_millis(280);

pub struct LoudnessBox {
    pub ui: Loudness,
    hwnd: HWND,
    timer: Timer,
}

impl LoudnessBox {
    pub async fn new() -> Result<Self, Box<dyn Error>> {
        let ui = Loudness::new()?;
        ui.global::<crate::Resize>().on_at(crate::icon::sized);
        let hwnd = popup::hwnd(ui.window()).await?;
        popup::prepare(hwnd, true);
        crate::glass::watch(hwnd, &ui);
        Ok(Self { ui, hwnd, timer: Timer::default() })
    }

    pub fn show(&self, app: &App, glyph: &str, level: f32) {
        let bar = app.here();
        let Some(screen) = bar.monitor() else { return };
        self.ui.set_glyph(glyph.into());
        self.ui.set_silent(level <= 0.0);
        self.ui.set_level(level);
        self.ui.set_label(trf!("%{}", format_args!("{:.0}", level * 100.0)).into());
        // Tuşa basılı tutulurken pencere yerinden oynatılmaz, arkası yeniden okunmaz.
        if !self.ui.get_open() {
            // Üstteki bar görünüyorsa onun altında açılır.
            let hidden = bar.is_hidden() || bar.is_tucked();
            let top = if hidden { screen.area.top } else { screen.work.top };
            let scale = screen.dpi as f32 / 96.0;
            popup::place(self.hwnd, (screen.area.left + screen.area.right - (WIDTH * scale) as i32) / 2, top);
            // Bazı bilgisayarlarda saydam pencerenin boş yeri de açık bir şerit gibi görünüyor.
            let px = |v: f32| (v * scale).ceil() as i32;
            popup::clip(self.hwnd, px(self.ui.get_pill_x()) - 1, 0, px(self.ui.get_pill_width()) + 2, px(self.ui.get_pill_bottom()) + 1);
            popup::show_quietly(self.hwnd);
            if let Err(e) = self.ui.show() {
                return crate::log(&format!("ses göstergesi açılamadı: {e}"));
            }
            self.ui.set_open(true);
        }
        self.timer.start(TimerMode::SingleShot, SHOWN, || _ = with_app(|app| app.loudness.close()));
    }

    fn close(&self) {
        self.ui.set_open(false);
        self.timer.start(TimerMode::SingleShot, FADE, || {
            with_app(|app| {
                let _ = app.loudness.ui.hide();
            });
        });
    }
}
