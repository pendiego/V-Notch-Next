//! The Clipboard page's model as the Slint notch page (`notch_ui/pages/clipboard`) uses it. The page's state, its
//! search and store jobs, selection, Private lock, dialogs and panels stay here, exactly as the former painter used
//! them; this module only reads them into plain values ([`View`]) and exposes the actions a press, a key, the wheel or
//! a text edit makes, without any drawing, region or native popup involved.

use std::ops::Range;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use vnotch_core::clipboard::model::{
    ClipboardCapture, ClipboardEntry, ClipboardKind, ClipboardSearchCard, EntryId, UtcTicks,
};
use vnotch_core::clipboard::presentation::compute_age_bucket;
use vnotch_core::clipboard::tray_ui::apply_category_move;
use vnotch_core::foundation::particles::DustParticle;

pub(crate) use super::Focus;
use super::dust::TINTS;
use super::format::{
    age_label, approval_text, argb, ext_color, kind_color, kind_glyph, label_text,
};
pub(crate) use super::layout::{Button, Hit, MenuAction};
use super::layout::{CARD_LEFT, CARD_STEP, CARD_WIDTH, PAGE_WIDTH, STAGE_SIZE};
use super::{ClipboardPage, Dialog, Panel, SEARCH_DELAY, State, category_label, thumb_pixels};
use crate::clipboard_bitmaps::Bgra;
use crate::clipboard_feed::naming::MAX_LABEL_CHARS;
use crate::clipboard_feed::{Job, Prepared, ThumbKey};
use crate::i18n;
use crate::ticks::now_ticks;
use crate::widgets::input::{Key, KeyboardRequest};

/// Longest PIN and reset confirmation, in characters.
const SHORT_FIELD: usize = 6;
/// How much of its body a hidden sensitive card keeps: the old 12 DIP blur has no Slint equivalent, so the body fades.
const HIDDEN_FADE: f32 = 0.8;
/// The blur radius of a hidden sensitive card in DIPs (`DustOverlay::blur_radius`).
const FULL_BLUR: f32 = 12.0;

/// `PlayClipboardDropFeedback`: the outline flash fades in 250 ms (`TrayMotion.EaseOut`); the check stays 650 ms, then
/// fades in 180 ms, and springs in from 0.85 over the overshoot 1.035 to 1.0 (150 + 110 ms).
const DROP_GLOW_MS: f64 = 250.0;
const DROP_BADGE_HOLD_MS: f64 = 650.0;
const DROP_BADGE_FADE_MS: f64 = 180.0;

/// The flash opacity and the check's (opacity, scale) `elapsed` ms after a drop was stored; zeros once it is over.
fn drop_feedback(elapsed: Option<f64>) -> (f32, (f32, f32)) {
    use crate::easing::{Ease, TRAY_OUT};
    let Some(e) = elapsed.filter(|e| *e >= 0.0) else {
        return (0.0, (0.0, 1.0));
    };
    let glow = 1.0 - TRAY_OUT.apply(e / DROP_GLOW_MS);
    let fade = TRAY_OUT.apply((e - DROP_BADGE_HOLD_MS) / DROP_BADGE_FADE_MS);
    let opacity = if e < DROP_BADGE_HOLD_MS + DROP_BADGE_FADE_MS { 1.0 - fade } else { 0.0 };
    let scale = if e < 150.0 {
        0.85 + (1.035 - 0.85) * Ease::Bezier([0.2, 0.8, 0.25, 1.0]).apply(e / 150.0)
    } else {
        1.035 - 0.035 * Ease::Bezier([0.25, 1.0, 0.5, 1.0]).apply((e - 150.0) / 110.0)
    };
    (glow as f32, (opacity as f32, scale as f32))
}

/// The status toast: its text, its state glyph and its progress bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StatusView {
    /// The message.
    pub text: String,
    /// The state glyph: 0 none, 1 waiting, 2 sending, 3 sent, 4 warning, 5 failed.
    pub tone: i32,
    /// The bar's percent; -1 without a bar.
    pub progress: i32,
}

impl StatusView {
    fn of(toast: &super::Toast) -> Self {
        Self {
            text: toast.text.clone(),
            tone: toast.tone as i32,
            progress: toast.progress.map_or(-1, i32::from),
        }
    }
}

/// A category chip.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ChipView {
    /// The chip's name.
    pub label: String,
    /// The symbol's path data.
    pub icon: &'static str,
    /// Entries in the category.
    pub count: i32,
    /// The category shown.
    pub selected: bool,
}

