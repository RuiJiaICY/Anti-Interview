//! macOS screenshot e2e — real CGDisplay capture pipeline.
//!
//! Mirrors InstantAnswer's `test_capture_macos.rs`: drive
//! `crate::capture::capture_screen()` end-to-end on a Mac and verify
//! the returned bytes are a valid, non-blank JPEG. This catches
//! regressions in the BGRA → RGBA reorder, the down-scale step, the
//! JPEG encoder choice, and (transitively) the Screen Recording TCC
//! permission grant.
//!
//! Runs only with `--features mac-only` on macOS. On non-Mac the
//! `#[cfg(target_os = "macos")]` strips the body, so the test is a
//! trivial pass — the harness reports it as "ran" but it didn't
//! exercise anything platform-specific.
//!
//! ## Pre-requisites
//!
//! * macOS 12.3+
//! * **Screen Recording permission** must be granted to the test
//!   binary's parent (Terminal.app, iTerm, VS Code's terminal, etc.).
//!   First failure prints a helpful message; grant + restart the
//!   terminal + re-run.

#![cfg(feature = "mac-only")]

#[cfg(target_os = "macos")]
#[test]
fn capture_screen_returns_valid_jpeg() {
    let bytes = match anti_interview_lib::capture::capture_screen() {
        Ok(b) => b,
        Err(e) => {
            panic!(
                "capture_screen() failed: {}\n\n\
                 If the message mentions Screen Recording, open\n\
                 System Settings → Privacy & Security → Screen Recording,\n\
                 grant the parent terminal app (Terminal/iTerm/VS Code),\n\
                 quit + relaunch the terminal, then re-run this test.",
                e
            );
        }
    };

    // Should be at least a few KB — anything smaller and either the
    // BGRA→RGBA path produced an empty image or the JPEG encoder
    // emitted a header-only stub.
    assert!(
        bytes.len() > 4096,
        "captured JPEG suspiciously small: {} bytes",
        bytes.len()
    );

    // JPEG magic bytes: 0xFF 0xD8 ... 0xFF 0xD9
    assert_eq!(
        &bytes[0..2],
        &[0xFF, 0xD8],
        "missing JPEG SOI marker — first bytes are {:02x?}",
        &bytes[..bytes.len().min(8)]
    );
    assert_eq!(
        &bytes[bytes.len() - 2..],
        &[0xFF, 0xD9],
        "missing JPEG EOI marker — last bytes are {:02x?}",
        &bytes[bytes.len().saturating_sub(8)..]
    );

    // Decode and verify we got a non-degenerate image. Width should be
    // ≤ 800 (we down-scale to that ceiling) and ≥ 100 (anything
    // smaller means the resize ratio collapsed).
    let img = image::load_from_memory(&bytes).expect("decoded JPEG");
    assert!(
        img.width() <= 800,
        "JPEG width {} exceeds the 800-px down-scale cap",
        img.width()
    );
    assert!(
        img.width() >= 100 && img.height() >= 100,
        "JPEG dimensions degenerate: {}x{}",
        img.width(),
        img.height()
    );

    // Non-blank check: pick 16 random pixels, verify at least one is
    // not pure black or pure white. A fully-blank capture (all 0x00 or
    // all 0xFF) almost always means the Screen Recording grant didn't
    // take effect — TCC silently feeds a blank framebuffer.
    let rgb = img.to_rgb8();
    let pixels = rgb.pixels().count();
    let stride = (pixels / 16).max(1);
    let mut has_color = false;
    for px in rgb.pixels().step_by(stride) {
        let [r, g, b] = px.0;
        if (r, g, b) != (0, 0, 0) && (r, g, b) != (255, 255, 255) {
            has_color = true;
            break;
        }
    }
    assert!(
        has_color,
        "captured image is entirely black or white — Screen Recording \
         permission likely not granted to the parent terminal"
    );
}

#[cfg(not(target_os = "macos"))]
#[test]
fn capture_screen_returns_valid_jpeg() {
    // No-op on non-Mac. The mac-only feature was enabled but the host
    // isn't macOS, so there's nothing to verify.
}
