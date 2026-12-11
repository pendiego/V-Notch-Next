//! Drawing of the Audio page's parts, with the colours and sizes of the C# `AudioMixerView`: section
//! headers, volume rows, device pills, the device menu, the loading badge, the scrollbar and the
//! scroll viewport's edge fades. Positions are page DIPs; the page decides where each part goes.

#[cfg(not(windows))]
use crate::widgets::canvas::shim::{D2D_RECT_F, Matrix3x2, Result, Vector2};
use std::mem::ManuallyDrop;

use vnotch_core::audio::mixer::AudioDeviceInfo;
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_COLOR_F, D2D1_GRADIENT_STOP};
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT;
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2,
    D2D1_INTERPOLATION_MODE_LINEAR, D2D1_LAYER_OPTIONS1_NONE, D2D1_LAYER_PARAMETERS1,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, ID2D1Bitmap1, ID2D1RenderTarget,
};
#[cfg(windows)]
use windows::core::{Interface, Result};
#[cfg(windows)]
use windows_numerics::{Matrix3x2, Vector2};

use super::audio_layout::THUMB;
#[cfg(windows)]
use super::shell::{NotchSpace, text};
use crate::draw::{Anchor, Color, Stroke, TextStyle};
#[cfg(windows)]
use crate::draw::DrawCx;
use crate::theme;

/// `AudioMuted`.
pub const MUTED: Color = theme::INK_DIM;
/// `AudioHeaderText`: the column titles.
const HEADER_TEXT: Color = theme::INK_DIM;
/// `AudioTrack`.
const TRACK: Color = theme::TAB_ACTIVE;
/// `AccentBrush` (default accent).
/// `AccentBrushStrong`: the device menu's check mark.
const ACCENT_STRONG: Color = Color(0xE4, 0xE6, 0xEB, 255);
/// `AudioComboBg`.
const PILL_FILL: Color = theme::FIELD;
/// `AudioComboBorder`.
const PILL_BORDER: Color = theme::HAIRLINE;
/// `AudioComboHover`.
const PILL_HOVER: Color = theme::TAB_ACTIVE;
/// `DeviceMenuBgBrush`.
const MENU_FILL: Color = theme::CARD_HOVER;
/// The scrollbar thumb.
const SCROLL_THUMB: Color = Color(255, 255, 255, 0x59);

/// Chevron of a section header, pointing down when open.
const CHEVRON: &str = "M0,0 L8,0 L4,5 Z";
const SPEAKER_GLYPH: char = '\u{E767}';
const MUTED_GLYPH: char = '\u{E74F}';
const TILE_GLYPH: char = '\u{E71D}';
const REDIRECT_GLYPH: char = '\u{E898}';
const CHECK_GLYPH: char = '\u{E73E}';
const LOADING_GLYPH: char = '\u{E995}';

/// Left edge of a row's label.
const LABEL_X: f32 = 46.0;
/// Center of a row's icon.
pub const ICON_X: f32 = 29.0;
/// Center of a row's speaker glyph.
const SPEAKER_X: f32 = 193.0;
/// Right edge of a row's percentage.
const PERCENT_RIGHT: f32 = 412.0;
/// The geometry the page's hit tests and the Slint page share lives in `audio_layout`.
pub use super::audio_layout::{
    MENU_GAP, MENU_INSET, MENU_ITEM, PAGE_WIDTH, PILL_LEFT, PILL_SIZE, SCROLLBAR, SLIDER,
};
/// Center of the Device / Redirect column title.
const DEVICE_COLUMN_X: f32 = 514.0;
/// Center of the Volume column title.
const VOLUME_COLUMN_X: f32 = 296.0;

/// A section header as drawn.
pub struct HeaderPaint<'a> {
    /// Page y of the header's center.
    pub y: f32,
    /// Section title.
    pub title: &'a str,
    /// Volume column title (System only).
    pub volume: Option<&'a str>,
    /// Device / redirect column title.
    pub device: &'a str,
    /// How far the section is open, `0..=1`: turns the chevron and fades the column titles.
    pub open: f32,
}

