//! The title and artist rows of the Media page as the C# `MarqueeController` drives them: each row has two
//! layers that cross-slide when the text changes (throttled to one morph per 400 ms outside track changes),
//! and text wider than the row scrolls back and forth with pauses.
//!
//! Dependency-free so it can be unit-tested natively. Times are milliseconds, distances DIPs.

/// Shortest time between two morphs of one row outside track changes.
const MORPH_THROTTLE_MS: f64 = 400.0;
/// Extra scroll past the end of overflowing text, so its last glyphs clear the row edge.
const SCROLL_PADDING: f64 = 15.0;
const PAUSE_MS: f64 = 900.0;
const MIN_TRAVEL_MS: f64 = 2200.0;
const MAX_TRAVEL_MS: f64 = 14_000.0;
const TRAVEL_MS_PER_DIP: f64 = 40.0;

/// An eased value moving between two numbers (`DoubleAnimation` with `From`/`To`).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Tween {
    from: f64,
    to: f64,
    start: f64,
    duration: f64,
    curve: Curve,
}

/// The easings of the morph.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Curve {
    QuadIn,
    ExpOut6,
}

impl Curve {
    fn at(self, t: f64) -> f64 {
        match self {
            Self::QuadIn => t * t,
            Self::ExpOut6 => {
                let ease_in = |x: f64| ((6.0 * x).exp() - 1.0) / (6.0_f64.exp() - 1.0);
                1.0 - ease_in(1.0 - t)
            }
        }
    }
}

impl Tween {
    const fn rest(value: f64) -> Self {
        Self {
            from: value,
            to: value,
            start: 0.0,
            duration: 0.0,
            curve: Curve::QuadIn,
        }
    }

    fn value(&self, now: f64) -> f64 {
        if self.duration <= 0.0 || now >= self.start + self.duration {
            return self.to;
        }
        if now <= self.start {
            return self.from;
        }
        let t = (now - self.start) / self.duration;
        self.from + (self.to - self.from) * self.curve.at(t)
    }
}

/// The repeating scroll of overflowing text (`StartMarqueeAnimation`): pause, scroll left, pause, scroll
/// back, pause.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Scroll {
    start: f64,
    distance: f64,
}

impl Scroll {
    fn travel(self) -> f64 {
        (self.distance * TRAVEL_MS_PER_DIP).clamp(MIN_TRAVEL_MS, MAX_TRAVEL_MS)
    }

    fn offset(self, now: f64) -> f64 {
        let travel = self.travel();
        let cycle = 3.0 * PAUSE_MS + 2.0 * travel;
        let t = (now - self.start).max(0.0) % cycle;
        if t < PAUSE_MS {
            0.0
        } else if t < PAUSE_MS + travel {
            -self.distance * (t - PAUSE_MS) / travel
        } else if t < 2.0 * PAUSE_MS + travel {
            -self.distance
        } else if t < 2.0 * PAUSE_MS + 2.0 * travel {
            -self.distance * (1.0 - (t - 2.0 * PAUSE_MS - travel) / travel)
        } else {
            0.0
        }
    }
}

/// One of a row's two layers.
#[derive(Debug, Clone, PartialEq)]
struct Layer {
    text: String,
    width: f64,
    opacity: Tween,
    slide: Tween,
    scroll: Option<Scroll>,
}

impl Layer {
    fn view(&self, now: f64) -> LayerView<'_> {
        LayerView {
            text: &self.text,
            opacity: self.opacity.value(now).clamp(0.0, 1.0),
            offset: self.slide.value(now) + self.scroll.map_or(0.0, |s| s.offset(now)),
        }
    }

    fn new(text: String, width: f64, opacity: f64) -> Self {
        Self {
            text,
            width,
            opacity: Tween::rest(opacity),
            slide: Tween::rest(0.0),
            scroll: None,
        }
    }
}

/// What to draw for one layer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayerView<'a> {
    /// Text.
    pub text: &'a str,
    /// Opacity.
    pub opacity: f64,
    /// Horizontal offset from the row's left edge in DIPs (morph slide plus scroll).
    pub offset: f64,
}

