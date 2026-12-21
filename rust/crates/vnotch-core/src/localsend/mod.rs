//! The receive side of LocalSend protocol v2, free of the OS: the requests a sending device makes
//! (`prepare-upload`, `upload`, `cancel`), the one upload session they drive, safe file names under the save folder
//! and the HTTP/1.1 subset they arrive in. The app supplies a [`Host`]: the user's answers, the settings and where
//! progress goes.

mod name;
mod receiver;
mod wire;

use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::time::Instant;

pub use name::{Reserved, Written, reserve, sanitize};
pub use receiver::{Peer, Receiver, Stopped};
pub use wire::{
    Body, Conn, Deadline, Gate, IDLE, Length, Pass, Refused, Request, read_request, response,
};

/// The `i18n` key when the save folder cannot be made or written.
pub const SAVE_DIR_FAILED: &str = "localsend.saveDirFailed";
/// The `i18n` key when the save folder's drive has less room than the offer needs.
pub const NO_SPACE: &str = "localsend.noSpace";
/// The `i18n` key when no accepted file could be saved.
pub const SAVE_FAILED: &str = "localsend.saveFailed";
/// The `i18n` key when the sender stopped uploading before the session finished.
pub const STALLED: &str = "localsend.receiveStalled";

/// The receive settings as the user applied them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Settings {
    /// Whether this PC takes offers at all; refused offers get 403.
    pub enabled: bool,
    /// Whether file offers start without asking (text messages always ask).
    pub auto_accept: bool,
    /// The PIN a sender must give; empty for none.
    pub pin: String,
    /// The folder files go to; `None` when it cannot be found.
    pub dir: Option<PathBuf>,
}

/// An offer as the user sees it, given to [`Host::offered`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfferView {
    /// Identifies the offer in the later [`Host::progress`] and [`Host::ended`] calls.
    pub id: u64,
    /// The sender's name.
    pub alias: String,
    /// The sender's `deviceType`.
    pub device_type: Option<String>,
    /// How many files are offered; a text message counts as none.
    pub files: usize,
    /// Their total size in bytes.
    pub bytes: u64,
    /// The first [`NAMES_SHOWN`] names as the sender gave them.
    pub names: Vec<String>,
    /// The text of a message offer.
    pub text: Option<String>,
    /// Whether the user must answer; false when the offer was accepted on its own.
    pub asking: bool,
    /// When an unanswered offer is declined.
    pub until: Instant,
}

/// How many file names an [`OfferView`] lists.
pub const NAMES_SHOWN: usize = 3;

/// How an offer ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    /// The user declined it.
    Declined,
    /// Nobody answered in time; the sender was told no.
    TimedOut,
    /// The sender stopped it.
    Cancelled,
    /// A text message the user accepted; it is never written to disk.
    Message(String),
    /// Some files were saved.
    Saved {
        /// The folder they went to.
        dir: PathBuf,
        /// Their full paths, in the sender's order.
        files: Vec<PathBuf>,
        /// How many accepted files were not saved.
        failed: usize,
    },
    /// The `i18n` key of why nothing was saved.
    Failed(&'static str),
}

/// What the app does for the receiver. Calls never come while the receiver holds its own lock, so the host may call
/// back into it.
pub trait Host: Send + Sync {
    /// The applied receive settings, read once per offer.
    fn settings(&self) -> Settings;
    /// The bytes free for the user on the drive of `dir`; `None` when unknown.
    fn free_space(&self, dir: &Path) -> Option<u64>;
    /// An offer arrived. False refuses it as busy (409), for instance while this PC sends.
    fn offered(&self, offer: &OfferView) -> bool;
    /// The accepted offer `id` moved on: the share of its bytes that arrived and how many files are saved.
    fn progress(&self, id: u64, percent: u8, done: usize);
    /// The offer `id` ended.
    fn ended(&self, id: u64, end: End);
    /// The device at `ip` stopped the session `session` that this PC was sending to it.
    fn remote_cancel(&self, ip: IpAddr, session: &str);
    /// Whether this PC announces HTTPS; transfers that arrive over plain HTTP are then refused.
    fn https_only(&self) -> bool;
    /// A received file, complete but not yet in place under its name: mark it as downloaded from another device
    /// (Mark-of-the-Web), so the programs that open it treat it as such. Best effort.
    fn mark_downloaded(&self, file: &Path);
}
