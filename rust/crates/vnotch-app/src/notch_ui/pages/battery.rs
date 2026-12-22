//! The Battery Hub page on Slint: this PC's battery and the devices that report a level. The rows, their order and the
//! wheel's paging are `widgets::battery_page`'s (unchanged, still unit tested there); this file reads the feeds,
//! turns each row into the strings, inks and icons `ui/notch/pages/battery.slint` draws, and pushes the shown page.
//!
//! The feeds run only while the page is the active one ([`NotchPage::shown`]), as `Sensors::set_battery_page` did.
//! For the offscreen snapshot tool, `VNOTCH_BATTERY_SAMPLE=battery|batterylast|batteryfew|batteryone` shows the labeled sample
//! rows, and `battery<N>` the first N of them (the app never sets it).

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::{ComponentHandle, SharedString};
use vnotch_core::platform::shell_state::NotchView;
use vnotch_core::power::battery::BatterySnapshot;

use super::{FitHeight, NotchPage, PageCx};
use crate::bluetooth_feed::BluetoothFeed;
use crate::notch_ui::bridge::Wake;
use crate::slint_ui::generated::{BatteryBridge, BatteryFrame, BatteryRowData};
use crate::widgets::battery_page::{
    BatteryKind, BatteryRow, PER_PAGE, device_icon, level_icon, page_count, rows,
    sample_few, sample_rows, status, wheel_page,
};
use crate::wireless_feed::WirelessFeed;
use crate::widgets::notch_chrome::{EMPTY_PAGE, NARROW};
use crate::{i18n, icon_data, power};

/// How often the PC's battery and the device lists are read while the page shows.
const POLL: Duration = Duration::from_secs(1);
/// How often while the device lists have not answered yet, so the rows replace the placeholders as soon as they can.
const LOADING_POLL: Duration = Duration::from_millis(100);
/// The card grid in DIPs: cards start under the nav row and keep the page's side margin at the sides and the bottom;
/// while a footer line shows (the searching caption, the `n/N` mark) it takes `FOOTER` off the bottom.
const WIDTH: f32 = NARROW as f32;
const TOP: f32 = 44.0;
const SIDE: f32 = 20.0;
const GAP: f32 = 10.0;
const FOOTER: f32 = 20.0;
const SHORT_CARDS: f32 = 140.0;
const TALL_CARDS: f32 = 152.0;
const TWO_ROWS: f32 = 2.0 * 81.0 + GAP;
const CAPTION_H: f32 = 14.0;
/// A card this tall shows a large percentage under its name; a tall one narrower than `NARROW_BELOW` puts its name
/// under its icon.
const TALL_FROM: f32 = 120.0;
const NARROW_BELOW: f32 = 180.0;

fn grid(count: usize) -> [usize; 2] {
    if count > 3 {
        [count.div_ceil(2), count / 2]
    } else {
        [count.max(1), 0]
    }
}

fn page_height(count: usize, footer: bool) -> f32 {
    let cards = match count {
        0..=2 => SHORT_CARDS,
        3 => TALL_CARDS,
        _ => TWO_ROWS,
    };
    TOP + cards + if footer { FOOTER } else { 0.0 } + SIDE
}

fn frame(index: usize, count: usize, bottom: f32) -> BatteryFrame {
    let [first, second] = grid(count);
    let (cols, row) = if index < first {
        (first, 0usize)
    } else {
        (second.max(1), 1usize)
    };
    let col = index - row * first;
    let rows = if second == 0 { 1usize } else { 2usize };
    let width = (WIDTH - 2.0 * SIDE - GAP * (cols - 1) as f32) / cols as f32;
    let height = (bottom - TOP - GAP * (rows - 1) as f32) / rows as f32;
    BatteryFrame {
        x: SIDE + col as f32 * (width + GAP),
        y: TOP + row as f32 * (height + GAP),
        width,
        height,
        tall: height >= TALL_FROM,
        narrow: width < NARROW_BELOW,
    }
}

type Shown = (Vec<BatteryRow>, usize, bool, bool, f32);

