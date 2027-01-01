//! Fiyatlar ve haberler. Yalnızca gösterilenler istenir, tazeyken yeniden sorulmaz.

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::Hash;
use std::time::{Duration, Instant};

use crate::finance::{self, Asset, Quote, Range};
use crate::games::{self, Deal, Gift};
use crate::kuma::{self, Monitor};
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::System::SystemInformation::GetLocalTime;
use crate::news::{self, Item, Topic};
use crate::limits::{self, Problem, Report};
use crate::{App, catalog};

const QUOTE_AGE: Duration = Duration::from_secs(5 * 60);
const NEWS_AGE: Duration = Duration::from_secs(15 * 60);
/// Mağazaların listeleri günde bir iki kez değişir.
const GAMES_AGE: Duration = Duration::from_secs(60 * 60);
/// Limitleri sormak birkaç program açar; bardaki sayı için sık sorulmaz.
pub const SLOW_LIMITS: Duration = Duration::from_secs(10 * 60);
/// Kartı açan güncelini görmek ister.
pub const FRESH_LIMITS: Duration = Duration::from_secs(60);
/// Bir servisin kapandığı çabuk görülsün.
const KUMA_AGE: Duration = Duration::from_secs(60);
/// Hata sonrası bu kadar beklenir.
const RETRY: Duration = Duration::from_secs(60);

struct Shelf<K, V> {
    ready: HashMap<K, (V, Instant)>,
    /// Yoldaki istekler ve sıra numaraları. Bu arada unutulanın cevabı geçersizdir.
    asked: HashMap<K, u32>,
    turn: u32,
    failed: HashMap<K, Instant>,
}

impl<K, V> Default for Shelf<K, V> {
    fn default() -> Self {
        Self { ready: HashMap::new(), asked: HashMap::new(), turn: 0, failed: HashMap::new() }
    }
}

impl<K: Hash + Eq + Clone, V> Shelf<K, V> {
    /// İstenmesi gerekiyorsa işaretler ve cevabın getireceği sıra numarasını döner.
    fn ask(&mut self, key: &K, age: Duration, now: Instant) -> Option<u32> {
        let fresh = |at: &Instant, age| now.duration_since(*at) < age;
        if self.ready.get(key).is_some_and(|(_, at)| fresh(at, age)) || self.failed.get(key).is_some_and(|at| fresh(at, RETRY)) || self.asked.contains_key(key) {
            return None;
        }
        self.turn += 1;
        self.asked.insert(key.clone(), self.turn);
        Some(self.turn)
    }

    fn answer(&mut self, key: K, turn: u32, value: Result<V, String>, now: Instant) {
        if self.asked.get(&key) != Some(&turn) {
            return;
        }
        self.asked.remove(&key);
        match value {
            Ok(value) => {
                self.failed.remove(&key);
                self.ready.insert(key, (value, now));
            }
            Err(_) => {
                self.failed.insert(key, now);
            }
        }
    }
}

#[derive(Default)]
pub struct Feeds {
    quotes: RefCell<Shelf<(Asset, Range), Quote>>,
    news: RefCell<Shelf<Topic, Vec<Item>>>,
    gifts: RefCell<Shelf<(), Vec<Gift>>>,
    deals: RefCell<Shelf<(), Vec<Deal>>>,
    limits: RefCell<Shelf<(), Vec<Report>>>,
    kuma: RefCell<Shelf<(), Vec<Monitor>>>,
    /// Kesintilerin başı: sıralamak için geçen süre, yazmak için yerel saat.
    kuma_since: RefCell<HashMap<String, (Instant, SYSTEMTIME)>>,
}

impl Feeds {
    pub fn quote(&self, asset: &Asset, range: Range) -> Option<Quote> {
        self.quotes.borrow().ready.get(&(asset.clone(), range)).map(|(quote, _)| quote.clone())
    }

    pub fn news(&self, topic: Topic) -> Vec<Item> {
        self.news.borrow().ready.get(&topic.settled()).map(|(items, _)| items.clone()).unwrap_or_default()
    }

    pub fn quote_failed(&self, asset: &Asset, range: Range) -> bool {
        self.quotes.borrow().failed.contains_key(&(asset.clone(), range))
    }

    pub fn failed(&self, topic: Topic) -> bool {
        self.news.borrow().failed.contains_key(&topic.settled())
    }

    pub fn want_quote(&self, asset: &Asset, range: Range) {
        let key = (asset.clone(), range);
        let Some(turn) = self.quotes.borrow_mut().ask(&key, QUOTE_AGE, Instant::now()) else { return };
        catalog::worker(move || {
            let quote = finance::fetch(&key.0, key.1).inspect_err(|e| crate::log(&format!("fiyat alınamadı ({}): {e}", key.0.name())));
            arrived(move |app| app.feeds.quotes.borrow_mut().answer(key, turn, quote, Instant::now()));
        });
    }

    /// Epic Games'te bedava olanlar, sonra sıradakiler. Daha gelmediyse `None`.
    pub fn gifts(&self) -> Option<Vec<Gift>> {
        self.gifts.borrow().ready.get(&()).map(|(gifts, _)| games::standing(gifts, games::now()))
    }

    pub fn deals(&self) -> Option<Vec<Deal>> {
        self.deals.borrow().ready.get(&()).map(|(deals, _)| deals.clone())
    }

    pub fn want_gifts(&self) {
        let Some(turn) = self.gifts.borrow_mut().ask(&(), GAMES_AGE, Instant::now()) else { return };
        catalog::worker(move || {
            let gifts = games::gifts().inspect_err(|e| crate::log(&format!("bedava oyunlar alınamadı: {e}")));
            arrived(move |app| app.feeds.gifts.borrow_mut().answer((), turn, gifts, Instant::now()));
        });
    }

