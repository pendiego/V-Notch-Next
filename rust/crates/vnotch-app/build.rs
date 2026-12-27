//! Embeds the Windows resources of `V-Notch.exe` (manifest, application icon, version information)
//! as a `.res` file and exports the version the app reports as `VNOTCH_APP_VERSION`.
//!
//! Release builds set `VNOTCH_RELEASE_VERSION` (reported and compared by the updater),
//! `VNOTCH_WINDOWS_VERSION` (four-part numeric file version) and `VNOTCH_INFORMATIONAL_VERSION`;
//! local builds fall back to the workspace version.

use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
include!("../vnotch-core/src/branding.rs");

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const RT_VERSION: u16 = 16;
const RT_MANIFEST: u16 = 24;
const LANG_EN_US: u16 = 0x0409;
/// `MOVEABLE | PURE | DISCARDABLE`, the flags rc.exe writes for these resource types.
const MEMORY_FLAGS: u16 = 0x1030;
const ICON_GROUP_ID: u16 = 1;
const ICO_HEADER: usize = 6;
const ICO_ENTRY: usize = 16;

const MANIFEST: &str = r#"<?xml version="1.0" encoding="utf-8" standalone="yes"?>
<assembly manifestVersion="1.0" xmlns="urn:schemas-microsoft-com:asm.v1">
  <assemblyIdentity version="1.0.0.0" processorArchitecture="amd64" name="VNotch.App" type="win32"/>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0"
        processorArchitecture="amd64" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </windowsSettings>
  </application>
</assembly>
"#;

/// Versions stamped into the binary.
struct Versions {
    app: String,
    numeric: [u16; 4],
    informational: String,
}

fn main() {
    let versions = versions();
    println!("cargo:rustc-env=VNOTCH_APP_VERSION={}", versions.app);
    for var in [
        "VNOTCH_RELEASE_VERSION",
        "VNOTCH_WINDOWS_VERSION",
        "VNOTCH_INFORMATIONAL_VERSION",
    ] {
        println!("cargo:rerun-if-env-changed={var}");
    }
    let windows_msvc = env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows")
        && env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|target| target == "msvc");
    let config = slint_build::CompilerConfiguration::new().with_style("fluent-dark".into());
    if let Err(e) = slint_build::compile_with_config("ui/app.slint", config) {
        println!("cargo:warning=slint compile failed: {e}");
        std::process::exit(1);
    }
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap_or_default());
    // The crate licence list is megabytes of repeated text: the setup payload embeds it compressed.
    let licences = manifest_dir.join("../../../docs/licenses/RUST_CRATES.txt");
    println!("cargo:rerun-if-changed={}", licences.display());
    let packed = PathBuf::from(env::var("OUT_DIR").unwrap_or_default()).join("RUST_CRATES.txt.z");
    if let Err(e) = deflate(&licences, &packed) {
        println!("cargo:warning=could not compress {}: {e}", licences.display());
        std::process::exit(1);
    }
    if !windows_msvc {
        return;
    }
    let icon_path = manifest_dir.join("../../../Services/icons/logo.ico");
    println!("cargo:rerun-if-changed={}", icon_path.display());
    let icon = fs::read(&icon_path).unwrap_or_default();
    let res = build_res(&icon, &versions);
    let out = PathBuf::from(env::var("OUT_DIR").unwrap_or_default()).join("vnotch_app.res");
    if fs::write(&out, res).is_ok() {
        println!("cargo:rustc-link-arg-bins={}", out.display());
    } else {
        println!("cargo:warning=could not write {}", out.display());
    }
}

/// Writes `from` to `to` zlib-compressed.
fn deflate(from: &Path, to: &Path) -> std::io::Result<()> {
    let out = fs::File::create(to)?;
    let mut encoder = flate2::write::ZlibEncoder::new(out, flate2::Compression::best());
    encoder.write_all(&fs::read(from)?)?;
    encoder.finish()?;
    Ok(())
}

