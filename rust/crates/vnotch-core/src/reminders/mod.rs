//! The reminders document: what is scheduled, what fired and what the user finished.
//!
//! A reminder is `Pending` until its due time, `Fired` once it has been shown, and `Done` when the user dismisses
//! it. A snooze makes it `Pending` again. Reminders survive restarts; one that came due while the app was closed is
//! `Pending` with a due time in the past, so the first tick fires it.

use serde::{Deserialize, Serialize};

pub mod grammar;

/// Most finished reminders kept on disk; the oldest are dropped first.
pub const MAX_DONE_KEPT: usize = 50;
/// Longest reminder text in characters.
pub const MAX_TEXT_CHARS: usize = 200;

/// Where a reminder is in its life.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// Waiting for its due time.
    Pending,
    /// Shown once; still listed until the user finishes it.
    Fired,
    /// Dismissed by the user.
    Done,
}

/// One reminder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reminder {
    /// Stable id.
    pub id: u64,
    /// What to remind about.
    pub text: String,
    /// Unix seconds when it is due.
    pub due_unix: i64,
    /// Where it is in its life.
    pub state: State,
}

/// The reminders file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RemindersDoc {
    /// The next id to hand out.
    pub next_id: u64,
    /// Reminders in storage order.
    pub items: Vec<Reminder>,
}

impl Default for RemindersDoc {
    fn default() -> Self {
        Self {
            next_id: 1,
            items: Vec::new(),
        }
    }
}

impl RemindersDoc {
    /// Repairs a document read from disk so new ids do not collide with stored ones.
    #[must_use]
    pub fn normalized(mut self) -> Self {
        let highest = self.items.iter().map(|r| r.id).max().unwrap_or(0);
        self.next_id = self.next_id.max(highest + 1);
        self
    }

