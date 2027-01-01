//! Kopyalama geçmişi: yazılar, resimler ve dosyalar. Yalnızca bellekte durur,
//! internete hiç çıkmaz; Solis kapanınca silinir. Sabitlenenler kalır, onları
//! `pins` şifreleyip diske yazar. Win+V ile açılır, seçilen o an yazılan
//! pencereye yapıştırılır.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use slint::{ComponentHandle, Image, Model, ModelRc, Timer, TimerMode, VecModel};
use windows::Win32::Foundation::HWND;

use crate::lang::tr;
use crate::clipboard::{self, Copied, Dress};
use crate::gifs::{self, Gif};
use crate::matching::fold;
use crate::shot::Shot;
use crate::widgets::Kind;
use crate::{App, ClipRow, Clips, PickItem, catalog, emoji, pins, popup, shelf, snippets, with_app};

const WIDTH: f32 = 420.0;
const HEIGHT: f32 = 580.0;
const GAP: f32 = 8.0;
const FADE: Duration = Duration::from_millis(150);
/// Bu kadar kopya hatırlanır.
const MOST: usize = 60;
/// Resimlerin toplamı, bayt. Dolunca en eskisi unutulur.
const ROOM: usize = 24 << 20;
/// En çok bu kadar kopya sabitlenir; resimleri ayrıca `ROOM` kadar yer tutabilir.
const MOST_PINS: usize = 50;
/// Satırların boyu ve arası. Resimler büyük görünür.
const LINE: f32 = 58.0;
const PICTURE: f32 = 128.0;
const BETWEEN: f32 = 6.0;

struct Entry {
    item: Copied,
    /// Sabitlendiyse dosyasının numarası.
    pin: Option<u64>,
}

/// Sabitlenenler başta, en son sabitlenen en önde; ardından en yeniden eskiye kopyalar.
#[derive(Default)]
struct History {
    items: Vec<Entry>,
}

impl History {
    /// Yeniden kopyalanan başa geçer, iki kez durmaz. `late`: ondan sonra
    /// kopyalanan daha önce geldi, onun arkasına girer.
    fn add(&mut self, new: Copied, late: bool) {
        if self.items.iter().any(|old| old.pin.is_some() && twin(&old.item, &new)) {
            return;
        }
        self.items.retain(|old| old.pin.is_some() || !same(&old.item, &new));
        self.put(new, late as usize);
        self.items.truncate(self.pinned() + MOST);
        let mut room = ROOM;
        self.items.retain(|entry| {
            let left = room.checked_sub(if entry.pin.is_some() { 0 } else { weight(&entry.item) });
            room = left.unwrap_or(room);
            left.is_some()
        });
    }

    fn pinned(&self) -> usize {
        self.items.iter().filter(|entry| entry.pin.is_some()).count()
    }

    /// Sabitlenmemiş olarak, onların `place`. sırasına koyar.
    fn put(&mut self, item: Copied, place: usize) {
        let at = (self.pinned() + place).min(self.items.len());
        self.items.insert(at, Entry { item, pin: None });
    }

    fn can_pin(&self, item: &Copied) -> bool {
        let pins = self.items.iter().filter(|entry| entry.pin.is_some());
        self.pinned() < MOST_PINS && weight(item) + pins.map(|entry| weight(&entry.item)).sum::<usize>() <= ROOM
    }

    /// Diskten gelenleri ekler. Onlar okunurken kopyalanan ya da sabitlenen iki kez durmaz.
    fn restore(&mut self, pins: Vec<(u64, Copied)>) {
        for (id, item) in pins {
            if self.items.iter().any(|old| old.pin.is_some() && twin(&old.item, &item)) {
                continue;
            }
            self.items.retain(|old| old.pin.is_some() || !same(&old.item, &item));
            self.items.insert(self.pinned(), Entry { item, pin: Some(id) });
        }
    }
}

/// Resmin ve yazının biçiminin bellekte tuttuğu yer. Ötekiler sayılmaz.
fn weight(item: &Copied) -> usize {
    match item {
        Copied::Picture(shot) => shot.weight(),
        Copied::Text(_, dress) => dress.weight(),
        Copied::Files(_) => 0,
    }
}

fn same(a: &Copied, b: &Copied) -> bool {
    match (a, b) {
        (Copied::Text(a, _), Copied::Text(b, _)) => a == b,
        (Copied::Picture(a), Copied::Picture(b)) => a.print == b.print,
        (Copied::Files(a), Copied::Files(b)) => a == b,
        _ => false,
    }
}

/// Biçimi de aynı mı? Sade hali sabitlenmiş yazının biçimlisi ayrıca durur.
fn twin(a: &Copied, b: &Copied) -> bool {
    same(a, b) && !matches!((a, b), (Copied::Text(_, a), Copied::Text(_, b)) if a != b)
}

