//! The settings pages, as data: groups of rows, each headed by a [`Row::section`]. Keys are the `NotchSettings`
//! JSON fields, so every change lands in the shared `settings.json`.

#![allow(
    clippy::unnecessary_wraps,
    reason = "button actions and status rows share the `ActionFn` and `StatusFn` signatures"
)]

use vnotch_core::lyrics::provider::normalize_provider_order;
use vnotch_core::settings::model::NotchSettings;

use super::schema::{
    ActionCx, Button, Choice, Confirm, Control, Hint, Notice, Num, Options, OrderList, Page, Range,
    Row, Store, TextKind, Tone,
};
use super::{actions, ai_usage_page, devices, glass, has_tr, speech_page};
use crate::i18n::{tr, tr_with};
use crate::icon_data::{NAV_CALENDAR, NAV_LOCALSEND, NAV_OBS, NAV_TRAY};
use crate::updates::{CheckState, DownloadState};

const EXPERIMENTAL: &str = "settings.badge.experimental";

const fn whole(min: f64, max: f64, step: f64) -> Range {
    Range::new(min, max, step, "")
}

const RESET_APPEARANCE_CONFIRM: Confirm = Confirm {
    title: "settings.resetAppearance.title",
    message: "settings.resetAppearance.confirm",
    detail: None,
    danger: false,
};

const fn px(min: f64, max: f64, step: f64) -> Range {
    Range::new(min, max, step, " px")
}

const fn percent(min: f64, max: f64, step: f64) -> Range {
    Range::new(min, max, step, "").scaled(100.0)
}

const fn glass_percent(min: f64, max: f64, step: f64) -> Range {
    Range::new(min, max, step, "%").scaled(100.0)
}

const fn seconds(min: f64, max: f64, step: f64) -> Range {
    Range::new(min, max, step, "").scaled(0.001)
}

fn island(s: &NotchSettings) -> bool {
    s.enable_dynamic_island_mode
}
/// Neither the pet nor the garland is on: they take the folded pill over the sensors row.
fn no_character(s: &NotchSettings) -> bool {
    !s.pill_pet && !s.pill_garland
}
fn docked(s: &NotchSettings) -> bool {
    !s.enable_dynamic_island_mode
}
fn blur(s: &NotchSettings) -> bool {
    s.enable_blur_effects
}
fn hover(s: &NotchSettings) -> bool {
    s.enable_hover_expand
}
fn idle(s: &NotchSettings) -> bool {
    s.enable_idle_auto_hide
}
fn system_notify(s: &NotchSettings) -> bool {
    s.show_system_notifications
}
fn auto_dismiss(s: &NotchSettings) -> bool {
    s.show_system_notifications && s.auto_dismiss_notifications
}
fn weather(s: &NotchSettings) -> bool {
    s.enable_weather
}
/// The weather feed runs: weather is enabled, or the expanded widget shows it (`Sensors::wants_weather`).
fn weather_feed(s: &NotchSettings) -> bool {
    s.enable_weather || s.expanded_widget.eq_ignore_ascii_case("weather")
}
fn online(s: &NotchSettings) -> bool {
    !s.enable_local_only_mode
}
fn lyrics(s: &NotchSettings) -> bool {
    s.enable_spotify_lyrics
}
fn subtitles(s: &NotchSettings) -> bool {
    s.enable_you_tube_subtitles
}
/// Lyrics are fetched only while the privacy settings allow online lyrics (`LyricsConfig::spotify`).
fn lyrics_online(s: &NotchSettings) -> bool {
    !s.enable_local_only_mode && s.enable_online_lyrics
}
/// Subtitles are fetched only while the privacy settings allow them (`LyricsConfig::subtitles`).
fn subtitles_online(s: &NotchSettings) -> bool {
    crate::media_lyrics::subtitles_allowed(s)
}
fn manual_fps(s: &NotchSettings) -> bool {
    !s.auto_animation_fps
}
/// The folded pill has a liquid edge only on the docked notch: the island and the glass skin have none, so the
/// edge's animation rows do nothing there.
fn liquid_edge(s: &NotchSettings) -> bool {
    !s.enable_dynamic_island_mode && !glass::is_glass(s)
}
/// The liquid pill: the docked notch's edge with its animation on.
pub(crate) fn liquid_pill(s: &NotchSettings) -> bool {
    liquid_edge(s) && s.pill_animate
}
/// The "clock" widget is the only one that follows the Clock page style.
fn clock_widget(s: &NotchSettings) -> bool {
    s.expanded_widget.eq_ignore_ascii_case("clock")
}
fn obs_used(s: &NotchSettings) -> bool {
    s.pill_status_obs || super::edit::nav_tab_visible(s, "Obs")
}
fn spotlight(s: &NotchSettings) -> bool {
    s.spotlight_enabled
}
fn break_on(s: &NotchSettings) -> bool {
    s.break_reminder
}
fn water_on(s: &NotchSettings) -> bool {
    s.water_reminder
}
fn any_capture(s: &NotchSettings) -> bool {
    s.clipboard_capture_mode != "off"
}
/// The applied value, not the draft: discovery starts only after Apply.
fn localsend_applied(_: &NotchSettings) -> bool {
    crate::settings_ui::live::baseline().clipboard_localsend
}
fn localsend_on(s: &NotchSettings) -> bool {
    s.clipboard_localsend
}
fn localsend_receiving(s: &NotchSettings) -> bool {
    s.clipboard_localsend && s.localsend_receive
}
fn localsend_auto_accepting(s: &NotchSettings) -> bool {
    localsend_receiving(s) && s.localsend_auto_accept
}
fn localsend_custom_dir(s: &NotchSettings) -> bool {
    !s.localsend_save_dir.is_empty()
}
/// The save folder status line: the chosen folder, or `downloads` when none is set.
fn save_dir_status(dir: &str, downloads: &str, template: &str) -> String {
    let shown = if dir.is_empty() { downloads } else { dir };
    crate::i18n::fill(template, &[shown])
}

fn localsend_dir_status(s: &NotchSettings) -> Option<Notice> {
    Some(Notice::new(
        save_dir_status(
            &s.localsend_save_dir,
            &tr("settings.trayLocalSend.saveDir.downloads"),
            &tr("settings.trayLocalSend.saveDir.status"),
        ),
        Tone::Muted,
    ))
}
fn ultimate(s: &NotchSettings) -> bool {
    glass::is_glass(s) && s.liquid_glass.use_ultimate_gpu
}

// ---- Skins --------------------------------------------------------------------------------------

const SKINS: &[(&str, &str)] = &[
    ("default", "settings.skin.default"),
    ("liquidglass", "settings.skin.liquidglass"),
];

/// Colour themes by id; names are proper nouns, so they are not translated.
fn theme_options(_: &NotchSettings) -> Vec<Choice> {
    crate::theme::PALETTES
        .iter()
        .map(|p| Choice::new(p.id, p.name))
        .collect()
}

fn glass_preset_options(_: &NotchSettings) -> Vec<Choice> {
    glass::PRESETS
        .iter()
        .map(|(id, key)| Choice::new(*id, tr(key)))
        .collect()
}

const ULTIMATE_CONFIRM: Confirm = Confirm {
    title: "settings.glass.ultimateGpu.title",
    message: "settings.glass.ultimateGpu.confirm",
    detail: None,
    danger: false,
};

/// A shortcut row: its hint warns when the system refused the shortcut (`id` is its registration id).
macro_rules! hotkey_row {
    ($label:literal, $field:ident, $id:expr) => {{
        fn hint(s: &NotchSettings) -> String {
            hotkey_hint($label, $id, &s.$field)
        }
        Row::text($label, |s| &mut s.$field, TextKind::Hotkey).hint(Hint::Dynamic(hint))
    }};
}
pub(super) use hotkey_row;

/// The usual hint of shortcut row `label`, followed by a warning while the shortcut is set but not registered.
pub(super) fn hotkey_hint(label: &str, id: i32, gesture: &str) -> String {
    let key = format!("{label}.hint");
    let base = if has_tr(&key) {
        tr(&key)
    } else {
        String::new()
    };
    if gesture.trim().is_empty() || !crate::notch::hotkey::registration_refused(id) {
        return base;
    }
    format!("{base} {}", tr("settings.hotkey.refused"))
        .trim()
        .to_owned()
}

