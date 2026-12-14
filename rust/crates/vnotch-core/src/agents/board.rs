//! The board of coding-agent sessions: what each one is doing, and the one status the pill shows for all of them.
//!
//! A session works from a prompt until its turn stops. A pending request makes it need attention. A finished turn
//! reads as done for a few seconds. A session that goes quiet for [`STALE_MS`] is no longer counted as working, so a
//! crashed agent that never sent `Stop` does not keep the pill busy.

use std::collections::BTreeMap;

use super::ask::AskRequest;
use super::hook::{Agent, Envelope, Event, project_name};

/// How long a finished turn reads as done, in milliseconds.
pub const DONE_HOLD_MS: i64 = 4_000;
/// How long a working session may stay silent before it stops counting as working, in milliseconds.
pub const STALE_MS: i64 = 30 * 60 * 1_000;

/// The status of one session, or of all of them together. Later variants are more urgent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Status {
    /// Nothing to show.
    Idle,
    /// The last turn finished a moment ago.
    Done,
    /// A turn is running.
    Working,
    /// A permission request or question waits for an answer.
    NeedsAttention,
}

/// What the board knows about one session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    /// The agent that runs the session.
    pub agent: Agent,
    /// Project name, from the working directory; empty when unknown.
    pub project: String,
    /// Whether a turn is running.
    pub working: bool,
    /// When the last turn finished, in milliseconds.
    pub done_at_ms: Option<i64>,
    /// Number of requests waiting for an answer.
    pub pending: u32,
    /// When the session last sent anything, in milliseconds.
    pub last_seen_ms: i64,
}

impl Session {
    fn new(agent: Agent, project: String, now_ms: i64) -> Self {
        Self {
            agent,
            project,
            working: false,
            done_at_ms: None,
            pending: 0,
            last_seen_ms: now_ms,
        }
    }

    /// The status of this session at `now_ms`.
    #[must_use]
    pub fn status(&self, now_ms: i64) -> Status {
        if self.pending > 0 {
            Status::NeedsAttention
        } else if self.working && now_ms - self.last_seen_ms < STALE_MS {
            Status::Working
        } else if self.done_at_ms.is_some_and(|t| now_ms - t < DONE_HOLD_MS) {
            Status::Done
        } else {
            Status::Idle
        }
    }

    fn touch(&mut self, project: &str, now_ms: i64) {
        self.last_seen_ms = now_ms;
        if !project.is_empty() {
            project.clone_into(&mut self.project);
        }
    }
}

/// The sessions of every agent, keyed by agent and session id.
#[derive(Debug, Default)]
pub struct Board {
    sessions: BTreeMap<String, Session>,
}

impl Board {
    /// An empty board.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            sessions: BTreeMap::new(),
        }
    }

    /// Applies a status event. Requests waiting for an answer are tracked by [`Board::ask_opened`] instead.
    pub fn apply(&mut self, env: &Envelope, now_ms: i64) {
        let key = session_key(env.agent, &env.session_id);
        if env.event == Event::SessionEnd {
            self.sessions.remove(&key);
            return;
        }
        let project = project_name(&env.cwd);
        let session = self
            .sessions
            .entry(key)
            .or_insert_with(|| Session::new(env.agent, project.clone(), now_ms));
        session.touch(&project, now_ms);
        match env.event {
            Event::UserPromptSubmit | Event::PreToolUse => {
                session.working = true;
                session.done_at_ms = None;
            }
            Event::Stop => {
                session.working = false;
                session.done_at_ms = Some(now_ms);
            }
            Event::PermissionRequest | Event::SessionEnd => {}
        }
    }

    /// Counts a request waiting for an answer in its session.
    pub fn ask_opened(&mut self, request: &AskRequest, now_ms: i64) {
        let session = self
            .sessions
            .entry(session_key(request.agent, &request.session_id))
            .or_insert_with(|| Session::new(request.agent, request.project.clone(), now_ms));
        session.touch(&request.project, now_ms);
        session.pending = session.pending.saturating_add(1);
    }

    /// Removes a request from its session once it is answered or has timed out.
    pub fn ask_closed(&mut self, agent: Agent, session_id: &str) {
        if let Some(session) = self.sessions.get_mut(&session_key(agent, session_id)) {
            session.pending = session.pending.saturating_sub(1);
        }
    }

    /// The most urgent status of all sessions at `now_ms`.
    #[must_use]
    pub fn status(&self, now_ms: i64) -> Status {
        self.sessions
            .values()
            .map(|s| s.status(now_ms))
            .max()
            .unwrap_or(Status::Idle)
    }

    /// How many sessions are not idle at `now_ms`.
    #[must_use]
    pub fn active(&self, now_ms: i64) -> usize {
        self.sessions
            .values()
            .filter(|s| s.status(now_ms) != Status::Idle)
            .count()
    }

    /// What the board knows about `agent`'s sessions at `now_ms`: their most urgent status, how many are not idle, and
    /// the project and age of the most recently seen one.
    #[must_use]
    pub fn summary(&self, agent: Agent, now_ms: i64) -> super::presence::HookSummary {
        let mine = || self.sessions.values().filter(move |s| s.agent == agent);
        let newest = mine().max_by_key(|s| s.last_seen_ms);
        super::presence::HookSummary {
            status: mine().map(|s| s.status(now_ms)).max(),
            active: mine().filter(|s| s.status(now_ms) != Status::Idle).count(),
            project: newest.map_or_default(|s| s.project.clone()),
            last_seen_age_ms: newest.map(|s| now_ms - s.last_seen_ms),
        }
    }
}

