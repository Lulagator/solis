//! Adadaki müzik çubuklarının gerçek sesi: çalan uygulamanın o anki ses düzeyi.
//! Ses kaydedilmez, Windows'tan yalnızca yüksekliğini söyleyen bir sayı gelir.
//! Müzik çalmıyorken, çubuklar görünmüyorken ve hafif modda hiç çalışmaz.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};

use crate::widgets::Kind;
use crate::{App, Theme, Wave, mixer, on_app};
use slint::Global;

const EVERY: Duration = Duration::from_millis(125);
/// Bu kadar adım ses gelmezse uygulama başka bir oturum açmış olabilir.
const SILENT: u32 = 24;
/// Aramalar en çok bir dakikaya kadar seyrekleşir.
const LONGEST: u32 = 480;

#[derive(Default)]
pub struct Meter {
    /// Ölçülen uygulama ve ölçümü durduran işaret.
    running: RefCell<Option<(String, Arc<AtomicBool>)>>,
}

/// Son üç ölçü. Sessiz çalan parça da kıpırdasın diye en yükseğe oranlanır.
#[derive(Default)]
struct Shape {
    last: [f32; 3],
    top: f32,
}

impl Shape {
    fn next(&mut self, peak: f32) -> Wave {
        self.top = (self.top * 0.985).max(peak).max(0.02);
        let height = (peak / self.top).clamp(0.0, 1.0).powf(1.4);
        self.last = [height, self.last[0], self.last[1]];
        // Yeni ses ortada doğar, yanlara yayılır.
        Wave { real: true, left: self.last[1] * 0.85, middle: self.last[0], right: self.last[2] * 0.75 }
    }
}

impl Meter {
    pub fn sync(&self, app: &App) {
        let shown = app.board.shows(Kind::Island) || app.board.shows(Kind::Music);
        let wanted = shown && app.island.is_playing() && !app.is_asleep() && !Theme::get(&app.ui).get_still();
        let id = app.island.music_app();
        let now = self.running.borrow().as_ref().map(|(id, _)| id.clone());
        if now.as_ref() == Some(&id).filter(|_| wanted) {
            return;
        }
        if let Some((_, stop)) = self.running.take() {
            stop.store(true, Ordering::Relaxed);
            app.each_data(|data| data.set_wave(Wave::default()));
        }
        if !wanted {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        self.running.replace(Some((id.clone(), stop.clone())));
        thread::spawn(move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            run(&id, &stop);
            unsafe { CoUninitialize() };
        });
    }
}

fn run(id: &str, stop: &Arc<AtomicBool>) {
    let mut meters: Vec<IAudioMeterInformation> = mixer::meters(id);
    let (mut shape, mut silent, mut sent) = (Shape::default(), 0u32, Wave::default());
    let mut wait = SILENT;
    while !stop.load(Ordering::Relaxed) {
        let peak = meters.iter().filter_map(|m| unsafe { m.GetPeakValue() }.ok()).fold(0.0, f32::max);
        if peak > 0.0 {
            (silent, wait) = (0, SILENT);
        } else {
            silent += 1;
        }
        // Oturumları aramak ölçmekten ağırdır: bulunamadıkça ara açılır.
        if silent >= wait {
            meters = mixer::meters(id);
            (silent, wait) = (0, (wait * 2).min(LONGEST));
        }
        // Hiç ses duyulmadıysa ölçülemiyordur: çubuklar eskisi gibi oynar.
        let wave = if shape.top == 0.0 && peak == 0.0 { Wave::default() } else { shape.next(peak) };
        if wave != sent {
            sent = wave.clone();
            let stop = stop.clone();
            on_app(move |app| {
                if !stop.load(Ordering::Relaxed) {
                    app.each_bar(|ui| crate::Data::get(ui).set_wave(wave.clone()));
                }
            });
        }
        thread::sleep(EVERY);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiet_songs_move_too() {
        let mut shape = Shape::default();
        for _ in 0..5 {
            shape.next(0.1);
        }
        assert!((shape.next(0.1).middle - 1.0).abs() < 0.05);
        let down = shape.next(0.05);
        assert!(down.middle < 0.5 && down.left > 0.8);
        assert_eq!(Shape::default().next(0.0).middle, 0.0);
    }
}
