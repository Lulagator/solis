//! Saatin okunuşu, Türkçe dışındaki dillerde.

use std::cell::RefCell;

use crate::config::Language;

pub fn time(language: Language, hour: u32, minute: u32) -> String {
    match language {
        Language::German => german(hour, minute),
        Language::Spanish => spanish(hour, minute),
        Language::French => french(hour, minute),
        Language::Portuguese => portuguese(hour, minute),
        Language::Russian => russian(hour, minute),
        Language::Arabic => arabic(hour, minute),
        Language::Persian => persian(hour, minute),
        Language::Chinese => chinese(hour, minute),
        Language::Korean => korean(hour, minute),
        Language::English => english(hour, minute),
        _ => match listed(language) {
            Some(own) if minute == 0 => own.sharp[hour as usize].into(),
            Some(own) => format!("{}{}{}", own.hours[hour as usize], own.between, own.minutes[minute as usize - 1]),
            None => format!("{hour:02}:{minute:02}"),
        },
    }
}

/// Okunuşu kurala değil listeye dayanan dillerin sözcükleri.
#[derive(Clone, Copy)]
struct Listed {
    /// Tam saatler, gece yarısından başlayarak.
    sharp: &'static [&'static str],
    /// Dakikadan önceki hali.
    hours: &'static [&'static str],
    between: &'static str,
    /// Birden elli dokuza.
    minutes: &'static [&'static str],
    /// Kuzeyden başlayıp saat yönünde sekiz yön.
    compass: &'static [&'static str],
}


fn listed(language: Language) -> Option<Listed> {
    // Bir dili bir kez açmak yeter.
    thread_local!(static READ: RefCell<Vec<(Language, Option<Listed>)>> = const { RefCell::new(Vec::new()) });
    if let Some(own) = READ.with_borrow(|read| read.iter().find(|(read, _)| *read == language).map(|(_, own)| *own)) {
        return own;
    }
    let all = crate::packed::text(packed!("spoken"));
    let own = all.lines().find_map(|line| line.strip_prefix(language.id())?.strip_prefix('|')).and_then(|line| {
        let line: &'static str = line.to_owned().leak();
        let mut parts = line.split('|');
        let mut list = || parts.next().map(|part| &*part.split(';').collect::<Vec<_>>().leak());
        Some(Listed { sharp: list()?, hours: list()?, between: list()?[0], minutes: list()?, compass: list()? })
    });
    READ.with_borrow_mut(|read| read.push((language, own)));
    own
}

pub fn compass(language: Language, at: usize) -> &'static str {
    listed(language).map_or(["N", "NE", "E", "SE", "S", "SW", "W", "NW"][at], |own| own.compass[at])
}

/// 12 saatlik okunuş: gece yarısı ve öğlen 12'dir.
fn twelve(hour: u32) -> u32 {
    if hour.is_multiple_of(12) { 12 } else { hour % 12 }
}

/// 20'ye kadar tek kelime, sonrası onlar ve birler.
fn number(n: u32, small: &[&str; 20], tens: &[&str; 6], and: &str) -> String {
    match (n, n % 10) {
        (0..20, _) => small[n as usize].to_owned(),
        (_, 0) => tens[n as usize / 10].to_owned(),
        (_, one) => format!("{}{and}{}", tens[n as usize / 10], small[one as usize]),
    }
}

fn english(hour: u32, minute: u32) -> String {
    const SMALL: [&str; 20] = [
        "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen", "fourteen",
        "fifteen", "sixteen", "seventeen", "eighteen", "nineteen",
    ];
    const TENS: [&str; 6] = ["", "", "twenty", "thirty", "forty", "fifty"];
    let say = |n| number(n, &SMALL, &TENS, " ");
    let hours = say(twelve(hour));
    match (hour, minute) {
        (0, 0) => "midnight".into(),
        (_, 0) => format!("{hours} o'clock"),
        (_, 1..10) => format!("{hours} oh {}", say(minute)),
        _ => format!("{hours} {}", say(minute)),
    }
}

