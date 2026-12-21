//! Turning a name a sender chose into a file under the save folder. The sender controls the name, so every part is
//! cleaned for Windows (no separators, drive letters, streams, device names or trailing dots), the result never leaves
//! the folder, the path stays under `MAX_PATH`, and an existing file is never replaced.

use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

/// `MAX_PATH` less its terminating NUL, in UTF-16 units.
const MAX_PATH: usize = 259;
/// Room kept for the ` (999)` of a taken name and the `.part` of the file being written.
const SUFFIX_ROOM: usize = 11;
/// Longest part of a path, in UTF-16 units.
const PART_MAX: usize = 120;
/// Most folders kept from a sender's path.
const DEPTH_MAX: usize = 16;
/// The shortest file name worth keeping when the save folder's path is long.
const NAME_MIN: usize = 8;
/// How many ` (n)` variants are tried for a taken name.
const VARIANTS: u32 = 1000;
/// Longest extension kept apart when a name is shortened, in UTF-16 units.
const EXT_MAX: usize = 16;

/// Names Windows maps to devices, whatever their extension.
const RESERVED: [&str; 33] = [
    "CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$", "CLOCK$", "COM0", "COM1", "COM2", "COM3",
    "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "COM¹", "COM²", "COM³", "LPT0", "LPT1", "LPT2",
    "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9", "LPT¹", "LPT²", "LPT³",
];

/// The sender's `name` as safe parts: folders, then the file name. Never empty and never `.`/`..`.
#[must_use]
pub fn sanitize(name: &str) -> Vec<String> {
    let mut parts: Vec<String> = name.split(['/', '\\']).filter_map(part).collect();
    if parts.len() > DEPTH_MAX + 1 {
        parts.drain(..parts.len() - DEPTH_MAX - 1);
    }
    if parts.is_empty() {
        parts.push("file".to_owned());
    }
    parts
}

/// One cleaned path part, or `None` when nothing is left of it.
fn part(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let cleaned = cleaned.trim_start_matches(' ').trim_end_matches(['.', ' ']);
    if cleaned.is_empty() {
        return None;
    }
    Some(fit(cleaned, PART_MAX))
}

/// Whether Windows maps `name` to a device, whatever its extension.
fn is_reserved(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end_matches(' ')
        .to_uppercase();
    RESERVED.contains(&stem.as_str())
}

fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

/// `(stem, extension with its dot)`; a leading dot or an overlong extension is part of the stem.
fn split_ext(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(dot) if dot > 0 && units(&name[dot..]) <= EXT_MAX => name.split_at(dot),
        _ => (name, ""),
    }
}

/// `name` cut to `max` UTF-16 units, keeping its extension, and kept off the device names (checked after the cut,
/// which can leave one: `CONSOLE.abcd` cut to 8 is `CON.abcd`).
fn fit(name: &str, max: usize) -> String {
    let short = cut(name, max);
    if is_reserved(&short) {
        // A leading `_` never starts a device name, so the second cut cannot make one.
        cut(&format!("_{short}"), max)
    } else {
        short
    }
}

/// `name` cut to `max` UTF-16 units, keeping its extension.
fn cut(name: &str, max: usize) -> String {
    if units(name) <= max {
        return name.to_owned();
    }
    let (stem, ext) = split_ext(name);
    let room = max.saturating_sub(units(ext));
    let mut kept = String::new();
    for c in stem.chars() {
        if units(&kept) + c.len_utf16() > room {
            break;
        }
        kept.push(c);
    }
    let kept = kept.trim_end_matches(['.', ' ']);
    let kept = if kept.is_empty() { "_" } else { kept };
    format!("{kept}{ext}")
}

/// `parts` shortened so a file under a folder of `dir_units` stays under `MAX_PATH`: folders go first, then the
/// name is cut. `None` when even a short name does not fit.
fn plan(dir_units: usize, mut parts: Vec<String>) -> Option<Vec<String>> {
    let budget = MAX_PATH.checked_sub(dir_units + 1 + SUFFIX_ROOM)?;
    let len = |parts: &[String]| {
        parts
            .iter()
            .map(|p| units(p) + 1)
            .sum::<usize>()
            .saturating_sub(1)
    };
    while len(&parts) > budget && parts.len() > 1 {
        parts.remove(0);
    }
    if budget < NAME_MIN {
        return None;
    }
    let last = parts.pop()?;
    parts.push(fit(&last, budget));
    Some(parts)
}

/// A file reserved for an upload: the empty final file, so no one else takes its name, and the `.part` being written.
#[derive(Debug)]
pub struct Reserved {
    /// Where the file ends up.
    pub path: PathBuf,
    /// Where it is written; renamed over [`Self::path`] once complete.
    pub part: PathBuf,
    /// The open `.part`.
    pub file: File,
    /// The folders made for it, outermost first.
    made: Vec<PathBuf>,
}

