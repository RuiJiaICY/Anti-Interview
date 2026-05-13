//! T1 component test for the `e2e::` harness module.
//!
//! These tests do NOT spawn a Tauri app — they exercise the `mock_llm` and
//! `mock_asr` modules directly. The goal is to prove:
//!
//!   * Installing a scripted token sequence and resolving it via
//!     `e2e::mock_llm()` produces the same `Box<dyn LlmProvider>`-shaped
//!     stream that `client::build_provider` would have produced.
//!   * `start_stream` honours the `cancel` flag at every step.
//!   * The captured payload returned by `e2e_get_captured_llm_call` reflects
//!     what the production code path passed in.
//!   * The mock ASR session forwards PCM into the observed counter and
//!     drains scripted events in order.
//!
//! Real desktop-runtime E2E coverage of these flows lives at
//! `src-ui/tests/runtime/windows/capture-solve.spec.ts` (Windows) and is
//! TODO for macOS.

#![cfg(feature = "e2e-harness")]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use anti_interview_lib::audio::{AsrEvent, AsrLanguage};
use anti_interview_lib::e2e;
use anti_interview_lib::e2e::mock_asr::MockAsrStep;
use anti_interview_lib::e2e::mock_llm::MockLlmStep;
use anti_interview_lib::llm::{LlmStreamChunk, Message, SolvePayload};
use futures_util::StreamExt;
use tokio::sync::Mutex;

// The mock provider lives in a process-wide OnceCell, so concurrent tests
// would race over the scripted step queue. Serialize them through a single
// tokio mutex held for the duration of each test.
static SERIAL: Mutex<()> = Mutex::const_new(());

#[tokio::test]
async fn mock_llm_streams_tokens_in_scripted_order() {
    let _g = SERIAL.lock().await;
    e2e::mock_llm::install(vec![
        MockLlmStep::Token { text: "alpha".into(), delay_ms: 0 },
        MockLlmStep::Token { text: "beta".into(), delay_ms: 0 },
        MockLlmStep::Done { delay_ms: 0 },
    ])
    .await;
    e2e::mock_llm::reset_captured_call().await;

    let provider = e2e::mock_llm().expect("mock should be installed");
    let payload = SolvePayload {
        messages: vec![Message::user("hello")],
        image_b64: Some("ZmFrZQ==".into()),
        code_language: "Rust".into(),
        max_tokens: 256,
        temperature: 0.2,
    };
    let cancel = Arc::new(AtomicBool::new(false));
    let mut stream = provider.start_stream(payload, cancel).await.expect("start_stream");

    let mut tokens = Vec::new();
    let mut got_done = false;
    while let Some(item) = stream.next().await {
        match item.expect("scripted stream should not error") {
            LlmStreamChunk::Token(t) => tokens.push(t),
            LlmStreamChunk::Done => {
                got_done = true;
                break;
            }
        }
    }
    assert_eq!(tokens, vec!["alpha".to_string(), "beta".to_string()]);
    assert!(got_done, "scripted stream must terminate with Done");

    let captured = e2e::mock_llm::captured_call().await.expect("payload captured");
    assert!(captured.image_b64_present);
    assert_eq!(captured.code_language, "Rust");
    assert!(captured.messages_json.contains("hello"));
}

#[tokio::test]
async fn mock_llm_cancel_short_circuits_stream() {
    let _g = SERIAL.lock().await;
    e2e::mock_llm::install(vec![
        MockLlmStep::Token { text: "x".into(), delay_ms: 0 },
        MockLlmStep::Token { text: "y".into(), delay_ms: 50 },
        MockLlmStep::Token { text: "z".into(), delay_ms: 50 },
        MockLlmStep::Done { delay_ms: 0 },
    ])
    .await;

    let provider = e2e::mock_llm().expect("mock installed");
    let cancel = Arc::new(AtomicBool::new(false));
    let mut stream = provider
        .start_stream(SolvePayload::default(), cancel.clone())
        .await
        .expect("start_stream");

    let first = stream.next().await.expect("at least one token");
    assert!(matches!(first.expect("ok"), LlmStreamChunk::Token(t) if t == "x"));

    cancel.store(true, Ordering::SeqCst);
    // Once cancel flips, the unfold sees it on the next poll and ends the stream.
    let next = stream.next().await;
    assert!(next.is_none(), "stream must end after cancel; got {next:?}");
}

