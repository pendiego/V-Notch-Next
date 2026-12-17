//! The Clipboard tray on Slint (`NotchView::Secondary`, `ui/notch/pages/clipboard.slint`): search, category chips, the
//! strip of item cards, the card menu, the details, categories and reset panels, the Private lock, the delete and label
//! dialogs, the approval prompt and the status toast.
//!
//! The model is the old page's ([`ClipboardPage`]): the history feed with its capture and store workers, the search,
//! selection, Private lock, dialogs and panels, and the pure logic with its tests. It is read through
//! [`slint_api`](crate::widgets::clipboard_page::slint_api) into a [`View`] and pushed to `ClipboardBridge` when it
//! changes; presses, keys, the wheel and the text fields come back through the bridge's callbacks. The text fields are
//! Slint `TextInput`s, so the caret, the selection, the mouse, the clipboard shortcuts and the IME are Slint's; Rust
//! applies the old fields' limits to each edit ([`fields::constrain`]).
//!
//! The page owns the history: it starts with the page, a message-only window follows the system clipboard so copies are
//! captured while the page is hidden ([`listener`]), and a slow timer drains the workers' replies while it is hidden.
//! The host registers the OLE drop target on the notch window ([`attach_drop`]).
//!
//! Offscreen snapshots: `VNOTCH_CLIPBOARD_SNAPSHOT=<steps>` makes the first sync wait for the store and apply the
//! comma-separated fixture steps listed in [`fixture`]; the data folder is `%LOCALAPPDATA%\V-Notch`.

mod chip_reorder;
mod dash;
mod fields;
mod fixture;
mod layout;
mod motion;
#[cfg(windows)]
mod listener;
mod push;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::{ComponentHandle, Image, Timer, TimerMode};
use vnotch_core::clipboard::model::EntryId;
use vnotch_core::platform::shell_state::NotchView;

use super::{NotchPage, PageCx};
use crate::clipboard_feed::ThumbKey;
use crate::easing::now_ms;
use crate::notch_ui::bridge::{FrameRequest, Wake};
use crate::slint_ui::generated::{ClipboardBridge, NotchBridge, NotchWindow};
use crate::widgets::clipboard_page::ClipboardPage;
use crate::widgets::clipboard_page::slint_api::{
    Button, Focus, Hit, MenuAction, View, field_limit,
};
use crate::widgets::input::{Key, KeyboardRequest};
use fields::Mirror;
#[cfg(windows)]
pub(crate) use listener::{attach_drop, detach_drop};

/// How often the workers' replies are drained while the page is hidden.
const HIDDEN_POLL: Duration = Duration::from_millis(250);
/// The tick period while the page waits for the store or a timeout and while the user is acting.
const BUSY_WAKE: Duration = Duration::from_millis(30);
/// The tick period while nothing happens: enough to notice a copy or a change of the history.
const IDLE_WAKE: Duration = Duration::from_millis(120);
/// How long after the last input the page keeps ticking at [`BUSY_WAKE`].
const BUSY_FOR: Duration = Duration::from_millis(1500);
/// Decoded thumbnails kept beyond the cards in view.
const IMAGE_LIMIT: usize = 48;

/// An open card menu: what its commands act on and which command each row is.
struct Menu {
    ids: Vec<EntryId>,
    actions: Vec<Option<MenuAction>>,
}

/// What the Slint side of the page keeps between ticks.
#[derive(Default)]
/// One tick of the visible page: the model's frame, the view and what changed in it pushed.
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent one-way lifecycle flags of the page"
)]
struct Local {
    shown: bool,
    /// The window holds the keyboard for the card shortcuts (a card was clicked, Select all).
    keys: bool,
    busy_until: Option<Instant>,
    static_pushed: bool,
    fixture_done: bool,
    /// The view last pushed.
    last: Option<View>,
    menu: Option<Menu>,
    /// Index of the first card pushed and the entries of the cards pushed, to find a callback's card.
    first: usize,
    row_ids: Vec<EntryId>,
    /// The card the button last went down on and the slot it was in: its release acts on that entry.
    pressed_card: Option<(i32, EntryId)>,
    images: HashMap<ThumbKey, Option<Image>>,
    requested: HashSet<ThumbKey>,
    thumbs_rev: u32,
    pushed_thumbs_rev: u32,
    /// The ticket and picture state of the details panel last pushed.
    details: Option<(u64, bool)>,
    /// Search, label, PIN and reset fields.
    mirrors: [Mirror; 4],
    /// The chip row's press, drag-reorder and landing.
    chips: chip_reorder::Chips,
    /// The card motion of the strip (leaving cards, glides, reveals).
    strip: push::Strip,
}