#[cfg(windows)]
/// Draws a section header.
///
/// # Errors
/// Returns the failing Direct2D / `DirectWrite` call.
pub fn header(cx: &DrawCx<'_>, space: &NotchSpace, h: &HeaderPaint<'_>) -> Result<()> {
    let center = (space.x(24.0), space.y(h.y));
    let turn = Matrix3x2::rotation_around(-90.0 * (1.0 - h.open), point(center));
    cx.icon_with(
        (CHEVRON, HEADER_TEXT),
        space.centered((23.0, h.y), (8.0, 5.0)),
        &turn,
    )?;
    let heading = text(h.title, 17.0, Color::WHITE, cx);
    cx.text_anchored(&heading, (space.x(36.0), space.y(h.y)), Anchor::Left)?;
    if h.open <= 0.001 {
        return Ok(());
    }
    let labels = cx.faded(h.open);
    let column = text(h.device, 13.0, HEADER_TEXT, &labels);
    labels.text_anchored(
        &column,
        (space.x(DEVICE_COLUMN_X), space.y(h.y)),
        Anchor::Center,
    )?;
    if let Some(volume) = h.volume {
        let label = text(volume, 13.0, HEADER_TEXT, &labels);
        labels.text_anchored(
            &label,
            (space.x(VOLUME_COLUMN_X), space.y(h.y)),
            Anchor::Center,
        )?;
    }
    Ok(())
}

fn point(p: (f32, f32)) -> Vector2 {
    Vector2 { X: p.0, Y: p.1 }
}

/// A volume row's label, slider and percentage as drawn.
pub struct RowPaint<'a> {
    /// Page y of the row's center.
    pub y: f32,
    /// Row label.
    pub label: &'a str,
    /// Widest the label may be before it is cut with an ellipsis.
    pub label_max: f32,
    /// Level the slider shows, `0..=1`.
    pub level: f32,
    /// Whether the control is muted.
    pub muted: bool,
    /// Hover emphasis of the slider, `0..=1`.
    pub hover: f32,
}

#[cfg(windows)]
/// Draws a row's label, speaker, slider and percentage.
///
/// # Errors
/// Returns the failing Direct2D / `DirectWrite` call.
pub fn volume_row(cx: &DrawCx<'_>, space: &NotchSpace, row: &RowPaint<'_>) -> Result<()> {
    let shown = fit(cx, row.label, 15.0, row.label_max)?;
    let label = text(&shown, 15.0, Color::WHITE, cx);
    cx.text_anchored(&label, (space.x(LABEL_X), space.y(row.y)), Anchor::Left)?;
    let speaker = TextStyle {
        size: 14.0 * cx.scale,
        color: MUTED,
    };
    let glyph = if row.muted {
        MUTED_GLYPH
    } else {
        SPEAKER_GLYPH
    };
    cx.glyph(glyph, (space.x(SPEAKER_X), space.y(row.y)), speaker)?;
    slider(cx, space, row)?;
    let percent = format!("{}%", (row.level * 100.0).round());
    let percent = text(&percent, 14.0, MUTED, cx);
    cx.text_anchored(
        &percent,
        (space.x(PERCENT_RIGHT), space.y(row.y)),
        Anchor::Right,
    )
}

#[cfg(windows)]
/// The slider: track and fill grow to 1.75× their height and the thumb to 1.18× while hovered
/// (C# `AnimateSliderHover`).
fn slider(cx: &DrawCx<'_>, space: &NotchSpace, row: &RowPaint<'_>) -> Result<()> {
    let r = cx.scale;
    let bar = 4.0 * (1.0 + 0.75 * row.hover);
    let top = row.y - bar / 2.0;
    let track = space.rect((SLIDER.left, top), (SLIDER.width, bar));
    cx.rounded_rect(track, bar / 2.0 * r, TRACK)?;
    let fill = space.rect((SLIDER.left, top), (SLIDER.fill_width(row.level), bar));
    cx.rounded_rect(fill, bar / 2.0 * r, theme::accent())?;
    let knob = (space.x(SLIDER.thumb_center(row.level)), space.y(row.y));
    cx.circle(
        knob,
        THUMB / 2.0 * (1.0 + 0.18 * row.hover) * r,
        Color::WHITE,
    )
}

