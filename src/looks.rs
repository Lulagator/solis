//! Başlat düğmesinin resmi ve kullanıcının resmi. Seçim
//! `%USERPROFILE%\.solis\looks.toml` dosyasında, eklenen düğmeler
//! `.solis\start-buttons` klasöründe durur.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH};
use windows::core::{HRESULT, PCSTR, PCWSTR, w};

use crate::store::Store;

/// Bir düğme karesinin en büyük kenarı; duvar kağıtları düğme sanılmasın.
const LARGEST: u32 = 300;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choice {
    /// Boşsa Windows logosu.
    pub start_button: String,
    /// Boşsa Windows hesabının resmi.
    pub picture: String,
}

pub struct Looks {
    pub choice: Store<Choice>,
    folder: PathBuf,
}

impl Looks {
    pub fn new(dir: &Path) -> Self {
        Self { choice: Store::new(dir, "looks.toml", "görünüm"), folder: dir.join("start-buttons") }
    }

    /// Eklenmiş düğmeler: ad ve dosya.
    pub fn buttons(&self) -> Vec<(String, PathBuf)> {
        let mut found: Vec<_> = fs::read_dir(&self.folder)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| Some((e.path().file_stem()?.to_str()?.to_owned(), e.path())))
            .collect();
        found.sort();
        found
    }

    /// Seçili düğmenin üç hali: olağan, fare üstünde, basılı.
    pub fn start_states(&self) -> Option<[Image; 3]> {
        let name = self.choice.get().start_button.clone();
        let (_, file) = self.buttons().into_iter().find(|(n, _)| *n == name)?;
        states(&file)
    }

    pub fn picture(&self) -> Image {
        let chosen = self.choice.get().picture.clone();
        let file = if chosen.is_empty() { windows_picture() } else { Some(PathBuf::from(chosen)) };
        file.and_then(|f| square(&f)).unwrap_or_default()
    }

    /// Klasördeki düğme resimlerini alır; her takımın en büyüğü kalır.
    /// Alınanların adını döndürür.
    pub fn import(&self, from: &Path) -> Vec<String> {
        let mut best: std::collections::BTreeMap<String, (u32, PathBuf)> = Default::default();
        let mut waiting = vec![(from.to_owned(), 3)];
        while let Some((folder, depth)) = waiting.pop() {
            for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    if depth > 1 {
                        waiting.push((path, depth - 1));
                    }
                    continue;
                }
                let Some((name, side)) = button(&path) else { continue };
                if best.get(&name).is_none_or(|(had, _)| side > *had) {
                    best.insert(name, (side, path));
                }
            }
        }
        if best.is_empty() || fs::create_dir_all(&self.folder).is_err() {
            return Vec::new();
        }
        best.into_iter()
            .filter_map(|(name, (_, path))| {
                let kind = path.extension()?.to_str()?.to_lowercase();
                fs::copy(&path, self.folder.join(format!("{name}.{kind}"))).ok()?;
                Some(name)
            })
            .collect()
    }
}

/// `X-Start11-Button-40x120` ile `X-Start11-Button-64x192` aynı takımdır.
fn set_name(stem: &str) -> &str {
    let is_size = |part: &str| part.split_once('x').is_some_and(|(a, b)| a.parse::<u32>().is_ok() && b.parse::<u32>().is_ok());
    let mut name = stem.rsplit_once(['-', '_', ' ']).filter(|(_, end)| is_size(end)).map_or(stem, |(rest, _)| rest);
    for tail in ["-Button", "-Start11"] {
        name = name.strip_suffix(tail).unwrap_or(name);
    }
    name
}

/// Üç hali alt alta dizilmiş bir resimse takım adı ve karenin kenarı.
fn button(path: &Path) -> Option<(String, u32)> {
    let kind = path.extension()?.to_str()?.to_lowercase();
    if kind != "png" && kind != "bmp" {
        return None;
    }
    let (width, height) = image::image_dimensions(path).ok()?;
    let side = frame_side(width, height)?;
    Some((set_name(path.file_stem()?.to_str()?).to_owned(), side))
}

fn frame_side(width: u32, height: u32) -> Option<u32> {
    let tall = height / 3;
    (height % 3 == 0 && width <= height && (16..=LARGEST).contains(&tall)).then_some(tall)
}

