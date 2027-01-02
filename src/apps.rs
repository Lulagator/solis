//! Açık pencerelerin listesi. Windows'un olaylarıyla güncellenir.

use std::cell::{Cell, LazyCell, OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::SystemTime;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use slint::{Image, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PCWSTR, w};

use crate::lang::tr;
use crate::icon::Face;
use crate::trayhost::Progress;
use crate::widgets::Kind;
use crate::{AppItem, SideApps, icon, popup};

/// `HSHELL_REDRAW`, pencere dikkat isterken gelen biçimi.
const HSHELL_FLASH: u32 = HSHELL_REDRAW | 0x8000;
/// Windows bir simgeyi veremediyse yeniden denemeden önceki bekleme.
const FACE_RETRY: [u64; 6] = [4, 4, 4, 30, 120, 600];
const LOOK_AGAIN: Duration = Duration::from_secs(60);

/// Yatay barda bir simgenin yeri ve açık uygulamanın fazladan genişliği;
/// `widgets.slint`teki `loose` ve `grow` ile aynı.
const LOOSE: f32 = 42.0;
const WIDER: f32 = 10.0;
/// Yer daralınca simgenin inebileceği en dar yer.
const TIGHT: f32 = 30.0;

struct Window {
    hwnd: HWND,
    title: SharedString,
    face: Face,
    icon_number: isize,
    /// Programı yeniden açmaya yarayan ad: dosya yolu ya da `shell:AppsFolder\…`.
    program: String,
    /// Başlat menüsündeki adı; oradan eklenen uygulamayı penceresiyle eşler.
    menu_name: Option<String>,
}

/// Pencerenin simgesinde gösterilecekler.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Mark {
    /// Yanıp sönerek dikkat istedi, kullanıcı daha bakmadı.
    calling: bool,
    /// `Progress::State`ın değeri.
    state: u32,
    value: f32,
}

impl Mark {
    fn take(&mut self, progress: Progress) {
        match progress {
            Progress::Value(value) => {
                self.value = value;
                // Durum söylemeden yalnızca oran veren uygulama "sürüyor" demek ister.
                if matches!(self.state, 0 | 1) {
                    self.state = 2;
                }
            }
            Progress::State(0) => (self.state, self.value) = (0, 0.0),
            Progress::State(state) => self.state = state,
        }
    }
}

/// Kapalıyken de barda duran uygulama ya da bir uygulama klasörü.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Pin {
    pub name: String,
    /// Klasörlerde "folder:" ile başlayan bir numara.
    pub program: String,
    /// Hangi yan grupta durduğu (`Kind::SIDES`), 0 ise öteki uygulamaların arasında.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub side: usize,
    /// Klasörün içindekiler.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub apps: Vec<Pin>,
}

impl Pin {
    fn app(name: &str, program: &str) -> Self {
        Self { name: name.to_owned(), program: program.to_owned(), ..Default::default() }
    }

    fn is_folder(&self) -> bool {
        self.program.starts_with(FOLDER)
    }
}

fn is_zero(side: &usize) -> bool {
    *side == 0
}

const FOLDER: &str = "folder:";
/// Bir klasöre sığan uygulama sayısı.
pub const FOLDER_ROOM: usize = 18;
const SIDES: usize = Kind::SIDES.len();
/// Sırası hatırlanan program sayısı.
const REMEMBERED: usize = 80;

#[derive(Default, Serialize, Deserialize)]
struct Pins {
    /// Kullanıcının verdiği sıra, programların adıyla.
    #[serde(default)]
    order: Vec<String>,
    #[serde(default)]
    apps: Vec<Pin>,
    /// Barda hiç gösterilmeyen uygulamalar. Çalışmaya devam ederler.
    #[serde(default)]
    hidden: Vec<Pin>,
    /// Okun arkasında değil barda duran tepsi simgeleri, programlarıyla.
    #[serde(default)]
    tray: Vec<String>,
}

/// Klasörün içindekiler (açık mı?) ve onlardan çizilen simge.
type FolderIcon = (Vec<(String, bool)>, Face);

/// Bir barın gösterdiği simgeler. Her satırın `id`si ortak listedeki sırasıdır.
#[derive(Default)]
struct View {
    model: Rc<VecModel<AppItem>>,
    /// Yan grupların simgeleri ve arayüze giden hali.
    side_models: [Rc<VecModel<AppItem>>; SIDES],
    sides: Rc<VecModel<SideApps>>,
}

impl View {
    fn new() -> Rc<Self> {
        let side_models: [Rc<VecModel<AppItem>>; SIDES] = Default::default();
        let sides = Rc::new(side_models.iter().map(|m| SideApps { first: 0, items: m.clone().into() }).collect::<Vec<_>>().into());
        Rc::new(Self { model: Rc::default(), side_models, sides })
    }

    fn group(&self, side: usize) -> &VecModel<AppItem> {
        side.checked_sub(1).map_or(&self.model, |at| &self.side_models[at])
    }

    /// `rows`un `side_of`a göre gruplanmış hali.
    fn show(&self, mut rows: Vec<AppItem>, side_of: impl Fn(&AppItem) -> usize) {
        let starts: [usize; SIDES] = std::array::from_fn(|i| rows.iter().position(|row| side_of(row) > i).unwrap_or(rows.len()));
        for side in (1..=SIDES).rev() {
            let (first, model) = (starts[side - 1], &self.side_models[side - 1]);
            let mut own = rows.split_off(first);
            count_open(&mut own);
            crate::cards::sync_rows(model, own);
            if self.sides.row_data(side - 1).is_some_and(|old| old.first != first as i32) {
                self.sides.set_row_data(side - 1, SideApps { first: first as i32, items: model.clone().into() });
            }
        }
        count_open(&mut rows);
        crate::cards::sync_rows(&self.model, rows);
    }
}

/// Bir ekranın barında duracak simgeler: ortak listedeki sırası ve başka
/// ekrandaki penceresinin yerine duran sabit simge olup olmadığı.
fn pick(slots: &[Slot], here: impl Fn(HWND) -> bool, pinned: impl Fn(&str) -> bool) -> Vec<(usize, bool)> {
    let local = |slot: &Slot| slot.hwnd.is_invalid() || here(slot.hwnd);
    let mut picked: Vec<(usize, bool)> = Vec::new();
    for (i, slot) in slots.iter().enumerate() {
        if local(slot) {
            picked.push((i, false));
        } else if pinned(&slot.program)
            && !slots.iter().any(|s| same(&s.program, &slot.program) && local(s))
            && !picked.iter().any(|(at, _)| same(&slots[*at].program, &slot.program))
        {
            picked.push((i, true));
        }
    }
    picked
}

/// Bardaki bir simge: açık pencere, `hwnd` boşsa sabitlenmiş uygulama ya da klasör.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Slot {
    hwnd: HWND,
    program: String,
}

#[derive(Clone)]
pub struct Closed {
    pub program: String,
    pub name: String,
    pub at: SystemTime,
}

/// Hatırlanan kapatılmış program sayısı.
const CLOSED_KEPT: usize = 10;

fn remember(closed: &mut Vec<Closed>, latest: Closed) {
    closed.retain(|c| !same(&c.program, &latest.program));
    closed.insert(0, latest);
    closed.truncate(CLOSED_KEPT);
}

fn still_there(hwnd: HWND) -> bool {
    unsafe { IsWindow(Some(hwnd)).as_bool() && IsWindowVisible(hwnd).as_bool() }
}

/// Programın karşılaştırılan adı. Discord gibi uygulamalar her sürümde
/// `app-1.0.9275` gibi yeni bir klasöre taşınır, o parça sayılmaz.
fn key(program: &str) -> String {
    let parts = program.split('\\').map(|part| {
        let version = part.get(..4).is_some_and(|p| p.eq_ignore_ascii_case("app-")) && part[4..].starts_with(|c: char| c.is_ascii_digit());
        if version { "app-".to_owned() } else { part.to_lowercase() }
    });
    parts.collect::<Vec<_>>().join("\\")
}

pub fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b) || (a.len().min(b.len()) > 0 && key(a) == key(b))
}

/// Bardaki simgelerin sırası. Duranlar yerinde kalır; kapanan pencerenin yerine
/// sabitlenmiş hali, açılanın yerine penceresi geçer. Yeni gelen, aynı programın
/// yanına, yoksa kullanıcının daha önce verdiği sıraya, o da yoksa sona konur.
fn arrange(before: &[Slot], windows: &[(HWND, &str)], pins: &[Pin], order: &[String]) -> Vec<Slot> {
    // Klasördeki uygulamanın penceresi barda değil klasörün içinde durur.
    let hidden = |program: &str| pins.iter().any(|folder| folder.apps.iter().any(|app| same(&app.program, program)));
    let open: Vec<Slot> = windows.iter().filter(|(_, p)| !hidden(p)).map(|(hwnd, p)| Slot { hwnd: *hwnd, program: (*p).to_owned() }).collect();
    let pinned = |program: &str| pins.iter().find(|pin| same(&pin.program, program));
    let mut slots: Vec<Slot> = Vec::new();
    for old in before {
        if let Some(window) = open.iter().find(|w| !old.hwnd.is_invalid() && w.hwnd == old.hwnd) {
            slots.push(window.clone());
        } else if let Some(pin) = pinned(&old.program) {
            let mut fresh: Vec<Slot> =
                open.iter().filter(|w| same(&w.program, &pin.program) && !before.iter().any(|b| b.hwnd == w.hwnd) && !slots.contains(w)).cloned().collect();
            if !open.iter().any(|w| same(&w.program, &pin.program)) && !slots.iter().any(|s| same(&s.program, &pin.program)) {
                fresh.push(Slot { hwnd: HWND::default(), program: pin.program.clone() });
            }
            slots.extend(fresh);
        }
    }
    for pin in pins {
        let mut fresh: Vec<Slot> = open.iter().filter(|w| same(&w.program, &pin.program)).cloned().collect();
        if fresh.is_empty() {
            fresh.push(Slot { hwnd: HWND::default(), program: pin.program.clone() });
        }
        for slot in fresh {
            place(&mut slots, slot, order);
        }
    }
    for window in open {
        place(&mut slots, window, order);
    }
    slots
}

