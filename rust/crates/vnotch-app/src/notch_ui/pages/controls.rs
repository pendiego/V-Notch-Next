//! The Controls page on Slint: six tiles (Wi-Fi, Bluetooth, dark theme, battery, keep awake, always on top), a system strip, the brightness of
//! each external monitor or an open list of networks / paired devices, and four power buttons.
//!
//! The layout lives in `ui/notch/pages/controls.slint`; hover is Slint's. The readings, their texts and the
//! click / confirm rules are the old page's (`widgets/controls_page.rs`, `controls/`): this model only pushes them to
//! `ControlsBridge` and turns its callbacks into [`Command`]s. Every reading comes from the feed's snapshot; the page
//! never waits on the OS.
//!
//! The old shell told the page whether it was on screen on every tick. This shell only calls [`NotchPage::sync`] while
//! the page is visible and asks for a wake every [`POLL`], so a watchdog on a [`slint::Timer`] puts the feed to sleep
//! and closes the list once `sync` stopped coming (the notch collapsed).
//!
//! Battery tile: it reads the system battery every second. The old tile showed the battery the settings pick as the
//! source (a Bluetooth device); that choice lives in the former shell's sensors and is not reachable from a page yet.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use slint::{ComponentHandle, SharedString, Timer, TimerMode};
use vnotch_core::platform::shell_state::NotchView;
use crate::controls::pin;
use vnotch_core::power::battery::BatterySnapshot;

use super::{NotchPage, PageCx};
use crate::controls::brightness::Display;
use crate::controls::confirm::{Confirm, Press};
use crate::controls::feed::{Command, Feed, List, Secret, Snapshot};
use crate::controls::stats::format_rate;
use crate::easing::now_ms;
use crate::notch_ui::bridge::{FrameRequest, Wake};
use crate::slint_ui::generated::{
    ControlsBridge, ControlsDisplay, ControlsGlyph, ControlsPower, ControlsRow, ControlsStat,
    ControlsTile,
};
use crate::widgets::battery_page::{BatteryKind, BatteryRow, level_icon};
use crate::widgets::controls_glyphs as glyph;
use crate::widgets::controls_page::{Power, Tile, row_count, row_text, tile_text};
use crate::{i18n, icon_data, power, theme};

/// How often `sync` wants to run while the page is shown: the feed publishes without a wake, so the page polls its
/// version, and an armed button disarms itself on this beat.
const POLL: Duration = Duration::from_millis(100);
/// How often the system battery is read.
const BATTERY_EVERY: Duration = Duration::from_secs(1);
/// How long without a `sync` before the page counts as hidden.
const STALE: Duration = Duration::from_secs(2);
/// How often the watchdog looks.
const WATCH: Duration = Duration::from_millis(500);
/// Monitor columns the page has room for (the strip has four columns).
const MAX_DISPLAYS: usize = 4;

/// The power buttons in screen order.
const POWERS: [Power; 4] = [Power::Lock, Power::Sleep, Power::Restart, Power::Shutdown];
/// The tiles in screen order.
const TILES: [Tile; 6] = [
    Tile::Wifi,
    Tile::Bluetooth,
    Tile::Dark,
    Tile::Battery,
    Tile::KeepAwake,
    Tile::AlwaysOnTop,
];

/// A glyph path drawn over its whole `side` canvas (the board's `canvas_icon`): the page scales the canvas to the box.
fn glyph_of(commands: &str, side: f32) -> ControlsGlyph {
    ControlsGlyph {
        commands: super::svg::commands(commands).into(),
        vx: 0.0,
        vy: 0.0,
        side,
    }
}

fn toggle_glyph(on: bool, regular: &str, filled: &str) -> ControlsGlyph {
    glyph_of(if on { filled } else { regular }, 256.0)
}

fn moon_glyph() -> ControlsGlyph {
    glyph_of(glyph::MOON, 256.0)
}

fn power_glyph(power: Power) -> ControlsGlyph {
    match power {
        Power::Lock => glyph_of(glyph::LOCK, 256.0),
        Power::Sleep => moon_glyph(),
        Power::Restart => glyph_of(glyph::RESTART, 256.0),
        Power::Shutdown => glyph_of(glyph::POWER, 256.0),
    }
}

