//! Draws the settings window frame (sidebar, title, scrolled content, scrollbar, footer) and records
//! the clickable and focusable regions of what it drew into the [`Ui`], so input matches the picture.
//! Rows and controls are drawn by [`super::rows`]; dropdowns, banners and dialogs by
//! [`super::overlay`].

use std::sync::LazyLock;

use vnotch_core::settings::model::NotchSettings;
use windows::Win32::Graphics::Direct2D::D2D1_INTERPOLATION_MODE_LINEAR;
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_COLOR_F};
use windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT;
use super::has_tr;
use windows::Win32::Graphics::DirectWrite::IDWriteTextLayout;
use windows::core::Result;

use super::pages::PAGES;
use crate::clipboard_bitmaps::{Bgra, rounded_square_jpeg_bgra, upload};
use super::schema::{Control, Num, Row, Store, Tone};
use super::text::{self, Style};
use super::ui::{Footer, Hit, Rect, Target, Ui};
use super::{edit, overlay, rows, value};
use crate::draw::{Color, DrawCx, Stroke, TextStyle};
use crate::gfx::Painter;
use crate::i18n;
use crate::theme;

/// Window client size in DIPs; the settings window is not resizable.
pub const WINDOW_SIZE: (f32, f32) = (880.0, 720.0);

pub(super) const SIDEBAR_W: f32 = 216.0;
pub(super) const CONTENT_X: f32 = SIDEBAR_W + 24.0;
pub(super) const CONTENT_W: f32 = WINDOW_SIZE.0 - CONTENT_X - 22.0;
pub(super) const VIEW_TOP: f32 = 88.0;
pub(super) const FOOTER_H: f32 = 72.0;
pub(super) const VIEW_BOTTOM: f32 = WINDOW_SIZE.1 - FOOTER_H - 4.0;
const NAV_TOP: f32 = 112.0;
const NAV_PITCH: f32 = 36.0;
/// Extra space above the first page of each sidebar group; a hairline divider sits in the middle of it.
const NAV_GROUP_GAP: f32 = 12.0;
/// The pages that open a sidebar group, by their ids in [`PAGES`].
const NAV_GROUP_STARTS: [&str; 2] = ["behavior", "updates"];
/// Top of sidebar page `i` (and of the Quit row at `PAGES.len()`), with the group gaps above it.
fn nav_top(i: usize) -> f32 {
    let groups = PAGES
        .iter()
        .take(i + 1)
        .filter(|p| NAV_GROUP_STARTS.contains(&p.id))
        .count();
    NAV_TOP + i as f32 * NAV_PITCH + groups as f32 * NAV_GROUP_GAP
}
/// The red Quit row: its label and icon, and the wash under the pointer.
const QUIT_INK: Color = theme::DANGER;
const QUIT_WASH: Color = Color(0xFF, 0x5A, 0x52, 0x1E);
/// The power icon of the Quit row, a stroked SVG path.
const QUIT_ICON: &str = "M12,3 V11 M7.5,6.3 A7.5,7.5 0 1,0 16.5,6.3";

/// Distance between the tops of two list items (navigation tabs, ordered lists), in DIPs.
pub const LIST_PITCH: f32 = 46.0;

pub(super) const BG: Color = Color(0x0B, 0x0B, 0x0D, 255);
pub(super) const SIDEBAR: Color = BG;
pub(super) const CARD: Color = Color(0x14, 0x14, 0x17, 255);
pub(super) const CARD_HOVER: Color = Color(0x1A, 0x1A, 0x1E, 255);
pub(super) const BORDER: Color = Color(0x26, 0x26, 0x2B, 255);
pub(super) const FIELD: Color = Color(0x1C, 0x1C, 0x20, 255);
pub(super) const FIELD_HOVER: Color = Color(0x26, 0x26, 0x2B, 255);
pub(super) const FIELD_PRESSED: Color = Color(0x16, 0x16, 0x19, 255);
/// Outline of inputs, dropdowns and toggles sitting on a card.
pub(super) const FIELD_EDGE: Color = Color(0x33, 0x33, 0x33, 255);
/// Outline of an outlined button under the pointer.
pub(super) const EDGE_HOVER: Color = Color(0x5C, 0x5C, 0x5C, 255);
pub(super) const TRACK: Color = Color(0x2A, 0x2A, 0x2A, 255);
pub(super) const INK: Color = Color(0xF5, 0xF5, 0xF5, 255);
pub(super) const MUTED: Color = Color(0xA3, 0xA3, 0xA3, 255);
pub(super) const ON_ACCENT: Color = Color(0x0A, 0x0A, 0x0A, 255);
pub(super) const NAV_HOVER: Color = Color(255, 255, 255, 0x1A);
pub(super) const SCROLL_THUMB: Color = Color(255, 255, 255, 0x33);
/// Corner radius of cards and of the tiles, fields and list items inside them.
pub(super) const RADIUS: f32 = 14.0;
pub(super) const SUCCESS: Color = Color(74, 222, 128, 255);
pub(super) const WARNING: Color = Color(234, 179, 8, 255);
pub(super) const ERROR: Color = Color(239, 68, 68, 255);
pub(super) const DANGER: Color = Color(220, 60, 60, 255);

