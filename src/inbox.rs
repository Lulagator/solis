//! Bildirimler: bilgisayarın ve postanın bildirimleri tek listede.
//! Windows'unkiler kendi bildirim listesinden okunur, yalnızca bellekte durur.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

use slint::{Image, ModelRc, VecModel};
use windows::UI::Notifications::Management::{UserNotificationListener, UserNotificationListenerAccessStatus};
use windows::UI::Notifications::{KnownNotificationBindings, NotificationKinds, UserNotification};
use windows::Win32::System::Com::{CLSCTX_LOCAL_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::core::{GUID, HRESULT, IUnknown, PCWSTR, PWSTR, Result, interface, w};

use crate::calendar::Date;
use crate::config::NewsPlace;
use crate::lang::tr;
use crate::notice::News;
use crate::widgets::{Card, Kind};
use crate::{App, CardState, Flash, NoticeRow, catalog, on_app};

#[derive(Clone, Debug, Default, PartialEq)]
struct Toast {
    id: u32,
    app: String,
    /// Uygulamayı açan ad.
    aumid: String,
    /// Bardaki simgesini bulmaya yarayan ad (`catalog::program_of`).
    program: String,
    title: String,
    text: String,
    time: i64,
}

/// Listedeki bir satırın nereden geldiği.
#[derive(Clone, Debug, PartialEq)]
enum Source {
    Computer(u32, String),
    Mail(u32),
}

impl Source {
    fn filter(&self) -> usize {
        match self {
            Self::Computer(..) => 1,
            Self::Mail(_) => 2,
        }
    }
}

struct Item {
    source: Source,
    row: NoticeRow,
    time: i64,
}

#[derive(Default)]
pub struct Inbox {
    toasts: RefCell<Vec<Toast>>,
    /// En son görülen bildirimin zamanı ve numarası; ilk okumadan önce yok.
    newest: Cell<Option<(i64, u32)>>,
    rows: RefCell<Vec<Source>>,
    filter: Cell<usize>,
    watching: Cell<bool>,
    refused: Cell<bool>,
    quiet: Cell<bool>,
    /// Dinlemeye başlanan an; öncekiler simgelerde sayılmaz.
    since: Cell<i64>,
    /// Kullanıcının programa en son baktığı an.
    seen: RefCell<Vec<(String, i64)>>,
}

/// 1601'den beri 100 ns → 1970'ten beri saniye.
fn seconds(ticks: i64) -> i64 {
    ticks / 10_000_000 - 11_644_473_600
}

fn toast(of: &UserNotification) -> Result<Toast> {
    let texts = of.Notification()?.Visual()?.GetBinding(&KnownNotificationBindings::ToastGeneric()?)?.GetTextElements()?;
    let mut texts = texts.into_iter().filter_map(|t| t.Text().ok()).map(|t| t.to_string_lossy()).filter(|t| !t.trim().is_empty());
    let title = texts.next().unwrap_or_default();
    let info = of.AppInfo()?;
    let aumid = info.AppUserModelId().map(|a| a.to_string_lossy()).unwrap_or_default();
    Ok(Toast {
        id: of.Id()?,
        app: info.DisplayInfo()?.DisplayName()?.to_string_lossy(),
        program: program(&aumid),
        aumid,
        title,
        text: texts.collect::<Vec<_>>().join(" "),
        time: seconds(of.CreationTime()?.universal_time),
    })
}

/// Her okumada kabuğa yeniden sorulmaz.
fn program(aumid: &str) -> String {
    static KNOWN: std::sync::Mutex<BTreeMap<String, String>> = std::sync::Mutex::new(BTreeMap::new());
    if aumid.is_empty() {
        return String::new();
    }
    KNOWN.lock().unwrap_or_else(|e| e.into_inner()).entry(aumid.to_owned()).or_insert_with(|| catalog::program_of(aumid)).clone()
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_secs() as i64)
}

