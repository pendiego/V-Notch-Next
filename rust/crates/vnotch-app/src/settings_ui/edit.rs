//! Reads and writes of one row's value on a settings draft. Every write runs the row's `after` hook,
//! so per-control side effects (glass preset to Custom, consent fields) stay with the data.

use vnotch_core::settings::model::NotchSettings;

use super::schema::{Choice, Control, Num, Options, Range, Row, Store, TextKind};
use super::{ai_usage_page, value};
use crate::i18n;

/// Accent swatches: `(AccentColor id, RGB)` in the order of C# `AccentTheme.Swatches`.
pub const ACCENTS: &[(&str, (u8, u8, u8))] = &[
    ("default", (215, 217, 222)),
    ("blue", (139, 168, 200)),
    ("purple", (176, 160, 200)),
    ("pink", (207, 153, 184)),
    ("red", (204, 150, 154)),
    ("orange", (206, 172, 142)),
    ("yellow", (199, 186, 135)),
    ("green", (146, 180, 159)),
    ("teal", (136, 180, 181)),
];

/// Hover/strong variant of each swatch (C# `Swatch.Strong`), same order as [`ACCENTS`].
pub const ACCENTS_STRONG: &[(u8, u8, u8)] = &[
    (228, 230, 235),
    (174, 193, 216),
    (201, 189, 219),
    (222, 183, 205),
    (221, 178, 181),
    (222, 195, 171),
    (217, 206, 168),
    (178, 203, 190),
    (173, 202, 204),
];

/// Index into [`ACCENTS`] of `id` (C# `AccentTheme.GetSwatch`: unknown ids select the default).
#[must_use]
pub fn accent_index(id: &str) -> usize {
    ACCENTS
        .iter()
        .position(|(name, _)| *name == id)
        .unwrap_or(0)
}

fn finish(row: &Row, s: &mut NotchSettings) {
    if let Some(after) = row.after {
        after(s);
    }
}

/// Stored value of a numeric field.
pub fn read_num(num: Num, s: &mut NotchSettings) -> f64 {
    match num {
        Num::Int(f) => f64::from(*f(s)),
        Num::Float(f) => *f(s),
    }
}

/// Value of a slider as displayed (stored × factor), clamped into the displayed range.
pub fn displayed(num: Num, range: Range, s: &mut NotchSettings) -> f64 {
    (read_num(num, s) * range.factor).clamp(range.min, range.max)
}

/// Writes displayed value `shown` of slider `row` (snapped to its step) into the draft.
pub fn set_slider(row: &Row, s: &mut NotchSettings, shown: f64) {
    let Control::Slider(num, range) = row.control else {
        return;
    };
    let t = value::fraction(shown, range.min, range.max);
    let snapped = value::snapped(t, range.min, range.max, range.step);
    let stored = snapped / range.factor;
    match num {
        Num::Int(f) => *f(s) = stored.round() as i32,
        Num::Float(f) => *f(s) = stored,
    }
    finish(row, s);
}

/// Moves slider `row` by `steps` steps (keyboard arrows and page keys).
pub fn nudge_slider(row: &Row, s: &mut NotchSettings, steps: f64) {
    let Control::Slider(num, range) = row.control else {
        return;
    };
    let step = if range.step > 0.0 {
        range.step
    } else {
        (range.max - range.min) / 100.0
    };
    let shown = displayed(num, range, s) + steps * step;
    set_slider(row, s, shown.clamp(range.min, range.max));
}

/// Current state of a toggle row.
pub fn toggled(row: &Row, s: &mut NotchSettings) -> bool {
    match row.control {
        Control::Toggle { field, .. } | Control::Radio(field, _, _) => *field(s),
        _ => false,
    }
}

/// Switches toggle (or radio) `row` to `on`.
pub fn set_toggle(row: &Row, s: &mut NotchSettings, on: bool) {
    match row.control {
        Control::Toggle { set: Some(set), .. } => set(s, on),
        Control::Toggle { field, .. } | Control::Radio(field, _, _) => *field(s) = on,
        _ => return,
    }
    finish(row, s);
}

/// Options of a dropdown row.
#[must_use]
pub fn options(row: &Row, s: &NotchSettings) -> Vec<Choice> {
    let Control::Choice(_, options) = row.control else {
        return Vec::new();
    };
    match options {
        Options::Fixed(list) => list
            .iter()
            .map(|(v, key)| Choice::new(*v, i18n::tr(key)))
            .collect(),
        Options::Languages => i18n::languages()
            .into_iter()
            .map(|l| Choice::new(l.code, l.name))
            .collect(),
        Options::Dynamic(f) => f(s),
    }
}

