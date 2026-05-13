//! Phase 3 / T3.5 — OpenRouter wrapper test.

#![cfg(feature = "shared")]

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use anti_interview_lib::llm::providers::openrouter;
use anti_interview_lib::llm::{LlmProvider, LlmStreamChunk, Message, SolvePayload};
use futures_util::StreamExt;
use wiremock::matchers::{header, header_exists, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
async fn openrouter_sends_referer_and_title_headers() {
    let server = MockServer::start().await;
    let body = format!(
        "data: {}\n\ndata: [DONE]\n\n",
        serde_json::json!({"choices":[{"delta":{"content":"hi"}}]})
    );
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .and(header("HTTP-Referer", "https://github.com/AntiInterview"))
        .and(header("X-Title", "AntiInterview"))
        .and(header_exists("authorization"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(body),
        )
        .mount(&server)
        .await;

    let http = reqwest::Client::new();
    // Override base_url to the test server (still uses default referer/title)
    let provider = openrouter::new(
        "or-key".into(),
        "anthropic/claude-opus-4-7".into(),
        Some(server.uri()),
        None,
        http,
    );

    let mut payload = SolvePayload::default();
    payload.messages.push(Message::user("hi"));

    let cancel = Arc::new(AtomicBool::new(false));
    let mut stream = provider.start_stream(payload, cancel).await.expect("stream");
    let first = stream.next().await.unwrap().unwrap();
    assert_eq!(first, LlmStreamChunk::Token("hi".into()));
}

#[tokio::test]
async fn openrouter_custom_referer_override() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .and(header("HTTP-Referer", "https://example.com"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string("data: [DONE]\n\n"),
        )
        .mount(&server)
        .await;

    let http = reqwest::Client::new();
    let provider = openrouter::new(
        "or".into(),
        "m".into(),
        Some(server.uri()),
        Some("https://example.com".into()),
        http,
    );
    let cancel = Arc::new(AtomicBool::new(false));
    let mut stream = provider
        .start_stream(SolvePayload::default(), cancel)
        .await
        .unwrap();
    let first = stream.next().await.unwrap().unwrap();
    assert_eq!(first, LlmStreamChunk::Done);
}

#[test]
fn openrouter_default_constants() {
    assert_eq!(openrouter::DEFAULT_BASE_URL, "https://openrouter.ai/api/v1");
    assert!(openrouter::DEFAULT_REFERER.starts_with("https://"));
}
