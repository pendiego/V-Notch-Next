//! Settings window state and pointer input: page and search, the edited draft, focus, hover and
//! pressed states, scrolling, drags, dropdowns, confirmations and banners. Painting reads this state
//! and records the clickable regions it drew into [`Ui::hits`], so input always matches the picture.

use std::time::{Duration, Instant};

use vnotch_core::settings::model::NotchSettings;
use vnotch_core::settings::normalize::normalize_process_priority;
use vnotch_core::settings::store::PresetSessionState;
use windows_sys::Win32::Foundation::HWND;

use super::pages::PAGES;
use super::schema::{ActionCx, ActionFn, Button, Confirm, Control, Notice, Tone};
use super::search::{Entry, Index};
use super::textbuf::TextBuf;
use super::{actions, edit, live};
use crate::i18n;

/// Pixels per wheel notch, in DIP.
const WHEEL_STEP: f32 = 56.0;
/// How long the pointer rests on a sidebar page before its tooltip shows (WPF `ToolTipService`).
const TOOLTIP_DELAY: Duration = Duration::from_millis(500);
/// How long a button's feedback stays under its row (C# fade 120 + 160 + hold 1300 + fades).
const NOTICE_LIFETIME: Duration = Duration::from_millis(2400);

/// A rectangle in DIPs, relative to the settings window's client area.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub w: f32,
    /// Height.
    pub h: f32,
}

impl Rect {
    /// Whether the point `(x, y)` lies inside the rectangle.
    #[must_use]
    pub fn contains(self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

/// Which part of a row's control a region is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The control itself (switch, slider track, dropdown box, text box, button).
    Main,
    /// Dropdown option, radio segment or accent swatch `n`.
    Option(usize),
    /// List item `n` (navigation tab check, ordered item, preset).
    Item(usize),
    /// Drag handle of list item `n`.
    Handle(usize),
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
    /// Sidebar search box.
    Search,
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
    /// The scrollbar thumb.
    Thumb,
    /// Area that swallows clicks (a dialog's backdrop and card).
    Block,
}

impl Target {
    /// The row this target belongs to, if any.
    #[must_use]
    pub const fn entry(self) -> Option<Entry> {
        match self {
            Self::Control(e, _) | Self::Row(e) => Some(e),
            _ => None,
        }
    }
}

/// One clickable region produced by the last paint.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// Where the region is, in DIPs.
    pub rect: Rect,
    /// What it does.
    pub target: Target,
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

/// A pointer drag in progress.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Drag {
    /// A slider's thumb, with its track in DIPs.
    Slider(Entry, Rect),
    /// A list item being moved: list row, item index, pointer y at the start, item pitch.
    Reorder {
        /// The list row.
        entry: Entry,
        /// Index of the dragged item.
        from: usize,
        /// Pointer y where the drag started.
        y0: f32,
        /// Current pointer y.
        y: f32,
        /// Distance between item tops.
        pitch: f32,
        /// Number of items.
        count: usize,
    },
    /// The scrollbar thumb: pointer y and scroll offset at the start, scroll per DIP of travel.
    Thumb {
        /// Pointer y at the start.
        y0: f32,
        /// Scroll offset at the start.
        scroll0: f32,
        /// Content scrolled per DIP the thumb moves.
        ratio: f32,
    },
}

impl Drag {
    /// Slot a reorder drag currently targets.
    #[must_use]
    pub fn reorder_slot(self) -> Option<(Entry, usize, usize)> {
        let Self::Reorder {
            entry,
            from,
            y0,
            y,
            pitch,
            count,
        } = self
        else {
            return None;
        };
        let shift = ((y - y0) / pitch.max(1.0)).round() as isize;
        let to = (from as isize + shift).clamp(0, count as isize - 1) as usize;
        Some((entry, from, to))
    }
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

/// Where a sidebar tooltip is in its show delay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tip {
    /// No sidebar page is hovered.
    Idle,
    /// The pointer entered a page at this time; the tooltip is not due yet.
    Waiting(Instant),
    /// The tooltip is showing.
    Shown,
}

