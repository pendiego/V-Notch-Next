//! Claude Code status-line bridge command encoding and JSONC `settings.json` inspection/patching.
//!
//! The command Claude Code runs is `powershell.exe ... -EncodedCommand <base64>` whose payload starts
//! `vnotch.exe --claude-statusline <dir>`. PowerShell is only the launcher, so the one command line behaves the same
//! under any shell Claude Code picks; the work itself is [`crate::ai_usage::reduce`]. The call is piped through
//! `Out-String` because PowerShell does not wait for a GUI-subsystem program otherwise, and UTF-8 is set on both pipes
//! so the status-line JSON and the user's own status line round-trip unchanged.

use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};

use super::statusline::STATUSLINE_FLAG;
use crate::error::VnCoreError;

const CMD_PREFIX: &str =
    "powershell.exe -NoLogo -NoProfile -NonInteractive -ExecutionPolicy Bypass -EncodedCommand ";
/// The PowerShell that precedes the call in the payload.
const PAYLOAD_HEAD: &str = "$ProgressPreference='SilentlyContinue'; $e = New-Object Text.UTF8Encoding $false; \
    [Console]::InputEncoding = $e; [Console]::OutputEncoding = $e; $OutputEncoding = $e; \
    [Console]::Out.Write(($input | ";
const PAYLOAD_TAIL: &str = " | Out-String))";
/// The script an old build deployed into the data directory and ran from `statusLine`.
pub const LEGACY_SCRIPT: &str = "claude-statusline.ps1";

/// Outcome of `ClaudeUsageBridge::install`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ClaudeBridgeSetup {
    /// Bridge was newly installed into `settings.json`.
    Installed,
    /// Bridge command was already installed.
    AlreadyInstalled,
    /// A custom user `statusLine` exists and cannot be chained (left untouched).
    ExistingStatusLine,
    /// The bridge took over `statusLine` and runs the user's previous status line command after recording
    /// the quota, so the user's status line keeps working.
    Chained,
}

/// Current setup state reported by `ClaudeUsageBridge::inspect`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(
    clippy::struct_excessive_bools,
    reason = "Mirrors C# ClaudeBridgeSetupStatus JSON DTO schema"
)]
pub struct ClaudeBridgeSetupStatus {
    /// Whether `~/.claude/settings.json` exists and parses cleanly.
    pub has_settings_file: bool,
    /// Whether `statusLine` is configured.
    pub has_status_line: bool,
    /// Whether `statusLine.command` is a V-Notch bridge command.
    pub matches_bridge_command: bool,
    /// Whether custom API key/token/URL overrides are present.
    pub has_custom_api_endpoint: bool,
}

fn base64_utf16le(text: &str) -> String {
    let bytes: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    STANDARD.encode(bytes)
}

fn base64_utf16le_decode(text: &str) -> Option<String> {
    let bytes = STANDARD.decode(text).ok()?;
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| u16::from_le_bytes(*p))
        .collect();
    String::from_utf16(&units).ok()
}

/// A PowerShell single-quoted string literal for `text`.
fn ps_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

/// The `statusLine.command` that runs `exe` as the bridge, recording into `dir`.
///
/// `dir` is passed along because Claude Code's own `LOCALAPPDATA` can differ from the one V-Notch reads.
#[must_use]
pub fn build_claude_bridge_command_utf8(exe: &str, dir: &str) -> String {
    let payload = format!(
        "{PAYLOAD_HEAD}& {} {STATUSLINE_FLAG} {}{PAYLOAD_TAIL}",
        ps_quote(exe),
        ps_quote(dir)
    );
    format!("{CMD_PREFIX}{}", base64_utf16le(&payload))
}

