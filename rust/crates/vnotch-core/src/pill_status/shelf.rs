//! The shelf: files dropped onto the folded pill wait here, counted on the pill. Held in memory only.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// The files on the shelf, in the order they were added, and whether the shelf takes drops now.
#[derive(Debug, Default)]
pub struct Shelf {
    files: Mutex<Vec<String>>,
    open: AtomicBool,
}

impl Shelf {
    /// Adds `paths`, skipping any already on the shelf (compared without case, as Windows does). Returns how many
    /// were added.
    pub fn add(&self, paths: &[String]) -> usize {
        let Ok(mut files) = self.files.lock() else {
            return 0;
        };
        let mut added = 0;
        for path in paths {
            if !files.iter().any(|f| f.eq_ignore_ascii_case(path)) {
                files.push(path.clone());
                added += 1;
            }
        }
        added
    }

    /// How many files are on the shelf.
    #[must_use]
    pub fn count(&self) -> usize {
        self.files.lock().map_or(0, |files| files.len())
    }

    /// Lets the shelf take drops (`true` while the notch is folded) or not.
    pub fn set_open(&self, open: bool) {
        self.open.store(open, Ordering::Release);
    }

    /// Whether drops are taken onto the shelf right now.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.open.load(Ordering::Acquire)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adding_counts_only_new_paths_and_ignores_case() {
        let shelf = Shelf::default();
        assert_eq!(
            shelf.add(&["C:\\a.txt".to_owned(), "C:\\b.txt".to_owned()]),
            2
        );
        assert_eq!(
            shelf.add(&["c:\\A.txt".to_owned(), "C:\\c.txt".to_owned()]),
            1
        );
        assert_eq!(shelf.count(), 3);
    }

    #[test]
    fn the_shelf_is_closed_until_opened() {
        let shelf = Shelf::default();
        assert!(!shelf.is_open());
        shelf.set_open(true);
        assert!(shelf.is_open());
    }
}
