//! Drawing and text measurement for transient notch banners: the AI quota alerts and system notifications.
//!
//! Geometry comes from [`crate::banner_layout`] and animation state from [`crate::banner::View`].
//! Coordinates are DIPs from the notch's top-left corner.

#[cfg(not(windows))]
use crate::widgets::canvas::shim::{D2D_RECT_F, Matrix3x2, Result, Vector2};
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::D2D1_INTERPOLATION_MODE_LINEAR;
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::ID2D1DeviceContext;
#[cfg(windows)]
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_TEXT_METRICS, DWriteCreateFactory, IDWriteFactory,
};
#[cfg(windows)]
use windows::core::{Result, w};
#[cfg(windows)]
use windows_numerics::{Matrix3x2, Vector2};

#[cfg(windows)]
use super::shell::{NotchSpace, ellipsize, text};
use crate::app_icon::{self, RgbaIcon};
use crate::banner::{AppCard, Content, QuotaCard, QuotaRow, Shape, View};
use crate::banner_layout::{self as layout, Measure, QuotaRowBox};
#[cfg(windows)]
use crate::draw::DrawCx;
use crate::draw::{Anchor, Color};
use crate::easing::{APPLE_OUT, Anim, Ease, Motion};
#[cfg(windows)]
use crate::fonts::Fonts;
use crate::i18n;
use crate::icon_data;
use crate::theme;

const CHARS_PER_EM: f64 = 0.55;
pub(crate) const QUOTA_TRACK: Color = theme::TRACK;
/// Side of the brand glyph inside a provider badge.
pub(crate) const QUOTA_GLYPH: f32 = 16.0;
pub(crate) const QUOTA_WARN: Color = theme::WARN;
pub(crate) const QUOTA_CRITICAL: Color = theme::DANGER;

/// The state colour of a quota row by its remaining percent: green above 30, amber above 10, else red.
pub(crate) fn quota_state(remaining: f64) -> Color {
    if remaining > 30.0 {
        theme::OK
    } else if remaining > 10.0 {
        theme::WARN
    } else {
        theme::DANGER
    }
}

#[cfg(windows)]
/// `DirectWrite` text measurer for banner wrapping (`AppNotificationBodyText` / `aiUsage.remaining`).
pub(crate) struct TextMeasure(Option<(IDWriteFactory, Fonts)>);

#[cfg(windows)]
impl TextMeasure {
    /// Creates a measurer backed by `DirectWrite` and the bundled SF Pro font collection.
    #[must_use]
    pub fn new() -> Self {
        // SAFETY: standard COM factory creation; errors fall back to the character estimate.
        let dwrite: Option<IDWriteFactory> =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }.ok();
        Self(dwrite.map(|factory| {
            let fonts = Fonts::load(&factory);
            (factory, fonts)
        }))
    }

    fn dwrite_lines(
        dwrite: &IDWriteFactory,
        fonts: &Fonts,
        text_str: &str,
        metrics_in: (f64, f64),
    ) -> Result<usize> {
        let (size, width) = metrics_in;
        let units: Vec<u16> = text_str.encode_utf16().collect();
        // SAFETY: plain COM calls with NUL-terminated static locale and live factory/collection.
        unsafe {
            let format = dwrite.CreateTextFormat(
                fonts.family(),
                fonts.collection(),
                DWRITE_FONT_WEIGHT_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size as f32,
                w!("en-us"),
            )?;
            let layout = dwrite.CreateTextLayout(&units, &format, width.max(1.0) as f32, 4096.0)?;
            let mut metrics = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&raw mut metrics)?;
            Ok(metrics.lineCount.max(1) as usize)
        }
    }
}

#[cfg(windows)]
impl Measure for TextMeasure {
    fn lines(&self, text_str: &str, size: f64, width: f64) -> usize {
        if let Some((dwrite, fonts)) = &self.0
            && let Ok(count) = Self::dwrite_lines(dwrite, fonts, text_str, (size, width))
        {
            return count;
        }
        let per_line = (width / (size * CHARS_PER_EM)).max(1.0) as usize;
        text_str
            .lines()
            .map(|line| line.chars().count().div_ceil(per_line).max(1))
            .sum::<usize>()
            .max(1)
    }
}

