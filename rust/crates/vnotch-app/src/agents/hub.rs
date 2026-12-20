//! The state shared by the server threads and the UI thread: the board of sessions and the requests waiting for an
//! answer. Every access takes one short lock; no lock is held while waiting for a socket or the user.

use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Mutex, MutexGuard, PoisonError};

use vnotch_core::agents::ask::{AskRequest, Decision};
use vnotch_core::agents::board::{Board, Status};
use vnotch_core::agents::hook::{Agent, Envelope};
use vnotch_core::agents::presence::HookSummary;

struct Pending {
    request: AskRequest,
    reply: SyncSender<Decision>,
}

struct Hub {
    board: Board,
    asks: Vec<Pending>,
    next_id: u64,
    changed: bool,
    /// The glance as last reported by [`take_changed`].
    seen: (Status, usize),
}

static HUB: Mutex<Hub> = Mutex::new(Hub {
    board: Board::new(),
    asks: Vec::new(),
    next_id: 0,
    changed: false,
    seen: (Status::Idle, 0),
});

fn lock() -> MutexGuard<'static, Hub> {
    HUB.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Applies a status event from a hook.
pub fn apply_event(env: &Envelope, now_ms: i64) {
    let mut hub = lock();
    close_session_asks(&mut hub, env.agent, &env.session_id);
    hub.board.apply(env, now_ms);
    hub.changed = true;
}

/// Registers a request that waits for an answer. Returns its id and the receiver of the decision.
pub fn open_ask(env: Envelope, now_ms: i64) -> (u64, Receiver<Decision>) {
    let (reply, rx) = sync_channel(1);
    let mut hub = lock();
    hub.next_id += 1;
    let id = hub.next_id;
    let request = AskRequest::from_envelope(id, env);
    close_session_asks(&mut hub, request.agent, &request.session_id);
    hub.board.ask_opened(&request, now_ms);
    hub.asks.push(Pending { request, reply });
    hub.changed = true;
    (id, rx)
}

/// Hands `Fallback` to every request still waiting in `session_id`: a later event or a newer ask means the old card
/// is stale (the user answered the terminal dialog, pressed Esc or quit).
fn close_session_asks(hub: &mut Hub, agent: Agent, session_id: &str) {
    let mut i = 0;
    while i < hub.asks.len() {
        if hub.asks[i].request.agent == agent && hub.asks[i].request.session_id == session_id {
            let pending = hub.asks.remove(i);
            hub.board
                .ask_closed(pending.request.agent, &pending.request.session_id);
            let _ = pending.reply.try_send(Decision::Fallback);
        } else {
            i += 1;
        }
    }
}

/// Drops a request that timed out without an answer.
pub fn close_ask(id: u64) {
    let mut hub = lock();
    if let Some(pending) = take_pending(&mut hub, id) {
        hub.board
            .ask_closed(pending.request.agent, &pending.request.session_id);
        hub.changed = true;
    }
}

/// Answers a request: removes it and hands the decision to the waiting hook. Returns whether it was still waiting.
pub fn answer(id: u64, decision: Decision) -> bool {
    let mut hub = lock();
    let Some(pending) = take_pending(&mut hub, id) else {
        return false;
    };
    hub.board
        .ask_closed(pending.request.agent, &pending.request.session_id);
    hub.changed = true;
    drop(hub);
    pending.reply.try_send(decision).is_ok()
}

fn take_pending(hub: &mut Hub, id: u64) -> Option<Pending> {
    let at = hub.asks.iter().position(|p| p.request.id == id)?;
    Some(hub.asks.remove(at))
}

/// The request that is shown first: the oldest one still waiting.
#[must_use]
pub fn front() -> Option<AskRequest> {
    lock().asks.first().map(|p| p.request.clone())
}

/// The most urgent status of all sessions, and how many sessions are not idle.
#[must_use]
pub fn glance(now_ms: i64) -> (Status, usize) {
    let hub = lock();
    (hub.board.status(now_ms), hub.board.active(now_ms))
}

/// What the board knows about `agent`'s sessions; `now_ms` is the board clock.
#[must_use]
pub fn summary(agent: Agent, now_ms: i64) -> HookSummary {
    lock().board.summary(agent, now_ms)
}

/// Whether the board or the requests changed since the last call, including a change of the glance that only time
/// causes (a finished turn stops reading as done).
#[must_use]
pub fn take_changed(now_ms: i64) -> bool {
    let mut hub = lock();
    let glance = (hub.board.status(now_ms), hub.board.active(now_ms));
    let moved = std::mem::replace(&mut hub.seen, glance) != glance;
    std::mem::take(&mut hub.changed) || moved
}

/// The id of the waiting request of `session_id`, for tests that share the queue.
#[cfg(test)]
pub fn id_of_session(session_id: &str) -> Option<u64> {
    lock()
        .asks
        .iter()
        .find(|p| p.request.session_id == session_id)
        .map(|p| p.request.id)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use vnotch_core::agents::hook::{Agent, Event, Question, QuestionOption};

    use super::*;

    fn ask_env(session: &str) -> Envelope {
        Envelope {
            agent: Agent::Claude,
            event: Event::PermissionRequest,
            session_id: session.to_owned(),
            cwd: "C:\\proj\\hub-test".to_owned(),
            tool: "Bash".to_owned(),
            detail: "ls".to_owned(),
            questions: vec![Question {
                question: "q".to_owned(),
                header: String::new(),
                options: vec![QuestionOption {
                    label: "a".to_owned(),
                    description: String::new(),
                }],
                multi_select: false,
            }],
        }
    }

    #[test]
    fn answer_reaches_the_waiting_receiver_once() {
        let (id, rx) = open_ask(ask_env("hub-answer"), 0);
        assert_eq!(id_of_session("hub-answer"), Some(id));
        assert!(answer(id, Decision::Allow));
        assert_eq!(rx.recv_timeout(Duration::from_secs(1)), Ok(Decision::Allow));
        assert!(!answer(id, Decision::Deny), "a request is answered once");
    }

    #[test]
    fn close_removes_a_request_that_timed_out() {
        let (id, _rx) = open_ask(ask_env("hub-close"), 0);
        close_ask(id);
        assert!(!answer(id, Decision::Allow));
        assert_eq!(id_of_session("hub-close"), None);
    }

    #[test]
    fn pending_request_counts_as_needing_attention() {
        let (id, _rx) = open_ask(ask_env("hub-status"), 0);
        assert_eq!(glance(1).0, Status::NeedsAttention);
        close_ask(id);
    }

    #[test]
    fn a_later_event_falls_back_the_sessions_waiting_ask() {
        let (id, rx) = open_ask(ask_env("hub-supersede"), 0);
        let mut stop = ask_env("hub-supersede");
        stop.event = Event::Stop;
        apply_event(&stop, 1);
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(1)),
            Ok(Decision::Fallback)
        );
        assert!(!answer(id, Decision::Allow));
        assert_eq!(id_of_session("hub-supersede"), None);
    }

    #[test]
    fn a_new_ask_falls_back_the_older_one_of_the_session() {
        let (first, rx_first) = open_ask(ask_env("hub-newer"), 0);
        let (second, rx_second) = open_ask(ask_env("hub-newer"), 1);
        assert_eq!(
            rx_first.recv_timeout(Duration::from_secs(1)),
            Ok(Decision::Fallback)
        );
        assert!(!answer(first, Decision::Allow));
        assert!(answer(second, Decision::Deny));
        assert_eq!(
            rx_second.recv_timeout(Duration::from_secs(1)),
            Ok(Decision::Deny)
        );
    }
}
