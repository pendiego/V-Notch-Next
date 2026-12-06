//! The garland: a string of coloured lights around the folded pill and snow falling past it (Island's "Snow and a
//! garland"). The pill keeps the idle layout, drawn as a detached capsule hung below the screen edge with no flares.

use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_COLOR_F, D2D1_GRADIENT_STOP};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2, D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES,
    ID2D1RadialGradientBrush, ID2D1RenderTarget,
};
use windows::core::Result;
use windows_numerics::{Matrix3x2, Vector2};

use crate::debug_samples;
use crate::draw::{Color, DrawCx};
use crate::gfx::Scene;
use crate::icons::{PathPaint, PathStroke};

/// The window region of the capsule: its rectangles, the corner radius, and the round rectangle that holds them.
pub type Region = ([(i32, i32, i32, i32); 3], i32, (i32, i32, i32, i32, i32));

/// How far the capsule hangs below the screen edge, in DIPs.
const DROP_DIP: f32 = 9.14;
/// Room the window keeps around the capsule for the glow and the snow, in DIPs: beside it, above it and below it.
const PAD_SIDE_DIP: f32 = 16.0;
const PAD_TOP_DIP: f32 = 8.0;
const PAD_BOTTOM_DIP: f32 = 52.0;
/// The wire: a stadium of 19.86 DIPs corner radius around the pill's centre, its arc centres 66.50 DIPs out.
const WIRE: &str = "M -66.50,-19.86 L 66.50,-19.86 A 19.86,19.86 0 0 1 66.50,19.86 L -66.50,19.86 A 19.86,19.86 0 0 1 -66.50,-19.86 Z";
const WIRE_INK: Color = Color(60, 72, 66, 255);
const WIRE_WIDTH_DIP: f32 = 0.8;
/// Bulb cores and the glow around them, in DIPs; the glow is `GLOW_ALPHA` at the bulb and 70% of it at 40% of its
/// radius.
const CORE_DIP: f32 = 1.9;
const GLOW_DIP: f32 = 7.5;
const GLOW_ALPHA: f32 = 1.0;
/// The bulbs as `(x, y, colour)` from the pill's centre, in DIPs.
const BULBS: [(f32, f32, [u8; 3]); 22] = [
    (-71.14, -19.86, [90, 184, 255]),
    (-52.86, -19.86, [105, 218, 147]),
    (-36.86, -19.86, [254, 210, 90]),
    (-19.71, -19.86, [255, 91, 91]),
    (3.71, -19.86, [248, 217, 131]),
    (20.86, -19.86, [250, 93, 93]),
    (37.43, -19.86, [242, 167, 227]),
    (54.57, -19.86, [126, 198, 253]),
    (72.29, -19.86, [95, 217, 138]),
    (-67.14, 20.14, [235, 201, 113]),
    (-51.71, 20.14, [102, 197, 136]),
    (-32.86, 20.14, [104, 175, 227]),
    (-16.86, 20.14, [228, 132, 199]),
    (1.43, 20.14, [213, 117, 117]),
    (16.86, 20.14, [247, 203, 91]),
    (34.00, 20.14, [89, 182, 122]),
    (52.86, 20.14, [95, 171, 227]),
    (69.43, 20.14, [248, 121, 210]),
    (-87.14, -9.00, [227, 157, 207]),
    (-85.43, 10.43, [247, 91, 91]),
    (87.14, -7.86, [228, 202, 134]),
    (85.43, 10.43, [240, 102, 101]),
];
/// Snowflakes at rest as `(x, y, radius)` from the pill's centre, in DIPs.
const FLAKES: [(f32, f32, f32); 6] = [
    (-77.71, 47.29, 1.31),
    (-67.14, 63.86, 0.91),
    (87.71, 53.57, 1.37),
    (59.71, 36.14, 0.91),
    (-0.57, 24.43, 0.69),
    (80.29, -22.71, 0.69),
];
/// Falling snow: speed in DIPs per second, the vertical band it wraps in (from the centre), and the sway.
const SNOW_SPEED_DIP: f32 = 5.0;
const SNOW_TOP_DIP: f32 = -22.0;
const SNOW_BOTTOM_DIP: f32 = 66.0;
const SNOW_SWAY_DIP: f32 = 1.2;
const SNOW_INK: Color = Color(245, 248, 255, 235);

/// Hangs the folded pill's `scene` as the detached capsule: `DROP_DIP` below the screen edge, no flares, all corners
/// round.
pub fn shape(scene: &mut Scene) {
    scene.top += DROP_DIP * scene.scale;
    scene.radius = scene.height / 2.0;
    scene.ears = false;
    scene.round_top = true;
}

/// Canvas size of the capsule's snapshot: the body plus the room the lights and the snow take around it.
#[must_use]
pub fn snapshot_size(scene: &Scene) -> (u32, u32) {
    let side = PAD_SIDE_DIP * scene.scale;
    let bottom = PAD_BOTTOM_DIP * scene.scale;
    let width = (scene.width + 2.0 * side).ceil() as u32 + 16;
    let height = (scene.top + scene.height + bottom).ceil() as u32 + 16;
    (width, height)
}