/// The label key of a power button.
const fn power_label_key(power: Power) -> &'static str {
    match power {
        Power::Lock => "controls.lock",
        Power::Sleep => "controls.sleep",
        Power::Restart => "controls.restart",
        Power::Shutdown => "controls.shutdown",
    }
}

/// The list a tile's button opens, by tile index (`0` Wi-Fi, `1` Bluetooth).
const fn list_of(tile: i32) -> Option<List> {
    match tile {
        0 => Some(List::Wifi),
        1 => Some(List::Bluetooth),
        _ => None,
    }
}

/// The list id the tile carries into the page: `0` none, `1` Wi-Fi, `2` Bluetooth.
const fn list_id(tile: Tile) -> i32 {
    match tile {
        Tile::Wifi => 1,
        Tile::Bluetooth => 2,
        Tile::Dark | Tile::Battery | Tile::KeepAwake | Tile::AlwaysOnTop => 0,
    }
}

/// Whether the tile takes clicks: not the battery, and not a radio the machine lacks.
fn tile_clickable(tile: Tile, snap: &Snapshot) -> bool {
    match tile {
        Tile::Wifi => !snap.wifi_missing,
        Tile::Bluetooth => !snap.bluetooth_missing,
        Tile::Dark | Tile::KeepAwake | Tile::AlwaysOnTop => true,
        Tile::Battery => false,
    }
}

/// The tile glyph; the battery tile shows the level glyph the battery page uses for this PC's reading.
fn tile_glyph(tile: Tile, battery: &BatterySnapshot, on: bool) -> ControlsGlyph {
    match tile {
        Tile::Wifi => toggle_glyph(on, glyph::WIFI, glyph::WIFI_ON),
        Tile::Bluetooth => toggle_glyph(on, icon_data::BLUETOOTH, glyph::BLUETOOTH_ON),
        Tile::Dark => toggle_glyph(on, glyph::MOON, glyph::MOON_ON),
        Tile::KeepAwake => toggle_glyph(on, glyph::COFFEE, glyph::COFFEE_ON),
        Tile::AlwaysOnTop => toggle_glyph(on, glyph::PUSH_PIN, glyph::PUSH_PIN_ON),
        Tile::Battery => glyph_of(
            level_icon(&BatteryRow {
                name: String::new(),
                percent: battery
                    .has_battery
                    .then(|| u8::try_from(battery.percentage.clamp(0, 100)).unwrap_or(0)),
                charging: battery.is_charging,
                asleep: false,
                kind: BatteryKind::Pc,
            }),
            256.0,
        ),
    }
}

/// A fraction `0..=1` of a percentage, clamped.
#[allow(
    clippy::cast_possible_truncation,
    reason = "a percentage clamped to 0..=100 fits f32 exactly enough for a bar width"
)]
fn share_of(percent: f64) -> f32 {
    (percent.clamp(0.0, 100.0) / 100.0) as f32
}

/// The four tiles for `snap` and `battery`.
fn tiles(snap: &Snapshot, battery: &BatterySnapshot, list: Option<List>) -> Vec<ControlsTile> {
    TILES
        .into_iter()
        .map(|tile| {
            let (heading, state, on) = tile_text(tile, snap, battery);
            let kind = list_id(tile);
            ControlsTile {
                title: i18n::tr(heading).into(),
                state: state.into(),
                on,
                glyph: tile_glyph(tile, battery, on),
                clickable: tile_clickable(tile, snap),
                list: kind,
                list_open: kind != 0 && list == list_of(kind - 1),
                vpn: tile == Tile::Wifi && snap.vpn.is_some(),
            }
        })
        .collect()
}

/// The system strip: CPU, memory and GPU with bars, then the network rates.
fn stats(snap: &Snapshot) -> Vec<ControlsStat> {
    let m = snap.metrics;
    let meter = |key: &str, share: f64| ControlsStat {
        name: i18n::tr(key).into(),
        value: format!("{share:.0}%").into(),
        detail: SharedString::new(),
        share: share_of(share),
    };
    vec![
        meter("controls.cpu", m.cpu),
        meter("controls.memory", m.memory),
        meter("controls.gpu", m.gpu),
        ControlsStat {
            name: i18n::tr("controls.network").into(),
            value: format!("↓ {}", format_rate(m.down)).into(),
            detail: format!("↑ {}", format_rate(m.up)).into(),
            share: -1.0,
        },
    ]
}

