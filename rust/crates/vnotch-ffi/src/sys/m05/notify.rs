//! Windows toast listener and app activation for the notch (C# `AppNotificationService` and its
//! `NotificationMonitorHandle` native host).
//!
//! A worker thread asks `UserNotificationListener` for access, remembers the toasts already on screen, then
//! polls the toast list. Each new toast runs through [`vnotch_core::notify::ToastFilter`]; accepted toasts queue
//! with their logo bytes for the app to draw.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use vnotch_core::notify::{Accepted, RawToast, ToastFilter};
use windows::Foundation::{DateTime, Size};
use windows::Storage::Streams::{DataReader, IInputStream, IRandomAccessStream};
use windows::UI::Notifications::Management::{
    UserNotificationListener, UserNotificationListenerAccessStatus,
};
use windows::UI::Notifications::{KnownNotificationBindings, NotificationKinds, UserNotification};
use windows::Win32::System::Com::{
    CLSCTX_LOCAL_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::UI::Shell::{
    AO_NONE, ApplicationActivationManager, IApplicationActivationManager,
};
use windows::core::{HSTRING, Interface};
use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, IsIconic, IsWindowVisible, SW_RESTORE,
    SetForegroundWindow, ShowWindow,
};
use windows_sys::core::BOOL;

/// How often the listener is polled (`PeriodicTimer(1100 ms)`).
const POLL_INTERVAL: Duration = Duration::from_millis(1_100);
/// Accepted toasts kept while nobody drains them.
const PENDING_CAP: usize = 32;
/// Logo size requested from the shell, in pixels.
const LOGO_PX: f32 = 64.0;
/// Offset between the Windows (1601) and Unix (1970) epochs, in milliseconds.
const EPOCH_OFFSET_MS: i64 = 11_644_473_600_000;
/// Largest app path read for activation, in UTF-16 units.
const PATH_CAP: usize = 1_024;

/// An accepted toast, ready to draw.
#[derive(Debug, Clone)]
pub struct MonitoredToast {
    /// The filtered text.
    pub accepted: Accepted,
    /// Application user model ID or executable path, for activation.
    pub app_id: String,
    /// The encoded logo image (PNG, JPEG, BMP, ICO...), when the shell provided one.
    pub logo: Option<Vec<u8>>,
}

#[derive(Debug, Default)]
struct Shared {
    enabled: AtomicBool,
    filter: Mutex<ToastFilter>,
    pending: Mutex<VecDeque<MonitoredToast>>,
    status: Mutex<Option<String>>,
}

/// The toast listener. Its worker thread lives for the whole process.
#[derive(Debug, Clone)]
pub struct NotificationMonitor {
    shared: Arc<Shared>,
}

impl NotificationMonitor {
    /// Starts the listener thread. It polls only while `enabled`.
    #[must_use]
    pub fn start(enabled: bool) -> Self {
        let shared = Arc::new(Shared::default());
        shared.enabled.store(enabled, Ordering::Release);
        let worker = Arc::clone(&shared);
        thread::spawn(move || run(&worker));
        Self { shared }
    }

    /// Starts or pauses polling (C# `_isEnabledCheck`, the Show system notifications setting).
    pub fn set_enabled(&self, enabled: bool) {
        self.shared.enabled.store(enabled, Ordering::Release);
    }

    /// Takes the toasts accepted since the last call, oldest first.
    #[must_use]
    pub fn take_pending(&self) -> Vec<MonitoredToast> {
        lock(&self.shared.pending).drain(..).collect()
    }

