//! macOS audio capture e2e — cpal CoreAudio path.
//!
//! Verifies the Rust-side mic capture pipeline that audio_toggle wires
//! up on macOS. Specifically:
//!
//!   1. `cpal::default_host().default_input_device()` returns Some
//!      (i.e. the host machine has a default mic and we can ask for it).
//!   2. `audio::capture::start(pcm_tx)` returns Ok with a `MicCapture`
//!      handle — the cpal stream is built and `.play()` succeeded.
//!   3. Dropping the handle within ~200 ms doesn't panic and shuts the
//!      cpal thread down cleanly.
//!
//! This catches regressions like: cpal upgrade breaks the
//! SampleFormat enum, the mono-mix arithmetic overflows, or the
//! oneshot stop signal stops working. It does NOT verify that PCM
//! samples are actually flowing (that requires a non-zero
//! Microphone permission grant + speaking into the mic) — the
//! manual checklist's voice-transcription section covers that path.
//!
//! ## Pre-requisites
//!
//! * macOS 12.3+
//! * **Microphone permission** for the parent terminal. Even just
//!   building the cpal stream may trigger a TCC prompt the first time;
//!   grant + restart the terminal + re-run.

#![cfg(feature = "mac-only")]

#[cfg(target_os = "macos")]
#[test]
fn cpal_default_input_device_available() {
    use cpal::traits::{DeviceTrait, HostTrait};
    let host = cpal::default_host();
    let device = host
        .default_input_device()
        .expect("macOS should always have a default input device — even \
                 \"None\" appears as the built-in mic. Got nothing back.");
    let name = device.name().unwrap_or_else(|_| "<unknown>".into());
    eprintln!("[cpal] default input device: {}", name);

    // default_input_config tells us the device's native rate — should
    // be one of the typical Apple values.
    let cfg = device
        .default_input_config()
        .expect("default_input_config should succeed for the default device");
    let rate = cfg.sample_rate().0;
    assert!(
        rate >= 8_000 && rate <= 192_000,
        "implausible default sample rate {} Hz",
        rate
    );
}

#[cfg(target_os = "macos")]
#[test]
fn audio_capture_start_then_drop() {
    use std::time::Duration;
    use tokio::sync::mpsc;

    let (pcm_tx, _pcm_rx) = mpsc::channel::<Vec<i16>>(16);

    let handle = match anti_interview_lib::audio::capture::start(pcm_tx) {
        Ok(h) => h,
        Err(e) => {
            panic!(
                "audio::capture::start failed: {}\n\n\
                 If the message mentions permission, open\n\
                 System Settings → Privacy & Security → Microphone,\n\
                 grant the parent terminal app, quit + relaunch the\n\
                 terminal, then re-run.",
                e
            );
        }
    };

    // Let cpal run for a moment so we exercise the stream.play() path
    // and confirm it doesn't immediately error out. We don't assert on
    // received samples — that would require speaking into the mic.
    std::thread::sleep(Duration::from_millis(200));

    drop(handle);
    // The MicCapture's drop sends the oneshot stop and joins the
    // dedicated cpal thread. If the join hung, this whole test would
    // hang too — so reaching this line is itself the assertion.
}

#[cfg(not(target_os = "macos"))]
#[test]
fn cpal_default_input_device_available() {}

#[cfg(not(target_os = "macos"))]
#[test]
fn audio_capture_start_then_drop() {}