/// The model and the Slint side's state, shared with the bridge callbacks.
struct Shared {
    page: Rc<ClipboardPage>,
    local: RefCell<Local>,
}

/// The mirror of `field`.
const fn slot(field: Focus) -> Option<usize> {
    match field {
        Focus::Search => Some(0),
        Focus::Label => Some(1),
        Focus::Pin => Some(2),
        Focus::Reset => Some(3),
        Focus::None => None,
    }
}

const FIELDS: [Focus; 4] = [Focus::Search, Focus::Label, Focus::Pin, Focus::Reset];

/// Whole-page motion follows the battery saver (`AnimationConfig.ReduceMotion`) and is off in snapshots.
fn sync_motion(b: &ClipboardBridge<'_>) {
    b.set_motion(!crate::slint_ui::offscreen::active() && !crate::easing::reduce_motion());
}

/// The text and caret `field` holds in Slint.
fn read_field(b: &ClipboardBridge<'_>, field: Focus) -> (String, usize) {
    let (text, caret) = match field {
        Focus::Search => (b.get_search(), b.get_search_caret()),
        Focus::Label => (b.get_label_field(), b.get_label_caret()),
        Focus::Pin => (b.get_pin(), b.get_pin_caret()),
        Focus::Reset => (b.get_reset_field(), b.get_reset_caret()),
        Focus::None => return (String::new(), 0),
    };
    (text.to_string(), usize::try_from(caret).unwrap_or(0))
}

/// Makes `field` show `text` with the caret at `caret`; `rev` tells Slint to move its caret.
fn write_field(b: &ClipboardBridge<'_>, field: Focus, (text, caret, rev): (&str, i32, i32)) {
    match field {
        Focus::Search => {
            b.set_search(text.into());
            b.set_search_caret(caret);
            b.set_search_anchor(caret);
            b.set_search_rev(rev);
        }
        Focus::Label => {
            b.set_label_field(text.into());
            b.set_label_caret(caret);
            b.set_label_anchor(caret);
            b.set_label_rev(rev);
        }
        Focus::Pin => {
            b.set_pin(text.into());
            b.set_pin_caret(caret);
            b.set_pin_anchor(caret);
            b.set_pin_rev(rev);
        }
        Focus::Reset => {
            b.set_reset_field(text.into());
            b.set_reset_caret(caret);
            b.set_reset_anchor(caret);
            b.set_reset_rev(rev);
        }
        Focus::None => {}
    }
}

impl Shared {
    /// Notes that the user acted, so the page ticks quickly for a while to apply the workers' replies.
    fn touch(&self) {
        self.local.borrow_mut().busy_until = Some(Instant::now() + BUSY_FOR);
    }

    /// The entry of the card with absolute index `index`, among the cards last pushed.
    fn id_at(&self, index: i32) -> Option<EntryId> {
        let local = self.local.borrow();
        let k = usize::try_from(index).ok()?.checked_sub(local.first)?;
        local.row_ids.get(k).copied()
    }

    /// The card a press-bound callback acts on: the entry recorded when the button went down on slot `index`.
    fn press_target(&self, index: i32) -> Option<EntryId> {
        let pressed = self.local.borrow().pressed_card;
        match pressed {
            Some((slot, id)) if slot == index => Some(id),
            _ => self.id_at(index),
        }
    }

    /// The page is shown or hidden. Hiding locks Private and drops everything that could show it, here and in the model.
    fn show(&self, shown: bool) {
        self.page.set_visible(shown);
        let mut local = self.local.borrow_mut();
        if local.shown == shown {
            return;
        }
        local.shown = shown;
        if !shown {
            local.menu = None;
            local.images.clear();
            local.requested.clear();
            local.details = None;
            local.last = None;
            local.row_ids.clear();
            local.pressed_card = None;
            local.busy_until = None;
            local.chips = chip_reorder::Chips::default();
            local.mirrors = Default::default();
        }
    }