/// Line measurer for banner text. Linux has no DirectWrite, so each text is measured as one unwrapped line.
#[cfg(not(windows))]
pub(crate) struct TextMeasure;

#[cfg(not(windows))]
impl TextMeasure {
    /// Matches the Windows constructor; there is no font backend to load on Linux.
    pub fn new() -> Self {
        Self
    }
}

#[cfg(not(windows))]
impl layout::Measure for TextMeasure {
    fn lines(&self, _text_str: &str, _size: f64, _width: f64) -> usize {
        1
    }
}

#[cfg(windows)]
struct Env<'a> {
    #[cfg(windows)]
    cx: &'a DrawCx<'a>,
    #[cfg(windows)]
    space: &'a NotchSpace,
}

#[cfg(windows)]
/// Draws the banner card described by `view` inside the notch.
///
/// # Errors
/// Returns the failing Direct2D / `DirectWrite` call.
pub(super) fn draw(cx: &DrawCx<'_>, space: &NotchSpace, view: &View<'_>) -> Result<()> {
    let shape = view.card.shape;
    let base_env = Env { cx, space };
    draw_hover_surface(&base_env, shape, view.hover_surface)?;
    if view.opacity <= 0.001 {
        return Ok(());
    }
    let faded_cx = cx.faded(view.opacity);
    let env = Env {
        cx: &faded_cx,
        space,
    };
    let transform = card_transform(space, shape.width as f32, view, cx.scale);
    with_transform(cx.dc, transform, || match &view.card.content {
        Content::Quota(quota) => draw_quota(&env, shape, quota, view),
        Content::App(app) => draw_app(&env, shape, app, view),
        Content::Agent(card) => super::agent_card::draw(env.cx, env.space, card),
    })
}

#[cfg(windows)]
fn draw_hover_surface(env: &Env<'_>, shape: Shape, hover_surface: f32) -> Result<()> {
    if hover_surface <= 0.001 {
        return Ok(());
    }
    let alpha = (hover_surface.clamp(0.0, 1.0) * 255.0).round() as u8;
    let tint = env
        .space
        .rect((0.0, 0.0), (shape.width as f32, shape.height as f32));
    env.cx.rounded_rect(
        tint,
        shape.radius as f32 * env.cx.scale,
        Color(255, 255, 255, alpha),
    )
}

#[cfg(windows)]
fn card_transform(space: &NotchSpace, width: f32, view: &View<'_>, scale: f32) -> Matrix3x2 {
    let pivot = Vector2 {
        X: space.x(width / 2.0),
        Y: space.y(0.0),
    };
    let scaled = Matrix3x2::scale_around(view.scale.0 as f32, view.scale.1 as f32, pivot);
    let moved = Matrix3x2::translation(view.offset.0 as f32 * scale, view.offset.1 as f32 * scale);
    scaled * moved
}

#[cfg(windows)]
fn with_transform(
    dc: &ID2D1DeviceContext,
    local: Matrix3x2,
    f: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let mut saved = Matrix3x2::identity();
    // SAFETY: `dc` is live between BeginDraw/EndDraw and `saved` is a valid out-pointer.
    unsafe { dc.GetTransform(&raw mut saved) };
    let combined = local * saved;
    // SAFETY: `dc` is live and `saved` is unconditionally restored before returning.
    unsafe { dc.SetTransform(&raw const combined) };
    let res = f();
    // SAFETY: restores the prior transform on the live context.
    unsafe { dc.SetTransform(&raw const saved) };
    res
}

/// Animated per-row values matching `Controls/AiQuotaBanner.cs`.
pub(crate) struct RowAnim {
    pub(crate) opacity: f32,
    pub(crate) slide_y: f32,
    pub(crate) logo_scale: f32,
    pub(crate) fill: f32,
}

