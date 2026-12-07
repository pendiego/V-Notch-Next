//! V-Notch native shell: single binary, no .NET runtime.
#![cfg_attr(not(test), windows_subsystem = "windows")]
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
mod audio_feed;
mod banner;
mod banner_layout;
mod batteryhub_feed;
mod bluetooth_feed;
mod calendar;
mod camera_feed;
mod capture;
mod changelog_window;
mod claude_statusline;
mod cli;
mod clipboard_bitmaps;
mod clipboard_drop;
mod clipboard_feed;
mod clipboard_paste;
mod clipboard_win32;
mod controls;
mod debug_hud;
mod debug_samples;
mod draw;
mod easing;
mod flow;
mod fonts;
mod gfx;
mod glass;
mod greeting;
mod hub;
mod i18n;
mod icon_data;
mod icons;
mod instance;
mod local_time;
mod log;
mod media_art;
mod media_display;
mod media_feed;
mod media_lyrics;
mod media_progress_model;
mod media_smart;
mod media_text_model;
mod media_tint;
mod nav;
mod noise;
mod notch;
mod notch_ui;
mod notes;
mod notification_feed;
mod pathdata;
mod pill_status;
mod power;
mod privacy_feed;
mod qr_encode;
mod recorder;
mod reminders;
mod runtime;
mod settings;
mod settings_ui;
mod setup_wizard;
mod snapshot;
mod spotlight_ui;
mod theme;
mod ticks;
mod slint_ui;
mod translation;
mod tray;
mod tray_icon_data;
mod updates;
mod visualizer;
mod visualizer_math;
mod weather_feed;
mod wide;
mod widgets;
mod window_kit;

use std::path::PathBuf;
use std::process::ExitCode;

use vnotch_core::settings::model::NotchSettings;

/// How often a `--restart` launch retries the single-instance check while the old shell exits.
const RESTART_ATTEMPTS: u32 = 50;
const RESTART_RETRY_DELAY: std::time::Duration = std::time::Duration::from_millis(200);

use crate::debug_samples::Sample;

/// Bottom corner radius of the expanded notch, in DIPs: the Island panel radius from the theme.
const EXPANDED_RADIUS_DIP: f64 = 34.0;

use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};

/// The expanded notch with the clock face `style` and the settings.
fn shell(cfg: &NotchSettings, style: &str) -> widgets::Shell {
    widgets::Shell::new(widgets::clock_for_style(style, false), cfg)
}

/// The notch geometry, skin and behaviour from the settings; `scale` is physical pixels per DIP.
fn metrics_from(cfg: &NotchSettings, scale: f64) -> runtime::Metrics {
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
    let glass = glass::is_glass_style(&cfg.notch_style).then(|| {
        let refresh = visualizer::primary_refresh_hz();
        let animation_fps = widgets::animation_rate(cfg);
        glass::GlassLook::from_config(&cfg.liquid_glass, scale as f32, animation_fps, refresh)
    });
    runtime::Metrics {
        width,
        height,
        radius,
        expanded_radius: EXPANDED_RADIUS_DIP,
        hover_margin: cfg.hover_zone_margin,
        speed: cfg.animation_speed,
        island,
        glass,
    }
}

/// Logs a startup failure and returns the failure exit code.
fn fail_startup(message: &str) -> ExitCode {
    log::error("SYSTEM", message);
    log::shutdown();
    ExitCode::from(1)
}

/// Opens this session's log file in `%LOCALAPPDATA%\V-Notch`. Call only in the process that owns
/// the session: a second launch must not truncate the running shell's log.
fn init_log() {
    if let Some(dir) = settings::local_dir() {
        log::init(&dir.join("vnotch-rs.log"));
    }
}

fn run(args: &[String]) -> ExitCode {
    match cli::route(args) {
        cli::Launch::Setup(parsed) => {
            init_log();
            setup_wizard::run(&parsed)
        }
        cli::Launch::Uninstall => cli::run_uninstaller(args),
        cli::Launch::Unsupported(message) => {
            init_log();
            log::error("CLI", message);
            log::shutdown();
            ExitCode::from(2)
        }
        cli::Launch::Shell(options) => run_shell(&options, args),
    }
}

