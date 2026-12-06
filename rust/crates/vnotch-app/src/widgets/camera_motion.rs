//! The Camera page's preview morph, as C# `MainWindow.Camera` animates it.
//!
//! Opening primes the preview hidden, zoomed to 1.06 and blurred, with the camera glyph showing. The first
//! frame morphs it in over 380 ms (exponential out, exponent 6) while the glyph fades out over 320 ms after
//! 40 ms. A click while live holds the last frame and plays the 420 ms `CameraPreviewExit` storyboard.

use crate::easing::{Anim, Ease};

const ZOOM_PRIMED: f64 = 1.06;
const ZOOM_EXIT: f64 = 1.04;
const MORPH_IN_MS: f64 = 380.0;
const OVERLAY_OUT_MS: f64 = 320.0;
const OVERLAY_DELAY_MS: f64 = 40.0;
const EXIT_MS: f64 = 420.0;
const MORPH_EASE: Ease = Ease::ExpOut(6.0);

/// What the preview looks like at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PreviewLook {
    /// Opacity of the live image.
    pub opacity: f64,
    /// Zoom of the image around the well centre.
    pub zoom: f64,
    /// Blur as a fraction of the full 16-DIP radius.
    pub blur: f64,
    /// Opacity of the camera glyph overlay.
    pub overlay: f64,
    /// Whether the glyph overlay is shown at all.
    pub overlay_shown: bool,
    /// Whether the "No camera detected" overlay is shown.
    pub error: bool,
}

impl PreviewLook {
    /// The resting look: no image, glyph shown (`ResetCameraPreviewVisuals(1, Visible)`).
    pub const REST: Self = Self {
        opacity: 0.0,
        zoom: ZOOM_PRIMED,
        blur: 1.0,
        overlay: 1.0,
        overlay_shown: true,
        error: false,
    };

    /// After a safe stop: no image and no glyph (`ResetCameraPreviewVisuals(0, Collapsed)`).
    const STOPPED: Self = Self {
        overlay: 0.0,
        overlay_shown: false,
        ..Self::REST
    };
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Phase {
    /// Static look.
    Still(PreviewLook),
    /// Opening; waiting for the first frame.
    Primed,
    /// First frame shown; morphing in from `from` since `start`.
    MorphIn { start: f64, from: PreviewLook },
    /// Live preview.
    Live,
    /// Graceful stop; the held frame morphs out from `from` since `start`.
    MorphOut { start: f64, from: PreviewLook },
}

/// The preview's morph state; times are milliseconds on any monotonic clock.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PreviewMotion {
    phase: Phase,
    pending_teardown: bool,
}

impl Default for PreviewMotion {
    fn default() -> Self {
        Self {
            phase: Phase::Still(PreviewLook::REST),
            pending_teardown: false,
        }
    }
}

impl PreviewMotion {
    /// The look at `now`.
    #[must_use]
    pub fn look(&self, now: f64) -> PreviewLook {
        match self.phase {
            Phase::Still(look) => look,
            Phase::Primed => PreviewLook::REST,
            Phase::MorphIn { start, from } => morph_in(from, now - start),
            Phase::Live => PreviewLook {
                opacity: 1.0,
                zoom: 1.0,
                blur: 0.0,
                overlay: 0.0,
                overlay_shown: false,
                error: false,
            },
            Phase::MorphOut { start, from } => morph_out(from, now - start),
        }
    }

    /// Whether new camera frames should replace the shown one (`SuspendPresentation` stops them).
    #[must_use]
    pub const fn accepts_frames(&self) -> bool {
        !self.pending_teardown
            && matches!(
                self.phase,
                Phase::Primed | Phase::MorphIn { .. } | Phase::Live
            )
    }

    /// Whether the last uploaded frame is still on screen and must be kept.
    #[must_use]
    pub const fn holds_frame(&self) -> bool {
        matches!(
            self.phase,
            Phase::MorphIn { .. } | Phase::Live | Phase::MorphOut { .. }
        )
    }

    /// Whether a stop is animating; clicks are ignored meanwhile (`_camera.IsStopping`).
    #[must_use]
    pub const fn is_stopping(&self) -> bool {
        matches!(self.phase, Phase::MorphOut { .. })
    }

    /// Whether the look still changes over time.
    #[must_use]
    pub const fn is_animating(&self) -> bool {
        matches!(self.phase, Phase::MorphIn { .. } | Phase::MorphOut { .. })
    }

    /// Opening: hide the image, zoom and blur it, show the glyph and clear any error (`PrimeCameraPreviewMorphIn`).
    pub const fn prime(&mut self) {
        self.phase = Phase::Primed;
        self.pending_teardown = false;
    }

    /// A frame reached the screen; the first one after opening starts the morph in.
    pub fn frame_presented(&mut self, now: f64) {
        if self.phase == Phase::Primed {
            self.phase = Phase::MorphIn {
                start: now,
                from: PreviewLook::REST,
            };
        }
    }

    /// A click stopped the live preview: hold the frame and play the exit storyboard from the current look.
    pub fn begin_stop(&mut self, now: f64) {
        let mut from = self.look(now);
        from.overlay_shown = true;
        from.error = false;
        self.phase = Phase::MorphOut { start: now, from };
    }

    /// The capture failed or could not open: drop the image and the glyph and show the error overlay.
    pub const fn fail(&mut self) {
        self.phase = Phase::Still(PreviewLook {
            error: true,
            ..PreviewLook::STOPPED
        });
        self.pending_teardown = false;
    }

