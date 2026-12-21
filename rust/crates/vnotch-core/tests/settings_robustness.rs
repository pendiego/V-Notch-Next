//! Settings infrastructure robustness: hand-edited values, BOM files, full round trips, sealed secrets.
#![forbid(unsafe_code)]

use serde_json::{Map, Value, json};
use vnotch_core::VnCoreError;
use vnotch_core::seam::SecretProtector;
use vnotch_core::settings::migrator::migrate_json_str;
use vnotch_core::settings::model::NotchSettings;
use vnotch_core::settings::normalize::normalize_settings;

struct XorProtector;

impl SecretProtector for XorProtector {
    fn protect(&self, plaintext: &[u8]) -> Result<Vec<u8>, VnCoreError> {
        Ok(plaintext.iter().map(|b| b ^ 0x5A).collect())
    }

    fn unprotect(&self, ciphertext: &[u8]) -> Result<Vec<u8>, VnCoreError> {
        Ok(ciphertext.iter().map(|b| b ^ 0x5A).collect())
    }
}

/// The way the store loads a file: migrate, then normalize.
fn load(raw: &str) -> Result<NotchSettings, VnCoreError> {
    let mut s = migrate_json_str(raw, &XorProtector)?.settings;
    normalize_settings(&mut s);
    Ok(s)
}

fn default_doc() -> Map<String, Value> {
    match serde_json::to_value(NotchSettings::default()).expect("serialize defaults") {
        Value::Object(m) => m,
        _ => unreachable!("settings serialize to an object"),
    }
}

#[test]
fn a_wrong_typed_or_overflowing_field_does_not_reset_the_file() {
    let mut doc = default_doc();
    doc.insert("EnableWeather".into(), json!(!NotchSettings::default().enable_weather));
    doc.insert("Width".into(), json!(99_999_999_999_i64));
    doc.insert("Height".into(), json!(40.7));
    doc.insert("ClipboardMaxEntries".into(), json!(1.0e300));
    doc.insert("Opacity".into(), json!("opaque"));
    doc.insert("Language".into(), json!(7));
    doc.insert("PillAnimate".into(), Value::Null);
    let mut glass = doc["LiquidGlass"].as_object().unwrap().clone();
    glass.insert("CornerRadius".into(), json!(-1.0e300));
    glass.insert("Variant".into(), json!([1]));
    doc.insert("LiquidGlass".into(), Value::Object(glass.clone()));
    doc.insert("LiquidGlassCustom".into(), Value::Object(glass));

    let s = load(&Value::Object(doc).to_string()).expect("one bad field must not make the file unreadable");
    let d = NotchSettings::default();

    assert_eq!(s.enable_weather, !d.enable_weather, "the valid edit is kept");
    assert_eq!(s.width, 4000);
    assert_eq!(s.height, 41);
    assert_eq!(s.clipboard_max_entries, 10_000);
    assert!((s.opacity - d.opacity).abs() < f64::EPSILON);
    assert_eq!(s.language, "en");
    assert_eq!(s.pill_animate, d.pill_animate);
    assert_eq!(s.liquid_glass.corner_radius, 0);
    assert_eq!(s.liquid_glass.variant, d.liquid_glass.variant);
    assert_eq!(s.liquid_glass_custom.expect("custom glass kept").corner_radius, 0);
}

#[test]
fn a_utf8_bom_file_loads() {
    let mut doc = default_doc();
    doc.insert("EnableWeather".into(), json!(!NotchSettings::default().enable_weather));
    let raw = format!("\u{feff}{}", Value::Object(doc));
    let s = load(&raw).expect("a BOM must not make the file unreadable");
    assert_eq!(s.enable_weather, !NotchSettings::default().enable_weather);
}

/// Every bool flipped, every number at an extreme, every text unusual: after load the settings must survive
/// save and reload unchanged, so no field is lost, renamed or altered by serialization.
fn extreme_profile(number: &Value, flip_bools: bool) -> NotchSettings {
    let mut doc = default_doc();
    for (key, val) in &mut doc {
        match val {
            Value::Bool(b) if flip_bools => *val = json!(!*b),
            Value::Number(_) if key != "SettingsVersion" => *val = number.clone(),
            Value::String(_) if !matches!(key.as_str(), "Language") => {
                *val = json!("Ünï \"q\" +plus\\ ✓ ; ,")
            }
            _ => {}
        }
    }
    for glass_key in ["LiquidGlass"] {
        let mut g = doc[glass_key].as_object().unwrap().clone();
        for (k, v) in &mut g {
            match v {
                Value::Bool(b) if flip_bools => *v = json!(!*b),
                Value::Number(_) => *v = number.clone(),
                _ => {
                    let _ = k;
                }
            }
        }
        doc.insert(glass_key.into(), Value::Object(g));
    }
    doc.insert("YouTubeApiKey".into(), json!("yt+key/="));
    doc.insert("SpotifySpDc".into(), json!("sp+dc"));
    doc.insert("ObsWebsocketPassword".into(), json!("obs pass"));
    doc.insert("CustomNotchPosition".into(), json!({"XFraction": 0.25, "YFraction": 0.75}));
    load(&Value::Object(doc).to_string()).expect("extreme profile loads")
}

