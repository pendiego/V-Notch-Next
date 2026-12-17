//! Notch interaction state: expansion, page-size and banner tweens, greeting overlay, hover hysteresis and the
//! per-frame scene.

use std::time::Instant;

use vnotch_core::platform::shell_state::HoverState;

use crate::easing::{APPLE_OUT, Anim, Ease, Motion};
use crate::banner::{BannerOutline, Geometry, Morph};

/// Gap between the screen top and the dynamic island (`DynamicIslandTopMargin`), in DIPs.
pub const ISLAND_TOP_MARGIN_DIP: f64 = 8.0;

/// Expand, and page switch resize: `_dur500` on `_easeAppleOut` (`MainWindow.Animation.cs`, `AnimateExpandedShell`).
const EXPAND_MS: f64 = 500.0;
/// Collapse: `_dur500` on `_easeExpOut6` (`CreateCollapsePlan`), front-loaded so the content is gone at once.
const COLLAPSE: (f64, Ease) = (500.0, Ease::ExpOut(6.0));
/// Corner radius morph (`AnimateCornerRadius`): 400 ms on `_easeExpOut6`, apart from the size.
const RADIUS: (f64, Ease) = (400.0, Ease::ExpOut(6.0));
/// Nav and status rows' reveal and exit (`AnimateStatusBarReveal`): `_easeExpOut5`.
const CHROME_SHOW: (f64, Ease) = (340.0, Ease::ExpOut(5.0));
const CHROME_HIDE: (f64, Ease) = (220.0, Ease::ExpOut(5.0));
/// The settings gear starts 56 ms later and pops in with `_easeBackOut022` (scale 0.86 to 1, 460 ms).
const GEAR_DELAY_MS: f64 = 56.0;
const GEAR_POP_SHOW: (f64, Ease) = (460.0, Ease::BackOut(0.22));
const GEAR_POP_HIDE: (f64, Ease) = (200.0, Ease::BackOut(0.22));
/// How far the rows slide down while revealing, and how far the page rises (`restY` -6, `mediaStartY` 10).
const CHROME_SLIDE_DIP: f64 = 6.0;
const PAGE_SLIDE_DIP: f64 = 10.0;
/// Hover grow of the folded pill (`NotchHoverScaleX`): spring in over 500 ms, quad-out back over 350 ms.
const HOVER_SCALE: f64 = 0.08;
const HOVER_IN: (f64, Ease) = (500.0, Ease::Spring);
const HOVER_OUT: (f64, Ease) = (350.0, Ease::QuadOut);
/// Auto-hide slide and fade (`NotchReveal*DurationMs`, `NotchHide*DurationMs`): cubic out in, cubic in out.
const VIS_SHOW: (f64, Ease) = (350.0, Ease::CubicOut);
const VIS_HIDE: (f64, Ease) = (250.0, Ease::CubicIn);
/// The fade is shorter than the slide (300 against 350 ms in, 220 against 250 ms out).
const VIS_FADE_SPAN: f64 = 0.87;
/// Extra distance past the notch's height the hidden notch slides up (`NotchVisibilitySlideDistance`).
const VIS_SLIDE_EXTRA_DIP: f64 = 10.0;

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
    /// Whether the Liquid Glass skin is on: no flares, a translucent body.
    pub glass: bool,
}

