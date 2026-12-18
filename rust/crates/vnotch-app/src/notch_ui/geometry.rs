//! Pure geometry of the Slint notch: the window size, where the notch sits in it, the window region that makes
//! everything outside the shape click-through, and the folded pill's liquid outline as an SVG path. No Win32 or
//! Slint calls, so all of it is unit tested.

use std::fmt::Write as _;

use crate::pill_motion::{EAR_HEIGHT_DIP, EAR_WIDTH_DIP, EDGE_ROOM_DIP, PillEdge, PillMotion};
use crate::runtime::{Metrics, Outline};
use crate::widgets::notch_chrome::MAX_PAGE_SIZE;

/// A window region rectangle as `(left, top, right, bottom)` in pixels.
pub(crate) type Quad = (i32, i32, i32, i32);

/// The window in DIPs: the largest page plus a flare on each side, and the island's top margin.
#[must_use]
pub(crate) fn window_size_dip(metrics: &Metrics) -> (f64, f64) {
    (
        MAX_PAGE_SIZE.0 + 2.0 * f64::from(EAR_WIDTH_DIP),
        MAX_PAGE_SIZE.1 + metrics.top_offset_dip(),
    )
}

/// The notch in window DIPs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct NotchRect {
    /// Left edge.
    pub x: f64,
    /// Top edge: the island margin plus a dragged banner's offset.
    pub y: f64,
    /// Width.
    pub w: f64,
    /// Height.
    pub h: f64,
    /// Bottom corner radius.
    pub radius: f64,
}

/// Where the outline `o` sits in a window `window_w` DIPs wide: centred, `top` DIPs below the window top.
#[must_use]
pub(crate) fn notch_rect(window_w: f64, o: &Outline, top: f64) -> NotchRect {
    NotchRect {
        x: (window_w - o.width) / 2.0 + o.offset.0,
        y: top + o.offset.1,
        w: o.width,
        h: o.height,
        radius: o.radius,
    }
}

/// The window region: the body, the two flares, and the round rectangle that supplies the rounded bottom corners
/// (`left, top, right, bottom, corner radius`, all in pixels). Equality decides whether `SetWindowRgn` runs again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Region {
    /// Body, left flare, right flare; an empty rectangle stands for a missing flare.
    pub rects: [Quad; 3],
    /// The round rectangle; ignored when its radius is zero.
    pub round: (i32, i32, i32, i32, i32),
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "pixel coordinates of an on-screen window fit in i32"
)]
fn px(v: f64) -> i32 {
    v as i32
}

/// The flares of the notch, which decide the region's ear rectangles and its room below the folded pill.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Flares {
    /// Island or glass look: no flares.
    None,
    /// Flares on the open notch.
    Open,
    /// Flares on the folded pill, whose liquid edge reaches below it.
    Folded,
    /// The garland's detached capsule: a rounded rectangle wide enough for the lights and the snow.
    Capsule,
}

/// The region of the notch drawn at `rect` (DIPs) in a window `window.0` pixels wide at scale `window.1`, as the
/// `layered-window` notch clips it (`notch::apply_region`/`flared_region`): the transparent remainder neither draws
/// nor receives clicks. While folded with flares, the round rectangle reaches [`EDGE_ROOM_DIP`] lower, the room the
/// liquid edge reaches toward the cursor.
#[must_use]
pub(crate) fn region((window_w_px, scale): (i32, f64), rect: &NotchRect, flares: Flares) -> Region {
    let (width, height) = (rect.w * scale, rect.h * scale);
    let window_w = f64::from(window_w_px);
    let offset_x = (rect.x - (window_w / scale - rect.w) / 2.0) * scale;
    let left = px(((window_w - width) / 2.0 + offset_x).floor());
    let top = px((rect.y * scale).ceil());
    let right = left + px(width.ceil());
    let bottom = top + px(height.ceil());
    let radius = px((rect.radius * scale).round());
    if flares == Flares::Capsule {
        let (rects, _, round) =
            crate::widgets::pill_garland::region((left, top, right, bottom), scale);
        return Region { rects, round };
    }
    let body = (left, top, right, bottom - radius);
    let (left_ear, right_ear) = if flares == Flares::None {
        ((0, 0, 0, 0), (0, 0, 0, 0))
    } else {
        let ear = px((f64::from(EAR_WIDTH_DIP) * scale).ceil());
        let ear_height = px((f64::from(EAR_HEIGHT_DIP) * scale).ceil());
        (
            (left - ear, 0, left, ear_height),
            (right, 0, right + ear, ear_height),
        )
    };
    let pad = if flares == Flares::Folded {
        px((f64::from(EDGE_ROOM_DIP) * scale).ceil())
    } else {
        0
    };
    Region {
        rects: [body, left_ear, right_ear],
        round: (left, top, right, bottom + pad, radius),
    }
}