/// One monitor's name, percent text and bar fraction.
fn display(d: &Display) -> ControlsDisplay {
    ControlsDisplay {
        name: d.name.as_str().into(),
        percent: d
            .percent
            .map_or_else(|| "—".into(), |p| format!("{p}%").into()),
        fraction: d.percent.map_or(-1.0, |p| f32::from(p) / 100.0),
        pct: d.percent.map_or(-1, i32::from),
    }
}

/// The rows of the open `list`.
fn rows(snap: &Snapshot, list: List) -> Vec<ControlsRow> {
    (0..row_count(snap, Some(list)))
        .map(|index| {
            let (name, detail, connected) = row_text(snap, list, index);
            let secured = list == List::Wifi
                && snap.networks.get(index).is_some_and(|network| network.secured);
            ControlsRow {
                name: name.into(),
                detail: detail.into(),
                connected,
                secured,
            }
        })
        .collect()
}

/// The four power buttons; an armed restart or shutdown reads "Confirm".
fn powers(armed: Option<Power>) -> Vec<ControlsPower> {
    POWERS
        .into_iter()
        .map(|power| {
            let is_armed = armed == Some(power);
            ControlsPower {
                label: i18n::tr(if is_armed {
                    "controls.confirm"
                } else {
                    power_label_key(power)
                })
                .into(),
                glyph: power_glyph(power),
                armed: is_armed,
            }
        })
        .collect()
}

/// What the last push showed; `sync` pushes again only when this changed.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Key {
    version: u64,
    list: Option<List>,
    armed: Option<Power>,
    battery: (bool, i32, bool, bool),
    accent: (u8, u8, u8),
    password_row: i32,
}

/// State the callbacks and the watchdog share with the page.
struct Inner {
    feed: Feed,
    frames: FrameRequest,
    list: Cell<Option<List>>,
    confirm: RefCell<Confirm<Power>>,
    /// What the worker was last told: `(shown, open list)`.
    told: Cell<(bool, Option<List>)>,
    last_sync: Cell<Option<Instant>>,
    /// The monitor and percent last sent by the drag in progress, so a held pointer writes each value once.
    last_brightness: Cell<Option<(i32, i32)>>,
    /// The Wi-Fi row whose password field is open, or `-1`.
    password_row: Cell<i32>,
    password_target: RefCell<Option<(String, crate::controls::wlan::Auth)>>,
    /// The typed password; never logged or pushed into a snapshot.
    password: RefCell<String>,
}

impl Inner {
    /// The snapshot to show: the feed's, or the snapshot tool's fixture.
    fn snapshot(&self) -> Arc<Snapshot> {
        fixture().map_or_else(|| self.feed.snapshot(), |f| Arc::new(f.snapshot()))
    }

    /// Tells the worker the page is on screen with `list` open, or asleep, when that changed.
    fn apply(&self, shown: bool) {
        let want = (shown, if shown { self.list.get() } else { None });
        if self.told.get() != want {
            self.told.set(want);
            if fixture().is_none() {
                self.feed.set_active(want.0, want.1);
            }
        }
    }

    /// The page left the screen: sleep the worker, close the list, drop an armed button.
    fn hide(&self) {
        self.last_sync.set(None);
        if fixture().is_some() {
            return;
        }
        self.list.set(None);
        self.confirm.borrow_mut().disarm();
        self.last_brightness.set(None);
        self.password_row.set(-1);
        self.password_target.replace(None);
        crate::controls::wipe_string(&mut self.password.borrow_mut());
        self.apply(false);
        self.frames.request();
    }

