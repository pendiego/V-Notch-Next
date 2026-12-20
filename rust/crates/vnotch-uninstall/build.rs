//! Compiles the uninstaller's Slint window and filters `Locales/*.json` to uninstaller keys.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

const UNINSTALLER_KEYS: &[&str] = &[
    "uninstall.action.removeData",
    "uninstall.action.removeInstallFolder",
    "uninstall.action.removeRegistry",
    "uninstall.action.removeShortcuts",
    "uninstall.action.removeStartup",
    "uninstall.action.stopApp",
    "uninstall.confirmMessage",
    "uninstall.keepModels",
    "uninstall.successMessage",
    "uninstall.successTitle",
    "uninstall.title",
    "uninstall.warningMessage",
    "uninstall.warningTitle",
    "setup.uninstall.adminRequired",
    "setup.uninstall.confirm",
    "setup.uninstall.title",
    "aiUsage.remove",
    "dialog.cancel",
    "setup.btn.finish",
];

fn main() {
    let config = slint_build::CompilerConfiguration::new().with_style("fluent-dark".into());
    if let Err(e) = slint_build::compile_with_config("ui/uninstall.slint", config) {
        println!("cargo:warning=slint compile failed: {e}");
        std::process::exit(1);
    }
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap_or_default());
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap_or_default());
    let locales_dir = manifest_dir
        .join("..")
        .join("..")
        .join("..")
        .join("Locales");
    println!("cargo:rerun-if-changed={}", locales_dir.display());

    let filtered = collect_filtered_locales(&locales_dir);
    let locales_out = out_dir.join("uninstall_locales.json");
    let serialized = serde_json::to_vec(&filtered).unwrap_or_else(|_| b"{}".to_vec());
    let _ = fs::write(&locales_out, serialized);
}

fn collect_filtered_locales(locales_dir: &Path) -> BTreeMap<String, BTreeMap<String, String>> {
    let mut catalog: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let Ok(entries) = fs::read_dir(locales_dir) else {
        return catalog;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let Some(code) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        println!("cargo:rerun-if-changed={}", path.display());
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        catalog.insert(code.to_ascii_lowercase(), filter_locale_map(&map));
    }
    catalog
}

fn filter_locale_map(map: &Map<String, Value>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for &key in UNINSTALLER_KEYS {
        if let Some(Value::String(val)) = map.get(key) {
            out.insert(key.to_owned(), val.clone());
        }
    }
    out
}
