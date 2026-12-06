//! Draws one settings row and its control (C# `SettingRowBorder` cards with a label, hint and an
//! editor on the right, or a list below) and records the row's clickable and focusable regions.
#![allow(
    clippy::many_single_char_names,
    reason = "drawing code names the canvas `c`, settings `s` and geometry `x`, `y`, `w`, `h`"
)]

use vnotch_core::settings::model::NotchSettings;
use windows::core::Result;

use super::paint::{
    BG, BORDER, CARD, CARD_HOVER, CONTENT_W, CONTENT_X, Canvas, DANGER, EDGE_HOVER, FIELD,
    FIELD_EDGE, FIELD_HOVER, FIELD_PRESSED, INK, LIST_PITCH, MUTED, ON_ACCENT, RADIUS, TRACK,
    WARNING, focusable, push_content_hit, tone_color,
};
use super::schema::{Button, Control, Hint, Notice, Range, Row, TextKind, Tone};
use super::search::Entry;
use super::text::{self, Align, Style};
use super::textbuf::TextBuf;
use super::ui::{Drag, Focus, Hit, Part, Rect, Target, Ui};
use super::{edit, has_tr, pages::PAGES, value};
use crate::draw::Color;
use crate::i18n;

const PAD_X: f32 = 18.0;
const PAD_Y: f32 = 14.0;
const ROW_GAP: f32 = 8.0;
const MIN_ROW_H: f32 = 56.0;
const CONTROL_H: f32 = 32.0;
const CONTROL_GAP: f32 = 16.0;
const CHILD_INDENT: f32 = 22.0;
const TOGGLE_W: f32 = 40.0;
const TOGGLE_H: f32 = 22.0;
const VALUE_W: f32 = 72.0;
const SLIDER_H: f32 = 20.0;
const SLIDER_GAP: f32 = 10.0;
/// Grab room either side of a slider track.
const HIT_MARGIN: f32 = 8.0;
const BOX_W: f32 = 230.0;
const TEXT_W: f32 = 240.0;
const RADIO_W: f32 = 116.0;
const SWATCH: f32 = 22.0;
const SWATCH_GAP: f32 = 9.0;
const ITEM_H: f32 = 40.0;
const DISABLED: f32 = 0.4;

/// The result of drawing one row.
pub(super) struct Drawn {
    /// Height taken, gap included.
    pub height: f32,
    /// The dropdown box when this row's dropdown is open.
    pub anchor: Option<Rect>,
    /// The card rectangle this row fills, when it is drawn inside a card group.
    pub card: Option<Rect>,
}

/// Horizontal placement of a row: left edge and width.
#[derive(Clone, Copy)]
struct Band {
    x: f32,
    w: f32,
}

fn band(row: &Row) -> Band {
    let indent = if row.child { CHILD_INDENT } else { 0.0 };
    Band {
        x: CONTENT_X + indent,
        w: CONTENT_W - indent,
    }
}

/// Where a row sits in its card group; `first` and `last` round the group's corners.
#[derive(Clone, Copy)]
pub(super) struct Edges {
    /// No card row above this one in the group.
    pub first: bool,
    /// No card row below this one in the group.
    pub last: bool,
}

/// Whether row `entry` can share a line with a neighbour: a plain toggle or slider.
pub(super) fn pairable(entry: Entry) -> bool {
    let r = entry.row();
    !r.child && matches!(r.control, Control::Toggle { .. } | Control::Slider(..))
}

/// Every card row is its own rounded tile; rows no longer share a frame.
pub(super) fn edges(_ui: &Ui, _entries: &[Entry], _i: usize) -> Edges {
    Edges {
        first: true,
        last: true,
    }
}

/// Space after a row: only the last row of a group opens a gap, rows inside it touch.
fn gap(edges: Edges) -> f32 {
    if edges.last { ROW_GAP } else { 0.0 }
}

/// Draws row `place.0` at top `place.1`, sitting at `place.2` in its card group.
pub(super) fn row(
    c: &Canvas<'_>,
    ui: &mut Ui,
    s: &mut NotchSettings,
    place: (Entry, f32, Edges),
) -> Result<Drawn> {
    let (entry, y, edges) = place;
    let r = entry.row();
    let enabled = ui.enabled(entry);
    let fc = if enabled {
        c.faded(1.0)
    } else {
        c.faded(DISABLED)
    };
    let plain = |height| Drawn {
        height,
        anchor: None,
        card: None,
    };
    Ok(match r.control {
        Control::Section => plain(section(&fc, ui, entry, y)?),
        Control::Note => plain(paragraph(&fc, r, y, MUTED)?),
        Control::Warning => plain(paragraph(&fc, r, y, WARNING)?),
        Control::NavTabs | Control::Order(_) | Control::Presets => {
            block_row(&fc, ui, s, (entry, y, enabled, edges))?
        }
        _ => inline_row(&fc, ui, s, (entry, y, enabled, edges))?,
    })
}

