//! Frame-driven motion of the strip's cards (`ClipboardTray.Motion.cs`): a removed card fades out in place, the
//! survivors glide to their new slots, a new card arrives, and a changed search or category reveals its results one card
//! after another. Slint keeps the cards at their slots; this module says how far each one is from rest at `now`.

use std::collections::{HashMap, HashSet};

use crate::easing::{Anim, Ease, TRAY_OUT};
use vnotch_core::clipboard::model::EntryId;

/// The distance between two cards (`CARD_STEP`).
const STEP: f32 = 150.0;
/// `AnimateCardLifecycle` exit, and the slide of the survivors (`MotionReflow`).
const EXIT_MS: f64 = 160.0;
const GLIDE_MS: f64 = 240.0;
/// `AnimateCardLifecycle` entrance of a card added to the tray: 0.96 scale, 8 DIP up, 260 ms.
const ARRIVE_MS: f64 = 260.0;
/// `RevealResults`: the springy jump (400 ms, rise 18) and the fade (280 ms), 40 ms apart, at most eight steps.
const REVEAL_RISE_MS: f64 = 400.0;
const REVEAL_FADE_MS: f64 = 280.0;
const REVEAL_STAGGER_MS: f64 = 40.0;
/// A changed search or category waits this long for results that differ.
const PENDING_MS: f64 = 2000.0;

/// What one card shows besides its place.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Frame {
    pub dx: f32,
    pub dy: f32,
    pub scale: f32,
    pub alpha: f32,
}

const REST: Frame = Frame {
    dx: 0.0,
    dy: 0.0,
    scale: 1.0,
    alpha: 1.0,
};

/// A card that left the list and still fades out at the place it had.
pub(super) struct Leaving {
    pub id: EntryId,
    pub pos: usize,
    pub frame: Frame,
}

/// The state of every card at one instant.
pub(super) struct Step {
    pub frames: Vec<Frame>,
    pub leaving: Vec<Leaving>,
    /// Something is still moving: the page needs a frame.
    pub active: bool,
}

#[derive(Default)]
struct Fx {
    /// Offset in DIPs at `start` and the start time of the glide.
    glide: Option<(f32, f64)>,
    arrive: Option<f64>,
    /// Start and delay of a reveal.
    reveal: Option<(f64, f64)>,
}

struct Gone {
    id: EntryId,
    pos: usize,
    dx: f32,
    start: f64,
}

struct Seen {
    id: EntryId,
    pos: usize,
    dx: f32,
}

#[derive(Default)]
pub(super) struct Motion {
    seen: Vec<Seen>,
    first: usize,
    count: usize,
    key: String,
    /// When the search or category last changed and no new results arrived since.
    pending: Option<f64>,
    fx: HashMap<EntryId, Fx>,
    gone: Vec<Gone>,
    started: bool,
}

