//! A banner card as a display list: the AI quota alerts, one system notification, and the coding agent's ask card.
//! The numbers are those of `widgets/banner_card.rs` and `widgets/agent_card.rs` (and `banner_layout`), laid out
//! in DIPs from the notch's top-left corner; the card's fade, slide and scale are the overlay's transform, not items.

use slint::Image;
use vnotch_core::agents::card::{BODY_FONT, BODY_LINE, HEADER_GAP, HEADER_HEIGHT, SIDE, Tone};

use super::items::{self, Align};
use crate::banner::{AgentButton, AgentCard, AppCard, Content, QuotaCard, QuotaRow, Shape, View};
use crate::banner_layout as layout;
use crate::draw::Color as Ink;
use crate::slint_ui::generated::OverlayItem;
use crate::theme;
use crate::widgets::banner_card::{
    NOTICE_BODY_FONT, NOTICE_INITIALS_FONT, NOTICE_LOGO_SIZE, NOTICE_TIME_FONT, NOTICE_TITLE_FONT,
    QUOTA_GLYPH, badge_tint, format_percent, quota_row_anim, quota_state, quota_track,
    title_height,
};
use crate::{i18n, icon_data};

/// Extra height of a clipped, wrapped text box, in DIPs.
const CLIP_SLACK: f32 = 3.0;
const HEADER_FONT: f32 = 11.5;
/// A button's label size, and its largest corner radius (`r-md`, capped at half its height).
const BUTTON_FONT: f32 = 12.0;
const BUTTON_RADIUS: f32 = 14.0;
const BUTTON_SIDE_PAD: f32 = 10.0;
/// Gap between a quota badge and the provider's name, in DIPs.
const BADGE_GAP: f32 = 12.0;
/// Ink on an accent fill (`on-accent`).
const ON_ACCENT: Ink = Ink(0x05, 0x0A, 0x18, 255);
/// `danger-soft`: the danger red at alpha 0x2E.
const DANGER_FILL: Ink = Ink(0xFF, 0x5F, 0x57, 0x2E);
fn plain_fill() -> Ink {
    theme::surface_2()
}

/// The card's display list. `logo` is the sending app's logo as an image, when it has one.
pub(super) fn card(view: &View<'_>, logo: Option<&Image>) -> Vec<OverlayItem> {
    let shape = view.card.shape;
    match &view.card.content {
        Content::Quota(quota) => quota_items(shape, quota, view),
        Content::App(app) => app_items(shape, app, view, logo),
        Content::Agent(agent) => agent_items(agent),
    }
}

#[allow(clippy::cast_possible_truncation, reason = "DIP layout fits in f32")]
fn quota_items(shape: Shape, quota: &QuotaCard, view: &View<'_>) -> Vec<OverlayItem> {
    let card_left = ((shape.width - quota.layout.card_width) / 2.0) as f32;
    let card_top = layout::centered_top(
        shape.content_top,
        shape.height,
        layout::QUOTA_BOTTOM_MARGIN,
        quota.layout.content_height,
    ) as f32;
    let width = quota.layout.card_width as f32;
    let mut out = Vec::new();
    for (i, (row, rbox)) in quota.rows.iter().zip(&quota.layout.rows).enumerate() {
        let anim = quota_row_anim(i, row.remaining, view);
        if let Some(header_top) = rbox.header_top {
            let at = (card_left, card_top + header_top as f32);
            quota_header(&mut out, at, row, (anim.logo_scale, anim.opacity));
        }
        quota_row(
            &mut out,
            (card_left, card_top, width),
            (row, rbox, &quota.context, &anim),
        );
    }
    out
}

