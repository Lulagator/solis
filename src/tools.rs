//! Kullanıcının seçtiği programlar ve haftalık ayar yedeği. İkisi de
//! `%USERPROFILE%\.solis\tools.toml` dosyasında durur.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::io;

use serde::{Deserialize, Serialize};
use slint::{Timer, TimerMode};

use crate::calendar::Date;
use crate::lang::tr;
use crate::store::Store;
use crate::{App, backup, catalog, config, looks, on_app, studio, with_app};

const WEEK: u64 = 7 * 24 * 60 * 60;
const DAY: u64 = 24 * 60 * 60;
/// Bundan eski yedek bayattır: haftalık olandan bir gün pay.
const STALE: u64 = 8 * DAY;

/// Programı değiştirilebilen düğmeler, ayarlardaki sırayla: Windows'un açtığı.
pub const PROGRAMS: [&str; 3] = ["ms-screenclip:", "taskmgr.exe", "explorer.exe"];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choice {
    /// Boşsa Windows'unki.
    pub snip: String,
    pub task_manager: String,
    pub explorer: String,
    /// Haftalık yedeğin klasörü; boşsa yedek alınmaz.
    pub backup_folder: String,
    /// Son başarılı yedeğin anı (saniye) ve günü.
    pub backup_done: u64,
    pub backup_day: String,
    pub backup_failed: bool,
}

impl Choice {
    pub fn program(&self, at: usize) -> &str {
        [&self.snip, &self.task_manager, &self.explorer][at]
    }

    fn set_program(&mut self, at: usize, path: String) {
        *[&mut self.snip, &mut self.task_manager, &mut self.explorer][at] = path;
    }

    /// `what` Windows'un programlarından biriyse ve yerine seçilen duruyorsa o.
    pub fn instead(&self, what: &str, exists: impl Fn(&Path) -> bool) -> Option<String> {
        let at = PROGRAMS.iter().position(|program| *program == what)?;
        let chosen = self.program(at);
        (!chosen.is_empty() && exists(Path::new(chosen))).then(|| chosen.to_owned())
    }

    fn due(&self, now: u64) -> bool {
        !self.backup_folder.is_empty() && now.saturating_sub(self.backup_done) >= WEEK
    }

    /// Son sağlam yedek bayatladıysa kaç gün olduğu; hiç alınmadıysa yok.
    fn overdue(&self, now: u64) -> Option<u64> {
        let age = now.saturating_sub(self.backup_done);
        (self.backup_done > 0 && age >= STALE).then_some(age / DAY)
    }

    /// Ayarlardaki açıklama satırı.
    pub fn status(&self) -> String {
        if self.backup_folder.is_empty() {
            return tr("Klasör seçilmedi").into();
        }
        let last = if self.backup_day.is_empty() { tr("Henüz yedek yok").to_owned() } else { trf!("Son yedek: {}", self.backup_day) };
        let head = if self.backup_failed { format!("{} · {last}", tr("Yedek alınamadı")) } else { last };
        format!("{head} · {}", self.backup_folder)
    }
}

/// Kayıt ne derse desin, klasördeki dosya yoksa ya da eskiyse yedek yenilenir.
/// Klasör yoksa (NAS kapalı) bir şey denmez; vakti gelince `due` dener.
fn stale(chosen: &Path, now: u64) -> bool {
    if !chosen.is_dir() {
        return false;
    }
    let written = std::fs::metadata(chosen.join("Solis weekly.solis")).and_then(|file| file.modified());
    let written = written.ok().and_then(|at| at.duration_since(UNIX_EPOCH).ok());
    written.is_none_or(|at| now.saturating_sub(at.as_secs()) >= STALE)
}

pub struct Tools {
    pub choice: Store<Choice>,
    first: Timer,
    hourly: Timer,
    busy: Cell<bool>,
    /// Başarısızlık en çok günde bir haber verilir.
    told: Cell<u64>,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

/// Klasörde bir önceki yedek de kalır. Klasör yoksa (NAS kapalı) oluşturulmaz.
fn write(dir: &Path, chosen: &Path) -> io::Result<()> {
    if !chosen.is_dir() {
        return Err(io::Error::from(io::ErrorKind::NotFound));
    }
    let last = chosen.join("Solis weekly.solis");
    if last.is_file() {
        std::fs::copy(&last, chosen.join("Solis weekly (previous).solis"))?;
    }
    std::fs::write(last, backup::pack(dir)?)
}

impl Tools {
    pub fn new(dir: &Path) -> Self {
        Self { choice: Store::new(dir, "tools.toml", "araçlar"), first: Timer::default(), hourly: Timer::default(), busy: Cell::default(), told: Cell::default() }
    }

    /// Açılıştan biraz sonra ve sonra her saat: hafta dolduysa yedeklenir.
    pub fn start(&self) {
        let tick = || _ = with_app(|app| app.tools.check());
        self.first.start(TimerMode::SingleShot, Duration::from_secs(2 * 60), tick);
        self.hourly.start(TimerMode::Repeated, Duration::from_secs(60 * 60), tick);
    }

    fn check(&self) {
        let choice = self.choice.get().clone();
        if choice.due(now()) {
            return self.back_up();
        }
        if choice.backup_folder.is_empty() {
            return;
        }
        // Ağ klasörüne bakmak arayüzü bekletmesin.
        catalog::worker(move || {
            if stale(Path::new(&choice.backup_folder), now()) {
                on_app(|app| app.tools.back_up());
            }
        });
    }

