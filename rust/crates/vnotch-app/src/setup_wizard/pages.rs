//! The wizard pages that show text and simple choices: welcome, about, language, terms, startup,
//! finish, and the cancel confirmation.

use windows::core::Result;

use crate::draw::{Color, DrawCx};
use crate::i18n;

use super::geom::{COL_W, COL_X, COL_Y, DIM, INK, LINE, MUTED, Rect, TEXT, View};
use super::input::{VK_DOWN, VK_LEFT, VK_RIGHT, VK_UP};
use super::paint;
use super::terms;
use super::text::{self, Face, Style};
use super::wizard::Wizard;

/// Width of a language chip.
const CHIP_W: f32 = (COL_W - 3.0 * 8.0) / 4.0;
/// Height of a language chip.
const CHIP_H: f32 = 36.0;
/// Vertical distance between language chip rows.
const CHIP_STEP_Y: f32 = 42.0;
/// Chips per row of the language grid.
const CHIP_COLUMNS: usize = 4;
/// Top of the language grid.
const GRID_Y: f32 = COL_Y + 72.0;
/// Row of the startup checkbox.
const STARTUP_ROW_Y: f32 = COL_Y + 100.0;
/// Row of the launch checkbox on the finish page.
const LAUNCH_ROW_Y: f32 = COL_Y + 236.0;
/// Fill of the About eyebrow.
const PILL: Color = Color(255, 255, 255, 22);
/// Fill of the selected language chip.
const CHIP_SELECTED: Color = Color(34, 34, 44, 255);
/// Fill of a language chip.
const CHIP: Color = Color(20, 20, 24, 255);

/// Draws a page title and an optional description, given as translation keys.
pub(super) fn header(
    cx: &DrawCx<'_>,
    view: View,
    title_key: &str,
    body_key: Option<&str>,
) -> Result<()> {
    let title = Style::new(24.0, 30.0, Face::Bold, INK);
    text::draw(cx, view, &i18n::tr(title_key), title, (COL_X, COL_Y), COL_W)?;
    if let Some(key) = body_key {
        let body = Style::new(12.5, 18.0, Face::Semibold, MUTED);
        text::draw(cx, view, &i18n::tr(key), body, (COL_X, COL_Y + 34.0), COL_W)?;
    }
    Ok(())
}

/// Draws the welcome page.
pub(super) fn welcome(_wiz: &Wizard, cx: &DrawCx<'_>, view: View) -> Result<()> {
    let headline = Style::new(30.0, 36.0, Face::Bold, INK);
    text::draw(
        cx,
        view,
        &i18n::tr("setup.welcome.headline"),
        headline,
        (COL_X, COL_Y + 24.0),
        COL_W,
    )?;
    let body = Style::new(13.5, 21.0, Face::Semibold, TEXT);
    text::draw(
        cx,
        view,
        &i18n::tr("setup.welcome.body"),
        body,
        (COL_X, COL_Y + 96.0),
        COL_W,
    )
    .map(|_| ())
}

/// Draws the About page: the eyebrow, the headline, the lead and two information cards.
pub(super) fn about(_wiz: &Wizard, cx: &DrawCx<'_>, view: View) -> Result<()> {
    let mut top = about_intro(cx, view)?;
    for (title_key, body_key) in [
        ("setup.intro.projectTitle", "setup.intro.projectBody"),
        ("setup.intro.sourceTitle", "setup.intro.sourceBody"),
    ] {
        top = info_card(cx, view, top, (title_key, body_key))?;
    }
    Ok(())
}

/// Draws the About eyebrow, headline and lead; returns the top of the first card.
fn about_intro(cx: &DrawCx<'_>, view: View) -> Result<f32> {
    let eyebrow = i18n::tr("setup.intro.eyebrow");
    let pill = Style::new(11.0, 14.0, Face::Semibold, TEXT);
    let pill_w = text::line_width(cx, view, &eyebrow, pill)? + 22.0;
    paint::fill(cx, view, Rect::new(COL_X, COL_Y, pill_w, 22.0), 11.0, PILL)?;
    text::draw(
        cx,
        view,
        &eyebrow,
        pill,
        (COL_X + 11.0, COL_Y + 4.0),
        pill_w,
    )?;
    let headline = Style::new(24.0, 30.0, Face::Bold, INK);
    let headline_text = i18n::tr("setup.intro.headline");
    let title_h = text::draw(
        cx,
        view,
        &headline_text,
        headline,
        (COL_X, COL_Y + 34.0),
        COL_W,
    )?;
    let lead_y = COL_Y + 34.0 + title_h + 10.0;
    let lead = Style::new(12.5, 18.0, Face::Semibold, MUTED);
    let lead_text = i18n::tr("setup.intro.lead");
    let lead_h = text::draw(cx, view, &lead_text, lead, (COL_X, lead_y), COL_W)?;
    Ok(lead_y + lead_h + 14.0)
}

