//! The Controls page: four tiles (Wi-Fi, Bluetooth, dark theme, battery), a system strip (CPU, memory, GPU, network), the
//! brightness of each external monitor, an optional list of Wi-Fi networks or paired devices, and four power buttons.
//!
//! The layout is one pure pass over [`Rect`]s in DIPs from the notch's top-left corner. Drawing, hit tests and the
//! drag targets all read it, so they cannot disagree. Every reading comes from the feed's snapshot; the page never
//! waits on the OS.

use std::cell::{Cell, RefCell};

use vnotch_core::power::battery::BatterySnapshot;
#[cfg(windows)]
use windows::core::Result;

use super::controls_glyphs as glyph;
use super::input::Drag;
#[cfg(windows)]
use super::shell::{NotchSpace, Shell, text};
#[cfg(windows)]
use crate::controls::brightness;
use crate::controls::confirm::{Confirm, Press};
use crate::controls::feed::{Command, Feed, List, Snapshot};
#[cfg(windows)]
use crate::controls::stats::format_rate;
use crate::draw::{Anchor, Color};
#[cfg(windows)]
use crate::draw::{Stroke, TextOptions};
#[cfg(windows)]
use crate::draw::DrawCx;
use crate::easing::now_ms;
use crate::{i18n, theme};
#[cfg(windows)]
use crate::icon_data;

/// Page height in DIPs, read by `shell::page_size`.
pub const PAGE_HEIGHT: f64 = 332.0;

const MARGIN: f32 = 24.0;
const CONTENT_WIDTH: f32 = 552.0;
const GAP: f32 = 10.0;
const STRIP_GAP: f32 = 12.0;

const TILE_TOP: f32 = 40.0;
const TILE_HEIGHT: f32 = 92.0;
const TILE_WIDTH: f32 = (CONTENT_WIDTH - 3.0 * GAP) / 4.0;
const TILE_STEP: f32 = TILE_WIDTH + GAP;
const TILE_LEFTS: [f32; 4] = [
    MARGIN,
    MARGIN + TILE_STEP,
    MARGIN + 2.0 * TILE_STEP,
    MARGIN + 3.0 * TILE_STEP,
];
/// Corner radius of a tile, in DIPs (the Island card radius).
const TILE_RADIUS: f32 = 20.0;
/// Diameter of a tile's round icon.
const DISC: f32 = 30.0;
/// Inset of a tile's content from its edges.
const INSET: f32 = 14.0;
/// Side of a tile's list button.
const LIST_BUTTON: f32 = 22.0;

const STRIP_TOP: f32 = 146.0;
const COLUMN_WIDTH: f32 = (CONTENT_WIDTH - 3.0 * STRIP_GAP) / 4.0;
const COLUMN_STEP: f32 = COLUMN_WIDTH + STRIP_GAP;
const COLUMN_LEFTS: [f32; 4] = [
    MARGIN,
    MARGIN + COLUMN_STEP,
    MARGIN + 2.0 * COLUMN_STEP,
    MARGIN + 3.0 * COLUMN_STEP,
];
/// Vertical centres of a column's name and value lines, and the top of its bar.
const COLUMN_NAME_Y: f32 = STRIP_TOP + 6.0;
const COLUMN_VALUE_Y: f32 = STRIP_TOP + 21.0;
const COLUMN_BAR_TOP: f32 = STRIP_TOP + 34.0;
const COLUMN_BAR_HEIGHT: f32 = 4.0;

const DISPLAY_TOP: f32 = 200.0;
/// The pointer band around a brightness track, taller than the 4 DIP track it draws.
const DISPLAY_HIT_TOP: f32 = DISPLAY_TOP + 12.0;
const DISPLAY_HIT_HEIGHT: f32 = 24.0;
const DISPLAY_TRACK_Y: f32 = DISPLAY_TOP + 24.0;
const KNOB_RADIUS: f32 = 5.0;

const LIST_ROWS: usize = 4;
const ROW_HEIGHT: f32 = 24.0;
const ROW_STEP: f32 = ROW_HEIGHT + 2.0;
const ROW_TOPS: [f32; LIST_ROWS] = [
    STRIP_TOP,
    STRIP_TOP + ROW_STEP,
    STRIP_TOP + 2.0 * ROW_STEP,
    STRIP_TOP + 3.0 * ROW_STEP,
];
const ROW_RADIUS: f32 = 10.0;

const BUTTON_TOP: f32 = 256.0;
const BUTTON_HEIGHT: f32 = 40.0;
const BUTTON_WIDTH: f32 = (CONTENT_WIDTH - 3.0 * GAP) / 4.0;
const BUTTON_RADIUS: f32 = 14.0;

const ERROR_Y: f32 = 316.0;

/// The icon colour of an on disc.
const ON_GLYPH: Color = Color(0x0B, 0x0B, 0x10, 255);
const TRACK: Color = Color(255, 255, 255, 0x22);
const DANGER_FILL: Color = Color(0xFF, 0x5A, 0x52, 0x33);
const DISC_OFF: Color = theme::FIELD;
const GLYPH_OFF: Color = theme::INK_DIM;
const STAT_TEXT: Color = theme::INK;

/// A rectangle in DIPs from the notch's top-left corner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    left: f32,
    top: f32,
    width: f32,
    height: f32,
}

