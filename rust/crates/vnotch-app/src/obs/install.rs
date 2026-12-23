//! Detecting OBS Studio, finding its config file, turning on its WebSocket server and opening the app.

use std::path::{Path, PathBuf};

use vnotch_core::pill_status::obs;

/// Whether OBS Studio is running. Outside Windows there is no process check, so a session is always tried.
#[must_use]
pub fn running() -> bool {
    cfg!(not(windows)) || crate::process::running("obs64.exe")
}

/// OBS's obs-websocket `config.json`, under `%APPDATA%\obs-studio\plugin_config\obs-websocket`.
#[must_use]
pub fn config_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(PathBuf::from).map(|dir| {
        dir.join("obs-studio")
            .join("plugin_config")
            .join("obs-websocket")
            .join("config.json")
    })
}

/// OBS Studio's executable: the HKLM install path, `%ProgramFiles%\obs-studio`, or a Steam library, each with
/// `bin\64bit\obs64.exe`.
#[cfg(windows)]
#[must_use]
pub fn executable() -> Option<PathBuf> {
    use windows_sys::Win32::System::Registry::HKEY_LOCAL_MACHINE;

    let mut roots = Vec::new();
    if let Some(path) = crate::pill_status::steam::read_registry_string(
        HKEY_LOCAL_MACHINE,
        r"SOFTWARE\OBS Studio",
        "",
    )
    .filter(|path| !path.is_empty())
    {
        roots.push(PathBuf::from(path));
    }
    if let Some(program_files) = std::env::var_os("ProgramFiles") {
        roots.push(PathBuf::from(program_files).join("obs-studio"));
    }
    for library in crate::pill_status::steam::libraries() {
        roots.push(
            library
                .join("steamapps")
                .join("common")
                .join("OBS Studio"),
        );
    }
    roots
        .into_iter()
        .map(|root| root.join("bin").join("64bit").join("obs64.exe"))
        .find(|exe| exe.is_file())
}

/// OBS Studio is only located on Windows.
#[cfg(not(windows))]
#[must_use]
pub fn executable() -> Option<PathBuf> {
    None
}

/// Turns on the OBS WebSocket server in its config file.
///
/// # Errors
/// Returns why the config file could not be updated.
pub fn enable() -> Result<(), String> {
    let path = config_path()
        .ok_or_else(|| "OBS config folder not found: APPDATA is not set".to_owned())?;
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|err| format!("random password unavailable: {err}"))?;
    let mut password = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(password, "{byte:02x}");
    }
    obs::enable_server(&path, &password)
}

/// Starts OBS Studio from `exe` with its own folder as the working directory, so it finds its data. Uses
/// `ShellExecuteW` so an OBS marked to run as administrator still opens.
///
/// # Errors
/// Returns why Windows could not start the executable.
#[cfg(windows)]
pub fn launch(exe: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let file: Vec<u16> = exe
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let verb = crate::wide::wide("open");
    let dir: Vec<u16> = exe
        .parent()
        .map_or_else(|| vec![0], |path| path.as_os_str().encode_wide().chain(std::iter::once(0)).collect());
    // SAFETY: `verb`, `file` and `dir` are NUL-terminated and live across the call; a null owner is allowed.
    let result = unsafe {
        ShellExecuteW(
            null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            null(),
            dir.as_ptr(),
            SW_SHOWNORMAL,
        )
    };
    if (result as isize) <= 32 {
        return Err(format!(
            "OBS could not be opened from {}",
            exe.display()
        ));
    }
    Ok(())
}

/// OBS is only launched on Windows.
#[cfg(not(windows))]
pub fn launch(_exe: &Path) -> Result<(), String> {
    Err("OBS is only supported on Windows".to_owned())
}