/// Satırda görünen yazı ve altındaki açıklama. Parolaya benzeyen gizlenir.
fn describe(item: &Copied) -> (String, String) {
    match item {
        Copied::Text(text, _) if clipboard::looks_secret(text) => ("••••••••".into(), tr("Parola olabilir, gizlendi").into()),
        Copied::Text(text, _) => {
            let line: String = crate::matching::one_line(&text).chars().take(160).collect();
            let count = text.lines().filter(|l| !l.trim().is_empty()).count();
            let more = if count > 1 { trf!("{} satır", count) } else { String::new() };
            (line, more)
        }
        Copied::Picture(shot) => (String::new(), format!("{} × {}", shot.width, shot.height)),
        Copied::Files(files) => {
            let name = |path: &String| path.rsplit('\\').next().unwrap_or(path).to_owned();
            let first = files.first().map(name).unwrap_or_default();
            (first, if files.len() > 1 { trf!("{} dosya", files.len()) } else { tr("Dosya").into() })
        }
    }
}

/// Pencerenin bölümleri, soldan sağa.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Tab {
    #[default]
    Copies,
    Emoji,
    Gifs,
    Faces,
    Symbols,
}

impl Tab {
    fn of(index: i32) -> Self {
        [Self::Copies, Self::Emoji, Self::Gifs, Self::Faces, Self::Symbols].get(index as usize).copied().unwrap_or_default()
    }

    fn kind(self) -> Option<emoji::Kind> {
        match self {
            Self::Emoji => Some(emoji::Kind::Emoji),
            Self::Faces => Some(emoji::Kind::Faces),
            Self::Symbols => Some(emoji::Kind::Symbols),
            Self::Copies | Self::Gifs => None,
        }
    }
}

/// Izgaranın kullanabildiği en.
const WIDE: f32 = 388.0;
/// Görünenin bu kadar altı önceden dizilir.
const AHEAD: f32 = 420.0;
/// GIF'lerin sütun sayısı.
const GIFS: usize = 3;

/// Emoji, GIF ve sembollerin dizildiği yer.
#[derive(Default)]
struct Picks {
    tab: Cell<Tab>,
    group: Cell<usize>,
    /// Bulunanların hepsi ve ekrana dizilmiş kadarı: binlerce sembol ya da GIF
    /// birden dizilmez, aşağı kaydırıldıkça sıradakiler gelir.
    all: RefCell<Vec<PickItem>>,
    cells: Rc<VecModel<PickItem>>,
    /// Hücrelerin yazacağı.
    texts: RefCell<Vec<String>>,
    /// Çizilmiş emojiler; pencere kapanınca bırakılır.
    drawn: RefCell<HashMap<String, Image>>,
    /// Sağ tıkla biriktirilenler.
    pending: RefCell<String>,
    gifs: RefCell<Vec<Gif>>,
    /// İnen önizlemeler, fare üstüne gelince oynatmak için.
    bytes: RefCell<HashMap<usize, Arc<Vec<u8>>>>,
    /// Hiçbiri inmediyse internet yoktur.
    arrived: Cell<bool>,
    failed: Cell<usize>,
    /// Kaçıncı gösterim; geç gelen cevaplar sonrakine karışmasın.
    turn: Cell<u32>,
    wait: Timer,
    film: RefCell<Vec<(Image, Duration)>>,
    frame: Cell<usize>,
    playing: Timer,
    hover: Timer,
}

/// Son gösterim; arka plandaki işler kendi sıraları geçtiyse bırakır.
static NOW: AtomicU32 = AtomicU32::new(0);

fn is_now(turn: u32) -> bool {
    NOW.load(Ordering::Relaxed) == turn
}

/// Saklanan önizlemelerin toplamı en çok bu kadar bayt.
const KEPT: usize = 48 << 20;

impl Picks {
    fn next_turn(&self) -> u32 {
        let turn = self.turn.get() + 1;
        self.turn.set(turn);
        NOW.store(turn, Ordering::Relaxed);
        turn
    }

    fn keep(&self, at: usize, bytes: Arc<Vec<u8>>) {
        let mut kept = self.bytes.borrow_mut();
        if kept.values().map(|b| b.len()).sum::<usize>() + bytes.len() > KEPT {
            kept.clear();
        }
        kept.insert(at, bytes);
    }
}

/// Sabitlenenler diskten geldi mi?
#[derive(Clone, Copy, Default, PartialEq)]
enum Recall {
    #[default]
    Not,
    Reading,
    Done,
}

pub struct ClipsBox {
    pub ui: Clips,
    hwnd: HWND,
    history: RefCell<History>,
    /// Sabitlenenlerin klasörü.
    pins: PathBuf,
    recall: Cell<Recall>,
    /// Geçmişin kaçıncı kez unutulduğu; yarıda kalan bir okuma sonradan karışmasın.
    turn: Cell<u32>,
    /// Ekrandaki satırların geçmişteki sırası.
    shown: RefCell<Vec<usize>>,
    rows: Rc<VecModel<ClipRow>>,
    before: Cell<HWND>,
    timer: Timer,
    paste_timer: Timer,
    book: emoji::Book,
    picks: Picks,
}

