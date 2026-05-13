//! Shared mutable state + cross-IPC types.
//!
//! `InnerState` is held behind `Arc<Mutex<>>` (alias `AppState` in lib.rs) and
//! mutated by IPC commands. Activation/billing/HMAC/credits/voice-session
//! fields from the source are deleted permanently per SPEC §8.3 + §8.4.

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::config::AppConfig;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum AppStage {
    Idle,
    Captured,
    Thinking,
    Result,
    Complete,
    Audio,
    Settings,
}

impl Default for AppStage {
    fn default() -> Self {
        AppStage::Idle
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Type)]
pub struct TranscriptSegment {
    pub speaker: String,
    pub text: String,
    pub timestamp: f64,
    #[serde(rename = "isFinal")]
    pub is_final: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Type)]
pub struct AudioRound {
    #[serde(rename = "roundNumber")]
    pub round_number: usize,
    #[serde(default)]
    pub segments: Vec<TranscriptSegment>,
    pub transcript: String,
    pub response: Option<String>,
}

/// Application state shared across commands.
pub struct InnerState {
    pub stage: AppStage,
    pub hints: String,
    pub code_language: String,
    pub last_screenshot: Option<Vec<u8>>,
    pub max_history_rounds: usize,
    pub audio_active: bool,
    pub opacity: f64,
    pub visible: bool,
    pub audio_rounds: Vec<AudioRound>,
    pub round_counter: usize,
    pub solve_counter: u64,
}

impl InnerState {
    pub fn new() -> Self {
        let cfg = crate::config::load_config();
        Self::from_config(&cfg)
    }

    pub fn from_config(cfg: &AppConfig) -> Self {
        Self {
            stage: AppStage::Idle,
            hints: String::new(),
            code_language: cfg.app.programming_language.clone(),
            last_screenshot: None,
            max_history_rounds: cfg.app.max_history_rounds,
            audio_active: false,
            opacity: cfg.overlay.opacity.clamp(0.1, 1.0),
            visible: true,
            audio_rounds: Vec::new(),
            round_counter: 0,
            solve_counter: 0,
        }
    }
}

impl Default for InnerState {
    fn default() -> Self {
        Self::new()
    }
}
