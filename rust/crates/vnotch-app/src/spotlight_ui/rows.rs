//! Result rows: the title, source label and leading icon of each engine item and of the "Search in browser" entry,
//! plus the shortcut chip text and the confirmation key of destructive system actions.
//!
//! Pure: translation comes in as a function, so the rules are testable without the locale service.

use vnotch_core::foundation::controls::highlighted_text_fill_mask_utf8;
use vnotch_core::spotlight::{
    SpotlightResultKind, SpotlightSearchItem, requires_system_confirmation,
};

/// Iconoir paths used for rows that have no shell icon (24 canvas, filled).
const GLYPH_WEB: &str = "M12 22.75Q7.55 22.75 4.4 19.6Q1.25 16.45 1.25 12Q1.25 7.55 4.4 4.4Q7.55 1.25 12 1.25Q16.45 1.25 19.6 4.4Q22.75 7.55 22.75 12Q22.75 16.45 19.6 19.6Q16.45 22.75 12 22.75ZM12 21.25Q14.3 21.25 16.19 20.28L15.84 18.55L13.72 17.7Q13.25 17.51 13.25 17L13.25 13.5Q13.25 12.96 13.76 12.79L16.76 11.79Q16.92 11.74 17.08 11.76L21.25 12.22Q21.25 12.11 21.25 12Q21.25 11.59 21.22 11.2Q21.19 11.18 21.17 11.17L19.32 10.25L17.64 10.25L15.28 11.2Q15.14 11.25 15 11.25Q14.69 11.25 14.47 11.03Q14.25 10.81 14.25 10.5L14.25 7.5Q14.25 7.22 14.43 7.01Q14.62 6.8 14.89 6.76L17.93 6.32L18.29 5.26Q18.29 5.24 18.3 5.23Q15.66 2.75 12 2.75Q10.62 2.75 9.39 3.1L10.17 4.66Q10.36 5.05 10.12 5.42L8.12 8.42Q7.95 8.68 7.65 8.73L5.33 9.2L2.97 11.09Q2.88 11.16 2.78 11.2Q2.76 11.49 2.75 11.79Q2.75 11.79 2.76 11.8L8.26 13.8Q8.53 13.9 8.67 14.16Q8.8 14.42 8.72 14.71L7.78 17.98L8.68 20.66Q10.22 21.25 12 21.25ZM17.55 19.41Q18.06 19.02 18.54 18.54Q20.62 16.46 21.11 13.71L17.08 13.26L14.75 14.04L14.75 16.49L16.78 17.3Q17.16 17.45 17.24 17.85ZM2.85 13.43Q3.27 16.35 5.46 18.54Q6.08 19.16 6.75 19.64L6.29 18.24Q6.22 18.02 6.28 17.79L7.09 14.97ZM3.24 8.95L4.53 7.91Q4.67 7.8 4.85 7.76L7.05 7.32L8.64 4.95L7.98 3.64Q6.62 4.3 5.46 5.46Q3.9 7.02 3.24 8.95ZM20.89 9.36Q20.45 7.82 19.46 6.51L19.21 7.24Q19.07 7.68 18.61 7.74L15.75 8.15L15.75 9.39L17.22 8.8Q17.36 8.75 17.5 8.75L19.5 8.75Q19.68 8.75 19.83 8.83Z";
const GLYPH_CALC: &str = "M0.25 21L0.25 3Q0.25 0.25 3 0.25L21 0.25Q23.75 0.25 23.75 3L23.75 21Q23.75 23.75 21 23.75L3 23.75Q0.25 23.75 0.25 21ZM1.75 21Q1.75 22.25 3 22.25L21 22.25Q22.25 22.25 22.25 21L22.25 3Q22.25 1.75 21 1.75L3 1.75Q1.75 1.75 1.75 3ZM5.06 17.88L5.94 17L5.06 16.12Q4.84 15.9 4.84 15.59Q4.84 15.27 5.06 15.06Q5.28 14.84 5.59 14.84Q5.9 14.84 6.12 15.06L7 15.94L7.88 15.06Q8.1 14.84 8.41 14.84Q8.73 14.84 8.94 15.06Q9.16 15.27 9.16 15.59Q9.16 15.9 8.94 16.12L8.06 17L8.94 17.88Q9.16 18.1 9.16 18.41Q9.16 18.73 8.94 18.94Q8.73 19.16 8.41 19.16Q8.1 19.16 7.88 18.94L7 18.06L6.12 18.94Q5.9 19.16 5.59 19.16Q5.28 19.16 5.06 18.94Q4.84 18.73 4.84 18.41Q4.84 18.1 5.06 17.88ZM5 6.25L6.25 6.25L6.25 5Q6.25 4.69 6.47 4.47Q6.69 4.25 7 4.25Q7.31 4.25 7.53 4.47Q7.75 4.69 7.75 5L7.75 6.25L9 6.25Q9.31 6.25 9.53 6.47Q9.75 6.69 9.75 7Q9.75 7.31 9.53 7.53Q9.31 7.75 9 7.75L7.75 7.75L7.75 9Q7.75 9.31 7.53 9.53Q7.31 9.75 7 9.75Q6.69 9.75 6.47 9.53Q6.25 9.31 6.25 9L6.25 7.75L5 7.75Q4.69 7.75 4.47 7.53Q4.25 7.31 4.25 7Q4.25 6.69 4.47 6.47Q4.69 6.25 5 6.25ZM15 6.25L19 6.25Q19.31 6.25 19.53 6.47Q19.75 6.69 19.75 7Q19.75 7.31 19.53 7.53Q19.31 7.75 19 7.75L15 7.75Q14.69 7.75 14.47 7.53Q14.25 7.31 14.25 7Q14.25 6.69 14.47 6.47Q14.69 6.25 15 6.25ZM15 14.75L19 14.75Q19.31 14.75 19.53 14.97Q19.75 15.19 19.75 15.5Q19.75 15.81 19.53 16.03Q19.31 16.25 19 16.25L15 16.25Q14.69 16.25 14.47 16.03Q14.25 15.81 14.25 15.5Q14.25 15.19 14.47 14.97Q14.69 14.75 15 14.75ZM15 17.75L19 17.75Q19.31 17.75 19.53 17.97Q19.75 18.19 19.75 18.5Q19.75 18.81 19.53 19.03Q19.31 19.25 19 19.25L15 19.25Q14.69 19.25 14.47 19.03Q14.25 18.81 14.25 18.5Q14.25 18.19 14.47 17.97Q14.69 17.75 15 17.75Z";
const GLYPH_SETTINGS: &str = "M20.17 9.76L22.18 10.27Q22.75 10.42 22.75 11L22.75 12.98Q22.75 13.56 22.19 13.7L20.16 14.23L19.38 16.11L20.57 17.51Q20.76 17.74 20.75 18.03Q20.74 18.32 20.53 18.53L18.53 20.53Q18.32 20.74 18.02 20.75Q17.72 20.76 17.5 20.56Q16.61 19.76 16.14 19.38L14.24 20.16L13.73 22.18Q13.58 22.75 13 22.75L11 22.75Q10.42 22.75 10.27 22.18L9.76 20.16L7.92 19.4L6.47 20.58Q6.25 20.76 5.96 20.75Q5.67 20.73 5.47 20.53L3.47 18.53Q3.26 18.32 3.25 18.02Q3.24 17.72 3.44 17.5L4.64 16.15L3.85 14.28L1.8 13.72Q1.25 13.57 1.25 13L1.25 11Q1.25 10.4 1.83 10.27L3.82 9.8L4.59 7.92L3.42 6.47Q3.24 6.25 3.25 5.96Q3.27 5.67 3.47 5.47L5.47 3.47Q5.68 3.26 5.98 3.25Q6.28 3.24 6.5 3.44L7.85 4.64L9.72 3.85L10.26 1.81Q10.4 1.25 10.98 1.25L12.94 1.25Q13.51 1.25 13.66 1.81L14.19 3.82L16.13 4.61L17.51 3.43Q17.74 3.24 18.03 3.25Q18.32 3.26 18.53 3.47L20.53 5.47Q20.74 5.68 20.75 5.97Q20.76 6.26 20.57 6.48L19.39 7.88ZM18.93 10.68L17.83 8.03Q17.66 7.61 17.95 7.26L18.98 6.04L17.96 5.02L16.75 6.05Q16.4 6.35 15.98 6.18L13.27 5.06Q12.93 4.92 12.83 4.56L12.36 2.75L11.56 2.75L11.07 4.59Q10.98 4.95 10.64 5.09L8 6.21Q7.56 6.39 7.21 6.08L6.03 5.03L5.01 6.05L6.03 7.32Q6.32 7.66 6.15 8.07L5.07 10.73Q4.92 11.09 4.54 11.18L2.75 11.6L2.75 12.43L4.6 12.93Q4.95 13.03 5.09 13.36L6.21 16.01Q6.39 16.44 6.08 16.8L5.03 17.97L6.05 18.99L7.32 17.96Q7.66 17.68 8.08 17.85L10.68 18.92Q11.03 19.06 11.12 19.43L11.58 21.25L12.42 21.25L12.88 19.43Q12.97 19.06 13.32 18.92L15.97 17.82Q16.35 17.66 16.69 17.91Q17.07 18.17 17.97 18.97L18.98 17.96L17.94 16.73Q17.65 16.39 17.82 15.96L18.92 13.31Q19.06 12.97 19.42 12.87L21.25 12.4L21.25 11.58L19.44 11.12Q19.07 11.03 18.93 10.68ZM12 15.75Q8.25 15.75 8.25 12Q8.25 8.25 12 8.25Q15.75 8.25 15.75 12Q15.75 15.75 12 15.75ZM12 14.25Q14.25 14.25 14.25 12Q14.25 9.75 12 9.75Q9.75 9.75 9.75 12Q9.75 14.25 12 14.25Z";
const GLYPH_LOCK: &str = "M16.75 11.25L17.4 11.25Q18.75 11.25 18.75 12.6L18.75 19.4Q18.75 20.75 17.4 20.75L6.6 20.75Q5.25 20.75 5.25 19.4L5.25 12.6Q5.25 11.25 6.6 11.25L7.25 11.25L7.25 8Q7.25 6.37 8.19 5.06Q9.5 3.25 12 3.25Q14.5 3.25 15.81 5.06Q16.75 6.37 16.75 8ZM6.75 12.75L6.75 19.25L17.25 19.25L17.25 12.75L6.75 12.75ZM8.75 11.25L15.25 11.25L15.25 8Q15.25 4.75 12 4.75Q8.75 4.75 8.75 8Z";
const GLYPH_POWER: &str = "M17 17.75L7 17.75Q4.62 17.75 2.93 16.07Q1.25 14.38 1.25 12Q1.25 9.62 2.93 7.93Q4.62 6.25 7 6.25L17 6.25Q19.38 6.25 21.07 7.93Q22.75 9.62 22.75 12Q22.75 14.38 21.07 16.07Q19.38 17.75 17 17.75ZM17 16.25Q18.76 16.25 20 15.01Q21.25 13.76 21.25 12Q21.25 10.24 20 8.99Q18.76 7.75 17 7.75L7 7.75Q5.24 7.75 3.99 8.99Q2.75 10.24 2.75 12Q2.75 13.76 3.99 15.01Q5.24 16.25 7 16.25ZM7 13.75Q5.25 13.75 5.25 12Q5.25 10.25 7 10.25Q8.75 10.25 8.75 12Q8.75 13.75 7 13.75Z";
const GLYPH_BIN: &str = "M21 6.75L3 6.75Q2.69 6.75 2.47 6.53Q2.25 6.31 2.25 6Q2.25 5.69 2.47 5.47Q2.69 5.25 3 5.25L7.88 5.25L7.88 4Q7.88 1.25 10.62 1.25L13.38 1.25Q16.12 1.25 16.12 4L16.12 5.25L21 5.25Q21.31 5.25 21.53 5.47Q21.75 5.69 21.75 6Q21.75 6.31 21.53 6.53Q21.31 6.75 21 6.75ZM20.74 9.13L18.74 20.48Q18.34 22.75 16.03 22.75L7.97 22.75Q5.66 22.75 5.26 20.48L3.26 9.13Q3.21 8.82 3.39 8.57Q3.56 8.31 3.87 8.26Q4.18 8.21 4.43 8.39Q4.68 8.56 4.74 8.87L6.73 20.22Q6.91 21.25 7.97 21.25L16.03 21.25Q17.08 21.25 17.27 20.22L19.26 8.87Q19.32 8.56 19.57 8.39Q19.82 8.21 20.13 8.26Q20.44 8.31 20.61 8.57Q20.79 8.82 20.74 9.13ZM14.62 5.25L14.62 4Q14.62 2.75 13.38 2.75L10.62 2.75Q9.38 2.75 9.38 4L9.38 5.25Z";
const GLYPH_CAMERA: &str = "M1.25 19L1.25 9Q1.25 7.86 2.06 7.05Q2.86 6.25 4 6.25L4.5 6.25Q5.12 6.25 5.5 5.75L7.72 2.79Q8.12 2.25 8.8 2.25L15.2 2.25Q15.88 2.25 16.28 2.79L18.5 5.75Q18.88 6.25 19.5 6.25L20 6.25Q22.75 6.25 22.75 9L22.75 19Q22.75 21.75 20 21.75L4 21.75Q1.25 21.75 1.25 19ZM2.75 19Q2.75 20.25 4 20.25L20 20.25Q21.25 20.25 21.25 19L21.25 9Q21.25 7.75 20 7.75L19.5 7.75Q18.12 7.75 17.3 6.65L15.12 3.75L8.88 3.75L6.7 6.65Q5.88 7.75 4.5 7.75L4 7.75Q3.48 7.75 3.12 8.12Q2.75 8.48 2.75 9ZM12 17.75Q10.03 17.75 8.64 16.36Q7.25 14.97 7.25 13Q7.25 11.03 8.64 9.64Q10.03 8.25 12 8.25Q13.97 8.25 15.36 9.64Q16.75 11.03 16.75 13Q16.75 14.97 15.36 16.36Q13.97 17.75 12 17.75ZM12 16.25Q15.25 16.25 15.25 13Q15.25 9.75 12 9.75Q8.75 9.75 8.75 13Q8.75 16.25 12 16.25Z";
const GLYPH_CLOSE: &str = "M6.23 16.71L10.94 12L6.23 7.29Q6.01 7.07 6.01 6.76Q6.01 6.45 6.23 6.23Q6.45 6.01 6.76 6.01Q7.07 6.01 7.29 6.23L12 10.94L16.71 6.23Q16.93 6.01 17.24 6.01Q17.55 6.01 17.77 6.23Q17.99 6.45 17.99 6.76Q17.99 7.07 17.77 7.29L13.06 12L17.77 16.71Q17.99 16.93 17.99 17.24Q17.99 17.55 17.77 17.77Q17.55 17.99 17.24 17.99Q16.93 17.99 16.71 17.77L12 13.06L7.29 17.77Q7.07 17.99 6.76 17.99Q6.45 17.99 6.23 17.77Q6.01 17.55 6.01 17.24Q6.01 16.93 6.23 16.71Z";
const GLYPH_FULLSCREEN: &str = "M14.47 8.47L18.19 4.75L16 4.75Q15.69 4.75 15.47 4.53Q15.25 4.31 15.25 4Q15.25 3.69 15.47 3.47Q15.69 3.25 16 3.25L20 3.25Q20.27 3.25 20.47 3.42Q20.5 3.44 20.53 3.47Q20.75 3.69 20.75 4L20.75 8Q20.75 8.31 20.53 8.53Q20.31 8.75 20 8.75Q19.69 8.75 19.47 8.53Q19.25 8.31 19.25 8L19.25 5.81L15.53 9.53Q15.31 9.75 15 9.75Q14.69 9.75 14.47 9.53Q14.25 9.31 14.25 9Q14.25 8.69 14.47 8.47ZM8.47 9.53L4.75 5.81L4.75 8Q4.75 8.31 4.53 8.53Q4.31 8.75 4 8.75Q3.69 8.75 3.47 8.53Q3.25 8.31 3.25 8L3.25 4Q3.25 3.69 3.47 3.47Q3.69 3.25 4 3.25L8 3.25Q8.31 3.25 8.53 3.47Q8.75 3.69 8.75 4Q8.75 4.31 8.53 4.53Q8.31 4.75 8 4.75L5.81 4.75L9.53 8.47Q9.75 8.69 9.75 9Q9.75 9.31 9.53 9.53Q9.31 9.75 9 9.75Q8.69 9.75 8.47 9.53ZM9.53 15.53L5.81 19.25L8 19.25Q8.31 19.25 8.53 19.47Q8.75 19.69 8.75 20Q8.75 20.31 8.53 20.53Q8.31 20.75 8 20.75L4 20.75Q3.69 20.75 3.47 20.53Q3.25 20.31 3.25 20L3.25 16Q3.25 15.69 3.47 15.47Q3.69 15.25 4 15.25Q4.31 15.25 4.53 15.47Q4.75 15.69 4.75 16L4.75 18.19L8.47 14.47Q8.69 14.25 9 14.25Q9.31 14.25 9.53 14.47Q9.75 14.69 9.75 15Q9.75 15.31 9.53 15.53ZM15.53 14.47L19.25 18.19L19.25 16Q19.25 15.69 19.47 15.47Q19.69 15.25 20 15.25Q20.31 15.25 20.53 15.47Q20.75 15.69 20.75 16L20.75 20Q20.75 20.31 20.53 20.53Q20.31 20.75 20 20.75L16 20.75Q15.69 20.75 15.47 20.53Q15.25 20.31 15.25 20Q15.25 19.69 15.47 19.47Q15.69 19.25 16 19.25L18.19 19.25L14.47 15.53Q14.25 15.31 14.25 15Q14.25 14.69 14.47 14.47Q14.69 14.25 15 14.25Q15.31 14.25 15.53 14.47Z";
const GLYPH_FOLDER: &str = "M1.25 4.6Q1.25 3.25 2.6 3.25L8.78 3.25Q9.28 3.25 9.66 3.58L12.78 6.25L21.4 6.25Q22.75 6.25 22.75 7.6L22.75 19.4Q22.75 20.75 21.4 20.75L2.6 20.75Q1.25 20.75 1.25 19.4ZM2.75 11.75L2.75 19.25L21.25 19.25L21.25 11.75ZM21.25 10.25L21.25 7.75L12.72 7.75Q12.22 7.75 11.84 7.43L8.72 4.75L2.75 4.75L2.75 10.25Z";
const GLYPH_FILE: &str = "M3.25 21.4L3.25 2.6Q3.25 1.25 4.6 1.25L16.25 1.25Q16.81 1.25 17.21 1.64L20.35 4.79Q20.75 5.19 20.75 5.75L20.75 21.4Q20.75 22.75 19.4 22.75L4.6 22.75Q3.25 22.75 3.25 21.4ZM4.75 21.25L19.25 21.25L19.25 6.75L16.6 6.75Q15.25 6.75 15.25 5.4L15.25 2.75L4.75 2.75ZM8 9.25L16 9.25Q16.31 9.25 16.53 9.47Q16.75 9.69 16.75 10Q16.75 10.31 16.53 10.53Q16.31 10.75 16 10.75L8 10.75Q7.69 10.75 7.47 10.53Q7.25 10.31 7.25 10Q7.25 9.69 7.47 9.47Q7.69 9.25 8 9.25ZM8 17.25L16 17.25Q16.31 17.25 16.53 17.47Q16.75 17.69 16.75 18Q16.75 18.31 16.53 18.53Q16.31 18.75 16 18.75L8 18.75Q7.69 18.75 7.47 18.53Q7.25 18.31 7.25 18Q7.25 17.69 7.47 17.47Q7.69 17.25 8 17.25ZM8 13.25L12 13.25Q12.31 13.25 12.53 13.47Q12.75 13.69 12.75 14Q12.75 14.31 12.53 14.53Q12.31 14.75 12 14.75L8 14.75Q7.69 14.75 7.47 14.53Q7.25 14.31 7.25 14Q7.25 13.69 7.47 13.47Q7.69 13.25 8 13.25ZM18.69 5.25L16.75 3.31L16.75 5.25Z";

