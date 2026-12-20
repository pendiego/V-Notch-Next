//! Notch chrome that survives from the old native shell: page sizes, the status row's anchors, tab order and icons,
//! the update badge's state and the pill width setting.

use vnotch_core::platform::nav_tabs::{
    NAV_TAB_KEYS, parse_unique_tokens, resolve_full_nav_tab_order,
};
use vnotch_core::platform::shell_state::NotchView;
use vnotch_core::settings::model::NotchSettings;

use crate::draw::Color;
use crate::settings_ui::live;
use crate::updates::{self, DownloadState};
use crate::visualizer::{Visualizer, configure_audio_device, primary_refresh_hz};
use crate::visualizer_math::target_fps;
use crate::{icon_data, nav};

use super::{battery_page, controls_page};

pub(crate) const UPDATE_GREEN: Color = Color(0x30, 0xD1, 0x58, 255);

/// Centre of the status row's settings gear, in DIPs from the right edge.
pub(crate) const GEAR_RIGHT: f32 = 25.6;
/// Centre of the status row's pin, in DIPs from the right edge: left of the gear.
pub(crate) const PIN_RIGHT: f32 = 81.2;
/// The pin's centre while the battery indicator shows: left of the battery's label and icon.
pub(crate) const PIN_RIGHT_BATTERY: f32 = 57.0;
/// Left of the battery: while the update icon shows (it sits at `UPDATE_RIGHT`, where the pin would overlap it) and on
/// the Clipboard tray, whose own header icons fill the space right of the tabs.
pub(crate) const PIN_RIGHT_TRAY: f32 = 178.0;
/// Centre of the update icon, in DIPs from the right edge.
pub(crate) const UPDATE_RIGHT: f32 = 53.4;
/// Centre height of the status row's icons, in DIPs from the top.
pub(crate) const STATUS_TOP: f32 = 14.3;
/// Pointer target around a status icon, in DIPs: larger than the 16 DIP glyph so it is easy to hit.
pub(crate) const STATUS_TARGET: f32 = 24.0;

/// The pointer target of a status icon centred on `center_x`, as `(left, top, width, height)` in DIPs.
fn status_target(center_x: f32) -> (f32, f32, f32, f32) {
    let half = STATUS_TARGET / 2.0;
    (
        center_x - half,
        STATUS_TOP - half,
        STATUS_TARGET,
        STATUS_TARGET,
    )
}

/// Whether `(x, y)` lies within the pointer target of a status icon centred on `center_x`.
pub(crate) fn status_target_hit(x: f32, y: f32, center_x: f32) -> bool {
    let (left, top, width, height) = status_target(center_x);
    (left..=left + width).contains(&x) && (top..=top + height).contains(&y)
}

/// The view named by a settings/CLI key such as `Timer` or `aiusage`.
#[must_use]
pub fn view_for_key(key: &str) -> Option<NotchView> {
    match key.to_ascii_lowercase().as_str() {
        "media" => Some(NotchView::Media),
        "secondary" => Some(NotchView::Secondary),
        "timer" => Some(NotchView::Timer),
        "audiomixer" => Some(NotchView::AudioMixer),
        "aiusage" => Some(NotchView::AiUsage),
        "notes" => Some(NotchView::Notes),
        "controls" => Some(NotchView::Controls),
        "battery" => Some(NotchView::Battery),
        "localsend" => Some(NotchView::LocalSend),
        "calendar" => Some(NotchView::Calendar),
        "agents" => Some(NotchView::Agents),
        _ => None,
    }
}

/// The key a tab is saved under in `NavTabOrder`: the C# `NotchView` name.
const fn key_for(view: NotchView) -> &'static str {
    match view {
        NotchView::Secondary => "Secondary",
        NotchView::Timer => "Timer",
        NotchView::AudioMixer => "AudioMixer",
        NotchView::AiUsage => "AiUsage",
        NotchView::Notes => "Notes",
        NotchView::Controls => "Controls",
        NotchView::Battery => "Battery",
        NotchView::LocalSend => "LocalSend",
        NotchView::Calendar => "Calendar",
        NotchView::Agents => "Agents",
        NotchView::Media | NotchView::Compact => "Media",
    }
}

