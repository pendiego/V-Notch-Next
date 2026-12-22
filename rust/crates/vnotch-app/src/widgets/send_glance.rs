//! The folded pill while a tray item goes to a phone over LocalSend (board `Pill/send-*`): the download card's frame,
//! width and text column, a 24 DIP chip holding the LocalSend logo, and words that repeat the state, so no state rests
//! on colour or motion alone.
//!
//! The logo turns slowly while waiting (the dots pulse in turn) and faster while sending (a thin ring around the chip
//! shows the percent). Done pops a green check badge onto the chip; failed pops a red cross and shakes the chip. With
//! `Motion::still` nothing turns, pulses or shakes and the badge sits at full size.

use crate::widgets::canvas::shim::{Matrix3x2, RectF, Result, Vector2};

use super::canvas::Canvas;
use super::pill_layout::{INSET_DIP, font_dip, mid_y};
use super::pill_width::PillContent;
use crate::draw::{Anchor, CHECK_GLYPH, Color, FitText, TextOptions, Weight};
use crate::localsend::{Direction, SendPill, SendState};
use crate::{i18n, icon_data, theme};
use std::f32::consts::TAU;

/// The state chip's diameter, in DIPs.
const CHIP_DIP: f32 = 24.0;
/// The logo's box inside the chip, in DIPs.
const GLYPH_DIP: f32 = 14.0;
/// LocalSend's teal (`Ls.teal` in `ui/notch/pages/localsend.slint`).
const LOCALSEND_TEAL: Color = Color(0x26, 0xA6, 0x9A, 255);
/// One turn of the logo while waiting and while sending, in ms.
const SPIN_WAIT_MS: f64 = 2400.0;
const SPIN_SEND_MS: f64 = 1200.0;
/// The waiting dots' pulse cycle, in ms.
const DOT_CYCLE_MS: f64 = 1200.0;
/// The progress ring's width, in DIPs; it sits flush outside the chip.
const RING_DIP: f32 = 1.5;
/// The badge's centre offset from the chip's centre, and its radius, in DIPs.
const BADGE_OFFSET_DIP: f32 = 8.0;
const BADGE_R_DIP: f32 = 5.0;
/// The badge pop (0 to 1.15 to 1) and the failed shake, in ms.
pub const POP_MS: f64 = 320.0;
pub const SHAKE_MS: f64 = 420.0;
/// The shake's amplitude in DIPs and its swings.
const SHAKE_DIP: f32 = 3.0;
const SHAKE_SWINGS: f32 = 3.0;
/// Between groups, in DIPs.
const GAP_DIP: f32 = 12.0;
/// Between an icon and its word, in DIPs.
const GAP_IN_DIP: f32 = 6.0;
/// Device name and messages (body role).
const BODY_DIP: f32 = 12.5;
/// "Waiting" and the percent (caption role).
const CAPTION_DIP: f32 = 10.5;
/// The two-line progress state: the name sits this far above the middle, the bar's top this far below.
const LINE_UP_DIP: f32 = 3.0;
const BAR_DOWN_DIP: f32 = 4.5;
const BAR_DIP: f32 = 3.0;
/// The waiting dots: radius, pitch and the width of the three.
const DOT_R_DIP: f32 = 2.0;
const DOT_PITCH_DIP: f32 = 6.0;
const DOTS_DIP: f32 = 16.0;
/// Cross icon on a 256 unit canvas.
const CROSS: &str = "M205.66 194.34a8 8 0 0 1-11.32 11.32L128 139.31l-66.34 66.35a8 8 0 0 1-11.32-11.32L116.69 128L50.34 61.66a8 8 0 0 1 11.32-11.32L128 116.69l66.34-66.35a8 8 0 0 1 11.32 11.32L139.31 128Z";
/// The direction arrows (Phosphor arrow-up and arrow-down) on a 256 unit canvas, and their size in DIPs.
const ARROW_UP: &str = "M205.66 106.34l-72-72a8 8 0 0 0-11.32 0l-72 72a8 8 0 0 0 11.32 11.32L120 59.31V216a8 8 0 0 0 16 0V59.31l58.34 58.35a8 8 0 0 0 11.32-11.32Z";
const ARROW_DOWN: &str = "M205.66 149.66l-72 72a8 8 0 0 1-11.32 0l-72-72a8 8 0 0 1 11.32-11.32L120 196.69V40a8 8 0 0 1 16 0v156.69l58.34-58.35a8 8 0 0 1 11.32 11.32Z";
const ARROW_DIP: f32 = 9.0;

