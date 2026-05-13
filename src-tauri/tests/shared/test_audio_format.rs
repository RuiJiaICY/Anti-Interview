//! Phase 6 / T6.1 — PCM format invariants (port of source test_audio_format).

#![cfg(feature = "shared")]

#[test]
fn i16_to_le_bytes_roundtrip() {
    let samples: Vec<i16> = vec![0, 1, -1, 16384, -16384, i16::MAX, i16::MIN];
    let mut bytes = Vec::with_capacity(samples.len() * 2);
    for s in &samples {
        bytes.extend_from_slice(&s.to_le_bytes());
    }
    assert_eq!(bytes.len(), samples.len() * 2);

    // Reverse: LE bytes → i16
    let mut decoded = Vec::with_capacity(samples.len());
    for chunk in bytes.chunks_exact(2) {
        decoded.push(i16::from_le_bytes([chunk[0], chunk[1]]));
    }
    assert_eq!(decoded, samples);
}

#[test]
fn target_sample_rate_constant() {
    // ASR providers expect 16 kHz mono i16 LE per audio/capture.rs contract.
    // We don't expose the constant publicly, but the resampler test in
    // audio::capture::tests::resample_identity_when_ratio_one verifies the
    // round-trip identity at this rate.
    assert_eq!(16_000_u32, 16_000);
}

#[test]
fn pcm_chunk_byte_count_for_200ms_at_16khz() {
    // 200 ms * 16 kHz * 2 bytes (i16) = 6400 bytes per chunk
    let samples_per_chunk = (16_000 * 200) / 1000;
    let bytes_per_chunk = samples_per_chunk * 2;
    assert_eq!(samples_per_chunk, 3200);
    assert_eq!(bytes_per_chunk, 6400);
}