/// Whether `command` is this installation's bridge command for the data directory `dir`: the current form, or the
/// one an old build ran from the script it deployed in `dir`.
///
/// Both forms name `dir` exactly, so another program's command (or a same-named script elsewhere) is never taken as
/// ours; the executable path is free, which keeps the bridge recognised after V-Notch moves or updates.
#[must_use]
pub fn is_claude_bridge_command(command: &str, dir: &Path) -> bool {
    let Some(payload) = command
        .strip_prefix(CMD_PREFIX)
        .and_then(base64_utf16le_decode)
    else {
        return false;
    };
    let current_tail = format!(
        " {STATUSLINE_FLAG} {}{PAYLOAD_TAIL}",
        ps_quote(&dir.to_string_lossy())
    );
    let legacy = format!(
        "& {}",
        ps_quote(&dir.join(LEGACY_SCRIPT).to_string_lossy())
    );
    (payload.starts_with(PAYLOAD_HEAD) && payload.ends_with(&current_tail)) || payload == legacy
}

fn strip_jsonc_comments(b: &[u8]) -> Vec<u8> {
    let mut no_comments = Vec::with_capacity(b.len());
    let mut i = 0usize;
    let mut in_str = false;
    let mut escaped = false;

    while i < b.len() {
        let ch = b[i];
        if in_str {
            no_comments.push(ch);
            let was_escaped = escaped;
            escaped = !was_escaped && ch == b'\\';
            if !was_escaped && ch == b'"' {
                in_str = false;
            }
            i += 1;
        } else if ch == b'"' {
            in_str = true;
            no_comments.push(ch);
            i += 1;
        } else if ch == b'/' && b.get(i + 1) == Some(&b'/') {
            i += 2;
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
        } else if ch == b'/' && b.get(i + 1) == Some(&b'*') {
            i += 2;
            while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(b.len());
        } else {
            no_comments.push(ch);
            i += 1;
        }
    }
    no_comments
}