fn quota_header(
    out: &mut Vec<OverlayItem>,
    origin: (f32, f32),
    row: &QuotaRow,
    (scale, fade): (f32, f32),
) {
    let side = layout::QUOTA_LOGO as f32;
    let centre = (origin.0 + side / 2.0, origin.1 + side / 2.0);
    let icon = if row.provider.eq_ignore_ascii_case("claude") {
        icon_data::BRAND_CLAUDE
    } else {
        icon_data::BRAND_CODEX
    };
    let tint = badge_tint(&row.provider);
    out.push(items::disc(
        centre,
        side / 2.0 * scale,
        items::color(theme::surface_2(), fade),
    ));
    let glyph = QUOTA_GLYPH * scale;
    out.push(items::icon(
        icon,
        (centre.0 - glyph / 2.0, centre.1 - glyph / 2.0),
        (glyph, glyph),
        items::color(tint, fade),
    ));
    out.push(items::text(
        (origin.0 + side + BADGE_GAP, centre.1),
        None,
        (
            layout::QUOTA_PROVIDER_SIZE as f32,
            items::color(theme::ink(), fade),
            true,
        ),
        Align::Left,
        &row.provider,
    ));
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::too_many_lines,
    reason = "DIP layout fits in f32; one row's items, top to bottom"
)]
fn quota_row(
    out: &mut Vec<OverlayItem>,
    (left, top, width): (f32, f32, f32),
    (row, rbox, context, anim): (
        &QuotaRow,
        &layout::QuotaRowBox,
        &str,
        &crate::widgets::banner_card::RowAnim,
    ),
) {
    let fade = anim.opacity;
    let accent = quota_state(row.remaining);
    let row_top = top + rbox.top as f32 + anim.slide_y;
    let text_w =
        (width - layout::QUOTA_VALUE_COLUMN as f32 - layout::QUOTA_CONTEXT_RIGHT as f32).max(1.0);
    let label_size = layout::QUOTA_LABEL_SIZE as f32;
    let label_h = layout::line(layout::QUOTA_LABEL_SIZE) as f32;
    out.push(items::text(
        (left, row_top + label_h / 2.0),
        Some(text_w),
        (label_size, items::color(theme::ink(), fade), true),
        Align::Left,
        &row.label,
    ));
    // A little slack below the last line: Slint's line box is shorter than the glyphs' descent.
    let context_h =
        rbox.context_lines as f32 * layout::line(layout::QUOTA_CONTEXT_SIZE) as f32 + CLIP_SLACK;
    out.push(items::wrapped(
        (left, row_top + label_h + layout::QUOTA_CONTEXT_GAP as f32),
        (text_w, context_h),
        (
            layout::QUOTA_CONTEXT_SIZE as f32,
            items::color(theme::ink_dim(), fade),
            false,
        ),
        context,
    ));
    out.push(items::text(
        (left + width, row_top + rbox.text_height as f32 / 2.0),
        None,
        (
            layout::QUOTA_VALUE_SIZE as f32,
            items::color(accent, fade),
            true,
        ),
        Align::Right,
        &format_percent(counted(row.remaining, anim.fill)),
    ));
    track(
        out,
        (left, top + rbox.track_top as f32 + anim.slide_y, width),
        (layout::QUOTA_TRACK_HEIGHT as f32, anim.fill, fade),
        (quota_track(), accent),
    );
}

/// The number the readout shows while the bar fills: it counts up with the bar (C# `AnimateFrom("0%")`, a digit
/// reel in the original; here one count), and rests on `remaining`.
fn counted(remaining: f64, fill: f32) -> f64 {
    let target = (remaining / 100.0).clamp(0.0, 1.0);
    if target <= 0.0 {
        return remaining;
    }
    remaining * (f64::from(fill) / target).clamp(0.0, 1.0)
}