    /// A tile press (`index` in screen order). A machine without the adapter has nothing to switch.
    fn tile(&self, index: i32) {
        let snap = self.snapshot();
        let Some(tile) = usize::try_from(index)
            .ok()
            .and_then(|i| TILES.get(i))
            .copied()
        else {
            return;
        };
        if !tile_clickable(tile, &snap) {
            return;
        }
        match tile {
            Tile::Wifi => self
                .feed
                .send(Command::WifiRadio(!snap.wifi_on.unwrap_or(false))),
            Tile::Bluetooth => self
                .feed
                .send(Command::BluetoothRadio(!snap.bluetooth_on.unwrap_or(false))),
            Tile::Dark => self
                .feed
                .send(Command::DarkTheme(!snap.dark.unwrap_or(false))),
            Tile::KeepAwake => self.feed.send(Command::KeepAwake(!snap.keep_awake)),
            Tile::AlwaysOnTop => self
                .feed
                .send(Command::TogglePin(pin::foreground_target().unwrap_or(0))),
            Tile::Battery => {}
        }
        self.frames.request();
    }

    /// A press on a tile's list button: opens its list, or closes it when it is the open one.
    fn toggle_list(&self, index: i32) {
        let Some(list) = list_of(index) else {
            return;
        };
        let snap = self.snapshot();
        let missing = match list {
            List::Wifi => snap.wifi_missing,
            List::Bluetooth => snap.bluetooth_missing,
        };
        if missing {
            return;
        }
        self.list.set(if self.list.get() == Some(list) {
            None
        } else {
            Some(list)
        });
        self.apply(true);
        self.frames.request();
    }

    /// Joins the Wi-Fi network in row `index`, or leaves it when it is the current one. Paired devices take no click.
    fn press_row(&self, index: i32) {
        if self.list.get() != Some(List::Wifi) {
            return;
        }
        let snap = self.snapshot();
        let Some(network) = usize::try_from(index)
            .ok()
            .and_then(|i| snap.networks.get(i))
        else {
            return;
        };
        if self.password_row.get() != index {
            self.password_row.set(-1);
            self.password_target.replace(None);
            crate::controls::wipe_string(&mut self.password.borrow_mut());
        }
        if snap.ssid.as_deref() == Some(network.name.as_str()) {
            self.feed.send(Command::DisconnectWifi);
        } else if network.saved {
            self.feed.send(Command::ConnectWifi(network.name.clone()));
        } else if matches!(
            network.auth,
            crate::controls::wlan::Auth::Open | crate::controls::wlan::Auth::Unsupported
        ) {
            self.feed.send(Command::ConnectNew(
                network.name.clone(),
                Secret::new(String::new()),
                network.auth,
            ));
        } else {
            self.password.replace(String::new());
            self.password_row.set(index);
            self.password_target
                .replace(Some((network.name.clone(), network.auth)));
        }
        self.frames.request();
    }

    /// Stores the password typed in the open field.
    fn edit_password(&self, text: &str) {
        let mut password = self.password.borrow_mut();
        crate::controls::wipe_string(&mut password);
        password.push_str(text);
    }

    fn accept_password(&self) {
        let target = self.password_target.replace(None);
        let mut password = self.password.borrow_mut();
        if let Some((ssid, auth)) = target
            && !password.is_empty()
        {
            let secret = Secret::new(password.clone());
            crate::controls::wipe_string(&mut password);
            self.feed.send(Command::ConnectNew(ssid, secret, auth));
        } else {
            crate::controls::wipe_string(&mut password);
        }
        drop(password);
        self.password_row.set(-1);
        self.frames.request();
    }

    /// Closes the password field and wipes the typed text.
    fn cancel_password(&self) {
        self.password_row.set(-1);
        self.password_target.replace(None);
        crate::controls::wipe_string(&mut self.password.borrow_mut());
        self.frames.request();
    }

    /// Runs a power button: lock and sleep at once, restart and shutdown on the second click within the window.
    fn press_power(&self, index: i32) {
        let Some(power) = usize::try_from(index)
            .ok()
            .and_then(|i| POWERS.get(i))
            .copied()
        else {
            return;
        };
        match power {
            Power::Lock => self.feed.send(Command::Lock),
            Power::Sleep => self.feed.send(Command::Sleep),
            Power::Restart | Power::Shutdown => {
                if self.confirm.borrow_mut().press(power, now_ms()) == Press::Confirmed {
                    self.feed.send(if power == Power::Restart {
                        Command::Restart
                    } else {
                        Command::Shutdown
                    });
                }
            }
        }
        self.frames.request();
    }

