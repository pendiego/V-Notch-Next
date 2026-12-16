//! The coding-agent parts of the notch on Slint (`ui/notch/pages/agents.slint`): the ask card's content and the folded
//! pill's glance. The layout is the one the former `widgets/agent_card.rs` and `agents_glance.rs` draw (the card's own
//! geometry from `crate::agents::card`, colours from the theme); these functions only convert it. The banner queue
//! mounts `AgentCardView` and the pill mounts `AgentGlanceView`.

#![allow(
    dead_code,
    reason = "the banner and pill ports mount these views and call these converters"
)]

use slint::{Color, ModelRc, VecModel};
use vnotch_core::agents::board::Status;
use vnotch_core::agents::card::{BODY_FONT, BODY_LINE, HEADER_GAP, HEADER_HEIGHT, SIDE, Tone};

use crate::agents::glance::Glance;
use crate::banner::{AgentButton, AgentCard};
use crate::draw::Color as Ink;
use crate::slint_ui::generated::{AgentButtonView, AgentCardData, AgentGlanceData, AgentLine};
use crate::{i18n, theme};

const HEADER_FONT: f32 = 11.5;
const BUTTON_SIDE_PAD: f32 = 10.0;
const ACCENT_INK: Ink = Ink(0x0B, 0x0B, 0x0F, 255);
const DANGER_FILL: Ink = Ink(0xFF, 0x5A, 0x52, 0x33);
const PLAIN_FILL: Ink = Ink(255, 255, 255, 0x1F);
const AMBER: Ink = Ink(0xF5, 0xB8, 0x4B, 255);
const GREEN: Ink = Ink(0x30, 0xD1, 0x58, 255);

/// A theme colour for Slint.
fn paint(c: Ink) -> Color {
    Color::from_argb_u8(c.3, c.0, c.1, c.2)
}

/// Cuts `name` with an ellipsis so it roughly fits `width` DIPs at `size` (the notch's estimate, not a measure).
fn ellipsize(name: &str, size: f32, width: f32) -> String {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a character budget from a positive width"
    )]
    let max_chars = (width / (size * 0.56)).max(0.0) as usize;
    if name.chars().count() <= max_chars {
        return name.to_owned();
    }
    let kept: String = name.chars().take(max_chars.saturating_sub(1)).collect();
    format!("{kept}\u{2026}")
}

/// Fill and ink of a button: the affirmative and selected ones are solid accent, refusals are tinted red.
fn button_style(tone: Tone, selected: bool) -> (Ink, Ink) {
    match (tone, selected) {
        (_, true) | (Tone::Accent, _) => (theme::accent(), ACCENT_INK),
        (Tone::Danger, false) => (DANGER_FILL, theme::danger()),
        (Tone::Plain, false) => (PLAIN_FILL, theme::ink()),
    }
}

#[allow(
    clippy::cast_possible_truncation,
    reason = "card geometry in DIPs fits in f32"
)]
fn button_view(button: &AgentButton) -> AgentButtonView {
    let r = button.rect;
    let (fill, ink) = button_style(button.tone, button.selected);
    AgentButtonView {
        x: r.x as f32,
        y: r.y as f32,
        w: r.w as f32,
        h: r.h as f32,
        label: ellipsize(
            &button.label,
            BODY_FONT as f32,
            r.w as f32 - BUTTON_SIDE_PAD,
        )
        .into(),
        fill: paint(fill),
        ink: paint(ink),
    }
}

/// The ask card's header, body lines and buttons for `card`, in the card's own coordinates. The buttons keep the
/// order of `card.buttons`, so the index a press reports is the index into it.
#[allow(
    clippy::cast_possible_truncation,
    reason = "card geometry in DIPs fits in f32"
)]
pub(crate) fn card_data(card: &AgentCard) -> AgentCardData {
    let top = card.shape.content_top;
    let inner = card.shape.width - 2.0 * SIDE;
    let body: Vec<AgentLine> = card
        .body
        .iter()
        .enumerate()
        .map(|(i, line)| AgentLine {
            y: (top + HEADER_HEIGHT + HEADER_GAP + BODY_LINE * (i as f64 + 0.5)) as f32,
            text: line.as_str().into(),
        })
        .collect();
    AgentCardData {
        header: ellipsize(&card.header, HEADER_FONT, inner as f32).into(),
        header_y: (top + HEADER_HEIGHT / 2.0) as f32,
        body: ModelRc::new(VecModel::from(body)),
        buttons: ModelRc::new(VecModel::from(
            card.buttons.iter().map(button_view).collect::<Vec<_>>(),
        )),
    }
}

/// The pill glance for `glance`: its dot colour, its localized status and the busy-session count when there are
/// several. `None` for an idle board, which draws nothing.
pub(crate) fn glance_data(glance: &Glance) -> Option<AgentGlanceData> {
    let (dot, key) = match glance.status {
        Status::NeedsAttention => (AMBER, "agents.needsYou"),
        Status::Working => (theme::accent(), "agents.working"),
        Status::Done => (GREEN, "agents.done"),
        Status::Idle => return None,
    };
    Some(AgentGlanceData {
        label: i18n::tr(key).as_str().into(),
        dot: paint(dot),
        count: if glance.active > 1 {
            glance.active.to_string().into()
        } else {
            slint::SharedString::new()
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_text_is_cut_with_an_ellipsis_and_short_text_is_kept() {
        assert_eq!(ellipsize("short", 11.5, 300.0), "short");
        let cut = ellipsize("a very long project name here", 11.5, 60.0);
        assert!(
            cut.ends_with('\u{2026}') && cut.chars().count() < 29,
            "{cut}"
        );
    }

    #[test]
    fn accent_and_selected_buttons_are_solid_and_refusals_tinted() {
        let tuple = |c: Ink| (c.0, c.1, c.2, c.3);
        assert_eq!(
            tuple(button_style(Tone::Accent, false).1),
            tuple(ACCENT_INK)
        );
        assert_eq!(tuple(button_style(Tone::Plain, true).1), tuple(ACCENT_INK));
        assert_eq!(
            tuple(button_style(Tone::Danger, false).0),
            tuple(DANGER_FILL)
        );
        assert_eq!(tuple(button_style(Tone::Plain, false).0), tuple(PLAIN_FILL));
    }

    #[test]
    fn the_glance_counts_only_several_sessions_and_hides_when_idle() {
        let one = Glance {
            status: Status::Working,
            active: 1,
        };
        assert_eq!(glance_data(&one).map(|g| g.count.is_empty()), Some(true));
        let many = Glance {
            status: Status::NeedsAttention,
            active: 3,
        };
        assert_eq!(
            glance_data(&many).map(|g| g.count.to_string()),
            Some("3".to_owned())
        );
        let idle = Glance {
            status: Status::Idle,
            active: 0,
        };
        assert!(glance_data(&idle).is_none());
    }
}
