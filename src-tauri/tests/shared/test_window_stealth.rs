//! Phase 1 / T1.1 — port of source test_window_stealth.rs.
//!
//! Adapted: source used `height_for_stage(stage: &str)` + `STAGE_HEIGHTS`
//! const; AntiInterview uses an `AppStage` enum (PLAN §2). Atomics and
//! semantics unchanged.

#![cfg(feature = "shared")]

use anti_interview_lib::state::AppStage;
use anti_interview_lib::window;
use std::sync::atomic::Ordering;

#[test]
fn height_for_idle() {
    assert_eq!(window::height_for_stage(AppStage::Idle), 48);
}

#[test]
fn height_for_captured() {
    assert_eq!(window::height_for_stage(AppStage::Captured), 48);
}

#[test]
fn height_for_thinking() {
    assert_eq!(window::height_for_stage(AppStage::Thinking), 200);
}

#[test]
fn height_for_result() {
    assert_eq!(window::height_for_stage(AppStage::Result), 600);
}

#[test]
fn height_for_complete() {
    assert_eq!(window::height_for_stage(AppStage::Complete), 600);
}

#[test]
fn height_for_audio() {
    assert_eq!(window::height_for_stage(AppStage::Audio), 650);
}

#[test]
fn height_for_settings() {
    assert_eq!(window::height_for_stage(AppStage::Settings), 480);
}

#[test]
fn all_heights_are_positive() {
    let stages = [
        AppStage::Idle,
        AppStage::Captured,
        AppStage::Thinking,
        AppStage::Result,
        AppStage::Complete,
        AppStage::Audio,
        AppStage::Settings,
    ];
    for s in stages {
        assert!(window::height_for_stage(s) > 0, "stage {:?} should have positive height", s);
    }
}

#[test]
fn window_alpha_store_and_load() {
    let original = window::WINDOW_ALPHA.load(Ordering::SeqCst);
    window::WINDOW_ALPHA.store(200, Ordering::SeqCst);
    assert_eq!(window::WINDOW_ALPHA.load(Ordering::SeqCst), 200);
    window::WINDOW_ALPHA.store(original, Ordering::SeqCst);
}

#[test]
fn ignore_cursor_store_and_load() {
    let original = window::IGNORE_CURSOR.load(Ordering::SeqCst);
    window::IGNORE_CURSOR.store(false, Ordering::SeqCst);
    assert!(!window::IGNORE_CURSOR.load(Ordering::SeqCst));
    window::IGNORE_CURSOR.store(true, Ordering::SeqCst);
    assert!(window::IGNORE_CURSOR.load(Ordering::SeqCst));
    window::IGNORE_CURSOR.store(original, Ordering::SeqCst);
}

#[test]
fn focusable_store_and_load() {
    let original = window::FOCUSABLE.load(Ordering::SeqCst);
    window::FOCUSABLE.store(true, Ordering::SeqCst);
    assert!(window::FOCUSABLE.load(Ordering::SeqCst));
    window::FOCUSABLE.store(false, Ordering::SeqCst);
    assert!(!window::FOCUSABLE.load(Ordering::SeqCst));
    window::FOCUSABLE.store(original, Ordering::SeqCst);
}

#[test]
fn apply_display_affinity_no_panic_on_invalid_hwnd() {
    let _ = window::apply_display_affinity(0);
}
