//! SF Pro Display for the notch and `JetBrains Mono` for the settings window's meta text, registered as a
//! private `DirectWrite` font collection.
//!
//! The faces the C# build ships in `Fonts/` are embedded in the executable and extracted
//! beside the settings on first use, so the shell does not depend on a deployment folder.
//! When they cannot be installed, text falls back to the system's Segoe UI Variable, and the monospace
//! face to Cascadia Mono or Consolas.

use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use windows::Win32::Graphics::DirectWrite::{
    IDWriteFactory, IDWriteFactory5, IDWriteFontCollection, IDWriteFontSet,
};
use windows::core::{Interface, PCWSTR, w};

use crate::log;

/// The family the bundled SF Pro faces register under.
const FAMILY: PCWSTR = w!("SF Pro Display");
/// The family the bundled `JetBrains Mono` faces register under.
const MONO_FAMILY: PCWSTR = w!("JetBrains Mono");
/// The system family used when the bundled faces are unavailable.
const FALLBACK_FAMILY: PCWSTR = w!("Segoe UI Variable Display");
/// Monospace system families, in order of preference when the bundled mono faces are unavailable.
const MONO_FALLBACKS: [PCWSTR; 2] = [w!("Cascadia Mono"), w!("Consolas")];

/// The bundled faces: file name and bytes.
const FACES: [(&str, &[u8]); 6] = [
    (
        "SF-Pro-Display-Regular.otf",
        include_bytes!("../../../../Fonts/SF-Pro-Display-Regular.otf"),
    ),
    (
        "SF-Pro-Display-Medium.otf",
        include_bytes!("../../../../Fonts/SF-Pro-Display-Medium.otf"),
    ),
    (
        "SF-Pro-Display-Semibold.otf",
        include_bytes!("../../../../Fonts/SF-Pro-Display-Semibold.otf"),
    ),
    (
        "SF-Pro-Display-Bold.otf",
        include_bytes!("../../../../Fonts/SF-Pro-Display-Bold.otf"),
    ),
    (
        "JetBrainsMono-Regular.ttf",
        include_bytes!("../../../../Fonts/JetBrainsMono-Regular.ttf"),
    ),
    (
        "JetBrainsMono-Medium.ttf",
        include_bytes!("../../../../Fonts/JetBrainsMono-Medium.ttf"),
    ),
];

/// The text fonts: the bundled collection when it loaded, otherwise system families.
pub struct Fonts {
    collection: Option<IDWriteFontCollection>,
    family: PCWSTR,
    mono_bundled: bool,
    system_mono: PCWSTR,
}

impl Fonts {
    /// Installs the bundled faces and returns the collection; falls back to the system fonts on any failure.
    #[must_use]
    pub fn load(dwrite: &IDWriteFactory) -> Self {
        let system_mono = MONO_FALLBACKS
            .into_iter()
            .find(|name| system_has(dwrite, *name))
            .unwrap_or(MONO_FALLBACKS[1]);
        match install(dwrite) {
            Ok(collection) => {
                log::info("FONT", "SF Pro Display registered");
                let mono_bundled = has_family(&collection, MONO_FAMILY);
                if !mono_bundled {
                    log::error("FONT", "JetBrains Mono missing from the bundled faces");
                }
                Self {
                    collection: Some(collection),
                    family: FAMILY,
                    mono_bundled,
                    system_mono,
                }
            }
            Err(e) => {
                log::error(
                    "FONT",
                    &format!("SF Pro unavailable, using system font: {e}"),
                );
                Self {
                    collection: None,
                    family: FALLBACK_FAMILY,
                    mono_bundled: false,
                    system_mono,
                }
            }
        }
    }

    /// The private collection, or `None` for the system font collection.
    #[must_use]
    pub const fn collection(&self) -> Option<&IDWriteFontCollection> {
        self.collection.as_ref()
    }

    /// The family name to request from [`Self::collection`].
    #[must_use]
    pub const fn family(&self) -> PCWSTR {
        self.family
    }

