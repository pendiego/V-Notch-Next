//! What the status line of the translation window can say.

use std::time::Instant;

/// How the status line is coloured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// Ordinary information.
    Normal,
    /// Something the user should check, such as a changed number or date.
    Warning,
    /// A failure.
    Error,
}

/// What the window is doing, as shown on its status line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// Nothing in progress; the line says whether the model is installed.
    Idle,
    /// A translation has been running since `since`.
    Working {
        /// When the translation was submitted.
        since: Instant,
    },
    /// A message that is already localized.
    Text {
        /// The message.
        text: String,
        /// Its colour.
        tone: Tone,
    },
}

/// Progress of a model download, as the card under the text boxes shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Transfer {
    /// Whole-number progress, `0..=100`.
    pub percent: u32,
    /// Bytes on disk so far, including a resumed part.
    pub downloaded: u64,
    /// Bytes the model needs in all; `0` until the server answered.
    pub total: u64,
    /// Average speed since the first progress report; `0` while it is too early to tell.
    pub bytes_per_second: u64,
}