/// Colour of a status tone.
#[must_use]
pub(super) const fn tone_color(tone: Tone) -> Color {
    match tone {
        Tone::Muted => MUTED,
        Tone::Success => SUCCESS,
        Tone::Warning => WARNING,
        Tone::Error => ERROR,
    }
}

/// What the drawing helpers share for one frame.
pub(super) struct Canvas<'a> {
    /// Direct2D context.
    pub cx: DrawCx<'a>,
    /// Accent fill (C# `AccentBrush`).
    pub accent: Color,
    /// Accent hover fill (C# `AccentBrushStrong`).
    pub accent_strong: Color,
    /// DIP-to-pixel factor.
    pub scale: f32,
}

#[allow(
    clippy::too_many_arguments,
    reason = "self plus four small drawing parameters, read like the C# draw calls"
)]
impl Canvas<'_> {
    /// The same canvas with ink scaled by `factor` (disabled rows).
    pub fn faded(&self, factor: f32) -> Canvas<'_> {
        Canvas {
            cx: self.cx.faded(factor),
            accent: self.accent,
            accent_strong: self.accent_strong,
            scale: self.scale,
        }
    }

    /// Lays `text` out in `style`.
    pub fn lay(&self, text: &str, style: Style) -> Result<IDWriteTextLayout> {
        text::layout(&self.cx, text, style)
    }

    /// Height of a laid-out block in DIPs.
    pub fn height(&self, layout: &IDWriteTextLayout) -> Result<f32> {
        text::height(layout, self.scale)
    }

    /// Draws a laid-out block at `origin` (DIPs).
    pub fn draw_text(
        &self,
        layout: &IDWriteTextLayout,
        origin: (f32, f32),
        color: Color,
    ) -> Result<()> {
        text::draw(&self.cx, layout, origin, color)
    }

    /// Lays out and draws `text`, returning its height.
    pub fn text(&self, text: &str, style: Style, origin: (f32, f32), color: Color) -> Result<f32> {
        let layout = self.lay(text, style)?;
        self.draw_text(&layout, origin, color)?;
        self.height(&layout)
    }

    /// Fills `r` with rounded corners.
    pub fn fill(&self, r: Rect, radius: f32, color: Color) -> Result<()> {
        let s = self.scale;
        self.cx
            .rounded_rect((r.x * s, r.y * s, r.w * s, r.h * s), radius * s, color)
    }

    /// Strokes the outline of `r` with `width` pixels.
    pub fn outline(&self, r: Rect, radius: f32, color: Color, width: f32) -> Result<()> {
        let s = self.scale;
        let brush = self.cx.brush(color)?;
        let inset = width / 2.0;
        let shape = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: r.x * s + inset,
                top: r.y * s + inset,
                right: (r.x + r.w) * s - inset,
                bottom: (r.y + r.h) * s - inset,
            },
            radiusX: radius * s,
            radiusY: radius * s,
        };
        // SAFETY: drawing between BeginDraw and EndDraw; the brush and stroke style outlive the call.
        unsafe {
            self.cx
                .dc
                .DrawRoundedRectangle(&raw const shape, &brush, width, self.cx.round);
        }
        Ok(())
    }

    /// Draws the keyboard focus ring around `r`.
    pub fn focus_ring(&self, r: Rect, radius: f32) -> Result<()> {
        let ring = Rect {
            x: r.x - 3.0,
            y: r.y - 3.0,
            w: r.w + 6.0,
            h: r.h + 6.0,
        };
        self.outline(ring, radius + 3.0, self.accent_strong, 2.0 * self.scale)
    }

    /// Fills a circle.
    pub fn disc(&self, center: (f32, f32), radius: f32, color: Color) -> Result<()> {
        let s = self.scale;
        self.cx
            .circle((center.0 * s, center.1 * s), radius * s, color)
    }

    /// Strokes a line `width` DIPs wide.
    pub fn line(&self, from: (f32, f32), to: (f32, f32), color: Color, width: f32) -> Result<()> {
        let s = self.scale;
        self.cx.line(
            (from.0 * s, from.1 * s),
            (to.0 * s, to.1 * s),
            Stroke {
                width: width * s,
                color,
            },
        )
    }

    /// Draws one Segoe Fluent icon glyph of `size` DIPs centred on `center`.
    pub fn glyph(&self, glyph: char, center: (f32, f32), size: f32, color: Color) -> Result<()> {
        let s = self.scale;
        self.cx.glyph(
            glyph,
            (center.0 * s, center.1 * s),
            TextStyle {
                size: size * s,
                color,
            },
        )
    }

    /// Runs `f` with drawing clipped to `r`.
    pub fn clipped(&self, r: Rect, f: impl FnOnce() -> Result<()>) -> Result<()> {
        let s = self.scale;
        let clip = D2D_RECT_F {
            left: r.x * s,
            top: r.y * s,
            right: (r.x + r.w) * s,
            bottom: (r.y + r.h) * s,
        };
        self.cx.clipped(clip, f)
    }
}

