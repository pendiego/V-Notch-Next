//! The Voice typing settings page: pick and install an on-device Whisper model, turn dictation on
//! or off, and choose its shortcut, spoken language, microphone and input gain. The model files and
//! the download live in [`crate::speech`]; this page only reads its state and starts, cancels or
//! removes the install, and runs the short microphone level test.

#![allow(
    clippy::unnecessary_wraps,
    reason = "button actions and status rows share the `ActionFn` and `StatusFn` signatures"
)]

use vnotch_core::settings::model::NotchSettings;
use vnotch_core::speech::{DEFAULT_MODEL, LANGUAGES, MODELS};

use super::pages::{hotkey_hint, hotkey_row};
use super::schema::{
    ActionCx, Button, Choice, Confirm, Hint, Notice, Num, Options, Range, Row, Store, TextKind,
    Tone,
};
use crate::i18n::{tr, tr_with};
use crate::speech::{
    InstallState, cancel_install, is_listening, mic_test, model_size, model_state, remove,
    start_install_model,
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
    message: "settings.speech.removeModel.confirm",
    detail: None,
    danger: true,
};

/// Whole percent of a download, `0` while its size is unknown.
fn percent(done: u64, total: u64) -> u64 {
    (done.min(total) * 100).checked_div(total).unwrap_or(0)
}

fn state(i: usize) -> InstallState {
    model_state(MODELS[i].id)
}

fn is_missing(i: usize) -> bool {
    matches!(state(i), InstallState::Missing | InstallState::Failed(_))
}

fn is_downloading(i: usize) -> bool {
    matches!(state(i), InstallState::Downloading { .. })
}

fn is_installed(i: usize) -> bool {
    matches!(state(i), InstallState::Installed)
}

fn any_downloading() -> bool {
    (0..MODELS.len()).any(is_downloading)
}

fn installed_count() -> usize {
    (0..MODELS.len()).filter(|&i| is_installed(i)).count()
}

fn selected_installed(s: &NotchSettings) -> bool {
    matches!(model_state(&s.speech_to_text_model), InstallState::Installed)
}

fn typing_on(s: &NotchSettings) -> bool {
    s.speech_to_text_enabled
}

fn model_status(s: &NotchSettings, i: usize) -> Option<Notice> {
    let m = &MODELS[i];
    Some(match state(i) {
        InstallState::Missing => Notice::new(format_bytes(m.asset.size_bytes), Tone::Muted),
        InstallState::Downloading { done, total } => Notice::new(
            tr_with(
                "settings.speech.model.downloading",
                &[
                    percent(done, total).to_string().as_str(),
                    format_bytes(done).as_str(),
                    format_bytes(total).as_str(),
                ],
            ),
            Tone::Warning,
        )
        .progress(percent(done, total)),
        InstallState::Installed => {
            let size = format_bytes(model_size(m.id));
            if s.speech_to_text_model == m.id {
                Notice::new(tr_with("settings.speech.model.inUse", &[size.as_str()]), Tone::Success)
            } else {
                Notice::new(size, Tone::Muted)
            }
        }
        InstallState::Failed(key) => Notice::new(tr(key), Tone::Error),
    })
}

fn install_model(cx: &mut ActionCx<'_>, i: usize) -> Option<Notice> {
    let id = MODELS[i].id;
    let saved_local_only = super::live::baseline().enable_local_only_mode;
    let result = if saved_local_only {
        Err("speech.install.localOnly")
    } else {
        start_install_model(cx.draft, id)
    };
    match result {
        Ok(()) if !selected_installed(cx.draft) => {
            id.clone_into(&mut cx.draft.speech_to_text_model);
            None
        }
        Ok(()) => None,
        Err(key) => Some(Notice::new(tr(key), Tone::Error)),
    }
}

fn cancel(_: &mut ActionCx<'_>) -> Option<Notice> {
    cancel_install();
    None
}

/// Deletes model `i` only; when it was the active one, another installed model takes over.
fn remove_model(cx: &mut ActionCx<'_>, i: usize) -> Option<Notice> {
    let id = MODELS[i].id;
    if let Err(key) = remove(id) {
        return Some(Notice::new(tr(key), Tone::Error));
    }
    if cx.draft.speech_to_text_model == id
        && let Some(other) = MODELS.iter().find(|m| m.id != id && matches!(model_state(m.id), InstallState::Installed))
    {
        other.id.clone_into(&mut cx.draft.speech_to_text_model);
    }
    None
}

