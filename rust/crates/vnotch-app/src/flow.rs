//! `NumberFlow`: when a text changes, digits roll to their new values and other glyphs crossfade.
//!
//! Mirrors `NumberFlowText` in the C# app: a 500 ms `_easeUiOut` tween, with the digits of the two texts
//! paired by place value (aligned on the right), so `10:00` to `09:59` rolls every digit that changed.

use std::cell::RefCell;
use std::time::Instant;

#[cfg(windows)]
use windows::core::Result;

use crate::anim::cubic_bezier;
use crate::draw::Anchor;
#[cfg(windows)]
use crate::draw::{DrawCx, FitText};

/// Duration of one flow, in milliseconds (`AnimationPrimitives._dur500`).
const DURATION_MS: f64 = 500.0;
/// `AnimationPrimitives._easeUiOut`: `cubic-bezier(0.23, 1, 0.32, 1)`.
const EASE_OUT: [f64; 4] = [0.23, 1.0, 0.32, 1.0];

#[derive(Default)]
struct State {
    current: String,
    previous: String,
    started: Option<Instant>,
}

impl State {
    /// Eased progress of the running flow, or `None` when no flow is running.
    fn progress(&self) -> Option<f64> {
        let elapsed = self.started?.elapsed().as_secs_f64() * 1000.0;
        (elapsed < DURATION_MS).then(|| cubic_bezier(EASE_OUT, elapsed / DURATION_MS))
    }
}

/// Where a label goes: its anchor point (window pixels) and how it hangs from that point.
#[derive(Clone, Copy)]
pub struct Place {
    /// The anchor point; its `y` is the vertical centre of the text.
    pub at: (f32, f32),
    /// Which horizontal side of the text sits on `at`.
    pub anchor: Anchor,
}

/// The text of one flowing label; keeps its own flow state, so the owning widget can draw it with `&self`.
#[derive(Default)]
pub struct FlowText {
    state: RefCell<State>,
}

impl FlowText {
    #[cfg(windows)]
    /// Draws `block` at `place`, rolling from the previous text when `block.text` has just changed.
    ///
    /// # Errors
    /// Returns the failing `DirectWrite` / brush call.
    pub fn show(&self, cx: &DrawCx<'_>, block: &FitText<'_>, place: Place) -> Result<()> {
        let mut state = self.state.borrow_mut();
        if state.current != block.text {
            // The very first text is shown as it is; only a later change rolls.
            if !state.current.is_empty() {
                state.previous = std::mem::take(&mut state.current);
                state.started = Some(Instant::now());
            }
            block.text.clone_into(&mut state.current);
        }
        match state.progress() {
            Some(p) if !state.previous.is_empty() => {
                let flow = Flow {
                    from: &state.previous,
                    to: block.text,
                    block,
                    place,
                    progress: p,
                };
                draw_flow(cx, &flow)
            }
            _ => {
                state.previous.clear();
                state.started = None;
                cx.text_anchored(block, place.at, place.anchor)
            }
        }
    }

    /// Whether a roll is running at this moment, so the owner keeps drawing frames until it settles.
    #[must_use]
    pub fn busy(&self) -> bool {
        self.state.borrow().progress().is_some()
    }
}

#[cfg(windows)]
/// One roll: the texts, the style they are drawn with and the animation position.
struct Flow<'a> {
    from: &'a str,
    to: &'a str,
    block: &'a FitText<'a>,
    place: Place,
    progress: f64,
}

#[cfg(windows)]
/// A glyph to draw: its character, left edge and opacity.
#[derive(Clone, Copy)]
struct Glyph {
    ch: char,
    x: f32,
    opacity: f32,
}

#[cfg(windows)]
fn lerp(from: f32, to: f32, t: f32) -> f32 {
    from + (to - from) * t
}

#[cfg(windows)]
fn digit(ch: char) -> Option<u32> {
    ch.to_digit(10)
}

#[cfg(windows)]
/// Left edge of a `width`-wide block anchored at `at.0`.
fn left_edge(at_x: f32, width: f32, anchor: Anchor) -> f32 {
    match anchor {
        Anchor::Left => at_x,
        Anchor::Center => at_x - width / 2.0,
        Anchor::Right => at_x - width,
    }
}

#[cfg(windows)]
/// Left edge of every character of `text` as drawn in `block`, relative to the block's left edge.
fn char_offsets(cx: &DrawCx<'_>, block: &FitText<'_>, text: &str) -> Result<Vec<f32>> {
    text.char_indices()
        .map(|(i, _)| {
            cx.text_width(&FitText {
                text: &text[..i],
                ..*block
            })
        })
        .collect()
}

#[cfg(windows)]
/// A digit that rolls from `from` to `to`, drawn at `x`.
struct Roll {
    from: u32,
    to: u32,
    x: f32,
}

#[cfg(windows)]
/// The glyphs of both texts for the current progress, paired by place value (aligned on the right).
fn glyph_plan(cx: &DrawCx<'_>, flow: &Flow<'_>) -> Result<(Vec<Glyph>, Vec<Roll>)> {
    let block = flow.block;
    let to_width = cx.text_width(&FitText {
        text: flow.to,
        ..*block
    })?;
    let from_width = cx.text_width(&FitText {
        text: flow.from,
        ..*block
    })?;
    let to = Line {
        chars: flow.to.chars().collect(),
        x: char_offsets(cx, block, flow.to)?,
        left: left_edge(flow.place.at.0, to_width, flow.place.anchor),
    };
    let from = Line {
        chars: flow.from.chars().collect(),
        x: char_offsets(cx, block, flow.from)?,
        left: left_edge(flow.place.at.0, from_width, flow.place.anchor),
    };
    let p = flow.progress as f32;
    let mut glyphs = Vec::new();
    let mut rolls = Vec::new();
    push_paired(&mut glyphs, &mut rolls, (&from, &to), p);
    push_unpaired(&mut glyphs, (&from, &to), p);
    Ok((glyphs, rolls))
}

