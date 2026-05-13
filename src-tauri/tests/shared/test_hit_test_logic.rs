//! Phase 2 / T2.3 — interactive-rect cache port.
//!
//! Source gated this whole module on `#[cfg(target_os = "macos")]`;
//! AntiInterview runs the same logic on Windows too (PLAN §1A).
//! Renamed: `update_interactive_rects` → `sync_interactive_rects`.

#![cfg(feature = "shared")]

use anti_interview_lib::hit_test;
use std::sync::Mutex;

// Serialize tests that touch the global rect cache.
static GUARD: Mutex<()> = Mutex::new(());

#[test]
fn sync_interactive_rects_does_not_panic() {
    let _g = GUARD.lock().unwrap();
    hit_test::sync_interactive_rects(vec![[10.0, 20.0, 100.0, 30.0], [200.0, 0.0, 50.0, 50.0]]);
    assert_eq!(hit_test::rect_count(), 2);
}

#[test]
fn sync_empty_rects() {
    let _g = GUARD.lock().unwrap();
    hit_test::sync_interactive_rects(vec![]);
    assert_eq!(hit_test::rect_count(), 0);
}

#[test]
fn point_inside_single_rect() {
    let _g = GUARD.lock().unwrap();
    hit_test::sync_interactive_rects(vec![[10.0, 20.0, 100.0, 30.0]]);
    assert!(hit_test::point_in_interactive_rect(50.0, 35.0));
}

#[test]
fn point_outside_single_rect() {
    let _g = GUARD.lock().unwrap();
    hit_test::sync_interactive_rects(vec![[10.0, 20.0, 100.0, 30.0]]);
    assert!(!hit_test::point_in_interactive_rect(5.0, 35.0));
    assert!(!hit_test::point_in_interactive_rect(50.0, 55.0));
}

#[test]
fn point_on_boundary_inclusive() {
    let _g = GUARD.lock().unwrap();
    hit_test::sync_interactive_rects(vec![[10.0, 20.0, 100.0, 30.0]]);
    assert!(hit_test::point_in_interactive_rect(10.0, 25.0)); // left
    assert!(hit_test::point_in_interactive_rect(110.0, 25.0)); // right
    assert!(hit_test::point_in_interactive_rect(50.0, 20.0)); // top
    assert!(hit_test::point_in_interactive_rect(50.0, 50.0)); // bottom
}

#[test]
fn point_in_multiple_rects() {
    let _g = GUARD.lock().unwrap();
    hit_test::sync_interactive_rects(vec![
        [10.0, 10.0, 50.0, 20.0],
        [200.0, 200.0, 30.0, 30.0],
    ]);
    assert!(hit_test::point_in_interactive_rect(30.0, 20.0));
    assert!(hit_test::point_in_interactive_rect(215.0, 215.0));
    assert!(!hit_test::point_in_interactive_rect(100.0, 100.0));
}

#[test]
fn empty_rects_always_false() {
    let _g = GUARD.lock().unwrap();
    hit_test::sync_interactive_rects(vec![]);
    assert!(!hit_test::point_in_interactive_rect(50.0, 50.0));
    assert!(!hit_test::point_in_interactive_rect(0.0, 0.0));
}

#[test]
fn update_replaces_old_rects() {
    let _g = GUARD.lock().unwrap();
    hit_test::sync_interactive_rects(vec![[0.0, 0.0, 100.0, 100.0]]);
    assert!(hit_test::point_in_interactive_rect(50.0, 50.0));
    hit_test::sync_interactive_rects(vec![[500.0, 500.0, 10.0, 10.0]]);
    assert!(!hit_test::point_in_interactive_rect(50.0, 50.0));
    assert!(hit_test::point_in_interactive_rect(505.0, 505.0));
}
