//! Bildirimde gelen giriş kodunu bulur: "Doğrulama kodunuz 482913" gibi.
//! Yazı yalnızca o an bellekte incelenir; kod hiçbir yere yazılmaz.

/// Kodun yanında geçen sözler, küçük harfle. Kısa olanlar tek başına durmalı.
const SAID: [&str; 38] = [
    "kod", "code", "código", "codigo", "codice", "şifre", "sifre", "parola", "passcode", "password", "doğrula", "dogrula", "verif", "authenticat", "bestätigung", "sicherheits",
    "kód", "код", "пароль", "验证码", "驗證碼", "校验码", "認証", "コード", "인증", "رمز", "كود", "کد", "קוד", "कोड", "κωδικ", "รหัส", "xác minh", "kood", "koda", "cod de", "контрол", "2fa",
];
const SHORT: [&str; 4] = ["otp", "pin", "mã", "tan"];
/// Kod denen ama giriş kodu olmayanlar.
const OTHER: [&str; 16] = [
    "indirim", "kupon", "promosyon", "kampanya", "promo", "coupon", "discount", "voucher", "rabatt", "gutschein", "posta kodu", "zip code", "postal", "area code", "error code", "hata kodu",
];
/// İçinde "code" geçen ama kod haber vermeyen sözler.
const NAMES: [&str; 10] = ["vscode", "xcode", "unicode", "barcode", "barkod", "decode", "encode", "encoded", "postcode", "zipcode"];
/// Bir kartın ya da hesabın son hanelerini anlatan sözler.
const TAIL: [&str; 6] = ["ile biten", "sonu ", "son dört", "ending", "ends with", "last 4"];

struct Word {
    from: usize,
    to: usize,
    text: String,
}

/// Yazıdaki giriş kodu, boşluksuz ve çizgisiz.
pub fn find(text: &str) -> Option<String> {
    let chars: Vec<char> = text.chars().collect();
    // Küçültme harf sayısını değiştirebilir; yerler kaymasın diye tek tek.
    let low: Vec<char> = chars.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect();
    let line: String = low.iter().collect();
    if OTHER.iter().any(|w| line.contains(w)) {
        return None;
    }
    let places = said(&low);
    if places.is_empty() {
        return None;
    }
    let mut words: Vec<Word> = Vec::new();
    for (i, c) in chars.iter().enumerate() {
        if !c.is_ascii_alphanumeric() {
            continue;
        }
        match words.last_mut().filter(|w| w.to == i) {
            Some(word) => {
                word.text.push(*c);
                word.to += 1;
            }
            None => words.push(Word { from: i, to: i + 1, text: c.to_string() }),
        }
    }
    let number = |w: &Word| w.text.bytes().all(|b| b.is_ascii_digit());
    // Yan yana duran sayılar tek sayıdır: "123 456", "0532 123 45 67".
    let mut groups: Vec<Vec<&Word>> = Vec::new();
    for word in &words {
        let joins = groups.last().and_then(|g| g.last()).is_some_and(|last| number(last) && number(word) && word.from == last.to + 1 && [' ', '-', '\u{A0}'].contains(&chars[last.to]));
        match groups.last_mut().filter(|_| joins) {
            Some(group) => group.push(word),
            None => groups.push(vec![word]),
        }
    }
    let near = |from: usize, to: usize| places.iter().map(|&(a, b)| if b <= from { from - b } else { a.saturating_sub(to) }).min().unwrap_or(usize::MAX);
    groups
        .iter()
        .filter_map(|group| {
            let (first, last) = (group.first()?, group.last()?);
            let whole: String = group.iter().map(|w| w.text.as_str()).collect();
            let digits = whole.bytes().all(|b| b.is_ascii_digit());
            let fits = if digits {
                matches!(group.iter().map(|w| w.text.len()).collect::<Vec<_>>()[..], [4..=8] | [3, 3] | [4, 4])
            } else {
                // Harfli kod: büyük harf ve rakam karışık.
                (5..=8).contains(&whole.len()) && whole.bytes().any(|b| b.is_ascii_digit()) && !whole.bytes().any(|b| b.is_ascii_lowercase())
            };
            if !fits || is_amount(&chars, first.from, last.to) {
                return None;
            }
            let around: String = low[first.from.saturating_sub(14)..(last.to + 14).min(low.len())].iter().collect();
            if first.from > 0 && ['*', '•', '#'].contains(&chars[first.from - 1]) || TAIL.iter().any(|w| around.contains(w)) {
                return None;
            }
            let far = near(first.from, last.to);
            // Harfli kodlar ancak sözün hemen yanındaysa inandırıcıdır.
            if !digits && far > 6 {
                return None;
            }
            // "PIN: 1984" yıl değildir.
            let year = digits && far > 5 && whole.len() == 4 && (1900..2100).contains(&whole.parse::<u32>().ok()?);
            Some((far + if whole.len() == 6 { 0 } else { 20 } + if year { 200 } else { 0 }, whole))
        })
        .min_by_key(|(far, _)| *far)
        .filter(|(far, _)| *far < 200)
        .map(|(_, code)| code)
}

