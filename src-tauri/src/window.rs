//! Window stealth + display affinity for the AntiInterview overlay.
//!
//! Single source of truth for `GWL_EXSTYLE`. Owns three atomics governing
//! click-through, alpha, and focusability. Provides direct `windows-rs`
//! `SetWindowDisplayAffinity` to defend against tauri#14189 (contentProtected
//! regression on Windows 11).

use std::sync::atomic::{AtomicBool, AtomicU8};
#[cfg(target_os = "macos")]
use std::sync::atomic::AtomicIsize;
#[cfg(any(target_os = "windows", target_os = "macos"))]
use std::sync::atomic::Ordering;
use tauri::WebviewWindow;

use crate::state::AppStage;

pub static IGNORE_CURSOR: AtomicBool = AtomicBool::new(true);
pub static WINDOW_ALPHA: AtomicU8 = AtomicU8::new(242);
pub static FOCUSABLE: AtomicBool = AtomicBool::new(false);

/// macOS: raw pointer to the real NSPanel created in `lib.rs::run()::setup`.
/// 0 until the panel is constructed; non-zero for the rest of the process
/// lifetime (the panel is intentionally leaked via `std::mem::forget` so it
/// outlives every `tauri::State` access — see lib.rs for the rationale).
///
/// Read by every command that mutates the on-screen overlay (set_stage,
/// move_window, toggle_visibility) — Tauri's `WebviewWindow.set_size` /
/// `set_position` / `show` only touch the now-empty Tauri NSWindow that's
/// been moved off-screen, so without this pointer the visible panel would
/// stay frozen at its initial geometry.
#[cfg(target_os = "macos")]
pub static REAL_PANEL_PTR: AtomicIsize = AtomicIsize::new(0);

#[cfg(target_os = "macos")]
pub fn get_real_panel() -> isize {
    REAL_PANEL_PTR.load(Ordering::SeqCst)
}

/// Resolve the initial overlay position.
/// Both `monitor_w` and `window_w` are physical pixels.
/// Returns saved `(last_x, last_y)` only when both are present; any partial
/// state falls back to top-center so a half-corrupt config can't strand the
/// overlay off-screen.
pub fn resolve_initial_position(
    cfg: &crate::config::OverlaySection,
    monitor_w: i32,
    window_w: i32,
) -> (i32, i32) {
    if let (Some(x), Some(y)) = (cfg.last_x, cfg.last_y) {
        return (x, y);
    }
    let x = (monitor_w - window_w) / 2;
    (x, 24)
}

pub fn height_for_stage(stage: AppStage) -> u32 {
    match stage {
        AppStage::Idle | AppStage::Captured => 48,
        AppStage::Thinking => 200,
        AppStage::Result | AppStage::Complete => 600,
        AppStage::Audio => 650,
        AppStage::Settings => 480,
    }
}

pub fn apply_stealth(win: &WebviewWindow) {
    // macOS: do NOT call set_content_protected on the Tauri-managed NSWindow.
    // It maps to NSWindow.setSharingType(.none), which empirically also
    // suppresses WKWebView media-stream sample delivery on this build of
    // Tauri/wry — getUserMedia returns a live MediaStream but no audio
    // samples ever flow. InstantAnswer avoids this by hosting the WKWebView
    // inside a separately-created real NSPanel that owns the sharing-type
    // bit, leaving the Tauri NSWindow's media context clean. Without that
    // architectural change, the trade-off is: Mac users lose screen-recording
    // protection on the overlay, but voice transcription works. Windows is
    // unaffected (it uses SetWindowDisplayAffinity for the same goal — see
    // apply_display_affinity below — which has no media-stream side effect).
    #[cfg(not(target_os = "macos"))]
    if let Err(e) = win.set_content_protected(true) {
        eprintln!("[stealth] set_content_protected(true) failed: {}", e);
    }

    #[cfg(target_os = "windows")]
    {
        let _ = win.set_always_on_top(true);
        let _ = win.set_ignore_cursor_events(true);
        if let Ok(hwnd) = win.hwnd() {
            apply_win32_stealth(hwnd.0 as isize);
            apply_display_affinity(hwnd.0 as isize);
        }
    }

    #[cfg(target_os = "macos")]
    {
        // Mirror InstantAnswer/main.ts:560-578 — screen-saver level + always
        // visible across spaces/fullscreen + no shadow + click-through start.
        // canJoinAllSpaces is set as part of the collectionBehavior bitmask
        // inside apply_macos_stealth, so we don't call set_visible_on_all_workspaces here.
        let _ = win.set_always_on_top(true);
        let _ = win.set_ignore_cursor_events(true);
        if let Ok(ns_window) = win.ns_window() {
            apply_macos_stealth(ns_window);
        }
    }
}

pub fn reapply_stealth(#[allow(unused)] win: &WebviewWindow) {
    // See apply_stealth: skip set_content_protected on macOS to keep the
    // WKWebView media stream alive. Re-apply on Windows where the
    // ExStyle / DisplayAffinity bits drift after focus/move/resize events.
    #[cfg(not(target_os = "macos"))]
    if let Err(e) = win.set_content_protected(true) {
        eprintln!("[stealth] set_content_protected(true) re-apply failed: {}", e);
    }

    #[cfg(target_os = "windows")]
    {
        if let Ok(hwnd) = win.hwnd() {
            apply_win32_stealth(hwnd.0 as isize);
            apply_display_affinity(hwnd.0 as isize);
        }
    }

    #[cfg(target_os = "macos")]
    {
        if let Ok(ns_window) = win.ns_window() {
            apply_macos_stealth(ns_window);
        }
    }
}