/// Saves the tab order with `dragged` moved to `target`'s place (C# `PersistNavTabOrderFromUI`), unless the saved
/// order already matches.
pub(crate) fn persist_tab_order(dragged: NotchView, target: NotchView) {
    let cfg = crate::settings_ui::live::current();
    let order = resolve_full_nav_tab_order(Some(&cfg.nav_tab_order), Some(&NAV_TAB_KEYS));
    let saved = nav::moved_order(&order, key_for(dragged), key_for(target)).join(",");
    if saved.eq_ignore_ascii_case(&cfg.nav_tab_order) {
        return;
    }
    if let Err(e) = crate::settings_ui::live::apply_change(|s| s.nav_tab_order.clone_from(&saved)) {
        crate::log::error("NAV", &e);
    }
}

fn base_icon(view: NotchView) -> &'static str {
    match view {
        NotchView::Secondary => icon_data::NAV_TRAY,
        NotchView::Timer => icon_data::NAV_TIMER,
        NotchView::AudioMixer => icon_data::NAV_AUDIO,
        NotchView::AiUsage => icon_data::NAV_AI,
        NotchView::Notes => icon_data::NAV_NOTES,
        NotchView::Controls => icon_data::NAV_CONTROLS,
        NotchView::Battery => icon_data::NAV_BATTERY,
        NotchView::LocalSend => icon_data::NAV_LOCALSEND,
        NotchView::Calendar => icon_data::NAV_CALENDAR,
        NotchView::Agents => icon_data::NAV_AGENTS,
        NotchView::Media | NotchView::Compact => icon_data::NAV_HOME,
    }
}

fn active_icon(view: NotchView) -> &'static str {
    match view {
        NotchView::Secondary => icon_data::NAV_TRAY_ON,
        NotchView::Timer => icon_data::NAV_TIMER_ON,
        NotchView::AudioMixer => icon_data::NAV_AUDIO_ON,
        NotchView::AiUsage => icon_data::NAV_AI_ON,
        NotchView::Notes => icon_data::NAV_NOTES_ON,
        NotchView::Controls => icon_data::NAV_CONTROLS_ON,
        NotchView::Battery => icon_data::NAV_BATTERY_ON,
        NotchView::Calendar => icon_data::NAV_CALENDAR_ON,
        NotchView::Agents => icon_data::NAV_AGENTS_ON,
        NotchView::Media | NotchView::Compact => icon_data::NAV_HOME_ON,
        NotchView::LocalSend => icon_data::NAV_LOCALSEND,
    }
}

pub(crate) fn icon_for(view: NotchView, active: bool) -> &'static str {
    crate::notch_ui::pages::svg::commands(if active { active_icon(view) } else { base_icon(view) })
}

/// Visible tabs in the user's order (`NavTabOrder` filtered by `VisibleNavTabs`).
fn tabs_from(order: &str, visible: &str) -> Vec<NotchView> {
    let visible = parse_unique_tokens(visible);
    resolve_full_nav_tab_order(Some(order), Some(&NAV_TAB_KEYS))
        .iter()
        .filter(|key| visible.iter().any(|v| v.eq_ignore_ascii_case(key)))
        .filter_map(|key| view_for_key(key))
        .collect()
}

/// Visible tabs in order; Media stays when nothing else is visible so the notch always has a page.
fn visible_tabs(order: &str, visible: &str) -> Vec<NotchView> {
    let mut tabs = tabs_from(order, visible);
    if tabs.is_empty() {
        tabs.push(NotchView::Media);
    }
    tabs
}

