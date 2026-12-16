//! The Voice typing settings page: pick and install an on-device Whisper model, turn dictation on
//! or off, and choose its shortcut and spoken language. The model files and the download live in
//! [`crate::speech`]; this page only reads its state and starts, cancels or removes the install.

#![allow(
    clippy::unnecessary_wraps,
    reason = "button actions and status rows share the `ActionFn` and `StatusFn` signatures"
)]

use vnotch_core::settings::model::NotchSettings;
use vnotch_core::speech::{DEFAULT_MODEL, LANGUAGES, MODELS};

use super::pages::{hotkey_hint, hotkey_row};
use super::schema::{
    ActionCx, Button, Choice, Confirm, Hint, Notice, Options, Row, Store, TextKind, Tone,
};
use crate::i18n::{tr, tr_with};
use crate::speech::{
    InstallState, cancel_install, is_listening, model_size, model_state, remove, start_install_model,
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

fn any_installed() -> bool {
    installed_count() > 0
}

fn selected_installed(s: &NotchSettings) -> bool {
    matches!(model_state(&s.speech_to_text_model), InstallState::Installed)
}

fn typing_on(s: &NotchSettings) -> bool {
    s.speech_to_text_enabled
}

/// One model's status line: size and state; a progress bar while it downloads.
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
        // Nothing usable is selected yet: the model being fetched becomes the active one.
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

/// The active-model choices: the installed models only.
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

/// Per model: one row (name, status line, progress bar while downloading) whose single button fits its state.
macro_rules! model_rows {
    ($($i:literal)*) => {
        &[
            Row::section("settings.speech.title").open(),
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
            Row::section("settings.speech.models").open_if(|_| !any_installed()),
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

/// The Voice typing page rows.
pub const ROWS: &[Row] = model_rows!(0 1 2 3 4);
