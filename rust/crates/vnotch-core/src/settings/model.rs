//! `NotchSettings`, `LiquidGlassConfig`, and `NotchPosition` models with tolerance equality and clamping.

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

fn deserialize_null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    T: Default + Deserialize<'de>,
    D: Deserializer<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

use super::base64::{protect_string, unprotect_string};
use crate::error::VnCoreError;
use crate::seam::SecretProtector;

/// An explicit `null` theme is the default one, like an absent key.
fn deserialize_null_theme<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    Ok(Option::<String>::deserialize(deserializer)?.unwrap_or_else(|| DEFAULT_THEME.to_owned()))
}

/// An explicit `null` window theme is the default one, like an absent key.
fn deserialize_null_window_theme<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<String, D::Error> {
    Ok(Option::<String>::deserialize(deserializer)?
        .unwrap_or_else(|| DEFAULT_WINDOW_THEME.to_owned()))
}

/// Id of the default colour theme (`Midnight`).
pub const DEFAULT_THEME: &str = "midnight";

/// Default look of the settings window: `"dark"`, `"light"` or `"system"` (Windows' apps theme).
pub const DEFAULT_WINDOW_THEME: &str = "dark";

/// Current settings schema version matching `SettingsMigrator.CurrentVersion`.
pub const CURRENT_SETTINGS_VERSION: i32 = 15;
/// The tab set of `NotchSettings::default()`: 1 added Controls, Notes, Battery and LocalSend to the C# tabs.
pub const NAV_TABS_REVISION: i32 = 1;
/// Bumped when fullscreen hiding became on by default: a file saved at an older revision gets both flags on once.
pub const FULLSCREEN_HIDE_REVISION: i32 = 1;
/// Default system battery identifier (`NotchSettings.SystemBatteryDeviceId`).
pub const SYSTEM_BATTERY_DEVICE_ID: &str = "";
/// Auto Bluetooth battery identifier (`NotchSettings.AutoBluetoothBatteryDeviceId`).
pub const AUTO_BLUETOOTH_BATTERY_DEVICE_ID: &str = "__auto_bluetooth__";
/// Default lyrics provider priority list (`LyricsProviderOrder.Default`).
pub const DEFAULT_LYRICS_PROVIDER_PRIORITY: &str =
    "AMLL TTML DB,NetEase,Kugou,QQ Music,LRCLIB,lrc mux";
/// Default AI Codex accent color.
pub const DEFAULT_CODEX_COLOR: &str = "#00D491";
/// Default AI Claude accent color.
pub const DEFAULT_CLAUDE_COLOR: &str = "#D97757";
/// Default obs-websocket port (OBS's own default).
pub const DEFAULT_OBS_PORT: i32 = 4455;
/// Days of calendar events the Calendar tab lists by default (`CalendarDays`).
pub const DEFAULT_CALENDAR_DAYS: i32 = 7;
/// Minutes between calendar feed refreshes by default (`CalendarRefreshMinutes`).
pub const DEFAULT_CALENDAR_REFRESH_MINUTES: i32 = 15;
/// Floating-point equality tolerance matching `NotchSettings.DoubleEquals`.
pub const DOUBLE_EQ_TOLERANCE: f64 = 0.0001;

/// Protected credential JSON property names encrypted on disk with DPAPI.
pub const SECRET_FIELD_KEYS: [&str; 4] = [
    "YouTubeApiKey",
    "SpotifySpDc",
    "ObsWebsocketPassword",
    "CalendarSources",
];

/// Relative anchor position of a dragged notch on its target monitor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct NotchPosition {
    /// Horizontal center fraction in `[0.0, 1.0]`.
    pub x_fraction: f64,
    /// Vertical top fraction in `[0.0, 1.0]`.
    pub y_fraction: f64,
}

impl NotchPosition {
    /// Compares two positions using `NotchSettings` tolerance semantics (`NaN != NaN`).
    #[must_use]
    pub fn value_equals(&self, other: &Self) -> bool {
        approx_eq_f64(self.x_fraction, other.x_fraction, false)
            && approx_eq_f64(self.y_fraction, other.y_fraction, false)
    }
}

/// Liquid glass shader and compositor parameters (`LiquidGlassConfig`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct LiquidGlassConfig {
    /// Gaussian background blur amount `[0.0, 1.0]`.
    pub blur_amount: f64,
    /// Index of refraction `[0.0, 1.5]`.
    pub refraction: f64,
    /// Edge bend strength `[0.0, 10.0]`.
    pub edge_bend: f64,
    /// Chromatic aberration intensity `[0.0, 1.0]`.
    pub chromatic_aberration: f64,
    /// Edge highlight strength `[0.0, 1.0]`.
    pub edge_highlight: f64,
    /// Touch light intensity `[0.0, 3.0]`.
    pub touch_light: f64,
    /// Specular intensity `[0.0, 1.0]`.
    pub specular: f64,
    /// Fresnel intensity `[0.0, 1.0]`.
    pub fresnel: f64,
    /// Distortion amount `[0.0, 1.0]`.
    pub distortion: f64,
    /// Squircle corner radius `[0, 50]`.
    pub corner_radius: i32,
    /// Depth radius `[0.05, 0.60]`.
    pub z_radius: f64,
    /// Glass opacity `[0.0, 1.0]`.
    pub opacity: f64,
    /// Color saturation offset `[-1.0, 1.0]`.
    pub saturation: f64,
    /// Color brightness offset `[-0.5, 0.5]`.
    pub brightness: f64,
    /// Drop shadow opacity `[0.0, 1.0]`.
    pub shadow_opacity: f64,
    /// Drop shadow spread `[0, 40]`.
    pub shadow_spread: i32,
    /// Bevel rendering mode `[0, 1]`.
    pub bevel_mode: i32,
    /// Target compositor FPS `[0, 240]`.
    pub target_fps: i32,
    /// Visual variant (`0` = Regular, `1` = Clear).
    pub variant: i32,
    /// Squircle superellipse power factor `[0.5, 10.0]`.
    pub power_factor: f64,
    /// Refraction polynomial coefficient A `[0.0, 20.0]`.
    pub refraction_a: f64,
    /// Refraction polynomial coefficient B `[0.0, 20.0]`.
    pub refraction_b: f64,
    /// Refraction polynomial coefficient C `[0.0, 20.0]`.
    pub refraction_c: f64,
    /// Refraction polynomial coefficient D `[0.0, 20.0]`.
    pub refraction_d: f64,
    /// Fresnel power `[0.1, 10.0]`.
    #[serde(rename = "FPower")]
    pub f_power: f64,
    /// Subtle surface grain noise `[0.0, 1.0]`.
    pub noise: f64,
    /// Specular glow weight `[-2.0, 2.0]`.
    pub glow_weight: f64,
    /// Specular glow bias `[-2.0, 2.0]`.
    pub glow_bias: f64,
    /// Specular glow smoothstep edge 0 `[-2.0, 2.0]`.
    pub glow_edge0: f64,
    /// Specular glow smoothstep edge 1 `[-2.0, 2.0]`.
    pub glow_edge1: f64,
    /// Legacy screen-capture exclusion flag.
    pub hide_from_screen_capture: bool,
    /// Whether GPU refraction lens is enabled.
    pub use_gpu_refraction: bool,
    /// Whether uncapped ultimate GPU pacing is enabled.
    pub use_ultimate_gpu: bool,
    /// Unknown forward-compatible JSON fields.
    #[serde(flatten)]
    pub extension_data: BTreeMap<String, Value>,
}

impl Default for LiquidGlassConfig {
    #[allow(
        clippy::too_many_lines,
        reason = "Flat 34-field LiquidGlassConfig::default() struct literal matching C# model"
    )]
    fn default() -> Self {
        Self {
            blur_amount: 0.3,
            refraction: 1.0,
            edge_bend: 1.65,
            chromatic_aberration: 0.56,
            edge_highlight: 0.1,
            touch_light: 0.9,
            specular: 0.0,
            fresnel: 0.0,
            distortion: 0.32,
            corner_radius: 20,
            z_radius: 0.23,
            opacity: 1.0,
            saturation: 0.15,
            brightness: -0.05,
            shadow_opacity: 0.85,
            shadow_spread: 24,
            bevel_mode: 0,
            target_fps: 0,
            variant: 0,
            power_factor: 3.0,
            refraction_a: 0.7,
            refraction_b: 2.3,
            refraction_c: 5.2,
            refraction_d: 6.9,
            f_power: 1.0,
            noise: 0.066,
            glow_weight: 0.692,
            glow_bias: -0.040,
            glow_edge0: 0.441,
            glow_edge1: -0.474,
            hide_from_screen_capture: false,
            use_gpu_refraction: true,
            use_ultimate_gpu: false,
            extension_data: BTreeMap::new(),
        }
    }
}

impl LiquidGlassConfig {
    /// Compares two `LiquidGlassConfig` values using native `allow_nan_equal = true` semantics.
    #[inline]
    #[must_use]
    pub fn value_equals(&self, other: &Self) -> bool {
        self.flags_and_ints_eq(other)
            && self.scalars_optical_eq(other)
            && self.scalars_refraction_eq(other)
            && extension_data_equals(&self.extension_data, &other.extension_data)
    }

    fn scalars_optical_eq(&self, other: &Self) -> bool {
        approx_eq_f64(self.blur_amount, other.blur_amount, true)
            && approx_eq_f64(self.refraction, other.refraction, true)
            && approx_eq_f64(self.edge_bend, other.edge_bend, true)
            && approx_eq_f64(self.chromatic_aberration, other.chromatic_aberration, true)
            && approx_eq_f64(self.edge_highlight, other.edge_highlight, true)
            && approx_eq_f64(self.touch_light, other.touch_light, true)
            && approx_eq_f64(self.specular, other.specular, true)
            && approx_eq_f64(self.fresnel, other.fresnel, true)
            && approx_eq_f64(self.distortion, other.distortion, true)
            && approx_eq_f64(self.z_radius, other.z_radius, true)
            && approx_eq_f64(self.opacity, other.opacity, true)
            && approx_eq_f64(self.saturation, other.saturation, true)
            && approx_eq_f64(self.brightness, other.brightness, true)
            && approx_eq_f64(self.shadow_opacity, other.shadow_opacity, true)
    }

    fn scalars_refraction_eq(&self, other: &Self) -> bool {
        approx_eq_f64(self.power_factor, other.power_factor, true)
            && approx_eq_f64(self.refraction_a, other.refraction_a, true)
            && approx_eq_f64(self.refraction_b, other.refraction_b, true)
            && approx_eq_f64(self.refraction_c, other.refraction_c, true)
            && approx_eq_f64(self.refraction_d, other.refraction_d, true)
            && approx_eq_f64(self.f_power, other.f_power, true)
            && approx_eq_f64(self.noise, other.noise, true)
            && approx_eq_f64(self.glow_weight, other.glow_weight, true)
            && approx_eq_f64(self.glow_bias, other.glow_bias, true)
            && approx_eq_f64(self.glow_edge0, other.glow_edge0, true)
            && approx_eq_f64(self.glow_edge1, other.glow_edge1, true)
    }