    /// The monospace collection and family: the bundled `JetBrains Mono`, else a system monospace family.
    #[must_use]
    pub const fn mono(&self) -> (Option<&IDWriteFontCollection>, PCWSTR) {
        match (&self.collection, self.mono_bundled) {
            (Some(collection), true) => (Some(collection), MONO_FAMILY),
            _ => (None, self.system_mono),
        }
    }
}

/// Writes the faces that are missing or differ in size under `%LOCALAPPDATA%\V-Notch\fonts`.
fn extract_faces(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("fonts dir: {e}"))?;
    for (name, bytes) in FACES {
        let path = dir.join(name);
        let current = std::fs::metadata(&path).map(|m| m.len()).ok();
        if current != Some(bytes.len() as u64) {
            std::fs::write(&path, bytes).map_err(|e| format!("write {name}: {e}"))?;
        }
    }
    Ok(())
}

fn font_dir() -> Result<PathBuf, String> {
    crate::settings::local_dir()
        .map(|dir| dir.join("fonts"))
        .ok_or_else(|| "LOCALAPPDATA unset".to_owned())
}

/// Builds the private collection from the extracted faces.
fn install(dwrite: &IDWriteFactory) -> Result<IDWriteFontCollection, String> {
    let dir = font_dir()?;
    extract_faces(&dir)?;
    let factory: IDWriteFactory5 = dwrite.cast().map_err(|e| format!("IDWriteFactory5: {e}"))?;
    let set = build_font_set(dwrite, &factory, &dir)?;
    // SAFETY: plain COM calls on live DirectWrite objects.
    let collection: IDWriteFontCollection = unsafe {
        factory
            .CreateFontCollectionFromFontSet(&set)
            .map_err(|e| format!("collection: {e}"))?
            .cast()
            .map_err(|e| format!("collection cast: {e}"))?
    };
    ensure_family(&collection)?;
    Ok(collection)
}

/// The font set holding each bundled face, read from `dir`.
fn build_font_set(
    dwrite: &IDWriteFactory,
    factory: &IDWriteFactory5,
    dir: &Path,
) -> Result<IDWriteFontSet, String> {
    // SAFETY: plain COM calls on live DirectWrite objects; the paths outlive each call.
    unsafe {
        let builder = factory
            .CreateFontSetBuilder()
            .map_err(|e| format!("font set builder: {e}"))?;
        for (name, _) in FACES {
            let wide: Vec<u16> = dir
                .join(name)
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let file = dwrite
                .CreateFontFileReference(PCWSTR(wide.as_ptr()), None)
                .map_err(|e| format!("font file {name}: {e}"))?;
            builder
                .AddFontFile(&file)
                .map_err(|e| format!("add {name}: {e}"))?;
        }
        builder
            .CreateFontSet()
            .map_err(|e| format!("font set: {e}"))
    }
}

/// Whether `collection` contains the family `name`.
fn has_family(collection: &IDWriteFontCollection, name: PCWSTR) -> bool {
    let mut index = 0;
    let mut exists = windows::core::BOOL(0);
    // SAFETY: out-pointers are valid for the call; `name` is a static NUL-terminated string.
    let found = unsafe {
        collection
            .FindFamilyName(name, &raw mut index, &raw mut exists)
            .is_ok()
    };
    found && exists.as_bool()
}

/// Whether the system font collection contains the family `name`.
fn system_has(dwrite: &IDWriteFactory, name: PCWSTR) -> bool {
    let mut system: Option<IDWriteFontCollection> = None;
    // SAFETY: the out-pointer is valid for the call; the collection is released on drop.
    let ok = unsafe {
        dwrite
            .GetSystemFontCollection(&raw mut system, false)
            .is_ok()
    };
    ok && system.is_some_and(|collection| has_family(&collection, name))
}

/// Fails unless the collection contains the SF Pro family.
fn ensure_family(collection: &IDWriteFontCollection) -> Result<(), String> {
    if has_family(collection, FAMILY) {
        Ok(())
    } else {
        Err("SF Pro Display family not found in the bundled faces".to_owned())
    }
}