#[cfg(windows)]
/// `label` cut with an ellipsis so that it measures at most `max_dip` wide at `size_dip`.
///
/// # Errors
/// Returns the failing `DirectWrite` call.
pub fn fit(cx: &DrawCx<'_>, label: &str, size_dip: f32, max_dip: f32) -> Result<String> {
    let max = max_dip * cx.scale;
    if width_of(cx, label, size_dip)? <= max {
        return Ok(label.to_owned());
    }
    let chars: Vec<char> = label.chars().collect();
    let (mut lo, mut hi) = (0, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if width_of(cx, &cut(&chars, mid), size_dip)? <= max {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    Ok(cut(&chars, lo))
}

fn cut(chars: &[char], keep: usize) -> String {
    chars[..keep].iter().collect::<String>() + "\u{2026}"
}

#[cfg(windows)]
fn width_of(cx: &DrawCx<'_>, label: &str, size_dip: f32) -> Result<f32> {
    cx.text_width(&text(label, size_dip, Color::WHITE, cx))
}

#[cfg(windows)]
/// A system row's icon (output or input path).
///
/// # Errors
/// Returns the failing brush creation.
pub fn path_icon(cx: &DrawCx<'_>, space: &NotchSpace, data: &str, y: f32) -> Result<()> {
    cx.icon(
        data,
        space.centered((ICON_X, y), (18.0, 18.0)),
        Color::WHITE,
    )
}

#[cfg(windows)]
/// An application's icon, or the fallback tile glyph while it has none.
///
/// # Errors
/// Returns the failing Direct2D / `DirectWrite` call.
pub fn app_icon(
    cx: &DrawCx<'_>,
    space: &NotchSpace,
    bitmap: Option<&ID2D1Bitmap1>,
    y: f32,
) -> Result<()> {
    let Some(bitmap) = bitmap else {
        let tile = TextStyle {
            size: 15.0 * cx.scale,
            color: Color::WHITE,
        };
        return cx.glyph(TILE_GLYPH, (space.x(ICON_X + 1.0), space.y(y)), tile);
    };
    let dest = rect(space.centered((ICON_X + 1.0, y), (18.0, 18.0)));
    // SAFETY: drawn between BeginDraw/EndDraw; `dest` lives for the call.
    unsafe {
        cx.dc.DrawBitmap(
            bitmap,
            Some(&raw const dest),
            cx.alpha,
            D2D1_INTERPOLATION_MODE_LINEAR,
            None,
            None,
        );
    }
    Ok(())
}

/// `(left, top, width, height)` as a Direct2D rectangle.
#[must_use]
pub fn rect(r: (f32, f32, f32, f32)) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.0,
        top: r.1,
        right: r.0 + r.2,
        bottom: r.1 + r.3,
    }
}

/// What a device pill shows at its left.
pub enum PillIcon<'a> {
    /// A path icon (the system rows' output and input icons).
    Path(&'a str),
    /// The redirect glyph of an application row.
    Redirect,
}

/// A device pill as drawn.
pub struct PillPaint<'a> {
    /// Page y of the pill's center.
    pub y: f32,
    /// Icon at the left.
    pub icon: PillIcon<'a>,
    /// Device name or "No redirect".
    pub label: &'a str,
    /// Whether it opens a menu: white label and the caret.
    pub interactive: bool,
    /// Whether the pointer is over it.
    pub hovered: bool,
}

#[cfg(windows)]
/// Draws a device pill (C# `CreateDeviceCombo`).
///
/// # Errors
/// Returns the failing Direct2D / `DirectWrite` call.
pub fn device_pill(cx: &DrawCx<'_>, space: &NotchSpace, pill: &PillPaint<'_>) -> Result<()> {
    let y = pill.y;
    let fill = if pill.hovered && pill.interactive {
        PILL_HOVER
    } else {
        PILL_FILL
    };
    bordered(
        cx,
        space.rect((PILL_LEFT, y - PILL_SIZE.1 / 2.0), PILL_SIZE),
        6.0,
        fill,
    )?;
    pill_icon(cx, space, pill)?;
    let ink = if pill.interactive {
        Color::WHITE
    } else {
        MUTED
    };
    let max = if pill.interactive { 98.0 } else { 120.0 };
    let shown = fit(cx, pill.label, 12.5, max)?;
    let label = text(&shown, 12.5, ink, cx);
    cx.text_anchored(
        &label,
        (space.x(PILL_LEFT + 28.0), space.y(y)),
        Anchor::Left,
    )?;
    if pill.interactive {
        caret(cx, space, (PILL_LEFT + PILL_SIZE.0 - 11.0, y))?;
    }
    Ok(())
}

