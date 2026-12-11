//! What presses on the page do: header buttons, chips, cards and their menu, dialogs, panels, the
//! Private lock and approvals.

#[cfg(not(windows))]
use crate::widgets::canvas::shim::Result;
use std::time::Instant;

use vnotch_core::clipboard::model::{
    ClipboardCapture, ClipboardLabel, ClipboardUnlockResult, ClipboardUnlockStatus, EntryId,
};
#[cfg(windows)]
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, GetKeyState};

use super::super::input::KeyboardRequest;
use super::field::Field;
use super::layout::{self, Button, Hit, MenuAction};
use super::selection::Mods;
use super::{ClipboardPage, Dialog, Focus, Panel, State};
use crate::clipboard_bitmaps::Bgra;
use crate::clipboard_drop::{self, DropPayload};
use crate::clipboard_feed::naming::DEFAULT_GROUPS;
use crate::clipboard_feed::{Job, LabelFailure, Prepared};
use crate::qr_encode;
use crate::{i18n, log, settings_ui};

#[cfg(windows)]
const VK_SHIFT: i32 = 0x10;
#[cfg(windows)]
const VK_CONTROL: i32 = 0x11;
#[cfg(windows)]
const VK_MENU: i32 = 0x12;
#[cfg(windows)]
const VK_LBUTTON: i32 = 0x01;
/// Width of the card menu (`MinWidth="220"`).
pub const MENU_WIDTH: f32 = 220.0;

#[cfg(windows)]
/// Modifier keys held right now.
pub fn modifiers() -> Mods {
    // SAFETY: plain query with no pointers; the high bit is set while the key is down.
    let down = |vk: i32| unsafe { GetKeyState(vk) } < 0;
    let (control, shift, alt) = (down(VK_CONTROL), down(VK_SHIFT), down(VK_MENU));
    Mods {
        control,
        shift,
        any: control || shift || alt,
    }
}

/// The Slint notch reports no modifier keys, so a click off Windows is always plain.
#[cfg(not(windows))]
pub fn modifiers() -> Mods {
    Mods::default()
}

/// Whether the left button is held right now.
#[cfg(windows)]
fn left_button_held() -> bool {
    // SAFETY: plain query with no pointers.
    unsafe { GetAsyncKeyState(VK_LBUTTON) < 0 }
}

/// The Slint notch reports no button state and starts no OLE drag, so no drag is ever held.
#[cfg(not(windows))]
fn left_button_held() -> bool {
    false
}

/// The digits of a valid six-digit PIN (`IsSixDigitPin`).
fn is_six_digits(pin: &[u8]) -> bool {
    pin.len() == 6 && pin.iter().all(u8::is_ascii_digit)
}

impl ClipboardPage {
    /// Handles a press at `(x, y)` DIPs from the notch's top-left; returns whether the page used it.
    pub fn click(&self, x: f32, y: f32) -> bool {
        if self.menu_popup.borrow().is_open() {
            self.menu_popup.borrow().close();
            return true;
        }
        let hit = self.hit_at(x, y);
        let editing = self.state.borrow().focus;
        if editing == Focus::Search && hit != Some(Hit::Search) {
            self.state.borrow_mut().focus = Focus::None;
        }
        if let Some(hit) = hit {
            self.act(hit);
        }
        hit.is_some() || covers(x, y)
    }

    pub(super) fn act(&self, hit: Hit) {
        match hit {
            Hit::Search => self.focus(Focus::Search),
            Hit::ClearSearch => {
                let mut st = self.state.borrow_mut();
                st.query.clear();
                st.search_due = Some(Instant::now());
                drop(st);
                self.focus(Focus::Search);
            }
            Hit::AddLabel => self.open_label_editor(),
            Hit::SelectAll => self.select_all(),
            Hit::DeleteSelected => self.delete_selection(),
            Hit::EmptyTray => self.feed.send(Job::EmptyTrayIds),
            Hit::Settings => {
                settings_ui::open();
                self.collapse.set(true);
            }
            Hit::Chip(index) => self.select_chip_at(index),
            Hit::Card(id) => self.click_card(id),
            Hit::Pin(id) => self.toggle_pin(id),
            #[cfg(windows)]
            Hit::More(id) => self.toggle_menu(id),
            // The Slint notch opens card menus through `slint_open_menu`; `More` is never pressed there.
            #[cfg(not(windows))]
            Hit::More(_) => {}
            Hit::Group(index) => self.toggle_group(index),
            Hit::Button(button) => self.press_button(button),
            Hit::Backdrop => self.dismiss_dialog(),
            Hit::Menu(_) | Hit::Panel => {}
        }
    }

