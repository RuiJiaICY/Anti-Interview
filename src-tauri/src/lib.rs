// Library crate root for anti-interview.
// Modules added incrementally per TASKS.md.

pub mod audio;
pub mod capture;
pub mod commands;
pub mod config;
pub mod cursor;
pub mod hit_test;
pub mod llm;
pub mod state;
pub mod window;

#[cfg(feature = "e2e-harness")]
pub mod e2e;

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use tauri::{Manager, WindowEvent};
use tauri_specta::{collect_commands, Builder};

use crate::commands::{AppState, AsrHandle, CancelFlag, HttpClient, MicCaptureHandle, SolvingFlag};

/// Construct the tauri-specta builder with all commands registered.
/// Used both by `run()` (for invoke_handler) and the `export-bindings` binary.
///
/// When built with `--features e2e-harness`, additionally registers the
/// `e2e_*` control-plane commands under [`e2e::control_plane`] so the test
/// driver can pull state snapshots, install mock providers, and reset state
/// between scenarios. The harness commands never compile into the default
/// (production) feature set.
#[cfg(not(feature = "e2e-harness"))]
pub fn build_specta() -> Builder<tauri::Wry> {
    Builder::<tauri::Wry>::new().commands(collect_commands![
        commands::set_stage,
        commands::get_config,
        commands::set_config,
        commands::cancel_solve,
        commands::capture,
        commands::solve,
        commands::audio_toggle,
        commands::audio_chunk,
        commands::audio_solve,
        commands::frontend_log,
        commands::set_focusable,
        commands::set_opacity,
        commands::adjust_opacity,
        commands::set_hints,
        commands::set_code_language,
        commands::set_max_history_rounds,
        commands::clear,
        commands::toggle_visibility,
        commands::move_window,
        commands::quit_app,
        commands::save_screenshot,
        cursor::start_cursor_stream,
        cursor::stop_cursor_stream,
        cursor::set_ignore_cursor,
        hit_test::sync_interactive_rects,
    ])
}

