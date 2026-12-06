//! First-run setup wizard (`--setup`) and the unattended update (`--update`): a port of the C#
//! `SetupWindow`, drawn in the native window kit and installing through the core engine.

mod chrome;
mod geom;
mod input;
mod install;
mod location;
mod markdown;
mod origin;
mod pages;
mod paint;
mod system;
mod terms;
mod text;
mod wizard;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;

use vnotch_core::setup::APP_EXE_NAME;
use vnotch_core::setup::cli::{CliMode, CliParsedArgs};
use vnotch_core::setup::uninstall::SetupWizardMode;
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::core::Result;

use crate::draw::{DrawCx, LocalTime, Widget};
use crate::i18n;
use crate::log;
use crate::settings_ui::live;
use crate::top_window::{self, Ctl, Page, WindowSpec};

use wizard::{FINISH, LANGUAGE, LOCATION, Plan, STARTUP, TERMS, WELCOME, Wizard};

/// Window class of the wizard.
const WINDOW_CLASS: &str = "VNotchRustSetup";
/// Page shown by `--snapshot-window setup` when none is named.
const DEFAULT_PAGE: &str = "welcome";

/// The window's page: the shared wizard, kept alive here so the result can be read after the
/// message loop returns.
struct Host(Rc<Wizard>);

impl Widget for Host {
    fn draw(&self, cx: &DrawCx<'_>, area: D2D_RECT_F, time: &LocalTime) -> Result<()> {
        self.0.draw(cx, area, time)
    }
}

impl Page for Host {
    fn click(&self, ctl: Ctl, x: f32, y: f32) {
        self.0.click(ctl, x, y);
    }

    fn key(&self, ctl: Ctl, vk: u32) {
        self.0.key(ctl, vk);
    }

    fn tick(&self, ctl: Ctl) {
        self.0.tick(ctl);
    }
}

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
    let wizard = Rc::new(Wizard::new(plan, source, language));
    if let Err(reason) = top_window::open(&spec(), Box::new(Host(Rc::clone(&wizard)))) {
        log::error("SETUP", &format!("window could not open: {reason}"));
        return ExitCode::FAILURE;
    }
    wizard.start_unattended();
    crate::notch::run_message_loop();
    wizard.shutdown();
    log::info(
        "SETUP",
        &format!("closed: succeeded={}", wizard.succeeded()),
    );
    if wizard.succeeded() {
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
    top_window::write_snapshot(&spec(), &wizard, scale, path)
}

/// Loads the settings and activates their language; returns the language in effect.
fn interface_language() -> String {
    let how = live::init();
    log::info("SETUP", &how);
    i18n::init(&live::current().language)
}

/// The window of the wizard: its class, its title and its size in DIPs.
fn spec() -> WindowSpec {
    WindowSpec {
        class: WINDOW_CLASS,
        title: i18n::tr("setup.assistant"),
        size_dip: (f64::from(geom::WIDTH), f64::from(geom::HEIGHT)),
        quit_on_close: true,
    }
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