// ---- Appearance -------------------------------------------------------------------------------

const WIDGETS: &[(&str, &str)] = &[
    ("calendar", "settings.widget.calendar"),
    ("clock", "settings.widget.clock"),
    ("wordclock", "settings.widget.wordclock"),
    ("digitalclock", "settings.widget.digitalclock"),
    ("weather", "settings.widget.weather"),
    ("sysmon", "settings.widget.sysmon"),
    ("aiusage", "settings.widget.aiusage"),
    ("none", "settings.widget.none"),
];

const CLOCK_STYLES: &[(&str, &str)] = &[
    ("analog", "settings.clockPageStyle.analog"),
    ("digital", "settings.clockPageStyle.digital"),
    ("wordclock", "settings.clockPageStyle.wordclock"),
];

/// Puts the look of the notch (colour, mode, size, shape, line and skin) back to its defaults, leaving the rest.
fn reset_appearance(cx: &mut ActionCx<'_>) -> Option<Notice> {
    let d = NotchSettings::default();
    let s = &mut *cx.draft;
    s.theme = d.theme;
    s.accent_color = d.accent_color;
    s.enable_dynamic_island_mode = d.enable_dynamic_island_mode;
    s.dynamic_island_width = d.dynamic_island_width;
    s.dynamic_island_height = d.dynamic_island_height;
    s.width = d.width;
    s.height = d.height;
    s.pill_radius_percent = d.pill_radius_percent;
    s.pill_show_line = d.pill_show_line;
    s.notch_style = d.notch_style;
    s.notch_roundness = d.notch_roundness;
    s.notch_text_size = d.notch_text_size;
    s.notch_card_style = d.notch_card_style;
    None
}

const RESET_CONFIRM: Confirm = Confirm {
    title: "settings.reset.title",
    message: "settings.reset.confirm",
    detail: None,
    danger: true,
};

/// C# `Reset_Click`: every setting back to its default. Bookkeeping (the settings file version, the
/// first-run notices) and the startup registration stay as they are.
fn reset_defaults(cx: &mut ActionCx<'_>) -> Option<Notice> {
    let mut defaults = NotchSettings::default();
    glass::ensure_custom(&mut defaults);
    defaults.settings_version = cx.draft.settings_version;
    defaults
        .last_run_version
        .clone_from(&cx.draft.last_run_version);
    defaults.has_seen_cpp26_notice = cx.draft.has_seen_cpp26_notice;
    defaults.auto_start = cx.draft.auto_start;
    *cx.draft = defaults;
    None
}

/// C# `ResetTabOrderButton_Click`: default order, every tab visible.
fn reset_tabs(cx: &mut ActionCx<'_>) -> Option<Notice> {
    const DEFAULT_NAV_TABS: &str =
        "Media,Secondary,Timer,AudioMixer,AiUsage,Controls,Notes,Battery,LocalSend";
    DEFAULT_NAV_TABS.clone_into(&mut cx.draft.nav_tab_order);
    DEFAULT_NAV_TABS.clone_into(&mut cx.draft.visible_nav_tabs);
    None
}

/// Look of the settings window, in the order of the preview cards.
pub(super) const WINDOW_THEMES: &[(&str, &str)] = &[
    ("dark", "settings.windowTheme.dark"),
    ("light", "settings.windowTheme.light"),
    ("system", "settings.windowTheme.system"),
];

const ROUNDNESS_OPTIONS: &[(&str, &str)] = &[
    ("square", "settings.notchRoundness.square"),
    ("default", "settings.notchRoundness.default"),
    ("round", "settings.notchRoundness.round"),
];

const TEXT_SIZE_OPTIONS: &[(&str, &str)] = &[
    ("small", "settings.notchTextSize.small"),
    ("default", "settings.notchTextSize.default"),
    ("large", "settings.notchTextSize.large"),
];

const CARD_STYLE_OPTIONS: &[(&str, &str)] = &[
    ("filled", "settings.notchCardStyle.filled"),
    ("outlined", "settings.notchCardStyle.outlined"),
];

const APPEARANCE: &[Row] = &[
    Row::section("settings.appearance.colors"),
    Row::choice(
        "settings.windowTheme",
        Store::Str(|s| &mut s.settings_window_theme),
        Options::Fixed(WINDOW_THEMES),
    ),
    Row::custom("settings.accentColor", Control::Accent),
    Row::choice(
        "settings.theme",
        Store::Str(|s| &mut s.theme),
        Options::Dynamic(theme_options),
    ),
    Row::section("settings.secSize"),
    Row::toggle("settings.dynamicIslandMode", |s| {
        &mut s.enable_dynamic_island_mode
    }),
    Row::slider(
        "settings.dynamicIslandWidth",
        Num::Int(|s| &mut s.dynamic_island_width),
        px(100.0, 520.0, 10.0),
    )
    .when(island)
    .child(),
    Row::slider(
        "settings.dynamicIslandHeight",
        Num::Int(|s| &mut s.dynamic_island_height),
        px(24.0, 80.0, 2.0),
    )
    .when(island)
    .child(),
    Row::slider(
        "settings.width",
        Num::Int(|s| &mut s.width),
        px(100.0, 400.0, 10.0),
    )
    .when(docked)
    .why_off("settings.why.docked"),
    Row::slider(
        "settings.height",
        Num::Int(|s| &mut s.height),
        px(20.0, 50.0, 2.0),
    )
    .when(docked)
    .why_off("settings.why.docked"),
    Row::slider(
        "settings.pillRadius",
        Num::Int(|s| &mut s.pill_radius_percent),
        Range::new(20.0, 50.0, 1.0, "%"),
    )
    .when(docked)
    .why_off("settings.why.docked"),
    Row::button(
        "settings.resetAppearance",
        Button::new("settings.resetAppearance", reset_appearance).confirm(RESET_APPEARANCE_CONFIRM),
    )
    .hint(Hint::None),
    Row::section("settings.appearance.cards"),
    Row::choice(
        "settings.notchRoundness",
        Store::Str(|s| &mut s.notch_roundness),
        Options::Fixed(ROUNDNESS_OPTIONS),
    ),
    Row::choice(
        "settings.notchTextSize",
        Store::Str(|s| &mut s.notch_text_size),
        Options::Fixed(TEXT_SIZE_OPTIONS),
    ),
    Row::choice(
        "settings.notchCardStyle",
        Store::Str(|s| &mut s.notch_card_style),
        Options::Fixed(CARD_STYLE_OPTIONS),
    ),
    Row::section("settings.skins"),
    Row::choice(
        "settings.skin",
        Store::Str(|s| &mut s.notch_style),
        Options::Fixed(SKINS),
    )
    .badge(EXPERIMENTAL)
    .then(glass::ensure_custom),
    Row::warning("settings.skin.warning"),
    Row::choice(
        "settings.glass.preset",
        Store::Custom(glass::selected, glass::select),
        Options::Dynamic(glass_preset_options),
    )
    .hint(Hint::None)
    .shown(glass::is_glass),
    Row::toggle_with(
        "settings.glass.ultimateGpu",
        |s| &mut s.liquid_glass.use_ultimate_gpu,
        None,
        Some(ULTIMATE_CONFIRM),
    )
    .shown(glass::is_glass)
    .child(),
    Row::warning("settings.glass.ultimateGpu.warning")
        .shown(ultimate)
        .child(),
];

