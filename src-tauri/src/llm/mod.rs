//! Provider-agnostic LLM streaming surface.
//!
//! Per PLAN §3C: every provider implements `LlmProvider` and yields a stream
//! of `LlmStreamChunk` values. The implementor is responsible for honoring
//! the cancel flag at every chunk boundary.

use std::pin::Pin;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use async_trait::async_trait;
use futures_util::Stream;
use serde::{Deserialize, Serialize};

pub mod client;
pub mod providers;

/// One chat-completion message. Content is JSON to support text-only and
/// multi-modal (vision) shapes — provider impls translate to wire format.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Message {
    pub role: String,
    pub content: serde_json::Value,
}

impl Message {
    pub fn system(text: impl Into<String>) -> Self {
        Self {
            role: "system".into(),
            content: serde_json::Value::String(text.into()),
        }
    }
    pub fn user(text: impl Into<String>) -> Self {
        Self {
            role: "user".into(),
            content: serde_json::Value::String(text.into()),
        }
    }
    pub fn assistant(text: impl Into<String>) -> Self {
        Self {
            role: "assistant".into(),
            content: serde_json::Value::String(text.into()),
        }
    }
}

/// Builder + carrier for a single solve call.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct SolvePayload {
    pub messages: Vec<Message>,
    /// Base64-encoded JPEG. Provider impls inline as multi-modal user content.
    pub image_b64: Option<String>,
    pub code_language: String,
    pub max_tokens: u32,
    pub temperature: f64,
}

impl Default for SolvePayload {
    fn default() -> Self {
        Self {
            messages: Vec::new(),
            image_b64: None,
            code_language: "Python".into(),
            max_tokens: 4096,
            temperature: 0.2,
        }
    }
}

/// One unit of streamed output. Token chunks arrive in order; `Done` is
/// terminal. Errors come up as `Err` from the underlying `Stream::Item`.
#[derive(Clone, Debug, PartialEq)]
pub enum LlmStreamChunk {
    Token(String),
    Done,
}

pub type StreamItem = Result<LlmStreamChunk, String>;
pub type ChunkStream = Pin<Box<dyn Stream<Item = StreamItem> + Send>>;

/// Provider trait. M1 reference implementations live in `providers::*`.
///
/// Implementations MUST poll `cancel.load(Ordering::SeqCst)` at every chunk
/// boundary and return `Ok(LlmStreamChunk::Done)` (or close the stream)
/// promptly when cancelled.
#[async_trait]
pub trait LlmProvider: Send + Sync + 'static {
    async fn start_stream(
        &self,
        payload: SolvePayload,
        cancel: Arc<AtomicBool>,
    ) -> Result<ChunkStream, String>;
}
