//! The command bar's model: the query, the result rows and the selection, the engine that answers queries and the
//! events and outcomes that come back, and the keys and pointer that drive it. Drawing is in `paint`.

use std::sync::Arc;

use vnotch_core::settings::model::NotchSettings;
use vnotch_core::spotlight::{Activation, ConfirmGate, SpotlightSearchItem, build_search_url};
use vnotch_rust::events::{EventQueue, WM_VNOTCH_WAKE};
use vnotch_rust::sys::m09::events::{SPOTLIGHT_EVENT_QUEUE_CAP, SpotlightEvent};
use windows::core::Result as ComResult;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    VK_BACK, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_LEFT, VK_NEXT, VK_PRIOR, VK_RETURN,
    VK_RIGHT, VK_TAB, VK_UP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW, WM_COMMAND};

use crate::anim::Tween;
use crate::draw::DrawCx;
use crate::easing::now_ms;
use crate::i18n::{fill, tr};
use crate::log;
use crate::settings_ui::{SHELL_CLASS, live};
use crate::tray::{CMD_HIDE_FULLSCREEN, CMD_QUIT, CMD_SETTINGS};
use crate::wide::wide;
use crate::window_kit::clipboard;
use crate::window_kit::editor::TextEditor;
use crate::window_kit::ime::Composition;
use crate::window_kit::input::{self, Field};
use crate::window_kit::mailbox::Mailbox;
use crate::window_kit::popup::{Event, Handler, Host, Modifiers, MouseKind, SizeDip};
use crate::window_kit::text::Layout;

use super::command::{AppAction, Command, command_for};
use super::engine::{Debounce, Engine, Outcome, Stale};
use super::icons::Icons;
use super::layout;
use super::list::List;
use super::paint::{self, Tone, View};
use super::rows::{Row, chip_label, confirm_key};

/// Quiet time after the last keystroke before a query is sent.
const DEBOUNCE_MS: f64 = 60.0;
const DEBOUNCE_TIMER: usize = 1;
/// How often the debounce is checked while it waits; short, so the query goes out close to the quiet time.
const DEBOUNCE_POLL_MS: u32 = 15;
const CARET_TIMER: usize = 2;
const CARET_BLINK_MS: u32 = 500;
const ANIM_TIMER: usize = 3;
const ANIM_FRAME_MS: u32 = 16;
/// Duration of the open animation.
const OPEN_MS: f64 = 220.0;
/// Rows scrolled per wheel notch.
const WHEEL_ROWS: f32 = 3.0;
/// Most engine messages taken from the queue per wake.
const DRAIN_MAX: usize = 256;

/// Virtual-key codes of the letters the bar's Ctrl commands use.
const KEY_A: u16 = 0x41;
const KEY_C: u16 = 0x43;
const KEY_V: u16 = 0x56;
const KEY_X: u16 = 0x58;

/// The command bar's state. Lives on the notch thread with its window.
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent flags: caret blink, focus, pointer drag and a search in flight"
)]
pub struct Spotlight {
    input: TextEditor,
    composition: Option<Composition>,
    scroll_x: f32,
    rows: Vec<Row>,
    list: List,
    debounce: Debounce,
    stale: Stale,
    gate: ConfirmGate,
    status: Option<(String, Tone)>,
    open_anim: Tween,
    search_url: String,
    chip: Option<String>,
    pending: bool,
    caret_visible: bool,
    activated: bool,
    dragging: bool,
    engine: Option<Engine>,
    queue: Option<Arc<EventQueue<SpotlightEvent>>>,
    outcomes: Option<Mailbox<Outcome>>,
    icons: Option<Icons>,
}

impl Spotlight {
    /// A closed bar. Its engine starts in `attach`, once the window exists.
    #[must_use]
    pub fn new(settings: &NotchSettings) -> Self {
        let mut bar = Self {
            input: TextEditor::new(),
            composition: None,
            scroll_x: 0.0,
            rows: Vec::new(),
            list: List::new(layout::MAX_VISIBLE),
            debounce: Debounce::new(DEBOUNCE_MS),
            stale: Stale::default(),
            gate: ConfirmGate::new(),
            status: None,
            open_anim: Tween::at(0.0),
            search_url: String::new(),
            chip: None,
            pending: false,
            caret_visible: false,
            activated: false,
            dragging: false,
            engine: None,
            queue: None,
            outcomes: None,
            icons: None,
        };
        bar.apply_settings(settings);
        bar
    }

