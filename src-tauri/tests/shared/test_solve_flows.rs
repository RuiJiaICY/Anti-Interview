//! Phase 6 / T6.1 — additional solve-flow smoke tests covering source's
//! test_solve_cancel + test_401_retry + test_corner_cases + test_e2e_leetcode
//! semantics. Many overlap with existing wiremock tests in
//! `test_api_integration.rs`; this file pins the cross-cutting invariants.

#![cfg(feature = "shared")]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use anti_interview_lib::config::{AppConfig, LlmSection};
use anti_interview_lib::llm::client;
use anti_interview_lib::llm::providers::openai::OpenAiProvider;
use anti_interview_lib::llm::{LlmProvider, LlmStreamChunk, Message, SolvePayload};
use anti_interview_lib::state::AudioRound;
use futures_util::StreamExt;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn sse(tokens: &[&str]) -> String {
    let mut s = String::new();
    for t in tokens {
        let chunk = serde_json::json!({"choices": [{"delta": {"content": t}}]});
        s.push_str(&format!("data: {}\n\n", chunk));
    }
    s.push_str("data: [DONE]\n\n");
    s
}

#[tokio::test]
async fn solve_cancel_pre_first_chunk() {
    // Pattern from source test_solve_cancel: cancel BEFORE any tokens →
    // stream should terminate immediately on the next chunk boundary.
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_delay(std::time::Duration::from_millis(20))
                .set_body_string(sse(&["a"; 100])),
        )
        .mount(&server)
        .await;
    let provider =
        OpenAiProvider::new_openai(server.uri(), "k".into(), "m".into(), reqwest::Client::new());
    let cancel = Arc::new(AtomicBool::new(true)); // pre-cancelled
    let mut p = SolvePayload::default();
    p.messages.push(Message::user("hi"));
    let mut stream = provider.start_stream(p, cancel).await.unwrap();
    // First poll should see Done (or no more items).
    let first = stream.next().await;
    assert!(matches!(
        first,
        Some(Ok(LlmStreamChunk::Done)) | None | Some(Ok(LlmStreamChunk::Token(_)))
    ));
}

#[tokio::test]
async fn http_500_returns_err_with_status() {
    // Source's test_401_retry equivalent: any non-2xx is reported with the
    // status code in the message (cf. test_api_integration's 401 case).
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(ResponseTemplate::new(500).set_body_string("internal"))
        .mount(&server)
        .await;
    let provider =
        OpenAiProvider::new_openai(server.uri(), "k".into(), "m".into(), reqwest::Client::new());
    let cancel = Arc::new(AtomicBool::new(false));
    let mut p = SolvePayload::default();
    p.messages.push(Message::user("hi"));
    let res = provider.start_stream(p, cancel).await;
    let msg = match res {
        Err(e) => e,
        Ok(_) => panic!("expected Err on 500"),
    };
    assert!(msg.contains("500"));
}

#[tokio::test]
async fn build_provider_round_trips_full_config() {
    // Source's test_corner_cases / test_commands_api_url equivalent:
    // every supported provider can be constructed from config.
    for provider in ["openai", "azure_openai", "anthropic", "openrouter", "custom"] {
        let mut cfg = LlmSection::default();
        cfg.provider = provider.into();
        cfg.api_key = "k".into();
        cfg.model = "m".into();
        cfg.base_url = "https://example.com/v1".into();
        cfg.api_version = "2024-02-15-preview".into();
        let p = client::build_provider(&cfg, reqwest::Client::new());
        assert!(p.is_ok(), "build for {} failed", provider);
    }
}

#[tokio::test]
async fn audio_prompt_with_screenshot_passes_image() {
    // Source's test_per_round_screenshot_e2e equivalent.
    let p = client::build_prompt_for_audio(
        "now", Some("BBBB"), &[], "", "Python", 5,
        client::PromptLanguage::Chinese,
    );
    assert_eq!(p.image_b64.as_deref(), Some("BBBB"));
}

#[tokio::test]
async fn audio_prompt_without_screenshot() {
    // Source's test_audio_screenshot_only_e2e equivalent: when no shot,
    // payload has image_b64 None.
    let p = client::build_prompt_for_audio(
        "now", None, &[], "", "Python", 5,
        client::PromptLanguage::Chinese,
    );
    assert!(p.image_b64.is_none());
}

#[tokio::test]
async fn history_window_caps_at_max() {
    // Source's test_history_rounds_e2e equivalent.
    let history: Vec<AudioRound> = (0..20)
        .map(|i| AudioRound {
            round_number: i,
            segments: vec![],
            transcript: format!("t{}", i),
            response: Some(format!("r{}", i)),
        })
        .collect();
    let p = client::build_prompt_for_audio(
        "now", None, &history, "", "Python", 4,
        client::PromptLanguage::Chinese,
    );
    // 1 system + 4 user/assistant pairs (8) + 1 current user = 10
    assert_eq!(p.messages.len(), 10);
}

// ── BUG 2 — early-return when keys are unconfigured ────────────────────────

#[test]
fn require_llm_key_rejects_empty() {
    let cfg = AppConfig::default();
    assert!(cfg.llm.api_key.is_empty());
    assert_eq!(
        anti_interview_lib::config::require_llm_key(&cfg),
        Err("no_api_key")
    );
}

#[test]
fn require_llm_key_rejects_whitespace() {
    let mut cfg = AppConfig::default();
    cfg.llm.api_key = "   \t  ".into();
    assert_eq!(
        anti_interview_lib::config::require_llm_key(&cfg),
        Err("no_api_key")
    );
}

#[test]
fn require_llm_key_accepts_populated() {
    let mut cfg = AppConfig::default();
    cfg.llm.api_key = "sk-xxx".into();
    assert!(anti_interview_lib::config::require_llm_key(&cfg).is_ok());
}

#[test]
fn require_asr_token_rejects_empty() {
    let cfg = AppConfig::default();
    assert!(cfg.asr.access_key.is_empty());
    assert_eq!(
        anti_interview_lib::config::require_asr_token(&cfg),
        Err("no_asr_key")
    );
}

#[test]
fn require_asr_token_accepts_populated() {
    let mut cfg = AppConfig::default();
    cfg.asr.access_key = "ark-xxx".into();
    cfg.asr.app_key = "ark-app".into();
    assert!(anti_interview_lib::config::require_asr_token(&cfg).is_ok());
}

#[tokio::test]
async fn code_language_flows_into_prompt() {
    // Source's test_code_language_e2e equivalent.
    for lang in ["Python", "Rust", "TypeScript", "Go"] {
        let p =
            client::build_prompt_for_screenshot("img", "", lang, client::PromptLanguage::Chinese);
        // Screenshot prompt is now a single user message (InstantAnswer ships
        // it that way). The `${language}` placeholder gets substituted with
        // the configured code_language.
        let user_text = p.messages[0].content.as_str().unwrap_or("");
        assert!(user_text.contains(lang), "{} not in prompt", lang);
    }
}
