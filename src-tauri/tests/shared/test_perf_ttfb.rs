//! Phase 3 / T3.8 — TTFB (time-to-first-token) perf budget.
//!
//! SPEC SC-3: ≤8 s from solve start to first streamed token. Source test hit
//! a live server; here we drive the OpenAI provider against a wiremock-served
//! SSE stream with a realistic 100 ms server-side delay and assert TTFB
//! comfortably under budget (2 s) — leaves 6 s for real-world network +
//! model latency.

#![cfg(feature = "shared")]

use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anti_interview_lib::llm::providers::openai::OpenAiProvider;
use anti_interview_lib::llm::{LlmProvider, LlmStreamChunk, Message, SolvePayload};
use futures_util::StreamExt;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const SERVER_DELAY_MS: u64 = 100;
/// Generous budget covering reqwest connect + wiremock dispatch + SSE parse.
/// Production budget is 8 s; we test 2 s to catch a 4× regression.
const TTFB_BUDGET_MS: u128 = 2000;

fn sse(tokens: &[&str]) -> String {
    let mut s = String::new();
    for t in tokens {
        let chunk = serde_json::json!({"choices": [{"delta": {"content": t}}]});
        s.push_str(&format!("data: {}\n\n", chunk));
    }
    s.push_str("data: [DONE]\n\n");
    s
}

fn payload_with_image() -> SolvePayload {
    let mut p = SolvePayload::default();
    p.messages.push(Message::system("you are helpful"));
    p.messages.push(Message::user("solve this"));
    // ~200 KB base64 image to simulate a real screenshot payload.
    p.image_b64 = Some("A".repeat(200_000));
    p
}

#[tokio::test]
async fn ttfb_under_budget_with_realistic_delay() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/event-stream")
                .set_delay(Duration::from_millis(SERVER_DELAY_MS))
                .set_body_string(sse(&["He", "llo", " world"])),
        )
        .mount(&server)
        .await;

    let http = reqwest::Client::new();
    let provider =
        OpenAiProvider::new_openai(server.uri(), "sk".into(), "gpt-5".into(), http);

    let cancel = Arc::new(AtomicBool::new(false));
    let t0 = Instant::now();
    let mut stream = provider
        .start_stream(payload_with_image(), cancel)
        .await
        .expect("stream");

    let first = loop {
        match stream.next().await {
            Some(Ok(LlmStreamChunk::Token(t))) => break t,
            Some(Ok(LlmStreamChunk::Done)) => panic!("Done before any Token"),
            Some(Err(e)) => panic!("stream error: {}", e),
            None => panic!("stream closed before any token"),
        }
    };
    let elapsed = t0.elapsed().as_millis();

    assert_eq!(first, "He");
    assert!(
        elapsed < TTFB_BUDGET_MS,
        "TTFB regression: {} ms exceeds {} ms budget",
        elapsed,
        TTFB_BUDGET_MS
    );
    eprintln!("[ttfb] first token in {} ms (server delay {} ms)", elapsed, SERVER_DELAY_MS);
}

#[tokio::test]
async fn prompt_build_overhead_negligible() {
    use anti_interview_lib::llm::client;
    let t0 = Instant::now();
    let _ = client::build_prompt_for_screenshot(
        &"A".repeat(200_000),
        "use BFS",
        "Python",
        client::PromptLanguage::Chinese,
    );
    let elapsed = t0.elapsed().as_micros();
    assert!(
        elapsed < 50_000,
        "prompt builder overhead {} µs > 50 ms — may slow TTFB on large images",
        elapsed
    );
}