    /// Clears the bar for a new session and starts its open animation. Called before the window is shown.
    pub fn open(&mut self, settings: &NotchSettings, host: Host) {
        self.apply_settings(settings);
        self.input.set_text("");
        self.composition = None;
        self.scroll_x = 0.0;
        self.rows.clear();
        self.list.reset();
        self.list.set_len(0);
        self.gate = ConfirmGate::new();
        self.status = None;
        self.pending = false;
        self.debounce.cancel();
        self.activated = false;
        self.dragging = false;
        self.caret_visible = true;
        self.open_anim = Tween::at(0.0);
        self.open_anim.retarget(now_ms(), 1.0, OPEN_MS);
        if let Some(icons) = &self.icons {
            icons.forget_bitmaps();
        }
        self.send_query("");
        host.kill_timer(DEBOUNCE_TIMER);
        host.set_timer(ANIM_TIMER, ANIM_FRAME_MS);
    }

    fn apply_settings(&mut self, settings: &NotchSettings) {
        settings.search_url.clone_into(&mut self.search_url);
        self.chip = chip_label(&settings.spotlight_hotkey);
    }

    fn send_query(&self, text: &str) {
        if let Some(engine) = &self.engine {
            engine.query(text);
        }
    }

    /// Keys: Ctrl and plain keys, each handled in its own method.
    fn on_key(&mut self, host: Host, key: u16, mods: Modifiers) {
        if mods.ctrl {
            self.on_ctrl(host, key, mods.shift);
        } else {
            self.on_plain(host, key, mods.shift);
        }
        self.follow_caret();
    }

    fn on_plain(&mut self, host: Host, key: u16, shift: bool) {
        match key {
            VK_ESCAPE => self.escape(host),
            VK_RETURN => self.activate(host, shift),
            VK_UP => self.move_list(|list| list.step(-1)),
            VK_DOWN => self.move_list(|list| list.step(1)),
            VK_PRIOR => self.move_list(|list| list.page(-1)),
            VK_NEXT => self.move_list(|list| list.page(1)),
            VK_TAB => self.move_list(|list| list.step(if shift { -1 } else { 1 })),
            VK_BACK => self.edit(host, TextEditor::backspace),
            VK_DELETE => self.edit(host, TextEditor::delete_forward),
            VK_LEFT => self.input.move_left(shift),
            VK_RIGHT => self.input.move_right(shift),
            VK_HOME => self.input.move_home(shift),
            VK_END => self.input.move_end(shift),
            _ => {}
        }
    }

    fn on_ctrl(&mut self, host: Host, key: u16, shift: bool) {
        match key {
            VK_RETURN => self.activate(host, false),
            VK_HOME => self.move_list(List::select_first),
            VK_END => self.move_list(List::select_last),
            VK_BACK => self.edit(host, TextEditor::delete_word_back),
            VK_LEFT => self.input.move_word_left(shift),
            VK_RIGHT => self.input.move_word_right(shift),
            KEY_A => self.input.select_all(),
            KEY_C => self.copy_selection(),
            KEY_X => self.cut_selection(host),
            KEY_V => self.paste(host),
            _ => {}
        }
    }

    /// Esc disarms a pending confirmation first; otherwise it closes the bar.
    fn escape(&mut self, host: Host) {
        if self.gate.armed().is_some() {
            self.disarm();
        } else {
            host.hide();
        }
    }

    /// Applies `change` to the query; a real change starts a new search.
    fn edit(&mut self, host: Host, change: impl FnOnce(&mut TextEditor)) {
        let before = self.input.text().to_owned();
        change(&mut self.input);
        if self.input.text() != before {
            self.query_changed(host);
        }
    }

