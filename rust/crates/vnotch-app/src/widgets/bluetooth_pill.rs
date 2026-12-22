//! Collapsed-pill connect / disconnect notification for Bluetooth devices (C# `MainWindow.Bluetooth`).

use crate::widgets::canvas::shim::{RectF, Result};

use super::canvas::{Canvas, Faded};
use super::pill_layout::{INSET_DIP, font_dip};
use crate::bluetooth_feed::{
    BluetoothBannerEvent, BluetoothDeviceInfo, BluetoothNotifier, NotchFlags, icon_path,
};
use crate::draw::{Anchor, Color, FitText, Weight};
use crate::easing::Ease;
use crate::icons::Viewbox;
use crate::theme;
use crate::{i18n, log};

const ENTRANCE_MS: f64 = 240.0;
const EXIT_MS: f64 = 220.0;
const ICON_DELAY_MS: f64 = 150.0;
const ICON_SCALE_MS: f64 = 400.0;
const SLIDE_IN_DIP: f32 = 6.0;
const SLIDE_OUT_DIP: f32 = -4.0;
const ICON_SIZE_DIP: f32 = 14.0;
const ICON_CANVAS: (f32, f32) = (256.0, 256.0);
const DOT_RADIUS_DIP: f32 = 2.5;
/// Gaps in the row: icon to dot, dot to name and name to status, in DIPs.
const ICON_GAP_DIP: f32 = 6.0;
const DOT_GAP_DIP: f32 = 5.0;
const STATUS_GAP_DIP: f32 = 5.0;
const MAX_NAME_DIP: f32 = 140.0;
const FONT_DIP: f32 = 11.0;

fn dot_connected() -> Color {
    theme::ok()
}
fn dot_disconnected() -> Color {
    theme::danger()
}
fn status_ink() -> Color {
    theme::ink_dim()
}

struct ActivePill {
    device: BluetoothDeviceInfo,
    connected: bool,
    generation: u64,
    entered_at: f64,
    exiting_at: Option<f64>,
}

/// Manages the Bluetooth watcher/banner state machine and renders the active collapsed pill.
pub struct BluetoothPill {
    notifier: BluetoothNotifier,
    active: Option<ActivePill>,
}

impl Default for BluetoothPill {
    fn default() -> Self {
        Self::new()
    }
}

impl BluetoothPill {
    /// Starts the background Bluetooth device watcher.
    #[must_use]
    pub fn new() -> Self {
        Self {
            notifier: BluetoothNotifier::start(),
            active: None,
        }
    }

    /// Advances the watcher and banner state machine at `now_ms`.
    pub fn tick(&mut self, now_ms: f64, flags: NotchFlags) {
        for change in self.notifier.take_changes() {
            self.notifier.try_show(&change, flags);
        }
        for event in self.notifier.poll() {
            self.apply_event(event, now_ms);
        }
        if let Some(active) = &self.active
            && let Some(exited) = active.exiting_at
            && now_ms - exited >= EXIT_MS
        {
            self.active = None;
            self.notifier.mark_dismissed();
        }
    }

    fn apply_event(&mut self, event: BluetoothBannerEvent, now_ms: f64) {
        match event {
            BluetoothBannerEvent::Show {
                device,
                connected,
                generation,
            } => {
                log::info(
                    "BLUETOOTH",
                    &format!("pill shown: {} connected={connected}", device.name),
                );
                self.active = Some(ActivePill {
                    device,
                    connected,
                    generation,
                    entered_at: now_ms,
                    exiting_at: None,
                });
            }
            BluetoothBannerEvent::Dismiss { generation } => {
                if let Some(active) = self.active.as_mut()
                    && active.generation == generation
                    && active.exiting_at.is_none()
                {
                    active.exiting_at = Some(now_ms);
                }
            }
        }
    }

    /// Hides the pill at once (when the notch expands or a full banner opens).
    pub fn cancel_immediate(&mut self) {
        if self.active.take().is_some() {
            self.notifier.mark_dismissed();
        }
    }

    /// Whether a Bluetooth connect/disconnect pill is currently occupying the collapsed notch.
    #[must_use]
    pub const fn is_visible(&self) -> bool {
        self.active.is_some()
    }

    /// Width of the folded pill for the active device notice, symmetric insets included.
    ///
    /// # Errors
    /// Returns the failing text measurement.
    pub fn width(&self, cx: &dyn Canvas) -> Result<f32> {
        let Some(active) = &self.active else {
            return Ok(0.0);
        };
        let s = cx.scale();
        let status_str = i18n::tr(if active.connected {
            "bluetooth.connected"
        } else {
            "bluetooth.disconnected"
        });
        let name_text = label(&active.device.name, theme::ink(), cx);
        let status_text = label(&status_str, status_ink(), cx);
        let name_w = (cx.text_width(&name_text)? / s).min(MAX_NAME_DIP);
        let status_w = cx.text_width(&status_text)? / s;
        Ok(2.0 * INSET_DIP + row_width_dip(name_w, status_w))
    }

