//! The collapsed pill's charging glance: when power is plugged in or unplugged the pill shows the
//! status ("Charging", "Fully charged", "On battery"), the percentage, the power draw and a small
//! battery for three seconds (C# `MainWindow.Battery` `ShowChargingGlance`).

use crate::widgets::canvas::shim::{RectF, Result};
use std::cell::{Cell, RefCell};

use vnotch_core::power::battery::BatterySnapshot;

use super::battery_status::stroke_rounded_rect;
use super::canvas::{Canvas, Faded, text};
use super::pill_layout::{INSET_DIP, font_dip};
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
/// The status row's lift.
const LIFT: f32 = 2.0;
/// The battery glyph: its 22x12 grid, the 20x10 body in it and the terminal.
const ICON_GRID: f32 = 22.0;
const BODY: (f32, f32) = (20.0, 10.0);
const TERMINAL: (f32, f32) = (1.5, 5.0);
const FONT_DIP: f32 = 11.5;
const WATT_FONT_DIP: f32 = 10.5;
/// Gaps between the battery glyph, the power draw, the percentage and the status, in DIPs.
const ICON_WATTS_GAP: f32 = 6.0;
const WATTS_PERCENT_GAP: f32 = 5.0;
const PERCENT_ICON_GAP: f32 = 5.0;
const PERCENT_STATUS_GAP: f32 = 6.0;

fn green() -> Color {
    theme::ok()
}
fn rim() -> Color {
    theme::ink_faint()
}
fn watt_ink() -> Color {
    theme::ink_dim()
}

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
    /// Notes this PC's power state; a change starts a glance when `can_show` (the notch rests
    /// collapsed and no greeting plays).
    pub fn observe(&self, system_battery: &BatterySnapshot, can_show: bool) {
        let powered = system_battery.is_power_connected();
        let previous = self.was_powered.replace(Some(powered));
        if previous.is_none_or(|was| was == powered) || !can_show {
            return;
        }
        let (status_key, accent) = match (powered, system_battery.is_fully_charged()) {
            (true, true) => ("battery.fullyCharged", green()),
            (true, false) => ("battery.charging", green()),
            (false, _) => ("battery.onBattery", theme::ink()),
        };
        *self.active.borrow_mut() = Some(Glance {
            started: now_ms(),
            status_key,
            accent,
            percent: system_battery.percentage_text(),
            watts: watts_text(system_battery),
            fill_ratio: system_battery.fill_ratio() as f32,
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

    /// Width of the folded pill for the visible charging glance, symmetric insets included.
    ///
    /// # Errors
    /// Returns the failing text measurement.
    #[allow(clippy::cast_possible_truncation, reason = "pill widths are exact DIPs")]
    pub fn width(&self, cx: &dyn Canvas) -> Result<f32> {
        let now = now_ms();
        let active = self.active.borrow();
        let Some(glance) = active
            .as_ref()
            .filter(|g| now - g.started < SHOWN_MS + EXIT_MS)
        else {
            return Ok(0.0);
        };
        let s = cx.scale();
        let status = i18n::tr(glance.status_key);
        let status_w = cx.text_width(&text(&status, font_dip(FONT_DIP), theme::ink(), cx))? / s;
        let percent_w =
            cx.text_width(&text("100%", font_dip(FONT_DIP), theme::ink(), cx))? / s;
        let mut content = status_w + PERCENT_STATUS_GAP + percent_w;
        content += match &glance.watts {
            Some(watts) => {
                let stable = super::pill_layout::stable(watts);
                WATTS_PERCENT_GAP
                    + cx.text_width(&text(&stable, font_dip(WATT_FONT_DIP), watt_ink(), cx))? / s
                    + ICON_WATTS_GAP
            }
            None => PERCENT_ICON_GAP,
        };
        content += ICON_GRID;
        Ok(2.0 * INSET_DIP + content)
    }

    /// Draws the glance inside the collapsed notch `area` (window pixels).
    ///
    /// # Errors
    /// Returns the failing painter call.
    pub fn draw(&self, cx: &dyn Canvas, area: RectF) -> Result<()> {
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
        let icon_left = area.right - (INSET_DIP + ICON_GRID) * s;
        let scale = icon_scale(glance.started, now_ms);
        draw_icon(cx, glance, (icon_left, cy), scale)?;
        draw_texts(cx, glance, area, (icon_left, cy))
    }
}

/// The status on the left and the power draw and percentage left of the battery glyph.
fn draw_texts(
    cx: &dyn Canvas,
    glance: &Glance,
    area: RectF,
    (icon_left, cy): (f32, f32),
) -> Result<()> {
    let s = cx.scale();
    let mut right = icon_left;
    if let Some(watts) = &glance.watts {
        right -= ICON_WATTS_GAP * s;
        let block = text(watts, font_dip(WATT_FONT_DIP), watt_ink(), cx);
        cx.text_anchored(&block, (right, cy), Anchor::Right)?;
        right -= cx.text_width(&block)? + WATTS_PERCENT_GAP * s;
    } else {
        right -= PERCENT_ICON_GAP * s;
    }
    let block = text(&glance.percent, font_dip(FONT_DIP), theme::ink(), cx);
    cx.text_anchored(&block, (right, cy), Anchor::Right)?;
    right -= cx.text_width(&block)? + PERCENT_STATUS_GAP * s;
    let left = area.left + INSET_DIP * s;
    let status = i18n::tr(glance.status_key);
    let block = text(&status, font_dip(FONT_DIP), theme::ink(), cx);
    let clip = RectF {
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
        (u, rim()),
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
    cx.rounded_rect(terminal, u, rim())
}
