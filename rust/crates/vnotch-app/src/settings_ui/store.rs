//! Settings file access: the core store (versioned migration, DPAPI sealing, backups, atomic
//! replace, performance-preset backups) wired to the Win32 seams from `vnotch-ffi`.

use std::path::Path;

use vnotch_core::settings::model::NotchSettings;
use vnotch_core::settings::store::{
    PRESET_BACKUP_FILE_NAME, PerformancePresetSession, PresetSelectParams, PresetSessionState,
    SettingsStoreCore, StoreContext, StoreLoadResult,
};
#[cfg(windows)]
use vnotch_rust::sys::dpapi::Win32DpapiProtector;
#[cfg(windows)]
use vnotch_rust::sys::fs::Win32ReparseInspector;
#[cfg(windows)]
use vnotch_rust::sys::m03::win32::{Win32Clock, Win32CrossProcessLock, Win32FileReplacer};

#[cfg(windows)]
static PROTECTOR: Win32DpapiProtector = Win32DpapiProtector;
#[cfg(windows)]
static LOCK: Win32CrossProcessLock = Win32CrossProcessLock;
#[cfg(windows)]
static REPLACER: Win32FileReplacer = Win32FileReplacer;
#[cfg(windows)]
static CLOCK: Win32Clock = Win32Clock;
#[cfg(windows)]
static INSPECTOR: Win32ReparseInspector = Win32ReparseInspector;

/// Linux seams for the settings store. Sealing secrets with DPAPI is unavailable, so protection
/// fails instead of writing plaintext; the lock is a `flock` on a file in the local data folder,
/// replacement is a rename, and the clock and reparse inspection use std.
#[cfg(not(windows))]
mod seams {
    use std::fs::File;
    use std::path::Path;
    use std::sync::LazyLock;
    use std::fs::TryLockError;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    use vnotch_core::error::VnCoreError;
    use vnotch_core::seam::{
        Clock, CrossProcessLock, FileEntryMeta, FileReparseInspector, FileReplacer, SecretProtector,
    };

    const SEALING_UNAVAILABLE: &str = "secret sealing is not available on this platform";

    pub struct Protector;
    impl SecretProtector for Protector {
        fn protect(&self, _plaintext: &[u8]) -> Result<Vec<u8>, VnCoreError> {
            Err(VnCoreError::Unauthorized(SEALING_UNAVAILABLE))
        }

        fn unprotect(&self, _ciphertext: &[u8]) -> Result<Vec<u8>, VnCoreError> {
            Err(VnCoreError::Unauthorized(SEALING_UNAVAILABLE))
        }
    }

    pub struct Lock;
    impl CrossProcessLock for Lock {
        fn acquire(&self, name: &str, timeout_ms: u32) -> Result<Box<dyn Send + Sync>, VnCoreError> {
            let dir = crate::settings::local_dir()
                .ok_or_else(|| VnCoreError::Failure("no local data folder".to_owned()))?;
            std::fs::create_dir_all(&dir).map_err(|e| VnCoreError::Failure(e.to_string()))?;
            let file = File::options()
                .create(true)
                .truncate(false)
                .write(true)
                .open(dir.join(format!("{name}.lock")))
                .map_err(|e| VnCoreError::Failure(e.to_string()))?;
            let deadline = Instant::now() + Duration::from_millis(u64::from(timeout_ms));
            loop {
                match file.try_lock() {
                    Ok(()) => return Ok(Box::new(file)),
                    Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(TryLockError::WouldBlock) => {
                        return Err(VnCoreError::TimedOut("settings lock"));
                    }
                    Err(TryLockError::Error(e)) => return Err(VnCoreError::Failure(e.to_string())),
                }
            }
        }
    }

    pub struct Replacer;
    impl FileReplacer for Replacer {
        fn replace_file(&self, temp_source: &str, destination: &str) -> Result<(), VnCoreError> {
            std::fs::rename(temp_source, destination).map_err(|e| VnCoreError::Failure(e.to_string()))
        }

        fn replace_file_with_backup(
            &self,
            temp_source: &str,
            destination: &str,
            backup_destination: Option<&str>,
        ) -> Result<(), VnCoreError> {
            if let Some(backup) = backup_destination {
                match std::fs::copy(destination, backup) {
                    Ok(_) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(VnCoreError::Failure(e.to_string())),
                }
            }
            self.replace_file(temp_source, destination)
        }
    }

    pub struct StoreClock;
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    impl Clock for StoreClock {
        fn monotonic_ms(&self) -> u64 {
            let start: &Instant = &START;
            u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX)
        }

