//! QR kod: yazıdan kod üretir, resimdeki kodu okur. İkisi de bilgisayarın
//! içinde olur, hiçbir yere bir şey gönderilmez.

/// Koyu noktalar `true`; kenardaki boşluk içinde değil.
#[derive(Clone, Debug, PartialEq)]
pub struct Code {
    pub size: usize,
    dark: Vec<bool>,
}

impl Code {
    fn new(size: usize) -> Self {
        Self { size, dark: vec![false; size * size] }
    }

    pub fn at(&self, x: usize, y: usize) -> bool {
        self.dark[y * self.size + x]
    }

    fn set(&mut self, x: usize, y: usize, on: bool) {
        self.dark[y * self.size + x] = on;
    }
}

/// Hata düzeltme düzeyleri: L, M, Q, H. Sıra tablolarınkiyle aynı.
const LEVEL_BITS: [u32; 4] = [1, 0, 3, 2];
const MEDIUM: usize = 1;

/// Blok başına düzeltme baytı.
const CHECKS: [[u8; 40]; 4] = [
    [7, 10, 15, 20, 26, 18, 20, 24, 30, 18, 20, 24, 26, 30, 22, 24, 28, 30, 28, 28, 28, 28, 30, 30, 26, 28, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30],
    [10, 16, 26, 18, 24, 16, 18, 22, 22, 26, 30, 22, 22, 24, 24, 28, 28, 26, 26, 26, 26, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28],
    [13, 22, 18, 26, 18, 24, 18, 22, 20, 24, 28, 26, 24, 20, 30, 24, 28, 28, 26, 30, 28, 30, 30, 30, 30, 28, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30],
    [17, 28, 22, 16, 22, 28, 26, 26, 24, 28, 24, 28, 22, 24, 24, 30, 28, 28, 26, 28, 30, 24, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30],
];
const BLOCKS: [[u8; 40]; 4] = [
    [1, 1, 1, 1, 1, 2, 2, 2, 2, 4, 4, 4, 4, 4, 6, 6, 6, 6, 7, 8, 8, 9, 9, 10, 12, 12, 12, 13, 14, 15, 16, 17, 18, 19, 19, 20, 21, 22, 24, 25],
    [1, 1, 1, 2, 2, 4, 4, 4, 5, 5, 5, 8, 9, 9, 10, 10, 11, 13, 14, 16, 17, 17, 18, 20, 21, 23, 25, 26, 28, 29, 31, 33, 35, 37, 38, 40, 43, 45, 47, 49],
    [1, 1, 2, 2, 4, 4, 6, 6, 8, 8, 8, 10, 12, 16, 12, 17, 16, 18, 21, 20, 23, 23, 25, 27, 29, 34, 34, 35, 38, 40, 43, 45, 48, 51, 53, 56, 59, 62, 65, 68],
    [1, 1, 2, 4, 4, 4, 5, 6, 8, 8, 11, 11, 16, 16, 18, 16, 19, 21, 25, 25, 25, 34, 30, 32, 35, 37, 40, 42, 45, 48, 51, 54, 57, 60, 63, 66, 70, 74, 77, 81],
];

/// Kodun veri ve düzeltme baytlarının toplamı.
fn capacity(version: usize) -> usize {
    let mut bits = (16 * version + 128) * version + 64;
    if version >= 2 {
        let marks = version / 7 + 2;
        bits -= (25 * marks - 10) * marks - 55;
        if version >= 7 {
            bits -= 36;
        }
    }
    bits / 8
}

fn data_length(version: usize, level: usize) -> usize {
    capacity(version) - CHECKS[level][version - 1] as usize * BLOCKS[level][version - 1] as usize
}

/// Küçük hizalama karelerinin ortaları.
fn marks(version: usize) -> Vec<usize> {
    if version == 1 {
        return Vec::new();
    }
    let count = version / 7 + 2;
    let step = if version == 32 { 26 } else { (version * 8 + count * 3 + 5) / (count * 4 - 4) * 2 };
    let mut list: Vec<usize> = (0..count - 1).map(|i| version * 4 + 10 - i * step).collect();
    list.push(6);
    list.reverse();
    list
}