/// One dust particle over a hidden sensitive card, relative to the top-left of the card's body.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DotView {
    /// Centre.
    pub x: f32,
    /// Centre.
    pub y: f32,
    /// Radius.
    pub r: f32,
    /// Red, green, blue and alpha.
    pub rgba: [u8; 4],
}

/// One card tile.
#[derive(Debug, Clone, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "one flag per card state the tile shows"
)]
pub(crate) struct CardView {
    /// The entry.
    pub id: EntryId,
    /// What the card holds.
    pub kind: ClipboardKind,
    /// The name under the body: a title, a first line, or the mask.
    pub label: String,
    /// The source application and the age.
    pub subtitle: String,
    /// A file's extension in capitals; empty for a folder and for other kinds.
    pub ext: String,
    /// The colour of the body's glow and symbol (red, green, blue, alpha).
    pub tint: [u8; 4],
    /// The symbol of a link, text or code card.
    pub icon: &'static str,
    /// The locale key of the type badge on the preview tile.
    pub badge: &'static str,
    /// The first lines of a code entry, for its preview tile; empty for every other card.
    pub excerpt: String,
    /// A sensitive entry: its tile shows a lock instead of its content.
    pub locked: bool,
    /// The card is part of the selection.
    pub selected: bool,
    /// The entry is pinned.
    pub pinned: bool,
    /// The copied badge shows.
    pub copied: bool,
    /// How much of the body shows: 1 whole, less while a sensitive card is hidden.
    pub fade: f32,
}

/// A dialog over the whole page.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum DialogView {
    /// None open.
    None,
    /// Delete or Empty tray confirmation.
    Delete {
        /// The question.
        text: String,
        /// The confirming button's label.
        confirm: String,
    },
    /// The new label editor.
    Label {
        /// Why the last attempt was refused.
        error: Option<String>,
        /// A save is running.
        busy: bool,
    },
}

/// A panel over the strip.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum PanelView {
    /// None open.
    None,
    /// The text or picture of an entry.
    Details {
        /// The entry.
        id: EntryId,
        /// Identifies the request whose reply filled the panel.
        ticket: u64,
        /// The text shown.
        text: String,
        /// A picture shows instead of the text.
        has_image: bool,
        /// The Show or Hide password button's label, for a sensitive entry.
        reveal: Option<String>,
        /// How far the text is scrolled.
        scroll: f32,
    },
    /// The category choices: each group's name and whether the entry is in it.
    Groups(Vec<(String, bool)>),
    /// Reset Private.
    Reset {
        /// DELETE was typed.
        ready: bool,
        /// The reset is running.
        busy: bool,
    },
}

/// The Private lock screen.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LockView {
    /// PIN characters typed.
    pub pin_chars: usize,
    /// A PIN exists: Forgot PIN is offered.
    pub forgot: bool,
    /// Change PIN is offered.
    pub back: bool,
    /// An unlock is running.
    pub busy: bool,
    /// Locked or Set a PIN.
    pub title: String,
    /// The hint line.
    pub hint: String,
}

/// Everything the page shows, read from the model.
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent facts the page shows; a state enum would only rename them"
)]
pub(crate) struct View {
    /// Which field holds the keyboard.
    pub focus: Focus,
    /// The category chips in the store's order.
    pub chips: Vec<ChipView>,
    /// `12 items` or `100+ items`.
    pub items_text: String,
    /// The no-matches message.
    pub no_results: String,
    /// The search text is not blank.
    pub searching: bool,
    /// Something is selected.
    pub has_selection: bool,
    /// Cards loaded.
    pub card_count: usize,
    /// Index of the first card in `cards`.
    pub first: usize,
    /// The cards near the viewport.
    pub cards: Vec<CardView>,
    /// Dust over hidden sensitive cards: the index of the card, and the particle.
    pub dust: Vec<(usize, DotView)>,
    /// The strip's scroll.
    pub card_scroll: f32,
    /// The chip row's scroll.
    pub chip_scroll: f32,
    /// The chip row's elastic stretch.
    pub chip_elastic: f32,
    /// The lock screen, while Private is locked.
    pub lock: Option<LockView>,
    /// The open dialog.
    pub dialog: DialogView,
    /// The open panel.
    pub panel: PanelView,
    /// The prompt for the first waiting large copy.
    pub approval: Option<String>,
    /// The status toast.
    pub status: Option<StatusView>,
    /// Something moves every frame: a scroll, a pending change, dust.
    pub animating: bool,
    /// Something changes on its own clock or waits for the store: the copied badge, the status toast, a search.
    pub timed: bool,
    /// A drag the history would take is over the notch.
    pub drop_hover: bool,
    /// The chip a taken drag is over, dimmed to 0.7 (`Category_DragOver`); -1 for none.
    pub drop_chip: i32,
    /// The confirmation flash of the outline, `0..=1`.
    pub drop_glow: f32,
    /// The opacity and scale of the confirmation check.
    pub drop_badge: (f32, f32),
}

