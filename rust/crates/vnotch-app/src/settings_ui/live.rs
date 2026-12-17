//! The live settings: one loaded `NotchSettings` that every window reads, and the edit session of the
//! settings window. As in C# (`SettingsEditSession`), edits are previewed at once on every subscribed
//! window ([`preview`]), written by Apply/Save ([`apply`]) and undone when the window closes without
//! saving ([`revert`]).

use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, RwLock};

use vnotch_core::settings::model::NotchSettings;
use vnotch_core::settings::normalize::{normalize_process_priority, normalize_settings};
#[cfg(windows)]
use vnotch_core::settings::normalize::PRIORITY_HIGH;
use vnotch_core::settings::store::{PerformancePresetSession, PresetSessionState, SettingsEditSession};
use super::HWND;
#[cfg(windows)]
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, HIGH_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS, SetPriorityClass,
};
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
#[cfg(not(windows))]
const WM_APP: u32 = 0x8000;

use super::actions;
use super::store::SettingsFile;
use super::value;
use crate::{i18n, log, settings};

/// Posted to every subscribed window after the settings change; the window re-reads [`current`].
pub const SETTINGS_CHANGED: u32 = WM_APP + 3;

/// The navigation tabs the notch shows: `VisibleNavTabs` without `Camera` when `HideCamera` is set and without
/// `Controls` when `ModuleControls` is off. A list left with no tab shows `Media`, so the notch always has one.
#[must_use]
pub fn visible_nav_tabs(settings: &NotchSettings) -> String {
    let mut tabs = settings.visible_nav_tabs.clone();
    if settings.hide_camera {
        tabs = value::csv_with_token(&tabs, "Camera", false);
    }
    if !settings.module_controls {
        tabs = value::csv_with_token(&tabs, "Controls", false);
    }
    let known = super::edit::NAV_TABS
        .iter()
        .any(|(token, _)| value::csv_has_token(&tabs, token));
    if !known {
        tabs = value::csv_with_token(&tabs, "Media", true);
    }
    tabs
}

struct Live {
    file: Option<Mutex<SettingsFile>>,
    current: RwLock<Arc<NotchSettings>>,
    session: Mutex<Option<SettingsEditSession>>,
    preset_pick: Mutex<Option<PresetPick>>,
    subscribers: Mutex<Vec<isize>>,
}

/// Performance presets picked in the open settings window since the last save. Picks are recorded in the store at
/// once (so a second pick knows the first one); the next [`apply`] writes their backup, [`revert`] undoes them.
struct PresetPick {
    /// The preset selection before the first unsaved pick.
    checkpoint: PerformancePresetSession,
}

static LIVE: OnceLock<Live> = OnceLock::new();

/// Loads `settings.json` (defaults when it cannot be used) and makes it the live settings.
/// Returns a line describing where the settings came from, for the log.
pub fn init() -> String {
    let (file, settings, how) = open_and_load();
    apply_priority(&settings);
    crate::theme::set_theme(&settings.theme);
    apply_accent(&settings.accent_color);
    i18n::init(&settings.language);
    let live = Live {
        file,
        current: RwLock::new(Arc::new(settings)),
        session: Mutex::new(None),
        preset_pick: Mutex::new(None),
        subscribers: Mutex::new(Vec::new()),
    };
    let _ = LIVE.set(live);
    how
}

fn open_and_load() -> (Option<Mutex<SettingsFile>>, NotchSettings, String) {
    let Some(path) = settings::settings_path() else {
        return (
            None,
            NotchSettings::default(),
            "APPDATA unset; defaults (not saved)".to_owned(),
        );
    };
    match SettingsFile::open(&path) {
        Ok(mut file) => {
            let loaded = file.load();
            for warning in &loaded.warnings {
                log::error("SETTINGS", warning);
            }
            let mut settings = loaded.settings;
            normalize_settings(&mut settings);
            (
                Some(Mutex::new(file)),
                settings,
                format!("loaded {}", path.display()),
            )
        }
        Err(e) => (
            None,
            NotchSettings::default(),
            format!("settings store unavailable ({e}); defaults (not saved)"),
        ),
    }
}

/// The current settings. Before [`init`] this is the defaults.
#[must_use]
pub fn current() -> Arc<NotchSettings> {
    LIVE.get().map_or_else(
        || Arc::new(NotchSettings::default()),
        |live| Arc::clone(&live.current.read().unwrap_or_else(PoisonError::into_inner)),
    )
}

/// Asks the window `hwnd` to be sent [`SETTINGS_CHANGED`] after every change.
pub fn subscribe(hwnd: HWND) {
    if let Some(live) = LIVE.get() {
        lock(&live.subscribers).push(hwnd as isize);
    }
}

/// Sends [`SETTINGS_CHANGED`] to the subscribers without a settings change, for state the settings depend on that
/// changed elsewhere (a feature finished installing, so its shortcut must be registered).
pub fn refresh_subscribers() {
    if let Some(live) = LIVE.get() {
        notify(live);
    }
}

