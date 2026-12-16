//! The Live translation settings page: C# `PanelTranslation` (`SettingsWindow.xaml`) with
//! `SettingsWindow.Translation.cs`, `.TranslationModels.cs` and `.TranslationAdvanced.cs`.
//!
//! Rows follow the panel: the clipboard button, languages and formatting, the offline model with its
//! status and its download, import and removal buttons, and the advanced engine tuning. Those model
//! actions run in the translation window, which owns the engine and shows their progress: this page
//! asks it through `request_model`. The page lists the catalog and imported models (marking the one
//! that suits this PC) and reads whether the selected model's files are in place.

#![allow(
    clippy::unnecessary_wraps,
    reason = "button actions and status rows share the `ActionFn` and `StatusFn` signatures"
)]

use std::cmp::Reverse;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use vnotch_core::settings::model::NotchSettings;
use vnotch_core::translation::{
    BUILTIN_GGUF_CATALOG, BuiltinModelProfile, PromptKind, SUPPORTED_LANGUAGE_CODES, english_name,
};
#[cfg(windows)]
use vnotch_rust::sys::m11::runtime_dl::{CustomModelEntry, list_custom_models};

/// An imported model as the Windows scan lists it; the Linux build imports none yet.
#[cfg(not(windows))]
#[derive(Clone)]
#[allow(dead_code, reason = "no model import on this platform yet")]
struct CustomModelEntry {
    id: String,
    name: String,
    size_bytes: u64,
    prompt_kind: PromptKind,
}

/// The Linux build scans no imported models yet.
#[cfg(not(windows))]
fn list_custom_models(_models_root: &std::path::Path) -> Vec<CustomModelEntry> {
    Vec::new()
}

use super::actions::open_url;
use super::schema::{
    ActionCx, Button, Choice, Hint, Notice, Num, Options, Range, Row, Store, Tone,
};
use crate::hub::{self, Window};
use crate::i18n::tr;
use crate::translation::{ModelRequest, download_active, request_model};
use crate::translation::{bridge::Dirs, hardware, math::format_bytes, model_status};

/// Settings id of the bundled SMaLL-100 model (C# `TranslationModelProfile.Small100`).
const LITE_ID: &str = "small100-int8-v1";
/// How long an on-disk check of the selected model is reused.
const INSTALL_TTL: Duration = Duration::from_secs(1);
/// Memory a custom model is listed under (the C# profile default).
const CUSTOM_MINIMUM_RAM_GIB: i32 = 8;
/// Processors the fast preset assumes when the count is unknown.
const FALLBACK_PROCESSORS: usize = 4;

/// Last on-disk check: when, for which settings model id, and the result.
static INSTALLED: Mutex<Option<(Instant, String, bool)>> = Mutex::new(None);
/// Last scan of the imported models: when, and what it found.
static CUSTOM: Mutex<Option<(Instant, Vec<CustomModelEntry>)>> = Mutex::new(None);

const fn tuning(min: f64, max: f64) -> Range {
    Range::new(min, max, 1.0, "")
}

const fn action(button: Button) -> Row {
    Row::button("", button).hint(Hint::None)
}

/// The built-in catalog profile of settings model `id`, `None` for the bundled lite model.
fn profile(id: &str) -> Option<&'static BuiltinModelProfile> {
    BUILTIN_GGUF_CATALOG.iter().find(|p| p.id == id)
}

fn selected(s: &NotchSettings) -> &str {
    if s.translation_model_id.is_empty() {
        LITE_ID
    } else {
        &s.translation_model_id
    }
}

fn source_choices(_: &NotchSettings) -> Vec<Choice> {
    let mut out = vec![Choice::new("auto", tr("translation.autoDetect"))];
    out.extend(target_choices(&NotchSettings::default()));
    out
}

fn target_choices(_: &NotchSettings) -> Vec<Choice> {
    SUPPORTED_LANGUAGE_CODES
        .iter()
        .map(|code| Choice::new(*code, english_name(code)))
        .collect()
}

