//! Wireless devices read by the external `BatteryHub` app (2.4 GHz receivers and similar).
//!
//! `BatteryHub` is a separate program. This feed runs its `--json` mode as a child process every
//! [`REFRESH_INTERVAL`] while the Battery Hub page is shown, and parses the connected devices.
//! A missing or failing `BatteryHub` gives an empty list, logged once.

#[cfg(windows)]
use std::io::Read;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
use std::path::{Path, PathBuf};
#[cfg(windows)]
use std::process::{Child, Command, ExitStatus, Stdio};
#[cfg(windows)]
use std::ptr;
#[cfg(windows)]
use std::sync::mpsc;
#[cfg(windows)]
use std::sync::{Arc, Mutex};
#[cfg(windows)]
use std::thread::{self, Thread};
#[cfg(windows)]
use std::time::{Duration, Instant};

#[cfg(windows)]
use serde::Deserialize;
#[cfg(windows)]
use vnotch_core::setup::STARTUP_REGISTRY_PATH;
#[cfg(windows)]
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
#[cfg(windows)]
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
#[cfg(windows)]
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

#[cfg(windows)]
use crate::log;
#[cfg(windows)]
use crate::wide::wide;

/// Re-query interval while the Battery Hub page is shown.
#[cfg(windows)]
const REFRESH_INTERVAL: Duration = Duration::from_secs(30);
/// Longest time one `--json` run may take before it is killed.
#[cfg(windows)]
const QUERY_TIMEOUT: Duration = Duration::from_secs(10);
#[cfg(windows)]
const EXE_NAME: &str = "BatteryHub.exe";
#[cfg(windows)]
const FOLDER_NAME: &str = "BatteryHub";
/// The `HKCU` Run value `BatteryHub`'s installer sets to its own command.
#[cfg(windows)]
const RUN_VALUE: &str = "WirelessBattery";

/// A connected wireless device as `BatteryHub` reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WirelessDevice {
    /// Display name.
    pub name: String,
    /// Level `0..=100`, or `None` when `BatteryHub` reports none.
    pub percent: Option<u8>,
    /// Charging right now.
    pub charging: bool,
    /// Asleep: the level is the last one read.
    pub asleep: bool,
}

/// One object of the `--json` array; every field is optional so `BatteryHub` can add more.
#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
#[cfg(windows)]
struct Entry {
    name: String,
    percent: Option<i64>,
    charging: bool,
    asleep: bool,
    connected: bool,
}

/// Connected devices from `BatteryHub`'s `--json` output; garbage gives an empty list.
#[must_use]
#[cfg(windows)]
pub fn parse_devices(json: &str) -> Vec<WirelessDevice> {
    let Ok(entries) = serde_json::from_str::<Vec<Entry>>(json) else {
        return Vec::new();
    };
    entries
        .into_iter()
        .filter(|entry| entry.connected)
        .map(|entry| WirelessDevice {
            name: entry.name,
            percent: entry
                .percent
                .and_then(|p| u8::try_from(p).ok())
                .filter(|p| *p <= 100),
            charging: entry.charging,
            asleep: entry.asleep,
        })
        .collect()
}

/// Wireless devices from `BatteryHub`, refreshed on a worker thread while the Battery Hub page is shown.
#[cfg(windows)]
pub struct BatteryHubFeed {
    devices: Arc<Mutex<Vec<WirelessDevice>>>,
    wanted: Arc<Mutex<bool>>,
    worker: Thread,
}

#[cfg(windows)]
impl BatteryHubFeed {
    /// Starts the worker; it runs `BatteryHub` only while `wanted`.
    #[must_use]
    pub fn start(wanted: bool) -> Self {
        Self::spawn(wanted, false)
    }

    /// Like [`Self::start`], but the worker also reads once right away, so the first page open already has devices.
    /// Only the feed a page owns should prewarm: every prewarm runs `BatteryHub --json` once at launch.
    #[must_use]
    pub fn start_prewarmed(wanted: bool) -> Self {
        Self::spawn(wanted, true)
    }

    #[allow(
        clippy::fn_params_excessive_bools,
        reason = "private; the two public constructors name the second flag"
    )]
    fn spawn(wanted: bool, prewarm: bool) -> Self {
        let devices = Arc::new(Mutex::new(Vec::new()));
        let wanted = Arc::new(Mutex::new(wanted));
        let (worker_devices, worker_wanted) = (Arc::clone(&devices), Arc::clone(&wanted));
        let worker = thread::spawn(move || run_feed(&worker_devices, &worker_wanted, prewarm))
            .thread()
            .clone();
        Self {
            devices,
            wanted,
            worker,
        }
    }

    /// Starts or pauses the refresh loop when the Battery Hub page is shown or hidden.
    pub fn set_wanted(&self, wanted: bool) {
        let changed = self
            .wanted
            .lock()
            .is_ok_and(|mut current| std::mem::replace(&mut *current, wanted) != wanted);
        if changed {
            self.worker.unpark();
        }
    }

    /// The newest device list; empty until the first refresh.
    #[must_use]
    pub fn devices(&self) -> Vec<WirelessDevice> {
        self.devices
            .lock()
            .map_or_else(|_| Vec::new(), |d| d.clone())
    }
}

