//! Row text for the Slint view model: labels, hints, status lines,
//! badges, slider values, button captions and the performance preset copy. Reads settings, never paints.

use vnotch_core::settings::model::NotchSettings;
#[cfg(windows)]
use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
#[cfg(windows)]
use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};

use super::edit::preset_ids;
use super::pages::PAGES;
use super::schema::{Button, Control, Hint, Range, Row, Tone};
use super::search::{Entry, searchable};
use super::ui::Ui;
use super::{has_tr, tr_fmt, value};
use crate::i18n;

pub(super) fn shown_badge(r: &Row, s: &NotchSettings) -> Option<&'static str> {
    let key = r.badge?;
    r.badge_when.is_none_or(|p| p(s)).then_some(key)
}

pub(super) fn hint_text(r: &Row, s: &NotchSettings) -> Option<String> {
    if let Some(why) = r.off_hint.filter(|_| r.enabled.is_some_and(|p| !p(s))) {
        return Some(i18n::tr(why));
    }
    let text = match r.hint {
        Hint::None => return None,
        Hint::Auto => {
            let key = format!("{}.hint", r.label);
            if !has_tr(&key) {
                return None;
            }
            i18n::tr(&key)
        }
        Hint::Key(k) => i18n::tr(k),
        Hint::Dynamic(f) => f(s),
    };
    (!text.trim().is_empty()).then_some(text)
}

pub(super) fn label_text(ui: &Ui, entry: Entry) -> String {
    let r = entry.row();
    let label = i18n::tr(r.label);
    if ui.searching() {
        format!("{} · {label}", i18n::tr(PAGES[entry.page].label))
    } else {
        label
    }
}

pub(super) fn section_summary(ui: &Ui, heading: usize) -> String {
    let mut labels: Vec<String> = Vec::new();
    let rows = PAGES[ui.page].rows.iter().enumerate().skip(heading + 1);
    for (row, r) in rows.take_while(|(_, r)| !matches!(r.control, Control::Section)) {
        if r.child || !searchable(r) || !ui.visible(Entry { page: ui.page, row }) {
            continue;
        }
        let label = match r.control {
            Control::Button(b) if r.label.is_empty() => caption(&b, &ui.draft),
            _ => i18n::tr(r.label),
        };
        if !labels.contains(&label) {
            labels.push(label);
        }
    }
    labels.join(", ")
}

/// Status, hint and notice lines of a row in drawing order, each with its tone and optional progress percent.
pub(super) fn secondary(ui: &Ui, entry: Entry) -> Vec<(String, Tone, Option<u8>)> {
    let r = entry.row();
    let mut out = Vec::new();
    let status = match r.control {
        Control::Status(f) => Some(f),
        Control::Button(b) => b.status,
        _ => None,
    };
    if let Some(n) = status.and_then(|f| f(&ui.draft)) {
        out.push((n.text, n.tone, n.progress));
    }
    if let Some(h) = hint_text(r, &ui.draft) {
        out.push((h, Tone::Muted, None));
    }
    if let Some(n) = ui.notice(entry) {
        out.push((n.text.clone(), n.tone, n.progress));
    }
    out
}

pub(super) fn caption(b: &Button, s: &NotchSettings) -> String {
    b.caption_fn.map_or_else(|| i18n::tr(b.caption), |f| f(s))
}

/// Value text of a slider (C# `ElasticSlider.UpdateValueText`: integer + unit, `Auto` at 0 fps).
pub(super) fn slider_text(shown: f64, range: Range) -> String {
    let unit = if has_tr(range.unit) {
        i18n::tr(range.unit)
    } else {
        range.unit.to_owned()
    };
    if range.unit == " fps" && shown.round() == 0.0 {
        return i18n::tr("settings.fps.auto");
    }
    format!("{}{unit}", value::number_text(shown, range.step))
}

/// One preset row: its selection id and the copy shown beside it.
pub(super) struct PresetCopy {
    pub(super) id: i32,
    pub(super) title: String,
    pub(super) description: String,
}

pub(super) fn preset_copies(ui: &Ui) -> Vec<PresetCopy> {
    let state = ui.presets.as_ref();
    let has_backup = state.is_some_and(|p| p.has_user_backup);
    let saved = state.map_or(0, |p| p.backup_saved_at_unix_ms);
    preset_ids(has_backup)
        .into_iter()
        .map(|id| {
            let (title, description) = preset_texts(ui, id, saved);
            PresetCopy {
                id,
                title,
                description,
            }
        })
        .collect()
}

fn preset_texts(ui: &Ui, id: i32, saved_ms: i64) -> (String, String) {
    let key = match id {
        -2 => {
            return (
                i18n::tr("settings.performance.preset.backup"),
                tr_fmt(
                    "settings.performance.preset.backup.desc",
                    &[&local_hhmm(saved_ms)],
                ),
            );
        }
        0 => "settings.performance.preset.eco",
        1 => "settings.performance.preset.everyday",
        2 => "settings.performance.preset.balanced",
        _ => "settings.performance.preset.high",
    };
    let mut title = i18n::tr(key);
    if id == ui.recommended {
        title = format!(
            "{title} · {}",
            i18n::tr("settings.performance.preset.recommended")
        );
    }
    (title, i18n::tr(&format!("{key}.desc")))
}

/// `HH:mm` local time of `unix_ms` (C# `ResolveBackupTimeText`; now when unknown).
#[cfg(windows)]
fn local_hhmm(unix_ms: i64) -> String {
    const UNIX_TO_FILETIME_100NS: i64 = 116_444_736_000_000_000;
    let ms = if unix_ms > 0 {
        unix_ms
    } else {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as i64)
    };
    let ticks = ms * 10_000 + UNIX_TO_FILETIME_100NS;
    let ft = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    // SAFETY: SYSTEMTIME is plain data; both conversions write only through the given out-pointers.
    unsafe {
        let mut utc: SYSTEMTIME = std::mem::zeroed();
        let mut local: SYSTEMTIME = std::mem::zeroed();
        if FileTimeToSystemTime(&raw const ft, &raw mut utc) == 0
            || SystemTimeToTzSpecificLocalTime(std::ptr::null(), &raw const utc, &raw mut local)
                == 0
        {
            return String::new();
        }
        format!("{:02}:{:02}", local.wHour, local.wMinute)
    }
}

#[cfg(not(windows))]
fn local_hhmm(unix_ms: i64) -> String {
    let secs = if unix_ms > 0 {
        unix_ms / 1000
    } else {
        crate::local_time::now_unix_sec()
    };
    crate::local_time::local_parts(secs)
        .map_or_else(String::new, |t| format!("{:02}:{:02}", t.wHour, t.wMinute))
}
