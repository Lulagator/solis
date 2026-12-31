//! Uzun listeler exe'de sıkıştırılmış durur; yalnızca gerekeni, gerektiğinde açılır.
//! `build.rs` hepsini `OUT_DIR` içine koyar.

/// Derlenirken sıkıştırılmış dosya: `src/<ad>.txt` ya da bir dilin yazıları.
macro_rules! packed {
    ($name:expr) => {
        include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".z"))
    };
}

/// Açılmış yazı. Bozuk olamaz, exe'nin kendi içinden gelir.
pub fn text(bytes: &[u8]) -> String {
    miniz_oxide::inflate::decompress_to_vec(bytes).ok().and_then(|raw| String::from_utf8(raw).ok()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    #[test]
    fn lists_come_back_as_they_were() {
        for (packed, plain) in [
            (&packed!("emoji")[..], include_str!("emoji.txt")),
            (packed!("symbols"), include_str!("symbols.txt")),
            (packed!("faces"), include_str!("faces.txt")),
            (packed!("logos"), include_str!("logos.txt")),
            (packed!("spoken"), include_str!("spoken.txt")),
        ] {
            assert_eq!(super::text(packed), plain.replace("\r\n", "\n"));
        }
        assert_eq!(super::text(b"bozuk"), "");
    }
}
