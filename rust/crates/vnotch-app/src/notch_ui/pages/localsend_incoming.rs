//! What the LocalSend page shows of a receive: the strings and numbers of the incoming card (`LocalSendBridge.in-*`),
//! the actions of its buttons, and the offer the notch auto-opens for. All of it is derived from the hub's
//! [`Incoming`], so the page only pushes and routes.

use std::path::Path;
use std::time::Instant;

use crate::i18n;
use crate::localsend::hub::Snapshot;
use crate::localsend::incoming::{Incoming, IncomingState, Offer, Saved};

/// The longest message text pushed to the card; the card elides what does not fit its lines.
const TEXT_CHARS: usize = 400;

/// What kind of card the incoming state draws (`LocalSendBridge.in-kind`; 0 is no card).
pub(super) const ASKING: i32 = 1;
pub(super) const RECEIVING: i32 = 2;
pub(super) const DONE: i32 = 3;
/// Failed or cancelled: a message and the dismiss ×.
pub(super) const ENDED: i32 = 4;

/// The only extensions the Open button starts: passive media and documents. Anything else from another device (a
/// program, a script, a shortcut, an installer, a scriptable image like SVG) gets Show in folder alone.
const OPENED: [&str; 26] = [
    "png", "jpg", "jpeg", "gif", "webp", "bmp", "ico", "heic", "avif", "mp4", "mkv", "mov", "webm",
    "avi", "mp3", "flac", "wav", "ogg", "m4a", "opus", "pdf", "txt", "md", "csv", "json", "log",
];

/// The incoming card in the page's terms.
#[derive(Debug, Clone, PartialEq, Default)]
pub(super) struct View {
    pub kind: i32,
    pub title: String,
    /// The file's name, "3 files", "Message" or the reason of a failure.
    pub summary: String,
    pub size: String,
    /// The names listed under the summary, with a last "+N more" row.
    pub names: Vec<String>,
    /// The text of a message.
    pub text: String,
    /// "Saved to <folder>".
    pub location: String,
    /// 0..1 while receiving.
    pub progress: f32,
    pub percent: String,
    /// "Expires in 1:42" while asking.
    pub expires: String,
    /// Asking with 15 seconds or less left.
    pub expiring: bool,
    pub can_open: bool,
    pub can_show: bool,
    pub can_copy: bool,
}

fn with_alias(key: &str, alias: &str) -> String {
    i18n::tr(key).replace("{0}", alias)
}

/// `bytes` as "812 B", "812 KB", "4.2 MB" or "1.3 GB".
pub(super) fn format_size(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = KB * KB;
    const GB: u64 = MB * KB;
    #[allow(clippy::cast_precision_loss, reason = "a size shown with one decimal")]
    let tenth = |unit: u64| bytes as f64 / unit as f64;
    if bytes < KB {
        format!("{bytes} B")
    } else if bytes < MB {
        format!("{} KB", bytes / KB)
    } else if bytes < GB {
        format!("{:.1} MB", tenth(MB))
    } else {
        format!("{:.1} GB", tenth(GB))
    }
}

fn clipped(text: &str) -> String {
    text.chars().take(TEXT_CHARS).collect()
}

fn names_of(offer: &Offer) -> Vec<String> {
    let mut names = offer.names.clone();
    let more = offer.files.saturating_sub(names.len());
    if more > 0 {
        names.push(i18n::tr("localsend.inMore").replace("{0}", &more.to_string()));
    }
    names
}

/// What an offer is: summary, size and listed names. A single file is named in the summary and listed no further.
fn offer_lines(offer: &Offer) -> (String, String, Vec<String>) {
    if offer.text.is_some() {
        (i18n::tr("localsend.inMessage"), String::new(), Vec::new())
    } else if offer.files == 1 {
        (
            offer.names.first().cloned().unwrap_or_default(),
            format_size(offer.bytes),
            Vec::new(),
        )
    } else {
        (
            i18n::tr("localsend.labelFiles").replace("{0}", &offer.files.to_string()),
            format_size(offer.bytes),
            names_of(offer),
        )
    }
}

/// How long before the time left is shown as running out.
const EXPIRING_SECS: u64 = 15;