/// `None`: Windows izin vermiyor.
fn read() -> Result<Option<Vec<Toast>>> {
    // Deneme kopyası kullanıcının gerçek bildirimlerine bakmaz.
    if crate::autostart::testing() {
        return Ok(Some(Vec::new()));
    }
    let listener = UserNotificationListener::Current()?;
    if listener.GetAccessStatus()? != UserNotificationListenerAccessStatus::Allowed {
        return Ok(None);
    }
    let all = listener.GetNotificationsAsync(NotificationKinds::Toast)?.join()?;
    let mut all: Vec<Toast> = all.into_iter().filter_map(|n| toast(&n).ok()).collect();
    all.sort_by_key(|t| std::cmp::Reverse(t.time));
    Ok(Some(all))
}

/// O andan beri gelip hâlâ bekleyen bildirimlerin uygulamaları.
pub fn since(at: i64) -> Vec<String> {
    read().ok().flatten().unwrap_or_default().into_iter().filter(|t| t.time >= at).map(|t| t.app).collect()
}

fn refresh() {
    let on = quiet().unwrap_or_default();
    match read() {
        Ok(found) => on_app(move |app| {
            let inbox = &app.inbox;
            inbox.quiet.set(on);
            inbox.refused.set(found.is_none());
            // İzin yeni verildiyse birikmiş bildirimler yeni gelmiş sayılmaz.
            match &found {
                Some(found) => inbox.tell(app, found),
                None => inbox.newest.set(None),
            }
            let found = found.unwrap_or_default();
            if *inbox.toasts.borrow() != found {
                inbox.toasts.replace(found);
                app.apps.publish();
            }
            inbox.show(app);
        }),
        Err(e) => crate::log(&format!("bildirimler okunamadı: {e}")),
    }
}

/// Windows'un rahatsız etme ayarı. Belgelenmemiş; çalışmazsa ayar sayfası açılır.
#[interface("6bff4732-81ec-4ffb-ae67-b6c1bc29631f")]
unsafe trait IQuietHours: IUnknown {
    fn profile(&self, name: *mut PWSTR) -> HRESULT;
    fn set_profile(&self, name: PCWSTR) -> HRESULT;
}

const QUIET_HOURS: GUID = GUID::from_u128(0xf53321fa_34f8_4b7f_b9a3_361877cb94cf);
const EVERYTHING: &str = "Microsoft.QuietHoursProfile.Unrestricted";

pub fn quiet() -> Result<bool> {
    unsafe {
        let hours: IQuietHours = CoCreateInstance(&QUIET_HOURS, None, CLSCTX_LOCAL_SERVER)?;
        let mut name = PWSTR::null();
        hours.profile(&mut name).ok()?;
        let on = name.to_string().is_ok_and(|name| name != EVERYTHING);
        CoTaskMemFree(Some(name.0.cast()));
        Ok(on)
    }
}

pub fn set_quiet(on: bool) -> Result<()> {
    unsafe {
        let hours: IQuietHours = CoCreateInstance(&QUIET_HOURS, None, CLSCTX_LOCAL_SERVER)?;
        hours.set_profile(if on { w!("Microsoft.QuietHoursProfile.PriorityOnly") } else { w!("Microsoft.QuietHoursProfile.Unrestricted") }).ok()
    }
}

impl Inbox {
    /// Widget ya da ada bardayken veya kart açıkken dinler. Bir kez başlayınca sürer;
    /// Windows yalnızca liste değişince haber verir.
    pub fn sync(&self, app: &App) {
        let config = app.bar.config();
        let told = config.show_badges || config.show_news && (config.news_place != NewsPlace::Bar || app.board.shows(Kind::Island));
        if !(told || app.board.shows(Kind::Notifications) || app.island.visible_cards(app).contains(&Card::Inbox)) {
            return;
        }
        if self.since.get() == 0 {
            self.since.set(now());
        }
        if !self.watching.replace(true)
            && let Some(dir) = std::env::var_os("LOCALAPPDATA").map(|d| std::path::PathBuf::from(d).join("Microsoft\\Windows\\Notifications"))
        {
            crate::watch::directory(&dir, |name| name.eq_ignore_ascii_case("wpndatabase.db-wal"), || {
                // Aynı bildirimin birkaç yazışı tek okumada toplanır.
                std::thread::sleep(std::time::Duration::from_millis(250));
                catalog::worker(refresh);
            });
        }
        catalog::worker(refresh);
    }

    pub fn is_quiet(&self) -> bool {
        self.quiet.get()
    }

