//! Geometry of the Clipboard page in DIPs from the notch's top-left corner, measured from the C#
//! tray (`docs/reference/cs-page-secondary.png`, `ClipboardTray.xaml`), and the hit targets a frame
//! records.

use vnotch_core::clipboard::model::EntryId;

use crate::draw::Color;
use crate::theme;

/// A rectangle in shell DIPs: left, top, width, height.
pub type Rect = (f32, f32, f32, f32);

pub const PAGE_WIDTH: f32 = 620.0;
pub const CHIP_TOP: f32 = 74.0;
pub const CHIP_HEIGHT: f32 = 24.0;
pub const CHIP_LEFT: f32 = 20.0;
pub const CHIP_ROW: Rect = (0.0, CHIP_TOP, PAGE_WIDTH, CHIP_HEIGHT);
pub const ZONE: Rect = (0.0, 90.0, PAGE_WIDTH, 168.0);
pub const CARD_LEFT: f32 = 20.0;
pub const CARD_WIDTH: f32 = 136.0;
pub const CARD_GAP: f32 = 14.0;
pub const CARD_STEP: f32 = CARD_WIDTH + CARD_GAP;
/// A tile's icon or thumbnail well: its size, corner radius and offset from the tile top.
pub const STAGE_SIZE: f32 = 88.0;
pub const STAGE_RADIUS: f32 = 14.0;
/// Wheel distance per notch: cards scroll `Delta * 1.25`, chips `Delta` (`Cards_Wheel`,
/// `Category_Wheel`).
pub const CARD_WHEEL: f32 = 150.0;
pub const CHIP_WHEEL: f32 = 120.0;

pub fn gold() -> Color {
    theme::warn()
}
pub const CYAN: Color = Color(0x5C, 0xD6, 0xFF, 255);
pub const GREEN: Color = Color(0x6B, 0xE0, 0x8C, 255);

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

/// Left edge of card `index` with the strip scrolled by `offset`.
pub fn card_left(index: usize, offset: f32) -> f32 {
    CARD_LEFT + index as f32 * CARD_STEP - offset
}

/// Width of the card strip's content for `count` tiles plus the drop tile after them.
pub fn strip_width(count: usize) -> f32 {
    CARD_LEFT * 2.0 + (count + 1) as f32 * CARD_STEP - CARD_GAP
}
