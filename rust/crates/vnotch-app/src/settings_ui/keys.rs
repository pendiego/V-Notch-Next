//! Keyboard input of the settings window: text editing with selection and clipboard, shortcut capture,
//! and the arrow keys of sliders, radios, swatches and lists. Tab and the sidebar search belong to Slint.

use super::hotkey::{self, Capture, Mods, Unusable};
use super::schema::{Control, TextKind};
use super::search::Entry;
use super::textbuf::TextBuf;
use super::tr_fmt;
use super::ui::{Focus, Part, Reaction, Target, Ui};
use super::{edit, pages::PAGES};
use crate::clipboard;
use crate::i18n::tr;

/// Win32 virtual-key codes the window handles.
pub mod vk {
    /// Backspace.
    pub const BACK: u32 = 0x08;
    /// Tab.
    pub const TAB: u32 = 0x09;
    /// Enter.
    pub const RETURN: u32 = 0x0D;
    /// Escape.
    pub const ESCAPE: u32 = 0x1B;
    /// Space.
    pub const SPACE: u32 = 0x20;
    /// Page Up.
    pub const PRIOR: u32 = 0x21;
    /// Page Down.
    pub const NEXT: u32 = 0x22;
    /// End.
    pub const END: u32 = 0x23;
    /// Home.
    pub const HOME: u32 = 0x24;
    /// Left arrow.
    pub const LEFT: u32 = 0x25;
    /// Up arrow.
    pub const UP: u32 = 0x26;
    /// Right arrow.
    pub const RIGHT: u32 = 0x27;
    /// Down arrow.
    pub const DOWN: u32 = 0x28;
    /// Delete.
    pub const DELETE: u32 = 0x2E;
    /// `A`.
    pub const A: u32 = 0x41;
    /// `C`.
    pub const C: u32 = 0x43;
    /// `F`.
    pub const F: u32 = 0x46;
    /// `V`.
    pub const V: u32 = 0x56;
    /// `X`.
    pub const X: u32 = 0x58;
}

/// A key press with the modifiers held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Key {
    /// Virtual-key code.
    pub vk: u32,
    /// Modifiers.
    pub mods: Mods,
}

impl Ui {
    /// Handles a key press.
    pub fn key(&mut self, key: Key) -> Reaction {
        if self.confirm.is_some() {
            return self.key_dialog(key);
        }
        if key.vk == vk::ESCAPE {
            return self.escape();
        }
        if key.vk == vk::F && key.mods.ctrl {
            self.blur_field();
            self.focus = Focus::Search;
            self.query.select_all();
            return Reaction::Redraw;
        }
        if let Some(r) = self.key_text(key) {
            return r;
        }
        match self.key_focus {
            Some(target) => self.key_target(target, key),
            None => Reaction::None,
        }
    }

    fn after_query_edit(&mut self) {
        self.research();
    }

    fn key_dialog(&mut self, key: Key) -> Reaction {
        match key.vk {
            vk::ESCAPE => self.activate(Target::Confirm(false)),
            vk::RETURN => self.activate(Target::Confirm(true)),
            vk::TAB | vk::LEFT | vk::RIGHT => {
                let yes = self.key_focus == Some(Target::Confirm(true));
                self.key_focus = Some(Target::Confirm(!yes));
                Reaction::Redraw
            }
            vk::SPACE => match self.key_focus {
                Some(Target::Confirm(yes)) => self.activate(Target::Confirm(yes)),
                _ => Reaction::None,
            },
            _ => Reaction::None,
        }
    }

    // ---- text ---------------------------------------------------------------------------------

    fn key_text(&mut self, key: Key) -> Option<Reaction> {
        match self.focus {
            Focus::None => None,
            Focus::Field(entry) if is_hotkey(entry) => Some(self.capture(key)),
            Focus::Search => {
                if key.vk == vk::RETURN {
                    self.focus = Focus::None;
                    return Some(Reaction::Redraw);
                }
                let changed = edit_text(&mut self.query, key)?;
                if changed {
                    self.after_query_edit();
                }
                Some(Reaction::Redraw)
            }
            Focus::Field(_) => {
                if key.vk == vk::RETURN {
                    self.blur_field();
                    return Some(Reaction::Redraw);
                }
                let changed = edit_text(&mut self.field, key)?;
                if changed {
                    self.sync_field(false);
                }
                Some(Reaction::Redraw)
            }
        }
    }

    /// Whether the focused shortcut field accepts a lone key or side-specific modifier (voice typing).
    fn lone_key_ok(&self) -> bool {
        matches!(
            self.focus,
            Focus::Field(e) if matches!(e.row().label, "settings.speech.ptt" | "settings.speech.hotkey")
        )
    }

