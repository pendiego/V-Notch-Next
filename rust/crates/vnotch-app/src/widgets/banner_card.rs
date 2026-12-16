//! Drawing and text measurement for transient notch banners: the AI quota alerts and system notifications.
//!
//! Geometry comes from [`crate::banner_layout`] and animation state from [`crate::banner::View`].
//! Coordinates are DIPs from the notch's top-left corner.

use crate::widgets::canvas::shim::Result;
#[cfg(windows)]
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_TEXT_METRICS, DWriteCreateFactory, IDWriteFactory,
};
#[cfg(windows)]
use windows::core::w;

use crate::banner::View;
use crate::banner_layout::{self as layout, Measure};
use crate::draw::Color;
use crate::easing::{APPLE_OUT, Anim, Ease, Motion};
#[cfg(windows)]
use crate::fonts::Fonts;
use crate::theme;

const CHARS_PER_EM: f64 = 0.55;
pub(crate) fn quota_track() -> Color {
    theme::track()
}
/// Side of the brand glyph inside a provider badge.
pub(crate) const QUOTA_GLYPH: f32 = 16.0;

/// The state colour of a quota row by its remaining percent: green above 30, amber above 10, else red.
pub(crate) fn quota_state(remaining: f64) -> Color {
    if remaining > 30.0 {
        theme::ok()
    } else if remaining > 10.0 {
        theme::warn()
    } else {
        theme::danger()
    }
}

#[cfg(windows)]
/// `DirectWrite` text measurer for banner wrapping (`AppNotificationBodyText` / `aiUsage.remaining`).
pub(crate) struct TextMeasure(Option<(IDWriteFactory, Fonts)>);

#[cfg(windows)]
impl TextMeasure {
    /// Creates a measurer backed by `DirectWrite` and the bundled SF Pro font collection.
    #[must_use]
    pub fn new() -> Self {
        // SAFETY: standard COM factory creation; errors fall back to the character estimate.
        let dwrite: Option<IDWriteFactory> =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }.ok();
        Self(dwrite.map(|factory| {
            let fonts = Fonts::load(&factory);
            (factory, fonts)
        }))
    }

    fn dwrite_lines(
        dwrite: &IDWriteFactory,
        fonts: &Fonts,
        text_str: &str,
        metrics_in: (f64, f64),
    ) -> Result<usize> {
        let (size, width) = metrics_in;
        let units: Vec<u16> = text_str.encode_utf16().collect();
        // SAFETY: plain COM calls with NUL-terminated static locale and live factory/collection.
        unsafe {
            let format = dwrite.CreateTextFormat(
                fonts.family(),
                fonts.collection(),
                DWRITE_FONT_WEIGHT_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size as f32,
                w!("en-us"),
            )?;
            let layout = dwrite.CreateTextLayout(&units, &format, width.max(1.0) as f32, 4096.0)?;
            let mut metrics = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&raw mut metrics)?;
            Ok(metrics.lineCount.max(1) as usize)
        }
    }
}

#[cfg(windows)]
impl Measure for TextMeasure {
    fn lines(&self, text_str: &str, size: f64, width: f64) -> usize {
        if let Some((dwrite, fonts)) = &self.0
            && let Ok(count) = Self::dwrite_lines(dwrite, fonts, text_str, (size, width))
        {
            return count;
        }
        let per_line = (width / (size * CHARS_PER_EM)).max(1.0) as usize;
        text_str
            .lines()
            .map(|line| line.chars().count().div_ceil(per_line).max(1))
            .sum::<usize>()
            .max(1)
    }
}

/// Line measurer for banner text. Linux has no DirectWrite, so each text is measured as one unwrapped line.
#[cfg(not(windows))]
pub(crate) struct TextMeasure;

#[cfg(not(windows))]
impl TextMeasure {
    /// Matches the Windows constructor; there is no font backend to load on Linux.
    pub fn new() -> Self {
        Self
    }
}

#[cfg(not(windows))]
impl layout::Measure for TextMeasure {
    fn lines(&self, _text_str: &str, _size: f64, _width: f64) -> usize {
        1
    }
}