/// Acquires the single-instance guard, retrying while a previous shell exits when asked to.
fn acquire_instance(wait_for_previous: bool) -> Result<Option<instance::InstanceGuard>, String> {
    let attempts = if wait_for_previous {
        RESTART_ATTEMPTS
    } else {
        1
    };
    for attempt in 1..=attempts {
        if let Some(guard) = instance::acquire()? {
            return Ok(Some(guard));
        }
        if attempt < attempts {
            std::thread::sleep(RESTART_RETRY_DELAY);
        }
    }
    Ok(None)
}

#[allow(clippy::too_many_lines, reason = "startup sequence, one line per service")]
fn run_shell(options: &cli::ShellLaunch, args: &[String]) -> ExitCode {
    let _guard = match acquire_instance(options.wait_for_previous) {
        Ok(Some(guard)) => guard,
        Ok(None) => {
            // Another shell owns the session: hand it this launch and leave.
            let _ = cli::forward_to_running_shell(args);
            return ExitCode::SUCCESS;
        }
        Err(_) => return ExitCode::from(2),
    };
    init_log();
    log::info(
        "SYSTEM",
        &format!("startup v{}", env!("VNOTCH_APP_VERSION")),
    );
    let how = settings_ui::live::init();
    let cfg = settings_ui::live::current();
    log::info("I18N", &format!("language {}", i18n::language()));
    log::info("SETTINGS", &how);
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(std::path::Path::to_path_buf))
        .unwrap_or_default();
    if notch_ui::requested(args) {
        return run_slint_shell(options, args, &cfg);
    }
    let metrics = metrics_from(&cfg, notch::primary_scale());
    match notch::create(&metrics, shell(&cfg, &cfg.clock_page_style), &exe_dir) {
        Ok(hwnd) => hub::install(hwnd, &cfg),
        Err(e) => return fail_startup(&e),
    }
    if let Err(e) = slint_ui::runtime::start() {
        log::error(
            "SLINT",
            &format!("slint runtime unavailable: settings and What's New windows disabled: {e}"),
        );
    }
    start_updates(&cfg, options.whats_new);
    if let Err(e) = settings_ui::register_host() {
        log::error("SETTINGS", &e);
    }
    notch::run_message_loop();
    shutdown_services();
    log::info("SYSTEM", "shutdown");
    log::shutdown();
    ExitCode::SUCCESS
}

/// The shell on the Slint notch (`--slint-notch`, wave N0): the Slint runtime is required, the notch opens on its
/// thread, and the main thread keeps the message loop for the settings host until the notch quits it. The hub windows
/// still need the `DirectComposition` notch's window, so they stay off on this path until the cutover.
fn run_slint_shell(options: &cli::ShellLaunch, args: &[String], cfg: &NotchSettings) -> ExitCode {
    log::info("NOTCH", "slint notch requested");
    if let Err(e) = slint_ui::runtime::start() {
        return fail_startup(&format!("slint runtime unavailable: {e}"));
    }
    if let Err(e) = notch_ui::start(args) {
        return fail_startup(&e);
    }
    start_updates(cfg, options.whats_new);
    if let Err(e) = settings_ui::register_host() {
        log::error("SETTINGS", &e);
    }
    notch::run_message_loop();
    shutdown_services();
    log::info("SYSTEM", "shutdown");
    log::shutdown();
    ExitCode::SUCCESS
}

/// Stops the services that outlive the message loop: the hub, then a recording that is still being saved.
fn shutdown_services() {
    slint_ui::runtime::stop();
    hub::shutdown();
    recorder::shutdown();
}

/// Starts the update service, the automatic check when enabled, the coding-agent server when its settings are on, and the
/// What's New window on request.
fn start_updates(cfg: &NotchSettings, whats_new: bool) {
    agents::apply_settings(cfg);
    match updates::init() {
        Ok(service) if cfg.auto_check_updates => {
            service.check(cfg.include_prerelease_updates);
        }
        Ok(_) => log::info("UPDATE", "automatic check disabled"),
        Err(e) => log::error("UPDATE", &e),
    }
    if whats_new && let Err(e) = changelog_window::open() {
        log::error("CLI", &format!("what's new window: {e}"));
    }
}

struct SnapshotArgs {
    path: PathBuf,
    scale: f64,
    style: Option<String>,
    notch_style: Option<String>,
    view: Option<vnotch_core::platform::shell_state::NotchView>,
    sample: Option<Sample>,
    timer: Option<String>,
    audio_menu: Option<String>,
    collapsed: bool,
    pill: Option<widgets::pill_width::PillContent>,
}

fn flag_value<'a>(args: &'a [String], flag: &str) -> Option<&'a String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
}