    /// The Slint side of a hidden page: nothing of Private stays in the bridge.
    fn clear_bridge(b: &ClipboardBridge<'_>) {
        push::close_menu(b);
        push::clear(b);
        chip_reorder::clear_bridge(b);
        for field in FIELDS {
            write_field(b, field, ("", 0, 0));
        }
    }

    fn take_keyboard(&self) {
        match self.page.take_keyboard() {
            Some(KeyboardRequest::Acquire) => self.local.borrow_mut().keys = true,
            Some(KeyboardRequest::Release) => self.local.borrow_mut().keys = false,
            None => {}
        }
    }

    /// Keeps the thumbnails the worker decoded.
    fn absorb_thumbs(&self) {
        let ready = self.page.slint_take_thumbs();
        if ready.is_empty() {
            return;
        }
        let mut local = self.local.borrow_mut();
        for (key, bitmap) in ready {
            local.requested.remove(&key);
            local.images.insert(key, bitmap.as_ref().map(push::image));
        }
        local.thumbs_rev = local.thumbs_rev.wrapping_add(1);
    }

    /// The image of each card of `view`, asking the worker for the ones not decoded yet.
    fn images_for(&self, view: &View, scale: f32) -> Vec<Option<Image>> {
        use vnotch_core::clipboard::model::ClipboardKind;
        let mut local = self.local.borrow_mut();
        if local.images.len() > IMAGE_LIMIT {
            let live: HashSet<EntryId> = view.cards.iter().map(|c| c.id).collect();
            local
                .images
                .retain(|k, _| matches!(k, ThumbKey::Image { id, .. } if live.contains(id)));
        }
        view.cards
            .iter()
            .map(|card| {
                if card.kind != ClipboardKind::Image {
                    return None;
                }
                let key = ClipboardPage::slint_thumb_key(card.id, scale);
                if let Some(image) = local.images.get(&key) {
                    return image.clone();
                }
                if local.requested.insert(key.clone()) {
                    self.page.slint_request_thumb(key);
                }
                None
            })
            .collect()
    }

