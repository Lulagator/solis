//! GIF'ler, kimseden anahtar ya da hesap istemeden. Aranan yazı bilgisayardan
//! çıkmaz: Solis onu kendi listesinde arar, sitelerden yalnızca uyan çizimi ister.
//! Hareketli emojiler Google'ın Noto çizimleri, capsler Imgflip'in en çok
//! kullanılanları, tepkiler OtakuGIFs'ten, kediler ve köpekler TheCatAPI'dendir.
//!
//! KLIPY'nin verdiği anahtarla derlenen Solis'te onun sonuçları da eklenir;
//! o zaman aranan yazı KLIPY'ye gider.

use std::io::Cursor;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use image::AnimationDecoder;
use image::codecs::gif::{GifDecoder, GifEncoder, Repeat};
use image::codecs::webp::WebPDecoder;
use image::{Delay, Frame, ImageDecoder, RgbaImage};
use serde_json::Value;
use slint::{Rgba8Pixel, SharedPixelBuffer};

use crate::http::{Call, encode};
use crate::lang::{self, tr};
use crate::matching::fold;
use crate::{emoji, film, vault};

const HOST: &str = "api.klipy.com";
/// Solis'in KLIPY'deki kaydı. Kodda durmaz, derleyen ortamdan gelir.
const KEY: Option<&str> = option_env!("SOLIS_GIF_KEY");
/// Oynatılan önizlemenin en çok bu kadar karesi açılır; kenarları da bu kadar olur.
const FRAMES: usize = 90;
const SIDE: u32 = 260;
/// Videodan yapılan GIF'in uzun kenarı. Sohbet uygulamaları daha büyüğünü zaten küçültür.
const PASTED: u32 = 360;

const MEMES: &str = "api.imgflip.com";
const REACTIONS: &str = "api.otakugifs.xyz";
/// Bir aramada OtakuGIFs'e en çok bu kadar sorulur; her cevap tek GIF'tir.
const ASKED: usize = 8;

#[derive(Clone, Debug, PartialEq)]
pub struct Gif {
    /// Duran hali, üstüne gelince oynayan hali ve yapıştırılan dosyanın adresleri.
    pub still: String,
    pub small: String,
    pub full: String,
    /// Boyunun enine oranı.
    pub ratio: f32,
    pub name: String,
}

/// Kullanıcıdan istenmez. Eski sürümde kendi anahtarını eklemiş olanınki
/// çalışmaya devam eder.
fn key() -> Option<String> {
    KEY.map(str::trim).filter(|key| !key.is_empty()).map(str::to_owned).or_else(|| vault::read("gif"))
}

fn locale() -> String {
    let mut parts = lang::locale().split('-');
    let code = parts.next().unwrap_or_default();
    let land = if code == "ar" { "SA" } else { parts.next_back().unwrap_or_default() };
    format!("{code}_{land}")
}

/// Aranan yoksa öne çıkanlar. Bekletir.
pub fn find(query: &str) -> Vec<Gif> {
    let words = fold(query);
    let words: Vec<&str> = words.split_whitespace().collect();
    let kinds = reactions(&words);
    std::thread::scope(|scope| {
        let paid = scope.spawn(|| key().and_then(|key| klipy(&key, query).ok()).unwrap_or_default());
        let memes = scope.spawn(|| memes(&words, &kinds));
        let cats = scope.spawn(|| pets(&words, "thecatapi", &["kedi", "cat", "kitten", "miyav", "meow", "hayvan", "animal"]));
        let dogs = scope.spawn(|| pets(&words, "thedogapi", &["kopek", "dog", "puppy", "hav", "hayvan", "animal"]));
        let asked: Vec<_> = kinds.iter().cycle().take(if kinds.is_empty() { 0 } else { ASKED }).map(|kind| scope.spawn(move || reaction(kind))).collect();
        let mut faces: Vec<Gif> = Vec::new();
        for gif in asked.into_iter().filter_map(|one| one.join().ok()?) {
            if faces.iter().all(|old| old.full != gif.full) {
                faces.push(gif);
            }
        }
        let paid = paid.join().unwrap_or_default();
        let sources = [faces, memes.join().unwrap_or_default(), cats.join().unwrap_or_default(), dogs.join().unwrap_or_default(), stickers(query)];
        paid.into_iter().chain(mixed(sources)).collect()
    })
}

