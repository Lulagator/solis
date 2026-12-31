//! Ekran parlaklığı: monitörlerde kendi ayarları üzerinden (DDC/CI), dizüstünün
//! ekranında Windows üzerinden. Yavaş cevap verdikleri için ayrı iş
//! parçacığında konuşulur.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::Duration;

use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint};
use windows::core::{Error, Result};

use crate::backlight::Backlight;

enum Message {
    Read,
    Set(f32),
}

pub struct Brightness(Sender<Message>);

impl Brightness {
    /// `on_change` ayrı iş parçacığında çağrılır. Ekran desteklemiyorsa `None`.
    pub fn start(on_change: fn(Option<f32>)) -> Self {
        let (send, receive) = channel();
        thread::spawn(move || run(receive, on_change));
        Self(send)
    }

    /// Monitör kendi düğmesiyle değiştirilince haber vermez, gerektikçe sorulur.
    pub fn read(&self) {
        let _ = self.0.send(Message::Read);
    }

    pub fn set(&self, to: f32) {
        let _ = self.0.send(Message::Set(to.clamp(0.0, 1.0)));
    }
}

/// Monitörler arada bir cevap vermez; hemen yeniden sorulunca çoğu zaman düzelir.
const TRIES: u32 = 3;
const PAUSE: Duration = Duration::from_millis(50);
/// Daha önce konuşmuş ekran bu kadar kez susarsa sürgü kalkar.
const PATIENCE: u32 = 3;

/// Sürgünün göstereceği değer.
#[derive(Default)]
struct Shown {
    last: Option<f32>,
    silent: u32,
}

impl Shown {
    /// Tek bir aksama sürgüyü gizlemez, son bilinen değer kalır.
    fn heard(&mut self, answer: Option<f32>) -> Option<f32> {
        self.silent = if answer.is_some() { 0 } else { self.silent + 1 };
        if answer.is_some() || self.silent >= PATIENCE {
            self.last = answer;
        }
        self.last
    }
}

fn run(receive: Receiver<Message>, on_change: fn(Option<f32>)) {
    let mut backlight: Option<Backlight> = None;
    // Son okumaya dizüstünün kendi ekranı mı cevap verdi?
    let mut built_in = false;
    // Hangi ekranın en az ve en çok değeri; her adımda yeniden sorulmaz.
    let mut range: Option<(String, (u32, u32))> = None;
    let screen = || crate::monitors::primary().map(|m| m.name).unwrap_or_default();
    let mut shown = Shown::default();
    while let Ok(first) = receive.recv() {
        // Sürgü sürüklenirken biriken isteklerin yalnızca sonuncusu gider; okuma onu silmez.
        let (mut wanted, mut look, mut silent) = (None, false, false);
        for message in std::iter::once(first).chain(receive.try_iter()) {
            match message {
                Message::Read => look = true,
                Message::Set(to) => wanted = Some(to),
            }
        }
        if let Some(to) = wanted {
            let done = if built_in {
                backlight.as_ref().is_some_and(|b| b.set(to).inspect_err(|e| crate::log(&format!("ekran parlaklığı ayarlanamadı: {e}"))).is_ok())
            } else {
                let on = screen();
                let set = patiently("parlaklığı ayarlanamadı", |m| {
                    let (min, max) = match &range {
                        Some((of, range)) if *of == on => *range,
                        _ => read(m).map(|(min, _, max)| (min, max))?,
                    };
                    range = Some((on.clone(), (min, max)));
                    call(unsafe { SetMonitorBrightness(m.hPhysicalMonitor, raw(min, max, to)) })
                });
                set.is_ok()
            };
            if done {
                shown.heard(Some(to));
            }
            if done && look {
                // Yavaş ekran hemen sorulunca eski değeri söyler.
                look = false;
                on_change(Some(to));
            }
            // Ayarlanamadıysa ekranın gerçek değeri gösterilir.
            look |= !done;
            // Az önce defalarca denendi, okurken bir kez sormak yeter.
            silent = !done;
        }
        if look {
            let answer = if built_in || silent { monitor(read) } else { patiently("parlaklığı okunamadı", read) };
            let outer = answer.ok().map(|(min, now, max)| {
                range = Some((screen(), (min, max)));
                level(min, now, max)
            });
            let inner = if outer.is_some() {
                None
            } else {
                range = None;
                if backlight.is_none() {
                    backlight = Backlight::connect().inspect_err(|e| crate::log(&format!("ekran parlaklığına bağlanılamadı: {e}"))).ok();
                }
                backlight.as_ref().and_then(Backlight::read)
            };
            let was = std::mem::replace(&mut built_in, inner.is_some());
            // Ayar öbür ekrana gitmişse şimdi cevap verene yapılır.
            let late = wanted.filter(|to| built_in && !was && backlight.as_ref().is_some_and(|b| b.set(*to).is_ok()));
            on_change(shown.heard(late.or(outer).or(inner)));
        }
    }
}