    fn press_button(&self, button: Button) {
        match button {
            Button::ConfirmCancel => self.state.borrow_mut().dialog = None,
            Button::ConfirmYes => self.confirm_yes(),
            Button::LabelField => self.focus(Focus::Label),
            Button::LabelCancel => self.close_label_editor(),
            Button::LabelSave => self.save_label(),
            Button::DetailReveal => self.toggle_detail_reveal(),
            Button::DetailCopy => self.copy_detail(),
            Button::DetailClose => self.state.borrow_mut().panel = None,
            Button::Approve => self.approve(),
            Button::Skip => {
                self.state.borrow_mut().approvals.pop_front();
            }
            Button::PinBox => self.focus(Focus::Pin),
            Button::Unlock => self.submit_pin(),
            Button::PinBack => self.pin_back(),
            Button::ForgotPin => self.forgot_pin(),
            Button::ResetBox => self.focus(Focus::Reset),
            Button::ResetConfirm => self.reset_personal(),
        }
    }

    /// Gives typed characters to `focus` and asks the notch for the keyboard.
    pub(super) fn focus(&self, focus: Focus) {
        self.state.borrow_mut().focus = focus;
        self.keyboard.set(Some(KeyboardRequest::Acquire));
    }

    /// Selects every card; with more matches than loaded, every match is loaded first
    /// (`SelectAllTrayItems`).
    pub(super) fn select_all(&self) {
        let mut st = self.state.borrow_mut();
        if st.dialog.is_some()
            || st.panel.is_some()
            || st.is_personal_locked(self.feed.is_unlocked())
        {
            return;
        }
        let ids = st.card_ids();
        st.sel.select_all(&ids);
        if st.has_more || st.awaiting.is_some() {
            st.select_all_pending = true;
            st.synced = None;
        }
        drop(st);
        self.keyboard.set(Some(KeyboardRequest::Acquire));
    }

    fn selected(&self) -> Vec<EntryId> {
        let st = self.state.borrow();
        st.sel.ordered(&st.card_ids())
    }

    pub(super) fn delete_selection(&self) {
        let ids = self.selected();
        self.confirm_delete(ids, false);
    }

    /// Opens the delete confirmation for `ids` (`ConfirmDeletionAsync`).
    pub(super) fn confirm_delete(&self, ids: Vec<EntryId>, empty_tray: bool) {
        let mut st = self.state.borrow_mut();
        if ids.is_empty() || st.dialog.is_some() {
            return;
        }
        st.dialog = Some(Dialog::Delete { ids, empty_tray });
    }

    fn confirm_yes(&self) {
        let dialog = self.state.borrow_mut().dialog.take();
        if let Some(Dialog::Delete { ids, .. }) = dialog {
            self.feed.send(Job::Delete(ids));
        }
    }

    /// Escape or a press on the dim backdrop closes the dialog without acting.
    pub(super) fn dismiss_dialog(&self) {
        let label = matches!(self.state.borrow().dialog, Some(Dialog::Label { .. }));
        if label {
            self.close_label_editor();
        } else {
            self.state.borrow_mut().dialog = None;
        }
    }

    pub(super) fn select_chip_at(&self, index: usize) {
        let key = self.state.borrow().chips.get(index).map(|c| c.key.clone());
        if let Some(key) = key {
            self.select_category(&key);
        }
    }

    /// Shows `category` (`SelectCategory`); leaving Private locks it.
    pub(super) fn select_category(&self, category: &str) {
        let mut st = self.state.borrow_mut();
        if st.category == category {
            return;
        }
        let leaving_personal = st.category == "Personal";
        if category != "Personal" {
            st.lock.move_to_personal = None;
            st.personal_drops.clear();
        }
        st.dialog = None;
        st.panel = None;
        st.sel.clear();
        category.clone_into(&mut st.category);
        st.cards.clear();
        st.card_scroll.jump(0.0);
        st.synced = None;
        st.lock.pin.clear();
        st.lock.hint = None;
        if let Some(mut first) = st.lock.first.take() {
            first.fill(0);
        }
        let locked = st.is_personal_locked(self.feed.is_unlocked());
        drop(st);
        self.publish_category(category);
        if leaving_personal && self.feed.is_unlocked() {
            self.feed.lock_personal(false);
            self.hide_private_content();
        }
        if locked {
            self.focus(Focus::Pin);
        }
    }