/// Records a clickable region of the scrolled content (only where it is visible).
pub(super) fn push_content_hit(ui: &mut Ui, rect: Rect, target: Target) {
    if rect.y + rect.h > VIEW_TOP && rect.y < VIEW_BOTTOM {
        ui.hits.push(Hit { rect, target });
    }
}

/// Records a clickable, keyboard-focusable region, and draws the focus ring when it has focus.
pub(super) fn focusable(c: &Canvas<'_>, ui: &mut Ui, hit: Hit, radius: f32) -> Result<()> {
    ui.focusables.push(hit.target);
    ui.focus_rects.push(hit.rect);
    let in_view = hit.rect.y + hit.rect.h > VIEW_TOP && hit.rect.y < VIEW_BOTTOM;
    let fixed = !matches!(hit.target, Target::Control(..));
    if fixed || in_view {
        ui.hits.push(hit);
    }
    if ui.focus_visible && ui.key_focus == Some(hit.target) {
        c.focus_ring(hit.rect, radius)?;
    }
    Ok(())
}

/// Accent colours of `id` (C# `AccentTheme.GetSwatch`).
#[must_use]
pub(super) fn accent(id: &str) -> (Color, Color) {
    let i = edit::accent_index(id);
    let (r, g, b) = edit::ACCENTS[i].1;
    let (sr, sg, sb) = edit::ACCENTS_STRONG[i];
    (Color(r, g, b, 255), Color(sr, sg, sb, 255))
}

/// Paints the whole window for `ui` into `painter`'s back buffer at `scale` pixels per DIP.
///
/// # Errors
/// Returns the first failing Direct2D or `DirectWrite` call.
pub fn paint(painter: &Painter, ui: &mut Ui, scale: f32) -> Result<()> {
    let (accent, accent_strong) = accent(&ui.draft.accent_color);
    let c = Canvas {
        cx: painter.cx(scale),
        accent,
        accent_strong,
        scale,
    };
    clear(painter);
    ui.hits.clear();
    ui.focusables.clear();
    ui.focus_rects.clear();
    let mut scratch = ui.draft.clone();
    sidebar(&c, ui)?;
    title(&c, ui)?;
    let anchor = content(&c, ui, &mut scratch)?;
    reveal_focus(ui);
    scrollbar(&c, ui)?;
    overlay::banners(&c, ui)?;
    footer(&c, ui)?;
    if let Some(anchor) = anchor {
        overlay::dropdown(&c, ui, anchor)?;
    }
    overlay::tooltip(&c, ui)?;
    overlay::dialog(&c, ui)
}

fn clear(painter: &Painter) {
    let clear = D2D1_COLOR_F {
        r: f32::from(BG.0) / 255.0,
        g: f32::from(BG.1) / 255.0,
        b: f32::from(BG.2) / 255.0,
        a: 1.0,
    };
    // SAFETY: the context is inside BeginDraw/EndDraw (`Gfx::present` or the snapshot renderer).
    unsafe { painter.context().Clear(Some(&raw const clear)) };
}

// ---- sidebar ------------------------------------------------------------------------------------