    fn flags_and_ints_eq(&self, other: &Self) -> bool {
        self.corner_radius == other.corner_radius
            && self.shadow_spread == other.shadow_spread
            && self.bevel_mode == other.bevel_mode
            && self.target_fps == other.target_fps
            && self.variant == other.variant
            && self.hide_from_screen_capture == other.hide_from_screen_capture
            && self.use_gpu_refraction == other.use_gpu_refraction
            && self.use_ultimate_gpu == other.use_ultimate_gpu
    }
}

/// Complete persisted user preferences model matching `VNotch.Models.NotchSettings`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "JSON DTO matching C# NotchSettings boolean properties"
)]
pub struct NotchSettings {
    /// Schema version (`0..=15`, or `> 15` for forward compatibility).
    pub settings_version: i32,
    /// Ghost / invisible capture mode toggle.
    pub invisible_mode: bool,
    /// Interaction audio feedback toggle.
    pub enable_interaction_sounds: bool,
    /// Interaction sound volume `[0.0, 1.0]`.
    pub interaction_sound_volume: f64,
    /// Last executed application version string.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub last_run_version: String,
    /// Colour theme id (a `theme::PALETTES` id, e.g. "catppuccin-mocha"). An unknown id is kept as stored and shows
    /// as the default theme.
    #[serde(deserialize_with = "deserialize_null_theme")]
    pub theme: String,
    /// Look of the settings window: `"dark"`, `"light"` or `"system"`; anything else shows as dark. The notch stays
    /// black.
    #[serde(deserialize_with = "deserialize_null_window_theme")]
    pub settings_window_theme: String,
    /// Accent color name or hex code.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub accent_color: String,
    /// Notch base width `[1, 8192]` (normalized to `[100, 4000]`).
    pub width: i32,
    /// Dynamic Island pill width `[1, 8192]`.
    pub dynamic_island_width: i32,
    /// Dynamic Island pill height `[1, 8192]`.
    pub dynamic_island_height: i32,
    /// Notch base height `[1, 8192]` (normalized to `[20, 200]`).
    pub height: i32,
    /// Notch corner radius `[0, 4096]` (normalized to `[0, 50]`).
    pub corner_radius: i32,
    /// Liquid pill animation toggle.
    pub pill_animate: bool,
    /// Folded pill wave speed multiplier `[0.25, 3.0]`.
    pub pill_wave_speed: f64,
    /// Folded pill wave depth multiplier `[0.0, 2.0]`.
    pub pill_wave_depth: f64,
    /// Folded pill edge reaches toward the cursor toggle.
    pub pill_cursor_reach: bool,
    /// Line inside the folded pill edge toggle.
    pub pill_show_line: bool,
    /// Weather on the folded pill toggle.
    pub pill_show_weather: bool,
    /// Computer load and headphones' charge on the folded pill toggle (replaces the idle clock row).
    pub pill_show_sensors: bool,
    /// AI usage rings (one per shown provider) on the folded pill toggle (replaces the idle clock row).
    pub pill_show_ai: bool,
    /// The pill rings read the weekly window instead of the short one.
    pub pill_ai_weekly: bool,
    /// The pill rings show their percentage beside the ring.
    pub pill_ai_percent: bool,
    /// The pill rings stay on the folded pill while music shows, instead of the music pill.
    pub pill_ai_over_music: bool,
    /// Cat character on the folded pill toggle.
    pub pill_pet: bool,
    /// Garland of lights and snow on the folded pill toggle.
    pub pill_garland: bool,
    /// Seconds on the folded pill clock toggle.
    pub pill_clock_seconds: bool,
    /// 24-hour clock on the folded pill toggle.
    pub pill_clock_24h: bool,
    /// Folded pill corner radius as percent of height `[20, 50]`.
    pub pill_radius_percent: i32,
    /// Window opacity `[0.1, 1.0]`.
    pub opacity: f64,
    /// Media blur brightness multiplier `[0.0, 2.0]`.
    pub media_blur_brightness_boost: f64,
    /// Media blur dark overlay opacity `[0.0, 1.0]`.
    pub media_blur_dark_overlay: f64,
    /// Brighten dark lyrics backgrounds toggle.
    pub brighten_dark_lyrics_background: bool,
    /// Master blur toggle.
    pub enable_blur_effects: bool,
    /// Show media artwork behind notch toggle.
    pub show_media_art_background: bool,
    /// Target animation FPS `[30, 550]`.
    pub animation_fps: i32,
    /// Auto-match animation FPS to monitor refresh rate.
    pub auto_animation_fps: bool,
    /// Allow user to drag notch position.
    pub allow_notch_dragging: bool,
    /// Saved custom dragged notch coordinates.
    pub custom_notch_position: Option<NotchPosition>,
    /// Selected monitor index.
    pub monitor_index: i32,
    /// Selected monitor device ID.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub monitor_device_id: String,
    /// Hide webcam widget toggle.
    pub hide_camera: bool,
    /// Auto-delete sensitive clipboard entries.
    pub clipboard_auto_delete_sensitive: bool,
    /// Capture text clipboard changes.
    pub clipboard_capture_text: bool,
    /// Capture image clipboard changes.
    pub clipboard_capture_images: bool,
    /// Capture file-drop clipboard changes.
    pub clipboard_capture_files: bool,
    /// Keep LocalSend discovery running so phones can be sent to from the tray card menu and the LocalSend tab.
    pub clipboard_localsend: bool,
    /// Clipboard capture debounce delay in ms `[100, 2000]`.
    pub clipboard_capture_delay: i32,
    /// Global clipboard drawer hotkey.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub clipboard_hotkey: String,
    /// Screenshot folder; empty means `Pictures\V-Notch`.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub capture_screenshot_dir: String,
    /// Save screenshots to the screenshot folder.
    pub capture_save_to_disk: bool,
    /// Copy capture results (screenshots, OCR text, QR text, colours) to the clipboard.
    pub capture_copy_to_clipboard: bool,
    /// Shortcut of the area screenshot; empty disables it.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub capture_area_hotkey: String,
    /// Shortcut of the full-monitor screenshot; empty disables it.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub capture_full_hotkey: String,
    /// Shortcut of the area OCR; empty disables it.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub capture_ocr_hotkey: String,
    /// Shortcut of the colour picker; empty disables it.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub capture_color_hotkey: String,
    /// Shortcut of the area QR scan; empty disables it.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub capture_qr_hotkey: String,
    /// OCR language tag such as `pt-BR`; empty uses the Windows user profile languages.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub capture_ocr_language: String,
    /// Global shortcut that pastes the clipboard as plain text into the previous window.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub clipboard_plain_paste_hotkey: String,
    /// Semicolon-separated process names whose copies never enter the clipboard history.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub clipboard_excluded_apps: String,
    /// Most unpinned clipboard items kept (`10` to `10000`).
    pub clipboard_max_entries: i32,
    /// Largest unpinned clipboard history in MiB (`64` to `16384`).
    pub clipboard_max_size_mb: i32,
    /// Days an unpinned clipboard item is kept (`1` to `3650`).
    pub clipboard_retention_days: i32,
    /// Screen recording frame rate: 60 when asked, otherwise 30.
    pub recording_fps: i32,
    /// Screen recording quality: `low`, `medium` or `high`.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub recording_quality: String,
    /// Record system audio as an AAC track.
    pub recording_sound: bool,
    /// Folder for recordings; a relative path is under the user profile folder.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub recording_dir: String,
    /// GDI device name of the display to record; empty is the primary display.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub recording_monitor: String,
    /// Global shortcut that starts and stops a screen recording; empty turns it off.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub recording_hotkey: String,
    /// Active live translation model ID.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub translation_model_id: String,
    /// Live translation enabled flag.
    pub enable_live_translation: bool,
    /// Suppress live translation in fullscreen apps.
    pub translation_ignore_fullscreen: bool,
    /// Semicolon-separated process names excluded from translation.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub translation_excluded_apps: String,
    /// Spotlight "Search in browser" template; `%s` is replaced by the percent-encoded query.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub search_url: String,
    /// Spotlight search bar enabled flag.
    pub spotlight_enabled: bool,
    /// Global shortcut that opens and closes the Spotlight search bar; empty turns it off.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub spotlight_hotkey: String,
    /// Auto-translate detected subtitles.
    pub auto_live_translation: bool,
    /// Format translated text punctuation.
    pub format_translation_text: bool,
    /// Post-process translations with humanizer.
    pub enable_translation_humanizer: bool,
    /// Translation source language code.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub translation_source_language: String,
    /// Translation target language code.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub translation_target_language: String,
    /// Inline currency conversion toggle.
    pub enable_currency_conversion: bool,
    /// Target currency code or `"auto"`.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub translation_target_currency: String,
    /// Idle minutes before unloading translation model `[0, 60]`.
    pub translation_model_idle_minutes: i32,
    /// Translation cache TTL in minutes `[1, 240]`.
    pub translation_cache_minutes: i32,
    /// Maximum cached translation entries `[0, 512]`.
    pub translation_cache_entries: i32,
    /// Offloaded GPU layers `[0, 128]`.
    pub translation_gpu_layers: i32,
    /// Inference thread count `[0, 64]`.
    pub translation_threads: i32,
    /// Batch thread count `[0, 64]`.
    pub translation_batch_threads: i32,
    /// Context token window `[2048, 8192]`.
    pub translation_context_size: i32,
    /// Prompt batch size `[32, 512]`.
    pub translation_batch_size: i32,
    /// Maximum output tokens `[128, 1024]`.
    pub translation_output_tokens: i32,
    /// Sampling temperature percent `[0, 100]`.
    pub translation_temperature_percent: i32,
    /// Nucleus top-p percent `[1, 100]`.
    pub translation_top_p_percent: i32,
    /// Top-K sampling limit `[1, 100]`.
    pub translation_top_k: i32,
    /// Translation timeout in seconds `[15, 600]`.
    pub translation_timeout_seconds: i32,
    /// Selected webcam device ID.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub camera_device_id: String,
    /// Selected audio visualizer device ID.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub visualizer_audio_device_id: String,
    /// Selected battery monitoring device ID.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub battery_device_id: String,
    /// Launch at Windows logon toggle.
    pub auto_start: bool,
    /// Keep notch behind normal windows.
    pub stay_behind_windows: bool,
    /// Expand notch on mouse hover.
    pub enable_hover_expand: bool,
    /// Disable automatic collapse on pointer exit.
    pub disable_mouse_leave_auto_close: bool,
    /// Keep media panel pinned across track changes.
    pub keep_media_pinned_on_track_change: bool,
    /// Reopen last active view when expanding.
    pub reopen_last_view_on_expand: bool,
    /// Animation speed multiplier `[0.5, 2.0]`.
    pub animation_speed: f64,
    /// Hover expand delay in ms `[0, 500]`.
    pub hover_expand_delay: i32,
    /// Hover collapse delay in ms `[100, 2000]`.
    pub hover_collapse_delay: i32,
    /// Hover trigger margin in px `[10, 100]`.
    pub hover_zone_margin: i32,
    /// Compact expansion width multiplier `[1.0, 1.6]`.
    pub compact_expand_multiplier: f64,
    /// Medium expansion width multiplier `[1.4, 2.6]`.
    pub medium_expand_multiplier: f64,
    /// Large expansion width multiplier `[2.0, 4.0]`.
    pub large_expand_multiplier: f64,
    /// Drop shadow toggle.
    pub enable_shadow: bool,
    /// Notch visual style (`"default"` or `"liquidglass"`).
    #[serde(deserialize_with = "deserialize_null_default")]
    pub notch_style: String,
    /// Active Liquid Glass configuration.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub liquid_glass: LiquidGlassConfig,
    /// Saved custom Liquid Glass snapshot.
    pub liquid_glass_custom: Option<LiquidGlassConfig>,
    /// Selected Liquid Glass preset (`"custom"`, `"frosted"`, `"dark"`).
    #[serde(deserialize_with = "deserialize_null_default")]
    pub liquid_glass_preset: String,
    /// Floating Dynamic Island mode toggle.
    pub enable_dynamic_island_mode: bool,
    /// Hide on exclusive fullscreen apps.
    pub hide_on_exclusive_fullscreen: bool,
    /// Hide on windowed/borderless fullscreen apps.
    pub hide_on_windowed_fullscreen: bool,
    /// Auto-hide notch when idle.
    pub enable_idle_auto_hide: bool,
    /// Idle auto-hide delay in ms `[1, 60000]`.
    pub idle_auto_hide_delay: i32,
    /// Show music change notifications.
    pub show_music_notifications: bool,
    /// Show battery pill indicator.
    pub show_battery_indicator: bool,
    /// Show the Controls tab (Wi-Fi, Bluetooth, theme, brightness, power).
    pub module_controls: bool,
    /// Show system (toast) notifications on the notch (C# `ShowSystemNotifications`).
    pub show_system_notifications: bool,
    /// Auto-dismiss notification banners after `notification_duration` (C# `AutoDismissNotifications`).
    pub auto_dismiss_notifications: bool,
    /// How long a notification banner stays, in ms `[1500, 15000]` (C# `NotificationDuration`).
    pub notification_duration: i32,
    /// Debug mode toggle (C# `EnableDebugMode`).
    pub enable_debug_mode: bool,
    /// AI Smart Crop artwork framing toggle.
    pub enable_smart_crop: bool,
    /// Portrait subject blur toggle.
    pub enable_subject_blur: bool,
    /// Trackpad/mouse gesture controls toggle.
    pub enable_gesture_controls: bool,
    /// First-launch Hello greeting toggle.
    pub enable_hello_greeting: bool,
    /// Spotlight launcher enabled flag.
    pub enable_spotlight: bool,
    /// Spotify lyrics overlay toggle.
    pub enable_spotify_lyrics: bool,
    /// Comma-separated lyrics provider priority order.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub lyrics_provider_priority: String,
    /// Spotify Canvas video background toggle.
    pub enable_spotify_canvas: bool,
    /// Spotify Canvas consent acknowledgement version.
    pub spotify_canvas_consent_version: i32,
    /// Spotify Canvas brightness `[0.2, 1.0]`.
    pub spotify_canvas_brightness: f64,
    /// Spotify `sp_dc` cookie token (DPAPI-encrypted on disk).
    pub spotify_sp_dc: Option<String>,
    /// `YouTube` subtitles overlay toggle.
    pub enable_you_tube_subtitles: bool,
    /// Ignore auto-generated `YouTube` captions.
    pub ignore_you_tube_auto_subtitles: bool,
    /// Weather widget enabled flag.
    pub enable_weather: bool,
    /// Manual city override for weather lookup.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub manual_city: String,
    /// `YouTube` Data API lookup toggle.
    pub enable_you_tube_api: bool,
    /// `YouTube` Data API key (DPAPI-encrypted on disk).
    pub you_tube_api_key: Option<String>,
    /// Subtitle language priority list.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub subtitle_priority: String,
    /// Active UI locale code.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub language: String,
    /// Default expanded widget tab.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub expanded_widget: String,
    /// AI subscription usage monitoring toggle.
    pub enable_ai_usage_monitoring: bool,
    /// Show coding-agent status (Claude Code, Codex) as a pill glance.
    pub agents_status: bool,
    /// Show coding-agent permission requests and questions as cards that wait for an answer.
    pub agents_ask: bool,
    /// Track Codex usage quota.
    pub track_codex_usage: bool,
    /// Track Claude usage quota.
    pub track_claude_usage: bool,
    /// Track Antigravity usage quota by running the Antigravity CLI's `/usage` report.
    pub track_antigravity_usage: bool,
    /// The Antigravity ring reads the Claude and GPT model group instead of the Gemini one.
    pub ai_usage_antigravity_claude_group: bool,
    /// Track OpenCode Go usage quota (OMP's report, else the opencode.ai usage endpoint with the opencode CLI key).
    pub track_opencode_go_usage: bool,
    /// Custom Codex CLI executable path.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub codex_usage_executable: String,
    /// Ordered comma-separated navigation tabs.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub nav_tab_order: String,
    /// Visible comma-separated navigation tabs.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub visible_nav_tabs: String,
    /// The newest tab set the tab lists were upgraded to (`NAV_TABS_REVISION`); a file without it is older and
    /// gets the upgrade once. Kept apart from `SettingsVersion`, which matches the C# app.
    #[serde(default)]
    pub nav_tabs_revision: i32,
    /// The newest fullscreen-hide default the file was upgraded to (`FULLSCREEN_HIDE_REVISION`); a file without it
    /// gets both hide flags switched on once.
    #[serde(default)]
    pub fullscreen_hide_revision: i32,
    /// Clock widget face style.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub clock_page_style: String,
    /// Windows process priority class (`"Normal"` or `"High"`).
    #[serde(deserialize_with = "deserialize_null_default")]
    pub process_priority: String,
    /// GPU preference (`0` = `Auto`, `1` = `PowerSaving`, `2` = `HighPerformance`).
    pub gpu_preference: i32,
    /// Whether user dismissed the native runtime notice.
    pub has_seen_cpp26_notice: bool,
    /// Strict offline local-only mode toggle.
    pub enable_local_only_mode: bool,
    /// Allow online AI requests.
    pub allow_online_ai: bool,
    /// Allow online subtitle requests.
    pub allow_online_subtitles: bool,
    /// Allow online Spotify Canvas fetches.
    pub allow_online_canvas: bool,
    /// Allow online weather fetches.
    pub allow_online_weather: bool,
    /// Automatically check GitHub releases for updates.
    pub auto_check_updates: bool,
    /// Include prerelease builds when checking updates.
    pub include_prerelease_updates: bool,
    /// Allow online album artwork lookup.
    pub enable_online_artwork_lookup: bool,
    /// Allow online lyrics lookup.
    pub enable_online_lyrics: bool,
    /// Allow browser window title URL inspection.
    pub enable_browser_url_inspection: bool,
    /// Enable camera/microphone privacy indicators.
    pub enable_privacy_indicators: bool,
    /// Enable runtime diagnostic logging.
    pub enable_diagnostic_logging: bool,
    /// Enable Spotlight query history.
    pub enable_spotlight_history: bool,
    /// Show Codex quota in AI usage widget.
    pub ai_usage_show_codex: bool,
    /// Show Claude quota in AI usage widget.
    pub ai_usage_show_claude: bool,
    /// Display Claude before Codex in AI usage widget.
    pub ai_usage_claude_first: bool,
    /// Compact layout for AI usage widget.
    pub ai_usage_compact: bool,
    /// Show used percentage instead of remaining.
    pub ai_usage_show_used_percent: bool,
    /// Show weekly quota row.
    pub ai_usage_show_weekly: bool,
    /// Show reset countdown timestamps.
    pub ai_usage_show_resets: bool,
    /// Show subscription plan badge.
    pub ai_usage_show_plan: bool,
    /// Show provider logos.
    pub ai_usage_show_logos: bool,
    /// Show account identifiers.
    pub ai_usage_show_account: bool,
    /// Color-code quota bars by health threshold.
    pub ai_usage_status_colors: bool,
    /// AI usage progress bar height in px `[3, 10]`.
    pub ai_usage_bar_height: i32,
    /// AI usage motion intensity percent `[0, 100]`.
    pub ai_usage_motion_intensity: i32,
    /// Codex quota bar hex color.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub ai_usage_codex_color: String,
    /// Claude quota bar hex color.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub ai_usage_claude_color: String,
    /// Show the reminders from the Notes page as banners when they come due.
    pub reminders_enabled: bool,
    /// Pill chip: a Steam app download progress.
    pub pill_status_steam: bool,
    /// Pill chip: browser downloads growing in the Downloads folder.
    pub pill_status_downloads: bool,
    /// Pill chip: OBS recording or streaming, read over obs-websocket.
    pub pill_status_obs: bool,
    /// Pill chip: a Windows VPN connection is up.
    pub pill_status_vpn: bool,
    /// obs-websocket port on 127.0.0.1 `[1, 65535]`.
    pub obs_websocket_port: i32,
    /// obs-websocket password, DPAPI-sealed on disk; empty when OBS has none.
    pub obs_websocket_password: Option<String>,
    /// iCal feed links (`https:`/`webcal:`) and `.ics` file paths for the Calendar tab, one per line. A feed link is
    /// a credential (secret address), so it is DPAPI-sealed on disk.
    pub calendar_sources: Option<String>,
    /// Days of events the Calendar tab lists `[1, 14]`.
    pub calendar_days: i32,
    /// Minutes between feed refreshes `[5, 240]`.
    pub calendar_refresh_minutes: i32,
    /// The Calendar tab shows "Busy" instead of event titles and hides locations (for screen sharing).
    pub calendar_hide_titles: bool,
    /// Voice typing (on-device speech-to-text) is on.
    pub speech_to_text_enabled: bool,
    /// Global shortcut that starts and stops dictation.
    pub speech_to_text_hotkey: String,
    /// Global push-to-talk shortcut: dictation runs while it is held. Empty = off.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub speech_to_text_ptt_hotkey: String,
    /// Spoken language code (`auto` or one of `speech::LANGUAGES`).
    pub speech_to_text_language: String,
    /// Whisper model id (one of `speech::MODELS`).
    pub speech_to_text_model: String,
    /// Capture endpoint id of the microphone voice typing records from. Empty = the Windows default microphone.
    #[serde(deserialize_with = "deserialize_null_default")]
    pub speech_to_text_microphone: String,
    /// Software gain applied to the recorded samples, 0.5–4.0.
    pub speech_to_text_input_gain: f64,
    /// Forward-compatible unknown JSON fields (preserved when `settings_version > 15`).
    #[serde(flatten)]
    pub extension_data: BTreeMap<String, Value>,
    /// Transient dirty tracking flag (not serialized).
    #[serde(skip)]
    pub is_dirty: bool,
}

