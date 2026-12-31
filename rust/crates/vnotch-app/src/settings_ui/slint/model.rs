//! View model of the Slint settings window: plain Rust values built from the [`Ui`] state, with no
//! Slint types, so the layout rules and texts are unit-testable. The session bridge turns these into
//! Slint properties.

use vnotch_core::settings::look::{CardStyle, Roundness, TextSize};
use vnotch_core::settings::model::NotchSettings;

use super::super::edit::{self, NAV_TABS};
use super::super::pages::{self, PAGES};
use super::super::rowtext;
use super::super::schema::{Confirm, Control, Row, TextKind, Tone};
use super::super::search::Entry;
use super::super::ui::{Focus, Ui, WINDOW_ENTRY};
use super::super::tr_fmt;
use crate::i18n::tr;

const NAV_GROUPS: [(&str, &str); 3] = [
    ("appearance", "settings.nav.group.notch"),
    ("media", "settings.nav.group.features"),
    ("system", "settings.nav.group.general"),
];

/// Editor kind of a row, one per [`Control`] variant (text splits by [`TextKind`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Link,
    Note,
    Warning,
    Toggle,
    Slider,
    Choice,
    Themes,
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
    /// Percent of a progress bar under the text.
    pub progress: Option<u8>,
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

pub const PREVIEW_PALETTE: i32 = 0;
pub const PREVIEW_LOOK: i32 = 1;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Preview {
    pub bg: Rgba,
    pub side: Rgba,
    pub surface: Rgba,
    pub accent: Rgba,
    pub ink: Rgba,
    pub muted: Rgba,
    pub kind: i32,
    pub radius: f32,
    pub text: f32,
    pub outline: bool,
}

pub type Rgba = (u8, u8, u8, u8);

/// Everything one row shows. Fields not used by its [`Kind`] keep their empty values.
#[derive(Clone, PartialEq, Debug)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent row flags: enablement, indent, toggle, focus, reveal and primary"
)]
pub struct RowView {
    pub entry: Entry,
    pub kind: Kind,
    pub enabled: bool,
    pub child: bool,
    /// Label; the paragraph for notes and warnings.
    pub label: String,
    /// Translated badge, empty for none.
    pub badge: String,
    /// Status, hint and notice lines; a link's group summary (empty for notes and warnings).
    pub lines: Vec<Line>,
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
    /// Button: caption, primary style and whether its confirmation is a danger one.
    pub caption: String,
    pub primary: bool,
    pub danger: bool,
    /// Themes: one preview per option, in option order.
    pub previews: Vec<Preview>,
    /// List kinds: items in display order.
    pub items: Vec<Item>,
}

/// One sidebar page entry.
#[derive(Clone, PartialEq, Debug)]
pub struct NavView {
    pub label: String,
    pub tooltip: String,
    pub icon: &'static str,
    /// Heading drawn above this page; empty when it continues the group above.
    pub group: String,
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

/// Window chrome: header, sidebar, search, banners and dialogs.
#[derive(Clone, PartialEq, Debug)]
pub struct Chrome {
    pub title: String,
    /// The page's label while a group of a page with several groups is open: drawn before the title,
    /// with the back key. Empty otherwise.
    pub trail: String,
    pub back_label: String,
    /// Heading row of the group on screen; `None` for a page's list or the search results.
    pub section: Option<usize>,
    pub subtitle: String,
    pub subtitle_tone: Tone,
    pub nav: Vec<NavView>,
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
    pub brand: String,
    pub version: String,
    pub quit_label: String,
    /// The accent's hover variant.
    pub accent_strong: (u8, u8, u8),
}

fn rows(ui: &Ui) -> impl Iterator<Item = Entry> + '_ {
    ui.entries().into_iter().filter(|e| shown_row(ui, *e))
}

/// A status row without text is hidden (the rest of the page keeps its rhythm).
fn shown_row(ui: &Ui, entry: Entry) -> bool {
    let row = entry.row();
    match row.control {
        Control::Status(f) => f(&ui.draft).is_some() || !row.label.trim().is_empty(),
        _ => true,
    }
}