/// The imported models, rescanned at most once per [`INSTALL_TTL`].
fn custom_models() -> Vec<CustomModelEntry> {
    let mut cache = CUSTOM.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((at, found)) = cache.as_ref()
        && at.elapsed() < INSTALL_TTL
    {
        return found.clone();
    }
    let found =
        Dirs::resolve().map_or_else(|_| Vec::new(), |dirs| list_custom_models(&dirs.models_root));
    *cache = Some((Instant::now(), found.clone()));
    found
}

/// The model the settings select.
enum Selected {
    /// The bundled SMaLL-100 model.
    Lite,
    /// A catalog GGUF model.
    Builtin(&'static BuiltinModelProfile),
    /// A model the user imported.
    Custom(CustomModelEntry),
    /// An id that is neither the bundled model, a catalog model nor an imported one (its files are gone).
    Missing,
}

fn selection(s: &NotchSettings) -> Selected {
    let id = selected(s);
    if id == LITE_ID {
        return Selected::Lite;
    }
    if let Some(p) = profile(id) {
        return Selected::Builtin(p);
    }
    custom_models()
        .into_iter()
        .find(|m| m.id == id)
        .map_or(Selected::Missing, Selected::Custom)
}

/// One model of the list with what orders it: specialists before general models, then by memory.
struct Entry {
    specialist: bool,
    ram_gib: i32,
    choice: Choice,
}

fn entries() -> Vec<Entry> {
    let rating = |n: i32| tr("translation.ratingCompact").replace("{0}", &n.to_string());
    let lite = Entry {
        specialist: true,
        ram_gib: 4,
        choice: Choice::new(
            LITE_ID,
            format!(
                "SMaLL-100 INT8 · {} · {}",
                rating(2),
                tr("translation.tier.light")
            ),
        ),
    };
    let builtin = BUILTIN_GGUF_CATALOG.iter().map(|p| Entry {
        specialist: p.prompt_kind != PromptKind::General,
        ram_gib: p.minimum_ram_gib,
        choice: Choice::new(
            p.id,
            format!(
                "{} · {} · {}",
                p.display_name,
                rating(p.translation_rating),
                tr(&format!("translation.tier.{}", p.tier))
            ),
        ),
    });
    let custom = custom_models().into_iter().map(|m| Entry {
        specialist: m.prompt_kind != PromptKind::General,
        ram_gib: CUSTOM_MINIMUM_RAM_GIB,
        choice: Choice::new(
            m.id,
            format!("{} · {}", m.name, tr("translation.customUnrated")),
        ),
    });
    std::iter::once(lite).chain(builtin).chain(custom).collect()
}

/// C# `PopulateTranslationModelChoices`: every model, the one suited to this PC marked.
fn model_choices(s: &NotchSettings) -> Vec<Choice> {
    let recommended = hardware::current().recommended();
    let mut all = entries();
    all.sort_by_key(|e| (Reverse(e.specialist), e.ram_gib));
    let mut choices: Vec<Choice> = all
        .into_iter()
        .map(|mut e| {
            if recommended == Some(e.choice.value.as_str()) {
                e.choice.label = format!("{} · {}", e.choice.label, tr("translation.recommended"));
            }
            e.choice
        })
        .collect();
    // A stored model that is no longer listed stays visible instead of showing the first model.
    if matches!(selection(s), Selected::Missing) {
        let id = selected(s);
        choices.push(Choice::new(id, id));
    }
    choices
}

fn model_rating(s: &NotchSettings) -> Option<Notice> {
    let text = match selection(s) {
        Selected::Custom(_) => tr("translation.customUnrated"),
        Selected::Builtin(p) => {
            tr("translation.rating").replace("{0}", &p.translation_rating.to_string())
        }
        Selected::Lite => tr("translation.rating").replace("{0}", "2"),
        Selected::Missing => return None,
    };
    Some(Notice::new(text, Tone::Success))
}

fn model_details(s: &NotchSettings) -> Option<Notice> {
    let text = match selection(s) {
        Selected::Custom(m) => format!("{} · {}", m.name, format_bytes(m.size_bytes)),
        Selected::Builtin(p) => details(p.display_name, total_bytes(p), p.license),
        Selected::Lite => details("SMaLL-100 INT8", 0, "MIT"),
        Selected::Missing => return None,
    };
    Some(Notice::new(text, Tone::Muted))
}

fn total_bytes(p: &BuiltinModelProfile) -> u64 {
    p.assets.iter().map(|a| a.size_bytes).sum()
}

fn details(name: &str, bytes: u64, license: &str) -> String {
    tr("translation.modelDetails")
        .replace("{0}", name)
        .replace("{1:0.00}", &format!("{:.2}", bytes as f64 / 1e9))
        .replace("{2}", license)
}

/// `value` in GiB with at most one decimal, as the C# `{0:0.#}` format.
fn gib(value: f64) -> String {
    let text = format!("{value:.1}");
    text.strip_suffix(".0").unwrap_or(&text).to_owned()
}

/// C# `TranslationHardwareHint`: the PC's memory and processors.
fn hardware_line(_: &NotchSettings) -> Option<Notice> {
    let hw = hardware::current();
    let text = if hw.ram_gib > 0.0 {
        tr("translation.hardware")
            .replace("{0:0.#}", &gib(hw.ram_gib))
            .replace("{1:0.#}", &gib(hw.vram_gib))
            .replace("{2}", &hw.logical_processors.to_string())
    } else {
        tr("translation.hardwareUnknown")
    };
    Some(Notice::new(text, Tone::Muted))
}

fn model_requirements(s: &NotchSettings) -> String {
    match selection(s) {
        Selected::Builtin(p) => {
            let fit = if hardware::current().fits(p.minimum_ram_gib) {
                tr("translation.modelEstimate")
            } else {
                tr("translation.modelLowMemory")
            };
            let base = tr("translation.modelRequirements")
                .replace("{0}", &p.minimum_ram_gib.to_string())
                .replace("{1}", &p.gpu_gib.to_string());
            let mut text = format!("{base} {fit}");
            if p.prompt_kind == PromptKind::TranslateGemma {
                text = format!("{text} {}", tr("translation.modelSourceHint"));
            }
            text
        }
        Selected::Lite => tr("translation.liteHint"),
        Selected::Custom(_) | Selected::Missing => String::new(),
    }
}

/// Whether the selected model's files are in place, checked at most once per [`INSTALL_TTL`].
fn installed(id: &str) -> bool {
    let mut cache = INSTALLED.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((at, cached, value)) = cache.as_ref()
        && cached == id
        && at.elapsed() < INSTALL_TTL
    {
        return *value;
    }
    let value = Dirs::resolve()
        .is_ok_and(|dirs| model_status::Model::from_settings(id).is_installed(&dirs.models_root));
    *cache = Some((Instant::now(), id.to_owned(), value));
    value
}

fn model_status_line(s: &NotchSettings) -> Option<Notice> {
    Some(if installed(selected(s)) {
        Notice::new(tr("translation.modelReady"), Tone::Success)
    } else {
        Notice::new(tr("translation.modelMissing"), Tone::Warning)
    })
}

fn open_translation_window(_: &mut ActionCx<'_>) -> Option<Notice> {
    hub::request(Window::Translation, None);
    None
}

fn open_model_source(cx: &mut ActionCx<'_>) -> Option<Notice> {
    let repo = profile(selected(cx.draft)).map(|p| p.repo_id)?;
    open_url(&format!("https://huggingface.co/{repo}"));
    None
}

fn has_source(s: &NotchSettings) -> bool {
    profile(selected(s)).is_some()
}

/// Whether a model action can run: no download is running (C# `IsEnabled`).
fn model_actions_open(_: &NotchSettings) -> bool {
    !download_active()
}

/// Whether the selected catalog model's download button shows (C# `TranslationDownloadButton`).
fn download_shown(s: &NotchSettings) -> bool {
    profile(selected(s)).is_some() && !installed(selected(s))
}

/// Whether the selected catalog model can be copied in from a folder (C# `TranslationImportButton`).
fn import_enabled(s: &NotchSettings) -> bool {
    model_actions_open(s) && profile(selected(s)).is_some()
}

/// Whether the selected model can be removed: an installed catalog model, or a custom one.
fn remove_enabled(s: &NotchSettings) -> bool {
    model_actions_open(s)
        && match selection(s) {
            Selected::Custom(_) => true,
            Selected::Builtin(_) => installed(selected(s)),
            Selected::Lite | Selected::Missing => false,
        }
}

/// Caption of the download button: Cancel while a download runs (C# `TranslationDownloadButton`).
fn download_caption(_: &NotchSettings) -> String {
    tr(if download_active() {
        "translation.cancel"
    } else {
        "translation.download"
    })
}

const fn kind_value(kind: PromptKind) -> &'static str {
    match kind {
        PromptKind::General => "general",
        PromptKind::TranslateGemma => "translategemma",
        PromptKind::Hunyuan => "hunyuan",
    }
}