/// The settings window's state.
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent view flags: focus ring, reveal, banners and scroll repaint"
)]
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
    /// Keyboard focus for Tab navigation.
    pub key_focus: Option<Target>,
    /// Whether to draw the focus ring (after keyboard use, until the next click).
    pub focus_visible: bool,
    /// Row whose dropdown is open, and the highlighted option.
    pub open: Option<(Entry, usize)>,
    /// Scroll offset of the content, in DIPs.
    pub scroll: f32,
    /// Height of the content as laid out by the last paint, in DIPs.
    pub content_h: f32,
    /// Height of the visible content area, in DIPs.
    pub viewport_h: f32,
    /// Rectangles of [`Self::focusables`], in the same order.
    pub focus_rects: Vec<Rect>,
    /// The last paint scrolled the view and must be drawn again.
    pub repaint: bool,
    /// Left edge and width a paired row is drawn in instead of its full band.
    pub lane: Option<(f32, f32)>,
    /// Region under the pointer.
    pub hover: Option<Target>,
    /// State of the hovered sidebar page's tooltip.
    pub tip: Tip,
    /// Region being pressed.
    pub pressed: Option<Target>,
    /// Drag in progress.
    pub drag: Option<Drag>,
    /// Clickable regions of the last paint, in paint order.
    pub hits: Vec<Hit>,
    /// Keyboard-focusable targets of the last paint, in tab order.
    pub focusables: Vec<Target>,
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
    /// Scroll the keyboard-focused control into view on the next paint.
    pub reveal: bool,
    /// Foldable sections whose state differs from their default.
    pub flipped: Vec<Entry>,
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
            focus_visible: false,
            open: None,
            scroll: 0.0,
            content_h: 0.0,
            viewport_h: 0.0,
            hover: None,
            tip: Tip::Idle,
            pressed: None,
            drag: None,
            hits: Vec::new(),
            focusables: Vec::new(),
            focus_rects: Vec::new(),
            repaint: false,
            lane: None,
            revealed: Vec::new(),
            notices: Vec::new(),
            selected: Vec::new(),
            confirm: None,
            restart_banner: false,
            presets,
            recommended: -1,
            reveal: false,
            flipped: Vec::new(),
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

    /// Whether the section heading `section` hides its rows: every section but a page's first starts
    /// folded and a click flips it. Search never folds.
    #[must_use]
    pub fn folded(&self, section: Entry) -> bool {
        !self.searching()
            && section.row > 0
            && matches!(section.row().control, Control::Section)
            && !self.flipped.contains(&section)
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

    /// The largest scroll offset that keeps the content filling the viewport.
    #[must_use]
    pub fn max_scroll(&self) -> f32 {
        (self.content_h - self.viewport_h).max(0.0)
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

    /// Drops expired notices; returns whether any was dropped.
    pub fn expire_notices(&mut self) -> bool {
        let before = self.notices.len();
        self.notices
            .retain(|(_, _, at)| at.elapsed() < NOTICE_LIFETIME);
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
        let priority = normalize_process_priority(&self.draft.process_priority)
            != normalize_process_priority(&baseline.process_priority);
        let gpu = actions::effective_gpu_preference(&self.draft)
            != actions::effective_gpu_preference(&baseline);
        if priority || gpu {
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

    // ---- pointer ------------------------------------------------------------------------------

    pub(super) fn hit_at(&self, x: f32, y: f32) -> Option<Target> {
        self.hits
            .iter()
            .rev()
            .find(|h| h.rect.contains(x, y))
            .map(|h| h.target)
    }

    /// Records the pointer position; returns whether the hovered region changed.
    pub fn hover_at(&mut self, x: f32, y: f32) -> bool {
        let hit = self.hit_at(x, y);
        let changed = hit != self.hover;
        if changed {
            self.tip = if matches!(hit, Some(Target::Nav(_))) {
                Tip::Waiting(Instant::now())
            } else {
                Tip::Idle
            };
        }
        self.hover = hit;
        changed
    }

    /// Shows the hovered sidebar page's tooltip once the pointer rested on it for [`TOOLTIP_DELAY`];
    /// returns whether it just appeared (the window must repaint).
    pub fn tooltip_due(&mut self) -> bool {
        let Tip::Waiting(since) = self.tip else {
            return false;
        };
        let due = since.elapsed() >= TOOLTIP_DELAY;
        if due {
            self.tip = Tip::Shown;
        }
        due
    }

    /// Clears the pointer state when it leaves the window.
    pub fn pointer_left(&mut self) -> bool {
        self.tip = Tip::Idle;
        self.hover.take().is_some()
    }

    /// Scrolls by `notches` wheel steps (positive is up); scrolls an open dropdown's list too.
    pub fn wheel(&mut self, notches: f32) -> Reaction {
        let before = self.scroll;
        self.scroll = (self.scroll - notches * WHEEL_STEP).clamp(0.0, self.max_scroll());
        self.open = None;
        if (self.scroll - before).abs() < f32::EPSILON {
            Reaction::None
        } else {
            Reaction::Redraw
        }
    }

    /// Handles a left press at `(x, y)`.
    pub fn press(&mut self, x: f32, y: f32) -> Reaction {
        self.focus_visible = false;
        let target = self.hit_at(x, y);
        if self.confirm.is_some() && !matches!(target, Some(Target::Confirm(_))) {
            return Reaction::None;
        }
        let Some(target) = target else {
            return self.press_background();
        };
        if !matches!(target, Target::Control(_, Part::Option(_))) && self.open.is_some() {
            let inside = self.open.is_some_and(|(e, _)| target.entry() == Some(e));
            self.open = None;
            if !inside {
                self.blur_field();
                return Reaction::Redraw;
            }
            return Reaction::Redraw;
        }
        if !matches!(
            target,
            Target::Search | Target::Control(_, Part::Main | Part::Reveal)
        ) {
            self.blur_field();
        }
        self.pressed = Some(target);
        self.key_focus = (!matches!(target, Target::Row(_))).then_some(target);
        self.begin_drag(target, x, y);
        Reaction::Redraw
    }

    fn begin_drag(&mut self, target: Target, x: f32, y: f32) {
        match target {
            Target::Control(entry, Part::Main) if self.enabled(entry) => {
                if let Some(track) = self.slider_track(entry) {
                    self.drag = Some(Drag::Slider(entry, track));
                    self.slide(entry, track, x);
                }
            }
            Target::Control(entry, Part::Handle(i)) if self.enabled(entry) => {
                self.drag = Some(Drag::Reorder {
                    entry,
                    from: i,
                    y0: y,
                    y,
                    pitch: super::paint::LIST_PITCH,
                    count: self.list_len(entry),
                });
            }
            Target::Thumb => {
                let ratio = if self.viewport_h > 0.0 {
                    self.content_h / self.viewport_h
                } else {
                    1.0
                };
                self.drag = Some(Drag::Thumb {
                    y0: y,
                    scroll0: self.scroll,
                    ratio,
                });
            }
            _ => {}
        }
    }

    fn slider_track(&self, entry: Entry) -> Option<Rect> {
        if !matches!(entry.row().control, Control::Slider(..)) {
            return None;
        }
        self.hits.iter().find_map(|h| match h.target {
            Target::Control(e, Part::Main) if e == entry => Some(super::paint::track_of(h.rect)),
            _ => None,
        })
    }

    fn slide(&mut self, entry: Entry, track: Rect, x: f32) {
        let Control::Slider(_, range) = entry.row().control else {
            return;
        };
        let t = f64::from(((x - track.x) / track.w.max(1.0)).clamp(0.0, 1.0));
        let shown = range.min + t * (range.max - range.min);
        edit::set_slider(entry.row(), &mut self.draft, shown);
        self.commit_draft();
    }

    /// Pointer movement while a button is held.
    pub fn drag_to(&mut self, x: f32, y: f32) -> Reaction {
        let Some(drag) = self.drag else {
            return Reaction::None;
        };
        match drag {
            Drag::Slider(entry, track) => self.slide(entry, track, x),
            Drag::Reorder { .. } => {
                if let Some(Drag::Reorder { y: cur, .. }) = self.drag.as_mut() {
                    *cur = y;
                }
            }
            Drag::Thumb { y0, scroll0, ratio } => {
                self.scroll = (scroll0 + (y - y0) * ratio).clamp(0.0, self.max_scroll());
            }
        }
        Reaction::Redraw
    }

    /// Ends a press: finishes drags, or runs the pressed target when released over it.
    pub fn release(&mut self, x: f32, y: f32) -> Reaction {
        let pressed = self.pressed.take();
        match self.drag.take() {
            Some(drag @ Drag::Reorder { .. }) => {
                if let Some((entry, from, to)) = drag.reorder_slot() {
                    if from == to {
                        self.select_item(entry, from);
                    } else {
                        self.move_item(entry, from, to);
                    }
                }
                return Reaction::Redraw;
            }
            Some(_) => return Reaction::Redraw,
            None => {}
        }
        match pressed {
            Some(target) if self.hit_at(x, y) == Some(target) => self.activate(target),
            _ => Reaction::Redraw,
        }
    }

    fn press_background(&mut self) -> Reaction {
        self.blur_field();
        let was = self.open.is_some() || self.key_focus.is_some();
        self.open = None;
        self.key_focus = None;
        if was {
            Reaction::Redraw
        } else {
            Reaction::None
        }
    }

    // ---- activation (pointer release, Enter or Space) ----------------------------------------

    /// Runs what `target` does.
    pub fn activate(&mut self, target: Target) -> Reaction {
        match target {
            Target::Nav(i) => self.select_page(i),
            Target::Search => {
                self.focus = Focus::Search;
                Reaction::Redraw
            }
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
            Target::Quit => {
                crate::notch::request_quit();
                Reaction::Redraw
            }
            Target::Control(..) | Target::Row(_) | Target::Thumb | Target::Block => {
                Reaction::Redraw
            }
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
        self.scroll = 0.0;
        self.open = None;
        crate::log::info("SETTINGS", &format!("page {}", PAGES[index].id));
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
            (Control::Choice(..), Part::Main) => self.toggle_open(entry),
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

    fn toggle_open(&mut self, entry: Entry) {
        if self.open.is_some_and(|(e, _)| e == entry) {
            self.open = None;
            return;
        }
        let choices = edit::options(entry.row(), &self.draft);
        let stored = edit::choice_value(entry.row(), &mut self.draft.clone());
        self.open = Some((entry, edit::selected_index(&choices, &stored)));
    }

    /// Selects option `index` of dropdown `entry`.
    pub fn choose(&mut self, entry: Entry, index: usize) {
        self.open = None;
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

    /// C# `UpdateNavTabVisibility`: the Camera tab mirrors `HideCamera`; Media cannot be hidden.
    fn flip_tab(&mut self, index: usize) {
        let order = super::paint::nav_tab_order(&self.draft);
        let Some(token) = order.get(index) else {
            return;
        };
        if token.eq_ignore_ascii_case("Media") {
            return;
        }
        let visible = super::paint::nav_tab_visible(&self.draft, token);
        if token == "Camera" {
            self.draft.hide_camera = visible;
        }
        let tabs = super::value::csv_with_token(&self.draft.visible_nav_tabs, token, !visible);
        self.draft.visible_nav_tabs = tabs;
        self.commit_draft();
    }

    fn list_len(&self, entry: Entry) -> usize {
        match entry.row().control {
            Control::Order(list) => (list.items)(&self.draft).len(),
            Control::NavTabs => super::paint::nav_tab_order(&self.draft).len(),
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
                let items = edit::moved(super::paint::nav_tab_order(&self.draft), from, to);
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
        match edit::set_text(entry.row(), &mut self.draft, &text) {
            Ok(()) => self.commit_draft(),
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
        self.sync_field(true);
        self.focus = Focus::None;
    }

    /// Shows a refusal under the focused field.
    pub fn refuse_field(&mut self, key: &str) {
        if let Focus::Field(entry) = self.focus {
            self.post(entry, Notice::new(i18n::tr(key), Tone::Error));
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
            commit: false,
            restart: false,
        };
        let notice = f(&mut cx);
        let (commit, restart) = (cx.commit, cx.restart);
        self.draft = draft;
        self.commit_draft();
        if commit && self.apply() {
            self.presets = live::preset_status(&self.draft);
        }
        if restart {
            self.restart_banner = true;
        }
        if let Some(n) = notice {
            self.post(entry, n);
        }
    }

    #[allow(
        clippy::too_many_lines,
        reason = "prepare, apply and report one preset change in order"
    )]
    fn pick_preset(&mut self, entry: Entry, index: usize) {
        let has_backup = self.presets.as_ref().is_some_and(|p| p.has_user_backup);
        let id = super::paint::preset_ids(has_backup)
            .get(index)
            .copied()
            .unwrap_or(-1);
        let draft = self.draft.clone();
        let prepared = if id == -2 {
            live::with_store(|f| Ok(f.prepare_rollback(&draft)))
        } else {
            live::with_store(|f| f.prepare_preset(id, &draft))
        };
        let Some(Ok(state)) = prepared else {
            return;
        };
        let Some(next) = state.snapshot.clone().filter(|_| state.prepared) else {
            return;
        };
        self.draft = next;
        self.commit_draft();
        if !self.apply() {
            return;
        }
        let applied = (*live::current()).clone();
        live::with_store(|f| {
            if id == -2 {
                f.commit_rollback(&applied);
            } else {
                f.commit_preset(&applied);
            }
        });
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
        }
        Reaction::Redraw
    }

    /// C# `Reset_Click`: defaults, previewed (not saved).
    fn reset(&mut self) {
        let mut defaults = NotchSettings::default();
        super::glass::ensure_custom(&mut defaults);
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

    /// Escape: closes the innermost layer (dialog, dropdown, field, search), else the window.
    pub fn escape(&mut self) -> Reaction {
        if self.confirm.take().is_some() || self.open.take().is_some() {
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
    fn close_request_closes_when_nothing_is_unsaved() {
        let mut ui = Ui::new(0, live::baseline(), std::ptr::null_mut());
        assert!(matches!(ui.request_close(), Reaction::Close));
    }
}
