//! Keyboard input of the settings window: Tab navigation with a focus ring, text editing with
//! selection and clipboard, shortcut capture, and arrow keys on sliders, dropdowns, radios, swatches,
//! lists and the sidebar.

use super::hotkey::{self, Capture, Mods};
use super::schema::{Control, TextKind};
use super::search::Entry;
use super::textbuf::TextBuf;
use super::ui::{Focus, Part, Reaction, Target, Ui};
use super::{edit, pages::PAGES};
use crate::window_kit::clipboard;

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
    /// F4.
    pub const F4: u32 = 0x73;
}

/// A key press with the modifiers held.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Key {
    /// Virtual-key code.
    pub vk: u32,
    /// Modifiers.
    pub mods: Mods,
}

const PAGE_NOTCHES: f32 = 5.0;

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
        if key.vk == vk::TAB {
            self.tab(key.mods.shift);
            return Reaction::Redraw;
        }
        if let Some(r) = self.key_text(key) {
            return r;
        }
        if let Some((entry, highlight)) = self.open {
            return self.key_dropdown(entry, highlight, key);
        }
        match self.key_focus {
            Some(target) => self.key_target(target, key),
            None => self.key_scroll(key),
        }
    }

    /// Types `c` into the focused text box.
    pub fn text(&mut self, c: char) -> Reaction {
        if c.is_control() {
            return Reaction::None;
        }
        match self.focus {
            Focus::Search => {
                self.query.insert_str(c.encode_utf8(&mut [0; 4]));
                self.after_query_edit();
            }
            Focus::Field(entry) if !is_hotkey(entry) => {
                self.field.insert_str(c.encode_utf8(&mut [0; 4]));
                self.sync_field(false);
            }
            _ => return Reaction::None,
        }
        Reaction::Redraw
    }

    fn after_query_edit(&mut self) {
        self.scroll = 0.0;
        self.open = None;
        self.research();
    }

    fn key_dialog(&mut self, key: Key) -> Reaction {
        match key.vk {
            vk::ESCAPE => self.activate(Target::Confirm(false)),
            vk::RETURN => self.activate(Target::Confirm(true)),
            vk::TAB | vk::LEFT | vk::RIGHT => {
                let yes = self.key_focus == Some(Target::Confirm(true));
                self.key_focus = Some(Target::Confirm(!yes));
                self.focus_visible = true;
                Reaction::Redraw
            }
            vk::SPACE => match self.key_focus {
                Some(Target::Confirm(yes)) => self.activate(Target::Confirm(yes)),
                _ => Reaction::None,
            },
            _ => Reaction::None,
        }
    }

    /// Moves keyboard focus to the next (or previous) focusable target.
    fn tab(&mut self, back: bool) {
        self.blur_field();
        self.open = None;
        self.focus_visible = true;
        self.reveal = true;
        let n = self.focusables.len();
        if n == 0 {
            return;
        }
        let current = self
            .key_focus
            .and_then(|t| self.focusables.iter().position(|f| *f == t));
        let next = match (current, back) {
            (None, false) => 0,
            (None, true) => n - 1,
            (Some(i), false) => (i + 1) % n,
            (Some(i), true) => (i + n - 1) % n,
        };
        let target = self.focusables[next];
        self.key_focus = Some(target);
        match target {
            Target::Search => self.focus = Focus::Search,
            Target::Control(entry, Part::Main)
                if matches!(entry.row().control, Control::Text(..) | Control::Secret(_)) =>
            {
                self.activate(target);
            }
            _ => {}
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

    /// C# `ClipboardHotkey_LostFocus` validation, done at capture time.
    fn capture(&mut self, key: Key) -> Reaction {
        match hotkey::capture(key.vk, key.mods) {
            Capture::Pending => return Reaction::None,
            Capture::Clear => self.field = TextBuf::default(),
            Capture::Shortcut(s) => self.field = TextBuf::new(&s),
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

    // ---- dropdown -----------------------------------------------------------------------------

    fn key_dropdown(&mut self, entry: Entry, highlight: usize, key: Key) -> Reaction {
        let count = edit::options(entry.row(), &self.draft).len();
        let next = match key.vk {
            vk::UP => highlight.saturating_sub(1),
            vk::DOWN => (highlight + 1).min(count.saturating_sub(1)),
            vk::HOME => 0,
            vk::END => count.saturating_sub(1),
            vk::RETURN | vk::SPACE => {
                self.choose(entry, highlight);
                return Reaction::Redraw;
            }
            _ => return Reaction::None,
        };
        self.open = Some((entry, next));
        Reaction::Redraw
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
            _ => self.key_scroll(key),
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
            Control::Choice(..) => self.key_choice(entry, key),
            Control::Radio(..) | Control::Accent => self.key_options(entry, part, key),
            Control::Order(_) | Control::NavTabs | Control::Presets => {
                self.key_list(entry, part, key)
            }
            _ if activate => self.activate(Target::Control(entry, part)),
            _ => self.key_scroll(key),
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

    fn key_choice(&mut self, entry: Entry, key: Key) -> Reaction {
        let choices = edit::options(entry.row(), &self.draft);
        let stored = edit::choice_value(entry.row(), &mut self.draft.clone());
        let current = edit::selected_index(&choices, &stored);
        let open = matches!(key.vk, vk::RETURN | vk::SPACE | vk::F4)
            || (key.vk == vk::DOWN && key.mods.alt);
        if open {
            self.open = Some((entry, current));
            return Reaction::Redraw;
        }
        let next = match key.vk {
            vk::UP => current.saturating_sub(1),
            vk::DOWN => (current + 1).min(choices.len().saturating_sub(1)),
            vk::HOME => 0,
            vk::END => choices.len().saturating_sub(1),
            _ => return Reaction::None,
        };
        if next != current {
            self.choose(entry, next);
        }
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
            Part::Item(i) | Part::Handle(i) => i,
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
        let target = Target::Control(entry, Part::Item(index));
        if !self.focusables.contains(&target) {
            return Reaction::None;
        }
        self.key_focus = Some(target);
        if matches!(entry.row().control, Control::Order(_)) {
            self.activate(target);
        }
        self.reveal = true;
        Reaction::Redraw
    }

    fn key_scroll(&mut self, key: Key) -> Reaction {
        match key.vk {
            vk::UP => self.wheel(1.0),
            vk::DOWN => self.wheel(-1.0),
            vk::PRIOR => self.wheel(PAGE_NOTCHES),
            vk::NEXT => self.wheel(-PAGE_NOTCHES),
            vk::HOME => self.wheel(f32::MAX / 1.0e30),
            vk::END => self.wheel(-f32::MAX / 1.0e30),
            _ => Reaction::None,
        }
    }
}

fn is_hotkey(entry: Entry) -> bool {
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
