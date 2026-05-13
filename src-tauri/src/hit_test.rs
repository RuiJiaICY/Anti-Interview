//! Cross-platform interactive-rect cache.
//!
//! Frontend's `MouseEventTracker` syncs CSS-pixel rects every 200 ms via the
//! `sync_interactive_rects` IPC command. The 60 Hz cursor poll thread reads
//! these to decide whether to set or clear `WS_EX_TRANSPARENT`.
//!
//! Per PLAN §1A, AntiInterview adopts the macOS-style "rects in Rust" pattern
//! for Windows too — no per-platform divergence.

use std::sync::Mutex;

/// Cached interactive element rects: `[x, y, width, height]` in CSS pixels,
/// relative to the overlay window's top-left corner.
static INTERACTIVE_RECTS: Mutex<Vec<[f64; 4]>> = Mutex::new(Vec::new());

/// IPC: frontend pushes the current rect set every 200 ms + on stage change.
#[tauri::command]
#[specta::specta]
pub fn sync_interactive_rects(rects: Vec<[f64; 4]>) {
    if let Ok(mut guard) = INTERACTIVE_RECTS.lock() {
        *guard = rects;
    }
}

/// Pure check — does the given CSS-pixel point fall inside any cached rect?
/// Boundaries are inclusive.
pub fn point_in_interactive_rect(css_x: f64, css_y: f64) -> bool {
    let rects = match INTERACTIVE_RECTS.lock() {
        Ok(g) => g,
        Err(p) => p.into_inner(),
    };
    rects.iter().any(|r| {
        css_x >= r[0] && css_x <= r[0] + r[2] && css_y >= r[1] && css_y <= r[1] + r[3]
    })
}

/// Test/inspection helper — returns the number of currently cached rects.
pub fn rect_count() -> usize {
    INTERACTIVE_RECTS.lock().map(|g| g.len()).unwrap_or(0)
}
