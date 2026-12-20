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
    /// A banner button.
    Banner(BannerKey),
    /// Confirmation dialog: `true` confirms.
    Confirm(bool),
    /// A row's card outside its control: clicking it flips a switch row.
    Row(Entry),
    /// The red Quit row under the sidebar pages.
    Quit,
}

/// One section of a page: its heading row and its rows. The sidebar lists the page's sections as
/// sub-items; every section of the page is stacked in one scroll.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SectionSpan {
    /// The heading row, when the section has one.
    pub heading: Option<usize>,
    pub rows: std::ops::Range<usize>,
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
    /// Close the window.
    Close,
}

/// What an accepted confirmation runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Then {
    /// Switch a toggle on.
    ToggleOn(Entry),
    /// Run a row's button.
    Button(Entry),
}

/// A confirmation dialog waiting for an answer.
#[derive(Clone, Copy, Debug)]
pub struct Pending {
    /// Texts.
    pub confirm: Confirm,
    /// What confirming does.
    pub then: Then,
}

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
    /// The lone modifier of a voice-typing shortcut held down in a shortcut field, accepted on key up.
    pub lone: Option<u32>,
    /// Selected item of ordered lists.
    pub selected: Vec<(Entry, usize)>,
    /// Open confirmation dialog.
    pub confirm: Option<Pending>,
    close_refused: bool,
    /// The restart-required banner is shown.
    pub restart_banner: bool,
    /// Last performance-preset state of the store.
    pub presets: Option<PresetSessionState>,
    /// The preset this PC's hardware fits (`-1` until detected).
    pub recommended: i32,
    /// The settings window (owner of dialogs).
    pub hwnd: HWND,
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
            lone: None,
            selected: Vec::new(),
            confirm: None,
            close_refused: false,
            restart_banner: false,
            presets,
            recommended: -1,
            hwnd,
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

    /// Rows shown by the current view and allowed by their visibility rules. Outside search that is
    /// the whole page in one scroll: every section heading (unless it repeats the page title) and
    /// every visible row under it.
    #[must_use]
    pub fn entries(&self) -> Vec<Entry> {
        if self.searching() {
            return self.results.iter().copied().filter(|e| self.visible(*e)).collect();
        }
        let title = i18n::tr(PAGES[self.page].label);
        self.sections()
            .into_iter()
            .flat_map(|s| {
                let heading = s
                    .heading
                    .filter(|h| i18n::tr(PAGES[self.page].rows[*h].label) != title);
                heading.into_iter().chain(s.rows).map(|row| Entry { page: self.page, row })
            })
            .filter(|e| self.visible(*e))
            .collect()
    }

    /// The shown sections of the current page, in order: the rows before its first heading, then one
    /// per heading. A section without a visible row is left out. Empty while searching (results are
    /// not grouped by section).
    #[must_use]
    pub fn sections(&self) -> Vec<SectionSpan> {
        if self.searching() {
            return Vec::new();
        }
        let rows = PAGES[self.page].rows;
        let is_heading = |row: usize| matches!(rows[row].control, Control::Section);
        let mut starts: Vec<usize> = vec![0];
        starts.extend((1..rows.len()).filter(|row| is_heading(*row)));
        starts.push(rows.len());
        let mut out = Vec::new();
        for w in starts.windows(2) {
            let raw_heading = is_heading(w[0]).then_some(w[0]);
            let content = w[0] + usize::from(raw_heading.is_some())..w[1];
            let shown = content
                .clone()
                .any(|row| self.visible(Entry { page: self.page, row }));
            if !shown {
                continue;
            }
            out.push(SectionSpan {
                heading: raw_heading,
                rows: content,
            });
        }
        out
    }

    /// Whether `entry` is shown: its visibility rule holds, and a sub-option of a switched-off parent is
    /// hidden (outside search, where a match stays listed, dimmed).
    #[must_use]
    pub fn visible(&self, entry: Entry) -> bool {
        let row = entry.row();
        row.visible.is_none_or(|p| p(&self.draft))
            && !(row.child && !self.searching() && !self.enabled(entry))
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

    /// Shows the draft on every window without writing it yet (typing, dragging a slider).
    pub fn preview_draft(&mut self) {
        let (next, _) = live::preview(&self.draft);
        self.draft = next;
        self.presets = live::preset_status(&self.draft);
    }

    /// Previews the draft and writes it to `settings.json`; returns whether it is written (C# `ApplyEffectiveGpuPreference`).
    pub fn commit_draft(&mut self) -> bool {
        self.preview_draft();
        if !self.dirty() {
            return true;
        }
        // Priority is applied live by the preview; only the GPU preference needs a restart.
        if actions::effective_gpu_preference(&self.draft)
            != actions::effective_gpu_preference(&live::baseline())
        {
            self.restart_banner = true;
        }
        let saved = self.apply();
        if saved && !self.dirty() {
            self.close_refused = false;
        }
        saved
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

    /// Writes the live settings to disk; shows the failure in the header subtitle.
    pub fn apply(&mut self) -> bool {
        match live::apply() {
            Ok(()) => true,
            Err(e) => {
                crate::log::error("SETTINGS", &e);
                let text = super::tr_fmt("error.settingsSave", &[&e]);
                self.post(WINDOW_ENTRY, Notice::new(text, Tone::Error));
                false
            }
        }
    }

    /// Sets slider `entry` to `fraction` (0 = min, 1 = max) of its range and previews it.
    pub fn slide_to(&mut self, entry: Entry, fraction: f64) {
        let Control::Slider(_, range) = entry.row().control else {
            return;
        };
        let shown = range.min + fraction.clamp(0.0, 1.0) * (range.max - range.min);
        edit::set_slider(entry.row(), &mut self.draft, shown);
        self.preview_draft();
    }

    /// Ends a slider drag: sets the final value and commits it.
    pub fn slide_end(&mut self, entry: Entry, fraction: f64) {
        self.slide_to(entry, fraction);
        self.commit_draft();
    }

    // ---- activation (pointer release, Enter or Space) ----------------------------------------

    /// Runs what `target` does.
    pub fn activate(&mut self, target: Target) -> Reaction {
        self.clear_error(WINDOW_ENTRY);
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
            Target::Banner(b) => self.banner(b),
            Target::Confirm(yes) => self.answer(yes),
            Target::Row(entry) if self.enabled(entry) => self.activate_row(entry),
            Target::Quit => self.quit(),
            Target::Control(..) | Target::Row(_) => Reaction::Redraw,
        }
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

    /// C# `UpdateNavTabVisibility`: the Controls tab mirrors `ModuleControls` (when shown); the last tab shown
    /// cannot be hidden.
    fn flip_tab(&mut self, index: usize) {
        let order = edit::nav_tab_order(&self.draft);
        let Some(token) = order.get(index) else {
            return;
        };
        if edit::is_last_visible_tab(&self.draft, token) {
            return;
        }
        let visible = edit::nav_tab_visible(&self.draft, token);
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
                if final_commit {
                    self.commit_draft();
                } else {
                    self.preview_draft();
                }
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
        let saved = self.commit_draft();
        if let Some(n) = notice
            && (saved || n.tone != Tone::Success)
        {
            self.post(entry, n);
        }
    }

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
        self.preview_draft();
        live::stage_preset(&live::current(), id == -2);
        let saved = self.commit_draft();
        self.presets = live::preset_status(&self.draft);
        if saved {
            let key = match (id, state.captured_backup) {
                (-2, _) => "settings.performance.preset.statusRestored",
                (_, true) => "settings.performance.preset.statusBackedUp",
                _ => "settings.performance.preset.statusApplied",
            };
            self.post(entry, Notice::new(i18n::tr(key), Tone::Success));
        }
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
        }
        Reaction::Redraw
    }

    fn banner(&mut self, which: BannerKey) -> Reaction {
        match which {
            BannerKey::RestartNow => {
                self.blur_field();
                let failed = self.apply().then(actions::restart_with_notice).flatten();
                if let Some(notice) = failed {
                    self.post(WINDOW_ENTRY, notice);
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

    fn close_ready(&mut self) -> bool {
        if self.flush_pending() {
            self.close_refused = false;
            return true;
        }
        if self.close_refused {
            return true;
        }
        self.close_refused = true;
        false
    }

    fn quit(&mut self) -> Reaction {
        if !self.close_ready() {
            return Reaction::Redraw;
        }
        crate::notch::request_quit();
        Reaction::Redraw
    }

    /// Closes the window after committing input still being edited. A failed write refuses once, then closes.
    pub fn request_close(&mut self) -> Reaction {
        if !self.close_ready() {
            return Reaction::Redraw;
        }
        Reaction::Close
    }

    /// Commits the focused field and any previewed edit (a slider drag); returns whether the draft
    /// is fully written.
    pub(crate) fn flush_pending(&mut self) -> bool {
        self.blur_field();
        if self.dirty() {
            self.commit_draft();
        }
        !self.dirty()
    }
}

/// Pseudo-entry the window-level notices (a failed save) are posted under; shown in the header subtitle.
pub const WINDOW_ENTRY: Entry = Entry {
    page: usize::MAX,
    row: usize::MAX,
};

#[cfg(test)]
mod tests {
    use super::*;

    fn appearance() -> (usize, Ui) {
        let page = super::super::pages::index_of("appearance").expect("page");
        (page, Ui::new(page, live::baseline(), std::ptr::null_mut()))
    }

    #[test]
    fn a_page_shows_every_visible_row_in_one_scroll() {
        for page in 0..PAGES.len() {
            let ui = Ui::new(page, live::baseline(), std::ptr::null_mut());
            let entries = ui.entries();
            for row in 0..PAGES[page].rows.len() {
                let e = Entry { page, row };
                if !matches!(e.row().control, Control::Section) && ui.visible(e) {
                    assert!(
                        entries.contains(&e),
                        "{} on page {} is hidden",
                        e.row().label,
                        PAGES[page].id
                    );
                }
            }
        }
    }

    #[test]
    fn section_headings_never_repeat_the_page_title() {
        for page in 0..PAGES.len() {
            let ui = Ui::new(page, live::baseline(), std::ptr::null_mut());
            let title = i18n::tr(PAGES[page].label);
            let shown: Vec<&str> = ui
                .entries()
                .iter()
                .filter(|e| matches!(e.row().control, Control::Section))
                .map(|e| e.row().label)
                .collect();
            assert!(
                shown.iter().all(|l| i18n::tr(l) != title),
                "{} repeats its title",
                PAGES[page].id
            );
        }
    }

    #[test]
    fn every_section_has_a_visible_row_and_covers_the_page() {
        let (page, ui) = appearance();
        let sections = ui.sections();
        assert!(sections.len() > 1, "appearance has several sections");
        for s in &sections {
            assert!(s.rows.clone().any(|row| ui.visible(Entry { page, row })));
        }
        for row in 0..PAGES[page].rows.len() {
            let hits = sections
                .iter()
                .filter(|s| s.heading == Some(row) || s.rows.contains(&row))
                .count();
            assert_eq!(hits, 1, "row {row} belongs to exactly one section");
        }
    }

    #[test]
    fn searching_lists_no_sections() {
        let (_, mut ui) = appearance();
        ui.set_query("pill");
        assert!(ui.sections().is_empty());
        assert!(ui.entries().iter().all(|e| !matches!(e.row().control, Control::Section)));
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
    fn closing_always_closes() {
        let mut ui = Ui::new(0, live::baseline(), std::ptr::null_mut());
        assert_eq!(ui.request_close(), Reaction::Close);
    }

    #[test]
    fn a_second_close_attempt_closes_even_when_the_draft_cannot_be_saved() {
        let mut ui = Ui::new(0, live::baseline(), std::ptr::null_mut());
        ui.draft.manual_city = "Scripted city".to_owned();
        assert!(ui.dirty());
        assert_eq!(
            ui.request_close(),
            Reaction::Redraw,
            "the first attempt refuses once"
        );
        assert_eq!(
            ui.request_close(),
            Reaction::Close,
            "a permanent failure must not trap the window"
        );
    }
}
