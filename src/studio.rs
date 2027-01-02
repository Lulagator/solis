//! Barı düzenleme ekranı: widget rafı, temalar ve davranış. Düzenlerken
//! yapılan her değişiklik geri alınabilir.

use std::cell::{Cell, RefCell};
use std::error::Error;
use std::rc::Rc;

use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use windows::Win32::Foundation::HWND;

use crate::kuma;
use crate::lang::tr;
use crate::cards::list;
use crate::config::{Align, Config, Edge, HideSpeed, IconBack, Language, MAX_HEIGHT, MIN_HEIGHT, MIN_SOLID, NewsPlace, Units};
use crate::layout::Layout;
use crate::ramp::{self, Dot, Ramp};
use crate::themes::{Accent, Shape, Style, Surface, Theme};
use crate::widgets::{GROUPS, Kind};
use crate::{App, Bead, NoteLine, RampDot, VersionNotes, Studio, SwitchCard, ThemeCard, change_config, popup, quick, with_app};

const SIZE: (f32, f32) = (820.0, 470.0);
/// Geri alınabilen adım sayısı.
const STEPS: usize = 60;

/// Ayarların başlıkları; sıra numarası arayüzdeki sayfadır.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Widgets,
    Look,
    Bar,
    News,
    Keys,
    Main,
    Links,
    Notes,
}

impl Page {
    pub const ALL: [Self; 8] = [Self::Widgets, Self::Look, Self::Bar, Self::News, Self::Keys, Self::Main, Self::Links, Self::Notes];

    pub fn face(self) -> (&'static str, &'static str) {
        match self {
            Self::Widgets => ("\u{E71D}", tr("Widget'lar")),
            Self::Look => ("\u{E790}", tr("Görünüm")),
            Self::Bar => ("\u{E90E}", tr("Bar")),
            Self::News => ("\u{EA8F}", tr("Bildirimler")),
            Self::Keys => ("\u{E765}", tr("Kısayollar")),
            Self::Main => ("\u{E713}", tr("Genel")),
            Self::Links => ("\u{E71B}", tr("Bağlantılar")),
            Self::Notes => ("\u{E789}", tr("Yenilikler")),
        }
    }
}