    /// A click on a card (`Card_Down`/`Card_Up`): selects with the modifier rules and copies a
    /// plain single click.
    fn click_card(&self, id: EntryId) {
        let mods = modifiers();
        let (copy, reveal_first) = {
            let mut st = self.state.borrow_mut();
            let sensitive_hidden = st
                .card(id)
                .is_some_and(|c| c.entry.is_sensitive && !st.revealed.contains_key(&id));
            let copy = !mods.any && st.sel.len() <= 1;
            let ids = st.card_ids();
            st.sel.click(&ids, id, mods);
            (copy && !st.sel.modified(), !mods.any && sensitive_hidden)
        };
        self.keyboard.set(Some(KeyboardRequest::Acquire));
        if reveal_first {
            self.toggle_reveal(id);
        }
        if copy {
            self.copy_ids(vec![id]);
        }
    }

    /// Copies `ids` in card order (`CopySelectionAsync`).
    pub(super) fn copy_ids(&self, ids: Vec<EntryId>) {
        if !ids.is_empty() {
            self.feed.send(Job::Copy(ids));
        }
    }

    fn toggle_pin(&self, id: EntryId) {
        let pinned = self
            .state
            .borrow()
            .card(id)
            .is_some_and(|c| c.entry.is_pinned);
        self.feed.send(Job::Pin(vec![id], !pinned));
    }

    #[cfg(windows)]
    /// Opens or closes the popup menu of card `id`; it acts on the selection when the card is part
    /// of it (`PopulateCardMenu`).
    fn toggle_menu(&self, id: EntryId) {
        if self.menu_popup.borrow().is_open() {
            self.menu_popup.borrow().close();
            return;
        }
        let (ids, rows, local_pos) = {
            let mut st = self.state.borrow_mut();
            if !st.sel.contains(id) {
                st.sel.set_single(id);
            }
            let ids = st.sel.ordered(&st.card_ids());
            let Some(index) = st.cards.iter().position(|c| c.entry.id == id) else {
                return;
            };
            let card_left = layout::card_left(index, st.card_scroll.pos);
            let right = card_left + layout::CARD_WIDTH + 6.0;
            let left = if right + MENU_WIDTH <= layout::PAGE_WIDTH - 4.0 {
                right
            } else {
                card_left - MENU_WIDTH - 6.0
            };
            let rows = super::menu::build_rows(&st, &ids);
            (ids, rows, (left.max(4.0), layout::CARD_TOP))
        };
        let origin = self.screen_origin.get();
        let screen_dip = (origin.0 + local_pos.0, origin.1 + local_pos.1);
        self.menu_popup.borrow_mut().open(screen_dip, ids, rows);
    }

    pub(super) fn menu_action(&self, action: MenuAction, ids: Vec<EntryId>) {
        let Some(&first) = ids.first() else {
            return;
        };
        if ids.len() > 1 {
            return self.multi_action(action, ids);
        }
        match action {
            MenuAction::Copy => self.copy_ids(ids),
            MenuAction::PlainPaste => self.feed.send(Job::CopyPlain(ids)),
            MenuAction::Qr => self.show_qr(first),
            MenuAction::Pin => self.toggle_pin(first),
            MenuAction::Details => self.show_details(first),
            MenuAction::Reveal => self.toggle_reveal(first),
            MenuAction::Groups => self.show_groups(first),
            MenuAction::Personal => self.move_personal(first),
            MenuAction::Archive => {
                let archived = self
                    .state
                    .borrow()
                    .card(first)
                    .is_some_and(|c| c.entry.is_archived);
                self.feed.send(Job::Archive(ids, !archived));
            }
            MenuAction::Delete => self.confirm_delete(ids, false),
            MenuAction::SendToPhone(phone) => self.send_to_phone(first, phone),
        }
    }