/// Verilen yerin içinde durduğu sözcük.
fn around(low: &[char], from: usize, to: usize) -> String {
    let start = (0..from).rev().take_while(|&i| low[i].is_alphanumeric()).last().unwrap_or(from);
    low[start..].iter().enumerate().take_while(|(i, c)| start + i < to || c.is_alphanumeric()).map(|(_, c)| c).collect()
}

/// Kodu haber veren sözlerin yerleri.
fn said(low: &[char]) -> Vec<(usize, usize)> {
    let mut places = Vec::new();
    for (words, alone) in [(&SAID[..], false), (&SHORT[..], true)] {
        for word in words {
            let word: Vec<char> = word.chars().collect();
            for at in 0..low.len().saturating_sub(word.len() - 1) {
                let to = at + word.len();
                let edge = |i: Option<&char>| i.is_none_or(|c| !c.is_alphanumeric());
                if low[at..to] == word[..] && !NAMES.contains(&around(low, at, to).as_str()) && (!alone || edge(at.checked_sub(1).and_then(|i| low.get(i))) && edge(low.get(to))) {
                    places.push((at, to));
                }
            }
        }
    }
    places
}

/// Para, saat, tarih ya da yüzde.
fn is_amount(chars: &[char], from: usize, to: usize) -> bool {
    let digit = |i: usize| chars.get(i).is_some_and(char::is_ascii_digit);
    let split = |i: usize| chars.get(i).is_some_and(|c| ['.', ',', ':', '/'].contains(c));
    let money = |c: Option<&char>| c.is_some_and(|c| ['₺', '$', '€', '£', '¥', '₽', '₩', '%', '+'].contains(c));
    let before = (0..from).rev().find(|&i| chars[i] != ' ');
    let after = (to..chars.len()).find(|&i| chars[i] != ' ');
    let unit: String = chars[after.unwrap_or(chars.len())..].iter().take_while(|c| c.is_alphabetic()).flat_map(|c| c.to_lowercase()).collect();
    split(to) && digit(to + 1)
        || from >= 2 && split(from - 1) && digit(from - 2)
        || money(before.map(|i| &chars[i]))
        || money(after.map(|i| &chars[i]))
        || ["tl", "try", "usd", "eur", "gbp", "lira", "euro", "dolar"].contains(&unit.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_found() {
        for (text, code) in [
            ("Doğrulama kodunuz 482913", "482913"),
            ("482913 is your verification code.", "482913"),
            ("G-739201 is your Google verification code", "739201"),
            ("Your code is 123-456. Don't share it.", "123456"),
            ("Steam Guard kodun: 7KX9P", "7KX9P"),
            ("Giriş kodu 4821, 3 dakika geçerlidir.", "4821"),
            ("1.250,00 TL tutarındaki işlem için şifreniz 771204", "771204"),
            ("Ihr Sicherheitscode lautet 90 21 554-1 oder 553201", "553201"),
            ("您的验证码是 665544，请勿泄露", "665544"),
            ("PIN: 9034", "9034"),
            ("PIN: 1984", "1984"),
            ("Doğrulama kodunuz 1984", "1984"),
            ("İşlem 31.12.2026 20:15, onay kodu: 118822", "118822"),
        ] {
            assert_eq!(find(text).as_deref(), Some(code), "{text}");
        }
    }

    #[test]
    fn other_numbers_are_left_alone() {
        for text in [
            "Toplantı 14:30'da, oda 482913",
            "Yeni yıl indirim kodu: 202700",
            "Şifreni 0532 123 45 67 numarasından yenileyebilirsin",
            "Kart şifren değişti, 1234 ile biten kart",
            "Kodu inceledim, 2026 planına ekledim",
            "Kod yazarken 15000 TL kazan",
            "Code offer: 5000 usd",
            "VSCode 2026X5 is ready",
            "Barcode 482913 scanned",
            "Your password was changed",
            "Shipping 1234 boxes",
            "",
        ] {
            assert_eq!(find(text), None, "{text}");
        }
    }
}
