//! Pushes the Clipboard page's [`View`] into `ClipboardBridge`: only the parts that changed since the last push, so an
//! idle page leaves Slint alone.

use std::collections::HashMap;

use slint::{
    Color, Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, VecModel,
};

use super::layout::{bgra_to_rgba, focus_index, group_cells};
use crate::clipboard_bitmaps::Bgra;
use crate::i18n;
use crate::slint_ui::generated::{
    ClipCard, ClipChip, ClipDot, ClipGroup, ClipIcons, ClipMenuRow, ClipText, ClipboardBridge,
};
use crate::tray_icon_data as glyph;
use crate::widgets::clipboard_page::slint_api::{
    CardView, DialogView, LockView, MenuRow, PanelView, View,
};
use vnotch_core::clipboard::model::{ClipboardKind, EntryId};

use super::motion::{Frame, Motion};
use crate::easing::now_ms;

/// Left of the strip's cards, their step, and the stage inside a card (the card's top is 10): the dust is positioned in
/// the strip's own coordinates.
const CARD_LEFT: f32 = 20.0;
const CARD_STEP: f32 = 150.0;
const STAGE_LEFT: f32 = 24.0;
const STAGE_TOP: f32 = 6.0;
const CARD_Y: f32 = 10.0;

/// What a push needs besides the view.
pub(super) struct Ctx<'a> {
    /// The images of the view's cards, in step with `view.cards`.
    pub images: &'a [Option<Image>],
    /// The entries the open card menu acts on.
    pub menu_ids: &'a [EntryId],
    /// A thumbnail arrived since the last push.
    pub thumbs_changed: bool,
}

/// A symbol's path data for a Slint `Path`: the even-odd marker is dropped (the Path is filled even-odd).
pub(super) fn path(data: &str) -> SharedString {
    data.strip_prefix("F0 ")
        .or_else(|| data.strip_prefix("F1 "))
        .unwrap_or(data)
        .into()
}

fn color(rgba: [u8; 4]) -> Color {
    Color::from_argb_u8(rgba[3], rgba[0], rgba[1], rgba[2])
}

/// A Slint image from premultiplied BGRA pixels.
pub(super) fn image(bgra: &Bgra) -> Image {
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(bgra.width.max(1), bgra.height.max(1));
    let rgba = bgra_to_rgba(&bgra.pixels);
    let out = buffer.make_mut_bytes();
    let n = out.len().min(rgba.len());
    out[..n].copy_from_slice(&rgba[..n]);
    Image::from_rgba8_premultiplied(buffer)
}

/// The translated labels and the symbols, which do not change while the page is shown.
pub(super) fn push_static(b: &ClipboardBridge<'_>) {
    b.set_icons(ClipIcons {
        add: path(glyph::ADD),
        select_all: path(glyph::SELECT_ALL),
        delete: path(glyph::DELETE),
        search: path(glyph::SEARCH),
        pin: path(glyph::PIN),
        more: path(glyph::MORE),
        lock: path(glyph::LOCK),
        arrow: path(glyph::ARROW),
        images: path(glyph::IMAGES),
    });
    let t = |key: &str| SharedString::from(i18n::tr(key));
    b.set_t(ClipText {
        search: t("clipboard.search"),
        section_title: t("clipboard.sectionTitle"),
        clear: t("clipboard.clear"),
        empty: t("clipboard.empty"),
        drop_tile: t("clipboard.dropTile"),
        copied: t("clipboard.copied"),
        forgot_pin: t("clipboard.forgotPin"),
        pin_back: t("clipboard.pinBack"),
        add_label: t("clipboard.addLabel"),
        label_hint: t("clipboard.labelHint"),
        label_name: t("clipboard.labelName"),
        create_label: t("clipboard.createLabel"),
        cancel: t("clipboard.cancel"),
        close: t("clipboard.close"),
        copy: t("clipboard.copy"),
        save_copy: t("clipboard.saveCopy"),
        skip: t("clipboard.skip"),
        reset_title: t("clipboard.resetTitle"),
        type_delete: t("clipboard.typeDelete"),
        reset: t("clipboard.reset"),
    });
    b.set_dash_path(super::dash::drop_tile().into());
}

