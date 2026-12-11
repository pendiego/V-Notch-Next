//! Command-line routing and hand-off: which window a launch opens, the sibling uninstaller, and how
//! a second launch passes its arguments to the shell that is already running.

use std::process::{Command, ExitCode};
#[cfg(windows)]
use std::ptr::null;

use vnotch_core::setup::UNINSTALLER_EXE_NAME;
use vnotch_core::setup::cli::{CliMode, CliParsedArgs, parse_cli_full};
#[cfg(windows)]
use windows_sys::Win32::Foundation::{LPARAM, WPARAM};
#[cfg(windows)]
use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, FindWindowW, HWND_MESSAGE, SendMessageW, WM_COPYDATA,
};

#[cfg(windows)]
use crate::notch::CLASS_NAME;
#[cfg(windows)]
use crate::wide::wide;
#[cfg(windows)]
use crate::log;
#[cfg(windows)]
use crate::changelog_window;

/// Flag that opens the What's new window; honoured on a fresh launch and in a forwarded one.
pub const WHATS_NEW_FLAG: &str = "--whats-new";
/// `dwData` tag that marks a `WM_COPYDATA` message as a forwarded launch.
#[cfg(windows)]
const FORWARD_TAG: usize = 0x564E_4C41;

/// Options of a shell launch.
pub struct ShellLaunch {
    /// Open the What's New window after startup.
    pub whats_new: bool,
    /// Keep retrying the single-instance check while a previous shell exits (`--restart`).
    pub wait_for_previous: bool,
}

/// What this process should do after parsing its command line.
pub enum Launch {
    /// The notch shell.
    Shell(ShellLaunch),
    /// Setup wizard or silent auto-update, with the parsed options.
    Setup(CliParsedArgs),
    /// Hand off to the standalone uninstaller.
    Uninstall,
    /// A legacy helper that the native shell does not provide; the message says why.
    Unsupported(&'static str),
}

/// Maps the arguments (without the program name) to a [`Launch`].
#[must_use]
pub fn route(args: &[String]) -> Launch {
    let exe = std::env::current_exe()
        .ok()
        .map(|p| p.to_string_lossy().into_owned());
    let parsed = parse_cli_full(args, exe.as_deref());
    let whats_new = args.iter().any(|a| a == WHATS_NEW_FLAG);
    match parsed.mode {
        CliMode::Setup | CliMode::AutoUpdate => Launch::Setup(parsed),
        CliMode::Uninstall => Launch::Uninstall,
        CliMode::PreviewQuota => {
            Launch::Unsupported("--preview-quota is not provided by the native shell")
        }
        CliMode::MainApp => Launch::Shell(ShellLaunch {
            whats_new,
            wait_for_previous: false,
        }),
        CliMode::Restart => Launch::Shell(ShellLaunch {
            whats_new,
            wait_for_previous: true,
        }),
    }
}

/// Starts the standalone uninstaller next to this executable with the same arguments.
pub fn run_uninstaller(args: &[String]) -> ExitCode {
    let Ok(exe) = std::env::current_exe() else {
        return ExitCode::from(1);
    };
    match Command::new(exe.with_file_name(UNINSTALLER_EXE_NAME))
        .args(args)
        .spawn()
    {
        Ok(_) => ExitCode::SUCCESS,
        Err(_) => ExitCode::from(1),
    }
}

/// Sends `args` to the running shell: the legacy notch window, else the settings host message window the Slint notch's
/// shell runs; returns whether a shell accepted them.
#[must_use]
#[cfg(windows)]
pub fn forward_to_running_shell(args: &[String]) -> bool {
    let class = wide(CLASS_NAME);
    let host = wide(crate::settings_ui::HOST_CLASS);
    // SAFETY: both class names are NUL-terminated and outlive the calls; a null window name matches any title.
    let hwnd = unsafe {
        let notch = FindWindowW(class.as_ptr(), null());
        if notch.is_null() {
            FindWindowExW(HWND_MESSAGE, std::ptr::null_mut(), host.as_ptr(), null())
        } else {
            notch
        }
    };
    if hwnd.is_null() {
        return false;
    }
    let payload = wide(&args.join("\n"));
    let data = COPYDATASTRUCT {
        dwData: FORWARD_TAG,
        cbData: (payload.len() * std::mem::size_of::<u16>()) as u32,
        lpData: payload.as_ptr().cast_mut().cast(),
    };
    // SAFETY: `data` and `payload` outlive this synchronous send; the receiver copies what it keeps.
    let accepted =
        unsafe { SendMessageW(hwnd, WM_COPYDATA, 0 as WPARAM, &raw const data as LPARAM) };
    accepted != 0
}

/// Handles a forwarded launch in the running shell: logs it and runs the requested action.
///
/// # Safety
/// `lp` must be the `COPYDATASTRUCT` pointer that Win32 passed with `WM_COPYDATA` on this thread.
#[cfg(windows)]
pub unsafe fn handle_forwarded(lp: LPARAM) -> bool {
    // SAFETY: forwarded caller contract; the struct stays valid for the duration of the message.
    let Some(args) = (unsafe { received_args(lp) }) else {
        return false;
    };
    log::info("CLI", &format!("forwarded launch: {}", args.join(" ")));
    if args.iter().any(|a| a == WHATS_NEW_FLAG)
        && let Err(e) = changelog_window::open()
    {
        log::error("CLI", &format!("what's new window: {e}"));
    }
    true
}

/// Linux stub: forwarded launches arrive as `WM_COPYDATA`, which exists only on Windows.
///
/// # Safety
/// Never dereferences `lp`.
#[cfg(not(windows))]
pub unsafe fn handle_forwarded(_lp: isize) -> bool {
    false
}

/// # Safety
/// `lp` must be the `COPYDATASTRUCT` pointer that Win32 passed with `WM_COPYDATA` on this thread.
#[cfg(windows)]
unsafe fn received_args(lp: LPARAM) -> Option<Vec<String>> {
    // SAFETY: forwarded caller contract; a null pointer is rejected by `as_ref`.
    let data = unsafe { (lp as *const COPYDATASTRUCT).as_ref() }?;
    if data.dwData != FORWARD_TAG || data.lpData.is_null() {
        return None;
    }
    let units = usize::try_from(data.cbData).ok()? / std::mem::size_of::<u16>();
    // SAFETY: Win32 keeps `cbData` bytes at `lpData` valid for the duration of the message.
    let slice = unsafe { std::slice::from_raw_parts(data.lpData.cast::<u16>(), units) };
    let text = String::from_utf16_lossy(slice);
    Some(
        text.trim_end_matches('\0')
            .split('\n')
            .map(str::to_owned)
            .collect(),
    )
}