    /// Adds a pending reminder due at `due_unix` and returns its id. The text is trimmed and cut to
    /// [`MAX_TEXT_CHARS`].
    pub fn add(&mut self, text: &str, due_unix: i64) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let text: String = text.trim().chars().take(MAX_TEXT_CHARS).collect();
        self.items.push(Reminder {
            id,
            text,
            due_unix,
            state: State::Pending,
        });
        self.prune_done();
        id
    }

    /// The reminder with `id`.
    #[must_use]
    pub fn get(&self, id: u64) -> Option<&Reminder> {
        self.items.iter().find(|r| r.id == id)
    }

    /// Ids of pending reminders due at or before `now_unix`, earliest first.
    #[must_use]
    pub fn due(&self, now_unix: i64) -> Vec<u64> {
        let mut due: Vec<&Reminder> = self
            .items
            .iter()
            .filter(|r| r.state == State::Pending && r.due_unix <= now_unix)
            .collect();
        due.sort_by_key(|r| (r.due_unix, r.id));
        due.into_iter().map(|r| r.id).collect()
    }

    /// Marks `id` as shown. Returns whether it was pending.
    pub fn mark_fired(&mut self, id: u64) -> bool {
        self.set_state(id, State::Pending, State::Fired)
    }

    /// Pushes reminder `id` to `minutes` after `now_unix` and makes it pending again. Returns whether the reminder
    /// exists and is not done.
    pub fn snooze(&mut self, id: u64, now_unix: i64, minutes: i64) -> bool {
        let Some(item) = self.items.iter_mut().find(|r| r.id == id) else {
            return false;
        };
        if item.state == State::Done {
            return false;
        }
        item.due_unix = now_unix + minutes * 60;
        item.state = State::Pending;
        true
    }

    /// Dismisses reminder `id`. Returns whether it existed and was not already done.
    pub fn finish(&mut self, id: u64) -> bool {
        let changed = self.set_state_any(id, State::Done);
        self.prune_done();
        changed
    }

    /// Reminders not yet done, soonest first.
    #[must_use]
    pub fn active(&self) -> Vec<&Reminder> {
        let mut active: Vec<&Reminder> = self
            .items
            .iter()
            .filter(|r| r.state != State::Done)
            .collect();
        active.sort_by_key(|r| (r.due_unix, r.id));
        active
    }

    fn set_state(&mut self, id: u64, from: State, to: State) -> bool {
        match self.items.iter_mut().find(|r| r.id == id) {
            Some(item) if item.state == from => {
                item.state = to;
                true
            }
            _ => false,
        }
    }

    fn set_state_any(&mut self, id: u64, to: State) -> bool {
        match self.items.iter_mut().find(|r| r.id == id) {
            Some(item) if item.state != to => {
                item.state = to;
                true
            }
            _ => false,
        }
    }

    /// Drops the oldest finished reminders beyond [`MAX_DONE_KEPT`].
    fn prune_done(&mut self) {
        let mut done: Vec<(i64, u64)> = self
            .items
            .iter()
            .filter(|r| r.state == State::Done)
            .map(|r| (r.due_unix, r.id))
            .collect();
        if done.len() <= MAX_DONE_KEPT {
            return;
        }
        done.sort_unstable();
        let drop_count = done.len() - MAX_DONE_KEPT;
        let dropped: Vec<u64> = done
            .into_iter()
            .take(drop_count)
            .map(|(_, id)| id)
            .collect();
        self.items.retain(|r| !dropped.contains(&r.id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn due_lists_only_pending_reminders_in_time_order() {
        let mut d = RemindersDoc::default();
        let late = d.add("late", 300);
        let early = d.add("early", 100);
        let future = d.add("future", 900);
        assert_eq!(d.due(300), vec![early, late]);
        d.mark_fired(early);
        assert_eq!(d.due(300), vec![late]);
        assert_eq!(d.due(1000), vec![late, future]);
    }

    #[test]
    fn fire_snooze_and_finish_follow_the_lifecycle() {
        let mut d = RemindersDoc::default();
        let id = d.add("stretch", 100);
        assert!(d.mark_fired(id));
        assert!(!d.mark_fired(id), "a fired reminder is not pending");
        assert!(d.snooze(id, 1_000, 10));
        assert_eq!(d.get(id).unwrap().due_unix, 1_600);
        assert_eq!(d.get(id).unwrap().state, State::Pending);
        assert!(d.finish(id));
        assert!(!d.finish(id));
        assert!(
            !d.snooze(id, 2_000, 10),
            "a done reminder cannot be snoozed"
        );
        assert_eq!(d.active().len(), 0);
    }

    #[test]
    fn active_is_soonest_first_and_skips_done() {
        let mut d = RemindersDoc::default();
        let b = d.add("b", 200);
        let a = d.add("a", 100);
        let gone = d.add("gone", 50);
        d.finish(gone);
        let order: Vec<u64> = d.active().iter().map(|r| r.id).collect();
        assert_eq!(order, vec![a, b]);
    }

    #[test]
    fn finished_reminders_are_pruned_oldest_first() {
        let mut d = RemindersDoc::default();
        let ids: Vec<u64> = (0..MAX_DONE_KEPT + 3)
            .map(|i| d.add("x", i64::try_from(i).unwrap()))
            .collect();
        for id in &ids {
            d.finish(*id);
        }
        assert_eq!(d.items.len(), MAX_DONE_KEPT);
        assert!(d.get(ids[0]).is_none());
        assert!(d.get(ids[ids.len() - 1]).is_some());
    }

    #[test]
    fn normalization_keeps_new_ids_unique() {
        let raw = RemindersDoc {
            next_id: 1,
            items: vec![Reminder {
                id: 9,
                text: "old".to_owned(),
                due_unix: 0,
                state: State::Fired,
            }],
        };
        let mut fixed = raw.normalized();
        assert_eq!(fixed.add("new", 5), 10);
    }

    #[test]
    fn text_is_trimmed_and_bounded() {
        let mut d = RemindersDoc::default();
        let id = d.add("  hi  ", 1);
        assert_eq!(d.get(id).unwrap().text, "hi");
        let id = d.add(&"y".repeat(MAX_TEXT_CHARS + 5), 1);
        assert_eq!(d.get(id).unwrap().text.chars().count(), MAX_TEXT_CHARS);
    }
}
