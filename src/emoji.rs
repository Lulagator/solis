//! Emoji, sembol ve yazı yüzleri. Hepsini Windows'un kendi yazı tipleri çizer;
//! son kullanılanlar yalnızca bu bilgisayarda, `emoji.toml` içinde durur.

use std::borrow::Cow;
use std::path::Path;
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};
use slint::{Rgba8Pixel, SharedPixelBuffer};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::core::{Result, w};

use crate::matching::fold;
use crate::store::Store;

/// Emoji, yüz ya da sembol.
pub struct Sign {
    pub text: &'static str,
    /// Fare üstündeyken yazan adı; yüzlerinki boştur.
    pub name: &'static str,
    /// Aranan yazı: kendi adları, sonra grubunun sözcükleri, sadeleştirilmiş.
    words: String,
    kin: String,
    group: usize,
    /// Kaç kişinin ten rengi değişebilir?
    tones: usize,
    /// Google'ın hareketli çiziminin adı ve ne kadar sevildiği.
    moving: Option<(u32, Cow<'static, str>)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Emoji,
    Faces,
    Symbols,
}

pub struct Shelf {
    pub signs: Vec<Sign>,
    /// Grupların şeritteki işaretleri; ilki son kullanılanlar.
    pub groups: Vec<&'static str>,
}

const LATEST: &str = "\u{E81C}";
/// Bir aramada en çok bu kadar işaret çizilir.
const MOST: usize = 240;
const RECENT: usize = 40;

static EMOJI: LazyLock<Shelf> = LazyLock::new(|| {
    let list = crate::packed::text(packed!("emoji")).leak();
    let turkish = crate::lang::code() == "tr";
    let known = known();
    let mut group = 0;
    let signs = list.lines().filter_map(|line| {
        let parts: Vec<&str> = line.split('\t').collect();
        let &[text, name, more, english, extra, ref moving @ ..] = &parts[..] else {
            group = line.strip_prefix('#')?.parse().ok()?;
            return None;
        };
        // "a": yan yana duranların hepsi ten rengi alır, "f": yalnızca ilki.
        let (text, tones) = text.strip_suffix('a').map(|t| (t, 9)).or_else(|| text.strip_suffix('f').map(|t| (t, 1))).unwrap_or((text, 0));
        let moving = moving.first().and_then(|rank| {
            let (rank, code) = rank.split_once(' ').unwrap_or((rank, ""));
            let own = || text.chars().map(|c| format!("{:04x}", c as u32)).collect::<Vec<_>>().join("_").into();
            Some((rank.parse().ok()?, if code.is_empty() { own() } else { code.into() }))
        });
        let words = format!(" {} {} {} {}", fold(name), fold(more), fold(english), fold(extra));
        known(text).then(|| Sign { text, name: if turkish { name } else { english }, words, kin: String::new(), group, tones, moving })
    });
    let signs = signs.collect();
    let groups = vec![LATEST, "\u{E76E}", "\u{E77B}", "\u{EC0A}", "\u{ED56}", "\u{E7FC}", "\u{E804}", "\u{E82D}", "\u{EB52}", "\u{E7C1}"];
    Shelf { signs, groups }
});
static FACES: LazyLock<Shelf> = LazyLock::new(|| listed(packed!("faces")));
static SYMBOLS: LazyLock<Shelf> = LazyLock::new(|| listed(packed!("symbols")));

/// Başlıkları "#işaret<sekme>sözcükler" olan liste; satırda işaret, adı ve Türkçesi.
fn listed(packed: &[u8]) -> Shelf {
    let list = crate::packed::text(packed).leak();
    let turkish = crate::lang::code() == "tr";
    let (mut groups, mut kin, mut signs) = (vec![LATEST], String::new(), Vec::new());
    for line in list.lines() {
        if let Some((sign, words)) = line.strip_prefix('#').and_then(|rest| rest.split_once('\t')).filter(|(sign, _)| !sign.is_empty()) {
            groups.push(sign);
            kin = format!(" {}", fold(words));
            continue;
        }
        let mut parts = line.split('\t');
        let (text, name, own) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
        let words = format!(" {} {} {}", fold(own), fold(name), fold(text));
        signs.push(Sign { text, name: if turkish && !own.is_empty() { own } else { name }, words, kin: kin.clone(), group: groups.len() - 1, tones: 0, moving: None });
    }
    Shelf { signs, groups }
}

/// Eski bir Windows'un yazı tipinde olmayan emoji boş kutu görünürdü, listeye girmez.
fn known() -> impl Fn(&str) -> bool {
    let font = || unsafe {
        let mut fonts = None;
        DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED)?.GetSystemFontCollection(&mut fonts, false)?;
        let fonts = fonts.ok_or(windows::Win32::Foundation::E_FAIL)?;
        let (mut at, mut there) = (0, Default::default());
        fonts.FindFamilyName(w!("Segoe UI Emoji"), &mut at, &mut there)?;
        fonts.GetFontFamily(at)?.GetFirstMatchingFont(DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL)
    };
    let font: Option<IDWriteFont> = font().ok();
    move |text| {
        let Some(font) = &font else { return true };
        text.chars().filter(|c| !matches!(c, '\u{200D}' | '\u{FE0F}')).all(|c| unsafe { font.HasCharacter(c as u32) }.is_ok_and(|has| has.as_bool()))
    }
}

