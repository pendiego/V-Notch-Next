//! The Voice typing settings page: download a Whisper model or pick your own model file, turn dictation on
//! or off, and choose its shortcuts, spoken language, microphone, input gain and where the finished text goes.
//! The model files and the download live in [`crate::speech`]; this page only reads its state and starts,
//! cancels or removes the install, and runs the short microphone level test.

#![allow(
    clippy::missing_docs_in_private_items,
    reason = "row helpers are named after the settings they bind"
)]

use std::path::Path;

use vnotch_core::pill_status::format_bytes;
use vnotch_core::settings::model::NotchSettings;
use vnotch_core::speech::{CUSTOM_MODEL_ID, DEFAULT_MODEL, LANGUAGES, MODELS};

use super::pages::{hotkey_hint, hotkey_row};
use super::schema::{
    ActionCx, Button, Choice, Confirm, Hint, Notice, Num, Options, Range, Row, Store, TextKind,
    Tone,
};
use crate::i18n::{tr, tr_with};
use crate::speech::{
    InstallState, cancel_install, custom_engine_bytes, custom_engine_state, custom_model_ok,
    install_state, is_listening, mic_test, model_size, model_state, remove, start_install_engine,
    start_install_model,
};

const INSTALL_CONFIRM: Confirm = Confirm {
    title: "settings.speech.install.title",
    message: "settings.speech.install.confirm",
    detail: Some("https://github.com/ggml-org/whisper.cpp"),
    danger: false,
};

const REMOVE_CONFIRM: Confirm = Confirm {
    title: "settings.speech.remove.title",
    message: "settings.speech.removeModel.confirm",
    detail: Some("https://github.com/ggml-org/whisper.cpp"),
    danger: true,
};

/// One-line explanation of each catalog model, in [`MODELS`] order.
const MODEL_HINTS: [&str; 5] = [
    "settings.speech.model.tiny.hint",
    "settings.speech.model.base.hint",
    "settings.speech.model.small.hint",
    "settings.speech.model.medium.hint",
    "settings.speech.model.large-v3-turbo.hint",
];

/// Choices of where a finished transcript goes: `(stored value, label key)`.
const OUTPUT_OPTIONS: &[(&str, &str)] = &[
    ("type", "settings.speech.output.type"),
    ("copy", "settings.speech.output.copy"),
    ("both", "settings.speech.output.both"),
];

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

fn custom_ready(s: &NotchSettings) -> bool {
    !s.speech_to_text_custom_model.trim().is_empty()
        && custom_model_ok(&s.speech_to_text_custom_model)
        && custom_engine_state() == InstallState::Installed
}

fn installed_count(s: &NotchSettings) -> usize {
    let catalog = (0..MODELS.len()).filter(|&i| is_installed(i)).count();
    catalog + usize::from(custom_ready(s))
}

fn selected_installed(s: &NotchSettings) -> bool {
    install_state(s) == InstallState::Installed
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
    let keep_engine = !cx.draft.speech_to_text_custom_model.trim().is_empty();
    if let Err(key) = remove(id, keep_engine) {
        return Some(Notice::new(tr(key), Tone::Error));
    }
    if cx.draft.speech_to_text_model == id {
        if let Some(other) = MODELS
            .iter()
            .find(|m| m.id != id && matches!(model_state(m.id), InstallState::Installed))
        {
            other.id.clone_into(&mut cx.draft.speech_to_text_model);
        } else if custom_ready(cx.draft) {
            CUSTOM_MODEL_ID.clone_into(&mut cx.draft.speech_to_text_model);
        }
    }
    None
}

fn custom_file_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_owned())
}

fn model_choices(s: &NotchSettings) -> Vec<Choice> {
    let mut choices: Vec<Choice> = MODELS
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
        .collect();
    if custom_ready(s) {
        let name = custom_file_name(&s.speech_to_text_custom_model);
        choices.push(Choice::new(
            CUSTOM_MODEL_ID,
            tr_with("settings.speech.custom.choice", &[name.as_str()]),
        ));
    }
    choices
}

