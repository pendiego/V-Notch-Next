//! The wizard state and the page sequence of the C# `SetupWindow`: which page follows which, and
//! when a page may be left. The window reads `model::Scene` and calls these methods; it never
//! draws here.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};

use vnotch_core::i18n::{LanguageEntry, LocaleService};
use vnotch_core::setup::APP_EXE_NAME;
use vnotch_core::setup::uninstall::{SetupWizardMode, SetupWizardModel, build_setup_wizard_model};

use crate::i18n;
use crate::log;

use super::chrome::FooterButton;
use super::install::Install;
use super::location::Location;
use super::system;
use super::terms::Terms;

/// Number of steps of the wizard.
pub const STEP_COUNT: usize = 8;
/// Language step.
pub const LANGUAGE: usize = 0;
/// Welcome step.
pub const WELCOME: usize = 1;
/// Terms of service step.
pub const TERMS: usize = 2;
/// About step.
pub const ABOUT: usize = 3;
/// Install location step.
pub const LOCATION: usize = 4;
/// Startup step.
pub const STARTUP: usize = 5;
/// Installation step.
pub const INSTALL: usize = 6;
/// Finish step, the last one.
pub const FINISH: usize = 7;

/// What the wizard is set up to do, resolved before the window opens.
pub struct Plan {
    /// Directory the payload is installed into (the existing one when upgrading).
    pub install_dir: String,
    /// Wizard mode, which decides the visible steps.
    pub mode: SetupWizardMode,
}

/// Left arrow key code.
const VK_LEFT: u32 = 0x25;
/// Up arrow key code.
const VK_UP: u32 = 0x26;
/// Right arrow key code.
const VK_RIGHT: u32 = 0x27;
/// Down arrow key code.
const VK_DOWN: u32 = 0x28;

/// What the window must do after a wizard action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Flow {
    /// The window stays open.
    Stay,
    /// The window closes.
    Close,
}

/// A footer action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Asks to cancel setup.
    Cancel,
    /// Returns to the previous step, or keeps setup going from the cancel page.
    Back,
    /// Continues, finishes, or confirms the cancellation.
    Next,
}

/// Everything the wizard shows and keeps while the window is open.
pub struct Wizard {
    pub(super) model: SetupWizardModel,
    pub(super) source: PathBuf,
    pub(super) current: Cell<usize>,
    pub(super) cancelling: Cell<bool>,
    pub(super) notice: RefCell<Option<String>>,
    pub(super) language: RefCell<String>,
    pub(super) languages: Vec<LanguageEntry>,
    pub(super) location: RefCell<Location>,
    pub(super) startup: Cell<bool>,
    pub(super) launch: Cell<bool>,
    pub(super) terms: Terms,
    pub(super) install: RefCell<Install>,
}

impl Wizard {
    /// The wizard for `plan`, reading the installer payload from `source`, in `language`.
    #[must_use]
    pub fn new(plan: Plan, source: PathBuf, language: String) -> Self {
        let model = build_setup_wizard_model(plan.mode);
        let terms = Terms::new(&language);
        let startup = startup_preference(&plan.install_dir);
        Self {
            current: Cell::new(usize::from(model.initial_step_index)),
            model,
            source,
            cancelling: Cell::new(false),
            notice: RefCell::new(None),
            language: RefCell::new(language),
            languages: LocaleService::new(&[]).available_languages(),
            location: RefCell::new(Location::new(plan.install_dir)),
            startup: Cell::new(startup),
            launch: Cell::new(true),
            terms,
            install: RefCell::new(Install::default()),
        }
    }

    /// Index of the page on screen.
    pub(super) fn current(&self) -> usize {
        self.current.get()
    }

    /// Whether an installation already exists, so the location and language steps are skipped.
    pub(super) fn is_upgrade(&self) -> bool {
        self.model.is_upgrade
    }

    /// Whether the wizard runs unattended for `--update`.
    pub(super) fn is_auto_update(&self) -> bool {
        self.model.is_auto_update
    }

    /// Whether the installation finished and the wizard may report success.
    #[must_use]
    pub fn succeeded(&self) -> bool {
        self.install.borrow().succeeded()
    }

