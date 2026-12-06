//! The battery indicator of the status row: percentage, body fill, charging bolt and the linked-device icon.
//!
//! Shapes follow the C# `BatterySection` XAML; colours and motion follow `MainWindow.Battery`: red at 20%
//! or less unplugged, green with the bolt while power is connected, white otherwise. Colours crossfade
//! over 200 ms, the fill eases over 300 ms, the bolt fades and grows over 250 ms, and the fill pulses
//! `1 -> 0.85` (sine, 1 s each way) while charging.

use std::cell::{Cell, RefCell};
use std::ptr::{null, null_mut};

use vnotch_core::power::battery::BatterySnapshot;
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT;
use windows::core::Result;
use windows_numerics::Matrix3x2;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use super::shell::{NotchSpace, text};
use super::tooltip::Tip;
use crate::draw::{Anchor, Color, DrawCx};
use crate::easing::{Ease, Motion};
use crate::i18n::tr;
use crate::icon_data;
use crate::icons::{PathPaint, PathStroke, Viewbox};
use crate::log;
use crate::ticks::now_ticks;
use crate::wide::wide;

const LOW_RED: [f64; 3] = [255.0, 59.0, 48.0];
const CHARGING_GREEN: [f64; 3] = [48.0, 209.0, 88.0];
const WHITE: [f64; 3] = [255.0, 255.0, 255.0];
/// `BatteryIcon` border and terminal: white at 55%, so the outline reads on black like the pill's battery.
const RIM: Color = Color(255, 255, 255, 0x8C);
const LINKED_ICON: Color = Color(255, 255, 255, 0xCC);
const BLACK: Color = Color(0, 0, 0, 255);
const LOW_PERCENT: i32 = 20;

/// Percentage text right edge, in DIPs from the notch's right edge.
const PERCENT_FROM_RIGHT: f32 = 106.0;
/// Centre of the body plus terminal, in DIPs from the notch's right edge.
const BODY_FROM_RIGHT: f32 = 88.0;
/// Vertical centre of the status row, in DIPs.
const ROW_CENTER: f32 = 14.3;
/// Linked-device glyph size and its gap to the percentage, in DIPs.
const LINKED_SIZE: f32 = 13.0;
const LINKED_GAP: f32 = 4.0;
/// Half-height of the pointer target around the row, as the status icons' target (`STATUS_TARGET` / 2).
const HIT_HALF: f32 = 12.0;

const BODY_W: f32 = 27.08;
const BODY_H: f32 = 14.44;
const BORDER: f32 = 1.36;
const BODY_CORNER: f32 = 4.07;
const FILL_MARGIN: (f32, f32) = (0.78, 1.08);
const FILL_CORNER: f32 = 2.71;
const TERMINAL: (f32, f32) = (2.71, 7.22);
const TERMINAL_CORNER: f32 = 2.26;
/// The bolt's `Viewbox` and its outline `StrokeThickness`.
const BOLT_BOX: (f32, f32) = (13.3, 17.1);
const BOLT_STROKE: f32 = 5.5;

const COLOR_MS: f64 = 200.0;
const FILL_MS: f64 = 300.0;
const BOLT_MS: f64 = 250.0;
const PULSE_HALF_MS: f64 = 1000.0;
const PULSE_LOW: f64 = 0.85;
const PULSE_RESET_MS: f64 = 200.0;

fn now_ms() -> f64 {
    now_ticks() as f64 / 10_000.0
}

/// A colour crossfading to its latest target.
#[derive(Debug, Clone, Copy)]
struct ColorMotion {
    from: [f64; 3],
    to: [f64; 3],
    start: f64,
}

impl ColorMotion {
    const fn at(rgb: [f64; 3]) -> Self {
        Self {
            from: rgb,
            to: rgb,
            start: f64::NEG_INFINITY,
        }
    }

    fn value(&self, now: f64) -> [f64; 3] {
        let t = Ease::CubicInOut.apply((now - self.start) / COLOR_MS);
        let mix = |i: usize| self.from[i] + (self.to[i] - self.from[i]) * t;
        [mix(0), mix(1), mix(2)]
    }

    fn retarget(&mut self, now: f64, rgb: [f64; 3]) {
        if rgb.iter().zip(&self.to).any(|(a, b)| (a - b).abs() > 1e-9) {
            *self = Self {
                from: self.value(now),
                to: rgb,
                start: now,
            };
        }
    }
}

fn ink(rgb: [f64; 3]) -> Color {
    let [r, g, b] = rgb.map(|c| c.round().clamp(0.0, 255.0) as u8);
    Color(r, g, b, 255)
}

