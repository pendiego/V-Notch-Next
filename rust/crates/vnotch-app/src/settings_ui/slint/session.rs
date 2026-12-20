//! The settings window on Slint: the window, its callbacks and the state it shows.
//!
//! Everything here runs on the `vnotch-slint` thread, which owns the window; other threads reach it
//! through [`runtime::post`]. Edits go through [`Ui`], and [`sync`] pushes the result back into the
//! Slint properties.

use std::cell::RefCell;
use std::ptr::null_mut;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use slint::{
    CloseRequestResponse, Color, ComponentHandle, Image, Model, ModelRc, Rgba8Pixel,
    SharedPixelBuffer, Timer, TimerMode, VecModel,
};
use super::super::HWND;
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{
    MSG, SW_RESTORE, SetForegroundWindow, ShowWindow, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN,
    WM_SYSKEYUP,
};

use super::super::devices;
#[cfg(windows)]
use super::super::hotkey;
#[cfg(windows)]
use super::super::keys;
use super::super::keys::Key;
use super::super::live;
use super::super::schema::Tone;
use super::super::search::Entry;
use super::super::ui::{BannerKey, Focus, Part, Reaction, Target, Ui};
use super::super::window;
use super::model::{self, Block, Chrome, NavView, RowView, Seat};
use vnotch_core::settings::model::NotchSettings;
use crate::log;
use crate::slint_ui::generated::{
    BlockData, Line as SlintLine, ListItem, NavData, PartKind, RowData, RowKind, Seat as SlintSeat,
    SettingsBridge, SettingsWindow, TargetKind, Tgt, ThemePreview, ToneKind,
};
use crate::slint_ui::{native, runtime};

/// The settings window's size in DIPs, as `settings.slint` fixes it.
pub(super) const WINDOW_SIZE: (f32, f32) = (880.0, 720.0);
/// How often the feedback notices are checked for expiry.
const NOTICE_TICK: Duration = Duration::from_millis(250);
/// The brand mark's size in pixels (twice its 34 px tile, for a sharp edge on high-DPI screens).
const LOGO_PX: u32 = 68;
/// Corner radius of the brand mark, as a share of its side.
const LOGO_RADIUS: f32 = 18.0;

/// Set while a refresh from another thread is queued, so a burst of them runs once.
static PENDING: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// The open window, if any.
    static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) };
}

/// The open window and the state it shows.
struct Session {
    ui: Ui,
    view: SettingsWindow,
    hwnd: HWND,
    mirror: Mirror,
    /// Expires the feedback notices. Held here: dropping it stops the timer.
    _notice_timer: Timer,
    /// The window was hidden. It is dropped on a later turn, and a show after this replaces it.
    closed: bool,
}

/// Shows the settings window, on `page` when given. Safe to call from any thread.
pub fn show(page: Option<usize>) {
    runtime::post(move || {
        match SESSION.with(|cell| cell.try_borrow().map(|s| s.as_ref().map(|s| !s.closed))) {
            Ok(Some(true)) => reopen(page),
            Ok(Some(false) | None) => create(page),
            // A modal dialog of the window is pumping messages: the request waits for the user.
            Err(_) => {}
        }
    });
}

/// Brings the open window forward, on `page` when given.
fn reopen(page: Option<usize>) {
    with_session(|s| {
        if let Some(index) = page {
            s.ui.show_page(index);
        }
        refresh(s);
        if let Err(e) = s.view.show() {
            log::error("SETTINGS", &format!("show: {e}"));
        }
        #[cfg(windows)]
        if !s.hwnd.is_null() {
            // SAFETY: the session holds the handle of its live window.
            unsafe {
                ShowWindow(s.hwnd, SW_RESTORE);
                SetForegroundWindow(s.hwnd);
            }
        }
    });
}

/// Creates the window, starts its edit session and shows it.
fn create(page: Option<usize>) {
    let draft = live::begin_session();
    let mut ui = Ui::new(page.unwrap_or(0), draft, null_mut());
    let view = match SettingsWindow::new() {
        Ok(view) => view,
        Err(e) => {
            live::end_session();
            log::error("SETTINGS", &format!("slint window: {e}"));
            return;
        }
    };
    crate::slint_ui::sync_settings_theme(&view, &ui.draft);
    let mirror = populate(&mut ui, &view);
    if let Err(e) = view.show() {
        live::end_session();
        log::error("SETTINGS", &format!("slint show: {e}"));
        return;
    }
    let weak = view.as_weak();
    let notice_timer = start_notice_timer();
    let session = Session {
        ui,
        view,
        hwnd: null_mut(),
        mirror,
        _notice_timer: notice_timer,
        closed: false,
    };
    // A session closed earlier, still waiting to be dropped, is replaced here.
    let replaced = SESSION.with(|cell| cell.replace(Some(session)));
    drop(replaced);
    log::info("SETTINGS", "window opened (slint)");
    native::when_native(weak, "SETTINGS", decorate);
}

