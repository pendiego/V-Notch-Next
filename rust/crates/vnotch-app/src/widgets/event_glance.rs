//! The collapsed pill's next event: a calendar glyph, the title, the time left and, with a link, the Join button.

use std::cell::Cell;

use super::canvas::shim::{RectF, Result};
use super::canvas::{Canvas, text};
use super::pill_layout::{
    GAP_DIP, INSET_DIP, SECONDARY_DIP, font_dip, left_edge, mid_y, right_edge, stable,
};
use crate::calendar_feed::Upcoming;
use crate::draw::{Anchor, FitText, TextOptions, Weight};
use crate::{i18n, icon_data, local_time, theme};

const ICON_DIP: f32 = 14.0;
const TITLE_MAX_DIP: f32 = 160.0;

thread_local! {
    /// Left edge of the Join button in pill DIPs, as last drawn; infinite without one.
    static JOIN_LEFT: Cell<f32> = const { Cell::new(f32::INFINITY) };
}

/// "5 min" until the event starts, minutes rounded up, then "now".
fn time_left(starts: i64, now: i64) -> String {
    let secs = starts - now;
    if secs <= 0 {
        i18n::tr("pillEvent.now")
    } else {
        i18n::tr_with("pillEvent.in", &[&((secs + 59) / 60).to_string()])
    }
}

fn join_block<'a>(label: &'a str, cx: &dyn Canvas) -> FitText<'a> {
    FitText {
        weight: Weight::Bold,
        ..text(label, font_dip(SECONDARY_DIP), theme::accent(), cx)
    }
}

/// Width of the folded pill for `event`, in DIPs.
///
/// # Errors
/// Returns the failing text measurement.
pub(crate) fn width(cx: &dyn Canvas, event: &Upcoming) -> Result<f32> {
    let s = cx.scale();
    let size = font_dip(SECONDARY_DIP);
    let title = text(&event.title, size, theme::ink(), cx);
    let left = stable(&time_left(event.starts, local_time::now_unix_sec()));
    let left = text(&left, size, theme::ink_faint(), cx);
    let mut content = ICON_DIP
        + GAP_DIP
        + (cx.text_width(&title)? / s).min(TITLE_MAX_DIP)
        + GAP_DIP
        + cx.text_width(&left)? / s;
    if event.join_url.is_some() {
        let label = i18n::tr("calendar.join");
        content += GAP_DIP + cx.text_width(&join_block(&label, cx))? / s;
    }
    Ok(2.0 * INSET_DIP + content)
}

/// Draws `event` inside the collapsed notch `area` (window pixels).
///
/// # Errors
/// Returns the failing painter call.
pub(crate) fn draw(cx: &dyn Canvas, area: RectF, event: &Upcoming) -> Result<()> {
    let s = cx.scale();
    let mid = mid_y(area);
    let size = font_dip(SECONDARY_DIP);
    let x = left_edge(area, s);
    let icon = ICON_DIP * s;
    cx.icon(
        icon_data::NAV_CALENDAR,
        (x, mid - icon / 2.0, icon, icon),
        theme::ink(),
    )?;

    let mut right = right_edge(area, s);
    let mut join_left = f32::INFINITY;
    if event.join_url.is_some() {
        let label = i18n::tr("calendar.join");
        let block = join_block(&label, cx);
        let width = cx.text_width(&block)?;
        cx.text_anchored(&block, (right, mid), Anchor::Right)?;
        right -= width;
        join_left = (right - area.left) / s;
        right -= GAP_DIP * s;
    }
    JOIN_LEFT.set(join_left);

    let left = time_left(event.starts, local_time::now_unix_sec());
    let left = text(&left, size, theme::ink_faint(), cx);
    let left_width = cx.text_width(&left)?;
    let title_x = x + icon + GAP_DIP * s;
    let room = (right - left_width - GAP_DIP * s - title_x)
        .min(TITLE_MAX_DIP * s)
        .max(0.0);
    let title = text(&event.title, size, theme::ink(), cx);
    let title_width = cx.text_width(&title)?.min(room);
    cx.text_with(
        &title,
        (title_x, mid),
        TextOptions {
            anchor: Anchor::Left,
            italic: false,
            max_width: Some(room),
        },
    )?;
    cx.text_anchored(
        &left,
        (title_x + title_width + GAP_DIP * s, mid),
        Anchor::Left,
    )
}

/// Whether pill DIP `x` is on the Join button drawn last.
pub(crate) fn join_hit(x: f32) -> bool {
    x >= JOIN_LEFT.get() - GAP_DIP / 2.0
}