/// The board key of a session. A payload without a session id shares one key per agent.
#[must_use]
pub fn session_key(agent: Agent, session_id: &str) -> String {
    let id = if session_id.is_empty() {
        "-"
    } else {
        session_id
    };
    format!("{}:{id}", agent.key())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(agent: Agent, event: Event, session: &str) -> Envelope {
        Envelope {
            agent,
            event,
            session_id: session.to_owned(),
            cwd: "C:\\src\\demo".to_owned(),
            tool: String::new(),
            detail: String::new(),
            questions: Vec::new(),
        }
    }

    #[test]
    fn prompt_works_then_stop_is_done_then_idle() {
        let mut board = Board::new();
        board.apply(&env(Agent::Claude, Event::UserPromptSubmit, "a"), 1_000);
        assert_eq!(board.status(1_000), Status::Working);
        board.apply(&env(Agent::Claude, Event::Stop, "a"), 2_000);
        assert_eq!(board.status(2_500), Status::Done);
        assert_eq!(board.status(2_000 + DONE_HOLD_MS), Status::Idle);
    }

    #[test]
    fn pending_request_outranks_working_and_clears() {
        let mut board = Board::new();
        board.apply(&env(Agent::Codex, Event::UserPromptSubmit, "c"), 0);
        let request = AskRequest {
            id: 1,
            agent: Agent::Codex,
            session_id: "c".to_owned(),
            project: "demo".to_owned(),
            tool: String::new(),
            detail: String::new(),
            questions: Vec::new(),
        };
        board.ask_opened(&request, 10);
        assert_eq!(board.status(20), Status::NeedsAttention);
        board.ask_closed(Agent::Codex, "c");
        assert_eq!(board.status(30), Status::Working);
    }

    #[test]
    fn session_end_removes_the_session() {
        let mut board = Board::new();
        board.apply(&env(Agent::Claude, Event::UserPromptSubmit, "a"), 0);
        board.apply(&env(Agent::Claude, Event::SessionEnd, "a"), 5);
        assert_eq!(board.status(6), Status::Idle);
        assert_eq!(board.active(6), 0);
    }

    #[test]
    fn silent_working_session_goes_stale() {
        let mut board = Board::new();
        board.apply(&env(Agent::Claude, Event::UserPromptSubmit, "a"), 0);
        assert_eq!(board.status(STALE_MS - 1), Status::Working);
        assert_eq!(board.status(STALE_MS), Status::Idle);
    }

    #[test]
    fn most_urgent_status_wins_across_sessions() {
        let mut board = Board::new();
        board.apply(&env(Agent::Claude, Event::Stop, "done"), 100);
        board.apply(&env(Agent::Codex, Event::UserPromptSubmit, "run"), 100);
        assert_eq!(board.status(200), Status::Working);
        assert_eq!(board.active(200), 2);
    }

    #[test]
    fn missing_session_id_shares_one_key_per_agent() {
        assert_eq!(session_key(Agent::Claude, ""), "claude:-");
        assert_ne!(
            session_key(Agent::Claude, "x"),
            session_key(Agent::Codex, "x")
        );
    }

    #[test]
    fn ask_closed_never_underflows() {
        let mut board = Board::new();
        board.ask_closed(Agent::Claude, "none");
        assert_eq!(board.status(0), Status::Idle);
    }
}