/// Animated look of the indicator.
#[derive(Debug, Clone, Copy)]
struct Look {
    fill_ratio: Motion,
    fill_color: ColorMotion,
    percent_color: ColorMotion,
    bolt_opacity: Motion,
    bolt_scale: Motion,
    /// Start of the charging pulse while charging.
    pulse_start: Option<f64>,
    /// The fill's opacity easing back to 1 after the pulse stopped.
    pulse_reset: Motion,
}

impl Look {
    /// The charging bolt fades and scales in while power is connected.
    fn retarget_bolt(&mut self, now: f64, powered: bool) {
        let bolt = if powered { 1.0 } else { 0.0 };
        if (self.bolt_opacity.target() - bolt).abs() > 1e-9 {
            self.bolt_opacity
                .retarget(now, bolt, (BOLT_MS, Ease::CubicOut));
            let scale = if powered { 1.0 } else { 0.95 };
            self.bolt_scale
                .retarget(now, scale, (BOLT_MS, Ease::CubicOut));
        }
    }

    /// The fill pulses while charging, and eases back to full opacity when charging stops.
    fn retarget_pulse(&mut self, now: f64, charging: bool) {
        match (charging, self.pulse_start) {
            (true, None) => self.pulse_start = Some(now),
            (false, Some(start)) => {
                self.pulse_start = None;
                self.pulse_reset.set(pulse(now - start));
                self.pulse_reset
                    .retarget(now, 1.0, (PULSE_RESET_MS, Ease::CubicOut));
            }
            _ => {}
        }
    }
}

/// The status-row battery indicator and its animations.
#[derive(Debug)]
pub struct BatteryIndicator {
    look: RefCell<Look>,
    primed: Cell<bool>,
    /// The indicator's pointer span, `(near, far)` in DIPs from the notch's right edge; set by the last draw.
    span: Cell<Option<(f32, f32)>>,
}

impl Default for BatteryIndicator {
    fn default() -> Self {
        Self {
            look: RefCell::new(Look {
                fill_ratio: Motion::at(1.0),
                fill_color: ColorMotion::at(WHITE),
                percent_color: ColorMotion::at(WHITE),
                bolt_opacity: Motion::at(0.0),
                bolt_scale: Motion::at(0.95),
                pulse_start: None,
                pulse_reset: Motion::at(1.0),
            }),
            primed: Cell::new(false),
            span: Cell::new(None),
        }
    }
}

impl BatteryIndicator {
    /// Retargets the animations for `battery` (`HandleBatteryUpdate`); the first reading applies at once.
    pub fn update(&self, battery: &BatterySnapshot) {
        let now = now_ms();
        let powered = battery.is_power_connected();
        let low =
            battery.has_battery && (0..=LOW_PERCENT).contains(&battery.percentage) && !powered;
        let (fill, percent) = if low {
            (LOW_RED, LOW_RED)
        } else if powered {
            (CHARGING_GREEN, WHITE)
        } else {
            (WHITE, WHITE)
        };
        let ratio = battery.fill_ratio();
        let mut look = self.look.borrow_mut();
        if self.primed.replace(true) {
            if (look.fill_ratio.target() - ratio).abs() > 1e-9 {
                look.fill_ratio
                    .retarget(now, ratio, (FILL_MS, Ease::CubicInOut));
            }
            look.fill_color.retarget(now, fill);
            look.percent_color.retarget(now, percent);
        } else {
            look.fill_ratio.set(ratio);
            look.fill_color = ColorMotion::at(fill);
            look.percent_color = ColorMotion::at(percent);
        }
        look.retarget_bolt(now, powered);
        look.retarget_pulse(now, battery.is_charging);
    }

    /// Draws the indicator for `battery` at the top right of the expanded notch `space`.
    ///
    /// # Errors
    /// Returns the failing Direct2D / `DirectWrite` call.
    pub(super) fn draw(
        &self,
        cx: &DrawCx<'_>,
        space: &NotchSpace,
        battery: &BatterySnapshot,
    ) -> Result<()> {
        let width = space.width;
        self.span.set(None);
        if !battery.has_battery {
            return Ok(());
        }
        let now = now_ms();
        let look = *self.look.borrow();
        let percent = battery.percentage_text();
        let label = text(&percent, 12.0, ink(look.percent_color.value(now)), cx);
        let label_right = space.x(width - PERCENT_FROM_RIGHT);
        cx.text_anchored(&label, (label_right, space.y(ROW_CENTER)), Anchor::Right)?;
        let label_px = cx.text_width(&label)?;
        let linked = !battery.device_id.is_empty();
        self.span.set(Some(hit_span(label_px / cx.scale, linked)));
        if linked {
            draw_linked_icon(cx, space, label_right - label_px)?;
        }
        let body_left = width - BODY_FROM_RIGHT - f32::midpoint(BODY_W, TERMINAL.0);
        draw_body(cx, space, &look, (body_left, now))?;
        let bolt_opacity = look.bolt_opacity.value(now) as f32;
        if bolt_opacity > 0.004 {
            let center = (body_left + BODY_W / 2.0 + 0.5, ROW_CENTER);
            let scale = look.bolt_scale.value(now) as f32;
            draw_bolt(&cx.faded(bolt_opacity), space, center, scale)?;
        }
        Ok(())
    }
}