impl Default for NotchSettings {
    #[allow(
        clippy::too_many_lines,
        reason = "Flat 158-field NotchSettings::default() struct literal matching C# model"
    )]
    fn default() -> Self {
        Self {
            settings_version: 0,
            invisible_mode: false,
            enable_interaction_sounds: true,
            interaction_sound_volume: 0.55,
            last_run_version: String::new(),
            accent_color: "default".to_owned(),
            theme: DEFAULT_THEME.to_owned(),
            settings_window_theme: DEFAULT_WINDOW_THEME.to_owned(),
            width: 230,
            dynamic_island_width: 220,
            dynamic_island_height: 40,
            height: 34,
            corner_radius: 8,
            pill_animate: true,
            pill_wave_speed: 1.0,
            pill_wave_depth: 1.0,
            pill_cursor_reach: true,
            pill_show_line: true,
            pill_show_weather: true,
            pill_show_sensors: false,
            pill_show_ai: false,
            pill_ai_weekly: false,
            pill_ai_percent: true,
            pill_ai_over_music: false,
            pill_pet: false,
            pill_garland: false,
            pill_clock_seconds: false,
            pill_clock_24h: true,
            pill_radius_percent: 45,
            opacity: 1.0,
            media_blur_brightness_boost: 2.0,
            media_blur_dark_overlay: 0.0,
            brighten_dark_lyrics_background: false,
            enable_blur_effects: true,
            show_media_art_background: true,
            animation_fps: 240,
            auto_animation_fps: true,
            allow_notch_dragging: false,
            custom_notch_position: None,
            monitor_index: 0,
            monitor_device_id: String::new(),
            hide_camera: false,
            clipboard_auto_delete_sensitive: false,
            clipboard_capture_text: true,
            clipboard_capture_images: true,
            clipboard_capture_files: true,
            clipboard_localsend: true,
            clipboard_capture_delay: 250,
            clipboard_hotkey: String::new(),
            capture_screenshot_dir: String::new(),
            capture_save_to_disk: true,
            capture_copy_to_clipboard: true,
            capture_area_hotkey: "Ctrl+Alt+Shift+S".to_owned(),
            capture_full_hotkey: "Ctrl+Alt+Shift+F".to_owned(),
            capture_ocr_hotkey: "Ctrl+Alt+Shift+O".to_owned(),
            capture_color_hotkey: "Ctrl+Alt+Shift+C".to_owned(),
            capture_qr_hotkey: "Ctrl+Alt+Shift+Q".to_owned(),
            capture_ocr_language: String::new(),
            clipboard_plain_paste_hotkey: "Ctrl+Alt+Shift+V".to_owned(),
            clipboard_excluded_apps: crate::clipboard::exclusions::DEFAULT_EXCLUDED_APPS.to_owned(),
            clipboard_max_entries: crate::clipboard::model::DEFAULT_MAX_UNPINNED_ENTRIES,
            clipboard_max_size_mb: 2048,
            clipboard_retention_days: crate::clipboard::model::DEFAULT_RETENTION_DAYS,
            recording_fps: 30,
            recording_quality: "medium".to_owned(),
            recording_sound: false,
            recording_dir: "Videos\\V-Notch".to_owned(),
            recording_monitor: String::new(),
            recording_hotkey: "Ctrl+Alt+Shift+R".to_owned(),
            translation_model_id: "small100-int8-v1".to_owned(),
            enable_live_translation: false,
            translation_ignore_fullscreen: true,
            translation_excluded_apps: "cs2;csgo;VALORANT-Win64-Shipping;GenshinImpact".to_owned(),
            search_url: crate::spotlight::DEFAULT_SEARCH_URL.to_owned(),
            spotlight_enabled: true,
            spotlight_hotkey: "Alt+Space".to_owned(),
            auto_live_translation: false,
            format_translation_text: true,
            enable_translation_humanizer: true,
            translation_source_language: "auto".to_owned(),
            translation_target_language: "vi".to_owned(),
            enable_currency_conversion: true,
            translation_target_currency: "auto".to_owned(),
            translation_model_idle_minutes: 5,
            translation_cache_minutes: 30,
            translation_cache_entries: 128,
            translation_gpu_layers: 36,
            translation_threads: 0,
            translation_batch_threads: 0,
            translation_context_size: 2048,
            translation_batch_size: 512,
            translation_output_tokens: 768,
            translation_temperature_percent: 20,
            translation_top_p_percent: 80,
            translation_top_k: 20,
            translation_timeout_seconds: 90,
            camera_device_id: String::new(),
            visualizer_audio_device_id: String::new(),
            battery_device_id: SYSTEM_BATTERY_DEVICE_ID.to_owned(),
            auto_start: true,
            stay_behind_windows: false,
            enable_hover_expand: false,
            disable_mouse_leave_auto_close: true,
            keep_media_pinned_on_track_change: true,
            reopen_last_view_on_expand: false,
            animation_speed: 2.0,
            hover_expand_delay: 0,
            hover_collapse_delay: 500,
            hover_zone_margin: 60,
            compact_expand_multiplier: 1.2,
            medium_expand_multiplier: 1.8,
            large_expand_multiplier: 2.5,
            enable_shadow: true,
            notch_style: "default".to_owned(),
            liquid_glass: LiquidGlassConfig::default(),
            liquid_glass_custom: None,
            liquid_glass_preset: "custom".to_owned(),
            enable_dynamic_island_mode: false,
            hide_on_exclusive_fullscreen: true,
            hide_on_windowed_fullscreen: true,
            enable_idle_auto_hide: false,
            idle_auto_hide_delay: 5000,
            show_music_notifications: true,
            show_battery_indicator: true,
            module_controls: true,
            show_system_notifications: true,
            auto_dismiss_notifications: true,
            notification_duration: 5000,
            enable_debug_mode: false,
            enable_smart_crop: true,
            enable_subject_blur: true,
            enable_gesture_controls: true,
            enable_hello_greeting: true,
            enable_spotlight: true,
            enable_spotify_lyrics: false,
            lyrics_provider_priority: DEFAULT_LYRICS_PROVIDER_PRIORITY.to_owned(),
            enable_spotify_canvas: false,
            spotify_canvas_consent_version: 0,
            spotify_canvas_brightness: 0.7,
            spotify_sp_dc: Some(String::new()),
            enable_you_tube_subtitles: true,
            ignore_you_tube_auto_subtitles: true,
            enable_weather: false,
            manual_city: String::new(),
            enable_you_tube_api: false,
            you_tube_api_key: Some(String::new()),
            subtitle_priority: "native,english,auto".to_owned(),
            language: "en".to_owned(),
            expanded_widget: "clock".to_owned(),
            enable_ai_usage_monitoring: false,
            agents_status: false,
            agents_ask: false,
            track_codex_usage: true,
            track_claude_usage: true,
            track_antigravity_usage: false,
            ai_usage_antigravity_claude_group: false,
            track_opencode_go_usage: false,
            codex_usage_executable: String::new(),
            nav_tab_order: "Media,Secondary,Timer,AudioMixer,Camera,AiUsage,Controls,Notes,Battery,LocalSend"
                .to_owned(),
            visible_nav_tabs:
                "Media,Secondary,Timer,AudioMixer,Camera,AiUsage,Controls,Notes,Battery,LocalSend"
                    .to_owned(),
            nav_tabs_revision: NAV_TABS_REVISION,
            fullscreen_hide_revision: FULLSCREEN_HIDE_REVISION,
            clock_page_style: "analog".to_owned(),
            process_priority: "Normal".to_owned(),
            gpu_preference: 0,
            has_seen_cpp26_notice: false,
            enable_local_only_mode: false,
            allow_online_ai: true,
            allow_online_subtitles: true,
            allow_online_canvas: false,
            allow_online_weather: true,
            auto_check_updates: true,
            include_prerelease_updates: false,
            enable_online_artwork_lookup: true,
            enable_online_lyrics: true,
            enable_browser_url_inspection: true,
            enable_privacy_indicators: true,
            enable_diagnostic_logging: true,
            enable_spotlight_history: true,
            ai_usage_show_codex: true,
            ai_usage_show_claude: true,
            ai_usage_claude_first: false,
            ai_usage_compact: false,
            ai_usage_show_used_percent: false,
            ai_usage_show_weekly: true,
            ai_usage_show_resets: true,
            ai_usage_show_plan: true,
            ai_usage_show_logos: true,
            ai_usage_show_account: true,
            ai_usage_status_colors: true,
            ai_usage_bar_height: 5,
            ai_usage_motion_intensity: 75,
            ai_usage_codex_color: DEFAULT_CODEX_COLOR.to_owned(),
            ai_usage_claude_color: DEFAULT_CLAUDE_COLOR.to_owned(),
            reminders_enabled: true,
            pill_status_steam: false,
            pill_status_downloads: false,
            pill_status_obs: false,
            pill_status_vpn: false,
            obs_websocket_port: DEFAULT_OBS_PORT,
            obs_websocket_password: Some(String::new()),
            calendar_sources: Some(String::new()),
            calendar_days: DEFAULT_CALENDAR_DAYS,
            calendar_refresh_minutes: DEFAULT_CALENDAR_REFRESH_MINUTES,
            calendar_hide_titles: false,
            speech_to_text_enabled: false,
            speech_to_text_hotkey: crate::speech::DEFAULT_HOTKEY.to_owned(),
            speech_to_text_ptt_hotkey: String::new(),
            speech_to_text_language: "auto".to_owned(),
            speech_to_text_model: crate::speech::DEFAULT_MODEL.to_owned(),
            speech_to_text_microphone: String::new(),
            speech_to_text_input_gain: 1.0,
            extension_data: BTreeMap::new(),
            is_dirty: false,
        }
    }
}