    fn multi_action(&self, action: MenuAction, ids: Vec<EntryId>) {
        match action {
            MenuAction::Copy => self.copy_ids(ids),
            MenuAction::Pin => self.feed.send(Job::Pin(ids, true)),
            MenuAction::Archive => self.feed.send(Job::Archive(ids, true)),
            MenuAction::Delete => self.confirm_delete(ids, false),
            _ => {}
        }
    }

    /// Shows or hides the real text of a sensitive card (`RevealAsync`/`Hide`).
    fn toggle_reveal(&self, id: EntryId) {
        let removed = self.state.borrow_mut().revealed.remove(&id).is_some();
        if removed {
            self.dust.borrow_mut().start_reform(id, self.now_ms.get());
            self.dirty.set(true);
        } else {
            self.feed.send(Job::Reveal(id));
        }
    }

    fn move_personal(&self, id: EntryId) {
        let personal = self
            .state
            .borrow()
            .card(id)
            .is_some_and(|c| c.entry.is_personal);
        if personal {
            self.feed.send(Job::MovePersonal(id, false));
        } else if self.feed.is_unlocked() {
            self.feed.send(Job::MovePersonal(id, true));
        } else {
            self.select_category("Personal");
            self.state.borrow_mut().lock.move_to_personal = Some(id);
        }
    }

    /// Opens the details panel of `id` (`ShowDetailsAsync`).
    fn show_details(&self, id: EntryId) {
        self.open_details(id, false);
    }

    /// Opens the QR code of `id`; its text is encoded once the details arrive.
    fn show_qr(&self, id: EntryId) {
        self.open_details(id, true);
    }

    fn open_details(&self, id: EntryId, qr: bool) {
        let mut st = self.state.borrow_mut();
        let sensitive = st.card(id).is_some_and(|c| c.entry.is_sensitive);
        let revealed = st.revealed.contains_key(&id);
        st.ticket += 1;
        let ticket = st.ticket;
        st.panel = Some(Panel::Details {
            id,
            ticket,
            text: String::new(),
            image: None,
            #[cfg(windows)]
            bitmap: None,
            sensitive,
            scroll: 0.0,
            qr,
        });
        drop(st);
        self.feed.send(Job::Details {
            ticket,
            id,
            revealed,
        });
    }

    pub(super) fn apply_details(&self, ticket: u64, body: String, picture: Option<Bgra>) {
        let mut st = self.state.borrow_mut();
        if let Some(Panel::Details {
            ticket: wanted,
            text,
            image,
            qr,
            ..
        }) = st.panel.as_mut()
            && *wanted == ticket
        {
            if *qr {
                if let Some(matrix) = qr_encode::encode(&body) {
                    text.clear();
                    *image = Some(qr_encode::to_bgra(&matrix));
                } else {
                    *text = i18n::tr("clipboard.qrTooLarge");
                    *image = None;
                }
            } else {
                *text = body;
                *image = picture;
            }
        }
    }

    fn toggle_detail_reveal(&self) {
        let Some(Panel::Details { id, .. }) = self.state.borrow().panel else {
            return;
        };
        let revealed = !self.state.borrow().revealed.contains_key(&id);
        self.toggle_reveal(id);
        let mut st = self.state.borrow_mut();
        st.ticket += 1;
        let ticket = st.ticket;
        if let Some(Panel::Details { ticket: t, .. }) = st.panel.as_mut() {
            *t = ticket;
        }
        drop(st);
        self.feed.send(Job::Details {
            ticket,
            id,
            revealed,
        });
    }

    fn copy_detail(&self) {
        if let Some(Panel::Details { id, .. }) = self.state.borrow().panel {
            self.copy_ids(vec![id]);
        }
    }

    /// Opens the category choices of `id` (`ShowGroupChoicesAsync`).
    fn show_groups(&self, id: EntryId) {
        let mut st = self.state.borrow_mut();
        let Some(selected) = st.card(id).map(|c| c.entry.groups.clone()) else {
            return;
        };
        st.panel = Some(Panel::Groups { id, selected });
    }

    /// Group ids in the order the panel lists them: default groups, then custom labels.
    pub(super) fn group_ids(st: &State) -> Vec<String> {
        DEFAULT_GROUPS
            .iter()
            .map(|g| (*g).to_owned())
            .chain(st.labels.iter().map(|l| l.id.clone()))
            .collect()
    }

