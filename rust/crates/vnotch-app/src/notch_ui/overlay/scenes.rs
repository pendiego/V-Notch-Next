//! The greeting's handwriting, the volume HUD and the debug panel as display lists, in DIPs from the notch's top-left.
//! The greeting follows `Greeting::draw`; the HUD and the panel follow the board (`Part/VolumeHud`, `Part/DebugPanel`).

use super::items::{self, Align};
use crate::debug_hud::PanelText;
use crate::draw::Color as Ink;
use crate::greeting::Trace;
use crate::i18n;
use crate::icon_data;
use crate::slint_ui::generated::OverlayItem;
use crate::theme;
use crate::widgets::volume_hud::HudScene;

/// Panel backdrop: the notch black at 0.9.
const BACKDROP: Ink = Ink(0, 0, 0, 230);
/// Panel geometry: side padding, top of the title row, height of a heading row and of a value line, in DIPs.
const PAD: f32 = 20.0;
const TOP: f32 = 12.0;
const HEADING_H: f32 = 20.0;
const LINE_H: f32 = 13.0;
/// Panel type: headings and the badge in the label role, readings in 10 DIP monospace.
const LABEL_DIP: f32 = 11.5;
const VALUE_DIP: f32 = 10.0;
/// Room the health badge takes at the right end of the title row.
const BADGE_W: f32 = 120.0;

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
                items::color(theme::ink(), 1.0),
            )
        })
        .collect();
    if let Some((centre, radius, alpha)) = trace.dot {
        out.push(items::disc(
            centre,
            radius,
            items::color(theme::ink(), alpha),
        ));
    }
    out
}

/// The volume HUD in one row: the speaker, the level bar (track, accent fill) and the percentage at the right.
pub(super) fn hud(scene: &HudScene) -> Vec<OverlayItem> {
    let (left, top, side) = scene.icon;
    let bar = scene.bar;
    let radius = bar.h / 2.0;
    let mut out = vec![
        items::icon(
            icon_data::AUDIO_OUTPUT,
            (left, top),
            (side, side),
            items::color(theme::ink(), 1.0),
        ),
        items::rect(
            (bar.x, bar.y),
            (bar.w, bar.h),
            radius,
            items::color(theme::track(), 1.0),
        ),
    ];
    if bar.level > 0.0 {
        let fill = (bar.w * bar.level.min(1.0)).max(bar.h);
        out.push(items::rect(
            (bar.x, bar.y),
            (fill, bar.h),
            radius,
            items::color(theme::accent(), 1.0),
        ));
    }
    let (label, right, y, font) = &scene.label;
    out.push(items::text(
        (*right, *y),
        None,
        (*font, items::color(theme::ink(), 1.0), true),
        Align::Right,
        label,
    ));
    out
}

/// Lays out one column of the debug panel from `top`: heading lines as labels (the title in primary ink, the others
/// secondary), every other line as a monospace reading.
fn panel_column(out: &mut Vec<OverlayItem>, text: &str, (x, top, width): (f32, f32, f32)) {
    let title = i18n::tr("debug.title");
    let headings = [
        i18n::tr("debug.processUsage"),
        i18n::tr("debug.globalUsage"),
        i18n::tr("debug.alerts"),
    ];
    let mut y = top;
    for line in text.split('\n') {
        let heading = line == title || headings.iter().any(|h| h == line);
        // (row height, size, ink, bold): headings are labels, the title in primary ink; readings are monospace.
        let (h, size, ink, bold) = match (heading, line == title) {
            (true, true) => (HEADING_H, LABEL_DIP, theme::ink(), true),
            (true, false) => (HEADING_H, LABEL_DIP, theme::ink_dim(), true),
            (false, _) => (LINE_H, VALUE_DIP, theme::ink(), false),
        };
        out.push(OverlayItem {
            mono: !heading,
            ..items::text(
                (x, y + h / 2.0),
                Some(width),
                (size, items::color(ink, 1.0), bold),
                Align::Left,
                line,
            )
        });
        y += h;
    }
}

/// The debug panel over a notch `area` (width, height) DIPs: the backdrop, the health badge at the top right, the left
/// column under the title and the right column below the title row.
pub(super) fn debug(panel: &PanelText, area: (f32, f32)) -> Vec<OverlayItem> {
    let column = (area.0 / 2.0 - 1.5 * PAD).max(1.0);
    let (r, g, b) = panel.badge_rgb;
    let mut out = vec![
        items::rect((0.0, 0.0), area, 0.0, items::color(BACKDROP, 1.0)),
        items::text(
            (area.0 - PAD, TOP + HEADING_H / 2.0),
            Some(BADGE_W),
            (LABEL_DIP, items::color(Ink(r, g, b, 255), 1.0), true),
            Align::Right,
            &panel.badge,
        ),
    ];
    panel_column(&mut out, &panel.left, (PAD, TOP, column));
    panel_column(
        &mut out,
        &panel.right,
        (area.0 / 2.0 + PAD / 2.0, TOP + HEADING_H, column),
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_panel_sets_headings_as_labels_and_readings_in_monospace() {
        let panel = PanelText {
            left: format!("{}\nUI 60 FPS", i18n::tr("debug.title")),
            right: format!("{}\nCPU 4%", i18n::tr("debug.globalUsage")),
            badge: "ok".into(),
            badge_rgb: (1, 2, 3),
        };
        let list = debug(&panel, (480.0, 147.0));
        // Backdrop, badge, then each column's heading and reading.
        assert_eq!(list.len(), 6);
        assert!((list[0].w - 480.0).abs() < 1e-4);
        assert!(list[2].bold && !list[2].mono);
        assert!(list[3].mono && !list[3].bold);
        // The right column starts right of the middle, under the title row.
        assert!(list[4].x > 240.0);
        assert!(list[4].y > list[2].y);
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