impl NotchSettings {
    /// Returns a clean clone with `is_dirty = false`, matching `NotchSettings.Clone()`.
    #[must_use]
    pub fn clone_clean(&self) -> Self {
        let mut copy = self.clone();
        copy.is_dirty = false;
        copy
    }

    /// Enforces C# property-setter clamping and `OnDeserialized` extension-data stripping.
    pub fn apply_property_constraints(&mut self) {
        self.interaction_sound_volume =
            clamp_double_fallback(self.interaction_sound_volume, 0.0, 1.0, 0.55);
        self.width = self.width.clamp(1, 8192);
        self.dynamic_island_width = self.dynamic_island_width.clamp(1, 8192);
        self.dynamic_island_height = self.dynamic_island_height.clamp(1, 8192);
        self.height = self.height.clamp(1, 8192);
        self.corner_radius = self.corner_radius.clamp(0, 4096);
        self.pill_wave_speed = clamp_double_fallback(self.pill_wave_speed, 0.25, 3.0, 1.0);
        self.pill_wave_depth = clamp_double_fallback(self.pill_wave_depth, 0.0, 2.0, 1.0);
        self.speech_to_text_input_gain =
            clamp_double_fallback(self.speech_to_text_input_gain, 0.5, 4.0, 1.0);
        self.pill_radius_percent = self.pill_radius_percent.clamp(20, 50);
        self.clipboard_capture_delay = self.clipboard_capture_delay.clamp(100, 2000);
        self.clamp_clipboard_quota();
        self.clamp_translation_bounds();
        self.ai_usage_bar_height = self.ai_usage_bar_height.clamp(3, 10);
        self.ai_usage_motion_intensity = self.ai_usage_motion_intensity.clamp(0, 100);
        self.recording_fps = if self.recording_fps == 60 { 60 } else { 30 };
        // The recorder reads the text case-insensitively; keep the stored value in the form the dropdown lists.
        let quality = self.recording_quality.trim().to_ascii_lowercase();
        self.recording_quality = if matches!(quality.as_str(), "low" | "medium" | "high") {
            quality
        } else {
            "medium".to_owned()
        };
        self.obs_websocket_port = self.obs_websocket_port.clamp(1, 65_535);
        self.calendar_days = self.calendar_days.clamp(1, 14);
        self.calendar_refresh_minutes = self.calendar_refresh_minutes.clamp(5, 240);
        self.calendar_sources.get_or_insert_with(String::new);
        self.adopt_new_nav_tabs();
        self.adopt_fullscreen_hide_default();
        self.ai_usage_codex_color =
            normalize_ai_usage_color(&self.ai_usage_codex_color, DEFAULT_CODEX_COLOR);
        self.ai_usage_claude_color =
            normalize_ai_usage_color(&self.ai_usage_claude_color, DEFAULT_CLAUDE_COLOR);
        if self.settings_version <= CURRENT_SETTINGS_VERSION {
            self.extension_data.clear();
        }
    }