impl Reserved {
    /// Closes the `.part` once it is written.
    #[must_use]
    pub fn close(self) -> Written {
        drop(self.file);
        Written {
            path: self.path,
            part: self.part,
            made: self.made,
        }
    }

    /// Removes both files, and the folders made for them that are left empty, after a failed upload.
    pub fn discard(self) {
        self.close().discard();
    }
}

/// A reserved file whose `.part` is written and closed.
#[derive(Debug)]
pub struct Written {
    /// Where the file ends up.
    pub path: PathBuf,
    /// The written file.
    pub part: PathBuf,
    made: Vec<PathBuf>,
}

impl Written {
    /// Moves the `.part` over the reserved name; false, after [`Self::discard`], when that fails.
    #[must_use]
    pub fn publish(&self) -> bool {
        let moved = fs::rename(&self.part, &self.path).is_ok();
        if !moved {
            self.discard();
        }
        moved
    }

    /// Removes both files and the folders made for them that are left empty.
    pub fn discard(&self) {
        let _ = fs::remove_file(&self.part);
        let _ = fs::remove_file(&self.path);
        remove_empty(&self.made);
    }
}

/// Removes the folders `made` (outermost first) that are empty, innermost first.
fn remove_empty(made: &[PathBuf]) {
    for dir in made.iter().rev() {
        let _ = fs::remove_dir(dir);
    }
}

/// Reserves a file for the sender's `name` under `dir` (which must exist): its folders are made, a taken name gets
/// ` (1)`, ` (2)`, … Folders that are links are refused. Folders made on the way are removed again on failure.
///
/// # Errors
/// When `dir` is unusable, the name cannot fit or be made, or a folder on the way leads out of `dir`.
pub fn reserve(dir: &Path, name: &str) -> io::Result<Reserved> {
    let mut made = Vec::new();
    match place(dir, name, &mut made) {
        Ok(reserved) => Ok(Reserved { made, ..reserved }),
        Err(e) => {
            remove_empty(&made);
            Err(e)
        }
    }
}

/// [`reserve`], noting each folder it makes in `made`.
fn place(dir: &Path, name: &str, made: &mut Vec<PathBuf>) -> io::Result<Reserved> {
    let root = dir.canonicalize()?;
    let parts =
        plan(units(&dir.to_string_lossy()), sanitize(name)).ok_or(ErrorKind::InvalidFilename)?;
    let (file, folders) = parts.split_last().ok_or(ErrorKind::InvalidFilename)?;
    let mut at = dir.to_path_buf();
    for folder in folders {
        at.push(folder);
        match fs::create_dir(&at) {
            Ok(()) => made.push(at.clone()),
            Err(e) if e.kind() != ErrorKind::AlreadyExists => return Err(e),
            Err(_) => {}
        }
        let meta = fs::symlink_metadata(&at)?;
        if !meta.is_dir() || meta.file_type().is_symlink() {
            return Err(ErrorKind::NotADirectory.into());
        }
    }
    if !at.canonicalize()?.starts_with(&root) {
        return Err(ErrorKind::PermissionDenied.into());
    }
    let (stem, ext) = split_ext(file);
    for n in 0..VARIANTS {
        let name = if n == 0 {
            file.clone()
        } else {
            format!("{stem} ({n}){ext}")
        };
        if let Some(reserved) = claim(at.join(&name), at.join(format!("{name}.part")))? {
            return Ok(reserved);
        }
    }
    Err(ErrorKind::AlreadyExists.into())
}

