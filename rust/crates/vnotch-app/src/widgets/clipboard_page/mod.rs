//! The Clipboard page (C# `ClipboardTray`): search, category chips, the strip of item cards, the
//! card menu, the details and category panels, the Private lock, the delete and label dialogs, the
//! approval prompt for large copies and the status toast.
//!
//! Every store access runs on the history's workers; the page sends jobs and applies replies at the
//! start of each frame. Coordinates are DIPs from the notch's top-left corner; each frame records
//! the regions it drew, so presses, wheel and hover act on exactly what the user sees.

mod actions;
mod canvas;
#[cfg(windows)]
mod dialogs;
mod dust;
mod field;
mod gestures;
mod layout;
#[cfg(windows)]
mod lock;
mod menu;
mod panels;
mod selection;
mod sending;
pub(crate) mod slint_api;
mod thumbs;
mod view;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::PoisonError;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use vnotch_core::clipboard::model::{
    ClipboardCapture, ClipboardLabel, ClipboardSearchCard, ClipboardSearchPage, EntryId,
};
use vnotch_core::clipboard::store::SearchPageRequest;
use vnotch_core::clipboard::tray_ui::{ScrollStepInput, step_cards_frame, step_category_frame};
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::ID2D1StrokeStyle;
#[cfg(windows)]
use windows::core::Result;

use super::input::KeyboardRequest;
#[cfg(windows)]
use super::shell::NotchSpace;
use crate::clipboard_bitmaps::Bgra;
use crate::clipboard_drop::DropPayload;
use crate::clipboard_feed::naming::{self, DEFAULT_ORDER};
use crate::clipboard_feed::{self, ClipboardFeed, Job, Prepared, Reply};
#[cfg(windows)]
use crate::draw::DrawCx;
use crate::tray_icon_data as glyph;
use crate::{i18n, ticks::now_ticks};
#[cfg(windows)]
use canvas::Canvas;
use field::Field;
use layout::{PAGE_WIDTH, Region, strip_width};
use selection::Selection;
use thumbs::Thumbs;

/// Cards loaded per page (`SearchCardsAsync(..., 100)`).
const PAGE_SIZE: i32 = 100;
/// Cards loaded when Ctrl+A needs every match (`_pendingSelectAll`).
const SELECT_ALL_SIZE: i32 = 100_000;
/// Typing settles this long before the search runs (`_searchTimer`).
const SEARCH_DELAY: Duration = Duration::from_millis(120);
/// How long the copied badge stays (`Task.Delay(1600)`).
const COPIED_FEEDBACK: Duration = Duration::from_millis(1600);
/// How long a status message stays (`_statusTimer`).
const STATUS_TIME: Duration = Duration::from_secs(2);
/// Hidden this long, the store trims its preview caches (`ScheduleCacheRelease`).
const CACHE_RELEASE: Duration = Duration::from_secs(30);
/// Approvals and Private drops waiting at once (`MaxPendingApprovals`).
const MAX_PENDING: usize = 4;
/// Payload bytes waiting at once (`MaxApprovalPayloadBytes`).
const MAX_PENDING_BYTES: u64 = 192 * 1024 * 1024;

/// The state a status toast shows with its leading glyph; the text always says it too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tone {
    /// Plain message, no glyph ("Copied").
    Info,
    /// A send waits for the phone to accept.
    Waiting,
    /// A send uploads.
    Progress,
    /// A send finished.
    Done,
    /// Something to know: a PIN request, a busy device, no network.
    Warn,
    /// A send was declined or failed.
    Failed,
}

/// A status toast: its text, its state and, while a send uploads, its percent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Toast {
    text: String,
    tone: Tone,
    progress: Option<u8>,
}

impl Toast {
    const fn new(tone: Tone, text: String) -> Self {
        Self {
            text,
            tone,
            progress: None,
        }
    }

    const fn progress(text: String, pct: u8) -> Self {
        Self {
            text,
            tone: Tone::Progress,
            progress: Some(pct),
        }
    }
}