const PILL: &[Row] = &[
    Row::section("settings.pill.info"),
    Row::toggle("settings.pillClock24h", |s| &mut s.pill_clock_24h),
    Row::toggle("settings.pillClockSeconds", |s| &mut s.pill_clock_seconds),
    Row::toggle("settings.pillShowWeather", |s| &mut s.pill_show_weather)
        .when(weather_feed)
        .why_off("settings.why.weather"),
    Row::toggle("settings.pillShowSensors", |s| &mut s.pill_show_sensors)
        .when(no_character)
        .why_off("settings.why.character"),
    Row::toggle("settings.pillMeeting", |s| &mut s.pill_meeting)
        .when(|s| s.enable_privacy_indicators)
        .why_off("settings.why.privacy"),
    Row::toggle("settings.pillStatusCi", |s| &mut s.pill_status_ci),
    Row::toggle("settings.pillKeyNotices", |s| &mut s.pill_key_notices),
    Row::section("settings.secPillStatus"),
    Row::toggle("settings.pillStatusSteam", |s| &mut s.pill_status_steam),
    Row::toggle("settings.pillStatusHydra", |s| &mut s.pill_status_hydra),
    Row::toggle("settings.pillStatusDownloads", |s| {
        &mut s.pill_status_downloads
    }),
    Row::toggle("settings.pillStatusVpn", |s| &mut s.pill_status_vpn),
    Row::section("settings.pill.motion"),
    Row::toggle("settings.pillAnimate", |s| &mut s.pill_animate)
        .when(liquid_edge)
        .why_off("settings.why.liquidEdge"),
    Row::slider(
        "settings.pillWaveSpeed",
        Num::Float(|s| &mut s.pill_wave_speed),
        percent(25.0, 300.0, 25.0),
    )
    .when(liquid_pill)
    .child(),
    Row::slider(
        "settings.pillWaveDepth",
        Num::Float(|s| &mut s.pill_wave_depth),
        percent(0.0, 200.0, 10.0),
    )
    .when(liquid_pill)
    .child(),
    Row::toggle("settings.pillCursorReach", |s| &mut s.pill_cursor_reach)
        .when(liquid_pill)
        .child(),
    Row::toggle("settings.pillShowLine", |s| &mut s.pill_show_line).when(liquid_pill),
    Row::toggle_with(
        "settings.pillPet",
        |s| &mut s.pill_pet,
        Some(|s, on| {
            s.pill_pet = on;
            s.pill_garland &= !on;
        }),
        None,
    ),
    Row::toggle_with(
        "settings.pillGarland",
        |s| &mut s.pill_garland,
        Some(|s, on| {
            s.pill_garland = on;
            s.pill_pet &= !on;
        }),
        None,
    ),
];

const EXPANDED: &[Row] = &[
    Row::section("settings.secTabs"),
    Row::custom("settings.navTabs", Control::NavTabs),
    Row::button(
        "settings.tab.reset",
        Button::new("settings.tab.reset", reset_tabs),
    )
    .hint(Hint::None)
    .child(),
    Row::section("settings.expanded.widget"),
    Row::choice(
        "settings.expandedWidget",
        Store::Str(|s| &mut s.expanded_widget),
        Options::Fixed(WIDGETS),
    ),
    Row::choice(
        "settings.clockPageStyle",
        Store::Str(|s| &mut s.clock_page_style),
        Options::Fixed(CLOCK_STYLES),
    )
    .when(clock_widget)
    .child(),
    Row::toggle("settings.showBattery", |s| &mut s.show_battery_indicator),
    devices::BATTERY_SOURCE,
];

// ---- Behavior -----------------------------------------------------------------------------------

const BEHAVIOR: &[Row] = &[
    Row::section("settings.behavior.openClose"),
    Row::toggle("settings.hoverExpand", |s| &mut s.enable_hover_expand),
    Row::slider(
        "settings.expandDelay",
        Num::Int(|s| &mut s.hover_expand_delay),
        whole(0.0, 500.0, 50.0),
    )
    .when(hover)
    .child(),
    Row::toggle("settings.disableAutoClose", |s| {
        &mut s.disable_mouse_leave_auto_close
    }),
    Row::toggle("settings.reopenLastView", |s| {
        &mut s.reopen_last_view_on_expand
    }),
    Row::section("settings.behavior.position"),
    devices::MONITOR,
    Row::toggle("settings.followFocusedMonitor", |s| {
        &mut s.follow_focused_monitor
    })
    .child(),
    Row::toggle("settings.allowNotchDragging", |s| {
        &mut s.allow_notch_dragging
    }),
    Row::section("settings.secAutoHide"),
    Row::toggle("settings.hideExclusiveFs", |s| {
        &mut s.hide_on_exclusive_fullscreen
    }),
    Row::toggle("settings.hideWindowedFs", |s| {
        &mut s.hide_on_windowed_fullscreen
    }),
    Row::toggle("settings.idleAutoHide", |s| &mut s.enable_idle_auto_hide)
        .keywords("settings.idleAutoHide.keywords"),
    Row::slider(
        "settings.idleAutoHideDelay",
        Num::Int(|s| &mut s.idle_auto_hide_delay),
        seconds(0.1, 30.0, 0.1),
    )
    .when(idle)
    .keywords("settings.idleAutoHideDelay.keywords")
    .child(),
    Row::section("settings.secNotify"),
    Row::toggle("settings.systemNotify", |s| {
        &mut s.show_system_notifications
    }),
    Row::toggle("settings.autoDismissNotify", |s| {
        &mut s.auto_dismiss_notifications
    })
    .when(system_notify)
    .child(),
    Row::slider(
        "settings.notificationDuration",
        Num::Int(|s| &mut s.notification_duration),
        seconds(1.5, 15.0, 0.5),
    )
    .when(auto_dismiss)
    .child(),
    Row::toggle("settings.remindersEnabled", |s| &mut s.reminders_enabled),
    Row::toggle("settings.breakReminder", |s| &mut s.break_reminder),
    Row::slider(
        "settings.breakMinutes",
        Num::Int(|s| &mut s.break_minutes),
        whole(10.0, 120.0, 5.0),
    )
    .when(break_on)
    .child(),
    Row::toggle("settings.waterReminder", |s| &mut s.water_reminder),
    Row::slider(
        "settings.waterMinutes",
        Num::Int(|s| &mut s.water_minutes),
        whole(15.0, 240.0, 5.0),
    )
    .when(water_on)
    .child(),
];

// ---- Screenshots --------------------------------------------------------------------------------

const CAPTURE: &[Row] = &[
    Row::section("settings.capture.saving"),
    Row::toggle("settings.capture.saveToDisk", |s| {
        &mut s.capture_save_to_disk
    }),
    Row::toggle("settings.capture.copyToClipboard", |s| {
        &mut s.capture_copy_to_clipboard
    }),
    Row::text(
        "settings.capture.folder",
        |s| &mut s.capture_screenshot_dir,
        TextKind::Plain,
    ),
    Row::button(
        "settings.capture.openFolder",
        Button::new(
            "settings.capture.openFolder.btn",
            crate::capture::open_folder_action,
        ),
    ),
    Row::section("settings.secShortcuts"),
    Row::note("settings.capture.hint"),
    hotkey_row!(
        "settings.capture.areaHotkey",
        capture_area_hotkey,
        crate::capture::hotkeys::Command::Area.id()
    ),
    hotkey_row!(
        "settings.capture.fullHotkey",
        capture_full_hotkey,
        crate::capture::hotkeys::Command::Full.id()
    ),
    hotkey_row!(
        "settings.capture.ocrHotkey",
        capture_ocr_hotkey,
        crate::capture::hotkeys::Command::Ocr.id()
    ),
    hotkey_row!(
        "settings.capture.colorHotkey",
        capture_color_hotkey,
        crate::capture::hotkeys::Command::Color.id()
    ),
    hotkey_row!(
        "settings.capture.qrHotkey",
        capture_qr_hotkey,
        crate::capture::hotkeys::Command::Qr.id()
    ),
    Row::section("settings.capture.ocr"),
    Row::button(
        "settings.capture.ocrFile",
        Button::new(
            "settings.capture.ocrFile.btn",
            crate::capture::ocr_file_action,
        ),
    ),
    Row::text(
        "settings.capture.ocrLanguage",
        |s| &mut s.capture_ocr_language,
        TextKind::Plain,
    ),
];

// ---- OBS ----------------------------------------------------------------------------------------

const OBS: &[Row] = &[
    Row::section("nav.obs"),
    Row::toggle("settings.pillStatusObs", |s| &mut s.pill_status_obs),
    Row::port("settings.obsPort", |s| &mut s.obs_websocket_port)
        .when(obs_used)
        .why_off("settings.why.obs"),
    Row::secret("settings.obsPassword", |s| &mut s.obs_websocket_password)
        .when(obs_used)
        .why_off("settings.why.obs"),
];