/// How the send chip moves this frame.
#[derive(Debug, Clone, Copy)]
pub struct Motion {
    /// The clock, in ms.
    pub now_ms: f64,
    /// How long the current state has lasted, in ms.
    pub elapsed_ms: f64,
    /// Reduced motion or battery saver: draw the end pose.
    pub still: bool,
}

/// Whether `state` moves `elapsed_ms` after it began (so the pill wants frames).
#[must_use]
pub fn animating(state: SendState, elapsed_ms: f64) -> bool {
    match state {
        SendState::Asking | SendState::Waiting | SendState::Progress(_) => true,
        SendState::Done => elapsed_ms < POP_MS,
        SendState::Failed => elapsed_ms < SHAKE_MS,
    }
}

/// The badge's scale `t_ms` after the state began: 0 to 1.15 over the first 60%, settling to 1.
fn pop_scale(t_ms: f64) -> f32 {
    let t = pop_fraction(t_ms);
    let ease = |x: f32| 1.0 - (1.0 - x) * (1.0 - x);
    if t >= 1.0 {
        1.0
    } else if t < 0.6 {
        1.15 * ease(t / 0.6)
    } else {
        1.15 - 0.15 * ease((t - 0.6) / 0.4)
    }
}

#[allow(clippy::cast_possible_truncation, reason = "a clamped 0..=1 fraction")]
fn pop_fraction(t_ms: f64) -> f32 {
    (t_ms / POP_MS).clamp(0.0, 1.0) as f32
}

/// The chip's horizontal offset in DIPs `t_ms` after a failure: a decaying sine.
#[allow(clippy::cast_possible_truncation, reason = "a clamped 0..=1 fraction")]
fn shake_dx(t_ms: f64) -> f32 {
    let t = (t_ms / SHAKE_MS).clamp(0.0, 1.0) as f32;
    SHAKE_DIP * (TAU * SHAKE_SWINGS * t).sin() * (1.0 - t)
}

/// Where `ms` falls in a cycle of `period` ms, 0 to 1.
#[allow(clippy::cast_possible_truncation, reason = "a 0..=1 fraction")]
fn cycle(ms: f64, period: f64) -> f32 {
    (ms.rem_euclid(period) / period) as f32
}

/// The LocalSend logo fitted to `glyph` (a square) and turned `turn` (0 to 1) about its centre.
fn logo(cx: &dyn Canvas, centre: (f32, f32), glyph: f32, turn: f32) -> Result<()> {
    let Some((x0, y0, x1, y1)) = cx.path_bounds(icon_data::NAV_LOCALSEND) else {
        return Ok(());
    };
    let (w, h) = (x1 - x0, y1 - y0);
    if w <= 0.0 || h <= 0.0 {
        return Ok(());
    }
    let k = (glyph / w).min(glyph / h);
    let fit = Matrix3x2 {
        M11: k,
        M12: 0.0,
        M21: 0.0,
        M22: k,
        M31: centre.0 - (x0 + x1) / 2.0 * k,
        M32: centre.1 - (y0 + y1) / 2.0 * k,
    };
    let spin = Matrix3x2::rotation_around(
        turn * 360.0,
        Vector2 {
            X: centre.0,
            Y: centre.1,
        },
    );
    let paint = crate::icons::PathPaint {
        fill: Some(LOCALSEND_TEAL),
        stroke: None,
    };
    cx.path(icon_data::NAV_LOCALSEND, fit * spin, &paint)
}

/// The done or failed badge at the chip's lower right, `scale` times its size.
fn badge(
    cx: &dyn Canvas,
    chip: (f32, f32),
    s: f32,
    (data, color, scale): (&str, Color, f32),
) -> Result<()> {
    if scale <= 0.0 {
        return Ok(());
    }
    let centre = (chip.0 + BADGE_OFFSET_DIP * s, chip.1 + BADGE_OFFSET_DIP * s);
    let r = BADGE_R_DIP * s * scale;
    cx.circle(centre, r + 1.0 * s * scale, theme::surface_2())?;
    cx.circle(centre, r, color)?;
    let g = r * 1.2;
    cx.icon(
        data,
        (centre.0 - g / 2.0, centre.1 - g / 2.0, g, g),
        Color(255, 255, 255, 255),
    )
}