/// Which field takes typed characters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Focus {
    None,
    Search,
    Label,
    Pin,
    Reset,
}

/// A category chip.
#[derive(Debug, Clone)]
struct Chip {
    key: String,
    label: String,
    icon: &'static str,
    count: i32,
}

/// A modal dialog over the whole page.
enum Dialog {
    /// Deleting entries; `empty_tray` words it as Empty tray.
    Delete { ids: Vec<EntryId>, empty_tray: bool },
    /// Creating a label.
    Label {
        name: Field,
        error: Option<&'static str>,
        busy: bool,
    },
}

/// A panel over the card strip.
enum Panel {
    /// Text or image of one entry.
    Details {
        id: EntryId,
        ticket: u64,
        text: String,
        image: Option<Bgra>,
        #[cfg(windows)]
        bitmap: Option<(windows::Win32::Graphics::Direct2D::ID2D1Bitmap1, (u32, u32))>,
        sensitive: bool,
        scroll: f32,
        /// Shows the QR code of the text instead of the text itself.
        qr: bool,
    },
    /// The categories of one entry.
    Groups { id: EntryId, selected: Vec<String> },
    /// Reset Private: type DELETE to confirm.
    Reset { confirm: Field, busy: bool },
}

/// The Private lock screen.
struct Lock {
    pin: Field,
    first: Option<Vec<u8>>,
    hint: Option<String>,
    busy: bool,
    move_to_personal: Option<EntryId>,
}

impl Lock {
    fn new() -> Self {
        Self {
            pin: Field::new(6),
            first: None,
            hint: None,
            busy: false,
            move_to_personal: None,
        }
    }
}

/// Smoothly animated horizontal scroll with an elastic overscroll.
#[derive(Debug, Default, Clone, Copy)]
struct Scroll {
    pos: f32,
    target: f32,
    max: f32,
    elastic: f32,
    last: Option<Instant>,
}

impl Scroll {
    fn nudge(&mut self, delta: f32) {
        self.target = (self.target + delta).clamp(0.0, self.max);
        self.last.get_or_insert_with(Instant::now);
    }

    fn jump(&mut self, to: f32) {
        self.pos = to.clamp(0.0, self.max);
        self.target = self.pos;
        self.last = None;
    }

    /// Advances one frame; `chips` relaxes the elastic overscroll as the chip row does.
    fn step(&mut self, chips: bool) {
        let Some(last) = self.last else {
            return;
        };
        let now = Instant::now();
        let input = ScrollStepInput {
            scroll_target: f64::from(self.target),
            scrollable_width: f64::from(self.max),
            current_offset: f64::from(self.pos),
            current_elastic_x: f64::from(self.elastic),
            seconds: now.duration_since(last).as_secs_f64().min(0.05),
            reduce_motion: false,
        };
        let step = if chips {
            step_category_frame(input)
        } else {
            step_cards_frame(input)
        };
        self.target = step.clamped_target as f32;
        self.pos = step.next_offset as f32;
        self.elastic = step.next_elastic_x as f32;
        self.last = (!step.stop).then_some(now);
    }

    fn set_max(&mut self, max: f32) {
        self.max = max.max(0.0);
        self.target = self.target.clamp(0.0, self.max);
        self.pos = self.pos.clamp(0.0, self.max);
    }
}

/// Search state, cards and everything shown over them.
struct State {
    category: String,
    query: Field,
    focus: Focus,
    search_due: Option<Instant>,
    synced: Option<(u64, String, String, bool)>,
    ticket: u64,
    awaiting: Option<(u64, bool)>,
    chips: Vec<Chip>,
    labels: Vec<ClipboardLabel>,
    cards: Vec<ClipboardSearchCard>,
    has_more: bool,
    next_offset: i32,
    select_all_pending: bool,
    sel: Selection<EntryId>,
    hover: Option<layout::Hit>,
    copied: Option<(EntryId, Instant)>,
    revealed: HashMap<EntryId, String>,
    dialog: Option<Dialog>,
    panel: Option<Panel>,
    approvals: VecDeque<(Box<ClipboardCapture>, i64)>,
    personal_drops: Vec<DropPayload>,
    lock: Lock,
    status: Option<(Toast, Instant)>,
    chip_scroll: Scroll,
    card_scroll: Scroll,
    chips_width: f32,
    pending_drag: Option<Prepared>,
    visible: bool,
    hidden_at: Option<Instant>,
    /// LocalSend discovery, the devices offered and the send under way.
    send: sending::Sends,
}

