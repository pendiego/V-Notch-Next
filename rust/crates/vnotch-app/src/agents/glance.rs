//! The pill's agent glance: the most urgent status of the coding agents, shown while the status setting is on.

use vnotch_core::agents::board::Status;
use vnotch_core::agents::presence::glance;

use super::{hub, now_ms, presence};
use crate::settings_ui::live;

/// What the pill shows: the status and how many sessions are not idle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Glance {
    /// The most urgent status.
    pub status: Status,
    /// Sessions that are not idle.
    pub active: usize,
}

/// The glance to show now, or `None` when the setting is off or every session is idle.
#[must_use]
pub fn current() -> Option<Glance> {
    if !live::current().agents_status {
        return None;
    }
    let (status, active) =
        presence::rows().map_or_else(|| hub::glance(now_ms()), |rows| glance(&rows));
    (status != Status::Idle).then_some(Glance { status, active })
}
