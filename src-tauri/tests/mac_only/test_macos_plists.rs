//! macOS plist sanity checks — Info.plist + Entitlements.plist must
//! carry the keys that the WKWebView mic / TCC / hardened-runtime
//! pipeline depends on.
//!
//! These are file-content tests, not source-code grep tests: the
//! plists are a fixed XML schema and the keys we care about either
//! exist or don't. If a key vanishes (e.g. someone reformats the
//! plist and accidentally deletes a `<true/>` line), the production
//! app silently breaks at runtime — TCC denies the mic with no
//! diagnostic, or a notarized release crashes on launch under the
//! hardened runtime. These tests catch that at `cargo test` time.
//!
//! Cross-platform-runnable: `read_to_string` on the source plist
//! works from any host. The `feature = "mac-only"` gate just keeps
//! them from running unless the user explicitly opts in.

#![cfg(feature = "mac-only")]

use std::path::PathBuf;

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read_plist(name: &str) -> String {
    let path = manifest_dir().join(name);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("failed to read {:?}: {}", path, e))
}

/// Returns true if the plist contains the key followed by a `<true/>`
/// boolean value. Tolerant to whitespace / line-break variation
/// between the `<key>` and value lines.
fn plist_bool_true(content: &str, key: &str) -> bool {
    let needle = format!("<key>{}</key>", key);
    let Some(idx) = content.find(&needle) else {
        return false;
    };
    let tail = &content[idx + needle.len()..];
    // Look only in the next ~120 chars — that's plenty for whitespace
    // + the `<true/>` literal but bounded so we can't accidentally
    // match a `<true/>` belonging to the *next* key.
    let window = &tail[..tail.len().min(120)];
    window.contains("<true/>")
}

/// Returns the `<string>...</string>` value associated with `key`, or
/// None if the key is absent / has a non-string value. Trims surrounding
/// whitespace.
fn plist_string_value(content: &str, key: &str) -> Option<String> {
    let needle = format!("<key>{}</key>", key);
    let idx = content.find(&needle)?;
    let tail = &content[idx + needle.len()..];
    let start = tail.find("<string>")? + "<string>".len();
    let end = tail[start..].find("</string>")?;
    Some(tail[start..start + end].trim().to_string())
}

// ── Info.plist ──────────────────────────────────────────────────────

#[test]
fn info_plist_has_lsuielement_true() {
    let content = read_plist("Info.plist");
    assert!(
        plist_bool_true(&content, "LSUIElement"),
        "Info.plist must declare LSUIElement=<true/> so the overlay \
         is hidden from the Dock and ⌘-Tab. Without this, the app \
         icon flashes briefly at launch even with \
         setActivationPolicy(.Accessory)."
    );
}

#[test]
fn info_plist_has_microphone_usage_description() {
    let content = read_plist("Info.plist");
    let value = plist_string_value(&content, "NSMicrophoneUsageDescription")
        .expect(
            "Info.plist must declare NSMicrophoneUsageDescription. \
             Without this key, macOS TCC silently denies getUserMedia / \
             cpal mic access and the audio panel produces no PCM.",
        );
    assert!(
        !value.is_empty(),
        "NSMicrophoneUsageDescription is present but empty — TCC \
         requires a user-facing reason string."
    );
}

// ── Entitlements.plist ──────────────────────────────────────────────

#[test]
fn entitlements_plist_grants_audio_input() {
    let content = read_plist("Entitlements.plist");
    assert!(
        plist_bool_true(&content, "com.apple.security.device.audio-input"),
        "Entitlements.plist must declare \
         com.apple.security.device.audio-input=<true/>. Under \
         sandboxing or hardened runtime the mic is denied even with \
         NSMicrophoneUsageDescription set, until this entitlement is \
         present."
    );
}

#[test]
fn entitlements_plist_allows_jit() {
    let content = read_plist("Entitlements.plist");
    // WKWebView's JavaScriptCore wants both of these under the
    // hardened runtime. Dev builds tolerate their absence; signed +
    // notarized release builds crash on launch without them.
    assert!(
        plist_bool_true(&content, "com.apple.security.cs.allow-jit"),
        "Entitlements.plist missing com.apple.security.cs.allow-jit — \
         a notarized release build will crash on first JS execution."
    );
    assert!(
        plist_bool_true(
            &content,
            "com.apple.security.cs.allow-unsigned-executable-memory"
        ),
        "Entitlements.plist missing \
         com.apple.security.cs.allow-unsigned-executable-memory — \
         WKWebView's JIT-compiled code regions get rejected by \
         macOS code-signing enforcement at launch."
    );
}
