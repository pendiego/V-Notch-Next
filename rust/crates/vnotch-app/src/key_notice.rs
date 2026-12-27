//! Caps Lock and keyboard layout changes the folded pill announces.

/// What changed on the keyboard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Notice {
    /// Caps Lock is now on or off.
    Caps(bool),
    /// The layout now in use, as its locale tag (`PT-BR`).
    Layout(String),
}