/// A row of the card menu.
pub(crate) struct MenuRow {
    /// The command; `None` for a separator.
    pub action: Option<MenuAction>,
    /// The label.
    pub label: String,
    /// The symbol's path data.
    pub icon: &'static str,
}

/// The card menu for one card or the selection it belongs to.
pub(crate) struct MenuView {
    /// The entries the command acts on, in card order.
    pub ids: Vec<EntryId>,
    /// The rows.
    pub rows: Vec<MenuRow>,
    /// Left edge in page DIPs, beside the card.
    pub x: f32,
}

/// Why chip `key` refuses the drag (`GetCategoryRejectReason`).
fn category_reject_text(key: &str) -> String {
    i18n::tr(match key {
        "Images" => "clipboard.categoryOnlyImages",
        "Links" => "clipboard.categoryOnlyLinks",
        "Files" => "clipboard.categoryOnlyFiles",
        _ => "clipboard.categoryMismatch",
    })
}

/// The cards that intersect the strip scrolled to `offset`, of `count`.
pub(crate) fn visible_cards(offset: f32, count: usize) -> Range<usize> {
    let first = ((offset - (CARD_LEFT + CARD_WIDTH)) / CARD_STEP).floor() + 1.0;
    let end = ((offset + PAGE_WIDTH - CARD_LEFT) / CARD_STEP).ceil();
    let start = first.max(0.0) as usize;
    let end = (end.max(0.0) as usize).min(count);
    start.min(end)..end
}

/// The characters a field takes.
pub(crate) fn field_limit(field: Focus) -> usize {
    match field {
        Focus::Label => MAX_LABEL_CHARS,
        Focus::Pin | Focus::Reset => SHORT_FIELD,
        Focus::Search | Focus::None => usize::MAX,
    }
}

/// The locale key of a card's type badge: sensitive and Private entries read as private whatever they hold.
pub(crate) const fn badge_key(kind: ClipboardKind, private: bool) -> &'static str {
    if private {
        return "clipboard.badge.private";
    }
    match kind {
        ClipboardKind::Text => "clipboard.badge.text",
        ClipboardKind::Code => "clipboard.badge.code",
        ClipboardKind::Link => "clipboard.badge.link",
        ClipboardKind::Image => "clipboard.badge.image",
        ClipboardKind::Color => "clipboard.badge.color",
        ClipboardKind::File => "clipboard.badge.file",
    }
}

/// The first three lines of a code entry's preview; sensitive entries and other kinds have none.
fn excerpt(entry: &ClipboardEntry) -> String {
    if entry.kind != ClipboardKind::Code || entry.is_sensitive {
        return String::new();
    }
    let lines: Vec<&str> = entry.preview.lines().take(3).map(str::trim_end).collect();
    lines.join("\n")
}

fn dot_rgba(p: &DustParticle) -> [u8; 4] {
    let tint = TINTS[usize::from(p.tint_index) % TINTS.len()];
    [
        tint[0],
        tint[1],
        tint[2],
        (p.alpha * 255.0).clamp(0.0, 255.0) as u8,
    ]
}

fn subtitle(card: &ClipboardSearchCard) -> String {
    let entry = &card.entry;
    let source = if entry.is_personal {
        i18n::tr("clipboard.category.personal")
    } else if entry.source_app.is_empty() {
        i18n::tr("clipboard.source")
    } else {
        entry.source_app.clone()
    };
    // Against the clock now, not the search that made the card: the age keeps counting while the page stays open.
    let (bucket, value) = compute_age_bucket(now_ticks(), entry.copied_utc.0);
    let age = age_label(bucket, value);
    format!("{source} · {age}")
}