fn card(view: &CardView, image: Option<&Image>, menu_open: bool) -> ClipCard {
    let (kind, symbol) = match view.kind {
        _ if view.locked => (6, ""),
        ClipboardKind::Image => (1, ""),
        ClipboardKind::File => (2, ""),
        ClipboardKind::Color => (3, ""),
        ClipboardKind::Code => (4, ""),
        ClipboardKind::Link => (5, view.icon),
        ClipboardKind::Text => (0, ""),
    };
    ClipCard {
        kind,
        icon: path(symbol),
        badge: i18n::tr(view.badge).into(),
        excerpt: view.excerpt.as_str().into(),
        tint: color(view.tint),
        thumb: image.cloned().unwrap_or_default(),
        has_thumb: image.is_some(),
        ext: view.ext.as_str().into(),
        label: view.label.as_str().into(),
        subtitle: view.subtitle.as_str().into(),
        selected: view.selected,
        pinned: view.pinned,
        copied: view.copied,
        menu_open,
        fade: view.fade,
        pos: 0,
        dx: 0.0,
        dy: 0.0,
        scale: 1.0,
        alpha: 1.0,
        leaving: false,
    }
}

fn model<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}

/// What the strip's card motion keeps between pushes: the plan, the cards that may still leave, and whether it needs
/// another frame.
#[derive(Default)]
pub(super) struct Strip {
    motion: Motion,
    known: HashMap<EntryId, ClipCard>,
    pub(super) active: bool,
}

impl Strip {
    /// Applies the motion at `now` to `cards` (the view's cards, at rest) and appends the cards that are leaving.
    fn animate(&mut self, now: f64, view: &View, cards: &mut Vec<ClipCard>) {
        let ids: Vec<EntryId> = view.cards.iter().map(|c| c.id).collect();
        for (id, c) in ids.iter().zip(cards.iter()) {
            self.known.insert(*id, c.clone());
        }
        let step = self.motion.step(now, &ids, view.first, view.card_count);
        for (c, f) in cards.iter_mut().zip(&step.frames) {
            set_frame(c, f);
        }
        for l in &step.leaving {
            if let Some(mut c) = self.known.get(&l.id).cloned() {
                c.pos = i32::try_from(l.pos).unwrap_or(0);
                c.leaving = true;
                set_frame(&mut c, &l.frame);
                cards.push(c);
            }
        }
        self.known
            .retain(|id, _| ids.contains(id) || step.leaving.iter().any(|l| l.id == *id));
        self.active = step.active;
    }
}

fn set_frame(c: &mut ClipCard, f: &Frame) {
    c.dx = f.dx;
    c.dy = f.dy;
    c.scale = f.scale;
    c.alpha = f.alpha;
}

/// Makes the bridge list `cards`, keeping the rows (and the cards drawn from them) that are already there: a new
/// model would rebuild every card and restart their entrances.
fn set_cards(b: &ClipboardBridge<'_>, cards: Vec<ClipCard>) {
    let current = b.get_cards();
    let Some(rows) = current.as_any().downcast_ref::<VecModel<ClipCard>>() else {
        b.set_cards(model(cards));
        return;
    };
    let len = cards.len();
    for (i, card) in cards.into_iter().enumerate() {
        if i < rows.row_count() {
            if rows.row_data(i).as_ref() != Some(&card) {
                rows.set_row_data(i, card);
            }
        } else {
            rows.push(card);
        }
    }
    while rows.row_count() > len {
        rows.remove(rows.row_count() - 1);
    }
}

/// The dust of the hidden sensitive cards, in the strip's own coordinates.
fn dust(view: &View) -> Vec<ClipDot> {
    view.dust
        .iter()
        .map(|(index, dot)| ClipDot {
            x: CARD_LEFT + *index as f32 * CARD_STEP - view.card_scroll + STAGE_LEFT + dot.x,
            y: CARD_Y + STAGE_TOP + dot.y,
            r: dot.r,
            color: color(dot.rgba),
        })
        .collect()
}

fn push_lock(b: &ClipboardBridge<'_>, lock: Option<&LockView>) {
    b.set_locked(lock.is_some());
    if let Some(lock) = lock {
        b.set_has_passcode(lock.forgot);
        b.set_pin_back(lock.back);
        b.set_pin_count(i32::try_from(lock.pin_chars).unwrap_or(6));
        b.set_pin_busy(lock.busy);
        b.set_lock_title(lock.title.as_str().into());
        b.set_lock_hint(lock.hint.as_str().into());
    }
}

fn push_dialog(b: &ClipboardBridge<'_>, dialog: &DialogView) {
    match dialog {
        DialogView::None => b.set_dialog(0),
        DialogView::Delete { text, confirm } => {
            b.set_delete_text(text.as_str().into());
            b.set_delete_confirm(confirm.as_str().into());
            b.set_dialog(1);
        }
        DialogView::Label { error, busy } => {
            b.set_label_error(error.as_deref().unwrap_or_default().into());
            b.set_label_busy(*busy);
            b.set_dialog(2);
        }
    }
}

