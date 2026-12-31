use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;
use std::{env, fs};

use embed_manifest::{embed_manifest, empty_manifest, manifest::HeapType};

fn main() {
    // Windows'un yeni bellek yöneticisi aynı işi yaklaşık onda bir az bellekle görüyor.
    let manifest = empty_manifest().heap_type(HeapType::SegmentHeap);
    if env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|kind| kind == "msvc") {
        // ARM64'te windres yok; Microsoft'un bağlayıcısı kaynak dosyasını olduğu gibi alır.
        let file = Path::new(&env::var("OUT_DIR").expect("OUT_DIR")).join("solis.res");
        fs::write(&file, resource(&manifest.to_string())).expect("exe bilgisi yazılamadı");
        println!("cargo:rustc-link-arg-bins=/MANIFEST:NO");
        println!("cargo:rustc-link-arg-bins={}", file.display());
    } else {
        embed_manifest(manifest).expect("exe bildirimi eklenemedi");
        if let Err(e) = embed_version() {
            println!("cargo:warning=exe'ye sürüm bilgisi eklenemedi: {e}");
        }
    }
    pack().expect("yazılar sıkıştırılamadı");
    let config = slint_build::CompilerConfiguration::new()
        .with_edition((1, 19))
        .with_default_translation_context(slint_build::DefaultTranslationContext::None)
        // Simgeler exe'nin içinde olsun, proje klasörü taşınsa da çalışsın.
        .embed_resources(slint_build::EmbedResourcesKind::EmbedFiles);
    slint_build::compile_with_config("ui/bar.slint", config).expect("ui/bar.slint derlenemedi");
}

/// Çeviriler ve uzun listeler. Her dilin yazıları, `keys` içindeki Türkçelerin
/// sırasıyla ve aralarında sıfırla durur; olmayanın yeri boştur.
fn pack() -> Result<(), Box<dyn std::error::Error>> {
    let out = env::var("OUT_DIR")?;
    let write = |name: &str, text: &str| fs::write(Path::new(&out).join(format!("{name}.z")), miniz_oxide::deflate::compress_to_vec(text.as_bytes(), 10));
    println!("cargo:rerun-if-changed=lang");
    let mut languages = Vec::new();
    for folder in fs::read_dir("lang")?.flatten() {
        let po = folder.path().join("LC_MESSAGES/solis.po");
        println!("cargo:rerun-if-changed={}", po.display());
        languages.push((folder.file_name().to_string_lossy().into_owned(), read(&fs::read_to_string(po)?)));
    }
    let keys: BTreeSet<&String> = languages.iter().flat_map(|(_, words)| words.keys()).collect();
    write("keys", &keys.iter().map(|key| key.as_str()).collect::<Vec<_>>().join("\0"))?;
    for (code, words) in &languages {
        write(code, &keys.iter().map(|key| words.get(*key).map_or("", String::as_str)).collect::<Vec<_>>().join("\0"))?;
    }
    for name in ["emoji", "symbols", "faces", "logos", "spoken"] {
        println!("cargo:rerun-if-changed=src/{name}.txt");
        write(name, &fs::read_to_string(format!("src/{name}.txt"))?.replace("\r\n", "\n"))?;
    }
    Ok(())
}

fn read(po: &str) -> BTreeMap<String, String> {
    let quoted = |line: &str, name| Some(line.strip_prefix(name)?.trim().strip_prefix('"')?.strip_suffix('"')?.replace("\\n", "\n").replace("\\\"", "\""));
    let (mut words, mut from) = (BTreeMap::new(), String::new());
    for line in po.lines() {
        if let Some(text) = quoted(line, "msgid ") {
            from = text;
        } else if let Some(text) = quoted(line, "msgstr ").filter(|text| !from.is_empty() && !text.is_empty()) {
            words.insert(from.clone(), text);
        }
    }
    words
}

