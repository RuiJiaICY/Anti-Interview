//! 60 Hz cursor poller (Windows). Adopts the source's macOS pattern: hit-test
//! happens in Rust against `hit_test::INTERACTIVE_RECTS` and toggles
//! `WS_EX_TRANSPARENT` via `window::apply_win32_stealth`.
//!
//! Optimizations vs source (PLAN R6):
//!  - When the cursor hasn't moved for >500 ms, drop poll rate from ~60 Hz to
//!    ~10 Hz (saves CPU on idle).
//!  - Only call `apply_win32_stealth` when click-through state actually
//!    changes — avoids redundant SetWindowLong / SetWindowPos calls.
//!
//! macOS branches deleted entirely (M1 is Windows-only).

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, WebviewWindow};

/// Newtype for Tauri state — disambiguates from CancelFlag (also Arc<AtomicBool>).
pub struct CursorRunning(pub Arc<AtomicBool>);

#[derive(Clone, Serialize, specta::Type)]
pub struct CursorEvent {
    pub x: i32,
    pub y: i32,
    pub win_x: i32,
    pub win_y: i32,
}

/// Cached window top-left in pixels — updated from main thread, read from poll.
pub static CACHED_WIN_X: AtomicI32 = AtomicI32::new(0);
pub static CACHED_WIN_Y: AtomicI32 = AtomicI32::new(0);

pub fn update_cached_window_pos(x: i32, y: i32) {
    CACHED_WIN_X.store(x, Ordering::Relaxed);
    CACHED_WIN_Y.store(y, Ordering::Relaxed);
}

#[tauri::command]
#[specta::specta]
pub fn start_cursor_stream(
    window: WebviewWindow,
    channel: Channel<CursorEvent>,
    app: AppHandle,
) {
    let running = app
        .try_state::<CursorRunning>()
        .map(|s| Arc::clone(&s.0))
        .unwrap_or_else(|| {
            let flag = Arc::new(AtomicBool::new(true));
            app.manage(CursorRunning(flag.clone()));
            flag
        });

    // Stop any existing polling thread first.
    running.store(false, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(30));
    running.store(true, Ordering::SeqCst);

    #[cfg(target_os = "windows")]
    let hwnd = window.hwnd().map(|h| h.0 as isize).unwrap_or(0);

    #[cfg(not(target_os = "windows"))]
    let _window = window;

    std::thread::spawn(move || {
        // Click-through state-change tracker — only act on transitions. The
        // `mut` is only consumed inside the Windows branch below; on macOS the
        // value is read but never reassigned.
        #[allow(unused_mut)]
        let mut current_ignore: bool = crate::window::IGNORE_CURSOR.load(Ordering::SeqCst);
        let mut last_x: i32 = i32::MIN;
        let mut last_y: i32 = i32::MIN;
        let mut last_move = Instant::now();

        while running.load(Ordering::SeqCst) {
            #[cfg(target_os = "windows")]
            let (x, y) = win32_cursor_pos();
            #[cfg(not(target_os = "windows"))]
            let (x, y) = (0, 0);

            #[cfg(target_os = "windows")]
            let (win_x, win_y) = win32_window_pos(hwnd);
            #[cfg(not(target_os = "windows"))]
            let (win_x, win_y) = (
                CACHED_WIN_X.load(Ordering::Relaxed),
                CACHED_WIN_Y.load(Ordering::Relaxed),
            );

            // Hit-test in CSS pixels relative to window top-left.
            let css_x = (x - win_x) as f64;
            let css_y = (y - win_y) as f64;
            let interactive = crate::hit_test::point_in_interactive_rect(css_x, css_y);

            // Only apply if state changed.
            #[cfg(target_os = "windows")]
            {
                if interactive && current_ignore {
                    current_ignore = false;
                    crate::window::IGNORE_CURSOR.store(false, Ordering::SeqCst);
                    crate::window::apply_win32_stealth(hwnd);
                } else if !interactive && !current_ignore {
                    current_ignore = true;
                    crate::window::IGNORE_CURSOR.store(true, Ordering::SeqCst);
                    crate::window::apply_win32_stealth(hwnd);
                }
            }
            #[cfg(not(target_os = "windows"))]
            {
                let _ = current_ignore;
                let _ = interactive;
            }

            let _ = channel.send(CursorEvent { x, y, win_x, win_y });

            // Idle rate-limit: cursor unchanged for >500 ms → ~10 Hz.
            let moved = x != last_x || y != last_y;
            if moved {
                last_x = x;
                last_y = y;
                last_move = Instant::now();
            }
            let sleep_ms = if last_move.elapsed() > Duration::from_millis(500) {
                100
            } else {
                16
            };
            std::thread::sleep(Duration::from_millis(sleep_ms));
        }
    });
}

#[tauri::command]
#[specta::specta]
pub fn stop_cursor_stream(app: AppHandle) {
    if let Some(running) = app.try_state::<CursorRunning>() {
        running.0.store(false, Ordering::SeqCst);
    }
}

#[tauri::command]
#[specta::specta]
pub fn set_ignore_cursor(window: WebviewWindow, ignore: bool) {
    crate::window::IGNORE_CURSOR.store(ignore, Ordering::SeqCst);
    #[cfg(target_os = "windows")]
    {
        if let Ok(hwnd) = window.hwnd() {
            crate::window::apply_win32_stealth(hwnd.0 as isize);
        }
    }
    // macOS: forward the click-through state to the real NSPanel. Tauri's
    // `set_ignore_cursor_events` only changes the empty off-screen window,
    // which the user can't interact with anyway. Dispatch to main thread —
    // setIgnoresMouseEvents must run there.
    #[cfg(target_os = "macos")]
    {
        let ptr = crate::window::get_real_panel();
        if ptr != 0 {
            dispatch::Queue::main().exec_async(move || {
                use objc2::msg_send;
                use objc2::runtime::AnyObject;
                unsafe {
                    let panel = ptr as *mut AnyObject;
                    let _: () = msg_send![panel, setIgnoresMouseEvents: ignore];
                }
            });
        }
    }
    let _ = window;
}

#[cfg(target_os = "windows")]
fn win32_cursor_pos() -> (i32, i32) {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    unsafe {
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        (p.x, p.y)
    }
}

#[cfg(target_os = "windows")]
fn win32_window_pos(hwnd: isize) -> (i32, i32) {
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;
    unsafe {
        let mut rect = RECT::default();
        let _ = GetWindowRect(HWND(hwnd as *mut _), &mut rect);
        (rect.left, rect.top)
    }
}