/// Gizlenen uygulamaların ne penceresi ne de sabitlenmiş simgesi bara girer.
fn shown(before: &[Slot], windows: &[(HWND, &str)], pins: &[Pin], order: &[String], hidden: &[Pin]) -> Vec<Slot> {
    let visible = |program: &str| !hidden.iter().any(|app| same(&app.program, program));
    let windows: Vec<(HWND, &str)> = windows.iter().copied().filter(|(_, program)| visible(program)).collect();
    let pins: Vec<Pin> = pins.iter().filter(|pin| visible(&pin.program)).cloned().collect();
    let before: Vec<Slot> = before.iter().filter(|slot| visible(&slot.program)).cloned().collect();
    arrange(&before, &windows, &pins, order)
}

fn place(slots: &mut Vec<Slot>, slot: Slot, order: &[String]) {
    if slots.contains(&slot) {
        return;
    }
    let rank = |program: &str| order.iter().position(|o| same(o, program));
    let at = match slots.iter().rposition(|s| same(&s.program, &slot.program)) {
        Some(sibling) => sibling + 1,
        None => rank(&slot.program)
            .and_then(|mine| slots.iter().position(|s| rank(&s.program).is_some_and(|other| other > mine)))
            .unwrap_or(slots.len()),
    };
    slots.insert(at, slot);
}

/// Şu an barda olmayan programlar, eski sıradaki komşularının yanında kalır.
fn merge_order(old: &[String], now: impl Iterator<Item = String>) -> Vec<String> {
    let mut merged: Vec<String> = Vec::new();
    for program in now.filter(|p| !p.is_empty()) {
        if !merged.iter().any(|m| same(m, &program)) {
            merged.push(program);
        }
    }
    for (i, program) in old.iter().enumerate() {
        if !merged.iter().any(|m| same(m, program)) {
            let at = old[..i].iter().rev().find_map(|before| merged.iter().position(|m| same(m, before)));
            merged.insert(at.map_or(0, |at| at + 1), program.clone());
        }
    }
    merged.truncate(REMEMBERED);
    merged
}

/// Klasörün içindeki bir uygulama.
pub struct FolderApp {
    pub name: String,
    pub program: String,
    pub icon: Image,
    pub windows: Vec<HWND>,
}

pub struct Apps {
    windows: RefCell<Vec<Window>>,
    /// Bu oturumda kapatılan programlar, en yenisi önde. Diske yazılmaz.
    closed: RefCell<Vec<Closed>>,
    active: Cell<HWND>,
    /// Barda olmasa da haber gönderen pencerelerin işaretleri.
    marks: RefCell<HashMap<isize, Mark>>,
    /// Asıl barın simgeleri.
    main: Rc<View>,
    /// Öteki ekranlardaki barlar, ekran adıyla.
    views: RefCell<Vec<(String, Rc<View>)>>,
    /// Her bar yalnızca kendi ekranındaki pencereleri göstersin mi?
    per_screen: Cell<bool>,
    /// Hangi yan gruplar barda? Kaldırılanın uygulamaları ötekilerin arasına döner.
    open_sides: Cell<[bool; SIDES]>,
    refresh: Timer,
    pins: RefCell<Vec<Pin>>,
    hidden: RefCell<Vec<Pin>>,
    tray: RefCell<Vec<String>>,
    order: RefCell<Vec<String>>,
    /// Bir simge sürükleniyor; sıra o sırada değişmesin.
    held: Cell<bool>,
    /// Klasör simgeleri ve neyden çizildikleri.
    folder_icons: RefCell<HashMap<String, FolderIcon>>,
    pin_faces: RefCell<HashMap<String, Face>>,
    pin_file: PathBuf,
    /// Dosya açılışta okunamadı: ilk yazmadan önce yedeği alınır.
    locked: Cell<bool>,
    name_timer: Timer,
    slots: RefCell<Vec<Slot>>,
    /// Duvar kağıdına masaüstü öne gelince en son bakılan an.
    looked: Cell<Option<Instant>>,
}

thread_local! {
    static APPS: OnceCell<Rc<Apps>> = const { OnceCell::new() };
}

/// Sabitlenmiş programın simgesini okur; Windows veremezse (açılışın yoğunluğu, süren
/// bir güncelleme) `FACE_RETRY` aralıklarıyla yeniden dener.
fn read_face(program: String, tried: usize) {
    // Sabitlenen klasörün simgesi yolundan okunur, kayıt yine kendi adıyla durur.
    let path = program.strip_prefix(crate::dirs::PREFIX).unwrap_or(&program).to_owned();
    crate::catalog::icons(vec![path], move |_, pixels| {
        let program = program.clone();
        // Uygulamanın geri kalanı beklenmez: bar ondan önce görünür.
        let _ = slint::invoke_from_event_loop(move || match pixels {
            Some(pixels) => with(|apps| {
                apps.pin_faces.borrow_mut().insert(program, Face::of(&Image::from_rgba8_premultiplied(pixels)));
                apps.publish();
                crate::with_app(crate::folders::refresh);
            }),
            None => {
                if let Some(wait) = FACE_RETRY.get(tried) {
                    Timer::single_shot(Duration::from_secs(*wait), move || {
                        let mut missing = false;
                        with(|apps| missing = apps.pin_faces.borrow().get(&program).is_some_and(|face| face.icon.size().width == 0));
                        if missing {
                            read_face(program, tried + 1);
                        }
                    });
                }
            }
        });
    });
}