/// One text row with its two layers.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    layers: [Layer; 2],
    active: usize,
    last_text: String,
    last_morph: Option<f64>,
    pending: Option<(String, f64)>,
}

impl Row {
    /// A row showing `text` (measured `width` DIPs) without animation.
    #[must_use]
    pub fn new(text: &str, width: f64) -> Self {
        Self {
            layers: [
                Layer::new(text.to_owned(), width, 1.0),
                Layer::new(String::new(), 0.0, 0.0),
            ],
            active: 0,
            last_text: text.to_owned(),
            last_morph: None,
            pending: None,
        }
    }

    /// The text the row shows or is about to show.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.last_text
    }

    /// Morphs to `text` now (track change: both rows swap on the same frame).
    #[allow(
        clippy::too_many_arguments,
        reason = "Mirrors the C# MarqueeController call; width and visible are the two measurements of one text"
    )]
    pub fn transition(&mut self, text: &str, width: f64, visible: f64, now: f64) {
        self.pending = None;
        self.apply(text, width, visible, now);
    }

    /// Morphs to `text`, deferring it while the previous morph is under 400 ms old (C# `UpdateTitleText`).
    #[allow(
        clippy::too_many_arguments,
        reason = "Mirrors the C# MarqueeController call; width and visible are the two measurements of one text"
    )]
    pub fn update(&mut self, text: &str, width: f64, visible: f64, now: f64) {
        if text == self.last_text {
            self.pending = None;
            return;
        }
        let remaining = self
            .last_morph
            .map_or(0.0, |at| MORPH_THROTTLE_MS - (now - at));
        if remaining > 0.0 {
            self.pending = Some((text.to_owned(), width));
            return;
        }
        self.apply(text, width, visible, now);
    }

    /// Applies a deferred text once its throttle has passed.
    pub fn tick(&mut self, visible: f64, now: f64) {
        let due = self
            .last_morph
            .is_none_or(|at| now - at >= MORPH_THROTTLE_MS);
        if !due {
            return;
        }
        if let Some((text, width)) = self.pending.take()
            && text != self.last_text
        {
            self.apply(&text, width, visible, now);
        }
    }

    /// Whether the row moves at `now`: a morph runs or waits for its throttle, or the active layer scrolls.
    #[must_use]
    pub fn animating(&self, now: f64) -> bool {
        self.pending.is_some()
            || self.layers.iter().enumerate().any(|(i, l)| {
                (i == self.active && l.scroll.is_some())
                    || now < l.opacity.start + l.opacity.duration
                    || now < l.slide.start + l.slide.duration
            })
    }

    /// Restarts the active layer's scroll from the start (C# `RefreshMediaMarquee`).
    pub fn restart_scroll(&mut self, visible: f64, now: f64) {
        let layer = &mut self.layers[self.active];
        layer.scroll = scroll_for(layer.width, visible, now);
    }

    /// Stops every scroll and deferred text (C# `MarqueeController.Stop`).
    pub fn stop(&mut self) {
        self.pending = None;
        for layer in &mut self.layers {
            layer.scroll = None;
        }
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "Mirrors the C# MarqueeController call; width and visible are the two measurements of one text"
    )]
    #[allow(
        clippy::too_many_lines,
        reason = "One morph sets both layers' tweens together"
    )]
    fn apply(&mut self, text: &str, width: f64, visible: f64, now: f64) {
        self.pending = None;
        text.clone_into(&mut self.last_text);
        self.last_morph = Some(now);
        let current = self.active;
        let next = 1 - current;
        let current_opacity = self.layers[current].opacity.value(now).clamp(0.0, 1.0);
        let outgoing = &mut self.layers[current];
        outgoing.opacity = Tween {
            from: current_opacity,
            to: 0.0,
            start: now,
            duration: 350.0,
            curve: Curve::QuadIn,
        };
        outgoing.slide = Tween {
            from: 0.0,
            to: -18.0,
            start: now,
            duration: 400.0,
            curve: Curve::QuadIn,
        };
        let incoming = &mut self.layers[next];
        text.clone_into(&mut incoming.text);
        incoming.width = width;
        incoming.opacity = Tween {
            from: 0.0,
            to: 1.0,
            start: now + 70.0,
            duration: 500.0,
            curve: Curve::ExpOut6,
        };
        incoming.slide = Tween {
            from: 20.0,
            to: 0.0,
            start: now,
            duration: 600.0,
            curve: Curve::ExpOut6,
        };
        incoming.scroll = scroll_for(width, visible, now);
        self.active = next;
    }

    /// The two layers at `now`, outgoing first.
    #[must_use]
    pub fn layers(&self, now: f64) -> [LayerView<'_>; 2] {
        let inactive = 1 - self.active;
        [
            self.layers[inactive].view(now),
            self.layers[self.active].view(now),
        ]
    }
}

