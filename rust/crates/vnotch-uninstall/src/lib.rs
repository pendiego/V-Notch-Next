//! The V-Notch uninstaller, run in-process by `vnotch.exe --uninstall`: Slint confirmation window, the
//! uninstall steps and the detached worker that removes the install folder once the app has exited.

#![deny(unsafe_code)]

mod ui;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread;
use std::time::Duration;

use serde_json::Value;
use vnotch_core::VnCoreError;
use vnotch_core::security::paths::{
    SafeDeleteMode, is_reparse_point_attr, paths_overlap, safe_delete_path,
};
use vnotch_core::setup::claude_cleanup::remove_claude_usage_bridge;
use vnotch_core::setup::cleanup::{
    plan_install_cleanup, remove_installed_app_files, remove_runtime_logs,
    remove_temp_installer_artifacts,
};
use vnotch_core::setup::cli::is_silent_arg;
use vnotch_core::setup::paths::{requires_admin_for_install_path, validate_directory};
use vnotch_core::setup::{
    APP_NAME, CLEANUP_RETRY_ATTEMPTS, CLEANUP_RETRY_DELAY_MS, CLEANUP_WORKER_WAIT_PARENT_MS,
    PROCESS_EXIT_TIMEOUT_MS,
};
use vnotch_rust::sys::cli_instance::current_exe_and_dir;
use vnotch_rust::sys::fs::Win32ReparseInspector;
use vnotch_rust::sys::setup_fs::{
    KnownSetupFolders, Win32AtomicVerifyDeleter, is_network_drive, is_running_as_administrator,
    query_known_setup_folders,
};
use vnotch_rust::sys::setup_reg::{remove_startup_registration, remove_uninstall_registration};
use vnotch_rust::sys::setup_shell::{
    remove_shortcuts, spawn_cleanup_worker, spawn_self_delete_cmd, stop_running_vnotch_instances,
    wait_for_process_exit,
};
use vnotch_rust::sys::uninstall_ui::get_user_default_ui_language_code;

/// Steps the progress view reports, in run order (see `run_flow`).
const STEP_COUNT: u8 = 6;
const DELETE_ATTEMPTS: usize = 5;
const DELETE_RETRY_DELAY_MS: u64 = 250;
const FILTERED_LOCALES_JSON: &str =
    include_str!(concat!(env!("OUT_DIR"), "/uninstall_locales.json"));

struct LocCatalog {
    active: BTreeMap<String, String>,
    fallback: BTreeMap<String, String>,
}

impl LocCatalog {
    fn load(lang: &str) -> Self {
        let all: BTreeMap<String, BTreeMap<String, String>> =
            serde_json::from_str(FILTERED_LOCALES_JSON).unwrap_or_default();
        let fallback = all.get("en").cloned().unwrap_or_default();
        let lower = lang.to_ascii_lowercase();
        let base = lower.split('-').next().unwrap_or("en");
        let active = all
            .get(&lower)
            .or_else(|| all.get(base))
            .cloned()
            .unwrap_or_else(|| fallback.clone());
        Self { active, fallback }
    }

    fn get<'a>(&'a self, key: &'a str) -> &'a str {
        self.active
            .get(key)
            .or_else(|| self.fallback.get(key))
            .map_or(key, String::as_str)
    }

    fn format(&self, key: &str, arg0: &str) -> String {
        self.get(key).replace("{0}", arg0)
    }
}

/// First argument of the detached worker that deletes the install folder after the uninstaller exits.
pub const CLEANUP_WORKER_FLAG: &str = "--cleanup-worker";

/// Runs the uninstaller for `args` (without the program name): the cleanup worker when `args` start with
/// [`CLEANUP_WORKER_FLAG`], otherwise the confirmation window, or the silent flow with a quiet flag.
///
/// Meant to be called from the installed `vnotch.exe` itself, before any shell startup.
#[must_use]
pub fn run(args: &[String]) -> ExitCode {
    if args.first().map(String::as_str) == Some(CLEANUP_WORKER_FLAG) {
        return match parse_cleanup_worker_args(args) {
            Some((pid, dir)) => run_cleanup_worker(pid, &dir),
            None => ExitCode::from(2),
        };
    }
    run_interactive_or_silent(args)
}