/// Starts the timer that expires the feedback notices; it lives as long as the session.
fn start_notice_timer() -> Timer {
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, NOTICE_TICK, || {
        with_session(|s| {
            if s.ui.expire_notices() {
                refresh(s);
            }
        });
    });
    timer
}

/// Fills a new window from `ui` and wires its callbacks.
fn populate(ui: &mut Ui, view: &SettingsWindow) -> Mirror {
    view.set_logo(logo());
    let mut mirror = Mirror::new(view);
    devices::refresh();
    window::detect_recommended_tier();
    sync(ui, view, &mut mirror);
    wire(view);
    mirror
}

/// Gives the new window its native handle, then its caption, icon, centring and focus.
fn decorate(hwnd: HWND) {
    with_session(|s| {
        s.hwnd = hwnd;
        s.ui.hwnd = hwnd;
    });
    native::dress(hwnd);
}

/// Applies the reaction of a change made from the window's own callbacks.
fn react(s: &mut Session, reaction: Reaction) {
    match reaction {
        Reaction::None => {}
        Reaction::Redraw => refresh(s),
        Reaction::Close => finish(s),
    }
}

/// Hides the window and ends the edit session. Every edit is already saved.
fn finish(s: &mut Session) {
    if s.closed {
        return;
    }
    s.closed = true;
    if let Err(e) = s.view.hide() {
        log::error("SETTINGS", &format!("hide: {e}"));
    }
    live::end_session();
    log::info("SETTINGS", "window closed (slint)");
    // Dropping the component inside its own callback is not allowed, so it goes on a later turn.
    Timer::single_shot(Duration::ZERO, drop_closed);
}

/// Drops the session if it is still closed (a show may have replaced it already).
fn drop_closed() {
    let dropped = SESSION.with(|cell| {
        let mut slot = cell.borrow_mut();
        if slot.as_ref().is_some_and(|s| s.closed) {
            slot.take()
        } else {
            None
        }
    });
    drop(dropped);
}

/// Saves the pending edit and closes the window at process exit.
pub fn close_for_shutdown() {
    with_session(|s| {
        if !s.ui.flush_pending() {
            log::error("SETTINGS", "pending edit could not be saved on shutdown");
        }
        finish(s);
    });
}

/// Runs `f` on the open window, if any. `None` when there is no window, or it is in use: a
/// callback that runs while another one still holds the state is ignored.
fn with_session<R>(f: impl FnOnce(&mut Session) -> R) -> Option<R> {
    SESSION.with(|cell| {
        let mut slot = cell.try_borrow_mut().ok()?;
        slot.as_mut().map(f)
    })
}

/// Runs `f` on the window's state, then applies the reaction it returns.
fn act(f: impl FnOnce(&mut Ui) -> Reaction) {
    with_session(|s| {
        let reaction = f(&mut s.ui);
        react(s, reaction);
    });
}

/// Runs `f` on the window's state, then redraws the window.
fn edit(f: impl FnOnce(&mut Ui)) {
    with_session(|s| {
        f(&mut s.ui);
        refresh(s);
    });
}

/// Redraws the open window from its state.
fn refresh(s: &mut Session) {
    if sync(&mut s.ui, &s.view, &mut s.mirror) {
        // The rebuilt blocks exist only after the layout ran: ask on a later turn.
        Timer::single_shot(Duration::ZERO, || {
            with_session(|s| request_scroll(&s.view));
        });
    }
}

pub(super) fn request_scroll(view: &SettingsWindow) {
    view.set_scroll_seq(view.get_scroll_seq().wrapping_add(1));
}

/// The live settings changed elsewhere: takes them into the open window.
pub fn settings_changed() {
    runtime::post(|| edit(Ui::settings_changed));
}

/// Redraws the open window on the Slint thread. Safe to call from any thread, and coalesced: a
/// burst of calls runs one refresh.
pub fn refresh_soon() {
    if PENDING.swap(true, Ordering::AcqRel) {
        return;
    }
    runtime::post(|| {
        PENDING.store(false, Ordering::Release);
        with_session(refresh);
    });
}