/// The prompt formats of the custom import, in the order of the C# combo box.
fn prompt_choices(_: &NotchSettings) -> Vec<Choice> {
    vec![
        Choice::new(
            kind_value(PromptKind::General),
            tr("translation.category.general"),
        ),
        Choice::new(kind_value(PromptKind::TranslateGemma), "TranslateGemma"),
        Choice::new(kind_value(PromptKind::Hunyuan), "Hunyuan"),
    ]
}

/// The prompt format the next custom import is made with (C# `TranslationCustomPrompt`). It is a choice
/// of the next import, not a saved setting, so it lives here rather than in the settings.
static CUSTOM_KIND: Mutex<PromptKind> = Mutex::new(PromptKind::General);

fn custom_kind() -> PromptKind {
    *CUSTOM_KIND.lock().unwrap_or_else(PoisonError::into_inner)
}

fn custom_kind_value(_: &NotchSettings) -> String {
    kind_value(custom_kind()).to_owned()
}

fn set_custom_kind(_: &mut NotchSettings, value: &str) {
    let kind = match value {
        "translategemma" => PromptKind::TranslateGemma,
        "hunyuan" => PromptKind::Hunyuan,
        _ => PromptKind::General,
    };
    *CUSTOM_KIND.lock().unwrap_or_else(PoisonError::into_inner) = kind;
}

