//! Drawing of the header, the chip row and the card strip.

use vnotch_core::clipboard::model::{ClipboardKind, ClipboardSearchCard};
use vnotch_core::clipboard::sensitive::MASK;
#[cfg(windows)]
use windows::Win32::Graphics::Direct2D::{
    D2D1_CAP_STYLE_FLAT, D2D1_DASH_STYLE_CUSTOM, D2D1_LINE_JOIN_MITER,
    D2D1_STROKE_STYLE_PROPERTIES, ID2D1StrokeStyle,
};
#[cfg(windows)]
use windows::core::Result;

#[cfg(windows)]
use super::canvas::{Canvas, Edge, Label, Paragraph};
use super::layout::{CYAN, GOLD, GREEN, Rect};
#[cfg(windows)]
use super::layout::{
    ACTION_SIZE, ADD_LABEL_X, BODY_INK, CARD_FILL_HOVER, CARD_HEIGHT, CARD_LEFT, CARD_RADIUS,
    CARD_TOP, CARD_WIDTH, CHIP_GAP, CHIP_HEIGHT, CHIP_ICON, CHIP_LEFT, CHIP_PAD, CHIP_ROW,
    CHIP_TEXT, CHIP_TOP, DELETE_X, DROP_EDGE, FAINT, HEADER_CENTER_Y, HEADER_HIT, HEADER_INK, Hit,
    LABEL_Y, PAGE_WIDTH, SEARCH, SEARCH_TEXT_LEFT, SECONDARY, SECTION_CENTER_Y, SELECT_ALL_X,
    SETTINGS_X, SUBTITLE_Y, ZONE, accent, card_left, selected_edge, square, stage,
};
use super::State;
#[cfg(windows)]
use super::{Chip, ClipboardPage, Focus, thumb_pixels};
#[cfg(windows)]
use super::lock;
#[cfg(windows)]
use super::panels;
#[cfg(windows)]
use crate::clipboard_feed::ThumbKey;
use crate::draw::Color;
#[cfg(windows)]
use crate::draw::{Anchor, Stroke};
use crate::i18n;
use crate::tray_icon_data as glyph;

/// What a card shows while it is drawn.
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent visual states of one card"
)]
struct CardLook {
    hovered: bool,
    selected: bool,
    copied: bool,
    menu_open: bool,
}

#[cfg(windows)]
impl ClipboardPage {
    #[cfg(windows)]
    pub(super) fn draw_all(&self, c: &Canvas<'_, '_>) -> Result<()> {
        self.measure_chips(c)?;
        self.prepare_panel(c)?;
        let st = self.state.borrow();
        draw_search(c, &st)?;
        Self::draw_header_buttons(c, &st)?;
        draw_section_header(c, &st)?;
        draw_chip_row(c, &st)?;
        let locked = st.is_personal_locked(self.feed.is_unlocked());
        if locked {
            lock::draw_lock(c, &st, self.feed.has_passcode())?;
        } else {
            self.draw_strip(c, &st)?;
        }
        panels::draw_panels(c, &st)
    }

    /// Measures the chips so the row knows how far it scrolls.
    #[cfg(windows)]
    fn measure_chips(&self, c: &Canvas<'_, '_>) -> Result<()> {
        let chips = self.state.borrow().chips.clone();
        let mut total = 0.0;
        for chip in &chips {
            total += chip_width(c, chip)? + CHIP_GAP;
        }
        self.state.borrow_mut().chips_width = (total - CHIP_GAP).max(0.0);
        Ok(())
    }

    #[cfg(windows)]
    fn draw_header_buttons(c: &Canvas<'_, '_>, st: &State) -> Result<()> {
        let hover = st.hover;
        header_button(c, (ADD_LABEL_X, glyph::ADD, None), (Hit::AddLabel, hover))?;
        header_button(
            c,
            (SELECT_ALL_X, glyph::SELECT_ALL, None),
            (Hit::SelectAll, hover),
        )?;
        let delete = if st.sel.is_empty() {
            Hit::EmptyTray
        } else {
            Hit::DeleteSelected
        };
        header_button(c, (DELETE_X, glyph::DELETE, None), (delete, hover))?;
        c.region(
            square((SETTINGS_X, HEADER_CENTER_Y), HEADER_HIT),
            Hit::Settings,
        );
        Ok(())
    }

