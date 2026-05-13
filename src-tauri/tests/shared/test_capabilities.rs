//! Regression test: capabilities/default.json must explicitly grant the
//! plugin permissions our React frontend depends on.
//!
//! WHY THIS EXISTS: tauri-plugin-global-shortcut's `:default` permission set
//! is INTENTIONALLY EMPTY (see plugin's permissions/default.toml — "No
//! features are enabled by default, as we believe the shortcuts can be
//! inherently dangerous"). Many other plugins follow the same pattern.
//!
//! Listing only `global-shortcut:default` silently denies every register()
//! call from JS. We hit this bug after porting from InstantAnswer — the
//! port copied "global-shortcut:default" but missed the explicit
//! `allow-register` / `allow-unregister` entries. All 19 shortcuts failed
//! at runtime with no Rust-side panic — only a JS console error visible
//! in DevTools.
//!
//! This test asserts the explicit allow-* permissions are present so that
//! future capability edits can't drop them silently.

#![cfg(feature = "shared")]

use serde_json::Value;

const CAPABILITIES_PATH: &str = "capabilities/default.json";

fn load_permissions() -> Vec<String> {
    let raw = std::fs::read_to_string(CAPABILITIES_PATH)
        .unwrap_or_else(|e| panic!("read {}: {}", CAPABILITIES_PATH, e));
    let v: Value = serde_json::from_str(&raw)
        .unwrap_or_else(|e| panic!("parse {}: {}", CAPABILITIES_PATH, e));
    let perms = v
        .get("permissions")
        .and_then(|p| p.as_array())
        .expect("'permissions' array missing in capabilities/default.json");
    perms
        .iter()
        .filter_map(|p| p.as_str().map(String::from))
        .collect()
}

#[test]
fn global_shortcut_register_is_explicitly_allowed() {
    let perms = load_permissions();
    assert!(
        perms.iter().any(|p| p == "global-shortcut:allow-register"),
        "MISSING global-shortcut:allow-register in capabilities — every JS \
         register() call will be denied. Plugin's `:default` set is empty by \
         design. Got permissions: {:?}",
        perms,
    );
}

#[test]
fn global_shortcut_unregister_is_explicitly_allowed() {
    let perms = load_permissions();
    assert!(
        perms.iter().any(|p| p == "global-shortcut:allow-unregister"),
        "MISSING global-shortcut:allow-unregister — unregisterAll() and \
         per-shortcut cleanup will fail. Got: {:?}",
        perms,
    );
}

#[test]
fn global_shortcut_unregister_all_is_explicitly_allowed() {
    let perms = load_permissions();
    assert!(
        perms.iter().any(|p| p == "global-shortcut:allow-unregister-all"),
        "MISSING global-shortcut:allow-unregister-all — StrictMode-safe \
         re-registration won't work. Got: {:?}",
        perms,
    );
}

#[test]
fn window_centering_is_allowed() {
    // Either the user has set window.center=true in tauri.conf.json (no IPC
    // permission needed) or the frontend can call window.center() via IPC
    // (needs core:window:allow-center). We require the IPC permission so
    // the frontend retains the option.
    let perms = load_permissions();
    assert!(
        perms.iter().any(|p| p == "core:window:allow-center"),
        "MISSING core:window:allow-center — window cannot be re-centered via \
         IPC. Got: {:?}",
        perms,
    );
}

#[test]
fn event_listen_is_allowed() {
    // useIpcEvents and tauri-adapter rely on plugin:event|listen for every
    // backend → frontend event (stage-changed, transcript-update,
    // stream-chunk, screenshot-captured, error). Without allow-listen
    // those callbacks never fire.
    let perms = load_permissions();
    assert!(
        perms
            .iter()
            .any(|p| p == "core:event:allow-listen" || p == "core:event:default"),
        "MISSING core:event:allow-listen — backend events won't reach \
         the React UI. Got: {:?}",
        perms,
    );
}

#[test]
fn all_listed_permissions_are_strings() {
    let raw = std::fs::read_to_string(CAPABILITIES_PATH).unwrap();
    let v: Value = serde_json::from_str(&raw).unwrap();
    let perms = v.get("permissions").and_then(|p| p.as_array()).unwrap();
    for (i, p) in perms.iter().enumerate() {
        assert!(
            p.is_string(),
            "permission[{}] is not a string: {:?}",
            i, p
        );
    }
}

#[test]
fn capabilities_file_targets_overlay_window() {
    let raw = std::fs::read_to_string(CAPABILITIES_PATH).unwrap();
    let v: Value = serde_json::from_str(&raw).unwrap();
    let windows = v.get("windows").and_then(|w| w.as_array()).expect("windows[]");
    let labels: Vec<&str> = windows.iter().filter_map(|w| w.as_str()).collect();
    assert!(
        labels.contains(&"overlay"),
        "capabilities/default.json must apply to the 'overlay' window. Got: {:?}",
        labels,
    );
}