/// Expanded size `(width, height)` of the page for `view`, in DIPs, from the C# shell.
///
/// The media page is one height in both modes (the tier `SHORT`, less the media page's own 12 DIP extra).
#[must_use]
pub fn page_size(view: NotchView, _island: bool) -> (f64, f64) {
    match view {
        NotchView::Timer => (WIDE, TALL),
        NotchView::Controls => (WIDE, controls_page::PAGE_HEIGHT),
        NotchView::Battery => battery_page::PAGE_SIZE,
        NotchView::LocalSend => (NARROW, LARGE),
        NotchView::Calendar => (WIDE, MEDIUM),
        NotchView::Agents => (WIDE, MEDIUM),
        NotchView::AudioMixer => (WIDE, TALL),
        NotchView::AiUsage => (NARROW, SHORT),
        NotchView::Notes | NotchView::Secondary => (WIDE, LARGE),
        NotchView::Media | NotchView::Compact => (NARROW, SHORT - 12.0),
    }
}

/// The notch moves between a few fixed sizes instead of one per page, so switching tabs jumps less: two widths and
/// four heights. A page that needs less than its tier leaves the space empty at the bottom; pages whose content
/// decides their height (AI usage, audio mixer) fit it exactly instead (never shrinking while open).
pub const NARROW: f64 = 480.0;
pub const WIDE: f64 = 620.0;
pub const SHORT: f64 = 166.0;
pub const MEDIUM: f64 = 236.0;
pub const LARGE: f64 = 332.0;
pub const TALL: f64 = 378.0;

/// Largest page size; the window is created this big so every page fits.
pub const MAX_PAGE_SIZE: (f64, f64) = (620.0, 378.0);

/// A visualizer on the settings' capture device, capped to the animation rate.
pub(crate) fn visualizer_for(cfg: &NotchSettings) -> Visualizer {
    configure_audio_device(&cfg.visualizer_audio_device_id);
    let mut visualizer = Visualizer::new();
    visualizer.set_target_fps(animation_rate(cfg));
    visualizer
}

/// The navigation tabs the settings show, in their saved order.
pub(crate) fn initial_tabs(cfg: &NotchSettings) -> Vec<NotchView> {
    visible_tabs(
        &cfg.nav_tab_order,
        &crate::settings_ui::live::visible_nav_tabs(cfg),
    )
}

/// Moves the expanded widget one step along the C# order and saves it (C# `CycleExpandedWidget`).
pub(crate) fn cycle_expanded_widget(forward: bool) {
    const ORDER: [&str; 7] = [
        "calendar",
        "clock",
        "wordclock",
        "digitalclock",
        "weather",
        "sysmon",
        "aiusage",
    ];
    let len = ORDER.len();
    let current = ORDER
        .iter()
        .position(|w| w.eq_ignore_ascii_case(&live::current().expanded_widget))
        .unwrap_or(0);
    let index = if forward {
        (current + 1) % len
    } else {
        (current + len - 1) % len
    };
    let widget = ORDER[index];
    if let Err(e) = live::apply_change(|s| widget.clone_into(&mut s.expanded_widget)) {
        crate::log::error("WIDGET", &e);
    }
}

pub(crate) struct NotchSpace {
    left: f32,
    scale: f32,
    pub(crate) width: f32,
    height: f32,
}

impl NotchSpace {
    pub(crate) const fn for_popup(scale: f32, width: f32, height: f32) -> Self {
        Self {
            left: 0.0,
            scale,
            width,
            height,
        }
    }

    pub(crate) fn x(&self, dip: f32) -> f32 {
        self.left + dip * self.scale
    }

    pub(crate) fn y(&self, dip: f32) -> f32 {
        dip * self.scale
    }

    pub(crate) fn rect(&self, left_top: (f32, f32), size: (f32, f32)) -> (f32, f32, f32, f32) {
        (
            self.x(left_top.0),
            self.y(left_top.1),
            size.0 * self.scale,
            size.1 * self.scale,
        )
    }