    #[cfg(windows)]
    fn dash_style(&self, c: &Canvas<'_, '_>) -> Result<ID2D1StrokeStyle> {
        if let Some(style) = self.dash.borrow().as_ref() {
            return Ok(style.clone());
        }
        let props = D2D1_STROKE_STYLE_PROPERTIES {
            startCap: D2D1_CAP_STYLE_FLAT,
            endCap: D2D1_CAP_STYLE_FLAT,
            dashCap: D2D1_CAP_STYLE_FLAT,
            lineJoin: D2D1_LINE_JOIN_MITER,
            miterLimit: 10.0,
            dashStyle: D2D1_DASH_STYLE_CUSTOM,
            dashOffset: 0.0,
        };
        let dashes = [5.0_f32, 4.0];
        // SAFETY: `props` and `dashes` outlive the call; the factory belongs to the shared path cache.
        let style = unsafe {
            c.cx.paths
                .factory()
                .CreateStrokeStyle(&raw const props, Some(&dashes))?
        };
        *self.dash.borrow_mut() = Some(style.clone());
        Ok(style)
    }

    #[cfg(windows)]
    fn draw_strip(&self, c: &Canvas<'_, '_>, st: &State) -> Result<()> {
        c.region(ZONE, Hit::Panel);
        let searching = !st.query.text().trim().is_empty();
        if st.cards.is_empty() && searching {
            return draw_no_results(c, st);
        }
        c.clip(ZONE, || {
            let offset = st.card_scroll.pos;
            for (index, card) in st.cards.iter().enumerate() {
                let left = card_left(index, offset);
                if left + CARD_WIDTH > 0.0 && left < PAGE_WIDTH {
                    self.draw_card(c, st, (card, left))?;
                }
            }
            let drop = card_left(st.cards.len(), offset);
            if drop < PAGE_WIDTH {
                self.draw_drop_tile(c, (drop, CARD_TOP, CARD_WIDTH, CARD_HEIGHT))?;
            }
            Ok(())
        })?;
        if st.cards.is_empty() {
            draw_empty_note(c)?;
        }
        Ok(())
    }

    /// The dashed tile that takes files dropped on the notch, after the last item.
    #[cfg(windows)]
    fn draw_drop_tile(&self, c: &Canvas<'_, '_>, rect: Rect) -> Result<()> {
        let style = self.dash_style(c)?;
        c.stroke(
            rect,
            CARD_RADIUS,
            Edge {
                width: 1.5,
                color: DROP_EDGE,
            },
            Some(&style),
        )?;
        c.glyph(
            glyph::ADD,
            (rect.0 + rect.2 / 2.0, rect.1 + 58.0),
            26.0,
            GOLD,
        )?;
        let hint = i18n::tr("clipboard.dropTile");
        c.paragraph(
            &Paragraph {
                text: &hint,
                size: 11.5,
                line_height: 14.0,
                color: Color(255, 255, 255, 0x99),
                centered: true,
            },
            (rect.0 + 10.0, rect.1 + 94.0, rect.2 - 20.0, 36.0),
        )
    }

    fn look(&self, st: &State, card: &ClipboardSearchCard) -> CardLook {
        let id = card.entry.id;
        let menu_open = self.menu_popup.borrow().contains(id);
        let hovered = matches!(
            st.hover,
            Some(Hit::Card(x) | Hit::Pin(x) | Hit::More(x)) if x == id
        );
        CardLook {
            hovered,
            selected: st.sel.contains(id),
            copied: st.copied.is_some_and(|(x, _)| x == id),
            menu_open,
        }
    }