/// Where a block sits in a run of consecutive cards, which are drawn as one rounded group.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Seat {
    /// Not a card: a note or warning.
    Free,
    /// A card between two non-cards.
    Lone,
    First,
    Middle,
    Last,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Block {
    pub row: RowView,
    pub seat: Seat,
}

impl RowView {
    fn is_card(&self) -> bool {
        !matches!(self.kind, Kind::Note | Kind::Warning)
    }
}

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
    let rows: Vec<RowView> = rows(ui)
        .map(|entry| row_view_in(ui, &mut scratch, entry))
        .collect();
    let seats = seats(&rows.iter().map(RowView::is_card).collect::<Vec<_>>());
    rows.into_iter()
        .zip(seats)
        .map(|(row, seat)| Block { row, seat })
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
        danger: false,
        previews: Vec::new(),
        items: Vec::new(),
    };
    match row.control {
        Control::Note | Control::Warning => {}
        Control::Section => {
            view.lines = vec![Line {
                text: rowtext::section_summary(ui, entry.row),
                tone: Tone::Muted,
                progress: None,
            }];
        }
        _ => {
            view.lines = rowtext::secondary(ui, entry)
                .into_iter()
                .map(|(text, tone, progress)| Line { text, tone, progress })
                .collect();
        }
    }
    match row.control {
        Control::Section | Control::Note | Control::Warning | Control::Status(_) => {}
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
            let ids: Vec<String> = choices.iter().map(|c| c.value.clone()).collect();
            view.options = choices.into_iter().map(|c| c.label).collect();
            if let Some(previews) = option_previews(ui, row.label, &ids) {
                view.kind = Kind::Themes;
                view.previews = previews;
            }
        }
        Control::Text(..) | Control::Secret(_) | Control::Port(_) => {
            view.text = if focused {
                ui.field.text().to_owned()
            } else {
                edit::text_value(row, scratch)
            };
        }
        Control::Accent => {
            let theme_accent = crate::theme::by_id(&ui.draft.theme).accent;
            view.swatches = edit::ACCENTS.iter().map(|(_, rgb)| *rgb).collect();
            view.swatches[edit::accent_index("default")] =
                (theme_accent.0, theme_accent.1, theme_accent.2);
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
            view.danger = b.confirm.is_some_and(|c| c.danger);
        }
    }
    view
}

fn option_previews(ui: &Ui, label: &str, ids: &[String]) -> Option<Vec<Preview>> {
    let active = crate::theme::by_id(&ui.draft.theme);
    match label {
        "settings.theme" => Some(crate::theme::PALETTES.iter().map(preview).collect()),
        "settings.windowTheme" => {
            let mut system = crate::theme::LIGHT;
            system.win_sidebar = crate::theme::PALETTES[0].win_bg;
            Some([&crate::theme::PALETTES[0], &crate::theme::LIGHT, &system].map(preview).to_vec())
        }
        "settings.notchRoundness" => Some(
            ids.iter()
                .map(|id| look_preview(active, Roundness::parse(id).scale(), 1.0, false))
                .collect(),
        ),
        "settings.notchTextSize" => Some(
            ids.iter()
                .map(|id| look_preview(active, 1.0, TextSize::parse(id).scale(), false))
                .collect(),
        ),
        "settings.notchCardStyle" => Some(
            ids.iter()
                .map(|id| look_preview(active, 1.0, 1.0, CardStyle::parse(id).outlined()))
                .collect(),
        ),
        _ => None,
    }
}

fn preview(p: &crate::theme::Palette) -> Preview {
    let c = |c: crate::draw::Color| (c.0, c.1, c.2, c.3);
    Preview {
        bg: c(p.win_bg),
        side: c(p.win_sidebar),
        surface: c(p.s1),
        accent: c(p.accent),
        ink: c(p.ink),
        muted: c(p.ink3),
        kind: PREVIEW_PALETTE,
        radius: 1.0,
        text: 1.0,
        outline: false,
    }
}

fn look_preview(
    p: &crate::theme::Palette,
    radius: f32,
    text: f32,
    outline: bool,
) -> Preview {
    let c = |c: crate::draw::Color| (c.0, c.1, c.2, c.3);
    Preview {
        bg: c(p.win_bg),
        side: c(p.hair_strong),
        surface: c(p.s1),
        accent: c(p.accent),
        ink: c(p.ink),
        muted: c(p.ink3),
        kind: PREVIEW_LOOK,
        radius,
        text,
        outline,
    }
}