impl Apps {
    /// Mesaj döngüsü olan iş parçacığında bir kez çağrılır.
    pub fn start(dir: &Path) -> Rc<Self> {
        let pin_file = dir.join("pins.toml");
        let read = crate::config::read_at_start(&pin_file);
        let locked = read.is_err();
        let saved = read.and_then(|text| toml::from_str(&text.unwrap_or_default()).map_err(std::io::Error::other)).unwrap_or_else(|e| {
            crate::log(&format!("sabitlenenler okunamadı: {e}"));
            // Bozuk dosyanın üstüne yazıp içindekileri kaybetme.
            crate::config::set_aside(&pin_file);
            Pins::default()
        });
        let apps = Rc::new(Self {
            windows: RefCell::default(),
            closed: RefCell::default(),
            active: Cell::default(),
            marks: RefCell::default(),
            main: View::new(),
            views: RefCell::default(),
            per_screen: Cell::default(),
            open_sides: Cell::default(),
            refresh: Timer::default(),
            pins: RefCell::new(saved.apps),
            order: RefCell::new(saved.order),
            hidden: RefCell::new(saved.hidden),
            tray: RefCell::new(saved.tray),
            held: Cell::default(),
            folder_icons: RefCell::default(),
            pin_faces: RefCell::default(),
            pin_file,
            locked: Cell::new(locked),
            name_timer: Timer::default(),
            slots: RefCell::default(),
            looked: Cell::default(),
        });
        APPS.with(|cell| {
            let _ = cell.set(apps.clone());
        });
        // Açılan, kapanan ve adı değişen pencereleri `shell_event` bildirir.
        // Bunlar burada dinlenseydi her uygulamanın her denetimi için uyanılırdı.
        for (first, last) in [
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
            // Sürüklenip bırakılan pencere başka ekrana geçmiş olabilir.
            (EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND),
            (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
        ] {
            let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
            if unsafe { SetWinEventHook(first, last, None, Some(on_event), 0, 0, flags) }.is_invalid() {
                crate::log("pencere olayları izlenemiyor");
            }
        }
        apps.reload();
        apps
    }

    /// Ekranın barına verilecek simgeler; `None` asıl bardır.
    pub fn models(&self, screen: Option<&str>) -> (ModelRc<AppItem>, ModelRc<SideApps>) {
        let view = self.view(screen);
        (view.model.clone().into(), view.sides.clone().into())
    }

    fn view(&self, screen: Option<&str>) -> Rc<View> {
        let found = screen.and_then(|name| self.views.borrow().iter().find(|(n, _)| n == name).map(|(_, v)| v.clone()));
        found.unwrap_or_else(|| self.main.clone())
    }

    /// Öteki ekranlardaki barlar değişti.
    pub fn set_screens(&self, names: &[String]) {
        {
            let mut views = self.views.borrow_mut();
            views.retain(|(name, _)| names.contains(name));
            for name in names {
                if !views.iter().any(|(n, _)| n == name) {
                    views.push((name.clone(), View::new()));
                }
            }
        }
        self.publish();
    }

    pub fn set_per_screen(&self, on: bool) {
        if self.per_screen.replace(on) != on {
            self.publish();
        }
    }

    /// Programın durduğu grup; penceresi sabit simgesinin yanındadır.
    fn side_of(&self, program: &str) -> usize {
        let side = self.pins.borrow().iter().find(|p| same(&p.program, program)).map_or(0, |p| p.side);
        if side > 0 && self.open_sides.get().get(side - 1) == Some(&true) { side } else { 0 }
    }

    /// Ekranın barında, gruptaki simge sayısı.
    pub fn count(&self, screen: Option<&str>, side: usize) -> usize {
        self.view(screen).group(side).row_count()
    }

    /// Ekranın barındaki `row` numaralı simgenin ortak listedeki sırası.
    pub fn id_on(&self, screen: Option<&str>, row: usize) -> Option<usize> {
        self.view(screen).model.row_data(row).map(|item| item.id as usize)
    }

    /// Bir barda grubun `at` numaralı yeri, bütün ekranları sayınca kaçıncı?
    pub fn position(&self, screen: Option<&str>, side: usize, at: usize) -> usize {
        let view = self.view(screen);
        let group = view.group(side);
        let slots = self.slots.borrow();
        let members: Vec<usize> = (0..slots.len()).filter(|i| self.side_of(&slots[*i].program) == side).collect();
        let whole = |row: usize| group.row_data(row).and_then(|item| members.iter().position(|i| *i == item.id as usize));
        whole(at).or_else(|| whole(group.row_count().checked_sub(1)?).map(|last| last + 1)).unwrap_or(usize::MAX)
    }

    /// `width` genişliğindeki grupta simgelerin sol kenarları, sonda grubun sağ kenarı.
    /// `even`: açık uygulamalar da ötekiler kadar yer kaplar.
    pub fn edges(&self, screen: Option<&str>, side: usize, width: f32, even: bool) -> Vec<f32> {
        let view = self.view(screen);
        let mut open: Vec<bool> = view.group(side).iter().map(|row| !row.closed).collect();
        // Sığmayanlar sondaki düğmenin arkasındadır.
        if open.len() > 1 && open.len() as f32 * TIGHT > width {
            open.truncate(((width / TIGHT) as usize).saturating_sub(1));
            return edges(&open, TIGHT, 0.0);
        }
        let wide = open.iter().filter(|open| **open).count() as f32;
        let more = if even || wide == 0.0 { 0.0 } else { ((width - open.len() as f32 * LOOSE) / wide).clamp(0.0, WIDER) };
        edges(&open, (width - wide * more) / open.len().max(1) as f32, more)
    }

    /// Simge kendi yan grubunda tek başınaysa o grup.
    pub fn alone(&self, program: &str) -> Option<usize> {
        let side = self.side_of(program);
        (side > 0 && self.pins.borrow().iter().filter(|p| p.side == side).count() == 1).then_some(side)
    }

    /// Simgenin programı ya da klasörünün numarası.
    pub fn program_at(&self, index: usize) -> Option<String> {
        self.slot(index).map(|slot| slot.program)
    }

    /// Yeni bir yan grup açılacak: başka düzenden kalan kayıtlar oraya doluşmasın.
    pub fn clear_side(&self, side: usize) {
        self.pins.borrow_mut().iter_mut().filter(|p| p.side == side).for_each(|p| p.side = 0);
    }

    /// Uygulamayı ya da klasörü `side` grubunun `at` numaralı yerine koyar. Klasörün
    /// içindeyse oradan çıkar. Yan grupta ancak sabitlenmiş olanlar durur.
    pub fn settle(&self, program: &str, name: &str, side: usize, at: usize) {
        self.held.set(false);
        {
            let mut pins = self.pins.borrow_mut();
            let mut inside = None;
            for pin in pins.iter_mut() {
                if let Some(at) = pin.apps.iter().position(|a| same(&a.program, program)) {
                    inside = Some(pin.apps.remove(at));
                }
            }
            match pins.iter_mut().find(|p| same(&p.program, program)) {
                Some(pin) => pin.side = side,
                None if inside.is_some() || side > 0 => pins.push(Pin { side, ..inside.unwrap_or_else(|| Pin::app(name, program)) }),
                None => {}
            }
        }
        {
            let sides: Vec<usize> = self.slots.borrow().iter().map(|s| self.side_of(&s.program)).collect();
            let mut slots = self.slots.borrow_mut();
            let mut mine = Vec::new();
            let mut others = Vec::new();
            for (slot, side) in slots.drain(..).zip(sides) {
                if same(&slot.program, program) { mine.push(slot) } else { others.push((slot, side)) }
            }
            if mine.is_empty() {
                mine.push(Slot { hwnd: HWND::default(), program: program.to_owned() });
            }
            // Grubun `at` numaralı simgesinin önü, grup kısaysa sonu.
            let members: Vec<usize> = others.iter().enumerate().filter(|(_, (_, s))| *s == side).map(|(i, _)| i).collect();
            let to = members.get(at).copied().or(members.last().map(|last| last + 1)).unwrap_or(others.len());
            slots.extend(others.into_iter().map(|(slot, _)| slot));
            slots.splice(to..to, mine);
        }
        self.remember_order();
        self.change_pins(|_| {});
    }

    fn slot(&self, index: usize) -> Option<Slot> {
        self.slots.borrow().get(index).cloned()
    }

    pub fn title(&self, index: usize) -> Option<SharedString> {
        let slot = self.slot(index)?;
        if slot.hwnd.is_invalid() {
            return self.pins.borrow().iter().find(|p| p.program == slot.program).map(|p| p.name.as_str().into());
        }
        self.title_of(slot.hwnd)
    }

    /// Pencere listeden çıktıysa yoktur.
    pub fn title_of(&self, hwnd: HWND) -> Option<SharedString> {
        self.windows.borrow().iter().find(|w| w.hwnd == hwnd).map(|w| w.title.clone())
    }

    pub fn hwnd(&self, index: usize) -> Option<HWND> {
        self.slot(index).map(|slot| slot.hwnd).filter(|hwnd| !hwnd.is_invalid())
    }

    pub fn icon(&self, index: usize) -> Image {
        self.slot(index).and_then(|slot| self.row(&slot)).map(|row| row.icon).unwrap_or_default()
    }

    /// Simgenin programı. Klasörlerde yoktur.
    pub fn program(&self, index: usize) -> Option<String> {
        self.slot(index).map(|slot| slot.program).filter(|p| !p.starts_with(FOLDER))
    }

    /// Ekranın barında `from` ve sonrasında duran simgeler: penceresi, programı,
    /// adı ve görünüşü.
    pub fn rest(&self, screen: Option<&str>, from: usize) -> Vec<(Option<HWND>, String, String, AppItem)> {
        let slots = self.slots.borrow();
        let view = self.view(screen);
        let rest = view.model.iter().skip_while(|item| item.id as usize != from).filter_map(|face| {
            let slot = slots.get(face.id as usize)?;
            let window = Some(slot.hwnd).filter(|hwnd| !hwnd.is_invalid());
            let name = window.map_or_else(|| face.name.to_string(), |hwnd| title(hwnd).into());
            Some((window, slot.program.clone(), name, face))
        });
        rest.collect()
    }

    /// Simge bir klasörse numarası.
    pub fn folder(&self, index: usize) -> Option<String> {
        self.slot(index).map(|slot| slot.program).filter(|p| p.starts_with(FOLDER))
    }

    pub fn program_of(&self, hwnd: HWND) -> Option<String> {
        self.windows.borrow().iter().find(|w| w.hwnd == hwnd).map(|w| w.program.clone())
    }

    /// Öndeki uygulamanın yolu ya da mağaza kimliği. Masaüstü, Başlat gibi Windows
    /// parçaları ve Solis'in kendisi sayılmaz.
    pub fn in_use(&self) -> Option<String> {
        let hwnd = foreground();
        if hwnd.is_invalid() || process_of(hwnd) == std::process::id() {
            return None;
        }
        // Yeni açılan pencere listeye girince `reload` yeniden sorar.
        self.program_of(hwnd).filter(|p| !p.is_empty())
    }

    /// Aynı programın bütün pencereleri.
    /// Programı okunamayan pencereler birbirinin sayılmaz.
    pub fn windows_of(&self, program: &str) -> Vec<HWND> {
        if program.is_empty() {
            return Vec::new();
        }
        self.windows.borrow().iter().filter(|w| same(&w.program, program)).map(|w| w.hwnd).collect()
    }

    pub fn windows_here(&self) -> Vec<HWND> {
        self.windows.borrow().iter().map(|w| w.hwnd).collect()
    }

    /// Bir simge sürükleniyor mu?
    pub fn is_held(&self) -> bool {
        self.held.get()
    }

    pub fn open_count(&self) -> usize {
        self.windows.borrow().len()
    }

    pub fn is_pinned(&self, program: &str) -> bool {
        self.pins.borrow().iter().any(|p| same(&p.program, program))
    }

    /// Barda duran tepsi simgelerinin programları, sırasıyla.
    pub fn tray_on_bar(&self) -> Vec<String> {
        self.tray.borrow().clone()
    }

    pub fn set_tray_on_bar(&self, program: &str, on: bool) {
        {
            let mut tray = self.tray.borrow_mut();
            tray.retain(|p| !p.eq_ignore_ascii_case(program));
            if on {
                tray.push(program.to_owned());
            }
        }
        self.save();
    }

    /// Barda `program`ı `target`ın yerine taşır.
    pub fn move_tray(&self, program: &str, target: &str) {
        {
            let mut tray = self.tray.borrow_mut();
            let find = |p: &str| tray.iter().position(|t| t.eq_ignore_ascii_case(p));
            let (Some(from), Some(to)) = (find(program), find(target)) else { return };
            let moved = tray.remove(from);
            tray.insert(to, moved);
        }
        self.save();
    }

    /// Gizlenen uygulamaların programı ve adı.
    pub fn hidden(&self) -> Vec<(String, String)> {
        self.hidden.borrow().iter().map(|app| (app.program.clone(), app.name.clone())).collect()
    }

    pub fn hide(&self, program: &str, name: &str) {
        self.change_hidden(|hidden| {
            if !hidden.iter().any(|app| same(&app.program, program)) {
                hidden.push(Pin::app(name, program));
            }
        });
    }

    pub fn unhide(&self, program: &str) {
        self.change_hidden(|hidden| hidden.retain(|app| !same(&app.program, program)));
    }

    fn change_hidden(&self, change: impl FnOnce(&mut Vec<Pin>)) {
        change(&mut self.hidden.borrow_mut());
        self.save();
        self.publish();
    }

    pub fn toggle_pin(&self, program: &str, name: &str) {
        self.change_pins(|pins| match pins.iter().position(|p| same(&p.program, program)) {
            Some(at) => drop(pins.remove(at)),
            None => pins.push(Pin::app(name, program)),
        });
    }

    /// İlk açılışta Windows'un çubuğuna sabitlenmiş uygulamalar burada da dursun.
    pub fn adopt_taskbar_pins(&self) {
        if self.pin_file.exists() {
            return;
        }
        crate::catalog::taskbar_pins(|found| {
            crate::on_app(move |app| {
                let apps = &app.apps;
                // Bu arada kullanıcı kendisi sabitlediyse onun dediği kalır.
                if apps.pins.borrow().is_empty() {
                    apps.change_pins(|pins| {
                        for (name, program) in &found {
                            if !pins.iter().any(|p| same(&p.program, program)) {
                                pins.push(Pin::app(name, program));
                            }
                        }
                    });
                }
            });
        });
    }

    fn change_pins(&self, change: impl FnOnce(&mut Vec<Pin>)) {
        change(&mut self.pins.borrow_mut());
        self.save();
        self.publish();
        // Orta bölgenin yeri sabitlenenlerin sayısına bağlı.
        crate::with_app(|app| {
            let used = std::array::from_fn(|i| self.pins.borrow().iter().any(|p| p.side == i + 1));
            app.board.drop_empty_sides(used);
        });
    }

    fn save(&self) {
        if self.locked.take() {
            crate::config::set_aside(&self.pin_file);
        }
        let pins = Pins { order: self.order.borrow().clone(), apps: self.pins.borrow().clone(), hidden: self.hidden.borrow().clone(), tray: self.tray.borrow().clone() };
        crate::config::save_toml(&self.pin_file, &pins, "sabitlenenler");
    }

    /// Sürükleme başlayınca sıra donar, bitince birikenler işlenir.
    pub fn hold(&self, on: bool) {
        self.held.set(on);
        if !on {
            self.publish();
        }
    }

    /// Sürüklenen simge yeni yerine bırakıldı.
    pub fn move_slot(&self, from: usize, to: usize) {
        {
            let mut slots = self.slots.borrow_mut();
            if from >= slots.len() || to >= slots.len() {
                return;
            }
            let slot = slots.remove(from);
            slots.insert(to, slot);
        }
        let order = merge_order(&self.order.borrow(), self.slots.borrow().iter().map(|s| s.program.clone()));
        self.order.replace(order);
        self.save();
        self.hold(false);
    }

    /// Bütün klasörler: numarası ve adı.
    pub fn folders(&self) -> Vec<(String, String)> {
        self.pins.borrow().iter().filter(|p| p.is_folder()).map(|p| (p.program.clone(), p.name.clone())).collect()
    }

    /// Klasörün adı ve içindekiler.
    pub fn folder_apps(&self, folder: &str) -> Option<(String, Vec<FolderApp>)> {
        let pin = self.pins.borrow().iter().find(|p| p.program == folder).cloned()?;
        let apps = pin.apps.iter().map(|app| FolderApp {
            name: app.name.clone(),
            program: app.program.clone(),
            icon: self.pin_face(&app.program).icon,
            windows: self.windows_of(&app.program),
        });
        Some((pin.name, apps.collect()))
    }

    /// Uygulama hangi klasörde?
    pub fn folder_of(&self, program: &str) -> Option<String> {
        self.pins.borrow().iter().find(|f| f.apps.iter().any(|a| same(&a.program, program))).map(|f| f.program.clone())
    }

    /// Verilen uygulamalarla yeni klasör; ilkinin bardaki yerine geçer.
    pub fn new_folder(&self, apps: Vec<(String, String)>) -> String {
        let taken: Vec<u32> = self.pins.borrow().iter().filter_map(|p| p.program.strip_prefix(FOLDER)?.parse().ok()).collect();
        let number = (1..).find(|n| !taken.contains(n)).unwrap_or(1);
        let folder = format!("{FOLDER}{number}");
        let side = apps.first().map_or(0, |(program, _)| self.side_of(program));
        // Klasör, kendisine çevrilen simgenin yerinde dursun.
        if let Some((program, _)) = apps.first()
            && let Some(slot) = self.slots.borrow_mut().iter_mut().find(|s| same(&s.program, program))
        {
            *slot = Slot { hwnd: HWND::default(), program: folder.clone() };
        }
        self.remember_order();
        self.change_pins(|pins| {
            pins.retain(|pin| !apps.iter().any(|(program, _)| same(program, &pin.program)));
            for pin in pins.iter_mut() {
                pin.apps.retain(|a| !apps.iter().any(|(program, _)| same(program, &a.program)));
            }
            let inside = apps.iter().map(|(program, name)| Pin::app(name, program)).collect();
            pins.push(Pin { name: tr("Klasör").into(), program: folder.clone(), side, apps: inside });
        });
        folder
    }

    /// Bardaki sırayı kayda geçirir; diske `save` yazar.
    fn remember_order(&self) {
        let order = merge_order(&self.order.borrow(), self.slots.borrow().iter().map(|s| s.program.clone()));
        self.order.replace(order);
    }

    /// Uygulamayı klasöre koyar. Klasör doluysa ya da yoksa `false`.
    pub fn put_in_folder(&self, folder: &str, program: &str, name: &str) -> bool {
        let room = self.pins.borrow().iter().any(|p| p.program == folder && p.apps.len() < FOLDER_ROOM);
        if room && !program.is_empty() && !program.starts_with(FOLDER) {
            self.change_pins(|pins| {
                pins.retain(|pin| !same(&pin.program, program));
                for pin in pins.iter_mut() {
                    pin.apps.retain(|a| !same(&a.program, program));
                    if pin.program == folder {
                        pin.apps.push(Pin::app(name, program));
                    }
                }
            });
        }
        room
    }

    /// Uygulamayı klasöründen çıkarır; `keep`: barda sabitlenmiş olarak kalır.
    pub fn take_out(&self, program: &str, keep: bool) {
        self.change_pins(|pins| {
            let mut found = None;
            for pin in pins.iter_mut() {
                if let Some(at) = pin.apps.iter().position(|a| same(&a.program, program)) {
                    found = Some(pin.apps.remove(at));
                }
            }
            pins.extend(found.filter(|_| keep));
        });
    }

    pub fn rename_folder(&self, folder: &str, name: &str) {
        if let Some(pin) = self.pins.borrow_mut().iter_mut().find(|p| p.program == folder) {
            pin.name = name.trim().to_owned();
        }
        self.publish();
        // Her harfte değil, yazmaya ara verilince diske yazılır.
        self.name_timer.start(TimerMode::SingleShot, Duration::from_millis(600), || {
            crate::with_app(|app| app.apps.save());
        });
    }

    /// Klasörü kaldırır. İçindekiler onun yerinde sabitlenmiş olarak kalır.
    pub fn dissolve(&self, folder: &str) {
        let inside = {
            let pins = self.pins.borrow();
            pins.iter().find(|p| p.program == folder).map(|p| p.apps.clone()).unwrap_or_default()
        };
        {
            let mut slots = self.slots.borrow_mut();
            if let Some(at) = slots.iter().position(|s| s.program == folder) {
                let fresh = inside.iter().map(|a| Slot { hwnd: HWND::default(), program: a.program.clone() });
                slots.splice(at..=at, fresh);
            }
        }
        self.remember_order();
        self.change_pins(|pins| {
            pins.retain(|p| p.program != folder);
            pins.extend(inside);
        });
    }

    /// Klasörün küçük resmi: içindeki ilk dört uygulama.
    fn folder_face(&self, folder: &Pin) -> Face {
        let icons: Vec<Image> = folder.apps.iter().take(4).map(|a| self.pin_face(&a.program).icon).collect();
        let made_of: Vec<(String, bool)> = folder.apps.iter().take(4).zip(&icons).map(|(a, i)| (a.program.clone(), i.size().width > 0)).collect();
        let mut known = self.folder_icons.borrow_mut();
        match known.get(&folder.program) {
            Some((old, face)) if *old == made_of => face.clone(),
            _ => {
                let face = Face::group(&icons);
                known.insert(folder.program.clone(), (made_of, face.clone()));
                face
            }
        }
    }

    /// Kapalı uygulamanın simgesi, ilk istendiğinde arka planda okunur.
    fn pin_face(&self, program: &str) -> Face {
        if let Some(face) = self.pin_faces.borrow().get(program) {
            return face.clone();
        }
        self.pin_faces.borrow_mut().insert(program.to_owned(), Face::default());
        read_face(program.to_owned(), 0);
        Face::default()
    }

    pub fn describe(&self, hwnd: HWND) -> (SharedString, Image) {
        let known = self.windows.borrow().iter().find(|w| w.hwnd == hwnd).map(|w| (w.title.clone(), w.face.icon.clone()));
        known.unwrap_or_else(|| (title(hwnd), icon::of_window(hwnd, class(hwnd) == "ApplicationFrameWindow").0.icon))
    }

    /// Görev çubuğu davranışı: öndekini küçült, diğerini öne getir.
    pub fn click(&self, index: usize) {
        let Some(hwnd) = self.hwnd(index) else {
            if let Some(program) = self.program(index) {
                crate::launch(&newest(&program));
            }
            return;
        };
        self.toggle_window(hwnd);
    }

    pub fn toggle_window(&self, hwnd: HWND) {
        unsafe {
            if !IsIconic(hwnd).as_bool() && foreground() == hwnd {
                show(hwnd, SW_MINIMIZE);
            } else {
                popup::focus(hwnd);
            }
        }
    }

    /// Klasördeki uygulama: açıksa penceresine geçer, birden çoksa sırayla.
    pub fn open_program(&self, program: &str) {
        let mine = self.windows_of(program);
        // En son kullanılan önce; öndeki zaten onunsa en eskisine geçilir.
        let recent: Vec<HWND> = by_recency().into_iter().filter(|h| mine.contains(h)).collect();
        match recent.as_slice() {
            [] => crate::launch(&newest(program)),
            [only] => self.toggle_window(*only),
            [first, .., last] => popup::focus(if self.active.get() == *first { *last } else { *first }),
        }
    }

    /// Son penceresi de kapanan program listeye girer, yeniden açılan çıkar.
    fn note_closed(&self, gone: Vec<String>) {
        let open: Vec<String> = self.windows.borrow().iter().map(|w| w.program.clone()).collect();
        self.closed.borrow_mut().retain(|c| !open.iter().any(|p| same(p, &c.program)));
        for program in gone {
            if !crate::folders::can_hold(&program) || open.iter().any(|p| same(p, &program)) {
                continue;
            }
            crate::folders::named(program, |app, program, name| {
                // Adı okunurken yeniden açılmış olabilir.
                if app.apps.windows_of(&program).is_empty() {
                    remember(&mut app.apps.closed.borrow_mut(), Closed { program, name, at: SystemTime::now() });
                    app.cards.closed_changed(app);
                }
            });
        }
    }

    pub fn closed(&self) -> Vec<Closed> {
        self.closed.borrow().clone()
    }

    /// `open_program` gibi, ama açık pencereyi asla küçültmez.
    /// Kapalıysa başlatılacak adı döner; başlatmak çağıranın işi.
    pub fn show_program(&self, program: &str) -> Option<String> {
        let mine = self.windows_of(program);
        match by_recency().into_iter().find(|h| mine.contains(h)) {
            Some(window) => {
                popup::focus(window);
                None
            }
            None => Some(newest(program)),
        }
    }

    /// Art arda gelen olayları tek yenilemede toplar.
    fn reload_soon(&self) {
        if !self.refresh.running() {
            self.refresh.start(TimerMode::SingleShot, Duration::from_millis(30), || {
                with(|apps| apps.reload());
            });
        }
    }

    fn reload(&self) {
        let open = by_recency();
        let known: Vec<HWND> = self.windows.borrow().iter().map(|w| w.hwnd).collect();
        // Simge sorgusu başka süreçlere mesaj gönderir; liste ödünç alınmışken yapılmaz.
        let processes = LazyCell::new(processes);
        let new: Vec<Window> = open
            .iter()
            .rev() // Windows en üsttekini önce verir, listede eskiler solda dursun.
            .filter(|hwnd| !known.contains(hwnd))
            .map(|&hwnd| {
                let (face, icon_number) = icon::of_window(hwnd, class(hwnd) == "ApplicationFrameWindow");
                let menu_name = icon::app_id(hwnd).map(|id| format!("shell:AppsFolder\\{id}"));
                let mut program = program_of(hwnd, &processes);
                // Tarayıcının ayrı profili kendi kısayolundan açılır; tarayıcı
                // sabitlenmişse penceresi onun yanında kalır.
                if let Some(own) = menu_name.as_ref().filter(|n| n.contains(".UserData.") && !self.is_pinned(&program) && is_listed(n)) {
                    program.clone_from(own);
                }
                Window { hwnd, title: title(hwnd), face, icon_number, program, menu_name }
            })
            .collect();
        let fresh: Vec<HWND> = new.iter().map(|w| w.hwnd).collect();
        // Başka sanal masaüstündeki pencere listeden düşer ama kapanmış değildir.
        let gone: Vec<String> = self.windows.borrow().iter().filter(|w| !open.contains(&w.hwnd) && !still_there(w.hwnd)).map(|w| w.program.clone()).collect();
        {
            let mut windows = self.windows.borrow_mut();
            windows.retain(|w| open.contains(&w.hwnd));
            for window in windows.iter_mut() {
                window.title = title(window.hwnd);
            }
            windows.extend(new);
        }
        self.follow_versions();
        self.lend_faces();
        self.note_closed(gone);
        // Yeni açılan pencere simgesini biraz sonra veriyor olabilir.
        let late: Vec<HWND> = self.windows.borrow().iter().filter(|w| fresh.contains(&w.hwnd) && w.face.icon.size().width == 0).map(|w| w.hwnd).collect();
        if !late.is_empty() {
            Timer::single_shot(Duration::from_secs(FACE_RETRY[0]), move || {
                with(|apps| {
                    late.iter().for_each(|hwnd| apps.reload_icon(*hwnd));
                    apps.publish();
                })
            });
        }
        self.marks.borrow_mut().retain(|hwnd, _| unsafe { IsWindow(Some(HWND(*hwnd as *mut _))) }.as_bool());
        self.arrived();
        self.publish();
        crate::with_app(|app| {
            app.tiles.windows_changed(app);
            app.preview.windows_changed(app);
            app.scenes.opened(app, &fresh);
            if !fresh.is_empty() {
                app.usage.settle(app);
            }
            crate::folders::refresh(app);
            app.tuck.sync(app);
        });
    }

    /// Simgesi okunamamış sabit uygulama, penceresi açılınca onun simgesini alır.
    fn lend_faces(&self) {
        let windows = self.windows.borrow();
        for (program, face) in self.pin_faces.borrow_mut().iter_mut().filter(|(_, face)| face.icon.size().width == 0) {
            if let Some(window) = windows.iter().find(|w| w.face.icon.size().width > 0 && same(&w.program, program)) {
                *face = window.face.clone();
            }
        }
    }

    /// Güncellenip klasör değiştiren uygulamanın kaydı da yeni yerini gösterir.
    fn follow_versions(&self) {
        let mut changed = false;
        {
            let mut windows = self.windows.borrow_mut();
            let mut pins = self.pins.borrow_mut();
            for pin in pins.iter_mut().flat_map(|p| if p.is_folder() { p.apps.iter_mut().collect::<Vec<_>>() } else { vec![p] }) {
                // Tarayıcıyla kurulmuş site uygulamasının penceresi tarayıcınındır; kaydı ona dönmesin.
                if pin.program.contains("._crx_") {
                    continue;
                }
                // Programı başka bilgiyle açan kayıt (tarayıcı profili, Discord) kısayolunda
                // kalır; dosyasına dönerse o bilgi kaybolur. Penceresi ona katılır.
                if pin.program.starts_with("shell:") {
                    for window in windows.iter_mut().filter(|w| w.menu_name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(&pin.program))) {
                        window.program = pin.program.clone();
                    }
                    continue;
                }
                let mine = |w: &&Window| same(&w.program, &pin.program);
                if let Some(window) = windows.iter().find(mine).filter(|w| !w.program.is_empty() && !w.program.eq_ignore_ascii_case(&pin.program)) {
                    pin.program = window.program.clone();
                    changed = true;
                }
            }
        }
        if changed {
            self.save();
        }
    }

