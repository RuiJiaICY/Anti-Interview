//! Injectable mock LLM provider.
//!
//! The harness driver calls `set_mock_llm_provider` over IPC with a script of
//! tokens to emit (and optional delays / errors). `solve` / `audio_solve`
//! consult `mock_llm()` first; if a mock is installed they use it instead of
//! `client::build_provider`. Production code path is unchanged.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use futures_util::stream;
use once_cell::sync::OnceCell;
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use crate::llm::{ChunkStream, LlmProvider, LlmStreamChunk, SolvePayload};

/// Single step in a scripted mock stream. Tagged enum so the harness driver
/// can build complex flows (token bursts, mid-stream errors, slow streams,
/// timeouts, ungraceful truncation) by pushing a JSON array of these.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MockLlmStep {
    /// Emit a token chunk after `delay_ms` of sleep.
    Token { text: String, delay_ms: u64 },
    /// Emit a stream-level error (provider returns Err mid-stream).
    Error { message: String, delay_ms: u64 },
    /// Emit `LlmStreamChunk::Done` and close the stream cleanly.
    Done { delay_ms: u64 },
    /// Sleep then end the stream without emitting Done or Error — simulates
    /// a server that closes the connection mid-stream. Frontend should
    /// observe the stream ending without a Done frame.
    Truncate { delay_ms: u64 },
    /// Sleep `delay_ms` then hang the stream indefinitely (polls the cancel
    /// flag every 100 ms). Simulates a stalled LLM. The harness MUST call
    /// `cancel_solve` (or `clear`) to unstick the test.
    Timeout { delay_ms: u64 },
}

/// Last payload the mock saw, captured for harness assertions
/// (e.g. "verify deep_thinking hint reached the prompt").
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type)]
pub struct CapturedLlmCall {
    pub messages_json: String,
    pub image_b64_present: bool,
    pub code_language: String,
    pub max_tokens: u32,
    pub temperature: f64,
}

struct ScriptedProvider {
    steps: Arc<Mutex<Vec<MockLlmStep>>>,
    last_call: Arc<Mutex<Option<CapturedLlmCall>>>,
}

#[async_trait]
impl LlmProvider for ScriptedProvider {
    async fn start_stream(
        &self,
        payload: SolvePayload,
        cancel: Arc<AtomicBool>,
    ) -> Result<ChunkStream, String> {
        // Snapshot what the harness asked us to emit. We drain the script so
        // the next solve starts fresh — set_mock_llm_provider re-installs.
        let steps: Vec<MockLlmStep> = {
            let mut g = self.steps.lock().await;
            std::mem::take(&mut *g)
        };

        // Capture the inbound payload for later assertion.
        {
            let mut g = self.last_call.lock().await;
            *g = Some(CapturedLlmCall {
                messages_json: serde_json::to_string(&payload.messages).unwrap_or_default(),
                image_b64_present: payload.image_b64.is_some(),
                code_language: payload.code_language.clone(),
                max_tokens: payload.max_tokens,
                temperature: payload.temperature,
            });
        }

        let s = stream::unfold((steps.into_iter(), cancel), |(mut iter, cancel)| async move {
            if cancel.load(Ordering::SeqCst) {
                return None;
            }
            let next = iter.next()?;
            match next {
                MockLlmStep::Token { text, delay_ms } => {
                    if delay_ms > 0 {
                        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                    }
                    Some((Ok(LlmStreamChunk::Token(text)), (iter, cancel)))
                }
                MockLlmStep::Error { message, delay_ms } => {
                    if delay_ms > 0 {
                        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                    }
                    Some((Err(message), (iter, cancel)))
                }
                MockLlmStep::Done { delay_ms } => {
                    if delay_ms > 0 {
                        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                    }
                    Some((Ok(LlmStreamChunk::Done), (iter, cancel)))
                }
                MockLlmStep::Truncate { delay_ms } => {
                    if delay_ms > 0 {
                        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                    }
                    // End the stream without Done/Err — the frontend sees the
                    // stream go away mid-response.
                    None
                }
                MockLlmStep::Timeout { delay_ms } => {
                    if delay_ms > 0 {
                        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                    }
                    // Hang until cancel — poll every 100 ms so we respond
                    // promptly to cancel_solve. Returning `None` after cancel
                    // ends the stream cleanly from the harness's perspective.
                    loop {
                        if cancel.load(Ordering::SeqCst) {
                            return None;
                        }
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                }
            }
        });
        Ok(Box::pin(s))
    }
}

/// Process-wide slot for the injected mock. `None` (default) means "use the
/// real provider built from config". `Some(...)` overrides solve / audio_solve.
static MOCK_LLM: OnceCell<Arc<ScriptedProvider>> = OnceCell::new();

/// Read accessor used by `commands::solve` / `commands::audio_solve` under
/// `cfg(feature = "e2e-harness")`. Returns `Some` if the harness has installed
/// a mock; production fall-through is the caller's job.
pub fn mock_llm() -> Option<Arc<dyn LlmProvider>> {
    MOCK_LLM
        .get()
        .map(|p| Arc::clone(p) as Arc<dyn LlmProvider>)
}

/// Install or reload the mock script. Called from the e2e control-plane
/// command of the same name. Subsequent solves consume the script in order.
pub async fn install(steps: Vec<MockLlmStep>) {
    let provider = MOCK_LLM.get_or_init(|| {
        Arc::new(ScriptedProvider {
            steps: Arc::new(Mutex::new(Vec::new())),
            last_call: Arc::new(Mutex::new(None)),
        })
    });
    let mut g = provider.steps.lock().await;
    *g = steps;
}

/// Drop any captured call. Lets a single test reuse the same install across
/// multiple solves while keeping last_call snapshots clean.
pub async fn reset_captured_call() {
    if let Some(p) = MOCK_LLM.get() {
        let mut g = p.last_call.lock().await;
        *g = None;
    }
}

/// Read the most recent payload the mock saw — used by harness drivers to
/// assert prompts, hints, code_language propagation, etc.
pub async fn captured_call() -> Option<CapturedLlmCall> {
    if let Some(p) = MOCK_LLM.get() {
        p.last_call.lock().await.clone()
    } else {
        None
    }
}