    #[cfg(windows)]
    fn draw_card(
        &self,
        c: &Canvas<'_, '_>,
        st: &State,
        (card, left): (&ClipboardSearchCard, f32),
    ) -> Result<()> {
        let rect = (left, CARD_TOP, CARD_WIDTH, CARD_HEIGHT);
        let look = self.look(st, card);
        if look.hovered {
            c.fill(rect, CARD_RADIUS, CARD_FILL_HOVER)?;
        }
        self.draw_sensitive_body(c, st, (card, rect))?;
        draw_subtitle(c, card, rect)?;
        if look.selected {
            c.outline(
                rect,
                CARD_RADIUS,
                Edge {
                    width: 1.0,
                    color: selected_edge(),
                },
            )?;
        }
        c.region(rect, Hit::Card(card.entry.id));
        draw_card_marks(c, card, rect, &look)
    }

    #[cfg(windows)]
    fn draw_sensitive_body(
        &self,
        c: &Canvas<'_, '_>,
        st: &State,
        (card, rect): (&ClipboardSearchCard, Rect),
    ) -> Result<()> {
        if !card.entry.is_sensitive {
            return self.draw_card_body(c, st, (card, rect));
        }
        let id = card.entry.id;
        let revealed = st.revealed.contains_key(&id);
        let now_ms = self.now_ms.get();
        let blur = self.dust.borrow().blur_radius(id, revealed, now_ms);
        let fx = crate::widgets::effects::Effects { shadow: None, blur };
        crate::widgets::effects::draw_with(c.cx, fx, |cx| {
            let blurred = Canvas {
                cx,
                space: c.space,
                regions: c.regions,
            };
            self.draw_card_body(&blurred, st, (card, rect))
        })?;
        let body = stage(rect);
        self.dust
            .borrow_mut()
            .step_and_draw(c, id, (body, revealed, now_ms))
    }

    #[cfg(windows)]
    fn draw_card_body(
        &self,
        c: &Canvas<'_, '_>,
        st: &State,
        (card, rect): (&ClipboardSearchCard, Rect),
    ) -> Result<()> {
        let well = stage(rect);
        match card.entry.kind {
            ClipboardKind::Image => self.draw_image_body(c, card, well)?,
            ClipboardKind::File => Self::draw_file_body(c, card, well)?,
            ClipboardKind::Color => draw_color_body(c, card, well)?,
            kind => draw_symbol_body(c, kind, well)?,
        }
        draw_label(c, label_text(st, card), rect)
    }

    #[cfg(windows)]
    fn draw_image_body(
        &self,
        c: &Canvas<'_, '_>,
        card: &ClipboardSearchCard,
        well: Rect,
    ) -> Result<()> {
        glow(c, well, kind_color(card.entry.kind))?;
        let (width, height, radius) = thumb_pixels(c.cx.scale);
        let key = ThumbKey::Image {
            id: card.entry.id,
            width,
            height,
            radius,
        };
        match self.thumbs.borrow_mut().get(&key, &self.feed) {
            Some((bitmap, _)) => c.bitmap(&bitmap, well),
            None => c.glyph(glyph::IMAGES, mid(well), 40.0, kind_color(card.entry.kind))?,
        }
        Ok(())
    }

    /// File tiles: a document badge in the type's colour with its extension, or a folder, over a matching glow.
    #[cfg(windows)]
    fn draw_file_body(c: &Canvas<'_, '_>, card: &ClipboardSearchCard, well: Rect) -> Result<()> {
        let ext = card.presentation.file_extension.trim_start_matches('.');
        let color = ext_color(ext);
        glow(c, well, color)?;
        if ext.is_empty() {
            return draw_folder(c, mid(well), color);
        }
        let (x, y) = mid(well);
        c.fill((x - 17.0, y - 21.0, 34.0, 42.0), 6.0, color)?;
        let label = ext.to_ascii_uppercase();
        let text = Label {
            text: &label,
            size: 11.0,
            color: Color(255, 255, 255, 255),
        };
        c.label(&text, (x, y + 4.0), Anchor::Center).map(|_| ())
    }
}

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