/// Kaynaklardan sırayla birer tane: biri uzunsa ötekiler altında kaybolmaz.
fn mixed<const N: usize>(sources: [Vec<Gif>; N]) -> Vec<Gif> {
    let mut sources = sources.map(Vec::into_iter);
    let mut all = Vec::new();
    loop {
        let before = all.len();
        all.extend(sources.iter_mut().filter_map(Iterator::next));
        if all.len() == before {
            return all;
        }
    }
}

/// Google'ın hareketli emojileri, en sevilenden başlayarak.
fn stickers(query: &str) -> Vec<Gif> {
    let one = |(code, name): (&str, &str)| {
        let file = |file: &str| format!("https://fonts.gstatic.com/s/e/notoemoji/latest/{code}/{file}");
        Gif { still: file("128.png"), small: file("512.gif"), full: file("512.gif"), ratio: 1.0, name: format!("{name} · Google Noto") }
    };
    emoji::moving(&fold(query)).into_iter().map(one).collect()
}

/// OtakuGIFs'in tepkileri: adresteki adı, Türkçesi ve aranırken uyan sözcükler.
struct Reaction {
    code: &'static str,
    turkish: &'static str,
    words: String,
}

fn every_reaction() -> impl Iterator<Item = Reaction> {
    include_str!("reactions.txt").lines().filter_map(|line| {
        let mut parts = line.split('\t');
        let (code, turkish, more) = (parts.next()?, parts.next()?, parts.next()?);
        Some(Reaction { code, turkish, words: format!(" {code} {} {}", fold(turkish), fold(more)) })
    })
}

/// Uyan tepkiler. Aranan yoksa her açılışta başka birkaçı gelir.
fn reactions(words: &[&str]) -> Vec<Reaction> {
    if words.is_empty() {
        let all: Vec<_> = every_reaction().collect();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.subsec_micros() as usize);
        let count = all.len();
        return all.into_iter().skip(now % (count - ASKED)).take(ASKED).collect();
    }
    every_reaction().filter(|r| words.iter().all(|w| r.words.contains(&format!(" {w}")))).take(4).collect()
}

fn reaction(kind: &Reaction) -> Option<Gif> {
    let path = format!("/gif?reaction={}&format=gif", kind.code);
    let (_, body) = Call { host: REACTIONS, path: &path, ..Default::default() }.send().ok()?;
    let url = serde_json::from_str::<Value>(&body).ok()?["url"].as_str().filter(|url| url.starts_with("https://"))?.to_owned();
    let name = if lang::code() == "tr" { kind.turkish } else { kind.code };
    Some(Gif { still: url.clone(), small: url.clone(), full: url, ratio: 0.62, name: format!("{name} · OtakuGIFs") })
}

/// Imgflip'in o an en çok kullanılan yüz hareketli capsi. Liste bir kez iner.
fn memes(words: &[&str], kinds: &[Reaction]) -> Vec<Gif> {
    static LIST: Mutex<Vec<Gif>> = Mutex::new(Vec::new());
    let Ok(mut list) = LIST.lock() else { return Vec::new() };
    if list.is_empty() {
        let answer = Call { host: MEMES, path: "/get_memes?type=gif", ..Default::default() }.send();
        *list = answer.map(|(_, body)| parse_memes(&body)).unwrap_or_default();
    }
    // "ağlama" yazan "crying" adlı capsi de bulsun.
    let english: Vec<&str> = if words.is_empty() { Vec::new() } else { kinds.iter().map(|kind| kind.code).collect() };
    let fits = |gif: &&Gif| {
        let name = format!(" {}", fold(&gif.name));
        words.iter().all(|w| name.contains(&format!(" {w}"))) || english.iter().any(|w| name.contains(&format!(" {w}")))
    };
    list.iter().filter(fits).cloned().collect()
}

fn parse_memes(body: &str) -> Vec<Gif> {
    let answer: Value = serde_json::from_str(body).unwrap_or_default();
    let one = |meme: &Value| {
        let url = meme["url"].as_str().filter(|url| url.starts_with("https://") && url.ends_with(".mp4"))?;
        let name = meme["name"].as_str()?;
        // Bir savaş suçlusunun konuşması eğlence olsun diye önerilmez.
        (!fold(name).contains("hitler")).then(|| Gif { still: url.into(), small: url.into(), full: url.into(), ratio: ratio(meme), name: format!("{name} · Imgflip") })
    };
    answer["data"]["memes"].as_array().into_iter().flatten().filter_map(one).collect()
}

