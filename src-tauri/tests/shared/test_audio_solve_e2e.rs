//! End-to-end audio → solve regression test.
//!
//! Reproduces the exact Rust pipeline that `audio_toggle` + `audio_solve`
//! exercise at runtime, minus the Tauri/IPC/window layers. Stages:
//!   1. (optional) Live Doubao session: connect, send a few seconds of
//!      synthetic PCM to confirm the ASR side is healthy. Skipped without
//!      Doubao creds.
//!   2. Always-on: build the audio prompt the way `commands.rs::audio_solve`
//!      does, point it at the real Azure Responses deployment, drain the
//!      stream, and assert N>0 tokens plus a final `Done`.
//!
//! The 2026-05-06 regression we're guarding against: live Ctrl+Enter only
//! produced "First chunk for Round 1" and then no more visible output. If
//! Azure consistently streams >0 tokens for the same prompt shape this test
//! sends, then the bug is no longer in the LLM provider or `run_solve_stream`
//! and the next layer (events emit / renderer) is the suspect.
//!
//! Env (Azure):
//!   $env:ANTI_INTERVIEW_LIVE_AZURE_KEY        = "<key>"
//!   $env:ANTI_INTERVIEW_LIVE_AZURE_ENDPOINT   = "https://<resource>.openai.azure.com"
//!   $env:ANTI_INTERVIEW_LIVE_AZURE_DEPLOYMENT = "gpt-5.3-codex"
//!   $env:ANTI_INTERVIEW_LIVE_AZURE_API_VERSION = "2025-04-01-preview"   # optional
//! Env (Doubao, optional ASR leg):
//!   $env:ANTI_INTERVIEW_DOUBAO_APP_KEY     = "<key>"
//!   $env:ANTI_INTERVIEW_DOUBAO_ACCESS_KEY  = "<key>"
//!
//! Run with:
//!   cargo test --features shared --test test_audio_solve_e2e -- --nocapture

#![cfg(feature = "shared")]

use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anti_interview_lib::audio::providers::volcano_ark::VolcanoArkProvider;
use anti_interview_lib::audio::{AsrEvent, AsrLanguage, AsrProvider};
use anti_interview_lib::config::AsrSection;
use anti_interview_lib::llm::client;
use anti_interview_lib::llm::providers::azure_responses::AzureResponsesProvider;
use anti_interview_lib::llm::{LlmProvider, LlmStreamChunk};
use futures_util::StreamExt;

/// The transcript shape that surfaced the regression: a Chinese system-design
/// prompt asking for URL shortener implementation.
const REGRESSION_TRANSCRIPT: &str = "现在我们来做个这个系统设计题目，这个题目就是说如何把一个长链接 URL 转换成一个短链接 URL。";

fn azure_creds() -> Option<(String, String, String, String)> {
    let key = std::env::var("ANTI_INTERVIEW_LIVE_AZURE_KEY").ok()?;
    let endpoint = std::env::var("ANTI_INTERVIEW_LIVE_AZURE_ENDPOINT").ok()?;
    let deployment = std::env::var("ANTI_INTERVIEW_LIVE_AZURE_DEPLOYMENT").ok()?;
    let api_version = std::env::var("ANTI_INTERVIEW_LIVE_AZURE_API_VERSION")
        .unwrap_or_else(|_| "2025-04-01-preview".into());
    if key.is_empty() || endpoint.is_empty() || deployment.is_empty() {
        return None;
    }
    Some((key, endpoint, deployment, api_version))
}

