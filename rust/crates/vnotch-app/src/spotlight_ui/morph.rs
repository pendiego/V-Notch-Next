//! The bar's open and close morph: where the panel starts relative to its resting place. Pure DIP geometry, so it is
//! testable; the window turns the numbers into motion (`ui/spotlight/spotlight.slint`).
//!
//! From the notch (`ISpotlightMorphHost` in the original): the panel starts as the notch body (its size, its corner
//! radii, its centre and top) and grows into the bar. Without a notch on the bar's monitor it grows from 97 % x 82 %
//! of its size with a 10 DIP radius.

/// The notch body in screen DIPs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NotchBody {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
    pub bottom_radius: f32,
}

/// Where the panel starts, relative to its resting rectangle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plan {
    /// The panel grows out of the notch (it covers the notch from the first frame), not out of itself.
    pub from_notch: bool,
    /// Start centre minus resting centre, horizontally.
    pub dx: f32,
    /// Start top minus resting top (negative: the notch is above the bar).
    pub dy: f32,
    /// Start size.
    pub width: f32,
    pub height: f32,
    /// Start corner radius.
    pub radius: f32,
    /// Room the window needs above the resting panel for the start rectangle to be inside it.
    pub extra_top: f32,
}

/// Start size fractions and radius without a notch, from the original's `PrepareEntrance`.
const FALLBACK_W: f32 = 0.97;
const FALLBACK_H: f32 = 0.82;
const FALLBACK_RADIUS: f32 = 10.0;

/// The morph of a panel resting at `(left, top)` and `panel_width` wide whose first height is `first_height`, from
/// `notch` when there is one. The window reaches `margin` past the panel's sides and, as far as the plan asks, above
/// it; a notch that is not above the bar or sticks out sideways is out of reach, and the panel grows in place.
#[must_use]
pub fn plan(
    notch: Option<NotchBody>,
    (left, top): (f32, f32),
    panel_width: f32,
    first_height: f32,
    margin: f32,
) -> Plan {
    let reachable =
        |n: &NotchBody| n.top <= top && n.left >= left - margin && n.left + n.width <= left + panel_width + margin;
    let Some(n) = notch.filter(reachable) else {
        return Plan {
            from_notch: false,
            dx: 0.0,
            dy: 0.0,
            width: panel_width * FALLBACK_W,
            height: first_height * FALLBACK_H,
            radius: FALLBACK_RADIUS,
            extra_top: 0.0,
        };
    };
    let dy = n.top - top;
    Plan {
        from_notch: true,
        dx: n.left + n.width / 2.0 - (left + panel_width / 2.0),
        dy,
        width: n.width,
        height: n.height,
        radius: n.bottom_radius.max(0.0),
        extra_top: (-dy).max(0.0),
    }
}

/// Whether the notch is on the monitor whose rectangle is `monitor` (`left, top, right, bottom` in pixels): its centre
/// is inside it. The bar only morphs from a notch on its own monitor.
#[must_use]
pub fn on_monitor(notch_center: (i32, i32), monitor: (i32, i32, i32, i32)) -> bool {
    let (x, y) = notch_center;
    x >= monitor.0 && x < monitor.2 && y >= monitor.1 && y < monitor.3
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTCH: NotchBody = NotchBody {
        left: 900.0,
        top: 0.0,
        width: 200.0,
        height: 32.0,
        bottom_radius: 12.0,
    };

    #[test]
    fn a_notch_above_the_bar_starts_the_panel_on_the_notch_and_asks_for_room_above() {
        let p = plan(Some(NOTCH), (640.0, 172.0), 720.0, 64.0, 40.0);
        assert!(p.from_notch);
        assert!((p.dx).abs() < f32::EPSILON, "both are centred on x = 1000");
        assert!((p.dy + 172.0).abs() < f32::EPSILON);
        assert!((p.extra_top - 172.0).abs() < f32::EPSILON);
        assert!((p.width - 200.0).abs() < f32::EPSILON && (p.height - 32.0).abs() < f32::EPSILON);
        assert!((p.radius - 12.0).abs() < f32::EPSILON);
    }

    #[test]
    fn an_off_centre_notch_shifts_the_start_centre() {
        let left = NotchBody { left: 700.0, ..NOTCH };
        let p = plan(Some(left), (640.0, 172.0), 720.0, 64.0, 40.0);
        assert!((p.dx - (800.0 - 1000.0)).abs() < f32::EPSILON);
    }

    #[test]
    fn without_a_notch_the_panel_grows_from_97_by_82_percent_in_place() {
        let p = plan(None, (640.0, 172.0), 720.0, 64.0, 40.0);
        assert!(!p.from_notch);
        assert!((p.width - 698.4).abs() < 1e-3 && (p.height - 52.48).abs() < 1e-3);
        assert!(p.dx.abs() < f32::EPSILON && p.dy.abs() < f32::EPSILON && p.extra_top.abs() < f32::EPSILON);
    }

    #[test]
    fn a_notch_below_the_bar_or_out_to_the_side_grows_the_panel_in_place() {
        let low = NotchBody { top: 400.0, ..NOTCH };
        assert!(!plan(Some(low), (640.0, 172.0), 720.0, 64.0, 40.0).from_notch);
        let side = NotchBody { left: 100.0, ..NOTCH };
        let p = plan(Some(side), (640.0, 172.0), 720.0, 64.0, 40.0);
        assert!(!p.from_notch && p.extra_top.abs() < f32::EPSILON);
    }

    #[test]
    fn only_a_notch_inside_the_monitor_counts() {
        let monitor = (0, 0, 1920, 1080);
        assert!(on_monitor((960, 16), monitor));
        assert!(!on_monitor((2500, 16), monitor));
        assert!(!on_monitor((-300, 16), monitor));
        assert!(!on_monitor((960, 1090), monitor), "a notch on the monitor stacked below");
        assert!(!on_monitor((960, -20), monitor), "a notch on the monitor stacked above");
    }
}