    /// Shows page `index`, as the C# `ShowPage` does: the upgrade sequence refuses other pages,
    /// and entering the installation starts it unless it failed before.
    pub(super) fn show(&self, index: usize) {
        let failed = self.install.borrow().failed();
        let allowed = !self.is_upgrade()
            || matches!(index, TERMS | INSTALL | FINISH)
            || (failed && index == LOCATION);
        if !allowed {
            return;
        }
        if index == INSTALL {
            self.install.borrow_mut().clear_failure();
        }
        self.current.set(index);
        self.cancelling.set(false);
        self.notice.replace(None);
        log::info("SETUP", &format!("page {}", self.model.steps[index].key));
        if index == INSTALL && !self.install.borrow().failed() {
            self.begin_install();
        }
    }

    /// The Back action: leaves the cancel page, or goes to the previous page of the sequence.
    pub(super) fn go_back(&self) {
        if self.cancelling.replace(false) {
            return;
        }
        let index = self.current();
        if index == LANGUAGE || (self.is_auto_update() && index == LOCATION) {
            return;
        }
        let target = match index {
            INSTALL => LOCATION,
            LOCATION if self.is_upgrade() => TERMS,
            _ => index - 1,
        };
        self.show(target);
    }

    /// The Next action: confirms the cancellation, moves on after the step checks pass, or
    /// finishes the wizard, launching the app when asked.
    pub(super) fn go_next(&self) -> Flow {
        if self.cancelling.get() {
            return Flow::Close;
        }
        if self.current() == INSTALL || !self.commit_step() {
            return Flow::Stay;
        }
        let index = self.current();
        if index < FINISH {
            let next = if self.is_upgrade() && matches!(index, TERMS | LOCATION) {
                INSTALL
            } else {
                index + 1
            };
            self.show(next);
            Flow::Stay
        } else {
            self.finish()
        }
    }

    fn finish(&self) -> Flow {
        if self.succeeded() && self.launch.get() {
            let dir = PathBuf::from(&self.location.borrow().path);
            system::launch_installed(&dir);
        }
        log::info(
            "SETUP",
            &format!("finished: succeeded={}", self.succeeded()),
        );
        Flow::Close
    }

    /// The close box and the Cancel action: refused while installing, closes once installed,
    /// and otherwise opens the cancel confirmation.
    pub(super) fn request_close(&self) -> Flow {
        if self.install.borrow().running() {
            let message = i18n::tr("setup.install.inProgress");
            self.notice.replace(Some(message));
            return Flow::Stay;
        }
        if self.succeeded() || self.cancelling.get() {
            return Flow::Close;
        }
        self.cancelling.set(true);
        log::info("SETUP", "cancel confirmation shown");
        Flow::Stay
    }

    /// Runs a footer action.
    pub(super) fn act(&self, action: Action) -> Flow {
        match action {
            Action::Cancel => self.request_close(),
            Action::Back => {
                self.go_back();
                Flow::Stay
            }
            Action::Next => self.go_next(),
        }
    }

    /// The checks a step makes before it is left.
    fn commit_step(&self) -> bool {
        match self.current() {
            TERMS => self.terms.can_continue() && (!self.is_upgrade() || self.validate_location()),
            LOCATION => self.validate_location(),
            _ => true,
        }
    }

    /// Validates the install location, normalizes it, and records the message shown when it fails.
    fn validate_location(&self) -> bool {
        let raw = self.location.borrow().path.clone();
        if raw.trim().is_empty() {
            self.location.borrow_mut().error = Some(i18n::tr("setup.directory.required"));
            return false;
        }
        match system::validate_dir(&raw) {
            Ok(dir) => {
                let admin_needed = system::requires_admin(&dir) && !system::is_admin();
                let mut location = self.location.borrow_mut();
                location.path.clone_from(&dir);
                location.error = admin_needed.then(|| i18n::tr("setup.directory.adminRequired"));
                !admin_needed
            }
            Err(reason) => {
                let message = i18n::tr("setup.directory.invalid").replace("{0}", &reason);
                self.location.borrow_mut().error = Some(message);
                false
            }
        }
    }

    /// Switches the interface language, as the C# language page does; the terms reload.
    pub(super) fn select_language(&self, code: &str) {
        if *self.language.borrow() == code {
            return;
        }
        let active = i18n::init(code);
        self.terms.sync(&active);
        log::info("SETUP", &format!("language {active}"));
        *self.language.borrow_mut() = active;
    }

