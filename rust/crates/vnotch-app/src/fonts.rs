//! The text font: the system "Segoe UI", shared by `DirectWrite` measurement (pill and overlay layout) and Slint.

#![cfg(windows)]

use windows::Win32::Graphics::DirectWrite::{IDWriteFactory, IDWriteFontCollection};
use windows::core::{PCWSTR, w};

/// The family every text uses.
const FAMILY: PCWSTR = w!("Segoe UI");

/// The text fonts: the system collection and [`FAMILY`].
pub struct Fonts;

impl Fonts {
    /// The system font collection needs no registration.
    #[must_use]
    pub const fn load(_dwrite: &IDWriteFactory) -> Self {
        Self
    }

    /// The private collection, or `None` for the system font collection.
    #[must_use]
    #[allow(clippy::unused_self, reason = "keeps the API of the former private collection")]
    pub const fn collection(&self) -> Option<&IDWriteFontCollection> {
        None
    }

    /// The family name to request from [`Self::collection`].
    #[must_use]
    #[allow(clippy::unused_self, reason = "keeps the API of the former private collection")]
    pub const fn family(&self) -> PCWSTR {
        FAMILY
    }
}
