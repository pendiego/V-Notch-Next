//! The command bar's model: the query, the result rows and the selection, the engine that answers queries and the
//! events and outcomes that come back, and the keys and pointer that drive it. Drawing is in `ui/spotlight`; the
//! query text itself is edited by the window's text field and reported through [`Spotlight::edited`].

use std::ops::Range;
use std::ptr::null_mut;
#[cfg(windows)]
use std::sync::Arc;

use vnotch_core::settings::model::NotchSettings;
use vnotch_core::spotlight::{Activation, ConfirmGate, SpotlightSearchItem, build_search_url};
#[cfg(windows)]
use vnotch_rust::events::{EventQueue, WM_VNOTCH_WAKE};
#[cfg(windows)]
use vnotch_rust::sys::m09::events::{SPOTLIGHT_EVENT_QUEUE_CAP, SpotlightEvent};

use crate::anim::Tween;
use crate::clipboard;
use crate::easing::now_ms;
use crate::i18n::{fill, tr};
use crate::log;
use crate::mailbox::Mailbox;
#[cfg(windows)]
use crate::tray::{CMD_HIDE_FULLSCREEN, CMD_QUIT, CMD_SETTINGS};

use super::actions::{self, ActionItem, ActionKind};
use super::command::{AppAction, Command, command_for};
use super::engine::{Debounce, Engine, Outcome, Stale};
use super::icons::Icons;
use super::layout;
use super::list::List;
use super::morph;
use super::rows::{Icon, Row, chip_label, completion, confirm_key};

/// Quiet time after the last keystroke before a query is sent.
const DEBOUNCE_MS: f64 = 60.0;
/// Duration of the open morph, and of the close morph back into the notch (`MorphDuration` of the original).
const MORPH_MS: f64 = 560.0;
/// Duration of the close fade when there is no notch to shrink into.
const CLOSE_MS: f64 = 160.0;
/// How long a search runs before the empty list says "Searching" instead of staying collapsed.
const SEARCHING_GRACE_MS: f64 = 250.0;
/// Rows scrolled per wheel notch.
const WHEEL_ROWS: f32 = 3.0;
/// Shortest time between two shakes.
const SHAKE_COOLDOWN_MS: f64 = 350.0;
/// Duration of the shake.
const SHAKE_MS: f64 = 320.0;
/// Sideways offsets of the shake in DIPs, evenly spread over its duration.
const SHAKE_OFFSETS: [f32; 6] = [0.0, -10.0, 8.0, -5.0, 2.0, 0.0];

/// Offset of the panel `elapsed_ms` into a shake: linear between the keyframes, zero before and after.
#[must_use]
pub fn shake_offset(elapsed_ms: f64) -> f32 {
    if !(0.0..SHAKE_MS).contains(&elapsed_ms) {
        return 0.0;
    }
    let at = (elapsed_ms / SHAKE_MS) as f32 * (SHAKE_OFFSETS.len() - 1) as f32;
    let i = at.floor() as usize;
    let (from, to) = (SHAKE_OFFSETS[i], SHAKE_OFFSETS[i + 1]);
    from + (to - from) * (at - i as f32)
}

/// Most engine messages taken from the queue per tick.
#[cfg(windows)]
const DRAIN_MAX: usize = 256;

/// Keys the window passes to the model, as the codes of `SpotlightBridge.key` in `spotlight.slint`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    /// Esc.
    Escape,
    /// Enter.
    Enter,
    /// Up arrow.
    Up,
    /// Down arrow.
    Down,
    /// Page Up.
    PageUp,
    /// Page Down.
    PageDown,
    /// Tab.
    Tab,
    /// Shift+Tab as the keyboard layer reports it.
    Backtab,
    /// Home.
    Home,
    /// End.
    End,
    /// A digit 1 to 9, with Ctrl: runs that row.
    Digit(u8),
    /// Right at the end of the text, the Apps key or Shift+F10: opens the quick actions of the selected row.
    Menu,
    /// Left arrow; only the open quick actions take it.
    Left,
    /// Space; only the open quick actions take it.
    Space,
    /// Ctrl+Shift+C: copy the selected row's path.
    CopyPath,
}

impl Key {
    /// The key of `code`, or `None` for a code that names no key.
    #[must_use]
    pub const fn from_code(code: i32) -> Option<Self> {
        Some(match code {
            1 => Self::Escape,
            2 => Self::Enter,
            3 => Self::Up,
            4 => Self::Down,
            5 => Self::PageUp,
            6 => Self::PageDown,
            7 => Self::Tab,
            8 => Self::Backtab,
            9 => Self::Home,
            10 => Self::End,
            11 => Self::Digit(1),
            12 => Self::Digit(2),
            13 => Self::Digit(3),
            14 => Self::Digit(4),
            15 => Self::Digit(5),
            16 => Self::Digit(6),
            17 => Self::Digit(7),
            18 => Self::Digit(8),
            19 => Self::Digit(9),
            20 => Self::Menu,
            21 => Self::Left,
            22 => Self::Space,
            23 => Self::CopyPath,
            _ => return None,
        })
    }
}