fn section(c: &Canvas<'_>, ui: &mut Ui, entry: Entry, y: f32) -> Result<f32> {
    let r = entry.row();
    let mut label = i18n::tr(r.label);
    if ui.searching() {
        label = format!("{} · {label}", i18n::tr(PAGES[entry.page].label));
    }
    // Eyebrow: the muted uppercase label.
    let text_x = CONTENT_X + 4.0;
    let layout = c.lay(
        &label.to_uppercase(),
        Style::strong(10.5).within(CONTENT_W - 18.0),
    )?;
    c.draw_text(&layout, (text_x, y + 16.0), MUTED)?;
    if let Some(key) = shown_badge(r, &ui.draft) {
        let x = text_x + text::width(&layout, c.scale)? + 8.0;
        badge(c, &i18n::tr(key), (x, y + 14.0))?;
    }
    if ui.foldable(entry) {
        fold_mark(c, ui, entry, y)?;
    }
    Ok(38.0)
}

fn fold_mark(c: &Canvas<'_>, ui: &mut Ui, entry: Entry, y: f32) -> Result<()> {
    let target = Target::Control(entry, Part::Main);
    let color = if ui.hover == Some(target) { INK } else { MUTED };
    let folded = ui.folded(entry);
    let text = if folded {
        format!("{} +", ui.section_len(entry))
    } else {
        "-".to_owned()
    };
    let mark = c.lay(&text, Style::strong(13.0).mono())?;
    let x = CONTENT_X + CONTENT_W - text::width(&mark, c.scale)? - 6.0;
    c.draw_text(&mark, (x, y + 13.0), color)?;
    let rect = Rect {
        x: CONTENT_X,
        y,
        w: CONTENT_W,
        h: 38.0,
    };
    register(c, ui, (rect, target, true), 8.0)
}

fn paragraph(c: &Canvas<'_>, r: &Row, y: f32, color: Color) -> Result<f32> {
    let b = band(r);
    let h = c.text(
        &i18n::tr(r.label),
        Style::body(12.5).wrapped().within(b.w - 8.0),
        (b.x + 4.0, y + 4.0),
        color,
    )?;
    Ok(h + 8.0 + ROW_GAP)
}

fn shown_badge(r: &Row, s: &NotchSettings) -> Option<&'static str> {
    let key = r.badge?;
    r.badge_when.is_none_or(|p| p(s)).then_some(key)
}

/// Draws a small pill badge with its top-left at `at`; returns its width.
fn badge(c: &Canvas<'_>, label: &str, at: (f32, f32)) -> Result<f32> {
    let layout = c.lay(label, Style::strong(9.5).mono())?;
    let w = text::width(&layout, c.scale)? + 12.0;
    c.fill(
        Rect {
            x: at.0,
            y: at.1,
            w,
            h: 17.0,
        },
        5.0,
        Color(255, 255, 255, 0x1E),
    )?;
    c.draw_text(&layout, (at.0 + 6.0, at.1 + 2.5), INK)?;
    Ok(w)
}

// ---- label and hint -----------------------------------------------------------------------------

/// The label, badge and secondary lines of a row, laid out for `width`.
struct Copy {
    label: Option<windows::Win32::Graphics::DirectWrite::IDWriteTextLayout>,
    label_h: f32,
    label_w: f32,
    badge: Option<String>,
    lines: Vec<(
        windows::Win32::Graphics::DirectWrite::IDWriteTextLayout,
        Color,
        f32,
    )>,
}

impl Copy {
    fn height(&self) -> f32 {
        self.label_h + self.lines.iter().map(|(_, _, h)| h + 3.0).sum::<f32>()
    }
}

fn hint_text(r: &Row, s: &NotchSettings) -> Option<String> {
    let text = match r.hint {
        Hint::None => return None,
        Hint::Auto => {
            let key = format!("{}.hint", r.label);
            if !has_tr(&key) {
                return None;
            }
            i18n::tr(&key)
        }
        Hint::Key(k) => i18n::tr(k),
        Hint::Dynamic(f) => f(s),
    };
    (!text.trim().is_empty()).then_some(text)
}

fn label_text(ui: &Ui, entry: Entry) -> String {
    let r = entry.row();
    let label = i18n::tr(r.label);
    if ui.searching() {
        format!("{} · {label}", i18n::tr(PAGES[entry.page].label))
    } else {
        label
    }
}

fn secondary(ui: &Ui, entry: Entry) -> Vec<(String, Color)> {
    let r = entry.row();
    let mut out = Vec::new();
    if let Control::Status(f) = r.control
        && let Some(n) = f(&ui.draft)
    {
        out.push((n.text, tone_color(n.tone)));
    }
    if let Some(h) = hint_text(r, &ui.draft) {
        out.push((h, MUTED));
    }
    if let Some(n) = ui.notice(entry) {
        out.push((n.text.clone(), tone_color(n.tone)));
    }
    out
}

fn copy(c: &Canvas<'_>, ui: &Ui, entry: Entry, width: f32) -> Result<Copy> {
    let r = entry.row();
    let label_str = label_text(ui, entry);
    let (label, label_h, label_w) = if label_str.trim().is_empty() {
        (None, 0.0, 0.0)
    } else {
        let l = c.lay(&label_str, Style::body(13.0).wrapped().within(width))?;
        let h = c.height(&l)?;
        let w = text::width(&l, c.scale)?.min(width);
        (Some(l), h, w)
    };
    let mut lines = Vec::new();
    for (t, color) in secondary(ui, entry) {
        let l = c.lay(&t, Style::body(11.5).wrapped().within(width))?;
        let h = c.height(&l)?;
        lines.push((l, color, h));
    }
    Ok(Copy {
        label,
        label_h,
        label_w,
        badge: shown_badge(r, &ui.draft).map(i18n::tr),
        lines,
    })
}