fn german(hour: u32, minute: u32) -> String {
    const SMALL: [&str; 20] = [
        "null", "eins", "zwei", "drei", "vier", "fünf", "sechs", "sieben", "acht", "neun", "zehn", "elf", "zwölf", "dreizehn", "vierzehn",
        "fünfzehn", "sechzehn", "siebzehn", "achtzehn", "neunzehn",
    ];
    const TENS: [&str; 6] = ["", "", "zwanzig", "dreißig", "vierzig", "fünfzig"];
    // Birler önce söylenir: "fünfundzwanzig", ama "einundzwanzig".
    let say = |n: u32| match (n, n % 10) {
        (0..20, _) => SMALL[n as usize].to_owned(),
        (_, 0) => TENS[n as usize / 10].to_owned(),
        (_, 1) => format!("einund{}", TENS[n as usize / 10]),
        (_, one) => format!("{}und{}", SMALL[one as usize], TENS[n as usize / 10]),
    };
    let hours = if hour == 1 { "ein".to_owned() } else { say(hour) };
    match (hour, minute) {
        (0, 0) => "Mitternacht".into(),
        (_, 0) => format!("{hours} Uhr"),
        _ => format!("{hours} Uhr {}", say(minute)),
    }
}

fn spanish(hour: u32, minute: u32) -> String {
    const SMALL: [&str; 20] = [
        "cero", "uno", "dos", "tres", "cuatro", "cinco", "seis", "siete", "ocho", "nueve", "diez", "once", "doce", "trece", "catorce",
        "quince", "dieciséis", "diecisiete", "dieciocho", "diecinueve",
    ];
    const TWENTIES: [&str; 10] = [
        "veinte", "veintiuno", "veintidós", "veintitrés", "veinticuatro", "veinticinco", "veintiséis", "veintisiete", "veintiocho", "veintinueve",
    ];
    const TENS: [&str; 6] = ["", "", "", "treinta", "cuarenta", "cincuenta"];
    let say = |n: u32| if (20..30).contains(&n) { TWENTIES[n as usize - 20].to_owned() } else { number(n, &SMALL, &TENS, " y ") };
    let hours = if twelve(hour) == 1 { "la una".to_owned() } else { format!("las {}", say(twelve(hour))) };
    match (hour, minute) {
        (0, 0) => "medianoche".into(),
        (_, 0) => format!("{hours} en punto"),
        (_, 15) => format!("{hours} y cuarto"),
        (_, 30) => format!("{hours} y media"),
        _ => format!("{hours} y {}", say(minute)),
    }
}

fn french(hour: u32, minute: u32) -> String {
    const SMALL: [&str; 20] = [
        "zéro", "une", "deux", "trois", "quatre", "cinq", "six", "sept", "huit", "neuf", "dix", "onze", "douze", "treize", "quatorze",
        "quinze", "seize", "dix-sept", "dix-huit", "dix-neuf",
    ];
    const TENS: [&str; 6] = ["", "", "vingt", "trente", "quarante", "cinquante"];
    let say = |n: u32| number(n, &SMALL, &TENS, if n % 10 == 1 { " et " } else { "-" });
    let hours = format!("{} heure{}", say(hour), if hour < 2 { "" } else { "s" });
    match (hour, minute) {
        (0, 0) => "minuit".into(),
        (12, 0) => "midi".into(),
        (_, 0) => hours,
        _ => format!("{hours} {}", say(minute)),
    }
}

fn portuguese(hour: u32, minute: u32) -> String {
    const SMALL: [&str; 20] = [
        "zero", "um", "dois", "três", "quatro", "cinco", "seis", "sete", "oito", "nove", "dez", "onze", "doze", "treze", "catorze", "quinze",
        "dezesseis", "dezessete", "dezoito", "dezenove",
    ];
    const TENS: [&str; 6] = ["", "", "vinte", "trinta", "quarenta", "cinquenta"];
    let say = |n| number(n, &SMALL, &TENS, " e ");
    // "Hora" dişildir.
    let hours = match hour {
        0 => "zero hora".to_owned(),
        1 => "uma hora".to_owned(),
        2 => "duas horas".to_owned(),
        21 => "vinte e uma horas".to_owned(),
        22 => "vinte e duas horas".to_owned(),
        _ => format!("{} horas", say(hour)),
    };
    match (hour, minute) {
        (0, 0) => "meia-noite".into(),
        (12, 0) => "meio-dia".into(),
        (_, 0) => hours,
        (_, 30) => format!("{hours} e meia"),
        _ => format!("{hours} e {}", say(minute)),
    }
}