fn env_value(name: &str) -> Option<String> {
    env::var(name)
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
}

fn versions() -> Versions {
    let app = env_value("VNOTCH_RELEASE_VERSION")
        .unwrap_or_else(|| env::var("CARGO_PKG_VERSION").unwrap_or_default());
    let numeric = env_value("VNOTCH_WINDOWS_VERSION")
        .and_then(|v| numeric_version(&v))
        .or_else(|| numeric_version(core_version(&app)))
        .unwrap_or_default();
    let informational = env_value("VNOTCH_INFORMATIONAL_VERSION").unwrap_or_else(|| app.clone());
    Versions {
        app,
        numeric,
        informational,
    }
}

/// `2.5.1` of `2.5.1-beta.3+build.7`.
fn core_version(version: &str) -> &str {
    let end = version.find(['-', '+']).unwrap_or(version.len());
    &version[..end]
}

/// Up to four dot-separated numbers, missing parts zero.
fn numeric_version(text: &str) -> Option<[u16; 4]> {
    let mut parts = [0u16; 4];
    let mut count = 0;
    for (slot, piece) in parts.iter_mut().zip(text.split('.')) {
        *slot = piece.parse().ok()?;
        count += 1;
    }
    (count >= 2 && text.split('.').count() <= 4).then_some(parts)
}

fn build_res(icon: &[u8], versions: &Versions) -> Vec<u8> {
    let mut res = Vec::new();
    push_resource(&mut res, (0, 0), 0, &[]);
    push_resource(&mut res, (RT_MANIFEST, 1), LANG_EN_US, MANIFEST.as_bytes());
    push_icon(&mut res, icon);
    push_resource(
        &mut res,
        (RT_VERSION, 1),
        LANG_EN_US,
        &version_info(versions),
    );
    res
}

/// Appends one `.res` record: a 32-byte header with numeric type and name, then the data padded
/// to a 4-byte boundary. The first record of a file is the empty `(0, 0)` marker.
fn push_resource(res: &mut Vec<u8>, (kind, id): (u16, u16), lang: u16, data: &[u8]) {
    let flags = if kind == 0 { 0 } else { MEMORY_FLAGS };
    res.extend_from_slice(&u32::try_from(data.len()).unwrap_or(0).to_le_bytes());
    res.extend_from_slice(&32u32.to_le_bytes());
    for word in [0xFFFF, kind, 0xFFFF, id] {
        res.extend_from_slice(&u16::to_le_bytes(word));
    }
    res.extend_from_slice(&0u32.to_le_bytes());
    res.extend_from_slice(&flags.to_le_bytes());
    res.extend_from_slice(&lang.to_le_bytes());
    res.extend_from_slice(&[0; 8]);
    res.extend_from_slice(data);
    pad4(res);
}

fn pad4(buf: &mut Vec<u8>) {
    while !buf.len().is_multiple_of(4) {
        buf.push(0);
    }
}