/// Ekranla konuşur, cevap gelmezse kısa aralarla yeniden dener.
fn patiently<T>(what: &str, mut action: impl FnMut(&PHYSICAL_MONITOR) -> Result<T>) -> Result<T> {
    let mut result = monitor(&mut action);
    for _ in 1..TRIES {
        if result.is_ok() {
            break;
        }
        thread::sleep(PAUSE);
        result = monitor(&mut action);
    }
    result.inspect_err(|e| crate::log(&format!("monitörün {what}: {e}")))
}

fn call(answer: i32) -> Result<()> {
    if answer == 0 { Err(Error::from_thread()) } else { Ok(()) }
}

fn read(monitor: &PHYSICAL_MONITOR) -> Result<(u32, u32, u32)> {
    let (mut min, mut now, mut max) = (0, 0, 0);
    call(unsafe { GetMonitorBrightness(monitor.hPhysicalMonitor, &mut min, &mut now, &mut max) })?;
    if max > min { Ok((min, now, max)) } else { Err(Error::empty()) }
}

fn level(min: u32, now: u32, max: u32) -> f32 {
    (now.clamp(min, max) - min) as f32 / (max - min) as f32
}

fn raw(min: u32, max: u32, level: f32) -> u32 {
    min + ((max - min) as f32 * level).round() as u32
}

fn monitor<T>(action: impl FnOnce(&PHYSICAL_MONITOR) -> Result<T>) -> Result<T> {
    unsafe {
        let screen = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        let mut count = 0;
        GetNumberOfPhysicalMonitorsFromHMONITOR(screen, &mut count)?;
        let mut monitors = vec![PHYSICAL_MONITOR::default(); count as usize];
        GetPhysicalMonitorsFromHMONITOR(screen, &mut monitors)?;
        let result = monitors.first().map_or_else(|| Err(Error::empty()), action);
        let _ = DestroyPhysicalMonitors(&monitors);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_silence_does_not_hide_the_slider() {
        let mut shown = Shown::default();
        // Hiç cevap vermemiş ekranın sürgüsü olmaz.
        assert_eq!(shown.heard(None), None);
        assert_eq!(shown.heard(Some(0.4)), Some(0.4));
        assert_eq!((shown.heard(None), shown.heard(None)), (Some(0.4), Some(0.4)));
        assert_eq!(shown.heard(Some(0.6)), Some(0.6));
        assert_eq!((shown.heard(None), shown.heard(None), shown.heard(None)), (Some(0.6), Some(0.6), None));
    }

    #[test]
    fn monitor_range_maps_to_a_slider_and_back() {
        assert_eq!(level(0, 50, 100), 0.5);
        assert_eq!(level(20, 10, 80), 0.0);
        assert_eq!(raw(20, 80, 0.5), 50);
        assert_eq!(raw(0, 100, 1.0), 100);
    }
}
