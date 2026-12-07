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
    NOTICE_TRACK_ALPHA, QUOTA_CRITICAL, QUOTA_GLYPH, QUOTA_TRACK, QUOTA_WARN, badge_fill,
    badge_tint, format_percent, quota_row_anim, title_height,
};
use crate::{i18n, icon_data};

/// Extra height of a clipped, wrapped text box, in DIPs.
const CLIP_SLACK: f32 = 3.0;
const HEADER_FONT: f32 = 11.5;
const BUTTON_RADIUS: f32 = 8.0;
const BUTTON_SIDE_PAD: f32 = 10.0;
const ACCENT_INK: Ink = Ink(0x0B, 0x0B, 0x0F, 255);
const DANGER_FILL: Ink = Ink(0xFF, 0x5A, 0x52, 0x33);
const PLAIN_FILL: Ink = Ink(255, 255, 255, 0x1F);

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
        items::color(badge_fill(tint), fade),
    ));
    let glyph = QUOTA_GLYPH * scale;
    out.push(items::icon(
        icon,
        (centre.0 - glyph / 2.0, centre.1 - glyph / 2.0),
        (glyph, glyph),
        items::color(tint, fade),
    ));
    out.push(items::text(
        (origin.0 + side + 10.0, centre.1),
        None,
        (
            layout::QUOTA_PROVIDER_SIZE as f32,
            items::color(Ink::WHITE, fade),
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
    let accent = if row.critical {
        QUOTA_CRITICAL
    } else {
        QUOTA_WARN
    };
    let row_top = top + rbox.top as f32 + anim.slide_y;
    let text_w =
        (width - layout::QUOTA_VALUE_COLUMN as f32 - layout::QUOTA_CONTEXT_RIGHT as f32).max(1.0);
    let label_size = layout::QUOTA_LABEL_SIZE as f32;
    let label_h = layout::line(layout::QUOTA_LABEL_SIZE) as f32;
    out.push(items::text(
        (left, row_top + label_h / 2.0),
        Some(text_w),
        (label_size, items::color(Ink::WHITE, fade), true),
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
            items::color(theme::INK_DIM, fade),
            true,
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
        &format_percent(row.remaining),
    ));
    track(
        out,
        (left, top + rbox.track_top as f32 + anim.slide_y, width),
        (layout::QUOTA_TRACK_HEIGHT as f32, anim.fill, fade),
        (QUOTA_TRACK, accent),
    );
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
    let filled = (width * fill.clamp(0.0, 1.0)).max(0.0);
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
    let tint = badge_tint(&app.app_id);
    let mut out = Vec::new();
    // The circular badge: the tint at 18%, then the logo, or else the initials.
    let host = layout::NOTICE_ICON as f32;
    let avatar = layout::NOTICE_AVATAR as f32;
    let centre = (
        left + avatar / 2.0,
        top + (row_height - host) / 2.0 + host / 2.0,
    );
    out.push(items::disc(
        centre,
        avatar / 2.0,
        items::color(badge_fill(tint), 1.0),
    ));
    if let Some(image) = logo {
        out.push(items::picture(
            image.clone(),
            (
                centre.0 - NOTICE_LOGO_SIZE / 2.0,
                centre.1 - NOTICE_LOGO_SIZE / 2.0,
            ),
            (NOTICE_LOGO_SIZE, NOTICE_LOGO_SIZE),
        ));
    } else {
        out.push(items::text(
            centre,
            Some(avatar),
            (NOTICE_INITIALS_FONT, items::color(tint, 1.0), true),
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
        (NOTICE_TITLE_FONT, items::color(Ink::WHITE, 1.0), true),
        Align::Left,
        &app.title,
    ));
    out.push(items::text(
        (text_x + text_w, title_mid),
        Some(layout::NOTICE_TIME_RESERVE as f32),
        (NOTICE_TIME_FONT, items::color(theme::INK_FAINT, 1.0), true),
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
            (NOTICE_BODY_FONT, items::color(theme::INK_DIM, 1.0), true),
            &app.body,
        ));
    }
    if nb.track {
        let rail = Ink(tint.0, tint.1, tint.2, NOTICE_TRACK_ALPHA);
        track(
            &mut out,
            (
                left + 2.0,
                top + row_height + layout::NOTICE_TRACK_GAP as f32,
                nb.card_width as f32 - 4.0,
            ),
            (
                layout::NOTICE_TRACK_HEIGHT as f32,
                view.progress.unwrap_or(0.0) as f32,
                1.0,
            ),
            (rail, tint),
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
        (HEADER_FONT, items::color(theme::INK_DIM, 1.0), true),
        Align::Left,
        &card.header,
    )];
    for (i, line) in card.body.iter().enumerate() {
        let y = top + HEADER_HEIGHT + HEADER_GAP + BODY_LINE * (i as f64 + 0.5);
        out.push(items::text(
            (SIDE as f32, y as f32),
            Some(inner),
            (BODY_FONT as f32, items::color(theme::INK, 1.0), true),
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
        BUTTON_RADIUS,
        items::color(fill, 1.0),
    ));
    out.push(items::text(
        ((r.x + r.w / 2.0) as f32, (r.y + r.h / 2.0) as f32),
        Some(r.w as f32 - BUTTON_SIDE_PAD),
        (BODY_FONT as f32, items::color(ink, 1.0), true),
        Align::Center,
        &button.label,
    ));
}

/// Fill and ink of a button: the affirmative and selected ones are solid accent, refusals are tinted red.
fn button_style(tone: Tone, selected: bool) -> (Ink, Ink) {
    match (tone, selected) {
        (_, true) | (Tone::Accent, _) => (theme::accent(), ACCENT_INK),
        (Tone::Danger, false) => (DANGER_FILL, theme::DANGER),
        (Tone::Plain, false) => (PLAIN_FILL, theme::INK),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_affirmative_and_the_chosen_button_are_solid_accent() {
        assert_eq!(button_style(Tone::Accent, false).1.0, ACCENT_INK.0);
        assert_eq!(button_style(Tone::Plain, true).1.0, ACCENT_INK.0);
        assert_eq!(button_style(Tone::Danger, false).0.3, DANGER_FILL.3);
        assert_eq!(button_style(Tone::Plain, false).0.3, PLAIN_FILL.3);
    }
}