impl Rect {
    const fn new(left: f32, top: f32, width: f32, height: f32) -> Self {
        Self {
            left,
            top,
            width,
            height,
        }
    }

    const fn right(self) -> f32 {
        self.left + self.width
    }

    const fn bottom(self) -> f32 {
        self.top + self.height
    }

    /// Whether `(x, y)` lies inside the rectangle, edges included.
    #[must_use]
    pub fn contains(self, x: f32, y: f32) -> bool {
        (self.left..=self.right()).contains(&x) && (self.top..=self.bottom()).contains(&y)
    }

    #[cfg(windows)]
    /// The rectangle in window pixels, through `space`.
    fn px(self, space: &NotchSpace) -> (f32, f32, f32, f32) {
        space.rect((self.left, self.top), (self.width, self.height))
    }
}

/// One of the four tiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tile {
    /// Wi-Fi: toggles the radio; its list button opens the networks.
    Wifi,
    /// Bluetooth: toggles the radio; its list button opens the paired devices.
    Bluetooth,
    /// Dark theme: toggles the theme.
    Dark,
    /// Battery: shows the charge, takes no clicks.
    Battery,
}

impl Tile {
    const ALL: [Self; 4] = [Self::Wifi, Self::Bluetooth, Self::Dark, Self::Battery];

    const fn rect(self) -> Rect {
        Rect::new(TILE_LEFTS[self.index()], TILE_TOP, TILE_WIDTH, TILE_HEIGHT)
    }

    const fn index(self) -> usize {
        match self {
            Self::Wifi => 0,
            Self::Bluetooth => 1,
            Self::Dark => 2,
            Self::Battery => 3,
        }
    }

    /// The list this tile's button opens, if it has one.
    const fn list(self) -> Option<List> {
        match self {
            Self::Wifi => Some(List::Wifi),
            Self::Bluetooth => Some(List::Bluetooth),
            Self::Dark | Self::Battery => None,
        }
    }

    /// The list button's rectangle: at the top right of the tile, clear of the disc.
    const fn list_button(self) -> Rect {
        let tile = self.rect();
        Rect::new(
            tile.right() - INSET - LIST_BUTTON,
            tile.top + INSET,
            LIST_BUTTON,
            LIST_BUTTON,
        )
    }

    /// The round icon's rectangle, at the top left of the tile.
    const fn disc(self) -> Rect {
        let tile = self.rect();
        Rect::new(tile.left + INSET, tile.top + 12.0, DISC, DISC)
    }
}

/// One of the four power buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Power {
    /// Lock the workstation.
    Lock,
    /// Suspend.
    Sleep,
    /// Restart; needs a confirming click.
    Restart,
    /// Shut down; needs a confirming click.
    Shutdown,
}

impl Power {
    const ALL: [Self; 4] = [Self::Lock, Self::Sleep, Self::Restart, Self::Shutdown];

    const fn rect(self) -> Rect {
        let left = match self {
            Self::Lock => MARGIN,
            Self::Sleep => MARGIN + TILE_STEP,
            Self::Restart => MARGIN + 2.0 * TILE_STEP,
            Self::Shutdown => MARGIN + 3.0 * TILE_STEP,
        };
        Rect::new(left, BUTTON_TOP, BUTTON_WIDTH, BUTTON_HEIGHT)
    }

    const fn glyph(self) -> &'static str {
        match self {
            Self::Lock => glyph::LOCK,
            Self::Sleep => glyph::MOON,
            Self::Restart => glyph::RESTART,
            Self::Shutdown => glyph::POWER,
        }
    }

    const fn label_key(self) -> &'static str {
        match self {
            Self::Lock => "controls.lock",
            Self::Sleep => "controls.sleep",
            Self::Restart => "controls.restart",
            Self::Shutdown => "controls.shutdown",
        }
    }
}

/// What the pointer is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    /// A tile.
    Tile(Tile),
    /// The list button of a tile.
    ListButton(List),
    /// A row of the open list.
    Row(usize),
    /// A power button.
    Power(Power),
}

/// The first hit under `(x, y)`: a list button, then a tile, then a list row while a list is open, else a power button.
#[must_use]
pub fn hit_at(x: f32, y: f32, list: Option<List>, rows: usize) -> Option<Hit> {
    let button = Tile::ALL
        .into_iter()
        .find(|tile| tile.list().is_some() && tile.list_button().contains(x, y));
    if let Some(list) = button.and_then(Tile::list) {
        return Some(Hit::ListButton(list));
    }
    if let Some(tile) = Tile::ALL.into_iter().find(|t| t.rect().contains(x, y)) {
        return Some(Hit::Tile(tile));
    }
    if list.is_some() {
        return (0..rows.min(LIST_ROWS))
            .find(|&row| row_rect(row).contains(x, y))
            .map(Hit::Row);
    }
    Power::ALL
        .into_iter()
        .find(|p| p.rect().contains(x, y))
        .map(Hit::Power)
}

/// The rectangle of list row `index`.
fn row_rect(index: usize) -> Rect {
    Rect::new(MARGIN, ROW_TOPS[index], CONTENT_WIDTH, ROW_HEIGHT)
}

