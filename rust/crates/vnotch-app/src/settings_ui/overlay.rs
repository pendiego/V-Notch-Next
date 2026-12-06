//! Layers drawn over the content: the open dropdown's list, the restart banner (C# `RestartPromptBanner`)
//! and the confirmation dialog (C# `ConfirmationDialog`).

use windows::core::Result;

use super::edit;
use super::pages::PAGES;
use super::paint::{
    BORDER, CONTENT_W, CONTENT_X, Canvas, FOOTER_H, INK, MUTED, WARNING, WINDOW_SIZE,
    customized_pages, focusable,
};
use super::rows::paint_button;
use super::text::Style;
use super::ui::{BannerKey, Hit, Part, Rect, Target, Tip, Ui};
use crate::draw::Color;
use crate::i18n;
use crate::theme;

const TOOLTIP_W: f32 = 300.0;
const OPTION_H: f32 = 30.0;
const MAX_OPTIONS: usize = 10;
const SHADOW: Color = Color(0, 0, 0, 0x99);
const POPUP: Color = Color(36, 36, 40, 255);
const SCRIM: Color = Color(0, 0, 0, 0x8C);
const BANNER_PAD: f32 = 16.0;
const BADGE_D: f32 = 34.0;

/// Index of the first option shown so that `highlight` stays inside a window of `shown` options.
#[must_use]
pub(super) fn first_visible(count: usize, shown: usize, highlight: usize) -> usize {
    if count <= shown {
        return 0;
    }
    highlight.saturating_sub(shown / 2).min(count - shown)
}

/// Draws the open dropdown's options under (or above) its box `anchor`.
#[allow(
    clippy::too_many_lines,
    reason = "straight-line drawing of one widget, split only by rustfmt wrapping"
)]
pub(super) fn dropdown(c: &Canvas<'_>, ui: &mut Ui, anchor: Rect) -> Result<()> {
    let Some((entry, highlight)) = ui.open else {
        return Ok(());
    };
    let choices = edit::options(entry.row(), &ui.draft);
    let stored = edit::choice_value(entry.row(), &mut ui.draft.clone());
    let selected = edit::selected_index(&choices, &stored);
    let shown = choices.len().min(MAX_OPTIONS);
    let first = first_visible(choices.len(), shown, highlight);
    let list = popup_rect(anchor, shown);
    c.fill(
        Rect {
            y: list.y + 3.0,
            ..list
        },
        10.0,
        SHADOW,
    )?;
    c.fill(list, 10.0, POPUP)?;
    c.outline(list, 10.0, BORDER, 1.0)?;
    ui.hits.push(Hit {
        rect: list,
        target: Target::Block,
    });
    for (row, (i, choice)) in choices
        .iter()
        .enumerate()
        .skip(first)
        .take(shown)
        .enumerate()
    {
        let r = Rect {
            x: list.x + 4.0,
            y: list.y + 4.0 + row as f32 * OPTION_H,
            w: list.w - 8.0,
            h: OPTION_H,
        };
        let target = Target::Control(entry, Part::Option(i));
        if i == highlight || ui.hover == Some(target) {
            c.fill(r, 6.0, c.accent)?;
        }
        c.text(
            &choice.label,
            Style::body(13.0).within(r.w - 36.0),
            (r.x + 10.0, r.y + 6.0),
            INK,
        )?;
        if i == selected {
            c.glyph(
                '\u{E73E}',
                (r.x + r.w - 14.0, r.y + r.h / 2.0),
                11.0,
                c.accent_strong,
            )?;
        }
        ui.hits.push(Hit { rect: r, target });
    }
    Ok(())
}

/// The dropdown popup for `shown` options: under `anchor`, or above it when the window ends first.
fn popup_rect(anchor: Rect, shown: usize) -> Rect {
    let h = shown as f32 * OPTION_H + 8.0;
    let below = anchor.y + anchor.h + 4.0;
    let y = if below + h <= WINDOW_SIZE.1 - 8.0 {
        below
    } else {
        (anchor.y - 4.0 - h).max(8.0)
    };
    Rect {
        x: anchor.x,
        y,
        w: anchor.w.max(200.0),
        h,
    }
}

struct Banner {
    title: String,
    message: String,
    buttons: [(BannerKey, String, bool); 2],
    badge: (char, Color),
}

#[allow(
    clippy::too_many_lines,
    reason = "straight-line drawing of one widget, split only by rustfmt wrapping"
)]
fn active_banners(ui: &Ui) -> Vec<Banner> {
    let mut out = Vec::new();
    if ui.restart_banner {
        out.push(Banner {
            title: i18n::tr("settings.restartBanner.title"),
            badge: ('\u{E72C}', WARNING),
            message: i18n::tr("settings.restartBanner.message"),
            buttons: [
                (
                    BannerKey::RestartLater,
                    i18n::tr("settings.restartBanner.later"),
                    false,
                ),
                (
                    BannerKey::RestartNow,
                    i18n::tr("settings.restartBanner.restartNow"),
                    true,
                ),
            ],
        });
    }
    out
}