/// Sabit desenler ve hangi noktaların onlara ait olduğu.
fn frame(version: usize) -> (Code, Vec<bool>) {
    let size = version * 4 + 17;
    let mut code = Code::new(size);
    let mut fixed = vec![false; size * size];
    let mut put = |code: &mut Code, x: usize, y: usize, on: bool| {
        code.set(x, y, on);
        fixed[y * size + x] = true;
    };
    for i in 0..size {
        put(&mut code, 6, i, i % 2 == 0);
        put(&mut code, i, 6, i % 2 == 0);
    }
    let all = marks(version);
    let last = all.len().saturating_sub(1);
    for (i, &cx) in all.iter().enumerate() {
        for (j, &cy) in all.iter().enumerate() {
            if (i, j) == (0, 0) || (i, j) == (0, last) || (i, j) == (last, 0) {
                continue;
            }
            for dy in 0..5usize {
                for dx in 0..5usize {
                    put(&mut code, cx + dx - 2, cy + dy - 2, dx.abs_diff(2).max(dy.abs_diff(2)) != 1);
                }
            }
        }
    }
    for (cx, cy) in [(3i32, 3i32), (size as i32 - 4, 3), (3, size as i32 - 4)] {
        for dy in -4i32..=4 {
            for dx in -4i32..=4 {
                let (x, y) = (cx + dx, cy + dy);
                if (0..size as i32).contains(&x) && (0..size as i32).contains(&y) {
                    let far = dx.abs().max(dy.abs());
                    put(&mut code, x as usize, y as usize, far != 2 && far != 4);
                }
            }
        }
    }
    for spots in format_spots(size) {
        for (x, y) in spots {
            put(&mut code, x, y, false);
        }
    }
    put(&mut code, 8, size - 8, true);
    if version >= 7 {
        let bits = version_bits(version);
        for i in 0..18 {
            let (a, b) = (size - 11 + i % 3, i / 3);
            put(&mut code, a, b, bits >> i & 1 == 1);
            put(&mut code, b, a, bits >> i & 1 == 1);
        }
    }
    (code, fixed)
}

fn version_bits(version: usize) -> u32 {
    let mut rest = version as u32;
    for _ in 0..12 {
        rest = (rest << 1) ^ ((rest >> 11) * 0x1F25);
    }
    (version as u32) << 12 | rest
}

fn format_bits(level: usize, mask: usize) -> u32 {
    let data = LEVEL_BITS[level] << 3 | mask as u32;
    let mut rest = data;
    for _ in 0..10 {
        rest = (rest << 1) ^ ((rest >> 9) * 0x537);
    }
    (data << 10 | rest) ^ 0x5412
}

/// Düzey ve maske bilgisinin iki kopyasının yerleri, ilk bitten sona.
fn format_spots(size: usize) -> [[(usize, usize); 15]; 2] {
    let first = std::array::from_fn(|i| match i {
        0..=5 => (8, i),
        6 => (8, 7),
        7 => (8, 8),
        8 => (7, 8),
        _ => (14 - i, 8),
    });
    let second = std::array::from_fn(|i| if i < 8 { (size - 1 - i, 8) } else { (8, size - 15 + i) });
    [first, second]
}

fn masked(mask: usize, x: usize, y: usize) -> bool {
    0 == match mask {
        0 => (x + y) % 2,
        1 => y % 2,
        2 => x % 3,
        3 => (x + y) % 3,
        4 => (x / 3 + y / 2) % 2,
        5 => x * y % 2 + x * y % 3,
        6 => (x * y % 2 + x * y % 3) % 2,
        _ => ((x + y) % 2 + x * y % 3) % 2,
    }
}

/// Veri noktaları, bitlerin sırasıyla.
fn path(size: usize, fixed: &[bool]) -> Vec<(usize, usize)> {
    let mut list = Vec::new();
    let mut right = size as i32 - 1;
    while right >= 1 {
        if right == 6 {
            right = 5;
        }
        for step in 0..size {
            for j in 0..2 {
                let x = (right - j) as usize;
                let y = if (right + 1) & 2 == 0 { size - 1 - step } else { step };
                if !fixed[y * size + x] {
                    list.push((x, y));
                }
            }
        }
        right -= 2;
    }
    list
}

/// 256 elemanlı sayı kümesinde çarpma, bölme ve üs.
struct Field {
    exp: [u8; 512],
    log: [u8; 256],
}

impl Field {
    fn new() -> Self {
        let (mut exp, mut log) = ([0; 512], [0; 256]);
        let mut value = 1u32;
        for i in 0..255 {
            exp[i] = value as u8;
            exp[i + 255] = value as u8;
            log[value as usize] = i as u8;
            value <<= 1;
            if value > 255 {
                value ^= 0x11D;
            }
        }
        Self { exp, log }
    }

    fn mul(&self, a: u8, b: u8) -> u8 {
        if a == 0 || b == 0 { 0 } else { self.exp[self.log[a as usize] as usize + self.log[b as usize] as usize] }
    }

    fn div(&self, a: u8, b: u8) -> u8 {
        if a == 0 { 0 } else { self.exp[self.log[a as usize] as usize + 255 - self.log[b as usize] as usize] }
    }

    /// Katsayılar küçük dereceden büyüğe.
    fn value(&self, poly: &[u8], at: u8) -> u8 {
        poly.iter().rev().fold(0, |sum, &c| self.mul(sum, at) ^ c)
    }

    fn checks(&self, data: &[u8], count: usize) -> Vec<u8> {
        // Üreteç: (x - 2^0)(x - 2^1)...; baştaki 1 yazılmaz.
        let mut maker = vec![0u8; count];
        maker[count - 1] = 1;
        for i in 0..count {
            for j in 0..count {
                maker[j] = self.mul(maker[j], self.exp[i]) ^ maker.get(j + 1).copied().unwrap_or(0);
            }
        }
        let mut rest = vec![0u8; count];
        for &byte in data {
            let factor = byte ^ rest.remove(0);
            rest.push(0);
            for (r, &m) in rest.iter_mut().zip(&maker) {
                *r ^= self.mul(m, factor);
            }
        }
        rest
    }

