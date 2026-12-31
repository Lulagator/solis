//! Kullanıcının kendi renk geçişi: bir dikdörtgenin üstüne konan renkli noktalar.
//! Bar o renkleri olduğu gibi, üstünde çok yazı olan pencereler onların sakin
//! halini giyer. Yazının açık mı koyu mu olacağı renklerden çıkar.

use i_slint_core::graphics::{GradientStop, LinearGradientBrush};
use serde::{Deserialize, Deserializer};
use slint::{Brush, Color};

use crate::palette::{Colors, Hsl, contrast};

pub const MOST: usize = 8;
const INKS: [[u8; 3]; 2] = [[242, 243, 247], [26, 27, 32]];
/// Barda ve pencerelerde yazının zeminden en az bu kadar ayrılması gerekir: koyu
/// zeminde ve açık zeminde. Açık pencerelerde hazır vurgu renkleri ancak böyle okunuyor.
const ON_BAR: [f32; 2] = [4.0, 4.5];
const ON_PANEL: [f32; 2] = [10.2, 14.5];
/// İki nokta arası bu kadar adımda, göze eşit gelen aralıklarla geçilir.
const STEPS: usize = 6;

/// `at`: soldan uzaklığı, binde.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Dot {
    pub at: u16,
    pub color: [u8; 3],
}

/// En az iki nokta. Sıraları kullanıcının koyduğu gibidir, soldan sağa olmayabilir.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ramp {
    dots: [Dot; MOST],
    count: usize,
}

impl Default for Ramp {
    fn default() -> Self {
        let dots = [(0, 0x5b3fd6), (520, 0xd0468f), (1000, 0xf08a4b)];
        Self::of(dots.map(|(at, rgb): (u16, u32)| Dot { at, color: [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8] })).unwrap_or(Self { dots: [Dot::default(); MOST], count: 2 })
    }
}

impl Ramp {
    pub fn of(from: impl IntoIterator<Item = Dot>) -> Option<Self> {
        let (mut dots, mut count) = ([Dot::default(); MOST], 0);
        for dot in from.into_iter().take(MOST) {
            dots[count] = Dot { at: dot.at.min(1000), ..dot };
            count += 1;
        }
        (count >= 2).then_some(Self { dots, count })
    }

    pub fn dots(&self) -> &[Dot] {
        &self.dots[..self.count]
    }

    pub fn set(&mut self, at: usize, dot: Dot) {
        if at < self.count {
            self.dots[at] = Dot { at: dot.at.min(1000), ..dot };
        }
    }

    /// Yeni nokta, orada zaten görünen renkle. Sırası döner; yer yoksa eklenmez.
    pub fn add(&mut self, at: u16) -> Option<usize> {
        if self.count == MOST {
            return None;
        }
        self.dots[self.count] = Dot { at: at.min(1000), color: self.color(at as f32 / 1000.0) };
        self.count += 1;
        Some(self.count - 1)
    }

    pub fn remove(&mut self, at: usize) {
        if self.count > 2 && at < self.count {
            self.dots.copy_within(at + 1..self.count, at);
            self.count -= 1;
            // Eşitlik boş yerlere de baktığı için artık kalmasın.
            self.dots[self.count] = Dot::default();
        }
    }

    pub fn flip(&mut self) {
        self.dots[..self.count].iter_mut().for_each(|dot| dot.at = 1000 - dot.at);
    }

