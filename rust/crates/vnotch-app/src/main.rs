//! V-Notch native shell: single binary, no .NET runtime.
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    reason = "Win32 geometry mixes i32/u32/f64; values are screen-sized and range-checked by the OS"
)]

mod agents;
mod ai_feed;
mod anim;
mod app_icon;
mod app_settings;
mod app_window;
mod audio_common;
mod audio_feed;
mod banner;
mod banner_layout;
mod wireless_feed;
#[cfg(windows)]
mod wireless;
mod bluetooth_feed;
mod breaks;
mod calendar;
mod calendar_feed;
mod capture;
mod changelog_window;
mod claude_statusline;
mod cli;
#[cfg(windows)]
mod clipboard;
mod clipboard_bitmaps;
mod clipboard_drop;
mod clipboard_feed;
mod clipboard_paste;
#[cfg(not(windows))]
/// Linux stand-in for the Win32 clipboard: nothing is readable or writable.
mod clipboard {
    /// The clipboard's text; always `None` on this platform.
    #[must_use]
    pub fn get_text() -> Option<String> {
        None
    }

    /// Replaces the clipboard's text; always rejected on this platform.
    #[must_use]
    pub fn set_text(_text: &str) -> bool {
        false
    }
}
mod clipboard_win32;
mod controls;
mod debug_hud;
mod debug_samples;
mod draw;
mod easing;
mod flow;
mod fonts;
mod gh;
mod glass;
mod glass_backdrop;
mod greeting;
mod i18n;
mod icon_data;
mod icons;
mod instance;
mod key_notice;
mod local_time;
mod localsend;
mod log;
mod mailbox;
mod media_art;
mod media_online_art;
mod media_favicon;
mod media_canvas;
mod media_display;
mod media_feed;
mod media_lyrics;
mod media_progress_model;
mod media_smart;
mod media_text_model;
mod media_tint;
mod message_dialog;
mod nav;
mod noise;
mod notch;
mod notch_ui;
mod notes;
mod notification_feed;
mod obs;
mod pathdata;
mod pill_motion;
mod pill_status;
mod power;
mod privacy_feed;
mod process;
mod qr_encode;
mod reminders;
mod runtime;
mod settings;
mod settings_ui;
mod setup_wizard;
mod slint_ui;
mod speech;
mod spotlight_ui;
mod theme;
mod ticks;
mod tray;
mod tray_menu;
mod tray_icon_data;
mod updates;
mod visualizer;
mod visualizer_math;
mod weather_feed;
mod wide;
mod widgets;

use vnotch_core::settings::model::NotchSettings;

/// Bottom corner radius of the expanded notch, in DIPs: the Island panel radius from the theme.
const EXPANDED_RADIUS_DIP: f64 = 34.0;

/// The notch geometry and behaviour from the settings.
pub(crate) fn metrics_from(cfg: &NotchSettings) -> runtime::Metrics {
    let island = cfg.enable_dynamic_island_mode;
    let (width, height, radius) = if island {
        let height = f64::from(cfg.dynamic_island_height);
        (f64::from(cfg.dynamic_island_width), height, height / 2.0)
    } else {
        let height = f64::from(cfg.height);
        (
            f64::from(cfg.width),
            height,
            height * f64::from(cfg.pill_radius_percent) / 100.0,
        )
    };
    runtime::Metrics {
        width,
        height,
        radius,
        expanded_radius: EXPANDED_RADIUS_DIP,
        hover_margin: cfg.hover_zone_margin,
        speed: cfg.animation_speed,
        island,
        glass: glass::is_glass_style(&cfg.notch_style),
    }
}

#[cfg(windows)]
mod shell_windows;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    // The speech workers are this exe started headless: they must never reach single-instance or shell startup.
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some(speech::openvino::WORKER_FLAG) {
        return speech::openvino::run(&args[2..]);
    }
    if args.get(1).map(String::as_str) == Some(speech::whisper_worker::WORKER_FLAG) {
        return speech::whisper_worker::run(&args[2..]);
    }
    if args.get(1).map(String::as_str) == Some(speech::PROBE_FLAG) {
        return speech::run_probe();
    }
    shell_windows::main()
}

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if let Some(dir) = settings::local_dir() {
        log::init(&dir.join("vnotch-rs.log"));
    }
    let how = settings_ui::live::init();
    log::info("SETTINGS", &how);
    if let Err(e) = slint_ui::runtime::start() {
        log::error("SLINT", &format!("slint runtime unavailable: {e}"));
        log::shutdown();
        return std::process::ExitCode::from(1);
    }
    if let Err(e) = notch_ui::start(&args) {
        log::error("NOTCH", &e);
        log::shutdown();
        return std::process::ExitCode::from(1);
    }
    slint_ui::runtime::wait();
    log::info("SYSTEM", "shutdown");
    log::shutdown();
    std::process::ExitCode::SUCCESS
}
