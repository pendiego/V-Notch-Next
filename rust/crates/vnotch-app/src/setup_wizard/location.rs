//! The install-location page's state: the editable path, the validation message, and a folder
//! picker in progress.

use std::sync::mpsc::{Receiver, TryRecvError};

use crate::i18n;

use super::system;
use super::wizard::Wizard;

/// The location page's state: the path, the message, and a folder picker in progress.
pub struct Location {
    /// The install directory as typed or picked.
    pub path: String,
    /// The validation message, when the last check failed.
    pub error: Option<String>,
    browse: Option<Receiver<Option<String>>>,
}

impl Location {
    /// The page with `path` as its directory.
    #[must_use]
    pub fn new(path: String) -> Self {
        Self {
            path,
            error: None,
            browse: None,
        }
    }

    /// Opens the folder picker unless one is already open.
    pub(super) fn start_browse(&mut self) {
        if self.browse.is_none() {
            self.browse = Some(system::browse_folder(&i18n::tr("setup.directory.headline")));
        }
    }
}

impl Wizard {
    /// Takes the folder the picker returned, once it has returned.
    pub(super) fn poll_browse(&self) {
        let mut location = self.location.borrow_mut();
        let picked = match location.browse.as_ref().map(Receiver::try_recv) {
            None | Some(Err(TryRecvError::Empty)) => return,
            Some(Ok(picked)) => picked,
            Some(Err(TryRecvError::Disconnected)) => None,
        };
        location.browse = None;
        if let Some(folder) = picked {
            location.path = system::installation_folder(&folder);
            location.error = None;
        }
    }

    /// Replaces the typed install path and clears the message.
    pub(super) fn set_path(&self, text: &str) {
        let mut location = self.location.borrow_mut();
        text.clone_into(&mut location.path);
        location.error = None;
    }

    /// Opens the folder picker (the Browse button).
    pub(super) fn browse(&self) {
        self.location.borrow_mut().start_browse();
    }
}
