//! Shell icons of result rows. A loader thread reads each file's icon and posts it to the window's mailbox; the window
//! uploads it to Direct2D when a row first paints it and keeps the bitmap until the bar is shown again.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::mpsc::{self, Sender};
use std::thread;
use windows::Win32::Graphics::Direct2D::{ID2D1Bitmap1, ID2D1DeviceContext};
use windows::core::Interface;
use windows_sys::Win32::Foundation::HWND;

use crate::app_icon::{self, RgbaIcon};
use crate::window_kit::mailbox::Mailbox;

/// An icon the loader read (`None` when the file has none) for the path it was asked for.
type Loaded = (String, Option<Arc<RgbaIcon>>);

/// Shell icons by file path, loaded off the UI thread and uploaded to Direct2D on first use.
pub struct Icons {
    requests: Sender<String>,
    loaded: Mailbox<Loaded>,
    cache: RefCell<Cache>,
}

#[derive(Default)]
struct Cache {
    requested: HashSet<String>,
    ready: HashMap<String, Arc<RgbaIcon>>,
    bitmaps: HashMap<String, ID2D1Bitmap1>,
    device: usize,
}

impl Icons {
    /// Starts the loader thread; its results wake `hwnd`.
    ///
    /// # Errors
    /// Returns a message when the thread cannot be started.
    pub fn start(hwnd: HWND) -> Result<Self, String> {
        let (requests, inbox) = mpsc::channel::<String>();
        let loaded = Mailbox::new(hwnd);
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

    /// Takes the icons the loader finished since the last call.
    pub fn drain(&self) {
        let mut cache = self.cache.borrow_mut();
        for (path, icon) in self.loaded.take() {
            if let Some(icon) = icon {
                cache.ready.insert(path, icon);
            }
        }
    }

    /// Forgets the uploaded bitmaps: they belong to a Direct2D device that the next show replaces.
    pub fn forget_bitmaps(&self) {
        self.cache.borrow_mut().bitmaps.clear();
    }

    /// The bitmap of the icon of `path` on the device of `dc`, or `None` while it loads (the first call asks the
    /// loader) or when the file has no icon.
    pub fn bitmap(&self, dc: &ID2D1DeviceContext, path: &str) -> Option<ID2D1Bitmap1> {
        let mut cache = self.cache.borrow_mut();
        let device = dc.as_raw() as usize;
        if cache.device != device {
            cache.device = device;
            cache.bitmaps.clear();
        }
        if let Some(bitmap) = cache.bitmaps.get(path) {
            return Some(bitmap.clone());
        }
        let Some(icon) = cache.ready.get(path).cloned() else {
            if cache.requested.insert(path.to_owned()) {
                let _ = self.requests.send(path.to_owned());
            }
            return None;
        };
        let bitmap = app_icon::upload(dc, &icon).ok()?;
        cache.bitmaps.insert(path.to_owned(), bitmap.clone());
        Some(bitmap)
    }
}
