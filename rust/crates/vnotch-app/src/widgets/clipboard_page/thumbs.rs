//! Card thumbnails and icons decoded on the store worker. The Slint page takes the finished pixels and keeps its own
//! images; this holds them until it does.

use crate::clipboard_bitmaps::Bgra;
use crate::clipboard_feed::ThumbKey;

/// The decoded pixels the Slint page has not taken yet.
#[derive(Default)]
pub struct Thumbs {
    ready: Vec<(ThumbKey, Option<Bgra>)>,
}

impl Thumbs {
    /// Keeps pixels the worker decoded until the page takes them.
    pub fn receive(&mut self, key: ThumbKey, image: Option<Bgra>) {
        self.ready.push((key, image));
    }

    /// Takes the decoded pixels that have not been taken.
    pub fn take_ready(&mut self) -> Vec<(ThumbKey, Option<Bgra>)> {
        std::mem::take(&mut self.ready)
    }

    /// Drops every pending pixel (the page was hidden or Private locked).
    pub fn clear(&mut self) {
        self.ready.clear();
    }
}
