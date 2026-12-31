//! Arayüzün dili. Kaynaktaki yazılar Türkçedir; öteki diller
//! `lang/<kod>/LC_MESSAGES/solis.po` dosyalarında durur. Exe'ye sıkıştırılmış
//! girerler; seçilen dil açılır ve Slint de yazılarını buradan alır.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt::{Display, Write};
use std::sync::OnceLock;

use i_slint_core::SlintContext;
use i_slint_core::translations::Translator;
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::Globalization::{DATE_USE_ALT_CALENDAR, ENUM_DATE_FORMATS_FLAGS, GetDateFormatEx, GetLocaleInfoEx, GetUserDefaultLocaleName, LOCALE_NOUSEROVERRIDE, LOCALE_SDECIMAL, LOCALE_STHOUSAND};
use windows::core::{HSTRING, PCWSTR};

use crate::config::Language;

type Words = HashMap<&'static str, &'static str>;
/// Seçilen dilin sözlüğü. Türkçede hiç yüklenmez.
static WORDS: OnceLock<Option<Words>> = OnceLock::new();
static CURRENT: OnceLock<Language> = OnceLock::new();

/// Kaynak dilin dışındakiler: `lang` klasöründeki kodu, Windows'taki adı ve sözlüğü.
macro_rules! tongues {
    ($($language:ident $code:literal $locale:literal;)*) => {
        const TONGUES: &[(Language, &str, &str, &[u8])] = &[$((Language::$language, $code, $locale, packed!($code)),)*];
    };
}

tongues! {
    English "en" "en-US";
    German "de" "de-DE";
    Spanish "es" "es-ES";
    French "fr" "fr-FR";
    Portuguese "pt" "pt-BR";
    Russian "ru" "ru-RU";
    // Suudi Arabistan'ın takvimi hicridir; Mısır'ınki miladi.
    Arabic "ar" "ar-EG";
    Persian "fa" "fa-IR";
    Chinese "zh" "zh-CN";
    Korean "ko" "ko-KR";
    Italian "it" "it-IT";
    Dutch "nl" "nl-NL";
    Polish "pl" "pl-PL";
    Ukrainian "uk" "uk-UA";
    Czech "cs" "cs-CZ";
    Slovak "sk" "sk-SK";
    Hungarian "hu" "hu-HU";
    Romanian "ro" "ro-RO";
    Bulgarian "bg" "bg-BG";
    Greek "el" "el-GR";
    Swedish "sv" "sv-SE";
    Danish "da" "da-DK";
    Norwegian "nb" "nb-NO";
    Finnish "fi" "fi-FI";
    Estonian "et" "et-EE";
    Latvian "lv" "lv-LV";
    Lithuanian "lt" "lt-LT";
    Croatian "hr" "hr-HR";
    Serbian "sr" "sr-Latn-RS";
    Bosnian "bs" "bs-Latn-BA";
    Slovenian "sl" "sl-SI";
    Macedonian "mk" "mk-MK";
    Albanian "sq" "sq-AL";
    Japanese "ja" "ja-JP";
    TraditionalChinese "zh-TW" "zh-TW";
    Vietnamese "vi" "vi-VN";
    Thai "th" "th-TH";
    Indonesian "id" "id-ID";
    Malay "ms" "ms-MY";
    Filipino "fil" "fil-PH";
    Hindi "hi" "hi-IN";
    Bengali "bn" "bn-BD";
    Urdu "ur" "ur-PK";
    Hebrew "he" "he-IL";
    Azerbaijani "az" "az-Latn-AZ";
    Kazakh "kk" "kk-KZ";
    Uzbek "uz" "uz-Latn-UZ";
    Georgian "ka" "ka-GE";
    Armenian "hy" "hy-AM";
    Catalan "ca" "ca-ES";
    Galician "gl" "gl-ES";
    Basque "eu" "eu-ES";
    Afrikaans "af" "af-ZA";
}

fn tongue(language: Language) -> Option<&'static (Language, &'static str, &'static str, &'static [u8])> {
    TONGUES.iter().find(|(l, ..)| *l == language)
}

/// İlk pencere kurulduktan sonra, yazılar konmadan önce bir kez çağrılır.
pub fn start(language: Language) {
    let language = settle(language, known(&windows_locale()));
    let _ = CURRENT.set(language);
    let _ = WORDS.set(tongue(language).map(|(.., packed)| read(packed)));
    let Some(slint) = SlintContext::current() else { return crate::log("arayüz dili seçilemedi") };
    slint.set_locale(locale());
    if language != Language::Turkish {
        slint.set_external_translator(Some(Box::new(Shown)));
    }
}

