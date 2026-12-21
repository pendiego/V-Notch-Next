//! What the hub reports of a receive: one offer from a LocalSend device, from the question to the saved files.

use std::path::PathBuf;
use std::time::Instant;

use super::DeviceKind;

/// How many file names an [`Offer`] lists.
pub use vnotch_core::localsend::NAMES_SHOWN;

/// What a device offers to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    /// How many files it offers (a text message counts as none).
    pub files: usize,
    /// Their total size in bytes.
    pub bytes: u64,
    /// The first [`NAMES_SHOWN`] names as the sender gave them (`folder/sub/file` for a folder's files).
    pub names: Vec<String>,
    /// The text of a message offer (one `text/plain` file that carries a preview), else `None`.
    pub text: Option<String>,
}

/// Where a receive is.
#[derive(Debug, Clone, PartialEq)]
pub enum IncomingState {
    /// Waiting for the user: `Hub::accept_incoming` or `Hub::decline_incoming`. Declined on its own at `until`.
    Asking { until: Instant },
    /// Saving: the share of the accepted bytes that arrived, in percent, and the files finished so far.
    Receiving { percent: u8, done: usize },
    /// Everything that could be saved is saved.
    Done(Saved),
    /// The `i18n` key of why it stopped.
    Failed(&'static str),
    /// The sender stopped it (before or after the user accepted).
    Cancelled,
}

impl IncomingState {
    /// Whether the receive is over.
    #[must_use]
    pub const fn ended(&self) -> bool {
        matches!(self, Self::Done(_) | Self::Failed(_) | Self::Cancelled)
    }
}

/// What a finished receive left on this PC.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Saved {
    /// The folder the files went to.
    pub dir: PathBuf,
    /// Full paths of the files that were saved, in the sender's order.
    pub files: Vec<PathBuf>,
    /// How many accepted files did not make it.
    pub failed: usize,
    /// The text of a message that arrived, which is kept in memory only.
    pub text: Option<String>,
}

/// The offer the hub shows: the one waiting for an answer, being saved, or the last one that ended and was not
/// dismissed yet.
#[derive(Debug, Clone, PartialEq)]
pub struct Incoming {
    /// The receive engine's id of the offer: answers name it, so one meant for an offer that is gone never applies to
    /// the next.
    pub id: u64,
    /// The sender's name.
    pub alias: String,
    /// What kind of device it says it is.
    pub kind: DeviceKind,
    /// What it offers.
    pub offer: Offer,
    /// Where the receive is.
    pub state: IncomingState,
    /// When the offer arrived.
    pub started: Instant,
}
