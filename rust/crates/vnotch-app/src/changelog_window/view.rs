//! Drawing and hit zones of the What's New page. Geometry is in DIPs from the content area's
//! top-left (below the title bar); the canvas converts to pixels.

use vnotch_core::updater::{ChangelogEntry, ChangelogSnapshot};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::core::Result;

use super::model;
use super::text;
use crate::draw::{Anchor, Color, DrawCx, FitText, Weight};
use crate::i18n;
use crate::theme;
use crate::updates::UpdateState;

/// A rectangle as `(left, top, width, height)` in DIPs.
type Rect = (f32, f32, f32, f32);

const PAD: f32 = 24.0;
const TITLE_Y: f32 = 28.0;
const SUBTITLE_Y: f32 = 50.0;
const UPDATE_BOX: Rect = (PAD, 66.0, 472.0, 34.0);
const STATUS_Y: f32 = 113.0;
const VERSION_Y: f32 = 136.0;
const DATE_Y: f32 = 158.0;
const DIVIDER: Rect = (PAD, 172.0, 472.0, 1.0);
const BODY: Rect = (PAD, 184.0, 472.0, 172.0);
const FOOTER_Y: f32 = 378.0;
const COUNTER_X: f32 = 260.0;
const NEWER_GLYPH_X: f32 = 38.0;
const OLDER_GLYPH_X: f32 = 482.0;
const NEWER_ZONE: Rect = (16.0, 360.0, 110.0, 36.0);
const OLDER_ZONE: Rect = (394.0, 360.0, 110.0, 36.0);
const BADGE_PAD: f32 = 6.0;

const INK: Color = theme::INK;
const MUTED: Color = theme::INK_DIM;
const BODY_INK: Color = Color(0xCC, 0xCC, 0xCC, 0xFF);
const STABLE: Color = Color(0x80, 0xE6, 0xA5, 0xFF);
const PRERELEASE: Color = Color(0xFF, 0xD4, 0x64, 0xFF);
const GREEN: Color = Color(48, 209, 88, 0xFF);
const ON_GREEN: Color = Color(0x10, 0x3D, 0x25, 0xFF);
const ERROR: Color = Color(0xFF, 0x8A, 0x80, 0xFF);
const DIVIDER_INK: Color = theme::HAIRLINE;

/// Type size, line height and ink of a text run, in DIPs.
#[derive(Clone, Copy)]
struct Face {
    size: f32,
    line: f32,
    color: Color,
    centered: bool,
}

const TITLE: Face = Face {
    size: 20.0,
    line: 26.0,
    color: INK,
    centered: false,
};
const SUBTITLE: Face = Face {
    size: 12.0,
    line: 16.0,
    color: MUTED,
    centered: false,
};
const STATUS: Face = Face {
    size: 11.0,
    line: 15.0,
    color: ERROR,
    centered: false,
};
const VERSION: Face = Face {
    size: 20.0,
    line: 26.0,
    color: INK,
    centered: false,
};
const DATE: Face = Face {
    size: 11.0,
    line: 15.0,
    color: MUTED,
    centered: false,
};
const BADGE: Face = Face {
    size: 10.0,
    line: 14.0,
    color: INK,
    centered: false,
};
const BUTTON: Face = Face {
    size: 13.0,
    line: 18.0,
    color: ON_GREEN,
    centered: true,
};
const BODY_TEXT: Face = Face {
    size: 13.0,
    line: 20.0,
    color: BODY_INK,
    centered: false,
};
const CHEVRON: Face = Face {
    size: 18.0,
    line: 22.0,
    color: MUTED,
    centered: true,
};
const COUNTER: Face = Face {
    size: 11.0,
    line: 15.0,
    color: MUTED,
    centered: true,
};

/// What a click or key can act on.
pub(super) enum Zone {
    /// The update button.
    Update,
    /// The newer-release chevron.
    Newer,
    /// The older-release chevron.
    Older,
}

/// The zone under a point given in DIPs from the content area's top-left.
#[must_use]
pub(super) fn zone_at(x: f32, y: f32) -> Option<Zone> {
    if contains(UPDATE_BOX, x, y) {
        Some(Zone::Update)
    } else if contains(NEWER_ZONE, x, y) {
        Some(Zone::Newer)
    } else if contains(OLDER_ZONE, x, y) {
        Some(Zone::Older)
    } else {
        None
    }
}

