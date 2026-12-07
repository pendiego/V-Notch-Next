//! Analog clock face, ported from `Controls/AnalogClock.cs`.

#[cfg(not(windows))]
use crate::widgets::canvas::shim::{D2D_RECT_F, Result};
use vnotch_core::foundation::controls::{
    ClockTickSegment, analog_clock_calculate_face_radius, analog_clock_compute_hand_angles,
    analog_clock_compute_ticks,
};
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
#[cfg(windows)]
use windows::core::Result;

use crate::draw::{Color, LocalTime, Stroke, TextStyle};
#[cfg(windows)]
use crate::draw::{DrawCx, Widget};
use crate::theme::accent;

const FACE_PADDING_DIP: f64 = 4.0;

const MINOR_TICK: Color = Color(0x6E, 0x6E, 0x73, 255);
const HUB_HOLE: Color = Color(0x0A, 0x0A, 0x0A, 255);

/// The analog clock widget; redrawn every frame from the wall clock, sized to the area it is given.
#[derive(Debug, Clone, Copy)]
pub struct AnalogClock {
    /// Replaces the 3 o'clock marker with the day of the month (`ShowDate`).
    pub show_date: bool,
}

#[cfg(windows)]
impl Widget for AnalogClock {
    fn draw(&self, cx: &DrawCx<'_>, area: D2D_RECT_F, time: &LocalTime) -> Result<()> {
        let side = (area.right - area.left).min(area.bottom - area.top);
        let center = (
            f32::midpoint(area.left, area.right),
            f32::midpoint(area.top, area.bottom),
        );
        let radius = analog_clock_calculate_face_radius(
            f64::from(side),
            f64::from(side),
            FACE_PADDING_DIP * f64::from(cx.scale),
        ) as f32;
        if radius <= 0.0 {
            return Ok(());
        }
        draw_ticks(cx, center, radius)?;
        draw_hour_markers(cx, center, radius, self.show_date)?;
        if self.show_date {
            draw_date(cx, center, radius, time.day)?;
        }
        draw_hands(cx, center, radius, time)?;
        draw_hub(cx, center, radius)
    }
}

#[cfg(windows)]
fn draw_ticks(cx: &DrawCx<'_>, center: (f32, f32), radius: f32) -> Result<()> {
    let mut segments = [ClockTickSegment::default(); 60];
    let Ok(count) = analog_clock_compute_ticks(
        f64::from(center.0),
        f64::from(center.1),
        f64::from(radius),
        &mut segments,
    ) else {
        return Ok(());
    };
    for seg in &segments[..count] {
        let (width, color) = if seg.is_major {
            (1.4 * cx.scale, Color::WHITE)
        } else {
            (cx.scale, MINOR_TICK)
        };
        cx.line(
            (seg.x1 as f32, seg.y1 as f32),
            (seg.x2 as f32, seg.y2 as f32),
            Stroke { width, color },
        )?;
    }
    Ok(())
}

#[cfg(windows)]
/// Hour markers, leaving out 3 o'clock when `skip_three`.
fn draw_hour_markers(
    cx: &DrawCx<'_>,
    center: (f32, f32),
    radius: f32,
    skip_three: bool,
) -> Result<()> {
    let length = radius * 0.18;
    let thickness = (2.0 * cx.scale).max(radius * 0.075);
    let marker_center = radius * 0.70;
    for hour in (0..12).filter(|h| !(skip_three && *h == 3)) {
        cx.rotated(hour as f32 * 30.0, center, || {
            cx.rounded_rect(
                (
                    center.0 - thickness / 2.0,
                    center.1 - (marker_center + length / 2.0),
                    thickness,
                    length,
                ),
                thickness / 2.0,
                Color::WHITE,
            )
        })?;
    }
    Ok(())
}

#[cfg(windows)]
fn draw_date(cx: &DrawCx<'_>, center: (f32, f32), radius: f32, day: i32) -> Result<()> {
    cx.text_centered(
        &day.to_string(),
        (center.0 + radius * 0.56, center.1),
        TextStyle {
            size: radius * 0.30,
            color: accent(),
        },
    )
}

/// One hand as a rounded bar pointing up before rotation.
#[derive(Clone, Copy)]
struct Hand {
    length: f32,
    tail: f32,
    thickness: f32,
    color: Color,
}

/// Hour, minute and second hands with their angles in degrees.
fn hands(radius: f32, px: f32, time: &LocalTime) -> [(f32, Hand); 3] {
    let (hour, minute, second) =
        analog_clock_compute_hand_angles(time.hour, time.minute, time.second, time.millisecond);
    let hand = |length: f32, tail: f32, min_thickness: f32, thickness: f32, color: Color| Hand {
        length: radius * length,
        tail: radius * tail,
        thickness: (min_thickness * px).max(radius * thickness),
        color,
    };
    [
        (hour as f32, hand(0.52, 0.11, 2.5, 0.085, Color::WHITE)),
        (minute as f32, hand(0.74, 0.13, 2.0, 0.065, Color::WHITE)),
        (second as f32, hand(0.82, 0.22, 1.2, 0.022, accent())),
    ]
}

#[cfg(windows)]
fn draw_hands(cx: &DrawCx<'_>, center: (f32, f32), radius: f32, time: &LocalTime) -> Result<()> {
    for (degrees, hand) in hands(radius, cx.scale, time) {
        draw_hand(cx, center, degrees, hand)?;
    }
    Ok(())
}

#[cfg(windows)]
fn draw_hand(cx: &DrawCx<'_>, center: (f32, f32), degrees: f32, hand: Hand) -> Result<()> {
    cx.rotated(degrees, center, || {
        cx.rounded_rect(
            (
                center.0 - hand.thickness / 2.0,
                center.1 - hand.length,
                hand.thickness,
                hand.length + hand.tail,
            ),
            hand.thickness / 2.0,
            hand.color,
        )
    })
}

#[cfg(windows)]
fn draw_hub(cx: &DrawCx<'_>, center: (f32, f32), radius: f32) -> Result<()> {
    let hub = (2.5 * cx.scale).max(radius * 0.06);
    cx.circle(center, hub, accent())?;
    cx.circle(center, hub * 0.42, HUB_HOLE)
}