#[cfg(feature = "e2e-harness")]
pub fn build_specta() -> Builder<tauri::Wry> {
    Builder::<tauri::Wry>::new().commands(collect_commands![
        commands::set_stage,
        commands::get_config,
        commands::set_config,
        commands::cancel_solve,
        commands::capture,
        commands::solve,
        commands::audio_toggle,
        commands::audio_chunk,
        commands::audio_solve,
        commands::frontend_log,
        commands::set_focusable,
        commands::set_opacity,
        commands::adjust_opacity,
        commands::set_hints,
        commands::set_code_language,
        commands::set_max_history_rounds,
        commands::clear,
        commands::toggle_visibility,
        commands::move_window,
        commands::quit_app,
        commands::save_screenshot,
        cursor::start_cursor_stream,
        cursor::stop_cursor_stream,
        cursor::set_ignore_cursor,
        hit_test::sync_interactive_rects,
        e2e::control_plane::e2e_get_state_snapshot,
        e2e::control_plane::e2e_get_window_snapshot,
        e2e::control_plane::e2e_set_mock_llm_provider,
        e2e::control_plane::e2e_set_mock_asr_provider,
        e2e::control_plane::e2e_get_captured_llm_call,
        e2e::control_plane::e2e_get_observed_pcm_count,
        e2e::control_plane::e2e_reset_runtime_state,
        e2e::control_plane::e2e_inject_pcm,
        e2e::control_plane::e2e_ping,
        e2e::control_plane::e2e_get_hit_test_snapshot,
        e2e::control_plane::e2e_probe_hit_test,
        e2e::control_plane::e2e_get_event_log,
        e2e::control_plane::e2e_clear_event_log,
    ])
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // macOS: set Accessory policy BEFORE tauri::Builder::default() so the
    // shared NSApplication starts in Accessory mode. Tauri's `.run()` resets
    // it to Regular, so we set it again inside `.setup()` — but that second
    // call is too late for the global-shortcut plugin's Carbon event routing,
    // which captures NSApp state during plugin init. Without this pre-builder
    // call, all Option-based global shortcuts silently fail to fire on macOS.
    set_macos_accessory_policy();

    let app_state: AppState = Arc::new(Mutex::new(state::InnerState::new()));
    let cancel_flag = CancelFlag(Arc::new(AtomicBool::new(false)));
    let solving_flag = SolvingFlag(Arc::new(AtomicBool::new(false)));
    // Bound the TCP+TLS handshake at 30 s — kills DNS-dead / network-down
    // setups quickly. Deliberately do NOT set a total request timeout:
    // reqwest's `.timeout()` covers the entire request lifetime (including
    // streaming body reads), and `run_solve_stream` holds the connection
    // open for the full LLM response duration. A long Claude Opus 4.7
    // thinking + 8 k token output can run 2–3 minutes — a 90 s total cap
    // would chop healthy streams. If a server ever connects and then
    // stalls indefinitely, the user can hit Alt+R (clear) which sets
    // cancel_flag and breaks the stream loop in client.rs.
    let http: HttpClient = reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(30))
        .build()
        .expect("reqwest client");
    let asr_handle: AsrHandle = Arc::new(tokio::sync::Mutex::new(None));
    let mic_capture: MicCaptureHandle = Arc::new(tokio::sync::Mutex::new(None));

    let specta_builder = build_specta();

    // Auto-export bindings on debug runs. Output path splits by feature so
    // a `cargo tauri dev --features e2e-harness` session writes the harness
    // surface to `bindings.e2e.ts` and never overwrites the production
    // `bindings.ts`.
    #[cfg(all(debug_assertions, not(feature = "e2e-harness")))]
    specta_builder
        .export(
            specta_typescript::Typescript::default(),
            "../src-ui/src/bindings.ts",
        )
        .expect("Failed to export typescript bindings");
    #[cfg(all(debug_assertions, feature = "e2e-harness"))]
    specta_builder
        .export(
            specta_typescript::Typescript::default(),
            "../src-ui/src/bindings.e2e.ts",
        )
        .expect("Failed to export typescript bindings");

    tauri::Builder::default()
        // global_shortcut MUST come first — it hooks Carbon event routing during
        // plugin init, and on macOS that hookup needs to see NSApp already in
        // Accessory mode (set above).
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_os::init())
        .manage(app_state)
        .manage(cancel_flag)
        .manage(solving_flag)
        .manage(http)
        .manage(asr_handle)
        .manage(mic_capture)
        .invoke_handler(specta_builder.invoke_handler())
        .setup(move |app| {
            eprintln!("[setup] anti-interview booting");
            specta_builder.mount_events(app);
            // E2E harness: install listeners for stage-changed / stream-chunk
            // / transcript-update / error etc. so e2e_get_event_log can serve
            // ordering-aware assertions. Production builds skip this entirely.
            #[cfg(feature = "e2e-harness")]
            {
                e2e::event_log::install_listeners(&app.handle());
                // Mac harness has no CDP — env-var-driven bootstrap installs
                // mock providers before any user action.
                e2e::bootstrap::run();
            }
            // macOS: hide from Dock + ⌘-Tab — must run before the window is shown.
            set_macos_accessory_policy();
            if let Some(win) = app.get_webview_window("overlay") {
                window::apply_stealth(&win);
                // macOS: replace the Tauri-managed NSWindow with a genuine NSPanel
                // and reparent the WKWebView into it. WindowServer only honours the
                // `FullScreenAuxiliary` collectionBehavior bit (which keeps the
                // overlay floating above another app's fullscreen) on a real
                // NSPanel; a regular NSWindow with the bit set is still hidden by
                // fullscreen Spaces. tauri-nspanel's isa-swizzle approach (cited
                // by InstantAnswer commit ada959b) doesn't trigger
                // `_panelInitCommonCode`, so WindowServer treats the swizzled
                // window as an NSWindow anyway. The only path that works is
                // `[[NSPanel alloc] initWithContentRect:...]`.
                #[cfg(target_os = "macos")]
                install_macos_real_panel(&win);

                let cfg = crate::config::load_config();
                let monitor_w = win
                    .primary_monitor()
                    .ok()
                    .flatten()
                    .map(|m| m.size().width as i32)
                    .unwrap_or(1920);
                let window_w = win
                    .outer_size()
                    .map(|s| s.width as i32)
                    .unwrap_or(780);
                let (x, y) =
                    window::resolve_initial_position(&cfg.overlay, monitor_w, window_w);
                let _ = win.set_position(tauri::PhysicalPosition::new(x, y));

                show_without_activate(&win);
            }
            Ok(())
        })
        .on_window_event(|win, event| {
            if matches!(
                event,
                WindowEvent::Focused(_) | WindowEvent::Resized(_) | WindowEvent::Moved(_)
            ) {
                if let Some(webview) = win.app_handle().get_webview_window("overlay") {
                    window::reapply_stealth(&webview);
                }
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

/// Show the overlay window without stealing focus from the foreground app.
///
/// Bare `win.show()` posts `WM_ACTIVATE` and grabs focus. We use
/// `ShowWindow(SW_SHOWNOACTIVATE)` instead so the user's current app keeps
/// focus when our overlay appears.
#[cfg(target_os = "windows")]
fn show_without_activate(win: &tauri::WebviewWindow) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_SHOWNOACTIVATE};
    if let Ok(hwnd) = win.hwnd() {
        unsafe {
            let _ = ShowWindow(HWND(hwnd.0 as *mut _), SW_SHOWNOACTIVATE);
        }
    }
}

/// macOS equivalent of `SW_SHOWNOACTIVATE`. `orderFrontRegardless` shows the
/// window above other apps without making it key (i.e. without stealing focus
/// from the current frontmost app — preserves Electron-side `showInactive()`
/// semantics from InstantAnswer's `main.ts:604, 684`).
#[cfg(target_os = "macos")]
fn show_without_activate(win: &tauri::WebviewWindow) {
    use objc2::msg_send;
    use objc2::runtime::AnyObject;

    if let Ok(ns_window) = win.ns_window() {
        if !ns_window.is_null() {
            unsafe {
                let w = ns_window as *mut AnyObject;
                let _: () = msg_send![w, orderFrontRegardless];
            }
            return;
        }
    }
    // Fallback if Tauri can't hand us the NSWindow yet — bare show() is the
    // best we have, even though it may briefly steal focus.
    let _ = win.show();
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn show_without_activate(win: &tauri::WebviewWindow) {
    let _ = win.show();
}

/// Set the macOS app activation policy to `.accessory` so the overlay does NOT
/// appear in the Dock or in the ⌘-Tab application switcher. Mirrors what
/// `type:"toolbar"` + `setSkipTaskbar(true)` achieve in InstantAnswer's
/// Electron config (main.ts:432, 574). Called once during setup.
#[cfg(target_os = "macos")]
fn set_macos_accessory_policy() {
    use objc2::msg_send;
    use objc2::runtime::AnyObject;

    // NSApplicationActivationPolicyAccessory = 1
    const NS_ACCESSORY: isize = 1;
    unsafe {
        let cls = objc2::class!(NSApplication);
        let app: *mut AnyObject = msg_send![cls, sharedApplication];
        if !app.is_null() {
            let _: () = msg_send![app, setActivationPolicy: NS_ACCESSORY];
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn set_macos_accessory_policy() {}

/// Create a genuine NSPanel, reparent the Tauri WKWebView into it, and move
/// the now-empty Tauri NSWindow off-screen. After this call:
///   - The visible overlay is the NSPanel (`window::REAL_PANEL_PTR`)
///   - Tauri's `WebviewWindow.set_size` / `set_position` / `show` operate on
///     the off-screen empty window — commands that need to move/resize the
///     visible overlay must dispatch to the panel via `with_real_panel!`
///   - WKWebView IPC keeps working: `userContentController` is bound to the
///     WKWebView object (deep-copied at init), not the original window
///
/// Why this is necessary: `NSWindowCollectionBehavior::FullScreenAuxiliary`
/// is only honoured by WindowServer on a window whose class went through
/// NSPanel's `_panelInitCommonCode`. tauri-nspanel's `object_setClass`
/// isa-swizzle does NOT run that init, so a swizzled NSWindow gets ignored
/// when another app enters fullscreen. The only reliable fix is to
/// `[[NSPanel alloc] initWithContentRect:...]` and reparent.
///
/// Mirrors InstantAnswer/main.rs:144-340 (commit ada959b).
#[cfg(target_os = "macos")]
fn install_macos_real_panel(win: &tauri::WebviewWindow) {
    use objc2::msg_send;
    use objc2::runtime::AnyObject;
    use objc2_app_kit::{NSPanel, NSWindowCollectionBehavior, NSWindowStyleMask};
    use objc2_foundation::{NSPoint, NSRect, NSSize};

    // Logical screen + window dimensions. Cocoa origin is bottom-left, so
    // `panel_y = screen_h - panel_h` puts the top edge at y=0 in Tauri/Win
    // coords. Tauri's window starts at 780x48 per tauri.conf.json.
    let (screen_logical_w, screen_logical_h) = win
        .primary_monitor()
        .ok()
        .flatten()
        .map(|m| {
            let s = m.scale_factor();
            (m.size().width as f64 / s, m.size().height as f64 / s)
        })
        .unwrap_or((1440.0, 900.0));
    let win_logical_w = 780.0;
    let win_logical_h = 48.0;
    let panel_x = (screen_logical_w - win_logical_w) / 2.0;
    let panel_y = screen_logical_h - win_logical_h;

    // Step 1: create the real NSPanel via alloc/init.
    let real_panel: objc2::rc::Retained<NSPanel> = unsafe {
        let cls = objc2::class!(NSPanel);
        let allocated: *mut AnyObject = msg_send![cls, alloc];
        let style = NSWindowStyleMask::NonactivatingPanel | NSWindowStyleMask::Borderless;
        let frame = NSRect::new(
            NSPoint::new(panel_x, panel_y),
            NSSize::new(win_logical_w, win_logical_h),
        );
        let backing: u64 = 2; // NSBackingStoreBuffered
        let panel: *mut AnyObject = msg_send![
            allocated,
            initWithContentRect: frame,
            styleMask: style,
            backing: backing,
            defer: false
        ];
        objc2::rc::Retained::from_raw(panel.cast()).expect("NSPanel init failed")
    };

    // Step 2: configure panel properties — transparency, fullscreen overlay
    // behaviour, screen-share suppression, no-activation.
    unsafe {
        real_panel.setOpaque(false);
        let clear_color: *mut AnyObject = msg_send![objc2::class!(NSColor), clearColor];
        let _: () = msg_send![&*real_panel, setBackgroundColor: clear_color];

        // canJoinAllSpaces + fullScreenAuxiliary keep the overlay visible
        // while another app is in fullscreen mode. fullScreenAuxiliary is
        // the bit WindowServer ignored on the Tauri NSWindow; on a real
        // NSPanel it's honoured correctly.
        real_panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        // NSScreenSaverWindowLevel — z-order above any other app's window,
        // including fullscreen ones. Tauri's `set_always_on_top(true)` only
        // raises level to NSFloatingWindowLevel (3), which fullscreen wins.
        let _: () = msg_send![&*real_panel, setLevel: 1000_i64];
        real_panel.setHidesOnDeactivate(false);
        // _setPreventsActivation — private API. Real NSPanel honours this
        // from _panelInitCommonCode, but we set explicitly for safety.
        let _: () = msg_send![&*real_panel, _setPreventsActivation: true];
        real_panel.setHasShadow(false);
        // sharingType=0 (NSWindowSharingNone) — screen recording / VNC see
        // this window as blank. Safe on a real NSPanel: doesn't suppress
        // WKWebView media-stream sample delivery the way it did on the Tauri
        // NSWindow (per InstantAnswer's empirical result with same flag set).
        let _: () = msg_send![&*real_panel, setSharingType: 0_usize];
    }
    eprintln!("[panel] real NSPanel created: 780x48 @ ({:.0},{:.0})", panel_x, panel_y);

    // Step 3: reparent the WKWebView from Tauri's NSWindow into the real
    // panel's contentView. Sticking the same WKWebView under a new parent
    // preserves Tauri's IPC channel (userContentController is per-WebView,
    // not per-window).
    let panel_raw = &*real_panel as *const NSPanel as isize;
    let with_webview_result = win.with_webview(move |platform_wv| unsafe {
        let wk_webview = platform_wv.inner() as *mut AnyObject;
        let panel_obj = panel_raw as *mut AnyObject;
        let content_view: *mut AnyObject = msg_send![panel_obj, contentView];
        let _: () = msg_send![content_view, addSubview: wk_webview];
        let panel_bounds: NSRect = msg_send![content_view, bounds];
        let _: () = msg_send![wk_webview, setFrame: panel_bounds];
        // NSViewWidthSizable | NSViewHeightSizable = 2 | 16 = 18
        let _: () = msg_send![wk_webview, setAutoresizingMask: 18_u64];
    });
    if let Err(e) = with_webview_result {
        eprintln!("[panel] WKWebView reparent failed: {} — overlay may not render", e);
        return;
    }
    eprintln!("[panel] WKWebView reparented");

    // Step 4: surface the panel and stash the original Tauri window
    // off-screen. We can't `win.hide()` because Tauri treats "all windows
    // hidden" as a quit signal; moving + shrinking keeps Tauri happy while
    // making the empty window invisible to the user.
    real_panel.orderFrontRegardless();
    let _ = win.set_position(tauri::LogicalPosition::new(-10000, -10000));
    let _ = win.set_size(tauri::LogicalSize::new(1u32, 1u32));

    // Click-through default matches the rest of the overlay: ignore mouse
    // events except where hit-test rectangles say otherwise. Hit-test is
    // toggled at runtime by `cursor::set_ignore_cursor` — we route those
    // calls onto the panel via `window::get_real_panel()` later.
    unsafe {
        let _: () = msg_send![&*real_panel, setIgnoresMouseEvents: true];
    }

    // Step 5: leak the panel so it lives for the entire app lifetime, and
    // store its raw pointer for commands.rs / cursor.rs to use.
    let panel_ptr = &*real_panel as *const NSPanel as isize;
    std::mem::forget(real_panel);
    window::REAL_PANEL_PTR.store(panel_ptr, std::sync::atomic::Ordering::SeqCst);
    eprintln!("[panel] REAL_PANEL_PTR = 0x{:x}", panel_ptr);
}
