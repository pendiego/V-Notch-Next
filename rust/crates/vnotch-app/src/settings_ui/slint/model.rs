//! View model of the Slint settings window: plain Rust values built from the [`Ui`] state, with no
//! Slint types, so the layout rules and texts are unit-testable. The session bridge turns these into
//! Slint properties.

use vnotch_core::settings::model::NotchSettings;

use super::super::edit::{self, NAV_TABS};
use super::super::live;
use super::super::pages::{self, PAGES};
use super::super::rowtext;
use super::super::schema::{Confirm, Control, Row, TextKind, Tone};
use super::super::search::Entry;
use super::super::ui::{FOOTER_ENTRY, Focus, Ui};
use super::super::{has_tr, tr_fmt};
use crate::i18n::tr;

/// Sidebar groups start at these pages: a divider goes above each.
const NAV_GROUP_STARTS: [&str; 2] = ["behavior", "updates"];

/// One item of a page's layout: a full-width row, or two rows side by side.
#[derive(Clone, PartialEq, Debug)]
pub enum Shape {
    /// A row spanning the content width.
    Wide(Entry),
    /// Rows laid out in two columns, `(left, right)`.
    Pair(Vec<Entry>, Vec<Entry>),
}

/// Editor kind of a row, one per [`Control`] variant (text splits by [`TextKind`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Section,
    Note,
    Warning,
    Toggle,
    Slider,
    Choice,
    Radio,
    Text,
    Hotkey,
    Color,
    Secret,
    Accent,
    NavTabs,
    Order,
    Presets,
    Button,
    Status,
}

/// A secondary line under a row: status, hint or notice.
#[derive(Clone, PartialEq, Debug)]
pub struct Line {
    pub text: String,
    pub tone: Tone,
}

/// One entry of a list row (nav tabs, reorderable tokens, presets).
#[derive(Clone, PartialEq, Debug, Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent item flags: status tone, check, selection, lock and divider"
)]
pub struct Item {
    pub title: String,
    pub detail: String,
    pub status: String,
    pub status_accent: bool,
    pub checked: bool,
    pub selected: bool,
    pub locked: bool,
    pub separator_after: bool,
}

/// Everything one row shows. Fields not used by its [`Kind`] keep their empty values.
#[derive(Clone, PartialEq, Debug)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent row flags: enablement, indent, fold, toggle, focus, reveal and primary"
)]
pub struct RowView {
    pub entry: Entry,
    pub kind: Kind,
    pub enabled: bool,
    pub child: bool,
    /// Label (upper-cased for sections); the paragraph for notes and warnings.
    pub label: String,
    /// Translated badge, empty for none.
    pub badge: String,
    /// Status, hint and notice lines (empty for notes and warnings).
    pub lines: Vec<Line>,
    /// Section: may be folded (not a page's first heading, not searching).
    pub foldable: bool,
    /// Section: its rows are hidden.
    pub folded: bool,
    /// Section: how many rows it holds.
    pub count: usize,
    /// Toggle and radio: on state.
    pub on: bool,
    /// Radio: the `(off, on)` labels; choice: the option labels.
    pub options: Vec<String>,
    /// Slider: displayed value and its bounds.
    pub value: f64,
    pub min: f64,
    pub max: f64,
    /// Slider: formatted value (`50%`, `Auto`).
    pub value_text: String,
    /// Choice and accent: selected index.
    pub selected: usize,
    /// Text kinds: the shown text, whether it has keyboard focus, placeholder and reveal state.
    pub text: String,
    pub focused: bool,
    pub placeholder: String,
    pub revealed: bool,
    /// Accent: swatch colours in order.
    pub swatches: Vec<(u8, u8, u8)>,
    /// Button: caption and primary style.
    pub caption: String,
    pub primary: bool,
    /// List kinds: items in display order.
    pub items: Vec<Item>,
}

/// One sidebar page entry.
#[derive(Clone, PartialEq, Debug)]
pub struct NavView {
    pub label: String,
    pub tooltip: String,
    pub icon: &'static str,
    pub customized: bool,
    pub divider_before: bool,
}

/// The restart-required banner.
#[derive(Clone, PartialEq, Debug)]
pub struct BannerView {
    pub title: String,
    pub message: String,
    pub later: String,
    pub restart_now: String,
}