pub fn shelf(kind: Kind) -> &'static Shelf {
    match kind {
        Kind::Emoji => &EMOJI,
        Kind::Faces => &FACES,
        Kind::Symbols => &SYMBOLS,
    }
}

/// Aranana uyan hareketli çizimler, en sevilenden başlayarak: adresteki kodu ve adı.
pub fn moving(query: &str) -> Vec<(&'static str, &'static str)> {
    let words: Vec<&str> = query.split_whitespace().collect();
    let mut found: Vec<_> = EMOJI.signs.iter().filter_map(|sign| Some((sign.score(&words)?, sign.moving.as_ref()?, sign.name))).collect();
    found.sort_by_key(|(score, (rank, _), _)| (*score, std::cmp::Reverse(*rank)));
    found.into_iter().map(|(_, (_, code), name)| (&**code, name)).collect()
}

impl Sign {
    /// Küçük olan daha iyi uyar: sözcüğün başı, ortası, en son grubun sözcükleri.
    fn score(&self, words: &[&str]) -> Option<u32> {
        words
            .iter()
            .map(|w| {
                let start = format!(" {w}");
                if self.words.contains(&start) {
                    Some(0)
                } else if self.words.contains(w) {
                    Some(1)
                } else {
                    self.kin.contains(&start).then_some(10)
                }
            })
            .sum()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Used {
    recent: Vec<String>,
    faces: Vec<String>,
    symbols: Vec<String>,
    /// 0: sarı, 1..=5: açıktan koyuya ten rengi.
    tone: usize,
}

impl Used {
    fn of(&mut self, kind: Kind) -> &mut Vec<String> {
        match kind {
            Kind::Emoji => &mut self.recent,
            Kind::Faces => &mut self.faces,
            Kind::Symbols => &mut self.symbols,
        }
    }
}

pub struct Book {
    store: Store<Used>,
}

impl Book {
    pub fn new(dir: &Path) -> Self {
        Self { store: Store::new(dir, "emoji.toml", "son emojiler") }
    }

    pub fn used(&self, kind: Kind, text: &str) {
        self.store.change(|used| {
            let recent = used.of(kind);
            recent.retain(|t| t != text);
            recent.insert(0, text.into());
            recent.truncate(RECENT);
        });
    }

    pub fn tone(&self) -> usize {
        self.store.get().tone.min(5)
    }

    pub fn next_tone(&self) {
        self.store.change(|used| used.tone = (used.tone + 1) % 6);
    }

    /// Yazıya ya da gruba uyanlar: yazılacak hali ve adı.
    pub fn find(&self, kind: Kind, query: &str, group: usize) -> Vec<(String, &'static str)> {
        let (shelf, tone) = (shelf(kind), self.tone());
        if query.is_empty() && group == 0 {
            let recent = std::mem::take(self.store.get().clone().of(kind));
            if !recent.is_empty() {
                let name = |text: &str| shelf.signs.iter().find(|s| plain(text) == plain(s.text)).map_or("", |s| s.name);
                return recent.into_iter().map(|text| (name(&text), text)).map(|(name, text)| (text, name)).collect();
            }
        }
        let shown = |sign: &Sign| (with_tone(sign.text, sign.tones, tone), sign.name);
        if query.is_empty() {
            return shelf.signs.iter().filter(|sign| sign.group == group.max(1)).map(shown).collect();
        }
        let words: Vec<&str> = query.split_whitespace().collect();
        let mut found: Vec<(u32, &Sign)> = shelf.signs.iter().filter_map(|sign| Some((sign.score(&words)?, sign))).collect();
        found.sort_by_key(|(points, _)| *points);
        found.into_iter().take(MOST).map(|(_, sign)| shown(sign)).collect()
    }
}

fn plain(text: &str) -> String {
    text.chars().filter(|c| !matches!(c, '\u{1F3FB}'..='\u{1F3FF}' | '\u{FE0F}')).collect()
}

/// Ten rengi insanın ya da elin hemen arkasına yazılır; `people` kaçına yazılacağı.
fn with_tone(text: &str, people: usize, tone: usize) -> String {
    let Some(skin) = char::from_u32(0x1F3FA + tone as u32).filter(|_| people > 0 && tone > 0) else { return text.into() };
    // Birleşik emojide kişiler parçaların başındadır, aralarındaki kalp ya da meslek değil.
    let parts: Vec<&str> = text.split('\u{200D}').collect();
    let mut left = people;
    let toned = parts.iter().map(|part| {
        let mut chars = part.chars();
        let Some(first) = chars.next().filter(|c| left > 0 && (parts.len() == 1 || has_tone(*c))) else { return (*part).to_owned() };
        left -= 1;
        let rest = chars.as_str();
        [first, skin].into_iter().chain(rest.strip_prefix('\u{FE0F}').unwrap_or(rest).chars()).collect()
    });
    toned.collect::<Vec<String>>().join("\u{200D}")
}

/// Birleşik emojide ten rengi alabilen parçalar: insanlar ve eller.
fn has_tone(c: char) -> bool {
    !matches!(c as u32, 0x2640 | 0x2642 | 0x2695..=0x2696 | 0x2708 | 0x2764 | 0x27A1 | 0x1F33E | 0x1F373 | 0x1F37C | 0x1F384 | 0x1F393 | 0x1F3A4 | 0x1F3A8 | 0x1F3EB | 0x1F3ED | 0x1F430 | 0x1F48B | 0x1F4BB..=0x1F4BC | 0x1F527 | 0x1F52C | 0x1F680 | 0x1F692 | 0x1F91D | 0x1F9AF..=0x1F9BD | 0x1FA70)
}

/// Yazıları `side` yüksekliğinde, `wide` genişliğinde resimlere çizer; renksiz
/// olanlar beyazdır, arayüz boyar. COM'u kurulu iş parçacığında çağrılır.
pub fn draw(texts: &[String], wide: u32, side: u32, share: f32) -> Result<Vec<SharedPixelBuffer<Rgba8Pixel>>> {
    unsafe {
        let imaging: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let bitmap = imaging.CreateBitmap(wide, side, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
        let drawing: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let target = drawing.CreateWicBitmapRenderTarget(
            &bitmap,
            &D2D1_RENDER_TARGET_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                ..Default::default()
            },
        )?;
        let writing: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        // Emoji yazı tipi √ ve ¯ gibi işaretleri yanlış yedekten çizdirir.
        let font = if share > 0.6 { w!("Segoe UI Emoji") } else { w!("Segoe UI") };
        let format = writing.CreateTextFormat(font, None, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, side as f32 * share, w!("en-us"))?;
        format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
        format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        let ink = target.CreateSolidColorBrush(&D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 1.0 }, None)?;
        texts
            .iter()
            .map(|text| {
                let units: Vec<u16> = text.encode_utf16().collect();
                let layout = writing.CreateTextLayout(&units, &format, wide as f32, side as f32)?;
                let mut size = DWRITE_TEXT_METRICS::default();
                layout.GetMetrics(&mut size)?;
                // Sığmayan uzun yüz küçülür, kesilmez.
                if size.widthIncludingTrailingWhitespace > wide as f32 {
                    let whole = DWRITE_TEXT_RANGE { startPosition: 0, length: units.len() as u32 };
                    layout.SetFontSize(side as f32 * share * wide as f32 / size.widthIncludingTrailingWhitespace * 0.98, whole)?;
                }
                target.BeginDraw();
                target.Clear(None);
                target.DrawTextLayout(Default::default(), &layout, &ink, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT);
                target.EndDraw(None, None)?;
                let mut pixels = SharedPixelBuffer::<Rgba8Pixel>::new(wide, side);
                let bytes = pixels.make_mut_bytes();
                bitmap.CopyPixels(std::ptr::null(), wide * 4, bytes)?;
                bytes.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
                Ok(pixels)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emoji_are_found_in_two_languages() {
        let book = Book::new(&std::env::temp_dir().join("solis-emoji-yok"));
        let count = |g| EMOJI.signs.iter().filter(|e| e.group == g).count();
        assert!(EMOJI.signs.len() > 1800 && (1..EMOJI.groups.len()).all(|g| count(g) > 60));
        let find = |query| book.find(Kind::Emoji, query, 0);
        assert_eq!(find("kalp kirmizi")[0].0, "❤️");
        assert!(find("rocket").iter().any(|(e, _)| e == "🚀"));
        assert_eq!(find("turkiye")[0].0, "🇹🇷");
        assert!(find("olmayan bir sey").is_empty());
        // Hiç kullanılmamışsa ilk grup gelir.
        assert_eq!(find("")[0].0, "😀");
        assert!(moving("").len() > 550 && moving("roket").iter().any(|(code, _)| *code == "1f680"));
        assert_eq!(moving("kirmizi kalp")[0].0, "2764_fe0f");
    }

    #[test]
    fn symbols_and_faces_are_found_by_what_they_mean() {
        let book = Book::new(&std::env::temp_dir().join("solis-emoji-yok"));
        for (kind, most) in [(Kind::Symbols, 5000), (Kind::Faces, 500)] {
            let shelf = shelf(kind);
            assert!(shelf.signs.len() > most, "{kind:?}");
            let texts: std::collections::HashSet<_> = shelf.signs.iter().map(|s| s.text).collect();
            assert_eq!(texts.len(), shelf.signs.len(), "{kind:?}");
            assert!((1..shelf.groups.len()).all(|g| shelf.signs.iter().filter(|s| s.group == g).count() > 25));
        }
        let first = |kind, query: &str| book.find(kind, query, 0)[0].0.clone();
        assert_eq!((first(Kind::Symbols, "turk lirasi"), first(Kind::Symbols, "sonsuz"), first(Kind::Symbols, "₺")), ("₺".into(), "∞".into(), "₺".into()));
        assert!(book.find(Kind::Symbols, "arrow", 0).len() > 100);
        assert!(book.find(Kind::Faces, "kedi", 0).iter().any(|(f, _)| f == "(=^･ω･^=)"));
        assert_eq!(first(Kind::Faces, ""), "(^_^)");
    }

    #[test]
    fn tones_go_right_after_the_hand() {
        assert_eq!(with_tone("👍", 9, 1), "👍🏻");
        assert_eq!(with_tone("✌️", 9, 5), "✌🏿");
        assert_eq!(with_tone("🧑‍💻", 9, 3), "🧑🏽‍💻");
        assert_eq!(with_tone("🧑‍🤝‍🧑", 9, 3), "🧑🏽‍🤝‍🧑🏽");
        assert_eq!(with_tone("🚀", 0, 3), "🚀");
        assert_eq!(plain("🧑🏽‍💻"), plain("🧑‍💻"));
    }

    /// Ten rengi verilen her emoji Unicode'un listesindeki yazılışta olmalı.
    /// `SOLIS_EMOJI=emoji-test.txt cargo test tones_match -- --ignored`
    #[test]
    #[ignore]
    fn tones_match_unicode() {
        let list = std::fs::read_to_string(std::env::var("SOLIS_EMOJI").unwrap()).unwrap();
        let read = |line: &str| Some(line.split_once("; fully-qualified")?.0.split_whitespace().filter_map(|c| char::from_u32(u32::from_str_radix(c, 16).ok()?)).collect::<String>());
        let all: std::collections::HashSet<String> = list.lines().filter_map(read).collect();
        let wrong: Vec<_> = EMOJI.signs.iter().map(|e| with_tone(e.text, e.tones, 3)).filter(|text| !all.contains(text)).collect();
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    #[test]
    fn emoji_have_colors() {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let drawn = draw(&["😀".into(), "❤️".into()], 48, 48, 0.74).unwrap();
        let red = drawn[1].as_slice().iter().filter(|p| p.a > 200 && p.r > 180 && p.g < 110).count();
        assert!(red > 200, "{red}");
        assert!(drawn[0].as_slice().iter().any(|p| p.a == 0) && drawn[0].as_slice().iter().any(|p| p.r > 200 && p.g > 150 && p.b < 120));
    }
}
