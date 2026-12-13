//! The rows of the card menu (`PopulateCardMenu`) for one entry or a selection.

use vnotch_core::clipboard::model::{ClipboardEntry, ClipboardKind, EntryId};

use super::State;
use super::layout::MenuAction;
use crate::i18n;
use crate::qr_encode;
use crate::tray_icon_data as glyph;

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
