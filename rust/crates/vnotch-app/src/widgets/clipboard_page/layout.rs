//! Geometry of the Clipboard page in DIPs from the notch's top-left corner, measured from the C#
//! tray (`docs/reference/cs-page-secondary.png`, `ClipboardTray.xaml`), and the hit targets a frame
//! records.

use vnotch_core::clipboard::model::EntryId;

use crate::draw::Color;
use crate::theme;

/// A rectangle in shell DIPs: left, top, width, height.
pub type Rect = (f32, f32, f32, f32);

pub const PAGE_WIDTH: f32 = 620.0;
pub const PAGE_HEIGHT: f32 = 302.0;
pub const NAV_STRIP_RIGHT: f32 = 170.0;
pub const SEARCH: Rect = (296.0, SECTION_CENTER_Y - 10.0, 150.0, 20.0);
pub const SEARCH_TEXT_LEFT: f32 = 316.0;
pub const HEADER_CENTER_Y: f32 = 14.3;
pub const HEADER_HIT: f32 = 28.0;
/// Header button centres: Add label, Select all, Delete selected / Empty tray, Settings.
pub const ADD_LABEL_X: f32 = PAGE_WIDTH - 129.0;
pub const SELECT_ALL_X: f32 = PAGE_WIDTH - 97.0;
pub const DELETE_X: f32 = PAGE_WIDTH - 65.0;
pub const SETTINGS_X: f32 = PAGE_WIDTH - 25.6;
pub const CHIP_TOP: f32 = 74.0;
pub const CHIP_HEIGHT: f32 = 24.0;
pub const CHIP_LEFT: f32 = 20.0;
pub const CHIP_GAP: f32 = 6.0;
pub const CHIP_PAD: f32 = 11.0;
pub const CHIP_ICON: f32 = 12.0;
pub const CHIP_TEXT: f32 = 12.0;
pub const CHIP_ROW: Rect = (0.0, CHIP_TOP, PAGE_WIDTH, CHIP_HEIGHT);
/// Centre of the section row: gold title, item count and CLEAR.
pub const SECTION_CENTER_Y: f32 = 58.0;
pub const ZONE: Rect = (0.0, 90.0, PAGE_WIDTH, 168.0);
pub const CARD_LEFT: f32 = 20.0;
pub const CARD_TOP: f32 = 100.0;
pub const CARD_WIDTH: f32 = 136.0;
pub const CARD_HEIGHT: f32 = 144.0;
pub const CARD_GAP: f32 = 14.0;
pub const CARD_STEP: f32 = CARD_WIDTH + CARD_GAP;
pub const CARD_RADIUS: f32 = theme::RADIUS_TILE;
/// A tile's icon or thumbnail well: its size, corner radius and offset from the tile top.
pub const STAGE_SIZE: f32 = 88.0;
pub const STAGE_RADIUS: f32 = 14.0;
pub const STAGE_TOP: f32 = 8.0;
/// Name and subtitle centres, measured from the tile top.
pub const LABEL_Y: f32 = 110.0;
pub const SUBTITLE_Y: f32 = 128.0;
/// Card action buttons (pin, more): 20 DIPs each inside a 7-DIP inset pill (`CardActions`).
pub const ACTION_SIZE: f32 = 20.0;
/// Wheel distance per notch: cards scroll `Delta * 1.25`, chips `Delta` (`Cards_Wheel`,
/// `Category_Wheel`).
pub const CARD_WHEEL: f32 = 150.0;
pub const CHIP_WHEEL: f32 = 120.0;
/// Movement that turns a press into a drag (`SystemParameters.MinimumHorizontalDragDistance`).
pub const DRAG_THRESHOLD: f32 = 4.0;

pub const DESTRUCTIVE: Color = theme::DANGER;
pub const CARD_FILL_HOVER: Color = theme::CARD_HOVER;
pub const CARD_EDGE: Color = theme::HAIRLINE;
pub fn selected_edge() -> Color {
    theme::accent()
}
pub const MUTED: Color = theme::INK_DIM;
pub const SECONDARY: Color = theme::INK_DIM;
pub const FAINT: Color = theme::INK_FAINT;
pub const HEADER_INK: Color = theme::INK_DIM;
pub const BODY_INK: Color = theme::INK;
pub const GOLD: Color = theme::GOLD;
pub const CYAN: Color = Color(0x5C, 0xD6, 0xFF, 255);
pub const GREEN: Color = Color(0x6B, 0xE0, 0x8C, 255);
pub const HOVER_FILL: Color = theme::TAB_ACTIVE;
pub const DROP_EDGE: Color = Color(255, 255, 255, 0x75);
pub const OVERLAY_FILL: Color = theme::CARD_HOVER;
pub fn accent() -> Color {
    theme::accent()
}
pub fn accent_subtle() -> Color {
    let c = theme::accent();
    Color(c.0, c.1, c.2, 0x1E)
}
pub const BUTTON_FILL: Color = theme::FIELD;
pub const BUTTON_EDGE: Color = theme::HAIRLINE;
pub const BUTTON_INK: Color = theme::INK;

/// A command of the card menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuAction {
    Copy,
    PlainPaste,
    Pin,
    Details,
    Qr,
    Reveal,
    Groups,
    Personal,
    Archive,
    Delete,
    /// Sends the entry to the LocalSend device with this `Phone::id`.
    SendToPhone(u64),
}

/// A button of a dialog or panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    ConfirmCancel,
    ConfirmYes,
    LabelField,
    LabelCancel,
    LabelSave,
    DetailReveal,
    DetailCopy,
    DetailClose,
    Approve,
    Skip,
    PinBox,
    Unlock,
    PinBack,
    ForgotPin,
    ResetBox,
    ResetConfirm,
}

/// Something on the page a press, hover or wheel can act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    Search,
    ClearSearch,
    AddLabel,
    SelectAll,
    DeleteSelected,
    EmptyTray,
    Settings,
    Chip(usize),
    Card(EntryId),
    Pin(EntryId),
    More(EntryId),
    Menu(MenuAction),
    Group(usize),
    Button(Button),
    /// The dim backdrop of a modal dialog; a press there cancels it.
    Backdrop,
    /// A panel surface that takes presses without acting.
    Panel,
}

/// A drawn hit region.
#[derive(Debug, Clone, Copy)]
pub struct Region {
    pub rect: Rect,
    pub hit: Hit,
}

/// Whether `(x, y)` lies inside `rect`.
pub fn inside(rect: Rect, x: f32, y: f32) -> bool {
    x >= rect.0 && x < rect.0 + rect.2 && y >= rect.1 && y < rect.1 + rect.3
}

/// A square of `size` centred on `center`.
pub fn square(center: (f32, f32), size: f32) -> Rect {
    (center.0 - size / 2.0, center.1 - size / 2.0, size, size)
}

/// Left edge of card `index` with the strip scrolled by `offset`.
pub fn card_left(index: usize, offset: f32) -> f32 {
    CARD_LEFT + index as f32 * CARD_STEP - offset
}

/// Width of the card strip's content for `count` tiles plus the drop tile after them.
pub fn strip_width(count: usize) -> f32 {
    CARD_LEFT * 2.0 + (count + 1) as f32 * CARD_STEP - CARD_GAP
}

/// The icon or thumbnail well at the top of the tile `tile`.
pub fn stage(tile: Rect) -> Rect {
    (
        tile.0 + (tile.2 - STAGE_SIZE) / 2.0,
        tile.1 + STAGE_TOP,
        STAGE_SIZE,
        STAGE_SIZE,
    )
}