impl State {
    fn new() -> Self {
        Self {
            category: "All".to_owned(),
            query: Field::new(usize::MAX),
            focus: Focus::None,
            search_due: None,
            synced: None,
            ticket: 0,
            awaiting: None,
            chips: Vec::new(),
            labels: Vec::new(),
            cards: Vec::new(),
            has_more: false,
            next_offset: 0,
            select_all_pending: false,
            sel: Selection::default(),
            hover: None,
            copied: None,
            revealed: HashMap::new(),
            dialog: None,
            panel: None,
            approvals: VecDeque::new(),
            personal_drops: Vec::new(),
            lock: Lock::new(),
            status: None,
            chip_scroll: Scroll::default(),
            card_scroll: Scroll::default(),
            chips_width: 0.0,
            pending_drag: None,
            visible: false,
            hidden_at: None,
            send: sending::Sends::default(),
        }
    }

    fn card_ids(&self) -> Vec<EntryId> {
        self.cards.iter().map(|c| c.entry.id).collect()
    }

    fn card(&self, id: EntryId) -> Option<&ClipboardSearchCard> {
        self.cards.iter().find(|c| c.entry.id == id)
    }

    fn is_personal_locked(&self, unlocked: bool) -> bool {
        self.category == "Personal" && !unlocked
    }

    fn show_status(&mut self, message: String) {
        self.show_toast(Toast::new(Tone::Info, message));
    }

    fn show_toast(&mut self, toast: Toast) {
        let showing = self
            .status
            .as_ref()
            .is_some_and(|(t, at)| *t == toast && at.elapsed() < STATUS_TIME);
        if !showing {
            self.status = Some((toast, Instant::now()));
        }
    }

    /// Bytes held by waiting approvals and Private drops (`HasPendingPayloadRoom`).
    fn pending_bytes(&self) -> u64 {
        let captures: u64 = self.approvals.iter().map(|(c, _)| capture_bytes(c)).sum();
        captures
            + self
                .personal_drops
                .iter()
                .map(DropPayload::estimated_bytes)
                .sum::<u64>()
    }

    fn has_pending_room(&self, bytes: u64) -> bool {
        self.approvals.len() + self.personal_drops.len() < MAX_PENDING
            && bytes + self.pending_bytes() <= MAX_PENDING_BYTES
    }
}

/// Bytes a waiting capture holds (`CapturePayloadBytes`).
fn capture_bytes(capture: &ClipboardCapture) -> u64 {
    let chars = capture.text.encode_utf16().count()
        + capture.html.encode_utf16().count()
        + capture.rtf.encode_utf16().count()
        + capture.source_app.encode_utf16().count()
        + capture.source_executable.encode_utf16().count()
        + capture
            .file_paths
            .iter()
            .map(|p| p.encode_utf16().count())
            .sum::<usize>();
    (capture.image_png.as_ref().map_or(0, Vec::len) + chars * 2 + capture.file_paths.len() * 8)
        as u64
}

/// The Clipboard page and the history it shows.
pub struct ClipboardPage {
    feed: ClipboardFeed,
    state: RefCell<State>,
    regions: RefCell<Vec<Region>>,
    thumbs: RefCell<Thumbs>,
    #[cfg(windows)]
    dash: RefCell<Option<ID2D1StrokeStyle>>,
    dust: RefCell<dust::DustOverlay>,
    menu_popup: RefCell<menu::MenuPopup>,
    screen_origin: Cell<(f32, f32)>,
    now_ms: Cell<f64>,
    dirty: Cell<bool>,
    keyboard: Cell<Option<KeyboardRequest>>,
    collapse: Cell<bool>,
}

