//! Sensitive-item dust particle overlay and 360 ms dissolve / 240 ms reform animation
//! (`DustParticleOverlay.cs` + `vnotch_core::foundation::particles`).

use std::collections::{HashMap, HashSet};

use vnotch_core::clipboard::model::EntryId;
use vnotch_core::foundation::particles::{
    DustParticle, DustRngState, DustStepInput, MAX_PARTICLES, dust_particles_init,
    dust_particles_step,
};

#[cfg(windows)]
use super::canvas::Canvas;
#[cfg(windows)]
use crate::draw::{Color, DrawCx};

const DISSOLVE_MS: f64 = 360.0;
const REFORM_MS: f64 = 240.0;
pub(super) const TINTS: [[u8; 3]; 3] = [[255, 255, 255], [220, 230, 242], [184, 200, 220]];

struct CardDust {
    particles: [DustParticle; MAX_PARTICLES],
    count: usize,
    spawn: DustRngState,
    initialized: bool,
    last_step_ms: f64,
    dissolve_start: Option<f64>,
    reform_start: Option<f64>,
    dissolved: bool,
}

impl CardDust {
    fn new(id: EntryId, now_ms: f64) -> Self {
        let seed = (u32::from_le_bytes([id.0[0], id.0[1], id.0[2], id.0[3]]) ^ 0x9E37_79B9).max(1);
        Self {
            particles: [DustParticle::default(); MAX_PARTICLES],
            count: 0,
            spawn: DustRngState {
                rng_state: seed,
                r2_sequence: 1,
            },
            initialized: false,
            last_step_ms: now_ms,
            dissolve_start: None,
            reform_start: None,
            dissolved: false,
        }
    }

    fn blur_radius(&self, revealed: bool, now_ms: f64) -> f32 {
        if let Some(start) = self.dissolve_start {
            let p = ((now_ms - start) / DISSOLVE_MS).clamp(0.0, 1.0);
            return 12.0 * (1.0 - p) as f32;
        }
        if let Some(start) = self.reform_start {
            let p = ((now_ms - start) / REFORM_MS).clamp(0.0, 1.0);
            return 12.0 * p as f32;
        }
        if revealed { 0.0 } else { 12.0 }
    }
}

/// Per-card dust state for visible sensitive items.
#[derive(Default)]
pub(super) struct DustOverlay {
    cards: HashMap<EntryId, CardDust>,
}

impl DustOverlay {
    pub(super) fn new() -> Self {
        Self::default()
    }

    pub(super) fn start_dissolve(&mut self, id: EntryId, now_ms: f64) {
        let card = self
            .cards
            .entry(id)
            .or_insert_with(|| CardDust::new(id, now_ms));
        card.dissolve_start = Some(now_ms);
        card.reform_start = None;
        card.dissolved = false;
        card.last_step_ms = now_ms;
    }

    pub(super) fn start_reform(&mut self, id: EntryId, now_ms: f64) {
        let card = self
            .cards
            .entry(id)
            .or_insert_with(|| CardDust::new(id, now_ms));
        card.reform_start = Some(now_ms);
        card.dissolve_start = None;
        card.dissolved = false;
        card.last_step_ms = now_ms;
    }

    pub(super) fn retain(&mut self, live: &HashSet<EntryId>) {
        self.cards.retain(|id, _| live.contains(id));
    }

    pub(super) fn blur_radius(&self, id: EntryId, revealed: bool, now_ms: f64) -> f32 {
        self.cards
            .get(&id)
            .map_or(if revealed { 0.0 } else { 12.0 }, |c| {
                c.blur_radius(revealed, now_ms)
            })
    }

    pub(super) fn wants_frames(&self) -> bool {
        self.cards
            .values()
            .any(|c| !c.dissolved || c.dissolve_start.is_some() || c.reform_start.is_some())
    }

    #[cfg(windows)]
    pub(super) fn step_and_draw(
        &mut self,
        c: &Canvas<'_, '_>,
        id: EntryId,
        (rect_dip, revealed, now_ms): ((f32, f32, f32, f32), bool, f64),
    ) -> windows::core::Result<()> {
        let (left_px, top_px, _, _) = c
            .space
            .rect((rect_dip.0, rect_dip.1), (rect_dip.2, rect_dip.3));
        match self.step(id, ((rect_dip.2, rect_dip.3), revealed, now_ms)) {
            Some(particles) => draw_particles(c.cx, particles, (left_px, top_px)),
            None => Ok(()),
        }
    }

    /// Steps the dust of card `id` over a body of `size` DIPs and returns the particles to draw, if any.
    pub(super) fn step(
        &mut self,
        id: EntryId,
        (size, revealed, now_ms): ((f32, f32), bool, f64),
    ) -> Option<&[DustParticle]> {
        let card = self
            .cards
            .entry(id)
            .or_insert_with(|| CardDust::new(id, now_ms));
        if revealed && card.dissolve_start.is_none() && card.reform_start.is_none() {
            card.dissolved = true;
            return None;
        }
        let (w, h) = (f64::from(size.0), f64::from(size.1));
        if w <= 4.0 || h <= 4.0 {
            return None;
        }
        if !card.initialized {
            card.count =
                dust_particles_init(&mut card.particles, w, h, &mut card.spawn).unwrap_or(0);
            card.initialized = true;
        }
        let dt = ((now_ms - card.last_step_ms) / 1000.0).clamp(0.0, 0.05) as f32;
        card.last_step_ms = now_ms;
        let (is_dissolving, dissolve_p, reform_p) = transition_state(card, now_ms);
        let input = DustStepInput {
            width: w,
            height: h,
            dt,
            is_dissolving,
            dissolve_progress: dissolve_p,
            reform_progress: reform_p,
        };
        dust_particles_step(&mut card.particles[..card.count], &input, &mut card.spawn);
        Some(&card.particles[..card.count])
    }
}

#[cfg(windows)]
fn draw_particles(
    cx: &DrawCx<'_>,
    particles: &[DustParticle],
    origin_px: (f32, f32),
) -> windows::core::Result<()> {
    let s = cx.scale;
    for p in particles {
        if p.alpha <= 0.01 {
            continue;
        }
        let tint = TINTS[usize::from(p.tint_index) % TINTS.len()];
        let alpha = (p.alpha * 255.0).clamp(0.0, 255.0) as u8;
        cx.circle(
            (origin_px.0 + p.x * s, origin_px.1 + p.y * s),
            p.radius * s,
            Color(tint[0], tint[1], tint[2], alpha),
        )?;
    }
    Ok(())
}

fn transition_state(card: &mut CardDust, now_ms: f64) -> (bool, f64, f64) {
    if let Some(start) = card.dissolve_start {
        let p = ((now_ms - start) / DISSOLVE_MS).clamp(0.0, 1.0);
        if p >= 1.0 {
            card.dissolve_start = None;
            card.dissolved = true;
        }
        return (true, p, 1.0);
    }
    if let Some(start) = card.reform_start {
        let p = ((now_ms - start) / REFORM_MS).clamp(0.0, 1.0);
        if p >= 1.0 {
            card.reform_start = None;
            card.dissolved = false;
        }
        return (false, 0.0, p);
    }
    (false, 0.0, 1.0)
}