        fn utc_ticks(&self) -> i64 {
            const UNIX_EPOCH_TICKS: i64 = 621_355_968_000_000_000;
            let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
            i64::try_from(since.as_nanos() / 100)
                .unwrap_or(i64::MAX)
                .saturating_add(UNIX_EPOCH_TICKS)
        }
    }

    pub struct Inspector;
    impl FileReparseInspector for Inspector {
        fn inspect_entry(&self, path: &Path) -> Result<Option<FileEntryMeta>, VnCoreError> {
            const DIRECTORY: u32 = 0x10;
            const REPARSE_POINT: u32 = 0x400;
            const IO_REPARSE_TAG_SYMLINK: u32 = 0xA000_000C;
            let meta = match std::fs::symlink_metadata(path) {
                Ok(meta) => meta,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                Err(e) => return Err(VnCoreError::Failure(e.to_string())),
            };
            let is_link = meta.file_type().is_symlink();
            let mut attributes = if meta.is_dir() { DIRECTORY } else { 0 };
            if is_link {
                attributes |= REPARSE_POINT;
            }
            Ok(Some(FileEntryMeta {
                attributes,
                reparse_tag: if is_link { IO_REPARSE_TAG_SYMLINK } else { 0 },
            }))
        }
    }

    pub static PROTECTOR: Protector = Protector;
    pub static LOCK: Lock = Lock;
    pub static REPLACER: Replacer = Replacer;
    pub static CLOCK: StoreClock = StoreClock;
    pub static INSPECTOR: Inspector = Inspector;
}

#[cfg(not(windows))]
pub(super) use seams::{INSPECTOR, PROTECTOR};
#[cfg(not(windows))]
use seams::{CLOCK, LOCK, REPLACER};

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
    /// to `Presets\performance-user-backup.vns` next to it, as C# `PresetBackupDirectory`; they are
    /// written only when the previewed preset is saved ([`Self::commit_preset`]).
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
        let presets = core.preset_session_mut();
        presets.set_backup_path_override(backup.map(|p| p.to_string_lossy().into_owned()));
        presets.set_defer_backup_write(true);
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

    /// Records that a prepared preset is applied (in memory: the backup it captured waits for [`Self::flush_backup`]).
    pub fn commit_preset(&mut self, applied: &NotchSettings) {
        self.presets().commit_preset_applied(applied);
    }

    /// Prepares rolling back to the user backup, keeping live credentials.
    pub fn prepare_rollback(&mut self, current: &NotchSettings) -> PresetSessionState {
        self.presets().prepare_rollback(current, &PROTECTOR)
    }

    /// Records that a prepared rollback is applied (in memory).
    pub fn commit_rollback(&mut self, restored: &NotchSettings) {
        self.presets().commit_rollback_applied(restored);
    }

    /// Writes the user backup captured by the picks since the last save, if any.
    pub fn flush_backup(&mut self) {
        self.presets().flush_backup();
    }

    /// A copy of the preset selection state, to put back with [`Self::restore_presets`] when a previewed pick is
    /// discarded.
    pub fn presets_checkpoint(&mut self) -> PerformancePresetSession {
        self.presets().clone()
    }

    /// Puts back a [`Self::presets_checkpoint`], dropping picks made since and the backup they captured.
    pub fn restore_presets(&mut self, checkpoint: PerformancePresetSession) {
        *self.presets() = checkpoint;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn custom_setup() -> NotchSettings {
        NotchSettings {
            notch_style: "liquid-glass".to_owned(),
            animation_fps: 37,
            ..NotchSettings::default()
        }
    }

    #[test]
    fn a_previewed_preset_writes_its_backup_only_when_saved() {
        let dir = std::env::temp_dir().join(format!("vnotch-preset-pick-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let backup = dir.join("Presets").join(PRESET_BACKUP_FILE_NAME);
        let mut file = SettingsFile::open(&dir.join("settings.json")).unwrap();
        let setup = custom_setup();
        let before = file.preset_status(&setup).active_selection;

        let checkpoint = file.presets_checkpoint();
        let picked = file.prepare_preset(0, &setup).unwrap();
        assert!(picked.captured_backup && !backup.exists(), "a preview writes nothing");
        file.restore_presets(checkpoint);
        let reopened = file.preset_status(&setup);
        assert!(!backup.exists() && !reopened.has_user_backup, "discard leaves no backup");
        assert_eq!(reopened.active_selection, before, "discard leaves the selection as it was");

        let a = file.prepare_preset(0, &setup).unwrap().snapshot.unwrap();
        file.commit_preset(&a);
        let b = file.prepare_preset(1, &a).unwrap();
        assert!(!b.captured_backup, "a second pick keeps the first backup");
        let b = b.snapshot.unwrap();
        file.commit_preset(&b);
        assert!(!backup.exists(), "still only a preview");
        file.flush_backup();
        assert!(backup.exists(), "saving the preset writes the backup");
        assert_eq!(file.preset_status(&b).active_selection, 1);

        assert_ne!(b.animation_fps, 37, "the preset changed the setup");
        let mut reopened = SettingsFile::open(&dir.join("settings.json")).unwrap();
        let restored = reopened.prepare_rollback(&b).snapshot.unwrap();
        assert_eq!(restored.animation_fps, 37, "Restore brings back the setup from before the first pick");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