impl ClipboardPage {
    /// Creates the page and starts its history.
    #[must_use]
    pub fn new() -> Self {
        Self {
            feed: clipboard_feed::start(),
            state: RefCell::new(State::new()),
            regions: RefCell::new(Vec::new()),
            thumbs: RefCell::new(Thumbs::default()),
            #[cfg(windows)]
            dash: RefCell::new(None),
            dust: RefCell::new(dust::DustOverlay::new()),
            menu_popup: RefCell::new(menu::MenuPopup::new()),
            screen_origin: Cell::new((0.0, 0.0)),
            now_ms: Cell::new(0.0),
            dirty: Cell::new(false),
            keyboard: Cell::new(None),
            collapse: Cell::new(false),
        }
    }

    /// Updates the screen-space origin (in DIPs) of the notch page's top-left corner.
    pub fn set_screen_origin(&self, origin: (f32, f32)) {
        self.screen_origin.set(origin);
    }

    /// Updates the current frame clock in milliseconds.
    pub fn set_frame_time(&self, now_ms: f64) {
        self.now_ms.set(now_ms);
    }

    /// Whether the page needs another animation frame (particle dissolution or pending UI update).
    #[must_use]
    pub fn wants_frames(&self) -> bool {
        self.dirty.get() || self.dust.borrow().wants_frames()
    }

    /// The history this page shows.
    #[must_use]
    pub const fn feed(&self) -> &ClipboardFeed {
        &self.feed
    }

    /// Waits for the store and the first page of cards before the offscreen snapshot is taken.
    pub fn prepare_snapshot(&self) {
        let deadline = Instant::now() + Duration::from_secs(5);
        self.set_visible(true);
        while Instant::now() < deadline {
            self.poll();
            self.sync();
            let st = self.state.borrow();
            if st.synced.is_some() && st.awaiting.is_none() {
                break;
            }
            drop(st);
            std::thread::sleep(Duration::from_millis(25));
        }
    }

    /// Offscreen snapshot only: imports a PNG, a PDF and a folder as file drops, then waits for them to show.
    pub fn import_sample_files(&self) {
        let dir = std::env::temp_dir().join("vnotch-pocket-sample");
        let folder = dir.join("Brand assets");
        let png = dir.join("poster-final.png");
        let pdf = dir.join("Invoice-0412.pdf");
        let made = std::fs::create_dir_all(&folder)
            .and_then(|()| std::fs::write(folder.join("logo.txt"), b"logo"))
            .and_then(|()| std::fs::write(&png, vec![0u8; 2400]))
            .and_then(|()| std::fs::write(&pdf, vec![0u8; 1800]));
        if made.is_err() {
            return;
        }
        for path in [png, pdf, folder] {
            let capture = vnotch_core::clipboard::model::ClipboardCapture {
                copied_utc: vnotch_core::clipboard::model::UtcTicks(now_ticks()),
                source_app: "Explorer".to_owned(),
                file_paths: vec![path.to_string_lossy().into_owned()],
                ..Default::default()
            };
            self.feed.send(Job::Import(Box::new(capture), true));
            std::thread::sleep(Duration::from_millis(300));
        }
        self.prepare_snapshot();
    }

    /// The notch shows or hides this page; drops are taken only while it is shown. Hiding locks
    /// Private and clears everything that could expose it (`IsVisibleChanged`, `HidePrivateContent`).
    pub fn set_visible(&self, visible: bool) {
        self.feed
            .drop_state()
            .accepting
            .store(visible, Ordering::Release);
        let mut st = self.state.borrow_mut();
        if st.visible == visible {
            return;
        }
        st.visible = visible;
        if visible {
            st.hidden_at = None;
            st.synced = None;
            drop(st);
            self.sync_localsend();
            return;
        }
        st.hidden_at = Some(Instant::now());
        drop(st);
        self.hide_private_content();
        self.menu_popup.borrow().close();
        self.close_label_editor();
        self.thumbs.borrow_mut().clear();
        if self.feed.is_unlocked() {
            self.feed.lock_personal(false);
        }
        self.keyboard.set(Some(KeyboardRequest::Release));
    }

