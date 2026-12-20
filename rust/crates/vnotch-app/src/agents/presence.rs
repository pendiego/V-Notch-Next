//! The presence feed of the coding-agent CLIs: a worker thread that scans processes and session files and keeps the
//! rows of the Agents page (`vnotch_core::agents::presence`) for the UI thread.
//!
//! The thread starts on the first `watch` or `wake`, scans every [`SCAN_EVERY`] while the page is shown or the pill's
//! agent status setting is on, and blocks on a condvar otherwise. Locks are never held during I/O.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, MutexGuard, Once, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use vnotch_core::agents::hook::Agent;
use vnotch_core::agents::presence::{self, HookSummary, Row, Seen, Tool};

use super::hub;
use crate::settings_ui::live;

const SCAN_EVERY: Duration = Duration::from_secs(2);
const HEAD_BYTES: u64 = 4 * 1024;
const TAIL_BYTES: u64 = 16 * 1024;

struct State {
    rows: Option<Vec<Row>>,
    changed: bool,
    page: bool,
}

static STATE: Mutex<State> = Mutex::new(State {
    rows: None,
    changed: false,
    page: false,
});
static WAKE: Condvar = Condvar::new();
static START: Once = Once::new();

fn lock() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Starts or stops scanning for the Agents page. Scanning also runs while the pill's agent status setting is on.
pub fn watch(on: bool) {
    lock().page = on;
    wake();
}

/// Wakes the feed so it rereads whether it is watched, starting it on first use.
pub fn wake() {
    START.call_once(|| {
        if let Err(e) = std::thread::Builder::new()
            .name("agents-presence".into())
            .spawn(run)
        {
            crate::log::error("AGENTS", &e.to_string());
        }
    });
    WAKE.notify_all();
}

/// The rows of the last scan, one per tool in `Tool::ALL` order; `None` until the first scan finished.
#[must_use]
pub fn rows() -> Option<Vec<Row>> {
    lock().rows.clone()
}

/// Whether the rows changed since the last call, so the notch repaints.
#[must_use]
pub fn take_changed() -> bool {
    std::mem::take(&mut lock().changed)
}

fn watched(state: &State) -> bool {
    state.page || live::current().agents_status
}

fn run() {
    let mut cache: [Option<(PathBuf, SystemTime, String)>; 4] = Default::default();
    loop {
        {
            let mut state = lock();
            while !watched(&state) {
                state = WAKE.wait(state).unwrap_or_else(PoisonError::into_inner);
            }
        }
        let rows = scan(&mut cache);
        {
            let mut state = lock();
            if state.rows.as_ref() != Some(&rows) {
                state.rows = Some(rows);
                state.changed = true;
            }
            // A `watch`/`wake` during the wait cuts it short; the next loop rechecks whether to keep scanning.
            drop(WAKE.wait_timeout(state, SCAN_EVERY));
        }
        crate::notch::wake();
    }
}

/// One scan: processes, newest session files, and the hook board merged into rows.
fn scan(cache: &mut [Option<(PathBuf, SystemTime, String)>; 4]) -> Vec<Row> {
    let processes = count_processes();
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
    let env = |k: &str| std::env::var(k).ok();
    let mut seen: [Seen; 4] = Default::default();
    for (i, tool) in Tool::ALL.into_iter().enumerate() {
        seen[i].processes = processes[i];
        let Some((path, mtime)) = newest_session(tool, &env, home.clone()) else {
            continue;
        };
        seen[i].last_write_ms = Some(unix_ms(mtime));
        if !matches!(&cache[i], Some((p, t, _)) if *p == path && *t == mtime) {
            let (head, tail) = read_ends(&path).unwrap_or_default();
            cache[i] = Some((path, mtime, presence::project_from(tool, &head, &tail)));
        }
        if let Some((_, _, project)) = &cache[i] {
            seen[i].project.clone_from(project);
        }
    }
    let board_now = super::now_ms();
    let hooks = |tool| match tool {
        Tool::Claude => hub::summary(Agent::Claude, board_now),
        Tool::Codex => hub::summary(Agent::Codex, board_now),
        Tool::Agy | Tool::Omp => HookSummary::default(),
    };
    presence::rows(&seen, hooks, unix_ms(SystemTime::now()))
}