#[cfg(windows)]
fn run_feed(devices: &Mutex<Vec<WirelessDevice>>, wanted: &Mutex<bool>, prewarm: bool) {
    let mut last_error: Option<String> = None;
    let mut first = prewarm;
    loop {
        if !first && !wanted.lock().is_ok_and(|w| *w) {
            thread::park();
            continue;
        }
        first = false;
        let list = match refresh() {
            Ok(list) => {
                last_error = None;
                list
            }
            Err(message) => {
                if last_error.as_deref() != Some(message.as_str()) {
                    log::error("BATTERYHUB", &message);
                    last_error = Some(message);
                }
                Vec::new()
            }
        };
        publish_if_changed(devices, list);
        thread::park_timeout(REFRESH_INTERVAL);
    }
}

#[cfg(windows)]
fn publish_if_changed(devices: &Mutex<Vec<WirelessDevice>>, list: Vec<WirelessDevice>) {
    let Ok(mut current) = devices.lock() else {
        return;
    };
    if *current == list {
        return;
    }
    log::info("BATTERYHUB", &format!("devices={}", list.len()));
    *current = list;
}

#[cfg(windows)]
fn refresh() -> Result<Vec<WirelessDevice>, String> {
    let exe = find_exe().ok_or_else(|| format!("{EXE_NAME} not found"))?;
    query(&exe)
}

/// The first existing `BatteryHub`: beside V-Notch, the per-user and machine install folders, then the Run value.
#[cfg(windows)]
fn find_exe() -> Option<PathBuf> {
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(EXE_NAME)));
    let local = std::env::var_os("LOCALAPPDATA").map(|dir| {
        PathBuf::from(dir)
            .join("Programs")
            .join(FOLDER_NAME)
            .join(EXE_NAME)
    });
    let program = std::env::var_os("ProgramFiles")
        .map(|dir| PathBuf::from(dir).join(FOLDER_NAME).join(EXE_NAME));
    let run = run_value_command().and_then(|command| command_exe(&command));
    [beside, local, program, run]
        .into_iter()
        .flatten()
        .find(|path| path.is_file())
}

/// The `WirelessBattery` Run value as written, or `None` when it is missing.
#[cfg(windows)]
fn run_value_command() -> Option<String> {
    let key = wide(STARTUP_REGISTRY_PATH);
    let name = wide(RUN_VALUE);
    let mut buffer = [0u16; 1024];
    let mut bytes = u32::try_from(std::mem::size_of_val(&buffer)).ok()?;
    // SAFETY: both strings are NUL-terminated and outlive the call; `buffer` holds `bytes` bytes as the size says.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &raw mut bytes,
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    let len = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    Some(String::from_utf16_lossy(&buffer[..len]))
}

/// The program path of a Run command: the quoted part, or the first word when unquoted.
#[cfg(windows)]
fn command_exe(command: &str) -> Option<PathBuf> {
    let trimmed = command.trim();
    let exe = match trimmed.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next()?,
        None => trimmed.split_whitespace().next()?,
    };
    (!exe.is_empty()).then(|| PathBuf::from(exe))
}

/// Runs `exe --json` and parses its output; one [`QUERY_TIMEOUT`] deadline covers exit and output.
#[cfg(windows)]
fn query(exe: &Path) -> Result<Vec<WirelessDevice>, String> {
    query_within(exe, QUERY_TIMEOUT)
}

#[cfg(windows)]
fn query_within(exe: &Path, timeout: Duration) -> Result<Vec<WirelessDevice>, String> {
    let mut child = Command::new(exe)
        .arg("--json")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("BatteryHub start failed: {e}"))?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| "BatteryHub has no stdout".to_owned())?;
    let (sender, output) = mpsc::channel();
    thread::spawn(move || {
        let mut text = String::new();
        let _ = stdout.read_to_string(&mut text);
        let _ = sender.send(text);
    });
    let deadline = Instant::now() + timeout;
    let status = wait_exit(&mut child, deadline)?;
    let left = deadline.saturating_duration_since(Instant::now());
    match output.recv_timeout(left) {
        Ok(text) if status.success() => Ok(parse_devices(&text)),
        Ok(_) => Err(format!("BatteryHub --json exited with {status}")),
        Err(_) => Err("BatteryHub --json output timed out".to_owned()),
    }
}

/// Waits for `child` to exit by `deadline`; past it the child is killed and reaped.
#[cfg(windows)]
fn wait_exit(child: &mut Child, deadline: Instant) -> Result<ExitStatus, String> {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(5)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("BatteryHub --json timed out".to_owned());
            }
        }
    }
}