    fn toggle_group(&self, index: usize) {
        let mut st = self.state.borrow_mut();
        let ids = Self::group_ids(&st);
        let Some(Panel::Groups { id, selected }) = st.panel.as_mut() else {
            return;
        };
        let Some(group) = ids.get(index) else {
            return;
        };
        if let Some(at) = selected.iter().position(|g| g.eq_ignore_ascii_case(group)) {
            selected.remove(at);
        } else {
            selected.push(group.clone());
        }
        let job = Job::Groups(*id, selected.clone());
        drop(st);
        self.feed.send(job);
    }

    fn open_label_editor(&self) {
        let mut st = self.state.borrow_mut();
        st.dialog = Some(Dialog::Label {
            name: Field::new(crate::clipboard_feed::naming::MAX_LABEL_CHARS),
            error: None,
            busy: false,
        });
        drop(st);
        self.focus(Focus::Label);
    }

    pub(super) fn close_label_editor(&self) {
        let mut st = self.state.borrow_mut();
        if matches!(st.dialog, Some(Dialog::Label { .. })) {
            st.dialog = None;
        }
        if st.focus == Focus::Label {
            st.focus = Focus::None;
        }
    }

    pub(super) fn save_label(&self) {
        let mut st = self.state.borrow_mut();
        let Some(Dialog::Label { name, busy, .. }) = st.dialog.as_mut() else {
            return;
        };
        if *busy {
            return;
        }
        *busy = true;
        let job = Job::CreateLabel(name.text().to_owned());
        drop(st);
        self.feed.send(job);
    }

    pub(super) fn apply_label(&self, result: Result<ClipboardLabel, LabelFailure>) {
        let mut st = self.state.borrow_mut();
        let Some(Dialog::Label { error, busy, .. }) = st.dialog.as_mut() else {
            return;
        };
        *busy = false;
        match result {
            Ok(label) => {
                drop(st);
                self.close_label_editor();
                self.select_category(&label.id);
                let mut st = self.state.borrow_mut();
                let end = st.chip_scroll.max.max(st.chips_width);
                st.chip_scroll.jump(end);
            }
            Err(LabelFailure::Invalid) => *error = Some("clipboard.invalidLabel"),
            Err(LabelFailure::Failed) => *error = Some("clipboard.error"),
        }
    }

    /// Unlocks Private or walks the two PIN steps of creating it (`UnlockPersonalAsync`).
    pub(super) fn submit_pin(&self) {
        let create = !self.feed.has_passcode();
        let mut st = self.state.borrow_mut();
        if st.lock.busy {
            return;
        }
        let mut pin = st.lock.pin.take_bytes();
        if !is_six_digits(&pin) {
            pin.fill(0);
            st.lock.hint = Some(i18n::tr("clipboard.sixDigits"));
            return;
        }
        if create && st.lock.first.is_none() {
            st.lock.first = Some(pin);
            st.lock.hint = None;
            return;
        }
        if create && st.lock.first.as_deref() != Some(pin.as_slice()) {
            pin.fill(0);
            st.lock.hint = Some(i18n::tr("clipboard.confirmRetry"));
            return;
        }
        if let Some(mut first) = st.lock.first.take() {
            first.fill(0);
        }
        st.lock.busy = true;
        drop(st);
        self.feed.send(Job::Unlock(pin, create));
    }

    fn pin_back(&self) {
        let mut st = self.state.borrow_mut();
        if let Some(mut first) = st.lock.first.take() {
            first.fill(0);
        }
        st.lock.pin.clear();
        st.lock.hint = None;
        drop(st);
        self.focus(Focus::Pin);
    }

    pub(super) fn apply_unlock(&self, result: Option<ClipboardUnlockResult>) {
        let mut st = self.state.borrow_mut();
        st.lock.busy = false;
        let Some(result) = result else {
            st.lock.hint = Some(i18n::tr("clipboard.error"));
            return;
        };
        if !result.succeeded() {
            st.lock.hint = Some(unlock_failure(result));
            return;
        }
        if !st.visible || st.category != "Personal" {
            drop(st);
            self.feed.lock_personal(false);
            return;
        }
        st.lock.hint = None;
        st.focus = Focus::None;
        st.synced = None;
        let moved = st.lock.move_to_personal.take();
        let drops = std::mem::take(&mut st.personal_drops);
        drop(st);
        if let Some(id) = moved {
            self.feed.send(Job::MovePersonal(id, true));
        }
        for payload in drops {
            self.feed.send(Job::ImportDrop {
                payload: Box::new(payload),
                category: Some("Personal".to_owned()),
            });
        }
    }

