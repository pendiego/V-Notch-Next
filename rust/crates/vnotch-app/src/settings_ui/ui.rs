//! Settings window state and input: page and search, the edited draft, focus, the text being typed,
//! confirmations, banners and what each row's controls do. The Slint view ([`super::slint`]) reads this
//! state and reports every user action through [`Ui::activate`] and the other entry points.

use std::time::{Duration, Instant};

use vnotch_core::settings::model::NotchSettings;
use vnotch_core::settings::store::PresetSessionState;
use super::HWND;

use super::pages::PAGES;
use super::schema::{ActionCx, ActionFn, Button, Confirm, Control, Notice, Tone};
use super::search::{Entry, Index};
use super::textbuf::TextBuf;
use super::{actions, edit, live};
use crate::i18n;

/// How long a button's success or info feedback stays under its row (C# fade 120 + 160 + hold 1300 + fades).
/// Error notices stay until the user acts on that row (or, for the header's, on the window).
const NOTICE_LIFETIME: Duration = Duration::from_millis(2400);

/// Which part of a row's control a region is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The control itself (switch, slider track, dropdown box, text box, button).
    Main,
    /// Dropdown option, radio segment or accent swatch `n`.
    Option(usize),
    /// List item `n` (navigation tab check, ordered item, preset).
    Item(usize),
    /// Move the selected list item up.
    Up,
    /// Move the selected list item down.
    Down,
    /// Show/hide an API key.
    Reveal,
}

/// Footer buttons (C# `ResetButton`, `ApplyButton`, `SaveButton`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Footer {
    /// Reset every setting to its default (after confirmation).
    Reset,
    /// Save without closing.
    Apply,
    /// Save and close.
    Save,
}

/// Banner buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BannerKey {
    /// Restart banner: save and restart now.
    RestartNow,
    /// Restart banner: dismiss.
    RestartLater,
}

/// What a clickable region does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    /// Sidebar page button.
    Nav(usize),
    /// The search box's clear button, or the empty-state "Clear search" button.
    SearchClear,
    /// A row's control.
    Control(Entry, Part),
    /// A footer button.
    Footer(Footer),
    /// A banner button.
    Banner(BannerKey),
    /// Confirmation dialog: `true` confirms.
    Confirm(bool),
    /// A row's card outside its control: clicking it flips a switch row.
    Row(Entry),
    /// The red Quit row under the sidebar pages.
    Quit,
    /// A sidebar sub-item: the section heading at this row of the current page.
    Section(usize),
}

/// Which text the keyboard types into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    /// Nothing is being typed into.
    None,
    /// The sidebar search box.
    Search,
    /// A text, secret or shortcut box.
    Field(Entry),
}

/// What the window must do after an input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reaction {
    /// Nothing visible changed.
    None,
    /// Repaint.
    Redraw,
    /// Close the window (after reverting uncommitted edits).
    Close,
    /// Close the window, keeping the saved edits.
    CloseSaved,
}

/// What an accepted confirmation runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Then {
    /// Switch a toggle on.
    ToggleOn(Entry),
    /// Run a row's button.
    Button(Entry),
    /// Reset every setting.
    Reset,
    /// Discard the unsaved edits and close the window.
    Discard,
    /// Discard the unsaved edits and quit the app.
    DiscardQuit,
}

/// A confirmation dialog waiting for an answer.
#[derive(Clone, Copy, Debug)]
pub struct Pending {
    /// Texts.
    pub confirm: Confirm,
    /// What confirming does.
    pub then: Then,
}

const RESET_CONFIRM: Confirm = Confirm {
    title: "settings.reset.title",
    message: "settings.reset.confirm",
    detail: None,
    danger: true,
};

const DISCARD_CONFIRM: Confirm = Confirm {
    title: "settings.discard.title",
    message: "settings.discard.message",
    detail: None,
    danger: true,
};

const QUIT_DISCARD_CONFIRM: Confirm = Confirm {
    title: "settings.quitDiscard.title",
    message: "settings.quitDiscard.message",
    detail: None,
    danger: true,
};

