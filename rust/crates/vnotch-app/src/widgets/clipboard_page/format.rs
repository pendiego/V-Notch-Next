//! Plain values the Slint Clipboard page reads from the history: tile names and colours, ages and the approval text.

use vnotch_core::clipboard::model::{ClipboardCapture, ClipboardKind, ClipboardSearchCard};
use vnotch_core::clipboard::sensitive::MASK;

use super::State;
use super::layout::{CYAN, GREEN, gold};
use crate::clipboard_feed::naming;
use crate::draw::Color;
use crate::i18n;
use crate::tray_icon_data as glyph;

/// The tile's name: a file or image title, the first line of other text, masked while sensitive.
pub(super) fn label_text<'a>(st: &'a State, card: &'a ClipboardSearchCard) -> &'a str {
    let entry = &card.entry;
    let text: &str = if entry.is_sensitive {
        st.revealed.get(&entry.id).map_or(MASK, String::as_str)
    } else if matches!(entry.kind, ClipboardKind::File | ClipboardKind::Image) {
        &entry.title
    } else {
        &entry.preview
    };
    text.lines().next().unwrap_or_default()
}

/// The colour of a file type's badge: images cyan, PDFs red, archives and the rest gold.
pub(super) fn ext_color(ext: &str) -> Color {
    match ext.to_ascii_lowercase().as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" => Color(0x2F, 0xB6, 0xD0, 255),
        "pdf" => Color(0xFF, 0x5F, 0x57, 255),
        "doc" | "docx" | "txt" | "md" => Color(0x5B, 0x8D, 0xFF, 255),
        "xls" | "xlsx" | "csv" => GREEN,
        _ => gold(),
    }
}

/// The colour of a kind's glow and symbol.
pub(super) fn kind_color(kind: ClipboardKind) -> Color {
    match kind {
        ClipboardKind::Link => CYAN,
        ClipboardKind::Code => GREEN,
        ClipboardKind::File => gold(),
        ClipboardKind::Image | ClipboardKind::Text | ClipboardKind::Color => {
            Color(255, 255, 255, 0xD0)
        }
    }
}

/// The card's age in words: `0` just now, `1` minutes, `2` hours, `3` days.
pub(super) fn age_label(bucket: i32, value: i32) -> String {
    let key = match bucket {
        1 => "clipboard.minutesAgo",
        2 => "clipboard.hoursAgo",
        3 => "clipboard.daysAgo",
        _ => return i18n::tr("clipboard.justNow"),
    };
    i18n::tr(key).replace("{0}", &value.to_string())
}

pub(super) fn kind_glyph(kind: ClipboardKind) -> &'static str {
    match kind {
        ClipboardKind::Image => glyph::IMAGES,
        ClipboardKind::File => glyph::FILES,
        ClipboardKind::Link => glyph::LINKS,
        ClipboardKind::Color => glyph::COLORS,
        ClipboardKind::Code => glyph::CODE,
        ClipboardKind::Text => glyph::TEXT,
    }
}

/// A colour from packed `0xAARRGGBB`.
pub(super) fn argb(value: u32) -> Color {
    Color(
        ((value >> 16) & 0xFF) as u8,
        ((value >> 8) & 0xFF) as u8,
        (value & 0xFF) as u8,
        ((value >> 24) & 0xFF) as u8,
    )
}

/// The text of the approval prompt for a capture of `size` bytes.
pub(super) fn approval_text(capture: &ClipboardCapture, size: i64) -> String {
    i18n::tr("clipboard.largeFile")
        .replace("{0:N1}", &naming::megabytes(size))
        .replace("{1}", &naming::approval_names(&capture.file_paths))
}