fn snapshot_scale(args: &[String]) -> f64 {
    flag_value(args, "--scale")
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|s| (0.5..=4.0).contains(s))
        .unwrap_or(2.0)
}

fn parse_snapshot_args(args: &[String]) -> Option<SnapshotArgs> {
    Some(SnapshotArgs {
        path: PathBuf::from(args.first()?),
        scale: snapshot_scale(args),
        style: flag_value(args, "--style").cloned(),
        notch_style: flag_value(args, "--style-notch").cloned(),
        view: flag_value(args, "--view").and_then(|v| widgets::view_for_key(v)),
        sample: flag_value(args, "--sample").and_then(|s| Sample::parse(s)),
        timer: flag_value(args, "--timer").cloned(),
        audio_menu: flag_value(args, "--audio-menu").cloned(),
        collapsed: args.iter().any(|a| a == "--collapsed") || flag_value(args, "--pill").is_some(),
        pill: flag_value(args, "--pill").and_then(|k| widgets::pill_width::PillContent::parse(k)),
    })
}

/// The scene and target size of the offscreen snapshot of `shell` at `scale`: the banner or page outline,
/// or the collapsed notch with `collapsed`.
fn snapshot_frame(
    m: &runtime::Metrics,
    shell: &widgets::Shell,
    scale: f64,
    collapsed: bool,
) -> (gfx::Scene, (u32, u32)) {
    let (width, height, radius, content_alpha) = snapshot_outline(m, shell, collapsed);
    let mut scene = gfx::Scene {
        width: (width * scale) as f32,
        height: (height * scale) as f32,
        radius: (radius * scale) as f32,
        content_alpha,
        notch_alpha: 1.0,
        offset: (0.0, 0.0),
        scale: scale as f32,
        time: draw::LocalTime::now(),
        glass: m.glass,
        skin_mix: if m.glass.is_some() { 1.0 } else { 0.0 },
        top: (m.top_offset_dip() * scale) as f32,
        round_top: m.island,
        ears: m.ears(),
        pill: gfx::PillMotion {
            ripple: shell.pill_ripple(0.0),
            ..gfx::PillMotion::default()
        },
    };
    let look = if collapsed {
        shell.pill_look()
    } else {
        widgets::pill_look::PillLook::Notch
    };
    look.apply(&mut scene);
    let size = if look == widgets::pill_look::PillLook::Garland {
        widgets::pill_garland::snapshot_size(&scene)
    } else {
        scene_size(&scene)
    };
    (scene, size)
}

/// The outline of the snapshot of `shell`: the collapsed pill's width, or the banner or page outline.
fn snapshot_outline(
    m: &runtime::Metrics,
    shell: &widgets::Shell,
    collapsed: bool,
) -> (f64, f64, f64, f32) {
    if collapsed {
        (shell.pill_target_width(), m.height, m.radius, 0.0)
    } else {
        let (w, h, r) = shell.snapshot_outline(m.expanded_radius, m.island);
        (w, h, r, 1.0)
    }
}

/// The canvas of a snapshot of `scene`: its body with the flares, and a margin.
fn scene_size(scene: &gfx::Scene) -> (u32, u32) {
    let ears = if scene.ears {
        2.0 * gfx::EAR_WIDTH_DIP * scene.scale
    } else {
        0.0
    };
    (
        (scene.width + ears).ceil() as u32 + 16,
        (scene.height + scene.top).ceil() as u32 + 16,
    )
}

/// `--snapshot <png> [--scale <n>] [--style <analog|digital|wordclock>] [--style-notch <liquidglass|default>]
/// [--view <key>] [--collapsed] [--sample <ai|quota>] [--timer <running|edit|complete>]
/// [--audio-menu <output|input>]`: renders the notch offscreen to a PNG and exits, to check the UI without
/// capturing the desktop. The glass skin is drawn over whatever is on the primary monitor's top edge.
/// `--sample` draws labeled sample data (see `debug_samples`); the app never does.
/// Failures are written next to the PNG as `.err`.
fn snapshot_main(args: &[String]) -> ExitCode {
    let Some(opts) = parse_snapshot_args(args) else {
        return ExitCode::from(2);
    };
    settings_ui::live::init();
    let mut cfg = (*settings_ui::live::current()).clone();
    if let Some(style) = &opts.notch_style {
        cfg.notch_style.clone_from(style);
    }
    i18n::init(&cfg.language);
    if let Some(pill) = opts.pill {
        debug_samples::set_pill_sample(pill);
    }
    let m = metrics_from(&cfg, opts.scale);
    let style = opts.style.as_deref().unwrap_or(&cfg.clock_page_style);
    let shell = shell(&cfg, style);
    if let Some(view) = opts.view {
        shell.set_view(view);
    }
    shell.prepare_snapshot(opts.timer.as_deref(), opts.audio_menu.as_deref());
    if let Some(sample) = opts.sample {
        shell.debug_show_sample(sample, m.geometry());
    }
    let (scene, size) = snapshot_frame(&m, &shell, opts.scale, opts.collapsed);
    match snapshot::write_png(&scene, &shell, size, &opts.path) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            let _ = std::fs::write(opts.path.with_extension("err"), e);
            ExitCode::from(1)
        }
    }
}