fn choose_custom(cx: &mut ActionCx<'_>) -> Option<Notice> {
    match super::pick_gguf_path(
        cx.hwnd,
        &tr("settings.speech.custom.title"),
        &tr("settings.speech.custom.filter"),
        "*.bin",
    ) {
        Ok(None) => None,
        Err(e) => Some(Notice::new(e, Tone::Error)),
        Ok(Some(path)) => {
            let path = path.to_string_lossy().into_owned();
            if !custom_model_ok(&path) {
                return Some(Notice::new(tr("settings.speech.custom.invalid"), Tone::Error));
            }
            let engine_ready = custom_engine_state() == InstallState::Installed;
            cx.draft.speech_to_text_custom_model = path;
            if engine_ready {
                CUSTOM_MODEL_ID.clone_into(&mut cx.draft.speech_to_text_model);
            }
            None
        }
    }
}

fn custom_caption(s: &NotchSettings) -> String {
    tr(if s.speech_to_text_custom_model.trim().is_empty() {
        "settings.speech.custom.choose"
    } else {
        "settings.speech.custom.change"
    })
}

fn custom_status(s: &NotchSettings) -> Option<Notice> {
    let path = s.speech_to_text_custom_model.as_str();
    if path.trim().is_empty() {
        return Some(Notice::new(tr("settings.speech.custom.none"), Tone::Muted));
    }
    if !custom_model_ok(path) {
        return Some(Notice::new(
            tr_with("settings.speech.custom.missing", &[path]),
            Tone::Error,
        ));
    }
    let size = format_bytes(std::fs::metadata(path).map_or(0, |meta| meta.len()));
    let shown = format!("{} · {size}", custom_file_name(path));
    if s.speech_to_text_model == CUSTOM_MODEL_ID {
        Some(Notice::new(
            tr_with("settings.speech.model.inUse", &[shown.as_str()]),
            Tone::Success,
        ))
    } else {
        Some(Notice::new(shown, Tone::Muted))
    }
}

fn needs_engine(s: &NotchSettings) -> bool {
    !s.speech_to_text_custom_model.trim().is_empty()
        && custom_model_ok(&s.speech_to_text_custom_model)
        && matches!(
            custom_engine_state(),
            InstallState::Missing | InstallState::Failed(_)
        )
}

fn engine_downloading(_: &NotchSettings) -> bool {
    matches!(custom_engine_state(), InstallState::Downloading { .. })
}

fn engine_status(_: &NotchSettings) -> Option<Notice> {
    Some(match custom_engine_state() {
        InstallState::Missing => Notice::new(
            tr_with(
                "settings.speech.custom.needsEngine",
                &[format_bytes(custom_engine_bytes()).as_str()],
            ),
            Tone::Muted,
        ),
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
        InstallState::Failed(key) => Notice::new(tr(key), Tone::Error),
        InstallState::Installed => return None,
    })
}

fn install_engine(cx: &mut ActionCx<'_>) -> Option<Notice> {
    let saved_local_only = super::live::baseline().enable_local_only_mode;
    let result = if saved_local_only {
        Err("speech.install.localOnly")
    } else {
        start_install_engine(cx.draft)
    };
    result.err().map(|key| Notice::new(tr(key), Tone::Error))
}

