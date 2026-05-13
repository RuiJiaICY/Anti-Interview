//! macOS Tauri bundle + Cargo config sanity.
//!
//! These tests parse `tauri.conf.json` and `Cargo.toml` as structured
//! formats (serde_json / toml) — not as raw text — and verify the
//! handful of macOS-impacting settings that, if accidentally reverted,
//! silently break the Mac build:
//!
//! * `app.macOSPrivateApi` must be `true` — otherwise `with_webview`
//!   on Mac panics with "macos-private-api feature not enabled" at
//!   runtime, defeating the WKWebView reparent + transparent layer
//!   tweaks.
//! * `bundle.targets` must include both `dmg` and `app` — without
//!   them `cargo tauri dev` on Mac doesn't produce a real `.app`
//!   bundle, Info.plist isn't merged, entitlements aren't honored.
//! * `bundle.macOS.entitlements` must point at the file that exists
//!   (otherwise the build silently ships an unsigned app missing all
//!   the mic / JIT entitlements).
//! * The five mac-only deps (objc2, objc2-app-kit, objc2-foundation,
//!   dispatch, core-graphics) must be present in the
//!   target.'cfg(target_os = "macos")'.dependencies table.
//! * The `tauri` crate's feature set must include `macos-private-api`.
//!
//! Cross-platform-runnable: parsing JSON / TOML works from any host.

#![cfg(feature = "mac-only")]

use std::path::PathBuf;

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read_file(rel: &str) -> String {
    let path = manifest_dir().join(rel);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("failed to read {:?}: {}", path, e))
}

// ── tauri.conf.json ─────────────────────────────────────────────────

fn tauri_conf() -> serde_json::Value {
    serde_json::from_str(&read_file("tauri.conf.json"))
        .expect("tauri.conf.json must be valid JSON")
}

#[test]
fn tauri_conf_macos_private_api_enabled() {
    let conf = tauri_conf();
    let val = conf
        .pointer("/app/macOSPrivateApi")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    assert!(
        val,
        "tauri.conf.json `app.macOSPrivateApi` must be true. The \
         WKWebView reparent + CALayer transparency code in \
         `install_macos_real_panel` calls `with_webview`, which \
         panics if this feature isn't enabled."
    );
}

#[test]
fn tauri_conf_bundle_targets_include_app_and_dmg() {
    let conf = tauri_conf();
    let targets = conf
        .pointer("/bundle/targets")
        .and_then(|v| v.as_array())
        .expect("bundle.targets must be an array")
        .iter()
        .filter_map(|v| v.as_str())
        .collect::<Vec<_>>();
    assert!(
        targets.contains(&"app"),
        "bundle.targets missing `app` — `cargo tauri dev` on Mac will \
         not produce a proper .app bundle; Info.plist won't be merged."
    );
    assert!(
        targets.contains(&"dmg"),
        "bundle.targets missing `dmg` — release packaging skips the \
         standard macOS distribution format."
    );
}

#[test]
fn tauri_conf_macos_entitlements_path_exists() {
    let conf = tauri_conf();
    let path = conf
        .pointer("/bundle/macOS/entitlements")
        .and_then(|v| v.as_str())
        .expect("bundle.macOS.entitlements must be set to the plist path");
    assert!(
        path.contains("Entitlements.plist"),
        "bundle.macOS.entitlements should point at Entitlements.plist, \
         got {:?}",
        path
    );
    // Resolve relative to src-tauri/ (the conf file's location) and
    // verify the file is on disk.
    let resolved = manifest_dir().join(path.trim_start_matches("./"));
    assert!(
        resolved.exists(),
        "Entitlements.plist not found at {:?} — bundle.macOS.entitlements \
         points at a missing file.",
        resolved
    );
}

#[test]
fn tauri_conf_no_window_content_protected_on_macos() {
    // contentProtected: true in the window definition maps to
    // NSWindow.setSharingType(.none), which empirically suppresses
    // WKWebView media-stream sample delivery on this build of
    // Tauri/wry — getUserMedia returns a live stream but no PCM ever
    // flows. The fix was to drop this key from the window definition
    // (we still set sharingType=0 on the real NSPanel created later
    // in install_macos_real_panel, where it doesn't have the
    // side-effect). Catch any future revert.
    let conf = tauri_conf();
    let windows = conf
        .pointer("/app/windows")
        .and_then(|v| v.as_array())
        .expect("app.windows must be an array");
    for (i, win) in windows.iter().enumerate() {
        let cp = win
            .pointer("/contentProtected")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        assert!(
            !cp,
            "tauri.conf.json window[{}].contentProtected is true — \
             on macOS this triggers NSWindow.setSharingType(.none) and \
             silently breaks WKWebView mic capture. Apply protection on \
             the real NSPanel via install_macos_real_panel instead.",
            i
        );
    }
}

// ── Cargo.toml ──────────────────────────────────────────────────────

fn cargo_toml() -> toml::Value {
    toml::from_str(&read_file("Cargo.toml")).expect("Cargo.toml must be valid TOML")
}

#[test]
fn cargo_tauri_macos_private_api_feature_enabled() {
    let toml = cargo_toml();
    // tauri = { version = "2", features = ["macos-private-api"] }
    let features = toml
        .get("dependencies")
        .and_then(|d| d.get("tauri"))
        .and_then(|t| t.get("features"))
        .and_then(|f| f.as_array())
        .expect("[dependencies.tauri.features] must be an array");
    let names: Vec<&str> = features.iter().filter_map(|v| v.as_str()).collect();
    assert!(
        names.contains(&"macos-private-api"),
        "tauri features missing `macos-private-api` — required for \
         transparent windows + with_webview reparent on macOS. Got: {:?}",
        names
    );
}

#[test]
fn cargo_macos_target_deps_present() {
    let toml = cargo_toml();
    // [target.'cfg(target_os = "macos")'.dependencies]
    // toml-rs nests this as: target → "cfg(target_os = \"macos\")" → dependencies.
    let target_table = toml
        .get("target")
        .and_then(|t| t.as_table())
        .expect("[target] section must be present in Cargo.toml");

    let mac_deps = target_table
        .iter()
        .find(|(k, _)| k.contains("macos"))
        .and_then(|(_, v)| v.as_table())
        .and_then(|t| t.get("dependencies"))
        .and_then(|d| d.as_table())
        .expect(
            "[target.'cfg(target_os = \"macos\")'.dependencies] must \
             be present in Cargo.toml",
        );

    for crate_name in &[
        "objc2",
        "objc2-app-kit",
        "objc2-foundation",
        "dispatch",
        "core-graphics",
    ] {
        assert!(
            mac_deps.contains_key(*crate_name),
            "Mac target deps missing `{}`. Required for the real \
             NSPanel + WKWebView reparent path in lib.rs and the \
             dispatch::Queue::main() routing in commands.rs.",
            crate_name
        );
    }
}
