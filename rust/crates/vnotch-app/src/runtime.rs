//! Notch interaction state: expansion, page-size and banner tweens, greeting overlay, hover hysteresis and the
//! per-frame scene.

use std::time::Instant;

use vnotch_core::platform::shell_state::HoverState;

use crate::anim::Tween;
use crate::banner::{BannerOutline, Geometry, Morph};
use crate::draw::LocalTime;
#[cfg(windows)]
use crate::gfx::Gfx;
use crate::gfx::{PillMotion, Scene};
use crate::glass::GlassLook;

/// Gap between the screen top and the dynamic island (`DynamicIslandTopMargin`), in DIPs.
pub const ISLAND_TOP_MARGIN_DIP: f64 = 8.0;
/// Duration of the crossfade between the default and glass skins, in milliseconds.
const SKIN_FADE_MS: f64 = 400.0;

/// Notch geometry and behavior taken from the settings, in DIPs unless noted.
#[derive(Debug, Clone, Copy)]
pub struct Metrics {
    /// Collapsed width.
    pub width: f64,
    /// Collapsed height.
    pub height: f64,
    /// Collapsed bottom corner radius.
    pub radius: f64,
    /// Expanded bottom corner radius.
    pub expanded_radius: f64,
    /// Hover trigger margin in pixels.
    pub hover_margin: i32,
    /// Animation speed factor from the settings (`2.0` is the stock speed).
    pub speed: f64,
    /// Whether dynamic island mode is on: a floating pill with rounded top corners and no flares.
    pub island: bool,
    /// Liquid Glass look when the glass skin is selected.
    pub glass: Option<GlassLook>,
}

impl Metrics {
    /// Distance from the screen top to the notch, in DIPs.
    #[must_use]
    pub const fn top_offset_dip(&self) -> f64 {
        if self.island {
            ISLAND_TOP_MARGIN_DIP
        } else {
            0.0
        }
    }

    /// Whether the flares joining the notch to the screen edge are shown.
    #[must_use]
    pub const fn ears(&self) -> bool {
        !self.island && self.glass.is_none()
    }
}

impl Metrics {
    /// The collapsed notch as banner cards see it.
    #[must_use]
    pub const fn geometry(&self) -> Geometry {
        Geometry {
            collapsed_width: self.width,
            collapsed_height: self.height,
            radius_collapsed: self.radius,
            expanded_radius: self.expanded_radius,
            dynamic_island: self.island,
        }
    }
}

/// Outline that replaces the expansion and banner outline while the greeting plays, in DIPs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Overlay {
    /// Outline width.
    pub width: f64,
    /// Outline height.
    pub height: f64,
    /// Bottom corner radius.
    pub radius: f64,
    /// Opacity of the content drawn inside the outline.
    pub content_alpha: f32,
    /// Opacity of the notch itself (body, glass and flares), `0..=1`.
    pub notch_alpha: f32,
}

/// A window region rectangle as `(left, top, right, bottom)` in pixels.
type Quad = (i32, i32, i32, i32);

/// The notch outline and content opacity for one moment, in DIPs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Outline {
    /// Outline width.
    pub width: f64,
    /// Outline height.
    pub height: f64,
    /// Bottom corner radius.
    pub radius: f64,
    /// Opacity of the content drawn inside the outline, `0..=1`.
    pub content_alpha: f32,
    /// Opacity of the notch itself, `0..=1`.
    pub notch_alpha: f32,
    /// Offset of the whole notch from its resting place (a dragged banner), in DIPs.
    pub offset: (f64, f64),
}

/// Mutable per-window state; owned by the window and touched only on the UI thread.
pub struct Runtime {
#[cfg(windows)]
    /// Swap chain and drawing resources; `None` until the first successful `place`.
    pub gfx: Option<Gfx>,
    /// Whether a frame message is already queued.
    pub frame_pending: bool,
    /// Whether a render error was already logged for the current device chain.
    pub render_failed: bool,
    /// DPI scale of the monitor the window sits on.
    pub scale: f64,
    /// Window left edge in screen pixels.
    pub window_left: i32,
    /// Window top edge in screen pixels.
    pub window_top: i32,
    /// Window width in pixels.
    pub window_width: i32,
    /// Window region last applied: body, left ear, right ear as `(left, top, right, bottom)`, and the bottom corner
    /// radius in pixels.
    pub region: Option<([Quad; 3], i32)>,
    /// Hover hysteresis.
    pub hover: HoverState,
    tween: Tween,
    page_width: Tween,
    page_height: Tween,
    /// Width of the folded pill in DIPs; follows what the pill shows.
    pill_width: Tween,
    /// Reduced motion, from the battery saver (C# `AnimationConfig.ReduceMotion`): expands and resizes jump.
    reduce_motion: bool,
    banner: BannerOutline,
    overlay: Option<Overlay>,
    /// Crossfade from the default skin (`0`) to the glass skin (`1`).
    skin: Tween,
    /// The look of the glass skin that is fading out after a switch back to the default skin.
    fading_look: Option<GlassLook>,
    start: Instant,
}

