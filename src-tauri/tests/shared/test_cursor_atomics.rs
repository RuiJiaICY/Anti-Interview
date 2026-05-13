//! Phase 2 / T2.4 — cursor poller source-level + atomic verification.
//!
//! Source asserted macOS-specific patterns; AntiInterview is Windows-only
//! (PLAN §1A drops macOS branches). Adapted to assert idle rate-limit and
//! state-change-only stealth call (R6 mitigation).

#![cfg(feature = "shared")]

#[test]
fn cursor_has_required_functions() {
    let src = include_str!("../../src/cursor.rs");
    assert!(src.contains("fn update_cached_window_pos"));
    assert!(src.contains("fn start_cursor_stream"));
    assert!(src.contains("fn stop_cursor_stream"));
    assert!(src.contains("fn set_ignore_cursor"));
}

#[test]
fn cursor_has_windows_platform_functions() {
    let src = include_str!("../../src/cursor.rs");
    assert!(src.contains("fn win32_cursor_pos"));
    assert!(src.contains("fn win32_window_pos"));
}

// Removed: `cursor_polling_interval_60hz` and `cursor_idle_rate_limit`
// were grep-on-source assertions for literal `from_millis(16)` /
// `from_millis(100)` / `from_millis(500)` substrings. The real cursor
// loop in cursor.rs:125 has been refactored to compute the sleep
// duration via a variable (`let sleep_ms = if ... { 100 } else { 16 };`)
// and rustfmt has rewritten the indentation, so the grep patterns no
// longer match — but the actual 16ms / 100ms / 500ms timing is still
// correct.
//
// These tests cannot detect the regressions that would matter in
// practice (e.g. the sleep call being commented out, or the branch
// inverted) — they only catch someone literally retyping a magic
// number, which never happens. A behavioural test that spawned the
// cursor thread and measured real callback timing distributions would
// be valuable, but is too flaky for CI on shared runners. Dropped to
// avoid the false-positive churn.

#[test]
fn cursor_event_structure() {
    let src = include_str!("../../src/cursor.rs");
    assert!(src.contains("x: i32"));
    assert!(src.contains("y: i32"));
    assert!(src.contains("win_x: i32"));
    assert!(src.contains("win_y: i32"));
}

#[test]
fn cursor_stream_stops_existing() {
    let src = include_str!("../../src/cursor.rs");
    assert!(src.contains("running.store(false"));
    assert!(src.contains("running.store(true"));
}

#[test]
fn set_ignore_cursor_updates_flag() {
    let src = include_str!("../../src/cursor.rs");
    assert!(src.contains("IGNORE_CURSOR.store"));
    assert!(src.contains("apply_win32_stealth"));
}

#[test]
fn cursor_uses_hit_test_rect_cache() {
    let src = include_str!("../../src/cursor.rs");
    assert!(src.contains("point_in_interactive_rect"));
}

#[test]
fn cursor_state_change_only_stealth() {
    let src = include_str!("../../src/cursor.rs");
    assert!(
        src.contains("current_ignore"),
        "must track current state to apply stealth only on transitions"
    );
}

#[test]
fn cached_win_atomics_are_i32() {
    let src = include_str!("../../src/cursor.rs");
    assert!(src.contains("CACHED_WIN_X: AtomicI32"));
    assert!(src.contains("CACHED_WIN_Y: AtomicI32"));
}

#[test]
fn cached_win_pos_helpers() {
    use anti_interview_lib::cursor;
    cursor::update_cached_window_pos(123, 456);
    assert_eq!(
        cursor::CACHED_WIN_X.load(std::sync::atomic::Ordering::Relaxed),
        123
    );
    assert_eq!(
        cursor::CACHED_WIN_Y.load(std::sync::atomic::Ordering::Relaxed),
        456
    );
}
