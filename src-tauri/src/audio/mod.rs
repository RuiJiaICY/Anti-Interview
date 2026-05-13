//! Pluggable ASR provider surface (PLAN §3B / SPEC Assumption 3).
//!
//! Producers (e.g., `audio::capture::start`) push 16 kHz mono i16 LE PCM
//! through `AsrSession::send_pcm`. Consumers receive transcript and error
//! events via `AsrSession::recv_event`. Drop the session to close.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::state::TranscriptSegment;

pub mod capture;
pub mod providers;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AsrLanguage {
    ZhCn,
    EnUs,
    Auto,
}

impl AsrLanguage {
    pub fn from_code(code: &str) -> Self {
        match code {
            "zh-CN" | "zh" => AsrLanguage::ZhCn,
            "en-US" | "en" => AsrLanguage::EnUs,
            _ => AsrLanguage::Auto,
        }
    }

    pub fn as_code(&self) -> &'static str {
        match self {
            AsrLanguage::ZhCn => "zh-CN",
            AsrLanguage::EnUs => "en-US",
            AsrLanguage::Auto => "Auto",
        }
    }
}

/// One unit of streamed ASR output.
#[derive(Clone, Debug)]
pub enum AsrEvent {
    Partial(TranscriptSegment),
    Final(TranscriptSegment),
    Error(String),
    Closed,
}

#[async_trait]
pub trait AsrProvider: Send + Sync + 'static {
    async fn connect(&self, language: AsrLanguage) -> Result<Box<dyn AsrSession>, String>;
}

#[async_trait]
pub trait AsrSession: Send + Sync {
    /// Cheap-clone sender for pushing PCM into the session's writer pipeline.
    /// Returned `Sender` operates **independently** of `recv_event` — sending
    /// must never serialize against the receiver path. This is the contract
    /// `commands.rs::audio_toggle` relies on so it can spawn an events
    /// forwarder that owns the session and awaits `recv_event` indefinitely
    /// without starving incoming PCM.
    fn pcm_sender(&self) -> tokio::sync::mpsc::Sender<Vec<i16>>;

    /// Push a chunk of 16 kHz mono i16 LE PCM. Non-blocking — buffers
    /// internally. Equivalent to `pcm_sender().send(pcm.to_vec()).await`.
    async fn send_pcm(&self, pcm: &[i16]) -> Result<(), String>;

    /// Pull next event. Returns `None` once the stream is closed.
    async fn recv_event(&mut self) -> Option<AsrEvent>;

    /// Graceful close.
    async fn close(self: Box<Self>);
}
