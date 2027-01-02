//! Sürüm notları: yayın sayfasındaki `release.md` programın içine gömülür, böylece
//! Ayarlar'daki liste internetsiz ve çalışan sürümle uyumlu olur.

use std::fs;

use crate::notice::News;
use crate::studio::Page;
use crate::update::VERSION;
use crate::{App, autostart, config, on_app};

const NOTES: &str = include_str!("../.github/release.md");
/// Notları en son gösterilen sürümün tutulduğu dosya.
const SEEN: &str = "notes.seen";

pub struct Version {
    pub number: &'static str,
    /// Satır ve madde olup olmadığı.
    pub lines: Vec<(String, bool)>,
}

/// `[ad](adres)` yalnızca ada iner, yıldız ve ters tırnak düşer.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("](") {
        let Some((_, after)) = after.split_once(')') else { break };
        out.push_str(&before.replacen('[', "", 1));
        rest = after;
    }
    out.push_str(rest);
    out.replace("**", "").replace('*', "").replace('`', "")
}

fn read(notes: &'static str) -> Vec<Version> {
    let mut versions: Vec<Version> = Vec::new();
    for line in notes.lines().map(str::trim) {
        if let Some(number) = line.strip_prefix("### New in ") {
            versions.push(Version { number, lines: Vec::new() });
        } else if let Some(version) = versions.last_mut() {
            // Dosyanın sonundaki not hiçbir sürümün değildir.
            if line.starts_with("For Windows") {
                break;
            }
            if !line.is_empty() {
                let item = line.strip_prefix("- ");
                version.lines.push((plain(item.unwrap_or(line)), item.is_some()));
            }
        }
    }
    versions
}

pub fn versions() -> Vec<Version> {
    read(NOTES)
}

/// Güncellemeden sonraki ilk açılışta bir kez haber verir.
pub fn announce(first: bool) {
    let Ok(mark) = config::dir().map(|dir| dir.join(SEEN)) else { return };
    let seen = fs::read_to_string(&mark).unwrap_or_default();
    // Deneme kopyası kurulu olanın haberini harcamasın.
    if !autostart::testing() && seen != VERSION {
        let _ = fs::write(&mark, VERSION);
    }
    if first || seen == VERSION {
        return;
    }
    slint::Timer::single_shot(std::time::Duration::from_secs(5), || {
        on_app(|app| {
            let open: crate::notice::Action = Box::new(|app: &App| app.studio.open(app, Page::Notes));
            let news = News { glyph: "\u{E789}", name: trf!("{} sürümüne güncellendi", VERSION), detail: "Solis".into(), action: Some((crate::lang::tr("Yenilikler"), open)), long: true, ..Default::default() };
            app.notice.show(app, news);
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_are_split_by_version() {
        let found = read("intro\n### New in 2.0\n\n- **A:** see [site](https://x) now\nplain *line*\n### New in 1.0\n- b\n\nFor Windows 11\n- no");
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].number, "2.0");
        assert_eq!(found[0].lines, [("A: see site now".to_owned(), true), ("plain line".to_owned(), false)]);
        assert_eq!(found[1].lines, [("b".to_owned(), true)]);
    }

    #[test]
    fn shipped_notes_can_be_read() {
        let found = versions();
        assert!(found.len() > 20);
        assert!(found.iter().all(|version| !version.lines.is_empty()));
    }
}
