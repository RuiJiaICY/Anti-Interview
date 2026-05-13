//! BUG 1 — overlay first-launch placement.
//!
//! Pure-function test for `window::resolve_initial_position`. We only assert
//! the math; integration with `WebviewWindow` is exercised at runtime, where
//! the values feed `set_position`.

#![cfg(feature = "shared")]

use anti_interview_lib::config::OverlaySection;
use anti_interview_lib::window::resolve_initial_position;

#[test]
fn first_run_uses_top_center() {
    let cfg = OverlaySection::default();
    assert_eq!(cfg.last_x, None);
    assert_eq!(cfg.last_y, None);
    let (x, y) = resolve_initial_position(&cfg, 1920, 780);
    assert_eq!((x, y), (570, 24));
}

#[test]
fn returning_user_uses_saved_position() {
    let mut cfg = OverlaySection::default();
    cfg.last_x = Some(100);
    cfg.last_y = Some(200);
    let (x, y) = resolve_initial_position(&cfg, 1920, 780);
    assert_eq!((x, y), (100, 200));
}

#[test]
fn partial_saved_position_falls_back_to_top_center() {
    let mut cfg = OverlaySection::default();
    cfg.last_x = Some(100);
    cfg.last_y = None;
    let (x, y) = resolve_initial_position(&cfg, 1920, 780);
    assert_eq!((x, y), (570, 24));

    let mut cfg = OverlaySection::default();
    cfg.last_x = None;
    cfg.last_y = Some(200);
    let (x, y) = resolve_initial_position(&cfg, 1920, 780);
    assert_eq!((x, y), (570, 24));
}