/// Whether point `(x, y)` (window pixels) lies inside `region`. Mirrors what `SetWindowRgn` keeps, for tests and
/// for the live run's click-through probe.
#[must_use]
pub(crate) fn region_contains(region: &Region, (x, y): (i32, i32)) -> bool {
    let inside =
        |(left, top, right, bottom): Quad| x >= left && x < right && y >= top && y < bottom;
    if region.rects.iter().any(|q| inside(*q)) {
        return true;
    }
    let (left, top, right, bottom, radius) = region.round;
    if radius <= 0 || !inside((left, top, right, bottom)) {
        return false;
    }
    // Outside the corner squares the round rectangle is plain; inside them, test the corner circle.
    let (px_x, px_y) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
    let r = f64::from(radius);
    let centre_x = if px_x < f64::from(left) + r {
        f64::from(left) + r
    } else if px_x > f64::from(right) - r {
        f64::from(right) - r
    } else {
        return true;
    };
    let centre_y = if px_y < f64::from(top) + r {
        f64::from(top) + r
    } else if px_y > f64::from(bottom) - r {
        f64::from(bottom) - r
    } else {
        return true;
    };
    (px_x - centre_x).powi(2) + (px_y - centre_y).powi(2) <= r * r
}

/// How much of the folded pill's liquid edge shows: all of it while folded, none once the page content shows.
/// `None` when the pill has no liquid edge (island and glass looks, which have no flares), as `Painter::fill_sagging`.
#[must_use]
pub(crate) fn sag_amount(ears: bool, content_alpha: f32) -> Option<f32> {
    let sag = 1.0 - content_alpha;
    (ears && sag > 0.0).then_some(sag)
}

/// The folded pill at `rect` (DIPs) with its liquid bottom edge sagging by `amount`, as an SVG path in window DIPs.
/// Without round top corners the outline starts one radius above the screen edge, as the panel does.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    reason = "DIP coordinates of the notch fit in f32"
)]
pub(crate) fn sag_path(
    rect: &NotchRect,
    motion: PillMotion,
    amount: f32,
    round_top: bool,
) -> String {
    let top = if round_top {
        rect.y
    } else {
        rect.y - rect.radius
    };
    let edge = PillEdge {
        left: rect.x as f32,
        width: rect.w as f32,
        radius: rect.radius as f32,
        scale: 1.0,
        motion,
    };
    let points = edge.outline_points((top as f32, (rect.y + rect.h) as f32), amount);
    let mut path = String::with_capacity(points.len() * 16);
    for (i, (x, y)) in points.iter().enumerate() {
        let _ = write!(path, "{}{x:.2},{y:.2} ", if i == 0 { 'M' } else { 'L' });
    }
    path.push('Z');
    path
}