/// Destructive system actions that ask for a second activation before they run.
const CONFIRM_TARGETS: [&str; 4] = [
    "vnotch-action:shutdown",
    "vnotch-action:restart",
    "vnotch-action:sleep",
    "vnotch-action:emptyRecycleBin",
];

/// The leading icon of a row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Icon {
    /// An Iconoir path (24 canvas, filled).
    Glyph(&'static str),
    /// The shell icon of `path`, drawn once it has loaded; `fallback` until then and when there is none.
    Shell {
        /// File the shell reads the icon from.
        path: String,
        /// Path shown instead.
        fallback: &'static str,
    },
}

/// What activating a row does.
#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    /// An engine result: an app, file, folder, calculation or system action.
    Item(SpotlightSearchItem),
    /// "Search in browser" for this query.
    Web(String),
}

/// One row of the result list.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// Text on the left.
    pub title: String,
    /// Muted text on the right.
    pub source: String,
    /// Leading icon.
    pub icon: Icon,
    /// What activating the row does.
    pub kind: Kind,
    /// Whether the application is pinned: the row draws the pin badge.
    pub pinned: bool,
}

impl Row {
    /// The row for an engine result; `tr` translates the `spotlight.*` keys the engine uses for titles and labels.
    #[must_use]
    pub fn from_item(item: SpotlightSearchItem, tr: impl Fn(&str) -> String) -> Self {
        Self {
            title: title_of(&item.title, &tr),
            source: source_of(&item, &tr),
            icon: icon_of(&item),
            pinned: item.is_pinned,
            kind: Kind::Item(item),
        }
    }

