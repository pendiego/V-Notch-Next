//! Filter and text formatting of Windows toast notifications (C# `AppNotificationService` native
//! `vn_notify_evaluate_and_format_v2`).
//!
//! A toast is dropped when it came from V-Notch itself, is older than [`STALE_MS`], repeats an ID or the
//! content of a toast seen within [`DUPLICATE_CONTENT_MS`], or has no text. The remaining toast gets a
//! display app name and tidy title and body.

use std::collections::VecDeque;
use std::path::Path;

/// Toasts older than this are stale and dropped.
pub const STALE_MS: i64 = 30_000;
/// The same content within this window counts as a duplicate.
pub const DUPLICATE_CONTENT_MS: i64 = 8_000;
/// Toasts remembered for the duplicate checks.
pub const SEEN_CAP: usize = 64;

/// A toast as the OS reports it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RawToast {
    /// `UserNotification.Id`.
    pub id: u32,
    /// Creation time in Unix milliseconds.
    pub creation_unix_ms: i64,
    /// Application user model ID or executable path; may be empty.
    pub app_id: String,
    /// Application display name; may be empty.
    pub app_name: String,
    /// First text line of the toast.
    pub title: String,
    /// Remaining text lines, joined with `\n`.
    pub body: String,
}

/// A toast that passed the filter, ready to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Accepted {
    /// Display name of the sending app.
    pub app_name: String,
    /// Title line.
    pub title: String,
    /// Body text; empty when there is nothing beyond the title.
    pub body: String,
    /// Site origin of a browser notification, when its attribution line names one.
    pub site: Option<String>,
}

#[derive(Debug, Clone)]
struct Seen {
    id: u32,
    /// Lower-cased `app / title / body`; `None` for toasts that were already on screen at start.
    content: Option<String>,
    at_unix_ms: i64,
}

/// The toast filter with its memory of recent toasts.
#[derive(Debug, Clone, Default)]
pub struct ToastFilter {
    seen: VecDeque<Seen>,
}

impl ToastFilter {
    /// Forgets every toast seen so far.
    pub fn reset(&mut self) {
        self.seen.clear();
    }

    /// Whether the toast with `id` was already seen; [`Self::evaluate`] skips such a toast, so the caller may too.
    #[must_use]
    pub fn has_seen(&self, id: u32) -> bool {
        self.seen.iter().any(|s| s.id == id)
    }

    /// Remembers a toast that existed before monitoring began, so it is never shown.
    pub fn seed(&mut self, id: u32, creation_unix_ms: i64) {
        self.remember(Seen {
            id,
            content: None,
            at_unix_ms: creation_unix_ms,
        });
    }

    /// Runs `toast` through the filter at `now_unix_ms`. Returns the formatted toast when it should show.
    pub fn evaluate(&mut self, toast: &RawToast, now_unix_ms: i64) -> Option<Accepted> {
        if self.seen.iter().any(|s| s.id == toast.id) {
            return None;
        }
        let accepted = (!is_self(toast) && now_unix_ms - toast.creation_unix_ms <= STALE_MS)
            .then(|| format_toast(toast))
            .flatten()
            .filter(|accepted| {
                let content = content_key(accepted);
                !self.seen.iter().any(|s| {
                    s.content.as_deref() == Some(content.as_str())
                        && now_unix_ms - s.at_unix_ms <= DUPLICATE_CONTENT_MS
                })
            });
        let content = accepted.as_ref().map(content_key);
        self.remember(Seen {
            id: toast.id,
            content,
            at_unix_ms: now_unix_ms,
        });
        accepted
    }

    fn remember(&mut self, seen: Seen) {
        if self.seen.len() >= SEEN_CAP {
            self.seen.pop_front();
        }
        self.seen.push_back(seen);
    }
}

/// Toasts from V-Notch itself. Its IDs and names contain `vnotch` once hyphens and dots are removed.
fn is_self(toast: &RawToast) -> bool {
    [&toast.app_id, &toast.app_name].iter().any(|text| {
        text.to_lowercase()
            .chars()
            .filter(|c| !matches!(c, '-' | '.' | '_' | ' '))
            .collect::<String>()
            .contains("vnotch")
    })
}

fn content_key(accepted: &Accepted) -> String {
    format!(
        "{}\n{}\n{}",
        accepted.app_name.to_lowercase(),
        accepted.title.to_lowercase(),
        accepted.body.to_lowercase()
    )
}

fn format_toast(toast: &RawToast) -> Option<Accepted> {
    let app_name = display_app_name(&toast.app_name, &toast.app_id);
    let raw_lines: Vec<String> = std::iter::once(toast.title.clone())
        .chain(toast.body.lines().map(str::to_owned))
        .collect();
    let site = crate::notify::site::browser_site(&toast.app_id, &raw_lines);
    let mut title = collapse_ws(&toast.title);
    let mut lines = body_lines(&toast.body);
    strip_app_prefix(&mut title, &app_name);
    if !lines.is_empty() && title.eq_ignore_ascii_case(&app_name) {
        title = lines.remove(0);
    }
    if title.is_empty() && !lines.is_empty() {
        title = lines.remove(0);
    }
    if title.is_empty() {
        return None;
    }
    let mut body = join_body(&lines);
    if body.eq_ignore_ascii_case(&title) {
        body.clear();
    }
    Some(Accepted {
        app_name,
        title,
        body,
        site,
    })
}