fn russian(hour: u32, minute: u32) -> String {
    const SMALL: [&str; 20] = [
        "ноль", "один", "два", "три", "четыре", "пять", "шесть", "семь", "восемь", "девять", "десять", "одиннадцать", "двенадцать",
        "тринадцать", "четырнадцать", "пятнадцать", "шестнадцать", "семнадцать", "восемнадцать", "девятнадцать",
    ];
    const TENS: [&str; 6] = ["", "", "двадцать", "тридцать", "сорок", "пятьдесят"];
    let say = |n| number(n, &SMALL, &TENS, " ");
    match (hour, minute) {
        (0, 0) => "полночь".into(),
        (_, 0) => format!("{} ноль-ноль", say(hour)),
        (_, 1..10) => format!("{} ноль {}", say(hour), say(minute)),
        _ => format!("{} {}", say(hour), say(minute)),
    }
}

fn arabic(hour: u32, minute: u32) -> String {
    const HOURS: [&str; 13] = [
        "", "الواحدة", "الثانية", "الثالثة", "الرابعة", "الخامسة", "السادسة", "السابعة", "الثامنة", "التاسعة", "العاشرة", "الحادية عشرة",
        "الثانية عشرة",
    ];
    const ONES: [&str; 11] = ["", "إحدى", "اثنتان", "ثلاث", "أربع", "خمس", "ست", "سبع", "ثماني", "تسع", "عشر"];
    const TENS: [&str; 6] = ["", "", "عشرون", "ثلاثون", "أربعون", "خمسون"];
    let hours = HOURS[twelve(hour) as usize];
    let one = ONES[minute as usize % 10];
    match minute {
        0 if hour == 0 => "منتصف الليل".into(),
        0 => format!("{hours} تمامًا"),
        1 => format!("{hours} ودقيقة"),
        2 => format!("{hours} ودقيقتان"),
        3..=10 => format!("{hours} و{} دقائق", ONES[minute as usize]),
        12 => format!("{hours} واثنتا عشرة دقيقة"),
        15 => format!("{hours} والربع"),
        11..20 => format!("{hours} و{one} عشرة دقيقة"),
        30 => format!("{hours} والنصف"),
        _ if minute.is_multiple_of(10) => format!("{hours} و{} دقيقة", TENS[minute as usize / 10]),
        // "ثماني" sayı tek başına kalınca kısalır.
        _ if minute % 10 == 8 => format!("{hours} وثمانٍ و{} دقيقة", TENS[minute as usize / 10]),
        _ => format!("{hours} و{one} و{} دقيقة", TENS[minute as usize / 10]),
    }
}

fn persian(hour: u32, minute: u32) -> String {
    const SMALL: [&str; 20] = [
        "صفر", "یک", "دو", "سه", "چهار", "پنج", "شش", "هفت", "هشت", "نه", "ده", "یازده", "دوازده", "سیزده", "چهارده", "پانزده", "شانزده",
        "هفده", "هجده", "نوزده",
    ];
    const TENS: [&str; 6] = ["", "", "بیست", "سی", "چهل", "پنجاه"];
    let say = |n| number(n, &SMALL, &TENS, " و ");
    match (hour, minute) {
        (0, 0) => "نیمه‌شب".into(),
        (_, 0) => format!("ساعت {}", say(hour)),
        (_, 30) => format!("{} و نیم", say(hour)),
        _ => format!("{} و {} دقیقه", say(hour), say(minute)),
    }
}