/// Starts an edit session over the current settings and returns the settings to edit. `AutoStart`
/// reflects the real startup registration, as C# `IsAutoStartEnabled` does.
pub fn begin_session() -> NotchSettings {
    let mut draft = (*current()).clone();
    draft.auto_start = actions::is_auto_start_enabled();
    if let Some(live) = LIVE.get() {
        // The live settings must agree with the draft, or Save would re-register startup against what
        // the switch showed and a change from another window would flip the switch back.
        let mut current = live.current.write().unwrap_or_else(PoisonError::into_inner);
        if current.auto_start != draft.auto_start {
            *current = Arc::new(draft.clone());
        }
        drop(current);
        *lock(&live.session) = Some(SettingsEditSession::new(&draft));
    }
    draft
}

/// The committed settings of the open session (the live settings without a session).
#[must_use]
pub fn baseline() -> NotchSettings {
    LIVE.get()
        .and_then(|live| {
            lock(&live.session)
                .as_ref()
                .map(SettingsEditSession::baseline)
        })
        .unwrap_or_else(|| (*current()).clone())
}

/// Normalizes `next`, makes it the live settings and notifies subscribers when it changed.
/// Returns the normalized settings and whether anything changed.
pub fn preview(next: &NotchSettings) -> (NotchSettings, bool) {
    let mut next = next.clone();
    normalize_settings(&mut next);
    let Some(live) = LIVE.get() else {
        return (next, false);
    };
    let before = current();
    if next.value_equals(&before) {
        return (next, false);
    }
    if let Some(session) = lock(&live.session).as_mut() {
        session.preview(&next);
    }
    apply_effects(&before, &next);
    if let Some(file) = &live.file {
        lock(file).preset_notify(&next);
    }
    *live.current.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(next.clone());
    notify(live);
    (next, true)
}

/// Writes the live settings to `settings.json`, applies the startup registration and makes them the
/// session's committed settings (C# `SettingsApplicationService.ApplyAsync` + `Commit`).
///
/// # Errors
/// Returns a message when the file cannot be written; the startup change is rolled back then.
pub fn apply() -> Result<(), String> {
    let Some(live) = LIVE.get() else {
        return Ok(());
    };
    let snapshot = current();
    let previous_startup = actions::is_auto_start_enabled();
    let startup_changed = previous_startup != snapshot.auto_start;
    if startup_changed {
        actions::set_auto_start(snapshot.auto_start)?;
    }
    let saved = live.file.as_ref().map_or_else(
        || Err("settings file unavailable; changes last only for this session".to_owned()),
        |file| lock(file).save(&snapshot),
    );
    if let Err(e) = saved {
        if startup_changed && let Err(rollback) = actions::set_auto_start(previous_startup) {
            log::error("SETTINGS", &format!("startup rollback failed: {rollback}"));
        }
        log::error("SETTINGS", &format!("save failed: {e}"));
        return Err(e);
    }
    if let Some(session) = lock(&live.session).as_mut() {
        session.commit(&snapshot);
    }
    let picked = lock(&live.preset_pick).take().is_some();
    if picked && let Some(file) = &live.file {
        lock(file).flush_backup();
    }
    log::info("SETTINGS", "saved");
    // The committed settings changed, which gates what the monitors may query: tell the windows.
    republish(live);
    notify(live);
    Ok(())
}

/// Applies a change made outside the settings window (tray command, shortcut, dragging the notch) and saves it.
/// While the settings window has unsaved previews open, only the change is saved on top of the committed settings, so
/// closing that window still reverts the previews. `change` runs on both snapshots and must set values, not toggle.
///
/// # Errors
/// Returns a message when the file cannot be written.
pub fn apply_change(change: impl Fn(&mut NotchSettings)) -> Result<(), String> {
    let mut next = (*current()).clone();
    change(&mut next);
    preview(&next);
    let Some(live) = LIVE.get() else {
        return Ok(());
    };
    let Some(mut committed) = lock(&live.session)
        .as_ref()
        .map(SettingsEditSession::baseline)
    else {
        return apply();
    };
    change(&mut committed);
    normalize_settings(&mut committed);
    let saved = live.file.as_ref().map_or_else(
        || Err("settings file unavailable; changes last only for this session".to_owned()),
        |file| lock(file).save(&committed),
    );
    if let Err(e) = saved {
        log::error("SETTINGS", &format!("save failed: {e}"));
        return Err(e);
    }
    if let Some(session) = lock(&live.session).as_mut() {
        session.commit(&committed);
    }
    republish(live);
    notify(live);
    Ok(())
}

