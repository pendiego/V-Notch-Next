//! Reads and writes of one row's value on a settings draft. Every write runs the row's `after` hook,
//! so per-control side effects (glass preset to Custom, consent fields) stay with the data.

use vnotch_core::settings::model::NotchSettings;

use super::pages::PAGES;
use super::schema::{Choice, Control, Num, Options, Range, Row, Store, TextKind};
use super::{ai_usage_page, value};
use crate::i18n;

/// Accent swatches: `(AccentColor id, RGB)` in the order of C# `AccentTheme.Swatches`.
pub const ACCENTS: &[(&str, (u8, u8, u8))] = &[
    ("default", (107, 155, 255)),
    ("blue", (90, 169, 255)),
    ("purple", (192, 132, 252)),
    ("pink", (244, 114, 182)),
    ("red", (255, 95, 87)),
    ("orange", (255, 159, 67)),
    ("yellow", (255, 178, 36)),
    ("green", (52, 211, 153)),
    ("teal", (45, 212, 191)),
];

/// Hover/strong variant of each swatch (the swatch mixed 20% toward white), same order as [`ACCENTS`].
pub const ACCENTS_STRONG: &[(u8, u8, u8)] = &[
    (137, 175, 255),
    (123, 186, 255),
    (205, 157, 253),
    (246, 142, 197),
    (255, 127, 121),
    (255, 178, 105),
    (255, 193, 80),
    (93, 220, 173),
    (87, 221, 204),
];

/// Index into [`ACCENTS`] of `id` (C# `AccentTheme.GetSwatch`: unknown ids select the default).
#[must_use]
pub fn accent_index(id: &str) -> usize {
    ACCENTS
        .iter()
        .position(|(name, _)| *name == id)
        .unwrap_or(0)
}

