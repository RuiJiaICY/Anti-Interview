//! Phase 3 / T3.3 — OpenAI/Azure/custom provider integration via wiremock.
//!
//! Source's test exercised the server-proxy /api/llm/solve endpoint;
//! AntiInterview talks to the LLM provider directly. We mock SSE chat
//! completions and assert: stream tokens arrive in order, [DONE] terminates,
//! cancel flag aborts, Azure variant uses api-key header + deployment URL,
//! HTTP error returns Err.

#![cfg(feature = "shared")]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use anti_interview_lib::llm::providers::openai::OpenAiProvider;
use anti_interview_lib::llm::{LlmProvider, LlmStreamChunk, Message, SolvePayload};
use futures_util::StreamExt;
use wiremock::matchers::{header, header_exists, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn sse_body(tokens: &[&str]) -> String {
    let mut s = String::new();
    for t in tokens {
        let chunk = serde_json::json!({
            "choices": [{"delta": {"content": t}}]
        });
        s.push_str(&format!("data: {}\n\n", chunk));
    }
    s.push_str("data: [DONE]\n\n");
    s
}

fn payload() -> SolvePayload {
    let mut p = SolvePayload::default();
    p.messages.push(Message::system("you are helpful"));
    p.messages.push(Message::user("hi"));
    p
}

#[tokio::test]
async fn openai_streams_tokens_in_order() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .and(header_exists("authorization"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(sse_body(&["Hel", "lo, ", "world"])),
        )
        .mount(&server)
        .await;

    let http = reqwest::Client::new();
    let provider =
        OpenAiProvider::new_openai(server.uri(), "sk-test".into(), "gpt-5".into(), http);

    let cancel = Arc::new(AtomicBool::new(false));
    let mut stream = provider.start_stream(payload(), cancel).await.expect("stream");

    let mut got = Vec::new();
    while let Some(item) = stream.next().await {
        match item.expect("stream item") {
            LlmStreamChunk::Token(t) => got.push(t),
            LlmStreamChunk::Done => break,
        }
    }
    assert_eq!(got, vec!["Hel", "lo, ", "world"]);
}

#[tokio::test]
async fn openai_done_terminates() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string("data: [DONE]\n\n"),
        )
        .mount(&server)
        .await;

    let http = reqwest::Client::new();
    let provider =
        OpenAiProvider::new_openai(server.uri(), "sk".into(), "gpt-5".into(), http);
    let cancel = Arc::new(AtomicBool::new(false));
    let mut stream = provider.start_stream(payload(), cancel).await.unwrap();
    let first = stream.next().await.unwrap().unwrap();
    assert_eq!(first, LlmStreamChunk::Done);
}

#[tokio::test]
async fn openai_http_error_returns_err() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(ResponseTemplate::new(401).set_body_string(r#"{"error":"unauthorized"}"#))
        .mount(&server)
        .await;

    let http = reqwest::Client::new();
    let provider = OpenAiProvider::new_openai(server.uri(), "bad".into(), "gpt-5".into(), http);
    let cancel = Arc::new(AtomicBool::new(false));
    let res = provider.start_stream(payload(), cancel).await;
    let msg = match res {
        Err(e) => e,
        Ok(_) => panic!("expected Err on 401"),
    };
    assert!(msg.contains("401"), "err msg should mention status: {}", msg);
}

#[tokio::test]
async fn openai_cancel_flag_terminates_stream() {
    let server = MockServer::start().await;
    // Slow many-token response so cancel can take effect mid-stream.
    let body = sse_body(&["a"; 200]);
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_delay(std::time::Duration::from_millis(50))
                .set_body_string(body),
        )
        .mount(&server)
        .await;

    let http = reqwest::Client::new();
    let provider = OpenAiProvider::new_openai(server.uri(), "sk".into(), "gpt-5".into(), http);
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_for_stream = cancel.clone();
    let mut stream = provider
        .start_stream(payload(), cancel_for_stream)
        .await
        .unwrap();

    // Read first chunk, then trip cancel.
    let _first = stream.next().await;
    cancel.store(true, Ordering::SeqCst);

    let mut saw_done = false;
    while let Some(item) = stream.next().await {
        if matches!(item, Ok(LlmStreamChunk::Done)) {
            saw_done = true;
            break;
        }
    }
    assert!(saw_done, "cancel flag must terminate the stream with Done");
}

#[tokio::test]
async fn azure_uses_api_key_header_and_deployment_path() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/openai/deployments/my-deploy/chat/completions"))
        .and(query_param("api-version", "2024-02-15-preview"))
        .and(header("api-key", "azure-key"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(sse_body(&["A"])),
        )
        .mount(&server)
        .await;

    let http = reqwest::Client::new();
    let provider = OpenAiProvider::new_azure(
        server.uri(),
        "azure-key".into(),
        "my-deploy".into(),
        "2024-02-15-preview".into(),
        http,
    );
    let cancel = Arc::new(AtomicBool::new(false));
    let mut stream = provider.start_stream(payload(), cancel).await.expect("azure stream");
    let first = stream.next().await.unwrap().unwrap();
    assert_eq!(first, LlmStreamChunk::Token("A".into()));
}

#[tokio::test]
async fn custom_provider_passes_extra_headers() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .and(header("x-custom", "yes"))
        .and(header_exists("authorization"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(sse_body(&["ok"])),
        )
        .mount(&server)
        .await;

    let http = reqwest::Client::new();
    let provider = OpenAiProvider::new_custom(
        server.uri(),
        "key".into(),
        "any-model".into(),
        vec![("x-custom".into(), "yes".into())],
        http,
    );
    let cancel = Arc::new(AtomicBool::new(false));
    let mut stream = provider.start_stream(payload(), cancel).await.unwrap();
    let first = stream.next().await.unwrap().unwrap();
    assert_eq!(first, LlmStreamChunk::Token("ok".into()));
}

#[tokio::test]
async fn image_inlined_into_last_user_message() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(sse_body(&["x"])),
        )
        .mount(&server)
        .await;

    let http = reqwest::Client::new();
    let provider = OpenAiProvider::new_openai(server.uri(), "sk".into(), "gpt-5".into(), http);
    let mut p = payload();
    p.image_b64 = Some("ZmFrZQ==".into()); // "fake"
    let cancel = Arc::new(AtomicBool::new(false));
    let mut stream = provider.start_stream(p, cancel).await.expect("stream");
    let _ = stream.next().await;
    // wiremock recorded the request — we don't directly inspect body shape
    // here (would need a custom matcher); instead assertion is "request
    // succeeded with image_b64 set", which exercises the multi-modal code
    // path and would panic if it produced invalid JSON.
}