/// Rows the open list shows for `snap`.
pub(crate) fn row_count(snap: &Snapshot, list: Option<List>) -> usize {
    let total = match list {
        Some(List::Wifi) => snap.networks.len(),
        Some(List::Bluetooth) => snap.devices.len(),
        None => 0,
    };
    total.min(LIST_ROWS)
}

/// The brightness track's pointer band for display column `index`, or `None` past the fourth column.
fn display_band(index: usize) -> Option<Rect> {
    COLUMN_LEFTS
        .get(index)
        .map(|&left| Rect::new(left, DISPLAY_HIT_TOP, COLUMN_WIDTH, DISPLAY_HIT_HEIGHT))
}

/// Percent `0..=100` of `offset` along a track of `width` DIPs.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the fraction is clamped to 0..=1 before it is scaled to a percent"
)]
#[must_use]
pub fn fraction_percent(offset: f32, width: f32) -> u8 {
    if width <= 0.0 {
        return 0;
    }
    ((offset / width).clamp(0.0, 1.0) * 100.0).round() as u8
}

/// The battery as the tile shows it: the percentage and the charge state's i18n key.
#[must_use]
pub fn battery_summary(battery: &BatterySnapshot) -> (String, &'static str) {
    if !battery.has_battery || battery.percentage < 0 {
        return ("—".to_owned(), "controls.noBattery");
    }
    let state = if battery.is_charging {
        "controls.charging"
    } else if battery.is_plugged_in {
        "controls.pluggedIn"
    } else {
        "controls.onBattery"
    };
    (format!("{}%", battery.percentage.min(100)), state)
}

/// A brightness drag: each pointer position sets the monitor to the matching percent of its track.
struct BrightnessDrag {
    feed: Feed,
    key: String,
    track: Rect,
    last: Option<u8>,
}

impl Drag for BrightnessDrag {
    #[cfg(windows)]
    fn update(&mut self, _shell: &Shell, x: f32, _y: f32) -> bool {
        let percent = fraction_percent(x - self.track.left, self.track.width);
        if self.last == Some(percent) {
            return false;
        }
        self.last = Some(percent);
        self.feed.send(Command::Brightness {
            key: self.key.clone(),
            percent,
        });
        true
    }
}

/// The state the page draws in one frame.
struct View<'a> {
    snap: &'a Snapshot,
    battery: &'a BatterySnapshot,
    list: Option<List>,
    hovered: Option<Hit>,
    armed: Option<Power>,
}

/// The text style of one line: size and ink, its horizontal anchor, and the width it may ellipsize to.
#[derive(Clone, Copy)]
struct Ink {
    size: f32,
    color: Color,
    anchor: Anchor,
    width: Option<f32>,
}

impl Ink {
    const fn left(size: f32, color: Color, width: Option<f32>) -> Self {
        Self {
            size,
            color,
            anchor: Anchor::Left,
            width,
        }
    }

    const fn right(size: f32, color: Color) -> Self {
        Self {
            size,
            color,
            anchor: Anchor::Right,
            width: None,
        }
    }

    const fn center(size: f32, color: Color) -> Self {
        Self {
            size,
            color,
            anchor: Anchor::Center,
            width: None,
        }
    }
}

/// The canvas of one frame: the Direct2D context and the notch's coordinate space.
#[cfg(windows)]
struct Painter<'p, 'c> {
    #[cfg(windows)]
    cx: &'p DrawCx<'c>,
    #[cfg(windows)]
    space: &'p NotchSpace,
}

#[cfg(windows)]
impl Painter<'_, '_> {
    /// Draws the whole page for `view`.
    fn frame(&self, view: &View<'_>) -> Result<()> {
        for tile in Tile::ALL {
            self.tile(tile, view)?;
            if let Some(kind) = tile.list() {
                self.list_button(tile, view.list == Some(kind))?;
            }
        }
        if view.list.is_some() {
            self.rows(view)?;
        } else {
            self.strip(view.snap)?;
            self.displays(view.snap)?;
        }
        self.power(view)?;
        self.error(view.snap)
    }

    #[cfg(windows)]
    /// A line of text whose vertical centre is at `at` (DIPs).
    fn label(&self, content: &str, at: (f32, f32), ink: Ink) -> Result<()> {
        let block = text(content, ink.size, ink.color, self.cx);
        let options = TextOptions {
            anchor: ink.anchor,
            italic: false,
            max_width: ink.width.map(|w| w * self.cx.scale),
        };
        self.cx
            .text_with(&block, (self.space.x(at.0), self.space.y(at.1)), options)
            .map(|_| ())
    }

    /// A tile: its background, disc with glyph, title and state, and the VPN chip on Wi-Fi while a VPN is up.
    fn tile(&self, tile: Tile, view: &View<'_>) -> Result<()> {
        let rect = tile.rect();
        let fill = if view.hovered == Some(Hit::Tile(tile)) {
            theme::CARD_HOVER
        } else {
            theme::CARD
        };
        self.cx
            .rounded_rect(rect.px(self.space), TILE_RADIUS * self.cx.scale, fill)?;
        let (heading, state, on) = tile_text(tile, view.snap, view.battery);
        let left = rect.left + INSET;
        let width = Some(rect.width - 2.0 * INSET);
        self.label(
            &i18n::tr(heading),
            (left, rect.top + 56.0),
            Ink::left(12.0, theme::INK, width),
        )?;
        self.label(
            &state,
            (left, rect.top + 73.0),
            Ink::left(11.0, theme::INK_DIM, width),
        )?;
        self.disc(tile, on)?;
        if tile == Tile::Wifi && view.snap.vpn.is_some() {
            self.vpn_chip(tile)?;
        }
        Ok(())
    }