/// Slint'in `@tr` yazıları da aynı sözlükten gelir.
struct Shown;

impl Translator for Shown {
    fn translate<'a>(&'a self, text: &'a str, _: Option<&'a str>) -> Cow<'a, str> {
        find(text).unwrap_or(text).into()
    }

    fn ntranslate<'a>(&'a self, _: u64, text: &'a str, _: &'a str, context: Option<&'a str>) -> Cow<'a, str> {
        self.translate(text, context)
    }
}

/// "Otomatik" ise Windows'un diline karar verir.
fn settle(language: Language, windows: &str) -> Language {
    match language {
        Language::System if windows == "tr" => Language::Turkish,
        Language::System => TONGUES.iter().find(|(_, code, ..)| *code == windows).map_or(Language::English, |(l, ..)| *l),
        chosen => chosen,
    }
}

/// Ayar değişti ve başka bir dil gerekiyor.
pub fn differs(language: Language) -> bool {
    settle(language, known(&windows_locale())) != current()
}

/// Ekrandaki dil; hiçbir zaman `System` değildir.
pub fn current() -> Language {
    CURRENT.get().copied().unwrap_or(Language::Turkish)
}

/// Dilin kodu: "it", "zh-TW".
pub fn code() -> &'static str {
    tongue(current()).map_or("tr", |(_, code, ..)| code)
}

/// Dilin Windows'taki adı: "it-IT".
pub fn locale() -> &'static str {
    tongue(current()).map_or("tr-TR", |(_, _, locale, _)| locale)
}

/// Windows'un dil adı hangi çevirimize denk gelir?
fn known(locale: &str) -> &str {
    match locale.split('-').next().unwrap_or_default() {
        "zh" if ["Hant", "TW", "HK", "MO"].iter().any(|part| locale.split('-').any(|p| p == *part)) => "zh-TW",
        "no" | "nn" => "nb",
        code => code,
    }
}

fn windows_locale() -> String {
    let mut name = [0u16; 85];
    let len = unsafe { GetUserDefaultLocaleName(&mut name) }.max(1) as usize - 1;
    String::from_utf16_lossy(&name[..len])
}

/// Tarih Windows'un bu dildeki adlarıyla yazılır. `pattern` Türkçe sıradadır.
pub fn date(time: &SYSTEMTIME, pattern: &str) -> String {
    let language = current();
    let (locale, flags) = match language {
        // Takvim sayfası miladi; ay adları da öyle olsun.
        Language::Persian => ("fa-IR", DATE_USE_ALT_CALENDAR),
        Language::Arabic => ("ar-EG", Default::default()),
        // Boş ad: kullanıcının Windows'taki bölge ayarı. Kiril alfabeli bölgede
        // Latin yazan dilin tarihi de Latin kalır.
        _ if known(&windows_locale()) == code() && !windows_locale().contains("Cyrl") => ("", Default::default()),
        _ => (self::locale(), Default::default()),
    };
    written(time, locale, flags, arranged(language, pattern))
}

fn written(time: &SYSTEMTIME, locale: &str, flags: ENUM_DATE_FORMATS_FLAGS, pattern: &str) -> String {
    let locale = HSTRING::from(locale);
    let locale = if locale.is_empty() { PCWSTR::null() } else { PCWSTR(locale.as_ptr()) };
    let mut buffer = [0u16; 96];
    let pattern = HSTRING::from(pattern);
    let len = unsafe { GetDateFormatEx(locale, flags, Some(time), &pattern, Some(&mut buffer), PCWSTR::null()) };
    String::from_utf16_lossy(&buffer[..(len.max(1) - 1) as usize])
}

/// Takvimin dar sütununa sığan gün adı. Farsça ve Arapçada kısaltma tek harftir.
pub fn weekday(day: crate::calendar::Date) -> String {
    const PERSIAN: [&str; 7] = ["د", "س", "چ", "پ", "ج", "ش", "ی"];
    const ARABIC: [&str; 7] = ["ن", "ث", "ر", "خ", "ج", "س", "ح"];
    match current() {
        Language::Persian => PERSIAN[day.weekday() as usize].into(),
        Language::Arabic => ARABIC[day.weekday() as usize].into(),
        _ => day.format("ddd"),
    }
}