/// Aç kapa ayarları: simge, ad, açıklama, şimdiki hali, değiştiren, sayfası.
pub type Switch = (&'static str, &'static str, &'static str, fn(&Config) -> bool, fn(&mut Config), Page);

pub const SWITCHES: [Switch; 27] = [
    ("\u{E90E}", "Windows görev çubuğunu gizle", "Solis kapanınca kendiliğinden geri gelir", |c| c.hide_windows_taskbar, |c| {
        c.hide_windows_taskbar = !c.hide_windows_taskbar
    }, Page::Bar),
    ("\u{E721}", "Win tuşu Uygulamalar'ı açsın", "Kapalıyken Windows'un Başlat menüsü açılır", |c| c.replace_start, |c| c.replace_start = !c.replace_start, Page::Keys),
    ("\u{E7C4}", "Alt+Tab'ı Solis göstersin", "Arama ve pencere kapatma düğmesiyle", |c| c.replace_alt_tab, |c| c.replace_alt_tab = !c.replace_alt_tab, Page::Keys),
    ("\u{E790}", "Her widget kendi renginde", "Kapalıyken hepsi vurgu renginde olur", |c| c.widget_colors, |c| c.widget_colors = !c.widget_colors, Page::Look),
    ("\u{E9D9}", "Göstergeler hep canlı kalsın", "Kapalıyken fare barın üstündeyken canlanır", |c| c.live_gauges, |c| c.live_gauges = !c.live_gauges, Page::Main),
    ("\u{E90D}", "Masaüstü düğmesi", "Barın sonundaki ince şerit", |c| c.show_desktop, |c| c.show_desktop = !c.show_desktop, Page::Bar),
    ("\u{E767}", "Alarm ve sayaç ses çıkarsın", "Süre bitince kısa bir ses", |c| c.timer_sound, |c| c.timer_sound = !c.timer_sound, Page::News),
    ("\u{E7E8}", "Bilgisayarla birlikte açılsın", "Oturum açılınca bar hazır olur", |c| c.start_with_windows, |c| c.start_with_windows = !c.start_with_windows, Page::Main),
    ("\u{E7F4}", "Bar bütün ekranlarda dursun", "Birden çok ekran bağlıyken her birinde", |c| c.every_screen, |c| c.every_screen = !c.every_screen, Page::Bar),
    ("\u{E77F}", "Win+V'yi Solis açsın", "Kopyaladıkların bellekte durur, sabitlediklerin kalır", |c| c.replace_clipboard, |c| c.replace_clipboard = !c.replace_clipboard, Page::Keys),
    ("\u{E722}", "Alınan ekran görüntüsü belirsin", "Oradan istediğin yere sürüklenir", |c| c.show_captures, |c| c.show_captures = !c.show_captures, Page::News),
    ("\u{F133}", "Yılbaşı efekti", "Barın üstüne renkli ışıklar asılır", |c| c.snow, |c| c.snow = !c.snow, Page::Look),
    ("\u{E995}", "Ses tuşlarında Solis göstergesi", "Windows'un ses kutusu çıkmaz, ses adada görünür", |c| c.replace_volume, |c| c.replace_volume = !c.replace_volume, Page::News),
    ("\u{EA8F}", "Gelen bildirimler belirsin", "Aşağıda seçtiğin yerde birkaç saniye görünür", |c| c.show_news, |c| c.show_news = !c.show_news, Page::News),
    ("\u{E8BE}", "Hafif mod", "Süsler kıpırdamaz; enerji tasarrufu açıkken de böyledir", |c| c.calm, |c| c.calm = !c.calm, Page::Main),
    ("\u{E8BD}", "Simgelerde bildirim sayısı", "Uygulamaya bakınca kaybolur", |c| c.show_badges, |c| c.show_badges = !c.show_badges, Page::News),
    ("\u{E734}", "En çok kullanılanlar görünsün", "Başlat ekranındaki sık açtıkların bölümü", |c| c.show_frequent, |c| c.show_frequent = !c.show_frequent, Page::Bar),
    ("\u{E787}", "Saat takvimi açsın", "Kapalıyken saat kartı açılır", |c| c.clock_calendar, |c| c.clock_calendar = !c.clock_calendar, Page::Bar),
    ("\u{E70E}", "Gizli simge oku sağda dursun", "Kapalıyken Windows'taki gibi simgelerin solunda", |c| c.tray_arrow_right, |c| c.tray_arrow_right = !c.tray_arrow_right, Page::Bar),
    ("\u{E706}", "Adada hava görünsün", "Kapalıyken ada saati gösterir", |c| c.island_weather, |c| c.island_weather = !c.island_weather, Page::Bar),
    ("\u{E7F4}", "Her ekran kendi uygulamalarını göstersin", "Kapalıyken bütün barlarda hepsi durur", |c| c.own_apps, |c| c.own_apps = !c.own_apps, Page::Bar),
    ("\u{E740}", "Pencere ekranı kaplayınca gizlensin", "Fareyi ekranın kenarına götürünce geri gelir", |c| c.hide_for_maximized, |c| {
        c.hide_for_maximized = !c.hide_for_maximized
    }, Page::Bar),
    ("\u{ED1A}", "Bar hep gizlensin", "Fareyi ekranın kenarına götürünce gelir", |c| c.hide_always, |c| c.hide_always = !c.hide_always, Page::Bar),
    ("\u{E917}", "Hava saatleri 24 saatlik", "Kapalıyken 9 PM gibi yazılır", |c| c.weather_24h, |c| c.weather_24h = !c.weather_24h, Page::Main),
    ("\u{E895}", "Haftada bir yeni sürüme baksın", "Yeni sürüm varsa hızlı ayarlarda nokta belirir", |c| c.check_updates, |c| c.check_updates = !c.check_updates, Page::Main),
    ("\u{E896}", "İnen dosyalar adada belirsin", "Oradan açılır ya da istediğin yere sürüklenir", |c| c.show_downloads, |c| c.show_downloads = !c.show_downloads, Page::News),
    ("\u{E7FC}", "Oyun modu", "Oyundayken bildirimler susar, çıkınca kaçırdıkların özetlenir", |c| c.game_mode, |c| c.game_mode = !c.game_mode, Page::News),
];

#[derive(Clone, PartialEq)]
struct State {
    layout: Layout,
    config: Config,
}

/// Adımlar ve şu an hangisinde olduğumuz.
#[derive(Default)]
struct History {
    states: Vec<State>,
    at: usize,
}

impl History {
    fn note(&mut self, change: impl FnOnce(&mut State)) {
        let Some(mut state) = self.states.get(self.at).cloned() else { return };
        change(&mut state);
        if state == self.states[self.at] {
            return;
        }
        self.states.truncate(self.at + 1);
        self.states.push(state);
        if self.states.len() > STEPS {
            self.states.remove(0);
        }
        self.at = self.states.len() - 1;
    }

    fn step(&mut self, by: isize) -> Option<State> {
        let to = self.at.checked_add_signed(by).filter(|to| *to < self.states.len())?;
        self.at = to;
        Some(self.states[to].clone())
    }
}

pub struct StudioBox {
    pub ui: Studio,
    hwnd: HWND,
    history: RefCell<History>,
    before: Cell<HWND>,
    /// Düzenlenen renk geçişi. `loose`: fare bırakılmadı, daha kaydedilmedi.
    ramp: Cell<Ramp>,
    loose: Cell<bool>,
    dots: Rc<VecModel<RampDot>>,
    /// Kendi geçişi kapatılınca dönülecek tema.
    theme: Cell<Theme>,
}

fn color([r, g, b]: [u8; 3]) -> slint::Color {
    slint::Color::from_rgb_u8(r, g, b)
}

fn names<T: Copy>(all: &[T], title: impl Fn(T) -> &'static str) -> ModelRc<SharedString> {
    list(all.iter().map(|item| title(*item).into()).collect())
}

fn place<T: PartialEq>(all: &[T], item: T) -> i32 {
    all.iter().position(|other| *other == item).unwrap_or(0) as i32
}

/// Grupların boncukları; simge ve renk grubun ilk widget'ından gelir.
pub fn beads() -> Vec<Bead> {
    let first = |group| Kind::ALL.iter().map(|k| k.info()).find(|i| i.group == group && i.hue >= 0.0);
    GROUPS.iter().enumerate().map(|(i, name)| Bead { name: tr(name).into(), glyph: first(i).map_or("", |f| f.glyph).into(), hue: first(i).map_or(0.0, |f| f.hue) }).collect()
}

pub fn switch_card((glyph, name, detail, on, ..): &Switch, config: &Config) -> SwitchCard {
    SwitchCard { glyph: (*glyph).into(), name: tr(name).into(), detail: tr(detail).into(), on: on(config), at: 0 }
}

/// Ayarların ekrandaki karşılığı.
pub fn show(ui: &Studio, config: &Config, tone: crate::palette::Tone, light: bool) {
    let cards = Theme::ALL.iter().map(|theme| {
        let c = config.own_colors(*theme, tone, light);
        ThemeCard { name: theme.title().into(), board: color(c.board), panel: color(c.panel), accent: color(config.accent.apply(c).accent), light: c.light, glass: theme.is_glass(), duo: c.other.is_some(), second: color(c.other.map_or(c.panel, |o| o[0])), twin: color(c.other.map_or(c.accent, |o| o[1])) }
    });
    ui.set_themes(list(cards.collect()));
    ui.set_theme(place(Theme::ALL, config.theme));
    ui.set_ramp_on(config.theme == Theme::Custom);
    let colors = config.own_colors(config.theme, tone, light);
    ui.set_accents(list(Accent::ALL.iter().map(|a| color(a.apply(colors).accent)).collect()));
    ui.set_accent_names(names(Accent::ALL, Accent::title));
    ui.set_accent(place(Accent::ALL, config.accent));
    ui.set_shapes(names(Shape::ALL, Shape::title));
    ui.set_shape(place(Shape::ALL, config.shape));
    ui.set_surfaces(names(Surface::ALL, Surface::title));
    ui.set_surface(place(Surface::ALL, config.surface));
    ui.set_styles(names(Style::ALL, Style::title));
    ui.set_style(place(Style::ALL, config.style));
    ui.set_least_solid(MIN_SOLID as i32);
    ui.set_least_size(MIN_HEIGHT as i32);
    ui.set_most_size(MAX_HEIGHT as i32);
    ui.set_solid((config.solid - MIN_SOLID) as f32 / (100 - MIN_SOLID) as f32);
    ui.set_size((config.height - MIN_HEIGHT) as f32 / (MAX_HEIGHT - MIN_HEIGHT) as f32);
    ui.set_edges(names(Edge::ALL, Edge::title));
    ui.set_edge(place(Edge::ALL, config.edge));
    ui.set_icon_backs(names(IconBack::ALL, IconBack::title));
    ui.set_icon_back(place(IconBack::ALL, config.icon_back));
    ui.set_speeds(names(HideSpeed::ALL, HideSpeed::title));
    ui.set_speed(place(HideSpeed::ALL, config.hide_speed));
    ui.set_aligns(names(Align::ALL, |align| align.title(config.edge.is_upright())));
    ui.set_align(place(Align::ALL, config.align));
    ui.set_news_places(names(NewsPlace::ALL, NewsPlace::title));
    ui.set_news_place(place(NewsPlace::ALL, config.news_place));
    ui.set_unit_names(names(Units::ALL, Units::title));
    ui.set_units(place(Units::ALL, config.units));
    ui.set_languages(names(Language::ALL, Language::title));
    ui.set_language(place(Language::ALL, config.language));
    ui.set_version(crate::update::VERSION.into());
    ui.set_from_store(crate::packaged::on());
    ui.set_has_previous(crate::update::previous().is_some());
    let of = |page| list(SWITCHES.iter().enumerate().filter(|(_, switch)| switch.5 == page).map(|(at, switch)| SwitchCard { at: at as i32, ..switch_card(switch, config) }).collect());
    ui.set_look_switches(of(Page::Look));
    ui.set_bar_switches(of(Page::Bar));
    ui.set_news_switches(of(Page::News));
    ui.set_key_switches(of(Page::Keys));
    ui.set_main_switches(of(Page::Main));
}

fn between(share: f32, least: u32, most: u32) -> u32 {
    least + (share.clamp(0.0, 1.0) * (most - least) as f32).round() as u32
}

impl StudioBox {
    pub async fn new() -> Result<Self, Box<dyn Error>> {
        let ui = Studio::new()?;
        ui.global::<crate::Resize>().on_at(crate::icon::sized);
        let hwnd = popup::hwnd(ui.window()).await?;
        popup::prepare(hwnd, false);
        crate::glass::watch(hwnd, &ui);
        ui.set_groups(list(beads()));
        let notes = crate::whatsnew::versions().into_iter().map(|version| VersionNotes {
            number: version.number.into(),
            lines: list(version.lines.into_iter().map(|(text, bullet)| NoteLine { text: text.into(), bullet }).collect()),
        });
        ui.set_versions(list(notes.collect()));
        ui.on_drag_started(|row| _ = with_app(|app| app.board.drag_started(Kind::ALL[row as usize], true)));
        ui.on_drag_moved(|| _ = with_app(|app| app.board.drag_moved()));
        ui.on_drag_ended(|| _ = with_app(|app| app.board.drag_ended()));
        ui.on_filtered(|group, text| _ = with_app(|app| app.studio.ui.set_found(app.board.filter(group as usize, &text))));
        ui.on_wants_keyboard(|| _ = with_app(|app| app.studio.before.set(popup::take_keyboard(app.studio.hwnd))));
        ui.on_leave_keyboard(|| _ = with_app(|app| app.studio.leave_keyboard()));
        ui.on_pick_theme(|i| pick(move |c| wear(c, Theme::ALL[i as usize])));
        ui.on_ramp_switched(|| {
            with_app(|app| {
                let now = app.bar.config().theme;
                let next = if now == Theme::Custom { app.studio.theme.get() } else { Theme::Custom };
                if now != Theme::Custom {
                    app.studio.theme.set(now);
                }
                change_config(app, |c| wear(c, next));
            });
        });
        ui.on_ramp_choose(|_| _ = with_app(|app| app.studio.show_ramp()));
        ui.on_ramp_move(|i, to| {
            edit_ramp(|ramp| {
                if let Some(dot) = ramp.dots().get(i as usize).copied() {
                    ramp.set(i as usize, Dot { at: (to * 1000.0).round() as u16, ..dot });
                }
            });
        });
        ui.on_ramp_paint(|i, color| dye(i, [color.red(), color.green(), color.blue()]));
        ui.on_ramp_type(|i, text| ramp::hex(&text).map(|color| dye(i, color)).is_some());
        ui.on_ramp_add(|at| {
            let mut place = -1;
            edit_ramp(|ramp| place = ramp.add((at * 1000.0).round() as u16).map_or(-1, |i| i as i32));
            place
        });
        ui.on_ramp_remove(|i| {
            edit_ramp(|ramp| ramp.remove(i as usize));
            settle_ramp();
        });
        ui.on_ramp_flip(|| edit_ramp(Ramp::flip));
        ui.on_ramp_mix(|| {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |t| t.as_nanos() as u64);
            edit_ramp(|ramp| *ramp = Ramp::random(now));
        });
        ui.on_ramp_settle(settle_ramp);
        let dots = Rc::new(VecModel::default());
        ui.set_ramp_dots(ModelRc::from(dots.clone()));
        ui.on_pick_accent(|i| pick(move |c| c.accent = Accent::ALL[i as usize]));
        ui.on_pick_shape(|i| pick(move |c| c.shape = Shape::ALL[i as usize]));
        // Düzen seçilince hazır görünüş bırakılır, yoksa seçilen görünmezdi.
        ui.on_pick_surface(|i| pick(move |c| (c.surface, c.style) = (Surface::ALL[i as usize], Style::Own)));
        ui.on_pick_style(|i| pick(move |c| c.style = Style::ALL[i as usize]));
        ui.on_set_solid(|to| pick(move |c| c.solid = between(to, MIN_SOLID, 100)));
        ui.on_set_size(|to| pick(move |c| c.height = between(to, MIN_HEIGHT, MAX_HEIGHT)));
        ui.on_flip(|i| pick(SWITCHES[i as usize].4));
        ui.on_pick_edge(|i| pick(move |c| c.edge = Edge::ALL[i as usize]));
        ui.on_pick_icon_back(|i| pick(move |c| c.icon_back = IconBack::ALL[i as usize]));
        ui.on_pick_speed(|i| pick(move |c| c.hide_speed = HideSpeed::ALL[i as usize]));
        ui.on_pick_align(|i| pick(move |c| c.align = Align::ALL[i as usize]));
        ui.on_pick_news_place(|i| pick(move |c| c.news_place = NewsPlace::ALL[i as usize]));
        ui.on_pick_units(|i| pick(move |c| c.units = Units::ALL[i as usize]));
        ui.on_pick_language(|i| pick(move |c| c.language = Language::ALL[i as usize]));
        ui.on_update(|| _ = with_app(|app| app.updater.press(app)));
        ui.on_undo(|| _ = with_app(|app| app.studio.step(app, -1)));
        ui.on_redo(|| _ = with_app(|app| app.studio.step(app, 1)));
        ui.on_restore_previous(|| _ = with_app(|app| app.updater.restore(app)));
        ui.on_backup_choose(|| _ = with_app(|app| app.tools.choose(app, None)));
        ui.on_backup_now(|| _ = with_app(|app| app.tools.back_up()));
        ui.on_backup_stop(|| _ = with_app(|app| app.tools.stop_backup(app)));
        ui.on_program_choose(|at| _ = with_app(|app| app.tools.choose(app, Some(at as usize))));
        ui.on_program_reset(|at| _ = with_app(|app| app.tools.reset_program(app, at as usize)));
        ui.on_new_folder(|| _ = with_app(crate::folders::create));
        ui.on_open_file(|| _ = with_app(|app| app.edit_file("config.toml")));
        ui.on_save_backup(crate::backup::save);
        ui.on_load_backup(crate::backup::load);
        ui.on_copy_code(|| _ = with_app(crate::backup::copy_code));
        ui.on_wear_code(crate::backup::wear_copied);
        ui.on_record(|row| _ = with_app(|app| app.shortcuts.record(app, usize::try_from(row).ok())));
        ui.on_forget(|row| _ = with_app(|app| app.shortcuts.forget(app, row as usize)));
        ui.on_done(|| _ = with_app(|app| app.set_editing(false)));
        ui.on_kuma_connect(|address, key| _ = with_app(|app| app.studio.kuma_connect(app, &address, &key)));
        ui.on_kuma_forget(|| _ = with_app(|app| {
            kuma::forget();
            app.studio.kuma_reset(app);
        }));
        Ok(Self {
            ui,
            hwnd,
            history: RefCell::default(),
            before: Cell::default(),
            ramp: Cell::default(),
            loose: Cell::default(),
            dots,
            theme: Cell::default(),
        })
    }

    fn leave_keyboard(&self) {
        let before = self.before.take();
        if !before.is_invalid() {
            popup::return_keyboard(self.hwnd, before);
        }
    }

    fn kuma_connect(&self, app: &App, address: &str, key: &str) {
        if !kuma::connect(address, key) {
            return self.ui.set_kuma_status(tr("Ulaşılamadı").into());
        }
        self.leave_keyboard();
        self.kuma_reset(app);
    }

    fn kuma_reset(&self, app: &App) {
        app.feeds.forget_kuma();
        app.feeds.want_kuma();
        app.tiles.feeds_changed(app);
        app.cards.refresh(app);
        self.kuma_changed(app);
    }

    /// Bağlantılar sayfasındaki adres ve hal.
    pub fn kuma_changed(&self, app: &App) {
        let address = kuma::address();
        let status = match (&address, app.feeds.kuma()) {
            (None, _) => String::new(),
            (_, Some(Ok(monitors))) => {
                let down: Vec<&str> = monitors.iter().filter(|m| !m.up).map(|m| m.name.as_str()).collect();
                let summary = kuma::summary(&monitors);
                if down.is_empty() { summary } else { format!("{summary} · {}", down.join(", ")) }
            }
            (_, Some(Err(()))) => tr("Ulaşılamadı").to_owned(),
            (_, None) => tr("Yükleniyor…").to_owned(),
        };
        self.ui.set_kuma_on(address.is_some());
        self.ui.set_kuma_address(address.unwrap_or_default().into());
        self.ui.set_kuma_status(status.into());
    }

    pub fn opened(&self, app: &App) {
        app.feeds.want_kuma();
        self.kuma_changed(app);
        let start = State { layout: app.board.layout(), config: app.bar.config() };
        self.history.replace(History { states: vec![start], at: 0 });
        self.ui.invoke_reset();
        app.board.load_icons();
        self.ui.set_found(app.board.filter(self.ui.get_group() as usize, ""));
        self.show_steps();
        self.sync(app);
        app.shortcuts.show(app);
        self.place(app);
    }

    /// Ayarları istenen sayfada açar.
    pub fn open(&self, app: &App, page: Page) {
        self.ui.invoke_open_page(page as i32);
        app.set_editing(true);
    }

    /// Buraya kadarki adımlar unutulur, şu anki hal ilk adım olur.
    pub fn forget_steps(&self) {
        {
            let mut history = self.history.borrow_mut();
            let last = history.states.get(history.at).cloned();
            *history = History { states: last.into_iter().collect(), at: 0 };
        }
        self.show_steps();
    }

    pub fn closed(&self) {
        self.leave_keyboard();
        with_app(|app| app.shortcuts.record(app, None));
        self.history.take();
        self.loose.set(false);
        let _ = self.ui.hide();
    }

    pub fn place(&self, app: &App) {
        let spot = app.beside_middle(app.bar_length() / 2.0, fit!(app, self.ui, SIZE, 12.0), 12.0);
        popup::place(self.hwnd, spot.x, spot.y);
    }

    /// Ayar, tema ya da duvar kağıdı değişti.
    pub fn sync(&self, app: &App) {
        if app.bar.editing.get() {
            let config = app.bar.config();
            show(&self.ui, &config, app.tone.get(), !quick::is_dark());
            {
                let tools = app.tools.choice.get();
                self.ui.set_backup_status(tools.status().into());
                self.ui.set_backup_on(!tools.backup_folder.is_empty());
                self.ui.set_backup_failed(tools.backup_failed);
                self.ui.set_programs(list((0..crate::tools::PROGRAMS.len()).map(|at| tools.program(at).into()).collect()));
            }
            if !self.loose.get() {
                let changed = self.ramp.replace(config.gradient) != config.gradient;
                self.show_ramp();
                if changed || self.ui.get_ramp_turn() == 0 {
                    self.ui.set_ramp_turn(self.ui.get_ramp_turn() + 1);
                }
            }
        }
    }

    /// Geçişin noktaları ve rengi. Sürüklenen nokta elden kaçmasın diye satırlar
    /// yeniden kurulmaz, yalnızca değişir.
    fn show_ramp(&self) {
        let ramp = self.ramp.get();
        show_ramp(&self.ui, &self.dots, &ramp);
    }

    pub fn layout_changed(&self, layout: &Layout) {
        self.note(|state| state.layout = layout.clone());
    }

    pub fn config_changed(&self, config: Config, layout: Layout) {
        self.note(|state| *state = State { layout, config });
    }

    fn note(&self, change: impl FnOnce(&mut State)) {
        self.history.borrow_mut().note(change);
        self.show_steps();
    }

    fn step(&self, app: &App, by: isize) {
        let state = self.history.borrow_mut().step(by);
        if let Some(state) = state {
            let classic = state.layout.classic;
            app.board.replace(state.layout, classic);
            change_config(app, |config| *config = state.config);
        }
        self.show_steps();
    }

    fn show_steps(&self) {
        let history = self.history.borrow();
        self.ui.set_can_undo(history.at > 0);
        self.ui.set_can_redo(history.at + 1 < history.states.len());
    }
}