    fn forgot_pin(&self) {
        self.state.borrow_mut().panel = Some(Panel::Reset {
            confirm: Field::new(6),
            busy: false,
        });
        self.focus(Focus::Reset);
    }

    /// Deletes Private and its PIN once DELETE was typed (`ResetPersonalAsync`).
    pub(super) fn reset_personal(&self) {
        let mut st = self.state.borrow_mut();
        let Some(Panel::Reset { confirm, busy }) = st.panel.as_mut() else {
            return;
        };
        if *busy || confirm.text().trim() != "DELETE" {
            return;
        }
        *busy = true;
        st.panel = None;
        st.focus = Focus::Pin;
        drop(st);
        self.hide_private_content();
        self.feed.lock_personal(true);
        log::info("CLIPBOARD", "Private reset");
    }

    /// Queues a capture over the size threshold for approval (`RequestApproval`).
    pub(super) fn request_approval(&self, capture: Box<ClipboardCapture>, size: i64) {
        let mut st = self.state.borrow_mut();
        if st.has_pending_room(super::capture_bytes(&capture)) {
            st.approvals.push_back((capture, size));
        } else {
            st.show_status(i18n::tr("clipboard.approvalQueueFull"));
        }
    }

    fn approve(&self) {
        let pending = self.state.borrow_mut().approvals.pop_front();
        if let Some((capture, _)) = pending {
            self.feed.send(Job::Import(capture, true));
        }
    }

    /// Keeps a drop into locked Private until it is unlocked (`TryQueueBrowserDrop`).
    pub(super) fn queue_personal_drop(&self, payload: DropPayload) {
        let mut st = self.state.borrow_mut();
        if st.has_pending_room(payload.estimated_bytes()) {
            st.personal_drops.push(payload);
        } else {
            st.show_status(i18n::tr("clipboard.approvalQueueFull"));
        }
    }

    /// Asks the store for the drag data of card `id` (and the rest of its selection).
    pub(super) fn begin_drag_out(&self, id: EntryId) {
        let ids = {
            let mut st = self.state.borrow_mut();
            if !st.sel.contains(id) {
                st.sel.set_single(id);
            }
            st.sel.ordered(&st.card_ids())
        };
        self.feed
            .drop_state()
            .dragging_out
            .store(true, std::sync::atomic::Ordering::Release);
        self.feed.send(Job::Drag(ids));
    }

    /// Runs the OLE drag of prepared data while the button is still held, then releases its exports
    /// (`DragManyAsync`).
    pub(super) fn run_drag(&self, prepared: Prepared) {
        let held = left_button_held();
        if held
            && (!prepared.personal || self.feed.is_unlocked())
            && let Err(e) = clipboard_drop::drag_out(&prepared.payload)
        {
            log::error("CLIPBOARD", &format!("drag failed: {e}"));
        }
        self.feed
            .drop_state()
            .dragging_out
            .store(false, std::sync::atomic::Ordering::Release);
        self.feed.release(prepared.exports);
    }
}

/// The lock hint for a refused PIN (`clipboard.wrongPin` or the retry countdown).
fn unlock_failure(result: ClipboardUnlockResult) -> String {
    if result.status != ClipboardUnlockStatus::RateLimited {
        return i18n::tr("clipboard.wrongPin");
    }
    let remaining = (result.retry_after_utc.0 - crate::ticks::now_ticks()).max(0);
    let seconds = (remaining + 9_999_999) / 10_000_000;
    i18n::tr("clipboard.pinRetryAfter").replace("{0}", &seconds.max(1).to_string())
}

/// Whether a press at `(x, y)` lands on the page's own surface, so it must not collapse the notch.
fn covers(x: f32, y: f32) -> bool {
    ((layout::NAV_STRIP_RIGHT..layout::PAGE_WIDTH).contains(&x)
        && y <= layout::CHIP_TOP + layout::CHIP_HEIGHT)
        || layout::inside(layout::ZONE, x, y)
}