fn forget_custom(cx: &mut ActionCx<'_>) -> Option<Notice> {
    cx.draft.speech_to_text_custom_model.clear();
    if cx.draft.speech_to_text_model == CUSTOM_MODEL_ID {
        let next = MODELS
            .iter()
            .find(|m| matches!(model_state(m.id), InstallState::Installed))
            .map_or(DEFAULT_MODEL, |m| m.id);
        next.clone_into(&mut cx.draft.speech_to_text_model);
    }
    None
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
        mic_test::stop();
    }
    value.clone_into(&mut s.speech_to_text_microphone);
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
            Row::note("settings.speech.start").shown(|s| !selected_installed(s)),
            Row::toggle("settings.speech.enabled", |s| &mut s.speech_to_text_enabled)
                .keywords("settings.speech.keywords")
                .shown(selected_installed),
            Row::section("settings.speech.models"),
            Row::note("settings.speech.models.intro"),
            Row::choice(
                "settings.speech.model",
                Store::Str(|s| &mut s.speech_to_text_model),
                Options::Dynamic(model_choices),
            )
            .hint(Hint::Key("settings.speech.model.hint"))
            .shown(|s| installed_count(s) > 1),
            $(
                Row::button(MODELS[$i].name, Button {
                    primary: true,
                    ..Button::new("settings.speech.install", |cx| install_model(cx, $i))
                        .status(|s| model_status(s, $i))
                        .confirm(INSTALL_CONFIRM)
                })
                .hint(Hint::Key(MODEL_HINTS[$i]))
                .badge_if("settings.speech.model.recommended", |_| MODELS[$i].id == DEFAULT_MODEL)
                .shown(|_| is_missing($i))
                .when(|_| !any_downloading())
                .why_off("settings.speech.why.downloading"),
                Row::button(MODELS[$i].name, Button::new("settings.speech.cancel", cancel)
                    .status(|s| model_status(s, $i)))
                .hint(Hint::Key(MODEL_HINTS[$i]))
                .shown(|_| is_downloading($i)),
                Row::button(MODELS[$i].name, Button::new("settings.speech.remove", |cx| remove_model(cx, $i))
                    .status(|s| model_status(s, $i))
                    .confirm(REMOVE_CONFIRM))
                .hint(Hint::Key(MODEL_HINTS[$i]))
                .shown(|_| is_installed($i))
                .when(|_| !is_listening() && !any_downloading())
                .why_off("settings.speech.why.listening"),
            )*
            Row::button("settings.speech.custom", Button::new("settings.speech.custom.choose", choose_custom)
                .caption_fn(custom_caption)
                .status(custom_status))
            .hint(Hint::Key("settings.speech.custom.hint"))
            .when(|_| !any_downloading() && !is_listening())
            .why_off("settings.speech.why.listening"),
            Row::button("", Button {
                primary: true,
                ..Button::new("settings.speech.custom.engine", install_engine)
                    .status(engine_status)
                    .confirm(INSTALL_CONFIRM)
            })
            .hint(Hint::None)
            .shown(needs_engine)
            .when(|_| !any_downloading())
            .why_off("settings.speech.why.downloading")
            .child(),
            Row::button("", Button::new("settings.speech.cancel", cancel).status(engine_status))
                .hint(Hint::None)
                .shown(engine_downloading)
                .child(),
            Row::button("", Button::new("settings.speech.custom.forget", forget_custom))
                .hint(Hint::None)
                .shown(|s| !s.speech_to_text_custom_model.trim().is_empty())
                .when(|_| !is_listening() && !any_downloading())
                .why_off("settings.speech.why.listening")
                .child(),
            Row::section("settings.speech.shortcuts").shown(selected_installed),
            hotkey_row!(
                "settings.speech.hotkey",
                speech_to_text_hotkey,
                crate::notch::hotkey::SPEECH_ID
            )
            .shown(selected_installed)
            .when(typing_on),
            hotkey_row!(
                "settings.speech.ptt",
                speech_to_text_ptt_hotkey,
                crate::notch::hotkey::SPEECH_PTT_ID
            )
            .shown(selected_installed)
            .when(typing_on),
            Row::section("settings.speech.input").shown(selected_installed),
            Row::choice(
                "settings.speech.language",
                Store::Str(|s| &mut s.speech_to_text_language),
                Options::Dynamic(language_choices),
            )
            .hint(Hint::Key("settings.speech.language.hint"))
            .shown(selected_installed)
            .when(typing_on),
            Row::choice(
                "settings.speech.mic",
                Store::Custom(mic_get, mic_set),
                Options::Dynamic(super::devices::mic_choices),
            )
            .shown(selected_installed)
            .when(typing_on),
            Row::slider(
                "settings.speech.gain",
                Num::Float(|s| &mut s.speech_to_text_input_gain),
                Range::new(50.0, 400.0, 10.0, "%").scaled(100.0),
            )
            .shown(selected_installed)
            .when(typing_on),
            Row::button(
                "settings.speech.test",
                Button::new("settings.speech.test", toggle_mic_test)
                    .caption_fn(test_caption)
                    .status(test_status),
            )
            .shown(selected_installed)
            .when(|s| typing_on(s) && !is_listening())
            .why_off("settings.speech.why.listening"),
            Row::section("settings.speech.after").shown(selected_installed),
            Row::choice(
                "settings.speech.output",
                Store::Str(|s| &mut s.speech_to_text_output),
                Options::Fixed(OUTPUT_OPTIONS),
            )
            .shown(selected_installed)
            .when(typing_on),
        ]
    };
}

const _: () = assert!(MODELS.len() == 5, "add an index to `model_rows!` for each model");
const _: () = assert!(MODEL_HINTS.len() == MODELS.len(), "one hint per model");

pub const ROWS: &[Row] = model_rows!(0 1 2 3 4);
