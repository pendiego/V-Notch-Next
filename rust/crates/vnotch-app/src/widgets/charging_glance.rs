//! The collapsed pill's charging glance: when power is plugged in or unplugged the pill shows the
//! status ("Charging", "Fully charged", "On battery"), the percentage, the power draw and a small
//! battery for three seconds (C# `MainWindow.Battery` `ShowChargingGlance`).

#[cfg(not(windows))]
use crate::widgets::canvas::shim::{D2D_RECT_F, Result};
use std::cell::{Cell, RefCell};

use vnotch_core::power::battery::BatterySnapshot;
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
#[cfg(windows)]
use windows::core::Result;

use super::battery_status::stroke_rounded_rect;
use super::canvas::{Canvas, Faded, text};
use crate::draw::{Anchor, Color};
use crate::easing::Ease;
use crate::i18n;
use crate::theme;
use crate::ticks::now_ticks;

const SHOWN_MS: f64 = 3000.0;
const ENTRANCE_MS: f64 = 240.0;
const EXIT_MS: f64 = 220.0;
const ICON_DELAY_MS: f64 = 150.0;
const ICON_SCALE_MS: f64 = 400.0;
const SLIDE_IN_DIP: f32 = 6.0;
const SLIDE_OUT_DIP: f32 = -4.0;
/// `ChargingNotification` margins and the status row's lift (`Margin="14,0,10,0"` and `0,0,0,4`).
const MARGIN_LEFT: f32 = 14.0;
const MARGIN_RIGHT: f32 = 10.0;
const LIFT: f32 = 2.0;
/// The battery glyph: its 22x12 grid, the 20x10 body in it and the terminal.
const ICON_GRID: f32 = 22.0;
const BODY: (f32, f32) = (20.0, 10.0);
const TERMINAL: (f32, f32) = (1.5, 5.0);
const FONT_DIP: f32 = 11.5;
const WATT_FONT_DIP: f32 = 10.5;

const GREEN: Color = Color(0x30, 0xD1, 0x58, 255);
const RIM: Color = Color(255, 255, 255, 0x8C);
const WATT_INK: Color = theme::INK_DIM;

/// One glance, captured when the power state changed.
struct Glance {
    started: f64,
    status_key: &'static str,
    accent: Color,
    percent: String,
    watts: Option<String>,
    fill_ratio: f32,
}

/// Watches the power state and holds the glance being shown.
#[derive(Default)]
pub struct ChargingGlance {
    was_powered: Cell<Option<bool>>,
    active: RefCell<Option<Glance>>,
}

fn now_ms() -> f64 {
    now_ticks() as f64 / 10_000.0
}

fn watts_text(battery: &BatterySnapshot) -> Option<String> {
    let watts = battery.power_watts.abs();
    (battery.has_power_rate && watts >= 0.1).then(|| {
        if watts >= 10.0 {
            format!("{watts:.0} W")
        } else {
            format!("{watts:.1} W")
        }
    })
}

impl ChargingGlance {
    /// Notes the power state of `battery`; a change starts a glance when `can_show` (the notch rests
    /// collapsed and no greeting plays).
    pub fn observe(&self, battery: &BatterySnapshot, can_show: bool) {
        let powered = battery.is_power_connected();
        let previous = self.was_powered.replace(Some(powered));
        if previous.is_none_or(|was| was == powered) || !can_show {
            return;
        }
        let (status_key, accent) = match (powered, battery.is_fully_charged()) {
            (true, true) => ("battery.fullyCharged", GREEN),
            (true, false) => ("battery.charging", GREEN),
            (false, _) => ("battery.onBattery", Color::WHITE),
        };
        *self.active.borrow_mut() = Some(Glance {
            started: now_ms(),
            status_key,
            accent,
            percent: battery.percentage_text(),
            watts: watts_text(battery),
            fill_ratio: battery.fill_ratio() as f32,
        });
    }

    /// Ends the glance at once (the notch expands or a banner opens).
    pub fn cancel(&self) {
        self.active.borrow_mut().take();
    }

    /// Whether a glance occupies the collapsed pill now.
    #[must_use]
    pub fn is_visible(&self) -> bool {
        let now = now_ms();
        self.active
            .borrow()
            .as_ref()
            .is_some_and(|g| now - g.started < SHOWN_MS + EXIT_MS)
    }

