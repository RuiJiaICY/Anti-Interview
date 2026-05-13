//! Live LLM smoke against a real provider — gated on env var presence so
//! it's a no-op in CI/dev without credentials. Endpoint, model, and key
//! all come from env so this file ships no third-party URLs.
//!
//! Run with:
//!   $env:ANTI_INTERVIEW_LIVE_LLM_KEY = "<key>"
//!   $env:ANTI_INTERVIEW_LIVE_LLM_BASE = "<your /v1 base url>"
//!   $env:ANTI_INTERVIEW_LIVE_LLM_MODEL = "<your model name>"
//!   cargo test --features shared --test test_live_llm -- --nocapture

#![cfg(feature = "shared")]

use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Instant;

use anti_interview_lib::llm::providers::openai::OpenAiProvider;
use anti_interview_lib::llm::{LlmProvider, LlmStreamChunk, Message, SolvePayload};
use futures_util::StreamExt;

fn live_creds() -> Option<(String, String, String)> {
    let key = std::env::var("ANTI_INTERVIEW_LIVE_LLM_KEY").ok()?;
    let base = std::env::var("ANTI_INTERVIEW_LIVE_LLM_BASE").ok()?;
    let model = std::env::var("ANTI_INTERVIEW_LIVE_LLM_MODEL").ok()?;
    if key.is_empty() {
        None
    } else {
        Some((key, base, model))
    }
}

#[tokio::test]
async fn live_doubao_streams_tokens() {
    let Some((key, base, model)) = live_creds() else {
        eprintln!("ANTI_INTERVIEW_LIVE_LLM_* env vars not set — skipping live test");
        return;
    };

    let http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(60))
        .build()
        .unwrap();
    let provider = OpenAiProvider::new_openai(base, key, model.clone(), http);

    let mut payload = SolvePayload::default();
    payload.messages.push(Message::system(
        "You are a terse code reviewer. Reply with exactly one sentence.",
    ));
    payload.messages.push(Message::user(
        "What is 2+2? Answer in 5 words or fewer.",
    ));
    payload.max_tokens = 64;

    let cancel = Arc::new(AtomicBool::new(false));
    let started = Instant::now();
    let mut stream = provider
        .start_stream(payload, cancel)
        .await
        .expect("start_stream failed — check ANTI_INTERVIEW_LIVE_LLM_BASE / model name");

    let mut first_token_at: Option<u128> = None;
    let mut full = String::new();
    let mut got_done = false;
    let mut tokens = 0usize;

    while let Some(item) = stream.next().await {
        match item.expect("stream item err") {
            LlmStreamChunk::Token(t) => {
                if first_token_at.is_none() {
                    first_token_at = Some(started.elapsed().as_millis());
                }
                tokens += 1;
                full.push_str(&t);
            }
            LlmStreamChunk::Done => {
                got_done = true;
                break;
            }
        }
    }

    let total = started.elapsed().as_millis();
    eprintln!(
        "[live llm] model={} TTFB={:?}ms total={}ms tokens={} text={:?}",
        model, first_token_at, total, tokens, full
    );

    assert!(got_done, "stream never finished with Done");
    assert!(tokens > 0, "no tokens received");
    assert!(!full.is_empty(), "empty response body");
    if let Some(ttfb) = first_token_at {
        assert!(
            ttfb < 8000,
            "TTFB {} ms exceeds SC-3 budget of 8000 ms",
            ttfb
        );
    }
}

/// Live Azure OpenAI Responses API smoke (gpt-5.3-codex) — gated on env.
#[tokio::test]
async fn live_azure_responses_streams_tokens() {
    let Some(key) = std::env::var("ANTI_INTERVIEW_LIVE_AZURE_KEY").ok() else {
        eprintln!("ANTI_INTERVIEW_LIVE_AZURE_* not set — skipping");
        return;
    };
    let endpoint = std::env::var("ANTI_INTERVIEW_LIVE_AZURE_ENDPOINT")
        .unwrap_or_else(|_| String::new());
    let deployment = std::env::var("ANTI_INTERVIEW_LIVE_AZURE_DEPLOYMENT")
        .unwrap_or_else(|_| String::new());
    let api_version = std::env::var("ANTI_INTERVIEW_LIVE_AZURE_API_VERSION")
        .unwrap_or_else(|_| "2025-04-01-preview".into());
    if endpoint.is_empty() || deployment.is_empty() {
        eprintln!("AZURE endpoint/deployment empty — skipping");
        return;
    }

    use anti_interview_lib::llm::providers::azure_responses::AzureResponsesProvider;
    let http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(120))
        .build()
        .unwrap();
    let provider = AzureResponsesProvider::new(endpoint, key, deployment.clone(), api_version, http);

    let mut payload = SolvePayload::default();
    payload.messages.push(Message::system(
        "You are a terse code reviewer. Reply with exactly one sentence.",
    ));
    payload.messages.push(Message::user(
        "What is 2+2? Answer in 5 words or fewer.",
    ));
    payload.max_tokens = 64;

    let cancel = Arc::new(AtomicBool::new(false));
    let started = Instant::now();
    let mut stream = provider
        .start_stream(payload, cancel)
        .await
        .expect("start_stream failed");

    let mut first_token_at: Option<u128> = None;
    let mut full = String::new();
    let mut tokens = 0usize;
    let mut got_done = false;
    while let Some(item) = stream.next().await {
        match item.expect("item err") {
            LlmStreamChunk::Token(t) => {
                if first_token_at.is_none() {
                    first_token_at = Some(started.elapsed().as_millis());
                }
                tokens += 1;
                full.push_str(&t);
            }
            LlmStreamChunk::Done => {
                got_done = true;
                break;
            }
        }
    }
    eprintln!(
        "[live azure responses] deployment={} TTFB={:?}ms tokens={} text={:?}",
        deployment, first_token_at, tokens, full
    );
    assert!(got_done, "stream never finished");
    assert!(tokens > 0, "no tokens received");
    if let Some(ttfb) = first_token_at {
        assert!(ttfb < 8000, "TTFB {} ms exceeds SC-3 budget", ttfb);
    }
}