    /// A brightness press or drag on monitor `index` at `percent`; a value already sent is not sent again.
    fn set_brightness(&self, index: i32, percent: i32) {
        if self.last_brightness.get() == Some((index, percent)) {
            return;
        }
        let snap = self.snapshot();
        let Some(display) = usize::try_from(index)
            .ok()
            .and_then(|i| snap.displays.get(i))
        else {
            return;
        };
        self.last_brightness.set(Some((index, percent)));
        self.feed.send(Command::Brightness {
            key: display.key.clone(),
            percent: u8::try_from(percent.clamp(0, 100)).unwrap_or(100),
        });
        self.frames.request();
    }
}

/// The Controls page's model.
#[derive(Default)]
pub(crate) struct Controls {
    inner: Option<Rc<Inner>>,
    watchdog: Timer,
    pushed: Option<Key>,
    battery: BatterySnapshot,
    battery_read: Option<Instant>,
}

impl NotchPage for Controls {
    fn id(&self) -> &'static str {
        "controls"
    }

    fn view(&self) -> NotchView {
        NotchView::Controls
    }

    fn bind(&mut self, cx: &PageCx<'_>) {
        let inner = Rc::new(Inner {
            feed: Feed::start(),
            frames: cx.frames.clone(),
            list: Cell::new(fixture().and_then(|f| f.list)),
            confirm: RefCell::new(Confirm::default()),
            told: Cell::new((false, None)),
            last_sync: Cell::new(None),
            last_brightness: Cell::new(None),
            password_row: Cell::new(-1),
            password_target: RefCell::new(None),
            password: RefCell::new(String::new()),
        });
        if fixture().is_some_and(|f| f.armed) {
            inner.confirm.borrow_mut().press(Power::Restart, now_ms());
        }
        let bridge = cx.ui.global::<ControlsBridge<'_>>();
        let i = Rc::clone(&inner);
        bridge.on_tile_clicked(move |index| i.tile(index));
        let i = Rc::clone(&inner);
        bridge.on_list_clicked(move |index| i.toggle_list(index));
        let i = Rc::clone(&inner);
        bridge.on_row_clicked(move |index| i.press_row(index));
        let i = Rc::clone(&inner);
        bridge.on_power_clicked(move |index| i.press_power(index));
        let i = Rc::clone(&inner);
        bridge.on_brightness(move |index, percent| i.set_brightness(index, percent));
        let i = Rc::clone(&inner);
        bridge.on_brightness_released(move || i.last_brightness.set(None));
        let i = Rc::clone(&inner);
        bridge.on_password_edited(move |text| i.edit_password(&text));
        let i = Rc::clone(&inner);
        bridge.on_password_accepted(move || i.accept_password());
        let i = Rc::clone(&inner);
        bridge.on_password_cancelled(move || i.cancel_password());
        bridge.set_password_row(-1);
        bridge.set_wifi_password_hint(i18n::tr("controls.wifiPassword").into());
        bridge.set_wifi_connect_label(i18n::tr("controls.wifiConnect").into());
        self.inner = Some(inner);
    }

    fn wants_keys(&self) -> bool {
        self.inner
            .as_ref()
            .is_some_and(|inner| inner.password_row.get() >= 0)
    }

    fn sync(&mut self, cx: &PageCx<'_>, now: Instant) -> Wake {
        let Some(inner) = self.inner.clone() else {
            return Wake::Idle;
        };
        if inner.last_sync.replace(Some(now)).is_none() {
            self.start_watchdog(&inner);
        }
        inner.apply(true);
        if self
            .battery_read
            .is_none_or(|at| now.duration_since(at) >= BATTERY_EVERY)
        {
            self.battery = fixture().map_or_else(power::battery_now, Fixture::battery);
            self.battery_read = Some(now);
        }
        inner.confirm.borrow_mut().expire(now_ms());
        let armed = inner.confirm.borrow().pending(now_ms());
        let accent = theme::accent();
        let snap = inner.snapshot();
        if let Some((ssid, _)) = inner.password_target.borrow().as_ref()
            && let Some(index) = snap
                .networks
                .iter()
                .position(|network| network.name == *ssid)
        {
            inner.password_row.set(i32::try_from(index).unwrap_or(-1));
        }
        let key = Key {
            version: inner.feed.version(),
            list: inner.list.get(),
            armed,
            battery: (
                self.battery.has_battery,
                self.battery.percentage,
                self.battery.is_charging,
                self.battery.is_plugged_in,
            ),
            accent: (accent.0, accent.1, accent.2),
            password_row: inner.password_row.get(),
        };
        if self.pushed != Some(key) {
            push(cx, &snap, &self.battery, key, &inner.password.borrow());
            self.pushed = Some(key);
        }
        Wake::After(POLL)
    }

    fn shown(&mut self, _cx: &PageCx<'_>, shown: bool) {
        if !shown && let Some(inner) = &self.inner {
            inner.hide();
            self.watchdog.stop();
            self.pushed = None;
        }
    }
}