/// Keys of a hotkey field go to the field before Slint sees them: Slint has no text box there.
/// Returns whether the key was taken.
#[cfg(windows)]
pub(crate) fn msg_hook(msg: *const MSG) -> bool {
    // SAFETY: winit passes a valid MSG for the duration of the hook call.
    let Some(msg) = (unsafe { msg.as_ref() }) else {
        return false;
    };
    let down = matches!(msg.message, WM_KEYDOWN | WM_SYSKEYDOWN);
    let up = matches!(msg.message, WM_KEYUP | WM_SYSKEYUP);
    if !down && !up {
        return false;
    }
    let vk = hotkey::side_vk(u32::try_from(msg.wParam).unwrap_or(0), msg.lParam);
    with_session(|s| {
        let hotkey_focused = matches!(s.ui.focus, Focus::Field(e) if keys::is_hotkey(e));
        if s.closed || msg.hwnd != s.hwnd || !hotkey_focused {
            return false;
        }
        if up {
            let reaction = s.ui.key_up(vk);
            if reaction == Reaction::None {
                return false;
            }
            react(s, reaction);
            return true;
        }
        let mods = hotkey::held_mods();
        // A bare Tab or Shift+Tab leaves the field (Slint moves the focus); it is no shortcut.
        if vk == keys::vk::TAB && !(mods.ctrl || mods.alt || mods.win) {
            return false;
        }
        let reaction = s.ui.key(Key { vk, mods });
        react(s, reaction);
        true
    })
    .unwrap_or(false)
}

/// Connects the window's callbacks to the state.
#[allow(
    clippy::too_many_lines,
    reason = "one line per bridge callback, kept together so the wiring reads at a glance"
)]
fn wire(view: &SettingsWindow) {
    let bridge = view.global::<SettingsBridge<'_>>();
    bridge.on_activate(|t| act(|ui| ui.activate(target(&t))));
    bridge.on_slide(|page, row, fraction| {
        edit(|ui| ui.slide_to(entry(page, row), f64::from(fraction)));
    });
    bridge.on_slide_end(|page, row, fraction| {
        edit(|ui| ui.slide_end(entry(page, row), f64::from(fraction)));
    });
    bridge.on_key(|page, row, vk| {
        act(|ui| {
            ui.key_focus = Some(Target::Control(entry(page, row), Part::Main));
            ui.key(Key {
                vk: u32::try_from(vk).unwrap_or(0),
                ..Key::default()
            })
        });
    });
    bridge.on_field_focus(|page, row, focused| {
        act(|ui| {
            let e = entry(page, row);
            if focused {
                return ui.activate(Target::Control(e, Part::Main));
            }
            if ui.focus == Focus::Field(e) {
                ui.blur_field();
            }
            Reaction::Redraw
        });
    });
    bridge.on_field_edit(|page, row, text| {
        edit(|ui| ui.edit_field(entry(page, row), text.as_str()));
    });
    bridge.on_field_commit(|| edit(Ui::blur_field));
    bridge.on_choose(|page, row, index| {
        edit(|ui| ui.choose(entry(page, row), idx(index)));
    });
    bridge.on_reorder(|page, row, from, to| {
        edit(|ui| ui.move_item(entry(page, row), idx(from), idx(to)));
    });
    bridge.on_search(|text| edit(|ui| ui.set_query(text.as_str())));
    bridge.on_escape(|| act(Ui::escape));
    view.window().on_close_requested(|| {
        act(Ui::request_close);
        CloseRequestResponse::KeepWindowShown
    });
}

/// The window's own target for a click, as [`Ui`] names them.
fn target(t: &Tgt) -> Target {
    let e = entry(t.page, t.row);
    let index = idx(t.index);
    match t.kind {
        TargetKind::Nav => Target::Nav(index),
        TargetKind::SearchClear => Target::SearchClear,
        TargetKind::Control => Target::Control(e, part(t.part, index)),
        TargetKind::BannerLater => Target::Banner(BannerKey::RestartLater),
        TargetKind::BannerNow => Target::Banner(BannerKey::RestartNow),
        TargetKind::ConfirmYes => Target::Confirm(true),
        TargetKind::ConfirmNo => Target::Confirm(false),
        TargetKind::Row => Target::Row(e),
        TargetKind::Quit => Target::Quit,
    }
}

/// The part of a row a click reached.
fn part(kind: PartKind, index: usize) -> Part {
    match kind {
        PartKind::Main => Part::Main,
        PartKind::Option => Part::Option(index),
        PartKind::Item => Part::Item(index),
        PartKind::Up => Part::Up,
        PartKind::Down => Part::Down,
        PartKind::Reveal => Part::Reveal,
    }
}

/// The row at `page`/`row` of the Slint side's indices.
fn entry(page: i32, row: i32) -> Entry {
    Entry {
        page: idx(page),
        row: idx(row),
    }
}

/// A Slint index as a Rust index; a negative value cannot come from the window.
fn idx(v: i32) -> usize {
    usize::try_from(v).unwrap_or(0)
}