/// Programın adı, sürümü ve kaynağı dosyanın özelliklerinde görünsün: kullanıcı da
/// virüs tarayıcısı da dosyanın ne olduğunu oradan okur.
fn embed_version() -> Result<(), Box<dyn std::error::Error>> {
    let version = env::var("CARGO_PKG_VERSION")?;
    let source = env::var("CARGO_PKG_REPOSITORY")?;
    let dir = env::var("OUT_DIR")?;
    let numbers = format!("{},0", version.split('-').next().unwrap_or_default().replace('.', ","));
    let text = format!(
        r#"1 VERSIONINFO
FILEVERSION {numbers}
PRODUCTVERSION {numbers}
FILEOS 0x40004
FILETYPE 1
{{
  BLOCK "StringFileInfo"
  {{
    BLOCK "040904B0"
    {{
      VALUE "CompanyName", "Solis (open source)"
      VALUE "FileDescription", "Solis - Windows taskbar replacement"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "solis"
      VALUE "LegalCopyright", "GPL-3.0-only"
      VALUE "OriginalFilename", "solis.exe"
      VALUE "ProductName", "Solis"
      VALUE "ProductVersion", "{version}"
      VALUE "Comments", "{source}"
    }}
  }}
  BLOCK "VarFileInfo"
  {{
    VALUE "Translation", 0x409, 1200
  }}
}}
"#
    );
    let (script, object) = (Path::new(&dir).join("surum.rc"), Path::new(&dir).join("surum.o"));
    fs::write(&script, text)?;
    let done = Command::new("windres").arg(&script).args(["-O", "coff", "-o"]).arg(&object).status()?;
    if !done.success() {
        return Err(format!("windres: {done}").into());
    }
    println!("cargo:rustc-link-arg-bins={}", object.display());
    Ok(())
}

/// Exe bildirimi ve `windres`in yaptığı sürüm bilgisinin aynısı, derlenmiş kaynak (.res) olarak.
fn resource(manifest: &str) -> Vec<u8> {
    let (version, source) = (env!("CARGO_PKG_VERSION"), env!("CARGO_PKG_REPOSITORY"));
    let texts = [
        ("CompanyName", "Solis (open source)"),
        ("FileDescription", "Solis - Windows taskbar replacement"),
        ("FileVersion", version),
        ("InternalName", "solis"),
        ("LegalCopyright", "GPL-3.0-only"),
        ("OriginalFilename", "solis.exe"),
        ("ProductName", "Solis"),
        ("ProductVersion", version),
        ("Comments", source),
    ];
    let wide = |text: &str| text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
    let strings = texts.map(|(name, text)| block(name, 1, text.encode_utf16().count() + 1, &wide(text), &[]));
    let table = block("040904B0", 1, 0, &[], &strings);
    let language = block("Translation", 0, 4, &[0x09, 0x04, 0xB0, 0x04], &[]);
    let mut parts = version.split('-').next().unwrap_or_default().split('.').map(|part| part.parse::<u32>().unwrap_or(0));
    let mut part = || parts.next().unwrap_or(0);
    let (high, low) = (part() << 16 | part(), part() << 16);
    // VS_FIXEDFILEINFO: imza, biçim, sürümler, bayraklar, Windows, program.
    let fixed = [0xFEEF_04BD, 0x1_0000, high, low, high, low, 0x3F, 0, 0x4_0004, 1, 0, 0, 0].map(u32::to_le_bytes).concat();
    let info = block("VS_VERSION_INFO", 0, fixed.len(), &fixed, &[block("StringFileInfo", 1, 0, &[], &[table]), block("VarFileInfo", 1, 0, &[], &[language])]);
    // Boş ilk kayıt, sonra türü 16 (sürüm) ve 24 (bildirim) olan kaynaklar.
    let head = |size: u32, kind: u32, name: u32, flags: u32, language: u32| [size, 32, kind << 16 | 0xFFFF, name << 16 | 0xFFFF, 0, language << 16 | flags, 0, 0].map(u32::to_le_bytes).concat();
    let mut file = head(0, 0, 0, 0, 0);
    for (kind, data) in [(16, info.as_slice()), (24, manifest.as_bytes())] {
        file.extend(head(data.len() as u32, kind, 1, 0x30, 0x409));
        file.extend_from_slice(data);
        pad(&mut file);
    }
    file
}

/// Boyu, değerinin boyu, türü, adı, değeri ve içindekiler; hepsi dörder bayta hizalı.
fn block(name: &str, kind: u16, length: usize, value: &[u8], inside: &[Vec<u8>]) -> Vec<u8> {
    let mut out: Vec<u8> = [0, length as u16, kind].into_iter().chain(name.encode_utf16()).chain([0]).flat_map(u16::to_le_bytes).collect();
    for part in std::iter::once(value).chain(inside.iter().map(Vec::as_slice)) {
        if !part.is_empty() {
            pad(&mut out);
            out.extend_from_slice(part);
        }
    }
    let size = out.len() as u16;
    out[..2].copy_from_slice(&size.to_le_bytes());
    out
}

fn pad(bytes: &mut Vec<u8>) {
    bytes.resize(bytes.len().next_multiple_of(4), 0);
}
