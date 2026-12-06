//! List controls drawn under a row's label: navigation tabs (C# `PopulateNavTabsSettings`), ordered
//! token lists (lyrics providers, subtitle languages) and the performance presets
//! (C# `RebuildPerformancePresetRows`), with drag-to-reorder and keyboard focus.
#![allow(
    clippy::many_single_char_names,
    reason = "drawing code names the canvas `c`, settings `s` and geometry `x`, `y`, `w`, `h`"
)]

use vnotch_core::settings::model::NotchSettings;
use windows::core::Result;
use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};

use super::paint::{
    Canvas, FIELD, FIELD_HOVER, FIELD_PRESSED, INK, MUTED, NAV_TABS, ON_ACCENT, focusable,
    nav_tab_order, nav_tab_visible, preset_ids,
};
use super::rows::{
    LIST_COLORS, LIST_ITEM_H, LIST_ITEM_PITCH, ROW_PAD_X, fill_for, list_notice, row_band,
};
use super::schema::{Control, OrderList};
use super::search::Entry;
use super::text::{Align, Style};
use super::tr_fmt;
use super::ui::{Drag, Hit, Part, Rect, Target, Ui};
use crate::draw::Color;
use crate::i18n;

const HANDLE_W: f32 = 34.0;
const PRESET_PAD: f32 = 10.0;
const STATUS_W: f32 = 70.0;

/// Height of the list of row `entry`.
pub(super) fn height(c: &Canvas<'_>, ui: &Ui, s: &NotchSettings, entry: Entry) -> Result<f32> {
    let items = match entry.row().control {
        Control::NavTabs => nav_tab_order(s).len(),
        Control::Order(list) => (list.items)(s).len(),
        Control::Presets => return presets_height(c, ui, entry),
        _ => 0,
    };
    let notice = match ui.notice(entry) {
        Some(_) => 20.0,
        None => 0.0,
    };
    Ok(items as f32 * LIST_ITEM_PITCH - (LIST_ITEM_PITCH - LIST_ITEM_H) + notice)
}

/// Vertical offset of item `i` while a reorder drag of list `entry` is in progress.
fn drag_offset(ui: &Ui, entry: Entry, i: usize) -> f32 {
    let Some(drag) = ui.drag else {
        return 0.0;
    };
    let Some((e, from, to)) = drag.reorder_slot() else {
        return 0.0;
    };
    if e != entry {
        return 0.0;
    }
    if i == from
        && let Drag::Reorder { y0, y, .. } = drag
    {
        return y - y0;
    }
    if from < to && i > from && i <= to {
        -LIST_ITEM_PITCH
    } else if to < from && i >= to && i < from {
        LIST_ITEM_PITCH
    } else {
        0.0
    }
}

/// The rectangle of item `i` of list `entry` whose items start at `top`.
fn item_rect(entry: Entry, top: f32, i: usize) -> Rect {
    let (x, w) = row_band(entry);
    Rect {
        x: x + ROW_PAD_X,
        y: top + i as f32 * LIST_ITEM_PITCH,
        w: w - 2.0 * ROW_PAD_X,
        h: LIST_ITEM_H,
    }
}

fn handle(c: &Canvas<'_>, ui: &mut Ui, item: Rect, hit: (Target, bool)) -> Result<()> {
    let (target, enabled) = hit;
    let r = Rect {
        x: item.x + item.w - HANDLE_W - 6.0,
        y: item.y + (item.h - 26.0) / 2.0,
        w: HANDLE_W,
        h: 26.0,
    };
    let fill = fill_for(
        ui,
        target,
        (
            Color(255, 255, 255, 16),
            Color(255, 255, 255, 40),
            FIELD_PRESSED,
        ),
    );
    c.fill(r, 6.0, fill)?;
    c.glyph(
        '\u{E76F}',
        (r.x + r.w / 2.0, r.y + r.h / 2.0),
        12.0,
        Color(255, 255, 255, 160),
    )?;
    if enabled {
        ui.hits.push(Hit { rect: r, target });
    }
    Ok(())
}

fn checkbox(c: &Canvas<'_>, at: (f32, f32), on: bool) -> Result<()> {
    let r = Rect {
        x: at.0,
        y: at.1,
        w: 18.0,
        h: 18.0,
    };
    if on {
        c.fill(r, 4.0, c.accent)?;
        c.glyph('\u{E73E}', (r.x + 9.0, r.y + 9.0), 11.0, ON_ACCENT)
    } else {
        c.outline(r, 4.0, MUTED, 1.5 * c.scale)
    }
}