#[cfg(windows)]
/// Draws the device pill's leading icon, centred on the pill's row.
fn pill_icon(cx: &DrawCx<'_>, space: &NotchSpace, pill: &PillPaint<'_>) -> Result<()> {
    let y = pill.y;
    match pill.icon {
        PillIcon::Path(data) => cx.icon(
            data,
            space.centered((PILL_LEFT + 15.5, y), (13.0, 13.0)),
            MUTED,
        ),
        PillIcon::Redirect => {
            let style = TextStyle {
                size: 13.0 * cx.scale,
                color: MUTED,
            };
            cx.glyph(
                REDIRECT_GLYPH,
                (space.x(PILL_LEFT + 15.5), space.y(y)),
                style,
            )
        }
    }
}

#[cfg(windows)]
/// A rounded rectangle filled with `fill` inside the pills' one-DIP border (WPF draws the border
/// inside the bounds).
fn bordered(cx: &DrawCx<'_>, outer: (f32, f32, f32, f32), radius: f32, fill: Color) -> Result<()> {
    let r = cx.scale;
    let inner = (
        outer.0 + r,
        outer.1 + r,
        outer.2 - 2.0 * r,
        outer.3 - 2.0 * r,
    );
    cx.rounded_rect(inner, (radius - 1.0) * r, fill)?;
    let half = r / 2.0;
    let ring = (outer.0 + half, outer.1 + half, outer.2 - r, outer.3 - r);
    outline(cx, ring, (radius - 0.5) * r, (r, PILL_BORDER))
}

#[cfg(windows)]
/// Strokes a rounded rectangle `(left, top, width, height)` (window pixels) with `(width, ink)`.
///
/// # Errors
/// Returns the failing brush creation.
pub fn outline(
    cx: &DrawCx<'_>,
    at: (f32, f32, f32, f32),
    radius: f32,
    (width, ink): (f32, Color),
) -> Result<()> {
    let brush = cx.brush(ink)?;
    let shape = D2D1_ROUNDED_RECT {
        rect: rect(at),
        radiusX: radius,
        radiusY: radius,
    };
    // SAFETY: drawing between BeginDraw/EndDraw on a live context; `shape` outlives the call.
    unsafe {
        cx.dc
            .DrawRoundedRectangle(&raw const shape, &brush, width, None);
    }
    Ok(())
}

#[cfg(windows)]
/// The combo caret `M0,0 L4,4 L8,0 M0,6 L4,2 L8,6`, stroked 1.3 DIPs, centered on `center`.
fn caret(cx: &DrawCx<'_>, space: &NotchSpace, center: (f32, f32)) -> Result<()> {
    let stroke = Stroke {
        width: 1.3 * cx.scale,
        color: MUTED,
    };
    let at = |dx: f32, dy: f32| (space.x(center.0 - 4.0 + dx), space.y(center.1 - 3.0 + dy));
    for (a, b, c) in [
        ((0.0, 0.0), (4.0, 4.0), (8.0, 0.0)),
        ((0.0, 6.0), (4.0, 2.0), (8.0, 6.0)),
    ] {
        cx.line(at(a.0, a.1), at(b.0, b.1), stroke)?;
        cx.line(at(b.0, b.1), at(c.0, c.1), stroke)?;
    }
    Ok(())
}

/// The device menu as drawn.
pub struct MenuPaint<'a> {
    /// Page y of the menu's top edge.
    pub top: f32,
    /// Devices listed.
    pub devices: &'a [AudioDeviceInfo],
    /// Item under the pointer.
    pub hovered: Option<usize>,
    /// Opening progress, `0..=1`: fades in and drops 8 DIPs into place.
    pub open: f32,
}

/// Page height of a menu listing `count` devices.
#[must_use]
pub fn menu_height(count: usize) -> f32 {
    2.0 * MENU_INSET + MENU_ITEM * count as f32
}

#[cfg(windows)]
/// Draws the device menu (C# `ShowDeviceMenu`) with its drop shadow.
///
/// # Errors
/// Returns the failing Direct2D / `DirectWrite` call.
pub fn menu(cx: &DrawCx<'_>, space: &NotchSpace, m: &MenuPaint<'_>) -> Result<()> {
    let cx = cx.faded(m.open);
    let top = m.top - 8.0 * (1.0 - m.open);
    let size = (PILL_SIZE.0, menu_height(m.devices.len()));
    shadow(&cx, space, (PILL_LEFT, top), size)?;
    bordered(&cx, space.rect((PILL_LEFT, top), size), 18.0, MENU_FILL)?;
    for (i, device) in m.devices.iter().enumerate() {
        let item_top = top + MENU_INSET + MENU_ITEM * i as f32;
        menu_item(&cx, space, device, (item_top, m.hovered == Some(i)))?;
    }
    Ok(())
}