    /// Bozuk baytları yerinde düzeltir; düzelemeyecek kadar bozuksa `false`.
    fn repair(&self, block: &mut [u8], count: usize) -> bool {
        let signs = |block: &[u8]| -> Vec<u8> { (0..count).map(|i| block.iter().fold(0, |sum, &c| self.mul(sum, self.exp[i]) ^ c)).collect() };
        let found = signs(block);
        if found.iter().all(|&s| s == 0) {
            return true;
        }
        // Berlekamp-Massey: hataların yerini veren çokterimli.
        let (mut place, mut old) = (vec![1u8], vec![1u8]);
        let (mut errors, mut gap, mut last) = (0, 1, 1u8);
        for n in 0..count {
            let off = (0..=errors).fold(0, |sum, i| sum ^ self.mul(place.get(i).copied().unwrap_or(0), found[n - i]));
            if off == 0 {
                gap += 1;
                continue;
            }
            let before = place.clone();
            let scale = self.div(off, last);
            place.resize(place.len().max(old.len() + gap), 0);
            for (i, &c) in old.iter().enumerate() {
                place[i + gap] ^= self.mul(scale, c);
            }
            if 2 * errors <= n {
                (errors, old, last, gap) = (n + 1 - errors, before, off, 1);
            } else {
                gap += 1;
            }
        }
        if errors * 2 > count {
            return false;
        }
        // Forney: her yerdeki hatanın büyüklüğü.
        let mut size = vec![0u8; count];
        for (i, &s) in found.iter().enumerate() {
            for (j, &c) in place.iter().enumerate().take(count - i) {
                size[i + j] ^= self.mul(s, c);
            }
        }
        let slope: Vec<u8> = place.iter().enumerate().skip(1).map(|(i, &c)| if i % 2 == 1 { c } else { 0 }).collect();
        for at in 0..block.len() {
            let power = block.len() - 1 - at;
            let back = self.exp[(255 - power % 255) % 255];
            if self.value(&place, back) == 0 {
                let under = self.value(&slope, back);
                if under == 0 {
                    return false;
                }
                block[at] ^= self.mul(self.exp[power % 255], self.div(self.value(&size, back), under));
            }
        }
        signs(block).iter().all(|&s| s == 0)
    }
}

/// Blokların veri uzunlukları; kısa olanlar öndedir.
fn lengths(version: usize, level: usize) -> Vec<usize> {
    let blocks = BLOCKS[level][version - 1] as usize;
    let data = data_length(version, level);
    (0..blocks).map(|i| data / blocks + usize::from(i >= blocks - data % blocks)).collect()
}

/// Yazının kodu; sığmayacak kadar uzunsa yok.
pub fn encode(text: &str) -> Option<Code> {
    let bytes = text.as_bytes();
    let wide = |version: usize| if version < 10 { 8 } else { 16 };
    let version = (1..=40).find(|&v| 4 + wide(v) + bytes.len() * 8 <= data_length(v, MEDIUM) * 8)?;
    let mut bits: Vec<bool> = Vec::new();
    let mut push = |value: usize, count: usize| bits.extend((0..count).rev().map(|i| value >> i & 1 == 1));
    push(4, 4);
    push(bytes.len(), wide(version));
    bytes.iter().for_each(|&b| push(b as usize, 8));
    let room = data_length(version, MEDIUM);
    push(0, 4.min(room * 8 - 4 - wide(version) - bytes.len() * 8));
    bits.resize(bits.len().next_multiple_of(8), false);
    let mut data: Vec<u8> = bits.chunks(8).map(|c| c.iter().fold(0, |sum, &b| sum << 1 | u8::from(b))).collect();
    for fill in [0xEC, 0x11].into_iter().cycle().take(room - data.len()) {
        data.push(fill);
    }

    let field = Field::new();
    let checks = CHECKS[MEDIUM][version - 1] as usize;
    let mut rest = data.as_slice();
    let blocks: Vec<(&[u8], Vec<u8>)> = lengths(version, MEDIUM)
        .into_iter()
        .map(|length| {
            let (block, after) = rest.split_at(length);
            rest = after;
            (block, field.checks(block, checks))
        })
        .collect();
    let longest = blocks.last()?.0.len();
    let mut stream: Vec<u8> = (0..longest).flat_map(|i| blocks.iter().filter_map(move |(d, _)| d.get(i).copied())).collect();
    stream.extend((0..checks).flat_map(|i| blocks.iter().map(move |(_, c)| c[i])));

    let (base, fixed) = frame(version);
    let spots = path(base.size, &fixed);
    (0..8)
        .map(|mask| {
            let mut code = base.clone();
            for (i, &(x, y)) in spots.iter().enumerate() {
                let on = stream.get(i / 8).is_some_and(|b| b >> (7 - i % 8) & 1 == 1);
                code.set(x, y, on != masked(mask, x, y));
            }
            let bits = format_bits(MEDIUM, mask);
            for spots in format_spots(code.size) {
                for (i, (x, y)) in spots.into_iter().enumerate() {
                    code.set(x, y, bits >> i & 1 == 1);
                }
            }
            code.set(8, code.size - 8, true);
            code
        })
        .min_by_key(strain)
}

