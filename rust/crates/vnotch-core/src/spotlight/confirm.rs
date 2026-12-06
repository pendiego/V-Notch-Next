//! Two-step confirmation for Spotlight's destructive system actions (shut down, restart, sleep, empty the
//! Recycle Bin). The first activation arms the entry and asks; activating the same entry again runs it. Any other
//! activation, or a cancel, disarms it.

/// What an activation of an entry does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Activation {
    /// Run the entry now.
    Run,
    /// Show the confirmation prompt on the entry; it runs on the next activation of it.
    Arm,
}

/// The armed entry, identified by its target string, awaiting confirmation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConfirmGate {
    armed: Option<&'static str>,
}

impl Default for ConfirmGate {
    fn default() -> Self {
        Self::new()
    }
}

impl ConfirmGate {
    /// A gate with nothing armed.
    #[must_use]
    pub const fn new() -> Self {
        Self { armed: None }
    }

    /// Activates the entry whose `target` is given; `needs_confirm` comes from the catalog.
    ///
    /// An entry that needs no confirmation runs and disarms the gate. An entry that needs it runs only when it is
    /// already armed; otherwise it becomes the armed entry.
    pub fn activate(&mut self, target: &'static str, needs_confirm: bool) -> Activation {
        if !needs_confirm {
            self.armed = None;
            return Activation::Run;
        }
        if self.armed == Some(target) {
            self.armed = None;
            Activation::Run
        } else {
            self.armed = Some(target);
            Activation::Arm
        }
    }

    /// Disarms the gate: Escape, an edit of the query, or the selection moving off the armed entry.
    pub fn cancel(&mut self) {
        self.armed = None;
    }

    /// The target of the armed entry, if any.
    #[must_use]
    pub const fn armed(&self) -> Option<&'static str> {
        self.armed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHUTDOWN: &str = "vnotch-action:shutdown";
    const LOCK: &str = "vnotch-action:lock";

    #[test]
    fn destructive_entry_needs_two_activations() {
        let mut gate = ConfirmGate::new();
        assert_eq!(gate.activate(SHUTDOWN, true), Activation::Arm);
        assert_eq!(gate.armed(), Some(SHUTDOWN));
        assert_eq!(gate.activate(SHUTDOWN, true), Activation::Run);
        assert_eq!(gate.armed(), None);
    }

    #[test]
    fn immediate_entry_runs_and_disarms_a_pending_one() {
        let mut gate = ConfirmGate::new();
        gate.activate(SHUTDOWN, true);
        assert_eq!(gate.activate(LOCK, false), Activation::Run);
        assert_eq!(gate.armed(), None);
        // The shutdown must now ask again, not run on the first press.
        assert_eq!(gate.activate(SHUTDOWN, true), Activation::Arm);
    }

    #[test]
    fn arming_another_destructive_entry_moves_the_prompt() {
        let mut gate = ConfirmGate::new();
        gate.activate(SHUTDOWN, true);
        assert_eq!(gate.activate(LOCK, true), Activation::Arm);
        assert_eq!(gate.armed(), Some(LOCK));
        assert_eq!(gate.activate(SHUTDOWN, true), Activation::Arm);
    }

    #[test]
    fn cancel_disarms_so_the_next_press_only_asks() {
        let mut gate = ConfirmGate::default();
        gate.activate(SHUTDOWN, true);
        gate.cancel();
        assert_eq!(gate.armed(), None);
        assert_eq!(gate.activate(SHUTDOWN, true), Activation::Arm);
    }
}