/// The tile's name, one line centred under its icon.
#[cfg(windows)]
fn draw_label(c: &Canvas<'_, '_>, text: &str, rect: Rect) -> Result<()> {
    let name = super::super::shell::ellipsize(text, 12.5, rect.2 - 12.0);
    c.label(
        &Label {
            text: &name,
            size: 12.5,
            color: BODY_INK,
        },
        (rect.0 + rect.2 / 2.0, rect.1 + LABEL_Y),
        Anchor::Center,
    )
    .map(|_| ())
}

/// The tile's subtitle: the source app and the age (`CardFooter`).
#[cfg(windows)]
fn draw_subtitle(c: &Canvas<'_, '_>, card: &ClipboardSearchCard, rect: Rect) -> Result<()> {
    let entry = &card.entry;
    let source = if entry.is_personal {
        i18n::tr("clipboard.category.personal")
    } else if entry.source_app.is_empty() {
        i18n::tr("clipboard.source")
    } else {
        entry.source_app.clone()
    };
    let age = age_label(card.presentation.age_bucket, card.presentation.age_value);
    let meta = super::super::shell::ellipsize(&format!("{source} · {age}"), 11.0, rect.2 - 12.0);
    c.label(
        &Label {
            text: &meta,
            size: 11.0,
            color: SECONDARY,
        },
        (rect.0 + rect.2 / 2.0, rect.1 + SUBTITLE_Y),
        Anchor::Center,
    )
    .map(|_| ())
}

/// A folder: a gold outline with a tab, as the Pocket reference draws it.
#[cfg(windows)]
fn draw_folder(c: &Canvas<'_, '_>, (x, y): (f32, f32), color: Color) -> Result<()> {
    c.fill((x - 20.0, y - 18.0, 20.0, 10.0), 5.0, color)?;
    c.fill((x - 21.0, y - 13.0, 42.0, 31.0), 7.0, color)?;
    c.fill((x - 17.5, y - 9.5, 35.0, 24.0), 4.5, crate::theme::PANEL)
}

/// The colour of a file type's badge: images cyan, PDFs red, archives and the rest gold.
pub(super) fn ext_color(ext: &str) -> Color {
    match ext.to_ascii_lowercase().as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" => Color(0x2F, 0xB6, 0xD0, 255),
        "pdf" => Color(0xFF, 0x5F, 0x57, 255),
        "doc" | "docx" | "txt" | "md" => Color(0x5B, 0x8D, 0xFF, 255),
        "xls" | "xlsx" | "csv" => GREEN,
        _ => GOLD,
    }
}

/// Kinds drawn as a symbol over their glow: links, text and code.
#[cfg(windows)]
fn draw_symbol_body(c: &Canvas<'_, '_>, kind: ClipboardKind, well: Rect) -> Result<()> {
    glow(c, well, kind_color(kind))?;
    c.glyph(kind_glyph(kind), mid(well), 40.0, kind_color(kind))
}

/// A soft coloured halo behind a tile's icon: three translucent discs.
#[cfg(windows)]
fn glow(c: &Canvas<'_, '_>, well: Rect, color: Color) -> Result<()> {
    for (radius, alpha) in [(36.0, 0x0C), (30.0, 0x14), (24.0, 0x20)] {
        c.circle(mid(well), radius, Color(color.0, color.1, color.2, alpha))?;
    }
    Ok(())
}

/// The colour of a kind's glow and symbol.
pub(super) fn kind_color(kind: ClipboardKind) -> Color {
    match kind {
        ClipboardKind::Link => CYAN,
        ClipboardKind::Code => GREEN,
        ClipboardKind::File => GOLD,
        ClipboardKind::Image | ClipboardKind::Text | ClipboardKind::Color => {
            Color(255, 255, 255, 0xD0)
        }
    }
}

fn mid(rect: Rect) -> (f32, f32) {
    (rect.0 + rect.2 / 2.0, rect.1 + rect.3 / 2.0)
}