pub fn show_ramp(ui: &Studio, rows: &VecModel<RampDot>, ramp: &Ramp) {
    let dots = ramp.dots();
    while rows.row_count() > dots.len() {
        rows.remove(rows.row_count() - 1);
    }
    for (i, dot) in dots.iter().enumerate() {
        let row = RampDot { at: dot.at as f32 / 1000.0, shade: color(dot.color) };
        match rows.row_data(i) {
            None => rows.push(row),
            Some(old) if old != row => rows.set_row_data(i, row),
            Some(_) => {}
        }
    }
    ui.set_ramp_flow(ramp.plain());
    ui.set_ramp_chosen(ui.get_ramp_chosen().clamp(0, dots.len() as i32 - 1));
    let [r, g, b] = dots[ui.get_ramp_chosen() as usize].color;
    ui.set_ramp_code(slint::format!("#{r:02x}{g:02x}{b:02x}"));
}

/// Kendi geçişi hazır görünüşlerin camı altında görünmez; seçilince o bırakılır.
fn wear(config: &mut Config, theme: Theme) {
    config.theme = theme;
    if theme == Theme::Custom {
        config.style = Style::Own;
    }
}

fn edit_ramp(change: impl FnOnce(&mut Ramp)) {
    with_app(|app| {
        let studio = &app.studio;
        let mut ramp = studio.ramp.get();
        change(&mut ramp);
        if studio.ramp.replace(ramp) != ramp {
            studio.loose.set(true);
            studio.show_ramp();
            app.try_ramp(ramp);
        }
    });
}