    pub(crate) fn centered(&self, center: (f32, f32), size: (f32, f32)) -> (f32, f32, f32, f32) {
        self.rect((center.0 - size.0 / 2.0, center.1 - size.1 / 2.0), size)
    }
}

/// Whether an update is on offer: a newer release exists, or its installer is downloading or ready (C#
/// `UpdateNotificationButton` is shown only then).
pub(crate) fn update_offered() -> bool {
    updates::service().is_some_and(|service| {
        let (check, download) = service.status();
        matches!(check, updates::CheckState::Available(_))
            || matches!(
                download,
                DownloadState::Running { .. } | DownloadState::Ready(_)
            )
    })
}

/// The text beside the update icon while the installer downloads: the percent once the size is known (C#
/// `UpdateNotificationButton` tooltip), else `Preparing...` or `Downloading...`.
pub(crate) fn update_progress_label() -> Option<String> {
    let (_, DownloadState::Running { downloaded, total }) = updates::service()?.status() else {
        return None;
    };
    Some(match total {
        Some(total) if total > 0 => crate::i18n::tr("update.downloadingPercent").replace(
            "{0}",
            &(downloaded.saturating_mul(100) / total)
                .min(100)
                .to_string(),
        ),
        _ if downloaded == 0 => crate::i18n::tr("update.preparing"),
        _ => crate::i18n::tr("update.downloading"),
    })
}

/// The animation rate of the settings (C# `AnimationConfig.TargetFps`).
pub fn animation_rate(cfg: &NotchSettings) -> f64 {
    target_fps(
        cfg.animation_fps,
        primary_refresh_hz(),
        cfg.auto_animation_fps,
    )
}

/// The Width setting's default, the width at which each content keeps its own resting width.
pub(crate) const DEFAULT_PILL_SETTING_WIDTH: f64 = 230.0;

/// The Dynamic Island width setting's default.
pub(crate) const ISLAND_DEFAULT_SETTING_WIDTH: f64 = 220.0;

/// `base` moved by the active width setting's distance from its `default`, never below `floor` times `base` and never
/// wider than the window the notch draws in (`MAX_PAGE_SIZE.0`; the swap chain would cut the rest).
pub(crate) fn pill_width_for_setting(base: f64, setting: f64, default: f64, floor: f64) -> f64 {
    (base + setting - default)
        .max(base * floor)
        .min(MAX_PAGE_SIZE.0)
}

#[cfg(test)]
mod pill_width_setting_tests {
    use super::pill_width_for_setting;

    #[test]
    fn default_setting_keeps_the_content_width() {
        assert!((pill_width_for_setting(306.0, 230.0, 230.0, 0.7) - 306.0).abs() < f64::EPSILON);
    }

    #[test]
    fn pill_never_outgrows_the_window() {
        // Sensors (413) on the widest Island setting (520, baseline 220) would ask for 713.
        assert!(
            (pill_width_for_setting(413.0, 520.0, 220.0, 0.7) - super::MAX_PAGE_SIZE.0).abs()
                < f64::EPSILON
        );
    }

    #[test]
    fn island_setting_uses_its_own_baseline() {
        assert!((pill_width_for_setting(306.0, 220.0, 220.0, 0.7) - 306.0).abs() < f64::EPSILON);
        assert!((pill_width_for_setting(306.0, 520.0, 220.0, 0.7) - 606.0).abs() < f64::EPSILON);
    }

    #[test]
    fn setting_resizes_both_ways_with_a_floor() {
        assert!((pill_width_for_setting(306.0, 300.0, 230.0, 0.7) - 376.0).abs() < f64::EPSILON);
        assert!(
            (pill_width_for_setting(306.0, 100.0, 230.0, 0.7) - 306.0 * 0.7).abs() < f64::EPSILON
        );
    }
}
