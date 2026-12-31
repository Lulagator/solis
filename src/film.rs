//! Kısa videoların kareleri, Windows'un kendi çözücüsüyle (Media Foundation).
//! Kitaplıkları exe'ye bağlanmaz: Windows'un N sürümlerinde yokturlar, o zaman
//! yalnızca bu videolar görünmez.

use std::ffi::c_void;
use std::time::Duration;

use slint::{Rgba8Pixel, SharedPixelBuffer};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::IStream;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::core::{GUID, HRESULT, Interface, PCSTR, PCWSTR, Result, s, w};

pub type Frame = (SharedPixelBuffer<Rgba8Pixel>, Duration);

/// Saniyede en çok on beş kare: oynarken fark edilmez, dosyası da küçük kalır.
const APART: i64 = 10_000_000 / 15;
const LONGEST: i64 = 10 * 10_000_000;
/// On saniyede saniyede 240 kareden çoğu olmaz.
const TRIES: usize = 3000;

fn function(library: PCWSTR, name: PCSTR) -> Option<unsafe extern "system" fn() -> isize> {
    unsafe { GetProcAddress(LoadLibraryExW(library, None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?, name) }
}

macro_rules! borrowed {
    ($library:literal, $name:literal, fn($($kind:ty),*)) => {
        function(w!($library), s!($name)).map(|found| unsafe {
            std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "system" fn($($kind),*) -> HRESULT>(found)
        })
    };
}

/// En uzun kenarı `side` noktaya indirilmiş kareler; çözülemeyen video boş döner.
/// COM'u kurulu iş parçacığında çağrılır.
pub fn frames(bytes: &[u8], side: u32, most: usize) -> Vec<Frame> {
    read(bytes, side, most).unwrap_or_default()
}

fn read(bytes: &[u8], side: u32, most: usize) -> Option<Vec<Frame>> {
    let start = borrowed!("mfplat.dll", "MFStartup", fn(u32, u32))?;
    let stop = borrowed!("mfplat.dll", "MFShutdown", fn())?;
    unsafe { start(MF_VERSION, MFSTARTUP_LITE) }.ok().ok()?;
    let found = decode(bytes, side, most);
    let _ = unsafe { stop() };
    found?.ok()
}

fn decode(bytes: &[u8], side: u32, most: usize) -> Option<Result<Vec<Frame>>> {
    let attributes = borrowed!("mfplat.dll", "MFCreateAttributes", fn(*mut *mut c_void, u32))?;
    let kind = borrowed!("mfplat.dll", "MFCreateMediaType", fn(*mut *mut c_void))?;
    let wrap = borrowed!("mfplat.dll", "MFCreateMFByteStreamOnStream", fn(*mut c_void, *mut *mut c_void))?;
    let open = borrowed!("mfreadwrite.dll", "MFCreateSourceReaderFromByteStream", fn(*mut c_void, *mut c_void, *mut *mut c_void))?;
    let made = |make: &dyn Fn(*mut *mut c_void) -> HRESULT| {
        let mut raw = std::ptr::null_mut();
        make(&mut raw).ok().map(|()| raw)
    };
    Some((|| unsafe {
        let stream: IStream = SHCreateMemStream(Some(bytes)).ok_or_else(windows::core::Error::from_thread)?;
        let stream = IMFByteStream::from_raw(made(&|out| wrap(stream.as_raw(), out))?);
        let options = IMFAttributes::from_raw(made(&|out| attributes(out, 1))?);
        // Çıkan kareler doğrudan renge çevrilsin.
        options.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
        let reader = IMFSourceReader::from_raw(made(&|out| open(stream.as_raw(), options.as_raw(), out))?);
        let video = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        let wanted = IMFMediaType::from_raw(made(&|out| kind(out))?);
        wanted.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        wanted.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32 as *const GUID)?;
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        reader.SetStreamSelection(video, true)?;
        reader.SetCurrentMediaType(video, None, &wanted)?;
        // Karenin eni, boyu ve bir satırının bayt sayısı; satırlar aşağıdan yukarı
        // dizilmişse o eksidir.
        let shape = || {
            let kind = reader.GetCurrentMediaType(video)?;
            let size = kind.GetUINT64(&MF_MT_FRAME_SIZE)?;
            let (wide, high) = ((size >> 32) as u32, size as u32);
            Ok::<_, windows::core::Error>((wide, high, kind.GetUINT32(&MF_MT_DEFAULT_STRIDE).map_or(wide as isize * 4, |pitch| pitch as i32 as isize)))
        };
        let (wide, high, mut pitch) = shape()?;
        if wide == 0 || high == 0 || wide.max(high) > 8192 {
            return Ok(Vec::new());
        }
        let mut rows = high;
        let mut found: Vec<(SharedPixelBuffer<Rgba8Pixel>, i64)> = Vec::new();
        let mut end = 0;
        // Bozuk bir video hiç bitmeden boş kare verebilir.
        for _ in 0..TRIES {
            if found.len() >= most {
                break;
            }
            let (mut flags, mut at, mut sample) = (0, 0, None);
            reader.ReadSample(video, 0, None, Some(&mut flags), Some(&mut at), Some(&mut sample))?;
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
            // Çözücü ilk karede asıl boyu söyler: kenarları on altının katına tamamlanmıştır.
            if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                (_, rows, pitch) = shape()?;
            }
            let Some(sample) = sample else { continue };
            end = at.saturating_add(sample.GetSampleDuration().unwrap_or(APART));
            if at > LONGEST {
                break;
            }
            // Zaman damgaları yuvarlanır, bir kare atlanmasın.
            if found.last().is_some_and(|(_, last)| at.saturating_sub(*last) < APART - 20_000) {
                continue;
            }
            let buffer = sample.ConvertToContiguousBuffer()?;
            let (mut first, mut length) = (std::ptr::null_mut(), 0);
            buffer.Lock(&mut first, None, Some(&mut length))?;
            let dots = if first.is_null() { &[][..] } else { std::slice::from_raw_parts(first, length as usize) };
            let row = pitch.unsigned_abs();
            let whole = row >= wide as usize * 4 && rows >= high && dots.len() >= row * rows as usize;
            let picture = whole.then(|| {
                shrink(wide, high, side, |x, y| {
                    let y = if pitch < 0 { rows - 1 - y } else { y };
                    let at = y as usize * row + x as usize * 4;
                    [dots[at + 2], dots[at + 1], dots[at], 255]
                })
            });
            buffer.Unlock()?;
            let Some(picture) = picture else { break };
            found.push((picture, at));
        }
        let ends: Vec<i64> = found.iter().skip(1).map(|(_, at)| *at).chain([end]).collect();
        let delay = |from: i64, to: i64| Duration::from_nanos(to.saturating_sub(from).clamp(200_000, 10_000_000) as u64 * 100);
        Ok(found.into_iter().zip(ends).map(|((picture, at), next)| (picture, delay(at, next))).collect())
    })())
}