fn strip_trailing_commas(no_comments: &[u8]) -> String {
    let mut out = Vec::with_capacity(no_comments.len());
    let mut j = 0usize;
    let mut in_str = false;
    let mut escaped = false;

    while j < no_comments.len() {
        let ch = no_comments[j];
        if in_str {
            out.push(ch);
            let was_escaped = escaped;
            escaped = !was_escaped && ch == b'\\';
            if !was_escaped && ch == b'"' {
                in_str = false;
            }
        } else if ch == b'"' {
            in_str = true;
            out.push(ch);
        } else if ch == b',' {
            let next = no_comments[j + 1..]
                .iter()
                .copied()
                .find(|c| !c.is_ascii_whitespace());
            if !matches!(next, Some(b'}' | b']')) {
                out.push(ch);
            }
        } else {
            out.push(ch);
        }
        j += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Strips JSONC (`//`, `/* */`) comments and trailing commas before `}` or `]` outside strings.
#[must_use]
pub fn strip_jsonc_comments_and_trailing_commas(input: &str) -> String {
    let no_comments = strip_jsonc_comments(input.as_bytes());
    strip_trailing_commas(&no_comments)
}

fn parse_settings_object(
    text: Option<&str>,
) -> Result<serde_json::Map<String, serde_json::Value>, VnCoreError> {
    let Some(raw) = text else {
        return Ok(serde_json::Map::new());
    };
    let clean = strip_jsonc_comments_and_trailing_commas(raw);
    let val: serde_json::Value = serde_json::from_str(&clean)
        .map_err(|_| VnCoreError::Failure("Invalid Claude settings.".to_owned()))?;
    match val {
        serde_json::Value::Object(map) => Ok(map),
        _ => Err(VnCoreError::Failure("Invalid Claude settings.".to_owned())),
    }
}

fn json_val_non_blank(val: Option<&serde_json::Value>) -> bool {
    match val {
        None | Some(serde_json::Value::Null) => false,
        Some(serde_json::Value::String(s)) => !s.trim().is_empty(),
        Some(v) => !v.to_string().trim().is_empty(),
    }
}

fn extract_host_case_insensitive(url: &str) -> Option<&str> {
    let rest = url.split_once("://").map(|(_, r)| r)?;
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.is_empty() {
        return None;
    }
    let host_port = authority.rsplit('@').next()?;
    let host = if host_port.starts_with('[') {
        host_port.split(']').next()?
    } else {
        host_port.split(':').next()?
    };
    Some(host)
}

fn has_custom_endpoint(settings: &serde_json::Map<String, serde_json::Value>) -> bool {
    if settings.get("apiKeyHelper").is_some_and(|v| !v.is_null()) {
        return true;
    }
    let Some(env) = settings.get("env").and_then(serde_json::Value::as_object) else {
        return false;
    };
    if json_val_non_blank(env.get("ANTHROPIC_API_KEY"))
        || json_val_non_blank(env.get("ANTHROPIC_AUTH_TOKEN"))
    {
        return true;
    }
    let Some(base_url) = env
        .get("ANTHROPIC_BASE_URL")
        .and_then(serde_json::Value::as_str)
    else {
        return false;
    };
    if base_url.trim().is_empty() {
        return false;
    }
    !extract_host_case_insensitive(base_url.trim())
        .is_some_and(|h| h.eq_ignore_ascii_case("api.anthropic.com"))
}

/// The `statusLine.command` string of a parsed settings object.
fn status_line_command(settings: &serde_json::Map<String, serde_json::Value>) -> Option<&str> {
    settings
        .get("statusLine")?
        .as_object()?
        .get("command")?
        .as_str()
}

fn is_bridge(settings: &serde_json::Map<String, serde_json::Value>, dir: &Path) -> bool {
    status_line_command(settings).is_some_and(|c| is_claude_bridge_command(c, dir))
}

fn bridge_status_line(command: &str) -> serde_json::Value {
    let mut line = serde_json::Map::new();
    line.insert("type".to_owned(), "command".into());
    line.insert("command".to_owned(), command.into());
    serde_json::Value::Object(line)
}

fn to_json(settings: serde_json::Map<String, serde_json::Value>) -> Result<String, VnCoreError> {
    let mut json = serde_json::to_string_pretty(&serde_json::Value::Object(settings))
        .map_err(|_| VnCoreError::Failure("Failed to serialize Claude settings.".to_owned()))?;
    json.push('\n');
    Ok(json)
}

/// Inspects `~/.claude/settings.json` text for the bridge.
#[must_use]
pub fn inspect_claude_settings_json(
    settings_text: Option<&str>,
    dir: &Path,
) -> ClaudeBridgeSetupStatus {
    let Some(text) = settings_text else {
        return ClaudeBridgeSetupStatus::default();
    };
    let Ok(settings) = parse_settings_object(Some(text)) else {
        return ClaudeBridgeSetupStatus::default();
    };
    ClaudeBridgeSetupStatus {
        has_settings_file: true,
        has_status_line: settings.get("statusLine").is_some_and(|v| !v.is_null()),
        matches_bridge_command: is_bridge(&settings, dir),
        has_custom_api_endpoint: has_custom_endpoint(&settings),
    }
}

/// Patches `settings.json` to install the Claude bridge if no custom `statusLine` exists.
///
/// Returns `(outcome, optional_updated_json)`.
///
/// # Errors
/// Returns `VnCoreError::Failure` if `original` is invalid JSON.
pub fn patch_claude_settings_install(
    original: Option<&str>,
    expected_command: &str,
    dir: &Path,
) -> Result<(ClaudeBridgeSetup, Option<String>), VnCoreError> {
    let mut settings = parse_settings_object(original)?;
    if settings.get("statusLine").is_some_and(|v| !v.is_null()) {
        let outcome = if is_bridge(&settings, dir) {
            ClaudeBridgeSetup::AlreadyInstalled
        } else {
            ClaudeBridgeSetup::ExistingStatusLine
        };
        return Ok((outcome, None));
    }
    settings.insert(
        "statusLine".to_owned(),
        bridge_status_line(expected_command),
    );
    Ok((ClaudeBridgeSetup::Installed, Some(to_json(settings)?)))
}

/// Points an installed bridge at `expected_command`: `Some(updated_json)` when `statusLine` is a bridge command
/// that differs from it (V-Notch moved, or an old build's script command), `None` otherwise.
///
/// # Errors
/// Returns `VnCoreError::Failure` if `original` is invalid JSON.
pub fn refresh_claude_bridge_command(
    original: &str,
    expected_command: &str,
    dir: &Path,
) -> Result<Option<String>, VnCoreError> {
    let mut settings = parse_settings_object(Some(original))?;
    if !is_bridge(&settings, dir) || status_line_command(&settings) == Some(expected_command) {
        return Ok(None);
    }
    if let Some(line) = settings
        .get_mut("statusLine")
        .and_then(serde_json::Value::as_object_mut)
    {
        line.insert("command".to_owned(), expected_command.into());
    }
    to_json(settings).map(Some)
}

/// The user's `statusLine` object when it is a plain command the bridge can run after itself: a `command` string
/// that is not blank and is not a bridge command, with `type` absent or `"command"`.
fn chainable_status_line<'a>(
    settings: &'a serde_json::Map<String, serde_json::Value>,
    dir: &Path,
) -> Option<&'a serde_json::Map<String, serde_json::Value>> {
    let line = settings.get("statusLine")?.as_object()?;
    let command = line.get("command")?.as_str()?;
    let plain = line
        .get("type")
        .is_none_or(|t| t.as_str() == Some("command"));
    (plain && !command.trim().is_empty() && !is_claude_bridge_command(command, dir)).then_some(line)
}

