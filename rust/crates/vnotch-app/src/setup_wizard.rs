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

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc;
use std::time::{SystemTime, UNIX_EPOCH};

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
    if let Err(e) = runtime::start() {
        log::error("SETUP", &format!("window could not open: {e}"));
        return ExitCode::FAILURE;
    }
    if let Some(exit) = origin::check(parsed.installer_path.as_deref()) {
        return exit;
    }
    let (source, _staged) = source_dir(parsed);
    let plan = plan_for(parsed.mode == CliMode::AutoUpdate, &source);
    log::info(
        "SETUP",
        &format!("open: mode={:?} dir={}", plan.mode, plan.install_dir),
    );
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

/// Renders the wizard page `page` offscreen to `path`. `fixture` puts the page in a state the
/// board shows: `terms-unread`, `terms-agreed`, `location-error`, `install-running`,
/// `install-failed` or `cancel` (each also picks its page).
///
/// # Errors
/// Returns a message when the page or fixture name is unknown or the window cannot be rendered or
/// written.
pub fn write_snapshot(
    path: &Path,
    scale: f32,
    page: Option<&str>,
    fixture: Option<&str>,
) -> std::result::Result<(), String> {
    let step = match fixture {
        Some(name) => fixture_page(name)?,
        None => page_index(page.unwrap_or(DEFAULT_PAGE))?,
    };
    let language = interface_language();
    let plan = Plan {
        install_dir: system::default_install_dir(),
        mode: SetupWizardMode::Fresh,
    };
    let wizard = Wizard::new(plan, PathBuf::new(), language);
    wizard.current.set(step);
    if let Some(name) = fixture {
        apply_fixture(&wizard, name);
    }
    let window = offscreen::install()?;
    let view = SetupWindow::new().map_err(|e| format!("slint window: {e}"))?;
    session::apply(&view, &model::scene(&wizard), None);
    offscreen::render_png(&window, &view, WINDOW_SIZE, scale, path)
}

/// The page a snapshot fixture shows.
fn fixture_page(name: &str) -> std::result::Result<usize, String> {
    match name {
        "terms-unread" | "terms-agreed" => Ok(TERMS),
        "location-error" => Ok(LOCATION),
        "install-running" | "install-failed" => Ok(wizard::INSTALL),
        "cancel" => Ok(STARTUP),
        other => Err(format!("unknown setup fixture '{other}'")),
    }
}

/// Puts the wizard in the state of a snapshot fixture (its page is already current).
fn apply_fixture(wizard: &Wizard, name: &str) {
    match name {
        "terms-agreed" => wizard.terms.mark_read(),
        "location-error" => {
            wizard.location.borrow_mut().path.clear();
            wizard.location.borrow_mut().error = Some(i18n::tr("setup.directory.required"));
        }
        "install-running" => wizard.fixture_install(false),
        "install-failed" => wizard.fixture_install(true),
        "cancel" => wizard.cancelling.set(true),
        _ => {}
    }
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

/// Docs installed next to the staged `V-Notch.exe`, embedded so a standalone setup exe (no files
/// beside it) installs the same set as the portable zip and keeps an upgrade from pruning them. The
/// legal texts keep the repository's `docs/` layout so their relative links resolve.
const PAYLOAD_DOCS: [(&str, &[u8]); 13] = [
    ("LICENSE", include_bytes!("../../../../LICENSE")),
    ("NOTICE", include_bytes!("../../../../NOTICE")),
    ("README.md", include_bytes!("../../../../README.md")),
    ("docs/THIRD_PARTY_NOTICES.md", include_bytes!("../../../../docs/THIRD_PARTY_NOTICES.md")),
    ("docs/PRIVACY_POLICY.md", include_bytes!("../../../../docs/PRIVACY_POLICY.md")),
    ("docs/PRIVACY_POLICY_PT.md", include_bytes!("../../../../docs/PRIVACY_POLICY_PT.md")),
    ("docs/PRIVACY_POLICY_VI.md", include_bytes!("../../../../docs/PRIVACY_POLICY_VI.md")),
    ("docs/TERMS_OF_SERVICE.md", include_bytes!("../../../../docs/TERMS_OF_SERVICE.md")),
    ("docs/TERMS_OF_SERVICE_PT.md", include_bytes!("../../../../docs/TERMS_OF_SERVICE_PT.md")),
    ("docs/TERMS_OF_SERVICE_VI.md", include_bytes!("../../../../docs/TERMS_OF_SERVICE_VI.md")),
    ("docs/wireless-protocol-sources.md", include_bytes!("../../../../docs/wireless-protocol-sources.md")),
    ("docs/licenses/Lucide-ISC.txt", include_bytes!("../../../../docs/licenses/Lucide-ISC.txt")),
    ("docs/licenses/PhosphorIcons-MIT.txt", include_bytes!("../../../../docs/licenses/PhosphorIcons-MIT.txt")),
];

/// The crate licence list, part of the same payload but embedded compressed (`build.rs`).
const CRATE_LICENCES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/RUST_CRATES.txt.z"));
const CRATE_LICENCES_PATH: &str = "docs/licenses/RUST_CRATES.txt";

fn crate_licences() -> io::Result<Vec<u8>> {
    let mut text = Vec::new();
    flate2::read::ZlibDecoder::new(CRATE_LICENCES).read_to_end(&mut text)?;
    Ok(text)
}

/// A staging directory the wizard removes when it is dropped, whichever way it exits.
struct StagedPayload(Option<PathBuf>);

impl Drop for StagedPayload {
    fn drop(&mut self) {
        let Some(dir) = self.0.take() else {
            return;
        };
        match fs::remove_dir_all(&dir) {
            Ok(()) => log::info(
                "SETUP",
                &format!("removed staged payload {}", dir.display()),
            ),
            Err(e) => log::error("SETUP", &format!("could not remove {}: {e}", dir.display())),
        }
    }
}

/// The payload directory and the staging copy to remove afterwards. `--setup-source` is used as
/// given. Otherwise the folder of this executable is used when it already holds `V-Notch.exe`; a
/// release download does not, so the executable is copied into a fresh staging folder.
fn source_dir(parsed: &CliParsedArgs) -> (PathBuf, StagedPayload) {
    if let Some(source) = parsed.setup_source.as_deref() {
        return (PathBuf::from(source), StagedPayload(None));
    }
    let Ok(exe) = std::env::current_exe() else {
        return (PathBuf::new(), StagedPayload(None));
    };
    match payload_beside(&exe, &std::env::temp_dir()) {
        Ok((dir, staged)) => (dir, StagedPayload(staged)),
        Err(e) => {
            log::error("SETUP", &format!("payload staging failed: {e}"));
            (PathBuf::new(), StagedPayload(None))
        }
    }
}

/// Stages the launched `exe` as the payload (the verified bytes), never an adjacent `V-Notch.exe`.
/// Returns the payload directory and the staging directory (the same folder).
fn payload_beside(exe: &Path, temp_root: &Path) -> io::Result<(PathBuf, Option<PathBuf>)> {
    let staged = stage_payload(exe, temp_root)?;
    Ok((staged.clone(), Some(staged)))
}

/// Copies `exe` into a new folder under `temp_root` as `V-Notch.exe`, with the release notes
/// that sit beside it. The folder is removed again when the copy fails.
///
/// # Errors
/// Returns the I/O error when the folder cannot be created or a file cannot be copied.
pub fn stage_payload(exe: &Path, temp_root: &Path) -> io::Result<PathBuf> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let dir = temp_root.join(format!("V-Notch-Setup-{}-{stamp}", std::process::id()));
    fs::create_dir(&dir)?;
    if let Err(e) = copy_payload(exe, &dir) {
        let _ = fs::remove_dir_all(&dir);
        return Err(e);
    }
    Ok(dir)
}

