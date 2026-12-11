//! The card menu (`PopulateCardMenu`): a standalone popup window for one entry or a selection.

use std::cell::RefCell;
use std::rc::Rc;

use vnotch_core::clipboard::model::{ClipboardEntry, ClipboardKind, EntryId};
#[cfg(windows)]
use windows::core::Result;
#[cfg(windows)]
use windows_sys::Win32::Foundation::HWND;

#[cfg(windows)]
use super::super::shell::NotchSpace;
use super::State;
#[cfg(windows)]
use super::actions::MENU_WIDTH;
#[cfg(windows)]
use super::canvas::{Canvas, Edge};
use super::layout::{MenuAction, Region};
#[cfg(windows)]
use super::layout::{CARD_EDGE, CARD_FILL_HOVER, DESTRUCTIVE, HOVER_FILL, Hit, Rect, inside};
#[cfg(windows)]
use super::panels::text;
#[cfg(windows)]
use crate::draw::{Anchor, Color};
#[cfg(windows)]
use crate::draw::DrawCx;
use crate::i18n;
#[cfg(windows)]
use crate::log;
use crate::qr_encode;
use crate::tray_icon_data as glyph;
#[cfg(windows)]
use crate::window_kit::popup::{Event, Handler, Host, MouseKind, Placement, Popup, SizeDip, Spec};

/// Height of a command row with its 1 DIP margins (`MinHeight="32"`).
const ROW_HEIGHT: f32 = 34.0;
/// Height of a separator with its margins.
const SEPARATOR_HEIGHT: f32 = 11.0;
/// Padding of the menu surface.
const PAD: f32 = 5.0;
/// Corner radius of the popup menu surface.
#[cfg(windows)]
const RADIUS: f32 = 18.0;
#[cfg(windows)]
/// Placeholder placement: the menu is always shown at an anchor, which overrides it.
const ANCHORED: Placement = Placement {
    min_top: 0.0,
    top_fraction: 0.0,
};

/// One row of the menu.
pub(super) enum Row {
    Separator,
    Item(MenuAction, String, &'static str),
}

fn item(action: MenuAction, key: &str, symbol: &'static str) -> Row {
    Row::Item(action, i18n::tr(key), symbol)
}

/// The rows of the menu for `ids` (`PopulateCardMenu`).
pub(super) fn build_rows(st: &State, ids: &[EntryId]) -> Vec<Row> {
    let entry = match ids {
        [id] => st.card(*id).map(|card| &card.entry),
        _ => None,
    };
    let Some(entry) = entry else {
        return vec![
            item(MenuAction::Copy, "clipboard.copy", glyph::COPY),
            item(MenuAction::Pin, "clipboard.pin", glyph::PIN),
            Row::Separator,
            item(MenuAction::Archive, "clipboard.archive", glyph::ARCHIVE),
            Row::Separator,
            item(MenuAction::Delete, "clipboard.delete", glyph::DELETE),
        ];
    };
    single_rows(st, entry)
}

fn pick<'a>(flag: bool, yes: &'a str, no: &'a str) -> &'a str {
    if flag { yes } else { no }
}

fn single_rows(st: &State, entry: &ClipboardEntry) -> Vec<Row> {
    let mut rows = vec![
        item(MenuAction::Copy, "clipboard.copy", glyph::COPY),
        item(
            MenuAction::Pin,
            pick(entry.is_pinned, "clipboard.unpin", "clipboard.pin"),
            glyph::PIN,
        ),
        item(MenuAction::Details, "clipboard.details", glyph::INFO),
    ];
    if offers_plain_paste(entry) {
        rows.insert(
            1,
            item(MenuAction::PlainPaste, "clipboard.pastePlain", glyph::TEXT),
        );
    }
    if entry.is_sensitive {
        let key = pick(
            st.revealed.contains_key(&entry.id),
            "clipboard.hidePassword",
            "clipboard.revealPassword",
        );
        rows.push(item(MenuAction::Reveal, key, glyph::LOCK));
    }
    if offers_qr(entry) {
        rows.push(item(MenuAction::Qr, "clipboard.showQr", glyph::IMAGES));
    }
    push_send_rows(st, entry, &mut rows);
    rows.extend(management_rows(entry));
    rows
}

/// One "Send to <device>" row per LocalSend device, after a separator; the management rows open with the closing one.
fn push_send_rows(st: &State, entry: &ClipboardEntry, rows: &mut Vec<Row>) {
    if !offers_send(entry) || st.send.phones.is_empty() {
        return;
    }
    rows.push(Row::Separator);
    for phone in &st.send.phones {
        let label = i18n::tr("clipboard.sendTo").replace("{0}", &phone.alias);
        rows.push(Row::Item(
            MenuAction::SendToPhone(phone.id),
            label,
            glyph::PHONE,
        ));
    }
}

/// Whether the entry may leave over the network: Private entries and passwords never do.
const fn offers_send(entry: &ClipboardEntry) -> bool {
    !entry.is_personal && !entry.is_sensitive
}

/// Whether the entry holds text a plain-text paste can place: anything but an image or files.
fn offers_plain_paste(entry: &ClipboardEntry) -> bool {
    !matches!(entry.kind, ClipboardKind::Image | ClipboardKind::File) && entry.file_count == 0
}

/// Whether the entry gets "Show QR code": public text that fits one QR code.
fn offers_qr(entry: &ClipboardEntry) -> bool {
    offers_plain_paste(entry)
        && !entry.is_sensitive
        && usize::try_from(entry.byte_size).is_ok_and(|bytes| bytes <= qr_encode::MAX_BYTES)
}

fn management_rows(entry: &ClipboardEntry) -> [Row; 6] {
    [
        Row::Separator,
        item(MenuAction::Groups, "clipboard.groups", glyph::SHOPPING),
        item(
            MenuAction::Personal,
            pick(
                entry.is_personal,
                "clipboard.moveOut",
                "clipboard.movePersonal",
            ),
            glyph::PERSONAL,
        ),
        item(
            MenuAction::Archive,
            pick(
                entry.is_archived,
                "clipboard.unarchive",
                "clipboard.archive",
            ),
            glyph::ARCHIVE,
        ),
        Row::Separator,
        item(MenuAction::Delete, "clipboard.delete", glyph::DELETE),
    ]
}

#[cfg(windows)]
fn measure_height(rows: &[Row]) -> f32 {
    let separators = rows.iter().filter(|r| matches!(r, Row::Separator)).count() as f32;
    let items = rows.len() as f32 - separators;
    2.0 * PAD + separators * SEPARATOR_HEIGHT + items * ROW_HEIGHT
}

/// Standalone Win32 popup hosting the clipboard card context menu.
pub(super) struct MenuPopup {
    #[cfg(windows)]
    popup: Option<Popup>,
    model: Rc<RefCell<MenuModel>>,
}

impl MenuPopup {
    pub(super) fn new() -> Self {
        Self {
            #[cfg(windows)]
            popup: None,
            model: Rc::new(RefCell::new(MenuModel::default())),
        }
    }