/// The section row: gold caps title and item count on the left, gold CLEAR on the right.
#[cfg(windows)]
fn draw_section_header(c: &Canvas<'_, '_>, st: &State) -> Result<()> {
    draw_section_title(c, st)?;
    let hit = if st.sel.is_empty() {
        Hit::EmptyTray
    } else {
        Hit::DeleteSelected
    };
    let clear = i18n::tr("clipboard.clear");
    let ink = if st.hover == Some(hit) {
        Color::WHITE
    } else {
        GOLD
    };
    let label = Label {
        text: &clear,
        size: 12.0,
        color: ink,
    };
    let right = PAGE_WIDTH - CHIP_LEFT;
    let width = c.measure(&label)?;
    c.label(&label, (right, SECTION_CENTER_Y), Anchor::Right)?;
    c.region(
        (
            right - width - 8.0,
            SECTION_CENTER_Y - 10.0,
            width + 16.0,
            20.0,
        ),
        hit,
    );
    Ok(())
}

#[cfg(windows)]
fn draw_section_title(c: &Canvas<'_, '_>, st: &State) -> Result<()> {
    let title = i18n::tr("clipboard.sectionTitle");
    let title_width = c.label(
        &Label {
            text: &title,
            size: 12.0,
            color: GOLD,
        },
        (CHIP_LEFT, SECTION_CENTER_Y),
        Anchor::Left,
    )?;
    let count = if st.has_more {
        format!("{}+", st.cards.len())
    } else {
        st.cards.len().to_string()
    };
    let items = i18n::tr("clipboard.itemCount").replace("{0}", &count);
    c.label(
        &Label {
            text: &items,
            size: 11.0,
            color: SECONDARY,
        },
        (CHIP_LEFT + title_width + 10.0, SECTION_CENTER_Y),
        Anchor::Left,
    )
    .map(|_| ())
}

/// A search with no matches: its message, centred in the zone.
#[cfg(windows)]
fn draw_no_results(c: &Canvas<'_, '_>, st: &State) -> Result<()> {
    let message = i18n::tr("clipboard.noResults").replace("{0}", st.query.text());
    c.label(
        &Label {
            text: &message,
            size: 14.0,
            color: Color(255, 255, 255, 0xF2),
        },
        (ZONE.0 + ZONE.2 / 2.0, ZONE.1 + ZONE.3 / 2.0),
        Anchor::Center,
    )
    .map(|_| ())
}

/// The empty tray's message, beside the drop tile that stands alone in the strip.
#[cfg(windows)]
fn draw_empty_note(c: &Canvas<'_, '_>) -> Result<()> {
    c.label(
        &Label {
            text: &i18n::tr("clipboard.empty"),
            size: 13.0,
            color: Color(255, 255, 255, 0xA4),
        },
        (CARD_LEFT + CARD_WIDTH + 18.0, CARD_TOP + CARD_HEIGHT / 2.0),
        Anchor::Left,
    )
    .map(|_| ())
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

#[cfg(windows)]
fn header_button(
    c: &Canvas<'_, '_>,
    (x, symbol, ink): (f32, &str, Option<Color>),
    (hit, hover): (Hit, Option<Hit>),
) -> Result<()> {
    let at = (x, HEADER_CENTER_Y);
    let hovered = hover == Some(hit);
    let ink = ink.unwrap_or(if hovered { Color::WHITE } else { HEADER_INK });
    c.glyph(symbol, at, 16.0, ink)?;
    c.region(square(at, HEADER_HIT), hit);
    Ok(())
}

#[allow(
    clippy::too_many_lines,
    reason = "one straight sequence of draw or parse steps; splitting would only scatter its state"
)]
#[cfg(windows)]
fn draw_search(c: &Canvas<'_, '_>, st: &State) -> Result<()> {
    c.glyph(
        glyph::SEARCH,
        (SEARCH_TEXT_LEFT - 14.0, SECTION_CENTER_Y),
        13.0,
        SECONDARY,
    )?;
    let editing = st.focus == Focus::Search;
    let (shown, ink) = if st.query.is_empty() && !editing {
        (i18n::tr("clipboard.search"), SECONDARY)
    } else {
        (st.query.text().to_owned(), Color::WHITE)
    };
    let text_rect = (SEARCH_TEXT_LEFT, SEARCH.1, SEARCH.2 - 46.0, SEARCH.3);
    let width = c.clip(text_rect, || {
        c.label(
            &Label {
                text: &shown,
                size: 12.5,
                color: ink,
            },
            (SEARCH_TEXT_LEFT, SECTION_CENTER_Y),
            Anchor::Left,
        )
    })?;
    if editing {
        let x = SEARCH_TEXT_LEFT
            + if st.query.is_empty() {
                0.0
            } else {
                width.min(text_rect.2)
            };
        draw_search_caret(c, x)?;
    }
    c.region(SEARCH, Hit::Search);
    if !st.query.is_empty() {
        draw_clear_mark(c)?;
    }
    Ok(())
}

