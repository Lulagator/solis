//! Duvar kağıdından renkler. Hesap Win32'den bağımsızdır.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hsl {
    /// 0 ile 1 arası.
    pub h: f32,
    pub s: f32,
    pub l: f32,
}

impl Hsl {
    pub fn from_rgb([r, g, b]: [u8; 3]) -> Self {
        let [r, g, b] = [r, g, b].map(|c| c as f32 / 255.0);
        let (max, min) = (r.max(g).max(b), r.min(g).min(b));
        let (l, d) = ((max + min) / 2.0, max - min);
        if d == 0.0 {
            return Self { h: 0.0, s: 0.0, l };
        }
        let s = d / (1.0 - (2.0 * l - 1.0).abs());
        let h = if max == r {
            (g - b) / d
        } else if max == g {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        };
        Self { h: (h / 6.0).rem_euclid(1.0), s, l }
    }

    pub fn to_rgb(self) -> [u8; 3] {
        let c = (1.0 - (2.0 * self.l - 1.0).abs()) * self.s;
        let sector = self.h.rem_euclid(1.0) * 6.0;
        let x = c * (1.0 - (sector % 2.0 - 1.0).abs());
        let (r, g, b) = match sector as u32 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        let m = self.l - c / 2.0;
        [r, g, b].map(|v| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8)
    }
}

/// Arayüzün temaya göre değişen renkleri.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colors {
    pub light: bool,
    pub board: [u8; 3],
    pub panel: [u8; 3],
    pub accent: [u8; 3],
    pub on_accent: [u8; 3],
    /// İki renkli temada zeminin öbür ucu ve ikinci vurgu.
    pub other: Option<[[u8; 3]; 2]>,
}

impl Colors {
    /// Vurguyu değiştirir. Zeminde okunmayan renk, tonu korunup okunana kadar
    /// açılır ya da koyulur.
    pub fn with_accent(self, color: [u8; 3]) -> Self {
        let on_accent = if self.light { [255; 3] } else { [16, 17, 20] };
        let backs = [Some(self.panel), self.other.map(|[panel, _]| panel), Some(on_accent)];
        let base = Hsl::from_rgb(color);
        let step = if self.light { -0.01 } else { 0.01 };
        let accent = (0..100)
            .map(|i| if i == 0 { color } else { Hsl { l: (base.l + i as f32 * step).clamp(0.0, 1.0), ..base }.to_rgb() })
            .find(|accent| backs.iter().flatten().all(|back| contrast(*accent, *back) > 4.6))
            .unwrap_or(self.accent);
        Self { accent, on_accent, ..self }
    }
}

/// Duvar kağıdının baskın tonu.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tone {
    pub h: f32,
    pub accent_s: f32,
    pub surface_s: f32,
}

impl Default for Tone {
    fn default() -> Self {
        Self { h: 0.62, accent_s: 0.0, surface_s: 0.06 }
    }
}

impl Tone {
    pub fn dark(self) -> Colors {
        let rgb = |s, l| Hsl { h: self.h, s, l }.to_rgb();
        Colors {
            light: false,
            board: rgb(self.surface_s, 0.055),
            panel: rgb(self.surface_s, 0.09),
            accent: rgb(self.accent_s, if self.accent_s == 0.0 { 0.92 } else { 0.74 }),
            on_accent: rgb(self.surface_s, 0.08),
            other: None,
        }
    }

    /// Simgenin altından vuran ışık: her zeminde seçilen orta parlaklık.
    pub fn glow(self) -> [u8; 3] {
        Hsl { h: self.h, s: self.accent_s, l: 0.62 }.to_rgb()
    }

    /// Arayüzün `oklch` renklerindeki karşılığı, derece. Renksizse yoktur.
    pub fn hue(self) -> Option<f32> {
        let rgb = Hsl { h: self.h, s: 0.8, l: 0.5 }.to_rgb();
        let [r, g, b] = rgb.map(linear);
        let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
        let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
        let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
        let (a, b) = (1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s, 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s);
        (self.accent_s > 0.0).then(|| b.atan2(a).to_degrees().rem_euclid(360.0))
    }

    pub fn light(self) -> Colors {
        let rgb = |s, l| Hsl { h: self.h, s, l }.to_rgb();
        let panel = rgb((self.surface_s * 3.0).min(0.6), 0.972);
        // Sarı gibi açık tonlar aynı koyulukta soluk kalır: okunana kadar koyulaşır.
        let accent = (0..30)
            .map(|step| rgb(self.accent_s, 0.44 - step as f32 * 0.01))
            .find(|accent| contrast(*accent, panel) > 5.0)
            .unwrap_or([40, 42, 50]);
        Colors { light: true, board: rgb((self.surface_s * 2.0).min(0.4), 0.92), panel, accent, on_accent: [255; 3], other: None }
    }
}

