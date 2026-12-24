//! Installs and removes the V-Notch hook entries in Claude Code's `settings.json` and Codex's `hooks.json`.
//!
//! Only handlers that carry [`HOOK_FLAG`] are ours. Installing replaces them and removing deletes them; every other key,
//! group and handler stays as it was. A file that is not a JSON object is never rewritten. A changed file is backed up
//! next to it first, and the new content replaces the old through a temporary file.
//!
//! Claude Code runs the helper in exec form (`command` = the executable, `args` = the arguments), so no shell parses
//! the path. Codex takes a shell command line, so the path is quoted there.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use super::hook::Agent;

/// The command-line flag that marks a hook as V-Notch's and selects the helper mode.
pub const HOOK_FLAG: &str = "--agent-hook";
/// Timeout of a blocking hook, in seconds: longer than the app's answer window, so the agent does not cancel first.
pub const BLOCKING_TIMEOUT_SECS: u64 = 130;
/// Timeout of a `SessionEnd` hook that Codex runs, in seconds (Codex allows at most 3).
const CODEX_SESSION_END_TIMEOUT_SECS: u64 = 3;

/// Which agent's file format is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialect {
    /// Claude Code's `settings.json`.
    Claude,
    /// Codex's `hooks.json`.
    Codex,
}

/// One hook event to register.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spec {
    /// The event name in the agent's file.
    pub event: &'static str,
    /// The tool-name matcher; `None` matches every call.
    pub matcher: Option<&'static str>,
    /// Whether the helper may block the agent until the user answers.
    pub blocking: bool,
}

const CLAUDE_SPECS: [Spec; 5] = [
    Spec {
        event: "UserPromptSubmit",
        matcher: None,
        blocking: false,
    },
    Spec {
        event: "PreToolUse",
        matcher: Some("AskUserQuestion"),
        blocking: true,
    },
    Spec {
        event: "PermissionRequest",
        matcher: None,
        blocking: true,
    },
    Spec {
        event: "Stop",
        matcher: None,
        blocking: false,
    },
    Spec {
        event: "SessionEnd",
        matcher: None,
        blocking: false,
    },
];

const CODEX_SPECS: [Spec; 4] = [
    Spec {
        event: "UserPromptSubmit",
        matcher: None,
        blocking: false,
    },
    Spec {
        event: "PermissionRequest",
        matcher: None,
        blocking: true,
    },
    Spec {
        event: "Stop",
        matcher: None,
        blocking: false,
    },
    Spec {
        event: "SessionEnd",
        matcher: None,
        blocking: false,
    },
];

impl Dialect {
    /// The agent this file belongs to.
    #[must_use]
    pub const fn agent(self) -> Agent {
        match self {
            Self::Claude => Agent::Claude,
            Self::Codex => Agent::Codex,
        }
    }

    /// The events registered for this agent.
    #[must_use]
    pub const fn specs(self) -> &'static [Spec] {
        match self {
            Self::Claude => &CLAUDE_SPECS,
            Self::Codex => &CODEX_SPECS,
        }
    }

    /// The file name inside the agent's configuration directory.
    #[must_use]
    pub const fn file_name(self) -> &'static str {
        match self {
            Self::Claude => "settings.json",
            Self::Codex => "hooks.json",
        }
    }
}

/// Whether a handler is one V-Notch registered.
#[must_use]
pub fn is_ours(handler: &Value) -> bool {
    let in_command = handler
        .get("command")
        .and_then(Value::as_str)
        .is_some_and(|c| c.contains(HOOK_FLAG));
    let in_args = handler
        .get("args")
        .and_then(Value::as_array)
        .is_some_and(|a| a.iter().any(|x| x.as_str() == Some(HOOK_FLAG)));
    in_command || in_args
}

fn handler(dialect: Dialect, exe: &str, spec: &Spec) -> Value {
    let mut h = Map::new();
    h.insert("type".to_owned(), json!("command"));
    let agent = dialect.agent().key();
    match dialect {
        Dialect::Claude => {
            h.insert("command".to_owned(), json!(exe));
            h.insert("args".to_owned(), json!([HOOK_FLAG, agent, spec.event]));
        }
        Dialect::Codex => {
            h.insert(
                "command".to_owned(),
                json!(format!("\"{exe}\" {HOOK_FLAG} {agent} {}", spec.event)),
            );
        }
    }
    let timeout = match (spec.blocking, dialect, spec.event) {
        (true, _, _) => Some(BLOCKING_TIMEOUT_SECS),
        (false, Dialect::Codex, "SessionEnd") => Some(CODEX_SESSION_END_TIMEOUT_SECS),
        (false, _, _) => None,
    };
    if let Some(secs) = timeout {
        h.insert("timeout".to_owned(), json!(secs));
    }
    Value::Object(h)
}

