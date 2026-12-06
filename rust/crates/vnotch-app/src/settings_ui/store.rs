//! Settings file access: the core store (versioned migration, DPAPI sealing, backups, atomic
//! replace, performance-preset backups) wired to the Win32 seams from `vnotch-ffi`.

use std::path::Path;

use vnotch_core::settings::model::NotchSettings;
use vnotch_core::settings::store::{
    PRESET_BACKUP_FILE_NAME, PerformancePresetSession, PresetSelectParams, PresetSessionState,
    SettingsStoreCore, StoreContext, StoreLoadResult,
};
use vnotch_rust::sys::dpapi::Win32DpapiProtector;
use vnotch_rust::sys::fs::Win32ReparseInspector;
use vnotch_rust::sys::m03::win32::{Win32Clock, Win32CrossProcessLock, Win32FileReplacer};

static PROTECTOR: Win32DpapiProtector = Win32DpapiProtector;
static LOCK: Win32CrossProcessLock = Win32CrossProcessLock;
static REPLACER: Win32FileReplacer = Win32FileReplacer;
static CLOCK: Win32Clock = Win32Clock;
static INSPECTOR: Win32ReparseInspector = Win32ReparseInspector;

fn context() -> StoreContext<'static> {
    StoreContext {
        protector: &PROTECTOR,
        lock: &LOCK,
        replacer: &REPLACER,
        clock: &CLOCK,
        inspector: &INSPECTOR,
    }
}

/// One `settings.json`, opened through the core store.
pub struct SettingsFile {
    core: SettingsStoreCore,
}

impl SettingsFile {
    /// Opens the store for `path`, creating its folder when missing. Performance-preset backups go
    /// to `Presets\performance-user-backup.vns` next to it, as C# `PresetBackupDirectory`.
    ///
    /// # Errors
    /// Returns a message when the path is invalid or its folder cannot be created.
    pub fn open(path: &Path) -> Result<Self, String> {
        let text = path
            .to_str()
            .ok_or_else(|| "settings path is not valid Unicode".to_owned())?;
        let mut core = SettingsStoreCore::new(text).map_err(|e| e.to_string())?;
        let backup = path
            .parent()
            .map(|dir| dir.join("Presets").join(PRESET_BACKUP_FILE_NAME));
        core.preset_session_mut()
            .set_backup_path_override(backup.map(|p| p.to_string_lossy().into_owned()));
        Ok(Self { core })
    }

    /// Loads and migrates the file, recovering from corrupt or unreadable data as the C# app does.
    pub fn load(&mut self) -> StoreLoadResult {
        self.core.load(&context())
    }

    /// Writes `settings` atomically, rotating backups.
    ///
    /// # Errors
    /// Returns a message when the file cannot be written or the store refuses the save.
    pub fn save(&mut self, settings: &NotchSettings) -> Result<(), String> {
        self.core
            .save(settings, true, &context())
            .map_err(|e| e.to_string())
    }

    fn presets(&mut self) -> &mut PerformancePresetSession {
        self.core.preset_session_mut()
    }

    /// The active preset selection for `snapshot` (`-2` backup, `-1` custom, `0..=3` preset), after
    /// loading any backup from disk once.
    pub fn preset_status(&mut self, snapshot: &NotchSettings) -> PresetSessionState {
        let session = self.presets();
        session.ensure_disk_backup_loaded(snapshot, &PROTECTOR);
        session.status(snapshot)
    }

    /// Tells the preset session the settings changed outside a preset (C# `NotifyExternalSettingsChanged`).
    pub fn preset_notify(&mut self, snapshot: &NotchSettings) {
        self.presets().notify_external_changed(snapshot);
    }

    /// Prepares preset `preset_id` over `current`, capturing the user backup when C# would.
    ///
    /// # Errors
    /// Returns a message for an invalid preset id.
    pub fn prepare_preset(
        &mut self,
        preset_id: i32,
        current: &NotchSettings,
    ) -> Result<PresetSessionState, String> {
        let params = PresetSelectParams {
            preset_id,
            current_snapshot: current,
            app_version: env!("VNOTCH_APP_VERSION"),
        };
        self.presets()
            .prepare_select(&params, &PROTECTOR, &CLOCK)
            .map_err(|e| e.to_string())
    }

    /// Records that a prepared preset was applied.
    pub fn commit_preset(&mut self, applied: &NotchSettings) {
        self.presets().commit_preset_applied(applied);
    }

    /// Prepares rolling back to the user backup, keeping live credentials.
    pub fn prepare_rollback(&mut self, current: &NotchSettings) -> PresetSessionState {
        self.presets().prepare_rollback(current, &PROTECTOR)
    }

    /// Records that a prepared rollback was applied.
    pub fn commit_rollback(&mut self, restored: &NotchSettings) {
        self.presets().commit_rollback_applied(restored);
    }
}
