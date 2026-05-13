//! T2 Desktop Runtime E2E — macOS P0 #7 per E2E_IMPLEMENTATION_PLAN.md §10:
//! "Capture 时 overlay 不进入截图".
//!
//! Important scope note: this test proves the **capture IPC chain** runs end
//! to end on macOS — `[cmd:capture] CALLED` → CGDisplay.image() succeeds →
//! `capture_screen ok (NNN bytes)` lands in stderr after pressing the global
//! Option+H hotkey. The pixel-level overlay-exclusion property (the LLM
//! screenshot should NOT contain our own NSPanel) requires comparing pixels
//! of a known-color panel vs the captured JPEG and stays in
//! `tests/mac_only/CHECKLIST.md` Phase 6 as a manual gate until a Rust-side
//! IPC channel to fetch the captured bytes lands. The chain markers below
//! are necessary but not sufficient.
//!
//! Permissions: requires Screen Recording for the binary (one-time TCC
//! prompt) and Accessibility for the parent terminal (so osascript can
//! synthesize keystrokes).

#![cfg(all(feature = "e2e-harness", target_os = "macos"))]

mod common;
use common::{press_hotkey, MacHarness};
use std::time::Duration;

#[test]
fn option_h_triggers_capture_chain_with_nonempty_bytes() {
    let h = MacHarness::spawn(None).expect("spawn binary");

    // Wait for the binary to be fully wired up before injecting key events.
    h.wait_for_marker("[panel] REAL_PANEL_PTR = 0x", Duration::from_secs(10))
        .expect("panel did not come up before hotkey trigger");
    // The React frontend logs through frontend_log once it's mounted and has
    // registered all 19 global shortcuts. Without this gate Option+H reaches
    // the OS before tauri-plugin-global-shortcut has bound its handler,
    // and the keystroke goes nowhere.
    h.wait_for_marker("[shortcuts] registration complete", Duration::from_secs(20))
        .expect("React frontend never reported shortcut registration — Vite up? React mounted?");

    // Press Option+H — the macOS capture shortcut per src-ui/src/lib/shortcuts.ts.
    // Key code 4 = 'h' on US ANSI; `option down` matches the Alt modifier the
    // tauri-plugin-global-shortcut registration uses on Mac.
    press_hotkey("key code 4 using option down").expect("press Option+H");

    h.wait_for_marker("[cmd:capture] CALLED", Duration::from_secs(5))
        .expect("capture command never fired — check Accessibility permission");

    h.wait_for_marker("[cmd:capture] capture_screen ok", Duration::from_secs(8))
        .expect("CGDisplay.image() never returned — Screen Recording permission?");

    // Parse the byte count out of "capture_screen ok (NNN bytes)" and assert
    // it's non-degenerate. CGDisplay JPEGs of a real display are several KB.
    let dump = h.stderr_dump();
    let ok_line = dump
        .iter()
        .find(|l| l.contains("[cmd:capture] capture_screen ok"))
        .expect("ok line in buffer");
    let bytes_str = ok_line
        .split('(')
        .nth(1)
        .and_then(|s| s.split(' ').next())
        .expect("byte count in marker");
    let bytes: usize = bytes_str.parse().expect("parse byte count");
    assert!(
        bytes > 1000,
        "screenshot suspiciously small ({} bytes) — alpha-fade may have captured a blank frame",
        bytes
    );

    h.wait_for_marker("[cmd:capture] emitted stage-changed:Captured", Duration::from_secs(3))
        .expect("stage-changed:Captured event was never emitted to the frontend");
}