    /// The round disc behind a tile's glyph: accent when on, neutral when off. The battery draws its gauge.
    fn disc(&self, tile: Tile, on: bool) -> Result<()> {
        let disc = tile.disc();
        let (x, y) = (disc.left + DISC / 2.0, disc.top + DISC / 2.0);
        let fill = if on { theme::accent() } else { DISC_OFF };
        self.cx.circle(
            (self.space.x(x), self.space.y(y)),
            DISC / 2.0 * self.cx.scale,
            fill,
        )?;
        let glyph_color = if on { ON_GLYPH } else { GLYPH_OFF };
        let dest = self.space.centered((x, y), (16.0, 16.0));
        match tile {
            Tile::Wifi => self.cx.icon(glyph::WIFI, dest, glyph_color),
            Tile::Bluetooth => self.cx.icon(icon_data::BLUETOOTH, dest, glyph_color),
            Tile::Dark => self.cx.icon(glyph::MOON, dest, glyph_color),
            Tile::Battery => self.gauge((x, y)),
        }
    }

    /// The battery gauge: a body with a level and a terminal, centred on `center` (DIPs).
    fn gauge(&self, center: (f32, f32)) -> Result<()> {
        let (body_w, body_h) = (15.0, 9.0);
        let body = (center.0 - body_w / 2.0 - 1.0, center.1 - body_h / 2.0);
        self.cx.rounded_rect(
            self.space.rect(body, (body_w, body_h)),
            2.0 * self.cx.scale,
            theme::INK,
        )?;
        let level = (body_w - 4.0) * 0.8;
        self.cx.rounded_rect(
            self.space
                .rect((body.0 + 2.0, body.1 + 2.0), (level, body_h - 4.0)),
            self.cx.scale,
            theme::accent(),
        )?;
        self.cx.rounded_rect(
            self.space
                .rect((body.0 + body_w, center.1 - 2.0), (1.5, 4.0)),
            0.5 * self.cx.scale,
            theme::INK,
        )
    }

    /// The small "VPN" chip left of the Wi-Fi tile's list button, shown while a VPN connection is up.
    fn vpn_chip(&self, tile: Tile) -> Result<()> {
        let button = tile.list_button();
        let chip = Rect::new(button.left - 6.0 - 36.0, button.top, 36.0, LIST_BUTTON);
        self.cx
            .rounded_rect(chip.px(self.space), 6.0 * self.cx.scale, theme::FIELD)?;
        let center = (chip.left + chip.width / 2.0, chip.top + chip.height / 2.0);
        self.label("VPN", center, Ink::center(10.0, theme::INK))
    }

    /// The list button: three short lines on a disc, tinted while its list is open.
    fn list_button(&self, tile: Tile, open: bool) -> Result<()> {
        let button = tile.list_button();
        let center = (
            button.left + button.width / 2.0,
            button.top + button.height / 2.0,
        );
        let fill = if open { theme::TAB_ACTIVE } else { DISC_OFF };
        self.cx.circle(
            (self.space.x(center.0), self.space.y(center.1)),
            button.width / 2.0 * self.cx.scale,
            fill,
        )?;
        let color = if open { theme::INK } else { GLYPH_OFF };
        for offset in [-4.0_f32, 0.0, 4.0] {
            let y = self.space.y(center.1 + offset);
            let from = (self.space.x(center.0 - 5.0), y);
            let to = (self.space.x(center.0 + 5.0), y);
            self.cx.line(
                from,
                to,
                Stroke {
                    width: 1.5 * self.cx.scale,
                    color,
                },
            )?;
        }
        Ok(())
    }

    /// The system strip: CPU, memory and GPU as bars, then the network rates.
    fn strip(&self, snap: &Snapshot) -> Result<()> {
        let metrics = snap.metrics;
        let meters = [
            ("controls.cpu", metrics.cpu),
            ("controls.memory", metrics.memory),
            ("controls.gpu", metrics.gpu),
        ];
        for (index, (name, share)) in meters.into_iter().enumerate() {
            let left = COLUMN_LEFTS[index];
            self.column_text(left, &i18n::tr(name), &format!("{share:.0}%"))?;
            self.bar(left, share)?;
        }
        let left = COLUMN_LEFTS[3];
        self.column_text(
            left,
            &i18n::tr("controls.network"),
            &format!("↓ {}", format_rate(metrics.down)),
        )?;
        self.label(
            &format!("↑ {}", format_rate(metrics.up)),
            (left, COLUMN_BAR_TOP + 2.0),
            Ink::left(11.0, theme::INK_DIM, Some(COLUMN_WIDTH)),
        )
    }

    /// The name and value lines of a strip column.
    fn column_text(&self, left: f32, name: &str, value: &str) -> Result<()> {
        let width = Some(COLUMN_WIDTH);
        self.label(
            name,
            (left, COLUMN_NAME_Y),
            Ink::left(11.0, theme::INK_DIM, width),
        )?;
        self.label(
            value,
            (left, COLUMN_VALUE_Y),
            Ink::left(13.0, STAT_TEXT, width),
        )
    }