    /// Yeni gelen bildirim adada bir an görünür.
    fn tell(&self, app: &App, found: &[Toast]) {
        let before = self.newest.get();
        self.newest.set(found.iter().map(|t| (t.time, t.id)).chain(before).max().or(Some((0, 0))));
        // Açılıştan önce gelenler haber verilmez, rahatsız etme açıkken hiçbiri.
        let Some(toast) = fresh(before, found).filter(|_| !self.quiet.get() && app.bar.config().show_news) else { return };
        if let Some(code) = crate::codes::find(&format!("{}\n{}", toast.title, toast.text)) {
            return tell_code(app, code, &toast.app, hue(&toast.app));
        }
        let title = if toast.title.is_empty() { &toast.app } else { &toast.title };
        let text = if toast.text.is_empty() && !toast.title.is_empty() { &toast.app } else { &toast.text };
        let flash = Flash { glyph: "\u{E7F4}".into(), title: crate::matching::one_line(title).into(), text: crate::matching::one_line(text).into(), hue: hue(&toast.app), ..Default::default() };
        let (id, program) = (toast.id, (!toast.aumid.is_empty()).then(|| format!("shell:AppsFolder\\{}", toast.aumid)));
        let opens = program.clone();
        if app.bar.config().news_place != NewsPlace::Bar {
            // Üstte kimden geldiği, altında yazısı.
            let (name, detail) = if flash.text.is_empty() { (flash.title, String::new()) } else { (flash.text, flash.title.into()) };
            let open: crate::notice::Action = Box::new(move |app| app.inbox.open(app, id, opens));
            let news = News { glyph: "\u{E7F4}", program, name: name.into(), detail, hue: flash.hue, action: Some((tr("Aç"), open)), ..Default::default() };
            return app.notice.show(app, news);
        }
        app.live.news(app, flash, program, Some(Box::new(move |app| app.inbox.open(app, id, opens))));
    }

    fn open(&self, app: &App, id: u32, program: Option<String>) {
        self.remove(vec![id]);
        self.show(app);
        if let Some(program) = program {
            crate::search::open(&program, false);
        }
    }

    /// Kullanıcı bu programa şu an bakıyor.
    pub fn looked(&self, program: &str) {
        let mut seen = self.seen.borrow_mut();
        match seen.iter_mut().find(|(p, _)| crate::apps::same(p, program)) {
            Some((_, at)) => *at = now(),
            None => seen.push((program.to_owned(), now())),
        }
    }

    /// Programın bakılmamış bildirimleri. `name`: Başlat'taki adı.
    pub fn count(&self, program: &str, name: &str) -> i32 {
        let since = self.seen.borrow().iter().find(|(p, _)| crate::apps::same(p, program)).map_or(self.since.get(), |(_, at)| *at);
        waiting(&self.toasts.borrow(), program, name, since)
    }

    fn items(&self, app: &App) -> Vec<Item> {
        let mut items = Vec::new();
        for toast in self.toasts.borrow().iter() {
            let program = format!("shell:AppsFolder\\{}", toast.aumid);
            items.push(Item {
                row: NoticeRow {
                    icon: if toast.aumid.is_empty() { Image::default() } else { app.cards.icon(&program) },
                    glyph: "\u{E7F4}".into(),
                    app: toast.app.as_str().into(),
                    title: toast.title.as_str().into(),
                    text: toast.text.as_str().into(),
                    hue: hue(&toast.app),
                    ..Default::default()
                },
                source: Source::Computer(toast.id, toast.aumid.clone()),
                time: toast.time,
            });
        }
        for mail in app.mail.mails().into_iter().filter(|m| !m.seen && !m.cleared) {
            items.push(Item {
                row: NoticeRow { glyph: "\u{E715}".into(), app: tr("Posta").into(), title: mail.name.into(), text: mail.subject.into(), hue: 215.0, ..Default::default() },
                source: Source::Mail(mail.uid),
                time: mail.time,
            });
        }
        items.sort_by_key(|i| std::cmp::Reverse(i.time));
        for item in &mut items {
            item.row.time = crate::calendar::when(item.time).into();
        }
        items
    }