/// Kodun okunmasını zorlaştıran şeylerin puanı.
fn strain(code: &Code) -> usize {
    let size = code.size;
    let mut sum = 0;
    let finder = [true, false, true, true, true, false, true];
    for turned in [false, true] {
        let at = |x: usize, y: usize| if turned { code.at(y, x) } else { code.at(x, y) };
        for y in 0..size {
            let row: Vec<bool> = (0..size).map(|x| at(x, y)).collect();
            for run in row.chunk_by(|a, b| a == b) {
                if run.len() >= 5 {
                    sum += run.len() - 2;
                }
            }
            for i in 0..=size - 7 {
                let clear = |from: i32| (from..from + 4).all(|x| x < 0 || x >= size as i32 || !row[x as usize]);
                if row[i..i + 7] == finder && (clear(i as i32 - 4) || clear(i as i32 + 7)) {
                    sum += 40;
                }
            }
        }
    }
    for y in 1..size {
        for x in 1..size {
            let on = code.at(x, y);
            if code.at(x - 1, y) == on && code.at(x, y - 1) == on && code.at(x - 1, y - 1) == on {
                sum += 3;
            }
        }
    }
    let dark = code.dark.iter().filter(|d| **d).count() * 100 / code.dark.len();
    sum + dark.abs_diff(50) / 5 * 10
}

/// Noktaları bilinen kodun yazısı.
pub fn decode(code: &Code) -> Option<String> {
    let version = (code.size.checked_sub(17)?) / 4;
    if !(1..=40).contains(&version) || code.size % 4 != 1 {
        return None;
    }
    let (level, mask) = format_spots(code.size)
        .into_iter()
        .map(|spots| spots.into_iter().enumerate().fold(0u32, |sum, (i, (x, y))| sum | u32::from(code.at(x, y)) << i))
        .flat_map(|read| (0..32).map(move |i| ((format_bits(i / 8, i % 8) ^ read).count_ones(), i)))
        .min()
        .filter(|(off, _)| *off <= 3)
        .map(|(_, i)| (i / 8, i % 8))?;
    let (_, fixed) = frame(version);
    let mut stream = vec![0u8; capacity(version)];
    for (i, (x, y)) in path(code.size, &fixed).into_iter().enumerate().take(stream.len() * 8) {
        stream[i / 8] |= u8::from(code.at(x, y) != masked(mask, x, y)) << (7 - i % 8);
    }

    let checks = CHECKS[level][version - 1] as usize;
    let lengths = lengths(version, level);
    let mut blocks: Vec<Vec<u8>> = lengths.iter().map(|_| Vec::new()).collect();
    let mut bytes = stream.into_iter();
    for i in 0..*lengths.last()? {
        for (block, &length) in blocks.iter_mut().zip(&lengths) {
            if i < length {
                block.push(bytes.next()?);
            }
        }
    }
    for _ in 0..checks {
        for block in &mut blocks {
            block.push(bytes.next()?);
        }
    }
    let field = Field::new();
    let mut data = Vec::new();
    for (mut block, length) in blocks.into_iter().zip(lengths) {
        if !field.repair(&mut block, checks) {
            return None;
        }
        data.extend_from_slice(&block[..length]);
    }
    read_text(&data, version)
}

fn read_text(data: &[u8], version: usize) -> Option<String> {
    const LETTERS: &[u8; 45] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:";
    let mut at = 0;
    let mut take = |count: usize| -> Option<usize> {
        if at + count > data.len() * 8 {
            return None;
        }
        let value = (at..at + count).fold(0, |sum, i| sum << 1 | (data[i / 8] >> (7 - i % 8) & 1) as usize);
        at += count;
        Some(value)
    };
    let group = if version < 10 { 0 } else if version < 27 { 1 } else { 2 };
    let mut out: Vec<u8> = Vec::new();
    // Sonda dört bit kalmadıysa bitiş işareti de yoktur.
    while let Some(mode) = take(4) {
        match mode {
            0 => break,
            1 => {
                let mut left = take([10, 12, 14][group])?;
                while left > 0 {
                    let digits = left.min(3);
                    out.extend(format!("{:0digits$}", take(digits * 3 + 1)?).bytes());
                    left -= digits;
                }
            }
            2 => {
                let mut left = take([9, 11, 13][group])?;
                while left >= 2 {
                    let pair = take(11)?;
                    out.extend([*LETTERS.get(pair / 45)?, LETTERS[pair % 45]]);
                    left -= 2;
                }
                if left == 1 {
                    out.push(*LETTERS.get(take(6)?)?);
                }
            }
            4 => {
                for _ in 0..take([8, 16, 16][group])? {
                    out.push(take(8)? as u8);
                }
            }
            // Yazının hangi alfabeyle yazıldığı; aşağıda kendimiz anlarız.
            7 => {
                let first = take(8)?;
                if first & 0x80 != 0 {
                    take(if first & 0x40 != 0 { 16 } else { 8 })?;
                }
            }
            // Birkaç koda bölünmüş yazının sıra bilgisi.
            3 => _ = take(16)?,
            5 => {}
            9 => _ = take(8)?,
            _ => return None,
        }
    }
    let text = String::from_utf8(out).unwrap_or_else(|e| e.as_bytes().iter().map(|&b| b as char).collect());
    (!text.trim().is_empty()).then_some(text)
}