fn unix_ms(t: SystemTime) -> i64 {
    t.duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// The newest `*.jsonl` session file of `tool` and its modification time. Antigravity keeps no session file we read.
fn newest_session(
    tool: Tool,
    env: &impl Fn(&str) -> Option<String>,
    home: Option<PathBuf>,
) -> Option<(PathBuf, SystemTime)> {
    use vnotch_core::agents::install::{claude_dir, codex_dir};
    let dirs: Vec<PathBuf> = match tool {
        Tool::Claude => subdirs(&claude_dir(env, home)?.join("projects")),
        // Codex nests sessions by date (YYYY/MM/DD); the two newest day folders cover today and yesterday.
        Tool::Codex => {
            let root = codex_dir(env, home)?.join("sessions");
            let mut days: Vec<PathBuf> = subdirs(&root)
                .iter()
                .flat_map(|y| subdirs(y))
                .flat_map(|m| subdirs(&m))
                .collect();
            days.sort();
            days.split_off(days.len().saturating_sub(2))
        }
        Tool::Omp => subdirs(&home?.join(".omp").join("agent").join("sessions")),
        Tool::Agy => return None,
    };
    dirs.iter()
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
        .filter_map(|e| Some((e.path(), e.metadata().ok()?.modified().ok()?)))
        .max_by_key(|(_, t)| *t)
}

fn subdirs(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir).map_or_else(
        |_| Vec::new(),
        |rd| {
            rd.flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                .map(|e| e.path())
                .collect()
        },
    )
}

/// The first [`HEAD_BYTES`] and last [`TAIL_BYTES`] of a file, as lossy UTF-8.
fn read_ends(path: &Path) -> std::io::Result<(String, String)> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    let mut head = Vec::new();
    (&mut file).take(HEAD_BYTES).read_to_end(&mut head)?;
    let mut tail = Vec::new();
    file.seek(SeekFrom::Start(len.saturating_sub(TAIL_BYTES)))?;
    file.take(TAIL_BYTES).read_to_end(&mut tail)?;
    Ok((
        String::from_utf8_lossy(&head).into_owned(),
        String::from_utf8_lossy(&tail).into_owned(),
    ))
}

/// Running processes per tool, indexed like `Tool::ALL`.
#[cfg(windows)]
fn count_processes() -> [u32; 4] {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    let mut counts = [0u32; 4];
    // SAFETY: takes a process snapshot; the handle is closed below.
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap == INVALID_HANDLE_VALUE {
        return counts;
    }
    // SAFETY: PROCESSENTRY32W is plain data; `dwSize` is set as the API requires.
    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = u32::try_from(size_of::<PROCESSENTRY32W>()).unwrap_or(0);
    // SAFETY: `snap` is a valid snapshot and `entry` a valid, sized out-buffer.
    let mut ok = unsafe { Process32FirstW(snap, &raw mut entry) };
    let mut parents = std::collections::HashMap::new();
    let mut candidates = Vec::new();
    while ok != 0 {
        parents.insert(entry.th32ProcessID, entry.th32ParentProcessID);
        let len = entry
            .szExeFile
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(entry.szExeFile.len());
        let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
        // The exe name filters cheaply; the full path is needed to tell the Claude desktop app from Claude Code.
        if presence::classify(&name).is_some() {
            candidates.push(entry.th32ProcessID);
        }
        // SAFETY: as above.
        ok = unsafe { Process32NextW(snap, &raw mut entry) };
    }
    // SAFETY: `snap` is the handle opened above and is closed exactly once.
    unsafe { CloseHandle(snap) };
    let own = std::process::id();
    for pid in candidates {
        if !presence::descends_from(&parents, pid, own)
            && let Some(tool) = image_path(pid).and_then(|p| presence::classify(&p))
        {
            counts[tool as usize] += 1;
        }
    }
    counts
}

#[cfg(not(windows))]
fn count_processes() -> [u32; 4] {
    [0; 4]
}

#[cfg(windows)]
fn image_path(pid: u32) -> Option<String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    // SAFETY: opens a process handle for a limited query; closed below.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return None;
    }
    let mut buf = [0u16; 1024];
    let mut len = 1024u32;
    // SAFETY: `buf` holds `len` units; `len` carries that capacity in and the length out.
    let ok = unsafe { QueryFullProcessImageNameW(process, 0, buf.as_mut_ptr(), &raw mut len) };
    // SAFETY: `process` is the handle opened above and is closed exactly once.
    unsafe { CloseHandle(process) };
    (ok != 0).then(|| String::from_utf16_lossy(&buf[..(len as usize).min(buf.len())]))
}

