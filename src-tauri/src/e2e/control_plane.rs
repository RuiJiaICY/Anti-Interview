//! Tauri commands the harness driver invokes over IPC to drive E2E tests.
//!
//! All commands here are gated behind `--features e2e-harness`. They are NOT
//! registered in the production build's specta builder, so the user-facing
//! binary cannot accidentally expose them.

use std::sync::atomic::Ordering;

use tauri::WebviewWindow;

use crate::commands::{AppState, AsrHandle, CancelFlag, MicCaptureHandle, SolvingFlag};
use crate::e2e::{event_log, mock_asr, mock_llm, snapshot};

#[tauri::command]
#[specta::specta]
pub async fn e2e_get_state_snapshot(
    state: tauri::State<'_, AppState>,
    cancel_flag: tauri::State<'_, CancelFlag>,
    solving_flag: tauri::State<'_, SolvingFlag>,
) -> Result<snapshot::StateSnapshot, String> {
    let s = state.lock().map_err(|e| e.to_string())?;
    Ok(snapshot::StateSnapshot {
        stage: s.stage,
        audio_active: s.audio_active,
        visible: s.visible,
        opacity: s.opacity,
        hints: s.hints.clone(),
        code_language: s.code_language.clone(),
        max_history_rounds: s.max_history_rounds,
        last_screenshot_size: s.last_screenshot.as_ref().map(|b| b.len()).unwrap_or(0),
        audio_rounds_count: s.audio_rounds.len(),
        round_counter: s.round_counter,
        solve_counter: s.solve_counter,
        solving_flag: solving_flag.0.load(Ordering::SeqCst),
        cancel_flag: cancel_flag.0.load(Ordering::SeqCst),
    })
}

#[tauri::command]
#[specta::specta]
pub async fn e2e_get_window_snapshot(
    window: WebviewWindow,
) -> Result<snapshot::WindowSnapshot, String> {
    let size = window.outer_size().map_err(|e| e.to_string())?;
    let pos = window.outer_position().map_err(|e| e.to_string())?;
    let scale = window.scale_factor().unwrap_or(1.0);
    let logical_w = (size.width as f64 / scale) as u32;
    let logical_h = (size.height as f64 / scale) as u32;

    #[allow(unused_mut)]
    let mut win_ex_style: i64 = 0;
    #[allow(unused_mut)]
    let mut display_affinity_excluded = false;
    #[allow(unused_mut)]
    let mut is_topmost = false;
    #[cfg(target_os = "windows")]
    if let Ok(hwnd) = window.hwnd() {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{
            GetWindowDisplayAffinity, GetWindowLongPtrW, GWL_EXSTYLE, WDA_EXCLUDEFROMCAPTURE,
            WS_EX_TOPMOST,
        };
        unsafe {
            let h = HWND(hwnd.0 as *mut _);
            win_ex_style = GetWindowLongPtrW(h, GWL_EXSTYLE) as i64;
            let mut affinity: u32 = 0;
            if GetWindowDisplayAffinity(h, &mut affinity).is_ok() {
                display_affinity_excluded = affinity == WDA_EXCLUDEFROMCAPTURE.0;
            }
            is_topmost = (win_ex_style as u32 & WS_EX_TOPMOST.0) == WS_EX_TOPMOST.0;
        }
    }

    // mac-only fields: compute in a single expression so non-macos builds get
    // the trivial (false, 0, 0, false) without dead assignments.
    #[cfg(target_os = "macos")]
    let (mac_real_panel_alive, mac_panel_level, mac_panel_collection_behavior, mac_panel_visible) = {
        let ptr = crate::window::get_real_panel();
        if ptr != 0 {
            use objc2::msg_send;
            use objc2::runtime::AnyObject;
            // SAFETY: REAL_PANEL_PTR is non-zero only after
            // lib.rs::install_macos_real_panel ran std::mem::forget on a
            // retained NSPanel, so the pointer lives for the process.
            unsafe {
                let panel = ptr as *mut AnyObject;
                let level: i64 = msg_send![panel, level];
                // NSWindow collectionBehavior returns NSWindowCollectionBehavior
                // which is NSUInteger (usize). Cast to u64 for ABI stability.
                let raw: usize = msg_send![panel, collectionBehavior];
                let visible: bool = msg_send![panel, isVisible];
                (true, level, raw as u64, visible)
            }
        } else {
            (false, 0_i64, 0_u64, false)
        }
    };
    #[cfg(not(target_os = "macos"))]
    let (mac_real_panel_alive, mac_panel_level, mac_panel_collection_behavior, mac_panel_visible) =
        (false, 0_i64, 0_u64, false);

    Ok(snapshot::WindowSnapshot {
        logical_width: logical_w,
        logical_height: logical_h,
        outer_x: pos.x,
        outer_y: pos.y,
        win_ex_style,
        display_affinity_excluded,
        is_topmost,
        mac_real_panel_alive,
        mac_panel_level,
        mac_panel_collection_behavior,
        mac_panel_visible,
        focusable: crate::window::FOCUSABLE.load(Ordering::SeqCst),
        ignore_cursor: crate::window::IGNORE_CURSOR.load(Ordering::SeqCst),
        window_alpha: crate::window::WINDOW_ALPHA.load(Ordering::SeqCst),
    })
}