#[tokio::test]
async fn audio_solve_prompt_streams_tokens_against_azure() {
    let Some((key, endpoint, deployment, api_version)) = azure_creds() else {
        eprintln!("ANTI_INTERVIEW_LIVE_AZURE_* not set — skipping");
        return;
    };

    // Match commands.rs::audio_solve: build the same SolvePayload shape.
    let payload = client::build_prompt_for_audio(
        REGRESSION_TRANSCRIPT,
        None,           // no screenshot
        &[],            // no history (first round)
        "",             // no extra hints
        "Python",       // user's configured code language default
        5,              // max_history (irrelevant here, no history)
        client::PromptLanguage::Chinese,
    );
    eprintln!(
        "[e2e] payload messages={} max_tokens={}",
        payload.messages.len(),
        payload.max_tokens
    );

    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(180))
        .build()
        .unwrap();
    let provider = AzureResponsesProvider::new(endpoint, key, deployment.clone(), api_version, http);

    let cancel = Arc::new(AtomicBool::new(false));
    let started = Instant::now();
    let mut stream = provider
        .start_stream(payload, cancel)
        .await
        .expect("start_stream failed");

    let mut first_token_at: Option<u128> = None;
    let mut tokens = 0usize;
    let mut chars = 0usize;
    let mut got_done = false;

    while let Some(item) = stream.next().await {
        match item.expect("stream item err") {
            LlmStreamChunk::Token(t) => {
                if first_token_at.is_none() {
                    first_token_at = Some(started.elapsed().as_millis());
                    eprintln!(
                        "[e2e] first token at {}ms: {:?}",
                        first_token_at.unwrap(),
                        truncate(&t, 80)
                    );
                }
                tokens += 1;
                chars += t.chars().count();
                if tokens % 50 == 0 {
                    eprintln!(
                        "[e2e] streamed {} tokens / {} chars / {}ms elapsed",
                        tokens,
                        chars,
                        started.elapsed().as_millis()
                    );
                }
            }
            LlmStreamChunk::Done => {
                got_done = true;
                break;
            }
        }
    }

    let total_ms = started.elapsed().as_millis();
    eprintln!(
        "[e2e] FINAL deployment={} TTFB={:?}ms total={}ms tokens={} chars={} got_done={}",
        deployment, first_token_at, total_ms, tokens, chars, got_done
    );

    // Failure mode the user observed: only 1 token then nothing. We require
    // strictly more than that to prove the stream isn't being cut off after
    // the first chunk for this prompt shape.
    assert!(
        got_done,
        "stream never finished with Done — solve hung after {} tokens",
        tokens
    );
    assert!(
        tokens > 1,
        "stream produced {} token(s) — same failure mode as live Ctrl+Enter (only 1 chunk visible)",
        tokens
    );
    assert!(chars > 20, "response too short ({} chars) — model not producing meaningful output", chars);
}

/// Optional Doubao smoke: confirm the ASR side hasn't regressed. Sends 1 s of
/// silence + a short PCM sweep, asserts no error event during the first 3 s.
#[tokio::test]
async fn doubao_asr_smoke_no_error_on_silence_then_tone() {
    let Ok(app_key) = std::env::var("ANTI_INTERVIEW_DOUBAO_APP_KEY") else {
        eprintln!("ANTI_INTERVIEW_DOUBAO_APP_KEY not set — skipping");
        return;
    };
    let Ok(access_key) = std::env::var("ANTI_INTERVIEW_DOUBAO_ACCESS_KEY") else {
        eprintln!("ANTI_INTERVIEW_DOUBAO_ACCESS_KEY not set — skipping");
        return;
    };

    let mut cfg = AsrSection::default();
    cfg.app_key = app_key;
    cfg.access_key = access_key;
    cfg.language = "zh-CN".into();

    let provider = VolcanoArkProvider::from_config(&cfg).expect("provider build");
    let mut session = provider
        .connect(AsrLanguage::ZhCn)
        .await
        .expect("doubao connect");

    // 1 s silence (16 kHz mono), split into 5 chunks of 200 ms.
    let silent = vec![0i16; 3200];
    for _ in 0..5 {
        session.send_pcm(&silent).await.expect("send silent");
    }

    // 1 s of a 440 Hz sine wave at low amplitude (smoke "real audio" path).
    let mut tone = Vec::with_capacity(16_000);
    for i in 0..16_000 {
        let phase = (i as f64) * 2.0 * std::f64::consts::PI * 440.0 / 16_000.0;
        tone.push((phase.sin() * 4000.0) as i16);
    }
    for chunk in tone.chunks(3200) {
        session.send_pcm(chunk).await.expect("send tone");
    }

    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        match tokio::time::timeout(remaining, session.recv_event()).await {
            Ok(Some(AsrEvent::Error(e))) => panic!("Doubao Error event during smoke: {e}"),
            Ok(Some(other)) => eprintln!("[e2e doubao] event: {other:?}"),
            Ok(None) | Err(_) => break,
        }
    }
    session.close().await;
}

fn truncate(s: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i >= max_chars {
            out.push('…');
            break;
        }
        out.push(c);
    }
    out
}