    /// Why the listener stopped or has no access, once it has; `None` while it works.
    #[must_use]
    pub fn status(&self) -> Option<String> {
        lock(&self.shared.status).clone()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn set_status(shared: &Shared, message: String) {
    *lock(&shared.status) = Some(message);
}

fn run(shared: &Shared) {
    let _com = ComGuard::enter();
    if let Err(error) = listen(shared) {
        set_status(shared, format!("listener failed: {error}"));
    }
}

fn listen(shared: &Shared) -> windows::core::Result<()> {
    let listener = UserNotificationListener::Current()?;
    let access = listener.RequestAccessAsync()?.join()?;
    if access != UserNotificationListenerAccessStatus::Allowed {
        set_status(shared, format!("access status {}", access.0));
        return Ok(());
    }
    seed_existing(&listener, shared);
    loop {
        if shared.enabled.load(Ordering::Acquire) {
            // A transient WinRT error skips this tick; the next poll retries.
            let _ = poll(&listener, shared);
        }
        thread::sleep(POLL_INTERVAL);
    }
}

/// Remembers the toasts already in the notification centre so they never show (C# `SeedInitialNotificationsAsync`).
fn seed_existing(listener: &UserNotificationListener, shared: &Shared) {
    let Ok(list) = listener
        .GetNotificationsAsync(NotificationKinds::Toast)
        .and_then(|op| op.join())
    else {
        return;
    };
    let Ok(count) = list.Size() else {
        return;
    };
    let mut filter = lock(&shared.filter);
    for i in 0..count {
        if let Ok(note) = list.GetAt(i)
            && let (Ok(id), Ok(time)) = (note.Id(), note.CreationTime())
        {
            filter.seed(id, unix_ms(time));
        }
    }
}

/// One poll: every toast in the centre runs through the filter; accepted ones queue for the app.
fn poll(listener: &UserNotificationListener, shared: &Shared) -> windows::core::Result<()> {
    let list = listener
        .GetNotificationsAsync(NotificationKinds::Toast)?
        .join()?;
    let now = unix_ms_now();
    for i in 0..list.Size()? {
        let note = list.GetAt(i)?;
        // Toasts already seen come back on every poll; skipping them before the WinRT text reads is the same result.
        if note.Id().is_ok_and(|id| lock(&shared.filter).has_seen(id)) {
            continue;
        }
        let Ok(toast) = read_toast(&note) else {
            continue;
        };
        let accepted = lock(&shared.filter).evaluate(&toast, now);
        if let Some(accepted) = accepted {
            let logo = read_logo(&note);
            push_pending(
                shared,
                MonitoredToast {
                    accepted,
                    app_id: toast.app_id,
                    logo,
                },
            );
        }
    }
    Ok(())
}

fn push_pending(shared: &Shared, toast: MonitoredToast) {
    let mut pending = lock(&shared.pending);
    if pending.len() >= PENDING_CAP {
        pending.pop_front();
    }
    pending.push_back(toast);
}

fn read_toast(note: &UserNotification) -> windows::core::Result<RawToast> {
    let (app_id, app_name) = app_identity(note);
    let (title, body) = toast_texts(note)?;
    Ok(RawToast {
        id: note.Id()?,
        creation_unix_ms: unix_ms(note.CreationTime()?),
        app_id,
        app_name,
        title,
        body,
    })
}

/// The sending app's user model ID and display name; empty when the toast does not say.
fn app_identity(note: &UserNotification) -> (String, String) {
    let Ok(info) = note.AppInfo() else {
        return (String::new(), String::new());
    };
    let app_id = info
        .AppUserModelId()
        .map_or_else(|_| String::new(), |id| id.to_string());
    let name = info
        .DisplayInfo()
        .and_then(|display| display.DisplayName())
        .map_or_else(|_| String::new(), |name| name.to_string());
    (app_id, name)
}

/// Title and body from the generic toast binding. The title is the first text line; the body is the second line,
/// or the second and third lines together (C# `TryExtractNotificationAsync`).
fn toast_texts(note: &UserNotification) -> windows::core::Result<(String, String)> {
    let binding_name = KnownNotificationBindings::ToastGeneric()?;
    let binding = note.Notification()?.Visual()?.GetBinding(&binding_name)?;
    let elements = binding.GetTextElements()?;
    let mut lines = Vec::new();
    for i in 0..elements.Size()? {
        lines.push(elements.GetAt(i)?.Text()?.to_string());
    }
    let title = lines.first().cloned().unwrap_or_default();
    let body = match lines.as_slice() {
        [_, only] => only.clone(),
        [_, first, second, ..] => join_two(first, second),
        _ => String::new(),
    };
    Ok((title, body))
}

fn join_two(first: &str, second: &str) -> String {
    match (first.is_empty(), second.is_empty()) {
        (true, _) => second.to_owned(),
        (_, true) => first.to_owned(),
        _ => format!("{first}\n{second}"),
    }
}

/// The encoded logo of the sending app at [`LOGO_PX`], or `None` when the shell has none.
fn read_logo(note: &UserNotification) -> Option<Vec<u8>> {
    let display = note.AppInfo().ok()?.DisplayInfo().ok()?;
    let reference = display
        .GetLogo(Size {
            Width: LOGO_PX,
            Height: LOGO_PX,
        })
        .ok()?;
    let stream = reference.OpenReadAsync().ok()?.join().ok()?;
    let size = stream.cast::<IRandomAccessStream>().ok()?.Size().ok()?;
    let len = usize::try_from(size).ok().filter(|len| *len > 0)?;
    let input: IInputStream = stream.cast().ok()?;
    let reader = DataReader::CreateDataReader(&input).ok()?;
    reader
        .LoadAsync(u32::try_from(len).ok()?)
        .ok()?
        .join()
        .ok()?;
    let mut bytes = vec![0u8; len];
    reader.ReadBytes(&mut bytes).ok()?;
    Some(bytes)
}

/// Windows time (100 ns ticks since 1601) to Unix milliseconds.
const fn unix_ms(time: DateTime) -> i64 {
    time.UniversalTime / 10_000 - EPOCH_OFFSET_MS
}

fn unix_ms_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(0)
}

/// Brings the app that sent a toast to the front (C# `TryActivateApp`). Packaged apps activate by their user model
/// ID; desktop apps by a visible window of the executable named by `app_id`. Returns whether it activated.
#[must_use]
pub fn activate_app(app_id: &str) -> bool {
    let _com = ComGuard::enter();
    if !app_id.contains(['\\', '/']) && activate_packaged(app_id) {
        return true;
    }
    focus_executable_window(app_id)
}

fn activate_packaged(aumid: &str) -> bool {
    let id = HSTRING::from(aumid);
    // SAFETY: COM is initialised on this thread by `ComGuard`; the class and interface are the shell's documented
    // activation manager and both string arguments are live for the call.
    unsafe {
        let Ok(manager) = CoCreateInstance::<_, IApplicationActivationManager>(
            &ApplicationActivationManager,
            None,
            CLSCTX_LOCAL_SERVER,
        ) else {
            return false;
        };
        manager
            .ActivateApplication(&id, &HSTRING::new(), AO_NONE)
            .is_ok()
    }
}

/// Restores and focuses the first visible window of the executable at `path`.
fn focus_executable_window(path: &str) -> bool {
    if !path.contains(['\\', '/']) {
        return false;
    }
    let mut search = WindowSearch {
        path,
        found: std::ptr::null_mut(),
    };
    // SAFETY: `search` outlives the call, and `visit` only reads it through the `LPARAM` it is given.
    unsafe {
        EnumWindows(Some(visit), (&raw mut search) as LPARAM);
    }
    if search.found.is_null() {
        return false;
    }
    let window = search.found;
    // SAFETY: `window` was reported visible by `EnumWindows` a moment ago.
    unsafe {
        if IsIconic(window) != 0 {
            ShowWindow(window, SW_RESTORE);
        }
        SetForegroundWindow(window) != 0
    }
}

struct WindowSearch<'a> {
    path: &'a str,
    found: HWND,
}