pub fn linear(c: u8) -> f32 {
    let c = c as f32 / 255.0;
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

/// İki rengin okunaklılık oranı, 1 ile 21 arası.
pub fn contrast(a: [u8; 3], b: [u8; 3]) -> f32 {
    let light = |[r, g, b]: [u8; 3]| {
        0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
    };
    let (a, b) = (light(a) + 0.05, light(b) + 0.05);
    a.max(b) / a.min(b)
}

const BUCKETS: usize = 24;

/// Görüntüdeki en belirgin ton. Renk yoksa renksiz.
pub fn from_pixels(pixels: impl IntoIterator<Item = [u8; 3]>) -> Tone {
    let mut weight = [0f32; BUCKETS];
    let mut hue = [0f32; BUCKETS];
    let mut saturation = [0f32; BUCKETS];
    let mut count = 0f32;
    for pixel in pixels {
        count += 1.0;
        let color = Hsl::from_rgb(pixel);
        // Çok koyu ve çok açık noktaların tonu göze renk gibi gelmez.
        let visible = 1.0 - (2.0 * color.l - 1.0).abs();
        let chroma = color.s * visible;
        if chroma < 0.04 {
            continue;
        }
        // Karesi alınır: küçük ama canlı bir ışık, geniş ve soluk bir zeminden
        // daha çok göze çarpar.
        let w = chroma * chroma;
        let bucket = (color.h * BUCKETS as f32) as usize % BUCKETS;
        weight[bucket] += w;
        hue[bucket] += color.h * w;
        saturation[bucket] += color.s * w;
    }
    // Komşu tonlar birbirini destekler, tek noktalar öne çıkmaz.
    let score = |i: usize| weight[i] + 0.5 * (weight[(i + 1) % BUCKETS] + weight[(i + BUCKETS - 1) % BUCKETS]);
    let best = (0..BUCKETS).max_by(|a, b| score(*a).total_cmp(&score(*b))).unwrap_or(0);
    if weight[best] <= count * 0.0002 {
        return Tone::default();
    }
    Tone { h: hue[best] / weight[best], accent_s: (saturation[best] / weight[best]).clamp(0.45, 0.85), surface_s: 0.16 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_survive_the_round_trip() {
        for rgb in [[255, 0, 0], [12, 200, 90], [40, 60, 200], [128, 128, 128], [0, 0, 0]] {
            assert_eq!(Hsl::from_rgb(rgb).to_rgb(), rgb);
        }
    }

    #[test]
    fn any_accent_ends_up_readable() {
        for r in (0..=255).step_by(51) {
            for g in (0..=255).step_by(51) {
                for b in (0..=255).step_by(51) {
                    for colors in [Tone::default().dark(), Tone::default().light()] {
                        let c = colors.with_accent([r, g, b].map(|v: i32| v as u8));
                        assert!(contrast(c.accent, c.panel) > 4.5 && contrast(c.accent, c.on_accent) > 4.5, "{r} {g} {b}: {c:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn hues_match_the_interface() {
        let hue = |rgb| from_pixels([rgb; 40]).hue();
        assert!((hue([220, 30, 30]).unwrap() - 27.0).abs() < 6.0);
        assert!((hue([40, 180, 60]).unwrap() - 143.0).abs() < 6.0);
        assert!((hue([40, 70, 220]).unwrap() - 265.0).abs() < 6.0);
        assert_eq!(hue([120; 3]), None);
    }

    #[test]
    fn the_dominant_hue_wins_over_a_bright_dot() {
        let pixels = std::iter::repeat_n([30, 90, 160], 500).chain(std::iter::repeat_n([255, 30, 30], 10));
        let accent = Hsl::from_rgb(from_pixels(pixels).dark().accent);
        assert!((0.52..0.65).contains(&accent.h), "{accent:?}");
    }

    #[test]
    fn a_grey_picture_gives_a_neutral_accent() {
        let accent = Hsl::from_rgb(from_pixels(std::iter::repeat_n([90, 90, 90], 100)).dark().accent);
        assert!(accent.s < 0.01 && accent.l > 0.85);
        assert_eq!(from_pixels([]), from_pixels([[0, 0, 0]]));
    }

    #[test]
    fn text_is_readable_on_every_accent() {
        for h in 0..36 {
            let rgb = Hsl { h: h as f32 / 36.0, s: 0.9, l: 0.5 }.to_rgb();
            let tone = from_pixels(std::iter::repeat_n(rgb, 50));
            for (colors, text) in [(tone.dark(), [242, 243, 247]), (tone.light(), [26, 27, 32])] {
                let on_accent = contrast(colors.accent, colors.on_accent);
                assert!(on_accent > 4.5, "{h}: {on_accent}");
                assert!(contrast(colors.accent, colors.panel) > 4.5, "{h}");
                assert!(contrast(text, colors.panel) > 10.0);
            }
        }
    }
}