/// The Battery page's model: its feeds, the current page (turned by the wheel) and what the page last got.
pub(crate) struct Battery {
    bluetooth: BluetoothFeed,
    wireless: WirelessFeed,
    pc: BatterySnapshot,
    polled: Option<Instant>,
    page: Rc<Cell<usize>>,
    count: Rc<Cell<usize>>,
    rows: Vec<BatteryRow>,
    /// Nothing to show yet and a device list has not answered: the page shows placeholder rows, not "none found".
    loading: bool,
    /// A device list has not finished its first read: the page says it is still looking, rows or not.
    searching: bool,
    shown: Option<Shown>,
    sample: Option<Vec<BatteryRow>>,
    fit: FitHeight,
}

impl Default for Battery {
    fn default() -> Self {
        let (sample, page) = match std::env::var("VNOTCH_BATTERY_SAMPLE").as_deref() {
            Ok("battery") => (Some(sample_rows()), 0),
            Ok("batterylast") => (Some(sample_rows()), usize::MAX),
            Ok("batteryfew") => (Some(sample_few()), 0),
            Ok("batteryone") => (Some(sample_few().into_iter().take(1).collect()), 0),
            Ok(key) => (
                key.strip_prefix("battery")
                    .and_then(|n| n.parse().ok())
                    .map(|n| sample_rows().into_iter().take(n).collect()),
                0,
            ),
            Err(_) => (None, 0),
        };
        Self {
            bluetooth: BluetoothFeed::start_prewarmed(false),
            wireless: WirelessFeed::start(false),
            pc: BatterySnapshot::default(),
            polled: None,
            page: Rc::new(Cell::new(page)),
            count: Rc::new(Cell::new(0)),
            rows: Vec::new(),
            loading: sample.is_none(),
            searching: sample.is_none(),
            shown: None,
            sample,
            fit: FitHeight::new(crate::widgets::battery_page::PAGE_SIZE.1),
        }
    }
}

/// One card's text, tone, icons, bar fill and place, as `battery.slint` draws them.
fn row_data(row: &BatteryRow, frame: BatteryFrame) -> BatteryRowData {
    let state = status(row).map(|(key, _)| key);
    BatteryRowData {
        frame,
        name: SharedString::from(row.name.as_str()),
        percent: row
            .percent
            .map_or_else(|| "—".into(), |p| format!("{p}%").into()),
        state: state.map_or_else(SharedString::new, |key| i18n::tr(key).into()),
        tone: match state {
            None => 0,
            Some("batteryHub.charging") => 1,
            Some("batteryHub.low") => 2,
            Some(_) => 3,
        },
        is_pc: row.kind == BatteryKind::Pc,
        fill: row.percent.map_or(-1.0, |p| f32::from(p) / 100.0),
        pct: row.percent.map_or(-1, i32::from),
        device_icon: super::svg::commands(device_icon(row)).into(),
        level_icon: super::svg::commands(level_icon(row)).into(),
    }
}

fn page_rows(all: &[BatteryRow], page: usize) -> (&[BatteryRow], usize) {
    let page = page.min(page_count(all.len()) - 1);
    let start = (page * PER_PAGE).min(all.len());
    (&all[start..all.len().min(start + PER_PAGE)], page)
}