impl BatteryIndicator {
    /// Whether `(x, y)` (DIPs from the notch's top-left) is on the indicator, on a notch `width` DIPs wide.
    #[must_use]
    pub(super) fn hit(&self, x: f32, y: f32, width: f32) -> bool {
        self.span.get().is_some_and(|(near, far)| {
            (near..=far).contains(&(width - x)) && (y - ROW_CENTER).abs() <= HIT_HALF
        })
    }

    /// The tooltip of the indicator under `point` (DIPs from the notch's top-left) on a notch `width` DIPs wide,
    /// centred on it (C# `BatterySection.ToolTip`).
    #[must_use]
    pub(super) fn tip(
        &self,
        point: (f32, f32),
        width: f32,
        battery: &BatterySnapshot,
    ) -> Option<Tip> {
        if !self.hit(point.0, point.1, width) {
            return None;
        }
        let (near, far) = self.span.get()?;
        Some(Tip {
            center: width - f32::midpoint(near, far),
            text: description(battery),
        })
    }
}

/// The indicator's pointer span, `(near, far)` in DIPs from the notch's right edge: from the terminal to the far
/// end of the percentage, with the linked-device glyph when it shows.
fn hit_span(label_dip: f32, linked: bool) -> (f32, f32) {
    let glyph = if linked {
        LINKED_SIZE + LINKED_GAP
    } else {
        0.0
    };
    (
        BODY_FROM_RIGHT - f32::midpoint(BODY_W, TERMINAL.0),
        PERCENT_FROM_RIGHT + label_dip + glyph,
    )
}

/// The indicator's tooltip: the device name and the percentage (C# `RefreshBatteryAccessibleName`).
fn description(battery: &BatterySnapshot) -> String {
    let name = if battery.device_id.is_empty() {
        tr("settings.batteryDevice.system")
    } else if battery.has_battery {
        battery.device_name.clone()
    } else {
        tr("settings.batteryDevice.unavailable").replace("{0}", &battery.device_name)
    };
    format!("{name}, {}", battery.percentage_text())
}

/// Opens Windows' battery saver page, or Bluetooth when the indicator shows a linked device (C# `Battery_Click`).
pub(super) fn open_page(battery: &BatterySnapshot) {
    let page = if battery.device_id.is_empty() {
        "ms-settings:batterysaver"
    } else {
        "ms-settings:bluetooth"
    };
    let verb = wide("open");
    let target = wide(page);
    // SAFETY: `verb` and `target` are NUL-terminated and live across the call; a null owner is allowed.
    let result = unsafe {
        ShellExecuteW(
            null_mut(),
            verb.as_ptr(),
            target.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    if (result as isize) <= 32 {
        log::error("BATTERY", &format!("Failed to open {page}"));
    }
}

/// The charging pulse's opacity `elapsed` ms after it started: `1 -> 0.85 -> 1` every 2 s.
fn pulse(elapsed: f64) -> f64 {
    let phase = elapsed.max(0.0) % (2.0 * PULSE_HALF_MS) / PULSE_HALF_MS;
    let t = if phase < 1.0 { phase } else { 2.0 - phase };
    1.0 - (1.0 - PULSE_LOW) * Ease::SineInOut.apply(t)
}

/// The Bluetooth glyph left of the percentage, 4 DIPs clear of it (`LinkedDeviceBatteryIconView`).
fn draw_linked_icon(cx: &DrawCx<'_>, space: &NotchSpace, label_left: f32) -> Result<()> {
    let size = LINKED_SIZE * cx.scale;
    let top = space.y(ROW_CENTER + 0.75) - size / 2.0;
    let left = label_left - LINKED_GAP * cx.scale - size;
    let view = Viewbox {
        canvas: (24.0, 24.0),
        dest: (left, top, size, size),
    };
    cx.icon_canvas(icon_data::BLUETOOTH, &view, LINKED_ICON)
}

/// The outlined body, the fill scaled from its left edge, and the terminal outside the right edge.
fn draw_body(
    cx: &DrawCx<'_>,
    space: &NotchSpace,
    look: &Look,
    (left, now): (f32, f64),
) -> Result<()> {
    let top = ROW_CENTER - BODY_H / 2.0;
    let half = BORDER / 2.0;
    let outline = space.rect(
        (left + half, top + half),
        (BODY_W - BORDER, BODY_H - BORDER),
    );
    stroke_rounded_rect(
        cx,
        outline,
        (BODY_CORNER - half) * cx.scale,
        (BORDER * cx.scale, RIM),
    )?;
    let fill_w = (BODY_W - 2.0 * (BORDER + FILL_MARGIN.0)) * look.fill_ratio.value(now) as f32;
    if fill_w > 0.01 {
        let fill_opacity = look
            .pulse_start
            .map_or_else(|| look.pulse_reset.value(now), |start| pulse(now - start));
        let rect = space.rect(
            (left + BORDER + FILL_MARGIN.0, top + BORDER + FILL_MARGIN.1),
            (fill_w, BODY_H - 2.0 * (BORDER + FILL_MARGIN.1)),
        );
        let radius = FILL_CORNER.min(fill_w / 2.0) * cx.scale;
        cx.faded(fill_opacity as f32).rounded_rect(
            rect,
            radius,
            ink(look.fill_color.value(now)),
        )?;
    }
    draw_terminal(cx, space, left)
}

/// The terminal nub outside the body's right edge.
fn draw_terminal(cx: &DrawCx<'_>, space: &NotchSpace, left: f32) -> Result<()> {
    let terminal_left = space.x(left + BODY_W);
    let clip = D2D_RECT_F {
        left: terminal_left,
        top: space.y(ROW_CENTER - TERMINAL.1 / 2.0),
        right: terminal_left + TERMINAL.0 * cx.scale,
        bottom: space.y(ROW_CENTER + TERMINAL.1 / 2.0),
    };
    cx.clipped(clip, || {
        let rect = space.rect(
            (
                left + BODY_W - TERMINAL_CORNER,
                ROW_CENTER - TERMINAL.1 / 2.0,
            ),
            (TERMINAL.0 + TERMINAL_CORNER, TERMINAL.1),
        );
        cx.rounded_rect(rect, TERMINAL_CORNER * cx.scale, RIM)
    })
}

/// Strokes a rounded rectangle `(left, top, width, height)` centred on its edge with `width` pixels.
pub(super) fn stroke_rounded_rect(
    cx: &DrawCx<'_>,
    rect: (f32, f32, f32, f32),
    radius: f32,
    (width, color): (f32, Color),
) -> Result<()> {
    let brush = cx.brush(color)?;
    let shape = D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: rect.0,
            top: rect.1,
            right: rect.0 + rect.2,
            bottom: rect.1 + rect.3,
        },
        radiusX: radius,
        radiusY: radius,
    };
    // SAFETY: drawing between BeginDraw/EndDraw on a live context; `shape` outlives the call.
    unsafe {
        cx.dc
            .DrawRoundedRectangle(&raw const shape, &brush, width, None);
    }
    Ok(())
}

