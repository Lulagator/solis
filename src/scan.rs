//! Ekrandaki QR kodu okur, kopyalanan yazıdan QR kod yapar. İkisi de
//! bilgisayarda olur, hiçbir yere bağlanmaz.

use std::sync::Arc;

use slint::Timer;

use crate::clipboard::{self, Copied};
use crate::lang::tr;
use crate::notice::News;
use crate::shot::Shot;
use crate::widgets::Kind;
use crate::{App, catalog, launch, lens, on_app, qr};

/// Bundan uzun yazının kodu telefonla okunamayacak kadar sıklaşır.
const LONGEST: usize = 800;

fn news(name: impl Into<String>, detail: impl Into<String>) -> News {
    News { glyph: "\u{ED14}", name: name.into(), detail: detail.into(), hue: Kind::ReadQr.info().hue, ..Default::default() }
}

/// Kodun içindeki, ne olduğuna göre.
#[derive(Debug, PartialEq)]
enum Found {
    Link(String),
    /// Kablosuz ağ: adı ve şifresi.
    Wifi(String, String),
    Text(String),
}

/// `https://banka.com@baska.com` başka.com'a gider: önünde ad ya da şifre
/// taşıyan bağlantının asıl gittiği yer.
fn site(link: &str) -> Option<String> {
    let host = link.split_once("://")?.1.split(['/', '?', '#', '\\']).next()?;
    Some(host.rsplit_once('@')?.1.to_owned())
}

/// Telefondaki kod üretenin anahtarı da gizlidir.
fn is_secret(text: &str) -> bool {
    text.trim().to_lowercase().starts_with("otpauth") || text.lines().any(clipboard::looks_secret)
}

fn sort(text: &str) -> Found {
    let lower = text.trim().to_lowercase();
    if lower.starts_with("https://") || lower.starts_with("http://") {
        // Yazının yönünü değiştiren görünmez işaretler adresi başka gösterebilir.
        let hidden = |c: &char| c.is_control() || matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}');
        return Found::Link(text.trim().chars().filter(|c| !hidden(c)).collect());
    }
    if let Some(rest) = text.trim().get(5..).filter(|_| lower.starts_with("wifi:")) {
        // Alanlar noktalı virgülle ayrılır; adın içindeki işaretlerin önünde ters bölü durur.
        let (mut fields, mut plain) = (vec![String::new()], false);
        for c in rest.chars() {
            match c {
                '\\' if !plain => plain = true,
                ';' if !plain => fields.push(String::new()),
                _ => {
                    fields.last_mut().unwrap().push(c);
                    plain = false;
                }
            }
        }
        let field = |name: &str| fields.iter().find_map(|f| f.strip_prefix(name)).unwrap_or_default().to_owned();
        return Found::Wifi(field("S:"), field("P:"));
    }
    Found::Text(text.to_owned())
}

pub fn read(app: &App) {
    app.close_popups();
    // Kapanan pencereler görüntüye girmesin.
    Timer::single_shot(lens::SETTLE, || {
        catalog::worker(|| {
            let area = lens::all_screens();
            let found = lens::grab(area).map(|mut pixels| {
                pixels.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.swap(0, 2));
                qr::read(&pixels, (area.right - area.left) as usize, (area.bottom - area.top) as usize)
            });
            on_app(move |app| show(app, found.unwrap_or_default()));
        });
    });
}

fn show(app: &App, found: Vec<String>) {
    let Some(text) = found.first() else {
        return app.notice.show(app, news(tr("QR kod bulunamadı"), tr("Kod ekranda tam görünsün, biraz büyütüp yeniden dene")));
    };
    let copy = |text: &str, secret: bool| if secret { clipboard::set_secret(text) } else { clipboard::set(text) };
    let (told, copied) = match sort(text) {
        // Nereye gittiği görünür; kendiliğinden açılmaz.
        Found::Link(link) => {
            let site = site(&link);
            let copied = copy(&link, site.is_some() || clipboard::looks_secret(&link));
            let shown = site.unwrap_or_else(|| link.clone());
            (News { action: Some((tr("Aç"), Box::new(move |_| launch(&link)))), ..news(shown, tr("QR koddaki bağlantı kopyalandı")) }, copied)
        }
        Found::Wifi(name, key) if key.is_empty() => (news(name, tr("Şifresiz kablosuz ağ")), Ok(())),
        Found::Wifi(name, key) => (news(name, tr("Kablosuz ağın şifresi kopyalandı")), copy(&key, true)),
        Found::Text(text) => {
            let secret = is_secret(&text);
            let shown = if secret { String::new() } else { text.lines().next().unwrap_or_default().chars().take(80).collect() };
            (news(tr("QR koddaki yazı kopyalandı"), shown), copy(&text, secret))
        }
    };
    if let Err(e) = copied {
        crate::log(&format!("QR koddaki yazı kopyalanamadı: {e}"));
    }
    app.notice.show(app, told);
}

pub fn make_copied() {
    catalog::worker(|| {
        let copied = clipboard::read();
        on_app(move |app| match copied {
            Some((Copied::Text(text, _), ..)) => make(app, &text),
            _ => app.notice.show(app, news(tr("Önce bir bağlantı ya da yazı kopyala"), tr("Sonra QR koda çevrilir"))),
        });
    });
}

pub fn make(app: &App, text: &str) {
    app.close_popups();
    let shot = (text.len() <= LONGEST).then(|| qr::encode(text.trim())).flatten().and_then(|code| {
        let (side, pixels) = qr::picture(&code, 10);
        Shot::of(&pixels, side as u32, side as u32)
    });
    match shot {
        Some(shot) => app.capture.show_code(app, Arc::new(shot)),
        None => app.notice.show(app, news(tr("Bu yazı QR kod için çok uzun"), "")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_cannot_hide_where_they_go() {
        assert_eq!(site("https://github.com@evil.example/a"), Some("evil.example".into()));
        assert_eq!(site("https://a.com/x@y"), None);
        assert_eq!(sort("https://a.com/\u{202E}b\nc"), Found::Link("https://a.com/bc".into()));
    }

    #[test]
    fn keys_stay_out_of_the_history() {
        assert!(is_secret("OTPAUTH://totp/Banka?secret=JBSWY3DPEHPK3PXP") && is_secret("Hesap\nMyP@ssw0rd"));
        assert!(!is_secret("Merhaba dünya"));
    }

    #[test]
    fn what_is_inside_is_understood() {
        assert_eq!(sort(" HTTPS://a.com/b "), Found::Link("HTTPS://a.com/b".into()));
        assert_eq!(sort("WIFI:T:WPA;S:Ev\\;im;P:a\\\\b\\:c;;"), Found::Wifi("Ev;im".into(), "a\\b:c".into()));
        assert_eq!(sort("wifi:S:Kafe;;"), Found::Wifi("Kafe".into(), String::new()));
        // Tarayıcıdan başka bir şey açtıracak bağlantı yalnızca yazıdır.
        for text in ["file:///C:/x.exe", "ms-settings:", "merhaba"] {
            assert_eq!(sort(text), Found::Text(text.into()));
        }
    }
}