fn sidebar(c: &Canvas<'_>, ui: &mut Ui) -> Result<()> {
    c.fill(
        Rect {
            x: 0.0,
            y: 0.0,
            w: SIDEBAR_W,
            h: WINDOW_SIZE.1,
        },
        0.0,
        SIDEBAR,
    )?;
    c.line((SIDEBAR_W, 0.0), (SIDEBAR_W, WINDOW_SIZE.1), BORDER, 1.0)?;
    brand(c)?;
    search_box(c, ui)?;
    let dots = customized_pages(&mut ui.draft);
    for (i, page) in PAGES.iter().enumerate() {
        if i > 0 && NAV_GROUP_STARTS.contains(&page.id) {
            let y = nav_top(i) - NAV_GROUP_GAP / 2.0;
            c.line((14.0, y), (SIDEBAR_W - 14.0, y), BORDER, 1.0)?;
        }
        nav_item(c, ui, i, dots[i])?;
    }
    quit_row(c, ui)
}

/// Per sidebar page: whether one of its rows holds a value other than the default, which the sidebar marks with a dot.
pub(super) fn customized_pages(draft: &mut NotchSettings) -> Vec<bool> {
    let mut defaults = NotchSettings::default();
    PAGES
        .iter()
        .map(|page| {
            page.rows
                .iter()
                .any(|row| row_customized(row, draft, &mut defaults))
        })
        .collect()
}

/// Whether a row's stored value differs from the default. Only rows that edit one plain field can tell.
fn row_customized(row: &Row, draft: &mut NotchSettings, defaults: &mut NotchSettings) -> bool {
    match row.control {
        Control::Toggle { field, .. } | Control::Radio(field, _, _) => {
            *field(draft) != *field(defaults)
        }
        Control::Slider(Num::Int(field), _) | Control::Choice(Store::Int(field), _) => {
            *field(draft) != *field(defaults)
        }
        Control::Slider(Num::Float(field), _) => {
            (*field(draft) - *field(defaults)).abs() > f64::EPSILON
        }
        Control::Choice(Store::Str(field), _) | Control::Text(field, _) => {
            *field(draft) != *field(defaults)
        }
        _ => false,
    }
}

/// The red Quit row under the pages, which closes the app (C# sidebar Quit).
fn quit_row(c: &Canvas<'_>, ui: &mut Ui) -> Result<()> {
    let r = Rect {
        x: 10.0,
        y: nav_top(PAGES.len()) + 8.0,
        w: SIDEBAR_W - 20.0,
        h: 32.0,
    };
    if ui.hover == Some(Target::Quit) {
        c.fill(r, 16.0, QUIT_WASH)?;
    }
    let s = c.scale;
    c.cx.icon_stroke(
        QUIT_ICON,
        ((r.x + 14.0) * s, (r.y + 8.0) * s, 16.0 * s, 16.0 * s),
        (1.4 * s, QUIT_INK),
    )?;
    c.text(
        &i18n::tr("settings.quit"),
        Style::strong(13.0).within(r.w - 42.0),
        (r.x + 38.0, r.y + 7.0),
        QUIT_INK,
    )?;
    focusable(
        c,
        ui,
        Hit {
            rect: r,
            target: Target::Quit,
        },
        16.0,
    )
}

/// The small dot that marks a sidebar page whose settings differ from the defaults.
fn page_dot(c: &Canvas<'_>, r: Rect, color: Color) -> Result<()> {
    c.disc((r.x + r.w - 12.0, r.y + r.h / 2.0), 3.0, color)
}

/// An outlined square tile behind a heading or the brand mark.
fn tile_frame(c: &Canvas<'_>, r: Rect) -> Result<()> {
    c.fill(r, 10.0, CARD)?;
    c.outline(r, 10.0, BORDER, c.scale)
}

/// The original V-Notch logo (`Services/icons/logo.png`, a JPEG), decoded once at 136 px with
/// rounded corners to fill the brand tile.
static LOGO: LazyLock<Option<Bgra>> = LazyLock::new(|| {
    rounded_square_jpeg_bgra(
        include_bytes!("../../../../../Services/icons/logo.png"),
        136,
        36.0,
    )
});

/// Draws the logo bitmap filling `tile` (inset 1 DIP to keep the tile outline visible).
fn mark(c: &Canvas<'_>, tile: Rect) -> Result<()> {
    let Some(logo) = LOGO.as_ref() else {
        return Ok(());
    };
    let bitmap = upload(c.cx.dc, logo)?;
    let s = c.scale;
    let dest = D2D_RECT_F {
        left: (tile.x + 1.0) * s,
        top: (tile.y + 1.0) * s,
        right: (tile.x + tile.w - 1.0) * s,
        bottom: (tile.y + tile.h - 1.0) * s,
    };
    // SAFETY: drawn between BeginDraw and EndDraw on the live context; `dest` lives for the call.
    unsafe {
        c.cx.dc.DrawBitmap(
            &bitmap,
            Some(&raw const dest),
            1.0,
            D2D1_INTERPOLATION_MODE_LINEAR,
            None,
            None,
        );
    }
    Ok(())
}

