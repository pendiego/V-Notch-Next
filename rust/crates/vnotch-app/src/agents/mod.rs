//! Coding-agent status and ask cards: a loopback server that the hook helpers talk to, the session board, and their
//! presentation in the notch (the pill glance and the answer card). The protocol and merge logic live in
//! `vnotch_core::agents`.
//!
//! Threads: the server runs its accept loop and one short-lived thread per connection. Those threads only touch the
//! hub (a short lock) and wake the notch. The notch's UI thread reads the hub and the card model on each tick.

pub mod card;
pub mod glance;
pub mod presence;
pub mod settings;

mod hook;
mod hub;
mod server;

use std::process::ExitCode;

use vnotch_core::agents::card::Action;
use vnotch_core::settings::model::NotchSettings;

use crate::banner::{AgentCard, Geometry};

/// Runs the hook helper for `--agent-hook <agent> <event>`; `args` are the arguments after the flag.
pub fn run_hook(args: &[String]) -> ExitCode {
    hook::run(args)
}

/// Applies the agent settings. The server starts once either setting is on; asks are answered in the notch only while
/// the answer setting is on.
pub fn apply_settings(cfg: &NotchSettings) {
    server::set_ask_enabled(cfg.agents_ask);
    if cfg.agents_status {
        presence::wake();
    }
    if (cfg.agents_status || cfg.agents_ask)
        && let Err(e) = server::start()
    {
        crate::log::error("AGENTS", &e);
    }
}

/// Whether the agent state changed since the last call, so the notch repaints.
#[must_use]
pub fn take_changed() -> bool {
    // Both always run: each call clears its own flag.
    hub::take_changed(now_ms()) | presence::take_changed()
}

/// The card to show for the request at the front of the queue, if any.
#[must_use]
pub fn front_card(geometry: &Geometry) -> Option<AgentCard> {
    card::front(geometry)
}

/// Applies a press on the answer card. Returns whether the press answered the request.
pub fn press(id: u64, action: Action) -> bool {
    match card::press(id, action) {
        Some(decision) => hub::answer(id, decision),
        None => false,
    }
}

/// Milliseconds on the wall clock the board uses.
#[must_use]
pub fn now_ms() -> i64 {
    crate::ticks::now_ticks() / 10_000
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn now_ms_is_positive_and_advances() {
        let a = now_ms();
        assert!(a > 0);
        assert!(now_ms() >= a);
    }
}