impl Motion {
    /// Forgets everything: the page was hidden or its motion is off.
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }

    /// Notes the search text and category shown; a change arms the reveal of the next different results.
    pub(super) fn note_key(&mut self, now: f64, key: String) {
        if self.started && self.key != key {
            self.pending = Some(now);
        }
        self.key = key;
    }

    /// The motion at `now` for the cards `ids`, listed from absolute index `first` of `count`.
    pub(super) fn step(&mut self, now: f64, ids: &[EntryId], first: usize, count: usize) -> Step {
        if self.started && self.listed_differently(ids, first, count) {
            self.plan(now, ids, first, count);
        }
        self.started = true;
        let step = self.frames(now, ids);
        self.seen = ids
            .iter()
            .zip(&step.frames)
            .enumerate()
            .map(|(i, (&id, frame))| Seen {
                id,
                pos: first + i,
                dx: frame.dx,
            })
            .collect();
        self.first = first;
        self.count = count;
        step
    }

    fn listed_differently(&self, ids: &[EntryId], first: usize, count: usize) -> bool {
        self.first != first
            || self.count != count
            || self.seen.len() != ids.len()
            || self.seen.iter().zip(ids).any(|(s, id)| s.id != *id)
    }

    /// Starts the effects the change from the last list to `ids` calls for.
    fn plan(&mut self, now: f64, ids: &[EntryId], first: usize, count: usize) {
        let old: HashSet<EntryId> = self.seen.iter().map(|s| s.id).collect();
        let new: HashSet<EntryId> = ids.iter().copied().collect();
        if self.pending.is_some_and(|at| now - at > PENDING_MS) {
            self.pending = None;
        }
        if self.pending.is_some() && (old != new || self.count != count) {
            self.pending = None;
            self.fx.clear();
            self.gone.clear();
            for (slot, id) in ids.iter().enumerate() {
                let delay = slot.min(7) as f64 * REVEAL_STAGGER_MS;
                self.fx.insert(
                    *id,
                    Fx {
                        reveal: Some((now, delay)),
                        ..Fx::default()
                    },
                );
            }
            return;
        }
        let at: HashMap<EntryId, &Seen> = self.seen.iter().map(|s| (s.id, s)).collect();
        for (i, id) in ids.iter().enumerate() {
            let pos = first + i;
            match at.get(id) {
                Some(was) if was.pos != pos => {
                    let from = (was.pos as f32 - pos as f32) * STEP + was.dx;
                    self.fx.entry(*id).or_default().glide = Some((from, now));
                }
                Some(_) => {}
                None => {
                    let in_old_window = pos >= self.first && pos <= self.first + self.seen.len();
                    if count > self.count && in_old_window {
                        self.fx.entry(*id).or_default().arrive = Some(now);
                    }
                }
            }
        }
        if count < self.count {
            let room = first + ids.len() + (self.count - count);
            for was in &self.seen {
                if !new.contains(&was.id) && was.pos >= first && was.pos < room {
                    self.gone.push(Gone {
                        id: was.id,
                        pos: was.pos,
                        dx: was.dx,
                        start: now,
                    });
                }
            }
        }
    }

    fn frames(&mut self, now: f64, ids: &[EntryId]) -> Step {
        let mut frames = Vec::with_capacity(ids.len());
        for id in ids {
            let mut frame = REST;
            if let Some(fx) = self.fx.get_mut(id) {
                if let Some((from, start)) = fx.glide {
                    let t = now - start;
                    if t >= GLIDE_MS {
                        fx.glide = None;
                    } else {
                        frame.dx = Anim::new(f64::from(from), 0.0, GLIDE_MS, TRAY_OUT).value(t) as f32;
                    }
                }
                if let Some(start) = fx.arrive {
                    let t = now - start;
                    if t >= ARRIVE_MS {
                        fx.arrive = None;
                    } else {
                        let e = TRAY_OUT.apply(t / ARRIVE_MS) as f32;
                        frame.alpha = e;
                        frame.scale = 0.96 + 0.04 * e;
                        frame.dy = 8.0 * (1.0 - e);
                    }
                }
                if let Some((start, delay)) = fx.reveal {
                    let t = now - start - delay;
                    if t >= REVEAL_RISE_MS {
                        fx.reveal = None;
                    } else if t < 0.0 {
                        frame.alpha = 0.0;
                        frame.dy = 18.0;
                    } else {
                        frame.alpha = TRAY_OUT.apply(t / REVEAL_FADE_MS) as f32;
                        frame.dy = Anim::new(18.0, 0.0, REVEAL_RISE_MS, Ease::BackOut(0.28)).value(t) as f32;
                    }
                }
            }
            frames.push(frame);
        }
        self.fx.retain(|_, fx| fx.glide.is_some() || fx.arrive.is_some() || fx.reveal.is_some());
        self.gone.retain(|g| now - g.start < EXIT_MS);
        let leaving = self
            .gone
            .iter()
            .map(|g| {
                let e = TRAY_OUT.apply((now - g.start) / EXIT_MS) as f32;
                Leaving {
                    id: g.id,
                    pos: g.pos,
                    frame: Frame {
                        dx: g.dx,
                        dy: 6.0 * e,
                        scale: 1.0 - 0.04 * e,
                        alpha: 1.0 - e,
                    },
                }
            })
            .collect();
        Step {
            frames,
            leaving,
            active: !self.fx.is_empty() || !self.gone.is_empty(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u8) -> EntryId {
        EntryId([n; 16])
    }

    #[test]
    fn a_deleted_card_fades_in_place_while_survivors_glide_into_its_slot() {
        let mut m = Motion::default();
        let ids = [id(1), id(2), id(3)];
        assert!(!m.step(0.0, &ids, 0, 3).active);
        let step = m.step(10.0, &[id(1), id(3)], 0, 2);
        assert!(step.active);
        assert_eq!(step.leaving.len(), 1);
        assert_eq!(step.leaving[0].pos, 1);
        // id(3) was at slot 2 and is at slot 1: it starts one step to the right.
        assert!(step.frames[1].dx > 100.0);
        let done = m.step(500.0, &[id(1), id(3)], 0, 2);
        assert!(!done.active);
        assert_eq!(done.frames[1], REST);
    }

    #[test]
    fn scrolling_moves_no_card() {
        let mut m = Motion::default();
        m.step(0.0, &[id(1), id(2)], 0, 9);
        let step = m.step(10.0, &[id(2), id(3)], 1, 9);
        assert!(!step.active);
    }

    #[test]
    fn a_changed_search_reveals_the_new_results_in_turn() {
        let mut m = Motion::default();
        m.note_key(0.0, String::new());
        m.step(0.0, &[id(1), id(2)], 0, 2);
        m.note_key(100.0, "x".into());
        let step = m.step(120.0, &[id(3), id(4)], 0, 2);
        assert!(step.leaving.is_empty());
        assert_eq!(step.frames[0].alpha, 0.0);
        assert_eq!(step.frames[1].alpha, 0.0);
        let later = m.step(300.0, &[id(3), id(4)], 0, 2);
        assert!(later.frames[0].alpha > later.frames[1].alpha);
    }
}