type Point = (f32, f32);

/// Resim, koyu ve açık olarak.
struct Dots {
    width: usize,
    height: usize,
    dark: Vec<bool>,
}

impl Dots {
    fn at(&self, x: i32, y: i32) -> bool {
        x >= 0 && y >= 0 && (x as usize) < self.width && (y as usize) < self.height && self.dark[y as usize * self.width + x as usize]
    }

    /// Her nokta çevresinin ortalamasıyla karşılaştırılır; ekranın bir yanı
    /// koyu, öteki yanı açık olabilir.
    fn new(grey: &[u8], width: usize, height: usize, reach: usize) -> Self {
        let row = width + 1;
        let mut sums = vec![0u32; row * (height + 1)];
        for y in 0..height {
            let mut line = 0;
            for x in 0..width {
                line += grey[y * width + x] as u32;
                sums[(y + 1) * row + x + 1] = sums[y * row + x + 1].wrapping_add(line);
            }
        }
        let mut dark = vec![false; width * height];
        for y in 0..height {
            let (top, bottom) = (y.saturating_sub(reach), (y + reach + 1).min(height));
            for x in 0..width {
                let (left, right) = (x.saturating_sub(reach), (x + reach + 1).min(width));
                let sum = sums[bottom * row + right].wrapping_sub(sums[top * row + right]).wrapping_sub(sums[bottom * row + left]).wrapping_add(sums[top * row + left]);
                let count = ((right - left) * (bottom - top)) as u32;
                dark[y * width + x] = (grey[y * width + x] as u32 + 6) * count < sum;
            }
        }
        Self { width, height, dark }
    }

    fn turned(mut self) -> Self {
        self.dark.iter_mut().for_each(|d| *d = !*d);
        self
    }

    /// Verilen noktadan iki yana sayılan beş şeridin ortası ve bir noktanın eni.
    fn cross(&self, x: i32, y: i32, dx: i32, dy: i32, most: i32) -> Option<(f32, f32)> {
        let mut runs = [0i32; 5];
        let walk = |sign: i32, runs: &mut [i32; 5]| {
            let (mut i, mut part) = (if sign < 0 { 0 } else { 1 }, 2i32);
            loop {
                let (px, py) = (x + dx * i * sign, y + dy * i * sign);
                if px < 0 || py < 0 || px >= self.width as i32 || py >= self.height as i32 {
                    return i;
                }
                if self.at(px, py) != (part % 2 == 0) {
                    part += sign;
                    if !(0..5).contains(&part) {
                        return i;
                    }
                }
                runs[part as usize] += 1;
                if runs[part as usize] > most * 4 {
                    return i;
                }
                i += 1;
            }
        };
        walk(-1, &mut runs);
        let after = walk(1, &mut runs);
        let unit = finder_unit(&runs)?;
        Some((after as f32 - runs[4] as f32 - runs[3] as f32 - runs[2] as f32 / 2.0, unit))
    }

    /// Köşelerdeki üç büyük kare: ortaları ve bir noktanın eni.
    fn finders(&self) -> Vec<(Point, f32)> {
        let mut found: Vec<(Point, f32, f32)> = Vec::new();
        for y in 0..self.height {
            let mut runs = [0i32; 5];
            let mut now = false;
            for x in 0..=self.width {
                let on = self.at(x as i32, y as i32);
                if on == now && x < self.width {
                    runs[4] += 1;
                    continue;
                }
                // Koyu bir şerit bitti: son beşi büyük karenin kesiti mi?
                if now && let Some(unit) = finder_unit(&runs) {
                    let cx = x as f32 - runs[4] as f32 - runs[3] as f32 - runs[2] as f32 / 2.0;
                    self.confirm(cx, y as f32, unit, &mut found);
                }
                runs.rotate_left(1);
                runs[4] = 1;
                now = on;
            }
        }
        found.sort_by(|a, b| b.2.total_cmp(&a.2));
        found.into_iter().map(|(at, unit, _)| (at, unit)).collect()
    }