fn group(dialect: Dialect, exe: &str, spec: &Spec) -> Value {
    let mut g = Map::new();
    if let Some(matcher) = spec.matcher {
        g.insert("matcher".to_owned(), json!(matcher));
    }
    g.insert(
        "hooks".to_owned(),
        Value::Array(vec![handler(dialect, exe, spec)]),
    );
    Value::Object(g)
}

fn hooks_mut(root: &mut Value) -> Result<&mut Map<String, Value>, String> {
    let obj = root
        .as_object_mut()
        .ok_or_else(|| "the settings file is not a JSON object".to_owned())?;
    obj.entry("hooks")
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()
        .ok_or_else(|| "\"hooks\" is not an object".to_owned())
}

/// Removes every V-Notch handler from `hooks`, dropping groups and events left empty by that. Returns whether
/// anything was removed.
fn strip(hooks: &mut Map<String, Value>) -> bool {
    let mut changed = false;
    let events: Vec<String> = hooks.keys().cloned().collect();
    for event in events {
        let Some(groups) = hooks.get_mut(&event).and_then(Value::as_array_mut) else {
            continue;
        };
        let removed = strip_groups(groups);
        if removed && groups.is_empty() {
            hooks.remove(&event);
        }
        changed |= removed;
    }
    changed
}

fn strip_groups(groups: &mut Vec<Value>) -> bool {
    let mut removed = false;
    groups.retain_mut(|group| {
        let Some(list) = group.get_mut("hooks").and_then(Value::as_array_mut) else {
            return true;
        };
        let before = list.len();
        list.retain(|h| !is_ours(h));
        if list.len() == before {
            return true;
        }
        removed = true;
        !list.is_empty()
    });
    removed
}

/// Sets the V-Notch entries of `dialect` in `root`, replacing any earlier ones. Foreign entries are kept.
///
/// # Errors
/// Returns why `root` cannot take the entries: it is not an object, or `hooks` or an event is the wrong JSON type.
pub fn merge(root: &mut Value, dialect: Dialect, exe: &str) -> Result<(), String> {
    let hooks = hooks_mut(root)?;
    strip(hooks);
    for spec in dialect.specs() {
        let groups = hooks
            .entry(spec.event.to_owned())
            .or_insert_with(|| Value::Array(Vec::new()))
            .as_array_mut()
            .ok_or_else(|| format!("\"hooks.{}\" is not an array", spec.event))?;
        groups.push(group(dialect, exe, spec));
    }
    Ok(())
}

/// Removes the V-Notch entries from `root`. Returns whether anything changed.
///
/// # Errors
/// Returns why `root` is not an object, or `hooks` is not an object.
pub fn unmerge(root: &mut Value) -> Result<bool, String> {
    let obj = root
        .as_object_mut()
        .ok_or_else(|| "the settings file is not a JSON object".to_owned())?;
    let Some(hooks_value) = obj.get_mut("hooks") else {
        return Ok(false);
    };
    let hooks = hooks_value
        .as_object_mut()
        .ok_or_else(|| "\"hooks\" is not an object".to_owned())?;
    let changed = strip(hooks);
    if changed && hooks.is_empty() {
        obj.remove("hooks");
    }
    Ok(changed)
}

/// What a file operation did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// The file already had the requested content; nothing was written.
    Unchanged,
    /// The file was written. `backup` is the copy of the old file, when there was one.
    Written {
        /// Path of the backup of the previous content.
        backup: Option<PathBuf>,
    },
}

/// Installs the entries of `dialect` into the file at `path`. `stamp` names the backup (a Unix time in ms).
///
/// # Errors
/// Returns why the file was left alone: it is not valid JSON or has the wrong shape, or the I/O failed.
pub fn install_file(
    path: &Path,
    dialect: Dialect,
    exe: &str,
    stamp: u64,
) -> Result<Change, String> {
    let (mut root, existed) = read_root(path)?;
    let before = root.clone();
    merge(&mut root, dialect, exe)?;
    write_if_changed(path, (&before, &root), existed, stamp)
}

/// Removes the V-Notch entries from the file at `path`. A missing file is unchanged.
///
/// # Errors
/// Returns why the file was left alone: it is not valid JSON or has the wrong shape, or the I/O failed.
pub fn uninstall_file(path: &Path, stamp: u64) -> Result<Change, String> {
    if !path.exists() {
        return Ok(Change::Unchanged);
    }
    let (mut root, existed) = read_root(path)?;
    let before = root.clone();
    unmerge(&mut root)?;
    write_if_changed(path, (&before, &root), existed, stamp)
}