impl Battery {
    /// Re-reads the PC's battery and the device lists once per [`POLL`] ([`LOADING_POLL`] while loading).
    fn poll(&mut self, now: Instant) {
        let every = if self.searching { LOADING_POLL } else { POLL };
        if self.polled.is_some_and(|at| now.duration_since(at) < every) {
            return;
        }
        self.polled = Some(now);
        // Read before the lists: a feed sets them after publishing, so a ready feed's list is already its answer and
        // an idle one has published what its run found.
        let ready = self.wireless.ready() && self.bluetooth.ready();
        let busy = self.wireless.busy();
        self.rows = self.sample.clone().unwrap_or_else(|| {
            self.pc = power::battery_now();
            rows(
                &self.pc,
                &self.bluetooth.devices(),
                &self.wireless.devices(),
            )
        });
        self.searching = is_searching(SearchInputs {
            sample: self.sample.is_some(),
            ready,
            busy,
            has_rows: !self.rows.is_empty(),
        });
        self.loading = self.searching && self.rows.is_empty();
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

    fn size(&self, island: bool) -> (f64, f64) {
        let (width, _) = crate::widgets::notch_chrome::page_size(NotchView::Battery, island);
        (width, self.fit.get())
    }

    fn shown(&mut self, _cx: &PageCx<'_>, shown: bool) {
        self.fit.release();
        self.wireless.set_wanted(shown && self.sample.is_none());
        self.bluetooth.set_wanted(shown && self.sample.is_none());
        if shown {
            self.polled = None;
        }
    }

    fn sync(&mut self, cx: &PageCx<'_>, now: Instant) -> Wake {
        self.poll(now);
        let (visible, page) = page_rows(&self.rows, self.page.get());
        self.page.set(page);
        let count = page_count(self.rows.len());
        let footer = self.searching || count > 1;
        let cards = if visible.is_empty() && self.loading {
            3
        } else {
            visible.len()
        };
        let wanted = if self.rows.is_empty() && !self.loading {
            EMPTY_PAGE
        } else {
            f64::from(page_height(cards, footer))
        };
        self.fit.want(wanted);
        let height = self.fit.get() as f32;
        let bottom = height - SIDE - if footer { FOOTER } else { 0.0 };
        let next = (
            self.rows.clone(),
            page,
            self.loading,
            self.searching,
            height,
        );
        if self.shown.as_ref() != Some(&next) {
            let bridge = cx.ui.global::<BatteryBridge<'_>>();
            let data: Vec<BatteryRowData> = visible
                .iter()
                .enumerate()
                .map(|(i, row)| row_data(row, frame(i, visible.len(), bottom)))
                .collect();
            if let Some(model) = super::put_rows(&bridge.get_rows(), data) {
                bridge.set_rows(model);
            }
            let bones = (0..3).map(|i| frame(i, 3, bottom)).collect();
            if let Some(model) = super::put_rows(&bridge.get_bones(), bones) {
                bridge.set_bones(model);
            }
            bridge.set_footer_top(height - SIDE - CAPTION_H);
            bridge.set_loading(self.loading);
            bridge.set_searching(self.searching);
            bridge.set_searching_text(i18n::tr("batteryHub.searching").into());
            bridge.set_empty_text(i18n::tr("batteryHub.empty").into());
            bridge.set_empty_icon(super::svg::commands(icon_data::BAT_WARNING).into());
            bridge.set_mark(if count < 2 {
                SharedString::new()
            } else {
                format!("{}/{count}", page + 1).into()
            });
            self.shown = Some(next);
        }
        next_wake(self.loading, self.searching)
    }
}

/// Whether the page says it is looking for devices: a list has not answered once yet, or a run is going (a retry after
/// an empty answer included) while there is nothing to show. A run behind rows already shown, the 30 s refresh, says
/// nothing, so the caption does not flicker.
fn is_searching(i: SearchInputs) -> bool {
    !i.sample && (!i.ready || (i.busy && !i.has_rows))
}

/// What [`is_searching`] looks at.
#[derive(Clone, Copy)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "four independent facts the page reads from its feeds, not a state"
)]
struct SearchInputs {
    sample: bool,
    ready: bool,
    busy: bool,
    has_rows: bool,
}