/// Kedi ve köpek GIF'leri; arandıysa ya da hiçbir şey aranmıyorsa.
fn pets(words: &[&str], site: &str, names: &[&str]) -> Vec<Gif> {
    if !words.is_empty() && !words.iter().any(|w| names.iter().any(|name| w.starts_with(name))) {
        return Vec::new();
    }
    let host = format!("api.{site}.com");
    let Ok((200, body)) = (Call { host: &host, path: "/v1/images/search?mime_types=gif&limit=10", ..Default::default() }).send() else { return Vec::new() };
    let name = if lang::code() == "tr" { names[0].replace("kopek", "köpek") } else { names[1].into() };
    let one = |pet: &Value| {
        let url = pet["url"].as_str().filter(|url| url.starts_with("https://") && url.ends_with(".gif"))?;
        Some(Gif { still: url.into(), small: url.into(), full: url.into(), ratio: ratio(pet), name: format!("{name} · {site}") })
    };
    serde_json::from_str::<Vec<Value>>(&body).unwrap_or_default().iter().filter_map(one).collect()
}

/// Boyunun enine oranı; cevapta yazmıyorsa alışılmışı.
fn ratio(size: &Value) -> f32 {
    let side = |name: &str| size[name].as_f64().filter(|v| *v > 0.0);
    side("width").zip(side("height")).map_or(0.75, |(w, h)| (h / w) as f32).clamp(0.4, 1.8)
}

fn klipy(key: &str, query: &str) -> Result<Vec<Gif>, String> {
    let what = if query.is_empty() { "trending?".into() } else { format!("search?q={}&", encode(query)) };
    let path = format!("/api/v1/{}/gifs/{what}per_page=24&content_filter=medium&locale={}", encode(key), locale());
    let (status, body) = Call { host: HOST, path: &path, ..Default::default() }.send()?;
    if status == 200 { Ok(parse(&body)) } else { Err(trf!("{} {} döndürdü", HOST, status)) }
}

fn parse(body: &str) -> Vec<Gif> {
    let Ok(answer) = serde_json::from_str::<Value>(body) else { return Vec::new() };
    let items = answer["data"]["data"].as_array().or_else(|| answer["data"].as_array());
    items.into_iter().flatten().filter_map(gif).collect()
}

/// Dosyası olmayan satırlar, reklamlar gibi, atlanır.
fn gif(item: &Value) -> Option<Gif> {
    let files = [&item["file"], &item["files"]].into_iter().find(|f| f.is_object())?;
    let pick = |sizes: [&str; 4]| sizes.into_iter().map(|size| &files[size]["gif"]).find(|f| f["url"].as_str().is_some_and(|u| u.starts_with("https://")));
    let (small, full) = (pick(["sm", "xs", "md", "hd"])?, pick(["md", "hd", "sm", "xs"])?);
    let url = |file: &Value| file["url"].as_str().unwrap_or_default().to_owned();
    Some(Gif { still: url(small), small: url(small), full: url(full), ratio: ratio(small), name: item["title"].as_str().unwrap_or("GIF").into() })
}

/// Önizlemenin ve yapıştırılacak dosyanın en çok kaç bayt olabileceği.
pub const PREVIEW: usize = 16 << 20;
pub const WHOLE: usize = 64 << 20;

pub fn fetch(url: &str, most: usize) -> Result<Vec<u8>, String> {
    let rest = url.strip_prefix("https://").ok_or("https değil")?;
    let (host, path) = rest.find('/').map_or((rest, "/"), |at| rest.split_at(at));
    let (status, body) = Call { host, path, most, ..Default::default() }.bytes()?;
    let known = body.starts_with(b"GIF8") || body.starts_with(b"\x89PNG") || is_webp(&body) || is_film(&body);
    if status == 200 && known { Ok(body) } else { Err(trf!("{} {} döndürdü", host, status)) }
}

fn is_webp(bytes: &[u8]) -> bool {
    bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP")
}

