//! Process-wide localization backed by the core's `LocaleService` (embedded locales).

use std::sync::OnceLock;

use vnotch_core::i18n::{LanguageEntry, LocaleService};

static LOCALE: OnceLock<LocaleService> = OnceLock::new();

/// Creates the service and activates `language`; returns the language actually in effect.
pub fn init(language: &str) -> String {
    let service = LOCALE.get_or_init(|| LocaleService::new(&[]));
    service.set_language(language);
    service.current_language()
}

/// Localized string for `key`, falling back to English and then to the key itself.
#[must_use]
pub fn tr(key: &str) -> String {
    LOCALE.get().map_or_else(|| key.to_owned(), |l| l.get(key))
}

/// Active language code.
#[must_use]
pub fn language() -> String {
    LOCALE
        .get()
        .map_or_else(|| "en".to_owned(), LocaleService::current_language)
}

/// Culture tag of the active language (e.g. `en-US`), used for date formatting.
#[must_use]
pub fn culture() -> String {
    vnotch_core::i18n::defaults::resolve_default_culture(&language()).to_owned()
}

/// Localized string for `key` with `{0}`, `{1}`, ... replaced by `args`.
#[allow(dead_code, reason = "shared i18n helper available across pages")]
#[must_use]
pub fn tr_with(key: &str, args: &[&str]) -> String {
    fill(&tr(key), args)
}

/// Replaces `{0}`, `{1}`, ... in a localized template with `args`.
#[must_use]
pub fn fill(template: &str, args: &[&str]) -> String {
    args.iter()
        .enumerate()
        .fold(template.to_owned(), |out, (i, arg)| {
            out.replace(&format!("{{{i}}}"), arg)
        })
}

/// Every language the localization service can display, as `(code, name)` entries.
#[must_use]
pub fn languages() -> Vec<LanguageEntry> {
    LOCALE
        .get()
        .map_or_else(Vec::new, LocaleService::available_languages)
}