#[cfg(windows)]
fn draw_search_caret(c: &Canvas<'_, '_>, x: f32) -> Result<()> {
    c.cx.line(
        (c.space.x(x), c.space.y(SECTION_CENTER_Y - 7.0)),
        (c.space.x(x), c.space.y(SECTION_CENTER_Y + 7.0)),
        Stroke {
            width: 1.5 * c.cx.scale,
            color: accent(),
        },
    )
}

/// The × that clears the search field, drawn as the plus sign turned by 45 degrees.
#[cfg(windows)]
fn draw_clear_mark(c: &Canvas<'_, '_>) -> Result<()> {
    let center = (SEARCH.0 + SEARCH.2 - 16.0, SECTION_CENTER_Y);
    let px = c.space.centered(center, (12.0, 12.0));
    c.cx.rotated(45.0, (px.0 + px.2 / 2.0, px.1 + px.3 / 2.0), || {
        c.cx.icon(glyph::ADD, px, accent())
    })?;
    c.region(
        (SEARCH.0 + SEARCH.2 - 30.0, SEARCH.1, 30.0, SEARCH.3),
        Hit::ClearSearch,
    );
    Ok(())
}

#[cfg(windows)]
fn chip_width(c: &Canvas<'_, '_>, chip: &Chip) -> Result<f32> {
    let label = c.measure(&Label {
        text: &chip.label,
        size: CHIP_TEXT,
        color: Color::WHITE,
    })?;
    let count = c.measure(&Label {
        text: &chip.count.to_string(),
        size: CHIP_TEXT,
        color: Color::WHITE,
    })?;
    Ok(CHIP_PAD + CHIP_ICON + 6.0 + label + 5.0 + count + CHIP_PAD)
}

#[cfg(windows)]
fn draw_chip_row(c: &Canvas<'_, '_>, st: &State) -> Result<()> {
    c.clip(CHIP_ROW, || {
        let mut x = CHIP_LEFT - st.chip_scroll.pos + st.chip_scroll.elastic;
        for (index, chip) in st.chips.iter().enumerate() {
            let width = chip_width(c, chip)?;
            if x + width > 0.0 && x < PAGE_WIDTH {
                draw_chip(c, st, chip, (x, width, index))?;
            }
            x += width + CHIP_GAP;
        }
        Ok(())
    })
}

#[allow(
    clippy::too_many_lines,
    reason = "one straight sequence of draw or parse steps; splitting would only scatter its state"
)]
#[cfg(windows)]
fn draw_chip(
    c: &Canvas<'_, '_>,
    st: &State,
    chip: &Chip,
    (x, width, index): (f32, f32, usize),
) -> Result<()> {
    let selected = st.category.eq_ignore_ascii_case(&chip.key);
    let hovered = st.hover == Some(Hit::Chip(index));
    let (ink, count_ink) = if selected {
        (Color::WHITE, accent())
    } else if hovered {
        (Color::WHITE, SECONDARY)
    } else {
        (SECONDARY, FAINT)
    };
    let middle = CHIP_TOP + CHIP_HEIGHT / 2.0;
    c.icon(
        chip.icon,
        (x + CHIP_PAD, middle - CHIP_ICON / 2.0, CHIP_ICON, CHIP_ICON),
        ink,
    )?;
    let label_x = x + CHIP_PAD + CHIP_ICON + 6.0;
    let label_width = c.label(
        &Label {
            text: &chip.label,
            size: CHIP_TEXT,
            color: ink,
        },
        (label_x, middle),
        Anchor::Left,
    )?;
    c.label(
        &Label {
            text: &chip.count.to_string(),
            size: CHIP_TEXT,
            color: count_ink,
        },
        (label_x + label_width + 5.0, middle),
        Anchor::Left,
    )?;
    if selected {
        let underline = (
            x + CHIP_PAD,
            CHIP_TOP + CHIP_HEIGHT - 2.0,
            width - 2.0 * CHIP_PAD,
            2.0,
        );
        c.fill(underline, 1.0, accent())?;
    }
    c.region((x, CHIP_TOP, width, CHIP_HEIGHT), Hit::Chip(index));
    Ok(())
}

