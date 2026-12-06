//! The terms-of-service page: the bundled Markdown in a scroll box, the reading gate that unlocks
//! the agreement, and the checkbox itself.

use std::cell::{Cell, RefCell};

use windows::core::Result;

use crate::draw::{Color, DrawCx};

use super::geom::{COL_W, COL_X, GREEN, LINE, MUTED, Rect, TEXT, View};
use super::input::{VK_DOWN, VK_END, VK_HOME, VK_NEXT, VK_PRIOR, VK_UP};
use super::markdown::{self, Block, Kind};
use super::paint;
use super::text::{self, Face, Style};

const TERMS_EN: &str = include_str!("../../../../../docs/TERMS_OF_SERVICE.md");
const TERMS_VI: &str = include_str!("../../../../../docs/TERMS_OF_SERVICE_VI.md");

/// The scroll box holding the document.
const BOX: Rect = Rect::new(COL_X, 98.0, COL_W, 170.0);
/// The visible part of the document, inside the box.
const VIEW: Rect = Rect::new(COL_X + 14.0, 110.0, COL_W - 36.0, 146.0);
/// Top of the status line under the box.
const STATUS_Y: f32 = 276.0;
/// Row of the agreement checkbox.
const CHECK_Y: f32 = 296.0;
/// Size of the agreement checkbox.
const CHECK_SIZE: f32 = 18.0;
/// Distance scrolled by one arrow key press, in DIPs.
const LINE_STEP: f32 = 24.0;
/// Indent of a bullet's text.
const BULLET_INDENT: f32 = 14.0;
/// Fill of the scroll box, a little darker than the page.
const BOX_FILL: Color = Color(8, 8, 8, 255);

/// Where the terms page keeps its document, reading progress and agreement.
pub struct Terms {
    loaded: RefCell<String>,
    blocks: RefCell<Vec<Block>>,
    spans: RefCell<Vec<(f32, f32)>>,
    total: Cell<f32>,
    measured: Cell<bool>,
    scroll: Cell<f32>,
    read: Cell<bool>,
    agree: Cell<bool>,
}

impl Terms {
    /// The page with the document for `language` loaded.
    #[must_use]
    pub fn new(language: &str) -> Self {
        let terms = Self {
            loaded: RefCell::new(String::new()),
            blocks: RefCell::new(Vec::new()),
            spans: RefCell::new(Vec::new()),
            total: Cell::new(0.0),
            measured: Cell::new(false),
            scroll: Cell::new(0.0),
            read: Cell::new(false),
            agree: Cell::new(false),
        };
        terms.sync(language);
        terms
    }

    /// Loads the document for `language` when it differs from the loaded one; a new document
    /// starts unread, as the C# page does.
    pub fn sync(&self, language: &str) {
        if *self.loaded.borrow() == language {
            return;
        }
        let source = if language.eq_ignore_ascii_case("vi") {
            TERMS_VI
        } else {
            TERMS_EN
        };
        *self.blocks.borrow_mut() = markdown::parse(source);
        language.clone_into(&mut self.loaded.borrow_mut());
        self.measured.set(false);
        self.scroll.set(0.0);
        self.read.set(false);
        self.agree.set(false);
    }

    /// Whether the agreement is given: the document was read to the end and the box is checked.
    #[must_use]
    pub fn can_continue(&self) -> bool {
        self.read.get() && self.agree.get()
    }

    /// Scrolls by `delta` DIPs, clamped to the document, and settles the reading gate.
    pub fn scroll_by(&self, delta: f32) {
        self.scroll
            .set((self.scroll.get() + delta).clamp(0.0, self.max_scroll()));
        self.settle();
    }

    /// Handles a navigation key; other keys are ignored.
    pub fn key(&self, vk: u32) {
        let page = VIEW.h * 0.8;
        match vk {
            VK_UP => self.scroll_by(-LINE_STEP),
            VK_DOWN => self.scroll_by(LINE_STEP),
            VK_PRIOR => self.scroll_by(-page),
            VK_NEXT => self.scroll_by(page),
            VK_HOME => self.scroll.set(0.0),
            VK_END => self.scroll.set(self.max_scroll()),
            _ => {}
        }
        self.settle();
    }

    /// Pages the document: upward above the middle of the box, downward below it.
    pub fn click_box(&self, y: f32) {
        let page = VIEW.h * 0.8;
        self.scroll_by(if y < VIEW.y + VIEW.h / 2.0 {
            -page
        } else {
            page
        });
    }

    /// Toggles the agreement once the document was read; before that the box is disabled.
    pub fn toggle_agree(&self) {
        if self.read.get() {
            self.agree.set(!self.agree.get());
        }
    }

    fn max_scroll(&self) -> f32 {
        (self.total.get() - VIEW.h).max(0.0)
    }

    /// Marks the document read once it is scrolled to the end (or fits without scrolling), and
    /// checks the box then, as the C# page does. Waits for the first measurement.
    pub fn settle(&self) {
        if !self.measured.get() || self.read.get() {
            return;
        }
        if self.scroll.get() >= self.max_scroll() - 1.0 {
            self.read.set(true);
            self.agree.set(true);
        }
    }

