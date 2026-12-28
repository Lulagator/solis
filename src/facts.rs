//! Bilgisayarın o anki ölçüleri. Zamanlayıcı yalnızca bunları gösteren bir kart
//! açıkken veya barda gösteren bir widget varken fare barın üstündeyse çalışır;
//! kalan zamanda ölçüler dakikada bir, saatle birlikte yenilenir.

use std::cell::{Cell, Ref, RefCell};
use std::time::Duration;

use slint::{Timer, TimerMode};

use crate::gauges::{self, Adapter, Drive, Gauges, Load, Process};
use crate::meters::Meters;
use crate::recent::{self, File};
use crate::widgets::{Card, Kind};
use crate::{App, catalog, system, with_app};

const SAMPLE: Duration = Duration::from_secs(3);
const WATCHED: Duration = Duration::from_millis(1500);
/// Yeni görünen ölçüler fareyi beklemesin; ilk okumada karşılaştırılacak değer yoktur.
const FIRST: u32 = 2;
/// Süreç listesi ve gecikme bu kadar örnekte bir okunur.
const SLOW: u32 = 5;
const FILES: usize = 12;

/// Sürekli değişen ölçüleri gösteren widget'lar.
const METERS: &[Kind] =
    &[Kind::Ram, Kind::Cpu, Kind::CpuGraph, Kind::Net, Kind::Gpu, Kind::Bars, Kind::TopApp, Kind::Processes, Kind::Ping];

#[derive(Default)]
pub struct Now {
    pub cpu: Option<i32>,
    pub ram: i32,
    pub load: Load,
    /// Saniyede bayt.
    pub down: f64,
    pub up: f64,
    pub processes: Vec<Process>,
    pub process_count: usize,
    pub drives: Vec<Drive>,
    /// Dıştaki `None`: daha ölçülmedi.
    pub ping: Option<Option<u32>>,
    pub adapter: Option<Adapter>,
    pub opened: Vec<File>,
    pub downloads: Vec<File>,
}

pub struct Facts {
    now: RefCell<Now>,
    meters: RefCell<Meters>,
    gauges: Gauges,
    timer: Timer,
    beat: Cell<u32>,
}

/// İşi arka planda yapar, sonucunu arayüz iş parçacığında yazar.
fn fetch<T: Send + 'static>(read: fn() -> T, store: fn(&mut Now, T), kinds: &'static [Card]) {
    catalog::worker(move || {
        let value = read();
        crate::on_app(move |app| {
            store(&mut app.facts.now.borrow_mut(), value);
            app.tiles.facts_changed(app);
            app.cards.refresh_only(app, kinds);
            if kinds.contains(&Card::Network) {
                app.quick.refresh(app);
            }
        });
    });
}

impl Facts {
    pub fn new() -> Self {
        Self {
            now: RefCell::default(),
            meters: RefCell::default(),
            gauges: Gauges::start(|load| {
                crate::on_app(move |app| {
                    app.facts.now.borrow_mut().load = load;
                    app.tiles.facts_changed(app);
                    app.cards.refresh_only(app, &[Card::System]);
                });
            }),
            timer: Timer::default(),
            beat: Cell::default(),
        }
    }

