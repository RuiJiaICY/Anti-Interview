//! Phase 3 / T3.4 — Anthropic provider integration via wiremock.

#![cfg(feature = "shared")]

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use anti_interview_lib::llm::providers::anthropic::AnthropicProvider;
use anti_interview_lib::llm::{LlmProvider, LlmStreamChunk, Message, SolvePayload};
use futures_util::StreamExt;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn sse_anthropic(tokens: &[&str]) -> String {
    let mut s = String::new();
    s.push_str("event: message_start\ndata: {\"type\":\"message_start\",\"message\":{}}\n\n");
    s.push_str("event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n");
    for t in tokens {
        let body = serde_json::json!({
            "type": "content_block_delta",
            "index": 0,
            "delta": {"type": "text_delta", "text": t}
        });
        s.push_str(&format!("event: content_block_delta\ndata: {}\n\n", body));
    }
    s.push_str("event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":0}\n\n");
    s.push_str("event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n");
    s
}

fn payload() -> SolvePayload {
    let mut p = SolvePayload::default();
    p.messages.push(Message::system("you are helpful"));
    p.messages.push(Message::user("hi"));
    p
}

#[tokio::test]
async fn anthropic_streams_tokens_in_order() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .and(header("x-api-key", "claude-key"))
        .and(header("anthropic-version", "2023-06-01"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(sse_anthropic(&["Hel", "lo"])),
        )
        .mount(&server)
        .await;

    let http = reqwest::Client::new();
    let provider = AnthropicProvider::new(
        server.uri(),
        "claude-key".into(),
        "claude-opus-4-7".into(),
        http,
    );
    let cancel = Arc::new(AtomicBool::new(false));
    let mut stream = provider.start_stream(payload(), cancel).await.expect("stream");

    let mut got = Vec::new();
    while let Some(item) = stream.next().await {
        match item.expect("item") {
            LlmStreamChunk::Token(t) => got.push(t),
            LlmStreamChunk::Done => break,
        }
    }
    assert_eq!(got, vec!["Hel", "lo"]);
}

#[tokio::test]
async fn anthropic_message_stop_terminates() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string("event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n"),
        )
        .mount(&server)
        .await;
    let http = reqwest::Client::new();
    let provider = AnthropicProvider::new(server.uri(), "k".into(), "m".into(), http);
    let cancel = Arc::new(AtomicBool::new(false));
    let mut stream = provider.start_stream(payload(), cancel).await.unwrap();
    let first = stream.next().await.unwrap().unwrap();
    assert_eq!(first, LlmStreamChunk::Done);
}

#[tokio::test]
async fn anthropic_http_error_returns_err() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(ResponseTemplate::new(400).set_body_string(r#"{"error":"bad_request"}"#))
        .mount(&server)
        .await;
    let http = reqwest::Client::new();
    let provider = AnthropicProvider::new(server.uri(), "k".into(), "m".into(), http);
    let cancel = Arc::new(AtomicBool::new(false));
    let res = provider.start_stream(payload(), cancel).await;
    let msg = match res {
        Err(e) => e,
        Ok(_) => panic!("expected Err on 400"),
    };
    assert!(msg.contains("400"), "err msg: {}", msg);
}

#[tokio::test]
async fn anthropic_ignores_unknown_events() {
    let server = MockServer::start().await;
    let body = "event: ping\ndata: {\"type\":\"ping\"}\n\n\
                event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"x\"}}\n\n\
                event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n";
    Mock::given(method("POST"))
        .and(path("/v1/messages"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_body_string(body),
        )
        .mount(&server)
        .await;
    let http = reqwest::Client::new();
    let provider = AnthropicProvider::new(server.uri(), "k".into(), "m".into(), http);
    let cancel = Arc::new(AtomicBool::new(false));
    let mut stream = provider.start_stream(payload(), cancel).await.unwrap();
    let mut tokens = Vec::new();
    while let Some(item) = stream.next().await {
        match item.unwrap() {
            LlmStreamChunk::Token(t) => tokens.push(t),
            LlmStreamChunk::Done => break,
        }
    }
    assert_eq!(tokens, vec!["x"]);
}