/// Prints the devices `BatteryHub` reports now (`cargo test -p vnotch-app batteryhub -- --ignored --nocapture`).
#[cfg(windows)]
#[test]
#[ignore = "needs BatteryHub.exe installed"]
fn lists_devices_of_the_installed_batteryhub() {
    use std::io::Write;
    let exe = find_exe().expect("BatteryHub.exe is installed");
    let devices = query(&exe).expect("BatteryHub --json runs");
    let mut out = std::io::stdout();
    for device in &devices {
        let _ = writeln!(out, "{device:?}");
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::{command_exe, parse_devices, query_within};
    use std::path::PathBuf;
    use std::time::Duration;

    const SAMPLE: &str = r#"[{"key":"aula:3554:FA09","name":"AULA wireless keyboard","via":"2.4 GHz receiver","kind":"keyboard","percent":100,"level":"","detail":"","charging":false,"asleep":false,"connected":true,"millivolts":0,"graceSec":1800},{"key":"logi:unit:82E7F43C","name":"Logitech Signature M650","via":"Logitech receiver","kind":"mouse","percent":95,"level":"","detail":"","charging":false,"asleep":false,"connected":true,"millivolts":0,"graceSec":1800}]"#;

    #[test]
    fn parses_the_sample_output() {
        let devices = parse_devices(SAMPLE);
        let got: Vec<_> = devices
            .iter()
            .map(|d| (d.name.as_str(), d.percent))
            .collect();
        assert_eq!(
            got,
            [
                ("AULA wireless keyboard", Some(100)),
                ("Logitech Signature M650", Some(95)),
            ]
        );
    }

    #[test]
    fn unknown_percent_is_none_and_flags_are_kept() {
        let json = r#"[{"name":"Mouse","connected":true,"percent":-1,"charging":true,"asleep":true},{"name":"Pad","connected":true}]"#;
        let devices = parse_devices(json);
        assert_eq!(devices[0].percent, None);
        assert!(devices[0].charging && devices[0].asleep);
        assert_eq!(devices[1].percent, None);
        assert!(!devices[1].charging && !devices[1].asleep);
    }

    #[test]
    fn disconnected_entries_are_skipped() {
        let json = r#"[{"name":"Old","connected":false,"percent":40},{"name":"Now","connected":true,"percent":40}]"#;
        let names: Vec<_> = parse_devices(json).into_iter().map(|d| d.name).collect();
        assert_eq!(names, ["Now"]);
    }

    #[test]
    fn garbage_gives_no_devices() {
        assert_eq!(parse_devices("BatteryHub: no devices"), []);
        assert_eq!(parse_devices(""), []);
        assert_eq!(parse_devices(r#"{"name":"not an array"}"#), []);
    }

    #[test]
    fn run_command_yields_its_program_path() {
        assert_eq!(
            command_exe(r#""C:\Apps\BatteryHub.exe" --hidden"#),
            Some(PathBuf::from(r"C:\Apps\BatteryHub.exe"))
        );
        assert_eq!(
            command_exe(r"C:\Apps\BatteryHub.exe --hidden"),
            Some(PathBuf::from(r"C:\Apps\BatteryHub.exe"))
        );
        assert_eq!(command_exe("   "), None);
    }

    fn script(name: &str, body: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("vnotch-bh-{}-{name}.cmd", std::process::id()));
        std::fs::write(&path, format!("@echo off\r\n{body}\r\n")).unwrap();
        path
    }

    #[test]
    fn query_reads_a_provider_that_exits() {
        let exe = script(
            "ok",
            r#"echo [{"name":"Pad","percent":50,"connected":true}]"#,
        );
        let got = query_within(&exe, Duration::from_secs(5)).unwrap();
        assert_eq!(got.len(), 1);
    }

    #[test]
    fn query_rejects_a_failing_provider() {
        let exe = script("fail", "echo []\r\nexit /b 3");
        assert!(query_within(&exe, Duration::from_secs(5)).is_err());
    }

    #[test]
    fn query_gives_up_on_a_provider_that_never_exits() {
        let exe = script("hang", "ping -n 6 127.0.0.1 >nul");
        let start = std::time::Instant::now();
        let err = query_within(&exe, Duration::from_millis(300)).unwrap_err();
        assert!(err.contains("timed out"), "{err}");
        assert!(start.elapsed() < Duration::from_secs(3));
    }
}

/// Wireless devices from `BatteryHub`, which runs only on Windows: the list stays empty here.
#[cfg(not(windows))]
pub struct BatteryHubFeed;

#[cfg(not(windows))]
impl BatteryHubFeed {
    /// No `BatteryHub` runs on this platform, so `_wanted` has no effect.
    #[must_use]
    pub fn start(_wanted: bool) -> Self {
        Self
    }

    /// Same as [`Self::start`] here.
    #[must_use]
    pub fn start_prewarmed(_wanted: bool) -> Self {
        Self
    }

    /// No refresh loop to start or pause here.
    pub fn set_wanted(&self, _wanted: bool) {}

    /// Always empty: no `BatteryHub` runs on this platform.
    #[must_use]
    pub fn devices(&self) -> Vec<WirelessDevice> {
        Vec::new()
    }
}