/// The modifier keys held with a key.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mods {
    /// Ctrl.
    pub ctrl: bool,
    /// Shift.
    pub shift: bool,
}

/// Colour of the confirmation strip: plain, or a failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// Neutral text.
    Normal,
    /// A failed launch.
    Danger,
}

/// The quick actions of the selected row, with the highlighted one.
struct Actions {
    items: Vec<ActionItem>,
    selected: usize,
}

/// The command bar's state. Lives on the Slint thread with its window.
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent flags: a search in flight, focus seen, and a pending hide"
)]
pub struct Spotlight {
    query: String,
    max_slots: usize,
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
    /// The query the shown rows answer, for highlighting; the completion also waits for it.
    published_query: String,
    /// Whether the rows answer the current query, so the first row may complete it.
    rows_current: bool,
    /// Enter pressed while the search ran: run the first result when it arrives, for this query.
    pending_launch: Option<String>,
    /// Text of every query sent to the engine; the engine numbers answers from 1 in the same order.
    sent: Vec<String>,
    /// When the running shake started, and when the last one did, in `now_ms` time.
    shake_at: f64,
    last_shake: f64,
    /// When the search in flight started, in `now_ms` time.
    searching_since: f64,
    activated: bool,
    hide_requested: bool,
    /// Whether the close animation has started; the bar hides when it ends.
    closing: bool,
    /// The open quick actions panel, which takes the list's place.
    actions: Option<Actions>,
    /// Where the panel starts when the bar opens and ends when it closes.
    morph: morph::Plan,
    /// Counts changes of what the rows show besides the selection: new results and arrived icons.
    rows_rev: u64,
    engine: Option<Engine>,
    #[cfg(windows)]
    queue: Option<Arc<EventQueue<SpotlightEvent>>>,
    outcomes: Option<Mailbox<(u64, Outcome)>>,
    /// Counts opens; an outcome of an earlier session (a launch that outlived its bar) is dropped.
    session: u64,
    icons: Option<Icons>,
}

impl Spotlight {
    /// A closed bar with room for `max_slots` rows on screen. Its engine starts in `attach`.
    #[must_use]
    pub fn new(settings: &NotchSettings, max_slots: usize) -> Self {
        let mut bar = Self {
            query: String::new(),
            max_slots,
            rows: Vec::new(),
            list: List::new(max_slots),
            debounce: Debounce::new(DEBOUNCE_MS),
            stale: Stale::default(),
            gate: ConfirmGate::new(),
            status: None,
            open_anim: Tween::at(0.0),
            search_url: String::new(),
            chip: None,
            pending: false,
            published_query: String::new(),
            rows_current: false,
            pending_launch: None,
            sent: Vec::new(),
            shake_at: f64::NEG_INFINITY,
            last_shake: f64::NEG_INFINITY,
            searching_since: 0.0,
            activated: false,
            hide_requested: false,
            closing: false,
            actions: None,
            morph: morph::plan(None, (0.0, 0.0), layout::PANEL_W, layout::SEARCH_H, 0.0),
            rows_rev: 0,
            engine: None,
            #[cfg(windows)]
            queue: None,
            outcomes: None,
            session: 0,
            icons: None,
        };
        bar.apply_settings(settings);
        bar
    }

    /// Starts the engine and the icon loader.
    ///
    /// # Errors
    /// Returns a message when a worker thread cannot be started.
    pub fn attach(&mut self) -> Result<(), String> {
        // No window to wake: `tick` takes what the workers post.
        #[cfg(windows)]
        let queue = Arc::new(EventQueue::new(
            SPOTLIGHT_EVENT_QUEUE_CAP,
            0,
            WM_VNOTCH_WAKE,
        ));
        let outcomes = Mailbox::new(null_mut());
        #[cfg(windows)]
        let engine = Engine::start(Arc::clone(&queue), outcomes.clone())?;
        #[cfg(not(windows))]
        let engine = Engine::start(outcomes.clone())?;
        self.engine = Some(engine);
        self.icons = Some(Icons::start()?);
        #[cfg(windows)]
        {
            self.queue = Some(queue);
        }
        self.outcomes = Some(outcomes);
        Ok(())
    }

    /// Clears the bar for a new session and starts its open animation. Called before the window is shown.
    pub fn open(&mut self, settings: &NotchSettings) {
        self.apply_settings(settings);
        self.query.clear();
        self.rows.clear();
        self.list.reset();
        self.list.set_len(0);
        self.gate = ConfirmGate::new();
        self.status = None;
        self.pending = false;
        self.debounce.cancel();
        // Reopening during the close keeps the focus the window already had: no new focus event comes.
        self.activated &= self.closing;
        self.rows_current = false;
        self.pending_launch = None;
        self.shake_at = f64::NEG_INFINITY;
        self.hide_requested = false;
        self.actions = None;
        self.rows_rev += 1;
        if !self.closing {
            self.open_anim = Tween::at(0.0);
        }
        self.closing = false;
        self.open_anim.retarget(now_ms(), 1.0, MORPH_MS);
        self.session += 1;
        if let Some(engine) = &self.engine {
            engine.begin_session(self.session);
        }
        self.send_query("");
    }