/// Stored value of a dropdown row as option text.
pub fn choice_value(row: &Row, s: &mut NotchSettings) -> String {
    let Control::Choice(store, _) = row.control else {
        return String::new();
    };
    match store {
        Store::Str(f) => f(s).clone(),
        Store::Int(f) => f(s).to_string(),
        Store::Custom(get, _) => get(s),
    }
}

/// Index of the selected option; unknown values select the first option, as a C# `ComboBox`
/// whose `SelectedIndex` falls back to `0`.
#[must_use]
pub fn selected_index(choices: &[Choice], stored: &str) -> usize {
    choices
        .iter()
        .position(|c| c.value.eq_ignore_ascii_case(stored))
        .unwrap_or(0)
}

/// Writes option `value` of dropdown `row`.
pub fn choose(row: &Row, s: &mut NotchSettings, value: &str) {
    let Control::Choice(store, _) = row.control else {
        return;
    };
    match store {
        Store::Str(f) => value.clone_into(f(s)),
        Store::Int(f) => {
            if let Ok(v) = value.parse() {
                *f(s) = v;
            }
        }
        Store::Custom(_, set) => set(s, value),
    }
    finish(row, s);
}

/// Stored text of a text or secret row.
pub fn text_value(row: &Row, s: &mut NotchSettings) -> String {
    match row.control {
        Control::Text(f, _) => f(s).clone(),
        Control::Secret(f) => f(s).clone().unwrap_or_default(),
        _ => String::new(),
    }
}

/// Why a typed value was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Not a `#RRGGBB` colour (`aiUsage.colorError`).
    Color,
}

/// Writes the typed `text` of a text or secret row: trimmed (C# `.Trim()`), colours normalized
/// to `#RRGGBB` or refused (the previous colour is kept).
///
/// # Errors
/// Returns why a colour was refused.
pub fn set_text(row: &Row, s: &mut NotchSettings, text: &str) -> Result<(), Refused> {
    let trimmed = text.trim();
    match row.control {
        Control::Text(f, TextKind::Color) => {
            let color = ai_usage_page::normalize_hex_color(trimmed).ok_or(Refused::Color)?;
            *f(s) = color;
        }
        Control::Text(f, _) => trimmed.clone_into(f(s)),
        Control::Secret(f) => *f(s) = Some(trimmed.to_owned()),
        _ => return Ok(()),
    }
    finish(row, s);
    Ok(())
}

/// Writes accent `index`.
pub fn set_accent(s: &mut NotchSettings, index: usize) {
    if let Some((id, _)) = ACCENTS.get(index) {
        (*id).clone_into(&mut s.accent_color);
    }
}

/// Writes a reordered token list.
pub fn set_order(row: &Row, s: &mut NotchSettings, items: &[String]) {
    if let Control::Order(list) = row.control {
        (list.store)(s, items);
        finish(row, s);
    }
}

/// Moves item `from` to slot `to` of `items`.
#[must_use]
pub fn moved(mut items: Vec<String>, from: usize, to: usize) -> Vec<String> {
    if from < items.len() && to < items.len() && from != to {
        let item = items.remove(from);
        items.insert(to, item);
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moved_reorders_and_ignores_out_of_range() {
        let v: Vec<String> = ["a", "b", "c"].map(str::to_owned).to_vec();
        assert_eq!(moved(v.clone(), 0, 2), ["b", "c", "a"]);
        assert_eq!(moved(v.clone(), 2, 0), ["c", "a", "b"]);
        assert_eq!(moved(v.clone(), 3, 0), v);
    }

    #[test]
    fn unknown_choice_selects_first_option() {
        let c = vec![Choice::new("a", "A"), Choice::new("b", "B")];
        assert_eq!(selected_index(&c, "B"), 1);
        assert_eq!(selected_index(&c, "zzz"), 0);
    }

    #[test]
    fn accent_palette_matches_csharp_order() {
        assert_eq!(ACCENTS.len(), ACCENTS_STRONG.len());
        assert_eq!(accent_index("teal"), 8);
        assert_eq!(accent_index("Teal"), 0);
    }
}