    fn query_changed(&mut self, host: Host) {
        self.disarm();
        self.list.reset();
        self.pending = true;
        self.debounce.touch(now_ms());
        host.set_timer(DEBOUNCE_TIMER, DEBOUNCE_POLL_MS);
    }

    fn on_debounce(&mut self, host: Host) {
        if self.debounce.poll(now_ms()) {
            host.kill_timer(DEBOUNCE_TIMER);
            let text = self.input.text().to_owned();
            self.send_query(&text);
        }
    }

    fn on_anim(&mut self, host: Host) {
        if self.open_anim.done(now_ms()) {
            host.kill_timer(ANIM_TIMER);
        }
    }

    fn on_focus(&mut self, host: Host, focused: bool) {
        self.caret_visible = focused;
        if focused {
            self.activated = true;
            host.set_timer(CARET_TIMER, CARET_BLINK_MS);
        } else {
            host.kill_timer(CARET_TIMER);
            if self.activated {
                host.hide();
            }
        }
    }

    fn on_mouse(&mut self, host: Host, kind: MouseKind, (x, y, shift): (f32, f32, bool)) {
        match kind {
            MouseKind::Down => self.on_press(host, (x, y), shift),
            MouseKind::Move => self.hover(y),
            MouseKind::Drag if self.dragging => self.place_caret((x, y), true),
            MouseKind::Drag => {}
            MouseKind::Up => self.dragging = false,
        }
        self.follow_caret();
    }

    fn on_press(&mut self, host: Host, (x, y): (f32, f32), shift: bool) {
        if y < layout::SEARCH_H {
            self.dragging = true;
            self.place_caret((x, y), shift);
        } else if let Some(slot) = layout::row_at(y, layout::visible_slots(self.list.len())) {
            self.select_slot(slot);
            self.activate(host, false);
        }
    }

    fn hover(&mut self, y: f32) {
        if let Some(slot) = layout::row_at(y, layout::visible_slots(self.list.len())) {
            self.select_slot(slot);
        }
    }

    fn select_slot(&mut self, slot: usize) {
        let index = self.list.range().start + slot;
        self.move_list(|list| list.select(index));
    }

    fn on_wheel(&mut self, lines: f32) {
        let steps = (lines * WHEEL_ROWS).round() as isize;
        if steps != 0 {
            self.list.scroll(-steps);
        }
    }

    /// Moves the list's selection with `change`, then disarms a confirmation the selection left.
    fn move_list(&mut self, change: impl FnOnce(&mut List)) {
        change(&mut self.list);
        self.sync_gate();
    }

    /// Runs the selected row, or arms its confirmation when the action is destructive.
    fn activate(&mut self, host: Host, reveal: bool) {
        let Some(row) = self.selected_row().cloned() else {
            return;
        };
        if row.needs_confirmation() {
            let key = row.item().map_or("", |item| confirm_key(&item.target));
            if self.gate.activate(key, true) == Activation::Arm {
                let question = fill(
                    &tr("spotlight.system.confirmMessage"),
                    &[row.title.as_str()],
                );
                self.status = Some((question, Tone::Normal));
                return;
            }
        } else {
            self.gate.cancel();
        }
        self.status = None;
        let command = command_for(&row, reveal);
        self.run(host, command, &row.title);
    }

    fn run(&mut self, host: Host, command: Command, label: &str) {
        match command {
            Command::Run { item, reveal } => self.run_item(item, reveal, label),
            Command::Copy(text) => Self::copy_value(host, &text),
            Command::Web(query) => self.search_web(&query, label),
            Command::App(action) => {
                app_action(action);
                host.hide();
            }
        }
    }

    fn run_item(&self, item: SpotlightSearchItem, reveal: bool, label: &str) {
        if let Some(engine) = &self.engine {
            engine.run(item, reveal, (self.input.text(), label));
        }
    }

    fn copy_value(host: Host, text: &str) {
        if clipboard::set_text(text) {
            host.hide();
        } else {
            log::error("SPOTLIGHT", "clipboard refused the result");
        }
    }

    fn search_web(&self, query: &str, label: &str) {
        let Some(url) = build_search_url(&self.search_url, query) else {
            log::error("SPOTLIGHT", "the search address is not a valid web address");
            return;
        };
        if let Some(engine) = &self.engine {
            engine.open(url, label);
        }
    }

