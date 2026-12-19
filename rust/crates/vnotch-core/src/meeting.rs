//! Meeting detection for the folded pill: which microphone consumers are call apps or browsers, and how long a
//! call has run.

/// How long a call keeps counting after its consumer last appeared (milliseconds).
pub const GRACE_MS: i64 = 5_000;

/// Whether `consumer` (a microphone consumer name from the privacy feed) is a known call application.
#[must_use]
pub fn is_call_app(consumer: &str) -> bool {
    let lower = consumer.to_ascii_lowercase();
    ["msteams", "teams.exe", "zoom", "slack", "discord", "webex"]
        .iter()
        .any(|name| lower.contains(name))
}

/// Whether `consumer` is a browser; a browser counts as a call only while a calendar event with a join link runs.
#[must_use]
pub fn is_browser(consumer: &str) -> bool {
    let lower = consumer.to_ascii_lowercase();
    ["chrome", "msedge", "firefox", "brave", "opera", "vivaldi"]
        .iter()
        .any(|name| lower.contains(name))
}

/// Tracks one call's start time, tolerating short gaps where the consumer drops out of the microphone list.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MeetingClock {
    started_ms: Option<i64>,
    last_seen_ms: Option<i64>,
}

impl MeetingClock {
    /// A clock with no call on.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            started_ms: None,
            last_seen_ms: None,
        }
    }

    /// Feeds the latest detection state; returns the elapsed call time in milliseconds while a call is on.
    pub fn update(&mut self, in_call: bool, now_ms: i64) -> Option<i64> {
        if in_call {
            if self.started_ms.is_none() {
                self.started_ms = Some(now_ms);
            }
            self.last_seen_ms = Some(now_ms);
        } else if self
            .last_seen_ms
            .is_some_and(|seen| now_ms.saturating_sub(seen) > GRACE_MS)
        {
            self.started_ms = None;
            self.last_seen_ms = None;
        }
        self.started_ms.map(|start| now_ms.saturating_sub(start).max(0))
    }

    /// Whether a call is still being counted.
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.started_ms.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_starts_and_stops_after_the_grace() {
        let mut clock = MeetingClock::default();
        assert_eq!(clock.update(true, 1_000), Some(0));
        assert_eq!(clock.update(true, 4_000), Some(3_000));
        assert_eq!(clock.update(false, 7_000), Some(6_000));
        assert_eq!(clock.update(false, 9_001), None);
        assert!(!clock.is_active());
    }

    #[test]
    fn consumers_are_classified() {
        assert!(is_call_app("C:\\Program Files\\Zoom\\Zoom.exe"));
        assert!(is_call_app("MSTeams"));
        assert!(!is_call_app("notepad.exe"));
        assert!(is_browser("msedge.exe"));
        assert!(is_browser("chrome"));
        assert!(!is_browser("explorer.exe"));
    }
}