    /// Whether the pill's entrance or exit motion still needs frames at `now_ms`.
    #[must_use]
    pub fn wants_frames(&self, now_ms: f64) -> bool {
        let Some(active) = &self.active else {
            return false;
        };
        active.exiting_at.is_some() || now_ms - active.entered_at < ICON_DELAY_MS + ICON_SCALE_MS
    }

    /// Draws the pill inside the collapsed notch `area` (window pixels) at `now_ms`.
    ///
    /// # Errors
    /// Returns the failing painter call.
    pub fn draw(&self, cx: &dyn Canvas, area: RectF, now_ms: f64) -> Result<()> {
        let Some(active) = &self.active else {
            return Ok(());
        };
        let (alpha, dy) = motion(active, now_ms);
        if alpha <= 0.001 {
            return Ok(());
        }
        let faded = Faded::new(cx, alpha);
        let cx: &dyn Canvas = &faded;
        let s = cx.scale();
        let status_str = i18n::tr(if active.connected {
            "bluetooth.connected"
        } else {
            "bluetooth.disconnected"
        });
        let name_text = label(&active.device.name, theme::ink(), cx);
        let status_text = label(&status_str, status_ink(), cx);
        let name_w = cx.text_width(&name_text)?.min(MAX_NAME_DIP * s);
        let total_w = row_width_dip(name_w / s, cx.text_width(&status_text)? / s) * s;
        let mut x = f32::midpoint(area.left, area.right) - total_w / 2.0;
        let cy = f32::midpoint(area.top, area.bottom) + (dy - 3.0) * s;

        draw_icon(cx, active, (x, cy), now_ms)?;
        x += (ICON_SIZE_DIP + ICON_GAP_DIP) * s;
        draw_dot(cx, active.connected, (x, cy))?;
        x += (DOT_RADIUS_DIP * 2.0 + DOT_GAP_DIP) * s;
        draw_labels(cx, (&name_text, &status_text), (x, cy, name_w), area)
    }
}

fn draw_labels(
    cx: &dyn Canvas,
    (name, status): (&FitText<'_>, &FitText<'_>),
    (x, cy, name_w): (f32, f32, f32),
    area: RectF,
) -> Result<()> {
    let s = cx.scale();
    let name_rect = RectF {
        left: x,
        top: area.top,
        right: x + name_w + 1.0,
        bottom: area.bottom,
    };
    cx.clipped(name_rect, &mut || {
        cx.text_anchored(name, (x, cy + 1.0 * s), Anchor::Left)
    })?;
    cx.text_anchored(
        status,
        (x + name_w + STATUS_GAP_DIP * s, cy + 1.0 * s),
        Anchor::Left,
    )
}

fn draw_dot(cx: &dyn Canvas, connected: bool, (x, cy): (f32, f32)) -> Result<()> {
    let s = cx.scale();
    let color = if connected {
        dot_connected()
    } else {
        dot_disconnected()
    };
    let dot_y = if connected {
        cy + 0.5 * s
    } else {
        cy + 2.0 * s
    };
    cx.circle((x + DOT_RADIUS_DIP * s, dot_y), DOT_RADIUS_DIP * s, color)
}

/// The row's width in DIPs: icon, gap, dot, gap, name and status.
fn row_width_dip(name_w: f32, status_w: f32) -> f32 {
    ICON_SIZE_DIP
        + ICON_GAP_DIP
        + DOT_RADIUS_DIP * 2.0
        + DOT_GAP_DIP
        + name_w
        + STATUS_GAP_DIP
        + status_w
}

fn motion(active: &ActivePill, now_ms: f64) -> (f32, f32) {
    if let Some(exited) = active.exiting_at {
        let t = ((now_ms - exited) / EXIT_MS).clamp(0.0, 1.0);
        let eased = Ease::QuadIn.apply(t);
        return ((1.0 - eased) as f32, SLIDE_OUT_DIP * eased as f32);
    }
    let t = ((now_ms - active.entered_at) / ENTRANCE_MS).clamp(0.0, 1.0);
    let eased = Ease::QuadOut.apply(t);
    (eased as f32, SLIDE_IN_DIP * (1.0 - eased) as f32)
}

fn draw_icon(
    cx: &dyn Canvas,
    active: &ActivePill,
    (left, cy): (f32, f32),
    now_ms: f64,
) -> Result<()> {
    let s = cx.scale();
    let t = ((now_ms - active.entered_at - ICON_DELAY_MS) / ICON_SCALE_MS).clamp(0.0, 1.0);
    let scale = (0.8 + 0.2 * Ease::Spring.apply(t)) as f32;
    let side = ICON_SIZE_DIP * s * scale;
    let half = ICON_SIZE_DIP * s / 2.0;
    let dest = (
        left + half - side / 2.0,
        cy + 0.5 * s - side / 2.0,
        side,
        side,
    );
    let view = Viewbox {
        dest,
        canvas: ICON_CANVAS,
    };
    cx.icon_canvas(icon_path(active.device.device_type), &view, theme::accent())
}

fn label<'a>(text: &'a str, color: Color, cx: &dyn Canvas) -> FitText<'a> {
    let size = font_dip(FONT_DIP) * cx.scale();
    FitText {
        text,
        size,
        line_height: size * 1.3,
        weight: Weight::Bold,
        color,
        centered: false,
    }
}