/// The confirmation dialog.
#[derive(Clone, PartialEq, Debug)]
pub struct DialogView {
    pub title: String,
    pub message: String,
    pub detail: String,
    pub danger: bool,
    pub cancel: String,
    pub confirm: String,
}

/// One foldable section of the current page, as a sidebar sub-item.
#[derive(Clone, PartialEq, Debug)]
pub struct SectionLink {
    pub label: String,
    /// Row of the heading in its page.
    pub row: usize,
}

/// Window chrome: header, sidebar, search, footer, banners and dialogs.
#[derive(Clone, PartialEq, Debug)]
pub struct Chrome {
    pub title: String,
    pub subtitle: String,
    pub subtitle_tone: Tone,
    pub dirty: bool,
    pub unsaved_label: String,
    pub nav: Vec<NavView>,
    /// The page's foldable sections shown under its sidebar entry; empty while searching.
    pub sections: Vec<SectionLink>,
    /// Selected page index, or `-1` while searching.
    pub page: i32,
    pub query: String,
    pub search_placeholder: String,
    pub empty_search: bool,
    pub empty_title: String,
    pub empty_query: String,
    pub empty_hint: String,
    pub clear_label: String,
    pub banner: Option<BannerView>,
    pub dialog: Option<DialogView>,
    pub reset_label: String,
    pub apply_label: String,
    pub save_label: String,
    pub apply_enabled: bool,
    pub brand: String,
    pub version: String,
    pub quit_label: String,
    /// The accent's hover variant.
    pub accent_strong: (u8, u8, u8),
}

/// Rows of the current view as alternating full-width and paired items.
pub fn shapes(ui: &Ui) -> Vec<Shape> {
    let rows: Vec<Entry> = ui
        .entries()
        .into_iter()
        .filter(|e| shown_row(ui, *e))
        .collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < rows.len() {
        if !rows[i].row().pairable() {
            out.push(Shape::Wide(rows[i]));
            i += 1;
            continue;
        }
        let mut end = i;
        while end < rows.len() && rows[end].row().pairable() {
            end += 1;
        }
        if end - i == 1 {
            out.push(Shape::Wide(rows[i]));
        } else {
            let run = &rows[i..end];
            let left = run.iter().copied().step_by(2).collect();
            let right = run.iter().copied().skip(1).step_by(2).collect();
            out.push(Shape::Pair(left, right));
        }
        i = end;
    }
    out
}

/// A status row without text is hidden (the rest of the page keeps its rhythm).
fn shown_row(ui: &Ui, entry: Entry) -> bool {
    let row = entry.row();
    match row.control {
        Control::Status(f) => f(&ui.draft).is_some() || !row.label.trim().is_empty(),
        _ => true,
    }
}

/// What a block holds.
#[derive(Clone, PartialEq, Debug)]
#[allow(
    clippy::large_enum_variant,
    reason = "a row is stored inline: boxing it would add a pointer chase per row"
)]
pub enum Body {
    /// A full-width row.
    Wide(RowView),
    /// Two columns of rows, `(left, right)`.
    Pair(Vec<RowView>, Vec<RowView>),
}

/// Where a block sits in a run of consecutive cards, which are drawn as one rounded group.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Seat {
    /// Not a card: a section heading, note or warning.
    Free,
    /// A card between two non-cards.
    Lone,
    First,
    Middle,
    Last,
}

/// One block of the page with the view of every row it holds.
#[derive(Clone, PartialEq, Debug)]
pub struct Block {
    pub body: Body,
    pub seat: Seat,
}

impl Body {
    /// Headings, notes and warnings are plain text; every other row, and every pair, is a card.
    fn is_card(&self) -> bool {
        match self {
            Self::Wide(v) => !matches!(v.kind, Kind::Section | Kind::Note | Kind::Warning),
            Self::Pair(..) => true,
        }
    }
}

/// The seat of each block, given whether it is a card.
fn seats(cards: &[bool]) -> Vec<Seat> {
    let mut out = Vec::with_capacity(cards.len());
    let mut i = 0;
    while i < cards.len() {
        if !cards[i] {
            out.push(Seat::Free);
            i += 1;
            continue;
        }
        let run = cards[i..].iter().take_while(|c| **c).count();
        for k in 0..run {
            out.push(match (run, k) {
                (1, _) => Seat::Lone,
                (_, 0) => Seat::First,
                (n, k) if k + 1 == n => Seat::Last,
                _ => Seat::Middle,
            });
        }
        i += run;
    }
    out
}

