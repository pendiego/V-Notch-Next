//! Direct2D bitmaps of card thumbnails and icons. Decoding happens on the store worker; this cache
//! uploads finished pixels, remembers missing images so they are not decoded again, and keeps
//! image thumbnails only for cards drawn recently so a long history does not pin GPU memory.

use std::collections::HashSet;
#[cfg(windows)]
use std::collections::HashMap;

#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::{ID2D1Bitmap1, ID2D1DeviceContext};
#[cfg(windows)]
use windows::core::Interface;

use crate::clipboard_bitmaps::Bgra;
#[cfg(windows)]
use crate::clipboard_bitmaps::upload;
use crate::clipboard_feed::ThumbKey;
#[cfg(windows)]
use crate::clipboard_feed::{ClipboardFeed, Job};

/// Image thumbnails kept beyond the ones drawn this frame.
const IMAGE_LIMIT: usize = 24;
/// Icons kept; they are small and shared between cards.
const ICON_LIMIT: usize = 128;

#[cfg(windows)]
/// An uploaded bitmap with its size in pixels; `None` when there is nothing to show.
type Slot = Option<(ID2D1Bitmap1, (u32, u32))>;

/// The bitmap cache of the Clipboard page.
#[derive(Default)]
pub struct Thumbs {
    #[cfg(windows)]
    bitmaps: HashMap<ThumbKey, Slot>,
    requested: HashSet<ThumbKey>,
    ready: Vec<(ThumbKey, Option<Bgra>)>,
    #[cfg(windows)]
    drawn: HashSet<ThumbKey>,
    #[cfg(windows)]
    device: usize,
}

impl Thumbs {
    /// Keeps pixels the worker decoded until the next frame uploads them.
    pub fn receive(&mut self, key: ThumbKey, image: Option<Bgra>) {
        self.ready.push((key, image));
    }

    /// Takes the decoded pixels that have not been uploaded; the Slint page keeps its own images.
    pub fn take_ready(&mut self) -> Vec<(ThumbKey, Option<Bgra>)> {
        std::mem::take(&mut self.ready)
    }

    #[cfg(windows)]
    /// Starts a frame on `dc`: a new device drops every bitmap, then finished pixels are uploaded.
    pub fn begin(&mut self, dc: &ID2D1DeviceContext) {
        let device = dc.as_raw() as usize;
        if device != self.device {
            self.bitmaps.clear();
            self.requested.clear();
            self.device = device;
        }
        self.drawn.clear();
        for (key, image) in self.ready.drain(..) {
            let slot = image.and_then(|image| {
                let size = (image.width, image.height);
                upload(dc, &image).ok().map(|bitmap| (bitmap, size))
            });
            self.requested.remove(&key);
            self.bitmaps.insert(key, slot);
        }
    }

    #[cfg(windows)]
    /// The bitmap for `key`, asking the worker to decode it on first use.
    pub fn get(&mut self, key: &ThumbKey, feed: &ClipboardFeed) -> Slot {
        self.drawn.insert(key.clone());
        if let Some(slot) = self.bitmaps.get(key) {
            return slot.clone();
        }
        if self.requested.insert(key.clone()) {
            feed.send(Job::Thumb(key.clone()));
        }
        None
    }

    #[cfg(windows)]
    /// Ends a frame: image thumbnails not drawn are dropped once there are too many, and icons past
    /// their limit are dropped except the ones in view.
    pub fn end(&mut self) {
        let is_image = |k: &ThumbKey| matches!(k, ThumbKey::Image { .. });
        let images = self.bitmaps.keys().filter(|k| is_image(k)).count();
        let icons = self.bitmaps.len() - images;
        let drawn = &self.drawn;
        if images > IMAGE_LIMIT {
            self.bitmaps
                .retain(|k, _| !is_image(k) || drawn.contains(k));
        }
        if icons > ICON_LIMIT {
            self.bitmaps.retain(|k, _| is_image(k) || drawn.contains(k));
        }
    }

    /// Drops every bitmap and pending upload (the page was hidden or Private locked).
    pub fn clear(&mut self) {
        #[cfg(windows)]
        self.bitmaps.clear();
        self.requested.clear();
        self.ready.clear();
    }

    #[cfg(windows)]
    /// Drops image thumbnails of entries no longer listed.
    pub fn forget_images_not_in(&mut self, live: &HashSet<vnotch_core::clipboard::model::EntryId>) {
        self.bitmaps.retain(|k, _| match k {
            ThumbKey::Image { id, .. } => live.contains(id),
            _ => true,
        });
    }
}