// ---- Calendar and weather -----------------------------------------------------------------------

const CALENDAR: &[Row] = &[
    Row::section("settings.secCalendar"),
    Row::secret("settings.calendar.sources", |s| &mut s.calendar_sources)
        .hint(Hint::Key("settings.calendar.sourcesHint")),
    Row::slider(
        "settings.calendar.days",
        Num::Int(|s| &mut s.calendar_days),
        whole(1.0, 14.0, 1.0),
    ),
    Row::slider(
        "settings.calendar.refresh",
        Num::Int(|s| &mut s.calendar_refresh_minutes),
        whole(5.0, 240.0, 5.0),
    ),
    Row::toggle("settings.calendar.hideTitles", |s| {
        &mut s.calendar_hide_titles
    }),
    Row::toggle("settings.pillNextEvent", |s| &mut s.pill_next_event),
    Row::section("settings.widget.weather"),
    Row::toggle("settings.enableWeather", |s| &mut s.enable_weather),
    Row::text(
        "settings.manualCity",
        |s| &mut s.manual_city,
        TextKind::Plain,
    )
    .placeholder("settings.manualCity.placeholder")
    .when(weather)
    .child(),
];

// ---- Spotlight ----------------------------------------------------------------------------------

const SPOTLIGHT: &[Row] = &[
    Row::section("settings.nav.spotlight"),
    Row::toggle("settings.spotlight.enabled", |s| &mut s.spotlight_enabled),
    Row::text("settings.searchUrl", |s| &mut s.search_url, TextKind::Plain)
        .badge("settings.badge.new")
        .when(spotlight)
        .child(),
    hotkey_row!(
        "settings.spotlight.hotkey",
        spotlight_hotkey,
        crate::notch::hotkey::SPOTLIGHT_ID
    )
    .when(spotlight)
    .child(),
];

// ---- Privacy ------------------------------------------------------------------------------------

fn invisible_hint(_: &NotchSettings) -> String {
    let shortcut = if crate::notch::hotkey::invisible_shortcut_failed() {
        "settings.privacy.invisible.shortcutUnavailable"
    } else {
        "settings.privacy.invisible.shortcut"
    };
    format!("{} {}", tr("settings.privacy.invisible.hint"), tr(shortcut))
}

const CLEAR_LOG_CONFIRM: Confirm = Confirm {
    title: "settings.privacy.clearLog.title",
    message: "settings.privacy.clearLog.confirm",
    detail: None,
    danger: true,
};

const PRIVACY: &[Row] = &[
    Row::section("settings.privacy.section.network"),
    Row::toggle("settings.privacy.localOnly", |s| {
        &mut s.enable_local_only_mode
    }),
    Row::toggle("settings.privacy.onlineLyrics", |s| {
        &mut s.enable_online_lyrics
    })
    .when(online)
    .why_off("settings.why.localOnly"),
    Row::toggle("settings.privacy.ai", |s| &mut s.allow_online_ai)
        .when(online)
        .why_off("settings.why.localOnly"),
    Row::toggle("settings.privacy.subtitles", |s| {
        &mut s.allow_online_subtitles
    })
    .when(online)
    .why_off("settings.why.localOnly"),
    Row::toggle("settings.privacy.weather", |s| &mut s.allow_online_weather)
        .when(online)
        .why_off("settings.why.localOnly"),
    Row::toggle("settings.privacy.pauseOnSaver", |s| {
        &mut s.pause_refresh_on_battery_saver
    })
    .hint(Hint::Key("settings.privacy.pauseOnSaver.hint"))
    .when(online)
    .why_off("settings.why.localOnly"),
    Row::section("settings.privacy.section.sensors"),
    Row::toggle("settings.privacy.indicators", |s| {
        &mut s.enable_privacy_indicators
    }),
    Row::toggle("settings.privacy.browserUrl", |s| {
        &mut s.enable_browser_url_inspection
    }),
    Row::toggle("settings.privacy.invisible", |s| &mut s.invisible_mode)
        .hint(Hint::Dynamic(invisible_hint)),
    Row::section("settings.privacy.section.storage"),
    Row::custom(
        "settings.privacy.clearLog",
        Control::Button(
            Button::new("settings.privacy.clearLog", actions::clear_log).confirm(CLEAR_LOG_CONFIRM),
        ),
    )
    .hint(Hint::None),
    Row::button(
        "settings.clearCache",
        Button::new("settings.clearCache", actions::clear_cache)
            .confirm(actions::CLEAR_CACHE_CONFIRM),
    ),
];

// ---- Clipboard and LocalSend --------------------------------------------------------------------

const CAPTURE_MODES: &[(&str, &str)] = &[
    ("off", "settings.trayCaptureMode.off"),
    ("text", "settings.trayCaptureMode.text"),
    ("media", "settings.trayCaptureMode.media"),
    ("all", "settings.trayCaptureMode.all"),
];

const CLIPBOARD: &[Row] = &[
    Row::section("settings.tray.saving"),
    Row::note("settings.trayAdvanced.hint"),
    Row::choice(
        "settings.trayCaptureMode",
        Store::Str(|s| &mut s.clipboard_capture_mode),
        Options::Fixed(CAPTURE_MODES),
    ),
    Row::slider(
        "settings.trayCaptureDelay",
        Num::Int(|s| &mut s.clipboard_capture_delay),
        Range::new(100.0, 2000.0, 50.0, " ms"),
    )
    .when(any_capture)
    .why_off("settings.why.capture"),
    Row::toggle("settings.trayDeleteSensitive", |s| {
        &mut s.clipboard_auto_delete_sensitive
    }),
    Row::section("settings.secTrayLimits"),
    Row::text(
        "settings.trayExcludedApps",
        |s| &mut s.clipboard_excluded_apps,
        TextKind::Plain,
    ),
    Row::slider(
        "settings.trayMaxEntries",
        Num::Int(|s| &mut s.clipboard_max_entries),
        Range::new(10.0, 10_000.0, 10.0, ""),
    ),
    Row::slider(
        "settings.trayMaxSize",
        Num::Int(|s| &mut s.clipboard_max_size_mb),
        Range::new(64.0, 16_384.0, 64.0, " MB"),
    ),
    Row::slider(
        "settings.trayRetentionDays",
        Num::Int(|s| &mut s.clipboard_retention_days),
        Range::new(1.0, 3650.0, 1.0, "settings.unit.days"),
    ),
    Row::section("settings.secShortcuts"),
    hotkey_row!(
        "settings.clipboardHotkey",
        clipboard_hotkey,
        crate::notch::hotkey::CLIPBOARD_ID
    ),
    hotkey_row!(
        "settings.plainPasteHotkey",
        clipboard_plain_paste_hotkey,
        crate::notch::hotkey::PLAIN_PASTE_ID
    ),
];

const LOCALSEND: &[Row] = &[
    Row::section("nav.localsend"),
    Row::toggle("settings.trayLocalSend", |s| &mut s.clipboard_localsend),
    Row::note("settings.trayLocalSend.applied")
        .shown(localsend_applied)
        .child(),
    Row::toggle("settings.trayLocalSend.receive", |s| {
        &mut s.localsend_receive
    })
    .when(localsend_on)
    .why_off("settings.why.localsend")
    .child(),
    Row::toggle("settings.trayLocalSend.autoAccept", |s| {
        &mut s.localsend_auto_accept
    })
    .when(localsend_receiving)
    .why_off("settings.why.localsendReceive")
    .child(),
    Row::warning("settings.trayLocalSend.autoAccept.warning")
        .shown(localsend_auto_accepting)
        .child(),
    Row::button(
        "settings.trayLocalSend.saveDir",
        Button::new(
            "settings.trayLocalSend.saveDir.btn",
            actions::pick_localsend_dir,
        )
        .status(localsend_dir_status),
    )
    .when(localsend_receiving)
    .why_off("settings.why.localsendReceive")
    .child(),
    Row::button(
        "settings.trayLocalSend.saveDir.reset",
        Button::new(
            "settings.trayLocalSend.saveDir.reset.btn",
            actions::reset_localsend_dir,
        ),
    )
    .hint(Hint::None)
    .when(localsend_receiving)
    .shown(localsend_custom_dir)
    .child(),
    Row::text(
        "settings.trayLocalSend.pin",
        |s| &mut s.localsend_pin,
        TextKind::Pin,
    )
    .placeholder("settings.trayLocalSend.pin.placeholder")
    .when(localsend_receiving)
    .why_off("settings.why.localsendReceive")
    .child(),
];