    fn measure(&self, cx: &DrawCx<'_>, view: View) -> Result<()> {
        if self.measured.get() {
            return Ok(());
        }
        let mut spans = Vec::new();
        let mut cursor = 0.0;
        for block in self.blocks.borrow().iter() {
            let (style, before, after) = block_style(block.kind);
            let indent = indent_of(block.kind);
            let top = cursor + before;
            let height = text::measure(cx, view, &block.text, style, VIEW.w - indent)?;
            spans.push((top, height));
            cursor = top + height + after;
        }
        *self.spans.borrow_mut() = spans;
        self.total.set(cursor);
        self.measured.set(true);
        self.settle();
        Ok(())
    }

    /// Draws the scroll box with the visible blocks, its scroll indicator, the status line and
    /// the agreement checkbox. `strings` are the completed status, the hint and the checkbox label.
    ///
    /// # Errors
    /// Returns the failing brush or `DirectWrite` call.
    pub fn draw(&self, cx: &DrawCx<'_>, view: View, strings: (&str, &str, &str)) -> Result<()> {
        paint::outlined(cx, view, BOX, 14.0, (LINE, BOX_FILL))?;
        self.measure(cx, view)?;
        paint::clipped(cx, view, VIEW, || self.draw_blocks(cx, view))?;
        self.draw_indicator(cx, view)?;
        self.draw_status(cx, view, (strings.0, strings.1))?;
        self.draw_agreement(cx, view, strings.2)
    }

    fn draw_blocks(&self, cx: &DrawCx<'_>, view: View) -> Result<()> {
        let blocks = self.blocks.borrow();
        let spans = self.spans.borrow();
        let scroll = self.scroll.get();
        for (block, &(top, height)) in blocks.iter().zip(spans.iter()) {
            let y = VIEW.y + top - scroll;
            if y + height < VIEW.y || y > VIEW.bottom() {
                continue;
            }
            let (style, _, _) = block_style(block.kind);
            let indent = indent_of(block.kind);
            if block.kind == Kind::Bullet {
                let dot = Rect::new(VIEW.x + 2.0, y + style.line / 2.0 - 2.0, 4.0, 4.0);
                paint::fill(cx, view, dot, 2.0, MUTED)?;
            }
            text::draw(
                cx,
                view,
                &block.text,
                style,
                (VIEW.x + indent, y),
                VIEW.w - indent,
            )?;
        }
        Ok(())
    }

    fn draw_indicator(&self, cx: &DrawCx<'_>, view: View) -> Result<()> {
        let total = self.total.get();
        if total <= VIEW.h {
            return Ok(());
        }
        let track = Rect::new(VIEW.right() + 6.0, VIEW.y, 3.0, VIEW.h);
        paint::fill(cx, view, track, 1.5, LINE)?;
        let thumb_h = (VIEW.h * VIEW.h / total).max(24.0);
        let fraction = self.scroll.get() / self.max_scroll();
        let thumb_y = VIEW.y + (VIEW.h - thumb_h) * fraction;
        paint::fill(
            cx,
            view,
            Rect::new(track.x, thumb_y, 3.0, thumb_h),
            1.5,
            MUTED,
        )
    }

    fn draw_status(&self, cx: &DrawCx<'_>, view: View, labels: (&str, &str)) -> Result<()> {
        let (label, color) = if self.read.get() {
            (format!("\u{2713} {}", labels.0), GREEN)
        } else {
            (format!("\u{2193} {}", labels.1), MUTED)
        };
        let style = Style::new(12.0, 16.0, Face::Bold, color);
        text::draw(cx, view, &label, style, (COL_X, STATUS_Y), COL_W).map(|_| ())
    }

    fn draw_agreement(&self, cx: &DrawCx<'_>, view: View, label: &str) -> Result<()> {
        let enabled = self.read.get();
        let box_rect = Rect::new(COL_X, CHECK_Y, CHECK_SIZE, CHECK_SIZE);
        paint::checkbox(cx, view, box_rect, (self.agree.get(), enabled))?;
        let ink = if enabled { TEXT } else { MUTED };
        let style = Style::new(12.5, 18.0, Face::Semibold, ink);
        let x = COL_X + CHECK_SIZE + 10.0;
        text::draw(
            cx,
            view,
            label,
            style,
            (x, CHECK_Y),
            COL_W - CHECK_SIZE - 10.0,
        )
        .map(|_| ())
    }
}

/// The hit rectangle of the agreement row.
#[must_use]
pub fn agreement_hit() -> Rect {
    Rect::new(COL_X, CHECK_Y - 2.0, COL_W, CHECK_SIZE + 4.0)
}

/// The hit rectangle of the scroll box.
#[must_use]
pub fn box_hit() -> Rect {
    BOX
}

/// The text style and the gaps before and after a block of `kind`.
fn block_style(kind: Kind) -> (Style, f32, f32) {
    match kind {
        Kind::Heading(1) => (Style::new(18.0, 24.0, Face::Bold, TEXT), 10.0, 6.0),
        Kind::Heading(2) => (Style::new(14.5, 20.0, Face::Bold, TEXT), 10.0, 4.0),
        Kind::Heading(_) => (Style::new(13.0, 18.0, Face::Bold, TEXT), 8.0, 2.0),
        Kind::Paragraph => (Style::new(12.5, 18.0, Face::Semibold, MUTED), 0.0, 8.0),
        Kind::Bullet => (Style::new(12.5, 18.0, Face::Semibold, MUTED), 0.0, 4.0),
    }
}

fn indent_of(kind: Kind) -> f32 {
    if kind == Kind::Bullet {
        BULLET_INDENT
    } else {
        0.0
    }
}
