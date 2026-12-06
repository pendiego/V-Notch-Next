//! The wizard chrome: the step list in the sidebar and the footer buttons with their hit areas.

use std::cmp::Ordering;

use vnotch_core::branding::DISPLAY_NAME;
use windows::core::Result;

use crate::draw::{Color, DrawCx};
use crate::i18n;

use super::geom::{
    DIM, FOOTER_Y, INK, LINE, PANEL, PRIMARY_W, Rect, SECONDARY_W, View, WIDTH, footer_slots,
};
use super::paint;
use super::text::{self, Face, Style};
use super::wizard::{Action, Wizard};

/// The sidebar panel.
const SIDEBAR: Rect = Rect::new(12.0, 12.0, 142.0, 312.0);
/// Width of the sidebar text.
const SIDEBAR_TEXT_W: f32 = 118.0;
/// Top of the step list.
const STEPS_Y: f32 = 100.0;
/// Distance between two steps.
const STEP_STEP: f32 = 22.0;

/// A footer button as the state asks for it.
#[derive(Debug, Clone)]
pub struct FooterButton {
    /// What pressing the button does.
    pub action: Action,
    /// The label, already translated.
    pub label: String,
    /// Whether the button is the primary (white) one.
    pub primary: bool,
    /// Whether the button responds.
    pub enabled: bool,
}

impl FooterButton {
    /// A footer button.
    #[must_use]
    pub fn new(action: Action, label: String, enabled: bool) -> Self {
        Self {
            action,
            label,
            primary: action == Action::Next,
            enabled,
        }
    }
}

impl Wizard {
    /// Draws the sidebar: the application name and the steps of the active mode.
    pub(super) fn draw_sidebar(&self, cx: &DrawCx<'_>, view: View) -> Result<()> {
        paint::fill(cx, view, SIDEBAR, 14.0, PANEL)?;
        let heading = Style::new(16.0, 20.0, Face::Bold, INK);
        text::draw(
            cx,
            view,
            DISPLAY_NAME,
            heading,
            (30.0, 30.0),
            SIDEBAR_TEXT_W,
        )?;
        let tagline = i18n::tr("setup.tagline");
        let tagline_style = Style::new(10.5, 14.0, Face::Semibold, DIM);
        text::draw(
            cx,
            view,
            &tagline,
            tagline_style,
            (30.0, 54.0),
            SIDEBAR_TEXT_W,
        )?;
        let current = self.current();
        let mut y = STEPS_Y;
        for step in self.model.steps.iter().filter(|step| step.visible) {
            let label = self.step_label(step.key, step.visible_ordinal);
            let color = step_color(usize::from(step.index), current);
            let style = Style::new(11.5, 16.0, Face::Bold, color);
            text::draw(cx, view, &label, style, (30.0, y), SIDEBAR_TEXT_W)?;
            y += STEP_STEP;
        }
        Ok(())
    }

    /// The label of a visible step; during an upgrade the steps are renumbered from 01.
    fn step_label(&self, key: &str, ordinal: u8) -> String {
        let label = i18n::tr(&format!("setup.step.{key}"));
        let numbered = label
            .as_bytes()
            .get(..2)
            .is_some_and(|pair| pair.iter().all(u8::is_ascii_digit));
        if self.is_upgrade() && numbered {
            format!("{ordinal:02}{}", &label[2..])
        } else {
            label
        }
    }

    /// Draws the footer: a hairline and the buttons of the current state.
    pub(super) fn draw_footer(&self, cx: &DrawCx<'_>, view: View) -> Result<()> {
        paint::fill(cx, view, Rect::new(0.0, FOOTER_Y, WIDTH, 1.0), 0.0, LINE)?;
        for (rect, button) in self.footer_layout() {
            let label = button.label.as_str();
            paint::button(cx, view, rect, (label, button.primary, button.enabled))?;
        }
        Ok(())
    }

    /// The action of the footer button under the content point `(x, y)`, if any.
    pub(super) fn footer_at(&self, x: f32, y: f32) -> Option<Action> {
        if y < FOOTER_Y {
            return None;
        }
        self.footer_layout()
            .into_iter()
            .find(|(rect, _)| rect.contains(x, y))
            .map(|(_, button)| button.action)
    }

    fn footer_layout(&self) -> Vec<(Rect, FooterButton)> {
        let buttons = self.footer_buttons();
        let widths: Vec<f32> = buttons
            .iter()
            .map(|button| {
                if button.primary {
                    PRIMARY_W
                } else {
                    SECONDARY_W
                }
            })
            .collect();
        footer_slots(&widths).into_iter().zip(buttons).collect()
    }
}

/// Ink of a step: the current one brightest, the ones before it dimmer, the ones after dimmest.
fn step_color(index: usize, current: usize) -> Color {
    match index.cmp(&current) {
        Ordering::Equal => Color(220, 220, 220, 255),
        Ordering::Less => Color(255, 255, 255, 153),
        Ordering::Greater => Color(255, 255, 255, 136),
    }
}