    /// Bazı uygulamalar simgesini pencere açıldıktan sonra verir.
    fn reload_icon(&self, hwnd: HWND) {
        let number = icon::number(hwnd);
        if self.windows.borrow().iter().any(|w| w.hwnd == hwnd && w.icon_number == number && w.face.icon.size().width > 0) {
            return;
        }
        let (fresh, number) = icon::of_window(hwnd, class(hwnd) == "ApplicationFrameWindow");
        if fresh.icon.size().width == 0 {
            return;
        }
        if let Some(window) = self.windows.borrow_mut().iter_mut().find(|w| w.hwnd == hwnd) {
            (window.face, window.icon_number) = (fresh, number);
        }
    }

    /// Öne gelen pencerenin beklediği dikkat verilmiş olur.
    fn arrived(&self) {
        let front = foreground();
        let left = self.active.replace(front);
        // Bırakılan pencerede okunanlar da bakılmış sayılır.
        let looked: Vec<String> = self.windows.borrow().iter().filter(|w| w.hwnd == front || w.hwnd == left).map(|w| w.program.clone()).collect();
        let ours = process_of(front) == std::process::id();
        crate::with_app(|app| {
            looked.iter().for_each(|program| app.inbox.looked(program));
            // Başka programa geçildi: kısayol için beklenen tuşlar artık onundur.
            if !ours {
                app.shortcuts.record(app, None);
            }
        });
        if let Some(mark) = self.marks.borrow_mut().get_mut(&(front.0 as isize)) {
            mark.calling = false;
        }
    }