/// Sıra sayısını noktayla yazan diller: "30. Dezember".
pub fn dots(language: Language) -> bool {
    use Language::*;
    matches!(language, German | Czech | Slovak | Danish | Norwegian | Finnish | Estonian | Latvian | Croatian | Serbian | Bosnian | Slovenian)
}

/// Gün, ay ve gün adının o dildeki sırası.
fn arranged(language: Language, pattern: &str) -> &str {
    use Language::*;
    match (pattern, language) {
        (_, Turkish) => pattern,
        ("d MMMM dddd", French) => "dddd d MMMM",
        ("d MMMM dddd", Italian | Dutch | Swedish | Thai | Afrikaans) => "dddd d MMMM",
        ("d MMMM dddd", Czech | Slovak | Danish | Norwegian | Finnish) => "dddd d. MMMM",
        ("d MMMM dddd", language) if dots(language) => "dddd, d. MMMM",
        ("d MMMM dddd", Hungarian) => "MMMM d., dddd",
        ("d MMMM dddd", Lithuanian) => "MMMM d 'd.', dddd",
        ("d MMMM dddd", Basque) => "MMMM d, dddd",
        ("d MMMM dddd", Azerbaijani | Kazakh | Armenian) => "d MMMM, dddd",
        ("d MMMM dddd", Uzbek) => "dddd, d-MMMM",
        ("d MMMM dddd", Hebrew) => "dddd, d 'ב'MMMM",
        ("d MMMM dddd", Spanish | Portuguese | Galician) => "dddd, d 'de' MMMM",
        ("d MMMM dddd", Arabic | Persian | Urdu) => "dddd، d MMMM",
        ("d MMMM dddd", Chinese | TraditionalChinese | Japanese) => "M月d日 dddd",
        ("d MMMM dddd", Korean) => "M월 d일 dddd",
        ("d MMMM dddd", _) => "dddd, d MMMM",
        ("d MMM ddd", French | Arabic | Persian | Urdu | Italian | Dutch | Swedish | Thai | Afrikaans) => "ddd d MMM",
        ("d MMM ddd", Czech | Slovak | Danish | Norwegian | Finnish) => "ddd d. MMM",
        ("d MMM ddd", language) if dots(language) => "ddd, d. MMM",
        ("d MMM ddd", Hungarian) => "MMM d., ddd",
        ("d MMM ddd", Lithuanian | Basque) => "MMM d, ddd",
        ("d MMM ddd", Azerbaijani | Kazakh | Armenian) => "d MMM, ddd",
        ("d MMM ddd", Uzbek) => "ddd, d-MMM",
        ("d MMM ddd", Hebrew) => "ddd, d 'ב'MMM",
        ("d MMM ddd", Japanese) => "M月d日(ddd)",
        ("d MMM ddd", Chinese | TraditionalChinese) => "M月d日 ddd",
        ("d MMM ddd", Korean) => "M월 d일 (ddd)",
        ("d MMM ddd", _) => "ddd, d MMM",
        ("d MMMM", language) if dots(language) => "d. MMMM",
        ("d MMMM", Hungarian) => "MMMM d.",
        ("d MMMM", Lithuanian) => "MMMM d 'd.'",
        ("d MMMM", Basque) => "MMMM d",
        ("d MMMM", Uzbek) => "d-MMMM",
        ("d MMMM", Hebrew) => "d 'ב'MMMM",
        ("d MMMM", Spanish | Portuguese | Galician) => "d 'de' MMMM",
        ("d MMM", language) if dots(language) => "d. MMM",
        ("d MMM", Hungarian) => "MMM d.",
        ("d MMM", Lithuanian | Basque) => "MMM d",
        ("d MMM", Uzbek) => "d-MMM",
        ("d MMM", Hebrew) => "d 'ב'MMM",
        ("d MMMM" | "d MMM", Chinese | TraditionalChinese | Japanese) => "M月d日",
        ("d MMMM" | "d MMM", Korean) => "M월 d일",
        ("MMMM yyyy", Croatian | Serbian | Bosnian) => "MMMM yyyy.",
        ("MMMM yyyy", Hungarian) => "yyyy. MMMM",
        ("MMMM yyyy", Latvian) => "yyyy. 'gada' MMMM",
        ("MMMM yyyy", Lithuanian) => "yyyy 'm.' MMMM",
        ("MMMM yyyy", Kazakh) => "yyyy 'ж.' MMMM",
        ("MMMM yyyy", Basque) => "yyyy MMMM",
        ("MMMM yyyy", Spanish | Portuguese | Galician | Catalan) => "MMMM 'de' yyyy",
        ("MMMM yyyy", Chinese | TraditionalChinese | Japanese) => "yyyy年M月",
        ("MMMM yyyy", Korean) => "yyyy년 M월",
        _ => pattern,
    }
}