    /// Birbirine yakışan rastgele renkler: tek bir tondan başlayıp aynı yöne ilerler.
    pub fn random(seed: u64) -> Self {
        let mut state = seed | 1;
        let mut next = |most: f32| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 40) as f32 / (1u64 << 24) as f32 * most
        };
        let (hue, turn, count) = (next(1.0), 0.09 + next(0.11), 3 + next(2.0) as usize);
        let turn = if next(1.0) < 0.5 { -turn } else { turn };
        let dots = (0..count).map(|i| {
            let color = Hsl { h: (hue + turn * i as f32).rem_euclid(1.0), s: 0.62 + next(0.3), l: 0.42 + next(0.22) };
            Dot { at: (i * 1000 / (count - 1)) as u16, color: color.to_rgb() }
        });
        Self::of(dots).unwrap_or_default()
    }

    fn sorted(&self) -> Vec<Dot> {
        let mut dots = self.dots().to_vec();
        dots.sort_by_key(|dot| dot.at);
        dots
    }

    /// `at` 0 ile 1 arası. Arası oklab'da geçilir, ortada bozarmaz.
    pub fn color(&self, at: f32) -> [u8; 3] {
        let (dots, at) = (self.sorted(), at * 1000.0);
        let Some(next) = dots.iter().position(|dot| dot.at as f32 > at) else { return dots[dots.len() - 1].color };
        let Some(last) = next.checked_sub(1) else { return dots[0].color };
        let (a, b) = (dots[last], dots[next]);
        blend(a.color, b.color, (at - a.at as f32) / (b.at - a.at) as f32)
    }

    /// Noktalar ve aralarındaki adımlar, soldan sağa.
    fn steps(&self) -> Vec<(f32, [u8; 3])> {
        let dots = self.sorted();
        let mut all = vec![(0.0, dots[0].color)];
        for pair in dots.windows(2) {
            let (from, to) = (pair[0].at as f32 / 1000.0, pair[1].at as f32 / 1000.0);
            all.extend((0..=STEPS).map(|i| i as f32 / STEPS as f32).map(|t| (from + (to - from) * t, blend(pair[0].color, pair[1].color, t))));
        }
        all.push((1.0, dots[dots.len() - 1].color));
        all
    }

    /// Yazı koyu mu olsun? Geçişin en kötü yerine bakılır; canlı
    /// renklerde ikisi de yakınsa açık yazı seçilir, göze o daha iyi okunur.
    pub fn is_light(&self) -> bool {
        let steps = self.steps();
        let worst = |ink| steps.iter().map(|(_, color)| contrast(ink, *color)).fold(f32::MAX, f32::min);
        worst(INKS[1]) > worst(INKS[0]) * 1.8
    }

    fn worn(&self, need: f32) -> Vec<(f32, [u8; 3])> {
        let light = self.is_light();
        self.steps().into_iter().map(|(at, color)| (at, readable(color, light, need))).collect()
    }

    pub fn colors(&self) -> Colors {
        let (light, panel) = (self.is_light(), self.calm());
        let on_accent = if light { [255; 3] } else { [16, 17, 20] };
        // En canlı nokta vurguyu verir, zeminin her yerinde okunana kadar açılır ya da koyulur.
        let vivid = |color: [u8; 3]| (color.iter().max().unwrap_or(&0) - color.iter().min().unwrap_or(&0)) as i32;
        let base = self.dots().iter().map(|dot| dot.color).max_by_key(|color| vivid(*color)).unwrap_or_default();
        let hsl = Hsl::from_rgb(base);
        let step = if light { -0.01 } else { 0.01 };
        let reads = |ink: &[u8; 3]| contrast(*ink, on_accent) > 4.6 && panel.iter().all(|(_, back)| contrast(*ink, *back) > 4.6);
        let accent = (0..100).map(|i| Hsl { l: (hsl.l + i as f32 * step).clamp(0.0, 1.0), ..hsl }.to_rgb()).find(reads).unwrap_or(INKS[light as usize]);
        let (first, last) = (panel[0].1, panel[panel.len() - 1].1);
        let board = blend(first, if light { [255; 3] } else { [0; 3] }, 0.35);
        Colors { light, board, panel: first, accent, on_accent, other: Some([last, accent]) }
    }

    /// Bardaki yazının rengi ve onunla dolu düğmenin üstündeki.
    pub fn inks(&self) -> [[u8; 3]; 2] {
        let light = self.is_light();
        [INKS[light as usize], INKS[!light as usize]]
    }

    /// Barın zemini; dik barda yukarıdan aşağı.
    pub fn bar(&self, solid: f32, upright: bool) -> Brush {
        brush(self.worn(ON_BAR[self.is_light() as usize]), solid, if upright { 180.0 } else { 90.0 })
    }

    fn calm(&self) -> Vec<(f32, [u8; 3])> {
        self.worn(ON_PANEL[self.is_light() as usize])
    }

    pub fn panel(&self) -> Brush {
        brush(self.calm(), 1.0, 135.0)
    }

    /// Düzenleyicideki dikdörtgen: renkler seçildiği gibi.
    pub fn plain(&self) -> Brush {
        brush(self.steps(), 1.0, 90.0)
    }

    pub fn to_toml(self) -> String {
        let dots: Vec<String> = self.dots().iter().map(|Dot { at, color: [r, g, b] }| format!("\"#{r:02x}{g:02x}{b:02x} {}\"", *at as f32 / 10.0)).collect();
        format!("[{}]", dots.join(", "))
    }
}