/// RGB of accent `id` and of its hover variant (C# `AccentTheme.GetSwatch`).
#[must_use]
pub(super) fn accent_rgb(id: &str) -> ((u8, u8, u8), (u8, u8, u8)) {
    let i = accent_index(id);
    (ACCENTS[i].1, ACCENTS_STRONG[i])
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
    let Control::Choice(store, options) = row.control else {
        return String::new();
    };
    let stored = match store {
        Store::Str(f) => f(s).clone(),
        Store::Int(f) => f(s).to_string(),
        Store::Custom(get, _) => get(s),
    };
    // A language code without a catalog runs in the fallback language: show that one, not the first option.
    let unknown_language = matches!(options, Options::Languages)
        && !i18n::languages()
            .iter()
            .any(|l| l.code.eq_ignore_ascii_case(&stored));
    if unknown_language { i18n::language() } else { stored }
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

/// Per sidebar page: whether one of its rows holds a value other than the default, which the sidebar marks with a dot.
pub(super) fn customized_pages(draft: &mut NotchSettings) -> Vec<bool> {
    let mut defaults = NotchSettings::default();
    PAGES
        .iter()
        .map(|page| {
            page.rows
                .iter()
                .any(|row| row_customized(row, draft, &mut defaults))
        })
        .collect()
}

/// Whether a row's stored value differs from the default. Buttons, presets and status rows store nothing.
fn row_customized(row: &Row, draft: &mut NotchSettings, defaults: &mut NotchSettings) -> bool {
    match row.control {
        Control::Toggle { field, .. } | Control::Radio(field, _, _) => {
            *field(draft) != *field(defaults)
        }
        Control::Slider(Num::Int(field), _) | Control::Choice(Store::Int(field), _) => {
            *field(draft) != *field(defaults)
        }
        Control::Slider(Num::Float(field), _) => {
            (*field(draft) - *field(defaults)).abs() > f64::EPSILON
        }
        Control::Choice(Store::Str(field), _) | Control::Text(field, _) => {
            *field(draft) != *field(defaults)
        }
        Control::Choice(Store::Custom(get, _), _) => get(draft) != get(defaults),
        Control::Secret(field) => {
            field(draft).as_deref().unwrap_or_default() != field(defaults).as_deref().unwrap_or_default()
        }
        Control::Accent => draft.accent_color != defaults.accent_color,
        Control::NavTabs => {
            let tabs = |s: &NotchSettings| (nav_tab_order(s), super::live::visible_nav_tabs(s));
            tabs(draft) != tabs(defaults)
        }
        Control::Order(list) => (list.items)(draft) != (list.items)(defaults),
        _ => false,
    }
}

// ---- shared list helpers (navigation tabs, presets) ---------------------------------------------

/// The full navigation tab order (C# `ResolveFullNavTabOrder` over the supported tabs).
#[must_use]
pub fn nav_tab_order(s: &NotchSettings) -> Vec<String> {
    vnotch_core::platform::nav_tabs::resolve_full_nav_tab_order(
        Some(&s.nav_tab_order),
        Some(&vnotch_core::platform::nav_tabs::NAV_TAB_KEYS),
    )
    .into_iter()
    .filter(|t| NAV_TABS.iter().any(|(k, _)| k.eq_ignore_ascii_case(t)))
    .collect()
}

/// Whether tab `token` shows in the notch: exactly the list the notch builds (`live::visible_nav_tabs`).
#[must_use]
pub fn nav_tab_visible(s: &NotchSettings, token: &str) -> bool {
    value::csv_has_token(&super::live::visible_nav_tabs(s), token)
}

/// Whether `token` is the only tab the notch shows: its checkbox is locked, the notch needs one tab.
pub fn is_last_visible_tab(s: &NotchSettings, token: &str) -> bool {
    nav_tab_visible(s, token)
        && nav_tab_order(s)
            .iter()
            .filter(|t| nav_tab_visible(s, t))
            .count()
            == 1
}

/// Supported navigation tabs and the i18n keys of their names (C# `GetNavTabDefinitions`).
pub(super) const NAV_TABS: [(&str, &str); 12] = [
    ("Media", "nav.media"),
    ("Secondary", "nav.clipboard"),
    ("Timer", "nav.timer"),
    ("AudioMixer", "nav.audio"),
    ("Camera", "nav.camera"),
    ("AiUsage", "nav.aiUsage"),
    ("Controls", "nav.controls"),
    ("Notes", "nav.notes"),
    ("Battery", "nav.battery"),
    ("LocalSend", "nav.localsend"),
    ("Calendar", "nav.calendar"),
    ("Agents", "nav.agents"),
];

/// Selection ids of the preset list rows: the user backup first when one exists, then the presets.
#[must_use]
pub fn preset_ids(has_backup: bool) -> Vec<i32> {
    let mut ids = Vec::with_capacity(5);
    if has_backup {
        ids.push(-2);
    }
    ids.extend(0..4);
    ids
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

    fn with_tabs(visible: &str, hide_camera: bool, module_controls: bool) -> NotchSettings {
        NotchSettings {
            visible_nav_tabs: visible.to_owned(),
            hide_camera,
            module_controls,
            ..NotchSettings::default()
        }
    }

    #[test]
    fn tab_checkboxes_show_what_the_notch_lists() {
        // Camera off the visible list while HideCamera is off: the notch hides it, so the list must not claim it shows.
        let s = with_tabs("Media,Timer", false, true);
        assert!(!nav_tab_visible(&s, "Camera"));
        assert!(nav_tab_visible(&s, "Timer"));
        // Media can be hidden like any other tab.
        let s = with_tabs("Timer", false, true);
        assert!(!nav_tab_visible(&s, "Media"));
        assert!(is_last_visible_tab(&s, "Timer"), "the only tab left is locked");
        assert!(!is_last_visible_tab(&with_tabs("Media,Timer", false, true), "Timer"));
        // A list the overrides leave empty falls back to Media, so the notch keeps a tab.
        let s = with_tabs("Camera", true, true);
        assert!(nav_tab_visible(&s, "Media"));
        assert!(is_last_visible_tab(&s, "Media"));
        // Hide camera and the Controls module override the list.
        let s = with_tabs("Media,Camera,Controls", true, false);
        assert!(!nav_tab_visible(&s, "Camera"));
        assert!(!nav_tab_visible(&s, "Controls"));
    }

    #[test]
    fn the_sidebar_dot_sees_accent_tabs_order_and_keys() {
        let mut s = NotchSettings::default();
        assert!(customized_pages(&mut s).iter().all(|c| !c), "defaults carry no dot");
        let mut s = NotchSettings {
            accent_color: "teal".to_owned(),
            ..NotchSettings::default()
        };
        assert!(customized_pages(&mut s).iter().any(|c| *c), "accent");
        let mut s = NotchSettings {
            visible_nav_tabs: "Media".to_owned(),
            ..NotchSettings::default()
        };
        assert!(customized_pages(&mut s).iter().any(|c| *c), "hidden tabs");
        let mut s = NotchSettings {
            obs_websocket_password: Some("key".to_owned()),
            ..NotchSettings::default()
        };
        assert!(customized_pages(&mut s).iter().any(|c| *c), "OBS password");
    }

    #[test]
    fn notes_is_a_listed_tab() {
        assert!(NAV_TABS.iter().any(|(k, _)| *k == "Notes"));
        let s = NotchSettings::default();
        assert!(nav_tab_order(&s).iter().any(|t| t == "Notes"));
    }
}