/// Binlik ve ondalık ayracı.
pub fn separators() -> (char, char) {
    match current() {
        Language::English | Language::Chinese | Language::Korean | Language::Arabic | Language::Persian => (',', '.'),
        // Satır sonunda bölünmeyen dar boşluk.
        Language::French | Language::Russian => ('\u{202f}', ','),
        Language::Turkish | Language::German | Language::Spanish | Language::Portuguese => ('.', ','),
        // Ötekilerinki Windows'tan öğrenilir.
        _ => {
            static FOUND: OnceLock<(char, char)> = OnceLock::new();
            *FOUND.get_or_init(|| separators_of(locale()))
        }
    }
}

fn separators_of(locale: &str) -> (char, char) {
    let read = |what: u32, otherwise| {
        let mut sign = [0u16; 8];
        let length = unsafe { GetLocaleInfoEx(&HSTRING::from(locale), what | LOCALE_NOUSEROVERRIDE, Some(&mut sign)) };
        let sign = String::from_utf16_lossy(&sign[..(length.max(1) - 1) as usize]).chars().next().unwrap_or(otherwise);
        if sign.is_whitespace() { '\u{202f}' } else { sign }
    };
    let (group, point) = (read(LOCALE_STHOUSAND, '.'), read(LOCALE_SDECIMAL, ','));
    // Ondalığı ne virgül ne nokta olan dil yok sayılır.
    if point == '.' { (group, '.') } else { (group, ',') }
}

/// Yazının seçili dildeki hali.
pub fn tr(text: &'static str) -> &'static str {
    find(text).unwrap_or(text)
}

fn find(text: &str) -> Option<&'static str> {
    WORDS.get()?.as_ref()?.get(text).copied()
}

/// `format!` gibi, ama kalıbı önce çevirir. Kalıpta yalnızca `{}` ve `{0}` olur.
macro_rules! trf {
    ($text:literal, $($value:expr),+ $(,)?) => { $crate::lang::fill($crate::lang::tr($text), &[$(&$value),+]) };
}

pub fn fill(text: &str, values: &[&dyn Display]) -> String {
    let (mut out, mut rest, mut next) = (String::with_capacity(text.len() + 16), text, 0);
    while let Some((before, after)) = rest.split_once('{') {
        out.push_str(before);
        let Some((place, after)) = after.split_once('}') else { break };
        let at = place.parse().unwrap_or(next);
        next += place.is_empty() as usize;
        // İngilizcede "1 day" ama "2 days": `day{s}` kendinden önceki sayıya bakar.
        if place == "s" {
            // Fransızcada sıfır da tekildir.
            let before = next.checked_sub(1).and_then(|at| values.get(at)).map(|v| v.to_string()).unwrap_or_default();
            if before != "1" && !(before == "0" && current() == Language::French) {
                out.push('s');
            }
        } else if let Some(value) = values.get(at) {
            let _ = write!(out, "{value}");
        }
        rest = after;
    }
    out + rest
}

/// Noktayla yazılmış ondalık sayının seçili dildeki hali.
pub fn decimal(text: String) -> String {
    text.replace('.', separators().1.encode_utf8(&mut [0; 4]))
}