/// The settings window's state.
pub struct Ui {
    /// Selected page index into [`PAGES`].
    pub page: usize,
    /// Sidebar search text; a non-blank query shows search results.
    pub query: TextBuf,
    /// Results of the current query.
    pub results: Vec<Entry>,
    index: Option<Index>,
    /// The edited settings (the live settings while the session previews them).
    pub draft: NotchSettings,
    /// Where typed characters go.
    pub focus: Focus,
    /// Buffer of the focused field.
    pub field: TextBuf,
    /// The control keyboard input is aimed at.
    pub key_focus: Option<Target>,
    /// Secret rows whose key is shown in clear.
    pub revealed: Vec<Entry>,
    /// Feedback under rows, with when it was posted.
    pub notices: Vec<(Entry, Notice, Instant)>,
    /// Selected item of ordered lists.
    pub selected: Vec<(Entry, usize)>,
    /// Open confirmation dialog.
    pub confirm: Option<Pending>,
    /// The restart-required banner is shown.
    pub restart_banner: bool,
    /// Last performance-preset state of the store.
    pub presets: Option<PresetSessionState>,
    /// The preset this PC's hardware fits (`-1` until detected).
    pub recommended: i32,
    /// Foldable sections whose state differs from their default.
    pub flipped: Vec<Entry>,
    /// The settings window (owner of dialogs).
    pub hwnd: HWND,
    /// A section heading (row of the current page) the content must scroll to; the window takes it.
    pub scroll_request: Option<usize>,
}

impl Ui {
    /// A fresh state on page `page` editing `draft`.
    #[must_use]
    pub fn new(page: usize, draft: NotchSettings, hwnd: HWND) -> Self {
        let presets = live::preset_status(&draft);
        Self {
            page,
            query: TextBuf::default(),
            results: Vec::new(),
            index: None,
            draft,
            focus: Focus::None,
            field: TextBuf::default(),
            key_focus: None,
            revealed: Vec::new(),
            notices: Vec::new(),
            selected: Vec::new(),
            confirm: None,
            restart_banner: false,
            presets,
            recommended: -1,
            flipped: Vec::new(),
            hwnd,
            scroll_request: None,
        }
    }

    /// Whether the content shows search results instead of a page.
    #[must_use]
    pub fn searching(&self) -> bool {
        !self.query.text().trim().is_empty()
    }

    /// Re-runs the search for the current query (and rebuilds the index after a language change).
    pub fn research(&mut self) {
        if !self.searching() {
            self.results.clear();
            return;
        }
        if !self.index.as_ref().is_some_and(Index::is_current) {
            self.index = Some(Index::build());
        }
        self.results = self
            .index
            .as_ref()
            .map_or_else(Vec::new, |i| i.find(self.query.text()));
    }

    /// Rows shown by the current view and allowed by their visibility rules.
    #[must_use]
    pub fn entries(&self) -> Vec<Entry> {
        let all: Vec<Entry> = if self.searching() {
            self.results.clone()
        } else {
            (0..PAGES[self.page].rows.len())
                .map(|row| Entry {
                    page: self.page,
                    row,
                })
                .collect()
        };
        all.into_iter().filter(|e| self.visible(*e)).collect()
    }

    /// Whether `entry` is shown: its visibility rule holds, and a sub-option of a switched-off parent is
    /// hidden (outside search, where a match stays listed, dimmed).
    #[must_use]
    pub fn visible(&self, entry: Entry) -> bool {
        if !self.shown(entry) {
            return false;
        }
        if self.searching() {
            return true;
        }
        if matches!(entry.row().control, Control::Section) {
            return entry.row == 0 || self.section_len(entry) > 0;
        }
        !self.under_folded_section(entry)
    }

    /// `entry`'s own rules, ignoring folding.
    fn shown(&self, entry: Entry) -> bool {
        let row = entry.row();
        row.visible.is_none_or(|p| p(&self.draft))
            && !(row.child && !self.searching() && !self.enabled(entry))
    }