fn draw_copy(c: &Canvas<'_>, copy: &Copy, at: (f32, f32)) -> Result<()> {
    let (x, mut y) = at;
    if let Some(label) = &copy.label {
        c.draw_text(label, (x, y), INK)?;
        if let Some(b) = &copy.badge {
            badge(c, b, (x + copy.label_w + 8.0, y + 1.0))?;
        }
    }
    y += copy.label_h;
    for (layout, color, h) in &copy.lines {
        y += 3.0;
        c.draw_text(layout, (x, y), *color)?;
        y += h;
    }
    Ok(())
}

/// Paints one row's share of its card group: the square fill, the group's rounded corners on its first
/// and last row, and a hairline above every row but the first.
fn card(c: &Canvas<'_>, fill: Color, rect: Rect, edges: Edges) -> Result<()> {
    c.fill(rect, 0.0, fill)?;
    if edges.first {
        round_side(c, rect, fill, true)?;
    }
    if edges.last {
        round_side(c, rect, fill, false)?;
    }
    if !edges.first {
        c.fill(Rect { h: 1.0, ..rect }, 0.0, BORDER)?;
    }
    Ok(())
}

/// The fill of row `entry`'s card: the hover colour while the pointer is on it.
fn row_fill(ui: &Ui, entry: Entry) -> Color {
    if ui.hover.and_then(Target::entry) == Some(entry) {
        CARD_HOVER
    } else {
        CARD
    }
}

/// Rounds the two corners of `rect` on its top or bottom side: each corner square goes back to the page
/// colour, and a disc of the row's fill takes its inner quarter.
fn round_side(c: &Canvas<'_>, rect: Rect, fill: Color, top: bool) -> Result<()> {
    const R: f32 = RADIUS;
    let y0 = if top { rect.y } else { rect.y + rect.h - R };
    for left in [true, false] {
        let x0 = if left { rect.x } else { rect.x + rect.w - R };
        c.fill(
            Rect {
                x: x0,
                y: y0,
                w: R,
                h: R,
            },
            0.0,
            BG,
        )?;
        let center = (
            x0 + if left { R } else { 0.0 },
            y0 + if top { R } else { 0.0 },
        );
        c.disc(center, R, fill)?;
    }
    Ok(())
}

// ---- inline rows --------------------------------------------------------------------------------

#[allow(
    clippy::too_many_lines,
    reason = "one row layout: card, copy and control placed in turn, split only by rustfmt wrapping"
)]
fn inline_row(
    c: &Canvas<'_>,
    ui: &mut Ui,
    s: &mut NotchSettings,
    place: (Entry, f32, bool, Edges),
) -> Result<Drawn> {
    let (entry, y, enabled, edges) = place;
    let r = entry.row();
    let b = ui.lane.map_or_else(|| band(r), |(x, w)| Band { x, w });
    // A slider takes the card's full width under its label; its value sits on the label line.
    let stacked = matches!(r.control, Control::Slider(..));
    let control_w = if stacked { 0.0 } else { control_width(c, r)? };
    let text_w = if stacked {
        b.w - 2.0 * PAD_X - VALUE_W - CONTROL_GAP
    } else {
        b.w - 2.0 * PAD_X - control_w - if control_w > 0.0 { CONTROL_GAP } else { 0.0 }
    };
    let words = copy(c, ui, entry, text_w)?;
    if words.label.is_none() && words.lines.is_empty() && control_w == 0.0 && !stacked {
        return Ok(Drawn {
            height: 0.0,
            anchor: None,
            card: None,
        });
    }
    let h = if stacked {
        words.height() + SLIDER_H + SLIDER_GAP + 2.0 * PAD_Y
    } else {
        (words.height().max(CONTROL_H) + 2.0 * PAD_Y).max(MIN_ROW_H)
    };
    let rect = Rect {
        x: b.x,
        y,
        w: b.w,
        h,
    };
    card(c, row_fill(ui, entry), rect, edges)?;
    draw_copy(c, &words, (b.x + PAD_X, y + PAD_Y))?;
    push_content_hit(ui, rect, Target::Row(entry));
    let slot = if stacked {
        Rect {
            x: b.x + PAD_X,
            y: y + PAD_Y + words.height() + SLIDER_GAP,
            w: b.w - 2.0 * PAD_X,
            h: SLIDER_H,
        }
    } else {
        Rect {
            x: b.x + b.w - PAD_X - control_w,
            y: y + (h - CONTROL_H) / 2.0,
            w: control_w,
            h: CONTROL_H,
        }
    };
    if let Control::Slider(num, range) = r.control {
        c.text(
            &slider_text(edit::displayed(num, range, s), range),
            Style::body(12.5)
                .mono()
                .aligned(Align::Trailing)
                .within(VALUE_W),
            (b.x + b.w - PAD_X - VALUE_W, y + PAD_Y),
            MUTED,
        )?;
    }
    let anchor = control(c, ui, s, (entry, slot, enabled))?;
    Ok(Drawn {
        height: h + gap(edges),
        anchor,
        card: Some(rect),
    })
}