impl ClipsBox {
    pub async fn new(dir: &Path) -> Result<Self, Box<dyn Error>> {
        let ui = Clips::new()?;
        ui.global::<crate::Resize>().on_at(crate::icon::sized);
        let hwnd = popup::hwnd(ui.window()).await?;
        popup::prepare(hwnd, false);
        crate::glass::watch(hwnd, &ui);
        popup::on_leave(hwnd, || _ = with_app(|app| app.clips.close(false)));
        ui.on_edited(|_| {
            with_app(|app| match app.clips.picks.tab.get() {
                Tab::Copies => app.clips.refresh(true),
                // Her harfte ağa çıkılmaz.
                Tab::Gifs => app.clips.picks.wait.start(TimerMode::SingleShot, Duration::from_millis(350), || _ = with_app(|app| app.clips.show_picks())),
                _ => app.clips.show_picks(),
            });
        });
        ui.on_tab_chosen(|tab| {
            with_app(|app| {
                app.clips.ui.set_query("".into());
                app.clips.show_tab(Tab::of(tab));
            });
        });
        ui.on_group_chosen(|group| {
            with_app(|app| {
                app.clips.picks.group.set(group as usize);
                app.clips.show_picks();
            });
        });
        ui.on_tone_changed(|| {
            with_app(|app| {
                app.clips.book.next_tone();
                app.clips.show_picks();
            });
        });
        ui.on_picked(|cell, more| crate::on_app(move |app| app.clips.picked(app, cell as usize, more)));
        ui.on_pointed(|cell| _ = with_app(|app| app.clips.play(cell)));
        ui.on_scrolled(|bottom| _ = with_app(|app| app.clips.reach(bottom)));
        let picks = Picks::default();
        ui.set_cells(ModelRc::from(picks.cells.clone()));
        ui.on_chosen(|row| crate::on_app(move |app| app.clips.chosen(app, row as usize, false)));
        ui.on_chosen_plain(|row| crate::on_app(move |app| app.clips.chosen(app, row as usize, true)));
        ui.on_coded(|row| crate::on_app(move |app| app.clips.code(app, row as usize)));
        ui.on_removed(|row| _ = with_app(|app| app.clips.remove(row as usize)));
        ui.on_pin(|row| with_app(|app| app.clips.pin(app, row as usize)).unwrap_or(row));
        ui.on_cleared(|| {
            with_app(|app| {
                app.clips.history.borrow_mut().items.retain(|entry| entry.pin.is_some());
                app.clips.refresh(true);
            });
        });
        ui.on_dismissed(|| _ = with_app(|app| app.clips.close(true)));
        let rows = Rc::new(VecModel::default());
        ui.set_rows(ModelRc::from(rows.clone()));
        Ok(Self {
            ui,
            hwnd,
            history: RefCell::default(),
            pins: dir.join("sabitler"),
            recall: Cell::default(),
            turn: Cell::default(),
            shown: RefCell::default(),
            rows,
            before: Cell::default(),
            timer: Timer::default(),
            paste_timer: Timer::default(),
            book: emoji::Book::new(dir),
            picks,
        })
    }

    pub fn is_open(&self) -> bool {
        self.ui.get_open()
    }

    pub fn add(&self, new: Copied, late: bool) {
        self.history.borrow_mut().add(new, late);
        if self.is_open() {
            self.refresh(false);
        }
    }

    /// Sabitlenenleri diskten getirir. Resimleri açmak sürer, arayüz beklemesin.
    pub fn recall(&self) {
        if self.recall.get() != Recall::Not {
            return;
        }
        self.recall.set(Recall::Reading);
        let (dir, turn) = (self.pins.clone(), self.turn.get());
        catalog::worker(move || {
            let pins = pins::load(&dir);
            crate::on_app(move |app| {
                // O arada ayar kapatılmış olabilir.
                if app.clips.turn.get() != turn {
                    return;
                }
                app.clips.recall.set(Recall::Done);
                app.clips.history.borrow_mut().restore(pins);
                if app.clips.is_open() {
                    app.clips.refresh(true);
                }
            });
        });
    }

    /// Ayar kapatıldı: hatırlananlar bellekten silinir, sabitlenenler diskte bekler.
    pub fn forget(&self) {
        self.recall.set(Recall::Not);
        self.turn.set(self.turn.get() + 1);
        self.close(false);
        self.shown.take();
        self.history.borrow_mut().items.clear();
        self.rows.set_vec(Vec::new());
        self.leave_picks();
    }

    /// Win+V: kopyalananlar. Öteki bölümlerden biri açıksa oraya geçer.
    pub fn toggle(&self, app: &App) {
        self.toggle_tab(app, Tab::Copies);
    }

    /// Win+nokta: emojiler.
    pub fn toggle_emoji(&self, app: &App) {
        self.toggle_tab(app, Tab::Emoji);
    }