    /// The "Search in browser" row for `query`, sourced from the host of the search address.
    #[must_use]
    pub fn web(query: &str, search_url: &str, tr: impl Fn(&str) -> String) -> Self {
        Self {
            title: tr("spotlight.webSearch").replace("{0}", query),
            source: host_label(search_url),
            icon: Icon::Glyph(GLYPH_WEB),
            kind: Kind::Web(query.to_owned()),
            pinned: false,
        }
    }

    /// The engine item this row runs, or `None` for the browser entry.
    #[must_use]
    pub const fn item(&self) -> Option<&SpotlightSearchItem> {
        match &self.kind {
            Kind::Item(item) => Some(item),
            Kind::Web(_) => None,
        }
    }

    /// Whether activating this row needs a second press first (shutdown, restart, sleep, empty the Recycle Bin).
    #[must_use]
    pub fn needs_confirmation(&self) -> bool {
        self.item()
            .is_some_and(|item| requires_system_confirmation(item.kind, &item.target))
    }
}

/// The confirmation key of a destructive system action, as a `'static` string the confirm gate can hold; empty for
/// every other target.
#[must_use]
pub fn confirm_key(target: &str) -> &'static str {
    CONFIRM_TARGETS
        .iter()
        .find(|known| **known == target)
        .copied()
        .unwrap_or("")
}