/// Draws one information card at `top` and returns the top of the next one.
fn info_card(
    cx: &DrawCx<'_>,
    view: View,
    top: f32,
    (title_key, body_key): (&str, &str),
) -> Result<f32> {
    let title = i18n::tr(title_key);
    let body = i18n::tr(body_key);
    let title_style = Style::new(13.0, 18.0, Face::Bold, INK);
    let body_style = Style::new(11.5, 16.0, Face::Semibold, TEXT);
    let inner = COL_W - 24.0;
    let title_h = text::measure(cx, view, &title, title_style, inner)?;
    let body_h = text::measure(cx, view, &body, body_style, inner)?;
    let height = 10.0 + title_h + 4.0 + body_h + 10.0;
    paint::card(cx, view, Rect::new(COL_X, top, COL_W, height))?;
    text::draw(
        cx,
        view,
        &title,
        title_style,
        (COL_X + 12.0, top + 10.0),
        inner,
    )?;
    text::draw(
        cx,
        view,
        &body,
        body_style,
        (COL_X + 12.0, top + 14.0 + title_h),
        inner,
    )?;
    Ok(top + height + 8.0)
}

/// Rectangle of the language chip at `index` in the grid.
fn chip_rect(index: usize) -> Rect {
    let column = u16::try_from(index % CHIP_COLUMNS).unwrap_or(0);
    let row = u16::try_from(index / CHIP_COLUMNS).unwrap_or(0);
    Rect::new(
        COL_X + f32::from(column) * (CHIP_W + 8.0),
        GRID_Y + f32::from(row) * CHIP_STEP_Y,
        CHIP_W,
        CHIP_H,
    )
}

/// English name of a language code, shown under the native name.
fn english_name(code: &str) -> Option<&'static str> {
    Some(match code {
        "en" => "English",
        "vi" => "Vietnamese",
        "zh" => "Chinese",
        "pt" => "Portuguese",
        "ru" => "Russian",
        "ar" => "Arabic",
        "ko" => "Korean",
        "es" => "Spanish",
        "fr" => "French",
        "de" => "German",
        "ja" => "Japanese",
        "hi" => "Hindi",
        "it" => "Italian",
        "tr" => "Turkish",
        "pl" => "Polish",
        "nl" => "Dutch",
        "id" => "Indonesian",
        _ => return None,
    })
}

/// Draws the language page: a grid of chips, the selected one outlined.
pub(super) fn language(wiz: &Wizard, cx: &DrawCx<'_>, view: View) -> Result<()> {
    header(
        cx,
        view,
        "setup.language.headline",
        Some("setup.language.description"),
    )?;
    let selected = wiz.language.borrow().clone();
    for (index, entry) in wiz.languages.iter().enumerate() {
        let rect = chip_rect(index);
        let (edge, fill) = if entry.code == selected {
            (INK, CHIP_SELECTED)
        } else {
            (LINE, CHIP)
        };
        paint::outlined(cx, view, rect, 10.0, (edge, fill))?;
        let native = Style::new(12.0, 15.0, Face::Bold, INK).centered();
        text::draw(
            cx,
            view,
            &entry.name,
            native,
            (rect.x, rect.y + 6.0),
            rect.w,
        )?;
        if let Some(english) = english_name(&entry.code) {
            let style = Style::new(10.0, 13.0, Face::Semibold, DIM).centered();
            text::draw(cx, view, english, style, (rect.x, rect.y + 21.0), rect.w)?;
        }
    }
    Ok(())
}

/// Selects the language chip under the content point `(x, y)`.
pub(super) fn language_click(wiz: &Wizard, x: f32, y: f32) {
    let hit = (0..wiz.languages.len()).find(|&index| chip_rect(index).contains(x, y));
    if let Some(entry) = hit.and_then(|index| wiz.languages.get(index)) {
        wiz.select_language(&entry.code);
    }
}

/// Moves the language selection with the arrow keys.
pub(super) fn language_key(wiz: &Wizard, vk: u32) {
    let last = wiz.languages.len().saturating_sub(1);
    let current = wiz
        .languages
        .iter()
        .position(|entry| entry.code == *wiz.language.borrow())
        .unwrap_or(0);
    let next = match vk {
        VK_LEFT => current.saturating_sub(1),
        VK_RIGHT => (current + 1).min(last),
        VK_UP => current.saturating_sub(CHIP_COLUMNS),
        VK_DOWN => (current + CHIP_COLUMNS).min(last),
        _ => return,
    };
    if let Some(entry) = wiz.languages.get(next) {
        wiz.select_language(&entry.code);
    }
}