    /// Whether the section heading `section` hides its rows: every section but a page's first (or one marked `open`) starts
    /// folded and a click flips it. Search never folds.
    #[must_use]
    pub fn folded(&self, section: Entry) -> bool {
        !self.searching()
            && section.row > 0
            && matches!(section.row().control, Control::Section)
            && (section.row().open || section.row().open_if.is_some_and(|p| p(&self.draft)))
                == self.flipped.contains(&section)
    }

    /// Foldable heading `section` (not a page's first row, and not while searching).
    #[must_use]
    pub fn foldable(&self, section: Entry) -> bool {
        !self.searching() && section.row > 0
    }

    /// How many rows the section `section` holds.
    #[must_use]
    pub fn section_len(&self, section: Entry) -> usize {
        (section.row + 1..PAGES[section.page].rows.len())
            .map(|row| Entry {
                page: section.page,
                row,
            })
            .take_while(|e| !matches!(e.row().control, Control::Section))
            .filter(|e| {
                !matches!(e.row().control, Control::Note | Control::Warning) && self.shown(*e)
            })
            .count()
    }

    fn under_folded_section(&self, entry: Entry) -> bool {
        let rows = PAGES[entry.page].rows;
        if matches!(entry.row().control, Control::Section) {
            return false;
        }
        rows[..entry.row]
            .iter()
            .rposition(|r| matches!(r.control, Control::Section))
            .is_some_and(|row| {
                self.folded(Entry {
                    page: entry.page,
                    row,
                })
            })
    }

    /// Whether `entry` accepts input (its enablement rule holds).
    #[must_use]
    pub fn enabled(&self, entry: Entry) -> bool {
        entry.row().enabled.is_none_or(|p| p(&self.draft))
    }

    /// The selected item of list row `entry`.
    #[must_use]
    pub fn selected_item(&self, entry: Entry) -> usize {
        self.selected
            .iter()
            .find(|(e, _)| *e == entry)
            .map_or(0, |(_, i)| *i)
    }

    fn select_item(&mut self, entry: Entry, index: usize) {
        self.selected.retain(|(e, _)| *e != entry);
        self.selected.push((entry, index));
    }

    /// The live notice under `entry`, if any.
    #[must_use]
    pub fn notice(&self, entry: Entry) -> Option<&Notice> {
        self.notices
            .iter()
            .rev()
            .find(|(e, _, _)| *e == entry)
            .map(|(_, n, _)| n)
    }

    fn post(&mut self, entry: Entry, notice: Notice) {
        self.notices.retain(|(e, _, _)| *e != entry);
        self.notices.push((entry, notice, Instant::now()));
    }

    /// Drops the error notice under `entry`: the user acted on it.
    fn clear_error(&mut self, entry: Entry) {
        self.notices
            .retain(|(e, n, _)| !(*e == entry && n.tone == Tone::Error));
    }

    /// Drops expired notices; returns whether any was dropped. Errors stay until [`Self::clear_error`].
    pub fn expire_notices(&mut self) -> bool {
        let before = self.notices.len();
        self.notices
            .retain(|(_, n, at)| n.tone == Tone::Error || at.elapsed() < NOTICE_LIFETIME);
        before != self.notices.len()
    }

    // ---- edits --------------------------------------------------------------------------------

    /// Previews the draft on every window and shows the restart banner when the change needs one
    /// (C# `ProcessPriorityCombo_SelectionChanged` / `ApplyEffectiveGpuPreference`).
    pub fn commit_draft(&mut self) {
        let (next, changed) = live::preview(&self.draft);
        self.draft = next;
        if !changed {
            return;
        }
        let baseline = live::baseline();
        // Priority is applied live by the preview; only the GPU preference needs a restart.
        if actions::effective_gpu_preference(&self.draft)
            != actions::effective_gpu_preference(&baseline)
        {
            self.restart_banner = true;
        }
        self.presets = live::preset_status(&self.draft);
    }

    /// Takes the live settings after another window changed them.
    pub fn settings_changed(&mut self) {
        let current = live::current();
        if !current.value_equals(&self.draft) {
            self.draft = (*current).clone();
            self.presets = live::preset_status(&self.draft);
        }
        if self.index.as_ref().is_some_and(|i| !i.is_current()) {
            self.research();
        }
    }