/// The shortcut as the chip shows it (`Alt+Space`), or `None` when the shortcut is off.
#[must_use]
pub fn chip_label(gesture: &str) -> Option<String> {
    let parts: Vec<&str> = gesture
        .split('+')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect();
    (!parts.is_empty()).then(|| parts.join("+"))
}

/// The host of a search address (`https://www.google.com/search?q=%s` → `google.com`).
#[must_use]
pub fn host_label(search_url: &str) -> String {
    let rest = search_url
        .split_once("://")
        .map_or(search_url, |(_, after)| after);
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    host.strip_prefix("www.").unwrap_or(host).to_owned()
}

/// The folder a path lives in, by its name (`C:\Users\me\a.txt` → `me`).
#[must_use]
pub fn parent_name(path: &str) -> String {
    let trimmed = path.trim_end_matches(['\\', '/']);
    let Some(split) = trimmed.rfind(['\\', '/']) else {
        return String::new();
    };
    let parent = trimmed[..split].trim_end_matches(['\\', '/']);
    parent.rsplit(['\\', '/']).next().unwrap_or("").to_owned()
}

fn title_of(raw: &str, tr: &impl Fn(&str) -> String) -> String {
    if raw.starts_with("spotlight.") {
        tr(raw)
    } else {
        raw.to_owned()
    }
}