    /// A column's bar, filled to `share` percent.
    fn bar(&self, left: f32, share: f64) -> Result<()> {
        let track = (left, COLUMN_BAR_TOP);
        self.cx.rounded_rect(
            self.space.rect(track, (COLUMN_WIDTH, COLUMN_BAR_HEIGHT)),
            2.0 * self.cx.scale,
            TRACK,
        )?;
        let fill = COLUMN_WIDTH * (share.clamp(0.0, 100.0) / 100.0) as f32;
        self.cx.rounded_rect(
            self.space.rect(track, (fill, COLUMN_BAR_HEIGHT)),
            2.0 * self.cx.scale,
            theme::accent(),
        )
    }

    /// The brightness strip: one slider per external monitor, or a note when none answers DDC/CI.
    fn displays(&self, snap: &Snapshot) -> Result<()> {
        if snap.displays.is_empty() {
            return self.label(
                &i18n::tr("controls.noDisplay"),
                (MARGIN, DISPLAY_TOP + 10.0),
                Ink::left(11.0, theme::INK_DIM, Some(CONTENT_WIDTH)),
            );
        }
        for (index, display) in snap.displays.iter().enumerate().take(COLUMN_LEFTS.len()) {
            self.display(COLUMN_LEFTS[index], display)?;
        }
        Ok(())
    }

    /// One monitor's name, percent, track and knob.
    fn display(&self, left: f32, display: &brightness::Display) -> Result<()> {
        let name_at = (left, DISPLAY_TOP + 8.0);
        self.label(
            &display.name,
            name_at,
            Ink::left(11.0, theme::INK_DIM, Some(COLUMN_WIDTH - 40.0)),
        )?;
        let percent = display
            .percent
            .map_or_else(|| "—".to_owned(), |p| format!("{p}%"));
        self.label(
            &percent,
            (left + COLUMN_WIDTH, DISPLAY_TOP + 8.0),
            Ink::right(11.0, STAT_TEXT),
        )?;
        let track = (left, DISPLAY_TRACK_Y);
        self.cx.rounded_rect(
            self.space.rect(track, (COLUMN_WIDTH, COLUMN_BAR_HEIGHT)),
            2.0 * self.cx.scale,
            TRACK,
        )?;
        let Some(percent) = display.percent else {
            return Ok(());
        };
        let fill = COLUMN_WIDTH * (f32::from(percent) / 100.0);
        self.cx.rounded_rect(
            self.space.rect(track, (fill, COLUMN_BAR_HEIGHT)),
            2.0 * self.cx.scale,
            theme::accent(),
        )?;
        let knob = (
            self.space.x(left + fill),
            self.space.y(DISPLAY_TRACK_Y + COLUMN_BAR_HEIGHT / 2.0),
        );
        self.cx.circle(knob, KNOB_RADIUS * self.cx.scale, STAT_TEXT)
    }

    /// The open list: networks with their signal, or paired devices with their connection state.
    fn rows(&self, view: &View<'_>) -> Result<()> {
        let Some(list) = view.list else {
            return Ok(());
        };
        let count = row_count(view.snap, Some(list));
        if count == 0 {
            let key = if list == List::Wifi {
                "controls.noNetworks"
            } else {
                "controls.noDevices"
            };
            let at = (MARGIN + INSET, ROW_TOPS[0] + ROW_HEIGHT / 2.0);
            return self.label(&i18n::tr(key), at, Ink::left(12.0, theme::INK_DIM, None));
        }
        for index in 0..count {
            let row = row_rect(index);
            let fill = if view.hovered == Some(Hit::Row(index)) {
                theme::CARD_HOVER
            } else {
                theme::CARD
            };
            self.cx
                .rounded_rect(row.px(self.space), ROW_RADIUS * self.cx.scale, fill)?;
            self.row(view, index, row)?;
        }
        Ok(())
    }

    /// One row: the name at the left, the state or signal at the right.
    fn row(&self, view: &View<'_>, index: usize, row: Rect) -> Result<()> {
        let Some(list) = view.list else {
            return Ok(());
        };
        let (name, detail, connected) = row_text(view.snap, list, index);
        let center_y = row.top + row.height / 2.0;
        let color = if connected {
            theme::accent()
        } else {
            theme::INK
        };
        let name_width = Some(row.width - 2.0 * INSET - 120.0);
        self.label(
            name,
            (row.left + INSET, center_y),
            Ink::left(12.0, color, name_width),
        )?;
        self.label(
            &detail,
            (row.right() - INSET, center_y),
            Ink::right(11.0, theme::INK_DIM),
        )
    }

