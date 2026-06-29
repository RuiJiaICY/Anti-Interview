//! IPC handlers — Phase-2 skeleton.
//!
//! Per PLAN §3A this file holds the 8 SPEC-§4 commands plus support cmds.
//! Phases 3 + 5 add `capture`, `solve`, `audio_toggle`, `audio_solve`. Here we
//! land the always-present commands first.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::sync::Mutex as StdMutex;
use tauri::{AppHandle, Emitter, WebviewWindow};
use tokio::sync::Mutex;

// Re-alias for the AppState type below: the shared InnerState lives behind
// std::sync::Mutex (synchronous; locks held briefly), but the AsrHandle
// holds a tokio::sync::Mutex-protected box (async, held across awaits).
type SyncMutex<T> = StdMutex<T>;

// Trait import is needed in the production path where `provider` is the
// concrete `VolcanoArkProvider` and `provider.connect(lang)` is resolved via
// trait method lookup. Under `e2e-harness` `provider` is already `Arc<dyn
// AsrProvider>`, so the trait import becomes unused.
#[cfg(not(feature = "e2e-harness"))]
use crate::audio::AsrProvider;
use crate::config::AppConfig;
use crate::llm::client;
use crate::state::{AppStage, InnerState};
use crate::window;

/// Build (or resolve a mocked) LLM provider for `solve` / `audio_solve`.
///
/// Production: forwards to [`client::build_provider`] and wraps the resulting
/// `Box<dyn LlmProvider>` into an `Arc<dyn LlmProvider>` so both call sites
/// can store + share it across the spawned stream task uniformly.
///
/// `e2e-harness` feature: if the test driver installed a scripted mock via
/// `e2e_set_mock_llm_provider`, return that instead. The cfg branch compiles
/// to a no-op early-return in production.
fn resolve_llm_provider(
    cfg: &AppConfig,
    http: &reqwest::Client,
) -> Result<std::sync::Arc<dyn crate::llm::LlmProvider>, String> {
    #[cfg(feature = "e2e-harness")]
    if let Some(mock) = crate::e2e::mock_llm() {
        return Ok(mock);
    }
    let boxed = client::build_provider(&cfg.llm, http.clone())?;
    Ok(std::sync::Arc::from(boxed))
}

pub type AppState = Arc<SyncMutex<InnerState>>;
pub type HttpClient = reqwest::Client;

pub struct CancelFlag(pub Arc<AtomicBool>);
pub struct SolvingFlag(pub Arc<AtomicBool>);

