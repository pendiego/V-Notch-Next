//! The Battery Hub page on Slint: this PC's battery and the devices that report a level. The rows, their order and the
//! wheel's paging are `widgets::battery_page`'s (unchanged, still unit tested there); this file reads the feeds,
//! turns each row into the strings, inks and icons `ui/notch/pages/battery.slint` draws, and pushes the shown page.
//!
//! The feeds run only while the page is the active one ([`NotchPage::shown`]), as `Sensors::set_battery_page` did.
//! For the offscreen snapshot tool, `VNOTCH_BATTERY_SAMPLE=battery|batterylast|batteryfew` shows the labeled sample
//! rows (the app never sets it).

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use vnotch_core::platform::shell_state::NotchView;
use vnotch_core::power::battery::BatterySnapshot;

use super::{NotchPage, PageCx};
use crate::batteryhub_feed::BatteryHubFeed;
use crate::bluetooth_feed::BluetoothFeed;
use crate::draw::Color;
use crate::notch_ui::bridge::Wake;
use crate::slint_ui::generated::{BatteryBridge, BatteryRowData};
use crate::widgets::battery_page::{
    BatteryRow, PER_COLUMN, PER_PAGE, centred_top, device_icon, level_icon, name_ink, page_count,
    rows, sample_few, sample_rows, status, wheel_page,
};
use crate::{i18n, icon_data, power, theme};

/// How often the PC's battery and the device lists are read while the page shows.
const POLL: Duration = Duration::from_secs(1);

/// What was last pushed: the rows and the page they were cut for.
type Shown = (Vec<BatteryRow>, usize);

/// The Battery page's model: its feeds, the current page (turned by the wheel) and what the page last got.
pub(crate) struct Battery {
    bluetooth: BluetoothFeed,
    batteryhub: BatteryHubFeed,
    pc: BatterySnapshot,
    polled: Option<Instant>,
    page: Rc<Cell<usize>>,
    count: Rc<Cell<usize>>,
    rows: Vec<BatteryRow>,
    shown: Option<Shown>,
    sample: Option<Vec<BatteryRow>>,
}

impl Default for Battery {
    fn default() -> Self {
        let (sample, page) = match std::env::var("VNOTCH_BATTERY_SAMPLE").as_deref() {
            Ok("battery") => (Some(sample_rows()), 0),
            Ok("batterylast") => (Some(sample_rows()), usize::MAX),
            Ok("batteryfew") => (Some(sample_few()), 0),
            _ => (None, 0),
        };
        Self {
            bluetooth: BluetoothFeed::start(false),
            batteryhub: BatteryHubFeed::start(false),
            pc: BatterySnapshot::default(),
            polled: None,
            page: Rc::new(Cell::new(page)),
            count: Rc::new(Cell::new(0)),
            rows: Vec::new(),
            shown: None,
            sample,
        }
    }
}

/// A slint colour from a notch ink.
fn ink(c: Color) -> slint::Color {
    slint::Color::from_argb_u8(c.3, c.0, c.1, c.2)
}

/// One row's text, inks, icons and bar fill, as `battery.slint` draws them.
fn row_data(row: &BatteryRow) -> BatteryRowData {
    let state = status(row);
    let state_ink = state.map(|(_, c)| c);
    let name = name_ink(row);
    BatteryRowData {
        name: SharedString::from(row.name.as_str()),
        percent: row
            .percent
            .map_or_else(|| "—".into(), |p| format!("{p}%").into()),
        state: state.map_or_else(SharedString::new, |(key, _)| i18n::tr(key).into()),
        name_ink: ink(name),
        percent_ink: ink(state_ink.unwrap_or(theme::INK)),
        state_ink: ink(state_ink.unwrap_or(theme::INK_DIM)),
        level_ink: ink(state_ink.unwrap_or(theme::INK_DIM)),
        tile_ink: ink(state_ink.unwrap_or(name)),
        fill_ink: ink(state_ink.unwrap_or(Color::WHITE)),
        fill: row.percent.map_or(0.0, |p| f32::from(p) / 100.0),
        device_icon: device_icon(row).into(),
        level_icon: level_icon(row).into(),
    }
}