fn brush(steps: Vec<(f32, [u8; 3])>, solid: f32, angle: f32) -> Brush {
    let stops = steps.into_iter().map(|(position, [r, g, b])| GradientStop { color: Color::from_argb_f32(solid, r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0), position });
    Brush::LinearGradient(LinearGradientBrush::new(angle, stops))
}

/// "#7b5cff 52.5"; yeri yazılmamış olabilir.
pub fn hex(text: &str) -> Option<[u8; 3]> {
    let digits = text.trim().trim_start_matches('#');
    let number = u32::from_str_radix(digits, 16).ok().filter(|_| digits.bytes().all(|b| b.is_ascii_hexdigit()))?;
    match digits.len() {
        6 => Some([(number >> 16) as u8, (number >> 8) as u8, number as u8]),
        3 => Some([number >> 8 & 15, number >> 4 & 15, number & 15].map(|c| c as u8 * 17)),
        _ => None,
    }
}

impl<'de> Deserialize<'de> for Ramp {
    /// Elle bozulmuş bir geçiş bütün ayarları geçersiz kılmaz, hazırı gelir.
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        let dots = Vec::<String>::deserialize(from)?;
        let last = dots.len().saturating_sub(1).max(1);
        let read = |(i, text): (usize, &String)| {
            let mut parts = text.split_whitespace();
            let color = hex(parts.next()?)?;
            let at = parts.next().and_then(|at| at.parse::<f32>().ok()).filter(|at| at.is_finite()).unwrap_or(i as f32 * 100.0 / last as f32);
            Some(Dot { at: (at.clamp(0.0, 100.0) * 10.0).round() as u16, color })
        };
        Ok(Self::of(dots.iter().enumerate().filter_map(read)).unwrap_or_default())
    }
}

/// Tonu ve canlılığı koruyup yalnızca parlaklığı değiştirir.
fn readable(color: [u8; 3], light: bool, need: f32) -> [u8; 3] {
    let ink = INKS[light as usize];
    let end = if light { [255; 3] } else { [0; 3] };
    (0..=50).map(|i| blend(color, end, i as f32 / 50.0)).find(|back| contrast(ink, *back) >= need).unwrap_or(end)
}

/// İki renk arasında oklab'da `t` kadar yol.
fn blend(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let (a, b) = (to_lab(a), to_lab(b));
    from_lab([0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t.clamp(0.0, 1.0)))
}