/// A Rust count as a Slint int.
fn int(v: usize) -> i32 {
    i32::try_from(v).unwrap_or(i32::MAX)
}

/// A value shown to a user, at the precision of Slint's floats.
#[allow(
    clippy::cast_possible_truncation,
    reason = "slider values are shown at f32 precision"
)]
fn float(v: f64) -> f32 {
    v as f32
}

fn rgb(c: (u8, u8, u8)) -> Color {
    Color::from_rgb_u8(c.0, c.1, c.2)
}

fn tone(t: Tone) -> ToneKind {
    match t {
        Tone::Muted => ToneKind::Muted,
        Tone::Success => ToneKind::Success,
        Tone::Warning => ToneKind::Warning,
        Tone::Error => ToneKind::Error,
    }
}

fn row_kind(kind: model::Kind) -> RowKind {
    use model::Kind as K;
    match kind {
        K::Section => RowKind::Section,
        K::Note => RowKind::Note,
        K::Warning => RowKind::Warning,
        K::Toggle => RowKind::Toggle,
        K::Slider => RowKind::Slider,
        K::Choice => RowKind::Dropdown,
        K::Themes => RowKind::Themes,
        K::Radio => RowKind::Radio,
        K::Text => RowKind::Text,
        K::Hotkey => RowKind::Hotkey,
        K::Color => RowKind::Color,
        K::Secret => RowKind::Secret,
        K::Accent => RowKind::Swatches,
        K::NavTabs => RowKind::NavTabs,
        K::Order => RowKind::Order,
        K::Presets => RowKind::Presets,
        K::Button => RowKind::Button,
        K::Status => RowKind::Status,
    }
}

/// A Slint model over `items`.
fn model_of<T: Clone + 'static>(items: impl IntoIterator<Item = T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items.into_iter().collect::<Vec<T>>()))
}

fn list_item(item: &model::Item) -> ListItem {
    ListItem {
        title: item.title.as_str().into(),
        detail: item.detail.as_str().into(),
        status: item.status.as_str().into(),
        status_accent: item.status_accent,
        checked: item.checked,
        selected: item.selected,
        locked: item.locked,
        separator_after: item.separator_after,
    }
}

fn row_data(v: &RowView) -> RowData {
    RowData {
        page: int(v.entry.page),
        row: int(v.entry.row),
        kind: row_kind(v.kind),
        enabled: v.enabled,
        child: v.child,
        label: v.label.as_str().into(),
        badge: v.badge.as_str().into(),
        lines: model_of(v.lines.iter().map(|l| SlintLine {
            text: l.text.as_str().into(),
            tone: tone(l.tone),
            progress: l.progress.map_or(-1, i32::from),
        })),
        on: v.on,
        options: model_of(v.options.iter().map(|o| o.as_str().into())),
        value: float(v.value),
        min: float(v.min),
        max: float(v.max),
        value_text: v.value_text.as_str().into(),
        selected: int(v.selected),
        text: v.text.as_str().into(),
        placeholder: v.placeholder.as_str().into(),
        revealed: v.revealed,
        focused: v.focused,
        swatches: model_of(v.swatches.iter().map(|c| rgb(*c))),
        caption: v.caption.as_str().into(),
        primary: v.primary,
        danger: v.danger,
        previews: model_of(v.previews.iter().map(theme_preview)),
        items: model_of(v.items.iter().map(list_item)),
    }
}

fn theme_preview(p: &model::Preview) -> ThemePreview {
    let c = |c: model::Rgba| Color::from_argb_u8(c.3, c.0, c.1, c.2);
    ThemePreview {
        bg: c(p.bg),
        side: c(p.side),
        surface: c(p.surface),
        accent: c(p.accent),
        ink: c(p.ink),
        muted: c(p.muted),
        kind: p.kind,
        radius: p.radius,
        text: p.text,
        outline: p.outline,
    }
}

fn seat(seat: Seat) -> SlintSeat {
    match seat {
        Seat::Free => SlintSeat::Free,
        Seat::Lone => SlintSeat::Lone,
        Seat::First => SlintSeat::First,
        Seat::Middle => SlintSeat::Middle,
        Seat::Last => SlintSeat::Last,
    }
}

fn block_data(block: &Block) -> BlockData {
    BlockData {
        seat: seat(block.seat),
        row: row_data(&block.row),
        section: int(block.section),
        first: block.first,
    }
}

fn nav_data(n: &NavView) -> NavData {
    NavData {
        label: n.label.as_str().into(),
        tooltip: n.tooltip.as_str().into(),
        icon: n.icon.into(),
        group: n.group.as_str().into(),
    }
}