    fn confirm(&self, cx: f32, cy: f32, unit: f32, found: &mut Vec<(Point, f32, f32)>) {
        let most = (unit * 2.0).ceil() as i32 + 1;
        let Some((down, tall)) = self.cross(cx as i32, cy as i32, 0, 1, most) else { return };
        if tall > unit * 1.6 || unit > tall * 1.6 {
            return;
        }
        let y = cy.floor() + down;
        let Some((side, wide)) = self.cross(cx as i32, y as i32, 1, 0, most) else { return };
        let at = (cx.floor() + side, y);
        let unit = (wide + tall) / 2.0;
        match found.iter_mut().find(|(p, u, _)| (p.0 - at.0).abs() < u * 2.0 && (p.1 - at.1).abs() < u * 2.0) {
            Some((p, u, n)) => {
                *p = ((p.0 * *n + at.0) / (*n + 1.0), (p.1 * *n + at.1) / (*n + 1.0));
                *u = (*u * *n + unit) / (*n + 1.0);
                *n += 1.0;
            }
            None => found.push((at, unit, 1.0)),
        }
    }

    /// Beklenen yerin çevresindeki küçük hizalama karesi.
    fn mark(&self, near: Point, unit: f32, right: Point, down: Point) -> Option<Point> {
        let reach = (unit * 5.0) as i32;
        let mut best: Option<(u32, f32, Point)> = None;
        for oy in -reach..=reach {
            for ox in -reach..=reach {
                let at = (near.0 + ox as f32, near.1 + oy as f32);
                if !self.at(at.0 as i32, at.1 as i32) {
                    continue;
                }
                let mut right_ones = 0;
                for my in -2i32..=2 {
                    for mx in -2i32..=2 {
                        let p = (at.0 + right.0 * mx as f32 + down.0 * my as f32, at.1 + right.1 * mx as f32 + down.1 * my as f32);
                        right_ones += u32::from(self.at(p.0 as i32, p.1 as i32) == (mx.abs().max(my.abs()) != 1));
                    }
                }
                let far = (ox * ox + oy * oy) as f32;
                if right_ones >= 23 && best.is_none_or(|(n, d, _)| right_ones > n || right_ones == n && far < d) {
                    best = Some((right_ones, far, at));
                }
            }
        }
        // En iyi noktanın eşit iyi komşularının ortası alınır.
        let (_, _, at) = best?;
        let run = |dx: i32, dy: i32| (1..=(unit * 2.0) as i32).take_while(|i| self.at(at.0 as i32 + dx * i, at.1 as i32 + dy * i)).count() as f32;
        let whole = (at.0.floor() + 0.5, at.1.floor() + 0.5);
        Some((whole.0 + (run(1, 0) - run(-1, 0)) / 2.0, whole.1 + (run(0, 1) - run(0, -1)) / 2.0))
    }

    fn read(&self, corner: Point, right: Point, down: Point, unit: f32) -> Option<String> {
        let long = |a: Point, b: Point| (a.0 - b.0).hypot(a.1 - b.1);
        let guess = ((long(corner, right) + long(corner, down)) / 2.0 / unit + 7.0 - 17.0) / 4.0;
        let mut versions: Vec<i32> = (-2..=2).map(|i| guess.round() as i32 + i).filter(|v| (1..=40).contains(v)).collect();
        versions.sort_by(|a, b| (*a as f32 - guess).abs().total_cmp(&(*b as f32 - guess).abs()));
        for version in versions {
            let version = version as usize;
            let size = version * 4 + 17;
            let span = (size - 7) as f32;
            let (across, along) = (((right.0 - corner.0) / span, (right.1 - corner.1) / span), ((down.0 - corner.0) / span, (down.1 - corner.1) / span));
            let flat = |x: f32, y: f32| (corner.0 + across.0 * x + along.0 * y, corner.1 + across.1 * x + along.1 * y);
            let far = span - 3.0;
            let mark = (version >= 2).then(|| self.mark(flat(far, far), long(across, (0.0, 0.0)), across, along)).flatten();
            let ways = [mark.map(|m| (m, far)), Some((flat(span, span), span))];
            for (fourth, at) in ways.into_iter().flatten() {
                let Some(map) = Map::new([(0.0, 0.0), (span, 0.0), (0.0, span), (at, at)], [corner, right, down, fourth]) else { continue };
                let mut code = Code::new(size);
                for y in 0..size {
                    for x in 0..size {
                        let p = map.at(x as f32 - 3.0, y as f32 - 3.0);
                        code.set(x, y, self.at(p.0.floor() as i32, p.1.floor() as i32));
                    }
                }
                if let Some(text) = decode(&code) {
                    return Some(text);
                }
            }
        }
        None
    }