fn is_film(bytes: &[u8]) -> bool {
    bytes.get(4..8) == Some(b"ftyp")
}

/// Oynayan önizlemenin bellekte kaplayabileceği en çok yer.
const ROOM: usize = 32 << 20;

/// GIF'in, hareketli resmin ya da videonun kareleri ve ekranda kalma süreleri.
pub fn frames(bytes: &[u8], most: usize) -> Vec<film::Frame> {
    let most = most.min(FRAMES);
    if is_film(bytes) {
        return film::frames(bytes, SIDE, most);
    }
    let from = Cursor::new(bytes);
    // Küçücük bir dosya kendini dev bir resim diye tanıtıp belleği doldurmasın.
    let mut limits = image::Limits::default();
    (limits.max_image_width, limits.max_image_height, limits.max_alloc) = (Some(4096), Some(4096), Some(96 << 20));
    let frames = if bytes.starts_with(b"GIF8") {
        GifDecoder::new(from).and_then(|mut gif| gif.set_limits(limits).map(|()| gif.into_frames()))
    } else if is_webp(bytes) {
        WebPDecoder::new(from).and_then(|mut webp| webp.set_limits(limits).map(|()| webp.into_frames()))
    } else {
        let still = image::ImageReader::new(from).with_guessed_format().map_err(image::ImageError::from).and_then(|mut reader| {
            reader.limits(limits);
            reader.decode()
        });
        let still = still.map(|picture| small(&picture.into_rgba8()));
        return still.into_iter().map(|picture| (picture, Duration::ZERO)).collect();
    };
    let Ok(frames) = frames else { return Vec::new() };
    let mut room = ROOM;
    frames
        .take(most)
        .map_while(Result::ok)
        .map(|frame| {
            // Süresi yazılmamış kareler tarayıcılardaki gibi onda bir saniye durur.
            let delay = Duration::from(frame.delay());
            let delay = if delay < Duration::from_millis(20) { Duration::from_millis(100) } else { delay };
            (small(frame.buffer()), delay)
        })
        .take_while(move |(picture, _)| {
            let size = picture.as_bytes().len();
            let fits = size <= room;
            room = room.saturating_sub(size);
            fits
        })
        .collect()
}

fn small(picture: &RgbaImage) -> SharedPixelBuffer<Rgba8Pixel> {
    film::shrink(picture.width(), picture.height(), SIDE, |x, y| picture.get_pixel(x, y).0)
}

/// Yapıştırılacak GIF. Imgflip video verir, sohbet uygulamaları ise GIF ister:
/// video burada GIF'e çevrilir.
pub fn pasteable(bytes: Vec<u8>) -> Result<Vec<u8>, String> {
    if !is_film(&bytes) {
        return Ok(bytes);
    }
    let frames = film::frames(&bytes, PASTED, 150);
    if frames.is_empty() {
        return Err(tr("GIF'lere şu an ulaşılamıyor").into());
    }
    let mut out = Vec::new();
    let mut encoder = GifEncoder::new_with_speed(&mut out, 20);
    let written = encoder.set_repeat(Repeat::Infinite).and_then(|()| {
        encoder.encode_frames(frames.into_iter().filter_map(|(picture, delay)| {
            let raw = RgbaImage::from_raw(picture.width(), picture.height(), picture.as_bytes().to_vec())?;
            Some(Frame::from_parts(raw, 0, 0, Delay::from_saturating_duration(delay)))
        }))
    });
    drop(encoder);
    written.map(|()| out).map_err(|e| e.to_string())
}