/// Draws the navigation tab list of row `place.0` starting at `place.1`.
#[allow(
    clippy::too_many_lines,
    reason = "straight-line drawing of one widget, split only by rustfmt wrapping"
)]
pub(super) fn nav_tabs(c: &Canvas<'_>, ui: &mut Ui, place: (Entry, f32, bool)) -> Result<()> {
    let (entry, top, enabled) = place;
    let order = nav_tab_order(&ui.draft);
    let dragged = ui
        .drag
        .and_then(Drag::reorder_slot)
        .filter(|(e, _, _)| *e == entry);
    for (i, token) in order.iter().enumerate() {
        let mut rect = item_rect(entry, top, i);
        rect.y += drag_offset(ui, entry, i);
        let target = Target::Control(entry, Part::Item(i));
        let lifted = dragged.is_some_and(|(_, from, _)| from == i);
        let base = if lifted {
            Color(255, 255, 255, 50)
        } else {
            LIST_COLORS.0
        };
        c.fill(rect, 8.0, fill_for(ui, target, (base, LIST_COLORS.1, base)))?;
        let media = token.eq_ignore_ascii_case("Media");
        let check = if media { c.faded(0.5) } else { c.faded(1.0) };
        checkbox(
            &check,
            (rect.x + 10.0, rect.y + 11.0),
            nav_tab_visible(&ui.draft, token),
        )?;
        let key = NAV_TABS
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(token))
            .map_or(token.as_str(), |(_, key)| key);
        c.text(
            &i18n::tr(key),
            Style::strong(13.0),
            (rect.x + 38.0, rect.y + 11.0),
            INK,
        )?;
        let row_hit = Rect {
            w: rect.w - HANDLE_W - 12.0,
            ..rect
        };
        if enabled {
            focusable(
                c,
                ui,
                Hit {
                    rect: row_hit,
                    target,
                },
                8.0,
            )?;
        }
        handle(
            c,
            ui,
            rect,
            (Target::Control(entry, Part::Handle(i)), enabled),
        )?;
    }
    Ok(())
}

/// The Up/Down buttons of an ordered list (C# `LyricsProviderUp`/`Down`).
pub(super) fn order_buttons(c: &Canvas<'_>, ui: &mut Ui, place: (Entry, Rect, bool)) -> Result<()> {
    let (entry, r, enabled) = place;
    for (i, (part, glyph)) in [(Part::Up, '\u{E70E}'), (Part::Down, '\u{E70D}')]
        .into_iter()
        .enumerate()
    {
        let b = Rect {
            x: r.x + i as f32 * 36.0,
            y: r.y,
            w: 32.0,
            h: r.h,
        };
        let target = Target::Control(entry, part);
        c.fill(
            b,
            8.0,
            fill_for(ui, target, (FIELD, FIELD_HOVER, FIELD_PRESSED)),
        )?;
        c.glyph(glyph, (b.x + 16.0, b.y + b.h / 2.0), 11.0, INK)?;
        if enabled {
            focusable(c, ui, Hit { rect: b, target }, 8.0)?;
        }
    }
    Ok(())
}

/// Draws an ordered token list of row `place.0` starting at `place.1`.
pub(super) fn ordered(
    c: &Canvas<'_>,
    ui: &mut Ui,
    place: (Entry, f32, bool),
    content: (OrderList, &[String]),
) -> Result<()> {
    let (entry, top, enabled) = place;
    let (list, items) = content;
    for (i, token) in items.iter().enumerate() {
        ordered_item(c, ui, (entry, top, enabled), (list, i, token))?;
    }
    if let Some(n) = ui.notice(entry).cloned() {
        let (x, w) = row_band(entry);
        let y = top + items.len() as f32 * LIST_ITEM_PITCH - 2.0;
        list_notice(c, &n, (x + ROW_PAD_X, y), w - 2.0 * ROW_PAD_X)?;
    }
    Ok(())
}