fn caption(b: &Button, s: &NotchSettings) -> String {
    b.caption_fn.map_or_else(|| i18n::tr(b.caption), |f| f(s))
}

/// Width of a button captioned by i18n key `key`.
pub(super) fn button_width(c: &Canvas<'_>, key: &str) -> Result<f32> {
    let layout = c.lay(&i18n::tr(key), Style::strong(13.0))?;
    Ok(text::width(&layout, c.scale)? + 32.0)
}

fn caption_width(c: &Canvas<'_>, text: &str) -> Result<f32> {
    let layout = c.lay(text, Style::strong(13.0))?;
    Ok((text::width(&layout, c.scale)? + 32.0).max(84.0))
}

fn control_width(c: &Canvas<'_>, r: &Row) -> Result<f32> {
    let s = crate::settings_ui::live::current();
    Ok(match r.control {
        Control::Toggle { .. } => TOGGLE_W,
        Control::Slider(..) => 0.0,
        Control::Choice(..) => BOX_W,
        Control::Radio(..) => 2.0 * RADIO_W,
        Control::Text(..) | Control::Secret(_) => TEXT_W,
        Control::Accent => 9.0 * SWATCH + 8.0 * SWATCH_GAP,
        Control::Button(b) => caption_width(c, &caption(&b, &s))?,
        _ => 0.0,
    })
}

#[allow(
    clippy::too_many_lines,
    reason = "one match arm per control kind, each short"
)]
fn control(
    c: &Canvas<'_>,
    ui: &mut Ui,
    s: &mut NotchSettings,
    place: (Entry, Rect, bool),
) -> Result<Option<Rect>> {
    let (entry, slot, enabled) = place;
    let r = entry.row();
    match r.control {
        Control::Toggle { .. } => {
            let on = edit::toggled(r, s);
            toggle(c, ui, (entry, slot, enabled), on)?;
        }
        Control::Slider(num, range) => {
            let shown = edit::displayed(num, range, s);
            slider(c, ui, (entry, slot, enabled), (shown, range))?;
        }
        Control::Choice(..) => return dropdown_box(c, ui, s, (entry, slot, enabled)),
        Control::Radio(field, off, on) => {
            let value = *field(s);
            radio(c, ui, (entry, slot, enabled), (value, [off, on]))?;
        }
        Control::Text(..) => text_box(c, ui, s, (entry, slot, enabled))?,
        Control::Secret(_) => secret_box(c, ui, s, (entry, slot, enabled))?,
        Control::Accent => swatches(c, ui, (entry, slot, enabled))?,
        Control::Button(b) => {
            let label = caption(&b, s);
            button(
                c,
                ui,
                (entry, slot, enabled),
                (&label, Part::Main, b.primary),
            )?;
        }
        _ => {}
    }
    Ok(None)
}

/// Registers a control region: clickable and focusable when enabled.
fn register(c: &Canvas<'_>, ui: &mut Ui, hit: (Rect, Target, bool), radius: f32) -> Result<()> {
    let (rect, target, enabled) = hit;
    if enabled {
        focusable(c, ui, Hit { rect, target }, radius)?;
    }
    Ok(())
}

fn state_fill(ui: &Ui, target: Target, base: (Color, Color, Color)) -> Color {
    if ui.pressed == Some(target) {
        base.2
    } else if ui.hover == Some(target) {
        base.1
    } else {
        base.0
    }
}

fn toggle(c: &Canvas<'_>, ui: &mut Ui, place: (Entry, Rect, bool), on: bool) -> Result<()> {
    let (entry, slot, enabled) = place;
    let target = Target::Control(entry, Part::Main);
    let track = Rect {
        x: slot.x + slot.w - TOGGLE_W,
        y: slot.y + (slot.h - TOGGLE_H) / 2.0,
        w: TOGGLE_W,
        h: TOGGLE_H,
    };
    let radius = TOGGLE_H / 2.0;
    let knob = if on {
        // The accent is the ON colour; the dark knob reads on every swatch.
        let fill = state_fill(ui, target, (c.accent, c.accent_strong, shade(c.accent)));
        c.fill(track, radius, fill)?;
        ON_ACCENT
    } else {
        let fill = state_fill(ui, target, (FIELD, FIELD_HOVER, FIELD_PRESSED));
        c.fill(track, radius, fill)?;
        c.outline(track, radius, FIELD_EDGE, c.scale)?;
        INK
    };
    let x = if on {
        track.x + track.w - radius
    } else {
        track.x + radius
    };
    c.disc((x, track.y + radius), radius - 2.5, knob)?;
    register(c, ui, (track, target, enabled), radius)
}

/// `color` pressed: each channel at seven eighths.
fn shade(color: Color) -> Color {
    let dim = |v: u8| u8::try_from(u16::from(v) * 7 / 8).unwrap_or(0);
    Color(dim(color.0), dim(color.1), dim(color.2), 255)
}