/// Yazılar program boyunca gerekir.
fn read(language: &[u8]) -> Words {
    let open = |packed| crate::packed::text(packed).leak().split('\0');
    open(packed!("keys")).zip(open(language)).filter(|(_, text)| !text.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Kaynaktaki `tr("…")`, `trf!("…"` ve `@tr("…")` yazıları.
    fn in_source() -> Vec<String> {
        let mut found = Vec::new();
        for (folder, starts) in [("src", &["tr(\"", "trf!(\""][..]), ("ui", &["@tr(\""])] {
            for file in std::fs::read_dir(folder).unwrap().flatten() {
                let Ok(text) = std::fs::read_to_string(file.path()) else { continue };
                let text = text.split("#[cfg(test)]").next().unwrap();
                for start in starts.iter().copied() {
                    for (at, _) in text.match_indices(start) {
                        let mut escaped = false;
                        let literal = text[at + start.len()..].chars().take_while(|c| {
                            let end = *c == '"' && !escaped;
                            escaped = *c == '\\' && !escaped;
                            !end
                        });
                        found.push(literal.collect::<String>().replace("\\n", "\n").replace("\\\"", "\""));
                    }
                }
            }
        }
        found
    }

    #[test]
    fn everything_on_screen_has_a_text_in_every_language() {
        let mut wanted = in_source();
        assert!(wanted.len() > 500);
        for kind in crate::widgets::Kind::ALL {
            wanted.extend([kind.info().title.to_owned(), kind.info().hint.to_owned()]);
        }
        wanted.extend(crate::widgets::Card::ALL.iter().map(|c| c.info().title.to_owned()));
        wanted.extend(crate::widgets::GROUPS.iter().map(|g| (*g).to_owned()));
        wanted.extend(crate::studio::SWITCHES.iter().flat_map(|s| [s.1.to_owned(), s.2.to_owned()]));
        wanted.extend(["hafta", "nem", "bardak", "kurulu"].map(str::to_owned));
        for (language, .., packed) in TONGUES {
            let words = read(packed);
            // Adı her dilde aynı olanlar listede durmaz.
            let missing: Vec<&String> =
                wanted.iter().filter(|w| !words.contains_key(w.as_str()) && w.chars().any(|c| "çğıöşüÇĞİÖŞÜ ".contains(c))).collect();
            assert!(missing.is_empty(), "{language:?}: {missing:#?}");
        }
    }

    #[test]
    fn translations_keep_every_value() {
        for (from, to) in TONGUES.iter().flat_map(|(.., packed)| read(packed)) {
            let places = |text: &str| {
                let mut places: Vec<&str> = text.split('{').skip(1).filter_map(|p| p.split_once('}')).map(|(p, _)| p).filter(|p| *p != "s").collect();
                places.sort_unstable();
                places.len()
            };
            assert_eq!(places(from), places(to), "{from}");
        }
    }

    #[test]
    fn windows_language_is_followed_when_it_is_known() {
        assert_eq!(settle(Language::System, "tr"), Language::Turkish);
        assert_eq!(settle(Language::System, "fa"), Language::Persian);
        assert_eq!(settle(Language::System, "ja"), Language::Japanese);
        assert_eq!(settle(Language::System, "cy"), Language::English);
        for (locale, language) in [
            ("zh-CN", Language::Chinese),
            ("zh-Hans-SG", Language::Chinese),
            ("zh-TW", Language::TraditionalChinese),
            ("zh-Hant-HK", Language::TraditionalChinese),
            ("nn-NO", Language::Norwegian),
            ("fil-PH", Language::Filipino),
            ("sr-Cyrl-RS", Language::Serbian),
            ("it", Language::Italian),
        ] {
            assert_eq!(settle(Language::System, known(locale)), language, "{locale}");
        }
        assert_eq!(settle(Language::German, "tr"), Language::German);
        for language in &Language::ALL[2..] {
            assert!(tongue(*language).is_some(), "{language:?}");
        }
    }

    #[test]
    fn every_language_writes_its_numbers_and_dates() {
        assert_eq!((separators_of("it-IT"), separators_of("ja-JP"), separators_of("pl-PL")), (('.', ','), (',', '.'), ('\u{202f}', ',')));
        let day = SYSTEMTIME { wYear: 2026, wMonth: 12, wDay: 30, wDayOfWeek: 3, ..Default::default() };
        for (language, _, locale, _) in TONGUES {
            for pattern in ["d MMMM dddd", "d MMM ddd", "d MMMM", "d MMM", "MMMM yyyy", "ddd", "dddd"] {
                let text = written(&day, locale, Default::default(), arranged(*language, pattern));
                assert!(!text.is_empty() && !text.contains('\''), "{language:?} {pattern}: {text}");
                if std::env::var_os("SOLIS_TARIH").is_some() {
                    println!("{language:?} | {pattern} | {text}");
                }
            }
        }
    }

    #[test]
    fn values_land_in_their_places() {
        assert_eq!(fill("{} dk", &[&5]), "5 dk");
        assert_eq!(fill("{1} for {0}{0}", &[&'a', &"b"]), "b for aa");
        assert_eq!(fill("düz", &[]), "düz");
        assert_eq!((fill("{} day{s} left", &[&1]), fill("{} day{s} left", &[&12])), ("1 day left".into(), "12 days left".into()));
    }
}