impl Runtime {
    /// Creates the state with the notch collapsed and the expanded size set to `page_size`.
    #[must_use]
    pub fn new(metrics: &Metrics, page_size: (f64, f64)) -> Self {
        // The skin fades in on start-up, so a glass notch never appears as a hard swap from the default one.
        let mut skin = Tween::at(0.0);
        skin.retarget(
            0.0,
            f64::from(u8::from(metrics.glass.is_some())),
            SKIN_FADE_MS,
        );
        Self {
#[cfg(windows)]
            gfx: None,
            frame_pending: false,
            render_failed: false,
            scale: 1.0,
            window_left: 0,
            window_top: 0,
            window_width: 0,
            region: None,
            hover: HoverState::new(metrics.hover_margin),
            tween: Tween::at(0.0),
            page_width: Tween::at(page_size.0),
            page_height: Tween::at(page_size.1),
            pill_width: Tween::at(metrics.width),
            reduce_motion: false,
            banner: BannerOutline::new(),
            overlay: None,
            skin,
            fading_look: None,
            start: Instant::now(),
        }
    }

    /// Monotonic milliseconds since creation.
    #[must_use]
    pub fn now_ms(&self) -> f64 {
        self.start.elapsed().as_secs_f64() * 1000.0
    }

    /// Crossfades between the default skin (`false`) and Liquid Glass (`true`) live; `leaving` is the
    /// glass look being switched away from, which keeps drawing while it fades out.
    pub fn set_glass(&mut self, enabled: bool, leaving: Option<GlassLook>) {
        let now = self.now_ms();
        self.fading_look = if enabled { None } else { leaving };
        self.skin
            .retarget(now, f64::from(u8::from(enabled)), SKIN_FADE_MS);
    }

    /// Whether the skin crossfade is currently animating.
    #[must_use]
    pub fn is_skin_animating(&self) -> bool {
        !self.skin.done(self.now_ms())
    }

    /// Whether the notch is expanded or expanding.
    #[must_use]
    pub fn is_expanded(&self) -> bool {
        self.tween.target() > 0.5
    }

    /// The expanded size the page tweens are heading to, in DIPs.
    #[must_use]
    pub fn page_target(&self) -> (f64, f64) {
        (self.page_width.target(), self.page_height.target())
    }

    /// Whether any size, banner or expansion tween is still moving.
    #[must_use]
    pub fn animating(&self) -> bool {
        let now = self.now_ms();
        self.expanding() || !self.banner.done(now) || !self.skin.done(now)
    }

    /// Whether the notch is expanding, collapsing or resizing between pages (C# `_isAnimating`).
    #[must_use]
    pub fn expanding(&self) -> bool {
        let now = self.now_ms();
        !(self.tween.done(now)
            && self.page_width.done(now)
            && self.page_height.done(now)
            && self.pill_width.done(now))
    }

    /// Whether a banner has finished collapsing back into the notch.
    #[must_use]
    pub fn banner_closed(&self) -> bool {
        self.banner.closed(self.now_ms())
    }

    fn duration_ms(metrics: &Metrics) -> f64 {
        (400.0 / (metrics.speed / 2.0).max(0.25)).clamp(120.0, 1000.0)
    }

    /// How long an expand, collapse or resize takes: none under reduced motion, when the notch jumps (C#
    /// `Animation.cs` sets the width at once).
    fn motion_ms(&self, metrics: &Metrics) -> f64 {
        if self.reduce_motion {
            0.0
        } else {
            Self::duration_ms(metrics)
        }
    }

    /// Sets reduced motion on or off; the next expand, collapse or resize follows it.
    pub const fn set_reduce_motion(&mut self, on: bool) {
        self.reduce_motion = on;
    }

    /// Starts expanding or collapsing; no-op when already heading there.
    pub fn set_expanded(&mut self, expanded: bool, metrics: &Metrics) {
        if self.is_expanded() == expanded {
            return;
        }
        self.tween.retarget(
            self.now_ms(),
            if expanded { 1.0 } else { 0.0 },
            self.motion_ms(metrics),
        );
    }

