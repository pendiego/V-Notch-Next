//! Drawing helpers of the Timer page: gradients, glows and transformed icons for the countdown panel,
//! and the countdown-complete overlay drawn on the collapsed pill.

/// The corner radius of the collapsed pill and whether its top corners are rounded too (dynamic
/// island) rather than hidden past the top of the screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PillShape {
    /// Corner radius in DIPs.
    pub radius: f32,
    /// Whether all four corners are rounded.
    pub island: bool,
}