#[cfg(windows)]
/// A soft shadow under the menu: `BlurRadius` 18, depth 4 downwards, 50 % black, built from
/// stacked translucent rounded rectangles.
fn shadow(cx: &DrawCx<'_>, space: &NotchSpace, at: (f32, f32), size: (f32, f32)) -> Result<()> {
    const STEPS: u8 = 6;
    for step in (1..=STEPS).rev() {
        let spread = 9.0 * f32::from(step) / f32::from(STEPS);
        let alpha = 0.5 / f32::from(STEPS) * (1.0 - f32::from(step - 1) / f32::from(STEPS));
        let ring = space.rect(
            (at.0 - spread, at.1 + 4.0 - spread),
            (size.0 + 2.0 * spread, size.1 + 2.0 * spread),
        );
        let ink = Color(0, 0, 0, (alpha * 255.0) as u8);
        cx.rounded_rect(ring, (9.0 + spread) * cx.scale, ink)?;
    }
    Ok(())
}

#[cfg(windows)]
fn menu_item(
    cx: &DrawCx<'_>,
    space: &NotchSpace,
    device: &AudioDeviceInfo,
    (top, hovered): (f32, bool),
) -> Result<()> {
    let r = cx.scale;
    let y = top + MENU_ITEM / 2.0;
    if device.is_default || hovered {
        let item = space.rect(
            (PILL_LEFT + MENU_INSET, top + 1.0),
            (PILL_SIZE.0 - 2.0 * MENU_INSET, MENU_ITEM - 2.0),
        );
        cx.rounded_rect(item, 6.0 * r, PILL_HOVER)?;
    }
    let name = fit(cx, &device.friendly_name, 12.0, PILL_SIZE.0 - 46.0)?;
    let label = text(&name, 12.0, Color::WHITE, cx);
    cx.text_anchored(
        &label,
        (space.x(PILL_LEFT + 13.0), space.y(y)),
        Anchor::Left,
    )?;
    if device.is_default {
        let check = TextStyle {
            size: 12.0 * r,
            color: ACCENT_STRONG,
        };
        cx.glyph(
            CHECK_GLYPH,
            (space.x(PILL_LEFT + PILL_SIZE.0 - 19.0), space.y(y)),
            check,
        )?;
    }
    Ok(())
}

#[cfg(windows)]
/// The loading badge and its shimmering line (C# `AudioLoadingPanel`), centered on `center`.
///
/// # Errors
/// Returns the failing Direct2D / `DirectWrite` call.
pub fn loading(
    cx: &DrawCx<'_>,
    space: &NotchSpace,
    (center, label): ((f32, f32), &str),
    shimmer: f32,
) -> Result<()> {
    let r = cx.scale;
    let badge = (space.x(center.0), space.y(center.1 - 13.0));
    cx.circle(badge, 17.0 * r, Color(255, 255, 255, 0x12))?;
    let ring = (badge.0 - 17.5 * r, badge.1 - 17.5 * r, 35.0 * r, 35.0 * r);
    outline(cx, ring, 17.5 * r, (r, Color(255, 255, 255, 0x18)))?;
    let glyph = TextStyle {
        size: 17.0 * r,
        color: Color(255, 255, 255, 0xB3),
    };
    cx.glyph(LOADING_GLYPH, badge, glyph)?;
    shimmer_text(cx, space, ((center.0, center.1 + 23.0), label), shimmer)
}