/// The track of a slider inside its control rectangle.
#[must_use]
pub(super) fn slider_track(slot: Rect) -> Rect {
    Rect {
        x: slot.x,
        y: slot.y + slot.h / 2.0 - 2.0,
        w: slot.w,
        h: 4.0,
    }
}

/// The pointer target of a slider: its track plus a margin of grab room on each side.
fn slider_hit(slot: Rect) -> Rect {
    let track = slider_track(slot);
    Rect {
        x: track.x - HIT_MARGIN,
        w: track.w + 2.0 * HIT_MARGIN,
        ..slot
    }
}

/// The drawn track recovered from the hit rectangle [`slider_hit`] recorded.
#[must_use]
pub(super) fn track_in_hit(hit: Rect) -> Rect {
    Rect {
        x: hit.x + HIT_MARGIN,
        y: hit.y + hit.h / 2.0 - 2.0,
        w: hit.w - 2.0 * HIT_MARGIN,
        h: 4.0,
    }
}

/// Value text of a slider (C# `ElasticSlider.UpdateValueText`: integer + unit, `Auto` at 0 fps).
fn slider_text(shown: f64, range: Range) -> String {
    let unit = if has_tr(range.unit) {
        i18n::tr(range.unit)
    } else {
        range.unit.to_owned()
    };
    if range.unit == " fps" && shown.round() == 0.0 {
        return i18n::tr("settings.fps.auto");
    }
    format!("{}{unit}", value::number_text(shown, range.step))
}

/// A slider knob: white, ringed in the card colour so it reads over the accent fill.
fn knob(c: &Canvas<'_>, center: (f32, f32), active: bool) -> Result<()> {
    let r = if active { 8.0 } else { 7.0 };
    c.disc(center, r + 2.0, CARD)?;
    c.disc(center, r, INK)
}

fn slider(
    c: &Canvas<'_>,
    ui: &mut Ui,
    place: (Entry, Rect, bool),
    gauge: (f64, Range),
) -> Result<()> {
    let (entry, slot, enabled) = place;
    let (shown, range) = gauge;
    let target = Target::Control(entry, Part::Main);
    let track = slider_track(slot);
    c.fill(track, 2.0, TRACK)?;
    let t = value::fraction(shown, range.min, range.max) as f32;
    let filled = Rect {
        w: track.w * t,
        ..track
    };
    c.fill(filled, 2.0, c.accent)?;
    let active =
        ui.hover == Some(target) || matches!(ui.drag, Some(Drag::Slider(e, _)) if e == entry);
    let center = (track.x + track.w * t, track.y + 2.0);
    knob(c, center, active)?;
    let hit = slider_hit(slot);
    if enabled {
        focusable(c, ui, Hit { rect: hit, target }, 8.0)?;
    }
    Ok(())
}

fn dropdown_box(
    c: &Canvas<'_>,
    ui: &mut Ui,
    s: &mut NotchSettings,
    place: (Entry, Rect, bool),
) -> Result<Option<Rect>> {
    let (entry, slot, enabled) = place;
    let r = entry.row();
    let target = Target::Control(entry, Part::Main);
    let choices = edit::options(r, s);
    let stored = edit::choice_value(r, s);
    let label = choices
        .get(edit::selected_index(&choices, &stored))
        .map_or_else(String::new, |ch| ch.label.clone());
    let pill = slot.h / 2.0;
    c.fill(
        slot,
        pill,
        state_fill(ui, target, (FIELD, FIELD_HOVER, FIELD_PRESSED)),
    )?;
    c.outline(slot, pill, FIELD_EDGE, c.scale)?;
    c.text(
        &label,
        Style::body(13.0).within(slot.w - 36.0).ellipsis(),
        (slot.x + 14.0, slot.y + (slot.h - 17.0) / 2.0),
        INK,
    )?;
    c.glyph(
        '\u{E70D}',
        (slot.x + slot.w - 16.0, slot.y + slot.h / 2.0),
        10.0,
        MUTED,
    )?;
    register(c, ui, (slot, target, enabled), pill)?;
    Ok(ui.open.filter(|(e, _)| *e == entry).map(|_| slot))
}