fn source_of(item: &SpotlightSearchItem, tr: &impl Fn(&str) -> String) -> String {
    match item.kind {
        SpotlightResultKind::Application => tr("spotlight.kind.application"),
        SpotlightResultKind::File | SpotlightResultKind::Folder => parent_name(&item.target),
        SpotlightResultKind::Calculation => title_of(&item.subtitle, tr),
        SpotlightResultKind::SystemAction if super::command::app_action(&item.target).is_some() => {
            vnotch_core::branding::DISPLAY_NAME.to_owned()
        }
        SpotlightResultKind::Settings | SpotlightResultKind::SystemAction => "Windows".to_owned(),
    }
}

fn icon_of(item: &SpotlightSearchItem) -> Icon {
    match item.kind {
        SpotlightResultKind::Application | SpotlightResultKind::File => shell(item, GLYPH_FILE),
        SpotlightResultKind::Folder => shell(item, GLYPH_FOLDER),
        SpotlightResultKind::Calculation => Icon::Glyph(GLYPH_CALC),
        SpotlightResultKind::Settings => Icon::Glyph(GLYPH_SETTINGS),
        SpotlightResultKind::SystemAction => Icon::Glyph(system_glyph(&item.target)),
    }
}

fn shell(item: &SpotlightSearchItem, fallback: &'static str) -> Icon {
    Icon::Shell {
        path: item
            .icon_path
            .clone()
            .unwrap_or_else(|| item.target.clone()),
        fallback,
    }
}