    pub fn back_up(&self) {
        let folder = PathBuf::from(&self.choice.get().backup_folder);
        let Ok(dir) = config::dir() else { return };
        if folder.as_os_str().is_empty() || self.busy.replace(true) {
            return;
        }
        catalog::worker(move || {
            let done = write(&dir, &folder);
            on_app(move |app| app.tools.backed_up(app, done));
        });
    }

    fn backed_up(&self, app: &App, done: io::Result<()>) {
        self.busy.set(false);
        match done {
            Ok(()) => {
                let day = Date::today().format("d MMMM").to_string();
                self.choice.change(|c| (c.backup_done, c.backup_day, c.backup_failed) = (now(), day, false));
                // Başarı da söylenir: haftalık haber kesilirse bir terslik var demektir.
                let folder = self.choice.get().backup_folder.clone();
                app.notice.show(app, crate::notice::News { glyph: "\u{E73E}", name: tr("Yedek alındı").into(), detail: folder, ..Default::default() });
            }
            Err(e) => {
                crate::log(&format!("haftalık yedek alınamadı: {e}"));
                self.choice.change(|c| c.backup_failed = true);
                if now().saturating_sub(self.told.get()) >= DAY {
                    self.told.set(now());
                    let detail = match self.choice.get().overdue(now()) {
                        Some(days) => trf!("Yedek alınamayan gün sayısı: {}", days),
                        None => e.to_string(),
                    };
                    app.notice.show(app, crate::notice::News { glyph: "\u{E7BA}", name: tr("Yedek alınamadı").into(), detail, ..Default::default() });
                }
            }
        }
        app.studio.sync(app);
    }

    pub fn stop_backup(&self, app: &App) {
        self.choice.change(|c| {
            c.backup_folder.clear();
            c.backup_day.clear();
            (c.backup_done, c.backup_failed) = (0, false);
        });
        app.studio.sync(app);
    }

    pub fn reset_program(&self, app: &App, at: usize) {
        self.choice.change(|c| c.set_program(at, String::new()));
        app.studio.sync(app);
    }

    /// Seçme penceresi düzenleme penceresinin altında kalmasın diye o kapanır,
    /// seçimden sonra aynı sayfada açılır. `at` yoksa yedek klasörü seçilir.
    pub fn choose(&self, app: &App, at: Option<usize>) {
        app.set_editing(false);
        catalog::worker(move || {
            let chosen = if at.is_some() { looks::choose_program() } else { looks::choose(true) };
            on_app(move |app| {
                if let Some(path) = chosen.map(|path| path.display().to_string()) {
                    match at {
                        Some(at) => app.tools.choice.change(|c| c.set_program(at, path)),
                        None => {
                            app.tools.choice.change(|c| {
                                c.backup_day.clear();
                                (c.backup_folder, c.backup_done) = (path, 0);
                            });
                            app.tools.told.set(0);
                            // İlk yedek hemen alınır, klasör yazılamıyorsa belli olsun.
                            app.tools.back_up();
                        }
                    }
                }
                app.studio.open(app, studio::Page::Main);
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn only_a_chosen_program_that_exists_takes_over() {
        let choice = Choice { snip: "C:\\Snagit.exe".into(), ..Default::default() };
        assert_eq!(choice.instead("ms-screenclip:", |_| true).as_deref(), Some("C:\\Snagit.exe"));
        assert_eq!(choice.instead("ms-screenclip:", |_| false), None);
        assert_eq!(choice.instead("taskmgr.exe", |_| true), None);
        assert_eq!(choice.instead("notepad.exe", |_| true), None);
    }

    #[test]
    fn a_backup_is_due_after_a_week_and_only_with_a_folder() {
        let choice = Choice { backup_folder: "X:\\b".into(), backup_done: 1000, ..Default::default() };
        assert!(!choice.due(1000 + WEEK - 1) && choice.due(1000 + WEEK));
        assert!(!Choice::default().due(u64::MAX));
    }

    #[test]
    fn an_old_or_missing_backup_file_is_noticed() {
        let out = std::env::temp_dir().join(format!("solis-stale-{}", std::process::id()));
        assert!(!stale(&out, now()));
        fs::create_dir_all(&out).unwrap();
        assert!(stale(&out, now()));
        fs::write(out.join("Solis weekly.solis"), "x").unwrap();
        assert!(!stale(&out, now()) && stale(&out, now() + 9 * DAY));
        fs::remove_dir_all(out).unwrap();
        let choice = Choice { backup_done: 1000, ..Default::default() };
        assert_eq!((choice.overdue(1000 + STALE - 1), choice.overdue(1000 + 10 * DAY)), (None, Some(10)));
        assert_eq!(Choice::default().overdue(u64::MAX), None);
    }

    #[test]
    fn the_previous_backup_stays_and_a_missing_folder_fails() {
        let root = std::env::temp_dir().join(format!("solis-weekly-{}", std::process::id()));
        let (dir, out) = (root.join("dir"), root.join("out"));
        fs::create_dir_all(&dir).unwrap();
        assert!(write(&dir, &out).is_err() && !out.exists());
        fs::create_dir_all(&out).unwrap();
        fs::write(dir.join("pins.toml"), "one").unwrap();
        write(&dir, &out).unwrap();
        fs::write(dir.join("pins.toml"), "two").unwrap();
        write(&dir, &out).unwrap();
        assert!(fs::read_to_string(out.join("Solis weekly.solis")).unwrap().contains("two"));
        assert!(fs::read_to_string(out.join("Solis weekly (previous).solis")).unwrap().contains("one"));
        fs::remove_dir_all(root).unwrap();
    }
}