    /// Whether the edited settings differ from the last saved settings (the session baseline).
    #[must_use]
    pub fn dirty(&self) -> bool {
        !self.draft.value_equals(&live::baseline())
    }

    /// Saves the live settings (Apply); shows the failure under the footer.
    pub fn apply(&mut self) -> bool {
        match live::apply() {
            Ok(()) => true,
            Err(e) => {
                crate::log::error("SETTINGS", &e);
                let text = super::tr_fmt("error.settingsSave", &[&e]);
                self.post(FOOTER_ENTRY, Notice::new(text, Tone::Error));
                false
            }
        }
    }

    /// Sets slider `entry` to `fraction` (0 = min, 1 = max) of its range and commits the preview.
    pub fn slide_to(&mut self, entry: Entry, fraction: f64) {
        let Control::Slider(_, range) = entry.row().control else {
            return;
        };
        let shown = range.min + fraction.clamp(0.0, 1.0) * (range.max - range.min);
        edit::set_slider(entry.row(), &mut self.draft, shown);
        self.commit_draft();
    }

    // ---- activation (pointer release, Enter or Space) ----------------------------------------

    /// Runs what `target` does.
    pub fn activate(&mut self, target: Target) -> Reaction {
        self.clear_error(FOOTER_ENTRY);
        if let Target::Control(entry, _) | Target::Row(entry) = target {
            self.clear_error(entry);
        }
        match target {
            Target::Nav(i) => self.select_page(i),
            Target::SearchClear => {
                self.query = TextBuf::default();
                self.research();
                self.focus = Focus::Search;
                Reaction::Redraw
            }
            Target::Control(entry, part) if self.enabled(entry) => {
                self.activate_control(entry, part)
            }
            Target::Footer(f) => self.footer(f),
            Target::Banner(b) => self.banner(b),
            Target::Confirm(yes) => self.answer(yes),
            Target::Row(entry) if self.enabled(entry) => self.activate_row(entry),
            Target::Quit => self.request_quit(),
            Target::Section(row) => self.go_to_section(row),
            Target::Control(..) | Target::Row(_) => Reaction::Redraw,
        }
    }

    /// Unfolds the section heading at `row` (never folds it) and asks for it to be scrolled to the top.
    fn go_to_section(&mut self, row: usize) -> Reaction {
        let entry = Entry {
            page: self.page,
            row,
        };
        if self.searching() || !matches!(entry.row().control, Control::Section) {
            return Reaction::None;
        }
        if self.folded(entry) {
            self.activate_control(entry, Part::Main);
        }
        self.scroll_request = Some(row);
        Reaction::Redraw
    }

    fn activate_row(&mut self, entry: Entry) -> Reaction {
        if matches!(entry.row().control, Control::Toggle { .. }) {
            self.flip(entry);
        }
        Reaction::Redraw
    }

    fn select_page(&mut self, index: usize) -> Reaction {
        self.page = index;
        self.query = TextBuf::default();
        self.results.clear();
        crate::log::info("SETTINGS", &format!("page {}", PAGES[index].id));
        if PAGES[index].id == "devices" {
            // Hardware may have changed since the window opened.
            super::devices::refresh();
        }
        Reaction::Redraw
    }

    /// Shows page `index` of [`PAGES`], as its sidebar button does.
    pub fn show_page(&mut self, index: usize) {
        self.select_page(index);
    }

    fn activate_control(&mut self, entry: Entry, part: Part) -> Reaction {
        let row = entry.row();
        match (row.control, part) {
            (Control::Toggle { .. }, _) => self.flip(entry),
            (Control::Section, Part::Main) => {
                if let Some(i) = self.flipped.iter().position(|e| *e == entry) {
                    self.flipped.remove(i);
                } else {
                    self.flipped.push(entry);
                }
            }
            (Control::Radio(..), Part::Option(i)) => {
                edit::set_toggle(row, &mut self.draft, i == 1);
                self.commit_draft();
            }
            (Control::Choice(..), Part::Option(i)) => self.choose(entry, i),
            (Control::Text(..) | Control::Secret(_), Part::Main) => self.focus_field(entry),
            (Control::Secret(_), Part::Reveal) => self.toggle_reveal(entry),
            (Control::Accent, Part::Option(i)) => {
                edit::set_accent(&mut self.draft, i);
                self.commit_draft();
            }
            (Control::NavTabs, Part::Item(i)) => self.flip_tab(i),
            (Control::Order(_), Part::Item(i)) => self.select_item(entry, i),
            (Control::Order(_) | Control::NavTabs, Part::Up) => self.step_item(entry, -1),
            (Control::Order(_) | Control::NavTabs, Part::Down) => self.step_item(entry, 1),
            (Control::Presets, Part::Item(i)) => self.pick_preset(entry, i),
            (Control::Button(b), Part::Main) => self.press_button(entry, b),
            _ => {}
        }
        Reaction::Redraw
    }