    fn copy_selection(&self) {
        let text = self.input.selected_text();
        if !text.is_empty() && !clipboard::set_text(text) {
            log::error("SPOTLIGHT", "clipboard refused the selection");
        }
    }

    fn cut_selection(&mut self, host: Host) {
        let text = self.input.selected_text().to_owned();
        if !text.is_empty() && clipboard::set_text(&text) {
            self.edit(host, |editor| {
                editor.take_selection();
            });
        }
    }

    fn paste(&mut self, host: Host) {
        let Some(text) = clipboard::get_text() else {
            return;
        };
        let single_line = text.replace(['\r', '\n'], " ");
        self.edit(host, |editor| editor.insert_str(&single_line));
    }

    /// Takes the engine's and the loaders' news. Runs on the window's wake, never inside a key or pointer event.
    fn drain(&mut self, host: Host) {
        let mut events = Vec::new();
        if let Some(queue) = &self.queue {
            queue.drain_into(&mut events, DRAIN_MAX);
        }
        for SpotlightEvent::SpotlightUpdate {
            generation,
            is_final,
            items,
        } in events
        {
            if self.stale.accept(generation) {
                self.set_results(items, is_final);
            }
        }
        let outcomes = self.outcomes.as_ref().map_or_else(Vec::new, Mailbox::take);
        for outcome in outcomes {
            self.on_outcome(host, outcome);
        }
        if let Some(icons) = &self.icons {
            icons.drain();
        }
    }

    fn set_results(&mut self, items: Vec<SpotlightSearchItem>, is_final: bool) {
        let query = self.input.text().trim().to_owned();
        let mut rows: Vec<Row> = items
            .into_iter()
            .map(|item| Row::from_item(item, tr))
            .collect();
        if !query.is_empty() && build_search_url(&self.search_url, &query).is_some() {
            rows.push(Row::web(&query, &self.search_url, tr));
        }
        self.rows = rows;
        self.list.set_len(self.rows.len());
        self.pending = !is_final;
        self.sync_gate();
    }

    fn on_outcome(&mut self, host: Host, outcome: Outcome) {
        match outcome {
            Outcome::Done => host.hide(),
            Outcome::Failed(label) => {
                let message = fill(&tr("spotlight.launchFailed"), &[label.as_str()]);
                self.status = Some((message, Tone::Danger));
            }
        }
    }

    fn selected_row(&self) -> Option<&Row> {
        self.list.selected().and_then(|index| self.rows.get(index))
    }

    /// Disarms a confirmation when the selection is no longer on the entry it asked about.
    fn sync_gate(&mut self) {
        let Some(armed) = self.gate.armed() else {
            return;
        };
        let selected_key = self
            .selected_row()
            .and_then(Row::item)
            .map(|item| confirm_key(&item.target));
        if selected_key != Some(armed) {
            self.disarm();
        }
    }

    fn disarm(&mut self) {
        self.gate.cancel();
        self.status = None;
    }

    /// What the list shows when it has no rows: a search in flight, or nothing for an empty query.
    fn empty_message(&self) -> Option<String> {
        if !self.list.is_empty() || self.input.is_empty() {
            None
        } else if self.pending {
            Some(tr("spotlight.searching"))
        } else {
            Some(tr("spotlight.noResults"))
        }
    }

    /// Keeps the query's caret in view: moves the horizontal scroll when the caret leaves the field.
    fn follow_caret(&mut self) {
        let index = self.input.utf16_index(self.input.caret());
        let Ok(text) = Layout::new(self.input.text(), paint::field_face(), None) else {
            return;
        };
        let Ok((caret_x, _, _)) = text.caret(index) else {
            return;
        };
        self.scroll_x = layout::scroll_for_caret(caret_x, self.scroll_x, self.field_width());
    }

    fn field_width(&self) -> f32 {
        let chip = self
            .chip
            .as_deref()
            .and_then(|label| paint::chip_width(label).ok())
            .unwrap_or(0.0);
        layout::field_width(chip)
    }