    fn toggle_tab(&self, app: &App, tab: Tab) {
        if !self.is_open() {
            self.open(app, tab);
        } else if self.picks.tab.get() == tab {
            self.close(true);
        } else {
            self.ui.set_query("".into());
            self.show_tab(tab);
        }
    }

    fn show_tab(&self, tab: Tab) {
        self.picks.tab.set(tab);
        self.picks.group.set(0);
        self.ui.set_tab(tab as i32);
        if let Some(kind) = tab.kind() {
            self.ui.set_groups(crate::cards::list(emoji::shelf(kind).groups.iter().map(|g| (*g).into()).collect()));
        }
        self.ui.invoke_rewind();
        if tab == Tab::Copies {
            self.leave_picks();
            self.refresh(true);
        } else {
            self.show_picks();
        }
    }

    /// Çizilenler ve inen resimler bellekte kalmasın.
    fn leave_picks(&self) {
        let picks = &self.picks;
        picks.next_turn();
        picks.wait.stop();
        self.play(-1);
        picks.all.take();
        picks.cells.set_vec(Vec::new());
        picks.texts.take();
        picks.drawn.take();
        picks.gifs.take();
        picks.bytes.take();
    }

    /// Açık bölümün hücrelerini dizer.
    fn show_picks(&self) {
        let picks = &self.picks;
        let turn = picks.next_turn();
        // Bekleyen GIF araması açılan başka bölümü baştan dizmesin.
        picks.wait.stop();
        self.play(-1);
        self.ui.invoke_rewind();
        self.ui.set_status("".into());
        self.ui.set_group(picks.group.get() as i32);
        self.ui.set_tone(self.book.tone() as i32);
        let tab = picks.tab.get();
        let (columns, height) = match tab {
            Tab::Faces => (3, 42.0),
            Tab::Gifs => (GIFS, 0.0),
            _ => (8, 46.0),
        };
        self.ui.set_columns(columns as i32);
        picks.cells.set_vec(Vec::new());
        let Some(kind) = tab.kind() else {
            return if tab == Tab::Gifs { self.show_gifs(turn) };
        };
        let found = self.book.find(kind, &fold(self.ui.get_query().trim()), picks.group.get());
        let wide = WIDE / columns as f32;
        let cell = |(i, (text, name)): (usize, &(String, &str))| PickItem {
            x: (i % columns) as f32 * wide,
            y: (i / columns) as f32 * height,
            width: wide,
            height,
            name: if name.is_empty() { text.into() } else { (*name).into() },
            ..Default::default()
        };
        picks.all.replace(found.iter().enumerate().map(cell).collect());
        self.ui.set_cells_full(found.len().div_ceil(columns) as f32 * height);
        picks.texts.replace(found.into_iter().map(|(text, _)| text).collect());
        self.reach(0.0);
    }

    /// Görünen yerin sonu `bottom`: ona ve biraz aşağısına kadar olanlar dizilir.
    fn reach(&self, bottom: f32) {
        let picks = &self.picks;
        let from = picks.cells.row_count();
        let mut fresh: Vec<PickItem> = picks.all.borrow().iter().skip(from).take_while(|cell| cell.y < bottom.max(AHEAD) + AHEAD).cloned().collect();
        if fresh.is_empty() {
            return;
        }
        let new = from..from + fresh.len();
        if picks.tab.get() == Tab::Gifs {
            picks.cells.extend(fresh);
            return self.download(new);
        }
        let texts = picks.texts.borrow()[new].to_vec();
        let drawn = picks.drawn.borrow();
        for (cell, text) in fresh.iter_mut().zip(&texts) {
            cell.picture = drawn.get(text).cloned().unwrap_or_default();
        }
        let missing: Vec<String> = texts.into_iter().filter(|text| !drawn.contains_key(text)).collect();
        drop(drawn);
        picks.cells.extend(fresh);
        if !missing.is_empty() {
            self.draw(missing);
        }
    }

    fn draw(&self, missing: Vec<String>) {
        let (turn, scale) = (self.picks.turn.get(), self.ui.window().scale_factor());
        let size = |length: f32| (length * scale).round() as u32;
        let (wide, side, share) = match self.picks.tab.get() {
            Tab::Faces => (size(120.0), size(30.0), 0.44),
            Tab::Symbols => (size(40.0), size(40.0), 0.48),
            _ => (size(30.0), size(30.0), 0.74),
        };
        catalog::worker(move || {
            // İlk ekran beklemesin, çizilen parça parça gelir.
            for part in missing.chunks(48) {
                if !is_now(turn) {
                    return;
                }
                match emoji::draw(part, wide, side, share) {
                    Ok(pictures) => {
                        let done: Vec<_> = part.iter().cloned().zip(pictures).collect();
                        crate::on_app(move |app| app.clips.emoji_drawn(turn, done));
                    }
                    Err(e) => return crate::log(&format!("emojiler çizilemedi: {e}")),
                }
            }
        });
    }