/// The app mark, name and build version at the top of the sidebar.
fn brand(c: &Canvas<'_>) -> Result<()> {
    let tile = Rect {
        x: 18.0,
        y: 18.0,
        w: 34.0,
        h: 34.0,
    };
    tile_frame(c, tile)?;
    mark(c, tile)?;
    c.text(
        vnotch_core::branding::DISPLAY_NAME,
        Style::title(15.0),
        (tile.x + 46.0, 17.0),
        INK,
    )?;
    let build = super::tr_fmt("settings.buildVersion", &[env!("VNOTCH_APP_VERSION")]);
    c.text(
        &build,
        Style::body(11.0).mono(),
        (tile.x + 46.0, 37.0),
        MUTED,
    )?;
    Ok(())
}

/// Outline icon of sidebar page `i`: a stroked SVG path, fitted to the 16-DIP slot.
fn nav_icon(i: usize) -> &'static str {
    match PAGES.get(i).map_or("", |p| p.id) {
        "appearance" => {
            "M12,8 A4,4 0 1,0 12,16 A4,4 0 1,0 12,8 Z M12,2 V5 M12,19 V22 M2,12 H5 M19,12 H22 M4.9,4.9 L7,7 M17,17 L19.1,19.1 M4.9,19.1 L7,17 M17,7 L19.1,4.9"
        }
        "behavior" => "M3,6 H21 M3,12 H21 M3,18 H21 M8,3.5 V8.5 M16,9.5 V14.5 M10,15.5 V20.5",
        "devices" => "M3,4 H21 V16 H3 Z M8,20 H16 M12,16 V20",
        "system" => {
            "M7,7 H17 V17 H7 Z M10,3 V7 M14,3 V7 M10,17 V21 M14,17 V21 M3,10 H7 M3,14 H7 M17,10 H21 M17,14 H21"
        }
        "privacy" => "M12,3 L19,6 V11 C19,16 16,19.5 12,21 C8,19.5 5,16 5,11 V6 Z",
        "aiusage" => "M12,3 L13.8,9.2 L20,11 L13.8,12.8 L12,19 L10.2,12.8 L4,11 L10.2,9.2 Z",
        "translation" => {
            "M3,5 H13 M8,3 V5 M5,5 C6,9 9,12 13,13 M11,5 C10,9 7,12 3,13 M14,21 L18,11 L22,21 M15.5,17 H20.5"
        }
        "filetray" => "M3,13 L6,5 H18 L21,13 V19 H3 Z M3,13 H8 L9.5,15.5 H14.5 L16,13 H21",
        "advanced" => "M4,7 L9,12 L4,17 M12,17 H20",
        "performance" => "M3.5,16 A8.5,8.5 0 1,1 20.5,16 M12,16 L15.5,10.5",
        "updates" => {
            "M4,12 A8,8 0 0,1 18.3,6.3 M20,12 A8,8 0 0,1 5.7,17.7 M18.3,2.5 V6.3 H14.5 M5.7,21.5 V17.7 H9.5"
        }
        _ => "M3,3 H21 V21 H3 Z",
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "straight-line drawing of one widget, split only by rustfmt wrapping"
)]
fn search_box(c: &Canvas<'_>, ui: &mut Ui) -> Result<()> {
    let r = Rect {
        x: 14.0,
        y: 66.0,
        w: SIDEBAR_W - 28.0,
        h: 32.0,
    };
    let pill = r.h / 2.0;
    let focused = ui.focus == super::ui::Focus::Search;
    let hovered = ui.hover == Some(Target::Search);
    c.fill(r, pill, if hovered { FIELD_HOVER } else { FIELD })?;
    let edge = if focused { c.accent } else { FIELD_EDGE };
    c.outline(r, pill, edge, 1.0 * c.scale)?;
    c.glyph('\u{E721}', (r.x + 16.0, r.y + r.h / 2.0), 12.0, MUTED)?;
    let origin = (r.x + 30.0, r.y + (r.h - 17.0) / 2.0);
    if ui.query.is_empty() && !focused {
        let placeholder = i18n::tr("settings.searchPlaceholder");
        c.text(&placeholder, Style::body(13.0).mono(), origin, MUTED)?;
    } else {
        rows::edit_text(
            c,
            &ui.query,
            focused,
            (origin, r.w - 58.0, Style::body(13.0).mono()),
        )?;
    }
    focusable(
        c,
        ui,
        Hit {
            rect: r,
            target: Target::Search,
        },
        pill,
    )?;
    if !ui.query.is_empty() {
        let clear = Rect {
            x: r.x + r.w - 26.0,
            y: r.y + 4.0,
            w: 22.0,
            h: 24.0,
        };
        c.glyph('\u{E711}', (clear.x + 11.0, clear.y + 12.0), 10.0, MUTED)?;
        // The 22x24 glyph box sits in a 34x32 target, keeping the hit area at the 32 DIP minimum.
        ui.hits.push(Hit {
            rect: Rect {
                x: r.x + r.w - 34.0,
                y: r.y,
                w: 34.0,
                h: r.h,
            },
            target: Target::SearchClear,
        });
    }
    Ok(())
}