    /// Clears what could show Private content (`HidePrivateContent`).
    fn hide_private_content(&self) {
        let mut st = self.state.borrow_mut();
        st.approvals.clear();
        st.personal_drops.clear();
        st.panel = None;
        if matches!(st.dialog, Some(Dialog::Delete { .. })) {
            st.dialog = None;
        }
        st.sel.clear();
        st.lock.pin.clear();
        if let Some(mut first) = st.lock.first.take() {
            first.fill(0);
        }
        st.lock.move_to_personal = None;
        st.lock.hint = None;
        st.revealed.clear();
        st.pending_drag = None;
        if st.focus == Focus::Pin || st.focus == Focus::Reset {
            st.focus = Focus::None;
        }
        let personal = st.category == "Personal";
        if personal {
            st.cards.clear();
        } else {
            st.cards.retain(|c| !c.entry.is_personal);
        }
        st.synced = None;
    }

    /// Applies worker replies.
    fn poll(&self) {
        for reply in self.feed.poll() {
            self.apply(reply);
        }
        self.poll_localsend();
    }

    fn apply(&self, reply: Reply) {
        match reply {
            Reply::Page {
                ticket,
                page,
                labels,
                order,
            } => self.apply_page((ticket, page), labels, &order),
            Reply::Thumb(key, image) => self.thumbs.borrow_mut().receive(key, image),
            Reply::Copy(prepared) => self.feed.write(prepared),
            Reply::Drag(prepared) => self.state.borrow_mut().pending_drag = Some(prepared),
            Reply::Copied(ids) => {
                if let Some(first) = ids.first() {
                    self.state.borrow_mut().copied = Some((*first, Instant::now()));
                }
            }
            other => self.apply_other(other),
        }
    }

    fn apply_other(&self, reply: Reply) {
        match reply {
            Reply::Details {
                ticket,
                text,
                image,
            } => self.apply_details(ticket, text, image),
            Reply::Revealed(id, text) => {
                self.state.borrow_mut().revealed.insert(id, text);
                self.dust.borrow_mut().start_dissolve(id, self.now_ms.get());
                self.dirty.set(true);
            }
            Reply::EmptyTray(ids) => self.confirm_delete(ids, true),
            Reply::Label(result) => self.apply_label(result),
            Reply::Unlock(result) => self.apply_unlock(result),
            Reply::Approval(capture, size) => self.request_approval(capture, size),
            Reply::PendingPersonalDrop(payload) => self.queue_personal_drop(*payload),
            Reply::Status(key) => self.state.borrow_mut().show_status(i18n::tr(key)),
            Reply::PrepareSend(prepared) => self.start_send(prepared),
            Reply::Partial(saved, total, failed) => {
                let message = i18n::tr("clipboard.partialImport")
                    .replace("{0}", &saved.to_string())
                    .replace("{1}", &total.to_string())
                    .replace("{2}", &failed.to_string());
                self.state.borrow_mut().show_status(message);
            }
            _ => {}
        }
    }

    fn apply_page(
        &self,
        (ticket, page): (u64, ClipboardSearchPage),
        labels: Vec<ClipboardLabel>,
        order: &[String],
    ) {
        let mut st = self.state.borrow_mut();
        let Some((awaited, append)) = st.awaiting else {
            return;
        };
        if awaited != ticket {
            return;
        }
        st.awaiting = None;
        if append {
            for card in page.cards {
                if st.card(card.entry.id).is_none() {
                    st.cards.push(card);
                }
            }
        } else {
            st.cards = page.cards;
        }
        st.has_more = page.has_more;
        st.next_offset = page.next_offset;
        st.chips = build_chips(&labels, order, &page.category_counts);
        st.labels = labels;
        let ids = st.card_ids();
        st.sel.retain(&ids);
        if std::mem::take(&mut st.select_all_pending) {
            st.sel.select_all(&ids);
        }
        let live: HashSet<EntryId> = ids.into_iter().collect();
        st.revealed.retain(|id, _| live.contains(id));
        self.dust.borrow_mut().retain(&live);
        drop(st);
        #[cfg(windows)]
        self.thumbs.borrow_mut().forget_images_not_in(&live);
    }

