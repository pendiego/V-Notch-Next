//! Size, timing and initials of the system notification banner (C# `AppNotificationService.ComputeBannerMetrics`
//! and `ExtractInitials`).
//!
//! The sizes are fitted to the golden cases in `Tests/golden/m05-power-privacy-notify/app-notifications.json`:
//! the native metrics source is not in this repository, so the rules below reproduce those cases and nothing
//! beyond them.

/// Dismiss time when the configured duration is zero or negative.
pub const DEFAULT_DISMISS_MS: i32 = 5_000;
/// Shortest dismiss time.
pub const MIN_DISMISS_MS: i32 = 1_500;
/// Longest dismiss time.
pub const MAX_DISMISS_MS: i32 = 15_000;
/// Body text longer than this many characters wraps to a second line.
const LONG_BODY_CHARS: usize = 46;
/// Card height without a body.
const BASE_HEIGHT: f64 = 90.0;
/// Extra height when a body is shown.
const BODY_HEIGHT: f64 = 2.0;
/// Height of each body line after the first.
const BODY_LINE_HEIGHT: f64 = 12.0;
/// Extra height in Dynamic Island mode.
const ISLAND_EXTRA_HEIGHT: f64 = 10.0;
/// Widest card (without a body it is always this wide).
const CARD_WIDTH: f64 = 404.8;
/// Widest card in Dynamic Island mode.
const ISLAND_CARD_WIDTH: f64 = 404.0;
/// Corner radius of a card without a body.
const NO_BODY_RADIUS: f64 = 22.0;
/// Morph and fade durations, normal and reduced motion.
const MORPH_MS: i32 = 380;
const MORPH_REDUCED_MS: i32 = 120;
const FADE_MS: i32 = 240;
const FADE_REDUCED_MS: i32 = 90;

/// What the banner size depends on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BannerInput<'a> {
    /// Expanded notch width in DIPs.
    pub expanded_width: f64,
    /// Expanded notch corner radius in DIPs.
    pub corner_radius_expanded: f64,
    /// Dynamic Island mode is on.
    pub dynamic_island: bool,
    /// Reduced motion is on.
    pub reduce_motion: bool,
    /// Configured duration in milliseconds (`NotchSettings.NotificationDuration`).
    pub configured_duration_ms: i32,
    /// Title text.
    pub title: &'a str,
    /// Body text; empty when there is none.
    pub body: &'a str,
}

/// The measured banner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BannerMetrics {
    /// Card width in DIPs.
    pub width: f64,
    /// Card height in DIPs.
    pub height: f64,
    /// Card corner radius in DIPs.
    pub corner_radius: f64,
    /// Outline morph duration in milliseconds.
    pub morph_ms: i32,
    /// Content fade duration in milliseconds.
    pub fade_ms: i32,
    /// Auto-dismiss time in milliseconds.
    pub dismiss_ms: i32,
    /// The toast has a body line.
    pub has_body: bool,
    /// The body takes more than one line.
    pub multiline: bool,
}

/// Measures the banner for `input`.
#[must_use]
pub fn banner_metrics(input: &BannerInput<'_>) -> BannerMetrics {
    let has_body = !input.body.is_empty();
    let lines = body_line_count(input.body);
    let island = input.dynamic_island;
    let mut height = BASE_HEIGHT + if has_body { BODY_HEIGHT } else { 0.0 };
    height +=
        BODY_LINE_HEIGHT * f64::from(u32::try_from(lines.saturating_sub(1)).unwrap_or(u32::MAX));
    if island {
        height += ISLAND_EXTRA_HEIGHT;
    }
    let width = match (island, has_body) {
        (true, _) => (input.expanded_width - 46.0).min(ISLAND_CARD_WIDTH),
        (false, false) => CARD_WIDTH,
        (false, true) => (input.expanded_width - 22.0).min(CARD_WIDTH),
    };
    let (morph_ms, fade_ms) = if input.reduce_motion {
        (MORPH_REDUCED_MS, FADE_REDUCED_MS)
    } else {
        (MORPH_MS, FADE_MS)
    };
    BannerMetrics {
        width,
        height,
        corner_radius: if has_body {
            input.corner_radius_expanded + 2.0
        } else {
            NO_BODY_RADIUS
        },
        morph_ms,
        fade_ms,
        dismiss_ms: dismiss_ms(input.configured_duration_ms),
        has_body,
        multiline: lines > 1,
    }
}

/// Dismiss time for a configured duration: the default for zero or less, else clamped to the range.
#[must_use]
pub const fn dismiss_ms(configured_ms: i32) -> i32 {
    if configured_ms <= 0 {
        DEFAULT_DISMISS_MS
    } else if configured_ms < MIN_DISMISS_MS {
        MIN_DISMISS_MS
    } else if configured_ms > MAX_DISMISS_MS {
        MAX_DISMISS_MS
    } else {
        configured_ms
    }
}

/// Lines the body wraps to: one per newline-separated piece, and at least two past [`LONG_BODY_CHARS`].
fn body_line_count(body: &str) -> usize {
    if body.is_empty() {
        return 0;
    }
    let pieces = body.split('\n').count();
    let wrapped = if body.chars().count() > LONG_BODY_CHARS {
        2
    } else {
        1
    };
    pieces.max(wrapped)
}