fn contains(rect: Rect, x: f32, y: f32) -> bool {
    x >= rect.0 && x < rect.0 + rect.2 && y >= rect.1 && y < rect.1 + rect.3
}

/// Everything the page draws, borrowed from its state for one frame.
pub(super) struct Scene<'a> {
    /// Latest update snapshot.
    pub state: &'a UpdateState,
    /// Index of the release shown.
    pub selected: usize,
    /// Body scroll offset in DIPs.
    pub scroll: f32,
    /// Failure of the last update action, if any.
    pub action_error: Option<&'a str>,
    /// Plain-text notes of the selected release.
    pub notes: &'a str,
    /// Whether local-only mode blocks the online changelog.
    pub local_only: bool,
}

/// Draws the page into `area` and returns the largest useful body scroll offset in DIPs.
///
/// # Errors
/// Returns the failing Direct2D / `DirectWrite` call.
pub(super) fn draw(scene: &Scene<'_>, cx: &DrawCx<'_>, area: D2D_RECT_F) -> Result<f32> {
    let c = Canvas::new(cx, area);
    c.left(TITLE, &i18n::tr("changelog.title"), (PAD, TITLE_Y))?;
    c.left(SUBTITLE, &i18n::tr("changelog.subtitle"), (PAD, SUBTITLE_Y))?;
    draw_update(&c, scene)?;
    draw_release_bar(&c, scene)?;
    c.fill(DIVIDER, 0.0, DIVIDER_INK)?;
    match model::body_message(scene.state, scene.selected, scene.local_only) {
        Some(message) => {
            draw_message(&c, &message)?;
            Ok(0.0)
        }
        None => draw_notes(&c, scene.notes, scene.scroll),
    }
}

fn draw_update(c: &Canvas<'_, '_>, scene: &Scene<'_>) -> Result<()> {
    if let Some((label, enabled)) = model::update_button(scene.state) {
        let fill = if enabled { GREEN } else { tint(GREEN, 0x55) };
        c.fill(UPDATE_BOX, UPDATE_BOX.3 / 2.0, fill)?;
        let center = (
            UPDATE_BOX.0 + UPDATE_BOX.2 / 2.0,
            UPDATE_BOX.1 + UPDATE_BOX.3 / 2.0,
        );
        c.center(BUTTON, &label, center)?;
    }
    if let Some(message) = model::status_message(scene.state, scene.action_error) {
        c.left(STATUS, &message, (PAD, STATUS_Y))?;
    }
    Ok(())
}

/// The selected release's version, date and badges, plus the footer navigation.
fn draw_release_bar(c: &Canvas<'_, '_>, scene: &Scene<'_>) -> Result<()> {
    let Some(list) = scene.state.changelog.as_ref() else {
        return Ok(());
    };
    if let Some(entry) = list.entries.get(scene.selected) {
        draw_header(c, entry)?;
    }
    if !list.entries.is_empty() {
        draw_footer(c, scene, list)?;
    }
    Ok(())
}

fn draw_header(c: &Canvas<'_, '_>, entry: &ChangelogEntry) -> Result<()> {
    let ink = if entry.prerelease { PRERELEASE } else { STABLE };
    c.left(
        Face {
            color: ink,
            ..VERSION
        },
        &entry.label,
        (PAD, VERSION_Y),
    )?;
    let badges_x = PAD + c.width(VERSION, &entry.label)? + 10.0;
    draw_badges(c, entry, ink, badges_x)?;
    if let Some(date) = entry.date.as_deref() {
        c.left(DATE, model::short_date(date), (PAD, DATE_Y))?;
    }
    Ok(())
}

fn draw_badges(c: &Canvas<'_, '_>, entry: &ChangelogEntry, ink: Color, start: f32) -> Result<()> {
    let mut x = start;
    for key in model::badges(entry) {
        let text = i18n::tr(key);
        let width = c.width(BADGE, &text)? + 2.0 * BADGE_PAD;
        c.fill((x, VERSION_Y - 8.0, width, 16.0), 8.0, tint(ink, 0x33))?;
        c.center(
            Face {
                color: ink,
                ..BADGE
            },
            &text,
            (x + width / 2.0, VERSION_Y),
        )?;
        x += width + 6.0;
    }
    Ok(())
}