fn kind_of(control: Control) -> Kind {
    match control {
        Control::Section => Kind::Link,
        Control::Note => Kind::Note,
        Control::Warning => Kind::Warning,
        Control::Toggle { .. } => Kind::Toggle,
        Control::Slider(..) => Kind::Slider,
        Control::Choice(..) => Kind::Choice,
        Control::Radio(..) => Kind::Radio,
        Control::Text(_, TextKind::Plain | TextKind::Pin) | Control::Port(_) => Kind::Text,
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
    let (subtitle, subtitle_tone) = match ui.notice(WINDOW_ENTRY) {
        Some(n) => (n.text.clone(), n.tone),
        None if searching && !ui.results.is_empty() => {
            let n = ui.entries().len();
            let q = ui.query.text().trim();
            let text = match n {
                0 => String::new(),
                1 => tr_fmt("settings.search.result", &[q]),
                _ => tr_fmt("settings.search.results", &[&n.to_string(), q]),
            };
            (text, Tone::Muted)
        }
        None if searching => (String::new(), Tone::Muted),
        None => (tr(PAGES[ui.page].tooltip), Tone::Muted),
    };
    let nav = PAGES
        .iter()
        .map(|page| NavView {
            label: tr(page.label),
            tooltip: tr(page.tooltip),
            icon: pages::icon(page.id),
            group: NAV_GROUPS
                .iter()
                .find(|(id, _)| *id == page.id)
                .map_or_else(String::new, |(_, key)| tr(key).to_uppercase()),
        })
        .collect();
    let query = ui.query.text().to_owned();
    let empty_search = searching && ui.entries().is_empty();
    let (_, accent_strong) = edit::accent_rgb(&ui.draft.accent_color);
    let page_label = tr(PAGES[ui.page].label);
    let spans = ui.sections();
    let section = ui.open_in(&spans).map(|i| spans[i].heading);
    let group = section.filter(|_| spans.len() > 1);
    Chrome {
        title: if searching {
            tr("settings.searching")
        } else if let Some(row) = group {
            tr(PAGES[ui.page].rows[row].label)
        } else {
            page_label.clone()
        },
        back_label: tr_fmt("settings.back", &[&page_label]),
        trail: if group.is_some() { page_label } else { String::new() },
        section,
        subtitle,
        subtitle_tone,
        nav,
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
        brand: vnotch_core::branding::DISPLAY_NAME.to_owned(),
        version: tr_fmt("settings.buildVersion", &[env!("VNOTCH_APP_VERSION")]),
        quit_label: tr("settings.quit"),
        accent_strong,
    }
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
    use super::super::super::ui::Target;
    use super::*;

    fn ui_on(page: &str) -> Ui {
        let index = index_of(page).expect("page exists");
        Ui::new(index, live::baseline(), std::ptr::null_mut())
    }

    fn ui_in(page: &str, heading: &str) -> Ui {
        let mut ui = ui_on(page);
        let row = PAGES[ui.page]
            .rows
            .iter()
            .position(|r| matches!(r.control, Control::Section) && r.label == heading)
            .expect("group exists");
        ui.activate(Target::Section(Entry { page: ui.page, row }));
        ui
    }

    #[test]
    fn theme_row_is_a_preview_picker_with_one_card_per_option() {
        let ui = ui_in("appearance", "settings.appearance.colors");
        let b = blocks(&ui);
        let themes: Vec<_> = b
            .iter()
            .map(|b| &b.row)
            .filter(|r| r.kind == Kind::Themes)
            .collect();
        assert_eq!(themes.len(), 2);
        for r in &themes {
            assert_eq!(r.previews.len(), r.options.len());
        }
        assert_eq!(themes[0].options.len(), 3);
        assert_eq!(themes[1].options.len(), crate::theme::PALETTES.len());
    }

    #[test]
    fn look_rows_produce_look_previews_for_each_option() {
        let ui = ui_in("appearance", "settings.appearance.cards");
        let rows: Vec<_> = blocks(&ui)
            .into_iter()
            .map(|b| b.row)
            .filter(|r| r.kind == Kind::Themes && r.previews.first().is_some_and(|p| p.kind == PREVIEW_LOOK))
            .collect();
        assert_eq!(rows.len(), 3);
        let radii: Vec<f32> = rows[0].previews.iter().map(|p| p.radius).collect();
        let texts: Vec<f32> = rows[1].previews.iter().map(|p| p.text).collect();
        let outlines: Vec<bool> = rows[2].previews.iter().map(|p| p.outline).collect();
        assert_eq!(radii, vec![0.4, 1.0, 1.5]);
        assert_eq!(texts, vec![0.92, 1.0, 1.12]);
        assert_eq!(outlines, vec![false, true]);
        assert!(rows.iter().flat_map(|r| &r.previews).all(|p| p.kind == PREVIEW_LOOK));
    }

    #[test]
    fn every_control_kind_maps() {
        for (p, page) in PAGES.iter().enumerate() {
            let ui = Ui::new(p, live::baseline(), std::ptr::null_mut());
            for (row, r) in page.rows.iter().enumerate() {
                let view = row_view_in(&ui, &mut ui.draft.clone(), Entry { page: p, row });
                let themed = view.kind == Kind::Themes && matches!(r.control, Control::Choice(..));
                assert!(themed || view.kind == kind_of(r.control));
            }
        }
    }

    #[test]
    fn seats_follow_runs_of_cards() {
        use Seat::{First, Free, Last, Lone, Middle};
        assert_eq!(seats(&[true]), [Lone]);
        assert_eq!(seats(&[true, true, true]), [First, Middle, Last]);
        assert_eq!(seats(&[true, true]), [First, Last]);
        assert_eq!(
            seats(&[false, true, true, false, true, false]),
            [Free, First, Last, Free, Lone, Free]
        );
        assert!(seats(&[]).is_empty());
    }

    #[test]
    fn notes_are_free_and_links_and_rows_are_cards() {
        let list = blocks(&ui_on("capture"));
        assert!(list.iter().all(|b| b.row.kind == Kind::Link && b.seat != Seat::Free));
        let blocks = blocks(&ui_in("capture", "settings.secShortcuts"));
        assert!(blocks.iter().any(|b| b.row.kind == Kind::Note));
        for b in &blocks {
            assert_eq!(b.seat == Seat::Free, !b.row.is_card());
        }
        for w in blocks.windows(2) {
            let ends_run = matches!(w[0].seat, Seat::Free | Seat::Lone | Seat::Last);
            let starts_run = matches!(w[1].seat, Seat::Free | Seat::Lone | Seat::First);
            assert_eq!(ends_run, starts_run, "{:?} then {:?}", w[0].seat, w[1].seat);
        }
    }

    #[test]
    fn the_trail_shows_only_inside_a_group_of_a_page_with_several() {
        let c = chrome(&ui_on("appearance"));
        assert_eq!((c.title, c.trail, c.section), (tr("settings.nav.appearance"), String::new(), None));
        let c = chrome(&ui_in("appearance", "settings.secSize"));
        assert_eq!(c.title, tr("settings.secSize"));
        assert_eq!(c.trail, tr("settings.nav.appearance"));
        assert!(c.section.is_some());
        let c = chrome(&ui_on("localsend"));
        assert_eq!(c.trail, "", "a page with one group has nothing to go back to");
        assert!(c.section.is_some());
    }

    #[test]
    fn a_link_names_the_rows_of_its_group() {
        let list = blocks(&ui_on("appearance"));
        let expected = ["settings.windowTheme", "settings.accentColor", "settings.theme"].map(tr);
        assert_eq!(list[0].row.lines[0].text, expected.join(", "));
    }

    #[test]
    fn search_replaces_the_title_and_the_page_hint() {
        let mut ui = ui_on("appearance");
        ui.set_query("pill");
        let c = chrome(&ui);
        assert_ne!(c.subtitle, tr(PAGES[ui.page].tooltip), "the results count replaces the page hint");
        assert_eq!(c.title, tr("settings.searching"));
    }

    #[test]
    fn empty_search_chrome() {
        let mut ui = ui_on("appearance");
        ui.set_query("zzzz-no-such-setting");
        assert!(chrome(&ui).empty_search);
    }
}