    fn flip(&mut self, entry: Entry) {
        self.blur_field();
        let row = entry.row();
        let on = !edit::toggled(row, &mut self.draft);
        if let Control::Toggle {
            confirm: Some(confirm),
            ..
        } = row.control
            && on
        {
            self.confirm = Some(Pending {
                confirm,
                then: Then::ToggleOn(entry),
            });
            return;
        }
        edit::set_toggle(row, &mut self.draft, on);
        self.commit_draft();
    }

    /// Selects option `index` of dropdown `entry`.
    pub fn choose(&mut self, entry: Entry, index: usize) {
        let choices = edit::options(entry.row(), &self.draft);
        if let Some(choice) = choices.get(index) {
            edit::choose(entry.row(), &mut self.draft, &choice.value);
            self.commit_draft();
        }
    }

    fn toggle_reveal(&mut self, entry: Entry) {
        if let Some(i) = self.revealed.iter().position(|e| *e == entry) {
            self.revealed.remove(i);
        } else {
            self.revealed.push(entry);
        }
    }

    /// C# `UpdateNavTabVisibility`: the Camera tab mirrors `HideCamera` and the Controls tab `ModuleControls` (when shown);
    /// the last tab shown cannot be hidden.
    fn flip_tab(&mut self, index: usize) {
        let order = edit::nav_tab_order(&self.draft);
        let Some(token) = order.get(index) else {
            return;
        };
        if edit::is_last_visible_tab(&self.draft, token) {
            return;
        }
        let visible = edit::nav_tab_visible(&self.draft, token);
        if token == "Camera" {
            self.draft.hide_camera = visible;
        }
        if token == "Controls" && !visible {
            // The tab is hidden while the module is off: ticking it turns the module on.
            self.draft.module_controls = true;
        }
        let tabs = super::value::csv_with_token(&self.draft.visible_nav_tabs, token, !visible);
        self.draft.visible_nav_tabs = tabs;
        self.commit_draft();
    }

    pub(super) fn list_len(&self, entry: Entry) -> usize {
        match entry.row().control {
            Control::Order(list) => (list.items)(&self.draft).len(),
            Control::NavTabs => edit::nav_tab_order(&self.draft).len(),
            _ => 0,
        }
    }

    /// Moves list item `from` of row `entry` to slot `to`.
    pub fn move_item(&mut self, entry: Entry, from: usize, to: usize) {
        if from == to {
            return;
        }
        match entry.row().control {
            Control::Order(list) => {
                let items = edit::moved((list.items)(&self.draft), from, to);
                edit::set_order(entry.row(), &mut self.draft, &items);
            }
            Control::NavTabs => {
                let items = edit::moved(edit::nav_tab_order(&self.draft), from, to);
                self.draft.nav_tab_order = items.join(",");
            }
            _ => return,
        }
        self.select_item(entry, to);
        self.commit_draft();
    }

    /// Moves the selected item of list `entry` by `delta` slots.
    pub fn step_item(&mut self, entry: Entry, delta: isize) {
        let len = self.list_len(entry);
        let from = self.selected_item(entry);
        let to = from as isize + delta;
        if len > 0 && to >= 0 && (to as usize) < len {
            self.move_item(entry, from, to as usize);
        }
    }

    // ---- text fields --------------------------------------------------------------------------

