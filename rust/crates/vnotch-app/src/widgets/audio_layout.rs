//! Geometry of the Audio page, from the C# `AudioMixerView`: the stacked sections inside one scroll
//! viewport, the height the notch fits to, the slider track and the staggered row reveal.
//!
//! Content coordinates start at the top of the scroll content (`y = 0` is the System header's top).
//! Dependency-free so it can be unit-tested on any host.

/// Page y (DIPs from the notch's top) of the scroll viewport's top edge.
pub const VIEWPORT_TOP: f32 = 44.0;
/// From a header's top to its first row; its title is centred in this block.
pub const HEADER_BLOCK: f32 = 36.0;
/// Space above the Applications header.
pub const SECTION_GAP: f32 = 12.0;
/// Height of one row.
pub const ROW_PITCH: f32 = 36.0;
/// Rows of the System section: output and input.
pub const SYSTEM_ROWS: usize = 2;
/// Notch chrome around the viewport (nav bar on top, margin below).
pub const CHROME: f32 = 52.0;
/// Smallest notch height of the Audio page.
pub const MIN_HEIGHT: f32 = 150.0;
/// Largest notch height of the Audio page.
pub const MAX_HEIGHT: f32 = 378.0;
/// Smallest scrollbar thumb.
pub const MIN_SCROLL_THUMB: f32 = 18.0;
/// Scrollbar inset from the viewport's top and bottom.
pub const SCROLLBAR_INSET: f32 = 2.0;

/// The two sections' row counts and how far each is open (`0` closed, `1` open; in between while
/// the toggle animates).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sections {
    /// Application rows.
    pub apps: usize,
    /// System section openness.
    pub system_open: f32,
    /// Applications section openness.
    pub apps_open: f32,
}

impl Sections {
    /// Height of the System rows panel as drawn.
    #[must_use]
    pub fn system_rows_height(&self) -> f32 {
        rows_height(SYSTEM_ROWS) * self.system_open
    }

    /// Height of the Applications rows panel as drawn.
    #[must_use]
    pub fn app_rows_height(&self) -> f32 {
        rows_height(self.apps) * self.apps_open
    }

    /// Content y of the System header's center.
    #[must_use]
    pub const fn system_header() -> f32 {
        HEADER_BLOCK / 2.0
    }

    /// Content y of the System rows panel's top.
    #[must_use]
    pub const fn system_rows_top() -> f32 {
        HEADER_BLOCK
    }

    /// Content y of the Applications header's top.
    #[must_use]
    pub fn apps_header_top(&self) -> f32 {
        HEADER_BLOCK + self.system_rows_height() + SECTION_GAP
    }

    /// Content y of the Applications header's center.
    #[must_use]
    pub fn apps_header(&self) -> f32 {
        self.apps_header_top() + HEADER_BLOCK / 2.0
    }

    /// Content y of the Applications rows panel's top.
    #[must_use]
    pub fn app_rows_top(&self) -> f32 {
        self.apps_header_top() + HEADER_BLOCK
    }

    /// Total content height.
    #[must_use]
    pub fn content_height(&self) -> f32 {
        self.app_rows_top() + self.app_rows_height()
    }

    /// The notch height that fits this content (C# `MeasureAudioFitHeight`).
    #[must_use]
    pub fn fit_height(&self) -> f32 {
        (self.content_height() + CHROME).clamp(MIN_HEIGHT, MAX_HEIGHT)
    }
}

/// Height of `rows` stacked rows.
#[must_use]
pub fn rows_height(rows: usize) -> f32 {
    rows as f32 * ROW_PITCH
}

/// Content y of the center of row `index` in a panel whose top is `panel_top`.
#[must_use]
pub fn row_center(panel_top: f32, index: usize) -> f32 {
    panel_top + rows_height(index) + ROW_PITCH / 2.0
}

/// The scroll viewport of a notch `page_height` tall, with its content.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport {
    /// Visible height.
    pub height: f32,
    /// Content height.
    pub content: f32,
}

impl Viewport {
    /// The viewport of a notch `page_height` tall showing `content` DIPs of content.
    #[must_use]
    pub fn new(page_height: f32, content: f32) -> Self {
        Self {
            height: (page_height - CHROME).max(0.0),
            content,
        }
    }