    /// Pencere dikkat istiyor. Öndeyse zaten bakılıyordur.
    fn called(&self, hwnd: HWND) {
        let hwnd = root_owner(hwnd);
        if hwnd == foreground() || !self.lists(hwnd) {
            return;
        }
        let before = std::mem::replace(&mut self.marks.borrow_mut().entry(hwnd.0 as isize).or_default().calling, true);
        if !before {
            self.publish();
            crate::with_app(|app| app.tuck.call(app));
        }
    }

    /// Uygulama bir penceresinin ilerlemesini bildirdi.
    pub fn progressed(&self, hwnd: HWND, progress: Progress) {
        let hwnd = root_owner(hwnd);
        let before = self.mark(hwnd);
        let mut mark = before;
        mark.take(progress);
        if mark != before {
            self.marks.borrow_mut().insert(hwnd.0 as isize, mark);
            if self.lists(hwnd) {
                self.publish();
            }
        }
    }

    fn lists(&self, hwnd: HWND) -> bool {
        self.windows.borrow().iter().any(|w| w.hwnd == hwnd)
    }

    fn mark(&self, hwnd: HWND) -> Mark {
        self.marks.borrow().get(&(hwnd.0 as isize)).copied().unwrap_or_default()
    }

    /// Simgenin köşesindeki bildirim sayısı.
    fn badge(&self, program: &str, name: &str) -> i32 {
        crate::with_app(|app| if app.bar.config().show_badges { app.inbox.count(program, name) } else { 0 }).unwrap_or(0)
    }

    /// Bir simgenin bardaki görünüşü.
    fn row(&self, slot: &Slot) -> Option<AppItem> {
        if !slot.hwnd.is_invalid() {
            let mark = self.mark(slot.hwnd);
            return self.windows.borrow().iter().find(|w| w.hwnd == slot.hwnd).map(|w| AppItem {
                calling: mark.calling,
                progress: mark.value,
                progress_state: mark.state as i32,
                active: w.hwnd == self.active.get(),
                badge: if w.hwnd == self.active.get() { 0 } else { self.badge(&w.program, w.menu_name.as_deref().unwrap_or_default()) },
                minimized: unsafe { IsIconic(w.hwnd) }.as_bool(),
                name: w.menu_name.clone().unwrap_or_else(|| file_name(&w.program)).into(),
                ..item(w.face.clone())
            });
        }
        let pin = self.pins.borrow().iter().find(|p| p.program == slot.program).cloned()?;
        if !pin.is_folder() {
            return Some(AppItem { closed: true, badge: self.badge(&pin.program, &pin.name), name: pin.name.into(), ..item(self.pin_face(&pin.program)) });
        }
        let open: Vec<HWND> = pin.apps.iter().flat_map(|app| self.windows_of(&app.program)).collect();
        let marks: Vec<Mark> = open.iter().map(|hwnd| self.mark(*hwnd)).collect();
        let busy = marks.iter().find(|m| m.state != 0).copied().unwrap_or_default();
        Some(AppItem {
            calling: marks.iter().any(|m| m.calling),
            progress: busy.value,
            progress_state: busy.state as i32,
            active: open.contains(&self.active.get()),
            closed: open.is_empty(),
            // Şu an bakılan uygulamanınki sayılmaz.
            badge: pin.apps.iter().filter(|app| !self.windows_of(&app.program).contains(&self.active.get())).map(|app| self.badge(&app.program, &app.name)).sum(),
            folder: true,
            name: pin.name.as_str().into(),
            ..item(self.folder_face(&pin))
        })
    }

    pub fn publish(&self) {
        if self.held.get() {
            return;
        }
        let slots = {
            let windows = self.windows.borrow();
            let open: Vec<(HWND, &str)> = windows.iter().map(|w| (w.hwnd, w.program.as_str())).collect();
            shown(&self.slots.borrow(), &open, &self.pins.borrow(), &self.order.borrow(), &self.hidden.borrow())
        };
        let mut slots = slots;
        slots.sort_by_cached_key(|slot| self.side_of(&slot.program));
        let (slots, mut rows): (Vec<Slot>, Vec<AppItem>) = slots.into_iter().filter_map(|slot| self.row(&slot).map(|row| (slot, row))).unzip();
        rows.iter_mut().enumerate().for_each(|(i, row)| row.id = i as i32);
        self.slots.replace(slots);
        self.fill(&rows);
    }

    /// Ortak listeyi barlara dağıtır.
    fn fill(&self, rows: &[AppItem]) {
        let slots = self.slots.borrow().clone();
        let views = self.views.borrow().clone();
        let side_of = |row: &AppItem| self.side_of(&slots[row.id as usize].program);
        if views.is_empty() || !self.per_screen.get() {
            self.main.show(rows.to_vec(), side_of);
            views.iter().for_each(|(_, view)| view.show(rows.to_vec(), side_of));
            return;
        }
        let screens: HashMap<isize, String> =
            slots.iter().filter(|s| !s.hwnd.is_invalid()).map(|s| (s.hwnd.0 as isize, crate::monitors::of_window(s.hwnd))).collect();
        let on = |hwnd: HWND| screens.get(&(hwnd.0 as isize)).map(String::as_str).unwrap_or_default();
        let named = |name: &str| name.trim_end_matches(crate::twins::PRETEND).to_owned();
        let taken: Vec<String> = views.iter().map(|(name, _)| named(name)).collect();
        let part = |here: &dyn Fn(HWND) -> bool| -> Vec<AppItem> {
            let picked = pick(&slots, here, |program| self.is_pinned(program));
            picked
                .into_iter()
                .map(|(i, stand_in)| {
                    let row = rows[i].clone();
                    if stand_in { AppItem { closed: true, active: false, minimized: false, progress: 0.0, progress_state: 0, ..row } } else { row }
                })
                .collect()
        };
        // Barı olmayan ekrandaki pencere asıl barda durur.
        self.main.show(part(&|hwnd| !taken.iter().any(|t| t == on(hwnd))), side_of);
        for (name, view) in &views {
            let mine = named(name);
            view.show(part(&|hwnd| on(hwnd) == mine), side_of);
        }
    }