fn to_lab(color: [u8; 3]) -> [f32; 3] {
    let [r, g, b] = color.map(crate::palette::linear);
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

fn from_lab([light, a, b]: [f32; 3]) -> [u8; 3] {
    let l = (light + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m = (light - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s = (light - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    [
        4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
        -1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s,
        -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s,
    ]
    .map(|c| {
        let c = c.clamp(0.0, 1.0);
        let c = if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
        (c * 255.0).round() as u8
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(dots: &[(u16, [u8; 3])]) -> Ramp {
        Ramp::of(dots.iter().map(|(at, color)| Dot { at: *at, color: *color })).unwrap()
    }

    #[test]
    fn colors_flow_between_the_dots() {
        let r = ramp(&[(800, [0, 0, 255]), (200, [255, 0, 0])]);
        assert_eq!((r.color(0.0), r.color(0.2), r.color(1.0)), ([255, 0, 0], [255, 0, 0], [0, 0, 255]));
        let [red, _, blue] = r.color(0.5);
        assert!(red > 90 && blue > 90, "ortası bozarmamalı");
        assert!(r.steps().windows(2).all(|pair| pair[0].0 <= pair[1].0));
        for color in [[0, 0, 0], [255, 255, 255], [12, 200, 90], [123, 92, 255]] {
            assert_eq!(from_lab(to_lab(color)), color);
        }
    }

    #[test]
    fn dots_come_and_go() {
        let mut r = ramp(&[(0, [0; 3]), (1000, [255; 3])]);
        assert_eq!(r.add(500), Some(2));
        assert_eq!(r.dots()[2].color, r.color(0.5));
        r.remove(0);
        assert_eq!(r.dots().iter().map(|dot| dot.at).collect::<Vec<_>>(), [1000, 500]);
        r.remove(0);
        assert_eq!(r.dots().len(), 2);
        r.flip();
        assert_eq!(r, ramp(&[(0, [255; 3]), (500, r.dots()[1].color)]));
        while r.add(300).is_some() {}
        assert_eq!(r.dots().len(), MOST);
        r.set(1, Dot { at: 4000, color: [1; 3] });
        assert_eq!(r.dots()[1].at, 1000);
    }

    #[test]
    fn writing_is_readable_on_any_ramp() {
        let shades: Vec<[u8; 3]> = [0u8, 85, 170, 255].into_iter().flat_map(|r| [0u8, 128, 255].map(|g| [r, g, 255 - r / 2])).collect();
        for a in &shades {
            for b in &shades {
                let r = ramp(&[(0, *a), (400, [240, 200, 20]), (1000, *b)]);
                let (light, colors) = (r.is_light(), r.colors());
                assert_eq!(light, colors.light);
                let ink = INKS[light as usize];
                assert!(r.worn(ON_BAR[light as usize]).iter().all(|(_, back)| contrast(ink, *back) >= 4.0), "{a:?} {b:?}");
                for (_, back) in r.calm() {
                    assert!(contrast(ink, back) >= 9.0 && contrast(colors.accent, back) > 4.5, "{a:?} {b:?}");
                }
                for accent in crate::themes::Accent::ALL {
                    let c = accent.apply(colors);
                    assert!(contrast(c.accent, c.on_accent) > 4.5 && contrast(c.accent, c.panel) > 4.5, "{a:?} {b:?} {accent:?}");
                }
            }
        }
    }

    #[test]
    fn the_file_keeps_it_and_forgives_mistakes() {
        #[derive(Deserialize)]
        struct File {
            gradient: Ramp,
        }
        let read = |text: &str| toml::from_str::<File>(&format!("gradient = {text}")).unwrap().gradient;
        let r = ramp(&[(525, [123, 92, 255]), (0, [255, 111, 168]), (1000, [0, 0, 0])]);
        assert_eq!(read(&r.to_toml()), r);
        assert_eq!(read(r##"["#fff", "#000"]"##), ramp(&[(0, [255; 3]), (1000, [0; 3])]));
        assert_eq!(read(r##"["mavi", "#12345"]"##), Ramp::default());
        assert_eq!((hex("+12345"), hex("#aé"), hex("8AB4FF")), (None, None, Some([138, 180, 255])));
    }

    #[test]
    fn random_ramps_differ_and_are_whole() {
        let all: std::collections::HashSet<String> = (1..200).map(|seed| Ramp::random(seed * 7919).to_toml()).collect();
        assert!(all.len() > 150);
        assert!((1..200).all(|seed| (3..=4).contains(&Ramp::random(seed * 7919).dots().len())));
    }
}
