//! Adada bir an görünenler: değişen ses, gelen bildirim, küçük haberler.
//! Ada barda değilse ya da bar görünmüyorsa çağıran kendi penceresini açar.

use std::cell::{Cell, RefCell};
use std::time::Duration;

use slint::{ComponentHandle, Image, Timer, TimerMode};

use crate::config::NewsPlace;
use crate::widgets::Kind;
use crate::{App, Flash, catalog, with_app};

const LEVEL: Duration = Duration::from_millis(1700);
const NEWS: Duration = Duration::from_millis(5200);

type Action = Box<dyn FnOnce(&App)>;

#[derive(Default)]
pub struct Live {
    timer: Timer,
    /// Görünen habere tıklanınca yapılacak iş.
    action: RefCell<Option<Action>>,
    /// Haberden tutulup sürüklenebilecek dosya.
    carried: RefCell<Option<String>>,
    /// Kaçırılmaması gereken haber ekranda; ötekiler onu silmesin.
    held: Cell<bool>,
    /// Kaçıncı haber; geç gelen simge başkasının üstüne konmasın.
    turn: Cell<u32>,
}

impl Live {
    pub fn has_room(app: &App) -> bool {
        let bar = app.here();
        app.board.shows(Kind::Island)
            && !bar.config().edge.is_upright()
            && !(bar.is_hidden() || bar.is_tucked() || bar.editing.get())
            && !app.island.countdown().is_some_and(|(.., over)| over)
            && !app.island.is_alarming()
    }

    fn put(&self, app: &App, flash: Flash, stay: Duration) {
        self.turn.set(self.turn.get().wrapping_add(1));
        self.carried.take();
        self.held.set(false);
        app.each_data(|data| data.set_flash(flash.clone()));
        self.timer.start(TimerMode::SingleShot, stay, || _ = with_app(|app| app.live.clear(app)));
    }

    pub fn level(&self, app: &App, glyph: &str, level: f32) -> bool {
        if self.held.get() || !Self::has_room(app) {
            return false;
        }
        self.action.take();
        let value = trf!("%{}", format_args!("{:.0}", level * 100.0)).into();
        self.put(app, Flash { kind: 1, glyph: glyph.into(), level, value, ..Default::default() }, LEVEL);
        true
    }

    /// `program` verilirse simgesi işaretin yerine geçer.
    pub fn news(&self, app: &App, flash: Flash, program: Option<String>, action: Option<Action>) -> bool {
        app.bar.config().show_news && self.offer(app, flash, program, action, NEWS)
    }

    /// Kendi ayarı olan ya da ekranda daha uzun kalması gereken haber.
    pub fn offer(&self, app: &App, mut flash: Flash, program: Option<String>, action: Option<Action>, stay: Duration) -> bool {
        if self.held.get() || app.bar.config().news_place != NewsPlace::Bar || !Self::has_room(app) {
            return false;
        }
        if flash.title.is_empty() {
            flash.title = std::mem::take(&mut flash.text);
        }
        self.put(app, Flash { kind: 2, ..flash }, stay);
        self.action.replace(action);
        if let Some(program) = program {
            let turn = self.turn.get();
            catalog::icons(vec![program], move |_, pixels| {
                let Some(pixels) = pixels else { return };
                crate::on_app(move |app| {
                    if app.live.turn.get() == turn {
                        let icon = Image::from_rgba8_premultiplied(pixels);
                        app.each_data(|data| data.set_flash(Flash { icon: icon.clone(), ..data.get_flash() }));
                    }
                });
            });
        }
        true
    }

    /// Giriş kodu: süresi dolana kadar başka haber üstüne gelmez, yalnız yeni kod gelir.
    pub fn hold(&self, app: &App, flash: Flash, action: Option<Action>, stay: Duration) -> bool {
        let before = self.held.replace(false);
        let shown = self.offer(app, flash, None, action, stay);
        self.held.set(shown || before);
        shown
    }

    /// Görünen haber tutulup sürüklenince bu dosya gider.
    pub fn carry(&self, path: String) {
        self.carried.replace(Some(path));
    }

    /// Bırakılana kadar dönmez.
    pub fn drag(&self, app: &App) {
        let Some(path) = self.carried.take() else { return };
        self.timer.stop();
        let turn = self.turn.get();
        app.here_ui(|ui| _ = crate::shelf::drag_out(app.here().hwnd(), ui.window(), &path));
        // Sürüklerken yeni bir haber geldiyse o kalır.
        if self.turn.get() == turn {
            self.clear(app);
        }
    }

    pub fn clicked(&self, app: &App) {
        let action = self.action.take();
        self.clear(app);
        if let Some(action) = action {
            action(app);
        }
    }

    fn clear(&self, app: &App) {
        self.timer.stop();
        self.action.take();
        self.carried.take();
        self.held.set(false);
        self.turn.set(self.turn.get().wrapping_add(1));
        // Yazılar kalır ki kapanırken boşalmasın.
        app.each_data(|data| data.set_flash(Flash { kind: 0, ..data.get_flash() }));
    }
}