/// Resmi, sığdığı en büyük tam bölümle küçültür: her nokta altındakilerin ortalamasıdır.
pub fn shrink(wide: u32, high: u32, side: u32, dot: impl Fn(u32, u32) -> [u8; 4]) -> SharedPixelBuffer<Rgba8Pixel> {
    let longest = wide.max(high).max(1);
    let to = |length: u32| if longest <= side { length } else { (length * side).div_ceil(longest).max(1) };
    let mut out = SharedPixelBuffer::<Rgba8Pixel>::new(to(wide), to(high));
    let (small_wide, small_high) = (out.width(), out.height());
    let span = |at: u32, small: u32, large: u32| (at * large / small, ((at + 1) * large / small).max(at * large / small + 1).min(large));
    for (y, row) in out.make_mut_slice().chunks_exact_mut(small_wide.max(1) as usize).enumerate() {
        let (top, bottom) = span(y as u32, small_high, high);
        for (x, to) in row.iter_mut().enumerate() {
            let (left, right) = span(x as u32, small_wide, wide);
            // Saydam noktaların rengi karışmasın.
            let (mut color, mut alpha, mut count) = ([0u32; 3], 0u32, 0u32);
            for y in top..bottom {
                for x in left..right {
                    let from = dot(x, y);
                    (0..3).for_each(|i| color[i] += from[i] as u32 * from[3] as u32);
                    alpha += from[3] as u32;
                    count += 1;
                }
            }
            let of = |i: usize| (color[i] / alpha.max(1)) as u8;
            *to = Rgba8Pixel::new(of(0), of(1), of(2), (alpha / count.max(1)) as u8);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_shrink_to_the_wanted_side() {
        let half = shrink(400, 200, 100, |x, _| if x < 200 { [255, 0, 0, 255] } else { [0, 0, 255, 0] });
        assert_eq!((half.width(), half.height()), (100, 50));
        assert_eq!(half.as_slice()[0], Rgba8Pixel::new(255, 0, 0, 255));
        assert_eq!(half.as_slice()[99].a, 0);
        let same = shrink(3, 2, 100, |x, y| [x as u8, y as u8, 0, 255]);
        assert_eq!((same.width(), same.height(), same.as_slice()[5]), (3, 2, Rgba8Pixel::new(2, 1, 0, 255)));
    }

    #[test]
    fn what_is_not_a_video_has_no_frames() {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        assert!(frames(b"....ftypmp42 bozuk", 200, 5).is_empty() && frames(b"", 200, 5).is_empty());
    }
}
