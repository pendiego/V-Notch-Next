//! Linux stand-ins for the Windows clipboard store host (`vnotch_rust::sys::m08::store_host`).
//! The store needs DPAPI, `ReplaceFileW` and `FindFirstFileW`, so no host can be opened here:
//! `ClipboardStoreHost::open` fails and the uninhabited type keeps every method unreachable.

use std::path::PathBuf;

use vnotch_core::VnCoreError;
use vnotch_core::clipboard::model::{
    ClipboardCapture, ClipboardImportResult, ClipboardPolicy, ClipboardSearchPage,
    ClipboardUnlockResult, EntryId,
};
use vnotch_core::clipboard::store::SearchPageRequest;

/// Uninhabited: no clipboard store exists on this platform.
pub enum ClipboardStoreHost {}

fn unsupported() -> VnCoreError {
    VnCoreError::Failure("clipboard history is unavailable on this platform".to_owned())
}

impl ClipboardStoreHost {
    /// # Errors
    /// Always fails: the clipboard store is unavailable on this platform.
    pub fn open(
        _root: PathBuf,
        _policy: ClipboardPolicy,
        _allow_network_artwork: bool,
        _target_hwnd: isize,
    ) -> Result<Self, VnCoreError> {
        Err(unsupported())
    }

    pub fn set_policy(&self, _policy: ClipboardPolicy) -> Result<(), VnCoreError> {
        match *self {}
    }

    pub fn capture(
        &self,
        _capture: ClipboardCapture,
        _approved: bool,
    ) -> Result<ClipboardImportResult, VnCoreError> {
        match *self {}
    }

    pub fn search(
        &self,
        _req: &SearchPageRequest,
    ) -> Result<(u64, ClipboardSearchPage), VnCoreError> {
        match *self {}
    }

    pub fn read_content_abi(
        &self,
        _id: EntryId,
        _flags: u32,
        _target_size: (i32, i32),
    ) -> Result<Vec<u8>, VnCoreError> {
        match *self {}
    }

    pub fn unlock(
        &self,
        _pin: &str,
        _create_if_missing: bool,
    ) -> Result<ClipboardUnlockResult, VnCoreError> {
        match *self {}
    }

    pub fn lock(&self, _reset_vault: bool) -> Result<(), VnCoreError> {
        match *self {}
    }

    pub fn delete_entry(&self, _id: EntryId) -> Result<bool, VnCoreError> {
        match *self {}
    }

    pub fn export_batch(
        &self,
        _op: u8,
        _ids: &[EntryId],
        _paths: &[String],
    ) -> Result<Vec<String>, VnCoreError> {
        match *self {}
    }

    pub fn prune(&self, _clear_public_unpinned: bool) -> Result<i32, VnCoreError> {
        match *self {}
    }

    pub fn update_abi(&self, _cmd: AbiUpdateRequest) -> Result<Vec<u8>, VnCoreError> {
        match *self {}
    }

    pub fn drop_resolve_capture(
        &self,
        _req: &DropResolveInput<'_>,
    ) -> Result<ClipboardCapture, VnCoreError> {
        match *self {}
    }

    pub fn update(&self, _cmd: ClipboardUpdateCommand) -> Result<Vec<u8>, VnCoreError> {
        match *self {}
    }
}

/// Request payload for the store's ABI update (mirrors the Windows host's type).
pub struct AbiUpdateRequest {
    pub op: u32,
    pub id: EntryId,
    pub flag: bool,
    pub payload: Vec<u8>,
}

/// Command for the store's JSON update (mirrors the Windows host's type).
pub struct ClipboardUpdateCommand {
    pub op: String,
    pub entry_id: Option<String>,
    pub label_id: Option<String>,
    pub name: Option<String>,
    pub category_order: Option<Vec<String>>,
}

/// Decoded drop-resolution inputs (mirrors the Windows host's type).
pub struct DropResolveInput<'a> {
    pub text: Option<&'a str>,
    pub html: Option<&'a str>,
    pub download_url: Option<&'a str>,
    pub uri_list: Option<&'a str>,
    pub image_url: Option<&'a str>,
    pub raw_image_bytes: &'a [u8],
    pub raw_width: i32,
    pub raw_height: i32,
    pub raw_stride: i32,
    pub file_paths: Vec<String>,
    pub allow_network: bool,
}