// ---- Media --------------------------------------------------------------------------------------

fn lyrics_items(s: &NotchSettings) -> Vec<String> {
    normalize_provider_order(Some(&s.lyrics_provider_priority))
        .into_iter()
        .map(str::to_owned)
        .collect()
}

fn store_lyrics(s: &mut NotchSettings, items: &[String]) {
    s.lyrics_provider_priority = items.join(",");
}

fn lyrics_detail(name: &str) -> String {
    let key = match name {
        "AMLL TTML DB" => "settings.lyrics.provider.amll.desc",
        "NetEase" => "settings.lyrics.provider.netease.desc",
        "Kugou" => "settings.lyrics.provider.kugou.desc",
        "QQ Music" => "settings.lyrics.provider.qqmusic.desc",
        "LRCLIB" => "settings.lyrics.provider.lrclib.desc",
        "lrc mux" => "settings.lyrics.provider.lrcmux.desc",
        _ => return String::new(),
    };
    tr(key)
}

const SUBTITLE_MODES: [&str; 3] = ["native", "english", "auto"];

/// C# `LoadSubtitlePriority`: known modes in the stored order, missing ones appended.
fn subtitle_items(s: &NotchSettings) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(3);
    for token in s.subtitle_priority.split(',').map(str::trim) {
        if SUBTITLE_MODES.contains(&token) && !out.iter().any(|t| t == token) {
            out.push(token.to_owned());
        }
    }
    for mode in SUBTITLE_MODES {
        if !out.iter().any(|t| t == mode) {
            out.push(mode.to_owned());
        }
    }
    out
}

fn store_subtitles(s: &mut NotchSettings, items: &[String]) {
    s.subtitle_priority = items.join(",");
}

fn subtitle_label(key: &str) -> String {
    match key {
        "native" => tr("settings.subtitleMode.native"),
        "english" => tr("settings.subtitleMode.english"),
        "auto" => tr("settings.subtitleMode.auto"),
        other => other.to_owned(),
    }
}

fn plain_label(name: &str) -> String {
    name.to_owned()
}

fn no_detail(_: &str) -> String {
    String::new()
}

const LYRICS_ORDER: OrderList = OrderList {
    items: lyrics_items,
    store: store_lyrics,
    label: plain_label,
    detail: lyrics_detail,
};

const SUBTITLE_ORDER: OrderList = OrderList {
    items: subtitle_items,
    store: store_subtitles,
    label: subtitle_label,
    detail: no_detail,
};

/// The Spotify Canvas opt-in (C# `SpotifyCanvasConsent`): the notice is accepted before the first online lookup.
const CANVAS_CONFIRM: Confirm = Confirm {
    title: "settings.enableSpotifyCanvas",
    message: "settings.enableSpotifyCanvas.hint",
    detail: Some("https://www.spotify.com/us/legal/user-guidelines/"),
    danger: false,
};

/// `TryEnable` / `Revoke`: the switch, the privacy permission and the accepted notice move together.
fn set_canvas(s: &mut NotchSettings, on: bool) {
    s.enable_spotify_canvas = on;
    s.allow_online_canvas = on;
    s.spotify_canvas_consent_version = if on {
        vnotch_core::settings::normalize::SPOTIFY_CANVAS_CONSENT_VERSION
    } else {
        0
    };
}
/// Canvas plays behind the lyrics, so it follows the lyrics switch (`UpdateSpotifyCanvasDependentControls`).
fn canvas_available(s: &NotchSettings) -> bool {
    lyrics(s) && lyrics_online(s)
}
fn canvas_on(s: &NotchSettings) -> bool {
    canvas_available(s) && s.enable_spotify_canvas
}

const MEDIA: &[Row] = &[
    Row::section("settings.media.lyrics"),
    Row::toggle("settings.enableSpotifyLyrics", |s| {
        &mut s.enable_spotify_lyrics
    })
    .when(lyrics_online)
    .why_off("settings.why.onlineLyrics"),
    Row::custom("settings.lyrics.providers", Control::Order(LYRICS_ORDER))
        .when(lyrics)
        .child(),
    Row::toggle("settings.pillLyrics", |s| &mut s.pill_lyrics)
        .when(lyrics)
        .child(),
    Row::section("settings.secSubtitles"),
    Row::toggle("settings.enableYouTubeSubtitles", |s| {
        &mut s.enable_you_tube_subtitles
    })
    .badge(EXPERIMENTAL)
    .when(subtitles_online)
    .why_off("settings.why.onlineSubtitles"),
    Row::toggle("settings.ignoreYouTubeAutoSubtitles", |s| {
        &mut s.ignore_you_tube_auto_subtitles
    })
    .when(subtitles)
    .child(),
    Row::custom("settings.subtitlePriority", Control::Order(SUBTITLE_ORDER))
        .when(subtitles)
        .child(),
    Row::section("settings.media.cover"),
    Row::toggle("settings.mediaArtBackground", |s| {
        &mut s.show_media_art_background
    }),
    Row::toggle("settings.enableSubjectBlur", |s| &mut s.enable_subject_blur)
        .when(blur)
        .child(),
    Row::toggle("settings.enableSmartCrop", |s| &mut s.enable_smart_crop),
    Row::toggle_with(
        "settings.privacy.canvas",
        |s| &mut s.enable_spotify_canvas,
        Some(set_canvas),
        Some(CANVAS_CONFIRM),
    )
    .when(online)
    .why_off("settings.why.localOnly"),
    Row::slider(
        "settings.spotifyCanvasBrightness",
        Num::Float(|s| &mut s.spotify_canvas_brightness),
        glass_percent(20.0, 100.0, 5.0),
    )
    .when(canvas_on)
    .child(),
    Row::toggle("settings.keepMediaPinned", |s| {
        &mut s.keep_media_pinned_on_track_change
    }),
    devices::VISUALIZER,
];

// ---- System -------------------------------------------------------------------------------------

const GPU: &[(&str, &str)] = &[
    ("0", "settings.gpuPreference.auto"),
    ("1", "settings.gpuPreference.igpu"),
    ("2", "settings.gpuPreference.dgpu"),
];

const PRIORITIES: &[(&str, &str)] = &[
    ("Normal", "settings.processPriority.normal"),
    ("High", "settings.processPriority.high"),
];

fn gpu_restart_note(_: &NotchSettings) -> String {
    format!(
        "{}\n{}",
        tr("settings.gpuPreference.hint"),
        tr("settings.gpuPreference.restart")
    )
}

/// Starts an update check; the status line shows the progress and the result.
fn check_updates(_: &mut ActionCx<'_>) -> Option<Notice> {
    crate::notch::check_for_updates();
    None
}

/// Live result of the update check, shown under the check button.
fn check_status(_: &NotchSettings) -> Option<Notice> {
    match crate::updates::service()?.status().0 {
        CheckState::Idle => None,
        CheckState::Checking => Some(Notice::new(tr("settings.checkingUpdates"), Tone::Muted)),
        CheckState::Current => Some(Notice::new(tr("settings.upToDate"), Tone::Success)),
        CheckState::Available(r) => Some(Notice::new(
            tr_with("settings.updateAvailable", &[r.version.as_str()]),
            Tone::Success,
        )),
        CheckState::Failed(_) => Some(Notice::new(tr("update.releaseUnavailable"), Tone::Error)),
    }
}

/// Whether the last check found a release to offer.
fn update_on_offer() -> bool {
    crate::updates::service().is_some_and(|s| matches!(s.status().0, CheckState::Available(_)))
}

/// Downloads and installs the offered update (or launches the verified installer).
fn install_update(_: &mut ActionCx<'_>) -> Option<Notice> {
    crate::notch::status::update_clicked();
    None
}