    /// C# `ClipboardHotkey_LostFocus` validation, done at capture time.
    fn capture(&mut self, key: Key) -> Reaction {
        let lone_key_ok = self.lone_key_ok();
        let lone = (0xA0..=0xA5).contains(&key.vk);
        let held = [key.mods.ctrl, key.mods.alt, key.mods.shift, key.mods.win]
            .into_iter()
            .filter(|on| *on)
            .count();
        self.lone = (lone_key_ok && lone && held == 1).then_some(key.vk);
        match hotkey::capture(key.vk, key.mods, lone_key_ok) {
            Capture::Pending => {
                if key.mods == hotkey::Mods::default() {
                    return Reaction::None;
                }
                self.field = TextBuf::new(&hotkey::preview(key.mods));
                return Reaction::Redraw;
            }
            Capture::Clear => self.field = TextBuf::default(),
            Capture::Shortcut(s) => return self.accept_shortcut(&s),
            Capture::Invalid if key.vk == vk::RETURN => {
                self.blur_field();
                return Reaction::Redraw;
            }
            Capture::Invalid => {
                self.refuse_field("clipboard.invalidHotkey");
                return Reaction::Redraw;
            }
        }
        self.sync_field(true);
        Reaction::Redraw
    }

    /// Accepts gesture `s` in the focused shortcut field, unless it is unusable.
    fn accept_shortcut(&mut self, s: &str) -> Reaction {
        if let Some(why) = self.unusable_shortcut(s) {
            let note = match why {
                Unusable::Reserved => tr("settings.hotkey.reserved"),
                Unusable::Taken(label) => tr_fmt("settings.hotkey.taken", &[&tr(label)]),
            };
            self.refuse_field_text(note);
            return Reaction::Redraw;
        }
        self.field = TextBuf::new(s);
        self.sync_field(true);
        Reaction::Redraw
    }

    /// Handles a key release in a shortcut field: a lone modifier held since the key down is accepted.
    pub fn key_up(&mut self, vk: u32) -> Reaction {
        if self.lone.take() != Some(vk) || !self.lone_key_ok() {
            return Reaction::None;
        }
        let Some(name) = crate::notch::hotkey::lone_modifier_name(vk) else {
            return Reaction::None;
        };
        self.accept_shortcut(name)
    }