fn draw_footer(c: &Canvas<'_, '_>, scene: &Scene<'_>, list: &ChangelogSnapshot) -> Result<()> {
    let len = list.entries.len();
    let newer = scene.selected > 0;
    let older = scene.selected + 1 < len || list.next_page != 0;
    c.center(faded(CHEVRON, newer), "\u{2039}", (NEWER_GLYPH_X, FOOTER_Y))?;
    c.center(faded(CHEVRON, older), "\u{203A}", (OLDER_GLYPH_X, FOOTER_Y))?;
    let more = if list.next_page != 0 { "+" } else { "" };
    let counter = format!("{}/{len}{more}", scene.selected + 1);
    c.center(COUNTER, &counter, (COUNTER_X, FOOTER_Y))
}

fn faded(face: Face, enabled: bool) -> Face {
    let alpha = if enabled { 0xE6 } else { 0x40 };
    Face {
        color: tint(face.color, alpha),
        ..face
    }
}

/// The notes, wrapped to the body width and scrolled. Returns the scroll limit in DIPs.
fn draw_notes(c: &Canvas<'_, '_>, notes: &str, scroll: f32) -> Result<f32> {
    let wrapped = text::wrap(c.cx, &c.label(BODY_TEXT, notes), c.px(BODY.2))?;
    let (x, y) = c.at((BODY.0, BODY.1));
    text::paint(c.cx, &wrapped, c.rect(BODY), (x, y - c.px(scroll)))?;
    Ok((c.dip(wrapped.height) - BODY.3).max(0.0))
}

/// A centered message in the body region, vertically centered when it is short.
fn draw_message(c: &Canvas<'_, '_>, message: &str) -> Result<()> {
    let face = Face {
        centered: true,
        color: MUTED,
        ..BODY_TEXT
    };
    let wrapped = text::wrap(c.cx, &c.label(face, message), c.px(BODY.2))?;
    let top = BODY.1 + (BODY.3 - c.dip(wrapped.height)) / 2.0;
    text::paint(c.cx, &wrapped, c.rect(BODY), c.at((BODY.0, top)))
}

fn tint(color: Color, alpha: u8) -> Color {
    Color(color.0, color.1, color.2, alpha)
}

/// Drawing in DIPs relative to the content area, scaled to the monitor.
struct Canvas<'a, 'b> {
    cx: &'a DrawCx<'b>,
    origin: (f32, f32),
    scale: f32,
}

impl<'a, 'b> Canvas<'a, 'b> {
    fn new(cx: &'a DrawCx<'b>, area: D2D_RECT_F) -> Self {
        Self {
            cx,
            origin: (area.left, area.top),
            scale: cx.scale,
        }
    }

    fn px(&self, dip: f32) -> f32 {
        dip * self.scale
    }

    fn dip(&self, px: f32) -> f32 {
        px / self.scale
    }

    fn at(&self, point: (f32, f32)) -> (f32, f32) {
        (
            self.origin.0 + self.px(point.0),
            self.origin.1 + self.px(point.1),
        )
    }

    fn rect(&self, rect: Rect) -> D2D_RECT_F {
        let (left, top) = self.at((rect.0, rect.1));
        D2D_RECT_F {
            left,
            top,
            right: left + self.px(rect.2),
            bottom: top + self.px(rect.3),
        }
    }

    fn label<'t>(&self, face: Face, text: &'t str) -> FitText<'t> {
        FitText {
            text,
            size: self.px(face.size),
            line_height: self.px(face.line),
            weight: Weight::Bold,
            color: face.color,
            centered: face.centered,
        }
    }

    /// Width of one line of `text` in DIPs.
    fn width(&self, face: Face, text: &str) -> Result<f32> {
        text::measure(self.cx, &self.label(face, text)).map(|(width, _)| self.dip(width))
    }

    fn fill(&self, rect: Rect, radius: f32, color: Color) -> Result<()> {
        let (left, top) = self.at((rect.0, rect.1));
        self.cx.rounded_rect(
            (left, top, self.px(rect.2), self.px(rect.3)),
            self.px(radius),
            color,
        )
    }

    fn left(&self, face: Face, text: &str, at: (f32, f32)) -> Result<()> {
        self.cx
            .text_anchored(&self.label(face, text), self.at(at), Anchor::Left)
    }

    fn center(&self, face: Face, text: &str, at: (f32, f32)) -> Result<()> {
        self.cx
            .text_anchored(&self.label(face, text), self.at(at), Anchor::Center)
    }
}