    /// Draws the glance inside the collapsed notch `area` (window pixels).
    ///
    /// # Errors
    /// Returns the failing Direct2D / `DirectWrite` call.
    pub fn draw(&self, cx: &dyn Canvas, area: D2D_RECT_F) -> Result<()> {
        let now_ms = now_ms();
        let active = self.active.borrow();
        let Some(glance) = active
            .as_ref()
            .filter(|g| now_ms - g.started < SHOWN_MS + EXIT_MS)
        else {
            return Ok(());
        };
        let (alpha, dy) = motion(glance.started, now_ms);
        if alpha <= 0.001 {
            return Ok(());
        }
        let faded = Faded::new(cx, alpha);
        let cx: &dyn Canvas = &faded;
        let s = cx.scale();
        let cy = f32::midpoint(area.top, area.bottom) + (dy - LIFT) * s;
        let icon_left = area.right - (MARGIN_RIGHT + ICON_GRID) * s;
        let scale = icon_scale(glance.started, now_ms);
        draw_icon(cx, glance, (icon_left, cy), scale)?;
        draw_texts(cx, glance, area, (icon_left, cy))
    }
}

/// The status on the left and the power draw and percentage left of the battery glyph.
fn draw_texts(
    cx: &dyn Canvas,
    glance: &Glance,
    area: D2D_RECT_F,
    (icon_left, cy): (f32, f32),
) -> Result<()> {
    let s = cx.scale();
    let mut right = icon_left;
    if let Some(watts) = &glance.watts {
        right -= 6.0 * s;
        let block = text(watts, WATT_FONT_DIP, WATT_INK, cx);
        cx.text_anchored(&block, (right, cy), Anchor::Right)?;
        right -= cx.text_width(&block)? + 5.0 * s;
    } else {
        right -= 5.0 * s;
    }
    let block = text(&glance.percent, FONT_DIP, Color::WHITE, cx);
    cx.text_anchored(&block, (right, cy), Anchor::Right)?;
    right -= cx.text_width(&block)? + 6.0 * s;
    let left = area.left + MARGIN_LEFT * s;
    let status = i18n::tr(glance.status_key);
    let block = text(&status, FONT_DIP, Color::WHITE, cx);
    let clip = D2D_RECT_F {
        right: right.max(left),
        left,
        ..area
    };
    cx.clipped(clip, &mut || {
        cx.text_anchored(&block, (left, cy), Anchor::Left)
    })
}

/// The glance's opacity and vertical offset in DIPs: it slides up in, and fades out after [`SHOWN_MS`].
fn motion(started: f64, now: f64) -> (f32, f32) {
    let age = now - started;
    if age >= SHOWN_MS {
        let t = ((age - SHOWN_MS) / EXIT_MS).clamp(0.0, 1.0);
        let eased = Ease::QuadIn.apply(t) as f32;
        return (1.0 - eased, SLIDE_OUT_DIP * eased);
    }
    let eased = Ease::QuadOut.apply((age / ENTRANCE_MS).clamp(0.0, 1.0)) as f32;
    (eased, SLIDE_IN_DIP * (1.0 - eased))
}

/// `ChargingIconScale`: 0.6 -> 1 with a spring, after a short delay.
fn icon_scale(started: f64, now: f64) -> f32 {
    let t = ((now - started - ICON_DELAY_MS) / ICON_SCALE_MS).clamp(0.0, 1.0);
    (0.6 + 0.4 * Ease::Spring.apply(t)) as f32
}

/// The 22x12 battery glyph centred on `(left + 11, cy)`, scaled by `k` about its centre.
fn draw_icon(cx: &dyn Canvas, glance: &Glance, (left, cy): (f32, f32), k: f32) -> Result<()> {
    let u = cx.scale() * k;
    let center = left + ICON_GRID * cx.scale() / 2.0;
    let x = |dip: f32| center + (dip - ICON_GRID / 2.0) * u;
    let y = |dip: f32| cy + dip * u;
    let (body_left, body_top) = (x(0.5), y(-BODY.1 / 2.0 + 0.5));
    stroke_rounded_rect(
        cx,
        (body_left, body_top, (BODY.0 - 1.0) * u, (BODY.1 - 1.0) * u),
        2.0 * u,
        (u, RIM),
    )?;
    let fill_w = (BODY.0 - 3.0) * glance.fill_ratio.clamp(0.0, 1.0) * u;
    if fill_w > 0.01 {
        let rect = (x(1.5), y(-BODY.1 / 2.0 + 1.5), fill_w, (BODY.1 - 3.0) * u);
        cx.rounded_rect(rect, (1.5 * u).min(fill_w / 2.0), glance.accent)?;
    }
    let terminal = (
        x(21.5),
        y(-TERMINAL.1 / 2.0),
        TERMINAL.0 * u,
        TERMINAL.1 * u,
    );
    cx.rounded_rect(terminal, u, RIM)
}
