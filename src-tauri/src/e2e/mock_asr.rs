//! Injectable mock ASR provider.
//!
//! Mirrors mock_llm.rs but for `audio_toggle`. The real `VolcanoArkProvider`
//! holds a WSS connection; the mock instead exposes the same `AsrSession`
//! shape backed by an in-process channel, so the harness driver can:
//!  - feed canned `transcript-update` events
//!  - simulate session-closed / session-error mid-stream
//!  - sample what PCM the production code wrote into pcm_sender (proves cpal
//!    on Mac, audio_chunk IPC on Windows actually delivered samples)

use std::sync::Arc;

use async_trait::async_trait;
use once_cell::sync::OnceCell;
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, Mutex};

use crate::audio::{AsrEvent, AsrLanguage, AsrProvider, AsrSession};
use crate::state::TranscriptSegment;

/// Single step in a scripted mock ASR event stream. Same shape conventions
/// as `MockLlmStep` so the driver-side scripting feels uniform.
#[derive(Clone, Debug, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MockAsrStep {
    Partial { text: String, delay_ms: u64 },
    Final { text: String, delay_ms: u64 },
    Error { message: String, delay_ms: u64 },
    Closed { delay_ms: u64 },
}

struct ScriptedProvider {
    steps: Arc<Mutex<Vec<MockAsrStep>>>,
    /// PCM samples the production code wrote in. Harness reads this to prove
    /// cpal / WebAudio actually delivered audio.
    pcm_observed: Arc<Mutex<Vec<i16>>>,
}

#[async_trait]
impl AsrProvider for ScriptedProvider {
    async fn connect(
        &self,
        _language: AsrLanguage,
    ) -> Result<Box<dyn AsrSession>, String> {
        let (pcm_tx, mut pcm_rx) = mpsc::channel::<Vec<i16>>(64);
        let (event_tx, event_rx) = mpsc::unbounded_channel::<AsrEvent>();

        // Forward PCM samples into the observed buffer so the harness can
        // assert non-zero samples were delivered.
        let observed = Arc::clone(&self.pcm_observed);
        tokio::spawn(async move {
            while let Some(chunk) = pcm_rx.recv().await {
                let mut g = observed.lock().await;
                g.extend_from_slice(&chunk);
            }
        });

        // Drain the scripted event sequence into the events channel.
        let steps: Vec<MockAsrStep> = {
            let mut g = self.steps.lock().await;
            std::mem::take(&mut *g)
        };
        let event_tx_for_script = event_tx.clone();
        tokio::spawn(async move {
            for step in steps {
                let (delay, evt) = match step {
                    MockAsrStep::Partial { text, delay_ms } => (
                        delay_ms,
                        AsrEvent::Partial(TranscriptSegment {
                            speaker: "user".into(),
                            text,
                            timestamp: 0.0,
                            is_final: false,
                        }),
                    ),
                    MockAsrStep::Final { text, delay_ms } => (
                        delay_ms,
                        AsrEvent::Final(TranscriptSegment {
                            speaker: "user".into(),
                            text,
                            timestamp: 0.0,
                            is_final: true,
                        }),
                    ),
                    MockAsrStep::Error { message, delay_ms } => {
                        (delay_ms, AsrEvent::Error(message))
                    }
                    MockAsrStep::Closed { delay_ms } => (delay_ms, AsrEvent::Closed),
                };
                if delay > 0 {
                    tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
                }
                if event_tx_for_script.send(evt).is_err() {
                    break;
                }
            }
        });

        Ok(Box::new(ScriptedSession {
            pcm_tx,
            event_rx: Arc::new(Mutex::new(event_rx)),
        }))
    }
}

struct ScriptedSession {
    pcm_tx: mpsc::Sender<Vec<i16>>,
    event_rx: Arc<Mutex<mpsc::UnboundedReceiver<AsrEvent>>>,
}

#[async_trait]
impl AsrSession for ScriptedSession {
    fn pcm_sender(&self) -> mpsc::Sender<Vec<i16>> {
        self.pcm_tx.clone()
    }

    async fn send_pcm(&self, pcm: &[i16]) -> Result<(), String> {
        self.pcm_tx
            .send(pcm.to_vec())
            .await
            .map_err(|e| e.to_string())
    }

    async fn recv_event(&mut self) -> Option<AsrEvent> {
        self.event_rx.lock().await.recv().await
    }

    async fn close(self: Box<Self>) {}
}

static MOCK_ASR: OnceCell<Arc<ScriptedProvider>> = OnceCell::new();

pub fn mock_asr() -> Option<Arc<dyn AsrProvider>> {
    MOCK_ASR
        .get()
        .map(|p| Arc::clone(p) as Arc<dyn AsrProvider>)
}

pub async fn install(steps: Vec<MockAsrStep>) {
    let provider = MOCK_ASR.get_or_init(|| {
        Arc::new(ScriptedProvider {
            steps: Arc::new(Mutex::new(Vec::new())),
            pcm_observed: Arc::new(Mutex::new(Vec::new())),
        })
    });
    let mut g = provider.steps.lock().await;
    *g = steps;
}

/// Number of i16 samples observed since last `reset_observed_pcm()`. Used by
/// harness to prove the cpal (mac) / WebAudio (windows) capture path actually
/// pushed PCM into the session.
pub async fn observed_pcm_sample_count() -> usize {
    if let Some(p) = MOCK_ASR.get() {
        p.pcm_observed.lock().await.len()
    } else {
        0
    }
}

pub async fn reset_observed_pcm() {
    if let Some(p) = MOCK_ASR.get() {
        let mut g = p.pcm_observed.lock().await;
        g.clear();
    }
}