    #[allow(
        clippy::too_many_lines,
        reason = "one straight tick: model frame, view, pushes and the next wake"
    )]
    fn tick(&self, b: &ClipboardBridge<'_>, scale: f32, now: Instant) -> Wake {
        self.show(true);
        sync_motion(b);
        self.page.set_frame_time(now_ms());
        self.page.slint_frame();
        self.absorb_thumbs();
        self.take_keyboard();
        if let Some(prepared) = self.page.slint_take_drag() {
            // The OLE drag runs its own message loop: not inside the shell's tick.
            let page = Rc::clone(&self.page);
            Timer::single_shot(Duration::ZERO, move || page.slint_run_drag(prepared));
        }
        let view = self.page.slint_view();
        let images = self.images_for(&view, scale);
        let (last, menu_ids, thumbs_changed, busy, mut strip) = {
            let mut local = self.local.borrow_mut();
            let thumbs_changed = local.pushed_thumbs_rev != local.thumbs_rev;
            local.pushed_thumbs_rev = local.thumbs_rev;
            local.first = view.first;
            local.row_ids = view.cards.iter().map(|c| c.id).collect();
            let menu_ids = local.menu.as_ref().map_or_else(Vec::new, |m| m.ids.clone());
            let busy = local.busy_until.is_some_and(|until| now < until);
            (
                local.last.take(),
                menu_ids,
                thumbs_changed,
                busy,
                std::mem::take(&mut local.strip),
            )
        };
        let cards_moving = push::push_view(
            b,
            &view,
            last.as_ref(),
            &push::Ctx {
                images: &images,
                menu_ids: &menu_ids,
                thumbs_changed,
            },
            &mut strip,
        );
        self.push_details(b, &view);
        self.push_fields(b);
        let chips_moving = self.tick_chips(b, now);
        let wake = if view.animating || cards_moving || chips_moving {
            Wake::Frame
        } else if view.timed || busy {
            Wake::After(BUSY_WAKE)
        } else {
            Wake::After(IDLE_WAKE)
        };
        {
            let mut local = self.local.borrow_mut();
            local.last = Some(view);
            local.strip = strip;
        }
        wake
    }

    /// The picture of the details panel, once the reply that carries it arrived.
    fn push_details(&self, b: &ClipboardBridge<'_>, view: &View) {
        use crate::widgets::clipboard_page::slint_api::PanelView;
        let now = match &view.panel {
            PanelView::Details {
                ticket, has_image, ..
            } => Some((*ticket, *has_image)),
            _ => None,
        };
        if self.local.borrow().details == now {
            return;
        }
        self.local.borrow_mut().details = now;
        match now {
            Some((_, true)) => {
                if let Some(bitmap) = self.page.slint_details_image() {
                    b.set_details_image(push::image(&bitmap));
                }
            }
            _ => b.set_details_image(Image::default()),
        }
    }

    /// Makes each Slint field show what the model holds.
    fn push_fields(&self, b: &ClipboardBridge<'_>) {
        for field in FIELDS {
            let Some(i) = slot(field) else { continue };
            let model = self.page.slint_field_text(field);
            let plan = self.local.borrow_mut().mirrors[i].plan(&model);
            if let Some((text, caret, rev)) = plan {
                write_field(b, field, (&text, caret, rev));
            }
        }
    }

    /// The user edited `field` in Slint: the model takes what its limits allow.
    fn edited(&self, b: &ClipboardBridge<'_>, field: Focus) {
        let Some(i) = slot(field) else { return };
        let (typed, caret) = read_field(b, field);
        let old = self.page.slint_field_text(field);
        let (accepted, at) = fields::constrain(&old, &typed, caret, field_limit(field));
        self.page.slint_set_field(field, &accepted);
        self.local.borrow_mut().mirrors[i].typed(&typed, &accepted, at);
    }

    /// A press on `hit`.
    fn press(&self, hit: Hit) {
        self.page.slint_press(hit);
    }

    fn close_menu(&self, b: &ClipboardBridge<'_>) {
        if self.local.borrow_mut().menu.take().is_some() {
            push::close_menu(b);
            self.local.borrow_mut().last = None;
        }
    }

    /// The More button of card `id`: opens its menu, or closes the one that is open.
    fn more(&self, b: &ClipboardBridge<'_>, id: EntryId) {
        if self.local.borrow().menu.is_some() {
            self.close_menu(b);
            return;
        }
        let Some(menu) = self.page.slint_open_menu(id) else {
            return;
        };
        let items = menu.rows.iter().filter(|r| r.action.is_some()).count();
        let separators = menu.rows.len() - items;
        let (row_height, y) = layout::menu_geometry(items, separators);
        push::push_menu(b, &menu.rows, (menu.x, y, row_height));
        let mut local = self.local.borrow_mut();
        local.menu = Some(Menu {
            ids: menu.ids,
            actions: menu.rows.iter().map(|r| r.action).collect(),
        });
        local.last = None;
    }

    /// A row of the open menu was picked.
    fn pick(&self, b: &ClipboardBridge<'_>, row: i32) {
        let menu = self.local.borrow_mut().menu.take();
        push::close_menu(b);
        self.local.borrow_mut().last = None;
        let Some(menu) = menu else { return };
        let action = usize::try_from(row)
            .ok()
            .and_then(|i| menu.actions.get(i).copied().flatten());
        if let Some(action) = action {
            self.page.slint_menu_action(action, menu.ids);
        }
    }

    /// Escape: the menu first, then whatever the model closes.
    fn escape(&self, b: &ClipboardBridge<'_>) {
        if self.local.borrow().menu.is_some() {
            self.close_menu(b);
            return;
        }
        // shortcut: the notch is not collapsed by the last Escape; a page cannot ask the Slint host for that yet.
        let _ = self.page.slint_escape();
    }

    fn card_key(&self, b: &ClipboardBridge<'_>, code: i32) {
        if self.local.borrow().menu.is_some() {
            self.close_menu(b);
            return;
        }
        let key = match code {
            1 => Key::SelectAll,
            2 => Key::Copy,
            3 => Key::Delete,
            4 => Key::Left,
            5 => Key::Right,
            6 => Key::Home,
            7 => Key::End,
            _ => return,
        };
        self.page.slint_card_key(key);
    }

    fn delete_or_empty(&self) {
        let selected = self
            .local
            .borrow()
            .last
            .as_ref()
            .is_some_and(|v| v.has_selection);
        self.press(if selected {
            Hit::DeleteSelected
        } else {
            Hit::EmptyTray
        });
    }
}

/// Hands a Slint callback the shared state, the bridge and the frame request.
#[derive(Clone)]
struct Link {
    shared: Rc<Shared>,
    ui: slint::Weak<NotchWindow>,
    frames: FrameRequest,
}