/// The scroll of text `width` DIPs wide in a row `visible` DIPs wide; `None` when it fits.
fn scroll_for(width: f64, visible: f64, now: f64) -> Option<Scroll> {
    let distance = width - visible + SCROLL_PADDING;
    (width > visible && distance > 1.0).then_some(Scroll {
        start: now,
        distance,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_text_does_not_scroll() {
        let mut row = Row::new("A", 20.0);
        row.transition("Short", 50.0, 194.0, 0.0);
        assert!((row.layers(1000.0)[1].offset).abs() < 1e-9);
    }

    #[test]
    fn long_text_scrolls_with_pauses() {
        let mut row = Row::new("", 0.0);
        row.transition("Long", 300.0, 194.0, 0.0);
        let distance = 300.0 - 194.0 + 15.0;
        let travel = (distance * 40.0_f64).clamp(2200.0, 14_000.0);
        assert!((row.layers(800.0)[1].offset).abs() < 1e-9);
        let mid = row.layers(900.0 + travel / 2.0)[1].offset;
        assert!((mid + distance / 2.0).abs() < 1e-6);
        let held = row.layers(900.0 + travel + 500.0)[1].offset;
        assert!((held + distance).abs() < 1e-6);
        let cycle = 3.0 * 900.0 + 2.0 * travel;
        assert!((row.layers(cycle + 100.0)[1].offset).abs() < 1e-9);
    }

    #[test]
    fn morph_crossfades_and_slides() {
        let mut row = Row::new("Old", 30.0);
        row.transition("New", 30.0, 194.0, 1000.0);
        let [out, inc] = row.layers(1000.0);
        assert_eq!(out.text, "Old");
        assert_eq!(inc.text, "New");
        assert!((inc.offset - 20.0).abs() < 1e-9);
        assert!(inc.opacity.abs() < 1e-9);
        let [out, inc] = row.layers(1700.0);
        assert!(out.opacity.abs() < 1e-9);
        assert!((inc.opacity - 1.0).abs() < 1e-3);
        assert!(inc.offset.abs() < 1e-3);
    }

    #[test]
    fn updates_are_throttled() {
        let mut row = Row::new("A", 10.0);
        row.update("B", 10.0, 194.0, 0.0);
        row.update("C", 10.0, 194.0, 100.0);
        assert_eq!(row.text(), "B");
        row.tick(194.0, 300.0);
        assert_eq!(row.text(), "B");
        row.tick(194.0, 400.0);
        assert_eq!(row.text(), "C");
    }

    #[test]
    fn outgoing_scroll_does_not_keep_a_short_text_animating() {
        let mut row = Row::new("", 0.0);
        row.transition("Long", 300.0, 194.0, 0.0);
        assert!(row.animating(5000.0));
        row.transition("Short", 50.0, 194.0, 10_000.0);
        assert!(row.animating(10_100.0));
        assert!(!row.animating(10_700.0));
    }

    #[test]
    fn same_text_cancels_pending() {
        let mut row = Row::new("A", 10.0);
        row.update("B", 10.0, 194.0, 0.0);
        row.update("C", 10.0, 194.0, 100.0);
        row.update("B", 10.0, 194.0, 200.0);
        row.tick(194.0, 500.0);
        assert_eq!(row.text(), "B");
    }
}