/// The Iconoir path of a built-in system action.
#[must_use]
pub fn system_glyph(target: &str) -> &'static str {
    match target {
        "vnotch-action:lock" => GLYPH_LOCK,
        "vnotch-action:restart"
        | "vnotch-action:shutdown"
        | "vnotch-action:sleep"
        | "vnotch-action:signOut"
        | "vnotch-action:hibernate"
        | "vnotch-action:advancedRestart" => GLYPH_POWER,
        "vnotch-action:emptyRecycleBin" | "shell:RecycleBinFolder" => GLYPH_BIN,
        "vnotch-action:screenshots" => GLYPH_CAMERA,
        "vnotch-action:quit" => GLYPH_CLOSE,
        "vnotch-action:toggleHideFullscreen" => GLYPH_FULLSCREEN,
        _ => GLYPH_SETTINGS,
    }
}

/// One run of a title: `hit` when the query matches it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    /// The run's text.
    pub text: String,
    /// Whether the query matches the run.
    pub hit: bool,
}

/// `title` cut into runs at the places every space-separated word of `query` matches, ignoring case; empty when no
/// word matches (the title is then drawn whole).
#[must_use]
pub fn title_parts(title: &str, query: &str) -> Vec<Part> {
    let mut mask = vec![0u8; title.encode_utf16().count()];
    if !matches!(highlighted_text_fill_mask_utf8(title, query, &mut mask), Ok((true, _))) {
        return Vec::new();
    }
    let mut parts: Vec<Part> = Vec::new();
    let mut unit = 0;
    for ch in title.chars() {
        let hit = mask[unit] != 0;
        unit += ch.len_utf16();
        match parts.last_mut() {
            Some(last) if last.hit == hit => last.text.push(ch),
            _ => parts.push(Part {
                text: ch.to_string(),
                hit,
            }),
        }
    }
    parts
}

