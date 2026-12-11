//! Sending a tray entry to a LocalSend device: discovery while the tray is open, the "Send to" action of the card
//! menu, and the send's progress in the status toast and the folded pill. A send outlives the tray closing.

use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use vnotch_core::clipboard::model::EntryId;

use super::{ClipboardPage, State, Toast, Tone};
use crate::clipboard_feed::{Job, Prepared};
use crate::i18n;
use crate::localsend::send::{self, Event};
use crate::localsend::{self, Discovery, Phone, SendPill, SendState};

/// Discovery is started, or announced again, at most this often.
const RETRY: Duration = Duration::from_secs(60);
const FAILED: &str = "clipboard.sendFailed";

/// The page's LocalSend state.
#[derive(Default)]
pub(super) struct Sends {
    /// Discovery, while the applied setting is on and the tray was opened.
    discovery: Option<Discovery>,
    tried: Option<Instant>,
    /// The devices the card menu offers.
    pub(super) phones: Vec<Phone>,
    /// The device a send waits to start for, while the store prepares the entry.
    target: Option<Phone>,
    active: Option<Sending>,
}

impl Sends {
    /// Whether a send is being prepared or runs; its toast then stays up.
    pub(super) const fn busy(&self) -> bool {
        self.active.is_some() || self.target.is_some()
    }

    fn stop_discovery(&mut self) {
        self.discovery = None;
        self.phones.clear();
    }

    /// The devices heard; turning the setting off (even before Apply) stops listening at once.
    fn refresh(&mut self) {
        if self.discovery.is_some() && !crate::settings_ui::live::current().clipboard_localsend {
            self.stop_discovery();
        }
        if let Some(phones) = self.discovery.as_ref().map(Discovery::phones) {
            self.phones = phones;
        }
    }
}

/// A send under way.
struct Sending {
    rx: Receiver<Event>,
    alias: String,
    /// Files materialized for it, released when it ends.
    exports: Vec<String>,
}

impl ClipboardPage {
    /// The tray opened: starts discovery (or announces again) when the applied setting is on, stops it when off.
    pub(super) fn sync_localsend(&self) {
        // The applied value: a draft toggle must not start network discovery before Apply.
        let on = crate::settings_ui::live::baseline().clipboard_localsend;
        let mut st = self.state.borrow_mut();
        if !on {
            st.send.stop_discovery();
            return;
        }
        if st.send.tried.is_some_and(|at| at.elapsed() < RETRY) {
            return;
        }
        st.send.tried = Some(Instant::now());
        if st.send.discovery.is_none() {
            match Discovery::start() {
                Ok(discovery) => st.send.discovery = Some(discovery),
                Err(key) => {
                    st.show_toast(Toast::new(Tone::Warn, i18n::tr(key)));
                    return;
                }
            }
        }
        if let Some(discovery) = &st.send.discovery {
            discovery.announce();
        }
    }

    /// The devices heard and the send's events since the last poll.
    pub(super) fn poll_localsend(&self) {
        let mut st = self.state.borrow_mut();
        st.send.refresh();
        let Some(sending) = &st.send.active else {
            return;
        };
        let (progress, end) = drain(&sending.rx);
        let alias = sending.alias.clone();
        let Some(end) = end else {
            if let Some(pct) = progress {
                let text =
                    with_alias("clipboard.sendProgress", &alias).replace("{1}", &pct.to_string());
                st.show_toast(Toast::progress(text, pct));
                publish(&alias, SendState::Progress(pct));
            }
            return;
        };
        let (toast, state) = match end {
            Ok(()) => (
                Toast::new(Tone::Done, with_alias("clipboard.sendDone", &alias)),
                SendState::Done,
            ),
            Err(key) => (
                Toast::new(tone_of(key), with_alias(key, &alias)),
                SendState::Failed,
            ),
        };
        st.show_toast(toast);
        publish(&alias, state);
        let exports = st.send.active.take().map_or_else(Vec::new, |s| s.exports);
        drop(st);
        self.feed.send(Job::Release(exports));
    }

    /// "Send to <device>": asks the store for the entry's files or text; the send starts in [`Self::start_send`].
    pub(super) fn send_to_phone(&self, id: EntryId, phone: u64) {
        let mut st = self.state.borrow_mut();
        if st.send.busy() {
            st.show_toast(Toast::new(Tone::Warn, i18n::tr("clipboard.sendInProgress")));
            return;
        }
        let Some(target) = st.send.phones.iter().find(|p| p.id == phone).cloned() else {
            st.show_toast(Toast::new(Tone::Failed, i18n::tr("clipboard.sendGone")));
            return;
        };
        let text = with_alias("clipboard.sendWaiting", &target.alias);
        st.show_toast(Toast::new(Tone::Waiting, text));
        publish(&target.alias, SendState::Waiting);
        st.send.target = Some(target);
        drop(st);
        self.feed.send(Job::PrepareSend(vec![id]));
    }

    /// The store prepared the entry: starts the send, or reports why it cannot and releases the exports.
    pub(super) fn start_send(&self, prepared: Option<Prepared>) {
        let mut st = self.state.borrow_mut();
        let target = st.send.target.take();
        let me = st.send.discovery.as_ref().map(Discovery::me);
        let (target, prepared) = match (target, prepared, me) {
            (Some(target), Some(p), Some(me)) => {
                let items = localsend::items(&p.exports, p.payload.text.as_deref());
                if !items.is_empty() {
                    let alias = target.alias.clone();
                    st.send.active = Some(Sending {
                        rx: send::spawn(target, items, me),
                        alias,
                        exports: p.exports,
                    });
                    return;
                }
                (Some(target), Some(p))
            }
            (target, prepared, _) => (target, prepared),
        };
        if let Some(target) = target {
            send_failed(&mut st, &target.alias);
        }
        drop(st);
        if let Some(p) = prepared {
            self.feed.send(Job::Release(p.exports));
        }
    }
}

fn send_failed(st: &mut State, alias: &str) {
    st.show_toast(Toast::new(Tone::Failed, with_alias(FAILED, alias)));
    publish(alias, SendState::Failed);
}

/// The last progress and how the send ended, from the events waiting on `rx`.
fn drain(rx: &Receiver<Event>) -> (Option<u8>, Option<Result<(), &'static str>>) {
    let mut progress = None;
    loop {
        match rx.try_recv() {
            Ok(Event::Progress(pct)) => progress = Some(pct),
            Ok(Event::Done) => return (progress, Some(Ok(()))),
            Ok(Event::Failed(key)) => return (progress, Some(Err(key))),
            Err(TryRecvError::Empty) => return (progress, None),
            Err(TryRecvError::Disconnected) => return (progress, Some(Err(FAILED))),
        }
    }
}

/// A PIN request or a busy device is a warning; a refusal or an error is a failure.
fn tone_of(key: &str) -> Tone {
    match key {
        "clipboard.sendPin" | "clipboard.sendBusy" => Tone::Warn,
        _ => Tone::Failed,
    }
}

fn with_alias(key: &str, alias: &str) -> String {
    i18n::tr(key).replace("{0}", alias)
}

/// Shows the send on the folded pill.
fn publish(alias: &str, state: SendState) {
    localsend::set_pill(Some(SendPill {
        alias: alias.to_owned(),
        state,
    }));
}