    /// Why `gesture` cannot go into the focused shortcut field: reserved by Windows or used by another shortcut.
    fn unusable_shortcut(&self, gesture: &str) -> Option<Unusable> {
        let Focus::Field(entry) = self.focus else {
            return None;
        };
        let mut scratch = self.draft.clone();
        let mut others: Vec<(&'static str, String)> = hotkey::FIXED
            .iter()
            .map(|(label, g)| (*label, (*g).to_owned()))
            .collect();
        for (page, rows) in PAGES.iter().enumerate() {
            for (row, r) in rows.rows.iter().enumerate() {
                if let Control::Text(field, TextKind::Hotkey) = r.control
                    && (Entry { page, row }) != entry
                    // A switched-off Spotlight registers nothing (`spotlight_ui::hotkey_gesture`).
                    && (self.draft.spotlight_enabled || r.label != "settings.spotlight.hotkey")
                {
                    others.push((r.label, field(&mut scratch).clone()));
                }
            }
        }
        hotkey::unusable(gesture, &others)
    }

    // ---- focused control ----------------------------------------------------------------------

    fn key_target(&mut self, target: Target, key: Key) -> Reaction {
        let activate = matches!(key.vk, vk::RETURN | vk::SPACE);
        match target {
            Target::Nav(i) => self.key_nav(i, key),
            Target::Control(entry, part) if self.enabled(entry) => {
                self.key_control(entry, part, key)
            }
            _ if activate => self.activate(target),
            _ => Reaction::None,
        }
    }

    fn key_nav(&mut self, index: usize, key: Key) -> Reaction {
        let next = match key.vk {
            vk::UP => index.saturating_sub(1),
            vk::DOWN => (index + 1).min(PAGES.len() - 1),
            vk::RETURN | vk::SPACE => index,
            _ => return Reaction::None,
        };
        self.key_focus = Some(Target::Nav(next));
        self.activate(Target::Nav(next))
    }

    fn key_control(&mut self, entry: Entry, part: Part, key: Key) -> Reaction {
        let activate = matches!(key.vk, vk::RETURN | vk::SPACE);
        match entry.row().control {
            Control::Slider(..) => self.key_slider(entry, key),
            Control::Radio(..) | Control::Accent => self.key_options(entry, part, key),
            Control::Order(_) | Control::NavTabs | Control::Presets => {
                self.key_list(entry, part, key)
            }
            _ if activate => self.activate(Target::Control(entry, part)),
            _ => Reaction::None,
        }
    }

    fn key_slider(&mut self, entry: Entry, key: Key) -> Reaction {
        let row = entry.row();
        let Control::Slider(_, range) = row.control else {
            return Reaction::None;
        };
        match key.vk {
            vk::LEFT | vk::DOWN => edit::nudge_slider(row, &mut self.draft, -1.0),
            vk::RIGHT | vk::UP => edit::nudge_slider(row, &mut self.draft, 1.0),
            vk::PRIOR => edit::nudge_slider(row, &mut self.draft, 10.0),
            vk::NEXT => edit::nudge_slider(row, &mut self.draft, -10.0),
            vk::HOME => edit::set_slider(row, &mut self.draft, range.min),
            vk::END => edit::set_slider(row, &mut self.draft, range.max),
            _ => return Reaction::None,
        }
        self.commit_draft();
        Reaction::Redraw
    }

    fn key_options(&mut self, entry: Entry, part: Part, key: Key) -> Reaction {
        let count = match entry.row().control {
            Control::Radio(..) => 2,
            _ => edit::ACCENTS.len(),
        };
        let current = match part {
            Part::Option(i) => i,
            _ => 0,
        };
        let next = match key.vk {
            vk::LEFT | vk::UP => current.saturating_sub(1),
            vk::RIGHT | vk::DOWN => (current + 1).min(count - 1),
            vk::RETURN | vk::SPACE => current,
            _ => return Reaction::None,
        };
        let target = Target::Control(entry, Part::Option(next));
        self.key_focus = Some(target);
        self.activate(target)
    }

    fn key_list(&mut self, entry: Entry, part: Part, key: Key) -> Reaction {
        let current = match part {
            Part::Item(i) => i,
            _ => self.selected_item(entry),
        };
        match key.vk {
            vk::UP | vk::DOWN if key.mods.alt => {
                self.focus_item(entry, current);
                self.step_item(entry, if key.vk == vk::UP { -1 } else { 1 });
                let moved = self.selected_item(entry);
                self.key_focus = Some(Target::Control(entry, Part::Item(moved)));
                Reaction::Redraw
            }
            vk::UP => self.focus_item(entry, current.saturating_sub(1)),
            vk::DOWN => self.focus_item(entry, current + 1),
            vk::RETURN | vk::SPACE => self.activate(Target::Control(entry, Part::Item(current))),
            _ => Reaction::None,
        }
    }

    fn focus_item(&mut self, entry: Entry, index: usize) -> Reaction {
        if index >= self.list_len(entry) {
            return Reaction::None;
        }
        let target = Target::Control(entry, Part::Item(index));
        self.key_focus = Some(target);
        if matches!(entry.row().control, Control::Order(_)) {
            self.activate(target);
        }
        Reaction::Redraw
    }
}

pub(super) fn is_hotkey(entry: Entry) -> bool {
    matches!(entry.row().control, Control::Text(_, TextKind::Hotkey))
}

/// Applies an editing key to `buf`; `None` when the key is not an editing key, else whether the
/// text changed.
fn edit_text(buf: &mut TextBuf, key: Key) -> Option<bool> {
    let (shift, ctrl) = (key.mods.shift, key.mods.ctrl);
    let before = buf.text().to_owned();
    match key.vk {
        vk::BACK => buf.backspace(),
        vk::DELETE => buf.delete(),
        vk::LEFT if ctrl => buf.word_left(shift),
        vk::RIGHT if ctrl => buf.word_right(shift),
        vk::LEFT => buf.left(shift),
        vk::RIGHT => buf.right(shift),
        vk::HOME => buf.home(shift),
        vk::END => buf.end(shift),
        vk::A if ctrl => buf.select_all(),
        vk::C if ctrl => {
            let _ = clipboard::set_text(&buf.selected_text());
        }
        vk::X if ctrl => {
            if clipboard::set_text(&buf.selected_text()) {
                buf.delete_selection();
            }
        }
        vk::V if ctrl => {
            if let Some(text) = clipboard::get_text() {
                buf.insert_str(text.lines().next().unwrap_or_default());
            }
        }
        _ => return None,
    }
    Some(buf.text() != before)
}

#[cfg(test)]
mod tests {
    use vnotch_core::settings::model::NotchSettings;

    use super::*;

    fn behavior_entry(label: &str) -> Entry {
        let page = PAGES.iter().position(|p| p.id == "behavior").unwrap();
        let row = PAGES[page]
            .rows
            .iter()
            .position(|r| r.label == label)
            .unwrap();
        Entry { page, row }
    }

    fn any_entry(label: &str) -> Entry {
        for (page, p) in PAGES.iter().enumerate() {
            if let Some(row) = p.rows.iter().position(|r| r.label == label) {
                return Entry { page, row };
            }
        }
        panic!("no row {label}");
    }

