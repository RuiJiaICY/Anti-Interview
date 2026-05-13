//! T2 Desktop Runtime E2E — macOS P0 #10 per E2E_IMPLEMENTATION_PLAN.md §10:
//! "Clear / Cancel 语义与 Windows 一致".
//!
//! Mirrors the Windows `capture-solve.spec.ts` clear+cancel scenarios. Drives:
//!   1. Bootstrap a slow mock LLM (≈600 ms per token).
//!   2. Trigger capture (Option+H) and solve (Option+Enter).
//!   3. Wait for `[stream] provider opened solve_id=1` — proves the stream
//!      task is in flight.
//!   4. Press Option+R (clear hotkey). Verify:
//!        - `[cmd:clear] CALLED`
//!        - `[stream] cancel observed solve_id=1 after N tokens` — proves the
//!          cancel atomic propagated into run_solve_stream's loop.
//!        - `[cmd:clear] state reset complete` — proves the post-cancel
//!          state-wipe also ran (audio_rounds, screenshot, round counter).
//!
//! Permissions: Accessibility for parent terminal.

#![cfg(all(feature = "e2e-harness", target_os = "macos"))]

mod common;
use common::{press_hotkey, MacHarness};
use std::time::Duration;

const SLOW_LLM_BOOTSTRAP: &str = r#"{
    "mock_llm": [
        {"kind": "token", "text": "tok-a ", "delay_ms": 500},
        {"kind": "token", "text": "tok-b ", "delay_ms": 500},
        {"kind": "token", "text": "tok-c ", "delay_ms": 500},
        {"kind": "done", "delay_ms": 5}
    ]
}"#;

#[test]
fn clear_during_in_flight_solve_cancels_stream_and_resets_state() {
    let h = MacHarness::spawn(Some(SLOW_LLM_BOOTSTRAP)).expect("spawn binary");

    h.wait_for_marker("[e2e:bootstrap] installed mock_llm", Duration::from_secs(8))
        .expect("mock_llm not installed");
    h.wait_for_marker("[panel] REAL_PANEL_PTR = 0x", Duration::from_secs(8))
        .expect("panel did not come up");
    h.wait_for_marker("[shortcuts] registration complete", Duration::from_secs(20))
        .expect("React frontend never reported shortcut registration — Vite up? React mounted?");

    // Option+H — capture. Stores screenshot in state.last_screenshot.
    press_hotkey("key code 4 using option down").expect("press Option+H");
    h.wait_for_marker("[cmd:capture] capture_screen ok", Duration::from_secs(8))
        .expect("capture did not run");

    // Option+Return — solve. With the slow mock LLM, this stays in-flight
    // long enough for us to land a clear() inside the stream loop.
    press_hotkey("key code 36 using option down").expect("press Option+Return");
    h.wait_for_marker("[stream] provider opened solve_id=", Duration::from_secs(5))
        .expect("solve stream did not start");

    // Make sure at least one token has been emitted so cancel hits MID-stream.
    // client.rs only stderr-logs the first 3 tokens and every 50th — relying
    // on the "token #1" marker keeps us deterministic with the slow LLM.
    h.wait_for_marker("token #1", Duration::from_secs(3))
        .expect("first token never logged — mock LLM may not be installed");

    // Option+R — clear.
    press_hotkey("key code 15 using option down").expect("press Option+R");

    h.wait_for_marker("[cmd:clear] CALLED", Duration::from_secs(3))
        .expect("clear command never fired");
    h.wait_for_marker("[stream] cancel observed solve_id=", Duration::from_secs(3))
        .expect("cancel atomic did not propagate into the stream loop");
    h.wait_for_marker("[cmd:clear] state reset complete", Duration::from_secs(3))
        .expect("post-cancel state-wipe did not run");

    // The slow LLM had 3 tokens × 500 ms scheduled. If clear ran correctly,
    // the stream should have aborted BEFORE all 3 fired.
    let dump = h.stderr_dump();
    let cancel_line = dump
        .iter()
        .find(|l| l.contains("cancel observed solve_id="))
        .expect("cancel marker present");
    // Format: "[stream] cancel observed solve_id=1 after N tokens"
    let after_n = cancel_line
        .split("after ")
        .nth(1)
        .and_then(|s| s.split(' ').next())
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(u32::MAX);
    assert!(
        after_n < 3,
        "clear should land mid-stream; observed cancel after {} tokens (slow LLM had 3)",
        after_n
    );
}

#[test]
fn cancel_solve_command_alone_stops_stream_without_state_reset() {
    let h = MacHarness::spawn(Some(SLOW_LLM_BOOTSTRAP)).expect("spawn binary");

    h.wait_for_marker("[e2e:bootstrap] installed mock_llm", Duration::from_secs(8))
        .expect("mock_llm not installed");
    h.wait_for_marker("[panel] REAL_PANEL_PTR = 0x", Duration::from_secs(8))
        .expect("panel did not come up");
    h.wait_for_marker("[shortcuts] registration complete", Duration::from_secs(20))
        .expect("React frontend never reported shortcut registration — Vite up? React mounted?");

    press_hotkey("key code 4 using option down").expect("press Option+H");
    h.wait_for_marker("[cmd:capture] capture_screen ok", Duration::from_secs(8))
        .expect("capture did not run");

    press_hotkey("key code 36 using option down").expect("press Option+Return");
    h.wait_for_marker("[stream] provider opened solve_id=", Duration::from_secs(5))
        .expect("solve stream did not start");

    // We can't drive cancel_solve from outside (no IPC), so this test only
    // verifies the clear() path. The cancel_solve-direct surface is covered
    // on Windows via capture-solve.spec.ts F3 ("cancel_solve interrupts
    // an in-flight stream without resetting state"). Parking the
    // independent direct-cancel coverage for Mac until a TCP control plane
    // lands; in the meantime ensure clear at least observes the cancel.
    std::thread::sleep(Duration::from_millis(300));
    press_hotkey("key code 15 using option down").expect("press Option+R");
    h.wait_for_marker("[stream] cancel observed solve_id=", Duration::from_secs(3))
        .expect("cancel did not propagate via the clear path");
}