#[cfg(target_os = "windows")]
pub fn apply_win32_stealth(hwnd: isize) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowPos,
        GWL_EXSTYLE, HWND_TOPMOST, LWA_ALPHA, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
    };

    let ignore = IGNORE_CURSOR.load(Ordering::SeqCst);
    let alpha = WINDOW_ALPHA.load(Ordering::SeqCst);
    let focusable = FOCUSABLE.load(Ordering::SeqCst);

    unsafe {
        let h = HWND(hwnd as *mut _);
        let ex_style = GetWindowLongPtrW(h, GWL_EXSTYLE);
        let mut new_style = ex_style;

        new_style |= WS_EX_TOOLWINDOW.0 as isize;
        new_style &= !(WS_EX_APPWINDOW.0 as isize);
        new_style |= WS_EX_LAYERED.0 as isize;

        if ignore {
            new_style |= WS_EX_TRANSPARENT.0 as isize;
        } else {
            new_style &= !(WS_EX_TRANSPARENT.0 as isize);
        }

        if !focusable {
            new_style |= WS_EX_NOACTIVATE.0 as isize;
        } else {
            new_style &= !(WS_EX_NOACTIVATE.0 as isize);
        }

        if new_style != ex_style {
            SetWindowLongPtrW(h, GWL_EXSTYLE, new_style);
        }

        let _ = SetLayeredWindowAttributes(h, None, alpha, LWA_ALPHA);
        let _ = SetWindowPos(
            h,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

#[cfg(not(target_os = "windows"))]
pub fn apply_win32_stealth(_hwnd: isize) {}

/// Direct `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)`. Returns false on
/// the subset of Windows 11 builds where the API silently fails so caller can
/// gracefully degrade per SPEC §3.
#[cfg(target_os = "windows")]
pub fn apply_display_affinity(hwnd: isize) -> bool {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE,
    };
    unsafe {
        let h = HWND(hwnd as *mut _);
        SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE).is_ok()
    }
}

#[cfg(not(target_os = "windows"))]
pub fn apply_display_affinity(_hwnd: isize) -> bool {
    true
}

/// Mirror InstantAnswer's `main.ts:567-578` macOS stealth block. Tauri's
/// `set_content_protected(true)` already maps to `NSWindowSharingNone`; this
/// adds the rest of the per-window flags InstantAnswer ships:
///   - `setHasShadow(false)` — no native window shadow leaking the silhouette
///   - `collectionBehavior` = `canJoinAllSpaces | fullScreenAuxiliary | stationary`
///     — visible across all Spaces and inside other apps' fullscreen mode
///   - `setHidesOnDeactivate(false)` — stay visible while the user clicks away
///   - `setLevel(NSScreenSaverWindowLevel = 1000)` — z-order above any other
///     app's fullscreen window. Tauri's `set_always_on_top(true)` only raises
///     the level to `NSFloatingWindowLevel` (3), which still gets covered when
///     another app enters fullscreen. Combined with `FullScreenAuxiliary` in
///     the collectionBehavior bitmask above, this keeps the overlay visible
///     across all spaces *and* during another app's fullscreen mode.
///     InstantAnswer's same fix lives on a real NSPanel (commit ada959b);
///     since AntiInterview uses a vanilla NSWindow (no tauri-nspanel
///     isa-swizzle), WindowServer honours both bits without the NSPanel
///     reparenting dance.
///
/// The pointer is the raw NSWindow id Tauri returns from `ns_window()`. We
/// route via `objc2`'s `msg_send!` so we don't have to depend on a bound
/// method-list version that lags upstream AppKit.
#[cfg(target_os = "macos")]
pub fn apply_macos_stealth(ns_window: *mut std::ffi::c_void) {
    use objc2::msg_send;
    use objc2::runtime::AnyObject;

    if ns_window.is_null() {
        eprintln!("[stealth] ns_window null, skipping macos stealth");
        return;
    }

    // NSWindowCollectionBehavior bit constants — values are stable Apple ABI.
    const CAN_JOIN_ALL_SPACES: usize = 1 << 0;
    const STATIONARY: usize = 1 << 4;
    const FULL_SCREEN_AUXILIARY: usize = 1 << 8;
    let behavior: usize = CAN_JOIN_ALL_SPACES | STATIONARY | FULL_SCREEN_AUXILIARY;

    // NSScreenSaverWindowLevel — `kCGScreenSaverWindowLevelKey` resolves to
    // 1000 on every supported macOS version. Above NSFloatingWindowLevel (3)
    // that Tauri's set_always_on_top installs, so we sit above any other
    // app's fullscreen window.
    const NS_SCREEN_SAVER_LEVEL: i64 = 1000;

    unsafe {
        let win = ns_window as *mut AnyObject;
        let _: () = msg_send![win, setHasShadow: false];
        let _: () = msg_send![win, setHidesOnDeactivate: false];
        let _: () = msg_send![win, setCollectionBehavior: behavior];
        let _: () = msg_send![win, setLevel: NS_SCREEN_SAVER_LEVEL];
    }
}

#[cfg(not(target_os = "macos"))]
pub fn apply_macos_stealth(_ns_window: *mut std::ffi::c_void) {}
