//! Time-based tweening with the Apple-style ease-out curve used by the notch.

/// `cubic-bezier(0.32, 0.72, 0, 1)` evaluated at progress `t` in `[0, 1]`.
#[must_use]
pub fn ease_out(t: f64) -> f64 {
    cubic_bezier([0.32, 0.72, 0.0, 1.0], t)
}

/// The CSS `cubic-bezier(x1, y1, x2, y2)` curve, given as `[x1, y1, x2, y2]`, evaluated at progress `t` in `[0, 1]`.
#[must_use]
pub fn cubic_bezier(curve: [f64; 4], t: f64) -> f64 {
    let [x1, y1, x2, y2] = curve;
    let t = t.clamp(0.0, 1.0);
    let bez = |a: f64, b: f64, s: f64| {
        let inv = 1.0 - s;
        3.0 * inv * inv * s * a + 3.0 * inv * s * s * b + s * s * s
    };
    let (mut lo, mut hi) = (0.0_f64, 1.0_f64);
    let mut s = t;
    for _ in 0..24 {
        let x = bez(x1, x2, s);
        if (x - t).abs() < 1e-6 {
            break;
        }
        if x < t {
            lo = s;
        } else {
            hi = s;
        }
        s = f64::midpoint(lo, hi);
    }
    bez(y1, y2, s)
}

/// A retargetable tween of one scalar between `0.0` and `1.0` (or any pair of values).
#[derive(Debug, Clone, Copy)]
pub struct Tween {
    from: f64,
    to: f64,
    start_ms: f64,
    duration_ms: f64,
}

impl Tween {
    /// A tween resting at `value`.
    #[must_use]
    pub const fn at(value: f64) -> Self {
        Self {
            from: value,
            to: value,
            start_ms: 0.0,
            duration_ms: 0.0,
        }
    }

    /// Current value at `now_ms`.
    #[must_use]
    pub fn value(&self, now_ms: f64) -> f64 {
        if self.duration_ms <= 0.0 {
            return self.to;
        }
        let t = (now_ms - self.start_ms) / self.duration_ms;
        self.from + (self.to - self.from) * ease_out(t)
    }

    /// Whether the tween has reached its target.
    #[must_use]
    pub fn done(&self, now_ms: f64) -> bool {
        self.duration_ms <= 0.0 || now_ms - self.start_ms >= self.duration_ms
    }

    /// Starts moving from the current value towards `to` over `duration_ms`.
    pub fn retarget(&mut self, now_ms: f64, to: f64, duration_ms: f64) {
        self.from = self.value(now_ms);
        self.to = to;
        self.start_ms = now_ms;
        self.duration_ms = duration_ms;
    }

    /// The value the tween is heading to.
    #[must_use]
    pub const fn target(&self) -> f64 {
        self.to
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ease_out_hits_endpoints_and_is_monotonic() {
        assert!(ease_out(0.0).abs() < 1e-6);
        assert!((ease_out(1.0) - 1.0).abs() < 1e-6);
        let mut prev = 0.0;
        for i in 1..=100 {
            let v = ease_out(f64::from(i) / 100.0);
            assert!(v >= prev - 1e-9);
            prev = v;
        }
    }

    #[test]
    fn cubic_bezier_linear_is_identity() {
        for i in 0..=10 {
            let t = f64::from(i) / 10.0;
            assert!((cubic_bezier([0.0, 0.0, 1.0, 1.0], t) - t).abs() < 1e-5);
        }
    }

    #[test]
    fn ease_out_front_loads_motion() {
        assert!(ease_out(0.25) > 0.5);
    }

    #[test]
    fn retarget_continues_from_current_value() {
        let mut tw = Tween::at(0.0);
        tw.retarget(0.0, 1.0, 400.0);
        let mid = tw.value(100.0);
        assert!(mid > 0.0 && mid < 1.0);
        tw.retarget(100.0, 0.0, 400.0);
        assert!((tw.value(100.0) - mid).abs() < 1e-9);
        assert!(tw.done(500.0));
        assert!(tw.value(500.0).abs() < 1e-9);
    }
}