    /// Largest scroll offset.
    #[must_use]
    pub fn max_scroll(self) -> f32 {
        (self.content - self.height).max(0.0)
    }

    /// `offset` kept inside the scrollable range.
    #[must_use]
    pub fn clamp(self, offset: f32) -> f32 {
        offset.clamp(0.0, self.max_scroll())
    }

    /// Top and height of the scrollbar thumb, relative to the viewport's top, at `offset`;
    /// `None` when everything fits.
    #[must_use]
    pub fn thumb(self, offset: f32) -> Option<(f32, f32)> {
        let max = self.max_scroll();
        if max <= 1.0 || self.content <= 0.0 {
            return None;
        }
        let track = self.height - 2.0 * SCROLLBAR_INSET;
        let thumb = (track * self.height / self.content).clamp(MIN_SCROLL_THUMB.min(track), track);
        let top = SCROLLBAR_INSET + (track - thumb) * self.clamp(offset) / max;
        Some((top, thumb))
    }

    /// The scroll offset that puts the thumb's top at `thumb_top` (relative to the viewport).
    #[must_use]
    pub fn offset_for_thumb(self, thumb_top: f32) -> f32 {
        let Some((_, thumb)) = self.thumb(0.0) else {
            return 0.0;
        };
        let travel = self.height - 2.0 * SCROLLBAR_INSET - thumb;
        if travel <= 0.0 {
            return 0.0;
        }
        ((thumb_top - SCROLLBAR_INSET) / travel).clamp(0.0, 1.0) * self.max_scroll()
    }

    /// Whether content is hidden above (`.0`) and below (`.1`) the viewport, for the edge fades.
    #[must_use]
    pub fn hidden_edges(self, offset: f32) -> (bool, bool) {
        let max = self.max_scroll();
        (offset > 1.0, max > 1.0 && offset < max - 1.0)
    }
}

/// A slider track whose 14-DIP thumb travels inside it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Track {
    /// Left edge.
    pub left: f32,
    /// Width.
    pub width: f32,
}

const THUMB_RADIUS: f32 = 7.0;

impl Track {
    /// Horizontal center of the thumb at `ratio`.
    #[must_use]
    pub fn thumb_center(self, ratio: f32) -> f32 {
        self.left + THUMB_RADIUS + ratio.clamp(0.0, 1.0) * (self.width - 2.0 * THUMB_RADIUS)
    }

    /// Width of the filled part at `ratio` (it reaches the thumb's center).
    #[must_use]
    pub fn fill_width(self, ratio: f32) -> f32 {
        self.thumb_center(ratio) - self.left
    }

    /// The ratio a press or drag at `x` sets.
    #[must_use]
    pub fn ratio_at(self, x: f32) -> f32 {
        ((x - self.left - THUMB_RADIUS) / (self.width - 2.0 * THUMB_RADIUS).max(1.0))
            .clamp(0.0, 1.0)
    }
}

/// Left edge and width of the slider track of every row.
pub const SLIDER: Track = Track {
    left: 212.0,
    width: 160.0,
};
/// Left edge of the device column's pill.
pub const PILL_LEFT: f32 = 428.0;
/// Size of a device pill (C# `CreateDeviceCombo`).
pub const PILL_SIZE: (f32, f32) = (172.0, 28.0);
/// Scrollbar's left edge and width.
pub const SCROLLBAR: (f32, f32) = (612.0, 3.0);
/// Height of one device menu item including its margins.
pub const MENU_ITEM: f32 = 32.0;
/// Device menu border plus padding.
pub const MENU_INSET: f32 = 5.0;
/// Gap between a pill and its menu.
pub const MENU_GAP: f32 = 4.0;
/// Width of the page content.
pub const PAGE_WIDTH: f32 = 620.0;

/// Row reveal timing (C# `RevealRows`): 280 ms per row, 20 ms apart, the stagger capped at 160 ms.
pub const REVEAL_MS: f64 = 280.0;
const REVEAL_STAGGER_MS: f64 = 20.0;
const REVEAL_MAX_STAGGER_MS: f64 = 160.0;
/// How far a row rises while it fades in.
pub const REVEAL_RISE: f64 = 10.0;