/// `base_ms` at the settings' animation speed (`2.0` is stock), clamped to 0.3x..2.5x of the base.
#[must_use]
pub fn speed_ms(base_ms: f64, speed: f64) -> f64 {
    (base_ms / (speed / 2.0).max(0.25)).clamp(base_ms * 0.3, base_ms * 2.5)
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

    /// Whether the flares joining the notch to the screen edge are shown: not on the island and not on the glass
    /// skin, whose body is one plain panel.
    #[must_use]
    pub const fn ears(&self) -> bool {
        !self.island && !self.glass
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

/// The part of the open shell that moves apart from its outline, at one moment, in DIPs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reveal {
    /// Vertical offset of the page: it rises in while expanding and sinks out while collapsing.
    pub page_dy: f64,
    /// Opacity of the navigation and status rows.
    pub chrome_alpha: f32,
    /// Vertical offset of the rows: they slide down into place.
    pub chrome_dy: f64,
    /// Opacity of the settings gear, which follows the rows a little late.
    pub gear_alpha: f32,
    /// Scale of the settings gear.
    pub gear_scale: f32,
    /// Width factor of the folded pill while the pointer rests on it.
    pub hover_scale: f64,
    /// How much of the notch is on screen: `1` shown, `0` slid up out of the screen.
    pub shown: f64,
    /// Opacity of the notch while it slides, which fades a little ahead of the slide.
    pub shown_alpha: f32,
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
    tween: Motion,
    page_width: Motion,
    page_height: Motion,
    /// Width of the folded pill in DIPs; follows what the pill shows.
    pill_width: Motion,
    /// Bottom corner radius, tweened apart from the size (`AnimateCornerRadius`).
    radius: Motion,
    /// Reveal of the navigation and status rows, `0` to `1`.
    chrome: Motion,
    /// The gear's opacity and pop, `0` to `1`, each on its own clock.
    gear_fade: Motion,
    gear_pop: Motion,
    /// Hover grow of the folded pill, `0` to `1`.
    hover_grow: Motion,
    /// Auto-hide slide and fade, `1` shown.
    shown: Motion,
    /// Reduced motion, from the battery saver (C# `AnimationConfig.ReduceMotion`): expands and resizes jump.
    reduce_motion: bool,
    banner: BannerOutline,
    overlay: Option<Overlay>,
    start: Instant,
}

impl Runtime {
    /// Creates the state with the notch collapsed and the expanded size set to `page_size`.
    #[must_use]
    pub fn new(metrics: &Metrics, page_size: (f64, f64)) -> Self {
        Self {
            scale: 1.0,
            window_left: 0,
            window_top: 0,
            window_width: 0,
            region: None,
            hover: HoverState::new(metrics.hover_margin),
            tween: Motion::at(0.0),
            page_width: Motion::at(page_size.0),
            page_height: Motion::at(page_size.1),
            pill_width: Motion::at(metrics.width),
            radius: Motion::at(metrics.radius),
            chrome: Motion::at(0.0),
            gear_fade: Motion::at(0.0),
            gear_pop: Motion::at(0.0),
            hover_grow: Motion::at(0.0),
            shown: Motion::at(1.0),
            reduce_motion: false,
            banner: BannerOutline::new(),
            overlay: None,
            start: Instant::now(),
        }
    }

    /// Monotonic milliseconds since creation.
    #[must_use]
    pub fn now_ms(&self) -> f64 {
        self.start.elapsed().as_secs_f64() * 1000.0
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
        self.expanding() || !self.banner.done(now)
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

    /// `base_ms` at the settings' animation speed (`2.0` is stock), or `0` under reduced motion, when the notch
    /// jumps (C# `Animation.cs` sets the width at once).
    fn ms(&self, base_ms: f64, metrics: &Metrics) -> f64 {
        if self.reduce_motion {
            0.0
        } else {
            speed_ms(base_ms, metrics.speed)
        }
    }

    /// A `(duration, curve)` pair at the settings' speed.
    fn timing(&self, (base_ms, ease): (f64, Ease), metrics: &Metrics) -> (f64, Ease) {
        (self.ms(base_ms, metrics), ease)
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
        let now = self.now_ms();
        let (to, timing) = if expanded {
            (1.0, (EXPAND_MS, APPLE_OUT))
        } else {
            (0.0, COLLAPSE)
        };
        self.tween.retarget(now, to, self.timing(timing, metrics));
        let radius = if expanded {
            metrics.expanded_radius
        } else {
            metrics.radius
        };
        self.radius.retarget(now, radius, self.timing(RADIUS, metrics));
        let (chrome, pop) = if expanded {
            (CHROME_SHOW, GEAR_POP_SHOW)
        } else {
            (CHROME_HIDE, GEAR_POP_HIDE)
        };
        let delay = if expanded { GEAR_DELAY_MS } else { 0.0 };
        let chrome = self.timing(chrome, metrics);
        self.chrome.retarget(now, to, chrome);
        let fade = Anim::new(0.0, to, chrome.0, chrome.1).delayed(delay * f64::from(chrome.0 > 0.0));
        self.gear_fade.to(now, to, fade);
        let (pop_ms, pop_ease) = self.timing(pop, metrics);
        let pop = Anim::new(0.0, to, pop_ms, pop_ease).delayed(delay * f64::from(pop_ms > 0.0));
        self.gear_pop.to(now, to, pop);
        // The pill springs back as the expansion starts; the grow scales out with the panel's progress.
        self.set_hover(false, metrics);
    }

    /// Animates the expanded size to `size` (DIPs) after a page switch: the same clock as the expand.
    pub fn set_page_size(&mut self, size: (f64, f64), metrics: &Metrics) {
        let (now, timing) = (
            self.now_ms(),
            self.timing((EXPAND_MS, APPLE_OUT), metrics),
        );
        self.page_width.retarget(now, size.0, timing);
        self.page_height.retarget(now, size.1, timing);
    }

    /// Animates the folded pill to `width` DIPs when its content changed; no-op when already heading there.
    pub fn set_pill_width(&mut self, width: f64, metrics: &Metrics) {
        if (self.pill_width.target() - width).abs() < 0.5 {
            return;
        }
        let timing = self.timing((EXPAND_MS * 0.6, APPLE_OUT), metrics);
        self.pill_width.retarget(self.now_ms(), width, timing);
    }

    /// The pointer rests on (or leaves) the folded pill: it grows by 8% with a spring and shrinks back.
    pub fn set_hover(&mut self, on: bool, metrics: &Metrics) {
        let to = f64::from(on);
        if (self.hover_grow.target() - to).abs() < 0.5 {
            return;
        }
        let timing = self.timing(if on { HOVER_IN } else { HOVER_OUT }, metrics);
        self.hover_grow.retarget(self.now_ms(), to, timing);
    }

    /// Slides the notch in or out of the screen (auto-hide, fullscreen hide, stay-behind reveal). `animate` off
    /// jumps there at once.
    pub fn set_shown(&mut self, shown: bool, animate: bool, metrics: &Metrics) {
        let to = f64::from(shown);
        if (self.shown.target() - to).abs() < 0.5 && (self.shown.done(self.now_ms()) || animate) {
            return;
        }
        let now = self.now_ms();
        if animate {
            let timing = self.timing(if shown { VIS_SHOW } else { VIS_HIDE }, metrics);
            self.shown.retarget(now, to, timing);
        } else {
            self.shown.set(to);
        }
    }

    /// Whether the notch has finished sliding out of the screen.
    #[must_use]
    pub fn is_hidden(&self) -> bool {
        self.shown.target() < 0.5 && self.shown.done(self.now_ms())
    }

    /// Whether the notch is shown or sliding in.
    #[must_use]
    pub fn wants_shown(&self) -> bool {
        self.shown.target() > 0.5
    }

    /// Whether a motion that does not hold the notch busy (the rows' reveal, the hover grow, the auto-hide slide)
    /// still runs, so frames keep coming.
    #[must_use]
    pub fn ambient_animating(&self) -> bool {
        let now = self.now_ms();
        !(self.radius.done(now)
            && self.chrome.done(now)
            && self.gear_fade.done(now)
            && self.gear_pop.done(now)
            && self.hover_grow.done(now)
            && self.shown.done(now))
    }

    /// The motions of the open shell's content at this moment.
    #[must_use]
    #[allow(clippy::cast_possible_truncation, reason = "opacities and scales fit in f32")]
    pub fn reveal(&self) -> Reveal {
        let now = self.now_ms();
        let p = self.tween.value(now).clamp(0.0, 1.0);
        let rising = self.is_expanded();
        let page_dy = (1.0 - p) * PAGE_SLIDE_DIP * if rising { 1.0 } else { -1.0 };
        let chrome = self.chrome.value(now).clamp(0.0, 1.0);
        let pop = self.gear_pop.value(now);
        Reveal {
            page_dy,
            chrome_alpha: chrome as f32,
            chrome_dy: -(1.0 - chrome) * CHROME_SLIDE_DIP,
            gear_alpha: self.gear_fade.value(now).clamp(0.0, 1.0) as f32,
            gear_scale: (0.86 + 0.14 * pop) as f32,
            hover_scale: 1.0 + HOVER_SCALE * self.hover_grow.value(now),
            shown: self.shown.value(now),
            shown_alpha: (self.shown.value(now) / VIS_FADE_SPAN).clamp(0.0, 1.0) as f32,
        }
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
        // Settled, the radius follows the settings; mid-morph it follows its own tween.
        let page_radius = if self.radius.done(now) {
            lerp(metrics.radius, metrics.expanded_radius, self.tween.target())
        } else {
            self.radius.value(now)
        };
        // The content fades on the shell's own curve (C# fades `ExpandedContent` over the same 500 ms), and the
        // shell's clip reveals it as the panel grows.
        let page_alpha = p.clamp(0.0, 1.0) as f32;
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