fn parse_cleanup_worker_args(args: &[String]) -> Option<(u32, String)> {
    if args.first().map(String::as_str) != Some(CLEANUP_WORKER_FLAG) {
        return None;
    }
    let mut pid: Option<u32> = None;
    let mut dir: Option<String> = None;
    let mut idx = 1usize;
    while idx + 1 < args.len() {
        match args[idx].as_str() {
            "--pid" => pid = args[idx + 1].parse::<u32>().ok(),
            "--dir" => dir = Some(args[idx + 1].clone()),
            _ => {}
        }
        idx += 2;
    }
    Some((pid?, dir?))
}

fn should_run_worker_cleanup(wait_result: &Result<bool, VnCoreError>) -> bool {
    matches!(wait_result, Ok(true))
}

fn cleanup_installed_files_with_retries(install_dir: &str) -> bool {
    for _ in 0..CLEANUP_RETRY_ATTEMPTS {
        let res = remove_installed_app_files(
            Path::new(install_dir),
            &Win32ReparseInspector,
            &is_network_drive,
            &Win32AtomicVerifyDeleter,
        );
        if res.is_ok() {
            return true;
        }
        thread::sleep(Duration::from_millis(CLEANUP_RETRY_DELAY_MS));
    }
    false
}

/// True only when `exe` is the temp copy the uninstaller schedules: `<temp>/V-Notch/uninst-<parent_pid>.exe`, with
/// neither the file nor its folder a reparse point. A normal install must never act as the worker.
fn is_scheduled_worker(exe: &Path, temp_dir: &str, parent_pid: u32) -> bool {
    let expected = Path::new(temp_dir)
        .join(APP_NAME)
        .join(format!("uninst-{parent_pid}.exe"));
    let Some(folder) = exe.parent() else {
        return false;
    };
    for path in [folder, exe] {
        match vnotch_core::seam::FileReparseInspector::inspect_entry(&Win32ReparseInspector, path) {
            Ok(Some(meta)) if !is_reparse_point_attr(meta.attributes) => {}
            _ => return false,
        }
    }
    match (fs::canonicalize(exe), fs::canonicalize(&expected)) {
        (Ok(actual), Ok(wanted)) => actual == wanted,
        _ => false,
    }
}