    /// Starts a search when the history, the category or the settled query changed.
    fn sync(&self) {
        if !self.feed.is_ready() {
            return;
        }
        let unlocked = self.feed.is_unlocked();
        let mut st = self.state.borrow_mut();
        if !st.visible || st.search_due.is_some_and(|due| Instant::now() < due) {
            return;
        }
        st.search_due = None;
        let wanted = (
            self.feed.generation(),
            st.category.clone(),
            st.query.text().to_owned(),
            unlocked,
        );
        if st.synced.as_ref() == Some(&wanted) {
            return;
        }
        st.synced = Some(wanted);
        if st.is_personal_locked(unlocked) {
            st.cards.clear();
            st.awaiting = None;
            return;
        }
        let limit = if st.select_all_pending {
            SELECT_ALL_SIZE
        } else {
            PAGE_SIZE.max(st.cards.len() as i32)
        };
        let request = self.request(&st, 0, limit);
        st.ticket += 1;
        st.awaiting = Some((st.ticket, false));
        let ticket = st.ticket;
        drop(st);
        self.feed.send(Job::Search { ticket, request });
    }

    fn request(&self, st: &State, offset: i32, limit: i32) -> SearchPageRequest {
        let _ = self;
        SearchPageRequest {
            category: st.category.clone(),
            query: st.query.text().to_owned(),
            offset,
            limit,
            now_ticks: now_ticks(),
            include_archived: false,
        }
    }

    /// Loads the next page once the strip nears its end (`LoadMoreResultsAsync`).
    fn load_more(&self) {
        let mut st = self.state.borrow_mut();
        let near_end = st.card_scroll.pos >= st.card_scroll.max - PAGE_WIDTH;
        if !st.has_more || st.awaiting.is_some() || !near_end || st.synced.is_none() {
            return;
        }
        let request = self.request(&st, st.next_offset, PAGE_SIZE);
        st.ticket += 1;
        st.awaiting = Some((st.ticket, true));
        let ticket = st.ticket;
        drop(st);
        self.feed.send(Job::Search { ticket, request });
    }

    /// Frame bookkeeping before drawing: replies, search, scroll animation and timeouts.
    fn prepare_frame(&self) {
        self.poll();
        self.sync();
        let mut st = self.state.borrow_mut();
        let count = st.cards.len();
        st.card_scroll.set_max(strip_width(count) - PAGE_WIDTH);
        let chips_max = st.chips_width - (PAGE_WIDTH - 2.0 * layout::CHIP_LEFT);
        st.chip_scroll.set_max(chips_max);
        st.card_scroll.step(false);
        st.chip_scroll.step(true);
        // A send's toast stays up while it lasts; the phone may take minutes to accept.
        let expired = st
            .status
            .as_ref()
            .is_some_and(|(_, at)| at.elapsed() >= STATUS_TIME);
        if expired && !st.send.busy() {
            st.status = None;
        }
        if st
            .copied
            .is_some_and(|(_, at)| at.elapsed() >= COPIED_FEEDBACK)
        {
            st.copied = None;
        }
        drop(st);
        self.load_more();
    }

    #[cfg(windows)]
    /// Draws the page into the notch's expanded area.
    ///
    /// # Errors
    /// Returns the failing Direct2D / `DirectWrite` call.
    pub(in crate::widgets) fn draw(&self, cx: &DrawCx<'_>, space: &NotchSpace) -> Result<()> {
        self.dirty.set(false);
        self.prepare_frame();
        self.thumbs.borrow_mut().begin(cx.dc);
        self.regions.borrow_mut().clear();
        let c = Canvas {
            cx,
            space,
            regions: &self.regions,
        };
        let result = self.draw_all(&c);
        self.thumbs.borrow_mut().end();
        result
    }