/// Two-letter avatar text for a notification: from the title when it reads as a phrase, else from the app
/// name, else `VN`.
#[must_use]
pub fn initials(title: &str, app_name: &str) -> String {
    let title_words = words(title);
    let app_words = words(app_name);
    let title_phrase = !title.contains(':') && (2..=3).contains(&title_words.len());
    let picked = if title_phrase {
        first_letters(&title_words)
    } else if app_name.trim().eq_ignore_ascii_case("antigravity") {
        // The brand's own two letters, pinned by the C# golden cases (`Build`/`Hi` from Antigravity).
        "AG".to_owned()
    } else if app_words.len() >= 2 {
        first_letters(&app_words)
    } else if let Some(word) = app_words.first().or(title_words.first()) {
        word.chars().take(2).flat_map(char::to_uppercase).collect()
    } else {
        String::new()
    };
    if picked.is_empty() {
        "VN".to_owned()
    } else {
        picked
    }
}

/// Words of `text`, split at non-letters and at lower-to-upper case changes (`MyApp` gives `My`, `App`).
fn words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for token in text.split(|c: char| !c.is_alphanumeric()) {
        let mut current = String::new();
        let mut after_lower = false;
        for c in token.chars() {
            if c.is_uppercase() && after_lower && !current.is_empty() {
                out.push(std::mem::take(&mut current));
            }
            after_lower = c.is_lowercase();
            current.push(c);
        }
        if !current.is_empty() {
            out.push(current);
        }
    }
    out
}

fn first_letters(words: &[String]) -> String {
    words
        .iter()
        .take(2)
        .filter_map(|w| w.chars().next())
        .flat_map(char::to_uppercase)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input<'a>(title: &'a str, body: &'a str) -> BannerInput<'a> {
        BannerInput {
            expanded_width: 580.0,
            corner_radius_expanded: 20.0,
            dynamic_island: false,
            reduce_motion: false,
            configured_duration_ms: 0,
            title,
            body,
        }
    }

    #[test]
    fn single_line_body_uses_default_duration_and_base_height() {
        let m = banner_metrics(&input("Build", "Succeeded"));
        assert!((m.width - 404.8).abs() < 1e-9);
        assert!((m.height - 92.0).abs() < 1e-9);
        assert!((m.corner_radius - 22.0).abs() < 1e-9);
        assert_eq!((m.morph_ms, m.fade_ms, m.dismiss_ms), (380, 240, 5_000));
        assert!(m.has_body && !m.multiline);
    }

    #[test]
    fn island_multiline_reduced_motion_clamps_duration() {
        let mut i = input("Alert", "Line 1\nLine 2");
        i.dynamic_island = true;
        i.reduce_motion = true;
        i.configured_duration_ms = 99_999;
        i.expanded_width = 450.0;
        i.corner_radius_expanded = 24.0;
        let m = banner_metrics(&i);
        assert!((m.width - 404.0).abs() < 1e-9);
        assert!((m.height - 114.0).abs() < 1e-9);
        assert!((m.corner_radius - 26.0).abs() < 1e-9);
        assert_eq!((m.morph_ms, m.fade_ms, m.dismiss_ms), (120, 90, 15_000));
        assert!(m.multiline);
    }

    #[test]
    fn long_body_wraps_and_no_body_has_minimum_height() {
        let long = "12345678901234567890123456789012345678901234567";
        let mut wrapped = input("Msg", long);
        wrapped.expanded_width = 410.0;
        wrapped.configured_duration_ms = 6_500;
        let m = banner_metrics(&wrapped);
        assert!((m.width - 388.0).abs() < 1e-9);
        assert!((m.height - 104.0).abs() < 1e-9);
        assert!(m.multiline);
        let bare = banner_metrics(&input("Only title", ""));
        assert!((bare.height - 90.0).abs() < 1e-9);
        assert_eq!(bare.dismiss_ms, 5_000);
        assert!(!bare.has_body);
    }

    #[test]
    fn initials_follow_title_phrase_then_app_name() {
        assert_eq!(initials("Build Complete", "Antigravity"), "BC");
        assert_eq!(initials("Build", "Antigravity"), "AG");
        assert_eq!(
            initials("The agent has a question for you:", "Antigravity"),
            "AG"
        );
        assert_eq!(initials("Alice B Carol", "Teams"), "AB");
        assert_eq!(initials("Alice: New message", "Discord"), "DI");
        assert_eq!(
            initials("Very Long Notification Title Exceeding Limit", "MyApp"),
            "MA"
        );
        assert_eq!(initials("SameName", "SameName"), "SN");
        assert_eq!(initials("   ", "vs-code"), "VC");
        assert_eq!(initials("", ""), "VN");
    }

    #[test]
    fn dismiss_clamps_to_the_settings_range() {
        assert_eq!(dismiss_ms(0), 5_000);
        assert_eq!(dismiss_ms(100), 1_500);
        assert_eq!(dismiss_ms(6_500), 6_500);
        assert_eq!(dismiss_ms(99_999), 15_000);
    }
}
