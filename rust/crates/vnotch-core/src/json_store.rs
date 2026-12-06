//! Small JSON documents on disk (notes, reminders): atomic replacement on save, and recovery of a file that no
//! longer parses.
//!
//! A file that fails to parse is moved aside as `<name>.corrupt-<unix seconds>` instead of being overwritten, so
//! its content stays recoverable by hand. A file that cannot be read at all is reported as [`Load::Unreadable`];
//! the caller must not save over it.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::error::VnCoreError;

/// The outcome of reading a document from disk.
#[derive(Debug)]
pub enum Load<T> {
    /// No file exists yet; the value is the default.
    Fresh(T),
    /// The file parsed.
    Loaded(T),
    /// The file did not parse and was moved to `moved_to`; the value is the default.
    Recovered {
        /// The default value the caller continues with.
        value: T,
        /// Where the unreadable content was moved.
        moved_to: PathBuf,
    },
    /// The file exists but could not be read or moved; the caller must not overwrite it.
    Unreadable(String),
}

impl<T> Load<T> {
    /// The value to work with: the loaded or default document, `None` when the file is unreadable.
    #[must_use]
    pub fn into_value(self) -> Option<T> {
        match self {
            Self::Fresh(value) | Self::Loaded(value) | Self::Recovered { value, .. } => Some(value),
            Self::Unreadable(_) => None,
        }
    }
}

/// Reads the document at `path`. `unix_sec` names the moved-aside copy of a corrupt file.
#[must_use]
pub fn load<T: DeserializeOwned + Default>(path: &Path, unix_sec: i64) -> Load<T> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Load::Fresh(T::default()),
        Err(err) => return Load::Unreadable(err.to_string()),
    };
    if let Ok(value) = serde_json::from_slice(&bytes) {
        return Load::Loaded(value);
    }
    let moved_to = corrupt_name(path, unix_sec);
    match fs::rename(path, &moved_to) {
        Ok(()) => Load::Recovered {
            value: T::default(),
            moved_to,
        },
        Err(err) => Load::Unreadable(err.to_string()),
    }
}

/// Writes `value` to `path` through a temporary file, so a crash leaves either the old or the new document.
///
/// # Errors
/// Returns [`VnCoreError::Failure`] when the directory, the temporary file or the rename fails.
pub fn save<T: Serialize>(path: &Path, value: &T) -> Result<(), VnCoreError> {
    let json = serde_json::to_vec_pretty(value)
        .map_err(|err| VnCoreError::Failure(format!("serialize {}: {err}", path.display())))?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)
            .map_err(|err| VnCoreError::Failure(format!("create {}: {err}", dir.display())))?;
    }
    let tmp = path.with_extension("json.tmp");
    let write = || -> std::io::Result<()> {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(&json)?;
        file.sync_all()?;
        fs::rename(&tmp, path)
    };
    write().map_err(|err| VnCoreError::Failure(format!("write {}: {err}", path.display())))
}

fn corrupt_name(path: &Path, unix_sec: i64) -> PathBuf {
    let name = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    path.with_file_name(format!("{name}.corrupt-{unix_sec}"))
}

#[cfg(test)]
mod tests {
    use serde::{Deserialize, Serialize};

    use super::*;

    #[derive(Debug, Default, Serialize, Deserialize, PartialEq)]
    struct Doc {
        items: Vec<String>,
    }

    /// A fresh scratch directory unique to this test run.
    fn scratch(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir =
            std::env::temp_dir().join(format!("vn-json-{tag}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn missing_file_loads_the_default() {
        let dir = scratch("fresh");
        let loaded: Load<Doc> = load(&dir.join("doc.json"), 1);
        assert!(matches!(&loaded, Load::Fresh(Doc { items }) if items.is_empty()));
    }

    #[test]
    fn save_then_load_round_trips_and_leaves_no_temporary_file() {
        let dir = scratch("round");
        let path = dir.join("nested").join("doc.json");
        let doc = Doc {
            items: vec!["a".to_owned(), "ção 😀".to_owned()],
        };
        save(&path, &doc).unwrap();
        assert!(!path.with_extension("json.tmp").exists());
        let loaded: Load<Doc> = load(&path, 1);
        assert!(matches!(&loaded, Load::Loaded(d) if *d == doc));
    }

    #[test]
    fn a_corrupt_file_is_moved_aside_and_its_content_kept() {
        let dir = scratch("corrupt");
        let path = dir.join("doc.json");
        fs::write(&path, b"{ not json").unwrap();
        let Load::Recovered { value, moved_to } = load::<Doc>(&path, 42) else {
            panic!("expected recovery");
        };
        assert_eq!(value, Doc::default());
        assert!(!path.exists());
        assert_eq!(
            moved_to.file_name().unwrap().to_string_lossy(),
            "doc.json.corrupt-42"
        );
        assert_eq!(fs::read(&moved_to).unwrap(), b"{ not json");
    }

    #[test]
    fn an_unreadable_path_is_reported_not_overwritten() {
        let dir = scratch("unreadable");
        let path = dir.join("doc.json");
        fs::create_dir_all(&path).unwrap();
        let loaded: Load<Doc> = load(&path, 1);
        assert!(matches!(loaded, Load::Unreadable(_)));
        assert!(loaded.into_value().is_none());
    }
}
