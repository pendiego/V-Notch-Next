//! First-run setup wizard (`--setup`) and the unattended update (`--update`): a port of the C#
//! `SetupWindow`, drawn on Slint and installing through the core engine.

mod chrome;
mod install;
mod location;
mod markdown;
mod model;
#[cfg(windows)]
mod origin;

/// Linux: the download-origin dialog is Windows-only, so no installer origin is questioned.
#[cfg(not(windows))]
mod origin {
    use std::process::ExitCode;

    pub(super) fn check(_installer_path: Option<&str>) -> Option<ExitCode> {
        None
    }
}
mod session;
mod system;
mod terms;
mod wizard;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc;

use vnotch_core::setup::APP_EXE_NAME;
use vnotch_core::setup::cli::{CliMode, CliParsedArgs};
use vnotch_core::setup::uninstall::SetupWizardMode;

use crate::i18n;
use crate::log;
use crate::settings_ui::live;
use crate::slint_ui::generated::SetupWindow;
use crate::slint_ui::{offscreen, runtime};

use wizard::{FINISH, LANGUAGE, LOCATION, Plan, STARTUP, TERMS, WELCOME, Wizard};

/// Page shown by `--snapshot-window setup` when none is named.
const DEFAULT_PAGE: &str = "welcome";
/// The wizard window's size in DIPs, as `setup.slint` fixes it.
const WINDOW_SIZE: (f32, f32) = (560.0, 400.0);

/// Runs the wizard until it closes, or exits early when the user chooses the official download.
pub fn run(parsed: &CliParsedArgs) -> ExitCode {
    let language = interface_language();
    if let Some(exit) = origin::check(parsed.installer_path.as_deref()) {
        return exit;
    }
    let source = source_dir(parsed);
    let plan = plan_for(parsed.mode == CliMode::AutoUpdate, &source);
    log::info(
        "SETUP",
        &format!("open: mode={:?} dir={}", plan.mode, plan.install_dir),
    );
    if let Err(e) = runtime::start() {
        log::error("SETUP", &format!("window could not open: {e}"));
        return ExitCode::FAILURE;
    }
    let (tx, rx) = mpsc::channel::<bool>();
    runtime::post(move || session::open(plan, source, language, tx));
    let succeeded = rx.recv().unwrap_or(false);
    log::info("SETUP", &format!("closed: succeeded={succeeded}"));
    if succeeded {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Renders the wizard page `page` offscreen to `path`.
///
/// # Errors
/// Returns a message when the page name is unknown or the window cannot be rendered or written.
pub fn write_snapshot(
    path: &Path,
    scale: f32,
    page: Option<&str>,
) -> std::result::Result<(), String> {
    let step = page_index(page.unwrap_or(DEFAULT_PAGE))?;
    let language = interface_language();
    let plan = Plan {
        install_dir: system::default_install_dir(),
        mode: SetupWizardMode::Fresh,
    };
    let wizard = Wizard::new(plan, PathBuf::new(), language);
    wizard.current.set(step);
    let window = offscreen::install()?;
    let view = SetupWindow::new().map_err(|e| format!("slint window: {e}"))?;
    session::apply(&view, &model::scene(&wizard), None);
    offscreen::render_png(&window, &view, WINDOW_SIZE, scale, path)
}

/// Loads the settings and activates their language; returns the language in effect.
fn interface_language() -> String {
    let how = live::init();
    log::info("SETUP", &how);
    i18n::init(&live::current().language)
}

/// The step of a page key, as `--snapshot-window setup --page` names them.
fn page_index(key: &str) -> std::result::Result<usize, String> {
    match key {
        "language" => Ok(LANGUAGE),
        "welcome" => Ok(WELCOME),
        "terms" => Ok(TERMS),
        "about" => Ok(wizard::ABOUT),
        "directory" => Ok(LOCATION),
        "startup" => Ok(STARTUP),
        "install" => Ok(wizard::INSTALL),
        "finish" => Ok(FINISH),
        other => Err(format!("unknown setup page '{other}'")),
    }
}

/// The payload directory: `--setup-source` when given, otherwise the folder of this executable.
fn source_dir(parsed: &CliParsedArgs) -> PathBuf {
    match parsed.setup_source.as_deref() {
        Some(source) => PathBuf::from(source),
        None => std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(Path::to_path_buf))
            .unwrap_or_default(),
    }
}

/// The install directory and mode. An unattended update uses the existing installation only when
/// it is valid; otherwise the wizard runs as a normal setup.
fn plan_for(auto_update: bool, source: &Path) -> Plan {
    let default = system::default_install_dir();
    let unattended = auto_update
        .then(|| system::auto_update_dir(&default, source))
        .flatten();
    let is_auto = unattended.is_some();
    let install_dir = unattended.unwrap_or(default);
    let is_upgrade = Path::new(&install_dir).join(APP_EXE_NAME).is_file();
    let mode = if is_auto {
        SetupWizardMode::AutoUpdate
    } else if is_upgrade {
        SetupWizardMode::Upgrade
    } else {
        SetupWizardMode::Fresh
    };
    Plan { install_dir, mode }
}