pub(crate) fn quota_row_anim(index: usize, remaining: f64, view: &View<'_>) -> RowAnim {
    let delay = 50.0 + (index.min(5) as f64) * 30.0;
    let target_fill = (remaining / 100.0).clamp(0.0, 1.0);
    let mut logo_scale = Motion::at(0.92);
    logo_scale.play(
        0.0,
        Anim::new(0.92, 1.0, 360.0, Ease::DampedSpring).delayed(delay),
    );
    let logo_val = logo_scale.value(view.since_shown_ms) as f32;
    if let Some(exit_ms) = view.since_exit_ms {
        let mut op = Motion::at(1.0);
        op.play(0.0, Anim::new(1.0, 0.0, 120.0, APPLE_OUT));
        let mut sy = Motion::at(0.0);
        sy.play(0.0, Anim::new(0.0, -2.0, 160.0, APPLE_OUT));
        return RowAnim {
            opacity: op.value(exit_ms).clamp(0.0, 1.0) as f32,
            slide_y: sy.value(exit_ms) as f32,
            logo_scale: logo_val,
            fill: target_fill as f32,
        };
    }
    let mut op = Motion::at(0.0);
    op.play(0.0, Anim::new(0.0, 1.0, 180.0, APPLE_OUT).delayed(delay));
    let mut sy = Motion::at(4.0);
    sy.play(0.0, Anim::new(4.0, 0.0, 300.0, APPLE_OUT).delayed(delay));
    let mut fill = Motion::at(0.0);
    fill.play(
        0.0,
        Anim::new(0.0, target_fill, 420.0, APPLE_OUT).delayed(delay + 45.0),
    );
    RowAnim {
        opacity: op.value(view.since_shown_ms).clamp(0.0, 1.0) as f32,
        slide_y: sy.value(view.since_shown_ms) as f32,
        logo_scale: logo_val,
        fill: fill.value(view.since_shown_ms).clamp(0.0, 1.0) as f32,
    }
}

#[cfg(windows)]
fn draw_quota(env: &Env<'_>, shape: Shape, quota: &QuotaCard, view: &View<'_>) -> Result<()> {
    let card_left = ((shape.width - quota.layout.card_width) / 2.0) as f32;
    let card_top = layout::centered_top(
        shape.content_top,
        shape.height,
        layout::QUOTA_BOTTOM_MARGIN,
        quota.layout.content_height,
    ) as f32;
    let width = quota.layout.card_width as f32;
    for (i, (row, rbox)) in quota.rows.iter().zip(&quota.layout.rows).enumerate() {
        let anim = quota_row_anim(i, row.remaining, view);
        let row_cx = env.cx.faded(anim.opacity);
        let row_env = Env {
            cx: &row_cx,
            space: env.space,
        };
        if let Some(header_top) = rbox.header_top {
            let at = (card_left, card_top + header_top as f32);
            draw_quota_header(&row_env, at, row, anim.logo_scale)?;
        }
        draw_quota_row(
            &row_env,
            (card_left, card_top),
            width,
            (row, rbox, &quota.context, &anim),
        )?;
    }
    Ok(())
}

#[cfg(windows)]
fn draw_quota_header(
    env: &Env<'_>,
    origin: (f32, f32),
    row: &QuotaRow,
    logo_scale: f32,
) -> Result<()> {
    let side = layout::QUOTA_LOGO as f32;
    let center = (origin.0 + side / 2.0, origin.1 + side / 2.0);
    let icon = if row.provider.eq_ignore_ascii_case("claude") {
        icon_data::BRAND_CLAUDE
    } else {
        icon_data::BRAND_CODEX
    };
    let tint = badge_tint(&row.provider);
    let disc = (env.space.x(center.0), env.space.y(center.1));
    env.cx.circle(
        disc,
        side / 2.0 * logo_scale * env.cx.scale,
        badge_fill(tint),
    )?;
    let glyph = QUOTA_GLYPH * logo_scale;
    env.cx
        .icon(icon, env.space.centered(center, (glyph, glyph)), tint)?;
    let title = text(
        &row.provider,
        layout::QUOTA_PROVIDER_SIZE as f32,
        Color::WHITE,
        env.cx,
    );
    env.cx.text_anchored(
        &title,
        (env.space.x(origin.0 + side + 10.0), env.space.y(center.1)),
        Anchor::Left,
    )
}

