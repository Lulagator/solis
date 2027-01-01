//! Oyun modu: oyun ekranı kaplayınca Windows'un bildirimleri susar, barın
//! süsleri durur; oyundan çıkınca o arada gelenler tek satırda özetlenir.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use slint::{Timer, TimerMode};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};

use crate::lang::tr;
use crate::notice::{Action, News};
use crate::widgets::{Card, Kind};
use crate::{App, Flash, apps, catalog, icon, inbox, on_app, registry, with_app};

/// Oyun açılırken ekranı birkaç kez kaplayıp bırakabilir.
const SETTLE: Duration = Duration::from_millis(1500);
const SHOWN: Duration = Duration::from_secs(9);
/// Windows'un oyun çubuğunun tanıdığı oyunlar.
const KNOWN: &str = "System\\GameConfigStore\\Children";
const FOLDERS: [&str; 9] =
    ["\\steamapps\\common\\", "\\epic games\\", "\\xboxgames\\", "\\riot games\\", "\\gog galaxy\\games\\", "\\gog games\\", "\\ea games\\", "\\ubisoft game launcher\\games\\", "\\roblox\\versions\\"];

static ON: AtomicBool = AtomicBool::new(false);
/// Susturma ile geri açma birbirinin arasına girmesin.
static TURN: Mutex<()> = Mutex::new(());

/// Şu an oyun modunda mı?
pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

#[derive(Default)]
pub struct Play {
    timer: Timer,
    /// Oyunun başladığı an.
    since: Cell<Option<i64>>,
}

fn is_game(path: &str) -> bool {
    let lower = path.to_lowercase();
    // Oyun yapma programı oyun değildir.
    !lower.ends_with("\\robloxstudiobeta.exe")
        && (FOLDERS.iter().any(|f| lower.contains(f)) || registry::children(KNOWN).iter().any(|child| registry::text(&format!("{KNOWN}\\{child}"), "MatchedExeFullPath").is_some_and(|known| known.eq_ignore_ascii_case(path))))
}

/// Bildirimleri biz susturduk; yarıda kapanırsak açılışta geri açılır.
fn mark() -> Option<PathBuf> {
    Some(crate::config::dir().ok()?.join("quiet.state"))
}

fn hush() {
    let _turn = TURN.lock();
    // Sıra gelene kadar oyundan çıkılmış olabilir.
    if !on() || crate::autostart::testing() || inbox::quiet().unwrap_or(true) {
        return;
    }
    let Some(mark) = mark() else { return };
    if std::fs::write(&mark, "1").is_ok() && let Err(e) = inbox::set_quiet(true) {
        crate::log(&format!("bildirimler susturulamadı: {e}"));
        let _ = std::fs::remove_file(mark);
    }
}

/// Yalnızca bizim susturduğumuzu geri açar.
pub fn restore() {
    let _turn = TURN.lock();
    let Some(mark) = mark().filter(|mark| mark.exists()) else { return };
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    match inbox::set_quiet(false) {
        Ok(()) => _ = std::fs::remove_file(mark),
        Err(e) => crate::log(&format!("bildirimler geri açılamadı: {e}")),
    }
}

impl Play {
    /// Barın görünürlüğü ya da ayarlar değişti.
    pub fn sync(&self, app: &App) {
        let wanted = app.bar.config().game_mode && app.is_covered();
        if wanted == self.since.get().is_some() {
            return self.timer.stop();
        }
        self.timer.start(TimerMode::SingleShot, SETTLE, || {
            with_app(|app| {
                let wanted = app.bar.config().game_mode && app.is_covered();
                match (wanted, app.play.since.get()) {
                    (true, None) => app.play.look(app),
                    (false, Some(since)) => app.play.leave(app, since),
                    _ => {}
                }
            });
        });
    }

    fn look(&self, app: &App) {
        let mut screens = vec![app.bar.monitor()];
        app.twins.each(|twin| screens.push(twin.bar.monitor()));
        let paths: Vec<String> = screens.into_iter().flatten().filter_map(|m| apps::covering(m.area)).filter_map(icon::exe_path).collect();
        catalog::worker(move || {
            if paths.iter().any(|path| is_game(path)) {
                on_app(|app| app.play.enter(app));
            }
        });
    }

    fn enter(&self, app: &App) {
        if self.since.get().is_some() || !app.is_covered() {
            return;
        }
        self.since.set(Some(inbox::now()));
        ON.store(true, Ordering::Relaxed);
        app.apply_colors();
        app.wave.sync(app);
        catalog::worker(hush);
    }

    fn leave(&self, app: &App, since: i64) {
        self.since.set(None);
        ON.store(false, Ordering::Relaxed);
        app.apply_colors();
        app.wave.sync(app);
        catalog::worker(move || {
            restore();
            let missed = inbox::since(since);
            on_app(move |app| {
                app.inbox.sync(app);
                tell(app, &missed);
            });
        });
    }
}

/// "Discord 2, WhatsApp 1": en çok gelen önde.
fn sum(apps: &[String]) -> String {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    apps.iter().for_each(|app| *counts.entry(app).or_default() += 1);
    let mut counts: Vec<_> = counts.into_iter().collect();
    counts.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    counts.iter().map(|(app, count)| format!("{app} {count}")).collect::<Vec<_>>().join(", ")
}

fn tell(app: &App, missed: &[String]) {
    if missed.is_empty() || app.is_covered() {
        return;
    }
    let name = trf!("Oyundayken {} bildirim geldi", missed.len());
    let detail = sum(missed);
    let open = || -> Action {
        Box::new(|app| {
            let center = app.board.center_of(Kind::Island).unwrap_or(app.bar_length() / 2.0);
            app.island.toggle_card(app, Card::Inbox, center);
        })
    };
    let flash = Flash { glyph: "\u{E7FC}".into(), title: name.as_str().into(), text: detail.as_str().into(), hue: 265.0, ..Default::default() };
    if !app.live.offer(app, flash, None, Some(open()), SHOWN) {
        app.notice.show(app, News { glyph: "\u{E7FC}", name, detail, hue: 265.0, action: Some((tr("Göster"), open())), ..Default::default() });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_busiest_comes_first() {
        let apps = ["WhatsApp", "Discord", "Discord"].map(str::to_owned);
        assert_eq!(sum(&apps), "Discord 2, WhatsApp 1");
    }

    #[test]
    fn films_are_not_games() {
        assert!(is_game("D:\\SteamLibrary\\steamapps\\common\\Portal\\portal.exe"));
        assert!(!is_game("C:\\Program Files\\VideoLAN\\VLC\\vlc.exe"));
        assert!(!is_game("C:\\Users\\x\\AppData\\Local\\Roblox\\Versions\\v1\\RobloxStudioBeta.exe"));
    }
}
