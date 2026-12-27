//! Runs the GitHub CLI (`gh`), which carries the user's GitHub login.

use std::time::Duration;

/// Why a `gh` run gave no output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GhError {
    /// `gh` is not installed.
    Missing,
    /// `gh` could not be started for another reason.
    Spawn,
    /// The run took longer than its limit and was killed.
    TimedOut,
    /// `gh` exited with an error, as it does without a login.
    Exit,
}

/// How long after the CLI exits its output may still take to arrive.
#[cfg(windows)]
const DRAIN_GRACE: Duration = Duration::from_secs(2);
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// The standard per-machine GitHub CLI install, else `gh` from `PATH`.
#[cfg(windows)]
fn gh_executable() -> std::path::PathBuf {
    std::env::var_os("ProgramFiles")
        .map(|dir| std::path::Path::new(&dir).join(r"GitHub CLI\gh.exe"))
        .filter(|path| path.is_file())
        .unwrap_or_else(|| "gh".into())
}

/// Runs `gh` with `args` for at most `limit` and returns what it printed. The output is drained on its own thread,
/// so a full pipe cannot stall the child.
#[cfg(windows)]
pub(crate) fn run(args: &[&str], limit: Duration) -> Result<String, GhError> {
    use std::io::Read;
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    let mut child = Command::new(gh_executable())
        .args(args)
        .env("GH_PROMPT_DISABLED", "1")
        .env("NO_COLOR", "1")
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                GhError::Missing
            } else {
                GhError::Spawn
            }
        })?;
    let (sender, receiver) = std::sync::mpsc::channel();
    let stdout = child.stdout.take();
    std::thread::spawn(move || {
        let mut report = String::new();
        if let Some(out) = stdout {
            let _ = out.take(256 * 1024).read_to_string(&mut report);
        }
        let _ = sender.send(report);
    });
    let status = crate::ai_feed::finished_in_time(&mut child, limit).ok_or(GhError::TimedOut)?;
    let report = receiver.recv_timeout(DRAIN_GRACE).unwrap_or_default();
    if status.success() {
        Ok(report)
    } else {
        Err(GhError::Exit)
    }
}

/// There is no `gh` run on this platform.
#[cfg(not(windows))]
pub(crate) fn run(_args: &[&str], _limit: Duration) -> Result<String, GhError> {
    Err(GhError::Missing)
}