/// Whole seconds until `until`, rounded up so the text never reads 0:00 while the offer can still be answered.
fn seconds_left(until: Instant, now: Instant) -> u64 {
    let left = until.saturating_duration_since(now);
    left.as_secs() + u64::from(left.subsec_nanos() > 0)
}

/// `secs` as `m:ss`.
fn clock(secs: u64) -> String {
    format!("{}:{:02}", secs / 60, secs % 60)
}

/// Whether the Open button may start `path`: only by its last extension, and only from [`OPENED`].
pub(super) fn openable(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| OPENED.iter().any(|ok| ok.eq_ignore_ascii_case(e)))
}

fn saved_view(inc: &Incoming, saved: &Saved) -> View {
    let mut view = View {
        kind: DONE,
        title: with_alias("localsend.inDone", &inc.alias),
        ..View::default()
    };
    if let Some(text) = &saved.text {
        view.summary = i18n::tr("localsend.inMessage");
        view.text = clipped(text);
        view.can_copy = true;
        return view;
    }
    let count = saved.files.len();
    view.summary = if saved.failed > 0 {
        i18n::tr("localsend.inPartial")
            .replace("{0}", &count.to_string())
            .replace("{1}", &(count + saved.failed).to_string())
    } else if let [one] = saved.files.as_slice() {
        one.file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
    } else {
        i18n::tr("localsend.labelFiles").replace("{0}", &count.to_string())
    };
    if saved.failed == 0 {
        view.size = format_size(inc.offer.bytes);
    }
    view.location = i18n::tr("localsend.inSaved").replace("{0}", &saved.dir.display().to_string());
    view.can_show = count > 0;
    view.can_open = matches!(saved.files.as_slice(), [one] if openable(one));
    view
}

fn offer_view(inc: &Incoming, kind: i32, title_key: &str) -> View {
    let (summary, size, names) = offer_lines(&inc.offer);
    View {
        kind,
        title: with_alias(title_key, &inc.alias),
        summary,
        size,
        names,
        text: inc.offer.text.as_deref().map_or_else(String::new, clipped),
        ..View::default()
    }
}

fn receiving_view(inc: &Incoming, percent: u8, done: usize) -> View {
    let percent = percent.min(100);
    let files = inc.offer.files;
    View {
        progress: f32::from(percent) / 100.0,
        percent: if files > 1 {
            i18n::tr("localsend.inProgress")
                .replace("{0}", &percent.to_string())
                .replace("{1}", &done.min(files).to_string())
                .replace("{2}", &files.to_string())
        } else {
            format!("{percent}%")
        },
        names: Vec::new(),
        text: String::new(),
        ..offer_view(inc, RECEIVING, "localsend.inReceiving")
    }
}

/// The incoming card for `incoming` at `now`; the default (no card) when there is none.
pub(super) fn view(incoming: Option<&Incoming>, now: Instant) -> View {
    let Some(inc) = incoming else {
        return View::default();
    };
    match &inc.state {
        IncomingState::Asking { until } => {
            let secs = seconds_left(*until, now);
            View {
                expires: i18n::tr("localsend.inExpires").replace("{0}", &clock(secs)),
                expiring: secs <= EXPIRING_SECS,
                ..offer_view(inc, ASKING, "localsend.inAsking")
            }
        }
        IncomingState::Receiving { percent, done } => receiving_view(inc, *percent, *done),
        IncomingState::Done(saved) => saved_view(inc, saved),
        IncomingState::Failed(key) => View {
            kind: ENDED,
            title: with_alias("localsend.inFailed", &inc.alias),
            summary: with_alias(key, &inc.alias),
            ..View::default()
        },
        IncomingState::Cancelled => View {
            names: Vec::new(),
            text: String::new(),
            ..offer_view(inc, ENDED, "localsend.inCancelled")
        },
    }
}

/// What the notch opens itself for, so the user can answer: an offer that waits, by its id, so each opens the notch
/// once. A PIN a device asked for does not: it comes back while the user may be typing elsewhere, and the pill shows
/// it.
pub(crate) fn answer_key(snapshot: &Snapshot) -> Option<u64> {
    snapshot
        .incoming
        .as_ref()
        .filter(|inc| matches!(inc.state, IncomingState::Asking { .. }))
        .map(|inc| inc.id)
}