impl Controls {
    /// Starts the watchdog that treats a page whose `sync` stopped coming as hidden.
    fn start_watchdog(&self, inner: &Rc<Inner>) {
        let weak: Weak<Inner> = Rc::downgrade(inner);
        self.watchdog.start(TimerMode::Repeated, WATCH, move || {
            let Some(inner) = weak.upgrade() else {
                return;
            };
            if inner.last_sync.get().is_some_and(|at| at.elapsed() > STALE) {
                inner.hide();
            }
        });
    }
}

/// Pushes `snap` and `battery` to the page's bridge.
fn push(
    cx: &PageCx<'_>,
    snap: &Snapshot,
    battery: &BatterySnapshot,
    key: Key,
    password: &str,
) {
    let bridge = cx.ui.global::<ControlsBridge<'_>>();
    bridge.set_password_row(key.password_row);
    bridge.set_wifi_password(password.into());
    if let Some(model) = super::put_rows(&bridge.get_tiles(), tiles(snap, battery, key.list)) {
        bridge.set_tiles(model);
    }
    bridge.set_list_open(key.list.is_some());
    if let Some(model) = super::put_rows(&bridge.get_stats(), stats(snap)) {
        bridge.set_stats(model);
    }
    let shown_displays = snap
        .displays
        .iter()
        .take(MAX_DISPLAYS)
        .map(display)
        .collect::<Vec<_>>();
    if let Some(model) = super::put_rows(&bridge.get_displays(), shown_displays) {
        bridge.set_displays(model);
    }
    bridge.set_no_display(i18n::tr("controls.noDisplay").into());
    let list_rows = key.list.map_or_default(|list| rows(snap, list));
    let empty = match key.list {
        Some(List::Wifi) => i18n::tr("controls.noNetworks"),
        Some(List::Bluetooth) => i18n::tr("controls.noDevices"),
        None => String::new(),
    };
    bridge.set_rows_empty(empty.into());
    if let Some(model) = super::put_rows(&bridge.get_rows(), list_rows) {
        bridge.set_rows(model);
    }
    if let Some(model) = super::put_rows(&bridge.get_powers(), powers(key.armed)) {
        bridge.set_powers(model);
    }
    bridge.set_error(snap.error.map_or_default(i18n::tr).into());
}

/// Sample readings for the offscreen snapshot tool: `vnotch.exe --snapshot-window notch out.png --expanded --view
/// controls --fixture [--fixture-list wifi|bluetooth] [--fixture-armed] [--fixture-bare]`. The app never uses them.
#[derive(Debug, Clone, Copy)]
struct Fixture {
    list: Option<List>,
    armed: bool,
    /// No displays, no VPN and no error: the empty states.
    bare: bool,
}