fn run_cleanup_worker(parent_pid: u32, install_dir: &str) -> ExitCode {
    let Ok((worker_exe, worker_dir)) = current_exe_and_dir() else {
        return ExitCode::from(2);
    };
    if !is_scheduled_worker(
        &worker_exe,
        &query_known_setup_folders().temp_dir,
        parent_pid,
    ) {
        // Not the scheduled temp copy: touch nothing, delete nothing, not even this exe.
        return ExitCode::from(2);
    }
    let wait_res = wait_for_process_exit(parent_pid, CLEANUP_WORKER_WAIT_PARENT_MS);
    let cleaned =
        should_run_worker_cleanup(&wait_res) && cleanup_installed_files_with_retries(install_dir);
    let _ = spawn_self_delete_cmd(&worker_exe, &worker_dir);
    if cleaned {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn run_interactive_or_silent(args: &[String]) -> ExitCode {
    let silent = args.iter().any(|a| is_silent_arg(a));
    let folders = query_known_setup_folders();
    let loc = LocCatalog::load(&resolve_saved_language(&folders));
    if silent {
        return ExitCode::from(run_flow(&folders, &loc, &|_, _| {}).code);
    }
    ui::run_interactive(loc, folders)
}

/// How a run ended: its exit code, and the message the interactive window shows, if any.
struct Outcome {
    code: u8,
    dialog: Option<Dialog>,
}

impl Outcome {
    fn quiet(code: u8) -> Self {
        Self { code, dialog: None }
    }

    fn shown(code: u8, dialog: Dialog) -> Self {
        Self {
            code,
            dialog: Some(dialog),
        }
    }
}

/// A message for the interactive window: its title and body, as a success or a warning.
#[derive(Clone)]
struct Dialog {
    success: bool,
    title: String,
    body: String,
}

/// The uninstall after the user confirmed: the gates, stopping the app, then removing everything.
fn run_flow(
    folders: &KnownSetupFolders,
    loc: &LocCatalog,
    progress: &dyn Fn(u8, String),
) -> Outcome {
    let Ok((current_exe, exe_dir)) = current_exe_and_dir() else {
        return Outcome::quiet(2);
    };
    let exe_dir_str = exe_dir.to_string_lossy().into_owned();
    let Ok(install_dir) =
        validate_directory(&exe_dir_str, &Win32ReparseInspector, &is_network_drive)
    else {
        return Outcome::quiet(1);
    };
    if let Some(outcome) = check_elevation_gate(&install_dir, folders, loc) {
        return outcome;
    }
    if let Some(outcome) = preflight_and_stop(&install_dir, loc, progress) {
        return outcome;
    }
    let mut errors = Vec::new();
    run_best_effort_cleanup(&install_dir, folders, loc, progress, &mut errors);
    report(progress, 5, loc, "uninstall.action.removeInstallFolder");
    record_err(
        &mut errors,
        loc.get("uninstall.action.removeInstallFolder"),
        schedule_worker_cleanup(&current_exe, &install_dir, folders),
    );
    if errors.is_empty() {
        Outcome::shown(0, success_dialog(loc))
    } else {
        Outcome::shown(2, warning_dialog(loc, &errors))
    }
}

fn check_elevation_gate(
    install_dir: &str,
    folders: &KnownSetupFolders,
    loc: &LocCatalog,
) -> Option<Outcome> {
    let protected = [
        folders.windows.as_str(),
        folders.program_files.as_str(),
        folders.program_files_x86.as_str(),
        folders.program_data.as_str(),
    ];
    if requires_admin_for_install_path(install_dir, &protected) && !is_running_as_administrator() {
        return Some(Outcome::shown(
            1,
            Dialog {
                success: false,
                title: loc.get("uninstall.title").to_owned(),
                body: loc.get("setup.uninstall.adminRequired").to_owned(),
            },
        ));
    }
    None
}

fn preflight_and_stop(
    install_dir: &str,
    loc: &LocCatalog,
    progress: &dyn Fn(u8, String),
) -> Option<Outcome> {
    report(progress, 0, loc, "uninstall.action.stopApp");
    let mut errors = Vec::new();
    record_err(
        &mut errors,
        loc.get("uninstall.action.removeInstallFolder"),
        plan_install_cleanup(
            Path::new(install_dir),
            None,
            &Win32ReparseInspector,
            &is_network_drive,
        )
        .map(|_| ()),
    );
    if errors.is_empty() {
        record_err(
            &mut errors,
            loc.get("uninstall.action.stopApp"),
            stop_running_vnotch_instances(PROCESS_EXIT_TIMEOUT_MS),
        );
    }
    if errors.is_empty() {
        return None;
    }
    Some(Outcome::shown(2, warning_dialog(loc, &errors)))
}

fn run_best_effort_cleanup(
    install_dir: &str,
    folders: &KnownSetupFolders,
    loc: &LocCatalog,
    progress: &dyn Fn(u8, String),
    errors: &mut Vec<String>,
) {
    report(progress, 1, loc, "uninstall.action.removeStartup");
    record_err(
        errors,
        loc.get("uninstall.action.removeStartup"),
        remove_startup_registration(),
    );
    remove_uninstall_registration();
    report(progress, 2, loc, "uninstall.action.removeShortcuts");
    record_err(
        errors,
        loc.get("uninstall.action.removeShortcuts"),
        remove_shortcuts(),
    );
    report(progress, 3, loc, "aiUsage.remove");
    remove_claude_bridge_best_effort(folders, loc, errors);
    report(progress, 4, loc, "uninstall.action.removeData");
    record_err(
        errors,
        loc.get("uninstall.action.removeData"),
        remove_app_data_and_temp(install_dir, folders),
    );
}

fn remove_claude_bridge_best_effort(
    folders: &KnownSetupFolders,
    loc: &LocCatalog,
    errors: &mut Vec<String>,
) {
    let claude_dir = std::env::var_os("CLAUDE_CONFIG_DIR").map_or_else(
        || Path::new(&folders.user_profile).join(".claude"),
        PathBuf::from,
    );
    let claude_allowed_unc = [
        folders.local_app_data.clone(),
        folders.roaming_app_data.clone(),
        folders.user_profile.clone(),
        claude_dir.to_string_lossy().into_owned(),
    ];
    record_err(
        errors,
        loc.get("aiUsage.remove"),
        remove_claude_usage_bridge(
            &Path::new(&folders.local_app_data)
                .join(APP_NAME)
                .join("ai-usage"),
            &claude_dir.join("settings.json"),
            &claude_allowed_unc,
            &Win32ReparseInspector,
        )
        .map(|_| ()),
    );
}

fn remove_app_data_and_temp(
    install_dir: &str,
    folders: &KnownSetupFolders,
) -> Result<(), VnCoreError> {
    let allowed_unc = [
        folders.roaming_app_data.clone(),
        folders.local_app_data.clone(),
        Path::new(&folders.local_app_data)
            .join("VNotch")
            .to_string_lossy()
            .into_owned(),
    ];
    for dir in [
        Path::new(&folders.roaming_app_data).join(APP_NAME),
        Path::new(&folders.local_app_data).join(APP_NAME),
        Path::new(&folders.local_app_data).join("VNotch"),
    ] {
        if !paths_overlap(&dir.to_string_lossy(), install_dir) {
            retry_delete_dir(&dir, &allowed_unc)?;
        }
    }
    remove_runtime_logs(
        Path::new(install_dir),
        &Win32ReparseInspector,
        &is_network_drive,
    )?;
    remove_temp_installer_artifacts(Path::new(&folders.temp_dir), &Win32ReparseInspector)
}

fn retry_delete_dir(dir: &Path, allowed_unc: &[String]) -> Result<(), VnCoreError> {
    if !dir.exists() {
        return Ok(());
    }
    for attempt in 1..=DELETE_ATTEMPTS {
        match safe_delete_path(
            dir,
            SafeDeleteMode::Directory,
            allowed_unc,
            &Win32ReparseInspector,
        ) {
            Ok(()) => return Ok(()),
            Err(err) if attempt < DELETE_ATTEMPTS => {
                let _ = err;
                thread::sleep(Duration::from_millis(
                    DELETE_RETRY_DELAY_MS * u64::try_from(attempt).unwrap_or(1),
                ));
            }
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

fn schedule_worker_cleanup(
    current_exe: &Path,
    install_dir: &str,
    folders: &KnownSetupFolders,
) -> Result<(), VnCoreError> {
    let _ = remove_runtime_logs(
        Path::new(install_dir),
        &Win32ReparseInspector,
        &is_network_drive,
    );
    let temp_root = Path::new(&folders.temp_dir).join(APP_NAME);
    fs::create_dir_all(&temp_root).map_err(|e| VnCoreError::Failure(e.to_string()))?;
    if let Ok(Some(meta)) =
        vnotch_core::seam::FileReparseInspector::inspect_entry(&Win32ReparseInspector, &temp_root)
        && is_reparse_point_attr(meta.attributes)
    {
        return Err(VnCoreError::Failure(
            "Temp directory cannot be a reparse point.".to_owned(),
        ));
    }
    let pid = std::process::id();
    let worker_exe = temp_root.join(format!("uninst-{pid}.exe"));
    fs::copy(current_exe, &worker_exe).map_err(|e| VnCoreError::Failure(e.to_string()))?;
    spawn_cleanup_worker(&worker_exe, pid, install_dir)
}

fn resolve_saved_language(folders: &KnownSetupFolders) -> String {
    let settings_path = Path::new(&folders.roaming_app_data)
        .join(APP_NAME)
        .join("settings.json");
    if let Ok(raw) = fs::read_to_string(settings_path)
        && let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&raw)
        && let Some(Value::String(lang)) = map.get("Language")
        && !lang.trim().is_empty()
    {
        return lang.clone();
    }
    get_user_default_ui_language_code()
}

fn success_dialog(loc: &LocCatalog) -> Dialog {
    Dialog {
        success: true,
        title: loc.get("uninstall.successTitle").to_owned(),
        body: loc.get("uninstall.successMessage").to_owned(),
    }
}

fn warning_dialog(loc: &LocCatalog, errors: &[String]) -> Dialog {
    Dialog {
        success: false,
        title: loc.get("uninstall.warningTitle").to_owned(),
        body: loc.format("uninstall.warningMessage", &errors.join("\n  - ")),
    }
}

/// Tells the window which step starts next, named by the locale key `key`.
fn report(progress: &dyn Fn(u8, String), step: u8, loc: &LocCatalog, key: &str) {
    progress(step, loc.get(key).to_owned());
}

fn record_err(errors: &mut Vec<String>, action: &str, res: Result<(), VnCoreError>) {
    if let Err(err) = res {
        errors.push(format!("{action}: {err}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filtered_locales_contain_all_17_languages_with_only_uninstaller_keys() {
        let all: BTreeMap<String, BTreeMap<String, String>> =
            serde_json::from_str(FILTERED_LOCALES_JSON).unwrap();
        assert_eq!(all.len(), 17);
        let en = all.get("en").unwrap();
        assert!(en.contains_key("uninstall.confirmMessage"));
        assert!(en.contains_key("setup.uninstall.adminRequired"));
        assert!(en.contains_key("aiUsage.remove"));
        assert!(!en.contains_key("settings.title"));
    }

    #[test]
    fn worker_arg_parser_extracts_pid_and_dir() {
        let args = vec![
            "--cleanup-worker".to_owned(),
            "--pid".to_owned(),
            "4242".to_owned(),
            "--dir".to_owned(),
            r"C:\Apps\V-Notch".to_owned(),
        ];
        assert_eq!(
            parse_cleanup_worker_args(&args),
            Some((4242, r"C:\Apps\V-Notch".to_owned()))
        );
        assert_eq!(parse_cleanup_worker_args(&["/S".to_owned()]), None);
    }

    #[test]
    fn worker_skips_cleanup_when_parent_wait_times_out_or_errors() {
        assert!(should_run_worker_cleanup(&Ok(true)));
        assert!(!should_run_worker_cleanup(&Ok(false)));
        assert!(!should_run_worker_cleanup(&Err(VnCoreError::Failure(
            "access denied".to_owned(),
        ))));
    }
}

#[cfg(all(test, windows))]
mod worker_guard_tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("vn-wguard-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn only_the_scheduled_temp_copy_is_a_worker() {
        let temp = scratch("ok");
        let folder = temp.join(APP_NAME);
        fs::create_dir_all(&folder).unwrap();
        let temp_str = temp.to_string_lossy().into_owned();
        let scheduled = folder.join("uninst-4242.exe");
        fs::write(&scheduled, b"x").unwrap();
        assert!(is_scheduled_worker(&scheduled, &temp_str, 4242));
        // Right folder, wrong parent pid.
        assert!(!is_scheduled_worker(&scheduled, &temp_str, 4243));
        // A normal-named copy, even inside the temp folder.
        let normal = folder.join("V-Notch.exe");
        fs::write(&normal, b"x").unwrap();
        assert!(!is_scheduled_worker(&normal, &temp_str, 4242));
        // The scheduled name outside the temp folder.
        let outside = temp.join("uninst-4242.exe");
        fs::write(&outside, b"x").unwrap();
        assert!(!is_scheduled_worker(&outside, &temp_str, 4242));
        let _ = fs::remove_dir_all(&temp);
    }

    #[test]
    fn a_junctioned_temp_folder_is_not_trusted() {
        let temp = scratch("junction");
        let real = temp.join("real");
        fs::create_dir_all(&real).unwrap();
        let exe = real.join("uninst-7.exe");
        fs::write(&exe, b"x").unwrap();
        let link = temp.join(APP_NAME);
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&real)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        assert!(made, "mklink /J failed");
        let via_link = link.join("uninst-7.exe");
        assert!(!is_scheduled_worker(&via_link, &temp.to_string_lossy(), 7));
        let _ = std::process::Command::new("cmd")
            .args(["/C", "rmdir"])
            .arg(&link)
            .output();
        let _ = fs::remove_dir_all(&temp);
    }
}
