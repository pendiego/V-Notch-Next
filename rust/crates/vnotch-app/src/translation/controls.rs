//! Keyboard and pointer input for the translation window.

use vnotch_core::translation::SUPPORTED_LANGUAGE_CODES;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    VK_BACK, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_LEFT, VK_RETURN, VK_RIGHT, VK_TAB,
    VK_UP,
};

use crate::i18n::tr;
use crate::log;
use crate::window_kit::clipboard;
use crate::window_kit::input;
use crate::window_kit::popup::{Host, Modifiers, MouseKind};

use super::Translation;
use super::models::Action;
use super::status::{Status, Tone};
use super::view;

/// Virtual-key code of `A`.
const KEY_A: u16 = 0x41;
/// Virtual-key code of `C`.
const KEY_C: u16 = 0x43;
/// Virtual-key code of `D`.
const KEY_D: u16 = 0x44;
/// Virtual-key code of `O`.
const KEY_O: u16 = 0x4F;
/// Virtual-key code of `P`.
const KEY_P: u16 = 0x50;
/// Virtual-key code of `V`.
const KEY_V: u16 = 0x56;
/// Virtual-key code of `X`.
const KEY_X: u16 = 0x58;

/// Puts `text` on the clipboard, logging a refusal; returns whether it was stored.
fn to_clipboard(text: &str) -> bool {
    let stored = clipboard::set_text(text);
    if !stored {
        log::error("TRANSLATION", "clipboard refused the text");
    }
    stored
}

impl Translation {
    /// Handles a key press: plain keys edit or move, Ctrl keys run commands.
    pub(super) fn on_key(&mut self, host: Host, key: u16, mods: Modifiers) {
        if mods.ctrl {
            self.on_ctrl_key(key, mods.shift);
        } else {
            self.on_plain_key(host, key, mods.shift);
        }
        self.follow_caret();
    }

    fn on_plain_key(&mut self, host: Host, key: u16, shift: bool) {
        match key {
            VK_ESCAPE => host.hide(),
            VK_RETURN if shift => self.input.insert_str("\n"),
            VK_RETURN => self.submit(host),
            VK_BACK => self.input.backspace(),
            VK_DELETE => self.input.delete_forward(),
            VK_LEFT => self.input.move_left(shift),
            VK_RIGHT => self.input.move_right(shift),
            VK_UP => self.move_vertically(-1, shift),
            VK_DOWN => self.move_vertically(1, shift),
            VK_HOME => self.input.move_home(shift),
            VK_END => self.input.move_end(shift),
            _ => {}
        }
    }

    fn on_ctrl_key(&mut self, key: u16, shift: bool) {
        match key {
            VK_TAB => self.cycle_target(),
            VK_BACK => self.input.delete_word_back(),
            VK_LEFT => self.input.move_word_left(shift),
            VK_RIGHT => self.input.move_word_right(shift),
            KEY_A => self.input.select_all(),
            KEY_C if shift => self.copy_result(),
            KEY_C => self.copy_selection(),
            KEY_X => self.cut_selection(),
            KEY_V => self.paste(),
            KEY_D => self.run_action(Action::Download),
            KEY_O => self.run_action(Action::Import),
            KEY_P => self.run_action(Action::Format),
            _ => {}
        }
    }

    /// Inserts a typed character at the caret.
    pub(super) fn on_char(&mut self, c: char) {
        let mut buf = [0; 4];
        self.insert_text(c.encode_utf8(&mut buf));
    }

    /// Inserts `text` (typed, or committed by an input method) at the caret.
    pub(super) fn insert_text(&mut self, text: &str) {
        self.input.insert_str(text);
        self.follow_caret();
    }

    /// Handles a pointer event in DIPs: placing and extending the caret, or copying the result.
    pub(super) fn on_mouse(&mut self, kind: MouseKind, point: (f32, f32), shift: bool) {
        let (x, y) = point;
        match kind {
            MouseKind::Down => self.on_press(x, y, shift),
            MouseKind::Drag if self.dragging => self.place_caret_at(x, y, true),
            MouseKind::Drag | MouseKind::Move => {}
            MouseKind::Up => self.dragging = false,
        }
        self.follow_caret();
    }

    fn on_press(&mut self, x: f32, y: f32, shift: bool) {
        if self.press_button(x, y) {
            return;
        }
        if view::contains(view::INPUT_BOX, x, y) {
            self.dragging = true;
            self.place_caret_at(x, y, shift);
        } else if view::contains(view::RESULT_BOX, x, y) {
            self.copy_result();
        }
    }

    fn place_caret_at(&mut self, x: f32, y: f32, extend: bool) {
        let origin = view::input_origin(self.input_scroll);
        let field = view::input_field(
            &self.input,
            view::PLACEHOLDER_TEXT,
            self.caret_visible,
            None,
        );
        let at = input::hit(&field, origin, x, y).ok();
        if let Some(at) = at {
            self.input.place_caret(at, extend);
        }
    }

    fn move_vertically(&mut self, direction: i32, extend: bool) {
        let field = view::input_field(
            &self.input,
            view::PLACEHOLDER_TEXT,
            self.caret_visible,
            None,
        );
        let target = input::vertical_target(&field, direction).ok();
        if let Some(at) = target {
            self.input.place_caret(at, extend);
        }
    }

    /// Scrolls the result by `delta` DIPs, clamped to its content.
    pub(super) fn scroll_result(&mut self, delta: f32) {
        let content = self.result_content_height().unwrap_or(0.0);
        let max = (content - view::RESULT_INNER.3).max(0.0);
        self.result_scroll = (self.result_scroll + delta).clamp(0.0, max);
    }

    /// Moves the target language to the next supported code, cancelling any running translation.
    fn cycle_target(&mut self) {
        let codes = &SUPPORTED_LANGUAGE_CODES;
        let current = codes.iter().position(|code| *code == self.target.as_str());
        let next = codes[current.map_or(0, |i| (i + 1) % codes.len())];
        next.clone_into(&mut self.target);
        self.cancel_translation();
        self.clear_result();
        log::info("TRANSLATION", &format!("target language set to {next}"));
    }

    /// Copies the selected input text; with no selection nothing is copied.
    fn copy_selection(&self) {
        let text = self.input.selected_text();
        if !text.is_empty() && to_clipboard(text) {
            log::info("TRANSLATION", "selection copied");
        }
    }

    /// Cuts the selected input text to the clipboard; the text stays when the clipboard refuses it.
    fn cut_selection(&mut self) {
        let text = self.input.selected_text().to_owned();
        if !text.is_empty() && to_clipboard(&text) {
            self.input.take_selection();
        }
    }

    fn paste(&mut self) {
        let Some(text) = clipboard::get_text() else {
            return;
        };
        self.input.insert_str(&text.replace("\r\n", "\n"));
    }

    /// Copies the translation result, if there is one.
    pub(super) fn copy_result(&mut self) {
        let Some(shown) = self.result.as_ref() else {
            return;
        };
        if to_clipboard(&shown.raw) {
            log::info("TRANSLATION", "result copied");
            self.status = Status::Text {
                text: tr("translation.copied"),
                tone: Tone::Normal,
            };
        } else {
            self.status = Status::Text {
                text: tr("translation.clipboardBusy"),
                tone: Tone::Error,
            };
        }
    }
}