/// A progress line: `rail` ink, then `ink` over the first `fill` of it.
fn track(
    out: &mut Vec<OverlayItem>,
    (left, top, width): (f32, f32, f32),
    (height, fill, fade): (f32, f32, f32),
    (rail, ink): (Ink, Ink),
) {
    let radius = height / 2.0;
    out.push(items::rect(
        (left, top),
        (width, height),
        radius,
        items::color(rail, fade),
    ));
    // Never shorter than the line is tall, so a small fill still reads as a rounded dot.
    let filled = if fill > 0.0 {
        (width * fill.min(1.0)).max(height)
    } else {
        0.0
    };
    if filled > 0.0 {
        out.push(items::rect(
            (left, top),
            (filled, height),
            radius,
            items::color(ink, fade),
        ));
    }
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::too_many_lines,
    reason = "DIP layout fits in f32; one card's items, top to bottom"
)]
fn app_items(
    shape: Shape,
    app: &AppCard,
    view: &View<'_>,
    logo: Option<&Image>,
) -> Vec<OverlayItem> {
    let nb = app.layout;
    let left = ((shape.width - nb.card_width) / 2.0) as f32;
    let top = layout::centered_top(
        shape.content_top,
        shape.height,
        layout::NOTICE_BOTTOM_MARGIN,
        nb.content_height,
    ) as f32;
    let row_height = nb.row_height as f32;
    let mut out = Vec::new();
    // The circular badge, level with the title: the app's logo, the reminder's notes glyph, or else the initials.
    let host = layout::NOTICE_ICON as f32;
    let avatar = layout::NOTICE_AVATAR as f32;
    let centre = (left + avatar / 2.0, top + host / 2.0);
    // shortcut: a reminder is told apart by its title (reminders::notice sets no app id); give AppCard a kind if
    // another app-less notice ever reuses that title.
    let reminder =
        logo.is_none() && app.app_id.is_empty() && app.title == i18n::tr("reminders.title");
    let fill = if reminder {
        theme::surface_2()
    } else {
        theme::surface_3()
    };
    out.push(items::disc(centre, avatar / 2.0, items::color(fill, 1.0)));
    if let Some(image) = logo {
        out.push(items::picture(
            image.clone(),
            (
                centre.0 - NOTICE_LOGO_SIZE / 2.0,
                centre.1 - NOTICE_LOGO_SIZE / 2.0,
            ),
            (NOTICE_LOGO_SIZE, NOTICE_LOGO_SIZE),
        ));
    } else if reminder {
        out.push(items::icon(
            icon_data::NOTES,
            (
                centre.0 - NOTICE_LOGO_SIZE / 2.0,
                centre.1 - NOTICE_LOGO_SIZE / 2.0,
            ),
            (NOTICE_LOGO_SIZE, NOTICE_LOGO_SIZE),
            items::color(theme::ink_dim(), 1.0),
        ));
    } else {
        out.push(items::text(
            centre,
            Some(avatar),
            (NOTICE_INITIALS_FONT, items::color(theme::ink(), 1.0), true),
            Align::Center,
            &app.initials,
        ));
    }
    let text_x = left + (layout::NOTICE_ICON + layout::NOTICE_TEXT_GAP) as f32;
    let column_top = top + (row_height - nb.text_height as f32) / 2.0;
    let text_w = nb.text_width as f32;
    // Title, ellipsized to leave room for the arrival time, and that time at the end of its row.
    let title_mid = column_top + title_height() / 2.0;
    out.push(items::text(
        (text_x, title_mid),
        Some((text_w - layout::NOTICE_TIME_RESERVE as f32).max(1.0)),
        (NOTICE_TITLE_FONT, items::color(theme::ink(), 1.0), true),
        Align::Left,
        &app.title,
    ));
    out.push(items::text(
        (text_x + text_w, title_mid),
        Some(layout::NOTICE_TIME_RESERVE as f32),
        (
            NOTICE_TIME_FONT,
            items::color(theme::ink_faint(), 1.0),
            false,
        ),
        Align::Right,
        &i18n::tr("notification.now"),
    ));
    if !app.body.is_empty() {
        let line_h = layout::NOTICE_BODY_LINE as f32;
        out.push(items::wrapped(
            (
                text_x,
                column_top + title_height() + layout::NOTICE_BODY_GAP as f32,
            ),
            (text_w, line_h * nb.body_lines as f32 + CLIP_SLACK),
            (NOTICE_BODY_FONT, items::color(theme::ink_dim(), 1.0), false),
            &app.body,
        ));
    }
    if nb.track {
        track(
            &mut out,
            (
                left,
                top + row_height + layout::NOTICE_TRACK_GAP as f32,
                nb.card_width as f32,
            ),
            (
                layout::NOTICE_TRACK_HEIGHT as f32,
                view.progress.unwrap_or(0.0) as f32,
                1.0,
            ),
            (theme::track(), theme::accent()),
        );
    }
    out
}