/// The file's JSON object, or an empty object when the file is missing or blank. The flag says whether it exists.
pub(crate) fn read_root(path: &Path) -> Result<(Value, bool), String> {
    if !path.exists() {
        return Ok((Value::Object(Map::new()), false));
    }
    let text =
        fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    if text.trim().is_empty() {
        return Ok((Value::Object(Map::new()), true));
    }
    let root: Value = serde_json::from_str(&text)
        .map_err(|e| format!("{} is not valid JSON, left unchanged: {e}", path.display()))?;
    if !root.is_object() {
        return Err(format!(
            "{} is not a JSON object, left unchanged",
            path.display()
        ));
    }
    Ok((root, true))
}

fn write_if_changed(
    path: &Path,
    (before, after): (&Value, &Value),
    existed: bool,
    stamp: u64,
) -> Result<Change, String> {
    if before == after && existed {
        return Ok(Change::Unchanged);
    }
    let backup = if existed {
        Some(backup_file(path, stamp)?)
    } else {
        None
    };
    write_atomic(path, after)?;
    Ok(Change::Written { backup })
}

fn file_name_of(path: &Path) -> String {
    path.file_name().map_or_else(
        || "settings".to_owned(),
        |n| n.to_string_lossy().into_owned(),
    )
}

fn backup_file(path: &Path, stamp: u64) -> Result<PathBuf, String> {
    let backup = path.with_file_name(format!("{}.vnotch-backup-{stamp}", file_name_of(path)));
    fs::copy(path, &backup).map_err(|e| format!("cannot back up {}: {e}", path.display()))?;
    Ok(backup)
}

pub(crate) fn write_atomic(path: &Path, root: &Value) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    }
    let text = serde_json::to_string_pretty(root).map_err(|e| format!("serialize: {e}"))? + "\n";
    let tmp = path.with_file_name(format!("{}.vnotch-tmp", file_name_of(path)));
    fs::write(&tmp, text).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    fs::rename(&tmp, path).map_err(|e| format!("cannot replace {}: {e}", path.display()))
}

/// Claude Code's configuration directory: `VNOTCH_CLAUDE_DIR`, else `CLAUDE_CONFIG_DIR`, else `~/.claude`.
#[must_use]
pub fn claude_dir(env: impl Fn(&str) -> Option<String>, home: Option<PathBuf>) -> Option<PathBuf> {
    non_empty(env("VNOTCH_CLAUDE_DIR"))
        .or_else(|| non_empty(env("CLAUDE_CONFIG_DIR")))
        .map(PathBuf::from)
        .or_else(|| home.map(|h| h.join(".claude")))
}

/// Codex's configuration directory: `VNOTCH_CODEX_DIR`, else `CODEX_HOME`, else `~/.codex`.
#[must_use]
pub fn codex_dir(env: impl Fn(&str) -> Option<String>, home: Option<PathBuf>) -> Option<PathBuf> {
    non_empty(env("VNOTCH_CODEX_DIR"))
        .or_else(|| non_empty(env("CODEX_HOME")))
        .map(PathBuf::from)
        .or_else(|| home.map(|h| h.join(".codex")))
}