    fn handle(&self, event: u32, hwnd: HWND) {
        let listed = self.windows.borrow().iter().any(|w| w.hwnd == hwnd);
        match event {
            EVENT_SYSTEM_FOREGROUND => {
                if listed {
                    // Liste değişmedi, yalnızca öndeki değişti.
                    self.reload_icon(hwnd);
                    self.arrived();
                    self.publish();
                } else {
                    self.reload_soon();
                }
                crate::trayhost::raise();
                crate::with_app(|app| {
                    app.usage.settle(app);
                    app.tiles.show_keyboard(app);
                    app.bar.update_fullscreen();
                    app.twins.each(|twin| twin.bar.update_fullscreen());
                    if start_in_front() {
                        crate::tuck::summon_beside(app, foreground());
                    }
                    if desktop_in_front() {
                        above_desktop(app);
                    }
                    if listed {
                        app.tuck.sync(app);
                    }
                    // Hareketli duvar kağıdı programları değişikliği haber
                    // vermez; masaüstüne dönüşte, en çok dakikada bir bakmak yeter.
                    let due = self.looked.get().is_none_or(|at| at.elapsed() > LOOK_AGAIN);
                    if due && desktop_in_front() {
                        self.looked.set(Some(Instant::now()));
                        app.appearance_changed();
                    }
                });
            }
            _ if listed || is_top_level(hwnd) => {
                // Son pencere de küçülünce masaüstü öne gelir.
                if event == EVENT_SYSTEM_MINIMIZESTART {
                    crate::with_app(above_desktop);
                }
                self.reload_soon();
            }
            _ => {}
        }
    }

    /// Sekme başlığı veya simge değişti; listeyi baştan taramaz.
    fn renamed(&self, hwnd: HWND) {
        if !self.windows.borrow().iter().any(|w| w.hwnd == hwnd) {
            return self.reload_soon();
        }
        self.reload_icon(hwnd);
        if let Some(window) = self.windows.borrow_mut().iter_mut().find(|w| w.hwnd == hwnd) {
            window.title = title(hwnd);
        }
        self.publish();
        crate::with_app(|app| app.preview.windows_changed(app));
    }
}

/// Windows'un kendi görev çubuğuna da verdiği haber: yalnızca çubukta yeri
/// olan pencereler için gelir.
pub fn shell_event(code: usize, hwnd: HWND) {
    with(|apps| match code as u32 {
        HSHELL_WINDOWCREATED | HSHELL_WINDOWDESTROYED | HSHELL_WINDOWREPLACED | HSHELL_MONITORCHANGED => apps.reload_soon(),
        HSHELL_FLASH => {
            apps.renamed(hwnd);
            apps.called(hwnd);
        }
        HSHELL_REDRAW => apps.renamed(hwnd),
        HSHELL_LANGUAGE => _ = crate::with_app(|app| app.tiles.show_keyboard(app)),
        _ => {}
    });
}

/// Her simgeye, solunda kaç açık uygulama olduğunu yazar; yeri buna göre kayar.
pub fn count_open(rows: &mut [AppItem]) {
    let mut before = 0;
    for row in rows {
        row.before = before;
        before += !row.closed as i32;
    }
}

fn edges(open: &[bool], button: f32, more: f32) -> Vec<f32> {
    let mut at = 0.0;
    let mut edges = vec![0.0];
    edges.extend(open.iter().map(|open| {
        at += button + if *open { more } else { 0.0 };
        at
    }));
    edges
}

/// `x` hangi simgenin yerinde? Tam ortasındaysa sırası, iki simgenin arasındaysa kesirlidir.
pub fn place_at(apps: &ModelRc<AppItem>, x: f32, button: f32, more: f32) -> f32 {
    let edges = edges(&apps.iter().map(|row| !row.closed).collect::<Vec<_>>(), button, more);
    let middles: Vec<f32> = edges.windows(2).map(|pair| (pair[0] + pair[1]) / 2.0).collect();
    let after = middles.iter().position(|middle| *middle > x).unwrap_or(middles.len());
    match (after.checked_sub(1).map(|i| middles[i]), middles.get(after)) {
        (Some(left), Some(right)) => (after - 1) as f32 + (x - left) / (right - left),
        (Some(_), None) => (after - 1) as f32,
        _ => 0.0,
    }
}

/// Kapalıyken de barda duran simgelerin sayısı.
pub fn pinned() -> usize {
    let mut count = 0;
    with(|apps| count = apps.pins.borrow().iter().filter(|p| p.side == 0 || !apps.open_sides.get()[p.side - 1]).count());
    count
}

/// Barda duran yan gruplar değişmiş olabilir.
pub fn set_sides(open: [bool; SIDES]) {
    with(|apps| {
        if apps.open_sides.replace(open) != open {
            apps.publish();
        }
    });
}

fn with(action: impl FnOnce(&Apps)) {
    APPS.with(|cell| {
        if let Some(apps) = cell.get() {
            action(apps);
        }
    });
}

unsafe extern "system" fn on_event(_: HWINEVENTHOOK, event: u32, hwnd: HWND, object: i32, child: i32, _: u32, _: u32) {
    if object == OBJID_WINDOW.0 && child == 0 && !hwnd.is_invalid() {
        with(|apps| apps.handle(event, hwnd));
    }
}

unsafe extern "system" fn collect(hwnd: HWND, list: LPARAM) -> BOOL {
    if belongs_on_taskbar(hwnd) {
        // reload() içindeki liste, EnumWindows dönene kadar yaşar.
        unsafe { (*(list.0 as *mut Vec<HWND>)).push(hwnd) };
    }
    true.into()
}

/// Windows'un kendi görev çubuğunun kuralları.
fn belongs_on_taskbar(hwnd: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            return false;
        }
        let style = WINDOW_EX_STYLE(GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32);
        if !style.contains(WS_EX_APPWINDOW) {
            let owned = GetWindow(hwnd, GW_OWNER).is_ok_and(|owner| !owner.is_invalid());
            if owned || style.contains(WS_EX_TOOLWINDOW) || style.contains(WS_EX_NOACTIVATE) {
                return false;
            }
        }
        // Askıdaki mağaza uygulamaları ve başka sanal masaüstündeki pencereler.
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4);
        cloaked == 0
            && !title(hwnd).is_empty()
            && !matches!(class(hwnd).as_str(), "Progman" | "WorkerW" | "Windows.UI.Core.CoreWindow")
    }
}

/// En son kullanılan önce.
pub fn by_recency() -> Vec<HWND> {
    let mut open: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&raw mut open as isize));
    }
    open
}

/// Görünmeyenler dahil bütün üst düzey pencereler.
pub fn all_windows() -> Vec<HWND> {
    unsafe extern "system" fn every(hwnd: HWND, list: LPARAM) -> BOOL {
        // Aşağıdaki liste, EnumWindows dönene kadar yaşar.
        unsafe { (*(list.0 as *mut Vec<HWND>)).push(hwnd) };
        true.into()
    }
    let mut found: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(every), LPARAM(&raw mut found as isize));
    }
    found
}

/// Verilen programın açık penceresi.
pub fn window_of(path: &str) -> Option<HWND> {
    by_recency().into_iter().find(|hwnd| icon::exe_path(*hwnd).is_some_and(|p| p.eq_ignore_ascii_case(path)))
}

fn program_of(hwnd: HWND, processes: &Processes) -> String {
    let path = icon::exe_path(hwnd).unwrap_or_default();
    // Mağaza uygulamaları dosyasından değil kimliğinden açılır.
    let packaged = class(hwnd) == "ApplicationFrameWindow" || path.to_lowercase().contains("\\windowsapps\\");
    // Tarayıcının uygulama yaptığı sitenin (Prime Video gibi) penceresi tarayıcının
    // sürecindedir; dosyasıyla tanınırsa onun yerine boş tarayıcı açılır.
    // Java gibi ortak programlarla açılanların da kısayolu varsa o geçer.
    let own = || icon::app_id(hwnd).filter(|id| (is_site_app(id) || crate::tray::is_host(&path)) && is_listed(&shell_name(id)));
    match if packaged { icon::any_id(hwnd) } else { own() } {
        Some(id) => shell_name(&id),
        None => launcher(hwnd, &path, processes).unwrap_or(path),
    }
}

/// Başlat'ta bu adla bir uygulama var mı? Bulunan bir daha sorulmaz.
fn is_listed(shell_name: &str) -> bool {
    thread_local!(static FOUND: RefCell<HashSet<String>> = RefCell::default());
    FOUND.with_borrow(|found| found.contains(shell_name))
        || crate::catalog::display_name(shell_name).is_some() && FOUND.with_borrow_mut(|found| found.insert(shell_name.to_owned()))
}

fn shell_name(id: &str) -> String {
    format!("shell:AppsFolder\\{id}")
}

/// Kimlik, tarayıcıyla kurulmuş bir site uygulamasının mı? Kimi tarayıcının
/// kendi eki, kimi mağaza paketininki gibidir. Tarayıcının kendisi ve
/// profilleri ("Chrome.UserData.Profile1") sayılmaz.
fn is_site_app(id: &str) -> bool {
    id.contains("._crx_") || id.contains('!')
}

/// Çalışan süreçler: numarası, onu başlatanın numarası ve dosya adı.
pub type Processes = HashMap<u32, (u32, String)>;

pub fn processes() -> Processes {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    let mut list = HashMap::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return list };
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let len = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(entry.szExeFile.len());
            list.insert(entry.th32ProcessID, (entry.th32ParentProcessID, String::from_utf16_lossy(&entry.szExeFile[..len])));
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    list
}

