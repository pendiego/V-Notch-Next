//! The What's New page's state and input: the cached update snapshot, the selected release, the
//! notes scroll, and the clicks and keys that drive them. Updates arrive through [`Page::tick`].

use std::cell::{Cell, RefCell};
use std::path::Path;

use vnotch_core::updater::ReleaseInfo;
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::core::Result;

use super::markdown;
use super::model::{self, UpdateAction};
use super::request_page;
use super::view::{self, Scene, Zone};
use crate::draw::{DrawCx, LocalTime, Widget};
use crate::top_window::{Ctl, Page};
use crate::updates::{self, CheckState, UpdateService, UpdateState};
use crate::{log, notch};

const VK_LEFT: u32 = 0x25;
const VK_UP: u32 = 0x26;
const VK_RIGHT: u32 = 0x27;
const VK_DOWN: u32 = 0x28;
const SCROLL_STEP: f32 = 24.0;
const DOWNLOAD_SUBDIR: &str = "updates";

/// The What's New page.
pub(super) struct WhatsNew {
    service: &'static UpdateService,
    local_only: bool,
    state: RefCell<UpdateState>,
    notes: RefCell<NotesCache>,
    selected: Cell<usize>,
    scroll: Cell<f32>,
    max_scroll: Cell<f32>,
    loaded: Cell<bool>,
    was_checking: Cell<bool>,
    action_error: RefCell<Option<String>>,
}

/// Plain-text notes of the selected release, keyed by selection and list length.
#[derive(Default)]
struct NotesCache {
    key: Option<(usize, usize)>,
    text: String,
}

impl WhatsNew {
    /// Builds the page over the service's current state.
    pub(super) fn new(service: &'static UpdateService, local_only: bool) -> Self {
        let state = service.snapshot();
        let page = Self {
            service,
            local_only,
            was_checking: Cell::new(matches!(state.check, CheckState::Checking)),
            state: RefCell::new(state),
            notes: RefCell::default(),
            selected: Cell::new(0),
            scroll: Cell::new(0.0),
            max_scroll: Cell::new(0.0),
            loaded: Cell::new(false),
            action_error: RefCell::new(None),
        };
        page.sync();
        page
    }

    /// Refreshes the cached snapshot and the derived selection and notes. Never blocks.
    fn sync(&self) {
        let state = self.service.snapshot();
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
        cache.text = state
            .changelog
            .as_ref()
            .and_then(|list| list.entries.get(selected))
            .map_or_else(String::new, |entry| markdown::plain_text(&entry.content));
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
        let state = self.service.snapshot();
        let len = state
            .changelog
            .as_ref()
            .map_or(0, |list| list.entries.len());
        let next = model::moved(self.selected.get(), len, older);
        self.selected.set(next);
        self.scroll.set(0.0);
        if let Some(page) = model::next_page_to_load(&state, next) {
            request_page(self.service, page);
        }
    }

    fn scroll_by(&self, delta: f32) {
        let limit = self.max_scroll.get();
        self.scroll
            .set((self.scroll.get() + delta).clamp(0.0, limit));
    }

    /// Runs the update button's action: start the download, or launch the verified installer.
    fn install(&self, ctl: Ctl) {
        let state = self.service.snapshot();
        match model::update_action(&state) {
            UpdateAction::Download(release) => self.download(release),
            UpdateAction::Install(path) => self.launch(path, ctl),
            UpdateAction::None => {}
        }
    }

    fn download(&self, release: &ReleaseInfo) {
        let directory = std::env::temp_dir().join("V-Notch").join(DOWNLOAD_SUBDIR);
        match self.service.start_download(release, &directory) {
            Ok(()) => {
                *self.action_error.borrow_mut() = None;
                log::info("WHATSNEW", &format!("download started {}", release.version));
            }
            Err(error) => self.fail(&error),
        }
    }

    /// Starts the verified installer, then ends the shell and closes this window so the
    /// installer can replace the running files.
    fn launch(&self, installer: &Path, ctl: Ctl) {
        match updates::launch_installer(installer) {
            Ok(()) => {
                log::info("WHATSNEW", "installer launched; closing the app");
                notch::request_quit();
                ctl.close();
            }
            Err(error) => self.fail(&error),
        }
    }

    fn fail(&self, message: &str) {
        log::error("WHATSNEW", message);
        *self.action_error.borrow_mut() = Some(message.to_owned());
    }
}

impl Widget for WhatsNew {
    fn draw(&self, cx: &DrawCx<'_>, area: D2D_RECT_F, _time: &LocalTime) -> Result<()> {
        let state = self.state.borrow();
        let notes = self.notes.borrow();
        let error = self.action_error.borrow();
        let scene = Scene {
            state: &state,
            selected: self.selected.get(),
            scroll: self.scroll.get(),
            action_error: error.as_deref(),
            notes: &notes.text,
            local_only: self.local_only,
        };
        let limit = view::draw(&scene, cx, area)?;
        self.max_scroll.set(limit);
        Ok(())
    }
}

impl Page for WhatsNew {
    fn click(&self, ctl: Ctl, x: f32, y: f32) {
        match view::zone_at(x, y) {
            Some(Zone::Update) => self.install(ctl),
            Some(Zone::Newer) => self.navigate(false),
            Some(Zone::Older) => self.navigate(true),
            None => {}
        }
    }

    fn key(&self, _ctl: Ctl, vk: u32) {
        match vk {
            VK_LEFT => self.navigate(false),
            VK_RIGHT => self.navigate(true),
            VK_UP => self.scroll_by(-SCROLL_STEP),
            VK_DOWN => self.scroll_by(SCROLL_STEP),
            _ => {}
        }
    }

    fn tick(&self, _ctl: Ctl) {
        self.service.pump();
        self.sync();
    }

    fn prepare_snapshot(&self) {
        self.sync();
    }
}