fn radio(
    c: &Canvas<'_>,
    ui: &mut Ui,
    place: (Entry, Rect, bool),
    state: (bool, [&'static str; 2]),
) -> Result<()> {
    let (entry, slot, enabled) = place;
    let (value, labels) = state;
    c.fill(slot, slot.h / 2.0, FIELD)?;
    for (i, key) in labels.iter().enumerate() {
        let seg = Rect {
            x: slot.x + i as f32 * RADIO_W + 2.0,
            y: slot.y + 2.0,
            w: RADIO_W - 4.0,
            h: slot.h - 4.0,
        };
        let target = Target::Control(entry, Part::Option(i));
        let selected = value == (i == 1);
        if selected {
            c.fill(seg, seg.h / 2.0, INK)?;
        } else if ui.hover == Some(target) {
            c.fill(seg, seg.h / 2.0, FIELD_HOVER)?;
        }
        c.text(
            &i18n::tr(key),
            Style::strong(12.0).centered().within(seg.w - 8.0),
            (seg.x + 4.0, seg.y + (seg.h - 16.0) / 2.0),
            if selected { ON_ACCENT } else { MUTED },
        )?;
        let hit = Rect {
            y: slot.y,
            h: slot.h,
            ..seg
        };
        register(c, ui, (hit, target, enabled), slot.h / 2.0)?;
    }
    Ok(())
}

fn text_box(
    c: &Canvas<'_>,
    ui: &mut Ui,
    s: &mut NotchSettings,
    place: (Entry, Rect, bool),
) -> Result<()> {
    let (entry, slot, enabled) = place;
    let target = Target::Control(entry, Part::Main);
    let focused = ui.focus == Focus::Field(entry);
    let pill = slot.h / 2.0;
    c.fill(
        slot,
        pill,
        state_fill(ui, target, (FIELD, FIELD_HOVER, FIELD)),
    )?;
    let edge = if focused { c.accent } else { FIELD_EDGE };
    c.outline(slot, pill, edge, c.scale)?;
    let origin = (slot.x + 14.0, slot.y + (slot.h - 17.0) / 2.0);
    let width = slot.w - 28.0;
    let style = if matches!(entry.row().control, Control::Text(_, TextKind::Hotkey)) {
        Style::body(13.0).mono()
    } else {
        Style::body(13.0)
    };
    if focused {
        let buf = ui.field.clone();
        edit_text(c, &buf, true, (origin, width, style))?;
    } else {
        let stored = edit::text_value(entry.row(), s);
        let (shown, ink) = match entry.row().placeholder {
            Some(key) if stored.is_empty() => (i18n::tr(key), MUTED),
            _ => (stored, INK),
        };
        c.clipped(slot, || c.text(&shown, style, origin, ink).map(|_| ()))?;
    }
    register(c, ui, (slot, target, enabled), pill)
}

#[allow(
    clippy::too_many_lines,
    reason = "straight-line drawing of one widget, split only by rustfmt wrapping"
)]
fn secret_box(
    c: &Canvas<'_>,
    ui: &mut Ui,
    s: &mut NotchSettings,
    place: (Entry, Rect, bool),
) -> Result<()> {
    let (entry, slot, enabled) = place;
    let target = Target::Control(entry, Part::Main);
    let focused = ui.focus == Focus::Field(entry);
    let shown = ui.revealed.contains(&entry);
    let field = Rect {
        w: slot.w - 36.0,
        ..slot
    };
    let pill = field.h / 2.0;
    c.fill(
        field,
        pill,
        state_fill(ui, target, (FIELD, FIELD_HOVER, FIELD)),
    )?;
    if focused {
        c.outline(field, pill, c.accent, c.scale)?;
    }
    let buf = if focused {
        ui.field.clone()
    } else {
        TextBuf::new(&edit::text_value(entry.row(), s))
    };
    let display = if shown { buf.clone() } else { masked(&buf) };
    let origin = (field.x + 14.0, field.y + (field.h - 17.0) / 2.0);
    edit_text(
        c,
        &display,
        focused,
        (origin, field.w - 28.0, Style::body(13.0)),
    )?;
    register(c, ui, (field, target, enabled), pill)?;
    let eye = Rect {
        x: slot.x + slot.w - 30.0,
        w: 30.0,
        ..slot
    };
    let reveal = Target::Control(entry, Part::Reveal);
    c.fill(
        eye,
        eye.h / 2.0,
        state_fill(ui, reveal, (FIELD, FIELD_HOVER, FIELD_PRESSED)),
    )?;
    let glyph = if shown { '\u{ED1A}' } else { '\u{E7B3}' };
    c.glyph(glyph, (eye.x + 15.0, eye.y + eye.h / 2.0), 13.0, MUTED)?;
    register(c, ui, (eye, reveal, enabled), eye.h / 2.0)
}

/// The same caret and selection over bullet characters (C# `PasswordBox`).
fn masked(buf: &TextBuf) -> TextBuf {
    let mut m = TextBuf::new(&"•".repeat(buf.len()));
    let (start, end) = buf.selection();
    let anchor = if buf.caret() == start { end } else { start };
    m.move_to(anchor, false);
    m.move_to(buf.caret(), true);
    m
}

/// Draws editable text with its selection and caret, scrolled so the caret stays visible.
pub(super) fn edit_text(
    c: &Canvas<'_>,
    buf: &TextBuf,
    focused: bool,
    area: ((f32, f32), f32, Style),
) -> Result<()> {
    let ((x, y), width, style) = area;
    let layout = c.lay(buf.text(), style)?;
    let caret = text::caret_x(&layout, buf.text(), buf.caret(), c.scale)?;
    let shift = (caret - width + 2.0).max(0.0);
    let clip = Rect {
        x: x - 1.0,
        y: y - 4.0,
        w: width + 4.0,
        h: 26.0,
    };
    c.clipped(clip, || {
        let (start, end) = buf.selection();
        if focused && start != end {
            let a = text::caret_x(&layout, buf.text(), start, c.scale)?;
            let b = text::caret_x(&layout, buf.text(), end, c.scale)?;
            let sel = Rect {
                x: x + a - shift,
                y: y - 1.0,
                w: b - a,
                h: 19.0,
            };
            c.fill(sel, 2.0, Color(c.accent.0, c.accent.1, c.accent.2, 0x66))?;
        }
        c.draw_text(&layout, (x - shift, y), INK)?;
        if focused {
            let cx = x + caret - shift;
            c.line((cx, y - 1.0), (cx, y + 18.0), INK, 1.0)?;
        }
        Ok(())
    })
}