    fn texts(&self) -> Vec<String> {
        let finders = self.finders();
        let finders = &finders[..finders.len().min(24)];
        let mut found = Vec::new();
        let mut used = vec![false; finders.len()];
        for a in 0..finders.len() {
            for b in 0..finders.len() {
                for c in b + 1..finders.len() {
                    if a == b || a == c || used[a] || used[b] || used[c] {
                        continue;
                    }
                    let ((o, ua), (p, ub), (q, uc)) = (finders[a], finders[b], finders[c]);
                    let unit = (ua + ub + uc) / 3.0;
                    if [ua, ub, uc].iter().any(|u| (u - unit).abs() > unit * 0.35) {
                        continue;
                    }
                    let (v, w) = ((p.0 - o.0, p.1 - o.1), (q.0 - o.0, q.1 - o.1));
                    let (lv, lw) = (v.0.hypot(v.1), w.0.hypot(w.1));
                    // `o` dik köşede ve iki kenar yaklaşık eşit olmalı.
                    if lv.max(lw) > lv.min(lw) * 1.4 || lv < unit * 12.0 || (v.0 * w.0 + v.1 * w.1).abs() > lv * lw * 0.3 {
                        continue;
                    }
                    let (right, down) = if v.0 * w.1 - v.1 * w.0 > 0.0 { (p, q) } else { (q, p) };
                    if let Some(text) = self.read(o, right, down, unit) {
                        [a, b, c].iter().for_each(|i| used[*i] = true);
                        if !found.contains(&text) {
                            found.push(text);
                        }
                    }
                }
            }
        }
        found
    }
}

/// Şeritler 1:1:3:1:1 ise bir noktanın eni.
fn finder_unit(runs: &[i32; 5]) -> Option<f32> {
    let unit = runs.iter().sum::<i32>() as f32 / 7.0;
    let near = |run: i32, times: f32| (run as f32 - unit * times).abs() <= (unit * times * 0.4).max(0.8);
    (unit >= 1.0 && runs.iter().all(|r| *r > 0) && near(runs[2], 3.0) && [0, 1, 3, 4].iter().all(|&i| near(runs[i], 1.0))).then_some(unit)
}

/// Dört noktayı dört noktaya götüren perspektif.
struct Map([f64; 8]);

impl Map {
    fn new(from: [Point; 4], to: [Point; 4]) -> Option<Self> {
        let mut rows = [[0f64; 9]; 8];
        for i in 0..4 {
            let (x, y, u, v) = (from[i].0 as f64, from[i].1 as f64, to[i].0 as f64, to[i].1 as f64);
            rows[i * 2] = [x, y, 1.0, 0.0, 0.0, 0.0, -u * x, -u * y, u];
            rows[i * 2 + 1] = [0.0, 0.0, 0.0, x, y, 1.0, -v * x, -v * y, v];
        }
        for i in 0..8 {
            let best = (i..8).max_by(|&a, &b| rows[a][i].abs().total_cmp(&rows[b][i].abs()))?;
            rows.swap(i, best);
            if rows[i][i].abs() < 1e-9 {
                return None;
            }
            let lead = rows[i];
            for (j, row) in rows.iter_mut().enumerate() {
                if j != i {
                    let factor = row[i] / lead[i];
                    row.iter_mut().zip(lead).for_each(|(r, l)| *r -= factor * l);
                }
            }
        }
        Some(Self(std::array::from_fn(|i| rows[i][8] / rows[i][i])))
    }

    fn at(&self, x: f32, y: f32) -> Point {
        let (x, y, m) = (x as f64, y as f64, &self.0);
        let under = m[6] * x + m[7] * y + 1.0;
        (((m[0] * x + m[1] * y + m[2]) / under) as f32, ((m[3] * x + m[4] * y + m[5]) / under) as f32)
    }
}

/// Resimdeki kodların yazıları. `rgba`: nokta başına dört bayt.
pub fn read(rgba: &[u8], width: usize, height: usize) -> Vec<String> {
    if width < 21 || height < 21 || rgba.len() < width * height * 4 {
        return Vec::new();
    }
    let grey: Vec<u8> = rgba.chunks_exact(4).map(|p| ((p[0] as u32 * 3 + p[1] as u32 * 6 + p[2] as u32) / 10) as u8).collect();
    let mut all = Vec::new();
    for reach in [width.min(height) / 8, 24] {
        for turned in [false, true] {
            let dots = Dots::new(&grey, width, height, reach.max(8));
            for text in if turned { dots.turned() } else { dots }.texts() {
                if !all.contains(&text) {
                    all.push(text);
                }
            }
        }
        if !all.is_empty() {
            break;
        }
    }
    all
}