/// Whether two layouts put the same rows in the same places, so their models can be updated in place.
fn same_layout(a: &[Block], b: &[Block]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(x, y)| {
                x.seat == y.seat
                    && x.row.entry == y.row.entry
                    && x.section == y.section
                    && x.first == y.first
            })
}

/// The models the window reads, kept between refreshes. Unchanged rows keep their components, so
/// a focused field keeps its caret and a slider keeps its drag.
pub(super) struct Mirror {
    /// One entry per block of the content.
    outer: Rc<VecModel<BlockData>>,
    /// The views the content currently shows.
    views: Vec<Block>,
    nav: Rc<VecModel<NavData>>,
    nav_views: Vec<NavView>,
    sections: Vec<String>,
    /// The page last shown (`-1` while searching); `None` before the first sync.
    page: Option<i32>,
}

impl Mirror {
    /// Creates the empty models and attaches them to `view`.
    pub(super) fn new(view: &SettingsWindow) -> Self {
        let outer = Rc::new(VecModel::default());
        let nav = Rc::new(VecModel::default());
        view.set_blocks(ModelRc::from(outer.clone()));
        view.set_nav(ModelRc::from(nav.clone()));
        Self {
            outer,
            views: Vec::new(),
            nav,
            nav_views: Vec::new(),
            sections: Vec::new(),
            page: None,
        }
    }

    fn sync_nav(&mut self, nav: &[NavView]) {
        if self.nav_views == nav {
            return;
        }
        if nav.len() == self.nav_views.len() {
            for (i, (new, old)) in nav.iter().zip(&self.nav_views).enumerate() {
                if new != old {
                    self.nav.set_row_data(i, nav_data(new));
                }
            }
        } else {
            self.nav
                .set_vec(nav.iter().map(nav_data).collect::<Vec<_>>());
        }
        self.nav_views = nav.to_vec();
    }

    fn sync_blocks(&mut self, blocks: Vec<Block>) {
        if blocks == self.views {
            return;
        }
        if same_layout(&blocks, &self.views) {
            self.update(blocks);
        } else {
            self.rebuild(blocks);
        }
    }

    /// Replaces every block: the layout changed, so the rows get new components.
    fn rebuild(&mut self, blocks: Vec<Block>) {
        let data: Vec<BlockData> = blocks.iter().map(block_data).collect();
        self.outer.set_vec(data);
        self.views = blocks;
    }

    /// Writes only the rows that changed, in the layout the models already have.
    fn update(&mut self, blocks: Vec<Block>) {
        for (i, (new, old)) in blocks.iter().zip(&self.views).enumerate() {
            if new != old {
                self.outer.set_row_data(i, block_data(new));
            }
        }
        self.views = blocks;
    }
}

/// Pushes the state of `ui` into `view`. Returns whether the content must scroll back to its top:
/// the page changed (including entering or leaving search). The caller asks for the scroll once
/// the new layout exists.
pub(super) fn sync(ui: &mut Ui, view: &SettingsWindow, mirror: &mut Mirror) -> bool {
    ui.recommended = window::recommended_tier();
    let chrome = model::chrome(ui);
    set_chrome(view, &chrome, &ui.draft);
    mirror.sync_nav(&chrome.nav);
    if chrome.sections != mirror.sections {
        view.set_sections(model_of(chrome.sections.iter().map(|s| s.as_str().into())));
        mirror.sections.clone_from(&chrome.sections);
    }
    mirror.sync_blocks(model::blocks(ui));
    let moved = mirror.page.is_some_and(|p| p != chrome.page);
    mirror.page = Some(chrome.page);
    moved
}

#[allow(
    clippy::too_many_lines,
    reason = "straight-line mapping of the chrome onto the window's properties"
)]
fn set_chrome(view: &SettingsWindow, c: &Chrome, draft: &NotchSettings) {
    crate::slint_ui::sync_settings_theme(view, draft);
    view.set_window_title(format!("{} Settings", vnotch_core::branding::DISPLAY_NAME).into());
    view.set_heading(c.title.as_str().into());
    view.set_subtitle(c.subtitle.as_str().into());
    view.set_subtitle_tone(tone(c.subtitle_tone));
    view.set_page(c.page);
    if view.get_query().as_str() != c.query {
        view.set_query(c.query.as_str().into());
    }
    view.set_search_placeholder(c.search_placeholder.as_str().into());
    view.set_empty_search(c.empty_search);
    view.set_empty_title(c.empty_title.as_str().into());
    view.set_empty_query(c.empty_query.as_str().into());
    view.set_empty_hint(c.empty_hint.as_str().into());
    view.set_empty_clear(c.clear_label.as_str().into());
    view.set_has_banner(c.banner.is_some());
    if let Some(b) = &c.banner {
        view.set_banner_title(b.title.as_str().into());
        view.set_banner_message(b.message.as_str().into());
        view.set_banner_later_label(b.later.as_str().into());
        view.set_banner_now_label(b.restart_now.as_str().into());
    }
    view.set_has_dialog(c.dialog.is_some());
    if let Some(d) = &c.dialog {
        view.set_dialog_danger(d.danger);
        view.set_dialog_title(d.title.as_str().into());
        view.set_dialog_message(d.message.as_str().into());
        view.set_dialog_detail(d.detail.as_str().into());
        view.set_dialog_cancel_label(d.cancel.as_str().into());
        view.set_dialog_confirm_label(d.confirm.as_str().into());
    }
    view.set_brand(c.brand.as_str().into());
    view.set_build(c.version.as_str().into());
    view.set_quit_label(c.quit_label.as_str().into());
}

