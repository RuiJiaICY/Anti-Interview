//! T2 Desktop Runtime E2E — macOS P0 #8 per E2E_IMPLEMENTATION_PLAN.md §10:
//! "Audio toggle 后 transcript 可进入 UI，audio_solve 完成一轮回答".
//!
//! Flow:
//!   1. Spawn the binary with a bootstrap spec that installs mock ASR + mock
//!      LLM at setup time (so we don't depend on real Volcano/Azure keys).
//!   2. AppleScript-press Option+A to fire the audio_toggle global shortcut.
//!   3. Wait for `[audio_toggle] cpal mic capture started` (proves the
//!      cpal/AVAudioInputNode fallback ran — the Mac-specific code path that
//!      `test_macos_audio.rs` only covers structurally, not via the command).
//!   4. AppleScript-press Option+Enter to fire the solve hotkey, which on
//!      Mac with audio active routes into audio_solve(transcript).
//!   5. Wait for `[audio_solve] dispatch solve_id=...` and the eventual
//!      `[stream] solve_id=1 got Done` — proves the mock LLM consumed the
//!      transcript and produced a complete stream.
//!
//! Permissions: Accessibility for parent terminal (keystrokes), Microphone
//! for the binary (one-time TCC prompt on first run).

#![cfg(all(feature = "e2e-harness", target_os = "macos"))]

mod common;
use common::{press_hotkey, MacHarness};
use std::time::Duration;

const BOOTSTRAP_JSON: &str = r#"{
    "mock_asr": [
        {"kind": "partial", "text": "hello", "delay_ms": 100},
        {"kind": "final", "text": "hello world", "delay_ms": 200},
        {"kind": "closed", "delay_ms": 60000}
    ],
    "mock_llm": [
        {"kind": "token", "text": "ack: ", "delay_ms": 10},
        {"kind": "token", "text": "hello world", "delay_ms": 10},
        {"kind": "done", "delay_ms": 5}
    ]
}"#;

#[test]
fn audio_toggle_starts_cpal_mock_session_and_audio_solve_completes() {
    let h = MacHarness::spawn(Some(BOOTSTRAP_JSON)).expect("spawn binary");

    h.wait_for_marker("[e2e:bootstrap] installed mock_asr", Duration::from_secs(8))
        .expect("bootstrap did not install mock_asr — check ANTI_INTERVIEW_E2E_BOOTSTRAP env");
    h.wait_for_marker("[e2e:bootstrap] installed mock_llm", Duration::from_secs(2))
        .expect("bootstrap did not install mock_llm");

    h.wait_for_marker("[panel] REAL_PANEL_PTR = 0x", Duration::from_secs(8))
        .expect("panel did not come up");
    h.wait_for_marker("[shortcuts] registration complete", Duration::from_secs(20))
        .expect("React frontend never reported shortcut registration — Vite up? React mounted?");

    // Option+A: audio_toggle. The mock ASR is installed so audio_toggle
    // takes the mock branch (no Volcano WSS handshake) — the Mac-specific
    // cpal capture path should fire regardless.
    press_hotkey("key code 0 using option down").expect("press Option+A");

    h.wait_for_marker(
        "[audio_toggle] cpal mic capture started (macOS native path)",
        Duration::from_secs(5),
    )
    .expect(
        "cpal mic capture failed to start — Microphone permission, or audio_toggle short-circuited (no_asr_key?)",
    );

    // Mock ASR feeds "hello world" as a Final segment after ~200ms; the
    // frontend's useTranscriptRounds accumulates it. Give React 1 s to settle
    // before we press solve.
    std::thread::sleep(Duration::from_millis(1200));

    // Option+Return: solve. In audio mode this routes to audio_solve(transcript).
    press_hotkey("key code 36 using option down").expect("press Option+Return");

    h.wait_for_marker("[audio_solve] dispatch solve_id=", Duration::from_secs(5))
        .expect("audio_solve never dispatched — transcript may not have reached the frontend");

    h.wait_for_marker("[stream] provider opened solve_id=", Duration::from_secs(5))
        .expect("mock LLM stream never started — bootstrap install ordering?");

    h.wait_for_marker("[stream] solve_id=1 got Done", Duration::from_secs(8))
        .expect("mock LLM stream did not reach Done — scripted Done frame should arrive ~25ms in");

    h.wait_for_marker("[audio_solve] solve_id=1 stream completed Ok", Duration::from_secs(3))
        .expect("audio_solve completion marker missing");
}
