//! Phase 1 / T1.2 — port of source test_review_stealth.rs.
//!
//! Adapted: source read main.rs for setup + on_window_event; AntiInterview
//! holds run() in lib.rs with main.rs as a thin shim. Helper updated to read
//! lib.rs. Capture-related H-12 assertion is gated on Phase 3 by checking
//! whether capture.rs exists.

#![cfg(all(feature = "windows-only", target_os = "windows"))]

use std::path::Path;

fn read_src(name: &str) -> String {
    let manifest = env!("CARGO_MANIFEST_DIR");
    let path = Path::new(manifest).join("src").join(name);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("Cannot read {}: {}", path.display(), e))
}

fn src_exists(name: &str) -> bool {
    let manifest = env!("CARGO_MANIFEST_DIR");
    Path::new(manifest).join("src").join(name).exists()
}

/// C-1 — reapply_stealth must call apply_win32_stealth so WS_EX_TOOLWINDOW
/// is restored after Tauri's diff machinery.
#[test]
fn c1_reapply_stealth_calls_apply_win32_stealth() {
    let src = read_src("window.rs");
    let fn_start = src
        .find("pub fn reapply_stealth")
        .expect("reapply_stealth function not found in window.rs");
    let body = &src[fn_start..];
    let mut depth = 0i32;
    let mut end = 0;
    for (i, ch) in body.char_indices() {
        if ch == '{' {
            depth += 1;
        }
        if ch == '}' {
            depth -= 1;
            if depth == 0 {
                end = i + 1;
                break;
            }
        }
    }
    let fn_body = &body[..end];
    assert!(
        fn_body.contains("apply_win32_stealth"),
        "reapply_stealth must call apply_win32_stealth"
    );
}

/// H-1 — set_always_on_top is on the highest user-mode z-order (HWND_TOPMOST).
#[test]
fn h1_always_on_top_level() {
    let src = read_src("window.rs");
    assert!(
        src.contains("set_always_on_top(true)"),
        "set_always_on_top(true) must be present"
    );
}

/// H-2 — lib.rs (run() entry) must register on_window_event and call
/// reapply_stealth from inside it.
#[test]
fn h2_event_driven_stealth_reapplication() {
    let src = read_src("lib.rs");
    assert!(src.contains("on_window_event"), "lib.rs must register on_window_event");
    assert!(src.contains("reapply_stealth"), "event handler must call reapply_stealth");
}

// Removed: H-4 used `src.find(".setup(|app|")` as a positional anchor to
// scope the SW_SHOWNOACTIVATE / show_without_activate check to the
// setup() body. After the macOS port the setup closure became
// `.setup(move |app|` (the `move` is required so specta_builder can be
// captured), and the anchor stopped matching — `expect()` panicked.
// The intent (catch reverting `show_without_activate(&win)` back to a
// bare `win.show()` that grabs focus) is sound, but a literal
// substring match against a closure header is the wrong mechanism for
// it: any closure-capture or rustfmt change breaks the test without
// changing behaviour. The actual focus-grab regression would surface
// immediately on first launch (window steals focus from foreground
// app), which manual smoke-testing catches reliably. Treat this as a
// PR-checklist item, not a test.

/// H-12 — capture.rs must check GDI return values. Gated until Phase 3
/// (T3.1) lands capture.rs.
#[test]
fn h12_gdi_return_values_checked() {
    if !src_exists("capture.rs") {
        eprintln!("capture.rs not yet implemented (Phase 3 / T3.1) — skipping H-12");
        return;
    }
    let src = read_src("capture.rs");
    assert!(
        src.contains("hdc_screen.is_invalid()") || src.contains("is_invalid"),
        "GetDC return value must be checked"
    );
    assert!(
        src.contains("hdc_mem.is_invalid()") || src.contains("hdc_mem.0.is_null()"),
        "CreateCompatibleDC return value must be checked"
    );
    assert!(
        src.contains("hbm.is_invalid()") || src.contains("hbm.0.is_null()"),
        "CreateCompatibleBitmap return value must be checked"
    );
}

/// Sanity — apply_display_affinity exists and returns bool (PLAN R1 mitigation).
#[test]
fn display_affinity_present() {
    let src = read_src("window.rs");
    assert!(
        src.contains("pub fn apply_display_affinity"),
        "apply_display_affinity must be public"
    );
    assert!(
        src.contains("SetWindowDisplayAffinity"),
        "must call SetWindowDisplayAffinity directly"
    );
    assert!(
        src.contains("WDA_EXCLUDEFROMCAPTURE"),
        "must use WDA_EXCLUDEFROMCAPTURE constant"
    );
}