#[test]
fn extreme_profiles_round_trip_and_normalize_is_idempotent() {
    for (number, flip) in [
        (json!(i32::MAX), true),
        (json!(i32::MIN), true),
        (json!(0), false),
        (json!(1.0e300), true),
    ] {
        let first = extreme_profile(&number, flip);
        let mut again = first.clone();
        assert!(!normalize_settings(&mut again), "normalize is idempotent for {number}");

        let disk = first.to_protected_json_string(&XorProtector, true).unwrap();
        for secret in ["yt+key/=", "sp+dc", "obs pass"] {
            assert!(!disk.contains(secret), "{secret} must be sealed on disk");
        }
        let second = load(&disk).expect("saved file reloads");
        assert!(
            first.value_equals(&second),
            "round trip changed the settings for {number}: {}",
            first_difference(&first, &second)
        );
        assert_eq!(second.you_tube_api_key.as_deref(), Some("yt+key/="));
        assert_eq!(second.obs_websocket_password.as_deref(), Some("obs pass"));
    }
}

#[test]
fn a_legacy_plaintext_obs_password_is_sealed_on_the_next_load() {
    let mut doc = default_doc();
    doc.insert("ObsWebsocketPassword".into(), json!("legacy plain"));
    let outcome = migrate_json_str(&Value::Object(doc).to_string(), &XorProtector).unwrap();
    assert!(outcome.migrated, "the file must be rewritten with the password sealed");
    assert_eq!(outcome.settings.obs_websocket_password.as_deref(), Some("legacy plain"));
    let disk = outcome.settings.to_protected_json_string(&XorProtector, true).unwrap();
    assert!(!disk.contains("legacy plain"));
    assert!(disk.contains("\"ObsWebsocketPassword\": \"enc:"));
}

#[test]
fn export_carries_no_credential() {
    let mut s = NotchSettings::default();
    s.you_tube_api_key = Some("yt-secret".to_owned());
    s.spotify_sp_dc = Some("sp-secret".to_owned());
    s.obs_websocket_password = Some("obs-secret".to_owned());
    let exported =
        vnotch_core::settings::store::export_settings_to_string(&s, "1.0.0", "2026-01-01T00:00:00Z")
            .unwrap();
    for secret in ["yt-secret", "sp-secret", "obs-secret"] {
        assert!(!exported.contains(secret), "{secret} leaked into the export");
    }
}

#[test]
fn search_folds_letters_a_plain_keyboard_cannot_type() {
    use vnotch_core::settings::search::normalize;
    for (label, typed) in [
        ("Plan adı", "plan adi"),
        ("Włącz animację", "wlacz animacje"),
        ("Størrelse", "storrelse"),
        ("Đèn nền", "den nen"),
        ("Café", "cafe"),
    ] {
        assert_eq!(normalize(label, None), normalize(typed, None), "{label}");
    }
}

fn first_difference(a: &NotchSettings, b: &NotchSettings) -> String {
    let (Value::Object(x), Value::Object(y)) = (
        serde_json::to_value(a).unwrap(),
        serde_json::to_value(b).unwrap(),
    ) else {
        return String::new();
    };
    x.iter()
        .filter(|(k, v)| y.get(*k) != Some(*v))
        .map(|(k, v)| format!("{k}: {v} -> {}", y.get(k).unwrap_or(&Value::Null)))
        .collect::<Vec<_>>()
        .join("; ")
}


#[test]
fn a_trimmed_tab_list_survives_reload_and_an_old_default_is_upgraded_once() {
    const NINE: &str = "Media,Secondary,Timer,AudioMixer,AiUsage,Controls,Notes,Battery";
    // The user unticks LocalSend from the defaults: the list now reads like the older 8-tab default.
    let mut s = NotchSettings::default();
    NINE.clone_into(&mut s.visible_nav_tabs);
    let raw = s.to_protected_json_string(&XorProtector, true).expect("save");
    let reloaded = load(&raw).expect("reload");
    assert_eq!(reloaded.visible_nav_tabs, NINE, "the unticked tab must stay hidden");
    let again = load(&reloaded.to_protected_json_string(&XorProtector, true).expect("save")).expect("reload");
    assert_eq!(again.visible_nav_tabs, NINE);

    // A file from before the revision with that same old default still gets the new tabs, once.
    let mut doc = default_doc();
    doc.remove("NavTabsRevision");
    doc.insert("VisibleNavTabs".into(), json!(NINE));
    doc.insert("NavTabOrder".into(), json!(NINE));
    let old = load(&Value::Object(doc).to_string()).expect("old file");
    assert!(old.visible_nav_tabs.ends_with(",LocalSend"));
    assert!(old.nav_tab_order.ends_with(",LocalSend"));
}