/// The blocks of the current page, in order. All rows read one scratch copy of the draft.
pub fn blocks(ui: &Ui) -> Vec<Block> {
    let mut scratch = ui.draft.clone();
    let mut view = |entry| row_view_in(ui, &mut scratch, entry);
    let bodies: Vec<Body> = shapes(ui)
        .into_iter()
        .map(|shape| match shape {
            Shape::Wide(entry) => Body::Wide(view(entry)),
            Shape::Pair(left, right) => Body::Pair(
                left.into_iter().map(&mut view).collect(),
                right.into_iter().map(&mut view).collect(),
            ),
        })
        .collect();
    let seats = seats(&bodies.iter().map(Body::is_card).collect::<Vec<_>>());
    bodies
        .into_iter()
        .zip(seats)
        .map(|(body, seat)| Block { body, seat })
        .collect()
}

/// The ordinal of each block among the page's section links: `Some` for a foldable heading.
pub fn section_ordinals(blocks: &[Block]) -> Vec<i32> {
    let mut next = 0;
    blocks
        .iter()
        .map(|b| match &b.body {
            Body::Wide(v) if v.kind == Kind::Section && v.foldable => {
                next += 1;
                next - 1
            }
            _ => -1,
        })
        .collect()
}

/// The view of one row. Edit getters need a mutable draft, so the caller passes a scratch copy.
#[allow(
    clippy::too_many_lines,
    reason = "one match arm per control kind, kept together"
)]
fn row_view_in(ui: &Ui, scratch: &mut NotchSettings, entry: Entry) -> RowView {
    let row: &Row = entry.row();
    let focused = ui.focus == Focus::Field(entry);
    let mut view = RowView {
        entry,
        kind: kind_of(row.control),
        enabled: ui.enabled(entry),
        child: row.child,
        label: rowtext::label_text(ui, entry),
        badge: rowtext::shown_badge(row, &ui.draft).map_or_else(String::new, tr),
        lines: Vec::new(),
        foldable: false,
        folded: false,
        count: 0,
        on: false,
        options: Vec::new(),
        value: 0.0,
        min: 0.0,
        max: 0.0,
        value_text: String::new(),
        selected: 0,
        text: String::new(),
        focused,
        placeholder: row.placeholder.map_or_else(
            || hotkey_placeholder(row.control, focused),
            tr,
        ),
        revealed: ui.revealed.contains(&entry),
        swatches: Vec::new(),
        caption: String::new(),
        primary: false,
        items: Vec::new(),
    };
    if !matches!(
        row.control,
        Control::Note | Control::Warning | Control::Section
    ) {
        view.lines = rowtext::secondary(ui, entry)
            .into_iter()
            .map(|(text, tone)| Line { text, tone })
            .collect();
    }
    match row.control {
        Control::Section => {
            view.label = view.label.to_uppercase();
            view.foldable = ui.foldable(entry);
            view.folded = ui.folded(entry);
            view.count = ui.section_len(entry);
        }
        Control::Note | Control::Warning | Control::Status(_) => {}
        Control::Toggle { .. } => {
            view.on = edit::toggled(row, scratch);
        }
        Control::Radio(field, off, on) => {
            view.on = *field(scratch);
            view.selected = usize::from(view.on);
            view.options = vec![tr(off), tr(on)];
        }
        Control::Slider(num, range) => {
            view.value = edit::displayed(num, range, scratch);
            view.min = range.min;
            view.max = range.max;
            view.value_text = rowtext::slider_text(view.value, range);
        }
        Control::Choice(..) => {
            let choices = edit::options(row, &ui.draft);
            view.selected = edit::selected_index(&choices, &edit::choice_value(row, scratch));
            view.options = choices.into_iter().map(|c| c.label).collect();
        }
        Control::Text(..) | Control::Secret(_) => {
            view.text = if focused {
                ui.field.text().to_owned()
            } else {
                edit::text_value(row, scratch)
            };
        }
        Control::Accent => {
            // The Default swatch is the draft theme's own accent.
            let themes = crate::theme::PALETTES;
            let theme = themes
                .iter()
                .find(|p| p.id.eq_ignore_ascii_case(&ui.draft.theme))
                .unwrap_or(&themes[0]);
            view.swatches = edit::ACCENTS.iter().map(|(_, rgb)| *rgb).collect();
            view.swatches[0] = (theme.accent.0, theme.accent.1, theme.accent.2);
            view.selected = edit::accent_index(&ui.draft.accent_color);
        }
        Control::NavTabs => {
            view.items = edit::nav_tab_order(&ui.draft)
                .into_iter()
                .enumerate()
                .map(|(i, token)| Item {
                    title: NAV_TABS
                        .iter()
                        .find(|(k, _)| k.eq_ignore_ascii_case(&token))
                        .map_or_else(|| token.clone(), |(_, key)| tr(key)),
                    checked: edit::nav_tab_visible(&ui.draft, &token),
                    locked: edit::is_last_visible_tab(&ui.draft, &token),
                    selected: i == ui.selected_item(entry),
                    ..Item::default()
                })
                .collect();
        }
        Control::Order(list) => {
            view.items = (list.items)(&ui.draft)
                .into_iter()
                .enumerate()
                .map(|(i, token)| Item {
                    title: (list.label)(&token),
                    detail: (list.detail)(&token),
                    selected: i == ui.selected_item(entry),
                    ..Item::default()
                })
                .collect();
        }
        Control::Presets => {
            let active = ui.presets.as_ref().map_or(-1, |p| p.active_selection);
            view.enabled &= ui.presets.is_some();
            view.items = rowtext::preset_copies(ui)
                .into_iter()
                .map(|copy| {
                    let is_active = copy.id == active;
                    let (status, status_accent) = if is_active {
                        (tr("settings.performance.preset.active"), true)
                    } else if copy.id == -2 {
                        (tr("settings.performance.preset.rollback"), false)
                    } else {
                        (String::new(), false)
                    };
                    Item {
                        title: copy.title,
                        detail: copy.description,
                        status,
                        status_accent,
                        selected: is_active,
                        separator_after: copy.id == -2,
                        ..Item::default()
                    }
                })
                .collect();
        }
        Control::Button(b) => {
            view.caption = rowtext::caption(&b, &ui.draft);
            view.primary = b.primary;
        }
    }
    view
}