#[cfg(windows)]
/// Pairs each new character with the old one at the same place value and moves it between them.
fn push_paired(glyphs: &mut Vec<Glyph>, rolls: &mut Vec<Roll>, (from, to): (&Line, &Line), p: f32) {
    let shift = from.chars.len() as isize - to.chars.len() as isize;
    for (i, &ch) in to.chars.iter().enumerate() {
        let x_to = to.left + to.x[i];
        let j = i as isize + shift;
        let Some(&old) = usize::try_from(j).ok().and_then(|j| from.chars.get(j)) else {
            glyphs.push(Glyph {
                ch,
                x: x_to,
                opacity: p,
            });
            continue;
        };
        let x_from = from.left + from.x[j as usize];
        push_pair(glyphs, rolls, ((old, ch), (x_from, x_to)), p);
    }
}

#[cfg(windows)]
/// One paired character: a digit that changed rolls, an unchanged one slides, anything else crossfades.
fn push_pair(
    glyphs: &mut Vec<Glyph>,
    rolls: &mut Vec<Roll>,
    pair: ((char, char), (f32, f32)),
    p: f32,
) {
    let ((old, ch), (x_from, x_to)) = pair;
    match (digit(old), digit(ch)) {
        (Some(from), Some(to)) if old != ch => rolls.push(Roll {
            from,
            to,
            x: lerp(x_from, x_to, p),
        }),
        _ if old == ch => glyphs.push(Glyph {
            ch,
            x: lerp(x_from, x_to, p),
            opacity: 1.0,
        }),
        _ => {
            glyphs.push(Glyph {
                ch: old,
                x: x_from,
                opacity: 1.0 - p,
            });
            glyphs.push(Glyph {
                ch,
                x: x_to,
                opacity: p,
            });
        }
    }
}

#[cfg(windows)]
/// A laid-out text: its characters, the left edge of each one and the text's own left edge.
struct Line {
    chars: Vec<char>,
    x: Vec<f32>,
    left: f32,
}

#[cfg(windows)]
/// Old characters with no counterpart in the new text fade out where they were; new characters
/// without one were pushed by `push_paired` as they appear.
fn push_unpaired(glyphs: &mut Vec<Glyph>, (from, to): (&Line, &Line), p: f32) {
    let shift = from.chars.len() as isize - to.chars.len() as isize;
    for (j, &old) in from.chars.iter().enumerate() {
        let i = j as isize - shift;
        let paired = usize::try_from(i).is_ok_and(|i| i < to.chars.len());
        if !paired {
            glyphs.push(Glyph {
                ch: old,
                x: from.left + from.x[j],
                opacity: 1.0 - p,
            });
        }
    }
}

#[cfg(windows)]
fn draw_flow(cx: &DrawCx<'_>, flow: &Flow<'_>) -> Result<()> {
    let (glyphs, rolls) = glyph_plan(cx, flow)?;
    let p = flow.progress as f32;
    let centre = flow.place.at.1;
    for g in glyphs {
        let faded = cx.faded(g.opacity.clamp(0.0, 1.0));
        draw_glyph(&faded, flow.block, g.ch, (g.x, centre))?;
    }
    for roll in rolls {
        draw_roll(cx, flow.block, &roll, (p, centre))?;
    }
    Ok(())
}

#[cfg(windows)]
/// Draws one digit rolling through the digits between `roll.from` and `roll.to`, clipped to its cell.
///
/// `progress` and `centre` are `(eased progress, vertical centre)`. At progress `v` the two digits around
/// `v` show, each shifted by its fraction of a line, so the digit moves up or down the strip as `v` moves.
fn draw_roll(
    cx: &DrawCx<'_>,
    block: &FitText<'_>,
    roll: &Roll,
    (progress, centre): (f32, f32),
) -> Result<()> {
    let value = lerp(roll.from as f32, roll.to as f32, progress);
    let whole = value.floor();
    let frac = value - whole;
    let base = whole as u32;
    let line = block.line_height;
    let width = cx.text_width(&FitText {
        text: "0",
        ..*block
    })?;
    let cell = windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
        left: roll.x - 1.0,
        top: centre - line / 2.0,
        right: roll.x + width + 1.0,
        bottom: centre + line / 2.0,
    };
    cx.clipped(cell, || {
        let upper = digit_char(base);
        let lower = digit_char(base + 1);
        draw_glyph(cx, block, upper, (roll.x, centre - frac * line))?;
        draw_glyph(cx, block, lower, (roll.x, centre + (1.0 - frac) * line))
    })
}

#[cfg(windows)]
fn digit_char(value: u32) -> char {
    char::from_digit(value % 10, 10).unwrap_or('0')
}

#[cfg(windows)]
fn draw_glyph(cx: &DrawCx<'_>, block: &FitText<'_>, ch: char, at: (f32, f32)) -> Result<()> {
    let mut buf = [0u8; 4];
    let text = ch.encode_utf8(&mut buf);
    cx.text_anchored(&FitText { text, ..*block }, at, Anchor::Left)
}