    fn focus_field(&mut self, entry: Entry) {
        if self.focus == Focus::Field(entry) {
            return;
        }
        self.blur_field();
        let text = edit::text_value(entry.row(), &mut self.draft.clone());
        self.field = TextBuf::new(&text);
        self.focus = Focus::Field(entry);
    }

    /// Focuses text row `entry` and replaces its text with `text`, then writes it into the draft.
    pub fn edit_field(&mut self, entry: Entry, text: &str) {
        self.focus_field(entry);
        self.field = TextBuf::new(text);
        self.sync_field(false);
    }

    /// Replaces the search text with `text` and focuses the search box.
    pub fn set_query(&mut self, text: &str) {
        self.query = TextBuf::new(text);
        self.focus = Focus::Search;
        self.research();
    }

    /// Writes the focused field into the draft (every keystroke for plain text, as C# previews
    /// `TextChanged`; shortcuts and colours only when committed).
    pub fn sync_field(&mut self, final_commit: bool) {
        let Focus::Field(entry) = self.focus else {
            return;
        };
        let kind = match entry.row().control {
            Control::Text(_, kind) => Some(kind),
            _ => None,
        };
        let live = !matches!(
            kind,
            Some(super::schema::TextKind::Color | super::schema::TextKind::Hotkey)
        );
        if !(live || final_commit) {
            return;
        }
        let text = self.field.text().to_owned();
        if kind == Some(super::schema::TextKind::Hotkey) && super::hotkey::is_preview(&text) {
            return;
        }
        match edit::set_text(entry.row(), &mut self.draft, &text) {
            Ok(()) => {
                self.clear_error(entry);
                self.commit_draft();
            }
            Err(edit::Refused::Color) => {
                self.post(
                    entry,
                    Notice::new(i18n::tr("aiUsage.colorError"), Tone::Error),
                );
            }
        }
    }

    /// Commits and leaves the focused field.
    pub fn blur_field(&mut self) {
        if let Focus::Field(entry) = self.focus {
            self.clear_error(entry);
        }
        self.sync_field(true);
        self.focus = Focus::None;
    }

    /// Shows a refusal under the focused field.
    pub fn refuse_field(&mut self, key: &str) {
        self.refuse_field_text(i18n::tr(key));
    }

    /// Shows the refusal `text` under the focused field.
    pub fn refuse_field_text(&mut self, text: String) {
        if let Focus::Field(entry) = self.focus {
            self.post(entry, Notice::new(text, Tone::Error));
        }
    }

    // ---- buttons, presets, confirmations ------------------------------------------------------

    fn press_button(&mut self, entry: Entry, button: Button) {
        if let Some(confirm) = button.confirm {
            self.confirm = Some(Pending {
                confirm,
                then: Then::Button(entry),
            });
            return;
        }
        self.run(entry, button.run);
    }

    fn run(&mut self, entry: Entry, f: ActionFn) {
        let mut draft = self.draft.clone();
        let mut cx = ActionCx {
            hwnd: self.hwnd,
            draft: &mut draft,
        };
        let notice = f(&mut cx);
        self.draft = draft;
        self.commit_draft();
        if let Some(n) = notice {
            self.post(entry, n);
        }
    }

    /// Previews preset `index` as the draft. It, the selection and the backup it captures are saved by Apply or Save
    /// like any other edit, and dropped when the edits are discarded.
    fn pick_preset(&mut self, entry: Entry, index: usize) {
        let has_backup = self.presets.as_ref().is_some_and(|p| p.has_user_backup);
        let id = edit::preset_ids(has_backup)
            .get(index)
            .copied()
            .unwrap_or(-1);
        let Some(state) = live::prepare_preset(id, &self.draft) else {
            return;
        };
        let Some(next) = state.snapshot.clone().filter(|_| state.prepared) else {
            return;
        };
        self.draft = next;
        self.commit_draft();
        live::stage_preset(&live::current(), id == -2);
        self.presets = live::preset_status(&self.draft);
        let key = match (id, state.captured_backup) {
            (-2, _) => "settings.performance.preset.statusRestored",
            (_, true) => "settings.performance.preset.statusBackedUp",
            _ => "settings.performance.preset.statusApplied",
        };
        self.post(entry, Notice::new(i18n::tr(key), Tone::Success));
    }