/// The rest of `title` after `query` when the title starts with the query (ignoring case) and is longer: the dim
/// inline completion.
#[must_use]
pub fn completion<'a>(query: &str, title: &'a str) -> Option<&'a str> {
    if query.is_empty() {
        return None;
    }
    let (cut, _) = title.char_indices().nth(query.chars().count())?;
    (title[..cut].to_lowercase() == query.to_lowercase()).then(|| &title[cut..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_mark_every_matching_word_and_skip_unmatched_titles() {
        let parts = title_parts("Visual Studio Code", "co vis");
        let shown: Vec<(&str, bool)> = parts.iter().map(|p| (p.text.as_str(), p.hit)).collect();
        assert_eq!(
            shown,
            [("Vis", true), ("ual Studio ", false), ("Co", true), ("de", false)]
        );
        assert!(title_parts("Calculator", "zzz").is_empty());
        assert!(title_parts("Calculator", "  ").is_empty());
    }

    #[test]
    fn parts_keep_wide_characters_whole() {
        let parts = title_parts("𝒜 café", "caf");
        assert_eq!(parts.iter().map(|p| p.text.as_str()).collect::<String>(), "𝒜 café");
        assert!(parts.iter().any(|p| p.hit && p.text == "caf"));
    }

    #[test]
    fn completion_is_the_title_tail_only_for_a_longer_title_with_the_query_as_prefix() {
        assert_eq!(completion("vis", "Visual Studio"), Some("ual Studio"));
        assert_eq!(completion("VISUAL STUDIO", "Visual Studio"), None);
        assert_eq!(completion("x", "Visual"), None);
        assert_eq!(completion("", "Visual"), None);
        assert_eq!(completion("é", "École"), Some("cole"));
    }

    fn identity(key: &str) -> String {
        key.to_owned()
    }

    fn item(
        kind: SpotlightResultKind,
        title: &str,
        target: &str,
        subtitle: &str,
    ) -> SpotlightSearchItem {
        SpotlightSearchItem::new("id", kind, title, target).with_subtitle(subtitle)
    }

    #[test]
    fn engine_title_keys_are_translated_and_plain_titles_pass_through() {
        let tr = |key: &str| format!("[{key}]");
        let lock = Row::from_item(
            item(
                SpotlightResultKind::SystemAction,
                "spotlight.system.lock",
                "vnotch-action:lock",
                "",
            ),
            tr,
        );
        assert_eq!(lock.title, "[spotlight.system.lock]");
        let app = Row::from_item(
            item(
                SpotlightResultKind::Application,
                "Calculator",
                "C:\\calc.exe",
                "spotlight.kind.application",
            ),
            identity,
        );
        assert_eq!(app.title, "Calculator");
    }

    #[test]
    fn files_show_their_folder_and_folders_their_own_parent() {
        assert_eq!(parent_name("C:\\Users\\me\\a.txt"), "me");
        assert_eq!(parent_name("C:\\Users\\me\\"), "Users");
        assert_eq!(parent_name("C:\\a.txt"), "C:");
        assert_eq!(parent_name("a.txt"), "");
        let file = Row::from_item(
            item(
                SpotlightResultKind::File,
                "a.txt",
                "C:\\Users\\me\\a.txt",
                "C:\\Users\\me",
            ),
            identity,
        );
        assert_eq!(file.source, "me");
    }

    #[test]
    fn calculation_shows_its_expression_as_source() {
        let calc = Row::from_item(
            item(SpotlightResultKind::Calculation, "4", "4", "2 + 2 ="),
            identity,
        );
        assert_eq!(calc.source, "2 + 2 =");
        assert_eq!(calc.icon, Icon::Glyph(GLYPH_CALC));
    }

    #[test]
    fn system_actions_are_attributed_to_the_app_or_to_windows() {
        let quit = Row::from_item(
            item(
                SpotlightResultKind::SystemAction,
                "x",
                "vnotch-action:quit",
                "",
            ),
            identity,
        );
        let lock = Row::from_item(
            item(
                SpotlightResultKind::SystemAction,
                "x",
                "vnotch-action:lock",
                "",
            ),
            identity,
        );
        assert_eq!(quit.source, vnotch_core::branding::DISPLAY_NAME);
        assert_eq!(lock.source, "Windows");
    }

    #[test]
    fn only_destructive_system_actions_need_confirmation() {
        let shutdown = Row::from_item(
            item(
                SpotlightResultKind::SystemAction,
                "x",
                "vnotch-action:shutdown",
                "",
            ),
            identity,
        );
        let lock = Row::from_item(
            item(
                SpotlightResultKind::SystemAction,
                "x",
                "vnotch-action:lock",
                "",
            ),
            identity,
        );
        assert!(shutdown.needs_confirmation());
        assert!(!lock.needs_confirmation());
        assert_eq!(
            confirm_key("vnotch-action:shutdown"),
            "vnotch-action:shutdown"
        );
        assert_eq!(confirm_key("vnotch-action:lock"), "");
    }

    #[test]
    fn web_row_quotes_the_query_and_names_the_search_host() {
        let row = Row::web("sc", "https://www.google.com/search?q=%s", |key| {
            if key == "spotlight.webSearch" {
                "Search in browser: \"{0}\"".to_owned()
            } else {
                key.to_owned()
            }
        });
        assert_eq!(row.title, "Search in browser: \"sc\"");
        assert_eq!(row.source, "google.com");
        assert!(row.item().is_none());
        assert!(!row.needs_confirmation());
    }

    #[test]
    fn chip_text_is_the_shortcut_or_nothing_when_off() {
        assert_eq!(chip_label("Alt+Space").as_deref(), Some("Alt+Space"));
        assert_eq!(chip_label("Ctrl + Alt + K").as_deref(), Some("Ctrl+Alt+K"));
        assert_eq!(chip_label("   "), None);
        assert_eq!(chip_label(""), None);
    }
}