fn chinese(hour: u32, minute: u32) -> String {
    const ONES: [&str; 10] = ["", "一", "二", "三", "四", "五", "六", "七", "八", "九"];
    const TENS: [&str; 6] = ["", "十", "二十", "三十", "四十", "五十"];
    let say = |n: u32| format!("{}{}", TENS[n as usize / 10], ONES[n as usize % 10]);
    let hours = match hour {
        0 => "零".to_owned(),
        2 => "两".to_owned(),
        _ => say(hour),
    };
    match (hour, minute) {
        (0, 0) => "午夜".into(),
        (_, 0) => format!("{hours}点整"),
        (_, 30) => format!("{hours}点半"),
        (_, 1..10) => format!("{hours}点零{}分", say(minute)),
        _ => format!("{hours}点{}分", say(minute)),
    }
}

/// Saat Korece sayılarla, dakika Çince kökenli sayılarla söylenir.
fn korean(hour: u32, minute: u32) -> String {
    const HOURS: [&str; 13] = ["", "한", "두", "세", "네", "다섯", "여섯", "일곱", "여덟", "아홉", "열", "열한", "열두"];
    const ONES: [&str; 10] = ["", "일", "이", "삼", "사", "오", "육", "칠", "팔", "구"];
    const TENS: [&str; 6] = ["", "십", "이십", "삼십", "사십", "오십"];
    let hours = HOURS[twelve(hour) as usize];
    match (hour, minute) {
        (0, 0) => "자정".into(),
        (12, 0) => "정오".into(),
        (_, 0) => format!("{hours} 시 정각"),
        (_, 30) => format!("{hours} 시 반"),
        _ => format!("{hours} 시 {}{} 분", TENS[minute as usize / 10], ONES[minute as usize % 10]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_are_whole() {
        for line in include_str!("spoken.txt").lines() {
            let language = Language::ALL.iter().copied().find(|l| Some(l.id()) == line.split('|').next()).unwrap();
            let own = listed(language).unwrap();
            assert_eq!([own.sharp.len(), own.hours.len(), own.minutes.len(), own.compass.len()], [24, 24, 59, 8], "{language:?}");
            // Aynı saat ya da dakika iki kez yazılmış olmasın.
            let distinct = |list: &[&str]| list.iter().collect::<std::collections::HashSet<_>>().len();
            assert_eq!(distinct(own.minutes), 59, "{language:?}");
            assert_eq!(distinct(own.compass), 8, "{language:?}");
            assert!(distinct(own.hours) >= 12 && distinct(own.sharp) >= 12, "{language:?}");
        }
    }

    #[test]
    fn every_language_reads_the_clock_its_own_way() {
        use Language::*;
        let read = |hour, minute| [English, German, Spanish, French, Portuguese, Russian, Arabic, Persian, Chinese, Korean].iter().map(|l| time(*l, hour, minute)).collect::<Vec<_>>();
        assert_eq!(
            read(14, 25),
            [
                "two twenty five",
                "vierzehn Uhr fünfundzwanzig",
                "las dos y veinticinco",
                "quatorze heures vingt-cinq",
                "catorze horas e vinte e cinco",
                "четырнадцать двадцать пять",
                "الثانية وخمس وعشرون دقيقة",
                "چهارده و بیست و پنج دقیقه",
                "十四点二十五分",
                "두 시 이십오 분",
            ]
        );
        assert_eq!(read(1, 0)[1..5], ["ein Uhr", "la una en punto", "une heure", "uma hora"]);
        assert_eq!((read(21, 31)[1].as_str(), read(21, 31)[3].as_str()), ("einundzwanzig Uhr einunddreißig", "vingt et une heures trente et une"));
        assert_eq!((read(2, 5)[8].as_str(), read(9, 5)[0].as_str(), read(0, 0)[0].as_str()), ("两点零五分", "nine oh five", "midnight"));
        for hour in 0..24 {
            for minute in 0..60 {
                for language in &Language::ALL[2..] {
                    let text = time(*language, hour, minute);
                    assert!(!text.is_empty() && !text.contains("  ") && text.trim() == text && !text.contains(':'), "{language:?} {hour}:{minute}: {text}");
                }
            }
        }
    }
}