/// `--snapshot-window notch`: `--expanded`, `--view <key>`, and `--pill <kind>` to force a folded-pill content kind with
/// fixed sample data.
fn notch_snapshot(args: &[String], path: &std::path::Path, scale: f32) -> Result<(), String> {
    if let Some(pill) =
        flag_value(args, "--pill").and_then(|k| widgets::pill_width::PillContent::parse(k))
    {
        debug_samples::set_pill_sample(pill);
    }
    notch_ui::write_snapshot(
        path,
        scale,
        args.iter().any(|a| a == "--expanded"),
        flag_value(args, "--view").and_then(|v| widgets::view_for_key(v)),
    )
}

/// `--snapshot-window <window> <png> [--scale <n>] [--page <key>] [--text <text>]`: renders a
/// window offscreen to a PNG and exits. `setup`, `changelog` and `capture` are the top-level windows (`--page`
/// picks the setup page); `translation` is a hub window (`--text` fills the input). Failures are
/// written next to the PNG as `.err`.
fn snapshot_window_main(args: &[String]) -> ExitCode {
    let (Some(kind), Some(path)) = (args.first(), args.get(1)) else {
        return ExitCode::from(2);
    };
    let path = PathBuf::from(path);
    let scale = snapshot_scale(args) as f32;
    let result = match kind.as_str() {
        "setup" => setup_wizard::write_snapshot(
            &path,
            scale,
            flag_value(args, "--page").map(String::as_str),
        ),
        "changelog" => changelog_window::write_snapshot(&path, scale, args.iter().any(|a| a == "--fixture")),
        "capture" => capture::write_overlay_snapshot(&path, scale, args.iter().any(|a| a == "--fixture")),
        "spotlight" => spotlight_ui::write_snapshot(&path, scale),
        "notch" => notch_snapshot(args, &path, scale),
        key => match hub::Window::from_key(key) {
            Some(window) => hub_snapshot(window, &path, scale, flag_value(args, "--text")),
            None => Err(format!("unknown window '{key}'")),
        },
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            let _ = std::fs::write(path.with_extension("err"), e);
            ExitCode::from(1)
        }
    }
}

fn hub_snapshot(
    window: hub::Window,
    path: &std::path::Path,
    scale: f32,
    text: Option<&String>,
) -> Result<(), String> {
    settings_ui::live::init();
    let cfg = settings_ui::live::current();
    i18n::init(&cfg.language);
    match window {
        hub::Window::Translation => {
            translation::write_snapshot(&cfg, path, scale, text.map(String::as_str))
        }
    }
}

fn is_window_snapshot(key: &str) -> bool {
    matches!(key, "setup" | "changelog" | "capture" | "spotlight" | "notch") || hub::Window::from_key(key).is_some()
}

fn main() -> ExitCode {
    // SAFETY: called once at startup before any window exists.
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--agent-hook") {
        return agents::run_hook(&args[i + 1..]);
    }
    if let Some(i) = args
        .iter()
        .position(|a| a == vnotch_core::ai_usage::STATUSLINE_FLAG)
    {
        return claude_statusline::run(&args[i + 1..]);
    }
    if let Some(i) = args.iter().position(|a| a == "--snapshot") {
        return snapshot_main(&args[i + 1..]);
    }
    if let Some(i) = args.iter().position(|a| a == "--snapshot-window") {
        let rest = &args[i + 1..];
        if rest.first().is_some_and(|key| is_window_snapshot(key)) {
            return snapshot_window_main(rest);
        }
        settings_ui::live::init();
        return settings_ui::snapshot_run(rest);
    }
    run(&args[1..])
}
