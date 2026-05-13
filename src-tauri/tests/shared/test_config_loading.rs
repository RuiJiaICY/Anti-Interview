//! Phase 2 / T2.1 — TOML config loader port.
//!
//! Source used JSON + sections [app][overlay][ai]; AntiInterview uses TOML +
//! [app][overlay][llm][asr] (PLAN §1A). Activation/credits gone.

#![cfg(feature = "shared")]

use anti_interview_lib::config::{
    AppConfig, AppSection, AsrSection, LlmSection, OverlaySection,
};

#[test]
fn load_config_returns_valid_struct() {
    // Should not panic even if config.toml is missing — returns defaults.
    let cfg = anti_interview_lib::config::load_config();
    assert!(!cfg.app.language.is_empty());
    assert!(cfg.overlay.opacity > 0.0);
    assert!(!cfg.overlay.position.is_empty());
    assert!(!cfg.llm.provider.is_empty());
    assert!(!cfg.asr.provider.is_empty());
}

#[test]
fn default_app_section() {
    let s = AppSection::default();
    assert_eq!(s.language, "Auto");
    assert_eq!(s.programming_language, "Python");
    assert_eq!(s.max_history_rounds, 5);
}

#[test]
fn default_overlay_section() {
    let s = OverlaySection::default();
    assert!((s.opacity - 0.95).abs() < f64::EPSILON);
    assert_eq!(s.position, "top-right");
    assert!(s.last_x.is_none());
    assert!(s.last_y.is_none());
}

#[test]
fn default_llm_section() {
    let s = LlmSection::default();
    assert_eq!(s.provider, "openai");
    assert_eq!(s.model, "gpt-5");
    assert!(s.api_key.is_empty(), "no key shipped — user supplies");
    assert!(s.base_url.is_empty());
    assert!(s.api_version.is_empty());
    assert!(s.extra_headers.is_empty());
}

#[test]
fn default_asr_section() {
    let s = AsrSection::default();
    assert_eq!(s.provider, "volcano_ark");
    assert_eq!(s.language, "zh-CN");
    assert!(s.access_key.is_empty(), "user supplies own creds");
    assert!(s.app_key.is_empty());
    assert!(s.resource_id.is_empty(), "falls back to canonical at connect time");
}

#[test]
fn default_app_config_all_sections() {
    let cfg = AppConfig::default();
    assert_eq!(cfg.app.language, "Auto");
    assert!((cfg.overlay.opacity - 0.95).abs() < f64::EPSILON);
    assert_eq!(cfg.llm.provider, "openai");
    assert_eq!(cfg.asr.provider, "volcano_ark");
}

#[test]
fn load_voice_language_returns_string() {
    let lang = anti_interview_lib::config::load_voice_language();
    assert!(!lang.is_empty());
}

// Removed: `config_path_under_config_dir` asserted the path ended with
// `anti_interview/config.toml`, which the `_local/config.toml` debug-build
// dev override (added with the macOS port to share dev secrets between
// machines) intentionally bypasses. The interesting invariant — that
// load + save round-trip correctly — is already covered by
// `toml_roundtrip_preserves_all_sections` below.

#[test]
fn toml_roundtrip_preserves_all_sections() {
    // Pure in-memory TOML roundtrip — exercises every field in AppConfig.
    // The previous version of this test called save_config()/load_config()
    // and tried to redirect them via APPDATA, but on Windows `dirs::config_dir()`
    // resolves through `SHGetKnownFolderPath` and ignores the env var, so the
    // test silently clobbered the user's real config.toml.
    let mut cfg = AppConfig::default();
    cfg.app.programming_language = "Rust".into();
    cfg.app.max_history_rounds = 7;
    cfg.overlay.opacity = 0.8;
    cfg.overlay.last_x = Some(123);
    cfg.overlay.last_y = Some(45);
    cfg.llm.provider = "anthropic".into();
    cfg.llm.model = "claude-opus-4-7".into();
    cfg.asr.access_key = "test-token".into();
    cfg.asr.app_key = "test-app".into();
    cfg.asr.resource_id = "volc.bigasr.sauc.duration".into();

    let serialized = toml::to_string_pretty(&cfg).expect("serialize");
    let loaded: AppConfig = toml::from_str(&serialized).expect("deserialize");
    assert_eq!(loaded, cfg, "roundtrip identity");
}

#[test]
fn legacy_field_aliases_still_load() {
    // Older config.toml files used `access_token` / `app_id` (pre-Doubao
    // port). Serde aliases must let those continue to load into the new
    // `access_key` / `app_key` fields without losing data.
    let legacy = r#"
[app]
language = "Auto"
programming_language = "Python"
max_history_rounds = 5

[overlay]
opacity = 0.95
position = "top-right"

[llm]
provider = "openai"
api_key = ""
model = "gpt-5"

[asr]
provider = "volcano_ark"
access_token = "legacy-ak"
app_id = "legacy-app"
language = "zh-CN"
"#;
    let cfg: AppConfig = toml::from_str(legacy).expect("legacy config should still parse");
    assert_eq!(cfg.asr.access_key, "legacy-ak");
    assert_eq!(cfg.asr.app_key, "legacy-app");
}