    #[cfg(windows)]
    pub(super) fn open(&mut self, screen_dip: (f32, f32), ids: Vec<EntryId>, rows: Vec<Row>) {
        let size: SizeDip = (MENU_WIDTH, measure_height(&rows));
        {
            let mut m = self.model.borrow_mut();
            m.ids = ids;
            m.rows = rows;
            m.hover = None;
            m.pending = None;
            m.regions.borrow_mut().clear();
        }
        if self.popup.is_none() {
            let spec = Spec {
                size,
                corner_radius: RADIUS,
                placement: ANCHORED,
            };
            match Popup::create(spec, &self.model) {
                Ok(popup) => self.popup = Some(popup),
                Err(e) => {
                    log::error("CLIPBOARD", &format!("menu popup create failed: {e}"));
                    return;
                }
            }
        }
        if let Some(popup) = &self.popup {
            popup.show_at(screen_dip, size);
        }
    }

    pub(super) fn close(&self) {
        #[cfg(windows)]
        if let Some(popup) = &self.popup {
            popup.hide();
        }
        let mut m = self.model.borrow_mut();
        m.ids.clear();
        m.hover = None;
    }

    #[cfg(windows)]
    pub(super) fn is_open(&self) -> bool {
        self.popup.as_ref().is_some_and(Popup::is_visible)
    }

    /// No native menu exists off Windows: the Slint notch draws its own from `slint_open_menu`.
    #[cfg(not(windows))]
    pub(super) fn is_open(&self) -> bool {
        false
    }

    pub(super) fn contains(&self, id: EntryId) -> bool {
        self.is_open() && self.model.borrow().ids.contains(&id)
    }

    pub(super) fn take_action(&self) -> Option<(MenuAction, Vec<EntryId>)> {
        self.model.borrow_mut().pending.take()
    }
}

#[derive(Default)]
struct MenuModel {
    ids: Vec<EntryId>,
    rows: Vec<Row>,
    hover: Option<MenuAction>,
    regions: RefCell<Vec<Region>>,
    pending: Option<(MenuAction, Vec<EntryId>)>,
}

impl MenuModel {
    #[cfg(windows)]
    fn hit_at(&self, x: f32, y: f32) -> Option<MenuAction> {
        self.regions
            .borrow()
            .iter()
            .rev()
            .find(|r| inside(r.rect, x, y))
            .and_then(|r| match r.hit {
                Hit::Menu(action) => Some(action),
                _ => None,
            })
    }
}

#[cfg(windows)]
impl Handler for MenuModel {
    #[cfg(windows)]
    fn attach(&mut self, _hwnd: HWND) -> std::result::Result<(), String> {
        Ok(())
    }