/// The next tick: animate while the skeleton shows, check quickly while a search runs behind rows, else once a second.
#[allow(
    clippy::fn_params_excessive_bools,
    reason = "two independent page flags, not a state"
)]
fn next_wake(loading: bool, searching: bool) -> Wake {
    if loading {
        Wake::Frame
    } else if searching {
        Wake::After(LOADING_POLL)
    } else {
        Wake::After(POLL)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BatteryFrame, BatteryRow, FOOTER, LOADING_POLL, POLL, SIDE, SearchInputs, TOP, WIDTH,
        Wake, frame, is_searching, next_wake, page_height, page_rows, row_data,
    };
    use crate::widgets::battery_page::{BatteryKind, PER_PAGE, sample_rows};

    fn data(row: &BatteryRow) -> crate::slint_ui::generated::BatteryRowData {
        row_data(row, BatteryFrame::default())
    }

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
    fn charging_and_low_rows_take_their_tone_and_a_missing_level_shows_a_dash() {
        let tone = |r: &BatteryRow| data(r).tone;
        let charging = BatteryRow {
            charging: true,
            ..row(Some(80))
        };
        assert_eq!(tone(&charging), 1);
        assert_eq!(tone(&row(Some(15))), 2);
        assert_eq!(tone(&row(Some(80))), 0);
        let none = data(&row(None));
        assert_eq!(none.percent.as_str(), "—");
        assert!(none.fill < 0.0);
        assert!(data(&row(Some(80))).state.is_empty());
    }

    #[test]
    fn a_retry_after_an_empty_answer_says_searching_but_a_refresh_behind_rows_does_not() {
        // Ready already (an earlier empty answer), a run starts, nothing to show: searching, not "no devices".
        assert!(is_searching(SearchInputs {
            sample: false,
            ready: true,
            busy: true,
            has_rows: false
        }));
        // The same run while rows show (the 30 s refresh): no caption.
        assert!(!is_searching(SearchInputs {
            sample: false,
            ready: true,
            busy: true,
            has_rows: true
        }));
        // Not idle and no run: the answer stands.
        assert!(!is_searching(SearchInputs {
            sample: false,
            ready: true,
            busy: false,
            has_rows: false
        }));
        // The first read still going, rows from the saved list showing: still searching.
        assert!(is_searching(SearchInputs {
            sample: false,
            ready: false,
            busy: false,
            has_rows: true
        }));
        // A labeled sample never searches.
        assert!(!is_searching(SearchInputs {
            sample: true,
            ready: false,
            busy: true,
            has_rows: false
        }));
    }

    #[test]
    fn searching_behind_rows_polls_fast_and_only_the_skeleton_asks_for_frames() {
        assert_eq!(next_wake(true, true), Wake::Frame);
        assert_eq!(next_wake(false, true), Wake::After(LOADING_POLL));
        assert_eq!(next_wake(false, false), Wake::After(POLL));
    }

    #[test]
    fn cards_fill_the_content_area_without_overlapping() {
        let eps = 0.01;
        for footer in [false, true] {
            for count in 1..=PER_PAGE {
                let bottom = page_height(count, footer) - SIDE - if footer { FOOTER } else { 0.0 };
                let cards: Vec<BatteryFrame> =
                    (0..count).map(|i| frame(i, count, bottom)).collect();
                for c in &cards {
                    assert!(c.x >= SIDE - eps && c.x + c.width <= WIDTH - SIDE + eps);
                    assert!(c.y >= TOP - eps && c.y + c.height <= bottom + eps);
                }
                for (i, a) in cards.iter().enumerate() {
                    for b in &cards[i + 1..] {
                        let apart = a.x + a.width <= b.x + eps
                            || b.x + b.width <= a.x + eps
                            || a.y + a.height <= b.y + eps
                            || b.y + b.height <= a.y + eps;
                        assert!(apart, "{count} cards overlap (footer {footer})");
                    }
                }
                let mut row_ends: Vec<(f32, f32)> = Vec::new();
                for c in &cards {
                    match row_ends.iter_mut().find(|(y, _)| (*y - c.y).abs() < eps) {
                        Some((_, right)) => *right = right.max(c.x + c.width),
                        None => row_ends.push((c.y, c.x + c.width)),
                    }
                }
                for (_, right) in &row_ends {
                    assert!(
                        (right - (WIDTH - SIDE)).abs() < eps,
                        "{count} cards: a row ends at {right} (footer {footer})"
                    );
                }
                let low = cards.iter().map(|c| c.y + c.height).fold(0.0, f32::max);
                assert!((low - bottom).abs() < eps);
            }
        }
    }
}