    /// Adds the newer Rust-only tabs to a tab list that still is an untouched earlier default, so existing
    /// installs see them; a list the user reordered or trimmed is left alone. Runs once per file (gated by
    /// `nav_tabs_revision`): a list the user later trims back to an old default's shape must stay as chosen.
    fn adopt_new_nav_tabs(&mut self) {
        if self.nav_tabs_revision >= NAV_TABS_REVISION {
            return;
        }
        self.nav_tabs_revision = NAV_TABS_REVISION;
        const EARLIER_DEFAULTS: [&str; 3] = [
            "Media,Secondary,Timer,AudioMixer,Camera,AiUsage",
            "Media,Secondary,Timer,AudioMixer,Camera,AiUsage,Controls,Notes",
            "Media,Secondary,Timer,AudioMixer,Camera,AiUsage,Controls,Notes,Battery",
        ];
        const NEW: &str = "Media,Secondary,Timer,AudioMixer,Camera,AiUsage,Controls,Notes,Battery,LocalSend";
        for tabs in [&mut self.nav_tab_order, &mut self.visible_nav_tabs] {
            if EARLIER_DEFAULTS.contains(&tabs.as_str()) {
                NEW.clone_into(tabs);
            }
        }
    }

    fn adopt_fullscreen_hide_default(&mut self) {
        if self.fullscreen_hide_revision >= FULLSCREEN_HIDE_REVISION {
            return;
        }
        self.fullscreen_hide_revision = FULLSCREEN_HIDE_REVISION;
        if !self.hide_on_exclusive_fullscreen && !self.hide_on_windowed_fullscreen {
            self.hide_on_exclusive_fullscreen = true;
            self.hide_on_windowed_fullscreen = true;
        }
    }

    fn clamp_translation_bounds(&mut self) {
        self.translation_model_idle_minutes = self.translation_model_idle_minutes.clamp(0, 60);
        self.translation_cache_minutes = self.translation_cache_minutes.clamp(1, 240);
        self.translation_cache_entries = self.translation_cache_entries.clamp(0, 512);
        self.translation_gpu_layers = self.translation_gpu_layers.clamp(0, 128);
        self.translation_threads = self.translation_threads.clamp(0, 64);
        self.translation_batch_threads = self.translation_batch_threads.clamp(0, 64);
        self.translation_context_size = self.translation_context_size.clamp(2048, 8192);
        self.translation_batch_size = self.translation_batch_size.clamp(32, 512);
        self.translation_output_tokens = self.translation_output_tokens.clamp(128, 1024);
        self.translation_temperature_percent = self.translation_temperature_percent.clamp(0, 100);
        self.translation_top_p_percent = self.translation_top_p_percent.clamp(1, 100);
        self.translation_top_k = self.translation_top_k.clamp(1, 100);
        self.translation_timeout_seconds = self.translation_timeout_seconds.clamp(15, 600);
    }

    fn clamp_clipboard_quota(&mut self) {
        let (entries_min, entries_max) = crate::clipboard::model::MAX_ENTRIES_RANGE;
        self.clipboard_max_entries = self.clipboard_max_entries.clamp(entries_min, entries_max);
        let (mb_min, mb_max) = crate::clipboard::model::MAX_SIZE_MB_RANGE;
        self.clipboard_max_size_mb = self.clipboard_max_size_mb.clamp(mb_min, mb_max);
        let (days_min, days_max) = crate::clipboard::model::RETENTION_DAYS_RANGE;
        self.clipboard_retention_days = self.clipboard_retention_days.clamp(days_min, days_max);
    }

    /// Parses plain JSON (no DPAPI decryption) and applies property constraints.
    ///
    /// # Errors
    /// Returns `VnCoreError::InvalidArg` if `raw_json` is not valid `NotchSettings` JSON.
    pub fn from_plain_json_str(raw_json: &str) -> Result<Self, VnCoreError> {
        let mut settings: Self = serde_json::from_str(raw_json)
            .map_err(|_| VnCoreError::InvalidArg("invalid NotchSettings JSON"))?;
        settings.apply_property_constraints();
        Ok(settings)
    }

    /// Parses disk JSON, decrypting `"enc:..."` credentials via `protector` and rejecting plaintext secrets.
    ///
    /// # Errors
    /// Returns `VnCoreError::InvalidArg` on malformed JSON or `VnCoreError::Unauthorized` on bad DPAPI fields.
    pub fn from_protected_json_str(
        raw_json: &str,
        protector: &dyn SecretProtector,
    ) -> Result<Self, VnCoreError> {
        let mut root: serde_json::Map<String, Value> = serde_json::from_str(raw_json)
            .map_err(|_| VnCoreError::InvalidArg("invalid NotchSettings JSON"))?;
        decrypt_secret_fields(&mut root, protector)?;
        coerce_to_default_types(&mut root);
        let mut settings: Self = serde_json::from_value(Value::Object(root))
            .map_err(|_| VnCoreError::InvalidArg("invalid NotchSettings fields"))?;
        settings.apply_property_constraints();
        Ok(settings)
    }

    /// Serializes settings to JSON with the 6 credential fields encrypted via `protector`.
    ///
    /// # Errors
    /// Returns `VnCoreError::Unauthorized` or `VnCoreError::Failure` if protection/serialization fails.
    pub fn to_protected_json_string(
        &self,
        protector: &dyn SecretProtector,
        pretty: bool,
    ) -> Result<String, VnCoreError> {
        let mut val = serde_json::to_value(self)
            .map_err(|e| VnCoreError::Failure(format!("settings serialize failed: {e}")))?;
        if let Some(obj) = val.as_object_mut() {
            encrypt_secret_fields(obj, protector)?;
        }
        let raw = if pretty {
            serde_json::to_string_pretty(&val)
        } else {
            serde_json::to_string(&val)
        }
        .map_err(|e| VnCoreError::Failure(format!("settings stringify failed: {e}")))?;
        Ok(escape_plus_in_json_strings(raw))
    }

    /// Compares two `NotchSettings` snapshots using C# `ValueEquals` semantics (`NaN != NaN` on top-level).
    #[must_use]
    pub fn value_equals(&self, other: &Self) -> bool {
        self.scalars_eq(other)
            && self.floats_and_positions_eq(other)
            && self.liquid_glass_eq(other)
            && self.strings_eq(other)
            && extension_data_equals(&self.extension_data, &other.extension_data)
    }

    fn scalars_eq(&self, o: &Self) -> bool {
        self.core_geom_scalars_eq(o)
            && self.clip_trans_scalars_eq(o)
            && self.behavior_notif_scalars_eq(o)
            && self.media_privacy_scalars_eq(o)
            && self.ai_usage_flags_eq(o)
            && self.productivity_flags_eq(o)
    }

    fn core_geom_scalars_eq(&self, o: &Self) -> bool {
        self.settings_version == o.settings_version
            && self.invisible_mode == o.invisible_mode
            && self.enable_interaction_sounds == o.enable_interaction_sounds
            && self.width == o.width
            && self.dynamic_island_width == o.dynamic_island_width
            && self.dynamic_island_height == o.dynamic_island_height
            && self.height == o.height
            && self.corner_radius == o.corner_radius
            && self.brighten_dark_lyrics_background == o.brighten_dark_lyrics_background
            && self.enable_blur_effects == o.enable_blur_effects
            && self.show_media_art_background == o.show_media_art_background
            && self.animation_fps == o.animation_fps
            && self.auto_animation_fps == o.auto_animation_fps
            && self.allow_notch_dragging == o.allow_notch_dragging
            && self.monitor_index == o.monitor_index
            && self.hide_camera == o.hide_camera
            && self.pill_animate == o.pill_animate
            && self.pill_cursor_reach == o.pill_cursor_reach
            && self.pill_show_line == o.pill_show_line
            && self.pill_show_weather == o.pill_show_weather
            && self.pill_show_sensors == o.pill_show_sensors
            && self.pill_show_ai == o.pill_show_ai
            && self.pill_ai_weekly == o.pill_ai_weekly
            && self.pill_ai_percent == o.pill_ai_percent
            && self.pill_ai_over_music == o.pill_ai_over_music
            && self.pill_pet == o.pill_pet
            && self.pill_garland == o.pill_garland
            && self.pill_clock_seconds == o.pill_clock_seconds
            && self.pill_clock_24h == o.pill_clock_24h
            && self.pill_radius_percent == o.pill_radius_percent
    }