fn model_choices(_: &NotchSettings) -> Vec<Choice> {
    MODELS
        .iter()
        .filter(|m| matches!(model_state(m.id), InstallState::Installed))
        .map(|m| {
            let label = if m.id == DEFAULT_MODEL {
                format!("{} · {}", m.name, tr("settings.speech.model.recommended"))
            } else {
                m.name.to_owned()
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

fn mic_get(s: &NotchSettings) -> String {
    s.speech_to_text_microphone.clone()
}

/// A running test keeps listening to the old device otherwise, so it ends when the device changes.
fn mic_set(s: &mut NotchSettings, value: &str) {
    if s.speech_to_text_microphone != value {
        value.clone_into(&mut s.speech_to_text_microphone);
        mic_test::stop();
    }
}

fn test_caption(_: &NotchSettings) -> String {
    tr(if mic_test::is_running() {
        "settings.speech.test.stop"
    } else {
        "settings.speech.test"
    })
}

fn toggle_mic_test(cx: &mut ActionCx<'_>) -> Option<Notice> {
    if mic_test::is_running() {
        mic_test::stop();
        return None;
    }
    mic_test::start(&cx.draft.speech_to_text_microphone)
        .err()
        .map(|key| Notice::new(tr(key), Tone::Error))
}

/// The live input level while a test runs, with the gain applied, so the bar follows the slider.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the level is clamped to 0..=1, so the percent is 0..=100"
)]
fn test_status(s: &NotchSettings) -> Option<Notice> {
    let level = mic_test::level(s.speech_to_text_input_gain)?;
    Some(
        Notice::new(tr("settings.speech.test.level"), Tone::Muted)
            .progress((level * 100.0).round() as u64),
    )
}

/// Per model: one row (name, status line, progress bar while downloading) whose single button fits its state.
macro_rules! model_rows {
    ($($i:literal)*) => {
        &[
            Row::section("settings.speech.title"),
            Row::note("settings.speech.intro"),
            Row::toggle("settings.speech.enabled", |s| &mut s.speech_to_text_enabled)
                .keywords("settings.speech.keywords")
                .shown(selected_installed),
            hotkey_row!(
                "settings.speech.hotkey",
                speech_to_text_hotkey,
                crate::notch::hotkey::SPEECH_ID
            )
            .shown(selected_installed)
            .when(typing_on)
            .child(),
            hotkey_row!(
                "settings.speech.ptt",
                speech_to_text_ptt_hotkey,
                crate::notch::hotkey::SPEECH_PTT_ID
            )
            .shown(selected_installed)
            .when(typing_on)
            .child(),
            Row::choice(
                "settings.speech.language",
                Store::Str(|s| &mut s.speech_to_text_language),
                Options::Dynamic(language_choices),
            )
            .shown(selected_installed)
            .when(typing_on)
            .child(),
            Row::choice(
                "settings.speech.mic",
                Store::Custom(mic_get, mic_set),
                Options::Dynamic(super::devices::mic_choices),
            )
            .shown(selected_installed)
            .when(typing_on)
            .child(),
            Row::slider(
                "settings.speech.gain",
                Num::Float(|s| &mut s.speech_to_text_input_gain),
                Range::new(50.0, 400.0, 10.0, "%").scaled(100.0),
            )
            .shown(selected_installed)
            .when(typing_on)
            .child(),
            Row::button(
                "settings.speech.test",
                Button::new("settings.speech.test", toggle_mic_test)
                    .caption_fn(test_caption)
                    .status(test_status),
            )
            .shown(selected_installed)
            .when(|s| typing_on(s) && !is_listening())
            .why_off("settings.speech.why.listening")
            .child(),
            Row::section("settings.speech.models"),
            Row::choice(
                "settings.speech.model",
                Store::Str(|s| &mut s.speech_to_text_model),
                Options::Dynamic(model_choices),
            )
            .shown(|_| installed_count() > 1),
            $(
                Row::button(MODELS[$i].name, Button {
                    primary: true,
                    ..Button::new("settings.speech.install", |cx| install_model(cx, $i))
                        .status(|s| model_status(s, $i))
                        .confirm(INSTALL_CONFIRM)
                })
                .hint(Hint::None)
                .shown(|_| is_missing($i))
                .when(|_| !any_downloading())
                .why_off("settings.speech.why.downloading"),
                Row::button(MODELS[$i].name, Button::new("settings.speech.cancel", cancel)
                    .status(|s| model_status(s, $i)))
                .hint(Hint::None)
                .shown(|_| is_downloading($i)),
                Row::button(MODELS[$i].name, Button::new("settings.speech.remove", |cx| remove_model(cx, $i))
                    .status(|s| model_status(s, $i))
                    .confirm(REMOVE_CONFIRM))
                .hint(Hint::None)
                .shown(|_| is_installed($i))
                .when(|_| !is_listening() && !any_downloading())
                .why_off("settings.speech.why.listening"),
            )*
        ]
    };
}

const _: () = assert!(MODELS.len() == 5, "add an index to `model_rows!` for each model");

pub const ROWS: &[Row] = model_rows!(0 1 2 3 4);