    pub fn want_deals(&self) {
        let Some(turn) = self.deals.borrow_mut().ask(&(), GAMES_AGE, Instant::now()) else { return };
        catalog::worker(move || {
            let deals = games::deals().inspect_err(|e| crate::log(&format!("indirimler alınamadı: {e}")));
            arrived(move |app| app.feeds.deals.borrow_mut().answer((), turn, deals, Instant::now()));
        });
    }

    /// Kurulu yapay zekâ programlarının limitleri. Daha sorulmadıysa `None`.
    pub fn limits(&self) -> Option<Vec<Report>> {
        let now = games::now();
        self.limits.borrow().ready.get(&()).map(|(reports, _)| reports.iter().map(|r| r.clone().at(now)).collect())
    }

    pub fn want_limits(&self, age: Duration) {
        let Some(turn) = self.limits.borrow_mut().ask(&(), age, Instant::now()) else { return };
        catalog::worker(move || {
            let reports = limits::ask();
            // İnternet yoksa eldekiler kalsın ve kısa süre sonra yeniden sorulsun.
            let silent = !reports.is_empty() && reports.iter().all(|r| r.limits == Err(Problem::Silent));
            let answer = if silent { Err(String::new()) } else { Ok(reports) };
            arrived(move |app| app.feeds.limits.borrow_mut().answer((), turn, answer, Instant::now()));
        });
    }

    /// Son deneme olmadıysa eski liste gösterilmez: kapanan servis açık sanılmasın.
    pub fn kuma(&self) -> Option<Result<Vec<Monitor>, ()>> {
        let shelf = self.kuma.borrow();
        if shelf.failed.contains_key(&()) {
            return Some(Err(()));
        }
        shelf.ready.get(&()).map(|(monitors, _)| Ok(monitors.clone()))
    }

    pub fn want_kuma(&self) {
        if kuma::address().is_none() {
            return;
        }
        let Some(turn) = self.kuma.borrow_mut().ask(&(), KUMA_AGE, Instant::now()) else { return };
        catalog::worker(move || {
            let monitors = kuma::fetch().inspect_err(|e| crate::log(&format!("Uptime Kuma okunamadı: {e}")));
            arrived(move |app| {
                // Yoldayken bağlantı değiştiyse kesinti saatleri de ona ait değildir.
                if let (true, Ok(monitors)) = (app.feeds.kuma.borrow().asked.get(&()) == Some(&turn), &monitors) {
                    let now = (Instant::now(), unsafe { GetLocalTime() });
                    kuma::track(&mut app.feeds.kuma_since.borrow_mut(), monitors, now);
                }
                app.feeds.kuma.borrow_mut().answer((), turn, monitors, Instant::now());
            });
        });
    }

    /// Şu anki kesintilerin en eskisinin saati; bugünden değilse günüyle.
    pub fn kuma_since(&self) -> Option<String> {
        let (_, at) = self.kuma_since.borrow().values().min_by_key(|(seen, _)| *seen).copied()?;
        let today = unsafe { GetLocalTime() };
        let time = crate::system::minutes(&at);
        let same = (at.wYear, at.wMonth, at.wDay) == (today.wYear, today.wMonth, today.wDay);
        Some(if same { time } else { format!("{} {time}", crate::lang::date(&at, "d MMM")) })
    }

    /// Kaldırılan monitör bir sonraki okumayı beklemeden gider.
    pub fn drop_kuma(&self, name: &str) {
        if let Some((monitors, _)) = self.kuma.borrow_mut().ready.get_mut(&()) {
            monitors.retain(|m| m.name != name);
        }
        self.kuma_since.borrow_mut().remove(name);
    }

    /// Adres değişince ya da bağlantı kesilince eldekiler atılır.
    pub fn forget_kuma(&self) {
        self.kuma_since.borrow_mut().clear();
        let mut shelf = self.kuma.borrow_mut();
        shelf.ready.clear();
        shelf.failed.clear();
        shelf.asked.clear();
    }

    /// Epic ve Steam'in son denemesi olmadı mı?
    pub fn games_failed(&self) -> (bool, bool) {
        (self.gifts.borrow().failed.contains_key(&()), self.deals.borrow().failed.contains_key(&()))
    }

    pub fn want_news(&self, topic: Topic) {
        let topic = topic.settled();
        let Some(turn) = self.news.borrow_mut().ask(&topic, NEWS_AGE, Instant::now()) else { return };
        catalog::worker(move || {
            let items = news::fetch(topic).inspect_err(|e| crate::log(&format!("haberler alınamadı ({}): {e}", topic.name())));
            arrived(move |app| app.feeds.news.borrow_mut().answer(topic, turn, items, Instant::now()));
        });
    }
}

fn arrived(store: impl FnOnce(&App) + Send + 'static) {
    crate::on_app(move |app| {
        store(app);
        app.tiles.feeds_changed(app);
        app.cards.refresh(app);
        app.search.prices_changed();
        app.studio.kuma_changed(app);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_asked_twice_while_fresh() {
        let (t, s) = (Instant::now(), Duration::from_secs);
        let mut shelf: Shelf<u8, u8> = Shelf::default();
        let first = shelf.ask(&1, s(300), t).unwrap();
        assert!(shelf.ask(&1, s(300), t).is_none());
        shelf.answer(1, first, Err("yok".into()), t);
        assert!(shelf.ask(&1, s(300), t + s(30)).is_none());
        let second = shelf.ask(&1, s(300), t + s(61)).unwrap();
        shelf.answer(1, second, Ok(7), t + s(61));
        assert!(shelf.ask(&1, s(300), t + s(300)).is_none());
        assert!(shelf.ask(&1, s(300), t + s(361)).is_some());
    }
}