    fn clip_trans_scalars_eq(&self, o: &Self) -> bool {
        self.clipboard_auto_delete_sensitive == o.clipboard_auto_delete_sensitive
            && self.clipboard_capture_text == o.clipboard_capture_text
            && self.clipboard_capture_images == o.clipboard_capture_images
            && self.capture_save_to_disk == o.capture_save_to_disk
            && self.capture_copy_to_clipboard == o.capture_copy_to_clipboard
            && self.clipboard_capture_files == o.clipboard_capture_files
            && self.clipboard_localsend == o.clipboard_localsend
            && self.clipboard_capture_delay == o.clipboard_capture_delay
            && self.clipboard_max_entries == o.clipboard_max_entries
            && self.clipboard_max_size_mb == o.clipboard_max_size_mb
            && self.clipboard_retention_days == o.clipboard_retention_days
            && self.enable_live_translation == o.enable_live_translation
            && self.translation_ignore_fullscreen == o.translation_ignore_fullscreen
            && self.auto_live_translation == o.auto_live_translation
            && self.format_translation_text == o.format_translation_text
            && self.enable_translation_humanizer == o.enable_translation_humanizer
            && self.enable_currency_conversion == o.enable_currency_conversion
            && self.translation_model_idle_minutes == o.translation_model_idle_minutes
            && self.translation_cache_minutes == o.translation_cache_minutes
            && self.translation_cache_entries == o.translation_cache_entries
            && self.translation_gpu_layers == o.translation_gpu_layers
            && self.translation_threads == o.translation_threads
            && self.translation_batch_threads == o.translation_batch_threads
            && self.translation_context_size == o.translation_context_size
            && self.translation_batch_size == o.translation_batch_size
            && self.translation_output_tokens == o.translation_output_tokens
            && self.translation_temperature_percent == o.translation_temperature_percent
            && self.translation_top_p_percent == o.translation_top_p_percent
            && self.translation_top_k == o.translation_top_k
            && self.translation_timeout_seconds == o.translation_timeout_seconds
    }

    fn behavior_notif_scalars_eq(&self, o: &Self) -> bool {
        self.auto_start == o.auto_start
            && self.stay_behind_windows == o.stay_behind_windows
            && self.enable_hover_expand == o.enable_hover_expand
            && self.disable_mouse_leave_auto_close == o.disable_mouse_leave_auto_close
            && self.keep_media_pinned_on_track_change == o.keep_media_pinned_on_track_change
            && self.reopen_last_view_on_expand == o.reopen_last_view_on_expand
            && self.hover_expand_delay == o.hover_expand_delay
            && self.hover_collapse_delay == o.hover_collapse_delay
            && self.hover_zone_margin == o.hover_zone_margin
            && self.enable_shadow == o.enable_shadow
            && self.enable_dynamic_island_mode == o.enable_dynamic_island_mode
            && self.hide_on_exclusive_fullscreen == o.hide_on_exclusive_fullscreen
            && self.hide_on_windowed_fullscreen == o.hide_on_windowed_fullscreen
            && self.enable_idle_auto_hide == o.enable_idle_auto_hide
            && self.idle_auto_hide_delay == o.idle_auto_hide_delay
            && self.show_music_notifications == o.show_music_notifications
            && self.show_battery_indicator == o.show_battery_indicator
            && self.module_controls == o.module_controls
            && self.show_system_notifications == o.show_system_notifications
            && self.auto_dismiss_notifications == o.auto_dismiss_notifications
            && self.notification_duration == o.notification_duration
            && self.enable_debug_mode == o.enable_debug_mode
            && self.spotlight_enabled == o.spotlight_enabled
    }

    fn media_privacy_scalars_eq(&self, o: &Self) -> bool {
        self.enable_smart_crop == o.enable_smart_crop
            && self.enable_subject_blur == o.enable_subject_blur
            && self.enable_gesture_controls == o.enable_gesture_controls
            && self.enable_hello_greeting == o.enable_hello_greeting
            && self.enable_spotlight == o.enable_spotlight
            && self.enable_spotify_lyrics == o.enable_spotify_lyrics
            && self.enable_spotify_canvas == o.enable_spotify_canvas
            && self.spotify_canvas_consent_version == o.spotify_canvas_consent_version
            && self.enable_you_tube_subtitles == o.enable_you_tube_subtitles
            && self.ignore_you_tube_auto_subtitles == o.ignore_you_tube_auto_subtitles
            && self.enable_weather == o.enable_weather
            && self.enable_you_tube_api == o.enable_you_tube_api
            && self.privacy_scalars_eq(o)
    }

    fn privacy_scalars_eq(&self, o: &Self) -> bool {
        self.enable_ai_usage_monitoring == o.enable_ai_usage_monitoring
            && self.agents_status == o.agents_status
            && self.agents_ask == o.agents_ask
            && self.track_codex_usage == o.track_codex_usage
            && self.track_claude_usage == o.track_claude_usage
            && self.track_antigravity_usage == o.track_antigravity_usage
            && self.ai_usage_antigravity_claude_group == o.ai_usage_antigravity_claude_group
            && self.track_opencode_go_usage == o.track_opencode_go_usage
            && self.has_seen_cpp26_notice == o.has_seen_cpp26_notice
            && self.enable_local_only_mode == o.enable_local_only_mode
            && self.allow_online_ai == o.allow_online_ai
            && self.allow_online_subtitles == o.allow_online_subtitles
            && self.allow_online_canvas == o.allow_online_canvas
            && self.allow_online_weather == o.allow_online_weather
            && self.auto_check_updates == o.auto_check_updates
            && self.include_prerelease_updates == o.include_prerelease_updates
            && self.enable_online_artwork_lookup == o.enable_online_artwork_lookup
            && self.enable_online_lyrics == o.enable_online_lyrics
            && self.enable_browser_url_inspection == o.enable_browser_url_inspection
            && self.enable_privacy_indicators == o.enable_privacy_indicators
            && self.enable_diagnostic_logging == o.enable_diagnostic_logging
            && self.enable_spotlight_history == o.enable_spotlight_history
            && self.gpu_preference == o.gpu_preference
            && self.recording_fps == o.recording_fps
            && self.recording_sound == o.recording_sound
    }

    fn productivity_flags_eq(&self, o: &Self) -> bool {
        self.reminders_enabled == o.reminders_enabled
            && self.pill_status_steam == o.pill_status_steam
            && self.pill_status_downloads == o.pill_status_downloads
            && self.pill_status_obs == o.pill_status_obs
            && self.pill_status_vpn == o.pill_status_vpn
            && self.obs_websocket_port == o.obs_websocket_port
            && self.calendar_days == o.calendar_days
            && self.calendar_refresh_minutes == o.calendar_refresh_minutes
            && self.calendar_hide_titles == o.calendar_hide_titles
            && self.speech_to_text_enabled == o.speech_to_text_enabled
            && self.speech_to_text_hotkey == o.speech_to_text_hotkey
            && self.speech_to_text_ptt_hotkey == o.speech_to_text_ptt_hotkey
            && self.speech_to_text_language == o.speech_to_text_language
            && self.speech_to_text_model == o.speech_to_text_model
            && self.speech_to_text_microphone == o.speech_to_text_microphone
            && self.speech_to_text_input_gain.to_bits() == o.speech_to_text_input_gain.to_bits()
    }

    fn ai_usage_flags_eq(&self, o: &Self) -> bool {
        self.ai_usage_show_codex == o.ai_usage_show_codex
            && self.ai_usage_show_claude == o.ai_usage_show_claude
            && self.ai_usage_claude_first == o.ai_usage_claude_first
            && self.ai_usage_compact == o.ai_usage_compact
            && self.ai_usage_show_used_percent == o.ai_usage_show_used_percent
            && self.ai_usage_show_weekly == o.ai_usage_show_weekly
            && self.ai_usage_show_resets == o.ai_usage_show_resets
            && self.ai_usage_show_plan == o.ai_usage_show_plan
            && self.ai_usage_show_logos == o.ai_usage_show_logos
            && self.ai_usage_show_account == o.ai_usage_show_account
            && self.ai_usage_status_colors == o.ai_usage_status_colors
            && self.ai_usage_bar_height == o.ai_usage_bar_height
            && self.ai_usage_motion_intensity == o.ai_usage_motion_intensity
    }

    fn floats_and_positions_eq(&self, o: &Self) -> bool {
        top_f64_eq(self.interaction_sound_volume, o.interaction_sound_volume)
            && top_f64_eq(self.opacity, o.opacity)
            && top_f64_eq(self.pill_wave_speed, o.pill_wave_speed)
            && top_f64_eq(self.pill_wave_depth, o.pill_wave_depth)
            && top_f64_eq(
                self.media_blur_brightness_boost,
                o.media_blur_brightness_boost,
            )
            && top_f64_eq(self.media_blur_dark_overlay, o.media_blur_dark_overlay)
            && top_f64_eq(self.animation_speed, o.animation_speed)
            && top_f64_eq(self.compact_expand_multiplier, o.compact_expand_multiplier)
            && top_f64_eq(self.medium_expand_multiplier, o.medium_expand_multiplier)
            && top_f64_eq(self.large_expand_multiplier, o.large_expand_multiplier)
            && top_f64_eq(self.spotify_canvas_brightness, o.spotify_canvas_brightness)
            && option_position_eq(
                self.custom_notch_position.as_ref(),
                o.custom_notch_position.as_ref(),
            )
    }

    fn strings_eq(&self, o: &Self) -> bool {
        self.core_trans_strings_eq(o)
            && self.capture_strings_eq(o)
            && self.recording_strings_eq(o)
            && self.nav_ai_strings_eq(o)
            && self.ai_media_strings_eq(o)
            && self.device_style_strings_eq(o)
    }

    fn core_trans_strings_eq(&self, o: &Self) -> bool {
        str_bytes_eq(&self.last_run_version, &o.last_run_version)
            && str_bytes_eq(&self.accent_color, &o.accent_color)
            && str_bytes_eq(&self.theme, &o.theme)
            && str_bytes_eq(&self.settings_window_theme, &o.settings_window_theme)
            && str_bytes_eq(&self.monitor_device_id, &o.monitor_device_id)
            && str_bytes_eq(&self.clipboard_hotkey, &o.clipboard_hotkey)
            && str_bytes_eq(
                &self.clipboard_plain_paste_hotkey,
                &o.clipboard_plain_paste_hotkey,
            )
            && str_bytes_eq(&self.clipboard_excluded_apps, &o.clipboard_excluded_apps)
            && str_bytes_eq(&self.translation_model_id, &o.translation_model_id)
            && str_bytes_eq(
                &self.translation_excluded_apps,
                &o.translation_excluded_apps,
            )
            && str_bytes_eq(&self.search_url, &o.search_url)
            && str_bytes_eq(&self.spotlight_hotkey, &o.spotlight_hotkey)
            && str_bytes_eq(
                &self.translation_source_language,
                &o.translation_source_language,
            )
            && str_bytes_eq(
                &self.translation_target_language,
                &o.translation_target_language,
            )
            && str_bytes_eq(
                &self.translation_target_currency,
                &o.translation_target_currency,
            )
    }