    fn answer(&mut self, yes: bool) -> Reaction {
        let Some(pending) = self.confirm.take() else {
            return Reaction::Redraw;
        };
        if !yes {
            return Reaction::Redraw;
        }
        match pending.then {
            Then::ToggleOn(entry) => {
                edit::set_toggle(entry.row(), &mut self.draft, true);
                self.commit_draft();
            }
            Then::Button(entry) => {
                if let Control::Button(b) = entry.row().control {
                    self.run(entry, b.run);
                }
            }
            Then::Reset => self.reset(),
            Then::Discard => return Reaction::Close,
            Then::DiscardQuit => {
                live::revert();
                self.settings_changed();
                crate::notch::request_quit();
            }
        }
        Reaction::Redraw
    }

    /// C# `Reset_Click`: defaults, previewed (not saved).
    fn reset(&mut self) {
        let mut defaults = NotchSettings::default();
        super::glass::ensure_custom(&mut defaults);
        // Bookkeeping, not preferences: a reset must not look like an old file or bring back first-run notices.
        defaults.settings_version = self.draft.settings_version;
        defaults.last_run_version.clone_from(&self.draft.last_run_version);
        defaults.has_seen_cpp26_notice = self.draft.has_seen_cpp26_notice;
        // Launch at logon is not a look to reset: Save would otherwise register it without being asked.
        defaults.auto_start = self.draft.auto_start;
        self.draft = defaults;
        self.commit_draft();
        self.research();
    }

    fn footer(&mut self, which: Footer) -> Reaction {
        self.blur_field();
        match which {
            Footer::Reset => {
                self.confirm = Some(Pending {
                    confirm: RESET_CONFIRM,
                    then: Then::Reset,
                });
                Reaction::Redraw
            }
            Footer::Apply => {
                if self.dirty() {
                    self.apply();
                }
                Reaction::Redraw
            }
            Footer::Save => {
                if self.apply() {
                    Reaction::CloseSaved
                } else {
                    Reaction::Redraw
                }
            }
        }
    }

    fn banner(&mut self, which: BannerKey) -> Reaction {
        match which {
            BannerKey::RestartNow => {
                self.blur_field();
                let failed = self.apply().then(actions::restart_with_notice).flatten();
                if let Some(notice) = failed {
                    self.post(FOOTER_ENTRY, notice);
                }
            }
            BannerKey::RestartLater => self.restart_banner = false,
        }
        Reaction::Redraw
    }

    /// Escape: closes the innermost layer (dialog, field, search), else the window.
    pub fn escape(&mut self) -> Reaction {
        if self.confirm.take().is_some() {
            return Reaction::Redraw;
        }
        if self.focus == Focus::Search && !self.query.is_empty() {
            self.query = TextBuf::default();
            self.research();
            return Reaction::Redraw;
        }
        if self.focus != Focus::None {
            self.blur_field();
            return Reaction::Redraw;
        }
        self.request_close()
    }

    /// Quits the app; while edits are unsaved a confirmation asks first, as closing the window does.
    fn request_quit(&mut self) -> Reaction {
        if self.dirty() {
            if self.confirm.is_none() {
                self.confirm = Some(Pending {
                    confirm: QUIT_DISCARD_CONFIRM,
                    then: Then::DiscardQuit,
                });
            }
        } else {
            crate::notch::request_quit();
        }
        Reaction::Redraw
    }

    /// Closes the window; while edits are unsaved it never closes here: a dialog already open stays up, otherwise a
    /// confirmation asks whether to discard them (its confirm button closes).
    pub fn request_close(&mut self) -> Reaction {
        if !self.dirty() {
            return Reaction::Close;
        }
        if self.confirm.is_none() {
            self.confirm = Some(Pending {
                confirm: DISCARD_CONFIRM,
                then: Then::Discard,
            });
        }
        Reaction::Redraw
    }
}