impl ClipboardPage {
    #[allow(
        clippy::too_many_lines,
        reason = "one straight read of a card's look; splitting would only scatter its inputs"
    )]
    fn card_view(
        &self,
        st: &State,
        card: &ClipboardSearchCard,
        now_ms: f64,
    ) -> (CardView, Vec<DotView>) {
        let entry = &card.entry;
        let id = entry.id;
        let ext = card.presentation.file_extension.trim_start_matches('.');
        let tint = match entry.kind {
            ClipboardKind::File => ext_color(ext),
            ClipboardKind::Color => argb(card.presentation.accent_argb),
            kind => kind_color(kind),
        };
        let (mut fade, mut dust) = (1.0, Vec::new());
        if entry.is_sensitive {
            let revealed = st.revealed.contains_key(&id);
            let blur = self.dust.borrow().blur_radius(id, revealed, now_ms);
            fade = 1.0 - HIDDEN_FADE * (blur / FULL_BLUR).clamp(0.0, 1.0);
            if let Some(particles) = self
                .dust
                .borrow_mut()
                .step(id, ((STAGE_SIZE, STAGE_SIZE), revealed, now_ms))
            {
                dust = particles
                    .iter()
                    .filter(|p| p.alpha > 0.01)
                    .map(|p| DotView {
                        x: p.x,
                        y: p.y,
                        r: p.radius,
                        rgba: dot_rgba(p),
                    })
                    .collect();
            }
        }
        let view = CardView {
            id,
            kind: entry.kind,
            label: label_text(st, card).to_owned(),
            subtitle: subtitle(card),
            ext: if entry.kind == ClipboardKind::File {
                ext.to_ascii_uppercase()
            } else {
                String::new()
            },
            tint: [tint.0, tint.1, tint.2, tint.3],
            icon: kind_glyph(entry.kind),
            badge: badge_key(entry.kind, entry.is_sensitive || entry.is_personal),
            excerpt: excerpt(entry),
            locked: entry.is_sensitive,
            selected: st.sel.contains(id),
            pinned: entry.is_pinned,
            copied: st.copied.is_some_and(|(x, _)| x == id),
            fade,
        };
        (view, dust)
    }

    fn lock_view(&self, st: &State) -> LockView {
        let has_passcode = self.feed.has_passcode();
        let step = if has_passcode {
            "clipboard.enterPin"
        } else if st.lock.first.is_none() {
            "clipboard.createStep"
        } else {
            "clipboard.confirmStep"
        };
        LockView {
            forgot: has_passcode,
            pin_chars: st.lock.pin.chars(),
            back: !has_passcode && st.lock.first.is_some(),
            busy: st.lock.busy,
            title: i18n::tr(if has_passcode {
                "clipboard.locked"
            } else {
                "clipboard.setPin"
            }),
            hint: st.lock.hint.clone().unwrap_or_else(|| i18n::tr(step)),
        }
    }

    fn dialog_view(st: &State) -> DialogView {
        match &st.dialog {
            None => DialogView::None,
            Some(Dialog::Delete { ids, empty_tray }) => DialogView::Delete {
                text: i18n::tr(if *empty_tray {
                    "clipboard.emptyTrayConfirm"
                } else {
                    "clipboard.deleteConfirm"
                })
                .replace("{0}", &ids.len().to_string()),
                confirm: i18n::tr(if *empty_tray {
                    "clipboard.emptyTray"
                } else {
                    "clipboard.delete"
                }),
            },
            Some(Dialog::Label { error, busy, .. }) => DialogView::Label {
                error: error.map(i18n::tr),
                busy: *busy,
            },
        }
    }

    #[allow(clippy::too_many_lines, reason = "one arm per panel")]
    fn panel_view(st: &State) -> PanelView {
        match &st.panel {
            None => PanelView::None,
            Some(Panel::Details {
                id,
                ticket,
                text,
                image,
                sensitive,
                scroll,
                ..
            }) => PanelView::Details {
                id: *id,
                ticket: *ticket,
                text: text.clone(),
                has_image: image.is_some(),
                reveal: sensitive.then(|| {
                    i18n::tr(if st.revealed.contains_key(id) {
                        "clipboard.hidePassword"
                    } else {
                        "clipboard.revealPassword"
                    })
                }),
                scroll: *scroll,
            },
            Some(Panel::Groups { selected, .. }) => PanelView::Groups(
                Self::group_ids(st)
                    .iter()
                    .map(|g| {
                        (
                            category_label(g, &st.labels),
                            selected.iter().any(|s| s.eq_ignore_ascii_case(g)),
                        )
                    })
                    .collect(),
            ),
            Some(Panel::Reset { confirm, busy }) => PanelView::Reset {
                ready: confirm.text().trim() == "DELETE",
                busy: *busy,
            },
        }
    }

    /// Reads everything the page shows. Dust particles advance by the time since the last view.
    #[allow(
        clippy::too_many_lines,
        reason = "one straight read of everything the page shows"
    )]
    pub(crate) fn slint_view(&self) -> View {
        let unlocked = self.feed.is_unlocked();
        let st = self.state.borrow();
        let now_ms = self.now_ms.get();
        let range = visible_cards(st.card_scroll.pos, st.cards.len());
        let mut cards = Vec::with_capacity(range.len());
        let mut dust = Vec::new();
        for (offset, card) in st.cards[range.clone()].iter().enumerate() {
            let (view, dots) = self.card_view(&st, card, now_ms);
            dust.extend(dots.into_iter().map(|dot| (range.start + offset, dot)));
            cards.push(view);
        }
        let count = if st.has_more {
            format!("{}+", st.cards.len())
        } else {
            st.cards.len().to_string()
        };
        let sensitive_shown = !dust.is_empty();
        let animating = st.card_scroll.last.is_some()
            || st.chip_scroll.last.is_some()
            || self.dirty.get()
            || sensitive_shown;
        let drop_hover = self.feed.drop_state().hover.load(Ordering::Acquire);
        let chip_over = self
            .feed
            .drop_state()
            .chip_over
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let drop_chip = chip_over
            .as_ref()
            .filter(|(_, ok)| *ok)
            .and_then(|(key, _)| st.chips.iter().position(|c| c.key.eq_ignore_ascii_case(key)))
            .map_or(-1, |i| i as i32);
        // The reject reason shows while the drag hovers the chip and goes with it.
        let reject = chip_over
            .as_ref()
            .filter(|(_, ok)| !*ok)
            .map(|(key, _)| StatusView {
                text: category_reject_text(key),
                tone: 4,
                progress: -1,
            });
        let (drop_glow, drop_badge) = drop_feedback(st.drop_flash.map(|at| now_ms - at));
        let timed = st.status.is_some()
            || st.copied.is_some()
            || st.awaiting.is_some()
            || st.search_due.is_some()
            || st.synced.is_none()
            || drop_hover
            || chip_over.is_some();
        let animating = animating || drop_glow > 0.0 || drop_badge.0 > 0.0;
        View {
            focus: st.focus,
            chips: st
                .chips
                .iter()
                .map(|c| ChipView {
                    label: c.label.clone(),
                    icon: c.icon,
                    count: c.count,
                    selected: st.category.eq_ignore_ascii_case(&c.key),
                })
                .collect(),
            items_text: i18n::tr("clipboard.itemCount").replace("{0}", &count),
            no_results: i18n::tr("clipboard.noResults").replace("{0}", st.query.text()),
            searching: !st.query.text().trim().is_empty(),
            has_selection: !st.sel.is_empty(),
            card_count: st.cards.len(),
            first: range.start,
            cards,
            dust,
            card_scroll: st.card_scroll.pos,
            chip_scroll: st.chip_scroll.pos,
            chip_elastic: st.chip_scroll.elastic,
            lock: st.is_personal_locked(unlocked).then(|| self.lock_view(&st)),
            dialog: Self::dialog_view(&st),
            panel: Self::panel_view(&st),
            approval: st
                .approvals
                .front()
                .map(|(capture, size)| approval_text(capture, *size)),
            status: reject.or_else(|| st.status.as_ref().map(|(t, _)| StatusView::of(t))),
            animating,
            drop_hover,
            drop_chip,
            drop_glow,
            drop_badge,
            timed,
        }
    }

    /// The text of `field` ("" when the dialog or panel it belongs to is not open).
    pub(crate) fn slint_field_text(&self, field: Focus) -> String {
        let st = self.state.borrow();
        match field {
            Focus::Search => st.query.text().to_owned(),
            Focus::Label => match &st.dialog {
                Some(Dialog::Label { name, .. }) => name.text().to_owned(),
                _ => String::new(),
            },
            Focus::Pin => st.lock.pin.text().to_owned(),
            Focus::Reset => match &st.panel {
                Some(Panel::Reset { confirm, .. }) => confirm.text().to_owned(),
                _ => String::new(),
            },
            Focus::None => String::new(),
        }
    }

    /// The user edited `field`: it takes `text` (already cut to its limit). Typing in the search clears the selection,
    /// scrolls the strip back and settles before the search runs; typing in the label clears its error.
    pub(crate) fn slint_set_field(&self, field: Focus, text: &str) -> bool {
        let mut st = self.state.borrow_mut();
        match field {
            Focus::Search => {
                let changed = st.query.set_text(text);
                if changed {
                    st.sel.clear();
                    st.card_scroll.jump(0.0);
                    st.search_due = Some(Instant::now() + SEARCH_DELAY);
                }
                changed
            }
            Focus::Label => match st.dialog.as_mut() {
                Some(Dialog::Label { name, error, .. }) => {
                    let changed = name.set_text(text);
                    if changed {
                        *error = None;
                    }
                    changed
                }
                _ => false,
            },
            Focus::Pin => st.lock.pin.set_text(text),
            Focus::Reset => match st.panel.as_mut() {
                Some(Panel::Reset { confirm, .. }) => confirm.set_text(text),
                _ => false,
            },
            Focus::None => false,
        }
    }

    /// A field gained (`gained`) or lost the keyboard.
    pub(crate) fn slint_focus(&self, field: Focus, gained: bool) {
        let mut st = self.state.borrow_mut();
        if gained {
            st.focus = field;
            drop(st);
            self.keyboard.set(Some(KeyboardRequest::Acquire));
        } else if st.focus == field {
            st.focus = Focus::None;
        }
    }

    /// Whether a field holds the keyboard.
    pub(crate) fn slint_typing(&self) -> bool {
        self.state.borrow().focus != Focus::None
    }

    /// Replies, the search, scroll animation and timeouts for the next view.
    pub(crate) fn slint_frame(&self) {
        self.dirty.set(false);
        self.prepare_frame();
    }

    /// Replies and the cache release after a hidden spell, without a view.
    pub(crate) fn slint_poll(&self) {
        self.poll();
        let mut st = self.state.borrow_mut();
        if st
            .hidden_at
            .is_some_and(|at| at.elapsed() >= super::CACHE_RELEASE)
        {
            st.hidden_at = None;
            drop(st);
            self.feed.send(Job::TrimCaches);
        }
    }

    /// A press on `hit`; a press elsewhere than the search ends the typing in it.
    pub(crate) fn slint_press(&self, hit: Hit) {
        {
            let mut st = self.state.borrow_mut();
            if st.focus == Focus::Search {
                st.focus = Focus::None;
            }
        }
        self.act(hit);
        self.dirty.set(true);
    }

    /// Opens the menu of card `id`: the card joins the selection unless it is part of it (`PopulateCardMenu`).
    pub(crate) fn slint_open_menu(&self, id: EntryId) -> Option<MenuView> {
        let mut st = self.state.borrow_mut();
        if !st.sel.contains(id) {
            st.sel.set_single(id);
        }
        let ids = st.sel.ordered(&st.card_ids());
        let index = st.cards.iter().position(|c| c.entry.id == id)?;
        let card_left = super::layout::card_left(index, st.card_scroll.pos);
        let right = card_left + CARD_WIDTH + 6.0;
        let width = super::actions::MENU_WIDTH;
        let x = if right + width <= PAGE_WIDTH - 4.0 {
            right
        } else {
            card_left - width - 6.0
        };
        let rows = super::menu::build_rows(&st, &ids)
            .into_iter()
            .map(|row| match row {
                super::menu::Row::Separator => MenuRow {
                    action: None,
                    label: String::new(),
                    icon: "",
                },
                super::menu::Row::Item(action, label, icon) => MenuRow {
                    action: Some(action),
                    label,
                    icon,
                },
            })
            .collect();
        Some(MenuView {
            ids,
            rows,
            x: x.max(4.0),
        })
    }

    /// Runs the menu command `action` on `ids`.
    pub(crate) fn slint_menu_action(&self, action: MenuAction, ids: Vec<EntryId>) {
        self.menu_action(action, ids);
        self.dirty.set(true);
    }

    /// A card shortcut (`Cards_KeyDown`).
    pub(crate) fn slint_card_key(&self, key: Key) {
        self.card_key(key);
        self.dirty.set(true);
    }

    /// Escape: closes the topmost dialog, panel, prompt or the search text. Returns whether the notch should
    /// collapse, which the Slint host cannot do for a page yet.
    pub(crate) fn slint_escape(&self) -> bool {
        self.escape();
        self.dirty.set(true);
        self.take_collapse()
    }

    /// The wheel over the chip row (`area` 0), the strip or a panel (1) or a dialog (2), `steps` notches up.
    pub(crate) fn slint_wheel(&self, area: i32, steps: f32) {
        let (x, y) = match area {
            0 => (PAGE_WIDTH / 2.0, super::layout::CHIP_TOP + 4.0),
            _ => (PAGE_WIDTH / 2.0, super::layout::ZONE.1 + 4.0),
        };
        self.wheel(x, y, steps);
        self.dirty.set(true);
    }

    /// The chip row is at `pos` now.
    pub(crate) fn slint_chip_pos(&self) -> f32 {
        self.state.borrow().chip_scroll.pos
    }

    /// Drags the chip row to `requested`; past either end it stretches.
    pub(crate) fn slint_drag_chips(&self, requested: f32) {
        self.drag_chips(requested);
    }

    /// Scrolls the chip row by `delta` DIPs, stopping at its ends (the auto-scroll of a chip drag).
    pub(crate) fn slint_scroll_chips(&self, delta: f32) {
        let mut st = self.state.borrow_mut();
        let to = (st.chip_scroll.pos + delta).clamp(0.0, st.chip_scroll.max);
        st.chip_scroll.jump(to);
    }

    /// The key of chip `index`.
    pub(crate) fn slint_chip_key(&self, index: usize) -> Option<String> {
        self.state.borrow().chips.get(index).map(|c| c.key.clone())
    }

    /// How many chips the row holds.
    pub(crate) fn slint_chip_count(&self) -> usize {
        self.state.borrow().chips.len()
    }

    /// Moves chip `from` in front of chip `before` (the end for `None`): the row shows the new order at once
    /// and the store saves it (`CommitCategoryReorderAsync`). Returns the chip's new index when it moved.
    pub(crate) fn slint_move_chip(&self, from: usize, before: Option<usize>) -> Option<usize> {
        let mut st = self.state.borrow_mut();
        let keys: Vec<String> = st.chips.iter().map(|c| c.key.clone()).collect();
        let id = keys.get(from)?.clone();
        let before_id = before.and_then(|b| keys.get(b)).map(String::as_str);
        let mut order = keys.clone();
        if !apply_category_move(&mut order, &id, before_id) {
            return None;
        }
        st.chips
            .sort_by_key(|c| order.iter().position(|k| *k == c.key));
        st.order_pending += 1;
        st.order_override = Some(order.clone());
        drop(st);
        self.feed.send(Job::SetCategoryOrder(order.clone()));
        self.dirty.set(true);
        order.iter().position(|k| *k == id)
    }

    /// The row of chips is `width` DIPs wide, which is how far it scrolls.
    pub(crate) fn slint_chips_width(&self, width: f32) {
        self.state.borrow_mut().chips_width = width.max(0.0);
    }

    /// The details text is `extent` DIPs taller than the panel; the scroll stays inside it.
    pub(crate) fn slint_details_extent(&self, extent: f32) {
        if let Some(Panel::Details { scroll, .. }) = self.state.borrow_mut().panel.as_mut() {
            *scroll = scroll.min(extent.max(0.0));
        }
    }

    /// The picture of the open details panel, for the page to upload.
    pub(crate) fn slint_details_image(&self) -> Option<Bgra> {
        match &self.state.borrow().panel {
            Some(Panel::Details { image, .. }) => image.clone(),
            _ => None,
        }
    }

    /// Asks the store for the data to drag `id` (and its selection) out.
    pub(crate) fn slint_begin_drag_out(&self, id: EntryId) {
        self.begin_drag_out(id);
    }

    /// The prepared data of a requested drag, once it arrived.
    pub(crate) fn slint_take_drag(&self) -> Option<Prepared> {
        self.state.borrow_mut().pending_drag.take()
    }

    /// Runs the OLE drag of `prepared` while the button is held.
    pub(crate) fn slint_run_drag(&self, prepared: Prepared) {
        self.run_drag(prepared);
    }

    /// The cache key of the thumbnail of `id` at `scale`.
    pub(crate) fn slint_thumb_key(id: EntryId, scale: f32) -> ThumbKey {
        let (width, height, radius) = thumb_pixels(scale);
        ThumbKey::Image {
            id,
            width,
            height,
            radius,
        }
    }

    /// Asks the store worker to decode a thumbnail.
    pub(crate) fn slint_request_thumb(&self, key: ThumbKey) {
        self.feed.send(Job::Thumb(key));
    }

    /// The thumbnails the worker decoded since the last call.
    pub(crate) fn slint_take_thumbs(&self) -> Vec<(ThumbKey, Option<Bgra>)> {
        self.thumbs.borrow_mut().take_ready()
    }

    /// Whether the history is open and a search for what the page shows is not pending.
    pub(crate) fn slint_settled(&self) -> bool {
        let st = self.state.borrow();
        st.synced.is_some() && st.awaiting.is_none()
    }

    /// Fixture only (offscreen snapshots): the ids of the cards loaded.
    pub(crate) fn slint_card_ids(&self) -> Vec<EntryId> {
        self.state.borrow().card_ids()
    }

    /// Fixture only: the index of the chip of category `key`.
    pub(crate) fn slint_chip_index(&self, key: &str) -> Option<usize> {
        self.state.borrow().chips.iter().position(|c| c.key == key)
    }

    /// Fixture only: selects `ids`.
    pub(crate) fn slint_select(&self, ids: &[EntryId]) {
        let mut st = self.state.borrow_mut();
        st.sel.clear();
        if let Some((first, rest)) = ids.split_first() {
            st.sel.set_single(*first);
            let all = st.card_ids();
            for id in rest {
                st.sel.click(
                    &all,
                    *id,
                    super::selection::Mods {
                        control: true,
                        shift: false,
                        any: true,
                    },
                );
            }
        }
    }

    /// Fixture only: queues a large copy for approval.
    pub(crate) fn slint_fixture_approval(&self, path: &str, size: i64) {
        self.request_approval(
            Box::new(ClipboardCapture {
                copied_utc: UtcTicks(now_ticks()),
                file_paths: vec![path.to_owned()],
                ..ClipboardCapture::default()
            }),
            size,
        );
    }

    /// Fixture only: shows `message` in the status toast.
    pub(crate) fn slint_fixture_status(&self, message: &str) {
        self.state.borrow_mut().show_status(message.to_owned());
    }

    /// Fixture only: imports `capture` as a copy would.
    pub(crate) fn slint_fixture_import(&self, capture: ClipboardCapture) {
        self.feed.send(Job::Import(Box::new(capture), true));
        std::thread::sleep(Duration::from_millis(150));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_strip_lists_only_the_cards_in_view() {
        // Card i spans 20 + 150 i - offset .. + 136 of a 620 wide strip.
        assert_eq!(visible_cards(0.0, 100), 0..4);
        assert_eq!(visible_cards(0.0, 3), 0..3);
        // Card 0 ends at 20 + 136 - 156 = 0 and is gone; card 5 starts at 614.
        assert_eq!(visible_cards(156.0, 100), 1..6);
        assert_eq!(visible_cards(155.0, 100), 0..6);
        assert!(visible_cards(10_000.0, 3).is_empty());
        assert!(visible_cards(0.0, 0).is_empty());
    }

    #[test]
    fn every_card_in_the_range_touches_the_strip() {
        for tenths in 0..6000 {
            let offset = tenths as f32 / 10.0;
            let range = visible_cards(offset, 40);
            for i in 0..40usize {
                let left = CARD_LEFT + i as f32 * CARD_STEP - offset;
                let shown = left + CARD_WIDTH > 0.0 && left < PAGE_WIDTH;
                assert_eq!(range.contains(&i), shown, "card {i} at offset {offset}");
            }
        }
    }

    #[test]
    fn badges_follow_the_kind_and_private_entries_read_as_private() {
        assert_eq!(
            badge_key(ClipboardKind::Text, true),
            "clipboard.badge.private"
        );
        assert_eq!(
            badge_key(ClipboardKind::Link, false),
            "clipboard.badge.link"
        );
        assert_eq!(
            badge_key(ClipboardKind::Code, false),
            "clipboard.badge.code"
        );
    }

    #[test]
    fn only_a_plain_code_entry_has_an_excerpt() {
        let mut entry = ClipboardEntry {
            kind: ClipboardKind::Code,
            preview: "fn main() {\n    run();\n}\nextra".to_owned(),
            ..ClipboardEntry::default()
        };
        assert_eq!(excerpt(&entry), "fn main() {\n    run();\n}");
        entry.is_sensitive = true;
        assert_eq!(excerpt(&entry), "");
        entry.is_sensitive = false;
        entry.kind = ClipboardKind::Text;
        assert_eq!(excerpt(&entry), "");
    }

    #[test]
    fn fields_have_their_old_limits() {
        assert_eq!(field_limit(Focus::Pin), 6);
        assert_eq!(field_limit(Focus::Reset), 6);
        assert_eq!(field_limit(Focus::Label), MAX_LABEL_CHARS);
        assert_eq!(field_limit(Focus::Search), usize::MAX);
    }
}