#[cfg(windows)]
fn draw_quota_row(
    env: &Env<'_>,
    card_origin: (f32, f32),
    card_width: f32,
    item: (&QuotaRow, &QuotaRowBox, &str, &RowAnim),
) -> Result<()> {
    let (row, rbox, context, anim) = item;
    let accent = if row.critical {
        QUOTA_CRITICAL
    } else {
        QUOTA_WARN
    };
    let row_top = card_origin.1 + rbox.top as f32 + anim.slide_y;
    let text_w =
        (card_width - layout::QUOTA_VALUE_COLUMN as f32 - layout::QUOTA_CONTEXT_RIGHT as f32)
            .max(1.0);
    draw_quota_labels(env, (card_origin.0, row_top), text_w, (&row.label, context))?;
    let pct_str = format_percent(row.remaining);
    let pct = text(&pct_str, layout::QUOTA_VALUE_SIZE as f32, accent, env.cx);
    let pct_y = row_top + rbox.text_height as f32 / 2.0;
    env.cx.text_anchored(
        &pct,
        (env.space.x(card_origin.0 + card_width), env.space.y(pct_y)),
        Anchor::Right,
    )?;
    let track_top = card_origin.1 + rbox.track_top as f32 + anim.slide_y;
    draw_quota_track(
        env,
        (card_origin.0, track_top),
        (card_width, anim.fill, accent),
    )
}

#[cfg(windows)]
fn draw_quota_labels(
    env: &Env<'_>,
    origin: (f32, f32),
    text_w: f32,
    texts: (&str, &str),
) -> Result<()> {
    let (raw_label, context) = texts;
    let label_size = layout::QUOTA_LABEL_SIZE as f32;
    let label_h = layout::line(layout::QUOTA_LABEL_SIZE) as f32;
    let label_text = ellipsize(raw_label, label_size, text_w);
    let label = text(&label_text, label_size, Color::WHITE, env.cx);
    env.cx.text_anchored(
        &label,
        (env.space.x(origin.0), env.space.y(origin.1 + label_h / 2.0)),
        Anchor::Left,
    )?;
    let mut ctx_label = text(
        context,
        layout::QUOTA_CONTEXT_SIZE as f32,
        theme::INK_DIM,
        env.cx,
    );
    ctx_label.line_height = layout::line(layout::QUOTA_CONTEXT_SIZE) as f32 * env.cx.scale;
    let ctx_top = origin.1 + label_h + layout::QUOTA_CONTEXT_GAP as f32;
    env.cx.text_wrapped(
        &ctx_label,
        (env.space.x(origin.0), env.space.y(ctx_top)),
        text_w * env.cx.scale,
    )?;
    Ok(())
}

#[cfg(windows)]
fn draw_quota_track(env: &Env<'_>, origin: (f32, f32), style: (f32, f32, Color)) -> Result<()> {
    let (width, fill, accent) = style;
    let height = layout::QUOTA_TRACK_HEIGHT as f32;
    let radius = (height / 2.0) * env.cx.scale;
    env.cx
        .rounded_rect(env.space.rect(origin, (width, height)), radius, QUOTA_TRACK)?;
    let filled = (width * fill.clamp(0.0, 1.0)).max(0.0);
    if filled > 0.0 {
        env.cx
            .rounded_rect(env.space.rect(origin, (filled, height)), radius, accent)?;
    }
    Ok(())
}

pub(crate) fn format_percent(remaining: f64) -> String {
    let clamped = remaining.clamp(0.0, 100.0);
    let rounded = (clamped * 10.0).round() / 10.0;
    if (rounded - rounded.round()).abs() < 0.05 {
        format!("{rounded:.0}%")
    } else {
        format!("{rounded:.1}%")
    }
}

/// Tints of the app and provider badges (live-cards.png). A name picks one, so a sender keeps its colour.
const BADGE_TINTS: [Color; 5] = [
    Color(0xFF, 0x9F, 0x0A, 255),
    Color(0x30, 0xD1, 0x58, 255),
    Color(0x0A, 0x84, 0xFF, 255),
    Color(0xFF, 0x45, 0x3A, 255),
    Color(0xBF, 0x5A, 0xF2, 255),
];
/// Opacity of the unfilled part of a progress line.
pub(crate) const NOTICE_TRACK_ALPHA: u8 = 0x4D;

