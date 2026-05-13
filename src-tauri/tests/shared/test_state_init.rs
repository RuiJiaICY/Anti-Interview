//! Phase 2 / T2.2 — InnerState port.
//!
//! Source had activation/credits/fingerprint/voice-session/version-cache fields;
//! all removed per SPEC §8.3 + §8.4. Only the surviving fields are asserted.

#![cfg(feature = "shared")]

use anti_interview_lib::state::{AppStage, AudioRound, InnerState, TranscriptSegment};

#[test]
fn inner_state_new_defaults() {
    let s = InnerState::new();
    assert_eq!(s.stage, AppStage::Idle);
    assert_eq!(s.hints, "");
    assert!(!s.code_language.is_empty());
    assert!(s.last_screenshot.is_none());
    assert!(!s.audio_active);
    assert!(s.visible);
    assert!(s.audio_rounds.is_empty());
    assert_eq!(s.round_counter, 0);
    assert_eq!(s.solve_counter, 0);
}

#[test]
fn inner_state_opacity_clamped() {
    let s = InnerState::new();
    assert!(s.opacity >= 0.1 && s.opacity <= 1.0);
}

#[test]
fn inner_state_max_history_positive() {
    let s = InnerState::new();
    assert!(s.max_history_rounds > 0);
}

#[test]
fn from_config_uses_provided_values() {
    use anti_interview_lib::config::AppConfig;
    let mut cfg = AppConfig::default();
    cfg.app.programming_language = "Rust".into();
    cfg.app.max_history_rounds = 11;
    cfg.overlay.opacity = 0.65;
    let s = InnerState::from_config(&cfg);
    assert_eq!(s.code_language, "Rust");
    assert_eq!(s.max_history_rounds, 11);
    assert!((s.opacity - 0.65).abs() < f64::EPSILON);
}

#[test]
fn opacity_clamp_below_floor() {
    use anti_interview_lib::config::AppConfig;
    let mut cfg = AppConfig::default();
    cfg.overlay.opacity = 0.05;
    let s = InnerState::from_config(&cfg);
    assert!((s.opacity - 0.1).abs() < f64::EPSILON, "below 0.1 → 0.1");
}

#[test]
fn opacity_clamp_above_ceiling() {
    use anti_interview_lib::config::AppConfig;
    let mut cfg = AppConfig::default();
    cfg.overlay.opacity = 1.5;
    let s = InnerState::from_config(&cfg);
    assert!((s.opacity - 1.0).abs() < f64::EPSILON, "above 1.0 → 1.0");
}

#[test]
fn transcript_segment_serde_roundtrip() {
    let seg = TranscriptSegment {
        speaker: "user".into(),
        text: "hello".into(),
        timestamp: 1234.5,
        is_final: true,
    };
    let json = serde_json::to_string(&seg).unwrap();
    assert!(json.contains("\"isFinal\":true"));
    let back: TranscriptSegment = serde_json::from_str(&json).unwrap();
    assert_eq!(back, seg);
}

#[test]
fn transcript_segment_deserialize_camelcase() {
    let json = r#"{"speaker":"system","text":"你好","timestamp":100.0,"isFinal":false}"#;
    let seg: TranscriptSegment = serde_json::from_str(json).unwrap();
    assert_eq!(seg.speaker, "system");
    assert!(!seg.is_final);
}

#[test]
fn audio_round_serde_roundtrip() {
    let round = AudioRound {
        round_number: 3,
        segments: vec![],
        transcript: "test".into(),
        response: Some("response".into()),
    };
    let json = serde_json::to_string(&round).unwrap();
    assert!(json.contains("\"roundNumber\":3"));
    let back: AudioRound = serde_json::from_str(&json).unwrap();
    assert_eq!(back, round);
}

#[test]
fn audio_round_with_segments() {
    let round = AudioRound {
        round_number: 1,
        segments: vec![TranscriptSegment {
            speaker: "user".into(),
            text: "hi".into(),
            timestamp: 0.0,
            is_final: true,
        }],
        transcript: "hi".into(),
        response: None,
    };
    let json = serde_json::to_string(&round).unwrap();
    let back: AudioRound = serde_json::from_str(&json).unwrap();
    assert_eq!(back.segments.len(), 1);
}

#[test]
fn app_stage_serde_lowercase() {
    let s = AppStage::Thinking;
    let json = serde_json::to_string(&s).unwrap();
    assert_eq!(json, "\"thinking\"");
    let back: AppStage = serde_json::from_str("\"audio\"").unwrap();
    assert_eq!(back, AppStage::Audio);
}