    /// Periodic work outside of drawing: replies, clipboard writes, drags and the cache release
    /// after the page has been hidden for a while.
    pub fn tick(&self) {
        self.poll();
        let menu_action = self.menu_popup.borrow().take_action();
        if let Some((action, ids)) = menu_action {
            self.menu_action(action, ids);
            self.dirty.set(true);
        }
        let drag = self.state.borrow_mut().pending_drag.take();
        if let Some(prepared) = drag {
            self.run_drag(prepared);
        }
        let mut st = self.state.borrow_mut();
        if st.hidden_at.is_some_and(|at| at.elapsed() >= CACHE_RELEASE) {
            st.hidden_at = None;
            drop(st);
            self.feed.send(Job::TrimCaches);
        }
    }

    /// Keeps the drop target's category in step with the page.
    fn publish_category(&self, category: &str) {
        category.clone_into(
            &mut self
                .feed
                .drop_state()
                .category
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
    }

    /// The keyboard change the page asked for since the last call.
    #[must_use]
    pub fn take_keyboard(&self) -> Option<KeyboardRequest> {
        self.keyboard.take()
    }

    /// Whether the page asked the notch to collapse since the last call.
    #[must_use]
    pub fn take_collapse(&self) -> bool {
        self.collapse.replace(false)
    }

    fn hit_at(&self, x: f32, y: f32) -> Option<layout::Hit> {
        self.regions
            .borrow()
            .iter()
            .rev()
            .find(|r| layout::inside(r.rect, x, y))
            .map(|r| r.hit)
    }
}

impl Default for ClipboardPage {
    fn default() -> Self {
        Self::new()
    }
}

/// The symbol of a category chip; custom labels use the Shopping symbol (`SynchronizeLabels`).
fn chip_icon(key: &str) -> &'static str {
    match key {
        "All" => glyph::ALL,
        "Pin" => glyph::PIN,
        "Links" => glyph::LINKS,
        "Text" => glyph::TEXT,
        "Code" => glyph::CODE,
        "Images" => glyph::IMAGES,
        "Colors" => glyph::COLORS,
        "Files" => glyph::FILES,
        "Work" => glyph::WORK,
        "Ideas" => glyph::IDEAS,
        "Email" => glyph::EMAIL,
        "Receipts" => glyph::RECEIPTS,
        "Personal" => glyph::PERSONAL,
        "Important" => glyph::IMPORTANT,
        "Archive" => glyph::ARCHIVE,
        _ => glyph::SHOPPING,
    }
}

/// The display name of a category or label id (`CategoryLabel`).
fn category_label(key: &str, labels: &[ClipboardLabel]) -> String {
    if naming::is_custom_label(key) {
        return labels
            .iter()
            .find(|l| l.id == key)
            .map_or_else(|| key.to_owned(), |l| l.name.clone());
    }
    i18n::tr(&format!("clipboard.category.{}", key.to_ascii_lowercase()))
}

/// The chips in the store's order with their counts.
fn build_chips(labels: &[ClipboardLabel], order: &[String], counts: &[(String, i32)]) -> Vec<Chip> {
    let count_of = |key: &str| {
        counts
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map_or(0, |(_, n)| *n)
    };
    order
        .iter()
        .filter(|key| DEFAULT_ORDER.contains(&key.as_str()) || naming::is_custom_label(key))
        .map(|key| Chip {
            key: key.clone(),
            label: category_label(key, labels),
            icon: chip_icon(key),
            count: count_of(key),
        })
        .collect()
}

/// Thumbnail size in device pixels for a card at `scale`.
fn thumb_pixels(scale: f32) -> (u32, u32, u32) {
    (
        (layout::STAGE_SIZE * scale).round() as u32,
        (layout::STAGE_SIZE * scale).round() as u32,
        (layout::STAGE_RADIUS * scale).round() as u32,
    )
}