/// Caption of the install button for the current download state.
fn install_caption(_: &NotchSettings) -> String {
    match crate::updates::service().map(|s| s.status().1) {
        Some(DownloadState::Ready(_)) => tr("update.readyToUpdate"),
        Some(DownloadState::Running { .. }) => tr("update.downloading"),
        _ => tr("settings.download"),
    }
}

/// Download progress or failure, shown under the install button.
fn download_status(_: &NotchSettings) -> Option<Notice> {
    match crate::updates::service()?.status().1 {
        DownloadState::Running { downloaded, total } => {
            let label = crate::widgets::notch_chrome::update_progress_label()?;
            let notice = Notice::new(label, Tone::Warning);
            Some(match total {
                Some(t) if t > 0 => notice.progress(downloaded.saturating_mul(100) / t),
                _ => notice,
            })
        }
        DownloadState::Failed(_) => Some(Notice::new(tr("error.updateFailed"), Tone::Error)),
        DownloadState::Idle | DownloadState::Ready(_) => None,
    }
}

const SYSTEM: &[Row] = &[
    Row::section("settings.system.start"),
    Row::toggle("settings.autoStart", |s| &mut s.auto_start),
    Row::toggle("settings.helloGreeting", |s| &mut s.enable_hello_greeting),
    Row::choice(
        "settings.language",
        Store::Str(|s| &mut s.language),
        Options::Languages,
    ),
    Row::section("settings.performance"),
    Row::custom("settings.performance.presets", Control::Presets),
    Row::toggle("settings.enableBlurEffects", |s| &mut s.enable_blur_effects),
    Row::toggle("settings.animationFps.auto", |s| &mut s.auto_animation_fps)
        .hint(Hint::Key("settings.animationFps.hint")),
    Row::slider(
        "settings.animationFps",
        Num::Int(|s| &mut s.animation_fps),
        whole(30.0, 550.0, 1.0),
    )
    .when(manual_fps)
    .child(),
    Row::choice(
        "settings.gpuPreference",
        Store::Int(|s| &mut s.gpu_preference),
        Options::Fixed(GPU),
    )
    .hint(Hint::Dynamic(gpu_restart_note))
    .badge("settings.badge.restartRequired"),
    Row::choice(
        "settings.processPriority",
        Store::Str(|s| &mut s.process_priority),
        Options::Fixed(PRIORITIES),
    ),
    Row::toggle("settings.enableDebugMode", |s| &mut s.enable_debug_mode),
    Row::section("settings.section.backup"),
    Row::button(
        "settings.exportSettings",
        Button::new("settings.exportSettings.btn", actions::export),
    ),
    Row::button(
        "settings.importSettings",
        Button::new("settings.importSettings.btn", actions::import),
    ),
    Row::button(
        "settings.btn.reset",
        Button::new("settings.btn.reset", reset_defaults).confirm(RESET_CONFIRM),
    ),
    Row::section("settings.nav.updates"),
    Row::toggle("settings.privacy.autoUpdates", |s| {
        &mut s.auto_check_updates
    })
    .hint(Hint::Key("settings.privacy.autoUpdates.hint"))
    .when(online)
    .why_off("settings.why.localOnly"),
    Row::toggle("settings.updates.prerelease", |s| {
        &mut s.include_prerelease_updates
    })
    .hint(Hint::Key("settings.updates.prerelease.hint"))
    .when(online)
    .why_off("settings.why.localOnly"),
    Row::button(
        "tooltip.checkUpdates",
        Button::new("settings.checkUpdate", check_updates).status(check_status),
    )
    .when(online)
    .why_off("settings.why.localOnly"),
    Row::button(
        "settings.downloadInstall",
        Button {
            primary: true,
            ..Button::new("settings.download", install_update)
                .caption_fn(install_caption)
                .status(download_status)
        },
    )
    .hint(Hint::None)
    .shown(|_| update_on_offer())
    .when(online)
    .why_off("settings.why.localOnly"),
];

/// Every page, in sidebar order.
pub const PAGES: &[Page] = &[
    Page {
        id: "appearance",
        label: "settings.nav.appearance",
        tooltip: "tooltip.nav.appearance",
        rows: APPEARANCE,
    },
    Page {
        id: "pill",
        label: "settings.secPill",
        tooltip: "tooltip.nav.pill",
        rows: PILL,
    },
    Page {
        id: "expanded",
        label: "settings.secExpanded",
        tooltip: "tooltip.nav.expanded",
        rows: EXPANDED,
    },
    Page {
        id: "behavior",
        label: "settings.nav.behavior",
        tooltip: "tooltip.nav.behavior",
        rows: BEHAVIOR,
    },
    Page {
        id: "media",
        label: "nav.media",
        tooltip: "tooltip.nav.media",
        rows: MEDIA,
    },
    Page {
        id: "clipboard",
        label: "nav.clipboard",
        tooltip: "tooltip.nav.clipboard",
        rows: CLIPBOARD,
    },
    Page {
        id: "localsend",
        label: "nav.localsend",
        tooltip: "tooltip.nav.localsend",
        rows: LOCALSEND,
    },
    Page {
        id: "capture",
        label: "settings.capture",
        tooltip: "tooltip.nav.capture",
        rows: CAPTURE,
    },
    Page {
        id: "obs",
        label: "nav.obs",
        tooltip: "tooltip.nav.obs",
        rows: OBS,
    },
    Page {
        id: "aiusage",
        label: "nav.aiUsage",
        tooltip: "tooltip.nav.aiusage",
        rows: ai_usage_page::ROWS,
    },
    Page {
        id: "speech",
        label: "settings.nav.speech",
        tooltip: "tooltip.nav.speech",
        rows: speech_page::ROWS,
    },
    Page {
        id: "calendar",
        label: "settings.nav.calendarWeather",
        tooltip: "tooltip.nav.calendarWeather",
        rows: CALENDAR,
    },
    Page {
        id: "spotlight",
        label: "settings.nav.spotlight",
        tooltip: "tooltip.nav.spotlight",
        rows: SPOTLIGHT,
    },
    Page {
        id: "system",
        label: "settings.nav.system",
        tooltip: "tooltip.nav.system",
        rows: SYSTEM,
    },
    Page {
        id: "privacy",
        label: "settings.nav.privacy",
        tooltip: "tooltip.nav.privacy",
        rows: PRIVACY,
    },
];

/// The index in [`PAGES`] of the page with `id`.
#[must_use]
pub fn index_of(id: &str) -> Option<usize> {
    PAGES.iter().position(|page| page.id == id)
}