    pub fn show(&self, app: &App) {
        let visible = app.island.visible_cards(app).contains(&Card::Inbox);
        if app.board.shows(Kind::Notifications) {
            let count = self.toasts.borrow().len() + app.mail.mails().iter().filter(|m| !m.seen && !m.cleared).count();
            app.tiles.show_inbox(count);
        }
        if visible {
            app.cards.refresh_only(app, &[Card::Inbox]);
        }
    }

    pub fn card(&self, app: &App) -> CardState {
        let items = self.items(app);
        let count = items.len();
        let filter = self.filter.get();
        let shown: Vec<Item> = items.into_iter().filter(|i| filter == 0 || i.source.filter() == filter).collect();
        self.rows.replace(shown.iter().map(|i| i.source.clone()).collect());
        app.island.show_inbox(ModelRc::new(VecModel::from(shown.into_iter().map(|i| i.row).collect::<Vec<_>>())), filter, self.quiet.get());
        CardState {
            title: Date::today().format("d MMMM dddd").into(),
            sub: if count == 0 { String::new() } else { trf!("{} bildirim", count) }.into(),
            note: if self.refused.get() { tr("Windows bildirimlerini okuma izni kapalı") } else { "" }.into(),
            value: -1.0,
            ..Default::default()
        }
    }

    pub fn choose(&self, app: &App, row: usize) {
        let Some(source) = self.rows.borrow().get(row).cloned() else { return };
        match source {
            Source::Computer(id, aumid) => {
                self.remove(vec![id]);
                app.island.close();
                if !aumid.is_empty() {
                    crate::search::open(&format!("shell:AppsFolder\\{aumid}"), false);
                }
            }
            Source::Mail(uid) => {
                app.island.switch_card(app, Card::Mail);
                app.mail.read(app, uid);
            }
        }
    }

    fn remove(&self, ids: Vec<u32>) {
        self.toasts.borrow_mut().retain(|t| !ids.contains(&t.id));
        catalog::worker(move || {
            if let Ok(listener) = UserNotificationListener::Current() {
                for id in ids {
                    let _ = listener.RemoveNotification(id);
                }
            }
        });
    }

    fn dismiss(&self, app: &App, source: Source) {
        match source {
            Source::Computer(id, _) => self.remove(vec![id]),
            // Silinen bildirim, okunmuş posta değildir; kutuda okunmamış durur.
            Source::Mail(uid) => app.mail.clear(app, &[uid]),
        }
    }

    pub fn act(&self, app: &App, which: usize) {
        match which {
            0..3 => self.filter.set(which),
            // Yalnızca listede görünenler.
            10 => {
                let rows = self.rows.take();
                self.remove(rows.iter().filter_map(|s| if let Source::Computer(id, _) = s { Some(*id) } else { None }).collect());
                let mails: Vec<u32> = rows.iter().filter_map(|s| if let Source::Mail(uid) = s { Some(*uid) } else { None }).collect();
                app.mail.clear(app, &mails);
            }
            11 => {
                let on = !self.quiet.get();
                catalog::worker(move || {
                    let done = set_quiet(on).and_then(|()| quiet());
                    on_app(move |app| match done {
                        Ok(on) => {
                            app.inbox.quiet.set(on);
                            app.inbox.show(app);
                        }
                        Err(e) => {
                            crate::log(&format!("rahatsız etme değiştirilemedi: {e}"));
                            crate::search::open("ms-settings:notifications", false);
                        }
                    });
                });
            }
            12 => return crate::search::open("ms-settings:notifications", false),
            13 => return app.island.switch_card(app, Card::Mail),
            14 => return crate::search::open("ms-settings:privacy-notifications", false),
            row => {
                let source = self.rows.borrow().get(row.wrapping_sub(100)).cloned();
                if let Some(source) = source {
                    self.dismiss(app, source);
                }
            }
        }
        self.show(app);
    }
}

fn waiting(toasts: &[Toast], program: &str, name: &str, since: i64) -> i32 {
    let its = |t: &&Toast| t.time > since && (!program.is_empty() && crate::apps::same(&t.program, program) || !name.is_empty() && t.app.eq_ignore_ascii_case(name));
    toasts.iter().filter(its).count() as i32
}