    fn device_style_strings_eq(&self, o: &Self) -> bool {
        str_bytes_eq(&self.camera_device_id, &o.camera_device_id)
            && str_bytes_eq(
                &self.visualizer_audio_device_id,
                &o.visualizer_audio_device_id,
            )
            && str_bytes_eq(&self.battery_device_id, &o.battery_device_id)
            && str_bytes_eq(&self.notch_style, &o.notch_style)
            && str_bytes_eq(&self.liquid_glass_preset, &o.liquid_glass_preset)
    }

    fn recording_strings_eq(&self, o: &Self) -> bool {
        str_bytes_eq(&self.recording_quality, &o.recording_quality)
            && str_bytes_eq(&self.recording_dir, &o.recording_dir)
            && str_bytes_eq(&self.recording_monitor, &o.recording_monitor)
            && str_bytes_eq(&self.recording_hotkey, &o.recording_hotkey)
    }

    fn capture_strings_eq(&self, o: &Self) -> bool {
        str_bytes_eq(&self.capture_screenshot_dir, &o.capture_screenshot_dir)
            && str_bytes_eq(&self.capture_area_hotkey, &o.capture_area_hotkey)
            && str_bytes_eq(&self.capture_full_hotkey, &o.capture_full_hotkey)
            && str_bytes_eq(&self.capture_ocr_hotkey, &o.capture_ocr_hotkey)
            && str_bytes_eq(&self.capture_color_hotkey, &o.capture_color_hotkey)
            && str_bytes_eq(&self.capture_qr_hotkey, &o.capture_qr_hotkey)
            && str_bytes_eq(&self.capture_ocr_language, &o.capture_ocr_language)
    }

    fn nav_ai_strings_eq(&self, o: &Self) -> bool {
        str_bytes_eq(&self.codex_usage_executable, &o.codex_usage_executable)
            && str_bytes_eq(&self.nav_tab_order, &o.nav_tab_order)
            && str_bytes_eq(&self.visible_nav_tabs, &o.visible_nav_tabs)
            && self.nav_tabs_revision == o.nav_tabs_revision
            && self.fullscreen_hide_revision == o.fullscreen_hide_revision
            && str_bytes_eq(&self.clock_page_style, &o.clock_page_style)
            && str_bytes_eq(&self.process_priority, &o.process_priority)
            && str_bytes_eq(&self.ai_usage_codex_color, &o.ai_usage_codex_color)
            && str_bytes_eq(&self.ai_usage_claude_color, &o.ai_usage_claude_color)
    }

    fn ai_media_strings_eq(&self, o: &Self) -> bool {
        str_bytes_eq(&self.lyrics_provider_priority, &o.lyrics_provider_priority)
            && opt_str_bytes_eq(self.spotify_sp_dc.as_ref(), o.spotify_sp_dc.as_ref())
            && str_bytes_eq(&self.manual_city, &o.manual_city)
            && opt_str_bytes_eq(self.you_tube_api_key.as_ref(), o.you_tube_api_key.as_ref())
            && str_bytes_eq(&self.subtitle_priority, &o.subtitle_priority)
            && str_bytes_eq(&self.language, &o.language)
            && str_bytes_eq(&self.expanded_widget, &o.expanded_widget)
            && opt_str_bytes_eq(
                self.obs_websocket_password.as_ref(),
                o.obs_websocket_password.as_ref(),
            )
            && opt_str_bytes_eq(self.calendar_sources.as_ref(), o.calendar_sources.as_ref())
    }

    fn liquid_glass_eq(&self, o: &Self) -> bool {
        if !self.liquid_glass.value_equals(&o.liquid_glass) {
            return false;
        }
        match (&self.liquid_glass_custom, &o.liquid_glass_custom) {
            (None, None) => true,
            (Some(a), Some(b)) => a.value_equals(b),
            _ => false,
        }
    }
}

#[inline]
fn top_f64_eq(a: f64, b: f64) -> bool {
    approx_eq_f64(a, b, false)
}

#[inline]
fn str_bytes_eq(a: &str, b: &str) -> bool {
    a.as_bytes() == b.as_bytes()
}

#[inline]
fn opt_str_bytes_eq(a: Option<&String>, b: Option<&String>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => x.as_bytes() == y.as_bytes(),
        _ => false,
    }
}

/// Compares two `f64` values within `0.0001` tolerance, respecting `allow_nan_equal`.
#[inline]
#[must_use]
pub fn approx_eq_f64(a: f64, b: f64, allow_nan_equal: bool) -> bool {
    if a.to_bits() == b.to_bits() {
        return allow_nan_equal || !a.is_nan();
    }
    if a.is_finite() && b.is_finite() {
        return (a - b).abs() <= DOUBLE_EQ_TOLERANCE;
    }
    if a.is_nan() && b.is_nan() {
        return allow_nan_equal;
    }
    if a.is_infinite() && b.is_infinite() {
        return a.is_sign_positive() == b.is_sign_positive();
    }
    false
}

#[inline]
fn option_position_eq(a: Option<&NotchPosition>, b: Option<&NotchPosition>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => x.value_equals(y),
        _ => false,
    }
}

#[inline]
fn extension_data_equals(a: &BTreeMap<String, Value>, b: &BTreeMap<String, Value>) -> bool {
    if a.is_empty() && b.is_empty() {
        return true;
    }
    if a.len() != b.len() {
        return false;
    }
    a.iter().all(|(k, v)| b.get(k) == Some(v))
}

/// Clamps `value` to `[min, max]`, returning `fallback` when non-finite.
#[must_use]
pub fn clamp_double_fallback(value: f64, min: f64, max: f64, fallback: f64) -> f64 {
    if value.is_finite() && min.is_finite() && max.is_finite() && min <= max {
        value.clamp(min, max)
    } else {
        fallback
    }
}

/// Makes every known scalar field of the disk document loadable, so one bad hand-edited value never makes the
/// whole file unreadable (which would quarantine it and reset every setting): a field of the wrong JSON type is
/// dropped (its default applies) and a number that does not fit an integer field is rounded and clamped to `i32`.
fn coerce_to_default_types(root: &mut serde_json::Map<String, Value>) {
    let Ok(Value::Object(defaults)) = serde_json::to_value(NotchSettings::default()) else {
        return;
    };
    coerce_map(root, &defaults);
    if let Some(Value::Object(glass_defaults)) = defaults.get("LiquidGlass") {
        for key in ["LiquidGlass", "LiquidGlassCustom"] {
            if let Some(Value::Object(glass)) = root.get_mut(key) {
                coerce_map(glass, glass_defaults);
            }
        }
    }
}

fn coerce_map(map: &mut serde_json::Map<String, Value>, defaults: &serde_json::Map<String, Value>) {
    map.retain(|key, value| defaults.get(key).is_none_or(|default| coerce_value(value, default)));
}

/// Fixes `value` to the type of `default`; `false` drops a value that cannot be fixed.
fn coerce_value(value: &mut Value, default: &Value) -> bool {
    match default {
        Value::Bool(_) => value.is_boolean(),
        Value::String(_) => value.is_string() || value.is_null(),
        Value::Number(n) if n.is_f64() => value.is_number(),
        Value::Number(_) => {
            let Some(n) = value.as_f64() else {
                return false;
            };
            if value.as_i64().and_then(|v| i32::try_from(v).ok()).is_none() {
                #[allow(clippy::cast_possible_truncation, reason = "clamped to the i32 range first")]
                let fixed = n.round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32;
                *value = Value::from(fixed);
            }
            true
        }
        // Nested objects and options keep serde's own rules.
        _ => true,
    }
}

/// Normalizes `#RRGGBB` AI usage hex colors to uppercase, falling back on invalid inputs.
#[must_use]
pub fn normalize_ai_usage_color(value: &str, fallback: &str) -> String {
    let bytes = value.as_bytes();
    if bytes.len() == 7 && bytes[0] == b'#' && bytes[1..].iter().all(u8::is_ascii_hexdigit) {
        value.to_ascii_uppercase()
    } else {
        fallback.to_owned()
    }
}

fn decrypt_secret_fields(
    root: &mut serde_json::Map<String, Value>,
    protector: &dyn SecretProtector,
) -> Result<(), VnCoreError> {
    for key in SECRET_FIELD_KEYS {
        let Some(val) = root.get_mut(key) else {
            continue;
        };
        if let Value::String(stored) = val {
            *stored = unprotect_string(stored, protector)?;
        }
    }
    Ok(())
}

fn encrypt_secret_fields(
    root: &mut serde_json::Map<String, Value>,
    protector: &dyn SecretProtector,
) -> Result<(), VnCoreError> {
    for key in SECRET_FIELD_KEYS {
        let Some(Value::String(plain)) = root.get_mut(key) else {
            continue;
        };
        *plain = protect_string(plain, protector)?;
    }
    Ok(())
}