fn copy_payload(exe: &Path, dir: &Path) -> io::Result<()> {
    fs::copy(exe, dir.join(APP_EXE_NAME))?;
    for (name, bytes) in PAYLOAD_DOCS {
        let path = dir.join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, bytes)?;
    }
    // Its folder exists: other licence files above share it.
    fs::write(dir.join(CRATE_LICENCES_PATH), crate_licences()?)?;
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh folder under the system temp directory, named after the test.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("vn-stage-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create scratch dir");
        dir
    }

    #[test]
    fn stage_payload_copies_exe_as_app_exe() {
        let root = scratch("exe");
        let src = root.join("release");
        fs::create_dir_all(&src).expect("create release dir");
        fs::write(src.join("vnotch.exe"), b"binary").expect("write exe");
        let temp = root.join("temp");
        fs::create_dir_all(&temp).expect("create temp root");
        let staged = stage_payload(&src.join("vnotch.exe"), &temp)
            .unwrap_or_else(|e| panic!("stage failed: {e}"));
        assert_eq!(
            fs::read(staged.join(APP_EXE_NAME)).expect("read staged"),
            b"binary"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn stage_payload_embeds_the_docs_without_neighbours() {
        let root = scratch("extras");
        let src = root.join("release");
        fs::create_dir_all(&src).expect("create release dir");
        fs::write(src.join("V-Notch-Setup.exe"), b"binary").expect("write exe");
        fs::write(src.join("LICENSE"), b"neighbour license").expect("write license");
        let temp = root.join("temp");
        fs::create_dir_all(&temp).expect("create temp root");
        let staged = stage_payload(&src.join("V-Notch-Setup.exe"), &temp).expect("stage");
        for (name, bytes) in PAYLOAD_DOCS {
            assert_eq!(fs::read(staged.join(name)).expect("read doc"), bytes);
        }
        assert_eq!(
            fs::read(staged.join(CRATE_LICENCES_PATH)).expect("read licences"),
            include_bytes!("../../../../docs/licenses/RUST_CRATES.txt")
        );
        assert_ne!(
            fs::read(staged.join("LICENSE")).expect("read license"),
            b"neighbour license"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn payload_always_stages_the_launched_exe_not_a_neighbour() {
        let root = scratch("neighbour");
        let src = root.join("release");
        fs::create_dir_all(&src).expect("create release dir");
        fs::write(src.join("V-Notch-Setup.exe"), b"verified").expect("write setup exe");
        fs::write(src.join(APP_EXE_NAME), b"stale neighbour").expect("write app exe");
        let temp = root.join("temp");
        fs::create_dir_all(&temp).expect("create temp root");
        let (dir, staged) = payload_beside(&src.join("V-Notch-Setup.exe"), &temp).expect("payload");
        assert_eq!(staged.as_deref(), Some(dir.as_path()));
        assert_eq!(
            fs::read(dir.join(APP_EXE_NAME)).expect("read staged"),
            b"verified"
        );
        let _ = fs::remove_dir_all(&root);
    }
}