    fn emoji_drawn(&self, turn: u32, done: Vec<(String, slint::SharedPixelBuffer<slint::Rgba8Pixel>)>) {
        let picks = &self.picks;
        if picks.turn.get() != turn {
            return;
        }
        let texts = picks.texts.borrow();
        let mut drawn = picks.drawn.borrow_mut();
        for (text, pixels) in done {
            let picture = Image::from_rgba8_premultiplied(pixels);
            if let Some(at) = texts.iter().position(|t| *t == text)
                && let Some(cell) = picks.cells.row_data(at)
            {
                picks.cells.set_row_data(at, PickItem { picture: picture.clone(), ..cell });
            }
            drawn.insert(text, picture);
        }
    }

    fn show_gifs(&self, turn: u32) {
        let picks = &self.picks;
        picks.all.take();
        picks.texts.take();
        picks.bytes.take();
        picks.gifs.take();
        picks.arrived.set(false);
        picks.failed.set(0);
        self.ui.set_cells_full(0.0);
        self.ui.set_status(tr("Aranıyor").into());
        let query = self.ui.get_query().trim().to_owned();
        catalog::worker(move || {
            let found = gifs::find(&query);
            crate::on_app(move |app| app.clips.gifs_found(turn, found));
        });
    }

    fn gifs_found(&self, turn: u32, gifs: Vec<Gif>) {
        let picks = &self.picks;
        if picks.turn.get() != turn {
            return;
        }
        if gifs.is_empty() {
            return self.ui.set_status(tr("Sonuç yok").into());
        }
        // Sıradaki, en kısa kalan sütuna girer.
        let wide = WIDE / GIFS as f32;
        let mut ends = [0.0f32; GIFS];
        let place = |gif: &Gif| {
            let column = (0..GIFS).min_by(|a, b| ends[*a].total_cmp(&ends[*b])).unwrap_or(0);
            let y = ends[column];
            ends[column] += (wide - 6.0) * gif.ratio + 6.0;
            PickItem { x: column as f32 * wide, y, width: wide, height: ends[column] - y, name: gif.name.as_str().into(), ..Default::default() }
        };
        picks.all.replace(gifs.iter().map(place).collect());
        self.ui.set_cells_full(ends.into_iter().fold(0.0, f32::max));
        self.ui.set_status("".into());
        picks.gifs.replace(gifs);
        self.reach(0.0);
    }

    /// Dizilenlerin duran halleri, dördü birden iner.
    fn download(&self, new: std::ops::Range<usize>) {
        let turn = self.picks.turn.get();
        let gifs = self.picks.gifs.borrow();
        // Duranı oynayanla aynıysa bir daha inmesin diye saklanır.
        let jobs: Vec<_> = new.rev().filter_map(|at| gifs.get(at).map(|gif| (at, gif.still.clone(), gif.still == gif.small))).collect();
        let jobs = Arc::new(Mutex::new(jobs));
        for _ in 0..4 {
            let jobs = jobs.clone();
            catalog::worker(move || {
                loop {
                    let Some((at, url, keep)) = jobs.lock().ok().and_then(|mut jobs| jobs.pop()).filter(|_| is_now(turn)) else { return };
                    // Hızlı kaydırınca siteler kısa süre "yavaşla" diyebilir; bir kez daha denenir.
                    let first = [0, 1500].into_iter().find_map(|pause| {
                        std::thread::sleep(Duration::from_millis(pause));
                        let bytes = gifs::fetch(&url, gifs::PREVIEW).ok()?;
                        Some((gifs::frames(&bytes, 1).pop()?.0, bytes))
                    });
                    let Some((first, bytes)) = first else {
                        crate::on_app(move |app| app.clips.gif_missing(turn));
                        continue;
                    };
                    crate::on_app(move |app| {
                        let picks = &app.clips.picks;
                        if picks.turn.get() == turn
                            && let Some(cell) = picks.cells.row_data(at)
                        {
                            picks.arrived.set(true);
                            picks.cells.set_row_data(at, PickItem { picture: Image::from_rgba8(first), ..cell });
                            if keep {
                                picks.keep(at, Arc::new(bytes));
                            }
                        }
                    });
                }
            });
        }
    }

    /// Hiçbiri inmemişken birkaçı da inmediyse boş kutular yerine nedeni yazar.
    fn gif_missing(&self, turn: u32) {
        let picks = &self.picks;
        if picks.turn.get() != turn || picks.arrived.get() {
            return;
        }
        picks.failed.set(picks.failed.get() + 1);
        if picks.failed.get() >= picks.cells.row_count().min(4) {
            picks.next_turn();
            picks.all.take();
            picks.cells.set_vec(Vec::new());
            self.ui.set_cells_full(0.0);
            self.ui.set_status(tr("GIF'lere şu an ulaşılamıyor").into());
        }
    }