#[allow(
    clippy::too_many_lines,
    reason = "straight-line drawing of one widget, split only by rustfmt wrapping"
)]
fn nav_item(c: &Canvas<'_>, ui: &mut Ui, i: usize, dot: bool) -> Result<()> {
    let r = Rect {
        x: 10.0,
        y: nav_top(i),
        w: SIDEBAR_W - 20.0,
        h: 32.0,
    };
    let active = i == ui.page && !ui.searching();
    if active {
        c.fill(r, 16.0, c.accent)?;
    } else if ui.hover == Some(Target::Nav(i)) {
        c.fill(r, 16.0, NAV_HOVER)?;
    }
    let ink = if active {
        ON_ACCENT
    } else if ui.hover == Some(Target::Nav(i)) {
        INK
    } else {
        MUTED
    };
    let s = c.scale;
    c.cx.icon_stroke(
        nav_icon(i),
        ((r.x + 14.0) * s, (r.y + 8.0) * s, 16.0 * s, 16.0 * s),
        (1.4 * s, ink),
    )?;
    let label = i18n::tr(PAGES[i].label);
    c.text(
        &label,
        Style::strong(13.0).within(r.w - 42.0),
        (r.x + 38.0, r.y + 7.0),
        ink,
    )?;
    if dot {
        page_dot(c, r, if active { ON_ACCENT } else { c.accent })?;
    }
    focusable(
        c,
        ui,
        Hit {
            rect: r,
            target: Target::Nav(i),
        },
        16.0,
    )
}

/// The page heading (the page's name), a muted subtitle or the footer notice under it, and the
/// unsaved-changes marker on the right.
fn title(c: &Canvas<'_>, ui: &Ui) -> Result<()> {
    let heading = if ui.searching() {
        i18n::tr("settings.searching")
    } else {
        i18n::tr(PAGES[ui.page].label)
    };
    c.text(
        &heading,
        Style::title(22.0).within(CONTENT_W - 150.0),
        (CONTENT_X + 4.0, 20.0),
        INK,
    )?;
    let sub = match ui.notice(super::ui::FOOTER_ENTRY).cloned() {
        Some(n) => Some((n.text, tone_color(n.tone))),
        None => has_tr("settings.header.subtitle")
            .then(|| (i18n::tr("settings.header.subtitle"), MUTED)),
    };
    if let Some((text, color)) = sub {
        c.text(
            &text,
            Style::body(12.0).within(CONTENT_W - 150.0).ellipsis(),
            (CONTENT_X + 4.0, 54.0),
            color,
        )?;
    }
    if ui.dirty() {
        let state = c.lay(&i18n::tr("settings.unsaved"), Style::strong(12.0))?;
        let w = text::width(&state, c.scale)?;
        let x = CONTENT_X + CONTENT_W - w;
        c.disc((x - 10.0, 34.0), 3.5, WARNING)?;
        c.draw_text(&state, (x, 26.0), WARNING)?;
    }
    Ok(())
}

// ---- content ------------------------------------------------------------------------------------

/// Extends the card group under way with `card` (a row's card, if it has one) and outlines the group once `last` closes it.
fn frame_card(
    c: &Canvas<'_>,
    group: &mut Option<Rect>,
    card: Option<Rect>,
    last: bool,
) -> Result<()> {
    if let Some(card) = card {
        *group = Some(match *group {
            Some(g) => Rect {
                h: card.y + card.h - g.y,
                ..g
            },
            None => card,
        });
    }
    if last && let Some(g) = group.take() {
        c.outline(g, RADIUS, BORDER, c.scale)?;
    }
    Ok(())
}

