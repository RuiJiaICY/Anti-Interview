//! E2E test harness — feature-gated.
//!
//! Compiled only with `--features e2e-harness`. Production builds never see
//! this module so mock providers and control-plane commands cannot leak to
//! end users.
//!
//! Public entry points:
//! - `mock_llm()` / `mock_asr()` — read injected mock providers from commands.
//! - `mock_llm_provider` / `mock_asr_provider` / `reset_runtime_state` etc.
//!   — Tauri commands the harness driver invokes over IPC.

pub mod bootstrap;
pub mod control_plane;
pub mod event_log;
pub mod mock_asr;
pub mod mock_llm;
pub mod snapshot;

pub use mock_asr::mock_asr;
pub use mock_llm::mock_llm;