    pub fn now(&self) -> Ref<'_, Now> {
        self.now.borrow()
    }

    fn wanted(app: &App, kinds: &[Kind], cards: &[Card]) -> bool {
        let open = app.island.visible_cards(app);
        kinds.iter().any(|k| app.board.shows(*k)) || cards.iter().any(|c| open.contains(c))
    }

    fn live(app: &App) -> bool {
        app.bar.config().live_gauges && !crate::screen::is_saving()
    }

    fn sampling(app: &App) -> bool {
        let live = Self::live(app) || app.here().has_pointer() || app.facts.beat.get() < FIRST;
        !app.is_asleep()
            && (Self::wanted(app, &[], &[Card::System, Card::Processes, Card::Network]) || live && Self::wanted(app, METERS, &[]))
    }

    /// Bardaki widget'lar, açık kartlar veya barın görünürlüğü değişince çağrılır.
    pub fn sync(&self, app: &App) {
        // Yeni eklenen widget sıradaki turu beklemesin.
        self.beat.set(0);
        self.update_timer(app);
    }

    pub fn pointer_moved(&self, app: &App) {
        if app.here().has_pointer() && !self.timer.running() {
            self.beat.set(0);
        }
        self.update_timer(app);
    }

    fn update_timer(&self, app: &App) {
        if !Self::sampling(app) {
            return self.timer.stop();
        }
        if !self.timer.running() {
            self.sample(app);
            let every = if Self::live(app) { SAMPLE } else { WATCHED };
            self.timer.start(TimerMode::Repeated, every, || {
                with_app(|app| {
                    app.facts.sample(app);
                    app.facts.update_timer(app);
                });
            });
        }
    }

    fn sample(&self, app: &App) {
        {
            let mut now = self.now.borrow_mut();
            let mut meters = self.meters.borrow_mut();
            now.ram = system::ram_percent();
            now.cpu = meters.cpu();
            (now.down, now.up) = meters.network().unwrap_or_default();
        }
        if Self::wanted(app, &[Kind::Gpu, Kind::Bars], &[Card::System]) {
            self.gauges.sample();
        }
        let beat = self.beat.replace(self.beat.get() + 1);
        if beat.is_multiple_of(SLOW) {
            self.read_slow(app);
        }
        app.tiles.sampled(app);
        app.tiles.facts_changed(app);
        app.cards.refresh_only(app, &[Card::System, Card::Network]);
    }

    fn read_slow(&self, app: &App) {
        if Self::wanted(app, &[Kind::TopApp, Kind::Processes], &[Card::Processes]) {
            fetch(gauges::processes, |now, (list, count)| (now.processes, now.process_count) = (list, count), &[Card::Processes]);
        }
        if Self::wanted(app, &[Kind::Ping], &[Card::Network]) {
            fetch(gauges::ping, |now, ping| now.ping = Some(ping), &[Card::Network]);
        }
    }

    /// Dakikada bir ve bir kart açılınca: diskler, dosyalar, ağ adresi.
    pub fn minute(&self, app: &App) {
        if !self.timer.running() && !app.is_asleep() && Self::wanted(app, METERS, &[]) {
            self.beat.set(0);
            self.sample(app);
            self.beat.set(FIRST);
        }
        if Self::wanted(app, &[Kind::Disk, Kind::Drives], &[Card::Disks, Card::System]) {
            fetch(gauges::drives, |now, drives| now.drives = drives, &[Card::Disks, Card::System]);
        }
        if Self::wanted(app, &[Kind::RecentFile], &[Card::Recent]) {
            fetch(|| recent::opened(FILES), |now, files| now.opened = files, &[Card::Recent]);
        }
        if Self::wanted(app, &[Kind::LatestDownload], &[Card::Recent]) {
            fetch(|| recent::downloads(FILES), |now, files| now.downloads = files, &[Card::Recent]);
        }
        self.refresh_adapter(app);
    }

    /// Kablo takıldı veya başka ağa geçildi: hız baştan ölçülür.
    pub fn network_changed(&self, app: &App) {
        self.meters.borrow_mut().network_changed();
        self.refresh_adapter(app);
    }

    pub fn refresh_adapter(&self, app: &App) {
        if Self::wanted(app, &[Kind::LocalIp], &[Card::Network]) || app.quick.is_open() {
            fetch(gauges::adapter, |now, adapter| now.adapter = adapter, &[Card::Network]);
        }
    }

    /// Kart açılınca ölçüler bir sonraki tura kalmasın.
    pub fn card_opened(&self, app: &App) {
        self.sync(app);
        if self.timer.running() && Self::wanted(app, &[], &[Card::System]) {
            self.gauges.sample();
        }
        if self.timer.running() && self.beat.get() > 1 {
            self.read_slow(app);
        }
        self.minute(app);
    }
}