fn buffer(pixels: &image::RgbaImage) -> Image {
    Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(pixels.as_raw(), pixels.width(), pixels.height()))
}

/// Resimdeki üç kare. Kare, resmin ortasından alınır.
fn states(file: &Path) -> Option<[Image; 3]> {
    let all = image::open(file).ok()?.to_rgba8();
    let tall = frame_side(all.width(), all.height())?;
    let wide = tall.min(all.width());
    let left = (all.width() - wide) / 2;
    Some([0, 1, 2].map(|i| buffer(&image::imageops::crop_imm(&all, left, i * tall, wide, tall).to_image())))
}

/// Menüdeki küçük örnek: düğmenin olağan hali.
pub fn preview(file: &Path) -> Image {
    states(file).map(|[normal, ..]| normal).unwrap_or_default()
}

/// Ortasından kare kesilmiş, küçültülmüş resim.
fn square(file: &Path) -> Option<Image> {
    let picture = image::open(file).ok()?;
    Some(buffer(&picture.resize_to_fill(96, 96, image::imageops::FilterType::Triangle).to_rgba8()))
}

/// Windows hesabının resmi. Üreticinin koyduğu hazır resim kayıt defterinde
/// durmaz; bu yüzden kabuğun kendisine sorulur (`shell32`, sıra no 261).
fn windows_picture() -> Option<PathBuf> {
    type Ask = unsafe extern "system" fn(PCWSTR, u32, *mut u16, i32) -> HRESULT;
    let mut path = [0u16; 520];
    unsafe {
        let shell = LoadLibraryW(w!("shell32.dll")).ok()?;
        let ask: Ask = std::mem::transmute(GetProcAddress(shell, PCSTR(261 as *const u8))?);
        ask(PCWSTR::null(), 0x8000_0000, path.as_mut_ptr(), path.len() as i32).ok().ok()?;
    }
    let end = path.iter().position(|c| *c == 0)?;
    let file = PathBuf::from(String::from_utf16_lossy(&path[..end]));
    file.is_file().then_some(file)
}

/// Program ya da kısayolunu seçtirir. COM'u kurulu bir iş parçacığında çağrılır.
pub fn choose_program() -> Option<PathBuf> {
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let kinds = [COMDLG_FILTERSPEC { pszName: w!("EXE, LNK"), pszSpec: w!("*.exe;*.lnk") }];
        dialog.SetFileTypes(&kinds).ok()?;
        dialog.Show(None).ok()?;
        crate::catalog::name(&dialog.GetResult().ok()?, SIGDN_FILESYSPATH).map(PathBuf::from)
    }
}

/// Windows'un seçme penceresi. COM'u kurulu bir iş parçacığında çağrılır.
pub fn choose(folder: bool) -> Option<PathBuf> {
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        if folder {
            dialog.SetOptions(dialog.GetOptions().ok()? | FOS_PICKFOLDERS).ok()?;
        } else {
            let kinds = [COMDLG_FILTERSPEC { pszName: w!("PNG, JPG, BMP"), pszSpec: w!("*.png;*.jpg;*.jpeg;*.bmp;*.webp") }];
            dialog.SetFileTypes(&kinds).ok()?;
        }
        dialog.Show(None).ok()?;
        crate::catalog::name(&dialog.GetResult().ok()?, SIGDN_FILESYSPATH).map(PathBuf::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "bu bilgisayarın hesabını okur"]
    fn this_account_has_a_picture() {
        assert!(windows_picture().is_some_and(|file| square(&file).is_some()));
    }

    #[test]
    fn button_strips_are_told_from_other_pictures() {
        assert_eq!(frame_side(192, 192), Some(64));
        assert_eq!(frame_side(41, 123), Some(41));
        assert_eq!(frame_side(1000, 1300), None);
        assert_eq!(frame_side(304, 304), None);
        assert_eq!(frame_side(2000, 96), None);
    }

    #[test]
    fn sizes_of_one_button_share_a_name() {
        assert_eq!(set_name("AnthraciteRetro-Start11-Button-64x192"), "AnthraciteRetro");
        assert_eq!(set_name("DIAGON-Start11-96x288"), "DIAGON");
        assert_eq!(set_name("NeuriconsStart"), "NeuriconsStart");
    }
}
