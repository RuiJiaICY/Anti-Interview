//! Live ASR smoke against the real Volcano Doubao SAUC bigmodel endpoint.
//!
//! Asserts that `VolcanoArkProvider` can:
//!   1. Open the WSS handshake against `wss://openspeech.bytedance.com/api/v3/sauc/bigmodel_async`
//!      using the four `X-Api-*` headers (NOT Bearer auth).
//!   2. Send the binary FULL_CLIENT_REQUEST and AUDIO_ONLY_REQUEST frames per
//!      the Doubao protocol (header(4) + size(4) + payload, big-endian).
//!   3. Parse the binary FULL_SERVER_RESPONSE frames back into AsrEvent.
//!
//! This test is the regression contract for the protocol port. Pre-port the
//! current impl sends `Authorization: Bearer ...` + JSON text frames, which
//! Doubao rejects → handshake or first-frame error. Post-port it should
//! handshake cleanly and survive 1 s of silence without an Error event.
//!
//! Run with:
//!   $env:ANTI_INTERVIEW_DOUBAO_APP_KEY    = "<appKey>"
//!   $env:ANTI_INTERVIEW_DOUBAO_ACCESS_KEY = "<accessKey>"
//!   cargo test --features shared --test test_doubao_live -- --nocapture
//!
//! Optional overrides:
//!   ANTI_INTERVIEW_DOUBAO_RESOURCE_ID  (default: volc.bigasr.sauc.duration)
//!   ANTI_INTERVIEW_DOUBAO_WS_URL       (default: wss://openspeech.bytedance.com/api/v3/sauc/bigmodel_async)

#![cfg(feature = "shared")]

use std::time::Duration;

use anti_interview_lib::audio::providers::volcano_ark::VolcanoArkProvider;
use anti_interview_lib::audio::{AsrEvent, AsrLanguage, AsrProvider};
use anti_interview_lib::config::AsrSection;

const DEFAULT_WS_URL: &str = "wss://openspeech.bytedance.com/api/v3/sauc/bigmodel_async";
const DEFAULT_RESOURCE_ID: &str = "volc.bigasr.sauc.duration";

#[tokio::test]
async fn doubao_live_handshake_succeeds_and_silent_send_does_not_error() {
    let Ok(app_key) = std::env::var("ANTI_INTERVIEW_DOUBAO_APP_KEY") else {
        eprintln!("ANTI_INTERVIEW_DOUBAO_APP_KEY not set — skipping");
        return;
    };
    let Ok(access_key) = std::env::var("ANTI_INTERVIEW_DOUBAO_ACCESS_KEY") else {
        eprintln!("ANTI_INTERVIEW_DOUBAO_ACCESS_KEY not set — skipping");
        return;
    };
    let resource_id = std::env::var("ANTI_INTERVIEW_DOUBAO_RESOURCE_ID")
        .unwrap_or_else(|_| DEFAULT_RESOURCE_ID.into());
    let ws_url =
        std::env::var("ANTI_INTERVIEW_DOUBAO_WS_URL").unwrap_or_else(|_| DEFAULT_WS_URL.into());

    let mut cfg = AsrSection::default();
    cfg.ws_url = ws_url;
    cfg.app_key = app_key;
    cfg.access_key = access_key;
    cfg.resource_id = resource_id;
    cfg.language = "zh-CN".into();

    let provider =
        VolcanoArkProvider::from_config(&cfg).expect("VolcanoArkProvider::from_config failed");
    let mut session = provider
        .connect(AsrLanguage::ZhCn)
        .await
        .expect("WS handshake to Doubao failed — wrong headers, wrong URL, or bad creds");

    // Send 1 second of silence (16 kHz mono i16 → 16000 samples) split into
    // 5 chunks of 200 ms (3200 samples each).
    let silent_chunk: Vec<i16> = vec![0; 3200];
    for _ in 0..5 {
        session.send_pcm(&silent_chunk).await.expect("send_pcm");
    }

    // Drain events for up to 3 s. Either we get a Server Response (silence
    // typically yields an empty result) or nothing — but we must NOT receive
    // an Error event. An Error within the first 3 s indicates the protocol
    // wire format is wrong (e.g. server can't parse our frame).
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        match tokio::time::timeout(remaining, session.recv_event()).await {
            Ok(Some(AsrEvent::Error(e))) => panic!("ASR returned Error during silence: {e}"),
            Ok(Some(other)) => eprintln!("[doubao live] event: {other:?}"),
            Ok(None) | Err(_) => break,
        }
    }

    session.close().await;
}
