//! Live ASR smoke against an external proxy that speaks the simple
//! "JSON config + raw PCM binary frames + JSON transcript" protocol.
//! Endpoint and session_id both supplied via env so this file ships
//! zero internal URLs.
//!
//! Run with:
//!   $env:ANTI_INTERVIEW_LIVE_ASR_BASE = "<wss://your-proxy/path>"
//!   $env:ANTI_INTERVIEW_LIVE_ASR_SESSION = "<session_id>"
//!   cargo test --features shared --test test_live_asr -- --nocapture

#![cfg(feature = "shared")]

use std::time::Duration;

use anti_interview_lib::audio::providers::volcano_ark::VolcanoArkProvider;
use anti_interview_lib::audio::{AsrLanguage, AsrProvider};
use anti_interview_lib::config::AsrSection;

#[tokio::test]
async fn live_asr_handshake_and_silent_send() {
    let Some(session) = std::env::var("ANTI_INTERVIEW_LIVE_ASR_SESSION").ok() else {
        eprintln!("ANTI_INTERVIEW_LIVE_ASR_SESSION not set — skipping");
        return;
    };
    let Some(base_ws) = std::env::var("ANTI_INTERVIEW_LIVE_ASR_BASE").ok() else {
        eprintln!("ANTI_INTERVIEW_LIVE_ASR_BASE not set — skipping");
        return;
    };

    let mut cfg = AsrSection::default();
    cfg.ws_url = format!(
        "{}?session={}",
        base_ws.trim_end_matches('?'),
        urlencoding_minimal(&session)
    );
    cfg.language = "zh-CN".into();

    let provider = VolcanoArkProvider::from_config(&cfg)
        .expect("VolcanoArkProvider::from_config failed");
    let mut session = provider
        .connect(AsrLanguage::ZhCn)
        .await
        .expect("connect failed — auth-service may be down or session expired");

    // Send 1 second of silence (16 kHz mono i16 → 16000 samples) split into
    // 5 chunks of 200 ms (3200 samples each).
    let silent_chunk: Vec<i16> = vec![0; 3200];
    for _ in 0..5 {
        session.send_pcm(&silent_chunk).await.expect("send_pcm");
    }

    // Wait briefly for server to respond (silence won't yield text but the
    // connection should remain healthy + may emit a Closed event on idle).
    let recv = tokio::time::timeout(Duration::from_secs(3), session.recv_event()).await;
    eprintln!("[live asr] recv after 3s: {:?}", recv);
    // Don't assert on recv outcome — silence has no transcript. The success
    // criterion is reaching this point without WS error during handshake +
    // 5 binary frame sends.

    session.close().await;
}

fn urlencoding_minimal(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | '~') {
            out.push(ch);
        } else {
            for byte in ch.to_string().as_bytes() {
                out.push_str(&format!("%{:02X}", byte));
            }
        }
    }
    out
}