/// Steam gibi uygulamalarda pencere yardımcı bir programındır; asıl program
/// onu başlatan ve üst klasörde duran programdır.
fn launcher(hwnd: HWND, path: &str, processes: &Processes) -> Option<String> {
    let mut pid = process_of(hwnd);
    let mut found = None;
    // Zincir kısadır; numarası yeniden kullanılmış bir süreçte dönüp durmasın.
    for _ in 0..4 {
        pid = processes.get(&pid)?.0;
        let Some(parent) = icon::process_path(pid) else { break };
        if is_above(&parent, found.as_deref().unwrap_or(path)) {
            found = Some(parent);
        } else if !parent.eq_ignore_ascii_case(found.as_deref().unwrap_or(path)) {
            break;
        }
    }
    found
}

/// `parent` programı, `child` programının bir üst klasöründe mi?
fn is_above(parent: &str, child: &str) -> bool {
    let (parent, child) = (parent.to_lowercase(), child.to_lowercase());
    // Steam'in açtığı oyun onun yardımcısı değildir.
    if child.contains("\\steamapps\\common\\") {
        return false;
    }
    let folder = |path: &str| path.rfind('\\').map(|at| path[..=at].to_owned()).unwrap_or_default();
    let (above, below) = (folder(&parent), folder(&child));
    above.matches('\\').count() > 2 && below.len() > above.len() && below.starts_with(&above)
}

/// Sürüm klasörü silinmişse aynı programın en yeni sürümü.
pub fn newest(program: &str) -> String {
    let path = Path::new(program);
    let found = || {
        let (name, version) = (path.file_name()?, path.parent()?);
        if key(program) == program.to_lowercase() || path.exists() {
            return None;
        }
        let siblings = std::fs::read_dir(version.parent()?).ok()?.flatten().map(|entry| entry.path().join(name));
        siblings.filter(|p| same(&p.to_string_lossy(), program)).max_by_key(|p| p.metadata().and_then(|m| m.modified()).ok())
    };
    found().map_or_else(|| program.to_owned(), |p| p.to_string_lossy().into_owned())
}

pub fn process_of(hwnd: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

/// Pencerenin asıl uygulaması. Mağaza uygulamalarının çerçevesi ortak bir
/// süreçtedir, uygulamanın kendisi içindeki penceredir.
fn real_process(hwnd: HWND) -> Option<u32> {
    if class(hwnd) != "ApplicationFrameWindow" {
        return Some(process_of(hwnd));
    }
    let inside = unsafe { FindWindowExW(Some(hwnd), None, w!("Windows.UI.Core.CoreWindow"), PCWSTR::null()) };
    inside.ok().map(process_of)
}

/// Kapanmayan uygulamayı zorla sonlandırır. Kaydedilmemiş iş kaybolur.
pub fn kill(hwnd: HWND) {
    // Dosya Gezgini masaüstüyle aynı süreçte: onu sonlandırmak masaüstünü de götürür.
    let desktop = process_of(unsafe { GetShellWindow() });
    let Some(pid) = real_process(hwnd).filter(|pid| *pid != desktop) else {
        close(hwnd);
        return;
    };
    end(pid);
}

/// Penceresi olmayan programı bütün süreçleriyle sonlandırır.
pub fn quit(path: &str) {
    let own = [std::process::id(), process_of(unsafe { GetShellWindow() })];
    for pid in processes().into_keys().filter(|pid| !own.contains(pid)) {
        if icon::process_path(pid).is_some_and(|p| p.eq_ignore_ascii_case(path)) {
            end(pid);
        }
    }
}

fn end(pid: u32) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess};
    let result = unsafe {
        OpenProcess(PROCESS_TERMINATE, false, pid).and_then(|process| {
            let result = TerminateProcess(process, 1);
            let _ = CloseHandle(process);
            result
        })
    };
    if let Err(e) = result {
        crate::log(&format!("uygulama sonlandırılamadı: {e}"));
    }
}

/// Pencereyi küçültür, büyütür ya da geri getirir. Windows'un çubuğu gibi önce
/// pencerenin kendi komutunu yollar: yönetici olarak açılmış pencere başka yolu
/// kabul etmez. Kutusu açık olduğu için kapalı duran pencere ise komutu dinlemez.
pub fn show(hwnd: HWND, how: SHOW_WINDOW_CMD) {
    let command = match how {
        SW_MINIMIZE => SC_MINIMIZE,
        SW_MAXIMIZE => SC_MAXIMIZE,
        _ => SC_RESTORE,
    };
    unsafe {
        if IsWindowEnabled(hwnd).as_bool() && PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(command as usize), LPARAM(0)).is_ok() {
            return;
        }
        if !ShowWindowAsync(hwnd, how).as_bool() {
            crate::log(&format!("pencere değiştirilemedi: {}", windows::core::Error::from_thread()));
        }
    }
}

fn is_top_level(hwnd: HWND) -> bool {
    unsafe { GetAncestor(hwnd, GA_ROOT) == hwnd }
}

/// Öndeki pencere bir iletişim kutusuysa onu açan ana pencere.
pub fn foreground() -> HWND {
    root_owner(unsafe { GetForegroundWindow() })
}

fn root_owner(hwnd: HWND) -> HWND {
    unsafe { GetAncestor(hwnd, GA_ROOTOWNER) }
}

/// Barlar masaüstünün altında kalmasın.
pub fn above_desktop(app: &crate::App) {
    app.bar.stay_above_desktop();
    app.twins.each(|twin| twin.bar.stay_above_desktop());
}

/// Masaüstü bu pencerenin önünde mi?
pub fn desktop_above(hwnd: HWND) -> bool {
    let mut at = hwnd;
    while let Ok(above) = unsafe { GetWindow(at, GW_HWNDPREV) } {
        if unsafe { IsWindowVisible(above) }.as_bool() && matches!(class(above).as_str(), "Progman" | "WorkerW") {
            return true;
        }
        at = above;
    }
    false
}

pub fn desktop_in_front() -> bool {
    matches!(class(foreground()).as_str(), "Progman" | "WorkerW")
}

/// Windows'un kendi Başlat'ı ya da araması mı açık?
pub fn start_in_front() -> bool {
    class(foreground()) == "Windows.UI.Core.CoreWindow"
        && icon::exe_path(foreground()).is_some_and(|path| {
            let file = file_name(&path.to_lowercase());
            ["startmenuexperiencehost", "searchhost"].contains(&file.trim_end_matches(".exe"))
        })
}

/// Ekranı kaplayan en üstteki pencere. Masaüstünün sağ tık menüsü ve Alt+Tab
/// da öne geçer ama uygulama değildir, onlar sayılmaz.
pub fn covering(screen: crate::geometry::Rect) -> Option<HWND> {
    let covers = |hwnd: &HWND| {
        let mut r = RECT::default();
        let known = unsafe { !IsIconic(*hwnd).as_bool() && GetWindowRect(*hwnd, &mut r).is_ok() };
        known && r.left <= screen.left && r.top <= screen.top && r.right >= screen.right && r.bottom >= screen.bottom
    };
    // Barda listelenmeyen bir pencere de ekranı kaplıyor olabilir.
    let front = foreground();
    std::iter::once(front).filter(|hwnd| !is_shell_surface(&class(*hwnd))).chain(by_recency()).find(covers)
}

/// Masaüstü ya da Windows'un onun üstünde açtığı menü ve geçiş ekranı.
fn is_shell_surface(class: &str) -> bool {
    matches!(class, "Progman" | "WorkerW") || class.starts_with("XamlExplorerHostIslandWindow")
}

/// Pencere yalnızca büyütülmüş mü? Oyunlar ve tarayıcının tam ekranı
/// çerçevesini bırakır, onlar tam ekrandır.
pub fn is_maximized(hwnd: HWND) -> bool {
    unsafe { IsZoomed(hwnd).as_bool() && WINDOW_STYLE(GetWindowLongPtrW(hwnd, GWL_STYLE) as u32).contains(WS_THICKFRAME) }
}

/// Öndeki pencere mi, büyütülmekle kalmayıp ekranı gerçekten mi kaplıyor?
pub fn is_full_front(hwnd: HWND) -> bool {
    hwnd == foreground() && !is_maximized(hwnd)
}

fn title(hwnd: HWND) -> SharedString {
    let mut buffer = [0u16; 256];
    let len = unsafe { GetWindowTextW(hwnd, &mut buffer) } as usize;
    String::from_utf16_lossy(&buffer[..len]).into()
}

fn class(hwnd: HWND) -> String {
    let mut buffer = [0u16; 128];
    let len = unsafe { GetClassNameW(hwnd, &mut buffer) } as usize;
    String::from_utf16_lossy(&buffer[..len])
}

/// Pencereye kapanmasını söyler; kaydedilmemiş iş varsa uygulama sorar.
/// SC_CLOSE değil: yeni Windows sürümü onu başka süreçten gelince sessizce yutuyor.
/// Mesaj gönderilemediyse `false`.
pub fn close(hwnd: HWND) -> bool {
    let sent = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    if let Err(e) = &sent {
        crate::log(&format!("pencere kapatılamadı: {e}"));
    }
    sent.is_ok()
}

fn file_name(program: &str) -> String {
    Path::new(program).file_stem().unwrap_or_default().to_string_lossy().into_owned()
}