    /// The four power buttons. An armed restart or shutdown reads "Confirm" in the danger colour.
    fn power(&self, view: &View<'_>) -> Result<()> {
        for power in Power::ALL {
            let rect = power.rect();
            let is_armed = view.armed == Some(power);
            let fill = if is_armed {
                DANGER_FILL
            } else if view.hovered == Some(Hit::Power(power)) {
                theme::CARD_HOVER
            } else {
                theme::CARD
            };
            self.cx
                .rounded_rect(rect.px(self.space), BUTTON_RADIUS * self.cx.scale, fill)?;
            let center_y = rect.top + rect.height / 2.0;
            let (color, key) = if is_armed {
                (CONFIRM_TEXT, "controls.confirm")
            } else {
                (theme::INK, power.label_key())
            };
            let icon_center = (rect.left + 20.0, center_y);
            self.cx.icon(
                power.glyph(),
                self.space.centered(icon_center, (16.0, 16.0)),
                color,
            )?;
            self.label(
                &i18n::tr(key),
                (rect.left + 38.0, center_y),
                Ink::left(12.0, color, Some(rect.width - 48.0)),
            )?;
        }
        Ok(())
    }

    /// The error line under the buttons, when the last action failed.
    fn error(&self, snap: &Snapshot) -> Result<()> {
        let Some(key) = snap.error else {
            return Ok(());
        };
        self.label(
            &i18n::tr(key),
            (MARGIN, ERROR_Y),
            Ink::left(11.0, CONFIRM_TEXT, Some(CONTENT_WIDTH)),
        )
    }
}

/// The name, the detail (state or signal) and whether the row is the joined network or a connected device.
pub(crate) fn row_text(snap: &Snapshot, list: List, index: usize) -> (&str, String, bool) {
    match list {
        List::Wifi => {
            let network = &snap.networks[index];
            let connected = snap.ssid.as_deref() == Some(network.name.as_str());
            let detail = match (connected, network.signal) {
                (true, _) => i18n::tr("controls.connected"),
                (false, Some(signal)) => format!("{signal}%"),
                (false, None) => String::new(),
            };
            (network.name.as_str(), detail, connected)
        }
        List::Bluetooth => {
            let device = &snap.devices[index];
            let detail = if device.connected {
                i18n::tr("controls.connected")
            } else {
                String::new()
            };
            (device.name.as_str(), detail, device.connected)
        }
    }
}

/// The danger colour of the confirm state and the error line.
const CONFIRM_TEXT: Color = theme::DANGER;

/// The title key, the state text and whether the tile is on.
pub(crate) fn tile_text(
    tile: Tile,
    snap: &Snapshot,
    battery: &BatterySnapshot,
) -> (&'static str, String, bool) {
    let unavailable = || i18n::tr("controls.unavailable");
    match tile {
        Tile::Wifi if snap.wifi_missing => ("controls.wifi", unavailable(), false),
        Tile::Bluetooth if snap.bluetooth_missing => ("controls.bluetooth", unavailable(), false),
        Tile::Wifi => ("controls.wifi", wifi_text(snap), snap.wifi_on == Some(true)),
        Tile::Bluetooth => (
            "controls.bluetooth",
            on_off(snap.bluetooth_on),
            snap.bluetooth_on == Some(true),
        ),
        Tile::Dark => (
            "controls.darkTheme",
            on_off(snap.dark),
            snap.dark == Some(true),
        ),
        Tile::Battery => (
            "controls.battery",
            battery_text(
                battery,
                snap.battery_presence == crate::power::Presence::Absent,
            ),
            false,
        ),
    }
}

/// The on/off word of a radio or setting; unknown when it cannot be read.
fn on_off(state: Option<bool>) -> String {
    match state {
        Some(true) => i18n::tr("controls.on"),
        Some(false) => i18n::tr("controls.off"),
        None => i18n::tr("controls.unknown"),
    }
}

/// The Wi-Fi tile's text: the network name when connected, otherwise on or off.
fn wifi_text(snap: &Snapshot) -> String {
    match (snap.wifi_on, &snap.ssid) {
        (Some(true), Some(name)) => name.clone(),
        (Some(true), None) => i18n::tr("controls.on"),
        (other, _) => on_off(other),
    }
}

/// The battery tile's text: the charge with its state, the state alone when there is no battery but the
/// status is known, or unknown when the status could not be read.
fn battery_text(battery: &BatterySnapshot, absent: bool) -> String {
    let (percent, state) = battery_summary(battery);
    if battery.has_battery {
        format!("{percent} · {}", i18n::tr(state))
    } else if absent {
        i18n::tr(state)
    } else {
        // Do not claim there is no battery when the status is unknown.
        i18n::tr("controls.unknown")
    }
}

/// The Controls page's state: the feed, what is open, what is armed, and the last synced flags.
pub struct ControlsPage {
    feed: Feed,
    list: Cell<Option<List>>,
    visible: Cell<bool>,
    synced: Cell<(bool, Option<List>)>,
    seen_version: Cell<u64>,
    confirm: RefCell<Confirm<Power>>,
    hovered: Cell<Option<Hit>>,
}

impl Default for ControlsPage {
    fn default() -> Self {
        Self::new()
    }
}

impl ControlsPage {
    /// The page with its worker started. The worker idles until the page is on screen.
    #[must_use]
    pub fn new() -> Self {
        Self {
            feed: Feed::start(),
            list: Cell::new(None),
            visible: Cell::new(false),
            synced: Cell::new((false, None)),
            seen_version: Cell::new(0),
            confirm: RefCell::new(Confirm::default()),
            hovered: Cell::new(None),
        }
    }