fn kind_of(control: Control) -> Kind {
    match control {
        Control::Section => Kind::Section,
        Control::Note => Kind::Note,
        Control::Warning => Kind::Warning,
        Control::Toggle { .. } => Kind::Toggle,
        Control::Slider(..) => Kind::Slider,
        Control::Choice(..) => Kind::Choice,
        Control::Radio(..) => Kind::Radio,
        Control::Text(_, TextKind::Plain) => Kind::Text,
        Control::Text(_, TextKind::Hotkey) => Kind::Hotkey,
        Control::Text(_, TextKind::Color) => Kind::Color,
        Control::Secret(_) => Kind::Secret,
        Control::Accent => Kind::Accent,
        Control::NavTabs => Kind::NavTabs,
        Control::Order(_) => Kind::Order,
        Control::Presets => Kind::Presets,
        Control::Button(_) => Kind::Button,
        Control::Status(_) => Kind::Status,
    }
}

/// The window chrome, from the current state.
#[allow(
    clippy::too_many_lines,
    reason = "straight-line assembly of the window chrome"
)]
pub fn chrome(ui: &Ui) -> Chrome {
    let searching = ui.searching();
    let (subtitle, subtitle_tone) = match ui.notice(FOOTER_ENTRY) {
        Some(n) => (n.text.clone(), n.tone),
        None if has_tr("settings.header.subtitle") => (tr("settings.header.subtitle"), Tone::Muted),
        None => (String::new(), Tone::Muted),
    };
    let customized = edit::unsaved_pages(&mut ui.draft.clone(), &mut live::baseline());
    let changed = tr("settings.sidebar.changed");
    let nav = PAGES
        .iter()
        .enumerate()
        .map(|(i, page)| {
            let is_customized = customized.get(i) == Some(&true);
            let mut tooltip = tr(page.tooltip);
            if is_customized {
                tooltip = format!("{tooltip}\n{changed}");
            }
            NavView {
                label: tr(page.label),
                tooltip,
                icon: pages::icon(page.id),
                customized: is_customized,
                divider_before: i > 0 && NAV_GROUP_STARTS.contains(&page.id),
            }
        })
        .collect();
    let query = ui.query.text().to_owned();
    let empty_search = searching && ui.entries().is_empty();
    let (_, accent_strong) = edit::accent_rgb(&ui.draft.accent_color);
    Chrome {
        title: if searching {
            tr("settings.searching")
        } else {
            tr(PAGES[ui.page].label)
        },
        subtitle,
        subtitle_tone,
        dirty: ui.dirty(),
        unsaved_label: tr("settings.unsaved"),
        nav,
        sections: section_links(ui),
        page: if searching { -1 } else { ui.page as i32 },
        empty_query: format!("“{query}”"),
        query,
        search_placeholder: tr("settings.searchPlaceholder"),
        empty_search,
        empty_title: tr("settings.search.noResults"),
        empty_hint: tr("settings.search.emptyHint"),
        clear_label: tr("settings.search.clear"),
        banner: ui.restart_banner.then(|| BannerView {
            title: tr("settings.restartBanner.title"),
            message: tr("settings.restartBanner.message"),
            later: tr("settings.restartBanner.later"),
            restart_now: tr("settings.restartBanner.restartNow"),
        }),
        dialog: ui.confirm.as_ref().map(|p| dialog_view(p.confirm)),
        reset_label: tr("settings.btn.reset"),
        apply_label: tr("settings.btn.apply"),
        save_label: tr("settings.btn.save"),
        apply_enabled: ui.dirty(),
        brand: vnotch_core::branding::DISPLAY_NAME.to_owned(),
        version: tr_fmt("settings.buildVersion", &[env!("VNOTCH_APP_VERSION")]),
        quit_label: tr("settings.quit"),
        accent_strong,
    }
}