fn non_empty(value: Option<String>) -> Option<String> {
    value.filter(|s| !s.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = r"C:\Program Files\V-Notch\vnotch.exe";

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("vnotch-agents-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn foreign_settings() -> Value {
        json!({
            "model": "opus",
            "permissions": {"allow": ["Bash(ls)"]},
            "hooks": {
                "PreToolUse": [
                    {"matcher": "Bash", "hooks": [{"type": "command", "command": "echo mine"}]}
                ],
                "Notification": [
                    {"hooks": [{"type": "command", "command": "notify-send done"}]}
                ]
            }
        })
    }

    #[test]
    fn merge_keeps_foreign_keys_and_hooks() {
        let mut root = foreign_settings();
        merge(&mut root, Dialect::Claude, EXE).expect("merge");
        assert_eq!(root["model"], "opus");
        assert_eq!(root["permissions"]["allow"][0], "Bash(ls)");
        let pre = root["hooks"]["PreToolUse"].as_array().expect("array");
        assert_eq!(pre[0]["hooks"][0]["command"], "echo mine");
        assert_eq!(pre[1]["matcher"], "AskUserQuestion");
        assert_eq!(
            root["hooks"]["Notification"][0]["hooks"][0]["command"],
            "notify-send done"
        );
    }

    #[test]
    fn claude_handler_uses_exec_form_and_blocking_timeout() {
        let mut root = json!({});
        merge(&mut root, Dialect::Claude, EXE).expect("merge");
        let perm = &root["hooks"]["PermissionRequest"][0]["hooks"][0];
        assert_eq!(perm["command"], EXE);
        assert_eq!(
            perm["args"],
            json!(["--agent-hook", "claude", "PermissionRequest"])
        );
        assert_eq!(perm["timeout"], BLOCKING_TIMEOUT_SECS);
        let stop = &root["hooks"]["Stop"][0]["hooks"][0];
        assert!(stop.get("timeout").is_none());
    }

    #[test]
    fn codex_handler_quotes_the_path_and_sets_session_end_timeout() {
        let mut root = json!({});
        merge(&mut root, Dialect::Codex, EXE).expect("merge");
        let perm = &root["hooks"]["PermissionRequest"][0]["hooks"][0];
        assert_eq!(
            perm["command"],
            format!("\"{EXE}\" --agent-hook codex PermissionRequest")
        );
        assert_eq!(root["hooks"]["SessionEnd"][0]["hooks"][0]["timeout"], 3);
        assert!(root["hooks"].get("PreToolUse").is_none());
    }

    #[test]
    fn merge_is_idempotent() {
        let mut root = foreign_settings();
        merge(&mut root, Dialect::Claude, EXE).expect("first");
        let once = root.clone();
        merge(&mut root, Dialect::Claude, EXE).expect("second");
        assert_eq!(root, once);
    }

    #[test]
    fn unmerge_restores_the_original_content() {
        let original = foreign_settings();
        let mut root = original.clone();
        merge(&mut root, Dialect::Claude, EXE).expect("merge");
        assert!(unmerge(&mut root).expect("unmerge"));
        assert_eq!(root, original);
    }

    #[test]
    fn unmerge_drops_hooks_object_it_left_empty() {
        let mut root = json!({"model": "x"});
        merge(&mut root, Dialect::Codex, EXE).expect("merge");
        unmerge(&mut root).expect("unmerge");
        assert_eq!(root, json!({"model": "x"}));
        assert!(!unmerge(&mut root).expect("second unmerge"));
    }

    #[test]
    fn malformed_shapes_are_refused_without_changes() {
        let mut not_object = json!([1, 2]);
        assert!(merge(&mut not_object, Dialect::Claude, EXE).is_err());
        let mut bad_hooks = json!({"hooks": "nope"});
        assert!(merge(&mut bad_hooks, Dialect::Claude, EXE).is_err());
        assert_eq!(bad_hooks, json!({"hooks": "nope"}));
        let mut bad_event = json!({"hooks": {"Stop": {}}});
        assert!(merge(&mut bad_event, Dialect::Claude, EXE).is_err());
    }

    #[test]
    fn file_round_trip_writes_backup_and_is_idempotent() {
        let dir = temp_dir("roundtrip");
        let path = dir.join("settings.json");
        fs::write(
            &path,
            serde_json::to_string_pretty(&foreign_settings()).expect("ser"),
        )
        .expect("seed");
        let first = install_file(&path, Dialect::Claude, EXE, 111).expect("install");
        let Change::Written {
            backup: Some(backup),
        } = first
        else {
            panic!("expected a backup on first install");
        };
        assert!(backup.exists());
        let again = install_file(&path, Dialect::Claude, EXE, 222).expect("install again");
        assert_eq!(again, Change::Unchanged);
        let removed = uninstall_file(&path, 333).expect("uninstall");
        assert!(matches!(removed, Change::Written { .. }));
        let back: Value =
            serde_json::from_str(&fs::read_to_string(&path).expect("read")).expect("json");
        assert_eq!(back, foreign_settings());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn malformed_file_is_never_overwritten() {
        let dir = temp_dir("malformed");
        let path = dir.join("settings.json");
        fs::write(&path, "{ not json").expect("seed");
        assert!(install_file(&path, Dialect::Claude, EXE, 1).is_err());
        assert!(uninstall_file(&path, 1).is_err());
        assert_eq!(fs::read_to_string(&path).expect("read"), "{ not json");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_file_is_created_without_backup() {
        let dir = temp_dir("fresh");
        let path = dir.join("nested").join("hooks.json");
        let change = install_file(&path, Dialect::Codex, EXE, 9).expect("install");
        assert_eq!(change, Change::Written { backup: None });
        assert!(path.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn config_dirs_honor_overrides_then_defaults() {
        let home = Some(PathBuf::from("H:/home"));
        let none = |_: &str| None;
        assert_eq!(
            claude_dir(none, home.clone()),
            Some(PathBuf::from("H:/home/.claude"))
        );
        let env = |k: &str| (k == "CLAUDE_CONFIG_DIR").then(|| "C:/cfg".to_owned());
        assert_eq!(claude_dir(env, home.clone()), Some(PathBuf::from("C:/cfg")));
        let test_env = |k: &str| (k == "VNOTCH_CLAUDE_DIR").then(|| "T:/x".to_owned());
        assert_eq!(
            claude_dir(test_env, home.clone()),
            Some(PathBuf::from("T:/x"))
        );
        let codex_env = |k: &str| (k == "CODEX_HOME").then(|| "C:/codex".to_owned());
        assert_eq!(
            codex_dir(codex_env, home.clone()),
            Some(PathBuf::from("C:/codex"))
        );
        assert_eq!(codex_dir(none, None), None);
    }
}