    #[cfg(windows)]
    fn paint(&mut self, cx: &DrawCx<'_>, size: SizeDip, _host: Host) -> Result<()> {
        let space = NotchSpace::for_popup(cx.scale, size.0, size.1);
        self.regions.borrow_mut().clear();
        let c = Canvas {
            cx,
            space: &space,
            regions: &self.regions,
        };
        let surface = (0.0, 0.0, size.0, size.1);
        c.fill(surface, RADIUS, CARD_FILL_HOVER)?;
        c.outline(
            surface,
            RADIUS,
            Edge {
                width: 1.0,
                color: CARD_EDGE,
            },
        )?;
        draw_rows(&c, &self.rows, self.hover)
    }

    fn event(&mut self, host: Host, event: Event) {
        const VK_ESCAPE: u16 = 0x1B;
        match event {
            Event::Mouse { kind, x, y, .. } => self.on_mouse(host, kind, (x, y)),
            Event::Focus(false) | Event::Key { key: VK_ESCAPE, .. } => {
                self.hover = None;
                host.hide();
            }
            _ => {}
        }
    }
}

impl MenuModel {
    #[cfg(windows)]
    fn on_mouse(&mut self, host: Host, kind: MouseKind, (x, y): (f32, f32)) {
        let hit = self.hit_at(x, y);
        match kind {
            MouseKind::Drag | MouseKind::Up | MouseKind::Move => self.hover = hit,
            MouseKind::Down => {
                if let Some(action) = hit {
                    self.pending = Some((action, std::mem::take(&mut self.ids)));
                    self.hover = None;
                    host.hide();
                }
            }
        }
    }
}

#[cfg(windows)]
fn draw_rows(c: &Canvas<'_, '_>, rows: &[Row], hover: Option<MenuAction>) -> Result<()> {
    let mut y = PAD;
    for row in rows {
        match row {
            Row::Separator => {
                c.fill(
                    (PAD + 9.0, y + 5.0, MENU_WIDTH - 2.0 * PAD - 18.0, 1.0),
                    0.0,
                    Color(255, 255, 255, 0x12),
                )?;
                y += SEPARATOR_HEIGHT;
            }
            Row::Item(action, label, symbol) => {
                let rect = (PAD, y, MENU_WIDTH - 2.0 * PAD, ROW_HEIGHT);
                draw_item(c, hover == Some(*action), (*action, label, symbol), rect)?;
                y += ROW_HEIGHT;
            }
        }
    }
    Ok(())
}

#[cfg(windows)]
fn draw_item(
    c: &Canvas<'_, '_>,
    hovered: bool,
    (action, label, symbol): (MenuAction, &str, &str),
    rect: Rect,
) -> Result<()> {
    let row = (rect.0, rect.1 + 1.0, rect.2, rect.3 - 2.0);
    if hovered {
        c.fill(row, 8.0, HOVER_FILL)?;
    }
    let ink = match (action, hovered) {
        (MenuAction::Delete, _) => DESTRUCTIVE,
        (_, true) => Color::WHITE,
        (_, false) => Color(255, 255, 255, 0xB8),
    };
    let middle = row.1 + row.3 / 2.0;
    c.glyph(symbol, (rect.0 + 18.0, middle), 14.0, ink)?;
    text(c, (label, 13.0, ink), (rect.0 + 36.0, middle), Anchor::Left)?;
    c.region(rect, Hit::Menu(action));
    Ok(())
}

#[cfg(test)]
mod tests {
    use vnotch_core::clipboard::model::{ClipboardEntry, ClipboardKind};

    use super::{offers_plain_paste, offers_qr};

    fn text_entry() -> ClipboardEntry {
        ClipboardEntry {
            kind: ClipboardKind::Text,
            byte_size: 12,
            ..ClipboardEntry::default()
        }
    }

    #[test]
    fn qr_is_offered_for_small_public_text_only() {
        assert!(offers_qr(&text_entry()));
        let sensitive = ClipboardEntry {
            is_sensitive: true,
            ..text_entry()
        };
        assert!(
            !offers_qr(&sensitive),
            "sensitive text never gets a QR code"
        );
        let oversize = ClipboardEntry {
            byte_size: 1 << 20,
            ..text_entry()
        };
        assert!(!offers_qr(&oversize), "text past one QR code is hidden");
        let image = ClipboardEntry {
            kind: ClipboardKind::Image,
            ..text_entry()
        };
        assert!(!offers_qr(&image), "images have no text to encode");
    }

    #[test]
    fn plain_paste_is_offered_for_text_not_images_or_files() {
        assert!(offers_plain_paste(&text_entry()));
        let file = ClipboardEntry {
            kind: ClipboardKind::File,
            ..text_entry()
        };
        assert!(!offers_plain_paste(&file));
        let with_files = ClipboardEntry {
            file_count: 1,
            ..text_entry()
        };
        assert!(!offers_plain_paste(&with_files));
    }
}