/// Collapses runs of whitespace (including line breaks) to single spaces and trims the ends.
fn collapse_ws(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The non-empty, collapsed lines of a toast body.
fn body_lines(body: &str) -> Vec<String> {
    body.lines()
        .map(collapse_ws)
        .filter(|line| !line.is_empty())
        .collect()
}

/// One line stays as is; more lines keep the first on its own line and join the rest with spaces.
fn join_body(lines: &[String]) -> String {
    match lines {
        [] => String::new(),
        [only] => only.clone(),
        [first, rest @ ..] => format!("{first}\n{}", rest.join(" ")),
    }
}

/// The app name shown: the sender's own name when given, else derived from its app ID.
fn display_app_name(name: &str, app_id: &str) -> String {
    let name = collapse_ws(name);
    if name.is_empty() {
        derive_app_name(app_id)
    } else {
        name
    }
}

/// A file stem for an executable path; for a package user model ID, its last dotted segment after the
/// publisher suffix (`Microsoft.WindowsTerminal_8wekyb3d8bbwe!App` gives `WindowsTerminal`).
fn derive_app_name(app_id: &str) -> String {
    if app_id.contains('\\') || app_id.contains('/') {
        return Path::new(app_id)
            .file_stem()
            .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
    }
    let package = app_id.split('!').next().unwrap_or_default();
    let family = package.split('_').next().unwrap_or_default();
    family
        .rsplit('.')
        .find(|segment| !segment.is_empty())
        .unwrap_or_default()
        .to_owned()
}

/// Removes an app-name prefix such as `windowsterminal — ` from a title, keeping what follows the dash.
fn strip_app_prefix(title: &mut String, app_name: &str) {
    if app_name.is_empty() || !title.is_char_boundary(app_name.len()) {
        return;
    }
    if !title[..app_name.len()].eq_ignore_ascii_case(app_name) {
        return;
    }
    let rest = title[app_name.len()..].trim_start();
    let Some(rest) = rest
        .strip_prefix('\u{2014}')
        .or_else(|| rest.strip_prefix('\u{2013}'))
    else {
        return;
    };
    let rest = rest.trim();
    if !rest.is_empty() {
        *title = rest.to_owned();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toast(id: u32, app_id: &str, title: &str, body: &str) -> RawToast {
        RawToast {
            id,
            creation_unix_ms: NOW,
            app_id: app_id.to_owned(),
            app_name: String::new(),
            title: title.to_owned(),
            body: body.to_owned(),
        }
    }

    const NOW: i64 = 1_700_000_000_000;

    #[test]
    fn aumid_is_derived_and_text_is_tidied() {
        let mut filter = ToastFilter::default();
        let t = toast(
            1,
            "com.squirrel.Discord.Discord",
            "  Alex   Message  ",
            "Hey   there\r\n\r\nAre you free tonight?  ",
        );
        let out = filter.evaluate(&t, NOW).expect("accepted");
        assert_eq!(out.app_name, "Discord");
        assert_eq!(out.title, "Alex Message");
        assert_eq!(out.body, "Hey there\nAre you free tonight?");
    }

    #[test]
    fn duplicate_id_and_content_are_rejected() {
        let mut filter = ToastFilter::default();
        let first = toast(101, "com.squirrel.Discord.Discord", "Alex", "Hi");
        assert!(filter.evaluate(&first, NOW).is_some());
        assert!(filter.evaluate(&first, NOW + 100).is_none());
        let same_content = toast(102, "com.squirrel.Discord.Discord", "Alex", "Hi");
        assert!(filter.evaluate(&same_content, NOW + 1_500).is_none());
        assert!(filter.has_seen(102), "a duplicate is remembered");
        assert!(
            filter
                .evaluate(&same_content, NOW + DUPLICATE_CONTENT_MS + 1)
                .is_none(),
            "the duplicate never comes back once its window has passed"
        );
        let later = toast(103, "com.squirrel.Discord.Discord", "Alex", "Hi");
        assert!(
            filter
                .evaluate(&later, NOW + DUPLICATE_CONTENT_MS + 1)
                .is_some()
        );
    }

    #[test]
    fn self_stale_and_empty_toasts_are_rejected() {
        let mut filter = ToastFilter::default();
        assert!(
            filter
                .evaluate(&toast(1, "com.v-notch.desktop", "Hi", "x"), NOW)
                .is_none()
        );
        let mut stale = toast(2, "app.test", "Old", "Msg");
        stale.creation_unix_ms = NOW - STALE_MS - 1;
        assert!(filter.evaluate(&stale, NOW).is_none());
        assert!(
            filter
                .evaluate(&toast(3, "app.test", "  \t  ", "\r\n"), NOW)
                .is_none()
        );
        for id in [1, 2, 3] {
            assert!(filter.has_seen(id), "rejected toast {id} is remembered");
        }
    }

    #[test]
    fn browser_attribution_survives_multiline_body() {
        let mut filter = ToastFilter::default();
        let browser = toast(
            5,
            "Brave.Brave.ABCDEF",
            "Maria",
            "Oi\nsegunda linha\nweb.whatsapp.com",
        );
        let out = filter.evaluate(&browser, NOW).expect("accepted");
        assert_eq!(out.site.as_deref(), Some("https://web.whatsapp.com"));
    }

    #[test]
    fn app_prefix_is_stripped_and_app_title_moves_to_the_body() {
        let mut filter = ToastFilter::default();
        let prefixed = toast(
            4,
            "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App",
            "windowsterminal \u{2014} Build succeeded",
            "0 errors",
        );
        let out = filter.evaluate(&prefixed, NOW).expect("accepted");
        assert_eq!(out.app_name, "WindowsTerminal");
        assert_eq!(out.title, "Build succeeded");
        assert_eq!(out.body, "0 errors");
    }
}