fn swatches(c: &Canvas<'_>, ui: &mut Ui, place: (Entry, Rect, bool)) -> Result<()> {
    let (entry, slot, enabled) = place;
    let selected = edit::accent_index(&ui.draft.accent_color);
    for (i, (_, (r, g, b))) in edit::ACCENTS.iter().enumerate() {
        let rect = Rect {
            x: slot.x + i as f32 * (SWATCH + SWATCH_GAP),
            y: slot.y + (slot.h - SWATCH) / 2.0,
            w: SWATCH,
            h: SWATCH,
        };
        let target = Target::Control(entry, Part::Option(i));
        let grow = if ui.hover == Some(target) { 1.5 } else { 0.0 };
        let center = (rect.x + SWATCH / 2.0, rect.y + SWATCH / 2.0);
        c.disc(center, SWATCH / 2.0 + grow, Color(*r, *g, *b, 255))?;
        if i == selected {
            c.glyph('\u{E73E}', center, 11.0, ON_ACCENT)?;
        }
        register(c, ui, (rect, target, enabled), SWATCH / 2.0)?;
    }
    Ok(())
}

/// Rectangle of a button captioned by i18n key `key` at `at` with height `h`.
pub(super) fn button_rect(c: &Canvas<'_>, key: &str, at: (f32, f32), h: f32) -> Result<Rect> {
    Ok(Rect {
        x: at.0,
        y: at.1,
        w: button_width(c, key)?.max(96.0),
        h,
    })
}

/// How a button is filled: white call to action, outlined pill or red confirmation.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Look {
    /// White pill with dark ink: the main action.
    Primary,
    /// Outlined pill: secondary actions.
    Outline,
    /// Red pill: destructive confirmations.
    Danger,
}

/// Draws the footer button for `hit.1` with the caption of its target.
pub(super) fn push_button(
    c: &Canvas<'_>,
    ui: &mut Ui,
    hit: (Rect, Target),
    (look, enabled): (Look, bool),
) -> Result<()> {
    let (rect, target) = hit;
    let key = match target {
        Target::Footer(super::ui::Footer::Reset) => "settings.btn.reset",
        Target::Footer(super::ui::Footer::Apply) => "settings.btn.apply",
        Target::Footer(super::ui::Footer::Save) => "settings.btn.save",
        _ => "",
    };
    let label = i18n::tr(key);
    if !enabled {
        return paint_look(
            &c.faded(DISABLED),
            ui,
            (rect, target),
            (label.as_str(), look),
        );
    }
    paint_look(c, ui, (rect, target), (label.as_str(), look))?;
    focusable(c, ui, Hit { rect, target }, rect.h / 2.0)
}

/// Draws a button body and caption; `style.2` paints it red (destructive confirmations).
pub(super) fn paint_button(
    c: &Canvas<'_>,
    ui: &Ui,
    hit: (Rect, Target),
    style: (&str, bool, bool),
) -> Result<()> {
    let (label, primary, danger) = style;
    let look = match (primary, danger) {
        (_, true) => Look::Danger,
        (true, false) => Look::Primary,
        (false, false) => Look::Outline,
    };
    paint_look(c, ui, hit, (label, look))
}

/// Draws a button body and caption in `look`, in the state colours of its target.
fn paint_look(
    c: &Canvas<'_>,
    ui: &Ui,
    hit: (Rect, Target),
    (label, look): (&str, Look),
) -> Result<()> {
    let (rect, target) = hit;
    let (fill, ink) = match look {
        Look::Primary => (
            state_fill(ui, target, (c.accent, c.accent_strong, shade(c.accent))),
            ON_ACCENT,
        ),
        Look::Danger => (
            state_fill(
                ui,
                target,
                (DANGER, Color(240, 80, 80, 255), Color(190, 50, 50, 255)),
            ),
            INK,
        ),
        Look::Outline => (
            state_fill(ui, target, (FIELD, FIELD_HOVER, FIELD_PRESSED)),
            INK,
        ),
    };
    c.fill(rect, rect.h / 2.0, fill)?;
    if look == Look::Outline {
        let edge = if ui.hover == Some(target) {
            EDGE_HOVER
        } else {
            FIELD_EDGE
        };
        c.outline(rect, rect.h / 2.0, edge, c.scale)?;
    }
    c.text(
        label,
        Style::strong(13.0).centered().within(rect.w - 12.0),
        (rect.x + 6.0, rect.y + (rect.h - 17.0) / 2.0),
        ink,
    )?;
    Ok(())
}

fn button(
    c: &Canvas<'_>,
    ui: &mut Ui,
    place: (Entry, Rect, bool),
    style: (&str, Part, bool),
) -> Result<()> {
    let (entry, rect, enabled) = place;
    let (label, part, primary) = style;
    let target = Target::Control(entry, part);
    paint_button(c, ui, (rect, target), (label, primary, false))?;
    register(c, ui, (rect, target, enabled), rect.h / 2.0)
}