#[tokio::test]
async fn mock_llm_emits_scripted_error_mid_stream() {
    let _g = SERIAL.lock().await;
    e2e::mock_llm::install(vec![
        MockLlmStep::Token { text: "first".into(), delay_ms: 0 },
        MockLlmStep::Error {
            message: "synthetic provider error".into(),
            delay_ms: 0,
        },
    ])
    .await;

    let provider = e2e::mock_llm().expect("mock installed");
    let mut stream = provider
        .start_stream(SolvePayload::default(), Arc::new(AtomicBool::new(false)))
        .await
        .expect("start_stream");

    let mut saw_token = false;
    let mut saw_error = false;
    while let Some(item) = stream.next().await {
        match item {
            Ok(LlmStreamChunk::Token(_)) => saw_token = true,
            Ok(LlmStreamChunk::Done) => break,
            Err(e) => {
                assert_eq!(e, "synthetic provider error");
                saw_error = true;
                break;
            }
        }
    }
    assert!(saw_token, "should see the prefix token before the error");
    assert!(saw_error, "scripted error must surface as Err");
}

#[tokio::test]
async fn mock_llm_truncate_ends_stream_without_done() {
    let _g = SERIAL.lock().await;
    e2e::mock_llm::install(vec![
        MockLlmStep::Token { text: "partial".into(), delay_ms: 0 },
        MockLlmStep::Truncate { delay_ms: 0 },
    ])
    .await;

    let provider = e2e::mock_llm().expect("mock installed");
    let mut stream = provider
        .start_stream(SolvePayload::default(), Arc::new(AtomicBool::new(false)))
        .await
        .expect("start_stream");

    let first = stream.next().await.expect("first item");
    assert!(matches!(first.expect("ok"), LlmStreamChunk::Token(t) if t == "partial"));

    // Stream ends here — frontend observes end-of-stream WITHOUT a Done frame,
    // mirroring a server-side mid-response close.
    assert!(stream.next().await.is_none(), "truncate must end stream without Done");
}

#[tokio::test]
async fn mock_llm_timeout_hangs_until_cancel() {
    let _g = SERIAL.lock().await;
    e2e::mock_llm::install(vec![
        MockLlmStep::Token { text: "before-hang".into(), delay_ms: 0 },
        MockLlmStep::Timeout { delay_ms: 0 },
    ])
    .await;

    let provider = e2e::mock_llm().expect("mock installed");
    let cancel = Arc::new(AtomicBool::new(false));
    let mut stream = provider
        .start_stream(SolvePayload::default(), cancel.clone())
        .await
        .expect("start_stream");

    let first = stream.next().await.expect("at least one token before hang");
    assert!(matches!(first.expect("ok"), LlmStreamChunk::Token(_)));

    // The next poll would hang forever — race a timeout against it to prove
    // the stream does not yield further items until we cancel.
    let next_fut = stream.next();
    let race = tokio::time::timeout(std::time::Duration::from_millis(400), next_fut).await;
    assert!(race.is_err(), "stream must hang while no cancel signal");

    // Flip cancel — next poll should return None (stream closed by harness).
    cancel.store(true, Ordering::SeqCst);
    let after_cancel =
        tokio::time::timeout(std::time::Duration::from_millis(500), stream.next()).await;
    let after_cancel = after_cancel.expect("must un-hang within 500ms after cancel");
    assert!(after_cancel.is_none(), "stream must end after cancel; got {after_cancel:?}");
}

#[tokio::test]
async fn mock_asr_session_drains_scripted_events_and_observes_pcm() {
    let _g = SERIAL.lock().await;
    e2e::mock_asr::install(vec![
        MockAsrStep::Partial { text: "hel".into(), delay_ms: 0 },
        MockAsrStep::Final { text: "hello".into(), delay_ms: 0 },
        MockAsrStep::Closed { delay_ms: 0 },
    ])
    .await;
    e2e::mock_asr::reset_observed_pcm().await;

    let provider = e2e::mock_asr().expect("mock should be installed");
    let mut session = provider.connect(AsrLanguage::ZhCn).await.expect("connect");

    // Push a PCM chunk into the mock's observed buffer.
    let pcm: Vec<i16> = (0..3200_i16).collect();
    session.send_pcm(&pcm).await.expect("send_pcm");

    // Drain the scripted events.
    let mut events = Vec::new();
    while let Some(evt) = session.recv_event().await {
        let stop = matches!(evt, AsrEvent::Closed);
        events.push(evt);
        if stop {
            break;
        }
    }

    assert!(matches!(events[0], AsrEvent::Partial(_)), "first event partial");
    assert!(matches!(events[1], AsrEvent::Final(_)), "second event final");
    assert!(matches!(events[2], AsrEvent::Closed), "third event closed");

    // PCM must have flowed through.
    let observed = e2e::mock_asr::observed_pcm_sample_count().await;
    assert_eq!(observed, 3200, "all 3200 samples should be observed");
}
