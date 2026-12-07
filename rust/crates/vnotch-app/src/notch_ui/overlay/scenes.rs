//! The greeting's handwriting, the volume HUD and the debug panel as display lists, in DIPs from the notch's top-left.
//! The numbers are those of `Greeting::draw`, `VolumeHud::draw` and `debug_hud::Panel::draw`.

use super::items::{self, Align};
use crate::debug_hud::PanelText;
use crate::draw::Color as Ink;
use crate::greeting::Trace;
use crate::icon_data;
use crate::slint_ui::generated::OverlayItem;
use crate::theme;
use crate::widgets::volume_hud::HudScene;

/// Panel backdrop, body ink and column geometry (`debug_hud`).
const BACKDROP: Ink = Ink(6, 6, 6, 232);
const BODY: Ink = Ink(238, 238, 238, 255);
const FONT_DIP: f32 = 10.0;
const LINE_DIP: f32 = 13.0;
const INSET_DIP: f32 = 10.0;

/// The handwriting in an `area` (width, height) DIPs: one stroked path per stroke, and the Vietnamese dot.
pub(super) fn greeting(trace: &Trace, area: (f32, f32)) -> Vec<OverlayItem> {
    let mut out: Vec<OverlayItem> = trace
        .strokes
        .iter()
        .filter(|figures| !figures.is_empty())
        .map(|figures| {
            items::stroke(
                items::polyline_commands(figures),
                area,
                trace.stroke_width,
                items::color(Ink::WHITE, 1.0),
            )
        })
        .collect();
    if let Some((centre, radius, alpha)) = trace.dot {
        out.push(items::disc(centre, radius, items::color(Ink::WHITE, alpha)));
    }
    out
}

/// The volume HUD: the speaker, the percentage and the level bar.
pub(super) fn hud(scene: &HudScene) -> Vec<OverlayItem> {
    let (left, top, side) = scene.icon;
    let mut out = vec![items::icon(
        icon_data::AUDIO_OUTPUT,
        (left, top),
        (side, side),
        items::color(Ink::WHITE, 1.0),
    )];
    let (label, x, y, font) = &scene.label;
    out.push(items::text(
        (*x, *y),
        None,
        (*font, items::color(theme::INK_DIM, 1.0), true),
        Align::Left,
        label,
    ));
    out.extend(
        scene
            .ticks
            .iter()
            .map(|t| items::rect((t.x, t.y), (t.w, t.h), t.w / 2.0, items::argb(t.argb))),
    );
    out
}

/// The debug panel over a notch `area` (width, height) DIPs: the backdrop, the left column, the health badge and the
/// right column below it.
pub(super) fn debug(panel: &PanelText, area: (f32, f32)) -> Vec<OverlayItem> {
    let column = (area.0 / 2.0 - 2.0 * INSET_DIP).max(1.0);
    let style = |ink: Ink| (FONT_DIP, items::color(ink, 1.0), true);
    let (r, g, b) = panel.badge_rgb;
    vec![
        items::rect((0.0, 0.0), area, 0.0, items::color(BACKDROP, 1.0)),
        items::wrapped(
            (INSET_DIP, INSET_DIP),
            (column, area.1 - INSET_DIP),
            style(BODY),
            &panel.left,
        ),
        items::wrapped(
            (area.0 / 2.0 + INSET_DIP, INSET_DIP),
            (column, LINE_DIP),
            style(Ink(r, g, b, 255)),
            &panel.badge,
        ),
        items::wrapped(
            (area.0 / 2.0 + INSET_DIP, INSET_DIP + LINE_DIP),
            (column, area.1 - INSET_DIP - LINE_DIP),
            style(BODY),
            &panel.right,
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_panel_is_a_backdrop_and_three_text_blocks() {
        let panel = PanelText {
            left: "l".into(),
            right: "r".into(),
            badge: "ok".into(),
            badge_rgb: (1, 2, 3),
        };
        let list = debug(&panel, (400.0, 120.0));
        assert_eq!(list.len(), 4);
        assert!((list[0].w - 400.0).abs() < 1e-4);
        // Right column starts at the middle plus the inset, below the one-line badge.
        assert!((list[3].x - 210.0).abs() < 1e-4);
        assert!((list[3].y - 23.0).abs() < 1e-4);
    }

    #[test]
    fn a_stroke_not_yet_written_adds_nothing() {
        let trace = Trace {
            strokes: vec![vec![], vec![vec![(0.0, 0.0), (5.0, 5.0)]]],
            stroke_width: 3.0,
            dot: Some(((10.0, 10.0), 4.0, 0.5)),
        };
        // One stroke with points, plus the dot.
        assert_eq!(greeting(&trace, (100.0, 50.0)).len(), 2);
    }
}
