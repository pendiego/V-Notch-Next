//! Schema-wide checks no single page test covers: every text key a row names exists, every catalog keeps the
//! English keys and placeholders, and search finds each row by its own label in every language.

use std::collections::BTreeSet;

use vnotch_core::i18n::LocaleService;

use super::pages::PAGES;
use super::schema::{Confirm, Control, Hint, Options, Row};
use super::search::{Entry, Index};

fn confirm_keys(c: Confirm, out: &mut Vec<&'static str>) {
    out.extend([c.title, c.message]);
    out.extend(c.detail.filter(|d| !d.starts_with("https://")));
}

/// The i18n keys a row names directly (computed texts are covered by their own tests).
fn row_keys(row: &Row, out: &mut Vec<&'static str>) {
    out.extend(Some(row.label).filter(|l| !l.is_empty()));
    if let Hint::Key(k) = row.hint {
        out.push(k);
    }
    out.extend(row.keywords);
    out.extend(row.badge);
    out.extend(row.placeholder);
    match row.control {
        Control::Radio(_, off, on) => out.extend([off, on]),
        Control::Choice(_, Options::Fixed(options)) => out.extend(options.iter().map(|o| o.1)),
        Control::Button(b) => {
            out.extend(Some(b.caption).filter(|c| !c.is_empty()));
            out.extend(b.confirm.into_iter().flat_map(|c| {
                let mut keys = Vec::new();
                confirm_keys(c, &mut keys);
                keys
            }));
        }
        Control::Toggle {
            confirm: Some(c), ..
        } => confirm_keys(c, out),
        _ => {}
    }
}

#[test]
fn every_row_text_key_exists_in_english_and_portuguese() {
    let svc = LocaleService::new(&[]);
    let en: BTreeSet<String> = svc.keys_for_language("en").into_iter().collect();
    let pt: BTreeSet<String> = svc.keys_for_language("pt").into_iter().collect();
    let mut keys = Vec::new();
    for page in PAGES {
        keys.extend([page.label, page.tooltip]);
        for row in page.rows {
            row_keys(row, &mut keys);
        }
    }
    // Brand names such as "Codex" or "GitHub ↗" are literals, not keys.
    let missing: Vec<String> = keys
        .iter()
        .filter(|k| k.contains('.') && !k.contains(' '))
        .filter(|k| !en.contains(**k) || !pt.contains(**k))
        .map(|k| format!("{k} (en: {}, pt: {})", en.contains(*k), pt.contains(*k)))
        .collect();
    assert!(missing.is_empty(), "keys missing from the catalogs: {missing:#?}");
}

fn placeholders(text: &str) -> Vec<&str> {
    let mut found: Vec<&str> = text
        .match_indices('{')
        .filter_map(|(start, _)| {
            let end = text[start..].find('}')?;
            Some(&text[start..=start + end])
        })
        .collect();
    found.sort_unstable();
    found
}

#[test]
fn every_catalog_matches_the_english_placeholders_and_has_no_stray_keys() {
    let svc = LocaleService::new(&[]);
    let languages = svc.available_languages();
    assert!(languages.len() >= 2, "the embedded catalogs were not found");
    svc.set_language("en");
    let en_keys = svc.keys_for_language("en");
    let en_set: BTreeSet<&String> = en_keys.iter().collect();
    let en_text: Vec<(String, String)> = en_keys
        .iter()
        .filter(|k| !k.starts_with('_'))
        .map(|k| (k.clone(), svc.get(k)))
        .collect();
    let mut problems = Vec::new();
    for lang in languages {
        let have = svc.keys_for_language(&lang.code);
        problems.extend(
            have.iter()
                .filter(|k| !en_set.contains(k))
                .map(|k| format!("{}: {k} is not an English key", lang.code)),
        );
        // A key missing from a catalog shows its English text; Portuguese is kept complete.
        if lang.code == "pt" {
            problems.extend(
                en_keys
                    .iter()
                    .filter(|k| !have.contains(k))
                    .map(|k| format!("pt: missing {k}")),
            );
        }
        let have: BTreeSet<String> = have.into_iter().collect();
        svc.set_language(&lang.code);
        for (key, english) in &en_text {
            if have.contains(key) && placeholders(&svc.get(key)) != placeholders(english) {
                problems.push(format!("{}: placeholders of {key} differ from English", lang.code));
            }
        }
    }
    assert!(problems.is_empty(), "{problems:#?}");
}

/// What someone types on a keyboard without the accented letters.
fn without_accents(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' | 'ı' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            'ş' => 's',
            'ğ' => 'g',
            other => other,
        })
        .collect()
}

#[test]
fn every_row_is_found_by_its_own_label_in_every_language() {
    let svc = LocaleService::new(&[]);
    let mut problems = Vec::new();
    for lang in svc.available_languages() {
        svc.set_language(&lang.code);
        let index = Index::build_with(lang.code.clone(), &|key| svc.get(key));
        for (page, p) in PAGES.iter().enumerate() {
            for (row, r) in p.rows.iter().enumerate() {
                let key = match r.control {
                    Control::Section | Control::Note | Control::Warning | Control::Status(_) => {
                        continue;
                    }
                    Control::Button(b) if r.label.is_empty() => b.caption,
                    _ => r.label,
                };
                let text = svc.get(key);
                if text == key {
                    continue;
                }
                let entry = Entry { page, row };
                for query in [text.clone(), text.to_lowercase(), without_accents(&text.to_lowercase())] {
                    if !index.find(&query).contains(&entry) {
                        problems.push(format!("{}: {key} not found by \"{query}\"", lang.code));
                    }
                }
            }
        }
    }
    assert!(problems.is_empty(), "{problems:#?}");
}

#[test]
fn search_survives_hostile_queries() {
    let svc = LocaleService::new(&[]);
    let index = Index::build_with("en".to_owned(), &|key| svc.get(key));
    let started = std::time::Instant::now();
    for query in [
        String::new(),
        " \t\r\n".to_owned(),
        "%".repeat(100_000),
        "a ".repeat(50_000),
        "z".repeat(10_000),
        "\0\u{202e}\u{feff}😀🏳️‍🌈".to_owned(),
        "((*[".to_owned(),
        "ǅ".repeat(5_000),
    ] {
        let found = index.find(&query);
        assert!(found.len() <= 512, "results are capped");
    }
    assert!(started.elapsed().as_secs() < 20, "a hostile query must not hang the window");
}