impl Link {
    /// Runs `f` with the bridge, then asks for a tick to push what it changed.
    fn run(&self, f: impl FnOnce(&Shared, &ClipboardBridge<'_>)) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        self.shared.touch();
        f(&self.shared, &ui.global::<ClipboardBridge<'_>>());
        self.frames.request();
    }
}

/// The Clipboard page.
pub(crate) struct Clipboard {
    shared: Rc<Shared>,
    /// Drains the workers' replies while the page is hidden, so a large copy still asks to be approved.
    _poll: Timer,
}

impl Default for Clipboard {
    fn default() -> Self {
        let page = Rc::new(ClipboardPage::new());
#[cfg(windows)]
        listener::install(&page);
        let shared = Rc::new(Shared {
            page,
            local: RefCell::new(Local::default()),
        });
        let poll = Timer::default();
        let weak = Rc::downgrade(&shared);
        poll.start(TimerMode::Repeated, HIDDEN_POLL, move || {
            if let Some(shared) = weak.upgrade()
                && let Ok(local) = shared.local.try_borrow()
                && !local.shown
            {
                drop(local);
                shared.page.slint_poll();
                shared.take_keyboard();
            }
        });
        Self {
            shared,
            _poll: poll,
        }
    }
}

impl NotchPage for Clipboard {
    fn id(&self) -> &'static str {
        "secondary"
    }

    fn view(&self) -> NotchView {
        NotchView::Secondary
    }

    #[allow(
        clippy::too_many_lines,
        reason = "one line per bridge callback; splitting them would only add indirection"
    )]
    fn bind(&mut self, cx: &PageCx<'_>) {
        let link = Link {
            shared: Rc::clone(&self.shared),
            ui: cx.ui.as_weak(),
            frames: cx.frames.clone(),
        };
        let b = cx.ui.global::<ClipboardBridge<'_>>();
        sync_motion(&b);
        let (shared, ui) = (Rc::clone(&self.shared), cx.ui.as_weak());
        crate::clipboard_drop::set_chip_resolver(Some(Box::new(move |pt| {
            shared.chip_at(&ui.upgrade()?, pt)
        })));
        let l = link.clone();
        b.on_search_edited(move || l.run(|s, b| s.edited(b, Focus::Search)));
        let l = link.clone();
        b.on_label_edited(move || l.run(|s, b| s.edited(b, Focus::Label)));
        let l = link.clone();
        b.on_pin_edited(move || l.run(|s, b| s.edited(b, Focus::Pin)));
        let l = link.clone();
        b.on_reset_edited(move || l.run(|s, b| s.edited(b, Focus::Reset)));
        let l = link.clone();
        b.on_label_accepted(move || {
            l.run(|s, _| s.press(Hit::Button(Button::LabelSave)));
        });
        let l = link.clone();
        b.on_pin_accepted(move || {
            l.run(|s, _| s.press(Hit::Button(Button::Unlock)));
        });
        let l = link.clone();
        b.on_reset_accepted(move || {
            l.run(|s, _| s.press(Hit::Button(Button::ResetConfirm)));
        });
        let l = link.clone();
        b.on_focus_gained(move |k| {
            l.run(|s, _| s.page.slint_focus(layout::focus_from(k), true));
        });
        let l = link.clone();
        b.on_focus_lost(move |k| {
            l.run(|s, _| s.page.slint_focus(layout::focus_from(k), false));
        });
        let l = link.clone();
        b.on_escape(move || l.run(Shared::escape));
        let l = link.clone();
        b.on_card_key(move |code| l.run(|s, b| s.card_key(b, code)));
        let l = link.clone();
        b.on_clear_search(move || l.run(|s, _| s.press(Hit::ClearSearch)));
        let l = link.clone();
        b.on_add_label(move || l.run(|s, _| s.press(Hit::AddLabel)));
        let l = link.clone();
        b.on_select_all(move || l.run(|s, _| s.press(Hit::SelectAll)));
        let l = link.clone();
        b.on_delete_or_empty(move || l.run(|s, _| s.delete_or_empty()));
        let l = link.clone();
        b.on_chip_press(move |x, row_x, chip| l.run(|s, b| s.chip_press(b, x, row_x, chip)));
        let l = link.clone();
        b.on_chip_move(move |x, row_x, row_y| l.run(|s, b| s.chip_move(b, x, row_x, row_y)));
        let l = link.clone();
        let ui = cx.ui.as_weak();
        b.on_chip_release(move |i| {
            let mut background = None;
            l.run(|s, _| background = s.chip_release(i));
            if let (Some(x), Some(ui)) = (background, ui.upgrade()) {
                // The middle of the chip row (page y 88, 24 high), in window DIPs.
                let notch = ui.global::<NotchBridge<'_>>();
                let y = notch.get_notch_y() + 100.0;
                notch.invoke_pointer("down".into(), "left".into(), x, y);
                notch.invoke_pointer("up".into(), "left".into(), x, y);
            }
        });
        let l = link.clone();
        b.on_chips_width(move |w| l.run(|s, _| s.page.slint_chips_width(w)));
        let l = link.clone();
        b.on_chip_width(move |i, w| l.run(|s, _| s.chip_width(i, w)));
        let ui = cx.ui.as_weak();
        b.on_body_pointer(move |kind, button, x, y| {
            if let Some(ui) = ui.upgrade() {
                ui.global::<NotchBridge<'_>>().invoke_pointer(kind, button, x, y);
            }
        });
        let l = link.clone();
        b.on_wheel(move |area, steps| {
            l.run(|s, b| {
                s.close_menu(b);
                s.page.slint_wheel(area, steps);
            });
        });
        let l = link.clone();
        b.on_card_press(move |i| {
            l.run(|s, _| {
                let id = s.id_at(i);
                s.local.borrow_mut().pressed_card = id.map(|id| (i, id));
            });
        });
        let l = link.clone();
        b.on_card_click(move |i| {
            l.run(|s, _| {
                if let Some(id) = s.press_target(i) {
                    s.press(Hit::Card(id));
                }
            });
        });
        let l = link.clone();
        b.on_card_pin(move |i| {
            l.run(|s, _| {
                if let Some(id) = s.press_target(i) {
                    s.press(Hit::Pin(id));
                }
            });
        });
        let l = link.clone();
        b.on_card_more(move |i| {
            l.run(|s, b| {
                if let Some(id) = s.press_target(i) {
                    s.more(b, id);
                }
            });
        });
        let l = link.clone();
        b.on_card_drag(move |i| {
            l.run(|s, _| {
                if let Some(id) = s.press_target(i) {
                    s.page.slint_begin_drag_out(id);
                }
            });
        });
        let l = link.clone();
        b.on_group_toggled(move |i| {
            l.run(|s, _| {
                if let Ok(i) = usize::try_from(i) {
                    s.press(Hit::Group(i));
                }
            });
        });
        let l = link.clone();
        b.on_button(move |code| {
            l.run(|s, _| {
                if let Some(button) = layout::button_for(code) {
                    s.press(Hit::Button(button));
                }
            });
        });
        let l = link.clone();
        b.on_backdrop(move || l.run(|s, _| s.press(Hit::Backdrop)));
        let l = link.clone();
        b.on_menu_pick(move |row| l.run(|s, b| s.pick(b, row)));
        let l = link.clone();
        b.on_menu_dismiss(move || l.run(Shared::close_menu));
        b.on_details_extent(move |extent| {
            link.run(|s, _| s.page.slint_details_extent(extent));
        });
    }

    fn sync(&mut self, cx: &PageCx<'_>, now: Instant) -> Wake {
        let s = &self.shared;
        let b = cx.ui.global::<ClipboardBridge<'_>>();
        let scale = cx.ui.window().scale_factor();
        let (first, fixture) = {
            let mut local = s.local.borrow_mut();
            let first = !std::mem::replace(&mut local.static_pushed, true);
            let fixture = !std::mem::replace(&mut local.fixture_done, true);
            (first, fixture)
        };
        if first {
            push::push_static(&b);
        }
        if fixture && let Some(spec) = fixture::env_spec() {
            fixture::run(s, &b, scale, &spec);
        }
        s.tick(&b, scale, now)
    }

    fn wants_keys(&self) -> bool {
        let Ok(local) = self.shared.local.try_borrow() else {
            return false;
        };
        local.shown && (local.keys || self.shared.page.slint_typing())
    }

    fn shown(&mut self, cx: &PageCx<'_>, shown: bool) {
        self.shared.show(shown);
        if !shown {
            self.shared.take_keyboard();
            Shared::clear_bridge(&cx.ui.global::<ClipboardBridge<'_>>());
        }
    }
}