    fn place_caret(&mut self, (x, y): (f32, f32), extend: bool) {
        let style = paint::field_style();
        let field = Field {
            editor: &self.input,
            placeholder: "",
            style: &style,
            wrap_width: None,
            caret_visible: false,
            composition: None,
        };
        let origin = (layout::FIELD_X - self.scroll_x, paint::field_top());
        let at = input::hit(&field, origin, x, y).ok();
        if let Some(at) = at {
            self.input.place_caret(at, extend);
        }
    }
}

impl Handler for Spotlight {
    fn attach(&mut self, hwnd: HWND) -> Result<(), String> {
        let queue = Arc::new(EventQueue::new(
            SPOTLIGHT_EVENT_QUEUE_CAP,
            hwnd as isize,
            WM_VNOTCH_WAKE,
        ));
        let outcomes = Mailbox::new(hwnd);
        self.engine = Some(Engine::start(Arc::clone(&queue), outcomes.clone())?);
        self.icons = Some(Icons::start(hwnd)?);
        self.queue = Some(queue);
        self.outcomes = Some(outcomes);
        Ok(())
    }

    fn paint(&mut self, cx: &DrawCx<'_>, _size: SizeDip, host: Host) -> ComResult<()> {
        let Some(icons) = self.icons.as_ref() else {
            return Ok(());
        };
        let slots = layout::visible_slots(self.list.len());
        host.set_shape(
            (0.0, 0.0, layout::WIDTH, layout::panel_height(slots)),
            layout::CORNER,
        );
        let placeholder = tr("spotlight.placeholder");
        let empty = self.empty_message();
        let view = View {
            editor: &self.input,
            composition: self.composition.as_ref(),
            caret_visible: self.caret_visible,
            scroll_x: self.scroll_x,
            placeholder: &placeholder,
            chip: self.chip.as_deref(),
            rows: &self.rows,
            list: &self.list,
            strip: self
                .status
                .as_ref()
                .map(|(text, tone)| (text.as_str(), *tone)),
            empty: empty.as_deref(),
            progress: self.open_anim.value(now_ms()) as f32,
            icons,
        };
        let caret = paint::paint(cx, &view)?;
        host.set_ime_caret(caret);
        Ok(())
    }

    fn event(&mut self, host: Host, event: Event) {
        match event {
            Event::Key { key, mods } => self.on_key(host, key, mods),
            Event::Char(c) => {
                let text = c.to_string();
                self.edit(host, |editor| editor.insert_str(&text));
            }
            Event::Text(text) => self.edit(host, |editor| editor.insert_str(&text)),
            Event::Composition(composition) => self.composition = composition,
            Event::Mouse { kind, x, y, mods } => self.on_mouse(host, kind, (x, y, mods.shift)),
            Event::Wheel { lines } => self.on_wheel(lines),
            Event::Timer(DEBOUNCE_TIMER) => self.on_debounce(host),
            Event::Timer(CARET_TIMER) => self.caret_visible = !self.caret_visible,
            Event::Timer(ANIM_TIMER) => self.on_anim(host),
            Event::Timer(_) | Event::Leave => {}
            Event::Wake => self.drain(host),
            Event::Focus(focused) => self.on_focus(host, focused),
            Event::Settings => self.apply_settings(&live::current()),
        }
    }
}

/// Runs an app-level action on the notch thread, by posting its command to the shell window: the action may open
/// windows or change settings, which must not happen while this model is borrowed.
fn app_action(action: AppAction) {
    let command = match action {
        AppAction::Settings => CMD_SETTINGS,
        AppAction::Quit => CMD_QUIT,
        AppAction::ToggleFullscreen => CMD_HIDE_FULLSCREEN,
    };
    let class = wide(SHELL_CLASS);
    // SAFETY: a null title matches any window of the class; `class` is a NUL-terminated wide string.
    let shell = unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) };
    if shell.is_null() {
        log::error("SPOTLIGHT", "shell window not found");
        return;
    }
    // SAFETY: posts a plain command to a window of this process; no pointers are passed.
    unsafe { PostMessageW(shell, WM_COMMAND, command, 0) };
}