/// Draws item `item.1` (`item.2` is its token) of an ordered list.
#[allow(
    clippy::too_many_lines,
    reason = "straight-line drawing of one widget, split only by rustfmt wrapping"
)]
fn ordered_item(
    c: &Canvas<'_>,
    ui: &mut Ui,
    place: (Entry, f32, bool),
    item: (OrderList, usize, &str),
) -> Result<()> {
    let (entry, top, enabled) = place;
    let (list, i, token) = item;
    let mut rect = item_rect(entry, top, i);
    rect.y += drag_offset(ui, entry, i);
    let target = Target::Control(entry, Part::Item(i));
    let selected = i == ui.selected_item(entry);
    let sel = Color(c.accent.0, c.accent.1, c.accent.2, 30);
    let base = if selected { sel } else { LIST_COLORS.0 };
    c.fill(rect, 8.0, fill_for(ui, target, (base, LIST_COLORS.1, base)))?;
    if selected {
        let bar = Rect {
            x: rect.x + 3.0,
            y: rect.y + 10.0,
            w: 3.0,
            h: rect.h - 20.0,
        };
        c.fill(bar, 1.5, c.accent)?;
    }
    let text_w = rect.w - HANDLE_W - 32.0;
    c.text(
        &(list.label)(token),
        Style::strong(13.0).within(text_w),
        (rect.x + 14.0, rect.y + 4.0),
        INK,
    )?;
    let detail = (list.detail)(token);
    if !detail.is_empty() {
        c.text(
            &detail,
            Style::body(11.0).within(text_w),
            (rect.x + 14.0, rect.y + 20.0),
            MUTED,
        )?;
    }
    let row_hit = Rect {
        w: rect.w - HANDLE_W - 12.0,
        ..rect
    };
    if enabled {
        focusable(
            c,
            ui,
            Hit {
                rect: row_hit,
                target,
            },
            8.0,
        )?;
    }
    handle(
        c,
        ui,
        rect,
        (Target::Control(entry, Part::Handle(i)), enabled),
    )
}

// ---- performance presets ------------------------------------------------------------------------

struct PresetCopy {
    id: i32,
    title: String,
    description: String,
}

fn preset_copies(ui: &Ui) -> Vec<PresetCopy> {
    let state = ui.presets.as_ref();
    let has_backup = state.is_some_and(|p| p.has_user_backup);
    let saved = state.map_or(0, |p| p.backup_saved_at_unix_ms);
    preset_ids(has_backup)
        .into_iter()
        .map(|id| {
            let (title, description) = preset_texts(ui, id, saved);
            PresetCopy {
                id,
                title,
                description,
            }
        })
        .collect()
}

fn preset_texts(ui: &Ui, id: i32, saved_ms: i64) -> (String, String) {
    let key = match id {
        -2 => {
            return (
                i18n::tr("settings.performance.preset.backup"),
                tr_fmt(
                    "settings.performance.preset.backup.desc",
                    &[&local_hhmm(saved_ms)],
                ),
            );
        }
        0 => "settings.performance.preset.eco",
        1 => "settings.performance.preset.everyday",
        2 => "settings.performance.preset.balanced",
        _ => "settings.performance.preset.high",
    };
    let mut title = i18n::tr(key);
    if id == ui.recommended {
        title = format!(
            "{title} · {}",
            i18n::tr("settings.performance.preset.recommended")
        );
    }
    (title, i18n::tr(&format!("{key}.desc")))
}

/// `HH:mm` local time of `unix_ms` (C# `ResolveBackupTimeText`; now when unknown).
fn local_hhmm(unix_ms: i64) -> String {
    const UNIX_TO_FILETIME_100NS: i64 = 116_444_736_000_000_000;
    let ms = if unix_ms > 0 {
        unix_ms
    } else {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64)
    };
    let ticks = ms * 10_000 + UNIX_TO_FILETIME_100NS;
    let ft = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    // SAFETY: SYSTEMTIME is plain data; both conversions write only through the given out-pointers.
    unsafe {
        let mut utc: SYSTEMTIME = std::mem::zeroed();
        let mut local: SYSTEMTIME = std::mem::zeroed();
        if FileTimeToSystemTime(&raw const ft, &raw mut utc) == 0
            || SystemTimeToTzSpecificLocalTime(std::ptr::null(), &raw const utc, &raw mut local)
                == 0
        {
            return String::new();
        }
        format!("{:02}:{:02}", local.wHour, local.wMinute)
    }
}