/// The window region of the capsule, around the body `rect` (`left, top, right, bottom` in pixels, its top already
/// dropped): a rounded rectangle wide enough for the lights and the snow.
#[must_use]
pub fn region(rect: (i32, i32, i32, i32), scale: f64) -> Region {
    let (left, top, right, bottom) = rect;
    let px = |dip: f32| (f64::from(dip) * scale).ceil() as i32;
    let (x0, x1) = (left - px(PAD_SIDE_DIP), right + px(PAD_SIDE_DIP));
    let (y0, y1) = (top - px(PAD_TOP_DIP), bottom + px(PAD_BOTTOM_DIP));
    let radius = (bottom - top) / 2 + px(PAD_SIDE_DIP);
    let rects = [
        (x0, y0 + radius, x1, y1 - radius),
        (0, 0, 0, 0),
        (0, 0, 0, 0),
    ];
    (rects, radius, (x0, y0, x1, y1, radius))
}

/// Draws the garland around the capsule body `area` at `now` ms: the snow, the wire and the lights.
///
/// # Errors
/// Returns the failing Direct2D call.
pub fn draw(cx: &DrawCx<'_>, area: D2D_RECT_F, now: f64) -> Result<()> {
    // Snapshots freeze the snow at rest, so their comparison is deterministic.
    let t = if debug_samples::pill_sample().is_some() {
        0.0
    } else {
        (now / 1000.0) as f32
    };
    let s = cx.scale;
    let centre = (
        f32::midpoint(area.left, area.right),
        f32::midpoint(area.top, area.bottom),
    );
    draw_snow(cx, centre, s, t)?;
    draw_wire(cx, centre, s)?;
    draw_bulbs(cx, centre, s)
}

/// The point `dx`, `dy` DIPs from `centre`, at scale `s`.
fn at(centre: (f32, f32), s: f32, dx: f32, dy: f32) -> (f32, f32) {
    (centre.0 + dx * s, centre.1 + dy * s)
}

/// Draws the falling snow flakes at time `t` seconds.
fn draw_snow(cx: &DrawCx<'_>, centre: (f32, f32), s: f32, t: f32) -> Result<()> {
    for (i, &(x, y, r)) in FLAKES.iter().enumerate() {
        let phase = i as f32 * 1.7;
        let dx = x + SNOW_SWAY_DIP * ((t * 0.9 + phase).sin() - phase.sin());
        let band = SNOW_BOTTOM_DIP - SNOW_TOP_DIP;
        let dy = SNOW_TOP_DIP + (y - SNOW_TOP_DIP + SNOW_SPEED_DIP * t).rem_euclid(band);
        cx.circle(at(centre, s, dx, dy), r * s, SNOW_INK)?;
    }
    Ok(())
}

/// Draws the wire that carries the lights.
fn draw_wire(cx: &DrawCx<'_>, centre: (f32, f32), s: f32) -> Result<()> {
    let view = Matrix3x2 {
        M11: s,
        M12: 0.0,
        M21: 0.0,
        M22: s,
        M31: centre.0,
        M32: centre.1,
    };
    let wire = PathStroke {
        width: WIRE_WIDTH_DIP,
        color: WIRE_INK,
        round_join: true,
    };
    cx.path(
        WIRE,
        view,
        &PathPaint {
            fill: None,
            stroke: Some(wire),
        },
    )
}

/// Draws each bulb's glow and core.
fn draw_bulbs(cx: &DrawCx<'_>, centre: (f32, f32), s: f32) -> Result<()> {
    for (x, y, rgb) in BULBS {
        let p = at(centre, s, x, y);
        glow(cx, p, GLOW_DIP * s, rgb)?;
        cx.circle(p, CORE_DIP * s, Color(rgb[0], rgb[1], rgb[2], 255))?;
    }
    Ok(())
}

/// Paints the soft halo of a bulb of colour `rgb` at `centre`, fading out at `radius` pixels.
fn glow(cx: &DrawCx<'_>, centre: (f32, f32), radius: f32, rgb: [u8; 3]) -> Result<()> {
    let brush = radial_brush(cx, centre, radius, rgb)?;
    let ellipse = D2D1_ELLIPSE {
        point: Vector2 {
            X: centre.0,
            Y: centre.1,
        },
        radiusX: radius,
        radiusY: radius,
    };
    // SAFETY: drawing between BeginDraw/EndDraw on a live context; the brush outlives the call.
    unsafe { cx.dc.FillEllipse(&raw const ellipse, &brush) };
    Ok(())
}

/// A radial brush of colour `rgb` that fades from the bulb at `centre` out to `radius` pixels.
fn radial_brush(
    cx: &DrawCx<'_>,
    centre: (f32, f32),
    radius: f32,
    rgb: [u8; 3],
) -> Result<ID2D1RadialGradientBrush> {
    let colour = |alpha: f32| D2D1_COLOR_F {
        r: f32::from(rgb[0]) / 255.0,
        g: f32::from(rgb[1]) / 255.0,
        b: f32::from(rgb[2]) / 255.0,
        a: alpha * cx.alpha,
    };
    let stops = [
        D2D1_GRADIENT_STOP {
            position: 0.0,
            color: colour(GLOW_ALPHA),
        },
        D2D1_GRADIENT_STOP {
            position: 0.4,
            color: colour(GLOW_ALPHA * 0.7),
        },
        D2D1_GRADIENT_STOP {
            position: 1.0,
            color: colour(0.0),
        },
    ];
    let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
        center: Vector2 {
            X: centre.0,
            Y: centre.1,
        },
        gradientOriginOffset: Vector2 { X: 0.0, Y: 0.0 },
        radiusX: radius,
        radiusY: radius,
    };
    let target: &ID2D1RenderTarget = cx.dc;
    // SAFETY: plain COM calls on the live render target; `stops` and `props` outlive the calls.
    unsafe {
        let collection =
            target.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
        target.CreateRadialGradientBrush(&raw const props, None, &collection)
    }
}