#[cfg(windows)]
/// The loading line drawn as vertical slices whose brightness follows the C# shimmer gradient
/// (`#69FFFFFF` → `#F5FFFFFF` → `#69FFFFFF` sweeping left to right over 1.6 s); `phase` is `0..1`.
fn shimmer_text(
    cx: &DrawCx<'_>,
    space: &NotchSpace,
    (at, label): ((f32, f32), &str),
    phase: f32,
) -> Result<()> {
    const SLICES: u8 = 12;
    let block = text(label, 12.0, Color::WHITE, cx);
    let width = cx.text_width(&block)?;
    let left = space.x(at.0) - width / 2.0;
    let (top, bottom) = (space.y(at.1 - 10.0), space.y(at.1 + 10.0));
    let peak = -0.20 + 1.5 * phase;
    for slice in 0..SLICES {
        let (from, to) = (
            f32::from(slice) / f32::from(SLICES),
            f32::from(slice + 1) / f32::from(SLICES),
        );
        let mid = f32::midpoint(from, to);
        let t = (1.0 - (mid - peak).abs() / 0.25).clamp(0.0, 1.0);
        let alpha = (f32::from(0x69_u8) + (f32::from(0xF5_u8) - f32::from(0x69_u8)) * t) as u8;
        let band = D2D_RECT_F {
            left: left + width * from,
            top,
            right: left + width * to,
            bottom,
        };
        let ink = text(label, 12.0, Color(255, 255, 255, alpha), cx);
        cx.clipped(band, || {
            cx.text_anchored(&ink, (left, space.y(at.1)), Anchor::Left)
        })?;
    }
    Ok(())
}

#[cfg(windows)]
/// The scrollbar thumb at `top` (page y), `height` tall.
///
/// # Errors
/// Returns the failing brush creation.
pub fn scrollbar(cx: &DrawCx<'_>, space: &NotchSpace, top: f32, height: f32) -> Result<()> {
    let thumb = space.rect((SCROLLBAR.0, top), (SCROLLBAR.1, height));
    cx.rounded_rect(thumb, SCROLLBAR.1 / 2.0 * cx.scale, SCROLL_THUMB)
}

#[cfg(windows)]
/// Runs `draw` clipped to `band` (window pixels) and masked by the viewport's opacity gradient: each
/// edge fades over 6 % of the height to `edges.0` (top) and `edges.1` (bottom) opacity, as the C#
/// `ScrollViewer.OpacityMask` does while content is hidden past that edge.
///
/// # Errors
/// Propagates the error of `draw` or of the layer set-up.
fn edge_mask_brush(
    cx: &DrawCx<'_>,
    band: D2D_RECT_F,
    edges: (f32, f32),
) -> Result<windows::Win32::Graphics::Direct2D::ID2D1LinearGradientBrush> {
    let stop = |position: f32, a: f32| D2D1_GRADIENT_STOP {
        position,
        color: D2D1_COLOR_F {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a,
        },
    };
    let stops = [
        stop(0.0, edges.0),
        stop(0.06, 1.0),
        stop(0.94, 1.0),
        stop(1.0, edges.1),
    ];
    let line = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
        startPoint: Vector2 {
            X: band.left,
            Y: band.top,
        },
        endPoint: Vector2 {
            X: band.left,
            Y: band.bottom,
        },
    };
    // SAFETY: plain COM calls on the live context between BeginDraw/EndDraw; `stops` and `line` outlive the calls.
    unsafe {
        let rt: &ID2D1RenderTarget = cx.dc;
        let collection =
            rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
        cx.dc
            .CreateLinearGradientBrush(&raw const line, None, &collection)
    }
}

#[cfg(windows)]
pub fn masked(
    cx: &DrawCx<'_>,
    band: D2D_RECT_F,
    edges: (f32, f32),
    draw: impl FnOnce() -> Result<()>,
) -> Result<()> {
    if edges.0 >= 0.999 && edges.1 >= 0.999 {
        return cx.clipped(band, draw);
    }
    let brush = edge_mask_brush(cx, band, edges)?;
    let mut params = D2D1_LAYER_PARAMETERS1 {
        contentBounds: band,
        geometricMask: ManuallyDrop::new(None),
        maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
        maskTransform: Matrix3x2::identity(),
        opacity: 1.0,
        opacityBrush: ManuallyDrop::new(Some(brush.cast()?)),
        layerOptions: D2D1_LAYER_OPTIONS1_NONE,
    };
    // SAFETY: the layer is pushed and popped on the same context within one BeginDraw/EndDraw;
    // `params` outlives the push, and its brush reference is released once after the pop.
    unsafe {
        cx.dc.PushLayer(&raw const params, None);
        let result = cx.clipped(band, draw);
        cx.dc.PopLayer();
        ManuallyDrop::drop(&mut params.opacityBrush);
        result
    }
}
