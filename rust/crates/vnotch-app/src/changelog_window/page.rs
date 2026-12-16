//! The What's New page's state: the cached update snapshot, the selected release, and the update
//! action. The Slint window reads [`WhatsNew::scene`] and calls the methods here from its callbacks
//! and its timer. Over the live service it follows the updater; built with [`WhatsNew::with_state`]
//! (the snapshot fixture) it shows the state it was given.

use std::cell::{Cell, RefCell};
use std::path::Path;

use vnotch_core::updater::{NoteBlock, ReleaseInfo, parse_release_notes};

use super::model::{self, Scene, UpdateAction};
use super::request_page;
use crate::updates::{self, CheckState, UpdateService, UpdateState};
use crate::{log, notch};

const DOWNLOAD_SUBDIR: &str = "updates";

/// The What's New page.
pub(super) struct WhatsNew {
    service: Option<&'static UpdateService>,
    local_only: bool,
    state: RefCell<UpdateState>,
    notes: RefCell<NotesCache>,
    selected: Cell<usize>,
    loaded: Cell<bool>,
    was_checking: Cell<bool>,
    action_error: RefCell<Option<String>>,
}

/// Parsed release-note blocks of the selected release, keyed by selection and list length.
#[derive(Default)]
struct NotesCache {
    key: Option<(usize, usize)>,
    blocks: Vec<NoteBlock>,
}

impl WhatsNew {
    /// Builds the page over the service's current state.
    pub(super) fn new(service: &'static UpdateService, local_only: bool) -> Self {
        Self::build(Some(service), service.snapshot(), local_only)
    }

    /// Builds the page over a fixed state that no service updates.
    pub(super) fn with_state(state: UpdateState, local_only: bool) -> Self {
        Self::build(None, state, local_only)
    }

    fn build(
        service: Option<&'static UpdateService>,
        state: UpdateState,
        local_only: bool,
    ) -> Self {
        let page = Self {
            service,
            local_only,
            was_checking: Cell::new(matches!(state.check, CheckState::Checking)),
            state: RefCell::new(state),
            notes: RefCell::default(),
            selected: Cell::new(0),
            loaded: Cell::new(false),
            action_error: RefCell::new(None),
        };
        page.sync();
        page
    }

    /// The live snapshot, or the state the page was built with.
    fn current_state(&self) -> UpdateState {
        self.service
            .map_or_else(|| self.state.borrow().clone(), UpdateService::snapshot)
    }

    /// Refreshes the cached snapshot and the derived selection and notes. Never blocks.
    fn sync(&self) {
        let state = self.current_state();
        self.log_check_transition(&state);
        self.adopt_first_load(&state);
        let len = state
            .changelog
            .as_ref()
            .map_or(0, |list| list.entries.len());
        let selected = self.selected.get().min(len.saturating_sub(1));
        self.selected.set(selected);
        self.refresh_notes(&state, selected, len);
        *self.state.borrow_mut() = state;
    }

    /// On the first loaded page, selects the published installed release when the merge says so.
    fn adopt_first_load(&self, state: &UpdateState) {
        let Some(list) = state.changelog.as_ref() else {
            return;
        };
        if self.loaded.replace(true) {
            return;
        }
        if list.select_published_current
            && let Some(index) = list.entries.iter().position(|entry| entry.is_current)
        {
            self.selected.set(index);
        }
    }

    fn refresh_notes(&self, state: &UpdateState, selected: usize, len: usize) {
        let mut cache = self.notes.borrow_mut();
        if cache.key == Some((selected, len)) {
            return;
        }
        cache.key = Some((selected, len));
        cache.blocks = state
            .changelog
            .as_ref()
            .and_then(|list| list.entries.get(selected))
            .map_or_else(Vec::new, |entry| parse_release_notes(&entry.content));
    }

    fn log_check_transition(&self, state: &UpdateState) {
        let checking = matches!(state.check, CheckState::Checking);
        if self.was_checking.replace(checking) && !checking {
            log::info(
                "WHATSNEW",
                &format!("check result: {}", model::describe_check(&state.check)),
            );
        }
    }

    /// Moves the selection one release newer or older, fetching the next page at the end.
    fn navigate(&self, older: bool) {
        let state = self.current_state();
        let len = state
            .changelog
            .as_ref()
            .map_or(0, |list| list.entries.len());
        self.selected
            .set(model::moved(self.selected.get(), len, older));
        if let (Some(service), Some(page)) = (
            self.service,
            model::next_page_to_load(&state, self.selected.get()),
        ) {
            request_page(service, page);
        }
        self.sync();
    }

    /// Selects the next newer release.
    pub(super) fn newer(&self) {
        self.navigate(false);
    }

    /// Selects the next older release, fetching its page when it is not loaded yet.
    pub(super) fn older(&self) {
        self.navigate(true);
    }

    /// Pumps the update service and refreshes the cached snapshot.
    pub(super) fn tick(&self) {
        if let Some(service) = self.service {
            service.pump();
        }
        self.sync();
    }

    /// The window's content for the current state and selection.
    pub(super) fn scene(&self) -> Scene {
        let state = self.state.borrow();
        let notes = self.notes.borrow();
        let error = self.action_error.borrow();
        let input = model::Input {
            selected: self.selected.get(),
            note_blocks: &notes.blocks,
            action_error: error.as_deref(),
            local_only: self.local_only,
        };
        model::scene(&state, &input)
    }

    /// Runs the update button's action: starts the download, or launches the verified installer.
    /// Returns `true` when the installer launched and the window should close.
    pub(super) fn install(&self) -> bool {
        let Some(service) = self.service else {
            return false;
        };
        let state = service.snapshot();
        match model::update_action(&state) {
            UpdateAction::Download(release) => {
                self.download(service, release);
                false
            }
            UpdateAction::Install(path) => self.launch(path),
            UpdateAction::None => false,
        }
    }

    fn download(&self, service: &UpdateService, release: &ReleaseInfo) {
        let directory = std::env::temp_dir().join("V-Notch").join(DOWNLOAD_SUBDIR);
        match service.start_download(release, &directory) {
            Ok(()) => {
                *self.action_error.borrow_mut() = None;
                log::info("WHATSNEW", &format!("download started {}", release.version));
            }
            Err(error) => self.fail(&error),
        }
    }

    /// Starts the verified installer and ends the shell so the installer can replace the running
    /// files. Returns `true` when the installer started.
    fn launch(&self, installer: &Path) -> bool {
        match updates::launch_installer(installer) {
            Ok(()) => {
                log::info("WHATSNEW", "installer launched; closing the app");
                notch::request_quit();
                true
            }
            Err(error) => {
                self.fail(&error);
                false
            }
        }
    }

    fn fail(&self, message: &str) {
        log::error("WHATSNEW", message);
        *self.action_error.borrow_mut() = Some(message.to_owned());
    }
}