fn preset_item_height(c: &Canvas<'_>, copy: &PresetCopy, width: f32) -> Result<f32> {
    let t = c.lay(&copy.title, Style::strong(13.5).wrapped().within(width))?;
    let d = c.lay(&copy.description, Style::body(12.0).wrapped().within(width))?;
    Ok(PRESET_PAD * 2.0 + c.height(&t)? + 2.0 + c.height(&d)?)
}

fn preset_text_width(entry: Entry) -> f32 {
    let (_, w) = row_band(entry);
    w - 2.0 * ROW_PAD_X - 24.0 - STATUS_W
}

fn presets_height(c: &Canvas<'_>, ui: &Ui, entry: Entry) -> Result<f32> {
    let width = preset_text_width(entry);
    let mut h = 0.0;
    let copies = preset_copies(ui);
    for (i, copy) in copies.iter().enumerate() {
        h += preset_item_height(c, copy, width)? + 4.0;
        if copy.id == -2 && i + 1 < copies.len() {
            h += 12.0;
        }
    }
    if ui.notice(entry).is_some() {
        h += 22.0;
    }
    Ok(h)
}

/// Draws the preset list of row `place.0` starting at `place.1`.
pub(super) fn presets(c: &Canvas<'_>, ui: &mut Ui, place: (Entry, f32, bool)) -> Result<()> {
    let (entry, top, enabled) = place;
    let enabled = enabled && ui.presets.is_some();
    let active = ui.presets.as_ref().map_or(-1, |p| p.active_selection);
    let width = preset_text_width(entry);
    let (x, w) = row_band(entry);
    let mut y = top;
    for (i, copy) in preset_copies(ui).iter().enumerate() {
        let h = preset_item_height(c, copy, width)?;
        let rect = Rect {
            x: x + ROW_PAD_X,
            y,
            w: w - 2.0 * ROW_PAD_X,
            h,
        };
        preset_item(c, ui, (entry, rect, i), (copy, active == copy.id, enabled))?;
        y += h + 4.0;
        if copy.id == -2 {
            c.line(
                (rect.x + 4.0, y + 4.0),
                (rect.x + rect.w - 4.0, y + 4.0),
                Color(255, 255, 255, 20),
                1.0,
            )?;
            y += 12.0;
        }
    }
    if let Some(n) = ui.notice(entry).cloned() {
        list_notice(c, &n, (x + ROW_PAD_X, y + 2.0), w - 2.0 * ROW_PAD_X)?;
    }
    Ok(())
}

#[allow(
    clippy::too_many_lines,
    reason = "straight-line drawing of one widget, split only by rustfmt wrapping"
)]
fn preset_item(
    c: &Canvas<'_>,
    ui: &mut Ui,
    place: (Entry, Rect, usize),
    state: (&PresetCopy, bool, bool),
) -> Result<()> {
    let (entry, rect, i) = place;
    let (copy, is_active, enabled) = state;
    let target = Target::Control(entry, Part::Item(i));
    c.fill(rect, 8.0, fill_for(ui, target, LIST_COLORS))?;
    if is_active {
        let bar = Rect {
            x: rect.x + 6.0,
            y: rect.y + 8.0,
            w: 3.0,
            h: rect.h - 16.0,
        };
        c.fill(bar, 1.5, c.accent_strong)?;
    }
    let tx = rect.x + 20.0;
    let width = preset_text_width(entry);
    let th = c.text(
        &copy.title,
        Style::strong(13.5).wrapped().within(width),
        (tx, rect.y + PRESET_PAD),
        INK,
    )?;
    c.text(
        &copy.description,
        Style::body(12.0).wrapped().within(width),
        (tx, rect.y + PRESET_PAD + th + 2.0),
        MUTED,
    )?;
    let status = if is_active {
        Some((
            i18n::tr("settings.performance.preset.active"),
            c.accent_strong,
        ))
    } else if copy.id == -2 {
        Some((i18n::tr("settings.performance.preset.rollback"), MUTED))
    } else {
        None
    };
    if let Some((label, color)) = status {
        let sx = rect.x + rect.w - STATUS_W - 10.0;
        c.text(
            &label,
            Style::strong(12.0)
                .aligned(Align::Trailing)
                .within(STATUS_W),
            (sx, rect.y + (rect.h - 16.0) / 2.0),
            color,
        )?;
    }
    if enabled {
        focusable(c, ui, Hit { rect, target }, 8.0)?;
    }
    Ok(())
}
