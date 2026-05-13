//! Env-var-driven bootstrap for the e2e harness.
//!
//! macOS WKWebView doesn't expose Chrome DevTools Protocol, so the runtime
//! tests cannot drive the binary over IPC the way the Windows Playwright
//! harness does. Instead, the Mac test writes a JSON spec to a file and
//! launches the binary with `ANTI_INTERVIEW_E2E_BOOTSTRAP=/path/to/spec.json`.
//! At setup time we read the spec and install scripted mock providers BEFORE
//! the first window event fires, so AppleScript-driven hotkeys land on
//! deterministic state.
//!
//! Spec format:
//! ```json
//! {
//!   "mock_llm": [
//!     {"kind": "token", "text": "hi", "delay_ms": 5},
//!     {"kind": "done", "delay_ms": 5}
//!   ],
//!   "mock_asr": [
//!     {"kind": "final", "text": "hello", "delay_ms": 20},
//!     {"kind": "closed", "delay_ms": 30000}
//!   ]
//! }
//! ```
//!
//! Both keys are optional. Empty arrays are accepted (installs no script,
//! useful for "ensure mock provider is installed even though we don't drive
//! it" cases).

use serde::Deserialize;

use crate::e2e::mock_asr::MockAsrStep;
use crate::e2e::mock_llm::MockLlmStep;

const ENV_VAR: &str = "ANTI_INTERVIEW_E2E_BOOTSTRAP";

#[derive(Debug, Deserialize)]
struct BootstrapSpec {
    #[serde(default)]
    mock_llm: Option<Vec<MockLlmStep>>,
    #[serde(default)]
    mock_asr: Option<Vec<MockAsrStep>>,
}

/// Read the bootstrap spec from the env-var path (if set) and install the
/// scripted mocks. Called once from `lib.rs::run::setup` when the harness
/// feature is on. Failures log to stderr but do not crash the app — useful
/// when a test forgets to write the file.
pub fn run() {
    let path = match std::env::var(ENV_VAR) {
        Ok(p) if !p.is_empty() => p,
        _ => return,
    };

    let contents = match std::fs::read_to_string(&path) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("[e2e:bootstrap] failed to read {}: {}", path, e);
            return;
        }
    };

    let spec: BootstrapSpec = match serde_json::from_str(&contents) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("[e2e:bootstrap] failed to parse {}: {}", path, e);
            return;
        }
    };

    // install() functions are async (use tokio::sync::Mutex internally).
    // We're called from a sync setup() context, so block on a fresh tokio
    // runtime — keeps setup deterministic vs. spawning a detached task that
    // might race with the first user action.
    let llm_script = spec.mock_llm.clone();
    let asr_script = spec.mock_asr.clone();
    futures_executor::block_on(async move {
        if let Some(steps) = llm_script {
            let n = steps.len();
            crate::e2e::mock_llm::install(steps).await;
            eprintln!("[e2e:bootstrap] installed mock_llm with {} steps", n);
        }
        if let Some(steps) = asr_script {
            let n = steps.len();
            crate::e2e::mock_asr::install(steps).await;
            eprintln!("[e2e:bootstrap] installed mock_asr with {} steps", n);
        }
    });
}