fn read_u16(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

fn read_u32(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

/// Splits a `.ico` file into one `RT_ICON` per image plus the `RT_GROUP_ICON` directory that
/// Explorer and `LoadIcon` read. A malformed file embeds no icon.
fn push_icon(res: &mut Vec<u8>, ico: &[u8]) {
    let Some(count) = read_u16(ico, 4).filter(|_| read_u16(ico, 2) == Some(1)) else {
        return;
    };
    let mut group = ico[..ICO_HEADER].to_vec();
    let mut images = Vec::new();
    for index in 0..count {
        let entry = ICO_HEADER + usize::from(index) * ICO_ENTRY;
        let Some(image) = ico_image(ico, entry) else {
            return;
        };
        group.extend_from_slice(&ico[entry..entry + 12]);
        group.extend_from_slice(&(index + 1).to_le_bytes());
        images.push(image);
    }
    for (id, image) in (1u16..).zip(images) {
        push_resource(res, (RT_ICON, id), LANG_EN_US, image);
    }
    push_resource(res, (RT_GROUP_ICON, ICON_GROUP_ID), LANG_EN_US, &group);
}

fn ico_image(ico: &[u8], entry: usize) -> Option<&[u8]> {
    let size = usize::try_from(read_u32(ico, entry + 8)?).ok()?;
    let offset = usize::try_from(read_u32(ico, entry + 12)?).ok()?;
    ico.get(offset..offset.checked_add(size)?)
}

/// One `VS_VERSIONINFO`-style node: length, value length, type, key, then the value and the
/// children, each aligned to 4 bytes. `text` marks a string value, whose length counts UTF-16
/// units including the terminator.
struct Node<'a> {
    key: &'a str,
    value: &'a [u8],
    text: bool,
    children: Vec<Vec<u8>>,
}

fn utf16z(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .chain(std::iter::once(0))
        .flat_map(u16::to_le_bytes)
        .collect()
}

fn encode(node: &Node<'_>) -> Vec<u8> {
    let value_len = if node.text {
        node.value.len() / 2
    } else {
        node.value.len()
    };
    let mut buf = vec![0, 0];
    buf.extend_from_slice(&u16::try_from(value_len).unwrap_or(0).to_le_bytes());
    buf.extend_from_slice(&u16::from(node.text).to_le_bytes());
    buf.extend_from_slice(&utf16z(node.key));
    pad4(&mut buf);
    buf.extend_from_slice(node.value);
    for child in &node.children {
        pad4(&mut buf);
        buf.extend_from_slice(child);
    }
    let len = u16::try_from(buf.len()).unwrap_or(0).to_le_bytes();
    buf[..2].copy_from_slice(&len);
    buf
}

fn string_entry(key: &str, value: &str) -> Vec<u8> {
    encode(&Node {
        key,
        value: &utf16z(value),
        text: true,
        children: Vec::new(),
    })
}

fn fixed_file_info(numeric: [u16; 4]) -> Vec<u8> {
    let ms = (u32::from(numeric[0]) << 16) | u32::from(numeric[1]);
    let ls = (u32::from(numeric[2]) << 16) | u32::from(numeric[3]);
    let words: [u32; 13] = [
        0xFEEF_04BD,
        0x0001_0000,
        ms,
        ls,
        ms,
        ls,
        0x3F,
        0,
        0x0004_0004,
        1,
        0,
        0,
        0,
    ];
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

fn version_info(versions: &Versions) -> Vec<u8> {
    let file_version = versions.numeric.map(|part| part.to_string()).join(".");
    let strings = [
        ("CompanyName", "pendiego"),
        ("FileDescription", DISPLAY_NAME),
        ("FileVersion", file_version.as_str()),
        ("InternalName", "V-Notch-Next"),
        ("LegalCopyright", "Copyright \u{a9} 2026 w0otdev, pendiego"),
        ("OriginalFilename", "vnotch.exe"),
        ("ProductName", DISPLAY_NAME),
        ("ProductVersion", versions.informational.as_str()),
    ];
    let table = encode(&Node {
        key: "040904b0",
        value: &[],
        text: true,
        children: strings.iter().map(|(k, v)| string_entry(k, v)).collect(),
    });
    let string_info = encode(&Node {
        key: "StringFileInfo",
        value: &[],
        text: true,
        children: vec![table],
    });
    encode(&Node {
        key: "VS_VERSION_INFO",
        value: &fixed_file_info(versions.numeric),
        text: false,
        children: vec![string_info, version_translation()],
    })
}

fn version_translation() -> Vec<u8> {
    let translation = encode(&Node {
        key: "Translation",
        value: &[0x09, 0x04, 0xB0, 0x04],
        text: false,
        children: Vec::new(),
    });
    encode(&Node {
        key: "VarFileInfo",
        value: &[],
        text: true,
        children: vec![translation],
    })
}