#[test]
fn calendar_sources_are_sealed_on_disk_and_absent_from_the_export() {
    let mut s = NotchSettings::default();
    s.calendar_sources = Some("https://calendar.example/private/basic.ics".to_owned());
    let disk = s.to_protected_json_string(&XorProtector, true).unwrap();
    assert!(!disk.contains("calendar.example"), "the feed link must be sealed on disk");
    assert!(disk.contains("\"CalendarSources\": \"enc:"));
    let back = load(&disk).expect("saved file reloads");
    assert_eq!(back.calendar_sources, s.calendar_sources);
    let exported =
        vnotch_core::settings::store::export_settings_to_string(&s, "1.0.0", "2026-01-01T00:00:00Z")
            .unwrap();
    assert!(!exported.contains("calendar.example"));
}

#[test]
fn localsend_receive_defaults_are_safe_and_round_trip() {
    let d = NotchSettings::default();
    assert!(d.localsend_receive, "receiving is on, behind the ask-first prompt");
    assert!(!d.localsend_auto_accept, "nothing is accepted without asking by default");
    assert!(d.localsend_save_dir.is_empty() && d.localsend_pin.is_empty());

    let mut s = NotchSettings::default();
    s.localsend_receive = false;
    s.localsend_auto_accept = true;
    s.localsend_save_dir = r"D:\Recebidos".to_owned();
    s.localsend_pin = "Ab12".to_owned();
    let disk = s.to_protected_json_string(&XorProtector, true).unwrap();
    let back = load(&disk).expect("saved file reloads");
    assert!(!back.localsend_receive && back.localsend_auto_accept);
    assert_eq!(back.localsend_save_dir, r"D:\Recebidos");
    assert_eq!(back.localsend_pin, "Ab12");
}

#[test]
fn missing_or_null_localsend_receive_fields_fall_back_to_the_defaults() {
    let mut doc = default_doc();
    for key in ["LocalsendReceive", "LocalsendAutoAccept", "LocalsendSaveDir", "LocalsendPin"] {
        assert!(doc.remove(key).is_some(), "{key} is a serialized settings key");
    }
    let from_missing = load(&Value::Object(doc.clone()).to_string()).expect("an old file loads");
    assert!(from_missing.localsend_receive && !from_missing.localsend_auto_accept);
    assert!(from_missing.localsend_save_dir.is_empty() && from_missing.localsend_pin.is_empty());

    doc.insert("LocalsendSaveDir".into(), Value::Null);
    doc.insert("LocalsendPin".into(), Value::Null);
    doc.insert("LocalsendAutoAccept".into(), Value::Null);
    let from_null = load(&Value::Object(doc).to_string()).expect("null fields do not reset the file");
    assert!(from_null.localsend_save_dir.is_empty() && from_null.localsend_pin.is_empty());
    assert!(!from_null.localsend_auto_accept);
}

#[test]
fn the_localsend_pin_is_sealed_on_disk_and_absent_from_the_export() {
    let mut s = NotchSettings::default();
    s.localsend_pin = "4821".to_owned();
    let disk = s.to_protected_json_string(&XorProtector, true).unwrap();
    assert!(!disk.contains("4821"), "the PIN must be sealed on disk");
    assert!(disk.contains("\"LocalsendPin\": \"enc:"));
    assert_eq!(load(&disk).expect("saved file reloads").localsend_pin, "4821");
    let exported =
        vnotch_core::settings::store::export_settings_to_string(&s, "1.0.0", "2026-01-01T00:00:00Z")
            .unwrap();
    assert!(!exported.contains("4821") && !exported.contains("LocalsendPin"));
}

#[test]
fn a_legacy_plaintext_localsend_pin_is_sealed_on_the_next_load() {
    let mut doc = default_doc();
    doc.insert("LocalsendPin".into(), json!("legacy7"));
    let outcome = migrate_json_str(&Value::Object(doc).to_string(), &XorProtector).unwrap();
    assert!(outcome.migrated, "the file must be rewritten with the PIN sealed");
    assert_eq!(outcome.settings.localsend_pin, "legacy7");
    let disk = outcome.settings.to_protected_json_string(&XorProtector, true).unwrap();
    assert!(!disk.contains("legacy7"));
}