unsafe extern "system" fn visit(window: HWND, lparam: LPARAM) -> BOOL {
    // SAFETY: `lparam` is the `WindowSearch` pointer that `focus_executable_window` passed to `EnumWindows`.
    let search = unsafe { &mut *(lparam as *mut WindowSearch<'_>) };
    // SAFETY: `window` is a handle `EnumWindows` just supplied.
    if unsafe { IsWindowVisible(window) } == 0 {
        return 1;
    }
    if process_image(window).is_some_and(|image| image.eq_ignore_ascii_case(search.path)) {
        search.found = window;
        return 0;
    }
    1
}

/// Full path of the executable that owns `window`.
fn process_image(window: HWND) -> Option<String> {
    let mut pid = 0u32;
    // SAFETY: `pid` is a live out-parameter.
    unsafe { GetWindowThreadProcessId(window, &raw mut pid) };
    // SAFETY: a plain query handle; it is closed below.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return None;
    }
    let mut buffer = [0u16; PATH_CAP];
    let mut len = u32::try_from(PATH_CAP).ok()?;
    // SAFETY: `buffer` and `len` are live for the call and `len` gives the buffer size.
    let ok = unsafe { QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &raw mut len) };
    // SAFETY: `process` was opened above and is closed exactly once.
    unsafe { CloseHandle(process) };
    if ok == 0 {
        return None;
    }
    String::from_utf16(&buffer[..usize::try_from(len).ok()?]).ok()
}

/// `CoInitializeEx` for the calling thread, undone on drop when it succeeded.
struct ComGuard(bool);

impl ComGuard {
    fn enter() -> Self {
        // SAFETY: plain apartment initialisation with no reserved argument; undone by `Drop` on success.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        Self(hr.is_ok())
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: balances the successful `CoInitializeEx` in `enter` on this same thread.
            unsafe { CoUninitialize() };
        }
    }
}