/// Width of the folded pill for `pill`: the chip, its name or message and the state's trailing label, capped at
/// the resting width. The progress state reserves `100%` so the pill does not widen as the figure grows.
///
/// # Errors
/// Returns the failing text measurement.
#[allow(clippy::cast_possible_truncation, reason = "pill widths are exact DIPs")]
pub fn width(cx: &dyn Canvas, pill: &SendPill) -> Result<f32> {
    let s = cx.scale();
    let body_w = |value: &str| -> Result<f32> {
        let block = line(value, font_dip(BODY_DIP) * s, theme::ink());
        cx.text_width(&block).map(|w| w / s)
    };
    let caption_w = |value: &str| -> Result<f32> {
        let block = caption(value, s);
        cx.text_width(&block).map(|w| w / s)
    };
    // The direction arrow sits in front of the device's name while the transfer runs.
    let arrow_w = ARROW_DIP + GAP_IN_DIP;
    let inner = CHIP_DIP
        + GAP_DIP
        + match pill.state {
            SendState::Asking => {
                body_w(&i18n::tr("localsend.pillAsking").replace("{0}", &pill.alias))?
            }
            SendState::Waiting => {
                let alias_w = body_w(&pill.alias)?;
                let word_w = caption_w(&i18n::tr("clipboard.sendWaitingShort"))?;
                arrow_w + alias_w + GAP_DIP + DOTS_DIP + GAP_IN_DIP + word_w
            }
            SendState::Progress(_) => {
                arrow_w + body_w(&pill.alias)? + GAP_DIP + caption_w("100%")?
            }
            SendState::Done | SendState::Failed => body_w(&ended_message(pill))?,
        };
    let today = PillContent::Send.width_dip() as f32;
    Ok((2.0 * INSET_DIP + inner).min(today))
}

/// Draws `pill` in the folded pill `area` (window pixels).
///
/// # Errors
/// Returns the failing painter call.
#[allow(
    clippy::too_many_lines,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the four board states side by side, each a few calls; the dot alpha is within 90..=255"
)]
pub fn draw(cx: &dyn Canvas, area: RectF, pill: &SendPill, motion: Motion) -> Result<()> {
    let s = cx.scale();
    let mid = mid_y(area);
    let Motion {
        now_ms,
        elapsed_ms,
        still,
    } = motion;
    let dx = if still || pill.state != SendState::Failed {
        0.0
    } else {
        shake_dx(elapsed_ms) * s
    };
    let chip = (area.left + (INSET_DIP + CHIP_DIP / 2.0) * s + dx, mid);
    cx.circle(chip, CHIP_DIP / 2.0 * s, theme::surface_2())?;
    let g = GLYPH_DIP * s;
    let spin = |period: f64| if still { 0.0 } else { cycle(now_ms, period) };
    let pop = if still { 1.0 } else { pop_scale(elapsed_ms) };
    let name_x = area.left + (INSET_DIP + CHIP_DIP + GAP_DIP) * s;
    let right = area.right - INSET_DIP * s;
    let accent = theme::accent();
    match pill.state {
        SendState::Asking => {
            logo(cx, chip, g, spin(SPIN_WAIT_MS))?;
            let message = i18n::tr("localsend.pillAsking").replace("{0}", &pill.alias);
            body(cx, &message, (name_x, mid), right - name_x)
        }
        SendState::Waiting => {
            logo(cx, chip, g, spin(SPIN_WAIT_MS))?;
            let word = i18n::tr("clipboard.sendWaitingShort");
            let word_w = cx.text_width(&caption(&word, s))?;
            let dots_x = right - word_w - (GAP_IN_DIP + DOTS_DIP) * s;
            for i in 0..3u8 {
                let x = dots_x + (DOT_R_DIP + DOT_PITCH_DIP * f32::from(i)) * s;
                let wave = if still {
                    1.0
                } else {
                    0.5 + 0.5 * (TAU * (cycle(now_ms, DOT_CYCLE_MS) - f32::from(i) / 3.0)).cos()
                };
                let ink = Color(accent.0, accent.1, accent.2, 90 + (165.0 * wave) as u8);
                cx.circle((x, mid), DOT_R_DIP * s * (0.7 + 0.4 * wave), ink)?;
            }
            text(cx, &caption(&word, s), (right, mid), (Anchor::Right, None))?;
            let text_x = direction_arrow(cx, pill.direction, (name_x, mid), s)?;
            body(cx, &pill.alias, (text_x, mid), dots_x - GAP_DIP * s - text_x)
        }
        SendState::Progress(pct) => {
            logo(cx, chip, g, spin(SPIN_SEND_MS))?;
            let ring = ((chip), (CHIP_DIP / 2.0 + RING_DIP / 2.0) * s, RING_DIP * s);
            cx.ring_arc(ring, 1.0, theme::track())?;
            cx.ring_arc(ring, f32::from(pct.min(100)) / 100.0, accent)?;
            let line = mid - LINE_UP_DIP * s;
            let label = format!("{pct}%");
            let pct_w = text(
                cx,
                &caption(&label, s),
                (right, line),
                (Anchor::Right, None),
            )?;
            let text_x = direction_arrow(cx, pill.direction, (name_x, line), s)?;
            body(
                cx,
                &pill.alias,
                (text_x, line),
                right - pct_w - GAP_DIP * s - text_x,
            )?;
            let bar = (name_x, mid + BAR_DOWN_DIP * s, right - name_x, BAR_DIP * s);
            cx.rounded_rect(bar, bar.3 / 2.0, theme::track())?;
            let fill = (bar.2 * f32::from(pct.min(100)) / 100.0).max(bar.3);
            cx.rounded_rect((bar.0, bar.1, fill, bar.3), bar.3 / 2.0, accent)
        }
        SendState::Done => {
            logo(cx, chip, g, 0.0)?;
            badge(cx, chip, s, (CHECK_GLYPH, theme::ok(), pop))?;
            let message = ended_message(pill);
            body(cx, &message, (name_x, mid), right - name_x)
        }
        SendState::Failed => {
            logo(cx, chip, g, 0.0)?;
            badge(cx, chip, s, (CROSS, theme::danger(), pop))?;
            let message = ended_message(pill);
            body(cx, &message, (name_x, mid), right - name_x)
        }
    }
}

