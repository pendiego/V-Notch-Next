//! The wizard chrome: the step list shown in the sidebar and the footer button model.

use std::cmp::Ordering;

use crate::i18n;

use super::wizard::{Action, Wizard};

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
    /// The label of a visible step; during an upgrade the steps are renumbered from 01.
    pub(super) fn step_label(&self, key: &str, ordinal: u8) -> String {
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
}

/// Ink of a step as RGBA: the current one brightest, the ones before it dimmer, the ones after
/// dimmest.
pub(super) fn step_color(index: usize, current: usize) -> (u8, u8, u8, u8) {
    match index.cmp(&current) {
        Ordering::Equal => (220, 220, 220, 255),
        Ordering::Less => (255, 255, 255, 153),
        Ordering::Greater => (255, 255, 255, 136),
    }
}