/// Starts `path` with its default program.
#[cfg(windows)]
pub(super) fn open_file(path: &Path) {
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    use crate::wide::wide;

    let target = wide(&path.display().to_string());
    let verb = wide("open");
    // SAFETY: `verb` and `target` are NUL-terminated and live across the call; a null owner is allowed.
    let result = unsafe {
        ShellExecuteW(
            null_mut(),
            verb.as_ptr(),
            target.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    if (result as isize) <= 32 {
        crate::log::error("LOCALSEND", "could not open a received file");
    }
}

#[cfg(not(windows))]
pub(super) fn open_file(_path: &Path) {}

/// Shows `path` selected in an Explorer window, or opens it when it is a folder.
#[cfg(windows)]
pub(super) fn show_in_folder(path: &Path) {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    let mut explorer = Command::new("explorer.exe");
    if path.is_dir() {
        explorer.arg(path);
    } else {
        explorer.raw_arg(format!("/select,\"{}\"", path.display()));
    }
    if let Err(e) = explorer.spawn() {
        crate::log::error("LOCALSEND", &format!("explorer failed: {e}"));
    }
}

#[cfg(not(windows))]
pub(super) fn show_in_folder(_path: &Path) {}

/// Puts a received message on the clipboard; the history does not record it again. Whether it was copied.
pub(super) fn copy_text(text: &str) -> bool {
    match crate::clipboard_feed::copy_text_unrecorded(text) {
        Ok(()) => true,
        Err(e) => {
            crate::log::error("LOCALSEND", &format!("copy failed: {e:?}"));
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::Duration;

    use super::*;
    use crate::localsend::DeviceKind;
    use crate::localsend::hub::{Transfer, TransferState};

    fn offer(files: usize, names: &[&str], text: Option<&str>) -> Offer {
        Offer {
            files,
            bytes: 3 * 1024 * 1024,
            names: names.iter().map(|n| (*n).to_owned()).collect(),
            text: text.map(str::to_owned),
        }
    }

    fn incoming(offer: Offer, state: IncomingState) -> Incoming {
        Incoming {
            id: 4,
            alias: "Pixel".to_owned(),
            kind: DeviceKind::Mobile,
            offer,
            state,
            started: Instant::now(),
        }
    }

    #[test]
    fn sizes_use_the_unit_that_keeps_them_short() {
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(2048), "2 KB");
        assert_eq!(format_size(3 * 1024 * 1024 + 200 * 1024), "3.2 MB");
        assert_eq!(format_size(5 * 1024 * 1024 * 1024), "5.0 GB");
    }

    #[test]
    fn the_time_left_counts_whole_seconds_up_and_warns_near_the_end() {
        let now = Instant::now();
        assert_eq!(
            clock(seconds_left(now + Duration::from_secs(120), now)),
            "2:00"
        );
        assert_eq!(
            clock(seconds_left(now + Duration::from_millis(61_200), now)),
            "1:02"
        );
        assert_eq!(seconds_left(now, now + Duration::from_secs(5)), 0);
        let expiring = |secs| {
            let until = now + Duration::from_secs(secs);
            view(
                Some(&incoming(
                    offer(1, &["a"], None),
                    IncomingState::Asking { until },
                )),
                now,
            )
            .expiring
        };
        assert!(expiring(15));
        assert!(!expiring(16));
    }

    #[test]
    fn a_message_offer_shows_its_text_and_a_file_offer_its_names_with_the_rest_counted() {
        let now = Instant::now();
        let until = now + Duration::from_secs(60);
        let msg = view(
            Some(&incoming(
                offer(0, &[], Some("hello")),
                IncomingState::Asking { until },
            )),
            now,
        );
        assert_eq!(
            (msg.kind, msg.text.as_str(), msg.names.len()),
            (ASKING, "hello", 0)
        );
        let files = view(
            Some(&incoming(
                offer(5, &["a", "b", "c"], None),
                IncomingState::Asking { until },
            )),
            now,
        );
        assert_eq!(files.names.len(), 4);
        assert_eq!(files.names[..3], ["a", "b", "c"]);
        let one = view(
            Some(&incoming(
                offer(1, &["x.png"], None),
                IncomingState::Asking { until },
            )),
            now,
        );
        assert_eq!((one.summary.as_str(), one.names.len()), ("x.png", 0));
    }

    #[test]
    fn a_long_message_is_cut_at_a_character_boundary() {
        let long = "é".repeat(TEXT_CHARS + 50);
        assert_eq!(clipped(&long).chars().count(), TEXT_CHARS);
    }

    #[test]
    fn receiving_counts_files_only_when_there_are_several() {
        let now = Instant::now();
        let many = view(
            Some(&incoming(
                offer(4, &["a"], None),
                IncomingState::Receiving {
                    percent: 40,
                    done: 1,
                },
            )),
            now,
        );
        assert!((many.progress - 0.4).abs() < 1e-6);
        assert_ne!(many.percent, "40%");
        let single = view(
            Some(&incoming(
                offer(1, &["a"], None),
                IncomingState::Receiving {
                    percent: 7,
                    done: 0,
                },
            )),
            now,
        );
        assert_eq!(single.percent, "7%");
    }

    #[test]
    fn a_saved_file_offers_open_unless_it_could_run_and_a_message_offers_copy() {
        let now = Instant::now();
        let done = |files: &[&str], failed, text: Option<&str>| {
            view(
                Some(&incoming(
                    offer(files.len(), &[], None),
                    IncomingState::Done(Saved {
                        dir: PathBuf::from("/d"),
                        files: files.iter().map(PathBuf::from).collect(),
                        failed,
                        text: text.map(str::to_owned),
                    }),
                )),
                now,
            )
        };
        let photo = done(&["/d/a.png"], 0, None);
        assert!(photo.can_open && photo.can_show && !photo.can_copy);
        assert_eq!(photo.summary, "a.png");
        assert!(!done(&["/d/setup.EXE"], 0, None).can_open);
        assert!(done(&["/d/A.PDF"], 0, None).can_open);
        assert!(!done(&["/d/a.png", "/d/b.png"], 0, None).can_open);
        assert_ne!(done(&["/d/a.png", "/d/b.png"], 1, None).summary, "b.png");
        let msg = done(&[], 0, Some("hi"));
        assert!(msg.can_copy && !msg.can_show && msg.text == "hi");
    }

    fn snapshot(incoming: Option<Incoming>, transfer: Option<Transfer>) -> Snapshot {
        Snapshot {
            status: crate::localsend::hub::Status::Ready,
            me: String::new(),
            address: String::new(),
            pair_url: String::new(),
            phones: Vec::new(),
            transfer,
            incoming,
        }
    }

    #[test]
    fn open_starts_only_passive_types_by_the_last_extension() {
        for ok in [
            "a.png",
            "b.JPG",
            "c.pdf",
            "notes.txt",
            "x.tar.mp3",
            "song.Opus",
        ] {
            assert!(openable(Path::new(ok)), "{ok}");
        }
        for no in [
            "a.pdf.exe",
            "a.txt.lnk",
            "a.url",
            "a.svg",
            "a.html",
            "a.jar",
            "a.cpl",
            "a.appref-ms",
            "a.settingcontent-ms",
            "a.docm",
            "noext",
            "trailing.pdf.",
            "a.pdf ",
            ".pdf.scr",
        ] {
            assert!(!openable(Path::new(no)), "{no}");
        }
    }

    #[test]
    fn only_an_offer_that_waits_makes_the_notch_open() {
        let saving = IncomingState::Receiving {
            percent: 1,
            done: 0,
        };
        let saving = incoming(offer(1, &["a"], None), saving);
        assert_eq!(answer_key(&snapshot(Some(saving), None)), None);
        let until = Instant::now() + Duration::from_secs(5);
        let asking = incoming(offer(1, &["a"], None), IncomingState::Asking { until });
        assert_eq!(answer_key(&snapshot(Some(asking), None)), Some(4));
    }

    #[test]
    fn a_pin_request_does_not_open_the_notch() {
        let pin = Transfer {
            phone_id: 1,
            alias: "P".to_owned(),
            label: String::new(),
            state: TransferState::PinNeeded { wrong: true },
            started: Instant::now(),
        };
        assert_eq!(answer_key(&snapshot(None, Some(pin))), None);
    }
}