/// The visible foldable headings of the page; none while searching.
fn section_links(ui: &Ui) -> Vec<SectionLink> {
    if ui.searching() {
        return Vec::new();
    }
    (1..PAGES[ui.page].rows.len())
        .map(|row| Entry { page: ui.page, row })
        .filter(|e| matches!(e.row().control, Control::Section) && ui.visible(*e))
        .map(|e| SectionLink {
            label: rowtext::label_text(ui, e),
            row: e.row,
        })
        .collect()
}

fn dialog_view(confirm: Confirm) -> DialogView {
    let detail = match confirm.detail {
        None => String::new(),
        Some(d) if d.starts_with("https://") => d.to_owned(),
        Some(d) => tr(d),
    };
    DialogView {
        title: tr(confirm.title),
        message: tr(confirm.message),
        detail,
        danger: confirm.danger,
        cancel: tr("dialog.cancel"),
        confirm: tr("dialog.confirm"),
    }
}

/// What an empty shortcut box says: how to fill it while it listens, "None" otherwise.
fn hotkey_placeholder(control: Control, focused: bool) -> String {
    match control {
        Control::Text(_, TextKind::Hotkey) if focused => tr("settings.hotkey.press"),
        Control::Text(_, TextKind::Hotkey) => tr("settings.hotkey.none"),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::live;
    use super::super::super::pages::{PAGES, index_of};
    use super::*;

    fn ui_on(page: &str) -> Ui {
        let index = index_of(page).expect("page exists");
        Ui::new(index, live::baseline(), std::ptr::null_mut())
    }

    fn pairs_of(ui: &Ui) -> Vec<(Vec<Entry>, Vec<Entry>)> {
        shapes(ui)
            .into_iter()
            .filter_map(|s| match s {
                Shape::Pair(l, r) => Some((l, r)),
                Shape::Wide(_) => None,
            })
            .collect()
    }

    #[test]
    fn appearance_pairs_group_toggles_and_size_sliders() {
        let ui = ui_on("appearance");
        let label = |e: &Entry| e.row().label;
        let keys = |v: &[Entry]| v.iter().map(label).collect::<Vec<_>>();
        let pairs = pairs_of(&ui);
        let (left, right) = &pairs[0];
        assert_eq!((keys(left), keys(right)), (vec!["settings.pillShowLine"], vec!["settings.dynamicIslandMode"]));
        let (left, right) = &pairs[1];
        assert_eq!(
            (keys(left), keys(right)),
            (
                vec!["settings.width", "settings.pillRadius"],
                vec!["settings.height"]
            )
        );
    }

    #[test]
    fn island_mode_keeps_the_toggles_paired_with_its_sliders_below() {
        let mut ui = ui_on("appearance");
        ui.draft.enable_dynamic_island_mode = true;
        let keys = |v: &[Entry]| v.iter().map(|e| e.row().label).collect::<Vec<_>>();
        let shapes = shapes(&ui);
        let at = shapes
            .iter()
            .position(|s| matches!(s, Shape::Pair(l, _) if l[0].row().label == "settings.pillShowLine"))
            .expect("the line toggle opens a pair");
        let Shape::Pair(left, right) = &shapes[at] else { unreachable!() };
        assert_eq!((keys(left), keys(right)), (vec!["settings.pillShowLine"], vec!["settings.dynamicIslandMode"]));
        assert!(matches!(&shapes[at + 1], Shape::Wide(e) if e.row().label == "settings.dynamicIslandWidth"));
    }

    #[test]
    fn lone_pairable_row_is_wide() {
        for page in 0..PAGES.len() {
            let ui = Ui::new(page, live::baseline(), std::ptr::null_mut());
            let visible = ui.entries();
            let lone = visible.windows(3).find_map(|w| {
                let mid = w[1];
                (mid.row().pairable() && !w[0].row().pairable() && !w[2].row().pairable())
                    .then_some(mid)
            });
            if let Some(entry) = lone {
                assert!(
                    shapes(&ui).contains(&Shape::Wide(entry)),
                    "lone pairable row {entry:?} must be Wide"
                );
                return;
            }
        }
        panic!("no page has a pairable row between non-pairable rows");
    }

    #[test]
    fn every_control_kind_maps() {
        for (p, page) in PAGES.iter().enumerate() {
            let ui = Ui::new(p, live::baseline(), std::ptr::null_mut());
            for (row, r) in page.rows.iter().enumerate() {
                let view = row_view_in(&ui, &mut ui.draft.clone(), Entry { page: p, row });
                assert_eq!(view.kind, kind_of(r.control));
            }
        }
    }

    #[test]
    fn seats_follow_runs_of_cards() {
        use Seat::{First, Free, Last, Lone, Middle};
        assert_eq!(seats(&[true]), [Lone]);
        assert_eq!(seats(&[true, true, true]), [First, Middle, Last]);
        assert_eq!(seats(&[true, true]), [First, Last]);
        // A heading or a note ends the run.
        assert_eq!(
            seats(&[false, true, true, false, true, false]),
            [Free, First, Last, Free, Lone, Free]
        );
        assert!(seats(&[]).is_empty());
    }

    #[test]
    fn pairs_are_cards_and_headings_are_free() {
        let ui = ui_on("appearance");
        let blocks = blocks(&ui);
        let mut saw_pair = false;
        for b in &blocks {
            match &b.body {
                Body::Pair(..) => {
                    saw_pair = true;
                    assert_ne!(b.seat, Seat::Free);
                }
                Body::Wide(v) if matches!(v.kind, Kind::Section | Kind::Note | Kind::Warning) => {
                    assert_eq!(b.seat, Seat::Free);
                }
                Body::Wide(_) => assert_ne!(b.seat, Seat::Free),
            }
        }
        assert!(saw_pair);
        // First..Last never starts a run in the middle: a run's first block follows a Free block or the start.
        for w in blocks.windows(2) {
            let ends_run = matches!(w[0].seat, Seat::Free | Seat::Lone | Seat::Last);
            let starts_run = matches!(w[1].seat, Seat::Free | Seat::Lone | Seat::First);
            assert_eq!(ends_run, starts_run, "{:?} then {:?}", w[0].seat, w[1].seat);
        }
    }

    #[test]
    fn sections_list_foldable_headings_except_the_first() {
        let ui = ui_on("appearance");
        let links = chrome(&ui).sections;
        assert!(!links.is_empty());
        assert!(links.iter().all(|l| l.row > 0));
        let blocks = blocks(&ui);
        let ordinals = section_ordinals(&blocks);
        assert_eq!(ordinals.iter().filter(|o| **o >= 0).count(), links.len());
        assert!(ordinals.iter().copied().filter(|o| *o >= 0).eq(0..links.len() as i32));
        let first = PAGES[ui.page].rows.iter().position(|r| matches!(r.control, Control::Section));
        assert_eq!(first, Some(0), "the first heading is not a link");
    }

    #[test]
    fn no_sections_while_searching() {
        let mut ui = ui_on("appearance");
        ui.set_query("pill");
        assert!(chrome(&ui).sections.is_empty());
        assert!(section_ordinals(&blocks(&ui)).iter().all(|o| *o < 0));
    }

    #[test]
    fn empty_search_chrome() {
        let mut ui = ui_on("appearance");
        ui.set_query("zzzz-no-such-setting");
        assert!(chrome(&ui).empty_search);
    }
}
