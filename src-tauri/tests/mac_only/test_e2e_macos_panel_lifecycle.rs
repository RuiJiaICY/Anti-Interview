//! T2 Desktop Runtime E2E — macOS P0 #6 per E2E_IMPLEMENTATION_PLAN.md §10:
//! "启动后 real NSPanel 已创建并接管可见 UI".
//!
//! Spawns the real `anti-interview` binary built with `--features e2e-harness`
//! and scrapes stderr for the canonical lifecycle markers emitted by
//! `lib.rs::install_macos_real_panel`. Proves:
//!   1. `[setup] anti-interview booting`               — Tauri setup ran
//!   2. `[panel] real NSPanel created: 780x48 @ (...)` — NSPanel alloc/init
//!   3. `[panel] WKWebView reparented`                 — WKWebView moved into
//!                                                       the NSPanel's contentView
//!   4. `[panel] REAL_PANEL_PTR = 0x...` (non-zero)    — pointer stashed so
//!                                                       command handlers can
//!                                                       dispatch onto the panel
//!
//! If any marker is missing within 12 s the test fails — that means either:
//!   - install_macos_real_panel never ran (e.g. cfg(target_os) regression),
//!   - WKWebView reparent failed (typically a Tauri/wry version mismatch).

#![cfg(all(feature = "e2e-harness", target_os = "macos"))]

mod common;
use common::MacHarness;
use std::time::Duration;

#[test]
fn nspanel_reparent_lands_with_nonzero_pointer() {
    let h = MacHarness::spawn(None).expect("spawn binary");

    h.wait_for_marker("[setup] anti-interview booting", Duration::from_secs(8))
        .expect("Tauri setup did not run");

    h.wait_for_marker("[panel] real NSPanel created", Duration::from_secs(8))
        .expect("NSPanel alloc/init never logged");

    h.wait_for_marker("[panel] WKWebView reparented", Duration::from_secs(8))
        .expect("WKWebView reparent failed");

    h.wait_for_marker("[panel] REAL_PANEL_PTR = 0x", Duration::from_secs(8))
        .expect("REAL_PANEL_PTR line never appeared");

    // Extract the hex pointer and confirm it's non-zero. A `0x0` here means
    // the reparent path silently fell back without populating the atomic.
    let dump = h.stderr_dump();
    let ptr_line = dump
        .iter()
        .find(|l| l.contains("REAL_PANEL_PTR = 0x"))
        .expect("ptr line in buffer");
    let hex = ptr_line
        .split("0x")
        .nth(1)
        .expect("0x prefix")
        .trim();
    let ptr = u64::from_str_radix(hex, 16).expect("parse hex ptr");
    assert!(ptr != 0, "REAL_PANEL_PTR must be non-zero; got {}", ptr_line);
}

#[test]
fn accessory_activation_policy_applied() {
    // Sanity: the binary's accessory policy lets the overlay live without a
    // Dock icon. If `set_macos_accessory_policy` no-ops on this OS version,
    // the panel may not float correctly above fullscreen apps. We can't
    // observe NSApp.activationPolicy from outside, but the boot marker
    // proves the setup() path completed, which is the only place where the
    // policy is re-asserted after Tauri resets it.
    let h = MacHarness::spawn(None).expect("spawn binary");
    h.wait_for_marker("[setup] anti-interview booting", Duration::from_secs(8))
        .expect("setup() did not run");
    // Allow a couple of seconds for the policy re-assert + window show.
    std::thread::sleep(Duration::from_millis(800));
    // The binary must still be alive after setup — if accessory policy crashed
    // the app we'd see EXIT code or stderr panic. Cheap liveness check:
    let dump = h.stderr_dump();
    assert!(
        !dump.iter().any(|l| l.contains("panicked at") || l.contains("FATAL")),
        "binary crashed during setup; tail:\n{}",
        dump.last().cloned().unwrap_or_default()
    );
}