/// Puts the session's committed settings back live (the window closed without saving).
pub fn revert() {
    let Some(live) = LIVE.get() else {
        return;
    };
    let pick = lock(&live.preset_pick).take();
    if let (Some(pick), Some(file)) = (pick, &live.file) {
        lock(file).restore_presets(pick.checkpoint);
    }
    let baseline = lock(&live.session)
        .as_mut()
        .map(SettingsEditSession::revert);
    if let Some(baseline) = baseline {
        preview(&baseline);
    }
}

/// Ends the edit session (the window closed).
pub fn end_session() {
    if let Some(live) = LIVE.get() {
        *lock(&live.session) = None;
    }
}

/// Runs `f` on the store's performance-preset session; `None` when the store is unavailable.
fn with_store<R>(f: impl FnOnce(&mut SettingsFile) -> R) -> Option<R> {
    LIVE.get()?.file.as_ref().map(|file| f(&mut lock(file)))
}

/// Prepares performance preset `id` (`-2` = the user backup) over `draft` for a preview. The selection and any backup
/// it captures are kept only when the edit is saved; `None` when the store is unavailable or `id` is invalid.
pub fn prepare_preset(id: i32, draft: &NotchSettings) -> Option<PresetSessionState> {
    let live = LIVE.get()?;
    let mut file = lock(live.file.as_ref()?);
    lock(&live.preset_pick).get_or_insert_with(|| PresetPick {
        checkpoint: file.presets_checkpoint(),
    });
    if id == -2 {
        Some(file.prepare_rollback(draft))
    } else {
        file.prepare_preset(id, draft).ok()
    }
}

/// Records `previewed`, the live settings the pick prepared last produced, as the applied preset (or restored backup).
pub fn stage_preset(previewed: &NotchSettings, rollback: bool) {
    with_store(|file| {
        if rollback {
            file.commit_rollback(previewed);
        } else {
            file.commit_preset(previewed);
        }
    });
}

/// The preset selection state for `snapshot` (custom when the store is unavailable).
#[must_use]
pub fn preset_status(snapshot: &NotchSettings) -> Option<PresetSessionState> {
    with_store(|file| file.preset_status(snapshot))
}

/// Swaps in a fresh `Arc` of the same values: consumers that cache by `Arc::ptr_eq` re-read the committed
/// baseline (what gates the monitors) after a save, which changes no live value.
fn republish(live: &Live) {
    let mut current = live.current.write().unwrap_or_else(PoisonError::into_inner);
    *current = Arc::new((**current).clone());
}

#[cfg(windows)]
fn notify(live: &Live) {
    for &hwnd in lock(&live.subscribers).iter() {
        // SAFETY: a stale window handle makes PostMessageW fail harmlessly; it is never dereferenced.
        unsafe {
            PostMessageW(hwnd as HWND, SETTINGS_CHANGED, 0, 0);
        }
    }
}

#[cfg(not(windows))]
fn notify(_live: &Live) {}

/// Process-wide effects of a change that C# applies immediately on preview: language, process
/// priority and the per-app GPU preference.
fn apply_effects(before: &NotchSettings, next: &NotchSettings) {
    if next.theme != before.theme {
        crate::theme::set_theme(&next.theme);
    }
    if next.accent_color != before.accent_color {
        apply_accent(&next.accent_color);
    }
    if next.language != before.language {
        i18n::init(&next.language);
    }
    if normalize_process_priority(&next.process_priority)
        != normalize_process_priority(&before.process_priority)
    {
        apply_priority(next);
    }
    let gpu = actions::effective_gpu_preference(next);
    if gpu != actions::effective_gpu_preference(before) {
        actions::apply_gpu_preference(gpu);
    }
}

/// Applies the accent swatch `id` to the notch pages; the default swatch keeps the Island periwinkle.
fn apply_accent(id: &str) {
    // An id that is no swatch (hand-edited file) is the default, as `accent_index` reads it.
    let index = super::edit::accent_index(id);
    let rgb = (index != 0).then(|| super::edit::ACCENTS[index].1);
    crate::theme::set_accent(rgb);
}

/// Sets the process priority class from `ProcessPriority` (C# `ProcessPriorityPolicy.Apply`).
#[cfg(windows)]
fn apply_priority(settings: &NotchSettings) {
    let high = normalize_process_priority(&settings.process_priority) == PRIORITY_HIGH;
    let class = if high {
        HIGH_PRIORITY_CLASS
    } else {
        NORMAL_PRIORITY_CLASS
    };
    // SAFETY: the current-process pseudo-handle is valid for the call.
    let applied = unsafe { SetPriorityClass(GetCurrentProcess(), class) } != 0;
    let name = if high { "High" } else { "Normal" };
    if applied {
        log::info("SETTINGS", &format!("process priority {name}"));
    } else {
        log::error("SETTINGS", &format!("process priority {name} not applied"));
    }
}

/// The Linux build has no process-priority control here; the setting is stored and not applied.
#[cfg(not(windows))]
fn apply_priority(_settings: &NotchSettings) {}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}