    /// Animates the expanded size to `size` (DIPs) after a page switch.
    pub fn set_page_size(&mut self, size: (f64, f64), metrics: &Metrics) {
        let (now, duration) = (self.now_ms(), self.motion_ms(metrics));
        self.page_width.retarget(now, size.0, duration);
        self.page_height.retarget(now, size.1, duration);
    }

    /// Animates the folded pill to `width` DIPs when its content changed; no-op when already heading there.
    pub fn set_pill_width(&mut self, width: f64, metrics: &Metrics) {
        if (self.pill_width.target() - width).abs() < 0.5 {
            return;
        }
        let duration = self.motion_ms(metrics) * 0.75;
        self.pill_width.retarget(self.now_ms(), width, duration);
    }

    /// Morphs the outline as a banner step asks.
    pub fn morph_banner(&mut self, morph: Morph) {
        let now = self.now_ms();
        self.banner.apply(now, morph);
    }

    /// Drops the banner shape at once, without a morph.
    pub const fn cancel_banner(&mut self) {
        self.banner.cancel();
    }

    /// Moves the whole notch by `offset` DIPs while a banner is dragged.
    pub const fn set_banner_offset(&mut self, offset: (f64, f64)) {
        self.banner.set_offset(offset);
    }

    /// Replaces the outline with `overlay` (the greeting), or restores the normal outline with `None`.
    pub fn set_overlay(&mut self, overlay: Option<Overlay>) {
        self.overlay = overlay;
    }

    /// The outline and content opacity at this moment.
    #[must_use]
    pub fn outline(&self, metrics: &Metrics) -> Outline {
        if let Some(o) = self.overlay {
            return Outline {
                width: o.width,
                height: o.height,
                radius: o.radius,
                content_alpha: o.content_alpha,
                notch_alpha: o.notch_alpha,
                offset: (0.0, 0.0),
            };
        }
        let now = self.now_ms();
        let p = self.tween.value(now);
        let page_width = lerp(self.pill_width.value(now), self.page_width.value(now), p);
        let page_height = lerp(metrics.height, self.page_height.value(now), p);
        let page_radius = lerp(metrics.radius, metrics.expanded_radius, p);
        let page_alpha = ((p - 0.55) / 0.45).clamp(0.0, 1.0) as f32;
        let ((width, height, radius), banner) = self
            .banner
            .blend(now, (page_width, page_height, page_radius));
        Outline {
            width,
            height,
            radius,
            content_alpha: if banner { 1.0 } else { page_alpha },
            notch_alpha: 1.0,
            offset: self.banner.offset(),
        }
    }

    /// Current notch size in physical pixels as `(width, height)`.
    #[must_use]
    pub fn shape_px(&self, metrics: &Metrics) -> (f64, f64) {
        let o = self.outline(metrics);
        (o.width * self.scale, o.height * self.scale)
    }

    /// Current offset of the notch from its resting place in physical pixels as `(x, y)`.
    #[must_use]
    pub fn offset_px(&self, metrics: &Metrics) -> (f64, f64) {
        let o = self.outline(metrics);
        (o.offset.0 * self.scale, o.offset.1 * self.scale)
    }

    /// Builds the frame to draw now.
    #[must_use]
    pub fn scene(&self, metrics: &Metrics) -> Scene {
        let o = self.outline(metrics);
        let now = self.now_ms();
        Scene {
            width: (o.width * self.scale) as f32,
            height: (o.height * self.scale) as f32,
            radius: (o.radius * self.scale) as f32,
            content_alpha: o.content_alpha,
            notch_alpha: o.notch_alpha,
            offset: (
                (o.offset.0 * self.scale) as f32,
                (o.offset.1 * self.scale) as f32,
            ),
            scale: self.scale as f32,
            time: LocalTime::now(),
            glass: metrics
                .glass
                .or_else(|| self.fading_look.filter(|_| self.is_skin_animating())),
            skin_mix: self.skin.value(now) as f32,
            top: (metrics.top_offset_dip() * self.scale) as f32,
            round_top: metrics.island,
            ears: metrics.ears(),
            pill: PillMotion::default(),
        }
    }
}

fn lerp(from: f64, to: f64, t: f64) -> f64 {
    from + (to - from) * t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lerp_interpolates() {
        assert!((lerp(10.0, 20.0, 0.5) - 15.0).abs() < f64::EPSILON);
    }
}