/// Draws the banners stacked above the footer: rounded cards with a tinted circular badge, the text and pill buttons.
pub(super) fn banners(c: &Canvas<'_>, ui: &mut Ui) -> Result<()> {
    let mut bottom = WINDOW_SIZE.1 - FOOTER_H - 10.0;
    for banner in active_banners(ui) {
        let text_x = BANNER_PAD + BADGE_D + 14.0;
        let text_w = CONTENT_W - text_x - BANNER_PAD - 220.0;
        let title = c.lay(&banner.title, Style::strong(13.5).wrapped().within(text_w))?;
        let message = c.lay(&banner.message, Style::body(11.5).wrapped().within(text_w))?;
        let (th, mh) = (c.height(&title)?, c.height(&message)?);
        let h = (th + mh + 28.0).max(64.0);
        let r = Rect {
            x: CONTENT_X,
            y: bottom - h,
            w: CONTENT_W,
            h,
        };
        c.fill(Rect { y: r.y + 4.0, ..r }, theme::RADIUS_TILE, SHADOW)?;
        c.fill(r, theme::RADIUS_TILE, theme::CARD_HOVER)?;
        c.outline(r, theme::RADIUS_TILE, BORDER, 1.0)?;
        ui.hits.push(Hit {
            rect: r,
            target: Target::Block,
        });
        let (glyph, tint) = banner.badge;
        let center = (r.x + BANNER_PAD + BADGE_D / 2.0, r.y + r.h / 2.0);
        c.disc(center, BADGE_D / 2.0, Color(tint.0, tint.1, tint.2, 0x33))?;
        c.glyph(glyph, center, 15.0, tint)?;
        let top = r.y + (r.h - th - mh - 4.0) / 2.0;
        c.draw_text(&title, (r.x + text_x, top), INK)?;
        c.draw_text(&message, (r.x + text_x, top + th + 4.0), MUTED)?;
        banner_buttons(c, ui, &banner, r)?;
        bottom = r.y - 8.0;
    }
    Ok(())
}

fn banner_buttons(c: &Canvas<'_>, ui: &mut Ui, banner: &Banner, r: Rect) -> Result<()> {
    let mut x = r.x + r.w - 12.0;
    for (key, label, primary) in banner.buttons.iter().rev() {
        let layout = c.lay(label, Style::strong(13.0))?;
        let w = (super::text::width(&layout, c.scale)? + 28.0).max(80.0);
        x -= w;
        let rect = Rect {
            x,
            y: r.y + (r.h - 32.0) / 2.0,
            w,
            h: 32.0,
        };
        let target = Target::Banner(*key);
        paint_button(c, ui, (rect, target), (label, *primary, false))?;
        focusable(c, ui, Hit { rect, target }, rect.h / 2.0)?;
        x -= 8.0;
    }
    Ok(())
}

/// The localisation key of a hovered sidebar item's tooltip: a nav page.
fn sidebar_tooltip_key(target: Target) -> Option<&'static str> {
    match target {
        Target::Nav(i) => PAGES.get(i).map(|page| page.tooltip),
        _ => None,
    }
}

/// Draws the tooltip of the hovered sidebar item (C# `TooltipHelper.SetLocalizedTooltip`).
pub(super) fn tooltip(c: &Canvas<'_>, ui: &Ui) -> Result<()> {
    let Some(hover) = ui.hover else {
        return Ok(());
    };
    let Some(key) = sidebar_tooltip_key(hover) else {
        return Ok(());
    };
    let Some(anchor) = ui.hits.iter().find(|h| h.target == hover) else {
        return Ok(());
    };
    if ui.tip != Tip::Shown || ui.confirm.is_some() {
        return Ok(());
    }
    let mut text = i18n::tr(key);
    if let Target::Nav(i) = hover
        && customized_pages(&mut ui.draft.clone()).get(i) == Some(&true)
    {
        text = format!("{text}\n{}", i18n::tr("settings.sidebar.changed"));
    }
    let layout = c.lay(&text, Style::body(12.0).wrapped().within(TOOLTIP_W))?;
    let size = (
        super::text::width(&layout, c.scale)? + 20.0,
        c.height(&layout)? + 14.0,
    );
    let card = tooltip_card(anchor.rect, size);
    c.fill(
        Rect {
            y: card.y + 2.0,
            ..card
        },
        8.0,
        SHADOW,
    )?;
    c.fill(card, 8.0, POPUP)?;
    c.outline(card, 8.0, BORDER, 1.0)?;
    c.draw_text(&layout, (card.x + 10.0, card.y + 7.0), INK)
}