/// Pseudo-entry the footer's notices are posted under.
pub const FOOTER_ENTRY: Entry = Entry {
    page: usize::MAX,
    row: usize::MAX,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_open_section_starts_unfolded_and_folds_on_click() {
        let page = super::super::pages::index_of("appearance").expect("page");
        let skins = (0..PAGES[page].rows.len())
            .map(|row| Entry { page, row })
            .find(|e| e.row().label == "settings.skins")
            .expect("skins section");
        let pill = (0..PAGES[page].rows.len())
            .map(|row| Entry { page, row })
            .find(|e| e.row().label == "settings.secPill")
            .expect("pill section");
        let mut ui = Ui::new(page, live::baseline(), std::ptr::null_mut());
        assert!(!ui.folded(skins), "marked open");
        assert!(ui.folded(pill), "others stay folded");
        ui.activate_control(skins, Part::Main);
        assert!(ui.folded(skins));
        ui.activate_control(pill, Part::Main);
        assert!(!ui.folded(pill));
    }

    #[test]
    fn a_section_link_unfolds_a_folded_section_and_never_folds_one() {
        let page = super::super::pages::index_of("appearance").expect("page");
        let find = |label: &str| {
            (0..PAGES[page].rows.len())
                .map(|row| Entry { page, row })
                .find(|e| e.row().label == label)
                .expect("section")
        };
        let (skins, pill) = (find("settings.skins"), find("settings.secPill"));
        let mut ui = Ui::new(page, live::baseline(), std::ptr::null_mut());
        assert!(ui.folded(pill));
        assert!(matches!(ui.activate(Target::Section(pill.row)), Reaction::Redraw));
        assert!(!ui.folded(pill), "a folded section opens");
        assert_eq!(ui.scroll_request, Some(pill.row));
        assert!(matches!(ui.activate(Target::Section(pill.row)), Reaction::Redraw));
        assert!(!ui.folded(pill), "an open section stays open");
        ui.scroll_request = None;
        assert!(!ui.folded(skins));
        ui.activate(Target::Section(skins.row));
        assert!(!ui.folded(skins), "an open-by-default section stays open");
        assert_eq!(ui.scroll_request, Some(skins.row));
    }

    #[test]
    fn repeated_close_requests_keep_asking_while_edits_are_unsaved() {
        let mut draft = live::baseline();
        draft.enable_weather = !draft.enable_weather;
        let mut ui = Ui::new(0, draft, std::ptr::null_mut());
        assert!(matches!(ui.request_close(), Reaction::Redraw));
        assert!(ui.confirm.is_some());
        assert!(matches!(ui.request_close(), Reaction::Redraw));
        assert!(ui.confirm.is_some());
    }

    #[test]
    fn ticking_the_controls_tab_turns_the_module_back_on() {
        let draft = NotchSettings {
            module_controls: false,
            ..NotchSettings::default()
        };
        let mut ui = Ui::new(0, draft, std::ptr::null_mut());
        let index = edit::nav_tab_order(&ui.draft)
            .iter()
            .position(|t| t == "Controls")
            .unwrap();
        assert!(!edit::nav_tab_visible(&ui.draft, "Controls"));
        ui.flip_tab(index);
        assert!(ui.draft.module_controls);
        assert!(edit::nav_tab_visible(&ui.draft, "Controls"));
    }

    #[test]
    fn close_request_closes_when_nothing_is_unsaved() {
        let mut ui = Ui::new(0, live::baseline(), std::ptr::null_mut());
        assert!(matches!(ui.request_close(), Reaction::Close));
    }

    #[test]
    fn reset_restores_preferences_but_keeps_the_file_bookkeeping() {
        let mut draft = live::baseline();
        draft.settings_version = 15;
        draft.last_run_version = "9.9.9".to_owned();
        draft.has_seen_cpp26_notice = true;
        draft.enable_weather = !NotchSettings::default().enable_weather;
        let mut ui = Ui::new(0, draft, std::ptr::null_mut());
        ui.reset();
        assert_eq!(ui.draft.enable_weather, NotchSettings::default().enable_weather);
        assert_eq!(ui.draft.settings_version, 15);
        assert_eq!(ui.draft.last_run_version, "9.9.9");
        assert!(ui.draft.has_seen_cpp26_notice);
    }
}