/// The box the window must keep visible while the pill's swipe feedback shifts it by `dx` DIPs and scales it by
/// `(sx, sy)` about the window's top edge at the notch's centre (`NotchBridge.gesture-*`): the union of the rest box
/// and the transformed box, so neither clips the other.
#[must_use]
pub(crate) fn gesture_bounds(rect: &NotchRect, dx: f64, (sx, sy): (f64, f64)) -> NotchRect {
    let centre = rect.x + rect.w / 2.0;
    let left = (centre + (rect.x - centre) * sx + dx).min(rect.x);
    let right = (centre + (rect.x + rect.w - centre) * sx + dx).max(rect.x + rect.w);
    let top = (rect.y * sy).min(rect.y);
    let bottom = ((rect.y + rect.h) * sy).max(rect.y + rect.h);
    NotchRect { x: left, y: top, w: right - left, h: bottom - top, radius: rect.radius }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gesture_bounds_cover_the_shifted_and_scaled_pill() {
        let rect = NotchRect { x: 100.0, y: 0.0, w: 200.0, h: 32.0, radius: 10.0 };
        let rest = gesture_bounds(&rect, 0.0, (1.0, 1.0));
        assert_eq!(rest, rect);
        let shifted = gesture_bounds(&rect, 20.0, (1.0, 1.0));
        assert_eq!((shifted.x, shifted.w), (100.0, 220.0));
        let grown = gesture_bounds(&rect, 0.0, (1.12, 1.12));
        assert!((grown.x - 88.0).abs() < 1e-9 && (grown.w - 224.0).abs() < 1e-9);
        assert!((grown.h - 32.0 * 1.12).abs() < 1e-9);
        let squashed = gesture_bounds(&rect, 0.0, (0.9, 0.9));
        assert_eq!(squashed, rect);
    }

    fn outline(width: f64, height: f64, radius: f64) -> Outline {
        Outline {
            width,
            height,
            radius,
            content_alpha: 0.0,
            notch_alpha: 1.0,
            offset: (0.0, 0.0),
        }
    }

    #[test]
    fn the_notch_is_centred_and_follows_a_dragged_banner() {
        let mut o = outline(200.0, 32.0, 10.0);
        let r = notch_rect(654.0, &o, 0.0);
        assert!((r.x - 227.0).abs() < 1e-9 && r.y.abs() < 1e-9);
        o.offset = (12.0, 5.0);
        let r = notch_rect(654.0, &o, 8.0);
        assert!((r.x - 239.0).abs() < 1e-9 && (r.y - 13.0).abs() < 1e-9);
    }

    #[test]
    fn the_folded_region_keeps_flares_and_room_for_the_edge() {
        let scale = 1.5;
        let r = notch_rect(654.0, &outline(200.0, 32.0, 10.0), 0.0);
        let g = region((981, scale), &r, Flares::Folded);
        // 200 DIPs = 300 px centred in 981 px.
        assert_eq!(g.rects[0], (340, 0, 640, 48 - 15));
        assert_eq!(g.rects[1], (340 - 26, 0, 340, 24));
        assert_eq!(g.rects[2], (640, 0, 640 + 26, 24));
        let pad = (f64::from(EDGE_ROOM_DIP) * scale).ceil() as i32;
        assert_eq!(g.round, (340, 0, 640, 48 + pad, 15));
    }

    #[test]
    fn the_open_island_has_no_flares_and_no_edge_room() {
        let r = notch_rect(654.0, &outline(480.0, 147.0, 32.0), 8.0);
        let g = region((654, 1.0), &r, Flares::None);
        assert_eq!(g.rects[1], (0, 0, 0, 0));
        assert_eq!(g.rects[2], (0, 0, 0, 0));
        assert_eq!(g.round, (87, 8, 567, 155, 32));
    }

    #[test]
    fn clicks_outside_the_shape_fall_through() {
        let r = notch_rect(654.0, &outline(200.0, 32.0, 10.0), 0.0);
        let g = region((654, 1.0), &r, Flares::Folded);
        // Inside the body, on a flare, below the body inside the edge room.
        assert!(region_contains(&g, (327, 10)));
        assert!(region_contains(&g, (220, 2)));
        assert!(region_contains(&g, (327, 33)));
        // Far left, far below, and the cut-off bottom-left corner.
        assert!(!region_contains(&g, (10, 10)));
        assert!(!region_contains(&g, (327, 120)));
        assert!(!region_contains(&g, (227, 43)));
    }

    #[test]
    fn the_liquid_edge_shows_only_while_folded_with_flares() {
        assert_eq!(sag_amount(true, 0.0), Some(1.0));
        assert_eq!(sag_amount(true, 1.0), None);
        assert_eq!(sag_amount(false, 0.0), None);
    }

    #[test]
    fn the_sag_path_is_closed_and_stays_near_the_pill() {
        let r = notch_rect(654.0, &outline(200.0, 32.0, 10.0), 0.0);
        let path = sag_path(&r, PillMotion::default(), 1.0, false);
        assert!(path.starts_with("M227.00,-10.00 L427.00,-10.00 "));
        assert!(path.ends_with('Z'));
        for pair in path.trim_end_matches('Z').split_whitespace() {
            let xy: Vec<f64> = pair[1..]
                .split(',')
                .filter_map(|v| v.parse().ok())
                .collect();
            assert_eq!(xy.len(), 2, "{pair}");
            assert!((227.0..=427.0).contains(&xy[0]), "{pair}");
            assert!((-10.0..=36.0).contains(&xy[1]), "{pair}");
        }
    }

    #[test]
    fn the_garland_capsule_region_reaches_past_the_body_for_its_lights_and_snow() {
        let r = notch_rect(654.0, &outline(171.0, 32.0, 16.0), 0.0);
        let body = region((654, 1.0), &r, Flares::None);
        let capsule = region((654, 1.0), &r, Flares::Capsule);
        // No flares, wider and taller than the plain body's round rectangle.
        assert_eq!(capsule.rects[1], (0, 0, 0, 0));
        assert!(capsule.round.0 < body.round.0 && capsule.round.2 > body.round.2);
        assert!(capsule.round.3 > body.round.3);
        // The lights hang outside the body, inside the region; far away is still click-through.
        assert!(region_contains(&capsule, (r.x as i32 - 10, 16)));
        assert!(!region_contains(&capsule, (5, 16)));
    }
}