/// Replaces the user's command `statusLine` with the bridge command so both run.
///
/// Returns `(updated_settings_json, previous_status_line_json)`; the caller stores the second value so the bridge
/// can run it after recording the quota and so [`restore_chained_status_line`] can put it back. `None` when the
/// `statusLine` is missing, already the bridge, or not a plain command.
///
/// # Errors
/// Returns `VnCoreError::Failure` if `original` is invalid JSON.
pub fn chain_existing_status_line(
    original: &str,
    expected_command: &str,
    dir: &Path,
) -> Result<Option<(String, String)>, VnCoreError> {
    let mut settings = parse_settings_object(Some(original))?;
    let Some(previous) = chainable_status_line(&settings, dir).cloned() else {
        return Ok(None);
    };
    settings.insert(
        "statusLine".to_owned(),
        bridge_status_line(expected_command),
    );
    let previous = serde_json::to_string(&serde_json::Value::Object(previous))
        .map_err(|_| VnCoreError::Failure("Failed to serialize Claude settings.".to_owned()))?;
    Ok(Some((to_json(settings)?, previous)))
}

/// Puts the `statusLine` saved by [`chain_existing_status_line`] back when the current one is a bridge command.
///
/// `None` when the current `statusLine` is not a bridge command or `previous_status_line` is not a JSON object.
///
/// # Errors
/// Returns `VnCoreError::Failure` if `original` is invalid JSON.
pub fn restore_chained_status_line(
    original: &str,
    previous_status_line: &str,
    dir: &Path,
) -> Result<Option<String>, VnCoreError> {
    let mut settings = parse_settings_object(Some(original))?;
    let Ok(previous @ serde_json::Value::Object(_)) =
        serde_json::from_str::<serde_json::Value>(previous_status_line)
    else {
        return Ok(None);
    };
    if !is_bridge(&settings, dir) {
        return Ok(None);
    }
    settings.insert("statusLine".to_owned(), previous);
    to_json(settings).map(Some)
}

