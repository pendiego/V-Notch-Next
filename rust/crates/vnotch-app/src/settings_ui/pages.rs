//! The settings pages, as data, in the order and with the rules of the C# `SettingsWindow.xaml`
//! panels. Keys are the `NotchSettings` JSON fields, so every change lands in the shared
//! `settings.json`; labels and hints are the C# i18n keys.

#![allow(
    clippy::unnecessary_wraps,
    reason = "button actions and status rows share the `ActionFn` and `StatusFn` signatures"
)]

use vnotch_core::lyrics::provider::normalize_provider_order;
use vnotch_core::settings::model::NotchSettings;

use super::edit::{NAV_TABS, nav_tab_visible};
use super::schema::{
    ActionCx, Button, Choice, Confirm, Control, Hint, Notice, Num, Options, OrderList, Page, Range,
    Row, Store, TextKind, Tone,
};
use super::{actions, ai_usage_page, devices, glass, has_tr, speech_page, translation_page};
use crate::i18n::{tr, tr_with};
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
fn local_only(s: &NotchSettings) -> bool {
    s.enable_local_only_mode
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
fn obs_chip(s: &NotchSettings) -> bool {
    s.pill_status_obs
}
fn spotlight(s: &NotchSettings) -> bool {
    s.spotlight_enabled
}
fn any_capture(s: &NotchSettings) -> bool {
    s.clipboard_capture_text || s.clipboard_capture_images || s.clipboard_capture_files
}
/// The applied value, not the draft: discovery starts only after Apply.
fn localsend_applied(_: &NotchSettings) -> bool {
    crate::settings_ui::live::baseline().clipboard_localsend
}
fn ultimate(s: &NotchSettings) -> bool {
    glass::is_glass(s) && s.liquid_glass.use_ultimate_gpu
}

// ---- Skins --------------------------------------------------------------------------------------

const SKINS: &[(&str, &str)] = &[
    ("default", "settings.skin.default"),
    ("liquidglass", "settings.skin.liquidglass"),
];

const LAYOUT_PRESETS: [(&str, &str); 4] = [
    ("minimal", "settings.layoutPreset.minimal"),
    ("balanced", "settings.layoutPreset.balanced"),
    ("full", "settings.layoutPreset.full"),
    ("custom", "settings.layoutPreset.custom"),
];

/// What a content preset decides: the tabs (Media always stays), the home widget and what the folded pill shows.
struct Content {
    tabs: String,
    widget: String,
    weather: bool,
    sensors: bool,
    chips: [bool; 4],
}

fn content_of(s: &NotchSettings) -> Content {
    let mut tokens: Vec<_> = NAV_TABS
        .iter()
        .map(|(t, _)| *t)
        .filter(|t| nav_tab_visible(s, t))
        .collect();
    tokens.sort_unstable();
    Content {
        tabs: tokens.join(","),
        widget: s.expanded_widget.clone(),
        weather: s.pill_show_weather,
        sensors: s.pill_show_sensors,
        chips: [
            s.pill_status_steam,
            s.pill_status_downloads,
            s.pill_status_obs,
            s.pill_status_vpn,
        ],
    }
}

fn set_content(s: &mut NotchSettings, tabs: &str, widget: &str, pill: (bool, bool, bool)) {
    tabs.clone_into(&mut s.visible_nav_tabs);
    s.hide_camera = false;
    s.module_controls = true;
    widget.clone_into(&mut s.expanded_widget);
    (s.pill_show_weather, s.pill_show_sensors) = (pill.0, pill.1);
    (
        s.pill_status_steam,
        s.pill_status_downloads,
        s.pill_status_obs,
        s.pill_status_vpn,
    ) = (pill.2, pill.2, pill.2, pill.2);
}

/// Applies a content preset to `s`; "custom" leaves the settings as they are.
fn apply_layout_preset(s: &mut NotchSettings, id: &str) {
    const ALL: &str =
        "Media,Secondary,Timer,AudioMixer,Camera,AiUsage,Controls,Notes,Battery,LocalSend";
    match id {
        "minimal" => set_content(s, "Media,Secondary,Timer", "clock", (false, false, false)),
        "balanced" => set_content(s, ALL, "clock", (true, false, false)),
        "full" => set_content(s, ALL, "clock", (true, true, true)),
        _ => {}
    }
}

/// The preset whose content `s` shows, or "custom" after any hand edit.
fn layout_preset(s: &NotchSettings) -> String {
    let now = content_of(s);
    for id in ["minimal", "balanced", "full"] {
        let mut probe = s.clone();
        apply_layout_preset(&mut probe, id);
        let want = content_of(&probe);
        if want.tabs == now.tabs
            && want.weather == now.weather
            && want.sensors == now.sensors
            && want.chips == now.chips
            && want.widget == now.widget
        {
            return id.to_owned();
        }
    }
    "custom".to_owned()
}

/// Colour themes by id; names are proper nouns, so they are not translated.
fn theme_options(_: &NotchSettings) -> Vec<Choice> {
    crate::theme::PALETTES
        .iter()
        .map(|p| Choice::new(p.id, p.name))
        .collect()
}

fn layout_preset_options(_: &NotchSettings) -> Vec<Choice> {
    LAYOUT_PRESETS
        .iter()
        .map(|(id, key)| Choice::new(*id, tr(key)))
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

macro_rules! glass_slider {
    ($label:literal, $field:ident, $range:expr) => {
        Row::slider($label, Num::Float(|s| &mut s.liquid_glass.$field), $range)
            .hint(Hint::None)
            .shown(glass::is_glass)
            .then(glass::tuned)
            .child()
    };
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
    defaults.last_run_version.clone_from(&cx.draft.last_run_version);
    defaults.has_seen_cpp26_notice = cx.draft.has_seen_cpp26_notice;
    defaults.auto_start = cx.draft.auto_start;
    *cx.draft = defaults;
    None
}

/// C# `ResetTabOrderButton_Click`: default order, every tab visible.
fn reset_tabs(cx: &mut ActionCx<'_>) -> Option<Notice> {
    const DEFAULT_NAV_TABS: &str =
        "Media,Secondary,Timer,AudioMixer,Camera,AiUsage,Controls,Notes,Battery,LocalSend";
    DEFAULT_NAV_TABS.clone_into(&mut cx.draft.nav_tab_order);
    DEFAULT_NAV_TABS.clone_into(&mut cx.draft.visible_nav_tabs);
    cx.draft.hide_camera = false;
    None
}

/// The Camera tab shows only while `HideCamera` is off and `VisibleNavTabs` lists it: the "Hide camera" row keeps
/// both in step, as the tab list's own Camera checkbox does.
fn sync_camera_tab(s: &mut NotchSettings) {
    s.visible_nav_tabs =
        super::value::csv_with_token(&s.visible_nav_tabs, "Camera", !s.hide_camera);
}

/// The Controls tab shows only while `ModuleControls` is on and `VisibleNavTabs` lists it: the "Controls module" row
/// keeps both in step, so turning the module back on brings a tab the list had dropped back too.
fn sync_controls_tab(s: &mut NotchSettings) {
    s.visible_nav_tabs =
        super::value::csv_with_token(&s.visible_nav_tabs, "Controls", s.module_controls);
}

/// Look of the settings window, in the order of the preview cards.
pub(super) const WINDOW_THEMES: &[(&str, &str)] = &[
    ("dark", "settings.windowTheme.dark"),
    ("light", "settings.windowTheme.light"),
    ("system", "settings.windowTheme.system"),
];

const APPEARANCE: &[Row] = &[
    Row::section("settings.appearance"),
    Row::choice(
        "settings.windowTheme",
        Store::Str(|s| &mut s.settings_window_theme),
        Options::Fixed(WINDOW_THEMES),
    ),
    Row::choice(
        "settings.theme",
        Store::Str(|s| &mut s.theme),
        Options::Dynamic(theme_options),
    ),
    Row::custom("settings.accentColor", Control::Accent),
    Row::choice(
        "settings.layoutPreset",
        Store::Custom(layout_preset, apply_layout_preset),
        Options::Dynamic(layout_preset_options),
    ),
    Row::toggle("settings.pillShowLine", |s| &mut s.pill_show_line).when(liquid_pill),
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
    Row::section("settings.secTabs"),
    Row::custom("settings.navTabs", Control::NavTabs),
    Row::button(
        "settings.tab.reset",
        Button::new("settings.tab.reset", reset_tabs),
    )
    .hint(Hint::None)
    .child(),
    Row::section("settings.secSize"),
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
    Row::warning("settings.glass.advancedWarning").shown(glass::is_glass),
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
    glass_slider!(
        "settings.glass.blur",
        blur_amount,
        glass_percent(0.0, 100.0, 5.0)
    ),
    glass_slider!(
        "settings.glass.refraction",
        refraction,
        glass_percent(0.0, 150.0, 5.0)
    ),
    glass_slider!(
        "settings.glass.edgeBend",
        edge_bend,
        glass_percent(0.0, 1000.0, 10.0)
    ),
    glass_slider!(
        "settings.glass.chrom",
        chromatic_aberration,
        glass_percent(0.0, 100.0, 2.0)
    ),
    glass_slider!(
        "settings.glass.edgeHighlight",
        edge_highlight,
        glass_percent(0.0, 100.0, 2.0)
    ),
    glass_slider!(
        "settings.glass.specular",
        specular,
        glass_percent(0.0, 100.0, 2.0)
    ),
    glass_slider!(
        "settings.glass.fresnel",
        fresnel,
        glass_percent(0.0, 100.0, 2.0)
    ),
    glass_slider!(
        "settings.glass.distortion",
        distortion,
        glass_percent(0.0, 100.0, 2.0)
    ),
    glass_slider!(
        "settings.glass.zRadius",
        z_radius,
        glass_percent(5.0, 60.0, 1.0)
    ),
    glass_slider!(
        "settings.glass.opacity",
        opacity,
        glass_percent(0.0, 100.0, 5.0)
    ),
    glass_slider!(
        "settings.glass.saturation",
        saturation,
        glass_percent(-100.0, 100.0, 5.0)
    ),
    glass_slider!(
        "settings.glass.brightness",
        brightness,
        glass_percent(-50.0, 50.0, 5.0)
    ),
    Row::section("settings.secPill"),
    Row::toggle("settings.pillShowWeather", |s| &mut s.pill_show_weather)
        .when(weather_feed)
        .why_off("settings.why.weather"),
    Row::toggle("settings.pillShowSensors", |s| &mut s.pill_show_sensors)
        .when(no_character)
        .why_off("settings.why.character"),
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
    Row::toggle("settings.pillClockSeconds", |s| &mut s.pill_clock_seconds),
    Row::toggle("settings.pillClock24h", |s| &mut s.pill_clock_24h),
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
    Row::section("settings.secPillStatus"),
    Row::toggle("settings.pillStatusSteam", |s| &mut s.pill_status_steam),
    Row::toggle("settings.pillStatusDownloads", |s| {
        &mut s.pill_status_downloads
    }),
    Row::toggle("settings.pillStatusObs", |s| &mut s.pill_status_obs),
    Row::slider(
        "settings.obsPort",
        Num::Int(|s| &mut s.obs_websocket_port),
        whole(1.0, 65_535.0, 1.0),
    )
    .when(obs_chip)
    .child(),
    Row::secret("settings.obsPassword", |s| &mut s.obs_websocket_password)
        .when(obs_chip)
        .child(),
    Row::toggle("settings.pillStatusVpn", |s| &mut s.pill_status_vpn),
    Row::section("settings.secExpanded"),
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
    Row::toggle("settings.mediaArtBackground", |s| {
        &mut s.show_media_art_background
    }),
    Row::toggle("settings.enableSubjectBlur", |s| &mut s.enable_subject_blur)
        .when(blur)
        .child(),
    Row::toggle("settings.enableSmartCrop", |s| &mut s.enable_smart_crop),
];

const RECORDING_FPS: &[(&str, &str)] = &[
    ("30", "settings.recording.fps.30"),
    ("60", "settings.recording.fps.60"),
];
const RECORDING_QUALITY: &[(&str, &str)] = &[
    ("low", "settings.recording.quality.low"),
    ("medium", "settings.recording.quality.medium"),
    ("high", "settings.recording.quality.high"),
];

// ---- Behavior -----------------------------------------------------------------------------------

const BEHAVIOR: &[Row] = &[
    Row::section("settings.behavior"),
    Row::toggle("settings.remindersEnabled", |s| &mut s.reminders_enabled),
    Row::toggle("settings.autoStart", |s| &mut s.auto_start),
    Row::toggle("settings.allowNotchDragging", |s| {
        &mut s.allow_notch_dragging
    }),
    Row::toggle("settings.helloGreeting", |s| &mut s.enable_hello_greeting),
    Row::section("settings.secAutoHide"),
    Row::toggle("settings.hideExclusiveFs", |s| {
        &mut s.hide_on_exclusive_fullscreen
    }),
    Row::toggle("settings.hideWindowedFs", |s| {
        &mut s.hide_on_windowed_fullscreen
    }),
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
    Row::toggle("settings.keepMediaPinned", |s| {
        &mut s.keep_media_pinned_on_track_change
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
    Row::section("settings.secModules"),
    Row::toggle("settings.hideCamera", |s| &mut s.hide_camera).then(sync_camera_tab),
    Row::toggle("settings.moduleControls", |s| &mut s.module_controls).then(sync_controls_tab),
    hotkey_row!(
        "settings.clipboardHotkey",
        clipboard_hotkey,
        crate::notch::hotkey::CLIPBOARD_ID
    ),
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
    hotkey_row!(
        "settings.plainPasteHotkey",
        clipboard_plain_paste_hotkey,
        crate::notch::hotkey::PLAIN_PASTE_ID
    ),
    Row::toggle("settings.showBattery", |s| &mut s.show_battery_indicator),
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
    Row::toggle("settings.calendar.hideTitles", |s| &mut s.calendar_hide_titles),
    Row::section("settings.capture"),
    Row::note("settings.capture.hint"),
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
    Row::button(
        "settings.capture.ocrFile",
        Button::new(
            "settings.capture.ocrFile.btn",
            crate::capture::ocr_file_action,
        ),
    ),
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
    Row::text(
        "settings.capture.ocrLanguage",
        |s| &mut s.capture_ocr_language,
        TextKind::Plain,
    ),
    Row::section("settings.recording.section"),
    Row::choice(
        "settings.recording.fps",
        Store::Int(|s| &mut s.recording_fps),
        Options::Fixed(RECORDING_FPS),
    ),
    Row::choice(
        "settings.recording.quality",
        Store::Str(|s| &mut s.recording_quality),
        Options::Fixed(RECORDING_QUALITY),
    ),
    Row::toggle("settings.recording.sound", |s| &mut s.recording_sound),
    Row::choice(
        "settings.recording.monitor",
        Store::Str(|s| &mut s.recording_monitor),
        Options::Dynamic(super::recording::monitor_choices),
    ),
    Row::text(
        "settings.recording.dir",
        |s| &mut s.recording_dir,
        TextKind::Plain,
    ),
    hotkey_row!(
        "settings.recording.hotkey",
        recording_hotkey,
        crate::notch::hotkey::RECORDING_ID
    ),
];

// ---- System -------------------------------------------------------------------------------------

const SYSTEM: &[Row] = &[
    Row::section("settings.system"),
    Row::choice(
        "settings.language",
        Store::Str(|s| &mut s.language),
        Options::Languages,
    ),
    Row::toggle("settings.enableWeather", |s| &mut s.enable_weather),
    Row::text(
        "settings.manualCity",
        |s| &mut s.manual_city,
        TextKind::Plain,
    )
    .placeholder("settings.manualCity.placeholder")
    .when(weather)
    .child(),
    Row::section("settings.section.backup"),
    Row::button(
        "settings.exportSettings",
        Button::new("settings.exportSettings.btn", actions::export),
    ),
    Row::button(
        "settings.importSettings",
        Button::new("settings.importSettings.btn", actions::import),
    ),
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
    Row::section("settings.header.privacy"),
    Row::toggle("settings.privacy.localOnly", |s| {
        &mut s.enable_local_only_mode
    }),
    Row::section("settings.privacy.section.network")
        .badge_if("settings.privacy.localOnly.badge", local_only),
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
    Row::toggle_with(
        "settings.privacy.canvas",
        |s| &mut s.enable_spotify_canvas,
        Some(set_canvas),
        Some(CANVAS_CONFIRM),
    )
    .when(online)
    .why_off("settings.why.localOnly"),
    Row::toggle("settings.privacy.weather", |s| &mut s.allow_online_weather)
        .when(online)
        .why_off("settings.why.localOnly"),
    Row::section("settings.privacy.section.sensors"),
    Row::toggle("settings.privacy.indicators", |s| {
        &mut s.enable_privacy_indicators
    }),
    Row::toggle("settings.privacy.browserUrl", |s| {
        &mut s.enable_browser_url_inspection
    }),
    Row::section("settings.privacy.section.storage"),
    Row::custom(
        "settings.privacy.clearLog",
        Control::Button(
            Button::new("settings.privacy.clearLog", actions::clear_log).confirm(CLEAR_LOG_CONFIRM),
        ),
    )
    .hint(Hint::None),
    Row::toggle("settings.privacy.invisible", |s| &mut s.invisible_mode)
        .hint(Hint::Dynamic(invisible_hint)),
];

// ---- File tray ----------------------------------------------------------------------------------

const FILE_TRAY: &[Row] = &[
    Row::section("settings.trayAdvanced"),
    Row::note("settings.trayAdvanced.hint"),
    Row::toggle("settings.trayCaptureText", |s| {
        &mut s.clipboard_capture_text
    }),
    Row::toggle("settings.trayCaptureImages", |s| {
        &mut s.clipboard_capture_images
    }),
    Row::toggle("settings.trayCaptureFiles", |s| {
        &mut s.clipboard_capture_files
    }),
    Row::toggle("settings.trayDeleteSensitive", |s| {
        &mut s.clipboard_auto_delete_sensitive
    }),
    Row::toggle("settings.trayLocalSend", |s| &mut s.clipboard_localsend),
    Row::note("settings.trayLocalSend.applied")
        .shown(localsend_applied)
        .child(),
    Row::section("settings.secTrayLimits"),
    Row::slider(
        "settings.trayCaptureDelay",
        Num::Int(|s| &mut s.clipboard_capture_delay),
        Range::new(100.0, 2000.0, 50.0, " ms"),
    )
    .when(any_capture)
    .why_off("settings.why.capture"),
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
];

// ---- Advanced -----------------------------------------------------------------------------------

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

const ADVANCED: &[Row] = &[
    Row::section("settings.advanced"),
    Row::toggle("settings.enableSpotifyLyrics", |s| {
        &mut s.enable_spotify_lyrics
    })
    .when(lyrics_online)
    .why_off("settings.why.onlineLyrics"),
    Row::custom("settings.lyrics.providers", Control::Order(LYRICS_ORDER))
        .when(lyrics)
        .child(),
    Row::toggle_with(
        "settings.enableSpotifyCanvas",
        |s| &mut s.enable_spotify_canvas,
        Some(set_canvas),
        Some(CANVAS_CONFIRM),
    )
    .badge(EXPERIMENTAL)
    .when(canvas_available)
    .why_off("settings.why.lyrics"),
    Row::slider(
        "settings.spotifyCanvasBrightness",
        Num::Float(|s| &mut s.spotify_canvas_brightness),
        glass_percent(20.0, 100.0, 5.0),
    )
    .when(canvas_on)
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
    Row::section("settings.secReset"),
    Row::button(
        "settings.btn.reset",
        Button::new("settings.btn.reset", reset_defaults).confirm(RESET_CONFIRM),
    ),
];

// ---- Performance --------------------------------------------------------------------------------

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

const PERFORMANCE: &[Row] = &[
    Row::section("settings.performance"),
    Row::custom("settings.performance.presets", Control::Presets),
    Row::toggle("settings.enableDebugMode", |s| &mut s.enable_debug_mode),
    Row::section("settings.secAnim"),
    Row::toggle("settings.animationFps.auto", |s| &mut s.auto_animation_fps)
        .hint(Hint::Key("settings.animationFps.hint")),
    Row::slider(
        "settings.animationFps",
        Num::Int(|s| &mut s.animation_fps),
        whole(30.0, 550.0, 1.0),
    )
    .when(manual_fps)
    .child(),
    Row::section("settings.secEffects"),
    Row::toggle("settings.enableBlurEffects", |s| &mut s.enable_blur_effects),
    Row::section("settings.secHardware"),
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
];

// ---- Updates ------------------------------------------------------------------------------------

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

const UPDATES: &[Row] = &[
    Row::section("settings.updates"),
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
    Row::button(
        "settings.clearCache",
        Button::new("settings.clearCache", actions::clear_cache)
            .confirm(actions::CLEAR_CACHE_CONFIRM),
    ),
];

/// Every page, in sidebar order (C# `Nav*` buttons).
pub const PAGES: &[Page] = &[
    Page {
        id: "appearance",
        label: "settings.nav.appearance",
        tooltip: "tooltip.nav.appearance",
        rows: APPEARANCE,
    },
    Page {
        id: "behavior",
        label: "settings.nav.behavior",
        tooltip: "tooltip.nav.behavior",
        rows: BEHAVIOR,
    },
    Page {
        id: "devices",
        label: "settings.nav.devices",
        tooltip: "tooltip.nav.devices",
        rows: devices::ROWS,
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
    Page {
        id: "aiusage",
        label: "nav.aiUsage",
        tooltip: "tooltip.nav.aiusage",
        rows: ai_usage_page::ROWS,
    },
    Page {
        id: "translation",
        label: "translation.title",
        tooltip: "tooltip.nav.translation",
        rows: translation_page::ROWS,
    },
    Page {
        id: "speech",
        label: "settings.nav.speech",
        tooltip: "tooltip.nav.speech",
        rows: speech_page::ROWS,
    },
    Page {
        id: "filetray",
        label: "settings.trayAdvanced",
        tooltip: "tooltip.nav.filetray",
        rows: FILE_TRAY,
    },
    Page {
        id: "advanced",
        label: "settings.nav.advanced",
        tooltip: "tooltip.nav.advanced",
        rows: ADVANCED,
    },
    Page {
        id: "performance",
        label: "settings.nav.performance",
        tooltip: "tooltip.nav.performance",
        rows: PERFORMANCE,
    },
    Page {
        id: "updates",
        label: "settings.nav.updates",
        tooltip: "tooltip.nav.updates",
        rows: UPDATES,
    },
];

/// The index in [`PAGES`] of the page with `id`.
#[must_use]
pub fn index_of(id: &str) -> Option<usize> {
    PAGES.iter().position(|page| page.id == id)
}

/// Outline icon of the sidebar page `id`: a stroked SVG path, fitted to the 16-DIP slot.
pub(super) fn icon(id: &str) -> &'static str {
    match id {
        "appearance" => {
            "M12,18 C15.3137,18 18,15.3137 18,12 C18,8.68629 15.3137,6 12,6 C8.68629,6 6,8.68629 6,12 C6,15.3137 8.68629,18 12,18 Z M22,12 L23,12 M12,2 V1 M12,23 V22 M20,20 L19,19 M20,4 L19,5 M4,20 L5,19 M4,4 L5,5 M1,12 L2,12"
        }
        "behavior" => "M17,13 C17.5523,13 18,12.5523 18,12 C18,11.4477 17.5523,11 17,11 C16.4477,11 16,11.4477 16,12 C16,12.5523 16.4477,13 17,13 Z M17,17 H7 C4.23858,17 2,14.7614 2,12 C2,9.23858 4.23858,7 7,7 H17 C19.7614,7 22,9.23858 22,12 C22,14.7614 19.7614,17 17,17 Z",
        "devices" => "M2,21 L17,21 M21,21 L22,21 M2,16.4 V3.6 C2,3.26863 2.26863,3 2.6,3 H21.4 C21.7314,3 22,3.26863 22,3.6 V16.4 C22,16.7314 21.7314,17 21.4,17 H2.6 C2.26863,17 2,16.7314 2,16.4 Z",
        "system" => {
            "M8,15.4 V8.6 C8,8.26863 8.26863,8 8.6,8 H15.4 C15.7314,8 16,8.26863 16,8.6 V15.4 C16,15.7314 15.7314,16 15.4,16 H8.6 C8.26863,16 8,15.7314 8,15.4 Z M20,4.6 V19.4 C20,19.7314 19.7314,20 19.4,20 H4.6 C4.26863,20 4,19.7314 4,19.4 V4.6 C4,4.26863 4.26863,4 4.6,4 H19.4 C19.7314,4 20,4.26863 20,4.6 Z M17,4 V2 M12,4 V2 M7,4 V2 M7,20 V22 M12,20 V22 M17,20 V22 M20,17 H22 M20,12 H22 M20,7 H22 M4,17 H2 M4,12 H2 M4,7 H2"
        }
        "privacy" => "M5,18 L3.13036,4.91253 C3.05646,4.39524 3.39389,3.91247 3.90398,3.79912 L11.5661,2.09641 C11.8519,2.03291 12.1481,2.03291 12.4339,2.09641 L20.096,3.79912 C20.6061,3.91247 20.9435,4.39524 20.8696,4.91252 L19,18 C18.9293,18.495 18.5,21.5 12,21.5 C5.5,21.5 5.07071,18.495 5,18 Z",
        "aiusage" => "M12,3 L13.8,9.2 L20,11 L13.8,12.8 L12,19 L10.2,12.8 L4,11 L10.2,9.2 Z",
        "translation" => {
            "M2,5 H9 M16,5 H13.5 M9,5 L13.5,5 M9,5 V3 M13.5,5 C12.6795,7.73513 10.9612,10.3206 9,12.5929 M4,17.5 C5.58541,16.1411 7.376,14.4744 9,12.5929 M9,12.5929 C8,11.5 6.4,9.3 6,8.5 M9,12.5929 L12,15.5 M13.5,21 L14.6429,18 M21.5,21 L20.3571,18 M14.6429,18 L17.5,10.5 L20.3571,18 M14.6429,18 H20.3571"
        }
        "speech" => "M12,2 H12 A3 3 0 0 1 15,5 V11 A3 3 0 0 1 12,14 H12 A3 3 0 0 1 9,11 V5 A3 3 0 0 1 12,2 Z M5,10 V11 C5,14.866 8.13401,18 12,18 V18 V18 C15.866,18 19,14.866 19,11 V10 M12,18 V22 M12,22 H9 M12,22 H15",
        "filetray" => "M21,14 H3 M3,8 H21 M11,17 H13 M11,11 H13 M11,5 H13 M21,2.6 V19.4 C21,19.7314 20.7314,20 20.4,20 H3.6 C3.26863,20 3,19.7314 3,19.4 V2.6 C3,2.26863 3.26863,2 3.6,2 H20.4 C20.7314,2 21,2.26863 21,2.6 Z M17.5,20 V22 M6.5,20 V22",
        "advanced" => "M13,17 H20 M5,7 L10,12 L5,17",
        "performance" => "M12,4 L12,8 M4,8 L6.5,10.5 M17.5,10.5 L20,8 M3,17 H6 M12,17 L13,11 M18,17 H21 M8.5,20.001 H4 C2.74418,18.3295 2,16.2516 2,14 C2,8.47715 6.47715,4 12,4 C17.5228,4 22,8.47715 22,14 C22,16.2516 21.2558,18.3295 20,20.001 L15.5,20 M12,23 C13.6569,23 15,21.6569 15,20 C15,18.3431 13.6569,17 12,17 C10.3431,17 9,18.3431 9,20 C9,21.6569 10.3431,23 12,23 Z",
        "updates" => {
            "M21.1679,8 C19.6247,4.46819 16.1006,2 11.9999,2 C6.81459,2 2.55104,5.94668 2.04932,11 M17,8 H21.4 C21.7314,8 22,7.73137 22,7.4 V3 M2.88146,16 C4.42458,19.5318 7.94874,22 12.0494,22 C17.2347,22 21.4983,18.0533 22,13 M7.04932,16 H2.64932 C2.31795,16 2.04932,16.2686 2.04932,16.6 V21"
        }
        _ => "M4,21.4 V2.6 C4,2.26863 4.26863,2 4.6,2 H16.2515 C16.4106,2 16.5632,2.06321 16.6757,2.17574 L19.8243,5.32426 C19.9368,5.43679 20,5.5894 20,5.74853 V21.4 C20,21.7314 19.7314,22 19.4,22 H4.6 C4.26863,22 4,21.7314 4,21.4 Z M8,10 L16,10 M8,18 L16,18 M8,14 L12,14 M16,2 V5.4 C16,5.73137 16.2686,6 16.6,6 H20",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn content_presets_round_trip_and_leave_the_rest_alone() {
        let mut s = NotchSettings {
            accent_color: "Teal".to_owned(),
            ..NotchSettings::default()
        };
        for id in ["minimal", "balanced", "full"] {
            apply_layout_preset(&mut s, id);
            assert_eq!(layout_preset(&s), id);
            assert_eq!(s.accent_color, "Teal");
        }
        apply_layout_preset(&mut s, "minimal");
        assert!(nav_tab_visible(&s, "Media") && nav_tab_visible(&s, "Timer"));
        assert!(!nav_tab_visible(&s, "Camera") && !nav_tab_visible(&s, "Controls"));
        s.pill_status_vpn = true;
        assert_eq!(layout_preset(&s), "custom");
        apply_layout_preset(&mut s, "custom");
        assert!(s.pill_status_vpn, "custom changes nothing");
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
    fn module_controls_row_brings_the_controls_tab_back() {
        use crate::settings_ui::edit::{nav_tab_visible, set_toggle};
        let mut s = NotchSettings::default();
        set_toggle(row("settings.moduleControls"), &mut s, false);
        assert!(!nav_tab_visible(&s, "Controls"));
        // The tab list had dropped Controls while the module was on; turning the module on again must show it.
        s.visible_nav_tabs = "Media,Timer".to_owned();
        set_toggle(row("settings.moduleControls"), &mut s, true);
        assert!(nav_tab_visible(&s, "Controls"));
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
    fn hide_camera_row_brings_the_camera_tab_back() {
        use crate::settings_ui::edit::{nav_tab_visible, set_toggle};
        let mut s = NotchSettings::default();
        set_toggle(row("settings.hideCamera"), &mut s, true);
        assert!(!nav_tab_visible(&s, "Camera"));
        set_toggle(row("settings.hideCamera"), &mut s, false);
        assert!(nav_tab_visible(&s, "Camera"));
        // The tab list's own checkbox hid Camera; unticking "Hide camera" must not leave it hidden.
        s.hide_camera = true;
        s.visible_nav_tabs = "Media,Timer".to_owned();
        set_toggle(row("settings.hideCamera"), &mut s, false);
        assert!(nav_tab_visible(&s, "Camera"));
    }

    #[test]
    fn reset_order_shows_every_tab_even_after_hide_camera() {
        use crate::settings_ui::edit::nav_tab_visible;
        let mut s = NotchSettings {
            hide_camera: true,
            visible_nav_tabs: "Media".to_owned(),
            ..NotchSettings::default()
        };
        // `reset_tabs` is the "Reset Order" button; run it on a draft the way the action does.
        let mut cx = ActionCx {
            hwnd: std::ptr::null_mut(),
            draft: &mut s,
        };
        let notice = reset_tabs(&mut cx);
        assert!(notice.is_none());
        assert!(nav_tab_visible(&s, "Camera") && nav_tab_visible(&s, "Notes"));
    }
}