/// C# `TranslationDownload_Click`: the translation window downloads the model on its engine.
fn request_download(_: &mut ActionCx<'_>) -> Option<Notice> {
    request_model(ModelRequest::Download);
    None
}

/// C# `TranslationImport_Click`: the translation window copies the model in from a folder.
fn request_folder_import(_: &mut ActionCx<'_>) -> Option<Notice> {
    request_model(ModelRequest::ImportFolder);
    None
}

/// C# `TranslationCustomImport_Click`: the translation window imports the GGUF file with the chosen prompt.
fn request_custom_import(_: &mut ActionCx<'_>) -> Option<Notice> {
    request_model(ModelRequest::ImportGguf(custom_kind()));
    None
}

/// C# `TranslationRemove_Click`: the translation window removes the selected model's files.
fn request_remove(_: &mut ActionCx<'_>) -> Option<Notice> {
    request_model(ModelRequest::Remove);
    None
}

/// C# `ApplyFastTranslationPreset`: keep the model resident with a small context and batch.
fn fast_preset(cx: &mut ActionCx<'_>) -> Option<Notice> {
    let processors = std::thread::available_parallelism().map_or(FALLBACK_PROCESSORS, usize::from);
    let threads = i32::try_from(processors / 2).unwrap_or(1).clamp(1, 4);
    let s = &mut *cx.draft;
    s.translation_model_idle_minutes = 0;
    s.translation_context_size = 2048;
    s.translation_batch_size = 256;
    s.translation_threads = threads;
    s.translation_batch_threads = threads;
    s.translation_cache_entries = s.translation_cache_entries.max(128);
    s.translation_cache_minutes = s.translation_cache_minutes.max(30);
    None
}