/// Yapıştırılacak dosya. Uygulama onu okumadan silinmesin diye son birkaçı durur.
pub fn keep(bytes: &[u8]) -> std::io::Result<PathBuf> {
    let dir = std::env::temp_dir().join("Solis GIF");
    std::fs::create_dir_all(&dir)?;
    let mut old: Vec<_> = std::fs::read_dir(&dir)?.flatten().filter(|f| f.path().extension().is_some_and(|e| e == "gif")).collect();
    old.sort_by_key(|f| std::cmp::Reverse(f.metadata().and_then(|m| m.modified()).ok()));
    for file in old.iter().skip(9) {
        let _ = std::fs::remove_file(file.path());
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_millis());
    let path = dir.join(format!("solis-{now}.gif"));
    std::fs::write(&path, bytes)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_read_and_ads_are_skipped() {
        let file = |n: &str| format!(r#"{{"gif":{{"url":"https://a.b/{n}.gif","width":200,"height":100}}}}"#);
        let body = format!(
            r#"{{"result":true,"data":{{"data":[{{"title":"kedi","file":{{"sm":{},"md":{}}}}},{{"type":"ad","content":"x"}},{{"files":{{"hd":{}}}}},{{"file":{{"sm":{{"gif":{{"url":"http://a.b/c.gif"}}}}}}}}]}}}}"#,
            file("k"), file("o"), file("b")
        );
        let found = parse(&body);
        assert_eq!(found.len(), 2);
        assert_eq!((found[0].small.as_str(), found[0].full.as_str(), found[0].ratio), ("https://a.b/k.gif", "https://a.b/o.gif", 0.5));
        assert_eq!(found[1].small, "https://a.b/b.gif");
        assert!(parse("<html>").is_empty() && parse("{}").is_empty());
    }

    #[test]
    fn memes_are_videos_with_their_own_shape() {
        let body = r#"{"success":true,"data":{"memes":[{"name":"Crab Rave","url":"https://a.b/c.mp4","width":640,"height":320},
            {"name":"resim","url":"https://a.b/c.jpg"},{"name":"hitler speech","url":"https://a.b/d.mp4"}]}}"#;
        let found = parse_memes(body);
        assert_eq!((found.len(), found[0].ratio, found[0].full.as_str()), (1, 0.5, "https://a.b/c.mp4"));
        assert!(parse_memes("").is_empty());
    }

    #[test]
    fn reactions_are_found_in_two_languages() {
        let codes = |query: &str| reactions(&fold(query).split_whitespace().collect::<Vec<_>>()).iter().map(|r| r.code).collect::<Vec<_>>();
        assert!(codes("gülme").contains(&"laugh") && codes("laugh").contains(&"laugh"));
        assert!(codes("iyi geceler").contains(&"sleep") && codes("teşekkürler").is_empty());
        assert_eq!(reactions(&[]).len(), ASKED);
        assert!(every_reaction().count() > 55 && every_reaction().all(|r| r.code.bytes().all(|b| b.is_ascii_lowercase())));
    }

    #[test]
    fn sources_take_turns() {
        let some = |name: &str, count| vec![Gif { still: "".into(), small: "".into(), full: "".into(), ratio: 1.0, name: name.into() }; count];
        let names: String = mixed([some("a", 1), some("b", 3), some("c", 2)]).into_iter().map(|gif| gif.name).collect();
        assert_eq!(names, "abcbcb");
    }

    /// Kaynakların hepsine gerçekten sorar, birer örneği açar ve GIF yapar.
    /// `cargo test every_gif_source -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn every_gif_source_answers() {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        for query in ["", "gülme", "kedi", "köpek", "dans"] {
            let start = std::time::Instant::now();
            let found = find(query);
            println!("{query:?}: {} GIF, {:?}", found.len(), start.elapsed());
            let mut hosts = std::collections::HashSet::new();
            for gif in found.iter().filter(|gif| hosts.insert(gif.full.split('/').nth(2).unwrap().to_owned())) {
                let start = std::time::Instant::now();
                let still = frames(&fetch(&gif.still, PREVIEW).unwrap(), 1);
                let after = start.elapsed();
                let bytes = fetch(&gif.small, PREVIEW).unwrap();
                let start = std::time::Instant::now();
                let film = frames(&bytes, usize::MAX);
                let opened = start.elapsed();
                let start = std::time::Instant::now();
                let ready = pasteable(fetch(&gif.full, WHOLE).unwrap()).unwrap();
                assert!(ready.starts_with(b"GIF8") && still.len() == 1 && film.len() > 1, "{gif:?}");
                let length: Duration = film.iter().map(|(_, delay)| *delay).sum();
                println!("  {}: ilk {after:?}, {} kare {length:?} açma {opened:?}, yapıştırma {:?} {} KB, {}×{}", gif.name, film.len(), start.elapsed(), ready.len() / 1024, film[0].0.width(), film[0].0.height());
            }
        }
    }

    #[test]
    fn broken_pictures_have_no_frames() {
        assert!(frames(b"GIF89a", 5).is_empty());
    }
}
