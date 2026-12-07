//! Shell icons of result rows. A loader thread reads each file's icon; the window turns it into a Slint image the first
//! time a row asks for it and keeps it for the next sessions.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ptr::null_mut;
use std::sync::Arc;
use std::sync::mpsc::{self, Sender};
use std::thread;

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

use crate::app_icon::{self, RgbaIcon};
use crate::window_kit::mailbox::Mailbox;

/// An icon the loader read (`None` when the file has none) for the path it was asked for.
type Loaded = (String, Option<Arc<RgbaIcon>>);

/// Shell icons by file path, loaded off the UI thread and converted to images on first use.
pub struct Icons {
    requests: Sender<String>,
    loaded: Mailbox<Loaded>,
    cache: RefCell<Cache>,
}

#[derive(Default)]
struct Cache {
    requested: HashSet<String>,
    ready: HashMap<String, Image>,
}

impl Icons {
    /// Starts the loader thread.
    ///
    /// # Errors
    /// Returns a message when the thread cannot be started.
    pub fn start() -> Result<Self, String> {
        let (requests, inbox) = mpsc::channel::<String>();
        // No window to wake: the bar's tick takes the results.
        let loaded = Mailbox::new(null_mut());
        let out = loaded.clone();
        thread::Builder::new()
            .name("spotlight-icons".to_owned())
            .spawn(move || {
                for path in inbox {
                    let icon = app_icon::extract(&path).map(Arc::new);
                    out.post((path, icon));
                }
            })
            .map_err(|e| format!("spotlight icon thread: {e}"))?;
        Ok(Self {
            requests,
            loaded,
            cache: RefCell::new(Cache::default()),
        })
    }

    /// Takes the icons the loader finished since the last call; `true` when a new one arrived.
    pub fn drain(&self) -> bool {
        let mut cache = self.cache.borrow_mut();
        let mut arrived = false;
        for (path, icon) in self.loaded.take() {
            if let Some(image) = icon.as_deref().and_then(to_image) {
                cache.ready.insert(path, image);
                arrived = true;
            }
        }
        arrived
    }

    /// The image of the icon of `path`, or `None` while it loads (the first call asks the loader) or when the file
    /// has no icon.
    pub fn image(&self, path: &str) -> Option<Image> {
        let mut cache = self.cache.borrow_mut();
        if let Some(image) = cache.ready.get(path) {
            return Some(image.clone());
        }
        if cache.requested.insert(path.to_owned()) {
            let _ = self.requests.send(path.to_owned());
        }
        None
    }
}

/// The icon as a Slint image; `None` for an empty or inconsistent bitmap.
fn to_image(icon: &RgbaIcon) -> Option<Image> {
    let pixels = bgra_to_rgba(&icon.bgra);
    if pixels.len() != icon.width as usize * icon.height as usize * 4 {
        return None;
    }
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(icon.width, icon.height);
    buffer.make_mut_bytes().copy_from_slice(&pixels);
    Some(Image::from_rgba8_premultiplied(buffer))
}

/// `bgra` with the blue and red bytes of every pixel swapped.
fn bgra_to_rgba(bgra: &[u8]) -> Vec<u8> {
    bgra.as_chunks::<4>()
        .0
        .iter()
        .flat_map(|px| [px[2], px[1], px[0], px[3]])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channels_swap_and_alpha_stays() {
        assert_eq!(
            bgra_to_rgba(&[1, 2, 3, 4, 5, 6, 7, 8]),
            [3, 2, 1, 4, 7, 6, 5, 8]
        );
    }
}