pub fn item(face: Face) -> AppItem {
    AppItem { icon: face.icon, mirror: face.mirror, glow: face.glow, ..Default::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_that_moved_to_a_new_version_keeps_its_icon() {
        let dir = std::env::temp_dir().join(format!("solis-simge-{}", std::process::id()));
        let new = dir.join("app-1.0.2");
        std::fs::create_dir_all(&new).unwrap();
        let windows = std::env::var("windir").unwrap();
        std::fs::copy(Path::new(&windows).join("System32\\cmd.exe"), new.join("deneme.exe")).unwrap();
        let (send, receive) = std::sync::mpsc::channel();
        let old = dir.join("app-1.0.1\\deneme.exe").to_string_lossy().into_owned();
        crate::catalog::icons(vec![old], move |_, pixels| _ = send.send(pixels.is_some()));
        let found = receive.recv_timeout(Duration::from_secs(20));
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(found, Ok(true));
    }

    #[test]
    fn every_bar_counts_the_open_apps_before_each_icon() {
        let app = |closed| AppItem { closed, ..Default::default() };
        let view = View::new();
        view.show(vec![app(false), app(false), app(true), app(false)], |_| 0);
        assert_eq!(view.model.iter().map(|row| row.before).collect::<Vec<_>>(), [0, 1, 2, 2]);
    }

    #[test]
    fn open_apps_are_wider_and_places_follow() {
        let app = |closed| AppItem { closed, ..Default::default() };
        let mut rows = [app(true), app(false), app(false), app(true)];
        count_open(&mut rows);
        assert_eq!(rows.each_ref().map(|r| r.before), [0, 0, 1, 2]);
        assert_eq!(edges(&[false, true, true, false], 42.0, 10.0), [0.0, 42.0, 94.0, 146.0, 188.0]);
        let rows = ModelRc::new(VecModel::from(rows.to_vec()));
        // Ortalar 21, 68, 120, 167.
        for (x, place) in [(-5.0, 0.0), (21.0, 0.0), (68.0, 1.0), (94.0, 1.5), (120.0, 2.0), (500.0, 3.0)] {
            assert_eq!(place_at(&rows, x, 42.0, 10.0), place, "{x}");
        }
        assert_eq!(place_at(&ModelRc::default(), 9.0, 42.0, 10.0), 0.0);
    }

    #[test]
    fn the_desktop_and_its_menu_are_not_apps() {
        for class in ["Progman", "WorkerW", "XamlExplorerHostIslandWindow", "XamlExplorerHostIslandWindow_WASDK"] {
            assert!(is_shell_surface(class), "{class}");
        }
        // Dosya Gezgini'nin F11 tam ekranı ve oyunlar uygulamadır.
        for class in ["CabinetWClass", "UnrealWindow", "Chrome_WidgetWin_1", ""] {
            assert!(!is_shell_surface(class), "{class}");
        }
    }

    #[test]
    fn progress_follows_what_the_app_says() {
        let mut mark = Mark::default();
        mark.take(Progress::Value(0.25));
        assert_eq!((mark.state, mark.value), (2, 0.25));
        mark.take(Progress::State(4));
        mark.take(Progress::Value(0.5));
        assert_eq!((mark.state, mark.value), (4, 0.5));
        mark.take(Progress::State(0));
        assert_eq!(mark, Mark::default());
    }

    #[test]
    #[ignore = "ölçüm"]
    fn how_long_the_list_takes() {
        let clock = |what: &str, work: &dyn Fn()| {
            work();
            let start = Instant::now();
            (0..20).for_each(|_| work());
            println!("{what}: {:?}", start.elapsed() / 20);
        };
        let open = by_recency();
        println!("{} pencere", open.len());
        clock("pencereleri tara", &|| _ = by_recency());
        clock("öndeki", &|| _ = foreground());
        clock("başlıklar", &|| open.iter().for_each(|h| _ = title(*h)));
        for hwnd in &open {
            let store = class(*hwnd) == "ApplicationFrameWindow";
            println!("{}", class(*hwnd));
            clock("  simge", &|| _ = icon::of_window(*hwnd, store));
            clock("  simge numarası", &|| _ = icon::number(*hwnd));
            clock("  program", &|| _ = program_of(*hwnd, &processes()));
        }
    }

    #[test]
    fn helpers_belong_to_the_program_above_them() {
        assert!(is_above("C:\\Apps\\Steam\\steam.exe", "C:\\Apps\\Steam\\bin\\cef\\helper.exe"));
        assert!(!is_above("C:\\Apps\\Steam\\steam.exe", "C:\\Apps\\Steam\\steamapps\\common\\Oyun\\oyun.exe"));
        assert!(!is_above("C:\\Windows\\explorer.exe", "C:\\Windows\\System32\\notepad.exe"));
        assert!(!is_above("C:\\Apps\\Other\\a.exe", "C:\\Apps\\Steam\\b.exe"));
        assert!(!is_above("C:\\Apps\\Steam\\a.exe", "C:\\Apps\\Steam\\b.exe"));
    }

    #[test]
    fn a_site_installed_with_the_browser_is_not_the_browser() {
        assert!(is_site_app("Chrome._crx_fmgjjmmmlfnkbppnc"));
        assert!(is_site_app("Chrome.UserData.Profile1._crx_fmgjjmmmlfnkbppnc"));
        assert!(is_site_app("www.primevideo.com-5F8F3B1C_3q5xc9v6xhjnp!App"));
        for browser in ["MSEdge", "MSEdge.UserData.Profile1", "Chrome", "Chrome.UserData.Default"] {
            assert!(!is_site_app(browser), "{browser}");
        }
    }

    fn hwnd(n: usize) -> HWND {
        HWND(n as *mut _)
    }

    fn pin(program: &str) -> Pin {
        Pin::app(program, program)
    }

    /// "a1 b c2": a'nın 1 numaralı penceresi, sabitlenmiş b, c'nin 2 numarası.
    fn text(slots: &[Slot]) -> String {
        let one = |s: &Slot| if s.hwnd.is_invalid() { s.program.clone() } else { format!("{}{}", s.program, s.hwnd.0 as usize) };
        slots.iter().map(one).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn hidden_apps_stay_off_the_bar_even_when_pinned_or_open() {
        let hwnd = |n: isize| HWND(n as *mut _);
        let open = [(hwnd(1), "a"), (hwnd(2), "raycast"), (hwnd(3), "b")];
        let pins = [Pin::app("R", "raycast")];
        let programs = |slots: &[Slot]| slots.iter().map(|s| s.program.clone()).collect::<Vec<_>>();
        let before = shown(&[], &open, &pins, &[], &[]);
        assert!(programs(&before).contains(&"raycast".to_owned()));
        let after = shown(&before, &open, &pins, &[], &[Pin::app("R", "RAYCAST")]);
        assert_eq!(programs(&after), ["a", "b"]);
        let saved = toml::to_string(&Pins { hidden: vec![Pin::app("R", "raycast")], ..Default::default() }).unwrap();
        assert_eq!(toml::from_str::<Pins>(&saved).unwrap().hidden, [Pin::app("R", "raycast")]);
    }

    #[test]
    fn pinned_apps_keep_their_place_and_swallow_their_windows() {
        let open = [(hwnd(1), "a"), (hwnd(2), "b"), (hwnd(3), "a")];
        let pins = [pin("b"), pin("z")];
        let first = arrange(&[], &open, &pins, &[]);
        assert_eq!(text(&first), "b2 z a1 a3");
        // Sabitlenmiş uygulamanın penceresi kapanınca yerinde simgesi kalır, açılınca geri gelir.
        let closed = arrange(&first, &open[2..], &pins, &[]);
        assert_eq!(text(&closed), "b z a3");
        let again = arrange(&closed, &[(hwnd(3), "a"), (hwnd(9), "b"), (hwnd(10), "z"), (hwnd(11), "z")], &pins, &[]);
        assert_eq!(text(&again), "b9 z10 z11 a3");
        assert_eq!(text(&arrange(&[], &open, &[], &[])), "a1 a3 b2");
    }

    #[test]
    fn the_users_order_survives_everything() {
        let open = [(hwnd(1), "a"), (hwnd(2), "b"), (hwnd(3), "c")];
        // Kullanıcı c'yi başa çekmiş: yeni pencere sırayı bozmaz.
        let mine: Vec<Slot> = [(3, "c"), (1, "a"), (2, "b")].map(|(n, p)| Slot { hwnd: hwnd(n), program: p.into() }).to_vec();
        let more = [open[0], open[1], open[2], (hwnd(4), "d"), (hwnd(5), "a")];
        assert_eq!(text(&arrange(&mine, &more, &[], &[])), "c3 a1 a5 b2 d4");
        // Kapatılıp yeniden açılan pencere ve yeniden başlayan bar da.
        let order: Vec<String> = ["c", "a", "b"].map(String::from).to_vec();
        assert_eq!(text(&arrange(&mine[1..], &[open[0], open[1], (hwnd(8), "c")], &[], &order)), "c8 a1 b2");
        assert_eq!(text(&arrange(&[], &more, &[pin("b")], &order)), "c3 a1 a5 b2 d4");
        let kept = merge_order(&["x", "c", "y", "a"].map(String::from), ["a", "c", "a"].map(String::from).into_iter());
        assert_eq!(kept, ["x", "a", "c", "y"]);
    }

    #[test]
    fn closed_programs_are_newest_first_once_each() {
        let mut closed = Vec::new();
        let shut = |program: &str| Closed { program: program.into(), name: program.into(), at: SystemTime::now() };
        for program in ["a", "b", "A"] {
            remember(&mut closed, shut(program));
        }
        assert_eq!(closed.iter().map(|c| c.program.as_str()).collect::<Vec<_>>(), ["A", "b"]);
        for n in 0..20 {
            remember(&mut closed, shut(&n.to_string()));
        }
        assert_eq!((closed.len(), closed[0].program.as_str()), (CLOSED_KEPT, "19"));
    }

    #[test]
    fn windows_of_a_folder_stay_inside_it() {
        let folder = Pin { name: "Oyunlar".into(), program: "folder:1".into(), side: 0, apps: vec![pin("a"), pin("c")] };
        let open = [(hwnd(1), "a"), (hwnd(2), "b")];
        let slots = arrange(&[], &open, &[pin("z"), folder.clone()], &[]);
        assert_eq!(text(&slots), "z folder:1 b2");
        let saved = toml::to_string(&Pins { order: vec!["b".into()], apps: vec![pin("z"), folder.clone()], hidden: Vec::new(), tray: Vec::new() }).unwrap();
        let read: Pins = toml::from_str(&saved).unwrap();
        assert_eq!((read.order, read.apps), (vec!["b".to_owned()], vec![pin("z"), folder]));
        // Önceki sürümün dosyası.
        let old: Pins = toml::from_str("[[apps]]\nname = \"A\"\nprogram = \"a\"\n").unwrap();
        assert_eq!(old.apps.len(), 1);
    }

    #[test]
    fn a_new_version_is_still_the_same_program() {
        assert!(same("C:\\D\\app-1.0.9275\\Discord.exe", "c:\\d\\app-1.0.9300\\discord.exe"));
        assert!(!same("C:\\D\\app-1.0\\a.exe", "C:\\D\\app-1.0\\b.exe"));
        assert!(!same("C:\\D\\app-data\\a.exe", "C:\\D\\app-1.0\\a.exe"));
    }

    #[test]
    fn each_screen_gets_its_own_windows_and_keeps_the_pins() {
        let slot = |hwnd: usize, program: &str| Slot { hwnd: HWND(hwnd as *mut _), program: program.to_owned() };
        let slots = [slot(1, "a"), slot(2, "b"), slot(0, "c"), slot(3, "a")];
        let pinned = |p: &str| p == "a" || p == "c";
        // 2 numaralı pencere bu ekranda: ötekilerden yalnızca sabitler, birer kez.
        let here = pick(&slots, |h| h.0 as usize == 2, pinned);
        assert_eq!(here, [(0, true), (1, false), (2, false)]);
        let there = pick(&slots, |h| h.0 as usize != 2, pinned);
        assert_eq!(there, [(0, false), (2, false), (3, false)]);
    }
}