    /// Takes the settings the bar follows: the web search address and the shortcut chip.
    pub fn apply_settings(&mut self, settings: &NotchSettings) {
        settings.search_url.clone_into(&mut self.search_url);
        self.chip = chip_label(&settings.spotlight_hotkey);
    }

    fn send_query(&mut self, text: &str) {
        if let Some(engine) = &self.engine {
            engine.query(text);
            self.sent.push(text.to_owned());
        }
    }

    /// The query field's text changed to `text`; a real change starts a new search.
    pub fn edited(&mut self, text: &str) {
        if self.query == text {
            return;
        }
        text.clone_into(&mut self.query);
        self.actions = None;
        self.rows_current = false;
        self.pending_launch = None;
        self.disarm();
        self.list.reset();
        if !self.pending {
            self.searching_since = now_ms();
        }
        self.pending = true;
        self.debounce.touch(now_ms());
    }

    /// A key the text field does not own. Returns whether the bar took it; an untaken key goes to the field.
    pub fn key(&mut self, key: Key, Mods { ctrl, shift }: Mods) -> bool {
        if self.closing {
            return true;
        }
        if self.actions.is_some() && !ctrl {
            return self.on_actions_key(key, shift);
        }
        if ctrl {
            return self.on_ctrl(key, shift);
        }
        match key {
            Key::Escape => self.escape(),
            Key::Enter => self.activate(shift),
            Key::Up => self.move_list(|list| list.step(-1)),
            Key::Down => self.move_list(|list| list.step(1)),
            Key::PageUp => self.move_list(|list| list.page(-1)),
            Key::PageDown => self.move_list(|list| list.page(1)),
            Key::Tab => self.move_list(|list| list.step(if shift { -1 } else { 1 })),
            Key::Backtab => self.move_list(|list| list.step(-1)),
            Key::Menu => return self.open_actions(),
            Key::Home | Key::End | Key::Digit(_) | Key::Left | Key::Space | Key::CopyPath => {
                return false;
            }
        }
        true
    }

    /// Ctrl+Enter shows the row in its folder, Ctrl+Shift+Enter starts it as administrator and Ctrl+Shift+C copies its
    /// path, as in the original.
    fn on_ctrl(&mut self, key: Key, shift: bool) -> bool {
        match key {
            Key::Enter => self.run_action(if shift {
                ActionKind::Elevated
            } else {
                ActionKind::Reveal
            }),
            Key::CopyPath => self.run_action(ActionKind::CopyPath),
            Key::Home => self.move_list(List::select_first),
            Key::End => self.move_list(List::select_last),
            Key::Digit(n) => {
                let index = usize::from(n).saturating_sub(1);
                if index >= self.list.len() {
                    return false;
                }
                self.move_list(|list| list.select(index));
                self.activate(false);
            }
            _ => return false,
        }
        true
    }

    /// Esc disarms a pending confirmation first; otherwise it closes the bar.
    fn escape(&mut self) {
        if self.gate.armed().is_some() {
            self.disarm();
        } else {
            self.hide_requested = true;
        }
    }

    /// The pointer pressed the row in on-screen `slot`: select it and run it.
    pub fn press(&mut self, slot: usize) {
        if !self.closing && self.actions.is_none() && slot < self.slots() {
            self.select_slot(slot);
            self.activate(false);
        }
    }

    /// The pointer opened the context menu on the row in on-screen `slot`: select it and show its quick actions.
    pub fn context(&mut self, slot: usize) {
        if !self.closing && self.actions.is_none() && slot < self.slots() {
            self.select_slot(slot);
            self.open_actions();
        }
    }

    /// The pointer pressed the transparent margin around the panel: close the bar.
    pub const fn dismiss(&mut self) {
        self.hide_requested = true;
    }

    /// The wheel moved `lines` notches (positive is away from the user).
    pub fn wheel(&mut self, lines: f32) {
        if self.actions.is_some() {
            return;
        }
        let steps = (lines * WHEEL_ROWS).round() as isize;
        if steps != 0 {
            self.list.scroll(-steps);
        }
    }

    /// The query field gained or lost the window's focus. Losing it after having had it closes the bar.
    pub fn focus(&mut self, focused: bool) {
        if focused {
            self.activated = true;
        } else if self.activated {
            self.hide_requested = true;
        }
    }

    fn select_slot(&mut self, slot: usize) {
        let index = self.list.range().start + slot;
        self.move_list(|list| list.select(index));
    }

    /// Moves the list's selection with `change`, then disarms a confirmation the selection left.
    fn move_list(&mut self, change: impl FnOnce(&mut List)) {
        // Quick actions were built for the row that was selected.
        self.actions = None;
        change(&mut self.list);
        self.sync_gate();
    }

    /// Enter with no row: wait for the running search to answer, or shake when there is nothing to wait for.
    fn no_target(&mut self) {
        if self.query.trim().is_empty() {
            return;
        }
        if self.pending {
            self.pending_launch = Some(self.query.clone());
        } else {
            self.shake();
        }
    }