#[tauri::command]
#[specta::specta]
pub async fn set_stage(
    window: WebviewWindow,
    state: tauri::State<'_, AppState>,
    stage: AppStage,
) -> Result<(), String> {
    {
        let mut s = state.lock().map_err(|e| e.to_string())?;
        s.stage = stage;
    }

    // LogicalSize so Tauri scales by the monitor's DPI factor — using
    // the physical-pixel constructor here would clip the panel on
    // high-DPI displays (e.g. 200%/225% scaling makes the window
    // roughly half the height the React layout was designed for).
    // Mirrors InstantAnswer; test_stage_events_contract enforces it.
    let height = window::height_for_stage(stage);
    let _ = window.set_size(tauri::LogicalSize::new(780u32, height));

    #[cfg(target_os = "windows")]
    if let Ok(hwnd) = window.hwnd() {
        window::apply_win32_stealth(hwnd.0 as isize);
        window::apply_display_affinity(hwnd.0 as isize);
    }

    // macOS: Tauri's `set_size` above only changed the off-screen empty
    // window's bounds. To resize the visible NSPanel, dispatch onto the
    // main thread (AppKit calls off-main crash on Apple Silicon) and call
    // setFrame_display, anchoring the TOP edge so the topbar stays put as
    // the panel grows downward. Cocoa's bottom-left origin means we have
    // to subtract the height delta from origin.y to keep top fixed.
    #[cfg(target_os = "macos")]
    {
        let ptr = window::get_real_panel();
        if ptr != 0 {
            let h = height as f64;
            dispatch::Queue::main().exec_async(move || {
                use objc2_app_kit::NSWindow;
                use objc2_foundation::{NSPoint, NSRect, NSSize};
                unsafe {
                    let ns_win = &*(ptr as *const NSWindow);
                    let frame = ns_win.frame();
                    let new_y = frame.origin.y + frame.size.height - h;
                    let new_frame = NSRect::new(
                        NSPoint::new(frame.origin.x, new_y),
                        NSSize::new(frame.size.width, h),
                    );
                    ns_win.setFrame_display(new_frame, true);
                }
            });
        }
    }

    // Resize-only contract: the frontend calls this command purely to grow or
    // shrink the overlay; echoing a stage event back would let onStateChange
    // treat it as a real backend transition and cascade captured -> thinking
    // with no actual solve in flight. See InstantAnswer's set_stage for the
    // same contract; test_set_stage_contract enforces it.
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn get_config() -> Result<AppConfig, String> {
    Ok(crate::config::load_config())
}

#[tauri::command]
#[specta::specta]
pub async fn set_config(value: AppConfig) -> Result<(), String> {
    crate::config::save_config(&value)
}

#[tauri::command]
#[specta::specta]
pub async fn cancel_solve(
    cancel_flag: tauri::State<'_, CancelFlag>,
    solving_flag: tauri::State<'_, SolvingFlag>,
) -> Result<(), String> {
    eprintln!("[cmd:cancel_solve] CALLED");
    cancel_flag.0.store(true, Ordering::SeqCst);
    solving_flag.0.store(false, Ordering::SeqCst);
    Ok(())
}

// ── Support commands (small window controls) ────────────────────────────────

#[tauri::command]
#[specta::specta]
pub fn set_focusable(window: WebviewWindow, focusable: bool) {
    window::FOCUSABLE.store(focusable, Ordering::SeqCst);
    #[cfg(target_os = "windows")]
    if let Ok(hwnd) = window.hwnd() {
        window::apply_win32_stealth(hwnd.0 as isize);
    }
    let _ = window;
}

#[tauri::command]
#[specta::specta]
pub fn set_opacity(window: WebviewWindow, state: tauri::State<'_, AppState>, alpha: u8) {
    {
        let mut s = state.lock().expect("state lock");
        s.opacity = (alpha as f64 / 255.0).clamp(0.1, 1.0);
    }
    apply_opacity_to_window(&window, alpha as f64 / 255.0);
}

/// Adjust opacity by a delta, clamped to [0.1, 1.0]. Returns the new value
/// so the frontend can update its display state. Persists to config so the
/// choice survives restart. Applies to the on-screen surface on both
/// platforms (Win32 layered alpha, NSPanel.alphaValue on Mac).
///
/// Was previously a frontend-only `Promise.resolve(1.0)` stub — Alt+[ /
/// Alt+] were registered but did nothing. Now wired all the way through.
#[tauri::command]
#[specta::specta]
pub async fn adjust_opacity(
    window: WebviewWindow,
    state: tauri::State<'_, AppState>,
    delta: f64,
) -> Result<f64, String> {
    let new_opacity = {
        let mut s = state.lock().map_err(|e| e.to_string())?;
        let next = (s.opacity + delta).clamp(0.1, 1.0);
        // Round to 1 decimal to keep keyboard increments predictable
        // (avoids 0.6 + 0.1 → 0.7000000000001 drift).
        let next = (next * 10.0).round() / 10.0;
        s.opacity = next;
        next
    };

    // Persist so the user's chosen opacity survives a restart.
    let mut cfg = crate::config::load_config();
    cfg.overlay.opacity = new_opacity;
    let _ = crate::config::save_config(&cfg);

    apply_opacity_to_window(&window, new_opacity);
    Ok(new_opacity)
}

/// Single source of truth for "make the visible overlay alpha = N".
/// Splits per platform: Windows updates the layered-window alpha via
/// SetLayeredWindowAttributes (re-driven through `apply_win32_stealth`);
/// macOS calls `setAlphaValue:` on the real NSPanel (the Tauri-managed
/// NSWindow is empty / off-screen so its alpha is irrelevant).
#[allow(unused)]
fn apply_opacity_to_window(window: &WebviewWindow, opacity: f64) {
    let alpha_u8 = (opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
    window::WINDOW_ALPHA.store(alpha_u8, Ordering::SeqCst);

    #[cfg(target_os = "windows")]
    if let Ok(hwnd) = window.hwnd() {
        window::apply_win32_stealth(hwnd.0 as isize);
    }

    #[cfg(target_os = "macos")]
    {
        let ptr = window::get_real_panel();
        if ptr != 0 {
            dispatch::Queue::main().exec_async(move || {
                use objc2::msg_send;
                use objc2::runtime::AnyObject;
                unsafe {
                    let panel = ptr as *mut AnyObject;
                    let _: () = msg_send![panel, setAlphaValue: opacity];
                }
            });
        }
    }
}

/// Set the user-supplied "extra hints" string that gets appended to the
/// LLM prompt. `Alt+T` (deep thinking) flips this between empty and
/// `"deep_thinking: enabled"`. Was a frontend-only stub before this
/// command existed — `state.hints` was always empty and the LLM never
/// saw the deep-thinking signal.
#[tauri::command]
#[specta::specta]
pub async fn set_hints(
    state: tauri::State<'_, AppState>,
    hints: String,
) -> Result<(), String> {
    let mut s = state.lock().map_err(|e| e.to_string())?;
    s.hints = hints;
    Ok(())
}

/// Set the programming language hint used in the LLM prompt template.
/// Persisted so the choice survives restart. Was a frontend-only stub
/// before — the SettingsPanel dropdown updated UI text but the prompt
/// kept using `config.toml`'s default.
#[tauri::command]
#[specta::specta]
pub async fn set_code_language(
    state: tauri::State<'_, AppState>,
    language: String,
) -> Result<(), String> {
    {
        let mut s = state.lock().map_err(|e| e.to_string())?;
        s.code_language = language.clone();
    }
    let mut cfg = crate::config::load_config();
    cfg.app.programming_language = language;
    let _ = crate::config::save_config(&cfg);
    Ok(())
}

/// Set how many prior audio rounds to include when building the audio
/// prompt's history block. Persisted. Was a frontend-only stub —
/// `state.max_history_rounds` only ever held the boot-time config value.
#[tauri::command]
#[specta::specta]
pub async fn set_max_history_rounds(
    state: tauri::State<'_, AppState>,
    rounds: usize,
) -> Result<(), String> {
    let clamped = rounds.min(10);
    {
        let mut s = state.lock().map_err(|e| e.to_string())?;
        s.max_history_rounds = clamped;
    }
    let mut cfg = crate::config::load_config();
    cfg.app.max_history_rounds = clamped;
    let _ = crate::config::save_config(&cfg);
    Ok(())
}

/// Hard reset of the per-session state: drop the cached screenshot,
/// drop accumulated audio rounds, reset round counter, and signal any
/// in-flight LLM stream to cancel. Frontend's Alt+R only used to reset
/// React state — Rust state.audio_rounds / last_screenshot kept growing
/// silently, so subsequent `audio_solve` calls would carry stale history.
#[tauri::command]
#[specta::specta]
pub async fn clear(
    state: tauri::State<'_, AppState>,
    cancel_flag: tauri::State<'_, CancelFlag>,
    solving_flag: tauri::State<'_, SolvingFlag>,
) -> Result<(), String> {
    eprintln!("[cmd:clear] CALLED");
    cancel_flag.0.store(true, Ordering::SeqCst);
    solving_flag.0.store(false, Ordering::SeqCst);
    let mut s = state.lock().map_err(|e| e.to_string())?;
    s.last_screenshot = None;
    s.audio_rounds.clear();
    s.round_counter = 0;
    s.stage = AppStage::Idle;
    eprintln!("[cmd:clear] state reset complete");
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn toggle_visibility(window: WebviewWindow, state: tauri::State<'_, AppState>) {
    let mut s = state.lock().expect("state lock");
    s.visible = !s.visible;
    let visible = s.visible;
    drop(s);

    if visible {
        let _ = window.show();
    } else {
        let _ = window.hide();
    }

    // macOS: Tauri's show/hide above only affects the off-screen empty
    // window. Order the real NSPanel front/out to actually toggle what the
    // user sees. Dispatch to main thread for AppKit safety.
    #[cfg(target_os = "macos")]
    {
        let ptr = window::get_real_panel();
        if ptr != 0 {
            dispatch::Queue::main().exec_async(move || {
                use objc2::msg_send;
                use objc2::runtime::AnyObject;
                unsafe {
                    let panel = ptr as *mut AnyObject;
                    if visible {
                        let _: () = msg_send![panel, orderFrontRegardless];
                    } else {
                        let _: () = msg_send![panel, orderOut: std::ptr::null_mut::<AnyObject>()];
                    }
                }
            });
        }
    }
    let _ = window;
}

#[tauri::command]
#[specta::specta]
pub fn move_window(window: WebviewWindow, dx: i32, dy: i32) {
    let cur = match window.outer_position() {
        Ok(p) => p,
        Err(_) => return,
    };
    let new_x = cur.x + dx;
    let new_y = cur.y + dy;
    let _ = window.set_position(tauri::PhysicalPosition::new(new_x, new_y));

    // macOS: shift the real NSPanel by the same logical delta. Cocoa Y is
    // flipped relative to Tauri (origin at bottom of screen, increases
    // upward), so subtract dy from origin.y to match a "Tauri y += dy"
    // motion. Dispatch to main thread for AppKit safety.
    #[cfg(target_os = "macos")]
    {
        let ptr = window::get_real_panel();
        if ptr != 0 {
            let dxf = dx as f64;
            let dyf = dy as f64;
            dispatch::Queue::main().exec_async(move || {
                use objc2_app_kit::NSWindow;
                use objc2_foundation::{NSPoint, NSRect};
                unsafe {
                    let ns_win = &*(ptr as *const NSWindow);
                    let frame = ns_win.frame();
                    let new_frame = NSRect::new(
                        NSPoint::new(frame.origin.x + dxf, frame.origin.y - dyf),
                        frame.size,
                    );
                    ns_win.setFrame_display(new_frame, true);
                }
            });
        }
    }

    let mut cfg = crate::config::load_config();
    cfg.overlay.last_x = Some(new_x);
    cfg.overlay.last_y = Some(new_y);
    let _ = crate::config::save_config(&cfg);
}

#[tauri::command]
#[specta::specta]
pub fn quit_app(app: AppHandle) {
    app.exit(0);
}

// ── Capture + Solve ─────────────────────────────────────────────────────────

#[derive(serde::Serialize, Clone)]
struct ScreenshotEvent {
    #[serde(rename = "imageB64")]
    image_b64: String,
}

#[tauri::command]
#[specta::specta]
pub async fn capture(
    window: WebviewWindow,
    state: tauri::State<'_, AppState>,
) -> Result<(), String> {
    eprintln!("[cmd:capture] CALLED");

    // Mac-only: hide the panel before grabbing the display so the LLM
    // doesn't see our own overlay in the screenshot. Windows uses
    // SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE) which excludes the
    // overlay from GDI capture at the OS level — no per-shot dance needed.
    // Mac's setSharingType=0 only affects ScreenCaptureKit / CGWindowList;
    // CGDisplay.image() (capture::capture_screen on Mac) sees through it.
    // Mirrors InstantAnswer's MISS-1 fix: alpha=0 → sleep → capture →
    // restore alpha. The 50 ms is enough for the compositor to flush.
    #[cfg(target_os = "macos")]
    let saved_opacity: f64 = {
        let s = state.lock().map_err(|e| e.to_string())?;
        s.opacity
    };
    #[cfg(target_os = "macos")]
    {
        let ptr = window::get_real_panel();
        if ptr != 0 {
            dispatch::Queue::main().exec_sync(move || {
                use objc2::msg_send;
                use objc2::runtime::AnyObject;
                unsafe {
                    let panel = ptr as *mut AnyObject;
                    let _: () = msg_send![panel, setAlphaValue: 0.0_f64];
                }
            });
        }
        // 50 ms gives the WindowServer compositor time to apply the alpha
        // before we ask CoreGraphics for a frame buffer copy. Shorter
        // delays occasionally still capture the panel mid-fade.
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }

    let bytes_result = crate::capture::capture_screen();

    // Restore overlay alpha regardless of capture success/failure so a
    // failed capture doesn't leave the panel invisible.
    #[cfg(target_os = "macos")]
    {
        let ptr = window::get_real_panel();
        if ptr != 0 {
            dispatch::Queue::main().exec_async(move || {
                use objc2::msg_send;
                use objc2::runtime::AnyObject;
                unsafe {
                    let panel = ptr as *mut AnyObject;
                    let _: () = msg_send![panel, setAlphaValue: saved_opacity];
                }
            });
        }
    }

    let bytes = bytes_result?;
    eprintln!("[cmd:capture] capture_screen ok ({} bytes)", bytes.len());
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);

    {
        let mut s = state.lock().map_err(|e| e.to_string())?;
        s.last_screenshot = Some(bytes);
        s.stage = AppStage::Captured;
    }

    let _ = window.emit("screenshot-captured", ScreenshotEvent { image_b64: b64 });
    let _ = window.emit("stage-changed", AppStage::Captured);
    eprintln!("[cmd:capture] emitted stage-changed:Captured");
    Ok(())
}

// ── Audio (T5.4 + T5.5) ─────────────────────────────────────────────────────
//
// On Windows the frontend (React + WebAudio) captures PCM in the browser and
// forwards chunks via `audio_chunk` IPC. On macOS WKWebView neither
// AudioWorklet's `process()` nor `ScriptProcessorNode.onaudioprocess` ever
// fires for our getUserMedia stream — same Tauri/wry version, same
// entitlements as InstantAnswer, but the audio thread silently never
// schedules. As a Mac-side fallback we capture mic audio in Rust via cpal
// (audio::capture::start) and push PCM directly into the same mpsc::Sender
// the WebAudio path would have used. Frontend-side `usePCMCapture` still
// runs and is harmless when its `onaudioprocess` doesn't fire.

pub type AsrHandle = Arc<Mutex<Option<tokio::sync::mpsc::Sender<Vec<i16>>>>>;
/// macOS-only handle to the cpal mic capture stream so we can stop it on
/// `audio_toggle` off. None when no session is active.
pub type MicCaptureHandle = Arc<Mutex<Option<crate::audio::capture::MicCapture>>>;

#[derive(serde::Serialize, serde::Deserialize, Clone, specta::Type)]
pub struct AudioToggleResult {
    pub active: bool,
}

#[tauri::command]
#[specta::specta]
pub async fn audio_toggle(
    window: WebviewWindow,
    state: tauri::State<'_, AppState>,
    asr_handle: tauri::State<'_, AsrHandle>,
    mic_capture: tauri::State<'_, MicCaptureHandle>,
) -> Result<AudioToggleResult, String> {
    {
        let mut handle = asr_handle.lock().await;
        if handle.is_some() {
            // Drop the sender — both background tasks will exit when the receiver returns None.
            *handle = None;
            // Drop the cpal capture too (Mac path); on Windows this is always None.
            let mut mic = mic_capture.lock().await;
            *mic = None;
            let mut s = state.lock().map_err(|e| e.to_string())?;
            s.audio_active = false;
            return Ok(AudioToggleResult { active: false });
        }
    }

    // Start a new session.
    let cfg = crate::config::load_config();
    // FRONTEND: useIpcEvents.ts mapErrorMessage must map "no_asr_key".
    if crate::config::require_asr_token(&cfg).is_err() {
        let _ = window.emit(
            "error",
            serde_json::json!({"code": "no_asr_key", "message": "请在设置中配置 ASR Access Token"}),
        );
        return Ok(AudioToggleResult { active: false });
    }
    // E2E harness can short-circuit provider construction by installing a
    // mock via `e2e_set_mock_asr_provider`. Production builds (no feature)
    // always use the real Volcano provider — the cfg below compiles to a
    // single line in the default profile.
    #[cfg(feature = "e2e-harness")]
    let provider: std::sync::Arc<dyn crate::audio::AsrProvider> =
        match crate::e2e::mock_asr() {
            Some(mock) => mock,
            None => std::sync::Arc::new(
                crate::audio::providers::volcano_ark::VolcanoArkProvider::from_config(&cfg.asr)?,
            ),
        };
    #[cfg(not(feature = "e2e-harness"))]
    let provider = crate::audio::providers::volcano_ark::VolcanoArkProvider::from_config(&cfg.asr)?;

    let lang = crate::audio::AsrLanguage::from_code(&cfg.asr.language);
    let mut session = provider.connect(lang).await.map_err(|e| {
        let _ = window.emit(
            "error",
            serde_json::json!({"code": "asr", "message": e.clone()}),
        );
        e
    })?;

    // Pre-fix this code wrapped `session` in `Arc<Mutex<Box<dyn AsrSession>>>`
    // and spawned both forwarders against the same lock. The events forwarder
    // held the mutex across `recv_event().await`, blocking the PCM forwarder
    // for 8 s+ until Doubao closed the session with code 45000081. Now we
    // take a cheap-clone PCM sender up front and give the session itself
    // (with `&mut self` for `recv_event`) to the events forwarder. The two
    // paths are no longer coupled.
    let pcm_sender = session.pcm_sender();

    let win_for_events = window.clone();
    tokio::spawn(async move {
        loop {
            match session.recv_event().await {
                Some(crate::audio::AsrEvent::Partial(seg))
                | Some(crate::audio::AsrEvent::Final(seg)) => {
                    let _ = win_for_events.emit("transcript-update", &seg);
                }
                Some(crate::audio::AsrEvent::Error(e)) => {
                    let _ = win_for_events.emit(
                        "error",
                        serde_json::json!({"code": "asr", "message": e}),
                    );
                    break;
                }
                Some(crate::audio::AsrEvent::Closed) | None => break,
            }
        }
    });

    // Mac-only: spin up the cpal capture and feed PCM into the same sender
    // the frontend WebAudio path uses on Windows. Failure is non-fatal — we
    // still arm the WebAudio path, in case some future macOS+WebKit combo
    // starts producing samples.
    #[cfg(target_os = "macos")]
    let mic_handle = match crate::audio::capture::start(pcm_sender.clone()) {
        Ok(h) => {
            eprintln!("[audio_toggle] cpal mic capture started (macOS native path)");
            Some(h)
        }
        Err(e) => {
            eprintln!("[audio_toggle] cpal mic capture failed: {} — falling back to WebAudio", e);
            let _ = window.emit(
                "error",
                serde_json::json!({"code": "mic", "message": format!("Mac mic capture failed: {}", e)}),
            );
            None
        }
    };
    #[cfg(not(target_os = "macos"))]
    let mic_handle: Option<crate::audio::capture::MicCapture> = None;

    {
        let mut handle = asr_handle.lock().await;
        *handle = Some(pcm_sender);
        let mut mic = mic_capture.lock().await;
        *mic = mic_handle;
        let mut s = state.lock().map_err(|e| e.to_string())?;
        s.audio_active = true;
    }
    Ok(AudioToggleResult { active: true })
}

#[tauri::command]
#[specta::specta]
pub async fn save_screenshot(
    state: tauri::State<'_, AppState>,
) -> Result<String, String> {
    let bytes = {
        let s = state.lock().map_err(|e| e.to_string())?;
        s.last_screenshot
            .clone()
            .ok_or_else(|| "No screenshot available".to_string())?
    };
    let desktop = dirs::desktop_dir()
        .ok_or_else(|| "Cannot resolve desktop directory".to_string())?;
    let screenshot_dir = desktop.join("screenshot");
    std::fs::create_dir_all(&screenshot_dir)
        .map_err(|e| format!("Failed to create screenshot dir: {e}"))?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let filename = format!("screenshot_{now}.jpg");
    let path = screenshot_dir.join(&filename);
    std::fs::write(&path, &bytes)
        .map_err(|e| format!("Failed to write screenshot: {e}"))?;
    let saved = path.to_string_lossy().to_string();
    eprintln!("[cmd:save_screenshot] saved to {saved}");
    Ok(saved)
}

/// Mirror a frontend `console.log`/`console.error` line into the Rust
/// terminal so a single `cargo tauri dev` window shows both layers.
/// Used for ASR diagnostics; safe to leave wired up in production builds
/// since it just writes to stderr.
#[tauri::command]
#[specta::specta]
pub async fn frontend_log(level: String, message: String) -> Result<(), String> {
    eprintln!("[fe:{}] {}", level, message);
    Ok(())
}

/// Receive a PCM chunk from the frontend WebAudio capture path and forward
/// it to the active ASR session. Silently drops if no session is active.
#[tauri::command]
#[specta::specta]
pub async fn audio_chunk(
    asr_handle: tauri::State<'_, AsrHandle>,
    pcm_data: Vec<i16>,
) -> Result<(), String> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static IPC_COUNT: AtomicU64 = AtomicU64::new(0);

    let n = pcm_data.len();
    let mut peak: i16 = 0;
    let mut sum_sq: u64 = 0;
    for &s in &pcm_data {
        let abs = s.unsigned_abs();
        if abs > peak.unsigned_abs() {
            peak = s;
        }
        sum_sq += (s as i64 * s as i64) as u64;
    }
    let rms = if n == 0 {
        0.0
    } else {
        ((sum_sq as f64) / n as f64).sqrt()
    };
    let count = IPC_COUNT.fetch_add(1, Ordering::Relaxed) + 1;

    let tx = {
        let h = asr_handle.lock().await;
        h.as_ref().cloned()
    };
    let session_active = tx.is_some();

    if count <= 5 || count % 25 == 0 {
        eprintln!(
            "[audio_chunk] #{} samples={} peak={} rms={:.0} session={}",
            count, n, peak, rms, session_active
        );
    }

    if let Some(tx) = tx {
        let _ = tx.try_send(pcm_data);
    }
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn audio_solve(
    window: WebviewWindow,
    state: tauri::State<'_, AppState>,
    cancel_flag: tauri::State<'_, CancelFlag>,
    solving_flag: tauri::State<'_, SolvingFlag>,
    http: tauri::State<'_, HttpClient>,
    transcript: String,
) -> Result<(), String> {
    // FRONTEND: useIpcEvents.ts mapErrorMessage must map "no_api_key".
    {
        let cfg = crate::config::load_config();
        if crate::config::require_llm_key(&cfg).is_err() {
            let _ = window.emit(
                "error",
                serde_json::json!({"code": "no_api_key", "message": "请在设置中配置 LLM API Key"}),
            );
            return Ok(());
        }
    }
    if solving_flag.0.load(Ordering::SeqCst) {
        return Ok(());
    }
    solving_flag.0.store(true, Ordering::SeqCst);
    cancel_flag.0.store(false, Ordering::SeqCst);

    // Renderer owns the transcript state (mirrors InstantAnswer's stream-chat
    // IPC where the renderer passes the full message list each call). Doubao
    // only marks utterances `definite=true` after 800 ms of silence, so a
    // backend-side gate on `is_final` would prevent solving while the user
    // is still actively speaking — exactly what surfaced 2026-05-06.
    let transcript = transcript.trim().to_string();
    let (history, hints, code_language, max_history, solve_id, round_no) = {
        let mut s = state.lock().map_err(|e| e.to_string())?;
        if transcript.is_empty() {
            solving_flag.0.store(false, Ordering::SeqCst);
            let _ = window.emit(
                "error",
                serde_json::json!({"code": "no_transcript", "message": "Nothing transcribed yet"}),
            );
            return Ok(());
        }
        s.round_counter += 1;
        let round_no = s.round_counter;
        s.audio_rounds.push(crate::state::AudioRound {
            round_number: round_no,
            segments: Vec::new(),
            transcript: transcript.clone(),
            response: None,
        });
        s.solve_counter += 1;
        let solve_id = s.solve_counter;
        let history = s.audio_rounds.clone();
        (
            history,
            s.hints.clone(),
            s.code_language.clone(),
            s.max_history_rounds,
            solve_id,
            round_no,
        )
    };

    // Tell the renderer a round has been committed so it can append a fresh
    // entry to `completedRounds` — without this, `useStreamingResult` has no
    // round to write streaming chunks into and the answer never appears in
    // the audio panel even though backend tokens are flowing fine.
    let _ = window.emit(
        "round-committed",
        serde_json::json!({"roundNumber": round_no}),
    );

    let cfg = crate::config::load_config();
    let provider = match resolve_llm_provider(&cfg, http.inner()) {
        Ok(p) => p,
        Err(e) => {
            solving_flag.0.store(false, Ordering::SeqCst);
            let _ = window.emit(
                "error",
                serde_json::json!({"code": "config", "message": e}),
            );
            return Ok(());
        }
    };

    // Use only history excluding the just-committed round (avoid echoing
    // the current transcript into both the history slot and the current).
    let history_for_prompt: Vec<crate::state::AudioRound> = history
        .iter()
        .filter(|r| r.round_number != round_no)
        .cloned()
        .collect();
    let prompt_language = client::PromptLanguage::from_app_language(&cfg.app.language);
    let payload = client::build_prompt_for_audio(
        &transcript,
        None,
        &history_for_prompt,
        &hints,
        &code_language,
        max_history,
        prompt_language,
    );

    let cancel = cancel_flag.0.clone();
    let sflag = solving_flag.0.clone();
    let win = window.clone();
    eprintln!(
        "[audio_solve] dispatch solve_id={} round_no={} transcript_chars={} history_rounds={}",
        solve_id,
        round_no,
        transcript.chars().count(),
        history_for_prompt.len()
    );
    tauri::async_runtime::spawn(async move {
        let res = client::run_solve_stream(
            &win,
            provider.as_ref(),
            payload,
            solve_id,
            round_no as i64,
            cancel,
        )
        .await;
        if let Err(e) = res {
            eprintln!("[audio_solve] solve_id={} stream FAILED: {}", solve_id, e);
            let _ = win.emit(
                "error",
                serde_json::json!({"code": "model", "message": e}),
            );
        } else {
            eprintln!("[audio_solve] solve_id={} stream completed Ok", solve_id);
        }
        sflag.store(false, Ordering::SeqCst);
    });

    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn solve(
    window: WebviewWindow,
    state: tauri::State<'_, AppState>,
    cancel_flag: tauri::State<'_, CancelFlag>,
    solving_flag: tauri::State<'_, SolvingFlag>,
    http: tauri::State<'_, HttpClient>,
) -> Result<(), String> {
    // FRONTEND: useIpcEvents.ts mapErrorMessage must map "no_api_key".
    {
        let cfg = crate::config::load_config();
        if crate::config::require_llm_key(&cfg).is_err() {
            let _ = window.emit(
                "error",
                serde_json::json!({"code": "no_api_key", "message": "请在设置中配置 LLM API Key"}),
            );
            return Ok(());
        }
    }
    if solving_flag.0.load(Ordering::SeqCst) {
        return Ok(()); // already solving — drop duplicate
    }
    solving_flag.0.store(true, Ordering::SeqCst);
    cancel_flag.0.store(false, Ordering::SeqCst);

    let (screenshot, hints, code_language, solve_id) = {
        let mut s = state.lock().map_err(|e| e.to_string())?;
        let shot = match s.last_screenshot.take() {
            Some(b) => b,
            None => {
                solving_flag.0.store(false, Ordering::SeqCst);
                let _ = window.emit(
                    "error",
                    serde_json::json!({"code": "no_screenshot", "message": "Press the screenshot hotkey first"}),
                );
                return Ok(());
            }
        };
        s.solve_counter += 1;
        s.stage = AppStage::Thinking;
        (shot, s.hints.clone(), s.code_language.clone(), s.solve_counter)
    };
    let _ = window.emit("stage-changed", AppStage::Thinking);

    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD.encode(&screenshot);

    let cfg = crate::config::load_config();
    let provider = match resolve_llm_provider(&cfg, http.inner()) {
        Ok(p) => p,
        Err(e) => {
            solving_flag.0.store(false, Ordering::SeqCst);
            let _ = window.emit(
                "error",
                serde_json::json!({"code": "config", "message": e}),
            );
            return Ok(());
        }
    };

    let prompt_language = client::PromptLanguage::from_app_language(&cfg.app.language);
    let payload =
        client::build_prompt_for_screenshot(&b64, &hints, &code_language, prompt_language);
    let cancel = cancel_flag.0.clone();
    let sflag = solving_flag.0.clone();
    let win = window.clone();
    tauri::async_runtime::spawn(async move {
        let res = client::run_solve_stream(&win, provider.as_ref(), payload, solve_id, -1, cancel).await;
        if let Err(e) = res {
            let _ = win.emit(
                "error",
                serde_json::json!({"code": "model", "message": e}),
            );
        }
        sflag.store(false, Ordering::SeqCst);
    });

    Ok(())
}