/// Removes the V-Notch `statusLine` entry from `settings.json` if it is a bridge command.
///
/// # Errors
/// Returns `VnCoreError::Failure` if `original` is invalid JSON.
pub fn patch_claude_settings_remove(
    original: &str,
    dir: &Path,
) -> Result<Option<String>, VnCoreError> {
    let mut settings = parse_settings_object(Some(original))?;
    if !is_bridge(&settings, dir) {
        return Ok(None);
    }
    settings.remove("statusLine");
    to_json(settings).map(Some)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const EXE: &str = r"C:\Users\Test\AppData\Local\V-Notch\vnotch.exe";
    const DIR: &str = r"C:\Users\Test\AppData\Local\V-Notch\ai-usage";

    fn dir() -> &'static Path {
        Path::new(DIR)
    }

    fn miri_safe_proptest_config() -> ProptestConfig {
        #[cfg(miri)]
        {
            ProptestConfig {
                cases: 8,
                failure_persistence: None,
                ..ProptestConfig::default()
            }
        }
        #[cfg(not(miri))]
        {
            ProptestConfig::default()
        }
    }

    /// The command an old build wrote, which ran a deployed PowerShell script.
    fn legacy_command(script: &str) -> String {
        format!(
            "{CMD_PREFIX}{}",
            base64_utf16le(&format!("& {}", ps_quote(script)))
        )
    }

    #[test]
    fn base64_matches_a_known_powershell_encoded_command() {
        // `& ''` as UTF-16LE, the value PowerShell's -EncodedCommand expects.
        assert_eq!(base64_utf16le("& ''"), "JgAgACcAJwA=");
        assert_eq!(
            base64_utf16le_decode("JgAgACcAJwA=").as_deref(),
            Some("& ''")
        );
    }

    #[test]
    fn bridge_command_and_settings_patching_work() {
        let cmd = build_claude_bridge_command_utf8(EXE, DIR);
        assert!(is_claude_bridge_command(&cmd, dir()));

        let installed = patch_claude_settings_install(None, &cmd, dir()).unwrap();
        assert_eq!(installed.0, ClaudeBridgeSetup::Installed);
        let json = installed.1.unwrap();
        let st = inspect_claude_settings_json(Some(&json), dir());
        assert!(st.has_settings_file && st.has_status_line && st.matches_bridge_command);
        assert!(!st.has_custom_api_endpoint);
        assert_eq!(
            patch_claude_settings_install(Some(&json), &cmd, dir()).unwrap().0,
            ClaudeBridgeSetup::AlreadyInstalled
        );

        let removed = patch_claude_settings_remove(&json, dir()).unwrap();
        assert!(removed.is_some());
    }

    #[test]
    fn only_this_installations_commands_are_recognised() {
        assert!(is_claude_bridge_command(
            &legacy_command(&format!(r"{DIR}\{LEGACY_SCRIPT}")),
            dir()
        ));
        for other in [
            "",
            "my-line --x",
            // A script with the same name outside this data directory is the user's own.
            &legacy_command(r"C:\tools\claude-statusline.ps1"),
            &legacy_command(&format!(r"{DIR}\sub\{LEGACY_SCRIPT}")),
            &legacy_command(&format!(r"{DIR}\my-script.ps1")),
            // The current form for another data directory.
            &build_claude_bridge_command_utf8(EXE, r"D:\Other\ai-usage"),
            &format!("{CMD_PREFIX}not base64!"),
            &format!("{CMD_PREFIX}{}", base64_utf16le("Write-Host hi")),
        ] {
            assert!(!is_claude_bridge_command(other, dir()), "{other}");
        }
    }

    #[test]
    fn a_same_named_script_elsewhere_is_never_replaced_chained_or_removed() {
        let new = build_claude_bridge_command_utf8(EXE, DIR);
        let theirs = legacy_command(r"C:\tools\claude-statusline.ps1");
        let original = format!(
            r#"{{ "statusLine": {{ "type": "command", "command": {} }} }}"#,
            serde_json::to_string(&theirs).unwrap()
        );
        assert!(refresh_claude_bridge_command(&original, &new, dir()).unwrap().is_none());
        assert!(patch_claude_settings_remove(&original, dir()).unwrap().is_none());
        assert!(!inspect_claude_settings_json(Some(&original), dir()).matches_bridge_command);
        // It is a plain command, so install chains it rather than overwriting it.
        let (_, previous) = chain_existing_status_line(&original, &new, dir())
            .unwrap()
            .unwrap();
        assert!(previous.contains(&theirs));
    }

    #[test]
    fn refresh_rewrites_an_old_or_moved_bridge_and_nothing_else() {
        let new = build_claude_bridge_command_utf8(EXE, DIR);
        let old = legacy_command(&format!(r"{DIR}\claude-statusline.ps1"));
        let moved = build_claude_bridge_command_utf8(r"D:\Apps\vnotch.exe", DIR);
        for stale in [&old, &moved] {
            let original = format!(
                r#"{{ "model": "opus", "statusLine": {{ "type": "command", "command": {}, "padding": 2 }} }}"#,
                serde_json::to_string(stale).unwrap()
            );
            let patched = refresh_claude_bridge_command(&original, &new, dir())
                .unwrap()
                .unwrap();
            let v: serde_json::Value = serde_json::from_str(&patched).unwrap();
            assert_eq!(v["statusLine"]["command"], new.as_str());
            assert_eq!(v["statusLine"]["padding"], 2);
            assert_eq!(v["model"], "opus");
            assert!(
                refresh_claude_bridge_command(&patched, &new, dir())
                    .unwrap()
                    .is_none()
            );
        }
        for untouched in [
            "{}",
            r#"{ "statusLine": { "type": "command", "command": "my-line" } }"#,
        ] {
            assert!(
                refresh_claude_bridge_command(untouched, &new, dir())
                    .unwrap()
                    .is_none()
            );
        }
    }

    #[test]
    fn chaining_keeps_the_users_status_line_and_restores_it() {
        let bridge = build_claude_bridge_command_utf8(EXE, DIR);
        let original = r#"{ "model": "opus", "statusLine": { "type": "command", "command": "my-line --x", "padding": 1 } }"#;
        let (patched, previous) = chain_existing_status_line(original, &bridge, dir())
            .unwrap()
            .unwrap();
        let status = inspect_claude_settings_json(Some(&patched), dir());
        assert!(status.matches_bridge_command);
        let kept: serde_json::Value = serde_json::from_str(&previous).unwrap();
        assert_eq!(kept["command"], "my-line --x");
        assert_eq!(kept["padding"], 1);
        let restored = restore_chained_status_line(&patched, &previous, dir())
            .unwrap()
            .unwrap();
        let restored: serde_json::Value = serde_json::from_str(&restored).unwrap();
        assert_eq!(restored["statusLine"]["command"], "my-line --x");
        assert_eq!(restored["model"], "opus");
        // Nothing to restore once the user changed the line again.
        assert!(
            restore_chained_status_line(original, &previous, dir())
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn chaining_skips_lines_it_cannot_run() {
        let bridge = build_claude_bridge_command_utf8(EXE, DIR);
        let own = format!(
            r#"{{ "statusLine": {{ "type": "command", "command": {} }} }}"#,
            serde_json::to_string(&bridge).unwrap()
        );
        for original in [
            "{}",
            own.as_str(),
            r#"{ "statusLine": { "type": "text", "command": "x" } }"#,
            r#"{ "statusLine": { "type": "command", "command": "  " } }"#,
            r#"{ "statusLine": "just a string" }"#,
        ] {
            assert!(
                chain_existing_status_line(original, &bridge, dir())
                    .unwrap()
                    .is_none(),
                "{original}"
            );
        }
    }

    #[test]
    fn jsonc_trailing_commas_and_comments_strip_cleanly() {
        let raw = r#"{
            // comment
            "env": { "ANTHROPIC_BASE_URL": "https://proxy.example.com", }, /* block */
        }"#;
        let st = inspect_claude_settings_json(Some(raw), dir());
        assert!(st.has_settings_file);
        assert!(st.has_custom_api_endpoint);
    }

    proptest! {
        #![proptest_config(miri_safe_proptest_config())]

        #[test]
        fn base64_round_trips_any_text(text in "\\PC{0,80}") {
            prop_assert_eq!(base64_utf16le_decode(&base64_utf16le(&text)), Some(text));
        }

        #[test]
        fn a_built_command_is_always_recognised(exe in "\\PC{0,40}", dir in "\\PC{0,40}") {
            prop_assert!(is_claude_bridge_command(&build_claude_bridge_command_utf8(&exe, &dir), Path::new(&dir)));
        }

        #[test]
        fn jsonc_stripper_never_panics(s in "\\PC*") {
            let _ = strip_jsonc_comments_and_trailing_commas(&s);
        }
    }
}