    /// Starts a shake of the panel, unless one started within the cooldown.
    fn shake(&mut self) {
        let now = now_ms();
        if now - self.last_shake >= SHAKE_COOLDOWN_MS {
            self.last_shake = now;
            self.shake_at = now;
        }
    }

    /// Sideways offset of the panel in DIPs: non-zero while it shakes.
    #[must_use]
    pub fn shake_x(&self) -> f32 {
        shake_offset(now_ms() - self.shake_at)
    }

    /// The dim tail after the typed text: the rest of the top result's title when it starts with the query. Only
    /// displayed, as in the original; Tab moves the selection.
    #[must_use]
    pub fn completion(&self) -> Option<&str> {
        if !self.rows_current {
            return None;
        }
        completion(&self.query, self.rows.first()?.title.as_str())
    }

    /// The query the shown rows answer.
    #[must_use]
    pub fn published_query(&self) -> &str {
        &self.published_query
    }

    /// Whether the rows answer an older query than the typed one, so acting on the selected row would act on the wrong
    /// result.
    fn rows_stale(&self) -> bool {
        !self.rows_current && self.pending && !self.query.trim().is_empty()
    }

    /// Runs the selected row, or arms its confirmation when the action is destructive.
    fn activate(&mut self, reveal: bool) {
        if self.rows_stale() {
            // The rows answer an older query: wait for the current one instead of running a stale row.
            self.pending_launch = Some(self.query.clone());
            return;
        }
        let Some(row) = self.selected_row().cloned() else {
            self.no_target();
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
        self.run(command, &row.title);
    }

    /// Opens the quick actions of the selected row. Returns whether the key was used: there is a row to act on.
    fn open_actions(&mut self) -> bool {
        if self.rows_stale() {
            return false;
        }
        let Some(row) = self.selected_row() else {
            return false;
        };
        let items = actions::for_row(row, tr, |path| std::path::Path::new(path).exists());
        self.actions = Some(Actions { items, selected: 0 });
        self.status = None;
        true
    }

    /// Keys while the quick actions are open: up and down (or Tab) move with wrap-around, Enter or Space runs, Left or
    /// Esc goes back. Anything else belongs to the field, which closes the panel when the text changes.
    fn on_actions_key(&mut self, key: Key, shift: bool) -> bool {
        let Some(open) = &mut self.actions else {
            return false;
        };
        let count = open.items.len().max(1);
        match key {
            Key::Down => open.selected = (open.selected + 1) % count,
            Key::Tab if !shift => open.selected = (open.selected + 1) % count,
            Key::Up | Key::Backtab | Key::Tab => open.selected = (open.selected + count - 1) % count,
            Key::Enter | Key::Space => return self.run_selected_action(),
            Key::Left | Key::Escape => self.actions = None,
            _ => return false,
        }
        true
    }

    /// The pointer moved over the quick action in `index`: highlight it.
    pub fn action_hover(&mut self, index: usize) {
        if let Some(open) = &mut self.actions {
            if index < open.items.len() {
                open.selected = index;
            }
        }
    }

    /// The pointer pressed the quick action in `index`.
    pub fn action_press(&mut self, index: usize) {
        self.action_hover(index);
        self.run_selected_action();
    }

    /// Goes back from the quick actions to the list.
    pub fn close_actions(&mut self) {
        self.actions = None;
    }

    fn run_selected_action(&mut self) -> bool {
        let kind = self
            .actions
            .take()
            .and_then(|open| open.items.get(open.selected).map(|item| item.kind));
        if let Some(kind) = kind {
            self.run_action(kind);
        }
        true
    }

    /// Whether the selected row offers `kind` (a path action needs the file to exist).
    fn offers(&self, kind: ActionKind) -> bool {
        self.selected_row().is_some_and(|row| {
            actions::for_row(row, tr, |path| std::path::Path::new(path).exists())
                .iter()
                .any(|item| item.kind == kind)
        })
    }

    /// Does `kind` on the selected row. Shortcuts and the panel share this; an action the row does not offer is
    /// ignored, except that Elevated falls back to a plain launch (a Store app cannot take `runas`).
    fn run_action(&mut self, kind: ActionKind) {
        if kind == ActionKind::Open || !self.rows_stale() {
            self.run_action_now(kind);
        }
    }

    fn run_action_now(&mut self, kind: ActionKind) {
        let Some(row) = self.selected_row().cloned() else {
            self.no_target();
            return;
        };
        let target = row.item().map(|item| item.target.clone());
        if kind == ActionKind::Elevated && !self.offers(kind) {
            self.activate(false);
            return;
        }
        match (kind, row.item().cloned(), target) {
            (ActionKind::Open, ..) => self.activate(false),
            (ActionKind::Reveal, Some(item), _) if self.offers(kind) => {
                self.run_item(item, true, &row.title);
            }
            (ActionKind::Elevated, Some(item), _) => {
                if let Some(engine) = &self.engine {
                    engine.elevate(item, (&self.query, &row.title));
                }
            }
            (ActionKind::CopyPath, _, Some(path)) if self.offers(kind) => self.copy_value(&path),
            (ActionKind::Copy, _, Some(value)) => self.copy_value(&value),
            (ActionKind::Pin | ActionKind::Unpin, Some(item), _) if self.offers(kind) => {
                if let Some(engine) = &self.engine {
                    engine.pin(item, kind == ActionKind::Pin);
                }
            }
            _ => {}
        }
    }

    fn run(&mut self, command: Command, label: &str) {
        match command {
            Command::Run { item, reveal } => self.run_item(item, reveal, label),
            Command::Copy(text) => self.copy_value(&text),
            Command::Web(query) => self.search_web(&query, label),
            Command::App(action) => {
                app_action(action);
                self.hide_requested = true;
            }
        }
    }

    fn run_item(&self, item: SpotlightSearchItem, reveal: bool, label: &str) {
        if let Some(engine) = &self.engine {
            engine.run(item, reveal, (&self.query, label));
        }
    }

    fn copy_value(&mut self, text: &str) {
        if clipboard::set_text(text) {
            self.hide_requested = true;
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

    /// One step of the bar's clock, called while it is shown: sends the debounced query and takes the engine's and the
    /// icon loader's news.
    pub fn tick(&mut self) {
        if self.debounce.poll(now_ms()) {
            let text = self.query.clone();
            self.send_query(&text);
        }
        #[cfg(windows)]
        let mut events = Vec::new();
        #[cfg(windows)]
        if let Some(queue) = &self.queue {
            queue.drain_into(&mut events, DRAIN_MAX);
        }
        #[cfg(windows)]
        for SpotlightEvent::SpotlightUpdate {
            generation,
            is_final,
            items,
        } in events
        {
            if self.stale.accept(generation) {
                let answered = usize::try_from(generation)
                    .ok()
                    .and_then(|g| self.sent.get(g.checked_sub(1)?))
                    .cloned()
                    .unwrap_or_else(|| self.query.clone());
                self.set_results(items, is_final, &answered);
            }
        }
        let outcomes = self.outcomes.as_ref().map_or_else(Vec::new, Mailbox::take);
        for (session, outcome) in outcomes {
            if session == self.session {
                self.on_outcome(outcome);
            }
        }
        if self.icons.as_ref().is_some_and(Icons::drain) {
            self.rows_rev += 1;
        }
    }

    /// Shows the rows for `answered`, the text they were searched for. Only an answer to the current query completes it,
    /// ends the search or runs a pending launch; an older answer is just shown until the newer one arrives.
    fn set_results(&mut self, items: Vec<SpotlightSearchItem>, is_final: bool, answered: &str) {
        let current = answered == self.query;
        let query = answered.trim().to_owned();
        let mut rows: Vec<Row> = items
            .into_iter()
            .map(|item| Row::from_item(item, tr))
            .collect();
        if !query.is_empty() && build_search_url(&self.search_url, &query).is_some() {
            rows.push(Row::web(&query, &self.search_url, tr));
        }
        self.rows = rows;
        self.actions = None;
        self.list.set_len(self.rows.len());
        self.rows_rev += 1;
        self.published_query.clone_from(&query);
        self.rows_current = current;
        self.sync_gate();
        if current {
            self.pending = !is_final;
            self.run_pending_launch(is_final);
        }
    }

    /// A fast type-and-Enter runs the first real result once it arrives; at the end of the search it runs the browser
    /// entry or, with no row at all, shakes.
    fn run_pending_launch(&mut self, is_final: bool) {
        if self.pending_launch.as_deref() != Some(self.query.as_str()) {
            return;
        }
        let found = self.rows.iter().any(|row| row.item().is_some());
        if found || (is_final && !self.rows.is_empty()) {
            self.pending_launch = None;
            self.activate(false);
        } else if is_final {
            self.pending_launch = None;
            self.shake();
        }
    }

    fn on_outcome(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::Done => self.hide_requested = true,
            Outcome::Failed(label) => {
                let message = fill(&tr("spotlight.launchFailed"), &[label.as_str()]);
                self.status = Some((message, Tone::Danger));
                self.shake();
            }
            Outcome::Cancelled => {}
            Outcome::PinLimit => self.status = Some((tr("spotlight.pinLimit"), Tone::Danger)),
            Outcome::Pinned { target, pinned } => {
                for row in &mut self.rows {
                    if row.item().is_some_and(|item| item.target.eq_ignore_ascii_case(&target)) {
                        row.pinned = pinned;
                    }
                }
                self.rows_rev += 1;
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

    /// Whether the bar asked to be closed since the last call; asking again needs a new event.
    pub fn take_hide(&mut self) -> bool {
        std::mem::take(&mut self.hide_requested)
    }

    /// Rows on screen: at least one, at most the room there is.
    #[must_use]
    pub fn slots(&self) -> usize {
        layout::visible_slots(self.list.len(), self.max_slots)
    }

    /// Height of the list on screen: its rows, or the empty-state panel when the query has no rows.
    #[must_use]
    pub fn list_height(&self) -> f32 {
        match &self.actions {
            Some(open) => layout::actions_height(open.items.len()),
            None => layout::list_height(self.list.range().len(), self.empty_message().is_some()),
        }
    }

    /// The quick actions panel: its rows and the highlighted one; `None` while the list shows.
    #[must_use]
    pub fn actions(&self) -> Option<(&[ActionItem], usize)> {
        self.actions.as_ref().map(|open| (open.items.as_slice(), open.selected))
    }

    /// The selected row, the one the quick actions are about.
    #[must_use]
    pub fn target_row(&self) -> Option<&Row> {
        self.selected_row()
    }

    /// Sets where the panel starts opening and ends closing. Called before the window is shown.
    pub fn set_morph(&mut self, plan: morph::Plan) {
        self.morph = plan;
    }

    /// Where the panel starts opening and ends closing.
    #[must_use]
    pub const fn morph(&self) -> morph::Plan {
        self.morph
    }

    /// The rows on screen and their position in the list.
    #[must_use]
    pub fn visible(&self) -> (Range<usize>, &[Row]) {
        let range = self.list.range();
        let rows = self.rows.get(range.clone()).unwrap_or_default();
        (range, rows)
    }

    /// Changes whenever [`Spotlight::visible`] may show other content for the same range.
    #[must_use]
    pub const fn rows_rev(&self) -> u64 {
        self.rows_rev
    }

    /// The on-screen slot of the selected row.
    #[must_use]
    pub fn selected_slot(&self) -> Option<usize> {
        self.list
            .selected()
            .and_then(|index| index.checked_sub(self.list.range().start))
    }

    /// The image of the shell icon of a row, once it has loaded.
    #[must_use]
    pub fn icon_image(&self, icon: &Icon) -> Option<slint::Image> {
        match icon {
            Icon::Shell { path, .. } => self.icons.as_ref().and_then(|icons| icons.image(path)),
            Icon::Glyph(_) => None,
        }
    }

    /// The shortcut chip's text, when the shortcut is on.
    #[must_use]
    pub fn chip(&self) -> Option<&str> {
        self.chip.as_deref()
    }

    /// The line under the list: a confirmation or a message.
    #[must_use]
    pub fn strip(&self) -> Option<(&str, Tone)> {
        self.status
            .as_ref()
            .map(|(text, tone)| (text.as_str(), *tone))
    }

    /// What the list shows when it has no rows: a search that has run past the grace period, or no results; nothing
    /// for an empty query or a search that may still answer in time.
    #[must_use]
    pub fn empty_message(&self) -> Option<String> {
        if !self.list.is_empty() || self.query.is_empty() {
            None
        } else if self.pending {
            self.searching().then(|| tr("spotlight.searching"))
        } else {
            Some(tr("spotlight.noResults"))
        }
    }

    /// The line under [`Self::empty_message`].
    #[must_use]
    pub fn empty_hint(&self) -> Option<String> {
        self.empty_message().map(|_| {
            tr(if self.pending {
                "spotlight.searching.hint"
            } else {
                "spotlight.noResults.hint"
            })
        })
    }

    /// Whether the empty list is waiting on a search that outlasted the grace period: the spinner shows.
    #[must_use]
    pub fn searching(&self) -> bool {
        self.pending
            && self.list.is_empty()
            && !self.query.is_empty()
            && now_ms() - self.searching_since >= SEARCHING_GRACE_MS
    }

    /// Progress of the open animation, `0.0` to `1.0`.
    #[must_use]
    pub fn open_progress(&self) -> f32 {
        self.open_anim.value(now_ms()) as f32
    }

    /// Starts the close animation from wherever the open one is; a no-op while it runs. The bar hides once
    /// [`Self::closed`].
    pub fn begin_close(&mut self) {
        if !self.closing {
            self.closing = true;
            let ms = if self.morph.from_notch { MORPH_MS } else { CLOSE_MS };
            self.open_anim.retarget(now_ms(), 0.0, ms);
        }
    }

    /// Whether the close animation runs or has run; [`Self::open`] clears it.
    #[must_use]
    pub const fn closing(&self) -> bool {
        self.closing
    }

    /// Whether the panel rests: opened, and not closing.
    #[must_use]
    pub fn settled(&self) -> bool {
        !self.closing && self.open_anim.done(now_ms())
    }

    /// Whether the close animation has reached its end.
    #[must_use]
    pub fn closed(&self) -> bool {
        self.closing && self.open_anim.done(now_ms())
    }
}

/// Runs an app-level action on the notch thread, by posting its command to the shell: the action may open windows or
/// change settings, which must not happen while this model is borrowed.
#[cfg(windows)]
fn app_action(action: AppAction) {
    crate::notch::post_command(match action {
        AppAction::Settings => CMD_SETTINGS,
        AppAction::Quit => CMD_QUIT,
        AppAction::ToggleFullscreen => CMD_HIDE_FULLSCREEN,
    });
}

/// Linux: the shell window that app actions post to is Windows-only, so the bar reports them as unavailable.
#[cfg(not(windows))]
fn app_action(_action: AppAction) {
    log::error("SPOTLIGHT", "app actions are unavailable on this platform");
}

#[cfg(test)]
mod tests {
    use super::*;

    const CTRL: Mods = Mods {
        ctrl: true,
        shift: false,
    };

    fn bar() -> Spotlight {
        Spotlight::new(&NotchSettings::default(), 8)
    }

    #[test]
    fn key_codes_map_to_keys_and_unknown_codes_to_none() {
        assert_eq!(Key::from_code(1), Some(Key::Escape));
        assert_eq!(Key::from_code(10), Some(Key::End));
        assert_eq!(Key::from_code(0), None);
        assert_eq!(Key::from_code(11), Some(Key::Digit(1)));
        assert_eq!(Key::from_code(20), None);
    }

    #[test]
    fn escape_asks_to_hide_once_and_other_keys_do_not() {
        let mut b = bar();
        assert!(b.key(Key::Down, Mods::default()));
        assert!(!b.take_hide());
        assert!(b.key(Key::Escape, Mods::default()));
        assert!(b.take_hide());
        assert!(!b.take_hide());
    }

    #[test]
    fn a_closing_bar_takes_every_key_and_does_not_close_before_the_animation_ends() {
        let mut b = bar();
        assert!(!b.key(Key::Home, Mods::default()));
        b.begin_close();
        assert!(b.key(Key::Home, Mods::default()));
        assert!(!b.closed());
    }

    #[test]
    fn home_and_end_belong_to_the_field_unless_ctrl_is_held() {
        let mut b = bar();
        assert!(!b.key(Key::Home, Mods::default()));
        assert!(!b.key(Key::End, Mods::default()));
        assert!(b.key(Key::Home, CTRL));
        assert!(b.key(Key::End, CTRL));
        assert!(!b.key(Key::Up, CTRL));
    }

    #[test]
    fn losing_focus_hides_only_after_it_was_gained() {
        let mut b = bar();
        b.focus(false);
        assert!(!b.take_hide());
        b.focus(true);
        b.focus(false);
        assert!(b.take_hide());
    }

    #[test]
    fn an_unchanged_query_starts_no_new_search() {
        let mut b = bar();
        b.edited("calc");
        assert!(b.pending);
        b.pending = false;
        b.edited("calc");
        assert!(!b.pending);
    }

    #[test]
    fn an_empty_list_shows_a_searching_message_only_for_a_non_empty_query() {
        let mut b = bar();
        assert_eq!(b.empty_message(), None);
        b.edited("x");
        assert_eq!(b.empty_message(), None, "a search inside the grace period shows nothing");
        b.searching_since = now_ms() - SEARCHING_GRACE_MS;
        assert!(b.searching());
        assert!(b.empty_message().is_some());
        assert_eq!(b.slots(), 1);
        assert_eq!(b.selected_slot(), None);
    }

    #[test]
    fn the_shake_runs_the_keyframes_then_rests() {
        assert!(shake_offset(-1.0).abs() < f32::EPSILON);
        assert!(shake_offset(0.0).abs() < f32::EPSILON);
        assert!((shake_offset(64.0) + 10.0).abs() < 1e-3);
        assert!((shake_offset(128.0) - 8.0).abs() < 1e-3);
        assert!((shake_offset(96.0) + 1.0).abs() < 1e-3);
        assert!(shake_offset(320.0).abs() < f32::EPSILON);
    }

    #[test]
    fn enter_on_nothing_shakes_once_per_cooldown_and_waits_while_searching() {
        let mut b = bar();
        b.search_url.clear();
        b.activate(false);
        assert!(b.shake_x().abs() < f32::EPSILON, "an empty query does not shake");
        b.edited("zzz");
        b.activate(false);
        assert_eq!(b.pending_launch.as_deref(), Some("zzz"));
        b.set_results(Vec::new(), true, "zzz");
        assert!(b.pending_launch.is_none());
        assert!(b.shake_at.is_finite(), "the finished empty search shook");
        let first = b.shake_at;
        b.shake();
        assert!((b.shake_at - first).abs() < f64::EPSILON, "the cooldown holds");
    }

    #[test]
    fn the_top_title_completes_the_query_only_for_its_own_rows() {
        use vnotch_core::spotlight::SpotlightResultKind::Application;
        let mut b = bar();
        b.edited("vis");
        assert_eq!(b.completion(), None);
        b.set_results(
            vec![SpotlightSearchItem::new("a", Application, "Visual Studio", "a")],
            true,
            "vis",
        );
        assert_eq!(b.completion(), Some("ual Studio"));
        b.edited("visu");
        assert_eq!(b.completion(), None, "stale rows do not complete a newer query");
    }

    #[test]
    fn ctrl_digit_runs_the_nth_row_and_a_digit_past_the_list_runs_nothing() {
        use vnotch_core::spotlight::SpotlightResultKind::{Application, File};
        let item = |kind, title: &str| SpotlightSearchItem::new(title, kind, title, title);
        let mut b = bar();
        b.edited("x");
        b.set_results(vec![item(Application, "a1"), item(File, "f")], true, "x");
        assert!(!b.key(Key::Digit(9), Mods { ctrl: true, shift: false }));
        assert!(b.key(Key::Down, Mods::default()));
        assert_eq!(b.selected_row().map(|r| r.title.as_str()), Some("f"));
        assert!((b.list_height() - 3.0 * 58.0).abs() < f32::EPSILON);
    }

    #[test]
    fn enter_before_the_current_results_waits_instead_of_running_a_stale_row() {
        use vnotch_core::spotlight::SpotlightResultKind::Application;
        let app = |t: &str| SpotlightSearchItem::new(t, Application, t, t);
        let mut b = bar();
        b.edited("");
        b.set_results(vec![app("Pinned")], true, "");
        b.edited("cal");
        assert!(b.selected_row().is_some(), "the pinned row is still listed");
        b.activate(false);
        assert_eq!(b.pending_launch.as_deref(), Some("cal"));
        assert!(!b.hide_requested);
    }

    #[test]
    fn an_older_answer_neither_completes_nor_ends_the_search_nor_launches() {
        use vnotch_core::spotlight::SpotlightResultKind::Application;
        let app = |t: &str| SpotlightSearchItem::new(t, Application, t, t);
        let mut b = bar();
        b.edited("calc");
        b.activate(false);
        assert_eq!(b.pending_launch.as_deref(), Some("calc"));
        b.set_results(vec![app("Calendar")], true, "cal");
        assert!(b.pending, "the search for the current query still runs");
        assert_eq!(b.pending_launch.as_deref(), Some("calc"), "no launch from a stale answer");
        assert!(!b.rows_current);
        assert_eq!(b.completion(), None);
        b.set_results(vec![app("Calculator")], true, "calc");
        assert!(b.rows_current && !b.pending);
        assert!(b.pending_launch.is_none(), "the current answer ran the launch");
    }

    #[test]
    fn the_menu_key_opens_the_quick_actions_and_escape_goes_back_before_it_closes_the_bar() {
        use vnotch_core::spotlight::SpotlightResultKind::Application;
        let mut b = bar();
        assert!(!b.key(Key::Menu, Mods::default()), "no row, no actions");
        b.edited("x");
        let app = SpotlightSearchItem::new("a", Application, "App", "C:\\nowhere\\app.exe");
        b.set_results(vec![app], true, "x");
        assert!(b.key(Key::Menu, Mods::default()));
        let (items, selected) = b.actions().expect("open");
        assert_eq!((items.len(), selected), (2, 0), "open and pin: the file does not exist");
        assert!((b.list_height() - layout::actions_height(2)).abs() < f32::EPSILON);
        assert!(b.key(Key::Down, Mods::default()));
        assert_eq!(b.actions().map(|(_, s)| s), Some(1));
        assert!(b.key(Key::Down, Mods::default()));
        assert_eq!(b.actions().map(|(_, s)| s), Some(0), "wraps");
        assert!(!b.key(Key::Home, Mods::default()), "other keys stay with the field");
        assert!(b.key(Key::Escape, Mods::default()));
        assert!(b.actions().is_none() && !b.take_hide());
        assert!(b.key(Key::Escape, Mods::default()));
        assert!(b.take_hide());
    }

    #[test]
    fn typing_closes_the_quick_actions_and_a_pin_outcome_flips_the_row_and_its_action() {
        use vnotch_core::spotlight::SpotlightResultKind::Application;
        let mut b = bar();
        b.edited("x");
        b.set_results(vec![SpotlightSearchItem::new("a", Application, "App", "shell:AppsFolder\\A")], true, "x");
        b.open_actions();
        b.edited("xy");
        assert!(b.actions().is_none());
        b.on_outcome(Outcome::Pinned { target: "SHELL:appsfolder\\a".to_owned(), pinned: true });
        assert!(b.selected_row().is_some_and(|row| row.pinned));
        b.open_actions();
        let kinds: Vec<_> = b.actions().expect("open").0.iter().map(|a| a.kind).collect();
        assert_eq!(kinds, [ActionKind::Open, ActionKind::Unpin]);
    }

    fn app_row(b: &mut Spotlight) {
        use vnotch_core::spotlight::SpotlightResultKind::Application;
        b.edited("x");
        b.set_results(vec![SpotlightSearchItem::new("a", Application, "App", "shell:AppsFolder\\A")], true, "x");
    }

    #[test]
    fn moving_the_selection_closes_the_quick_actions() {
        let mut b = bar();
        app_row(&mut b);
        assert!(b.open_actions());
        assert!(b.key(Key::Home, CTRL));
        assert!(b.actions().is_none());
    }

    #[test]
    fn row_actions_wait_for_the_rows_of_the_current_query() {
        let mut b = bar();
        app_row(&mut b);
        b.edited("xy");
        assert!(!b.open_actions());
        b.run_action(ActionKind::CopyPath);
        assert!(!b.take_hide());
    }

    #[test]
    fn an_outcome_of_an_earlier_session_is_dropped() {
        let mut b = bar();
        b.open(&NotchSettings::default());
        let outcomes = Mailbox::new(null_mut());
        b.outcomes = Some(outcomes.clone());
        outcomes.post((b.session - 1, Outcome::Done));
        b.tick();
        assert!(!b.take_hide());
        outcomes.post((b.session, Outcome::Done));
        b.tick();
        assert!(b.take_hide());
    }
}
