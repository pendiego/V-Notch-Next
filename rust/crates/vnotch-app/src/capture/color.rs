//! Colours of the picker: `#RRGGBB` text, and the short history of picked colours kept in `%LOCALAPPDATA%`.

use std::fs;
use std::path::PathBuf;

/// How many picked colours the history keeps.
pub const HISTORY_LEN: usize = 12;

/// File that holds the colour history under the app's local data folder.
const HISTORY_FILE: &str = "capture-colors.json";

/// `#RRGGBB` in upper case for an RGB triple.
#[must_use]
pub fn hex(rgb: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2])
}

/// The RGB triple of a `#RRGGBB` text (either case), or `None` for anything else.
#[must_use]
pub fn parse_hex(text: &str) -> Option<[u8; 3]> {
    let digits = text.strip_prefix('#')?;
    if digits.len() != 6 || !digits.is_ascii() {
        return None;
    }
    let [_, r, g, b] = u32::from_str_radix(digits, 16).ok()?.to_be_bytes();
    Some([r, g, b])
}

/// Picked colours, newest first, without repeats, at most [`HISTORY_LEN`] long.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct History {
    colors: Vec<[u8; 3]>,
}

impl History {
    /// Moves `rgb` to the front of the history, dropping an older copy of it and the oldest colour past the limit.
    pub fn push(&mut self, rgb: [u8; 3]) {
        self.colors.retain(|c| *c != rgb);
        self.colors.insert(0, rgb);
        self.colors.truncate(HISTORY_LEN);
    }

    /// The colours, newest first.
    #[must_use]
    pub fn colors(&self) -> &[[u8; 3]] {
        &self.colors
    }

    /// The history as a JSON array of `#RRGGBB` strings.
    #[must_use]
    pub fn to_json(&self) -> String {
        let texts: Vec<String> = self.colors.iter().map(|c| hex(*c)).collect();
        serde_json::to_string(&texts).unwrap_or_else(|_| "[]".to_owned())
    }

    /// Reads a history written by [`Self::to_json`]; entries that are not colours are skipped, and a damaged
    /// file gives an empty history.
    #[must_use]
    pub fn from_json(text: &str) -> Self {
        let texts: Vec<String> = serde_json::from_str(text).unwrap_or_default();
        let mut history = Self::default();
        for rgb in texts.iter().rev().filter_map(|t| parse_hex(t)) {
            history.push(rgb);
        }
        history
    }
}

/// Where the history file lives, or `None` when `LOCALAPPDATA` is unset.
fn history_path() -> Option<PathBuf> {
    crate::settings::local_dir().map(|dir| dir.join(HISTORY_FILE))
}

/// The saved colour history; an unreadable file gives an empty one.
#[must_use]
pub fn load() -> History {
    history_path()
        .and_then(|path| fs::read_to_string(path).ok())
        .map_or_else(History::default, |text| History::from_json(&text))
}

/// Writes the history to its file.
///
/// # Errors
/// Returns a message when the folder cannot be created or the file cannot be written.
pub fn save(history: &History) -> Result<(), String> {
    let path = history_path().ok_or_else(|| "LOCALAPPDATA is not set".to_owned())?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    fs::write(path, history.to_json()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::{HISTORY_LEN, History, hex, parse_hex};

    #[test]
    fn hex_is_upper_case_and_padded() {
        assert_eq!(hex([0, 15, 255]), "#000FFF");
        assert_eq!(hex([0x1a, 0x2b, 0x3c]), "#1A2B3C");
    }

    #[test]
    fn parse_accepts_only_six_digit_hex() {
        assert_eq!(parse_hex("#1a2B3c"), Some([0x1a, 0x2b, 0x3c]));
        assert_eq!(parse_hex("1a2b3c"), None);
        assert_eq!(parse_hex("#1a2b3"), None);
        assert_eq!(parse_hex("#1a2b3g"), None);
        assert_eq!(parse_hex("#ééé"), None);
    }

    #[test]
    fn history_is_newest_first_without_repeats() {
        let mut h = History::default();
        h.push([1, 1, 1]);
        h.push([2, 2, 2]);
        h.push([1, 1, 1]);
        assert_eq!(h.colors(), &[[1, 1, 1], [2, 2, 2]]);
    }

    #[test]
    fn history_drops_the_oldest_past_the_limit() {
        let mut h = History::default();
        for i in 0..=HISTORY_LEN {
            h.push([u8::try_from(i).unwrap_or(0), 0, 0]);
        }
        assert_eq!(h.colors().len(), HISTORY_LEN);
        assert_eq!(h.colors()[0], [12, 0, 0]);
        assert_eq!(h.colors().last(), Some(&[1, 0, 0]));
    }

    #[test]
    fn json_round_trips_and_skips_damaged_entries() {
        let mut h = History::default();
        h.push([0x10, 0x20, 0x30]);
        h.push([0xAA, 0xBB, 0xCC]);
        let text = h.to_json();
        assert_eq!(text, r##"["#AABBCC","#102030"]"##);
        assert_eq!(History::from_json(&text), h);
        assert_eq!(
            History::from_json(r##"["#zzzzzz","#102030"]"##).colors(),
            &[[0x10, 0x20, 0x30]]
        );
        assert_eq!(History::from_json("not json").colors(), &[] as &[[u8; 3]]);
    }
}