    /// The page closes for good (the camera tab was hidden): stop and reset to the resting look at once.
    pub const fn reset(&mut self) {
        self.phase = Phase::Still(PreviewLook::REST);
        self.pending_teardown = false;
    }

    /// The notch collapses or another page opens: the camera stops but the look stays until
    /// [`Self::finish_teardown`], so the held frame leaves with the page (`StopCameraPreviewForViewTransition`).
    pub const fn detach(&mut self) {
        self.pending_teardown = true;
    }

    /// Completes a pending [`Self::detach`] with the resting look (`FinalizePendingCameraPreviewTeardown`).
    pub const fn finish_teardown(&mut self) {
        if self.pending_teardown {
            self.reset();
        }
    }

    /// Settles finished animations; returns whether the held frame may be released.
    pub fn tick(&mut self, now: f64) -> bool {
        match self.phase {
            Phase::MorphIn { start, .. } if now - start >= MORPH_IN_MS => {
                self.phase = Phase::Live;
                false
            }
            Phase::MorphOut { start, .. } if now - start >= EXIT_MS => {
                self.phase = Phase::Still(PreviewLook::REST);
                true
            }
            Phase::Still(_) | Phase::Primed => true,
            _ => false,
        }
    }
}

fn morph_in(from: PreviewLook, elapsed: f64) -> PreviewLook {
    let morph = |from: f64, to: f64| Anim::new(from, to, MORPH_IN_MS, MORPH_EASE).value(elapsed);
    let overlay = Anim::new(from.overlay, 0.0, OVERLAY_OUT_MS, Ease::QuadOut)
        .delayed(OVERLAY_DELAY_MS)
        .value(elapsed);
    PreviewLook {
        opacity: morph(from.opacity, 1.0),
        zoom: morph(from.zoom, 1.0),
        blur: morph(from.blur, 0.0),
        overlay,
        overlay_shown: elapsed < OVERLAY_DELAY_MS + OVERLAY_OUT_MS,
        error: false,
    }
}

/// `CameraPreviewExit`: each property holds until its begin time, then eases (exponential out, 6).
fn morph_out(from: PreviewLook, elapsed: f64) -> PreviewLook {
    let step = |from: f64, to: f64, begin: f64, duration: f64| {
        Anim::new(from, to, duration, MORPH_EASE)
            .delayed(begin)
            .value(elapsed)
    };
    PreviewLook {
        opacity: step(from.opacity, 0.0, 302.4, 117.6),
        zoom: step(from.zoom, ZOOM_EXIT, 302.4, 117.6),
        blur: step(from.blur, 1.0, 294.0, 126.0),
        overlay: step(from.overlay, 1.0, 277.2, 142.8),
        overlay_shown: true,
        error: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    #[test]
    fn opening_waits_for_the_first_frame() {
        let mut motion = PreviewMotion::default();
        motion.prime();
        assert_eq!(motion.look(1_000.0), PreviewLook::REST);
        assert!(motion.accepts_frames());
        assert!(!motion.holds_frame());
    }

    #[test]
    fn first_frame_morphs_the_preview_in() {
        let mut motion = PreviewMotion::default();
        motion.prime();
        motion.frame_presented(100.0);
        let start = motion.look(100.0);
        assert!(close(start.opacity, 0.0) && close(start.zoom, 1.06) && close(start.blur, 1.0));
        let mid = motion.look(200.0);
        assert!(mid.opacity > 0.5 && mid.zoom < 1.06 && mid.blur < 0.5);
        assert!(motion.look(130.0).overlay > 0.999, "glyph waits 40 ms");
        motion.tick(480.0);
        let live = motion.look(480.0);
        assert!(close(live.opacity, 1.0) && close(live.zoom, 1.0) && close(live.blur, 0.0));
        assert!(!live.overlay_shown);
    }

    #[test]
    fn stopping_holds_the_frame_then_fades_it() {
        let mut motion = PreviewMotion::default();
        motion.prime();
        motion.frame_presented(0.0);
        motion.tick(400.0);
        motion.begin_stop(1_000.0);
        assert!(motion.is_stopping());
        let held = motion.look(1_250.0);
        assert!(
            close(held.opacity, 1.0) && close(held.overlay, 0.0),
            "held until 277 ms"
        );
        let late = motion.look(1_419.0);
        assert!(late.opacity < 0.05 && late.overlay > 0.95 && late.zoom > 1.03);
        assert!(!motion.tick(1_300.0));
        assert!(motion.tick(1_420.0));
        assert_eq!(motion.look(1_420.0), PreviewLook::REST);
    }

    #[test]
    fn failure_hides_the_glyph_and_shows_the_error() {
        let mut motion = PreviewMotion::default();
        motion.prime();
        motion.fail();
        let look = motion.look(0.0);
        assert!(look.error && !look.overlay_shown && close(look.opacity, 0.0));
        motion.prime();
        assert!(!motion.look(0.0).error, "opening again clears the error");
    }

    #[test]
    fn detaching_keeps_the_look_until_the_teardown_finishes() {
        let mut motion = PreviewMotion::default();
        motion.prime();
        motion.frame_presented(0.0);
        motion.tick(400.0);
        motion.detach();
        assert!(!motion.accepts_frames());
        assert!(close(motion.look(500.0).opacity, 1.0));
        motion.finish_teardown();
        assert_eq!(motion.look(500.0), PreviewLook::REST);
    }
}