/// Install a scripted token sequence as the next mock LLM response. Each
/// solve call drains the script — call again before each solve to refresh.
#[tauri::command]
#[specta::specta]
pub async fn e2e_set_mock_llm_provider(
    steps: Vec<mock_llm::MockLlmStep>,
) -> Result<(), String> {
    mock_llm::install(steps).await;
    Ok(())
}

/// Install a scripted ASR event sequence. Next `audio_toggle` consumes it.
#[tauri::command]
#[specta::specta]
pub async fn e2e_set_mock_asr_provider(
    steps: Vec<mock_asr::MockAsrStep>,
) -> Result<(), String> {
    mock_asr::install(steps).await;
    Ok(())
}

/// Read back the most recent payload the mock LLM observed — lets the harness
/// assert prompts/hints/code-language propagation.
#[tauri::command]
#[specta::specta]
pub async fn e2e_get_captured_llm_call() -> Result<Option<mock_llm::CapturedLlmCall>, String> {
    Ok(mock_llm::captured_call().await)
}

/// Number of i16 PCM samples the production audio pipeline pushed into the
/// mock ASR session since the last reset. Proves cpal (mac) / WebAudio
/// (windows) actually delivered audio.
#[tauri::command]
#[specta::specta]
pub async fn e2e_get_observed_pcm_count() -> Result<usize, String> {
    Ok(mock_asr::observed_pcm_sample_count().await)
}

/// Hard reset: cancel any in-flight solve, clear audio_rounds, drop the
/// captured LLM call and observed PCM, reset round/solve counters, set stage
/// back to Idle. Lets a single test driver run multiple scenarios serially
/// without restarting the binary.
#[tauri::command]
#[specta::specta]
pub async fn e2e_reset_runtime_state(
    state: tauri::State<'_, AppState>,
    cancel_flag: tauri::State<'_, CancelFlag>,
    solving_flag: tauri::State<'_, SolvingFlag>,
    asr_handle: tauri::State<'_, AsrHandle>,
    mic_capture: tauri::State<'_, MicCaptureHandle>,
) -> Result<(), String> {
    cancel_flag.0.store(true, Ordering::SeqCst);
    solving_flag.0.store(false, Ordering::SeqCst);

    {
        let mut handle = asr_handle.lock().await;
        *handle = None;
        let mut mic = mic_capture.lock().await;
        *mic = None;
    }

    {
        let mut s = state.lock().map_err(|e| e.to_string())?;
        s.last_screenshot = None;
        s.audio_rounds.clear();
        s.round_counter = 0;
        s.solve_counter = 0;
        s.audio_active = false;
        s.stage = crate::state::AppStage::Idle;
        s.hints.clear();
    }

    mock_llm::reset_captured_call().await;
    mock_asr::reset_observed_pcm().await;
    event_log::clear_log();

    cancel_flag.0.store(false, Ordering::SeqCst);
    Ok(())
}