/// Pushes what differs between `view` and the `last` push (everything when there is none).
#[allow(clippy::too_many_lines, reason = "one arm per panel")]
fn push_panel(b: &ClipboardBridge<'_>, panel: &PanelView) {
    match panel {
        PanelView::None => b.set_panel(0),
        PanelView::Details {
            text,
            has_image,
            reveal,
            scroll,
            ..
        } => {
            b.set_details_text(text.as_str().into());
            b.set_has_details_image(*has_image);
            b.set_details_reveal(reveal.as_deref().unwrap_or_default().into());
            b.set_details_scroll(*scroll);
            b.set_panel(1);
        }
        PanelView::Groups(items) => {
            let chars: Vec<usize> = items.iter().map(|(name, _)| name.chars().count()).collect();
            let cells = group_cells(&chars)
                .into_iter()
                .map(|cell| ClipGroup {
                    label: items[cell.index].0.as_str().into(),
                    checked: items[cell.index].1,
                    index: i32::try_from(cell.index).unwrap_or(0),
                    x: cell.x,
                    y: cell.y,
                    width: cell.width,
                })
                .collect();
            b.set_groups(model(cells));
            b.set_panel(2);
        }
        PanelView::Reset { ready, busy } => {
            b.set_reset_ready(*ready);
            b.set_reset_busy(*busy);
            b.set_panel(3);
        }
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "one guarded push per part of the view"
)]
pub(super) fn push_view(
    b: &ClipboardBridge<'_>,
    view: &View,
    last: Option<&View>,
    cx: &Ctx<'_>,
    strip: &mut Strip,
) -> bool {
    if last.is_none() {
        strip.motion.reset();
        strip.known.clear();
        strip.active = false;
    }
    let same = |f: fn(&View) -> bool| last.is_some_and(|l| f(l) == f(view));
    if last.is_none_or(|l| l.focus != view.focus) {
        b.set_focus(focus_index(view.focus));
    }
    if last.is_none_or(|l| l.chips != view.chips) {
        b.set_chips(model(
            view.chips
                .iter()
                .map(|c| ClipChip {
                    label: c.label.as_str().into(),
                    icon: path(c.icon),
                    count: c.count.to_string().into(),
                    selected: c.selected,
                })
                .collect(),
        ));
    }
    if last.is_none_or(|l| l.items_text != view.items_text) {
        b.set_items_text(view.items_text.as_str().into());
    }
    if last.is_none_or(|l| l.no_results != view.no_results) {
        b.set_no_results(view.no_results.as_str().into());
    }
    if !same(|v| v.searching) {
        b.set_searching(view.searching);
    }
    if !same(|v| v.has_selection) {
        b.set_has_selection(view.has_selection);
    }
    let motion_on = b.get_motion();
    let now = now_ms();
    if motion_on {
        let chip = view.chips.iter().position(|c| c.selected);
        strip.motion.note_key(now, format!("{chip:?}|{}", b.get_search()));
    }
    let cards_changed =
        cx.thumbs_changed || last.is_none_or(|l| l.cards != view.cards || l.first != view.first);
    if cards_changed || strip.active {
        let mut cards: Vec<ClipCard> = view
            .cards
            .iter()
            .zip(cx.images)
            .enumerate()
            .map(|(i, (c, image))| {
                let mut card = card(c, image.as_ref(), cx.menu_ids.contains(&c.id));
                card.pos = i32::try_from(view.first + i).unwrap_or(0);
                card
            })
            .collect();
        strip.active = false;
        if motion_on {
            strip.animate(now, view, &mut cards);
        }
        set_cards(b, cards);
        b.set_first_card(i32::try_from(view.first).unwrap_or(0));
    }
    if last.is_none_or(|l| l.card_count != view.card_count) {
        b.set_card_count(i32::try_from(view.card_count).unwrap_or(i32::MAX));
    }
    if last.is_none_or(|l| l.card_scroll.to_bits() != view.card_scroll.to_bits()) {
        b.set_card_scroll(view.card_scroll);
    }
    if last.is_none_or(|l| l.chip_scroll.to_bits() != view.chip_scroll.to_bits()) {
        b.set_chip_scroll(view.chip_scroll);
    }
    if last.is_none_or(|l| l.chip_elastic.to_bits() != view.chip_elastic.to_bits()) {
        b.set_chip_elastic(view.chip_elastic);
    }
    if !view.dust.is_empty() || last.is_some_and(|l| !l.dust.is_empty()) {
        b.set_dust(model(dust(view)));
    }
    if last.is_none_or(|l| l.lock != view.lock) {
        push_lock(b, view.lock.as_ref());
    }
    if last.is_none_or(|l| l.dialog != view.dialog) {
        push_dialog(b, &view.dialog);
    }
    if last.is_none_or(|l| l.panel != view.panel) {
        push_panel(b, &view.panel);
    }
    if last.is_none_or(|l| l.approval != view.approval) {
        b.set_approval(view.approval.is_some());
        b.set_approval_text(view.approval.as_deref().unwrap_or_default().into());
    }
    if last.is_none_or(|l| l.status != view.status) {
        push_status(b, view.status.as_ref());
    }
    if !same(|v| v.drop_hover) {
        b.set_drop_hover(view.drop_hover);
    }
    if last.is_none_or(|l| l.drop_glow.to_bits() != view.drop_glow.to_bits()) {
        b.set_drop_glow(view.drop_glow);
    }
    if last.is_none_or(|l| l.drop_badge != view.drop_badge) {
        b.set_drop_badge(view.drop_badge.0);
        b.set_drop_badge_scale(view.drop_badge.1);
    }
    strip.active
}