/// Giriş kodu: büyük yazılır, tıklayınca panoya gider. Win+V geçmişine girmez.
pub fn tell_code(app: &App, code: String, from: &str, hue: f32) {
    const SHOWN: std::time::Duration = std::time::Duration::from_secs(20);
    // 482913 yerine 482 913 daha kolay okunur.
    let shown = if code.len() == 6 { format!("{} {}", &code[..3], &code[3..]) } else { code.clone() };
    let from = crate::matching::one_line(from);
    let flash = Flash { glyph: "\u{E8D7}".into(), title: shown.as_str().into(), text: trf!("{} · tıkla, kopyala", from).into(), hue, ..Default::default() };
    let copy = |code: String| -> crate::notice::Action {
        Box::new(move |app| match crate::clipboard::set_secret(&code) {
            Ok(()) => app.notice.show(app, News { glyph: "\u{E8D7}", name: tr("Kod kopyalandı").into(), hue: 150.0, ..Default::default() }),
            Err(e) => crate::log(&format!("kod kopyalanamadı: {e}")),
        })
    };
    if app.live.hold(app, flash, Some(copy(code.clone())), SHOWN) {
        return;
    }
    app.notice.show(app, News { glyph: "\u{E8D7}", name: shown, detail: from, hue, action: Some((tr("Kopyala"), copy(code))), ..Default::default() });
}

/// Son görülenden sonra gelenlerin en yenisi.
fn fresh(before: Option<(i64, u32)>, found: &[Toast]) -> Option<&Toast> {
    let before = before?;
    found.iter().filter(|t| (t.time, t.id) > before).max_by_key(|t| (t.time, t.id))
}

/// Uygulamanın adından hep aynı çıkan bir renk.
fn hue(name: &str) -> f32 {
    (name.bytes().fold(7u32, |all, b| all.wrapping_mul(31).wrapping_add(b as u32)) % 360) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_time_is_converted() {
        assert_eq!(seconds(116_444_736_000_000_000), 0);
        assert!((0.0..360.0).contains(&hue("Uygulama")));
        assert_eq!(hue("a"), hue("a"));
    }

    #[test]
    fn a_program_counts_only_its_own_unseen_notifications() {
        let toast = |app: &str, program: &str, time| Toast { app: app.into(), program: program.into(), time, ..Default::default() };
        let all = [toast("Discord", r"C:\D\app-1.0.1\Discord.exe", 5), toast("Discord", r"C:\D\app-1.0.1\Discord.exe", 9), toast("Posta", "", 9)];
        assert_eq!(waiting(&all, r"C:\D\app-1.0.2\Discord.exe", "", 0), 2);
        assert_eq!(waiting(&all, r"C:\D\app-1.0.2\Discord.exe", "", 5), 1);
        assert_eq!(waiting(&all, "shell:AppsFolder\\mail", "Posta", 0), 1);
        // Adı bilinmeyen pencere, programı bilinmeyen bildirimi üstlenmez.
        assert_eq!(waiting(&all, "", "", 0), 0);
    }

    #[test]
    fn only_what_arrives_later_is_told() {
        let toast = |id, time| Toast { id, time, ..Default::default() };
        let all = [toast(3, 30), toast(2, 20), toast(1, 10)];
        assert_eq!(fresh(None, &all), None);
        assert_eq!(fresh(Some((30, 3)), &all), None);
        assert_eq!(fresh(Some((10, 1)), &all).map(|t| t.id), Some(3));
        // Aynı saniyede gelen ikincisi de yenidir.
        assert_eq!(fresh(Some((30, 2)), &all).map(|t| t.id), Some(3));
    }

    /// Gerçek listeyi okur, içeriğini yazmaz: `cargo test -- --ignored windows_shares`.
    #[test]
    #[ignore]
    fn windows_shares_its_notifications() {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        println!("bildirim sayısı: {:?}", read().map(|r| r.map(|l| l.len())));
        // Ayar değişip olduğu gibi geri konur.
        let before = quiet().unwrap();
        set_quiet(!before).unwrap();
        let changed = quiet();
        set_quiet(before).unwrap();
        assert_eq!((changed, quiet()), (Ok(!before), Ok(before)));
    }
}