/// Kodun resmi: çevresinde dört nokta boşlukla, siyah beyaz.
pub fn picture(code: &Code, scale: usize) -> (usize, Vec<u8>) {
    let side = (code.size + 8) * scale;
    let mut pixels = vec![255u8; side * side * 4];
    for y in 0..code.size * scale {
        for x in 0..code.size * scale {
            if code.at(x / scale, y / scale) {
                let at = ((y + 4 * scale) * side + x + 4 * scale) * 4;
                pixels[at..at + 3].fill(0);
            }
        }
    }
    (side, pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINK: &str = "https://github.com/canraenn9/solis";

    #[test]
    fn every_size_comes_back() {
        for length in [1, 14, 60, 150, 300, 700, 1500, 2331] {
            let text: String = "Solis çğ 0123 ".chars().cycle().scan(0, |n, c| { *n += c.len_utf8(); (*n <= length).then_some(c) }).collect();
            let code = encode(&text).unwrap();
            assert_eq!(decode(&code).as_deref(), Some(text.as_str()), "{length}");
        }
        assert!(encode(&"a".repeat(3000)).is_none());
    }

    #[test]
    fn a_damaged_code_is_still_read() {
        let mut code = encode(LINK).unwrap();
        for i in 0..3 {
            let (x, y) = (10 + i * 2, 12);
            let on = code.at(x, y);
            code.set(x, y, !on);
        }
        assert_eq!(decode(&code).as_deref(), Some(LINK));
    }

    #[test]
    fn numbers_and_capitals_are_read() {
        // Sayı: 0123456, büyük harf: AC-42.
        let bits = "0001 0000000111 0000001100 0101011001 0110  0010 000000101 00111001110 11100111001 000010 0000";
        let bits: Vec<u8> = bits.bytes().filter(|b| *b != b' ').map(|b| b - b'0').collect();
        let data: Vec<u8> = bits.chunks(8).map(|c| c.iter().enumerate().fold(0, |sum, (i, b)| sum | b << (7 - i))).collect();
        assert_eq!(read_text(&data, 1).as_deref(), Some("0123456AC-42"));
    }

    /// Kodu ekranın bir yerine, çevrilmiş ve büyütülmüş olarak çizer.
    fn screen(text: &str, unit: f32, turn: f32, colors: ([u8; 3], [u8; 3])) -> (Vec<u8>, usize, usize) {
        let code = encode(text).unwrap();
        let (width, height) = (900, 700);
        let mut pixels = vec![0u8; width * height * 4];
        for y in 0..height {
            for x in 0..width {
                let (dx, dy) = (x as f32 - 470.0, y as f32 - 350.0);
                let (u, v) = ((dx * turn.cos() + dy * turn.sin()) / unit + code.size as f32 / 2.0, (dy * turn.cos() - dx * turn.sin()) / unit + code.size as f32 / 2.0);
                let quiet = -4.0..code.size as f32 + 4.0;
                let inside = |v: f32| (0.0..code.size as f32).contains(&v);
                let color = if !(quiet.contains(&u) && quiet.contains(&v)) {
                    // Çevresi rastgele desenli.
                    if (x / 7 * 13 + y / 11 * 29) % 5 < 2 { [40, 44, 60] } else { [120, 130, 140] }
                } else if inside(u) && inside(v) && code.at(u as usize, v as usize) {
                    colors.0
                } else {
                    colors.1
                };
                pixels[(y * width + x) * 4..][..3].copy_from_slice(&color);
            }
        }
        (pixels, width, height)
    }

    #[test]
    fn codes_on_a_screen_are_found() {
        let (black, white) = ([0; 3], [255; 3]);
        for (unit, turn, colors) in [(3.0, 0.0, (black, white)), (8.0, 0.0, (black, white)), (4.6, 0.0, (black, white)), (7.0, 0.35, (black, white)), (6.0, 1.9, (black, white)), (6.0, 0.0, (white, [30, 30, 34])), (6.0, 0.0, ([20, 60, 160], [240, 230, 210]))] {
            let (pixels, width, height) = screen(LINK, unit, turn, colors);
            assert_eq!(read(&pixels, width, height), [LINK], "{unit} {turn} {colors:?}");
        }
        let long = "https://example.com/".to_owned() + &"abc123/".repeat(30);
        let (pixels, width, height) = screen(&long, 6.0, 0.1, (black, white));
        assert_eq!(read(&pixels, width, height), [long]);
    }

    #[test]
    fn an_empty_screen_has_none() {
        assert!(read(&vec![200; 400 * 300 * 4], 400, 300).is_empty());
        assert!(read(&[], 0, 0).is_empty());
    }

    #[test]
    #[ignore = "Başka bir programla karşılaştırmak için kodları dosyaya yazar."]
    fn written_for_others() {
        let dir = std::path::PathBuf::from(std::env::var("SOLIS_QR").unwrap());
        for (i, text) in [LINK.to_owned(), "Merhaba dünya".into(), "x".repeat(400), "y".repeat(1800)].iter().enumerate() {
            let (side, pixels) = picture(&encode(text).unwrap(), 6);
            image::save_buffer(dir.join(format!("{i}.png")), &pixels, side as u32, side as u32, image::ColorType::Rgba8).unwrap();
        }
        // Başka programların yazdığı kodlar.
        for name in std::env::var("SOLIS_QR_OKU").unwrap_or_default().split(',').filter(|n| !n.is_empty()) {
            let picture = image::open(dir.join(name)).unwrap().into_rgba8();
            println!("{name}: {:?}", read(&picture, picture.width() as usize, picture.height() as usize));
        }
    }
}