/// Icon of the sidebar page `id`: a Phosphor path on the 256-unit grid, fitted to the 16-DIP slot.
pub(super) fn icon(id: &str) -> &'static str {
    /// Some notch icons start with a XAML fill rule, which Slint's path parser rejects.
    fn plain(d: &'static str) -> &'static str {
        d.strip_prefix("F1 ").unwrap_or(d)
    }
    match id {
        "appearance" => {
            "M120 40V16a8 8 0 0 1 16 0v24a8 8 0 0 1-16 0m72 88a64 64 0 1 1-64-64a64.07 64.07 0 0 1 64 64m-16 0a48 48 0 1 0-48 48a48.05 48.05 0 0 0 48-48M58.34 69.66a8 8 0 0 0 11.32-11.32l-16-16a8 8 0 0 0-11.32 11.32Zm0 116.68l-16 16a8 8 0 0 0 11.32 11.32l16-16a8 8 0 0 0-11.32-11.32M192 72a8 8 0 0 0 5.66-2.34l16-16a8 8 0 0 0-11.32-11.32l-16 16A8 8 0 0 0 192 72m5.66 114.34a8 8 0 0 0-11.32 11.32l16 16a8 8 0 0 0 11.32-11.32ZM48 128a8 8 0 0 0-8-8H16a8 8 0 0 0 0 16h24a8 8 0 0 0 8-8m80 80a8 8 0 0 0-8 8v24a8 8 0 0 0 16 0v-24a8 8 0 0 0-8-8m112-88h-24a8 8 0 0 0 0 16h24a8 8 0 0 0 0-16"
        }
        "behavior" => {
            "M176 56H80a72 72 0 0 0 0 144h96a72 72 0 0 0 0-144m0 128H80a56 56 0 0 1 0-112h96a56 56 0 0 1 0 112M80 88a40 40 0 1 0 40 40a40 40 0 0 0-40-40m0 64a24 24 0 1 1 24-24a24 24 0 0 1-24 24"
        }
        "system" => {
            "M152 96h-48a8 8 0 0 0-8 8v48a8 8 0 0 0 8 8h48a8 8 0 0 0 8-8v-48a8 8 0 0 0-8-8m-8 48h-32v-32h32Zm88 0h-16v-32h16a8 8 0 0 0 0-16h-16V56a16 16 0 0 0-16-16h-40V24a8 8 0 0 0-16 0v16h-32V24a8 8 0 0 0-16 0v16H56a16 16 0 0 0-16 16v40H24a8 8 0 0 0 0 16h16v32H24a8 8 0 0 0 0 16h16v40a16 16 0 0 0 16 16h40v16a8 8 0 0 0 16 0v-16h32v16a8 8 0 0 0 16 0v-16h40a16 16 0 0 0 16-16v-40h16a8 8 0 0 0 0-16m-32 56H56V56h144z"
        }
        "privacy" => {
            "M208 40H48a16 16 0 0 0-16 16v56c0 52.72 25.52 84.67 46.93 102.19c23.06 18.86 46 25.26 47 25.53a8 8 0 0 0 4.2 0c1-.27 23.91-6.67 47-25.53C198.48 196.67 224 164.72 224 112V56a16 16 0 0 0-16-16m0 72c0 37.07-13.66 67.16-40.6 89.42a129.3 129.3 0 0 1-39.4 22.2a128.3 128.3 0 0 1-38.92-21.81C61.82 179.51 48 149.3 48 112V56h160ZM82.34 141.66a8 8 0 0 1 11.32-11.32L112 148.69l50.34-50.35a8 8 0 0 1 11.32 11.32l-56 56a8 8 0 0 1-11.32 0Z"
        }
        "aiusage" => {
            "M197.58 129.06L146 110l-19-51.62a15.92 15.92 0 0 0-29.88 0L78 110l-51.62 19a15.92 15.92 0 0 0 0 29.88L78 178l19 51.62a15.92 15.92 0 0 0 29.88 0L146 178l51.62-19a15.92 15.92 0 0 0 0-29.88ZM137 164.22a8 8 0 0 0-4.74 4.74L112 223.85L91.78 169a8 8 0 0 0-4.78-4.78L32.15 144L87 123.78a8 8 0 0 0 4.78-4.78L112 64.15L132.22 119a8 8 0 0 0 4.74 4.74L191.85 144ZM144 40a8 8 0 0 1 8-8h16V16a8 8 0 0 1 16 0v16h16a8 8 0 0 1 0 16h-16v16a8 8 0 0 1-16 0V48h-16a8 8 0 0 1-8-8m104 48a8 8 0 0 1-8 8h-8v8a8 8 0 0 1-16 0v-8h-8a8 8 0 0 1 0-16h8v-8a8 8 0 0 1 16 0v8h8a8 8 0 0 1 8 8"
        }
        "speech" => {
            "M128 176a48.05 48.05 0 0 0 48-48V64a48 48 0 0 0-96 0v64a48.05 48.05 0 0 0 48 48M96 64a32 32 0 0 1 64 0v64a32 32 0 0 1-64 0Zm40 143.6V240a8 8 0 0 1-16 0v-32.4A80.11 80.11 0 0 1 48 128a8 8 0 0 1 16 0a64 64 0 0 0 128 0a8 8 0 0 1 16 0a80.11 80.11 0 0 1-72 79.6"
        }
        "pill" => {
            "M176 56H80a72 72 0 0 0 0 144h96a72 72 0 0 0 0-144m0 128H80a56 56 0 0 1 0-112h96a56 56 0 0 1 0 112"
        }
        "expanded" => {
            "M208 40H48a16 16 0 0 0-16 16v144a16 16 0 0 0 16 16h160a16 16 0 0 0 16-16V56a16 16 0 0 0-16-16m0 160H48V104h160Zm0-112H48V56h160Z"
        }
        "media" => {
            "M212.92 17.69a8 8 0 0 0-6.86-1.45l-128 32A8 8 0 0 0 72 56v110.08A36 36 0 1 0 88 196V62.25l112-28v99.83A36 36 0 1 0 216 164V24a8 8 0 0 0-3.08-6.31M52 216a20 20 0 1 1 20-20a20 20 0 0 1-20 20m128-32a20 20 0 1 1 20-20a20 20 0 0 1-20 20"
        }
        "capture" => {
            "M208 56h-27.72l-13.63-20.44A8 8 0 0 0 160 32H96a8 8 0 0 0-6.65 3.56L75.71 56H48a24 24 0 0 0-24 24v112a24 24 0 0 0 24 24h160a24 24 0 0 0 24-24V80a24 24 0 0 0-24-24m8 136a8 8 0 0 1-8 8H48a8 8 0 0 1-8-8V80a8 8 0 0 1 8-8h32a8 8 0 0 0 6.66-3.56L100.28 48h55.43l13.63 20.44A8 8 0 0 0 176 72h32a8 8 0 0 1 8 8ZM128 88a44 44 0 1 0 44 44a44.05 44.05 0 0 0-44-44m0 72a28 28 0 1 1 28-28a28 28 0 0 1-28 28"
        }
        "spotlight" => {
            "m229.66 218.34l-50.07-50.06a88.11 88.11 0 1 0-11.31 11.31l50.06 50.07a8 8 0 0 0 11.32-11.32M40 112a72 72 0 1 1 72 72a72.08 72.08 0 0 1-72-72"
        }
        "clipboard" => plain(NAV_TRAY),
        "localsend" => plain(NAV_LOCALSEND),
        "calendar" => plain(NAV_CALENDAR),
        "obs" => plain(NAV_OBS),
        _ => {
            "m213.66 82.34l-56-56A8 8 0 0 0 152 24H56a16 16 0 0 0-16 16v176a16 16 0 0 0 16 16h144a16 16 0 0 0 16-16V88a8 8 0 0 0-2.34-5.66M160 51.31L188.69 80H160ZM200 216H56V40h88v48a8 8 0 0 0 8 8h48zm-32-80a8 8 0 0 1-8 8H96a8 8 0 0 1 0-16h64a8 8 0 0 1 8 8m0 32a8 8 0 0 1-8 8H96a8 8 0 0 1 0-16h64a8 8 0 0 1 8 8"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_page_overloads_the_reader() {
        let s = NotchSettings::default();
        assert!(PAGES.len() <= 15, "{} pages", PAGES.len());
        for page in PAGES {
            let is_heading = |r: &Row| matches!(r.control, Control::Section);
            assert!(
                page.rows.first().is_some_and(is_heading),
                "{} starts with a group heading",
                page.id
            );
            let groups = page.rows.iter().filter(|r| is_heading(r)).count();
            assert!(groups <= 7, "{}: {groups} groups", page.id);
            let (mut heading, mut count) = ("", 0);
            for row in page.rows {
                if is_heading(row) {
                    (heading, count) = (row.label, 0);
                } else if !row.child
                    && !matches!(row.control, Control::Note | Control::Warning)
                    && row.visible.is_none_or(|shown| shown(&s))
                {
                    count += 1;
                    assert!(count <= 7, "{} / {heading}: {count} rows", page.id);
                }
            }
        }
    }

    #[test]
    fn subtitle_order_keeps_known_tokens_and_appends_missing() {
        let s = NotchSettings {
            subtitle_priority: "auto, bogus,auto,native".to_owned(),
            ..NotchSettings::default()
        };
        assert_eq!(subtitle_items(&s), ["auto", "native", "english"]);
    }

    #[test]
    fn lyrics_and_subtitle_toggles_follow_the_privacy_switches() {
        let mut s = NotchSettings::default();
        assert!(lyrics_online(&s) && subtitles_online(&s));
        s.enable_online_lyrics = false;
        s.allow_online_subtitles = false;
        assert!(!lyrics_online(&s) && !subtitles_online(&s));
        s.enable_online_lyrics = true;
        s.allow_online_subtitles = true;
        s.enable_local_only_mode = true;
        assert!(!lyrics_online(&s) && !subtitles_online(&s));
    }

    #[test]
    fn reset_look_touches_only_the_look() {
        let mut s = NotchSettings {
            theme: "nord".to_owned(),
            accent_color: "Teal".to_owned(),
            enable_dynamic_island_mode: true,
            width: 300,
            pill_radius_percent: 20,
            pill_show_line: false,
            notch_style: "liquidglass".to_owned(),
            notch_roundness: "round".to_owned(),
            notch_text_size: "large".to_owned(),
            notch_card_style: "outlined".to_owned(),
            enable_weather: true,
            ..NotchSettings::default()
        };
        let mut cx = ActionCx {
            hwnd: std::ptr::null_mut(),
            draft: &mut s,
        };
        assert!(reset_appearance(&mut cx).is_none());
        let d = NotchSettings::default();
        assert_eq!(
            (
                s.accent_color.as_str(),
                s.width,
                s.pill_radius_percent,
                s.pill_show_line
            ),
            (
                d.accent_color.as_str(),
                d.width,
                d.pill_radius_percent,
                d.pill_show_line
            )
        );
        assert!(!s.enable_dynamic_island_mode && s.notch_style == d.notch_style);
        assert_eq!(s.notch_roundness, d.notch_roundness);
        assert_eq!(s.notch_text_size, d.notch_text_size);
        assert_eq!(s.notch_card_style, d.notch_card_style);
        assert_eq!(s.theme, "midnight");
        assert!(s.enable_weather, "settings outside the look stay");
    }

    #[test]
    fn a_dimmed_row_says_why_and_an_enabled_one_does_not() {
        let r = row("settings.width");
        let mut s = NotchSettings::default();
        assert!(
            super::super::rowtext::hint_text(r, &s).is_none_or(|t| t != tr("settings.why.docked"))
        );
        s.enable_dynamic_island_mode = true;
        assert_eq!(
            super::super::rowtext::hint_text(r, &s).as_deref(),
            Some(tr("settings.why.docked").as_str())
        );
    }

    fn row(label: &str) -> &'static Row {
        PAGES
            .iter()
            .flat_map(|p| p.rows.iter())
            .find(|r| r.label == label)
            .expect("row exists")
    }

    #[test]
    fn pet_and_garland_exclude_each_other() {
        use crate::settings_ui::edit::set_toggle;
        let mut s = NotchSettings::default();
        set_toggle(row("settings.pillPet"), &mut s, true);
        set_toggle(row("settings.pillGarland"), &mut s, true);
        assert!(s.pill_garland && !s.pill_pet);
        set_toggle(row("settings.pillPet"), &mut s, true);
        assert!(s.pill_pet && !s.pill_garland);
        set_toggle(row("settings.pillPet"), &mut s, false);
        assert!(!s.pill_pet && !s.pill_garland);
    }

    #[test]
    fn liquid_edge_rows_are_inert_on_the_island_and_the_glass_skin() {
        let enabled = |label: &str, s: &NotchSettings| (row(label).enabled.expect("gated"))(s);
        let mut s = NotchSettings::default();
        for label in [
            "settings.pillAnimate",
            "settings.pillWaveSpeed",
            "settings.pillCursorReach",
            "settings.pillShowLine",
        ] {
            assert!(enabled(label, &s), "{label} docked");
        }
        s.enable_dynamic_island_mode = true;
        for label in [
            "settings.pillAnimate",
            "settings.pillWaveSpeed",
            "settings.pillCursorReach",
            "settings.pillShowLine",
        ] {
            assert!(!enabled(label, &s), "{label} island");
        }
        s.enable_dynamic_island_mode = false;
        "liquidglass".clone_into(&mut s.notch_style);
        assert!(!enabled("settings.pillAnimate", &s));
        assert!(!enabled("settings.pillWaveDepth", &s));
        s.notch_style = NotchSettings::default().notch_style;
        s.pill_animate = false;
        assert!(
            !enabled("settings.pillShowLine", &s),
            "no liquid pill, no line"
        );
    }

    #[test]
    fn clock_page_style_applies_to_the_clock_widget_only() {
        let mut s = NotchSettings::default();
        assert!(s.expanded_widget.eq_ignore_ascii_case("clock"));
        assert!((row("settings.clockPageStyle").enabled.expect("gated"))(&s));
        "calendar".clone_into(&mut s.expanded_widget);
        assert!(!(row("settings.clockPageStyle").enabled.expect("gated"))(
            &s
        ));
    }

    #[test]
    fn localsend_receive_rows_wait_for_localsend_and_for_receiving() {
        let enabled = |label: &str, s: &NotchSettings| (row(label).enabled.expect("gated"))(s);
        let mut s = NotchSettings::default();
        let dependents = [
            "settings.trayLocalSend.autoAccept",
            "settings.trayLocalSend.saveDir",
            "settings.trayLocalSend.pin",
        ];
        assert!(enabled("settings.trayLocalSend.receive", &s));
        assert!(dependents.iter().all(|l| enabled(l, &s)));
        s.localsend_receive = false;
        assert!(enabled("settings.trayLocalSend.receive", &s));
        assert!(dependents.iter().all(|l| !enabled(l, &s)));
        s.localsend_receive = true;
        s.clipboard_localsend = false;
        assert!(!enabled("settings.trayLocalSend.receive", &s));
        assert!(dependents.iter().all(|l| !enabled(l, &s)));
    }

    #[test]
    fn the_obs_port_row_keeps_the_previous_port_on_bad_input() {
        use crate::settings_ui::edit::{Refused, set_text, text_value};
        let port = row("settings.obsPort");
        let mut s = NotchSettings::default();
        for (typed, kept) in [(" 1 ", 1), ("65535", 65_535), ("4456", 4456)] {
            assert_eq!(set_text(port, &mut s, typed), Ok(()), "{typed}");
            assert_eq!(s.obs_websocket_port, kept);
        }
        for bad in ["0", "65536", "-1", "44a5", "44.5"] {
            assert_eq!(set_text(port, &mut s, bad), Err(Refused::Port), "{bad}");
        }
        assert_eq!(text_value(port, &mut s), "4456");
        assert_eq!(set_text(port, &mut s, "  "), Ok(()));
        assert_eq!(s.obs_websocket_port, 0);
        assert_eq!(text_value(port, &mut s), "");
    }

    #[test]
    fn the_localsend_pin_row_refuses_what_a_sender_cannot_type() {
        use crate::settings_ui::edit::{Refused, set_text};
        let pin = row("settings.trayLocalSend.pin");
        let mut s = NotchSettings::default();
        assert_eq!(set_text(pin, &mut s, "  ab12 "), Ok(()));
        assert_eq!(s.localsend_pin, "ab12");
        for bad in ["a b", "12345678901234", "pin-1", "çã"] {
            assert_eq!(set_text(pin, &mut s, bad), Err(Refused::Pin), "{bad}");
        }
        assert_eq!(
            s.localsend_pin, "ab12",
            "a refused PIN keeps the previous one"
        );
        assert_eq!(set_text(pin, &mut s, "123456789012"), Ok(()));
        assert_eq!(set_text(pin, &mut s, ""), Ok(()));
        assert!(
            s.localsend_pin.is_empty(),
            "an empty PIN turns the check off"
        );
    }

    #[test]
    fn the_save_folder_row_names_downloads_until_a_folder_is_chosen() {
        let status = |dir: &str| save_dir_status(dir, "Downloads", "Saving to: {0}");
        let default = status("");
        assert_eq!(default, "Saving to: Downloads");
        assert!(!default.contains("Recebidos"));
        let chosen = status(r"D:\Recebidos");
        assert_eq!(chosen, r"Saving to: D:\Recebidos");
        let mut s = NotchSettings::default();
        assert!(!localsend_custom_dir(&s));
        s.localsend_save_dir = r"D:\Recebidos".to_owned();
        assert!(localsend_custom_dir(&s));
    }
}