    fn type_shortcut(label: &str, vk: u32) -> (Ui, Entry) {
        let entry = behavior_entry(label);
        let mut ui = Ui::new(entry.page, NotchSettings::default(), std::ptr::null_mut());
        ui.focus = Focus::Field(entry);
        ui.field = TextBuf::default();
        let mods = Mods {
            ctrl: true,
            alt: true,
            shift: true,
            win: false,
        };
        ui.key(Key { vk, mods });
        (ui, entry)
    }

    #[test]
    fn plain_text_ending_in_an_ellipsis_is_saved() {
        let entry = behavior_entry("settings.searchUrl");
        let mut ui = Ui::new(entry.page, NotchSettings::default(), std::ptr::null_mut());
        ui.focus = Focus::Field(entry);
        ui.field = TextBuf::new("https://example.com/?q=%s…");
        ui.sync_field(true);
        assert_eq!(ui.draft.search_url, "https://example.com/?q=%s…");
    }

    #[test]
    fn a_shortcut_another_row_already_has_is_refused() {
        // Ctrl+Alt+Shift+V is the plain-text paste default; the capture row may not take it.
        let (ui, entry) = type_shortcut("settings.capture.areaHotkey", 0x56);
        assert_eq!(ui.draft.capture_area_hotkey, "Ctrl+Alt+Shift+S");
        assert!(ui.notice(entry).is_some());
        // Ctrl+Alt+Shift+N belongs to the Notes page, whatever the settings say.
        let (ui, _) = type_shortcut("settings.capture.areaHotkey", 0x4E);
        assert_eq!(ui.draft.capture_area_hotkey, "Ctrl+Alt+Shift+S");
    }

    #[test]
    fn a_switched_off_spotlight_does_not_hold_its_shortcut() {
        let entry = behavior_entry("settings.capture.areaHotkey");
        let key = Key {
            vk: 0x4B,
            mods: Mods {
                ctrl: true,
                alt: true,
                shift: true,
                win: false,
            },
        };
        for (enabled, expected) in [(true, "Ctrl+Alt+Shift+S"), (false, "Ctrl+Alt+Shift+K")] {
            let mut settings = NotchSettings::default();
            settings.spotlight_hotkey = "Ctrl+Alt+Shift+K".to_owned();
            settings.spotlight_enabled = enabled;
            let mut ui = Ui::new(entry.page, settings, std::ptr::null_mut());
            ui.focus = Focus::Field(entry);
            ui.field = TextBuf::default();
            ui.key(key);
            assert_eq!(ui.draft.capture_area_hotkey, expected);
        }
    }

    #[test]
    fn a_free_shortcut_is_stored() {
        let (ui, entry) = type_shortcut("settings.capture.areaHotkey", 0x42);
        assert_eq!(ui.draft.capture_area_hotkey, "Ctrl+Alt+Shift+B");
        assert!(ui.notice(entry).is_none());
    }

    #[test]
    fn a_lone_right_ctrl_is_stored_on_release_for_voice_typing() {
        let entry = any_entry("settings.speech.ptt");
        let mut ui = Ui::new(entry.page, NotchSettings::default(), std::ptr::null_mut());
        ui.focus = Focus::Field(entry);
        let ctrl = Mods {
            ctrl: true,
            ..Mods::default()
        };
        ui.key(Key { vk: 0xA3, mods: ctrl });
        assert_eq!(ui.key_up(0xA3), Reaction::Redraw);
        assert_eq!(ui.draft.speech_to_text_ptt_hotkey, "RightCtrl");
    }

    #[test]
    fn a_key_during_right_ctrl_makes_an_ordinary_chord() {
        let entry = any_entry("settings.speech.ptt");
        let mut ui = Ui::new(entry.page, NotchSettings::default(), std::ptr::null_mut());
        ui.focus = Focus::Field(entry);
        let ctrl = Mods {
            ctrl: true,
            ..Mods::default()
        };
        ui.key(Key { vk: 0xA3, mods: ctrl });
        ui.key(Key { vk: 0x44, mods: ctrl });
        assert_eq!(ui.key_up(0xA3), Reaction::None);
        assert_eq!(ui.draft.speech_to_text_ptt_hotkey, "Ctrl+D");
    }

    #[test]
    fn a_lone_right_ctrl_is_ignored_outside_voice_typing() {
        let entry = any_entry("settings.clipboardHotkey");
        let mut ui = Ui::new(entry.page, NotchSettings::default(), std::ptr::null_mut());
        ui.focus = Focus::Field(entry);
        let before = ui.draft.clipboard_hotkey.clone();
        let ctrl = Mods {
            ctrl: true,
            ..Mods::default()
        };
        ui.key(Key { vk: 0xA3, mods: ctrl });
        assert_eq!(ui.key_up(0xA3), Reaction::None);
        assert_eq!(ui.draft.clipboard_hotkey, before);
    }
}