/// The tint of the badge of `key` (an app id or a provider name).
pub(crate) fn badge_tint(key: &str) -> Color {
    let slot = key.bytes().fold(0usize, |h, b| {
        h.wrapping_mul(31).wrapping_add(usize::from(b))
    });
    BADGE_TINTS[slot % BADGE_TINTS.len()]
}

/// The 18% fill of a badge tinted `tint`.
pub(crate) const fn badge_fill(tint: Color) -> Color {
    Color(tint.0, tint.1, tint.2, 0x2E)
}

pub(crate) const NOTICE_TITLE_FONT: f32 = layout::NOTICE_TITLE_SIZE as f32;
pub(crate) const NOTICE_BODY_FONT: f32 = layout::NOTICE_BODY_SIZE as f32;
pub(crate) const NOTICE_TIME_FONT: f32 = 10.5;
pub(crate) const NOTICE_INITIALS_FONT: f32 = 11.5;
pub(crate) const NOTICE_LOGO_SIZE: f32 = 16.0;

#[cfg(windows)]
/// Draws a system notification card: the circular badge, the title and body, and the progress line.
fn draw_app(env: &Env<'_>, shape: Shape, app: &AppCard, view: &View<'_>) -> Result<()> {
    let nb = app.layout;
    let left = ((shape.width - nb.card_width) / 2.0) as f32;
    let top = layout::centered_top(
        shape.content_top,
        shape.height,
        layout::NOTICE_BOTTOM_MARGIN,
        nb.content_height,
    ) as f32;
    let row_height = nb.row_height as f32;
    draw_avatar(env, (left, top), row_height, app)?;
    let text_x = left + (layout::NOTICE_ICON + layout::NOTICE_TEXT_GAP) as f32;
    let column_top = top + (row_height - nb.text_height as f32) / 2.0;
    draw_notice_text(env, (text_x, column_top), nb.text_width as f32, app)?;
    if nb.track {
        let track_top = top + row_height + layout::NOTICE_TRACK_GAP as f32;
        let fill = view.progress.unwrap_or(0.0) as f32;
        let bar = (left + 2.0, track_top, nb.card_width as f32 - 4.0);
        draw_notice_track(env, bar, fill, badge_tint(&app.app_id))?;
    }
    Ok(())
}

#[cfg(windows)]
/// Draws the app's circular badge: its tint at 18%, with the logo, or else the initials in the tint. `origin` is the
/// top of the row.
fn draw_avatar(env: &Env<'_>, origin: (f32, f32), row_height: f32, app: &AppCard) -> Result<()> {
    let host = layout::NOTICE_ICON as f32;
    let top = origin.1 + (row_height - host) / 2.0;
    let avatar = layout::NOTICE_AVATAR as f32;
    let centre = (
        env.space.x(origin.0 + avatar / 2.0),
        env.space.y(top + host / 2.0),
    );
    let tint = badge_tint(&app.app_id);
    env.cx
        .circle(centre, avatar / 2.0 * env.cx.scale, badge_fill(tint))?;
    if let Some(logo) = &app.logo {
        draw_logo(env, centre, logo)
    } else {
        let initials = text(&app.initials, NOTICE_INITIALS_FONT, tint, env.cx);
        env.cx.text_anchored(&initials, centre, Anchor::Center)
    }
}

#[cfg(windows)]
/// Draws the app logo, [`NOTICE_LOGO_SIZE`] DIPs square, centred on `centre` (pixels).
fn draw_logo(env: &Env<'_>, centre: (f32, f32), logo: &RgbaIcon) -> Result<()> {
    let bitmap = app_icon::upload(env.cx.dc, logo)?;
    let side = NOTICE_LOGO_SIZE * env.cx.scale;
    let dest = d2d_rect((centre.0 - side / 2.0, centre.1 - side / 2.0, side, side));
    // SAFETY: drawn between BeginDraw and EndDraw on the live context; `dest` lives for the call.
    unsafe {
        env.cx.dc.DrawBitmap(
            &bitmap,
            Some(&raw const dest),
            env.cx.alpha,
            D2D1_INTERPOLATION_MODE_LINEAR,
            None,
            None,
        );
    }
    Ok(())
}

