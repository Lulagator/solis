//! Kayıt defterinden küçük okumalar; yazma yalnızca `HKEY_CURRENT_USER`a.

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::System::Registry::*;
use windows::core::{HSTRING, PWSTR};

/// Ham değer; türüne bakılmaz.
pub fn bytes(path: &str, name: &str) -> Option<Vec<u8>> {
    bytes_of(HKEY_CURRENT_USER, path, name)
}

fn bytes_of(root: HKEY, path: &str, name: &str) -> Option<Vec<u8>> {
    let (path, name) = (HSTRING::from(path), HSTRING::from(name));
    let mut len = 0;
    unsafe {
        if RegGetValueW(root, &path, &name, RRF_RT_ANY, None, None, Some(&mut len)) != ERROR_SUCCESS {
            return None;
        }
        let mut data = vec![0u8; len as usize];
        let result = RegGetValueW(root, &path, &name, RRF_RT_ANY, None, Some(data.as_mut_ptr().cast()), Some(&mut len));
        data.truncate(len as usize);
        (result == ERROR_SUCCESS).then_some(data)
    }
}

pub fn text(path: &str, name: &str) -> Option<String> {
    text_of(HKEY_CURRENT_USER, path, name)
}

pub fn text_of(root: HKEY, path: &str, name: &str) -> Option<String> {
    let wide: Vec<u16> = bytes_of(root, path, name)?.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).collect();
    Some(String::from_utf16_lossy(&wide).trim_end_matches('\0').to_owned())
}

pub fn number(path: &str, name: &str) -> Option<u32> {
    bytes(path, name)?.try_into().ok().map(u32::from_le_bytes)
}

pub fn set_number(path: &str, name: &str, value: u32) -> windows::core::Result<()> {
    let data = (&raw const value).cast();
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(path), &HSTRING::from(name), REG_DWORD.0, Some(data), 4) }.ok()
}

pub fn set_text(path: &str, name: &str, value: &str) -> windows::core::Result<()> {
    let wide: Vec<u16> = value.encode_utf16().chain([0]).collect();
    let size = (wide.len() * 2) as u32;
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(path), &HSTRING::from(name), REG_SZ.0, Some(wide.as_ptr().cast()), size) }.ok()
}

/// Değer zaten yoksa da başarılı sayılır.
pub fn remove(path: &str, name: &str) -> windows::core::Result<()> {
    match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(path), &HSTRING::from(name)) } {
        ERROR_FILE_NOT_FOUND => Ok(()),
        result => result.ok(),
    }
}

pub fn children(path: &str) -> Vec<String> {
    children_of(HKEY_CURRENT_USER, path)
}

pub fn children_of(root: HKEY, path: &str) -> Vec<String> {
    let mut names = Vec::new();
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_READ, &mut key) != ERROR_SUCCESS {
            return names;
        }
        loop {
            let mut name = [0u16; 256];
            let mut len = name.len() as u32;
            let index = names.len() as u32;
            if RegEnumKeyExW(key, index, Some(PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None) != ERROR_SUCCESS {
                break;
            }
            names.push(String::from_utf16_lossy(&name[..len as usize]));
        }
        let _ = RegCloseKey(key);
    }
    names
}