fn dye(at: i32, color: [u8; 3]) {
    edit_ramp(|ramp| {
        if let Some(dot) = ramp.dots().get(at as usize).copied() {
            ramp.set(at as usize, Dot { color, ..dot });
        }
    });
}

fn settle_ramp() {
    with_app(|app| {
        if app.studio.loose.replace(false) {
            let gradient = app.studio.ramp.get();
            change_config(app, |config| config.gradient = gradient);
        }
    });
}

fn pick(change: impl FnOnce(&mut Config)) {
    with_app(|app| change_config(app, change));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_go_back_and_forth() {
        let config = Config { height: 40, ..Default::default() };
        let mut history = History { states: vec![State { layout: Layout::default(), config }], at: 0 };
        for height in [41, 42, 42] {
            history.note(|s| s.config.height = height);
        }
        assert_eq!(history.states.len(), 3);
        assert_eq!(history.step(-1).unwrap().config.height, 41);
        // Geri alınan hali uygulamak yeni bir adım sayılmaz.
        history.note(|s| s.config.height = 41);
        assert_eq!(history.step(1).unwrap().config.height, 42);
        assert!(history.step(1).is_none());
        history.step(-2);
        history.note(|s| s.config.height = 50);
        assert_eq!((history.states.len(), history.at), (2, 1));
        for height in 0..200 {
            history.note(|s| s.config.height = height);
        }
        assert_eq!((history.states.len(), history.at), (STEPS, STEPS - 1));
    }

    #[test]
    fn sliders_reach_both_ends() {
        assert_eq!((between(0.0, 28, 64), between(1.0, 28, 64), between(0.5, 20, 100)), (28, 64, 60));
    }

    #[test]
    fn every_switch_flips_what_it_shows() {
        for (_, name, _, on, flip, _) in SWITCHES {
            let mut config = Config::default();
            let before = on(&config);
            flip(&mut config);
            assert_ne!(before, on(&config), "{name}");
        }
    }
}
