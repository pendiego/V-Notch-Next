//! Two-click confirmation for the destructive power actions: the first click arms the button, a second click on the
//! same button within [`WINDOW_MS`] confirms it, and an armed button disarms itself once the window passes.

/// How long an armed button waits for its confirming click, in milliseconds.
pub const WINDOW_MS: f64 = 3000.0;

/// What a click did to the armed state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    /// The click armed the button; the caller waits for a second click.
    Armed,
    /// The click confirmed the armed button; the caller runs its action.
    Confirmed,
}

/// The armed button, if any, and when it was armed (ms).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Confirm<T> {
    armed: Option<(T, f64)>,
}

impl<T> Default for Confirm<T> {
    fn default() -> Self {
        Self { armed: None }
    }
}

impl<T: Copy + PartialEq> Confirm<T> {
    /// A click on `which` at `now` (ms). A second click on the armed button inside the window confirms it.
    pub fn press(&mut self, which: T, now: f64) -> Press {
        if let Some((armed, at)) = self.armed
            && armed == which
            && now - at < WINDOW_MS
        {
            self.armed = None;
            return Press::Confirmed;
        }
        self.armed = Some((which, now));
        Press::Armed
    }

    /// The button armed and still inside its window at `now`.
    #[must_use]
    pub fn pending(&self, now: f64) -> Option<T> {
        self.armed
            .filter(|(_, at)| now - at < WINDOW_MS)
            .map(|(which, _)| which)
    }

    /// Drops the armed state once its window has passed. Returns whether it dropped (the page then repaints).
    pub fn expire(&mut self, now: f64) -> bool {
        match self.armed {
            Some((_, at)) if now - at >= WINDOW_MS => {
                self.armed = None;
                true
            }
            _ => false,
        }
    }

    /// Drops the armed state at once. Returns whether one was armed.
    pub fn disarm(&mut self) -> bool {
        self.armed.take().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::{Confirm, Press, WINDOW_MS};

    #[test]
    fn second_click_inside_window_confirms() {
        let mut c = Confirm::default();
        assert_eq!(c.press(1, 100.0), Press::Armed);
        assert_eq!(c.pending(200.0), Some(1));
        assert_eq!(c.press(1, 200.0), Press::Confirmed);
        assert_eq!(c.pending(200.0), None);
    }

    #[test]
    fn click_after_window_arms_again() {
        let mut c = Confirm::default();
        c.press(1, 0.0);
        assert_eq!(c.press(1, WINDOW_MS), Press::Armed);
        assert_eq!(c.pending(WINDOW_MS + 1.0), Some(1));
    }

    #[test]
    fn other_button_rearms_instead_of_confirming() {
        let mut c = Confirm::default();
        c.press(1, 0.0);
        assert_eq!(c.press(2, 10.0), Press::Armed);
        assert_eq!(c.pending(10.0), Some(2));
    }

    #[test]
    fn expire_clears_only_after_window() {
        let mut c = Confirm::default();
        c.press(1, 0.0);
        assert!(!c.expire(WINDOW_MS - 1.0));
        assert!(c.expire(WINDOW_MS));
        assert!(!c.expire(WINDOW_MS + 5.0));
        assert_eq!(c.pending(WINDOW_MS + 5.0), None);
    }

    #[test]
    fn disarm_reports_whether_armed() {
        let mut c = Confirm::default();
        assert!(!c.disarm());
        c.press(3, 0.0);
        assert!(c.disarm());
        assert_eq!(c.pending(0.0), None);
    }
}