/// Synthetic PCM injection — when no real microphone is available (CI), the
/// harness can drive the audio pipeline by calling this command after
/// `audio_toggle`. Mirrors what `audio_chunk` does on the Windows WebAudio
/// path. Returns the number of samples accepted.
#[tauri::command]
#[specta::specta]
pub async fn e2e_inject_pcm(
    asr_handle: tauri::State<'_, AsrHandle>,
    samples: Vec<i16>,
) -> Result<usize, String> {
    let n = samples.len();
    let tx = {
        let h = asr_handle.lock().await;
        h.as_ref().cloned()
    };
    if let Some(tx) = tx {
        tx.send(samples).await.map_err(|e| e.to_string())?;
        Ok(n)
    } else {
        Err("no_active_asr_session".into())
    }
}

/// Quietly emit a test event so the harness can prove the event listener
/// pipeline is functional before kicking off real flows.
#[tauri::command]
#[specta::specta]
pub async fn e2e_ping(_app: tauri::AppHandle) -> Result<String, String> {
    Ok("pong".into())
}

/// Snapshot the harness-side event log. Each entry has a sequence number for
/// strict ordering assertions ("round-committed must arrive before the first
/// stream-chunk of the same round") and a JSON-encoded payload for content
/// matching. Use `e2e_clear_event_log` (or `e2e_reset_runtime_state`) between
/// scenarios to avoid stale entries.
#[tauri::command]
#[specta::specta]
pub async fn e2e_get_event_log() -> Result<Vec<event_log::EventEntry>, String> {
    Ok(event_log::read_log())
}

/// Drop every entry from the event log. Cheaper than `reset_runtime_state`
/// when the test only needs to forget previous events.
#[tauri::command]
#[specta::specta]
pub async fn e2e_clear_event_log() -> Result<(), String> {
    event_log::clear_log();
    Ok(())
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct HitTestSnapshot {
    pub rect_count: usize,
    /// `point_in_rect` for the (x, y) the harness asked about. None when the
    /// caller passed nulls (just wants the count).
    pub point_in_rect: Option<bool>,
}

/// Probe the cursor hit-test cache. The frontend's MouseEventTracker syncs
/// rects via `sync_interactive_rects` every 200 ms; this lets the harness
/// assert that (1) those rects landed in the cache, and (2) the
/// `point_in_interactive_rect` predicate matches expectations for a chosen
/// point. Both are needed to prove the click-through routing logic works
/// end-to-end without observing actual cursor movements.
///
/// Note: MouseEventTracker on the page polls and re-syncs rects every 200 ms.
/// For deterministic point-in-rect probes use `e2e_probe_hit_test` instead,
/// which sets the rects and queries the point in a single backend tick.
#[tauri::command]
#[specta::specta]
pub async fn e2e_get_hit_test_snapshot(
    probe_x: Option<f64>,
    probe_y: Option<f64>,
) -> Result<HitTestSnapshot, String> {
    let rect_count = crate::hit_test::rect_count();
    let point_in_rect = match (probe_x, probe_y) {
        (Some(x), Some(y)) => Some(crate::hit_test::point_in_interactive_rect(x, y)),
        _ => None,
    };
    Ok(HitTestSnapshot {
        rect_count,
        point_in_rect,
    })
}

/// Atomic alternative to set-then-probe: install `rects` into the hit-test
/// cache and query `(probe_x, probe_y)` in the same call. Used by the
/// runtime harness to defeat MouseEventTracker's 200 ms re-sync race.
#[tauri::command]
#[specta::specta]
pub async fn e2e_probe_hit_test(
    rects: Vec<[f64; 4]>,
    probe_x: f64,
    probe_y: f64,
) -> Result<HitTestSnapshot, String> {
    crate::hit_test::sync_interactive_rects(rects);
    Ok(HitTestSnapshot {
        rect_count: crate::hit_test::rect_count(),
        point_in_rect: Some(crate::hit_test::point_in_interactive_rect(probe_x, probe_y)),
    })
}