/// Height of the title line with its padding (`AppNotificationTitleText`).
pub(crate) fn title_height() -> f32 {
    layout::line(layout::NOTICE_TITLE_SIZE) as f32 + layout::NOTICE_TITLE_PAD as f32
}

#[cfg(windows)]
/// Draws the title, ellipsized to leave room for the arrival time, and the arrival time at the end of its row.
/// `column` is `(x, y, width)` of the text column in DIPs.
fn draw_notice_title(env: &Env<'_>, column: (f32, f32, f32), title: &str) -> Result<()> {
    let (x, y, width) = column;
    let centre_y = y + title_height() / 2.0;
    let title_w = (width - layout::NOTICE_TIME_RESERVE as f32).max(1.0);
    let shown = ellipsize(title, NOTICE_TITLE_FONT, title_w);
    let block = text(&shown, NOTICE_TITLE_FONT, Color::WHITE, env.cx);
    env.cx.text_anchored(
        &block,
        (env.space.x(x), env.space.y(centre_y)),
        Anchor::Left,
    )?;
    let now_label = i18n::tr("notification.now");
    let now = text(&now_label, NOTICE_TIME_FONT, theme::INK_FAINT, env.cx);
    env.cx.text_anchored(
        &now,
        (env.space.x(x + width), env.space.y(centre_y)),
        Anchor::Right,
    )
}

#[cfg(windows)]
/// Draws the title and the body of a system notification; the body is wrapped and clipped to its line count.
/// `origin` is the top of the text column in DIPs.
fn draw_notice_text(env: &Env<'_>, origin: (f32, f32), text_w: f32, app: &AppCard) -> Result<()> {
    draw_notice_title(env, (origin.0, origin.1, text_w), &app.title)?;
    if app.body.is_empty() {
        return Ok(());
    }
    let line_h = layout::NOTICE_BODY_LINE as f32;
    let body_top = origin.1 + title_height() + layout::NOTICE_BODY_GAP as f32;
    let mut body = text(&app.body, NOTICE_BODY_FONT, theme::INK_DIM, env.cx);
    body.line_height = line_h * env.cx.scale;
    let clip = d2d_rect(env.space.rect(
        (origin.0, body_top),
        (text_w, line_h * app.layout.body_lines as f32),
    ));
    env.cx.clipped(clip, || {
        env.cx.text_wrapped(
            &body,
            (env.space.x(origin.0), env.space.y(body_top)),
            text_w * env.cx.scale,
        )?;
        Ok(())
    })
}

/// Draws the progress line `bar` (`left, top, width` in DIPs) with `fill` of it (`0..=1`) in `tint`; the rest is the
/// tint at [`NOTICE_TRACK_ALPHA`].
#[cfg(windows)]
fn draw_notice_track(env: &Env<'_>, bar: (f32, f32, f32), fill: f32, tint: Color) -> Result<()> {
    let (left, top, width) = bar;
    let height = layout::NOTICE_TRACK_HEIGHT as f32;
    let radius = (height / 2.0) * env.cx.scale;
    let Color(r, g, b, _) = tint;
    env.cx.rounded_rect(
        env.space.rect((left, top), (width, height)),
        radius,
        Color(r, g, b, NOTICE_TRACK_ALPHA),
    )?;
    let filled = (width * fill.clamp(0.0, 1.0)).max(0.0);
    if filled > 0.0 {
        env.cx
            .rounded_rect(env.space.rect((left, top), (filled, height)), radius, tint)?;
    }
    Ok(())
}

/// A pixel rectangle `(x, y, width, height)` as the Direct2D rectangle type.
const fn d2d_rect(rect: (f32, f32, f32, f32)) -> D2D_RECT_F {
    D2D_RECT_F {
        left: rect.0,
        top: rect.1,
        right: rect.0 + rect.2,
        bottom: rect.1 + rect.3,
    }
}