    /// Fare üstündeki GIF oynar, ötekiler durur. -1: hiçbiri.
    fn play(&self, cell: i32) {
        let picks = &self.picks;
        picks.playing.stop();
        picks.hover.stop();
        picks.film.take();
        self.ui.set_playing(-1);
        self.ui.set_playing_next(cell);
        let at = cell as usize;
        let Some(url) = picks.gifs.borrow().get(at).map(|gif| gif.small.clone()).filter(|_| cell >= 0) else { return };
        let (turn, kept) = (picks.turn.get(), picks.bytes.borrow().get(&at).cloned());
        // Üstünden geçilen her çizim inmesin, fare biraz dursun.
        let pause = Duration::from_millis(if kept.is_some() { 0 } else { 120 });
        picks.hover.start(TimerMode::SingleShot, pause, move || {
            let (url, kept) = (url.clone(), kept.clone());
            catalog::worker(move || {
                let Some(bytes) = kept.or_else(|| gifs::fetch(&url, gifs::PREVIEW).ok().map(Arc::new)) else { return };
                let frames = gifs::frames(&bytes, usize::MAX);
                crate::on_app(move |app| {
                    let clips = &app.clips;
                    if clips.picks.turn.get() != turn {
                        return;
                    }
                    clips.picks.keep(at, bytes);
                    if clips.ui.get_playing_next() != cell || frames.len() < 2 {
                        return;
                    }
                    clips.picks.film.replace(frames.into_iter().map(|(pixels, delay)| (Image::from_rgba8(pixels), delay)).collect());
                    clips.picks.frame.set(0);
                    clips.next_frame();
                    clips.ui.set_playing(cell);
                });
            });
        });
    }

    fn next_frame(&self) {
        let picks = &self.picks;
        let film = picks.film.borrow();
        let at = picks.frame.get();
        let Some((picture, delay)) = film.get(at) else { return };
        self.ui.set_film(picture.clone());
        picks.frame.set((at + 1) % film.len());
        picks.playing.start(TimerMode::SingleShot, *delay, || _ = with_app(|app| app.clips.next_frame()));
    }

    /// `more`: yazmadan biriktirir, sonraki seçimle birlikte gider.
    fn picked(&self, app: &App, cell: usize, more: bool) {
        let target = self.before.get();
        if self.picks.tab.get() == Tab::Gifs {
            let Some((url, kept)) = self.picks.gifs.borrow().get(cell).map(|g| (g.full.clone(), g.full == g.small)) else { return };
            // Oynarken inmişse bir daha beklenmez.
            let kept = self.picks.bytes.borrow().get(&cell).filter(|_| kept).cloned();
            self.close(true);
            let target = target.0 as isize;
            return catalog::worker(move || {
                let bytes = kept.map_or_else(|| gifs::fetch(&url, gifs::WHOLE), |bytes| Ok(bytes.to_vec()));
                let file = bytes.and_then(gifs::pasteable).and_then(|bytes| gifs::keep(&bytes).map_err(|e| e.to_string()));
                crate::on_app(move |app| match file {
                    Ok(path) => app.clips.paste(app, shelf::copy(&[path.to_string_lossy().into_owned()]), HWND(target as *mut _)),
                    Err(why) => crate::cards::tell(app, tr("GIF indirilemedi"), why),
                });
            });
        }
        let Some(text) = self.picks.texts.borrow().get(cell).cloned() else { return };
        if let Some(kind) = self.picks.tab.get().kind() {
            self.book.used(kind, &text);
        }
        self.picks.pending.borrow_mut().push_str(&text);
        self.ui.set_pending(self.picks.pending.borrow().as_str().into());
        if !more {
            let text = self.picks.pending.take();
            self.close(true);
            let _ = app;
            snippets::type_into(&self.paste_timer, target, text);
        }
    }

    fn open(&self, app: &App, tab: Tab) {
        self.timer.stop();
        app.close_popups();
        let center = app.board.center_of(Kind::Clipboard).or_else(|| app.board.center_of(Kind::Copied)).unwrap_or(app.bar_length() / 2.0);
        let spot = app.beside(center, fit!(app, self.ui, (WIDTH, HEIGHT), GAP), GAP);
        // Önceki arama kalmışsa yeni kopyalar süzülüp görünmezdi.
        self.ui.set_query("".into());
        self.picks.pending.take();
        self.ui.set_pending("".into());
        self.show_tab(tab);
        self.ui.set_at_top(spot.from_top);
        popup::place(self.hwnd, spot.x, spot.y);
        if let Err(e) = self.ui.show() {
            return crate::log(&format!("kopyalama geçmişi açılamadı: {e}"));
        }
        self.before.set(popup::take_keyboard(self.hwnd));
        self.ui.invoke_reset();
        self.ui.set_open(true);
    }

    pub fn close(&self, give_back: bool) {
        if !self.is_open() {
            return;
        }
        self.ui.set_open(false);
        if give_back {
            popup::return_keyboard(self.hwnd, self.before.get());
        }
        self.timer.start(TimerMode::SingleShot, FADE, || {
            with_app(|app| {
                let _ = app.clips.ui.hide();
                app.clips.rows.set_vec(Vec::new());
                app.clips.leave_picks();
            });
        });
    }