/// The tooltip card beside the hovered `anchor`, kept above the window's bottom edge.
fn tooltip_card(anchor: Rect, size: (f32, f32)) -> Rect {
    Rect {
        x: anchor.x + anchor.w + 6.0,
        y: anchor.y.min(WINDOW_SIZE.1 - size.1 - 8.0),
        w: size.0,
        h: size.1,
    }
}

/// Draws the confirmation dialog when one is pending.
#[allow(
    clippy::too_many_lines,
    reason = "straight-line drawing of one widget, split only by rustfmt wrapping"
)]
pub(super) fn dialog(c: &Canvas<'_>, ui: &mut Ui) -> Result<()> {
    let Some(pending) = ui.confirm else {
        return Ok(());
    };
    scrim(c, ui)?;
    let confirm = pending.confirm;
    let w = 440.0;
    let inner = w - 48.0;
    let title = c.lay(
        &i18n::tr(confirm.title),
        Style::title(17.0).wrapped().within(inner),
    )?;
    let message = c.lay(
        &i18n::tr(confirm.message),
        Style::body(13.0).wrapped().within(inner),
    )?;
    let detail = dialog_detail(c, confirm.detail, inner)?;
    let (th, mh) = (c.height(&title)?, c.height(&message)?);
    let dh = match &detail {
        Some(l) => c.height(l)? + 8.0,
        None => 0.0,
    };
    let h = 24.0 + th + 10.0 + mh + dh + 24.0 + 36.0 + 20.0;
    let card = Rect {
        x: (WINDOW_SIZE.0 - w) / 2.0,
        y: (WINDOW_SIZE.1 - h) / 2.0,
        w,
        h,
    };
    c.fill(card, 16.0, POPUP)?;
    c.outline(card, 16.0, BORDER, 1.0)?;
    c.draw_text(&title, (card.x + 24.0, card.y + 24.0), INK)?;
    c.draw_text(&message, (card.x + 24.0, card.y + 34.0 + th), MUTED)?;
    if let Some(l) = &detail {
        c.draw_text(
            l,
            (card.x + 24.0, card.y + 42.0 + th + mh),
            Color(140, 149, 158, 200),
        )?;
    }
    dialog_buttons(c, ui, card, confirm.danger)
}

/// Dims the window behind a dialog and swallows clicks on it.
fn scrim(c: &Canvas<'_>, ui: &mut Ui) -> Result<()> {
    let whole = Rect {
        x: 0.0,
        y: 0.0,
        w: WINDOW_SIZE.0,
        h: WINDOW_SIZE.1,
    };
    c.fill(whole, 0.0, SCRIM)?;
    ui.hits.push(Hit {
        rect: whole,
        target: Target::Block,
    });
    Ok(())
}

/// The secondary line of a dialog: a literal when it starts with `https://`, else an i18n key.
fn dialog_detail(
    c: &Canvas<'_>,
    detail: Option<&str>,
    width: f32,
) -> Result<Option<windows::Win32::Graphics::DirectWrite::IDWriteTextLayout>> {
    let Some(d) = detail else {
        return Ok(None);
    };
    let text = if d.starts_with("https://") {
        d.to_owned()
    } else {
        i18n::tr(d)
    };
    c.lay(&text, Style::body(11.5).wrapped().within(width))
        .map(Some)
}

#[allow(
    clippy::too_many_lines,
    reason = "straight-line drawing of one widget, split only by rustfmt wrapping"
)]
fn dialog_buttons(c: &Canvas<'_>, ui: &mut Ui, card: Rect, danger: bool) -> Result<()> {
    let y = card.y + card.h - 20.0 - 36.0;
    let ok = Rect {
        x: card.x + card.w - 24.0 - 110.0,
        y,
        w: 110.0,
        h: 36.0,
    };
    let cancel = Rect {
        x: ok.x - 10.0 - 110.0,
        ..ok
    };
    let yes = Target::Confirm(true);
    let no = Target::Confirm(false);
    paint_button(
        c,
        ui,
        (cancel, no),
        (&i18n::tr("dialog.cancel"), false, false),
    )?;
    paint_button(
        c,
        ui,
        (ok, yes),
        (&i18n::tr("dialog.confirm"), true, danger),
    )?;
    ui.focusables.clear();
    ui.focus_rects.clear();
    focusable(
        c,
        ui,
        Hit {
            rect: cancel,
            target: no,
        },
        18.0,
    )?;
    focusable(
        c,
        ui,
        Hit {
            rect: ok,
            target: yes,
        },
        18.0,
    )
}

#[cfg(test)]
mod tests {
    use super::first_visible;

    #[test]
    fn dropdown_window_keeps_highlight_visible() {
        assert_eq!(first_visible(5, 10, 4), 0);
        assert_eq!(first_visible(30, 10, 0), 0);
        assert_eq!(first_visible(30, 10, 15), 10);
        assert_eq!(first_visible(30, 10, 29), 20);
    }
}
