//! The Voice typing settings page: pick and install an on-device Whisper model, turn dictation on
//! or off, and choose its shortcut and spoken language. The model files and the download live in
//! [`crate::speech`]; this page only reads its state and starts, cancels or removes the install.

#![allow(
    clippy::unnecessary_wraps,
    reason = "button actions and status rows share the `ActionFn` and `StatusFn` signatures"
)]

use vnotch_core::settings::model::NotchSettings;
use vnotch_core::speech::{DEFAULT_MODEL, LANGUAGES, MODELS, download_bytes, model};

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

fn missing_or_failed(s: &NotchSettings) -> bool {
    matches!(
        install_state(s),
        InstallState::Missing | InstallState::Failed(_)
    )
}

fn downloading(s: &NotchSettings) -> bool {
    matches!(install_state(s), InstallState::Downloading { .. })
}

fn installed(s: &NotchSettings) -> bool {
    matches!(install_state(s), InstallState::Installed)
}

fn typing_on(s: &NotchSettings) -> bool {
    s.speech_to_text_enabled
}

fn idle(_: &NotchSettings) -> bool {
    !is_listening()
}

fn not_downloading(s: &NotchSettings) -> bool {
    !downloading(s)
}

fn status_line(s: &NotchSettings) -> Option<Notice> {
    Some(match install_state(s) {
        InstallState::Missing => Notice::new(
            tr_with(
                "settings.speech.status.missing",
                &[format_bytes(download_bytes(model(&s.speech_to_text_model))).as_str()],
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

fn cancel_caption(s: &NotchSettings) -> String {
    let done = match install_state(s) {
        InstallState::Downloading { done, total } => percent(done, total),
        _ => 0,
    };
    tr_with("settings.speech.cancel", &[done.to_string().as_str()])
}

fn remove_model(cx: &mut ActionCx<'_>) -> Option<Notice> {
    remove(cx.draft)
        .err()
        .map(|key| Notice::new(tr(key), Tone::Error))
}

fn model_choices(_: &NotchSettings) -> Vec<Choice> {
    MODELS
        .iter()
        .map(|m| {
            let size = format_bytes(m.asset.size_bytes);
            let label = if m.id == DEFAULT_MODEL {
                format!(
                    "{} · {size} · {}",
                    m.name,
                    tr("settings.speech.model.recommended")
                )
            } else {
                format!("{} · {size}", m.name)
            };
            Choice::new(m.id, label)
        })
        .collect()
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
    Row::choice(
        "settings.speech.model",
        Store::Str(|s| &mut s.speech_to_text_model),
        Options::Dynamic(model_choices),
    )
    .when(not_downloading),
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