/// `ChargingBolt`: a `Viewbox` over a grid holding the bolt outlined in black (5.5-DIP round-joined
/// stroke) and, stretched uniformly into the same grid, the white bolt; `scale` is `ChargingBoltScale`.
fn draw_bolt(cx: &DrawCx<'_>, space: &NotchSpace, center: (f32, f32), scale: f32) -> Result<()> {
    let Some((gx, gy, gx1, gy1)) = cx.path_bounds(icon_data::CHARGING_BOLT) else {
        return Ok(());
    };
    let (gw, gh) = (gx1 - gx, gy1 - gy);
    let (grid_w, grid_h) = (gw + BOLT_STROKE, gh + BOLT_STROKE);
    let fill_scale = (grid_w / gw).min(grid_h / gh);
    let fill_offset = (
        (grid_w - gw * fill_scale) / 2.0,
        (grid_h - gh * fill_scale) / 2.0,
    );
    let unit = (BOLT_BOX.0 / grid_w).min(BOLT_BOX.1 / grid_h) * scale * cx.scale;
    let origin = (
        space.x(center.0) - grid_w * unit / 2.0,
        space.y(center.1) - grid_h * unit / 2.0,
    );
    let place = |s: f32, offset: (f32, f32)| Matrix3x2 {
        M11: s,
        M12: 0.0,
        M21: 0.0,
        M22: s,
        M31: origin.0 + offset.0 * unit - gx * s,
        M32: origin.1 + offset.1 * unit - gy * s,
    };
    let half = BOLT_STROKE / 2.0;
    paint_bolt(cx, place(unit, (half, half)), true)?;
    paint_bolt(cx, place(unit * fill_scale, fill_offset), false)
}

/// The black outlined bolt (`outline`) or the white fill bolt, under `matrix`.
fn paint_bolt(cx: &DrawCx<'_>, matrix: Matrix3x2, outline: bool) -> Result<()> {
    let paint = if outline {
        PathPaint {
            fill: Some(BLACK),
            stroke: Some(PathStroke {
                width: BOLT_STROKE,
                color: BLACK,
                round_join: true,
            }),
        }
    } else {
        PathPaint {
            fill: Some(Color::WHITE),
            stroke: None,
        }
    };
    cx.path(icon_data::CHARGING_BOLT, matrix, &paint)
}
