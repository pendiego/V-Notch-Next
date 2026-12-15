//! The Voice typing settings page: install the on-device Whisper model, turn dictation on or off,
//! and choose its shortcut and spoken language. The model files and the download live in
//! [`crate::speech`]; this page only reads its state and starts, cancels or removes the install.

#![allow(
    clippy::unnecessary_wraps,
    reason = "button actions and status rows share the `ActionFn` and `StatusFn` signatures"
)]

use vnotch_core::settings::model::NotchSettings;
use vnotch_core::speech::{LANGUAGES, total_download_bytes};

use super::pages::{hotkey_hint, hotkey_row};
use super::schema::{
    ActionCx, Button, Choice, Confirm, Hint, Notice, Options, Row, Store, TextKind, Tone,
};
use crate::i18n::{tr, tr_with};
use crate::speech::{
    InstallState, cancel_install, install_state, is_listening, remove, start_install,
};
use crate::translation::math::format_bytes;

const INSTALL_CONFIRM: Confirm = Confirm {
    title: "settings.speech.install.title",
    message: "settings.speech.install.confirm",
    detail: Some("https://github.com/ggml-org/whisper.cpp"),
    danger: false,
};

const REMOVE_CONFIRM: Confirm = Confirm {
    title: "settings.speech.remove.title",
    message: "settings.speech.remove.confirm",
    detail: None,
    danger: true,
};

const fn action(button: Button) -> Row {
    Row::button("", button).hint(Hint::None)
}

/// Whole percent of a download, `0` while its size is unknown.
fn percent(done: u64, total: u64) -> u64 {
    (done.min(total) * 100).checked_div(total).unwrap_or(0)
}

fn missing_or_failed(_: &NotchSettings) -> bool {
    matches!(
        install_state(),
        InstallState::Missing | InstallState::Failed(_)
    )
}

fn downloading(_: &NotchSettings) -> bool {
    matches!(install_state(), InstallState::Downloading { .. })
}

fn installed(_: &NotchSettings) -> bool {
    matches!(install_state(), InstallState::Installed)
}

fn typing_on(s: &NotchSettings) -> bool {
    s.speech_to_text_enabled
}

fn idle(_: &NotchSettings) -> bool {
    !is_listening()
}

fn status_line(_: &NotchSettings) -> Option<Notice> {
    Some(match install_state() {
        InstallState::Missing => Notice::new(
            tr_with(
                "settings.speech.status.missing",
                &[format_bytes(total_download_bytes()).as_str()],
            ),
            Tone::Warning,
        ),
        InstallState::Downloading { done, total } => Notice::new(
            tr_with(
                "settings.speech.status.downloading",
                &[percent(done, total).to_string().as_str()],
            ),
            Tone::Muted,
        ),
        InstallState::Installed => {
            Notice::new(tr("settings.speech.status.installed"), Tone::Success)
        }
        InstallState::Failed(key) => Notice::new(tr(key), Tone::Error),
    })
}

fn install(cx: &mut ActionCx<'_>) -> Option<Notice> {
    // Local-only mode turned off in the window but not saved yet must still block the download.
    let result = if super::live::baseline().enable_local_only_mode {
        Err("speech.install.localOnly")
    } else {
        start_install(cx.draft)
    };
    result.err().map(|key| Notice::new(tr(key), Tone::Error))
}

fn cancel(_: &mut ActionCx<'_>) -> Option<Notice> {
    cancel_install();
    None
}

fn cancel_caption(_: &NotchSettings) -> String {
    let done = match install_state() {
        InstallState::Downloading { done, total } => percent(done, total),
        _ => 0,
    };
    tr_with("settings.speech.cancel", &[done.to_string().as_str()])
}

fn remove_model(_: &mut ActionCx<'_>) -> Option<Notice> {
    remove().err().map(|key| Notice::new(tr(key), Tone::Error))
}

fn language_choices(_: &NotchSettings) -> Vec<Choice> {
    LANGUAGES
        .iter()
        .map(|&(code, endonym)| {
            let label = if code == "auto" {
                tr("settings.speech.language.auto")
            } else {
                endonym.to_owned()
            };
            Choice::new(code, label)
        })
        .collect()
}

/// The Voice typing page rows.
pub const ROWS: &[Row] = &[
    Row::section("settings.speech.title").open(),
    Row::note("settings.speech.intro"),
    Row::status("", status_line),
    action(Button {
        primary: true,
        ..Button::new("settings.speech.install", install).confirm(INSTALL_CONFIRM)
    })
    .shown(missing_or_failed),
    action(Button::new("settings.speech.cancel", cancel).caption_fn(cancel_caption))
        .shown(downloading),
    Row::toggle("settings.speech.enabled", |s| &mut s.speech_to_text_enabled)
        .keywords("settings.speech.keywords")
        .shown(installed),
    hotkey_row!(
        "settings.speech.hotkey",
        speech_to_text_hotkey,
        crate::notch::hotkey::SPEECH_ID
    )
    .shown(installed)
    .when(typing_on)
    .child(),
    Row::choice(
        "settings.speech.language",
        Store::Str(|s| &mut s.speech_to_text_language),
        Options::Dynamic(language_choices),
    )
    .shown(installed)
    .when(typing_on)
    .child(),
    action(Button::new("settings.speech.remove", remove_model).confirm(REMOVE_CONFIRM))
        .shown(installed)
        .when(idle),
];