/// Milliseconds after the reveal starts at which element `index` (headers and rows, top to bottom)
/// begins to move, given the reveal's `base_delay`.
#[must_use]
pub fn reveal_delay(index: usize, base_delay: f64) -> f64 {
    base_delay + (REVEAL_STAGGER_MS * index as f64).min(REVEAL_MAX_STAGGER_MS)
}

/// When the whole reveal of `count` elements has finished, relative to its start.
#[must_use]
pub fn reveal_end(count: usize, base_delay: f64) -> f64 {
    reveal_delay(count.saturating_sub(1), base_delay) + REVEAL_MS
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(apps: usize) -> Sections {
        Sections {
            apps,
            system_open: 1.0,
            apps_open: 1.0,
        }
    }

    #[test]
    fn rows_sit_below_the_nav_row_with_its_gap() {
        let s = open(4);
        let page = |content_y: f32| VIEWPORT_TOP + content_y;
        assert!((page(Sections::system_header()) - 62.0).abs() < 0.1);
        assert!((page(row_center(Sections::system_rows_top(), 0)) - 98.0).abs() < 0.1);
        assert!((page(row_center(Sections::system_rows_top(), 1)) - 134.0).abs() < 0.1);
        assert!((page(s.apps_header()) - 182.0).abs() < 0.5);
        assert!((page(row_center(s.app_rows_top(), 0)) - 218.0).abs() < 0.5);
    }

    #[test]
    fn fit_height_is_clamped_between_the_shell_limits() {
        assert!((open(0).fit_height() - (open(0).content_height() + CHROME)).abs() < 1e-3);
        assert!((open(20).fit_height() - MAX_HEIGHT).abs() < 1e-3);
        let closed = Sections {
            apps: 0,
            system_open: 0.0,
            apps_open: 0.0,
        };
        assert!((closed.fit_height() - MIN_HEIGHT).abs() < 1e-3);
    }

    #[test]
    fn collapsing_the_system_section_pulls_applications_up() {
        let mut s = open(3);
        let before = s.apps_header();
        s.system_open = 0.5;
        assert!((before - s.apps_header() - ROW_PITCH).abs() < 1e-3);
    }

    #[test]
    fn scrolling_maps_thumb_to_offset_and_back() {
        let v = Viewport::new(MAX_HEIGHT, 600.0);
        assert!((v.height - 326.0).abs() < 1e-3);
        assert!((v.max_scroll() - 274.0).abs() < 1e-3);
        let (top, thumb) = v.thumb(144.0).unwrap_or_default();
        assert!(thumb >= MIN_SCROLL_THUMB, "scrollable");
        assert!((v.offset_for_thumb(top) - 144.0).abs() < 0.01);
        assert_eq!(v.hidden_edges(0.0), (false, true));
        assert_eq!(v.hidden_edges(274.0), (true, false));
        assert!(Viewport::new(MAX_HEIGHT, 200.0).thumb(0.0).is_none());
    }

    #[test]
    fn slider_thumb_follows_the_value_and_round_trips() {
        let track = Track {
            left: 212.0,
            width: 160.0,
        };
        assert!((track.thumb_center(0.0) - (212.0 + THUMB_RADIUS)).abs() < 1e-3);
        assert!((track.thumb_center(1.0) - (372.0 - THUMB_RADIUS)).abs() < 1e-3);
        assert!((track.thumb_center(0.64) - (212.0 + THUMB_RADIUS + 0.64 * 146.0)).abs() < 1e-3);
        for ratio in [0.0, 0.25, 0.5, 0.94, 1.0] {
            assert!((track.ratio_at(track.thumb_center(ratio)) - ratio).abs() < 1e-5);
        }
        assert!(track.ratio_at(0.0).abs() < f32::EPSILON);
    }

    #[test]
    fn reveal_stagger_is_capped() {
        assert!((reveal_delay(0, 60.0) - 60.0).abs() < 1e-9);
        assert!((reveal_delay(3, 60.0) - 120.0).abs() < 1e-9);
        assert!((reveal_delay(30, 60.0) - 220.0).abs() < 1e-9);
        assert!((reveal_end(30, 60.0) - 500.0).abs() < 1e-9);
    }
}