/// The direction arrow in front of a device name, up when this PC sends and down when it receives, centred on
/// `at.1`; returns where the name starts.
fn direction_arrow(
    cx: &dyn Canvas,
    direction: Direction,
    at: (f32, f32),
    s: f32,
) -> Result<f32> {
    let size = ARROW_DIP * s;
    let data = match direction {
        Direction::Send => ARROW_UP,
        Direction::Receive => ARROW_DOWN,
    };
    cx.icon(data, (at.0, at.1 - size / 2.0, size, size), theme::accent())?;
    Ok(at.0 + size + GAP_IN_DIP * s)
}

fn ended_message(pill: &SendPill) -> String {
    let key = match (pill.direction, pill.state) {
        (Direction::Send, SendState::Done) => "clipboard.sendDone",
        (Direction::Send, _) => "clipboard.sendFailed",
        (Direction::Receive, SendState::Done) => "localsend.inDone",
        (Direction::Receive, _) => "localsend.inFailed",
    };
    i18n::tr(key).replace("{0}", &pill.alias)
}

fn caption(text: &str, s: f32) -> FitText<'_> {
    line(text, font_dip(CAPTION_DIP) * s, theme::ink_dim())
}

fn line(text: &str, size: f32, color: Color) -> FitText<'_> {
    FitText {
        text,
        size,
        line_height: size * 1.3,
        weight: Weight::Regular,
        color,
        centered: false,
    }
}

/// Body text from `origin`, elided to `room` pixels.
fn body(cx: &dyn Canvas, value: &str, origin: (f32, f32), room: f32) -> Result<()> {
    let block = line(value, font_dip(BODY_DIP) * cx.scale(), theme::ink());
    text(cx, &block, origin, (Anchor::Left, Some(room.max(0.0)))).map(|_| ())
}

fn text(
    cx: &dyn Canvas,
    block: &FitText<'_>,
    at: (f32, f32),
    (anchor, max_width): (Anchor, Option<f32>),
) -> Result<f32> {
    let options = TextOptions {
        anchor,
        italic: false,
        max_width,
    };
    cx.text_with(block, at, options)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pop_overshoots_then_settles() {
        assert_eq!(pop_scale(0.0), 0.0);
        assert!(pop_scale(POP_MS * 0.6) > 1.14);
        assert_eq!(pop_scale(POP_MS), 1.0);
    }

    #[test]
    fn shake_dies_out() {
        assert!(shake_dx(SHAKE_MS * 0.1).abs() > 1.0);
        assert!(shake_dx(SHAKE_MS).abs() < 1e-4);
    }

    #[test]
    fn only_the_pop_and_shake_windows_animate_the_end_states() {
        assert!(animating(SendState::Done, 100.0));
        assert!(!animating(SendState::Done, POP_MS));
        assert!(!animating(SendState::Failed, SHAKE_MS));
        assert!(animating(SendState::Progress(5), 1.0e6));
    }
}