/// Draws the terms page: its header, then the scroll box, status and agreement.
pub(super) fn terms(wiz: &Wizard, cx: &DrawCx<'_>, view: View) -> Result<()> {
    header(
        cx,
        view,
        "setup.terms.headline",
        Some("setup.terms.description"),
    )?;
    let completed = i18n::tr("setup.terms.scrollCompleted");
    let hint = i18n::tr("setup.terms.scrollHint");
    let agree = i18n::tr("setup.terms.checkbox");
    wiz.terms.draw(
        cx,
        view,
        (completed.as_str(), hint.as_str(), agree.as_str()),
    )
}

/// Routes a click on the terms page to the scroll box or the agreement row.
pub(super) fn terms_click(wiz: &Wizard, x: f32, y: f32) {
    if terms::box_hit().contains(x, y) {
        wiz.terms.click_box(y);
    } else if terms::agreement_hit().contains(x, y) {
        wiz.terms.toggle_agree();
    }
}

/// Draws a checkbox row: the box and its translated label.
fn checkbox_row(
    cx: &DrawCx<'_>,
    view: View,
    (y, label_key): (f32, &str),
    checked: bool,
) -> Result<()> {
    paint::checkbox(cx, view, Rect::new(COL_X, y, 18.0, 18.0), (checked, true))?;
    let label = Style::new(14.0, 20.0, Face::Semibold, INK);
    text::draw(
        cx,
        view,
        &i18n::tr(label_key),
        label,
        (COL_X + 30.0, y - 1.0),
        COL_W - 30.0,
    )
    .map(|_| ())
}

/// Hit rectangle of a checkbox row at `y`.
fn row_rect(y: f32) -> Rect {
    Rect::new(COL_X, y, COL_W, 22.0)
}

/// Draws the startup page: a header and the start-with-Windows checkbox.
pub(super) fn startup(wiz: &Wizard, cx: &DrawCx<'_>, view: View) -> Result<()> {
    header(
        cx,
        view,
        "setup.startup.headline",
        Some("setup.startup.description"),
    )?;
    checkbox_row(
        cx,
        view,
        (STARTUP_ROW_Y, "setup.startup.checkbox"),
        wiz.startup.get(),
    )
}

/// Toggles the startup checkbox when its row is clicked.
pub(super) fn startup_click(wiz: &Wizard, x: f32, y: f32) {
    if row_rect(STARTUP_ROW_Y).contains(x, y) {
        wiz.startup.set(!wiz.startup.get());
    }
}

/// Draws the finish page: the success badge, the headline, the description and the launch box.
pub(super) fn finish(wiz: &Wizard, cx: &DrawCx<'_>, view: View) -> Result<()> {
    paint::badge(cx, view, (COL_X + 38.0, COL_Y + 40.0))?;
    let headline = Style::new(24.0, 30.0, Face::Bold, INK);
    text::draw(
        cx,
        view,
        &i18n::tr("setup.finish.headline"),
        headline,
        (COL_X, COL_Y + 96.0),
        COL_W,
    )?;
    let body = Style::new(13.0, 20.0, Face::Semibold, TEXT);
    text::draw(
        cx,
        view,
        &i18n::tr("setup.finish.description"),
        body,
        (COL_X, COL_Y + 134.0),
        COL_W,
    )?;
    checkbox_row(
        cx,
        view,
        (LAUNCH_ROW_Y, "setup.finish.launch"),
        wiz.launch.get(),
    )
}

/// Toggles the launch checkbox when its row is clicked.
pub(super) fn finish_click(wiz: &Wizard, x: f32, y: f32) {
    if row_rect(LAUNCH_ROW_Y).contains(x, y) {
        wiz.launch.set(!wiz.launch.get());
    }
}

/// Draws the cancel confirmation: its header and the warning card.
pub(super) fn cancel(_wiz: &Wizard, cx: &DrawCx<'_>, view: View) -> Result<()> {
    header(
        cx,
        view,
        "setup.cancel.headline",
        Some("setup.cancel.description"),
    )?;
    warning_card(cx, view, COL_Y + 84.0)
}

/// Draws the cancel page's warning card with its top at `top`.
fn warning_card(cx: &DrawCx<'_>, view: View, top: f32) -> Result<()> {
    let title = i18n::tr("setup.cancel.warningTitle");
    let body = i18n::tr("setup.cancel.warningBody");
    let title_style = Style::new(13.0, 18.0, Face::Bold, INK);
    let body_style = Style::new(12.0, 18.0, Face::Semibold, TEXT);
    let inner = COL_W - 32.0;
    let title_h = text::measure(cx, view, &title, title_style, inner)?;
    let body_h = text::measure(cx, view, &body, body_style, inner)?;
    paint::card(
        cx,
        view,
        Rect::new(COL_X, top, COL_W, title_h + body_h + 36.0),
    )?;
    text::draw(
        cx,
        view,
        &title,
        title_style,
        (COL_X + 16.0, top + 14.0),
        inner,
    )?;
    let body_at = (COL_X + 16.0, top + 20.0 + title_h);
    text::draw(cx, view, &body, body_style, body_at, inner).map(|_| ())
}