/// Creates `path` and `part`, both new; `None` when either is taken.
fn claim(path: PathBuf, part: PathBuf) -> io::Result<Option<Reserved>> {
    let new = |p: &Path| OpenOptions::new().write(true).create_new(true).open(p);
    let taken = |e: &io::Error, p: &Path| {
        e.kind() == ErrorKind::AlreadyExists || fs::symlink_metadata(p).is_ok()
    };
    if let Err(e) = new(&path) {
        return if taken(&e, &path) { Ok(None) } else { Err(e) };
    }
    match new(&part) {
        Ok(file) => Ok(Some(Reserved {
            path,
            part,
            file,
            made: Vec::new(),
        })),
        Err(e) => {
            let _ = fs::remove_file(&path);
            if taken(&e, &part) { Ok(None) } else { Err(e) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("vnotch-ls-name-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dir");
        dir
    }

    #[test]
    fn hostile_names_become_plain_parts() {
        let cases: [(&str, &[&str]); 12] = [
            ("../../etc/passwd", &["etc", "passwd"]),
            ("..\\..\\Windows\\win.ini", &["Windows", "win.ini"]),
            ("C:\\Users\\x\\evil.exe", &["C_", "Users", "x", "evil.exe"]),
            ("\\\\server\\share\\f.txt", &["server", "share", "f.txt"]),
            ("report.txt:secret", &["report.txt_secret"]),
            ("CON", &["_CON"]),
            ("nul.txt", &["_nul.txt"]),
            ("Com1 .tar.gz", &["_Com1 .tar.gz"]),
            ("a<b>c\"d|e?f*g", &["a_b_c_d_e_f_g"]),
            ("tab\there\u{7}", &["tab_here_"]),
            ("trailing. . ", &["trailing"]),
            ("", &["file"]),
        ];
        for (raw, want) in cases {
            assert_eq!(sanitize(raw), want, "{raw:?}");
        }
        assert_eq!(sanitize("photos/2024/a.jpg"), ["photos", "2024", "a.jpg"]);
        assert_eq!(sanitize("./.hidden"), [".hidden"]);
        assert_eq!(sanitize("LPT³.log"), ["_LPT³.log"]);
        assert_eq!(sanitize("CONSOLE.txt"), ["CONSOLE.txt"]);
    }

    #[test]
    fn long_parts_and_deep_paths_are_bounded() {
        let long = format!("{}.jpeg", "a".repeat(300));
        let parts = sanitize(&long);
        assert_eq!(units(&parts[0]), PART_MAX);
        assert!(parts[0].ends_with(".jpeg"));
        let deep = "d/".repeat(40) + "f";
        assert_eq!(sanitize(&deep).len(), DEPTH_MAX + 1);
        let planned =
            plan(200, vec!["folder".repeat(5), "name".repeat(30) + ".txt"]).expect("fits");
        assert_eq!(planned.len(), 1, "folders go first");
        assert!(200 + 1 + units(&planned[0]) + SUFFIX_ROOM <= MAX_PATH);
        assert!(planned[0].ends_with(".txt"));
        assert_eq!(plan(250, vec!["x.txt".to_owned()]), None);
    }

    #[test]
    fn a_taken_name_gets_a_number_and_folders_are_kept() {
        let dir = temp("unique");
        let first = reserve(&dir, "docs/a.txt").expect("first");
        assert_eq!(first.path, dir.join("docs").join("a.txt"));
        assert!(first.part.ends_with("a.txt.part"));
        let second = reserve(&dir, "docs/a.txt").expect("second");
        assert_eq!(second.path, dir.join("docs").join("a (1).txt"));
        second.discard();
        assert!(!dir.join("docs").join("a (1).txt").exists());
        assert_eq!(
            reserve(&dir, "docs/a.txt").expect("again").path,
            dir.join("docs").join("a (1).txt")
        );
        let escaped = reserve(&dir, "../../outside.txt").expect("kept inside");
        assert_eq!(escaped.path, dir.join("outside.txt"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_is_a_link_is_refused() {
        let dir = temp("link");
        let outside = temp("link-target");
        std::os::unix::fs::symlink(&outside, dir.join("sub")).expect("link");
        assert!(reserve(&dir, "sub/x.txt").is_err());
        assert_eq!(fs::read_dir(&outside).expect("read").count(), 0);
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&outside);
    }

    #[test]
    fn a_shortened_name_never_becomes_a_device_name() {
        assert_eq!(
            cut("CONSOLE.abcd", 8),
            "CON.abcd",
            "the cut alone would make one"
        );
        assert_eq!(fit("CONSOLE.abcd", 8), "_CO.abcd");
        assert_eq!(fit("COM1x.txt", 8), "_COM.txt");
        assert!(!is_reserved(&fit("AUXILIARY.abcd", 8)));
        assert_eq!(fit("photo.jpeg", 120), "photo.jpeg");
    }

    #[test]
    fn a_discarded_file_takes_the_empty_folders_made_for_it() {
        let dir = temp("cleanup");
        fs::create_dir_all(dir.join("kept")).expect("existing folder");
        reserve(&dir, "kept/new/deeper/a.txt")
            .expect("reserved")
            .discard();
        assert!(dir.join("kept").exists(), "a folder that was there stays");
        assert!(!dir.join("kept").join("new").exists());
        let kept = reserve(&dir, "x/a.txt").expect("first");
        reserve(&dir, "x/b.txt").expect("second").discard();
        assert!(kept.part.exists(), "a folder still in use stays");
        let written = kept.close();
        assert!(written.publish());
        assert_eq!(fs::read_dir(dir.join("x")).expect("x").count(), 1);
        let _ = fs::remove_dir_all(&dir);
    }
}