    /// Aranan yazıya uyanları dizer. `rewind`: seçim başa döner.
    fn refresh(&self, rewind: bool) {
        let query = fold(self.ui.get_query().trim());
        let history = self.history.borrow();
        let (mut shown, mut rows, mut y) = (Vec::new(), Vec::new(), 0.0);
        for (i, Entry { item, pin }) in history.items.iter().enumerate() {
            let (text, detail) = describe(item);
            if !query.is_empty() && !fold(&text).contains(&query) {
                continue;
            }
            let (picture, height) = match item {
                Copied::Picture(shot) => (Image::from_rgba8(shot.thumb.clone()), PICTURE),
                _ => (Image::default(), LINE),
            };
            let glyph = match item {
                Copied::Text(..) => "\u{E8C8}",
                Copied::Picture(_) => "\u{E8B9}",
                Copied::Files(_) => "\u{E8A5}",
            };
            shown.push(i);
            rows.push(ClipRow { y, height, picture, glyph: glyph.into(), text: text.into(), detail: detail.into(), pinned: pin.is_some(), written: matches!(item, Copied::Text(..)) });
            y += height + BETWEEN;
        }
        self.ui.set_full((y - BETWEEN).max(0.0));
        let last = rows.len().saturating_sub(1) as i32;
        self.ui.set_clearable(history.items.iter().any(|entry| entry.pin.is_none()));
        // Win+V ile Enter hep son kopyalananı yapıştırır, sabitlenenler önünde dursa da.
        let first = if query.is_empty() && history.pinned() < rows.len() { history.pinned() as i32 } else { 0 };
        self.ui.set_selected(if rewind { first } else { self.ui.get_selected() }.clamp(0, last));
        self.shown.replace(shown);
        self.rows.set_vec(rows);
    }

    /// Yazının QR kodu.
    fn code(&self, app: &App, row: usize) {
        let text = self.shown.borrow().get(row).and_then(|at| match &self.history.borrow().items.get(*at)?.item {
            Copied::Text(text, _) => Some(text.clone()),
            _ => None,
        });
        if let Some(text) = text {
            self.close(true);
            crate::scan::make(app, &text);
        }
    }

    fn remove(&self, row: usize) {
        let Some(at) = self.shown.borrow().get(row).copied() else { return };
        let Some(pin) = self.history.borrow().items.get(at).map(|entry| entry.pin) else { return };
        if pin.is_none_or(|id| self.unsave(id)) {
            self.history.borrow_mut().items.remove(at);
            self.refresh(false);
        }
    }

    /// Sabitlenenin dosyasını siler. Silinemezse satır da kalır, yoksa sonra geri gelirdi.
    fn unsave(&self, id: u64) -> bool {
        let gone = pins::remove(&self.pins, id);
        if let Err(e) = &gone {
            crate::log(&format!("sabitlenen kopya silinemedi: {e}"));
        }
        gone.is_ok()
    }