// ---- block rows (lists and images) --------------------------------------------------------------

#[allow(
    clippy::too_many_lines,
    reason = "one match arm per block control, each short"
)]
fn block_row(
    c: &Canvas<'_>,
    ui: &mut Ui,
    s: &mut NotchSettings,
    place: (Entry, f32, bool, Edges),
) -> Result<Drawn> {
    let (entry, y, enabled, edges) = place;
    let r = entry.row();
    let b = band(r);
    let buttons_w = if matches!(r.control, Control::Order(_)) {
        76.0
    } else {
        0.0
    };
    let words = copy(c, ui, entry, b.w - 2.0 * PAD_X - buttons_w)?;
    let body_top = y + PAD_Y + words.height() + 10.0;
    let body_h = super::lists::height(c, ui, s, entry)?;
    let h = body_top - y + body_h + PAD_Y;
    let rect = Rect {
        x: b.x,
        y,
        w: b.w,
        h,
    };
    card(c, row_fill(ui, entry), rect, edges)?;
    push_content_hit(ui, rect, Target::Row(entry));
    draw_copy(c, &words, (b.x + PAD_X, y + PAD_Y))?;
    let place = (entry, body_top, enabled);
    match r.control {
        Control::NavTabs => super::lists::nav_tabs(c, ui, place)?,
        Control::Order(list) => {
            let head = Rect {
                x: b.x + b.w - PAD_X - 68.0,
                y: y + PAD_Y,
                w: 68.0,
                h: 28.0,
            };
            super::lists::order_buttons(c, ui, (entry, head, enabled))?;
            let items = (list.items)(s);
            super::lists::ordered(c, ui, place, (list, &items))?;
        }
        Control::Presets => super::lists::presets(c, ui, place)?,
        _ => {}
    }
    Ok(Drawn {
        height: h + gap(edges),
        anchor: None,
        card: Some(rect),
    })
}

/// The empty search state (C# `SearchingEmptyState`): message, hint and a Clear button.
pub(super) fn empty_search(c: &Canvas<'_>, ui: &mut Ui, y: f32) -> Result<f32> {
    let mut h = c.text(
        &i18n::tr("settings.search.noResults"),
        Style::strong(15.0).within(CONTENT_W),
        (CONTENT_X + 4.0, y + 16.0),
        INK,
    )?;
    let query = format!("“{}”", ui.query.text().trim());
    h += c.text(
        &query,
        Style::body(13.0).within(CONTENT_W),
        (CONTENT_X + 4.0, y + 20.0 + h),
        MUTED,
    )?;
    h += c.text(
        &i18n::tr("settings.search.emptyHint"),
        Style::body(12.5).wrapped().within(CONTENT_W),
        (CONTENT_X + 4.0, y + 24.0 + h),
        MUTED,
    )?;
    let rect = button_rect(
        c,
        "settings.search.clear",
        (CONTENT_X + 4.0, y + 36.0 + h),
        34.0,
    )?;
    let target = Target::SearchClear;
    paint_button(
        c,
        ui,
        (rect, target),
        (&i18n::tr("settings.search.clear"), true, false),
    )?;
    focusable(c, ui, Hit { rect, target }, rect.h / 2.0)?;
    Ok(h + 90.0)
}

/// A notice drawn under a list.
pub(super) fn list_notice(
    c: &Canvas<'_>,
    notice: &Notice,
    at: (f32, f32),
    width: f32,
) -> Result<f32> {
    let color = tone_color(notice.tone);
    let h = c.text(
        &notice.text,
        Style::body(12.0).wrapped().within(width),
        at,
        color,
    )?;
    Ok(h + if notice.tone == Tone::Muted { 0.0 } else { 4.0 })
}

/// Item height and pitch shared with [`super::lists`].
pub(super) const LIST_ITEM_H: f32 = ITEM_H;
/// The list pitch.
pub(super) const LIST_ITEM_PITCH: f32 = LIST_PITCH;
/// Horizontal padding of row content.
pub(super) const ROW_PAD_X: f32 = PAD_X;
/// The row band of `entry` (left edge and width).
pub(super) fn row_band(entry: Entry) -> (f32, f32) {
    let b = band(entry.row());
    (b.x, b.w)
}
/// State-dependent fill for lists.
pub(super) fn fill_for(ui: &Ui, target: Target, base: (Color, Color, Color)) -> Color {
    state_fill(ui, target, base)
}
/// Card colours for lists.
pub(super) const LIST_COLORS: (Color, Color, Color) = (CARD, CARD_HOVER, FIELD_PRESSED);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn track_recovered_from_the_hit_is_the_drawn_track() {
        let slot = Rect {
            x: 500.0,
            y: 40.0,
            w: 220.0,
            h: 46.0,
        };
        let drawn = slider_track(slot);
        let found = track_in_hit(slider_hit(slot));
        assert_eq!(
            (found.x, found.y, found.w, found.h),
            (drawn.x, drawn.y, drawn.w, drawn.h)
        );
    }
}
