//! The Claude Code status-line bridge: `vnotch.exe --claude-statusline <dir>`, run by Claude Code for each status-line
//! refresh with the session JSON on stdin.
//!
//! It records the provider-reported quota into `<dir>\claude.json` (see [`vnotch_core::ai_usage::reduce`]), then
//! prints the user's own status line when the installer saved one, or a short remaining-allowance summary. It never
//! fails Claude: any problem exits 0 with nothing printed.

use std::io::{Read, Write};
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use vnotch_core::ai_usage::{MAX_STATUSLINE_INPUT, chain_command, reduce};
#[cfg(windows)]
use vnotch_rust::sys::m05::has_reparse_point;

const SAMPLE_FILE: &str = "claude.json";
const CHAIN_FILE: &str = "claude-statusline-chain.json";
/// How long the user's own status line may run before it is killed.
const CHAIN_TIMEOUT: Duration = Duration::from_secs(5);
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Runs the bridge with the arguments after `--claude-statusline`. Always exits 0.
pub fn run(args: &[String]) -> ExitCode {
    if let Some(dir) = args.first() {
        bridge(Path::new(dir));
    }
    ExitCode::SUCCESS
}

fn bridge(dir: &Path) -> Option<()> {
    let mut bytes = Vec::new();
    std::io::stdin()
        .take(MAX_STATUSLINE_INPUT as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > MAX_STATUSLINE_INPUT {
        return None;
    }
    let input = String::from_utf8(bytes).ok()?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
    let reduced = reduce(&input, i64::try_from(now.as_secs()).ok()?)?;
    write_sample(dir, &reduced.record)?;
    let output = chain_output(dir, &input)
        .or_else(|| (!reduced.display.is_empty()).then(|| reduced.display.into_bytes()))?;
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(&output);
    let _ = out.flush();
    Some(())
}

#[cfg(not(windows))]
fn has_reparse_point(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink())
}

/// Writes `record` to `<dir>\claude.json` through a temporary file, so overlapping Claude sessions never leave a
/// half-written sample. Refuses to write through a link.
fn write_sample(dir: &Path, record: &str) -> Option<()> {
    if has_reparse_point(dir) {
        return None;
    }
    std::fs::create_dir_all(dir).ok()?;
    let target = dir.join(SAMPLE_FILE);
    if has_reparse_point(&target) {
        return None;
    }
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_nanos();
    let temp = dir.join(format!("{}-{nonce}.tmp", std::process::id()));
    let written = std::fs::write(&temp, record).and_then(|()| std::fs::rename(&temp, &target));
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    written.ok()
}

/// The output of the user's own status line saved by the installer, run on the same `input`; `None` when there is
/// none or it did not finish in time.
fn chain_output(dir: &Path, input: &str) -> Option<Vec<u8>> {
    let file = dir.join(CHAIN_FILE);
    if !file.is_file() || has_reparse_point(&file) {
        return None;
    }
    let command = chain_command(&std::fs::read_to_string(file).ok()?)?;
    run_shell(&command, input)
}

#[cfg(windows)]
fn run_shell(command: &str, input: &str) -> Option<Vec<u8>> {
    let shell = std::env::var_os("ComSpec")?;
    let mut child = Command::new(shell)
        .raw_arg(format!("/d /s /c \"{command}\""))
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdin = child.stdin.take()?;
    let mut stdout = child.stdout.take()?;
    // Both pipes are serviced on their own threads: the child may fill stdout before it reads all of stdin.
    let input = input.to_owned();
    std::thread::spawn(move || {
        let _ = stdin.write_all(input.as_bytes());
    });
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut text = Vec::new();
        let _ = stdout.read_to_end(&mut text);
        let _ = sender.send(text);
    });
    if let Ok(text) = receiver.recv_timeout(CHAIN_TIMEOUT) {
        let _ = child.wait();
        Some(text)
    } else {
        let _ = child.kill();
        let _ = child.wait();
        None
    }
}

#[cfg(not(windows))]
fn run_shell(command: &str, input: &str) -> Option<Vec<u8>> {
    let mut child = Command::new("/bin/sh")
        .arg("-c")
        .arg(command)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdin = child.stdin.take()?;
    let mut stdout = child.stdout.take()?;
    // Both pipes are serviced on their own threads: the child may fill stdout before it reads all of stdin.
    let input = input.to_owned();
    std::thread::spawn(move || {
        let _ = stdin.write_all(input.as_bytes());
    });
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut text = Vec::new();
        let _ = stdout.read_to_end(&mut text);
        let _ = sender.send(text);
    });
    if let Ok(text) = receiver.recv_timeout(CHAIN_TIMEOUT) {
        let _ = child.wait();
        Some(text)
    } else {
        let _ = child.kill();
        let _ = child.wait();
        None
    }
}

#[cfg(test)]
mod tests {
    use vnotch_core::ai_usage::{AiUsageState, parse_claude_sample_json};

    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("vnotch-statusline-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn the_sample_is_written_where_the_app_reads_it() {
        let dir = scratch("sample");
        let reduced = reduce(
            r#"{"rate_limits":{"five_hour":{"used_percentage":20,"resets_at":1800003600}}}"#,
            1_800_000_000,
        )
        .unwrap();
        write_sample(&dir, &reduced.record).unwrap();
        write_sample(&dir, &reduced.record).unwrap();
        let bytes = std::fs::read(dir.join(SAMPLE_FILE)).unwrap();
        let usage = parse_claude_sample_json(&bytes, 1_800_000_000).unwrap();
        assert_eq!(usage.state, AiUsageState::Ready);
        let leftovers = std::fs::read_dir(&dir).unwrap().count();
        assert_eq!(leftovers, 1, "temporary files are cleaned up");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_users_status_line_gets_the_same_input_and_its_output_is_kept() {
        let dir = scratch("chain");
        std::fs::create_dir_all(&dir).unwrap();
        // `findstr` echoes stdin, which proves the input reached the saved command.
        std::fs::write(
            dir.join(CHAIN_FILE),
            r#"{"type":"command","command":"findstr \"^\""}"#,
        )
        .unwrap();
        let output = chain_output(&dir, "{\"hello\":1}").unwrap();
        assert!(String::from_utf8_lossy(&output).contains("{\"hello\":1}"));
        assert!(chain_output(&dir.join("missing"), "{}").is_none());
        let _ = std::fs::remove_dir_all(dir);
    }
}