    /// Syncs the worker with whether the page is on screen. Returns whether the page needs a repaint.
    pub fn tick(&self, visible: bool) -> bool {
        self.visible.set(visible);
        if !visible {
            self.list.set(None);
            self.confirm.borrow_mut().disarm();
        }
        let mut changed = self.apply();
        if visible {
            let version = self.feed.version();
            changed |= version != self.seen_version.replace(version);
        }
        changed | self.confirm.borrow_mut().expire(now_ms())
    }

    /// Tells the worker the page's visibility and open list when either changed.
    fn apply(&self) -> bool {
        let want = (self.visible.get(), self.list.get());
        if self.synced.get() == want {
            return false;
        }
        self.synced.set(want);
        self.feed.set_active(want.0, want.1);
        true
    }

    /// Handles a click at `(x, y)` (DIPs from the notch's top-left). Returns whether the page used it.
    pub fn press(&self, x: f32, y: f32) -> bool {
        let snap = self.feed.snapshot();
        let Some(hit) = hit_at(x, y, self.list.get(), row_count(&snap, self.list.get())) else {
            return false;
        };
        // A machine without the adapter has nothing to switch or list.
        let wifi = matches!(hit, Hit::Tile(Tile::Wifi) | Hit::ListButton(List::Wifi));
        let bluetooth = matches!(
            hit,
            Hit::Tile(Tile::Bluetooth) | Hit::ListButton(List::Bluetooth)
        );
        if (wifi && snap.wifi_missing) || (bluetooth && snap.bluetooth_missing) {
            return false;
        }
        match hit {
            Hit::Tile(Tile::Wifi) => self
                .feed
                .send(Command::WifiRadio(!snap.wifi_on.unwrap_or(false))),
            Hit::Tile(Tile::Bluetooth) => self
                .feed
                .send(Command::BluetoothRadio(!snap.bluetooth_on.unwrap_or(false))),
            Hit::Tile(Tile::Dark) => self
                .feed
                .send(Command::DarkTheme(!snap.dark.unwrap_or(false))),
            Hit::Tile(Tile::Battery) => return false,
            Hit::ListButton(list) => self.toggle_list(list),
            Hit::Row(index) => self.press_row(&snap, index),
            Hit::Power(power) => self.press_power(power, now_ms()),
        }
        true
    }

    /// Opens `list`, or closes it when it is already open.
    fn toggle_list(&self, list: List) {
        let next = if self.list.get() == Some(list) {
            None
        } else {
            Some(list)
        };
        self.list.set(next);
        self.apply();
    }

    /// Joins the Wi-Fi network in row `index`, or leaves it when it is the current one. Paired devices take no click.
    fn press_row(&self, snap: &Snapshot, index: usize) {
        if self.list.get() != Some(List::Wifi) {
            return;
        }
        let Some(network) = snap.networks.get(index) else {
            return;
        };
        if snap.ssid.as_deref() == Some(network.name.as_str()) {
            self.feed.send(Command::DisconnectWifi);
        } else {
            self.feed.send(Command::ConnectWifi(network.name.clone()));
        }
    }

    /// Runs a power button: lock and sleep at once, restart and shutdown on the second click within the window.
    fn press_power(&self, power: Power, now: f64) {
        match power {
            Power::Lock => self.feed.send(Command::Lock),
            Power::Sleep => self.feed.send(Command::Sleep),
            Power::Restart | Power::Shutdown => {
                if self.confirm.borrow_mut().press(power, now) == Press::Confirmed {
                    let command = if power == Power::Restart {
                        Command::Restart
                    } else {
                        Command::Shutdown
                    };
                    self.feed.send(command);
                }
            }
        }
    }

    /// Hover at `(x, y)`. Returns whether the hovered item changed.
    pub fn hover(&self, x: f32, y: f32) -> bool {
        let snap = self.feed.snapshot();
        let hit = hit_at(x, y, self.list.get(), row_count(&snap, self.list.get()));
        self.hovered.replace(hit) != hit
    }

    /// A press at `(x, y)` on a brightness track starts a drag that sets that monitor's brightness.
    pub fn press_drag(&self, x: f32, y: f32) -> Option<Box<dyn Drag>> {
        if self.list.get().is_some() {
            return None;
        }
        let snap = self.feed.snapshot();
        snap.displays
            .iter()
            .enumerate()
            .find_map(|(index, display)| {
                let band = display_band(index)?;
                band.contains(x, y).then(|| {
                    Box::new(BrightnessDrag {
                        feed: self.feed.clone(),
                        key: display.key.clone(),
                        track: band,
                        last: None,
                    }) as Box<dyn Drag>
                })
            })
    }

    #[cfg(windows)]
    /// Draws the page. `battery` is the current battery reading.
    ///
    /// # Errors
    /// Returns the failing Direct2D / `DirectWrite` call.
    pub(super) fn draw(
        &self,
        cx: &DrawCx<'_>,
        space: &NotchSpace,
        battery: &BatterySnapshot,
    ) -> Result<()> {
        let snap = self.feed.snapshot();
        let view = View {
            snap: &snap,
            battery,
            list: self.list.get(),
            hovered: self.hovered.get(),
            armed: self.confirm.borrow().pending(now_ms()),
        };
        Painter { cx, space }.frame(&view)
    }
}