    /// Satırı sabitler ya da bırakır; yeni sırasını döndürür.
    fn pin(&self, app: &App, row: usize) -> i32 {
        let Some(at) = self.shown.borrow().get(row).copied() else { return row as i32 };
        let found = self.history.borrow().items.get(at).map(|entry| (entry.item.clone(), entry.pin));
        // Eskiler daha okunurken sabitlenen, onlarla çakışabilirdi.
        let Some((item, pin)) = found.filter(|_| self.recall.get() == Recall::Done) else { return row as i32 };
        let to = if let Some(id) = pin {
            if !self.unsave(id) {
                return row as i32;
            }
            let mut history = self.history.borrow_mut();
            history.items.remove(at);
            history.put(item, 0);
            history.pinned()
        } else {
            let refused = |why: String| {
                crate::cards::tell(app, tr("Sabitlenemedi"), why);
                row as i32
            };
            if matches!(&item, Copied::Text(text, _) if clipboard::looks_secret(text)) {
                return refused(tr("Parolaya benzeyen yazılar diske kaydedilmez").into());
            }
            if !self.history.borrow().can_pin(&item) {
                return refused(tr("Sabitlenenlere ayrılan yer doldu").into());
            }
            let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_millis() as u64);
            // Saat geri alınmış olsa da en son sabitlenen başta kalsın.
            let id = self.history.borrow().items.iter().filter_map(|entry| entry.pin).max().map_or(now, |last| now.max(last + 1));
            if let Err(e) = pins::save(&self.pins, id, &item) {
                return refused(e.to_string());
            }
            let mut history = self.history.borrow_mut();
            history.items.remove(at);
            history.items.insert(0, Entry { item, pin: Some(id) });
            0
        };
        self.refresh(false);
        self.shown.borrow().iter().position(|at| *at == to).unwrap_or(row) as i32
    }

    /// `plain`: yazı biçimi olmadan yapıştırılır.
    fn chosen(&self, app: &App, row: usize, plain: bool) {
        let Some(item) = self.shown.borrow().get(row).and_then(|at| self.history.borrow().items.get(*at).map(|entry| entry.item.clone())) else { return };
        let target = self.before.get();
        self.close(true);
        let none = Dress::default();
        let put = match &item {
            Copied::Text(text, dress) => clipboard::set_as_is(text, if plain { &none } else { dress }),
            Copied::Picture(shot) => return self.put_picture(shot.clone(), target),
            Copied::Files(files) => shelf::copy(files),
        };
        self.paste(app, put, target);
    }

    /// Büyük resmi açmak onda bir saniyeyi bulur, arayüz beklemesin.
    fn put_picture(&self, shot: Arc<Shot>, target: HWND) {
        let target = target.0 as isize;
        catalog::worker(move || {
            let put = clipboard::set_picture(&shot);
            crate::on_app(move |app| app.clips.paste(app, put, HWND(target as *mut _)));
        });
    }

    fn paste(&self, app: &App, put: windows::core::Result<()>, target: HWND) {
        match put {
            Ok(()) => snippets::paste_into(&self.paste_timer, target, Kind::Clipboard),
            Err(e) => crate::cards::tell(app, tr("Yapıştırılamadı"), e.message()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(text: &str) -> Copied {
        Copied::Text(text.into(), Dress::default())
    }

    fn picture(seed: u8, size: usize) -> Copied {
        let shot = Shot::of(&[seed; 16], 2, 2).unwrap();
        Copied::Picture(Arc::new(Shot { png: vec![0; size], ..shot }))
    }

    #[test]
    fn copying_again_moves_it_to_the_top() {
        let mut history = History::default();
        for item in [text("a"), picture(1, 5), text("b"), text("a"), picture(1, 5)] {
            history.add(item, false);
        }
        assert_eq!(history.items.len(), 3);
        assert!(same(&history.items[0].item, &picture(1, 5)) && same(&history.items[1].item, &text("a")));
        (0..200).for_each(|i| history.add(text(&i.to_string()), false));
        assert_eq!(history.items.len(), MOST);
    }

    #[test]
    fn old_pictures_make_room_but_texts_stay() {
        let mut history = History::default();
        history.add(picture(1, ROOM / 2 - 100), false);
        history.add(text("yazı"), false);
        history.add(picture(2, ROOM / 2 - 100), false);
        history.add(picture(3, ROOM / 2 - 100), false);
        assert_eq!(history.items.len(), 3);
        assert!(!history.items.iter().any(|i| same(&i.item, &picture(1, 0))));
    }

    #[test]
    fn pinned_copies_stay_on_top_and_are_never_pushed_out() {
        let mut history = History::default();
        history.add(text("eski"), false);
        history.add(text("b"), false);
        history.restore(vec![(9, picture(1, 0)), (4, text("eski"))]);
        let pins = |history: &History| history.items.iter().map(|entry| entry.pin).collect::<Vec<_>>();
        assert_eq!(pins(&history), [Some(9), Some(4), None]);
        // Sabitlenen yeniden kopyalanınca ikinci kez girmez.
        history.add(text("eski"), false);
        assert_eq!(pins(&history), [Some(9), Some(4), None]);
        (0..200).for_each(|i| history.add(text(&i.to_string()), false));
        history.add(picture(2, ROOM - 100), false);
        history.add(text("geç"), true);
        assert_eq!(pins(&history)[..3], [Some(9), Some(4), None]);
        assert!(same(&history.items[2].item, &picture(2, 0)) && same(&history.items[3].item, &text("geç")));
        assert_eq!(history.items.len(), 2 + MOST);
        assert!(history.can_pin(&text("c")) && !history.can_pin(&picture(3, ROOM)));
        history.restore((10..10 + MOST_PINS as u64).map(|i| (i, text(&format!("p{i}")))).collect());
        assert!(!history.can_pin(&text("c")));
    }

    #[test]
    fn a_pinned_plain_text_does_not_swallow_its_formatted_copy() {
        let rich = || Copied::Text("a".into(), clipboard::Dress { html: Arc::new(b"<b>a</b>".to_vec()), ..Default::default() });
        let mut history = History::default();
        history.restore(vec![(1, text("a"))]);
        history.add(text("a"), false);
        assert_eq!(history.items.len(), 1);
        history.add(rich(), false);
        history.add(rich(), false);
        assert_eq!(history.items.iter().map(|entry| entry.pin).collect::<Vec<_>>(), [Some(1), None]);
        assert!(twin(&history.items[1].item, &rich()));
    }

    #[test]
    fn rows_say_what_they_hold_but_hide_passwords() {
        assert_eq!(describe(&text(" bir\n iki\n")), ("bir iki".into(), "2 satır".into()));
        assert!(!describe(&text("Gizli!Kelime9")).0.contains("Gizli"));
        assert_eq!(describe(&Copied::Files(vec!["C:\\x\\a.txt".into(), "C:\\b".into()])), ("a.txt".into(), "2 dosya".into()));
        assert_eq!(describe(&picture(1, 1)).1, "2 × 2");
    }
}