/// Animated per-row values matching `Controls/AiQuotaBanner.cs`.
pub(crate) struct RowAnim {
    pub(crate) opacity: f32,
    pub(crate) slide_y: f32,
    pub(crate) logo_scale: f32,
    pub(crate) fill: f32,
}

pub(crate) fn quota_row_anim(index: usize, remaining: f64, view: &View<'_>) -> RowAnim {
    let delay = 50.0 + (index.min(5) as f64) * 30.0;
    let target_fill = (remaining / 100.0).clamp(0.0, 1.0);
    let mut logo_scale = Motion::at(0.92);
    logo_scale.play(
        0.0,
        Anim::new(0.92, 1.0, 360.0, Ease::DampedSpring).delayed(delay),
    );
    let logo_val = logo_scale.value(view.since_shown_ms) as f32;
    if let Some(exit_ms) = view.since_exit_ms {
        let mut op = Motion::at(1.0);
        op.play(0.0, Anim::new(1.0, 0.0, 120.0, APPLE_OUT));
        let mut sy = Motion::at(0.0);
        sy.play(0.0, Anim::new(0.0, -2.0, 160.0, APPLE_OUT));
        return RowAnim {
            opacity: op.value(exit_ms).clamp(0.0, 1.0) as f32,
            slide_y: sy.value(exit_ms) as f32,
            logo_scale: logo_val,
            fill: target_fill as f32,
        };
    }
    let mut op = Motion::at(0.0);
    op.play(0.0, Anim::new(0.0, 1.0, 180.0, APPLE_OUT).delayed(delay));
    let mut sy = Motion::at(4.0);
    sy.play(0.0, Anim::new(4.0, 0.0, 300.0, APPLE_OUT).delayed(delay));
    let mut fill = Motion::at(0.0);
    fill.play(
        0.0,
        Anim::new(0.0, target_fill, 420.0, APPLE_OUT).delayed(delay + 45.0),
    );
    RowAnim {
        opacity: op.value(view.since_shown_ms).clamp(0.0, 1.0) as f32,
        slide_y: sy.value(view.since_shown_ms) as f32,
        logo_scale: logo_val,
        fill: fill.value(view.since_shown_ms).clamp(0.0, 1.0) as f32,
    }
}

pub(crate) fn format_percent(remaining: f64) -> String {
    let clamped = remaining.clamp(0.0, 100.0);
    let rounded = (clamped * 10.0).round() / 10.0;
    if (rounded - rounded.round()).abs() < 0.05 {
        format!("{rounded:.0}%")
    } else {
        format!("{rounded:.1}%")
    }
}

/// Tints of the app and provider badges (live-cards.png). A name picks one, so a sender keeps its colour.
const BADGE_TINTS: [Color; 5] = [
    Color(0xFF, 0x9F, 0x0A, 255),
    Color(0x30, 0xD1, 0x58, 255),
    Color(0x0A, 0x84, 0xFF, 255),
    Color(0xFF, 0x45, 0x3A, 255),
    Color(0xBF, 0x5A, 0xF2, 255),
];

/// The tint of the badge of `key` (an app id or a provider name).
pub(crate) fn badge_tint(key: &str) -> Color {
    let slot = key.bytes().fold(0usize, |h, b| {
        h.wrapping_mul(31).wrapping_add(usize::from(b))
    });
    BADGE_TINTS[slot % BADGE_TINTS.len()]
}

pub(crate) const NOTICE_TITLE_FONT: f32 = layout::NOTICE_TITLE_SIZE as f32;
pub(crate) const NOTICE_BODY_FONT: f32 = layout::NOTICE_BODY_SIZE as f32;
pub(crate) const NOTICE_TIME_FONT: f32 = 10.5;
pub(crate) const NOTICE_INITIALS_FONT: f32 = 11.5;
pub(crate) const NOTICE_LOGO_SIZE: f32 = 16.0;

/// Height of the title line with its padding (`AppNotificationTitleText`).
pub(crate) fn title_height() -> f32 {
    layout::line(layout::NOTICE_TITLE_SIZE) as f32 + layout::NOTICE_TITLE_PAD as f32
}