#[cfg(test)]
mod tests {
    use super::{Hit, Power, Tile, battery_summary, fraction_percent, hit_at, row_count};
    use crate::controls::feed::{List, Snapshot};
    use crate::controls::netsh::Network;
    use vnotch_core::power::battery::BatterySnapshot;

    #[test]
    fn battery_tile_says_no_battery_only_when_windows_confirms_it() {
        use crate::power::Presence;
        let battery = BatterySnapshot::default();
        let tile = |presence| {
            let snap = Snapshot {
                battery_presence: presence,
                ..Snapshot::default()
            };
            super::tile_text(Tile::Battery, &snap, &battery).1
        };
        assert_eq!(
            tile(Presence::Absent),
            crate::i18n::tr("controls.noBattery")
        );
        // A failed read and the unknown flag (255) both map to `Unknown`.
        assert_eq!(tile(Presence::Unknown), crate::i18n::tr("controls.unknown"));
        // A battery that Windows reports but the selected source has no reading for is not "no battery" either.
        assert_eq!(tile(Presence::Present), crate::i18n::tr("controls.unknown"));
    }

    #[test]
    fn tiles_and_buttons_stay_inside_the_page() {
        let width = 600.0_f32;
        let height = super::PAGE_HEIGHT as f32;
        for tile in Tile::ALL {
            let rect = tile.rect();
            assert!(rect.left >= 0.0 && rect.right() <= width, "{tile:?}");
            assert!(rect.bottom() <= height, "{tile:?}");
        }
        for power in Power::ALL {
            let rect = power.rect();
            assert!(rect.left >= 0.0 && rect.right() <= width, "{power:?}");
            assert!(rect.bottom() <= height, "{power:?}");
        }
    }

    #[test]
    fn tiles_do_not_overlap() {
        let tiles = Tile::ALL.map(Tile::rect);
        for (i, a) in tiles.iter().enumerate() {
            for b in &tiles[i + 1..] {
                assert!(a.right() <= b.left, "tiles overlap");
            }
        }
    }

    #[test]
    fn list_button_sits_inside_its_tile() {
        for tile in [Tile::Wifi, Tile::Bluetooth] {
            let (tile_rect, button) = (tile.rect(), tile.list_button());
            assert!(button.left > tile_rect.left && button.right() < tile_rect.right());
            assert!(button.top > tile_rect.top && button.bottom() < tile_rect.bottom());
        }
    }

    #[test]
    fn hits_resolve_tiles_buttons_and_powers() {
        let wifi = Tile::Wifi.rect();
        assert_eq!(
            hit_at(wifi.left + 30.0, wifi.top + 60.0, None, 0),
            Some(Hit::Tile(Tile::Wifi))
        );
        let button = Tile::Wifi.list_button();
        assert_eq!(
            hit_at(button.left + 2.0, button.top + 2.0, None, 0),
            Some(Hit::ListButton(List::Wifi))
        );
        let restart = Power::Restart.rect();
        assert_eq!(
            hit_at(restart.left + 5.0, restart.top + 5.0, None, 0),
            Some(Hit::Power(Power::Restart))
        );
        assert_eq!(hit_at(300.0, 500.0, None, 0), None);
    }

    #[test]
    fn open_list_takes_the_strip_and_hides_power_below_it() {
        let first_row = super::row_rect(0);
        assert_eq!(
            hit_at(
                first_row.left + 10.0,
                first_row.top + 4.0,
                Some(List::Wifi),
                2
            ),
            Some(Hit::Row(0))
        );
        assert_eq!(
            hit_at(
                first_row.left + 10.0,
                first_row.top + 4.0,
                Some(List::Wifi),
                0
            ),
            None
        );
    }

    #[test]
    fn row_count_is_capped_and_follows_the_list() {
        let snap = Snapshot {
            networks: (0..9)
                .map(|i| Network {
                    name: format!("n{i}"),
                    signal: None,
                })
                .collect(),
            ..Snapshot::default()
        };
        assert_eq!(row_count(&snap, Some(List::Wifi)), 4);
        assert_eq!(row_count(&snap, Some(List::Bluetooth)), 0);
        assert_eq!(row_count(&snap, None), 0);
    }

    #[test]
    fn fraction_maps_track_offsets_to_percent() {
        assert_eq!(fraction_percent(0.0, 100.0), 0);
        assert_eq!(fraction_percent(50.0, 100.0), 50);
        assert_eq!(fraction_percent(100.0, 100.0), 100);
        assert_eq!(fraction_percent(-30.0, 100.0), 0);
        assert_eq!(fraction_percent(400.0, 100.0), 100);
        assert_eq!(fraction_percent(10.0, 0.0), 0);
    }

    #[test]
    fn battery_summary_reports_charge_and_state() {
        let mut battery = BatterySnapshot {
            percentage: 85,
            has_battery: true,
            ..BatterySnapshot::default()
        };
        assert_eq!(
            battery_summary(&battery),
            ("85%".to_owned(), "controls.onBattery")
        );
        battery.is_plugged_in = true;
        assert_eq!(battery_summary(&battery).1, "controls.pluggedIn");
        battery.is_charging = true;
        assert_eq!(battery_summary(&battery).1, "controls.charging");
        let none = BatterySnapshot::default();
        assert_eq!(battery_summary(&none).1, "controls.noBattery");
    }
}