    /// The footer buttons of the current state, in display order, following the C# rules.
    pub(super) fn footer_buttons(&self) -> Vec<FooterButton> {
        if self.cancelling.get() {
            return vec![
                FooterButton::new(Action::Back, i18n::tr("setup.btn.keepSetup"), true),
                FooterButton::new(Action::Next, i18n::tr("setup.btn.cancelSetup"), true),
            ];
        }
        self.step_footer()
    }

    /// The footer of a step: Cancel, Back and Continue (or Finish), as the C# navigation rules.
    fn step_footer(&self) -> Vec<FooterButton> {
        let index = self.current();
        let last = STEP_COUNT - 1;
        let installing = index == INSTALL;
        let failed = self.install.borrow().failed();
        let show_back = if installing {
            failed
        } else {
            index > 0
                && index < last
                && !(self.is_upgrade() && index == TERMS)
                && !(self.is_auto_update() && index == LOCATION)
        };
        let show_cancel = if installing { failed } else { index < last };
        let mut buttons = Vec::new();
        if show_cancel {
            let label = i18n::tr("setup.btn.cancel");
            buttons.push(FooterButton::new(Action::Cancel, label, true));
        }
        if show_back {
            let label = i18n::tr("setup.btn.back");
            buttons.push(FooterButton::new(Action::Back, label, true));
        }
        if !installing {
            buttons.push(self.next_button(index));
        }
        buttons
    }

    /// The Next button of a step: Continue, or Finish on the last one.
    fn next_button(&self, index: usize) -> FooterButton {
        let label = if index == STEP_COUNT - 1 {
            i18n::tr("setup.btn.finish")
        } else {
            i18n::tr("setup.btn.continue")
        };
        let enabled = index != TERMS || self.terms.can_continue();
        FooterButton::new(Action::Next, label, enabled)
    }

    /// Advances the background work: the folder picker and the install job.
    pub(super) fn tick(&self) {
        self.poll_browse();
        self.poll_install();
    }

    /// Selects the language chip at `index` of the language list.
    pub(super) fn choose_language(&self, index: usize) {
        if let Some(entry) = self.languages.get(index) {
            self.select_language(&entry.code);
        }
    }

    /// Moves the language selection with an arrow key, as the chip grid does (4 columns).
    pub(super) fn language_key(&self, vk: u32) {
        const COLUMNS: usize = 4;
        let last = self.languages.len().saturating_sub(1);
        let current = self
            .languages
            .iter()
            .position(|entry| entry.code == *self.language.borrow())
            .unwrap_or(0);
        let next = match vk {
            VK_LEFT => current.saturating_sub(1),
            VK_RIGHT => (current + 1).min(last),
            VK_UP => current.saturating_sub(COLUMNS),
            VK_DOWN => (current + COLUMNS).min(last),
            _ => return,
        };
        self.choose_language(next);
    }

    /// The Space key: ticks the terms agreement, or toggles the checkbox of the page.
    pub(super) fn space(&self) {
        if self.cancelling.get() {
            return;
        }
        match self.current() {
            TERMS => self.toggle_agree(),
            STARTUP => self.toggle_startup(),
            FINISH => self.toggle_launch(),
            _ => {}
        }
    }

    /// The Enter key: the Next action.
    pub(super) fn enter(&self) -> Flow {
        self.go_next()
    }

    /// Ticks the terms agreement (no-op until the document was read).
    pub(super) fn toggle_agree(&self) {
        self.terms.toggle_agree();
    }

    /// Records that the terms were scrolled to the end.
    pub(super) fn terms_read(&self) {
        self.terms.mark_read();
    }

    /// Flips the start-with-Windows checkbox.
    pub(super) fn toggle_startup(&self) {
        self.startup.set(!self.startup.get());
    }

    /// Flips the launch-after-finish checkbox.
    pub(super) fn toggle_launch(&self) {
        self.launch.set(!self.launch.get());
    }

    /// Starts the unattended installation when the wizard runs for `--update`.
    pub fn start_unattended(&self) {
        if self.is_auto_update() {
            self.begin_install();
        }
    }
}

/// Whether the wizard starts with the startup box checked: always for a new install, otherwise as
/// the `HKCU` Run value says (the C# `GetInitialStartupPreference`).
fn startup_preference(install_dir: &str) -> bool {
    if !Path::new(install_dir).join(APP_EXE_NAME).is_file() {
        return true;
    }
    system::startup_registered()
}