/// C# `TranslationAdvancedReset_Click`: the engine tuning fields back to their defaults.
fn reset_advanced(cx: &mut ActionCx<'_>) -> Option<Notice> {
    let d = NotchSettings::default();
    let s = &mut *cx.draft;
    s.translation_model_idle_minutes = d.translation_model_idle_minutes;
    s.translation_cache_minutes = d.translation_cache_minutes;
    s.translation_cache_entries = d.translation_cache_entries;
    s.translation_gpu_layers = d.translation_gpu_layers;
    s.translation_threads = d.translation_threads;
    s.translation_batch_threads = d.translation_batch_threads;
    s.translation_context_size = d.translation_context_size;
    s.translation_batch_size = d.translation_batch_size;
    s.translation_output_tokens = d.translation_output_tokens;
    s.translation_temperature_percent = d.translation_temperature_percent;
    s.translation_top_p_percent = d.translation_top_p_percent;
    s.translation_top_k = d.translation_top_k;
    s.translation_timeout_seconds = d.translation_timeout_seconds;
    None
}

/// The Live translation page rows, in C# `PanelTranslation` order.
pub const ROWS: &[Row] = &[
    Row::section("translation.title"),
    action(Button::new(
        "translation.fromClipboard",
        open_translation_window,
    )),
    Row::choice(
        "translation.source",
        Store::Str(|s| &mut s.translation_source_language),
        Options::Dynamic(source_choices),
    ),
    Row::choice(
        "translation.target",
        Store::Str(|s| &mut s.translation_target_language),
        Options::Dynamic(target_choices),
    ),
    Row::toggle("translation.formatText", |s| &mut s.format_translation_text)
        .hint(Hint::Key("translation.formatTextHint")),
    Row::toggle("translation.humanizer", |s| {
        &mut s.enable_translation_humanizer
    })
    .hint(Hint::Key("translation.humanizerHint")),
    Row::choice(
        "translation.modelTitle",
        Store::Str(|s| &mut s.translation_model_id),
        Options::Dynamic(model_choices),
    )
    .hint(Hint::Dynamic(model_requirements)),
    Row::status("", model_rating),
    Row::status("", hardware_line),
    Row::status("", model_details),
    Row::status("", model_status_line),
    Row::note("translation.qualityHint"),
    action(Button::new("translation.download", request_download).caption_fn(download_caption))
        .shown(download_shown),
    action(Button::new("translation.import", request_folder_import))
        .when(import_enabled)
        .why_off("translation.why.noProfile"),
    action(Button::new("translation.modelSource", open_model_source))
        .when(has_source)
        .why_off("translation.why.noSource"),
    action(Button::new("translation.remove", request_remove))
        .when(remove_enabled)
        .why_off("translation.why.nothingToRemove"),
    Row::note("translation.downloadPrivacy").shown(has_source),
    Row::choice(
        "translation.customPrompt",
        Store::Custom(custom_kind_value, set_custom_kind),
        Options::Dynamic(prompt_choices),
    )
    .when(model_actions_open)
    .why_off("translation.why.busy"),
    action(Button::new(
        "translation.customImport",
        request_custom_import,
    ))
    .when(model_actions_open)
    .why_off("translation.why.busy"),
    Row::note("translation.customHint"),
    Row::section("translation.advanced"),
    Row::note("translation.advancedHint"),
    Row::section("translation.advancedGroup.memory"),
    Row::slider(
        "translation.advanced.ModelIdleMinutes",
        Num::Int(|s| &mut s.translation_model_idle_minutes),
        tuning(0.0, 60.0),
    ),
    Row::slider(
        "translation.advanced.CacheMinutes",
        Num::Int(|s| &mut s.translation_cache_minutes),
        tuning(1.0, 240.0),
    ),
    Row::slider(
        "translation.advanced.CacheEntries",
        Num::Int(|s| &mut s.translation_cache_entries),
        tuning(0.0, 512.0),
    ),
    Row::section("translation.advancedGroup.performance"),
    Row::slider(
        "translation.advanced.GpuLayers",
        Num::Int(|s| &mut s.translation_gpu_layers),
        tuning(0.0, 128.0),
    ),
    Row::slider(
        "translation.advanced.Threads",
        Num::Int(|s| &mut s.translation_threads),
        tuning(0.0, 64.0),
    ),
    Row::slider(
        "translation.advanced.BatchThreads",
        Num::Int(|s| &mut s.translation_batch_threads),
        tuning(0.0, 64.0),
    ),
    Row::section("translation.advancedGroup.tokens"),
    Row::slider(
        "translation.advanced.ContextSize",
        Num::Int(|s| &mut s.translation_context_size),
        tuning(2048.0, 8192.0),
    ),
    Row::slider(
        "translation.advanced.BatchSize",
        Num::Int(|s| &mut s.translation_batch_size),
        tuning(32.0, 512.0),
    ),
    Row::slider(
        "translation.advanced.OutputTokens",
        Num::Int(|s| &mut s.translation_output_tokens),
        tuning(128.0, 1024.0),
    ),
    Row::section("translation.advancedGroup.sampling"),
    Row::slider(
        "translation.advanced.TemperaturePercent",
        Num::Int(|s| &mut s.translation_temperature_percent),
        tuning(0.0, 100.0),
    ),
    Row::slider(
        "translation.advanced.TopPPercent",
        Num::Int(|s| &mut s.translation_top_p_percent),
        tuning(1.0, 100.0),
    ),
    Row::slider(
        "translation.advanced.TopK",
        Num::Int(|s| &mut s.translation_top_k),
        tuning(1.0, 100.0),
    ),
    Row::section("translation.advancedGroup.request"),
    Row::slider(
        "translation.advanced.TimeoutSeconds",
        Num::Int(|s| &mut s.translation_timeout_seconds),
        tuning(15.0, 600.0),
    ),
    Row::note("translation.fastHint"),
    action(Button::new("translation.fastPreset", fast_preset)),
    action(Button::new("translation.advancedReset", reset_advanced)),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(run: fn(&mut ActionCx<'_>) -> Option<Notice>, s: &mut NotchSettings) {
        let mut cx = ActionCx {
            hwnd: std::ptr::null_mut(),
            draft: s,
        };
        run(&mut cx);
    }

    #[test]
    fn fast_preset_keeps_larger_cache_and_resets_the_rest() {
        let mut s = NotchSettings {
            translation_cache_entries: 400,
            translation_cache_minutes: 10,
            ..NotchSettings::default()
        };
        apply(fast_preset, &mut s);
        assert_eq!(s.translation_cache_entries, 400);
        assert_eq!(s.translation_cache_minutes, 30);
        assert_eq!(
            (s.translation_model_idle_minutes, s.translation_batch_size),
            (0, 256)
        );
        assert!((1..=4).contains(&s.translation_threads));
    }

    #[test]
    fn advanced_reset_restores_defaults_only_for_tuning() {
        let mut s = NotchSettings {
            translation_top_k: 3,
            translation_target_language: "ja".to_owned(),
            ..NotchSettings::default()
        };
        apply(reset_advanced, &mut s);
        assert_eq!(
            s.translation_top_k,
            NotchSettings::default().translation_top_k
        );
        assert_eq!(s.translation_target_language, "ja");
    }

    #[test]
    fn choices_cover_every_supported_language_and_model() {
        let s = NotchSettings::default();
        assert_eq!(source_choices(&s).len(), SUPPORTED_LANGUAGE_CODES.len() + 1);
        assert_eq!(model_choices(&s).len(), BUILTIN_GGUF_CATALOG.len() + 1);
        assert_eq!(selected(&s), LITE_ID);
    }

    #[test]
    fn a_stored_model_that_is_gone_stays_selected_and_listed() {
        let gone = NotchSettings {
            translation_model_id: "gone-model-v9".to_owned(),
            ..NotchSettings::default()
        };
        assert!(matches!(selection(&gone), Selected::Missing));
        let choices = model_choices(&gone);
        assert_eq!(choices.len(), BUILTIN_GGUF_CATALOG.len() + 2);
        assert_eq!(
            choices.last().map(|c| c.value.as_str()),
            Some("gone-model-v9")
        );
        assert!(model_rating(&gone).is_none() && model_details(&gone).is_none());
        assert!(!remove_enabled(&gone));
        let lite = NotchSettings {
            translation_model_id: LITE_ID.to_owned(),
            ..NotchSettings::default()
        };
        assert!(matches!(selection(&lite), Selected::Lite));
        assert_eq!(model_choices(&lite).len(), BUILTIN_GGUF_CATALOG.len() + 1);
    }
}