#[allow(clippy::cast_possible_truncation, reason = "DIP layout fits in f32")]
fn agent_items(card: &AgentCard) -> Vec<OverlayItem> {
    let top = card.shape.content_top;
    let inner = (card.shape.width - 2.0 * SIDE) as f32;
    let mut out = vec![items::text(
        (SIDE as f32, (top + HEADER_HEIGHT / 2.0) as f32),
        Some(inner),
        (HEADER_FONT, items::color(theme::ink_dim(), 1.0), true),
        Align::Left,
        &card.header,
    )];
    for (i, line) in card.body.iter().enumerate() {
        let y = top + HEADER_HEIGHT + HEADER_GAP + BODY_LINE * (i as f64 + 0.5);
        out.push(items::text(
            (SIDE as f32, y as f32),
            Some(inner),
            (BODY_FONT as f32, items::color(theme::ink(), 1.0), true),
            Align::Left,
            line,
        ));
    }
    for button in &card.buttons {
        agent_button(&mut out, button);
    }
    out
}

#[allow(clippy::cast_possible_truncation, reason = "DIP layout fits in f32")]
fn agent_button(out: &mut Vec<OverlayItem>, button: &AgentButton) {
    let r = button.rect;
    let (fill, ink) = button_style(button.tone, button.selected);
    out.push(items::rect(
        (r.x as f32, r.y as f32),
        (r.w as f32, r.h as f32),
        BUTTON_RADIUS.min(r.h as f32 / 2.0),
        items::color(fill, 1.0),
    ));
    out.push(items::text(
        ((r.x + r.w / 2.0) as f32, (r.y + r.h / 2.0) as f32),
        Some(r.w as f32 - BUTTON_SIDE_PAD),
        (BUTTON_FONT, items::color(ink, 1.0), true),
        Align::Center,
        &button.label,
    ));
}

/// Fill and ink of a button: the affirmative and selected ones are primary (accent), refusals danger-soft, the rest
/// secondary (`s2`).
fn button_style(tone: Tone, selected: bool) -> (Ink, Ink) {
    match (tone, selected) {
        (_, true) | (Tone::Accent, _) => (theme::accent(), ON_ACCENT),
        (Tone::Danger, false) => (DANGER_FILL, theme::danger()),
        (Tone::Plain, false) => (plain_fill(), theme::ink()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_affirmative_and_the_chosen_button_are_solid_accent() {
        assert_eq!(button_style(Tone::Accent, false).1.0, ON_ACCENT.0);
        assert_eq!(button_style(Tone::Plain, true).1.0, ON_ACCENT.0);
        assert_eq!(button_style(Tone::Danger, false).0.3, DANGER_FILL.3);
        assert_eq!(button_style(Tone::Plain, false).0.3, plain_fill().3);
    }

    #[test]
    fn a_quota_row_turns_amber_then_red_as_it_runs_out() {
        let rgb = |c: Ink| (c.0, c.1, c.2);
        assert_eq!(rgb(quota_state(31.0)), rgb(theme::ok()));
        assert_eq!(rgb(quota_state(30.0)), rgb(theme::warn()));
        assert_eq!(rgb(quota_state(10.0)), rgb(theme::danger()));
    }
}
