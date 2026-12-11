//! The settings pages, as data, in the order and with the rules of the C# `SettingsWindow.xaml`
//! panels. Keys are the `NotchSettings` JSON fields, so every change lands in the shared
//! `settings.json`; labels and hints are the C# i18n keys.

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
use super::{actions, ai_usage_page, devices, glass, tr_fmt, translation_page};
use crate::i18n::tr;

const EXPERIMENTAL: &str = "settings.badge.experimental";

const fn whole(min: f64, max: f64, step: f64) -> Range {
    Range::new(min, max, step, "")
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
fn manual_fps(s: &NotchSettings) -> bool {
    !s.auto_animation_fps
}
fn pill_animated(s: &NotchSettings) -> bool {
    s.pill_animate
}
fn obs_chip(s: &NotchSettings) -> bool {
    s.pill_status_obs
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

macro_rules! glass_slider {
    ($label:literal, $field:ident, $range:expr) => {
        Row::slider($label, Num::Float(|s| &mut s.liquid_glass.$field), $range)
            .hint(Hint::None)
            .shown(glass::is_glass)
            .then(glass::tuned)
            .child()
    };
    ($label:literal, int $field:ident, $range:expr) => {
        Row::slider($label, Num::Int(|s| &mut s.liquid_glass.$field), $range)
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

/// C# `ResetTabOrderButton_Click`: default order, every tab visible.
fn reset_tabs(cx: &mut ActionCx<'_>) -> Option<Notice> {
    const DEFAULT_NAV_TABS: &str =
        "Media,Secondary,Timer,AudioMixer,Camera,AiUsage,Controls,Notes,Battery";
    DEFAULT_NAV_TABS.clone_into(&mut cx.draft.nav_tab_order);
    DEFAULT_NAV_TABS.clone_into(&mut cx.draft.visible_nav_tabs);
    None
}

const APPEARANCE: &[Row] = &[
    Row::section("settings.appearance"),
    Row::custom("settings.accentColor", Control::Accent),
    Row::toggle("settings.dynamicIslandMode", |s| {
        &mut s.enable_dynamic_island_mode
    }),
    Row::slider(
        "settings.dynamicIslandWidth",
        Num::Int(|s| &mut s.dynamic_island_width),
        whole(100.0, 520.0, 10.0),
    )
    .when(island)
    .child(),
    Row::slider(
        "settings.dynamicIslandHeight",
        Num::Int(|s| &mut s.dynamic_island_height),
        whole(24.0, 80.0, 2.0),
    )
    .when(island)
    .child(),
    Row::slider(
        "settings.width",
        Num::Int(|s| &mut s.width),
        whole(100.0, 400.0, 10.0),
    )
    .when(docked),
    Row::slider(
        "settings.height",
        Num::Int(|s| &mut s.height),
        whole(20.0, 50.0, 2.0),
    )
    .when(docked),
    Row::slider(
        "settings.pillRadius",
        Num::Int(|s| &mut s.pill_radius_percent),
        whole(20.0, 50.0, 1.0),
    ),
    Row::toggle("settings.pillShowLine", |s| &mut s.pill_show_line),
    Row::section("settings.secPill"),
    Row::toggle("settings.pillShowWeather", |s| &mut s.pill_show_weather),
    Row::toggle("settings.pillShowSensors", |s| &mut s.pill_show_sensors).when(no_character),
    Row::toggle("settings.pillPet", |s| &mut s.pill_pet),
    Row::toggle("settings.pillGarland", |s| &mut s.pill_garland),
    Row::toggle("settings.pillClockSeconds", |s| &mut s.pill_clock_seconds),
    Row::toggle("settings.pillClock24h", |s| &mut s.pill_clock_24h),
    Row::toggle("settings.pillAnimate", |s| &mut s.pill_animate),
    Row::slider(
        "settings.pillWaveSpeed",
        Num::Float(|s| &mut s.pill_wave_speed),
        percent(25.0, 300.0, 25.0),
    )
    .when(pill_animated)
    .child(),
    Row::slider(
        "settings.pillWaveDepth",
        Num::Float(|s| &mut s.pill_wave_depth),
        percent(0.0, 200.0, 10.0),
    )
    .when(pill_animated)
    .child(),
    Row::toggle("settings.pillCursorReach", |s| &mut s.pill_cursor_reach)
        .when(pill_animated)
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
    Row::custom("settings.navTabs", Control::NavTabs),
    Row::button(
        "settings.tab.reset",
        Button::new("settings.tab.reset", reset_tabs),
    )
    .hint(Hint::None)
    .child(),
    Row::choice(
        "settings.expandedWidget",
        Store::Str(|s| &mut s.expanded_widget),
        Options::Fixed(WIDGETS),
    ),
    Row::choice(
        "settings.clockPageStyle",
        Store::Str(|s| &mut s.clock_page_style),
        Options::Fixed(CLOCK_STYLES),
    ),
    Row::toggle("settings.mediaArtBackground", |s| {
        &mut s.show_media_art_background
    }),
    Row::toggle("settings.enableSubjectBlur", |s| &mut s.enable_subject_blur)
        .when(blur)
        .child(),
    Row::toggle("settings.enableSmartCrop", |s| &mut s.enable_smart_crop),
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
        "settings.glass.touchLight",
        touch_light,
        glass_percent(0.0, 300.0, 5.0)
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
        "settings.glass.grain",
        noise,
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
    glass_slider!("settings.glass.bevelMode", int bevel_mode, whole(0.0, 1.0, 1.0)),
    glass_slider!("settings.glass.targetFps", int target_fps, Range::new(0.0, 240.0, 1.0, " fps")),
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
    Row::toggle("settings.hideCamera", |s| &mut s.hide_camera),
    Row::toggle("settings.moduleControls", |s| &mut s.module_controls),
    Row::text(
        "settings.clipboardHotkey",
        |s| &mut s.clipboard_hotkey,
        TextKind::Hotkey,
    ),
    Row::text("settings.searchUrl", |s| &mut s.search_url, TextKind::Plain)
        .badge("settings.badge.new"),
    Row::toggle("settings.spotlight.enabled", |s| &mut s.spotlight_enabled),
    Row::text(
        "settings.spotlight.hotkey",
        |s| &mut s.spotlight_hotkey,
        TextKind::Hotkey,
    ),
    Row::text(
        "settings.plainPasteHotkey",
        |s| &mut s.clipboard_plain_paste_hotkey,
        TextKind::Hotkey,
    ),
    Row::toggle("settings.showBattery", |s| &mut s.show_battery_indicator),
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
    Row::text(
        "settings.capture.areaHotkey",
        |s| &mut s.capture_area_hotkey,
        TextKind::Hotkey,
    ),
    Row::text(
        "settings.capture.fullHotkey",
        |s| &mut s.capture_full_hotkey,
        TextKind::Hotkey,
    ),
    Row::text(
        "settings.capture.ocrHotkey",
        |s| &mut s.capture_ocr_hotkey,
        TextKind::Hotkey,
    ),
    Row::text(
        "settings.capture.colorHotkey",
        |s| &mut s.capture_color_hotkey,
        TextKind::Hotkey,
    ),
    Row::text(
        "settings.capture.qrHotkey",
        |s| &mut s.capture_qr_hotkey,
        TextKind::Hotkey,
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
    Row::text(
        "settings.recording.hotkey",
        |s| &mut s.recording_hotkey,
        TextKind::Hotkey,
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
    format!(
        "{} {}",
        tr("settings.privacy.invisible.hint"),
        tr("settings.privacy.invisible.shortcutUnavailable")
    )
}

const PRIVACY: &[Row] = &[
    Row::section("settings.header.privacy"),
    Row::toggle("settings.privacy.localOnly", |s| {
        &mut s.enable_local_only_mode
    }),
    Row::section("settings.privacy.section.network")
        .badge_if("settings.privacy.localOnly.badge", local_only),
    Row::toggle("settings.privacy.onlineArtwork", |s| {
        &mut s.enable_online_artwork_lookup
    })
    .when(online),
    Row::toggle("settings.privacy.onlineLyrics", |s| {
        &mut s.enable_online_lyrics
    })
    .when(online),
    Row::toggle("settings.privacy.ai", |s| &mut s.allow_online_ai).when(online),
    Row::toggle("settings.privacy.subtitles", |s| {
        &mut s.allow_online_subtitles
    })
    .when(online),
    Row::toggle("settings.privacy.weather", |s| &mut s.allow_online_weather).when(online),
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
        Control::Button(Button::new("settings.privacy.clearLog", actions::clear_log)),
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
    Row::note("settings.trayLocalSend.hint"),
    Row::note("settings.trayLocalSend.applied")
        .shown(localsend_applied)
        .child(),
    Row::section("settings.secTrayLimits"),
    Row::slider(
        "settings.trayCaptureDelay",
        Num::Int(|s| &mut s.clipboard_capture_delay),
        Range::new(100.0, 2000.0, 50.0, " ms"),
    )
    .when(any_capture),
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
        Range::new(1.0, 3650.0, 1.0, " days"),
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

const ADVANCED: &[Row] = &[
    Row::section("settings.advanced"),
    Row::toggle("settings.enableSpotifyLyrics", |s| {
        &mut s.enable_spotify_lyrics
    }),
    Row::custom("settings.lyrics.providers", Control::Order(LYRICS_ORDER))
        .when(lyrics)
        .child(),
    Row::section("settings.secSubtitles"),
    Row::toggle("settings.enableYouTubeSubtitles", |s| {
        &mut s.enable_you_tube_subtitles
    })
    .badge(EXPERIMENTAL),
    Row::toggle("settings.ignoreYouTubeAutoSubtitles", |s| {
        &mut s.ignore_you_tube_auto_subtitles
    })
    .when(subtitles)
    .child(),
    Row::custom("settings.subtitlePriority", Control::Order(SUBTITLE_ORDER))
        .when(subtitles)
        .child(),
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
    Row::toggle("settings.enableShadow", |s| &mut s.enable_shadow),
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

const UPSTREAM_URL: &str = "https://github.com/pendiego/V-Notch-Next/releases";
fn open_upstream(_: &mut ActionCx<'_>) -> Option<Notice> {
    actions::open_url(UPSTREAM_URL);
    None
}

fn current_version(_: &NotchSettings) -> Option<Notice> {
    Some(Notice::new(
        tr_fmt("settings.currentVersion", &[env!("VNOTCH_APP_VERSION")]),
        Tone::Muted,
    ))
}

const UPDATES: &[Row] = &[
    Row::section("settings.updates"),
    Row::status("settings.about.version", current_version),
    Row::button(
        "settings.credit.fork",
        Button::new("GitHub ↗", open_upstream),
    ),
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
        tooltip: "aiUsage.hint",
        rows: ai_usage_page::ROWS,
    },
    Page {
        id: "translation",
        label: "translation.title",
        tooltip: "translation.fromClipboard",
        rows: translation_page::ROWS,
    },
    Page {
        id: "filetray",
        label: "settings.trayAdvanced",
        tooltip: "settings.trayAdvanced.hint",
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
            "M12,8 A4,4 0 1,0 12,16 A4,4 0 1,0 12,8 Z M12,2 V5 M12,19 V22 M2,12 H5 M19,12 H22 M4.9,4.9 L7,7 M17,17 L19.1,19.1 M4.9,19.1 L7,17 M17,7 L19.1,4.9"
        }
        "behavior" => "M3,6 H21 M3,12 H21 M3,18 H21 M8,3.5 V8.5 M16,9.5 V14.5 M10,15.5 V20.5",
        "devices" => "M3,4 H21 V16 H3 Z M8,20 H16 M12,16 V20",
        "system" => {
            "M7,7 H17 V17 H7 Z M10,3 V7 M14,3 V7 M10,17 V21 M14,17 V21 M3,10 H7 M3,14 H7 M17,10 H21 M17,14 H21"
        }
        "privacy" => "M12,3 L19,6 V11 C19,16 16,19.5 12,21 C8,19.5 5,16 5,11 V6 Z",
        "aiusage" => "M12,3 L13.8,9.2 L20,11 L13.8,12.8 L12,19 L10.2,12.8 L4,11 L10.2,9.2 Z",
        "translation" => {
            "M3,5 H13 M8,3 V5 M5,5 C6,9 9,12 13,13 M11,5 C10,9 7,12 3,13 M14,21 L18,11 L22,21 M15.5,17 H20.5"
        }
        "filetray" => "M3,13 L6,5 H18 L21,13 V19 H3 Z M3,13 H8 L9.5,15.5 H14.5 L16,13 H21",
        "advanced" => "M4,7 L9,12 L4,17 M12,17 H20",
        "performance" => "M3.5,16 A8.5,8.5 0 1,1 20.5,16 M12,16 L15.5,10.5",
        "updates" => {
            "M4,12 A8,8 0 0,1 18.3,6.3 M20,12 A8,8 0 0,1 5.7,17.7 M18.3,2.5 V6.3 H14.5 M5.7,21.5 V17.7 H9.5"
        }
        _ => "M3,3 H21 V21 H3 Z",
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
}