/// Draws the rows of the current view; returns the rectangle of the open dropdown's box.
fn content(c: &Canvas<'_>, ui: &mut Ui, scratch: &mut NotchSettings) -> Result<Option<Rect>> {
    let view = Rect {
        x: CONTENT_X - 6.0,
        y: VIEW_TOP,
        w: CONTENT_W + 12.0,
        h: VIEW_BOTTOM - VIEW_TOP,
    };
    let start = VIEW_TOP - ui.scroll;
    let mut y = start;
    let mut anchor = None;
    let entries = ui.entries();
    c.clipped(view, || -> Result<()> {
        if entries.is_empty() && ui.searching() {
            y += rows::empty_search(c, ui, y)?;
        }
        // Rows of one card share a frame, drawn after the last row so it sits over their fills.
        let mut group: Option<Rect> = None;
        // Runs of two or more toggle/slider rows flow into two columns, each row going under the
        // shorter column; every other row spans the content width.
        const GUTTER: f32 = 12.0;
        let col_w = (CONTENT_W - GUTTER) / 2.0;
        let mut cols: Option<[f32; 2]> = None;
        for (i, &entry) in entries.iter().enumerate() {
            let paired = rows::pairable(entry)
                && (cols.is_some() || entries.get(i + 1).is_some_and(|e| rows::pairable(*e)));
            if paired {
                let ys = cols.get_or_insert([y, y]);
                let k = usize::from(ys[1] < ys[0]);
                let top = ys[k];
                ui.lane = Some((CONTENT_X + k as f32 * (col_w + GUTTER), col_w));
                let edges = rows::edges(ui, &entries, i);
                let drawn = rows::row(c, ui, scratch, (entry, top, edges));
                ui.lane = None;
                let drawn = drawn?;
                ys[k] += drawn.height;
                if drawn.anchor.is_some() {
                    anchor = drawn.anchor;
                }
                frame_card(c, &mut group, drawn.card, true)?;
                continue;
            }
            if let Some(ys) = cols.take() {
                y = ys[0].max(ys[1]);
            }
            let edges = rows::edges(ui, &entries, i);
            let drawn = rows::row(c, ui, scratch, (entry, y, edges))?;
            if drawn.anchor.is_some() {
                anchor = drawn.anchor;
            }
            frame_card(c, &mut group, drawn.card, edges.last)?;
            y += drawn.height;
        }
        if let Some(ys) = cols {
            y = ys[0].max(ys[1]);
        }
        Ok(())
    })?;
    ui.content_h = y - start + 12.0;
    ui.viewport_h = VIEW_BOTTOM - VIEW_TOP;
    ui.scroll = ui.scroll.clamp(0.0, ui.max_scroll());
    Ok(anchor)
}

/// Scrolls the keyboard-focused control into view after Tab navigation (next paint shows it).
fn reveal_focus(ui: &mut Ui) {
    if !ui.reveal {
        return;
    }
    ui.reveal = false;
    let Some(target) = ui.key_focus else {
        return;
    };
    let Some(i) = ui.focusables.iter().position(|t| *t == target) else {
        return;
    };
    let r = ui.focus_rects[i];
    if !matches!(target, Target::Control(..)) {
        return;
    }
    let before = ui.scroll;
    if r.y < VIEW_TOP + 8.0 {
        ui.scroll -= VIEW_TOP + 8.0 - r.y;
    } else if r.y + r.h > VIEW_BOTTOM - 8.0 {
        ui.scroll += r.y + r.h - (VIEW_BOTTOM - 8.0);
    }
    ui.scroll = ui.scroll.clamp(0.0, ui.max_scroll());
    ui.repaint = (ui.scroll - before).abs() > f32::EPSILON;
}

fn scrollbar(c: &Canvas<'_>, ui: &mut Ui) -> Result<()> {
    if ui.content_h <= ui.viewport_h {
        return Ok(());
    }
    let thumb = scroll_thumb(ui);
    let active = ui.hover == Some(Target::Thumb)
        || ui
            .drag
            .is_some_and(|d| matches!(d, super::ui::Drag::Thumb { .. }));
    let bar = Rect {
        x: thumb.x + if active { 1.0 } else { 3.0 },
        w: if active { 6.0 } else { 3.0 },
        ..thumb
    };
    c.fill(bar, bar.w / 2.0, SCROLL_THUMB)?;
    ui.hits.push(Hit {
        rect: Rect {
            x: thumb.x - 6.0,
            w: thumb.w + 12.0,
            ..thumb
        },
        target: Target::Thumb,
    });
    Ok(())
}