#[cfg(windows)]
fn draw_color_body(c: &Canvas<'_, '_>, card: &ClipboardSearchCard, well: Rect) -> Result<()> {
    let color = argb(card.presentation.accent_argb);
    glow(c, well, color)?;
    c.circle(mid(well), 22.0, color)
}

/// Pin mark, the hover actions (pin, more) and the copied badge.
#[cfg(windows)]
fn draw_card_marks(
    c: &Canvas<'_, '_>,
    card: &ClipboardSearchCard,
    rect: Rect,
    look: &CardLook,
) -> Result<()> {
    if card.entry.is_pinned && !(look.hovered || look.menu_open) {
        c.glyph(
            glyph::PIN,
            (rect.0 + rect.2 - 18.0, rect.1 + 18.0),
            12.0,
            Color::WHITE,
        )?;
    }
    if look.hovered || look.menu_open {
        draw_card_actions(c, card, rect)?;
    }
    if look.copied {
        draw_copied(c, rect)?;
    }
    Ok(())
}

/// The action pill in the card's top-right corner (`CardActions`).
#[cfg(windows)]
fn draw_card_actions(c: &Canvas<'_, '_>, card: &ClipboardSearchCard, rect: Rect) -> Result<()> {
    let id = card.entry.id;
    let pill = (rect.0 + rect.2 - 7.0 - 46.0, rect.1 + 7.0, 46.0, 26.0);
    c.fill(pill, 7.0, Color(0x18, 0x18, 0x18, 0xE6))?;
    c.outline(
        pill,
        7.0,
        Edge {
            width: 1.0,
            color: Color(255, 255, 255, 0x26),
        },
    )?;
    let pin_center = (pill.0 + 3.0 + ACTION_SIZE / 2.0, pill.1 + pill.3 / 2.0);
    let more_center = (pin_center.0 + ACTION_SIZE, pin_center.1);
    let pin_ink = if card.entry.is_pinned {
        Color::WHITE
    } else {
        Color(255, 255, 255, 0xB3)
    };
    c.glyph(glyph::PIN, pin_center, 14.5, pin_ink)?;
    c.glyph(glyph::MORE, more_center, 13.0, Color(255, 255, 255, 0xB3))?;
    c.region(square(pin_center, ACTION_SIZE), Hit::Pin(id));
    c.region(square(more_center, ACTION_SIZE), Hit::More(id));
    Ok(())
}

#[cfg(windows)]
fn draw_copied(c: &Canvas<'_, '_>, rect: Rect) -> Result<()> {
    c.fill(rect, CARD_RADIUS, Color(0, 0, 0, 0x35))?;
    let text = i18n::tr("clipboard.copied");
    let label = Label {
        text: &text,
        size: 12.0,
        color: Color::WHITE,
    };
    let width = c.measure(&label)? + 28.0;
    let center = (rect.0 + rect.2 / 2.0, rect.1 + rect.3 / 2.0);
    let badge = (center.0 - width / 2.0, center.1 - 16.0, width, 32.0);
    c.fill(badge, 12.0, Color(0, 0, 0, 0xE6))?;
    c.outline(
        badge,
        12.0,
        Edge {
            width: 1.0,
            color: Color(255, 255, 255, 0x40),
        },
    )?;
    c.label(&label, center, Anchor::Center).map(|_| ())
}