impl Fixture {
    #[allow(clippy::too_many_lines, reason = "one sample value per line")]
    fn snapshot(self) -> Snapshot {
        use crate::controls::bluetooth::Device;
        use crate::controls::wlan::Network;
        let network = |name: &str, signal| Network {
            name: name.to_owned(),
            signal,
            secured: true,
            saved: false,
            auth: crate::controls::wlan::Auth::Wpa2Psk,
        };
        Snapshot {
            wifi_on: Some(true),
            ssid: Some("Home 5G".to_owned()),
            networks: vec![
                network("Home 5G", Some(92)),
                network("Neighbour with a very long network name", Some(64)),
                network("Cafe", None),
            ],
            bluetooth_on: Some(true),
            devices: vec![
                Device {
                    name: "Headphones".to_owned(),
                    connected: true,
                },
                Device {
                    name: "Keyboard".to_owned(),
                    connected: false,
                },
            ],
            dark: Some(true),
            displays: if self.bare {
                Vec::new()
            } else {
                vec![
                    Display {
                        key: "0".to_owned(),
                        name: "DELL U2723QE".to_owned(),
                        percent: Some(65),
                    },
                    Display {
                        key: "1".to_owned(),
                        name: "Generic PnP Monitor".to_owned(),
                        percent: None,
                    },
                ]
            },
            vpn: (!self.bare).then(|| "Work".to_owned()),
            metrics: crate::controls::stats::Metrics {
                cpu: 23.4,
                memory: 61.0,
                gpu: 8.0,
                down: 1_572_864.0,
                up: 122_880.0,
            },
            error: (!self.bare).then_some("controls.error.power"),
            battery_presence: crate::power::Presence::Present,
            ..Snapshot::default()
        }
    }

    fn battery(self) -> BatterySnapshot {
        BatterySnapshot {
            percentage: 80,
            has_battery: true,
            is_charging: !self.bare,
            is_plugged_in: !self.bare,
            ..BatterySnapshot::default()
        }
    }
}

/// The snapshot tool's fixture, when its flags ask for one.
fn fixture() -> Option<Fixture> {
    static FIXTURE: LazyLock<Option<Fixture>> = LazyLock::new(|| {
        let args: Vec<String> = std::env::args().collect();
        if !args.iter().any(|a| a == "--fixture") {
            return None;
        }
        let list = args
            .iter()
            .position(|a| a == "--fixture-list")
            .and_then(|i| args.get(i + 1))
            .and_then(|v| match v.as_str() {
                "wifi" => Some(List::Wifi),
                "bluetooth" => Some(List::Bluetooth),
                _ => None,
            });
        Some(Fixture {
            list,
            armed: args.iter().any(|a| a == "--fixture-armed"),
            bare: args.iter().any(|a| a == "--fixture-bare"),
        })
    });
    *FIXTURE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_follow_the_snapshot() {
        let snap = Fixture {
            list: None,
            armed: false,
            bare: false,
        }
        .snapshot();
        let battery = BatterySnapshot::default();
        let t = tiles(&snap, &battery, Some(List::Bluetooth));
        assert_eq!(t.len(), 6);
        assert!(t[0].on && t[0].clickable && t[0].vpn && !t[0].list_open);
        assert!(t[1].list_open);
        assert!(
            !t[3].clickable
                && t[3].glyph.commands == crate::notch_ui::pages::svg::commands(icon_data::BAT_WARNING)
        );
        assert!(t[4].clickable && t[5].clickable);
    }

    #[test]
    fn a_missing_radio_takes_no_click_and_no_list() {
        let snap = Snapshot {
            wifi_missing: true,
            ..Snapshot::default()
        };
        let t = tiles(&snap, &BatterySnapshot::default(), None);
        assert!(!t[0].clickable);
        assert!(t[2].clickable);
    }

    #[test]
    fn only_the_armed_button_reads_confirm() {
        let p = powers(Some(Power::Restart));
        assert!(!p[0].armed && p[2].armed && !p[3].armed);
        assert_eq!(p[2].label, i18n::tr("controls.confirm"));
        assert_eq!(p[3].label, i18n::tr("controls.shutdown"));
    }

    #[test]
    fn displays_without_a_reading_have_no_fraction() {
        let d = |percent| Display {
            key: String::new(),
            name: "m".to_owned(),
            percent,
        };
        assert!(display(&d(None)).fraction < 0.0);
        assert_eq!(display(&d(Some(50))).percent.as_str(), "50%");
        assert!((display(&d(Some(50))).fraction - 0.5).abs() < f32::EPSILON);
    }

    #[test]
    fn rows_stop_at_the_list_cap() {
        let snap = Snapshot {
            networks: (0..9)
                .map(|i| crate::controls::wlan::Network {
                    name: format!("n{i}"),
                    signal: None,
                    secured: false,
                    saved: false,
                    auth: crate::controls::wlan::Auth::Open,
                })
                .collect(),
            ..Snapshot::default()
        };
        assert_eq!(rows(&snap, List::Wifi).len(), 4);
    }
}
