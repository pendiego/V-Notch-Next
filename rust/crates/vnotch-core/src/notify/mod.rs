//! System notifications for the notch: the toast filter, the banner size and avatar text, and icon crop bounds.
//!
//! The OS listener lives in `vnotch-ffi` (`sys::m05::notify`); the banner itself lives in `vnotch-app`.

pub mod banner;
pub mod filter;
pub mod icon;
pub mod site;

pub use banner::{BannerInput, BannerMetrics, banner_metrics, initials};
pub use filter::{Accepted, RawToast, ToastFilter};
pub use icon::{CropBounds, Pixels, crop_bounds};