fn scroll_thumb(ui: &Ui) -> Rect {
    let view_h = ui.viewport_h;
    let thumb_h = (view_h * view_h / ui.content_h).max(28.0);
    let travel = view_h - thumb_h;
    let t = if ui.max_scroll() > 0.0 {
        ui.scroll / ui.max_scroll()
    } else {
        0.0
    };
    Rect {
        x: WINDOW_SIZE.0 - 12.0,
        y: VIEW_TOP + travel * t,
        w: 8.0,
        h: thumb_h,
    }
}

// ---- footer -------------------------------------------------------------------------------------

fn footer(c: &Canvas<'_>, ui: &mut Ui) -> Result<()> {
    let top = WINDOW_SIZE.1 - FOOTER_H;
    c.fill(
        Rect {
            x: SIDEBAR_W,
            y: top,
            w: WINDOW_SIZE.0 - SIDEBAR_W,
            h: FOOTER_H,
        },
        0.0,
        BG,
    )?;
    c.line((SIDEBAR_W, top), (WINDOW_SIZE.0, top), BORDER, 1.0)?;
    // Three equal-width buttons across the content column; Save is the filled one.
    let gap = 10.0;
    let w = (CONTENT_W - 2.0 * gap) / 3.0;
    let slot = |i: f32| Rect {
        x: CONTENT_X + i * (w + gap),
        y: top + 16.0,
        w,
        h: 40.0,
    };
    // Apply is inert while the edits equal the saved settings; Save also closes, so it stays live.
    let dirty = ui.dirty();
    rows::push_button(
        c,
        ui,
        (slot(0.0), Target::Footer(Footer::Reset)),
        (rows::Look::Outline, true),
    )?;
    rows::push_button(
        c,
        ui,
        (slot(1.0), Target::Footer(Footer::Apply)),
        (rows::Look::Outline, dirty),
    )?;
    rows::push_button(
        c,
        ui,
        (slot(2.0), Target::Footer(Footer::Save)),
        (rows::Look::Primary, true),
    )
}

// ---- shared list helpers (navigation tabs, presets) ---------------------------------------------

/// The full navigation tab order (C# `ResolveFullNavTabOrder` over the supported tabs).
#[must_use]
pub fn nav_tab_order(s: &NotchSettings) -> Vec<String> {
    vnotch_core::platform::nav_tabs::resolve_full_nav_tab_order(
        Some(&s.nav_tab_order),
        Some(&vnotch_core::platform::nav_tabs::NAV_TAB_KEYS),
    )
    .into_iter()
    .filter(|t| NAV_TABS.iter().any(|(k, _)| k.eq_ignore_ascii_case(t)))
    .collect()
}

/// Whether tab `token` shows in the notch (Media always; Camera follows `HideCamera`).
#[must_use]
pub fn nav_tab_visible(s: &NotchSettings, token: &str) -> bool {
    if token.eq_ignore_ascii_case("Media") {
        return true;
    }
    if token.eq_ignore_ascii_case("Camera") {
        return !s.hide_camera;
    }
    if token.eq_ignore_ascii_case("Controls") && !s.module_controls {
        return false;
    }
    value::csv_has_token(&s.visible_nav_tabs, token)
}

/// Supported navigation tabs and the i18n keys of their names (C# `GetNavTabDefinitions`).
pub(super) const NAV_TABS: [(&str, &str); 8] = [
    ("Media", "nav.media"),
    ("Secondary", "nav.clipboard"),
    ("Timer", "nav.timer"),
    ("AudioMixer", "nav.audio"),
    ("Camera", "nav.camera"),
    ("AiUsage", "nav.aiUsage"),
    ("Controls", "nav.controls"),
    ("Battery", "nav.battery"),
];

/// Selection ids of the preset list rows: the user backup first when one exists, then the presets.
#[must_use]
pub fn preset_ids(has_backup: bool) -> Vec<i32> {
    let mut ids = Vec::with_capacity(5);
    if has_backup {
        ids.push(-2);
    }
    ids.extend(0..4);
    ids
}

/// The slider track inside the hit rectangle `control` recorded for a slider.
#[must_use]
pub fn track_of(control: Rect) -> Rect {
    rows::track_in_hit(control)
}