/// The status toast's text, state glyph and progress bar (an empty text hides it).
fn push_status(
    b: &ClipboardBridge<'_>,
    status: Option<&crate::widgets::clipboard_page::slint_api::StatusView>,
) {
    b.set_status_text(status.map_or("", |s| s.text.as_str()).into());
    b.set_status_tone(status.map_or(0, |s| s.tone));
    b.set_status_progress(status.map_or(-1, |s| s.progress));
}

/// Opens the card menu on the bridge: its rows, its place and the height its rows share.
pub(super) fn push_menu(
    b: &ClipboardBridge<'_>,
    rows: &[MenuRow],
    (x, y, row_height): (f32, f32, f32),
) {
    b.set_menu_rows(model(
        rows.iter()
            .map(|r| ClipMenuRow {
                label: r.label.as_str().into(),
                icon: path(r.icon),
                danger: r.action
                    == Some(crate::widgets::clipboard_page::slint_api::MenuAction::Delete),
                separator: r.action.is_none(),
            })
            .collect(),
    ));
    b.set_menu_x(x);
    b.set_menu_y(y);
    b.set_menu_row_h(row_height);
    b.set_menu_open(true);
}

/// Empties what the bridge holds of the history (the page is hidden), so nothing of Private lingers in it.
pub(super) fn clear(b: &ClipboardBridge<'_>) {
    b.set_cards(model(Vec::<ClipCard>::new()));
    b.set_dust(model(Vec::<ClipDot>::new()));
    b.set_groups(model(Vec::<ClipGroup>::new()));
    b.set_chips(model(Vec::<ClipChip>::new()));
    b.set_panel(0);
    b.set_drop_hover(false);
    b.set_drop_glow(0.0);
    b.set_drop_badge(0.0);
    b.set_dialog(0);
    b.set_locked(false);
    b.set_approval(false);
    b.set_approval_text(SharedString::new());
    push_status(b, None);
    b.set_details_text(SharedString::new());
    b.set_details_image(Image::default());
    b.set_has_details_image(false);
    b.set_delete_text(SharedString::new());
    b.set_label_error(SharedString::new());
    b.set_lock_hint(SharedString::new());
}

/// Closes the card menu.
pub(super) fn close_menu(b: &ClipboardBridge<'_>) {
    b.set_menu_open(false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbol_paths_lose_their_fill_rule_marker() {
        assert_eq!(path("F0 M 1,1 L 2,2").as_str(), "M 1,1 L 2,2");
        assert_eq!(path("F1 M 1,1").as_str(), "M 1,1");
        assert_eq!(path("M 4,8 C 4,9").as_str(), "M 4,8 C 4,9");
    }

    #[test]
    fn every_tray_symbol_the_page_uses_parses_for_slint() {
        for symbol in [
            glyph::ADD,
            glyph::SELECT_ALL,
            glyph::DELETE,
            glyph::SEARCH,
            glyph::PIN,
            glyph::MORE,
            glyph::LOCK,
            glyph::ARROW,
            glyph::IMAGES,
        ] {
            let data = path(symbol);
            assert!(data.starts_with('M'), "{data}");
        }
    }

    #[test]
    fn a_thumbnail_keeps_its_size() {
        let bgra = Bgra {
            width: 2,
            height: 1,
            pixels: vec![1, 2, 3, 255, 4, 5, 6, 255],
        };
        let img = image(&bgra);
        assert_eq!(img.size().width, 2);
        assert_eq!(img.size().height, 1);
    }
}
