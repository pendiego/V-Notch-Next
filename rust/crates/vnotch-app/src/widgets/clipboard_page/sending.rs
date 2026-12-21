//! Sending a tray entry to a LocalSend device: the devices come from the shared [`hub`], the "Send to" action of the
//! card menu hands it the prepared entry, and the transfer's progress shows in the status toast (and the folded pill,
//! which the hub feeds). A send outlives the tray closing.

use vnotch_core::clipboard::model::EntryId;

use super::{ClipboardPage, Toast, Tone};
use crate::clipboard_feed::{Job, Prepared};
use crate::i18n;
use crate::localsend::hub::{TransferState, hub};
use crate::localsend::{self, Item, Phone};

const FAILED: &str = "clipboard.sendFailed";

/// The page's LocalSend state.
#[derive(Default)]
pub(super) struct Sends {
    /// The hub generation the fields below were read at.
    seen: Option<u64>,
    /// The devices the card menu offers.
    pub(super) phones: Vec<Phone>,
    /// The device id and name a send waits to start for, while the store prepares the entry.
    pending: Option<(u64, String)>,
    /// Whether the hub's transfer is the one this page started.
    mine: bool,
}

impl Sends {
    /// Whether a send is being prepared or runs; its toast then stays up.
    pub(super) const fn busy(&self) -> bool {
        self.pending.is_some() || self.mine
    }
}

impl ClipboardPage {
    /// The tray opened: starts discovery (or announces again) when the applied setting is on, stops it when off.
    pub(super) fn sync_localsend(&self) {
        hub().wake(false);
        let snapshot = hub().snapshot();
        let mut st = self.state.borrow_mut();
        st.send.seen = Some(hub().generation());
        st.send.phones = snapshot.phones;
        if let Some(key) = snapshot.status.error_key() {
            st.show_toast(Toast::new(Tone::Warn, i18n::tr(key)));
        }
    }

    /// The devices heard and the transfer's progress since the last poll.
    pub(super) fn poll_localsend(&self) {
        let generation = hub().generation();
        let mut st = self.state.borrow_mut();
        if st.send.seen == Some(generation) {
            return;
        }
        st.send.seen = Some(generation);
        let snapshot = hub().snapshot();
        st.send.phones = snapshot.phones;
        if !st.send.mine {
            return;
        }
        let Some(transfer) = snapshot.transfer else {
            st.send.mine = false;
            return;
        };
        let alias = transfer.alias;
        let toast = match transfer.state {
            TransferState::Waiting => return,
            TransferState::Progress(pct) => {
                let text =
                    with_alias("clipboard.sendProgress", &alias).replace("{1}", &pct.to_string());
                st.show_toast(Toast::progress(text, pct));
                return;
            }
            TransferState::Done => Some(Toast::new(
                Tone::Done,
                with_alias("clipboard.sendDone", &alias),
            )),
            TransferState::Failed(key) => Some(Toast::new(tone_of(key), with_alias(key, &alias))),
            TransferState::PinNeeded { .. } => {
                // The PIN is typed on the LocalSend tab, which holds the send until it is answered.
                let text = with_alias("clipboard.sendPin", &alias);
                st.show_toast(Toast::new(tone_of("clipboard.sendPin"), text));
                st.send.mine = false;
                return;
            }
            TransferState::Cancelled => None,
        };
        if let Some(toast) = toast {
            st.show_toast(toast);
        }
        st.send.mine = false;
        hub().dismiss();
    }

    /// "Send to <device>": asks the store for the entry's files or text; the send starts in [`Self::start_send`].
    pub(super) fn send_to_phone(&self, id: EntryId, phone: u64) {
        let mut st = self.state.borrow_mut();
        let running = hub().snapshot().transfer.is_some_and(|t| !t.state.ended());
        if st.send.busy() || running {
            st.show_toast(Toast::new(Tone::Warn, i18n::tr("clipboard.sendInProgress")));
            return;
        }
        let Some(alias) = st
            .send
            .phones
            .iter()
            .find(|p| p.id == phone)
            .map(|p| p.alias.clone())
        else {
            st.show_toast(Toast::new(Tone::Failed, i18n::tr("clipboard.sendGone")));
            return;
        };
        st.show_toast(Toast::new(
            Tone::Waiting,
            with_alias("clipboard.sendWaiting", &alias),
        ));
        st.send.pending = Some((phone, alias));
        drop(st);
        self.feed.send(Job::PrepareSend(vec![id]));
    }

    /// The store prepared the entry: hands it to the hub, or reports why it cannot and releases the exports.
    pub(super) fn start_send(&self, prepared: Option<Prepared>) {
        let mut st = self.state.borrow_mut();
        let Some((phone, alias)) = st.send.pending.take() else {
            drop(st);
            if let Some(p) = prepared {
                self.feed.send(Job::Release(p.exports));
            }
            return;
        };
        let Some(p) = prepared else {
            st.show_toast(Toast::new(Tone::Failed, with_alias(FAILED, &alias)));
            return;
        };
        let items = localsend::items(&p.exports, p.payload.text.as_deref());
        let label = label_of(&items);
        let (jobs, exports) = (self.feed.job_sender(), p.exports);
        // The hub runs this once the transfer ends, or at once when it refuses the send.
        let release = Box::new(move || {
            let _ = jobs.send(Job::Release(exports));
        });
        match hub().send(phone, items, label, Some(release)) {
            Ok(()) => st.send.mine = true,
            Err(key) => st.show_toast(Toast::new(tone_of(key), with_alias(key, &alias))),
        }
    }
}

/// What the transfer carries, for the hub.
fn label_of(items: &[Item]) -> String {
    match items {
        [Item::File { name, .. }] => name.clone(),
        [Item::Text(_)] => "Text".to_owned(),
        many => format!("{} files", many.len()),
    }
}

/// A PIN request, a busy device or a send already running is a warning; a refusal or an error is a failure.
fn tone_of(key: &str) -> Tone {
    match key {
        "clipboard.sendPin" | "clipboard.sendBusy" | "clipboard.sendInProgress" => Tone::Warn,
        _ => Tone::Failed,
    }
}

fn with_alias(key: &str, alias: &str) -> String {
    i18n::tr(key).replace("{0}", alias)
}
