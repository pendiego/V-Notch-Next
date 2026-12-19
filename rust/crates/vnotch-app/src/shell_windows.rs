//! The Windows shell: single-instance startup, the Slint notch, hub windows and every CLI mode.

use super::*;

use std::path::PathBuf;
use std::process::ExitCode;

use vnotch_core::settings::model::NotchSettings;

/// How often a `--restart` launch retries the single-instance check while the old shell exits.
const RESTART_ATTEMPTS: u32 = 50;
const RESTART_RETRY_DELAY: std::time::Duration = std::time::Duration::from_millis(200);

use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};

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
        cli::Launch::Uninstall => vnotch_uninstall::run(args),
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

#[allow(
    clippy::too_many_lines,
    reason = "startup sequence, one line per service"
)]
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
    hub::install(&cfg);
    run_slint_shell(options, args, &cfg)
}

/// The shell on the Slint notch: the Slint runtime is required, the notch opens on its thread, and the main thread keeps
/// the message loop for the settings host until the notch quits it.
fn run_slint_shell(options: &cli::ShellLaunch, args: &[String], cfg: &NotchSettings) -> ExitCode {
    log::info("NOTCH", "slint notch");
    if let Err(e) = slint_ui::runtime::start() {
        return fail_startup(&format!("slint runtime unavailable: {e}"));
    }
    if let Err(e) = notch_ui::start(args) {
        return fail_startup(&e);
    }
    start_updates(cfg, options.whats_new);
    crate::localsend::hub::keep_alive();
    if let Err(e) = settings_ui::register_host() {
        log::error("SETTINGS", &e);
    }
    notch::run_message_loop();
    shutdown_services();
    log::info("SYSTEM", "shutdown");
    log::shutdown();
    ExitCode::SUCCESS
}

/// Stops the services that outlive the message loop: the hub.
fn shutdown_services() {
    slint_ui::runtime::stop();
    hub::shutdown();
}

/// Starts the update service, the automatic check when enabled, the coding-agent server when its settings are on, and the
/// What's New window on request.
fn start_updates(cfg: &NotchSettings, whats_new: bool) {
    agents::apply_settings(cfg);
    match updates::init() {
        Ok(service)
            if cfg.auto_check_updates
                && !cfg.enable_local_only_mode
                && !(cfg.pause_refresh_on_battery_saver
                    && crate::power::battery_now().is_battery_saver) =>
        {
            service.check(cfg.include_prerelease_updates);
        }
        Ok(_) => log::info("UPDATE", "automatic check disabled or blocked by local-only mode"),
        Err(e) => log::error("UPDATE", &e),
    }
    if whats_new && let Err(e) = changelog_window::open() {
        log::error("CLI", &format!("what's new window: {e}"));
    }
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
        flag_value(args, "--view").and_then(|v| widgets::notch_chrome::view_for_key(v)),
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
            flag_value(args, "--fixture").map(String::as_str),
        ),
        "changelog" => {
            changelog_window::write_snapshot(&path, scale, args.iter().any(|a| a == "--fixture"))
        }
        "capture" => {
            capture::write_overlay_snapshot(&path, scale, args.iter().any(|a| a == "--fixture"))
        }
        "spotlight" => spotlight_ui::write_snapshot(
            &path,
            scale,
            flag_value(args, "--query").map(String::as_str),
        ),
        "tray" => {
            let state = tray::MenuState {
                visible: !args.iter().any(|a| a == "--hidden"),
                invisible: args.iter().any(|a| a == "--invisible"),
            };
            tray_menu::write_snapshot(&path, scale, state)
        }
        "dialog" => {
            let buttons = if flag_value(args, "--fixture").map(String::as_str) == Some("yesno") {
                message_dialog::Buttons::YesNo
            } else {
                message_dialog::Buttons::Ok
            };
            message_dialog::write_snapshot(&path, scale, buttons)
        }
        "notch" => notch_snapshot(args, &path, scale),
        key => match hub::Window::from_key(key) {
            Some(window) => hub_snapshot(window, &path, scale, args),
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
    args: &[String],
) -> Result<(), String> {
    settings_ui::live::init();
    let cfg = settings_ui::live::current();
    i18n::init(&cfg.language);
    let text = flag_value(args, "--text").map(String::as_str);
    let fixture = flag_value(args, "--fixture").map(String::as_str);
    match window {
        hub::Window::Translation => translation::write_snapshot(&cfg, path, scale, (text, fixture)),
    }
}

fn is_window_snapshot(key: &str) -> bool {
    matches!(
        key,
        "setup" | "changelog" | "capture" | "spotlight" | "notch" | "tray" | "dialog"
    ) || hub::Window::from_key(key).is_some()
}

pub(crate) fn main() -> ExitCode {
    // SAFETY: called once at startup before any window exists.
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let args: Vec<String> = std::env::args().collect();
    // The detached cleanup worker is a temp copy of this exe: it must never reach single-instance or shell startup.
    if args.get(1).map(String::as_str) == Some(vnotch_uninstall::CLEANUP_WORKER_FLAG) {
        return vnotch_uninstall::run(&args[1..]);
    }
    if let Some(i) = args.iter().position(|a| a == "--agent-hook") {
        return agents::run_hook(&args[i + 1..]);
    }
    if let Some(i) = args
        .iter()
        .position(|a| a == vnotch_core::ai_usage::STATUSLINE_FLAG)
    {
        return claude_statusline::run(&args[i + 1..]);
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