/// The rows of `page` (clamped), and whether they share one wide column.
fn page_rows(all: &[BatteryRow], page: usize) -> (&[BatteryRow], usize) {
    let page = page.min(page_count(all.len()) - 1);
    let start = (page * PER_PAGE).min(all.len());
    (&all[start..all.len().min(start + PER_PAGE)], page)
}

impl Battery {
    /// Re-reads the PC's battery and the device lists once per [`POLL`].
    fn poll(&mut self, now: Instant) {
        if self.polled.is_some_and(|at| now.duration_since(at) < POLL) {
            return;
        }
        self.polled = Some(now);
        self.rows = self.sample.clone().unwrap_or_else(|| {
            self.pc = power::battery_now();
            rows(
                &self.pc,
                &self.bluetooth.devices(),
                &self.batteryhub.devices(),
            )
        });
        self.count.set(self.rows.len());
    }
}

impl NotchPage for Battery {
    fn id(&self) -> &'static str {
        "battery"
    }

    fn view(&self) -> NotchView {
        NotchView::Battery
    }

    fn bind(&mut self, cx: &PageCx<'_>) {
        let (page, count) = (Rc::clone(&self.page), Rc::clone(&self.count));
        let frames = cx.frames.clone();
        cx.ui.global::<BatteryBridge<'_>>().on_wheel(move |delta| {
            let next = wheel_page(page.get(), count.get(), delta);
            if next != page.get() {
                page.set(next);
                frames.request();
            }
        });
    }

    fn shown(&mut self, _cx: &PageCx<'_>, shown: bool) {
        self.batteryhub.set_wanted(shown && self.sample.is_none());
        self.bluetooth.set_wanted(shown && self.sample.is_none());
        if shown {
            self.polled = None;
        }
    }

    fn sync(&mut self, cx: &PageCx<'_>, now: Instant) -> Wake {
        self.poll(now);
        let (visible, page) = page_rows(&self.rows, self.page.get());
        self.page.set(page);
        let next = (self.rows.clone(), page);
        if self.shown.as_ref() != Some(&next) {
            let bridge = cx.ui.global::<BatteryBridge<'_>>();
            let data: Vec<BatteryRowData> = visible.iter().map(row_data).collect();
            let wide = self.rows.len() <= PER_COLUMN;
            bridge.set_rows(ModelRc::new(VecModel::from(data)));
            bridge.set_wide(wide);
            bridge.set_first_top(if wide {
                centred_top(self.rows.len())
            } else {
                38.0
            });
            bridge.set_empty_text(i18n::tr("batteryHub.empty").into());
            bridge.set_empty_icon(icon_data::BAT_WARNING.into());
            let count = page_count(self.rows.len());
            bridge.set_mark(if count < 2 {
                SharedString::new()
            } else {
                format!("{}/{count}", page + 1).into()
            });
            self.shown = Some(next);
        }
        Wake::After(POLL)
    }
}

#[cfg(test)]
mod tests {
    use super::{BatteryRow, page_rows, row_data};
    use crate::widgets::battery_page::{BatteryKind, PER_PAGE, sample_rows};

    fn row(percent: Option<u8>) -> BatteryRow {
        BatteryRow {
            name: "Mouse".to_owned(),
            percent,
            charging: false,
            asleep: false,
            kind: BatteryKind::Wireless,
        }
    }

    #[test]
    fn nine_rows_split_into_two_pages_and_the_page_clamps() {
        let all = sample_rows();
        assert_eq!(page_rows(&all, 0).0.len(), PER_PAGE);
        let (last, page) = page_rows(&all, usize::MAX);
        assert_eq!((last.len(), page), (all.len() - PER_PAGE, 1));
    }

    #[test]
    fn charging_and_low_rows_take_the_state_ink_and_a_missing_level_shows_a_dash() {
        let charging = row_data(&BatteryRow {
            charging: true,
            ..row(Some(80))
        });
        assert_eq!(charging.fill_ink, slint::Color::from_rgb_u8(48, 209, 88));
        let none = row_data(&row(None));
        assert_eq!(none.percent.as_str(), "—");
        assert!(none.fill.abs() < f32::EPSILON);
        assert!(row_data(&row(Some(80))).state.is_empty());
    }
}