fn escape_plus_in_json_strings(json: String) -> String {
    if !json.contains('+') {
        return json;
    }
    let mut out = String::with_capacity(json.len() + 16);
    let mut in_string = false;
    let mut escaped = false;
    for ch in json.chars() {
        if in_string {
            if escaped {
                escaped = false;
                out.push(ch);
            } else if ch == '\\' {
                escaped = true;
                out.push(ch);
            } else if ch == '"' {
                in_string = false;
                out.push(ch);
            } else if ch == '+' {
                out.push_str("\\u002B");
            } else {
                out.push(ch);
            }
        } else {
            if ch == '"' {
                in_string = true;
            }
            out.push(ch);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestProtector;

    impl SecretProtector for TestProtector {
        fn protect(&self, plaintext: &[u8]) -> Result<Vec<u8>, VnCoreError> {
            Ok(plaintext.iter().map(|b| b ^ 0x5A).collect())
        }

        fn unprotect(&self, ciphertext: &[u8]) -> Result<Vec<u8>, VnCoreError> {
            Ok(ciphertext.iter().map(|b| b ^ 0x5A).collect())
        }
    }

    #[test]
    fn clamping_and_ai_color_normalization_match_baseline() {
        let mut s = make_out_of_range_settings();
        s.apply_property_constraints();
        assert_clamped_translation_and_geometry(&s);

        s.interaction_sound_volume = f64::NAN;
        s.apply_property_constraints();
        assert!((s.interaction_sound_volume - 0.55).abs() < f64::EPSILON);
    }

    #[test]
    fn pill_settings_default_when_absent_and_clamp() {
        let absent: NotchSettings = serde_json::from_str("{}").unwrap();
        assert!(absent.pill_animate);
        assert!((absent.pill_wave_speed - 1.0).abs() < f64::EPSILON);
        assert_eq!(absent.pill_radius_percent, 45);
        let mut s = NotchSettings {
            pill_wave_speed: 9.0,
            pill_wave_depth: -1.0,
            pill_radius_percent: 99,
            ..NotchSettings::default()
        };
        s.apply_property_constraints();
        assert!((s.pill_wave_speed - 3.0).abs() < f64::EPSILON);
        assert!(s.pill_wave_depth.abs() < f64::EPSILON);
        assert_eq!(s.pill_radius_percent, 50);
    }

    fn make_out_of_range_settings() -> NotchSettings {
        NotchSettings {
            interaction_sound_volume: -5.0,
            width: 0,
            height: 99_999,
            dynamic_island_width: -10,
            dynamic_island_height: 10_000,
            corner_radius: -1,
            clipboard_capture_delay: 50,
            clipboard_max_entries: 99_999,
            clipboard_max_size_mb: 1,
            clipboard_retention_days: 0,
            translation_model_idle_minutes: 99,
            translation_cache_minutes: 0,
            translation_cache_entries: 9999,
            translation_gpu_layers: 999,
            translation_threads: -1,
            translation_batch_threads: 999,
            translation_context_size: 100,
            translation_batch_size: 9999,
            translation_output_tokens: 10,
            translation_temperature_percent: 150,
            translation_top_p_percent: 0,
            translation_top_k: 500,
            translation_timeout_seconds: 1,
            ai_usage_bar_height: 1,
            ai_usage_motion_intensity: 200,
            ai_usage_codex_color: "#12abef".to_owned(),
            ai_usage_claude_color: "not-a-color".to_owned(),
            ..NotchSettings::default()
        }
    }

    fn assert_clamped_translation_and_geometry(s: &NotchSettings) {
        assert!((s.interaction_sound_volume - 0.0).abs() < f64::EPSILON);
        assert_eq!(s.width, 1);
        assert_eq!(s.height, 8192);
        assert_eq!(s.dynamic_island_width, 1);
        assert_eq!(s.dynamic_island_height, 8192);
        assert_eq!(s.corner_radius, 0);
        assert_eq!(s.clipboard_capture_delay, 100);
        assert_eq!(s.clipboard_max_entries, 10_000);
        assert_eq!(s.clipboard_max_size_mb, 64);
        assert_eq!(s.clipboard_retention_days, 1);
        assert_eq!(s.translation_model_idle_minutes, 60);
        assert_eq!(s.translation_cache_minutes, 1);
        assert_eq!(s.translation_cache_entries, 512);
        assert_eq!(s.translation_gpu_layers, 128);
        assert_eq!(s.translation_threads, 0);
        assert_eq!(s.translation_batch_threads, 64);
        assert_eq!(s.translation_context_size, 2048);
        assert_eq!(s.translation_batch_size, 512);
        assert_eq!(s.translation_output_tokens, 128);
        assert_eq!(s.translation_temperature_percent, 100);
        assert_eq!(s.translation_top_p_percent, 1);
        assert_eq!(s.translation_top_k, 100);
        assert_eq!(s.translation_timeout_seconds, 15);
        assert_eq!(s.ai_usage_bar_height, 3);
        assert_eq!(s.ai_usage_motion_intensity, 100);
        assert_eq!(s.ai_usage_codex_color, "#12ABEF");
        assert_eq!(s.ai_usage_claude_color, DEFAULT_CLAUDE_COLOR);
    }

    #[test]
    fn value_equals_preserves_nan_divergence_and_tolerance() {
        let mut a = NotchSettings {
            settings_version: 99,
            is_dirty: true,
            opacity: 0.85,
            liquid_glass_custom: Some(LiquidGlassConfig {
                blur_amount: 0.45,
                target_fps: 120,
                ..LiquidGlassConfig::default()
            }),
            ..NotchSettings::default()
        };
        a.extension_data
            .insert("FutureKey".to_owned(), serde_json::json!({ "nested": 42 }));
        let mut b = a.clone_clean();
        assert!(!b.is_dirty);
        assert!(a.value_equals(&b));
        b.opacity = 0.85005;
        assert!(a.value_equals(&b));
        b.opacity = 0.8505;
        assert!(!a.value_equals(&b));
    }

    #[test]
    fn value_equals_handles_non_finite_top_level_vs_liquid_glass() {
        let nan_a = NotchSettings {
            opacity: f64::NAN,
            ..NotchSettings::default()
        };
        let nan_b = NotchSettings {
            opacity: f64::NAN,
            ..NotchSettings::default()
        };
        assert!(!nan_a.value_equals(&nan_b));
        let glass_a = LiquidGlassConfig {
            blur_amount: f64::NAN,
            refraction: f64::INFINITY,
            ..LiquidGlassConfig::default()
        };
        let glass_b = LiquidGlassConfig {
            blur_amount: f64::NAN,
            refraction: f64::INFINITY,
            ..LiquidGlassConfig::default()
        };
        assert!(glass_a.value_equals(&glass_b));
        let glass_neg_inf = LiquidGlassConfig {
            refraction: f64::NEG_INFINITY,
            ..LiquidGlassConfig::default()
        };
        assert!(!glass_a.value_equals(&glass_neg_inf));
    }

    #[test]
    fn protected_json_encrypts_and_rejects_plaintext_or_bad_cipher() {
        let p = TestProtector;
        let orig = NotchSettings {
            settings_version: CURRENT_SETTINGS_VERSION,
            you_tube_api_key: Some("yt-key".to_owned()),
            spotify_sp_dc: Some("sp-dc".to_owned()),
            ..NotchSettings::default()
        };
        let json = orig.to_protected_json_string(&p, true).unwrap();
        assert!(json.contains("\"YouTubeApiKey\": \"enc:"));
        let decoded = NotchSettings::from_protected_json_str(&json, &p).unwrap();
        assert_eq!(decoded.you_tube_api_key.as_deref(), Some("yt-key"));
        assert!(
            NotchSettings::from_protected_json_str(r#"{"YouTubeApiKey":"plaintext"}"#, &p).is_err()
        );
        assert!(
            NotchSettings::from_protected_json_str(r#"{"YouTubeApiKey":"enc:bad!!!"}"#, &p)
                .is_err()
        );
        let empty = NotchSettings::from_protected_json_str(
            r#"{"YouTubeApiKey":null,"SpotifySpDc":""}"#,
            &p,
        )
        .unwrap();
        assert_eq!(empty.you_tube_api_key, None);
        assert_eq!(empty.spotify_sp_dc.as_deref(), Some(""));
    }

    #[test]
    fn explicit_null_liquid_glass_and_strings_deserialize_to_defaults() {
        let json = r#"{
            "SettingsVersion": 14,
            "AnimationSpeed": -3.0,
            "HoverExpandDelay": 9999,
            "LiquidGlass": null,
            "ManualCity": null,
            "Language": null
        }"#;
        let parsed = NotchSettings::from_plain_json_str(json).unwrap();
        assert!((parsed.liquid_glass.blur_amount - 0.3).abs() < f64::EPSILON);
        assert_eq!(parsed.manual_city, "");
        assert!(NotchSettings::from_plain_json_str(r#"{"Width":null}"#).is_err());
    }

    #[test]
    fn settings_window_theme_defaults_when_absent_or_null() {
        for json in ["{}", r#"{"SettingsWindowTheme":null}"#] {
            assert_eq!(
                NotchSettings::from_plain_json_str(json)
                    .unwrap()
                    .settings_window_theme,
                "dark"
            );
        }
        assert_eq!(
            NotchSettings::from_plain_json_str(r#"{"SettingsWindowTheme":"light"}"#)
                .unwrap()
                .settings_window_theme,
            "light"
        );
    }

    #[test]
    fn theme_defaults_when_absent_or_null() {
        assert_eq!(
            NotchSettings::from_plain_json_str("{}").unwrap().theme,
            "midnight"
        );
        assert_eq!(
            NotchSettings::from_plain_json_str(r#"{"Theme":null}"#)
                .unwrap()
                .theme,
            "midnight"
        );
        assert_eq!(
            NotchSettings::from_plain_json_str(r#"{"Theme":"nord"}"#)
                .unwrap()
                .theme,
            "nord"
        );
    }

    #[test]
    fn fullscreen_hide_defaults_on_and_upgrades_old_files_once() {
        let flags = |json: &str| {
            let s = NotchSettings::from_plain_json_str(json).unwrap();
            (
                s.hide_on_exclusive_fullscreen,
                s.hide_on_windowed_fullscreen,
            )
        };
        let fresh = NotchSettings::default();
        assert!(fresh.hide_on_exclusive_fullscreen && fresh.hide_on_windowed_fullscreen);
        assert_eq!(
            flags(r#"{"HideOnExclusiveFullscreen":false,"HideOnWindowedFullscreen":false}"#),
            (true, true)
        );
        assert_eq!(
            flags(
                r#"{"FullscreenHideRevision":1,"HideOnExclusiveFullscreen":false,"HideOnWindowedFullscreen":false}"#
            ),
            (false, false)
        );
        assert_eq!(
            flags(r#"{"HideOnExclusiveFullscreen":true,"HideOnWindowedFullscreen":false}"#),
            (true, false)
        );
        assert_eq!(
            flags(r#"{"HideOnExclusiveFullscreen":false,"HideOnWindowedFullscreen":true}"#),
            (false, true)
        );
    }

    #[test]
    fn protected_json_escapes_plus_in_base64_as_u002b_and_roundtrips() {
        struct FixedPlusProtector;
        impl SecretProtector for FixedPlusProtector {
            fn protect(&self, _plaintext: &[u8]) -> Result<Vec<u8>, VnCoreError> {
                // Bytes 0xFB, 0xEF, 0xBE encode to "++++" in standard Base64.
                Ok(vec![0xFB, 0xEF, 0xBE])
            }

            fn unprotect(&self, ciphertext: &[u8]) -> Result<Vec<u8>, VnCoreError> {
                assert_eq!(ciphertext, &[0xFB, 0xEF, 0xBE]);
                Ok(b"decoded-secret".to_vec())
            }
        }

        let s = NotchSettings {
            settings_version: CURRENT_SETTINGS_VERSION,
            you_tube_api_key: Some("ignored".to_owned()),
            ..NotchSettings::default()
        };
        let raw = s
            .to_protected_json_string(&FixedPlusProtector, true)
            .unwrap();
        assert!(
            raw.contains(r#""enc:\u002B\u002B\u002B\u002B""#),
            "raw={raw}"
        );
        let round = NotchSettings::from_protected_json_str(&raw, &FixedPlusProtector).unwrap();
        assert_eq!(round.you_tube_api_key.as_deref(), Some("decoded-secret"));
    }
}