/// The brand mark, decoded from `Services/icons/logo.png` (a JPEG) and cut to rounded corners.
/// An empty image when it does not decode.
pub(super) fn logo() -> Image {
    let Ok(decoded) =
        image::load_from_memory(include_bytes!("../../../../../../Services/icons/logo.png"))
    else {
        return Image::default();
    };
    let mut rgba = image::imageops::resize(
        &decoded.to_rgba8(),
        LOGO_PX,
        LOGO_PX,
        image::imageops::FilterType::Triangle,
    );
    round_corners(&mut rgba, LOGO_RADIUS);
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(LOGO_PX, LOGO_PX);
    for (dst, src) in buffer.make_mut_slice().iter_mut().zip(rgba.pixels()) {
        *dst = Rgba8Pixel {
            r: src[0],
            g: src[1],
            b: src[2],
            a: src[3],
        };
    }
    Image::from_rgba8(buffer)
}

/// Clears the alpha outside a square with corners of `radius`, so the mark has rounded corners.
#[allow(
    clippy::cast_precision_loss,
    reason = "pixel coordinates are far below f32's exact integer range"
)]
fn round_corners(img: &mut image::RgbaImage, radius: f32) {
    let (w, h) = (img.width() as f32, img.height() as f32);
    // The distance a coordinate lies beyond the straight part of its side, or zero inside it.
    let beyond = |v: f32, n: f32| {
        if v < radius {
            radius - v
        } else if v > n - radius {
            v - (n - radius)
        } else {
            0.0
        }
    };
    for (x, y, px) in img.enumerate_pixels_mut() {
        let dx = beyond(x as f32 + 0.5, w);
        let dy = beyond(y as f32 + 0.5, h);
        if (dx * dx + dy * dy).sqrt() > radius {
            px[3] = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    //! Slint's platform is per thread, so the test thread owns it.

    use super::*;
    use crate::settings_ui::live;
    use crate::settings_ui::pages::index_of;
    use crate::slint_ui::offscreen;
    use slint::platform::software_renderer::MinimalSoftwareWindow;
    use slint::platform::{PointerEventButton, WindowEvent, update_timers_and_animations};
    use slint::{LogicalPosition, PhysicalSize, Rgb8Pixel};

    const SIDEBAR_X: f32 = 116.0;
    const NAV_TOP: f32 = 116.0;

    struct Rig {
        window: Rc<MinimalSoftwareWindow>,
        pixels: Vec<Rgb8Pixel>,
    }

    impl Rig {
        fn pump(&mut self) {
            for _ in 0..3 {
                update_timers_and_animations();
                self.window.request_redraw();
                let w = WINDOW_SIZE.0 as usize;
                self.window.draw_if_needed(|r| {
                    r.render(&mut self.pixels, w);
                });
            }
        }

        fn at(x: f32, y: f32) -> LogicalPosition {
            LogicalPosition::new(x, y)
        }

        fn click(&mut self, x: f32, y: f32) {
            let position = Self::at(x, y);
            self.window.dispatch_event(WindowEvent::PointerMoved { position });
            self.window.dispatch_event(WindowEvent::PointerPressed {
                position,
                button: PointerEventButton::Left,
            });
            self.window.dispatch_event(WindowEvent::PointerReleased {
                position,
                button: PointerEventButton::Left,
            });
            self.pump();
        }

        fn page(&self) -> usize {
            with_session(|s| s.ui.page).expect("session")
        }

        fn wheel(&mut self, delta_y: f32, times: usize) {
            let position = Self::at(600.0, 400.0);
            self.window
                .dispatch_event(WindowEvent::PointerMoved { position });
            for _ in 0..times {
                self.window
                    .dispatch_event(WindowEvent::PointerScrolled {
                        position,
                        delta_x: 0.0,
                        delta_y,
                    });
                self.pump();
            }
        }
    }

    fn rig() -> Rig {
        rig_page("appearance")
    }

    fn rig_page(id: &str) -> Rig {
        let window = offscreen::install().expect("fresh slint platform on this thread");
        let settings = live::baseline();
        crate::i18n::init(&settings.language);
        let page = index_of(id).expect("page");
        let mut ui = Ui::new(page, settings, null_mut());
        let view = SettingsWindow::new().expect("window");
        view.set_logo(logo());
        let mut mirror = Mirror::new(&view);
        sync(&mut ui, &view, &mut mirror);
        wire(&view);
        window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 1.0 });
        window.set_size(PhysicalSize::new(WINDOW_SIZE.0 as u32, WINDOW_SIZE.1 as u32));
        view.show().expect("show");
        let session = Session {
            ui,
            view,
            hwnd: null_mut(),
            mirror,
            _notice_timer: Timer::default(),
            closed: false,
        };
        SESSION.with(|cell| *cell.borrow_mut() = Some(session));
        let pixels = vec![Rgb8Pixel::default(); WINDOW_SIZE.0 as usize * WINDOW_SIZE.1 as usize];
        let mut rig = Rig { window, pixels };
        rig.pump();
        rig
    }

    #[test]
    fn a_section_click_scrolls_the_content_and_a_page_change_resets_the_highlight() {
        let mut rig = rig();
        let content = |p: &Vec<Rgb8Pixel>| -> Vec<Rgb8Pixel> {
            let w = WINDOW_SIZE.0 as usize;
            (0..p.len()).filter(|i| i % w >= 240).map(|i| p[i]).collect()
        };
        assert!(with_session(|s| model::chrome(&s.ui).sections.len() > 1).expect("session"));
        let before = content(&rig.pixels);
        // Sidebar: 28 px group header, 32 px page row, then one 28 px sub-item per section, 2 px gaps.
        let sub_y = |j: f32| NAV_TOP + 28.0 + 2.0 + 32.0 + 2.0 + j * 30.0 + 14.0;
        rig.click(SIDEBAR_X, sub_y(1.0));
        assert_eq!(with_session(|s| s.view.get_active_section()).expect("session"), 1);
        assert_ne!(content(&rig.pixels), before, "clicking a sub-item scrolls the page");
        act(|ui| ui.activate(Target::Nav(1)));
        rig.pump();
        assert_eq!(rig.page(), 1);
        assert_eq!(with_session(|s| s.view.get_active_section()).expect("session"), 0);
    }

    #[test]
    fn a_short_page_keeps_the_first_section_highlighted_at_the_top() {
        let _rig = rig_page("system");
        let sections = with_session(|s| model::chrome(&s.ui).sections.len()).expect("session");
        assert!(sections > 1, "the system page has sections");
        assert_eq!(
            with_session(|s| s.view.get_active_section()).expect("session"),
            0,
            "a page that fits without scrolling highlights the first section"
        );
    }

    #[test]
    fn scrolling_moves_the_sidebar_highlight_and_returning_to_top_resets_it() {
        let mut rig = rig();
        let active = || with_session(|s| s.view.get_active_section()).expect("session");
        let content = |p: &Vec<Rgb8Pixel>| -> Vec<Rgb8Pixel> {
            let w = WINDOW_SIZE.0 as usize;
            (0..p.len()).filter(|i| i % w >= 240).map(|i| p[i]).collect()
        };
        let before = content(&rig.pixels);
        let sections = with_session(|s| model::chrome(&s.ui).sections.len()).expect("session");
        assert!(sections > 1, "the appearance page has sections");
        assert_eq!(active(), 0);
        let mut highest = 0;
        for _ in 0..30 {
            rig.wheel(-200.0, 1);
            let now = active();
            assert!(now >= highest, "scrolling down keeps the highlight moving forward");
            highest = now;
        }
        assert_ne!(content(&rig.pixels), before, "the wheel scrolls the content");
        assert_eq!(
            highest,
            i32::try_from(sections - 1).expect("sections fit i32"),
            "scrolling to the bottom highlights the last section"
        );
        rig.wheel(120.0, 40);
        assert_eq!(active(), 0, "scrolling back to the top highlights the first section");
    }

    /// Runs in its own test process with scratch APPDATA from [`auto_saved_edits_reach_disk_on_close`],
    /// so `live::init` and the settings store never touch the other tests' state.
    #[test]
    #[ignore = "helper run in a child process by auto_saved_edits_reach_disk_on_close"]
    fn autosave_child_roundtrip() {
        use crate::settings_ui::pages::{PAGES, index_of};
        use crate::settings_ui::schema::{Control, TextKind};
        use crate::settings_ui::store::SettingsFile;

        let dir = std::path::PathBuf::from(std::env::var_os("APPDATA").expect("APPDATA"));
        let marker = dir.join("autosave-child.marker");
        let scratch = std::fs::read_to_string(&marker).unwrap_or_else(|_| {
            panic!(
                "autosave helper runs only from auto_saved_edits_reach_disk_on_close (no {})",
                marker.display()
            )
        });
        assert_eq!(scratch, dir.to_string_lossy(), "scratch marker does not match APPDATA");
        let path = dir.join("V-Notch").join("settings.json");
        let load = || {
            let mut file = SettingsFile::open(&path).expect("open store");
            file.load().settings
        };
        live::init();
        live::begin_session();
        let behavior = index_of("behavior").expect("page");
        let mut ui = Ui::new(behavior, live::baseline(), null_mut());

        let row = PAGES[behavior]
            .rows
            .iter()
            .position(|r| matches!(r.control, Control::Toggle { .. }))
            .expect("toggle");
        ui.activate(Target::Row(Entry { page: behavior, row }));
        assert!(ui.draft.value_equals(&load()), "a toggle is written at once");
        assert!(!ui.dirty());

        let (page, row) = PAGES
            .iter()
            .enumerate()
            .find_map(|(p, pg)| {
                pg.rows
                    .iter()
                    .position(|r| matches!(r.control, Control::Text(_, TextKind::Plain)))
                    .map(|r| (p, r))
            })
            .expect("a text row");
        let text_row = Entry { page, row };
        let before = live::baseline();
        ui.edit_field(text_row, "autosave-check");
        assert!(!ui.draft.value_equals(&before), "typing previews the draft");
        assert_eq!(ui.request_close(), Reaction::Close);
        let after_close = load();
        assert!(after_close.value_equals(&ui.draft), "closing writes the focused field");
        assert!(!after_close.value_equals(&before), "the typed text reached the file");

        let row = PAGES[behavior]
            .rows
            .iter()
            .position(|r| matches!(r.control, Control::Slider(..)))
            .expect("slider");
        let slider = Entry { page: behavior, row };
        let mut ui = Ui::new(behavior, live::baseline(), null_mut());
        ui.slide_to(slider, 0.25);
        let previewed = ui.draft.clone();
        assert!(ui.dirty(), "a drag previews without writing");
        assert!(!load().value_equals(&previewed), "the drag is not on disk yet");
        assert_eq!(ui.request_close(), Reaction::Close);
        assert!(load().value_equals(&previewed), "closing writes the drag preview");

        let mut ui = Ui::new(behavior, live::baseline(), null_mut());
        ui.edit_field(text_row, "autosave-shutdown");
        assert!(ui.dirty(), "typing previews before shutdown");
        assert!(ui.flush_pending(), "shutdown flushes the focused field");
        assert!(load().value_equals(&ui.draft), "shutdown writes the focused field");

        let baseline = live::baseline();
        let aside = path.with_extension("json.aside");
        std::fs::rename(&path, &aside).expect("move settings aside");
        std::fs::create_dir(&path).expect("block the settings path");
        let mut ui = Ui::new(behavior, live::baseline(), null_mut());
        ui.edit_field(text_row, "autosave-failure");
        assert!(ui.dirty(), "the failed write leaves the draft uncommitted");
        assert_eq!(ui.request_close(), Reaction::Redraw, "a failed write keeps the window open");
        live::end_session();
        assert!(live::current().value_equals(&baseline), "the failed preview is not kept live");
        let _ = std::fs::remove_dir(&path);
        std::fs::rename(&aside, &path).expect("restore settings");
        std::fs::write(dir.join("autosave-child.done"), "done").expect("write completion marker");
    }

    #[test]
    fn auto_saved_edits_reach_disk_on_close() {
        let exe = std::env::current_exe().expect("test executable");
        let dir = std::env::temp_dir().join(format!("vnotch-autosave-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("V-Notch")).expect("scratch APPDATA");
        std::fs::write(dir.join("V-Notch").join("settings.json"), "{}\n").expect("seed settings");
        std::fs::write(
            dir.join("autosave-child.marker"),
            dir.to_string_lossy().as_bytes(),
        )
        .expect("scratch marker");
        let out = std::process::Command::new(exe)
            .args([
                "--exact",
                "settings_ui::slint::session::tests::autosave_child_roundtrip",
                "--ignored",
                "--test-threads=1",
            ])
            .env("APPDATA", &dir)
            .env("LOCALAPPDATA", &dir)
            .output()
            .expect("spawn child test");
        let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        let done = std::fs::read_to_string(dir.join("autosave-child.done")).ok();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(out.status.success(), "child failed:\n{stdout}\n{stderr}");
        assert_eq!(
            done.as_deref(),
            Some("done"),
            "the child test did not run to completion:\n{stdout}"
        );
    }
}
