//! Rest and water reminders: how long the computer has been in use since each was last due.

/// Input older than this means the user is not there, so the time does not count.
const AWAY_MS: i64 = 120_000;
/// This long without input counts as a rest.
const RESTED_MS: i64 = 300_000;
/// A longer gap between two ticks means the computer slept.
const MAX_STEP_MS: i64 = 5_000;

/// The reminders that are on, with their minutes of use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Plan {
    /// Minutes of use before a break, `None` when off.
    pub rest_min: Option<i32>,
    /// Minutes of use before a glass of water, `None` when off.
    pub water_min: Option<i32>,
}

/// A reminder that is due.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Due {
    /// Time for a break.
    Rest,
    /// Time to drink water.
    Water,
}

/// Time of use counted towards each reminder.
#[derive(Debug, Default)]
pub struct Breaks {
    last_ms: Option<i64>,
    rest_ms: i64,
    water_ms: i64,
}

impl Breaks {
    /// Counts the time since the last call; `idle_ms` is the time since the last keyboard or mouse input.
    pub fn tick(&mut self, now_ms: i64, idle_ms: i64, plan: Plan) {
        let step = self.last_ms.replace(now_ms).map_or(0, |last| now_ms - last);
        let used = if idle_ms < AWAY_MS && (0..=MAX_STEP_MS).contains(&step) {
            step
        } else {
            0
        };
        self.rest_ms = if plan.rest_min.is_none() || idle_ms >= RESTED_MS {
            0
        } else {
            self.rest_ms + used
        };
        self.water_ms = if plan.water_min.is_none() {
            0
        } else {
            self.water_ms + used
        };
    }

    /// The reminder that is due, the break before the water; only the one returned starts over.
    pub fn take(&mut self, plan: Plan) -> Option<Due> {
        let due = |used: i64, min: Option<i32>| min.is_some_and(|m| used >= i64::from(m) * 60_000);
        if due(self.rest_ms, plan.rest_min) {
            self.rest_ms = 0;
            Some(Due::Rest)
        } else if due(self.water_ms, plan.water_min) {
            self.water_ms = 0;
            Some(Due::Water)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAN: Plan = Plan {
        rest_min: Some(20),
        water_min: Some(20),
    };

    /// Ticks every second for `secs` with the input `idle_ms` old.
    fn run(breaks: &mut Breaks, now: &mut i64, secs: i64, idle_ms: i64) {
        for _ in 0..secs {
            *now += 1_000;
            breaks.tick(*now, idle_ms, PLAN);
        }
    }

    #[test]
    fn both_due_after_the_minutes_of_use_come_one_at_a_time() {
        let (mut breaks, mut now) = (Breaks::default(), 0);
        breaks.tick(now, 0, PLAN);
        run(&mut breaks, &mut now, 20 * 60 - 1, 0);
        assert_eq!(breaks.take(PLAN), None);
        run(&mut breaks, &mut now, 1, 0);
        assert_eq!(breaks.take(PLAN), Some(Due::Rest));
        assert_eq!(breaks.take(PLAN), Some(Due::Water));
        assert_eq!(breaks.take(PLAN), None);
    }

    #[test]
    fn five_idle_minutes_clear_the_break_but_not_the_water() {
        let (mut breaks, mut now) = (Breaks::default(), 0);
        breaks.tick(now, 0, PLAN);
        run(&mut breaks, &mut now, 20 * 60, 0);
        run(&mut breaks, &mut now, 1, RESTED_MS);
        assert_eq!(breaks.take(PLAN), Some(Due::Water));
        assert_eq!(breaks.take(PLAN), None);
    }

    #[test]
    fn a_gap_of_an_hour_does_not_count() {
        let mut breaks = Breaks::default();
        breaks.tick(0, 0, PLAN);
        breaks.tick(3_600_000, 0, PLAN);
        assert_eq!(breaks.take(PLAN), None);
    }
}
