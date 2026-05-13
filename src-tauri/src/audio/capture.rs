//! cpal microphone capture → 16 kHz mono i16 LE chunks.
//!
//! Replaces source's WebView2 + AudioWorklet path (PLAN §1A). Pushes PCM
//! bytes through an mpsc channel that an `AsrSession` consumes via
//! `send_pcm`.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, SampleRate, Stream, StreamConfig};
use tokio::sync::mpsc;
use tokio::sync::oneshot;

const TARGET_SAMPLE_RATE: u32 = 16_000;

pub struct MicCapture {
    /// Drops on stop, breaking the audio thread out of its loop.
    _stop: oneshot::Sender<()>,
    /// Holds the cpal Stream alive until drop.
    _stream_keepalive: StreamKeepAlive,
}

/// `Stream` is `!Send`. We hand it off to a dedicated thread that owns it
/// for its lifetime; this struct simply gates that thread.
struct StreamKeepAlive {
    _join: std::thread::JoinHandle<()>,
}

impl MicCapture {
    pub fn stop(self) {
        // Drop self; oneshot::Sender drop wakes the thread.
        drop(self);
    }
}

/// Open default input device, build a 16 kHz mono i16 stream, return handle.
/// PCM samples are pushed to `pcm_tx` in chunks (~200 ms worth at 16 kHz).
pub fn start(pcm_tx: mpsc::Sender<Vec<i16>>) -> Result<MicCapture, String> {
    let host = cpal::default_host();
    let device = host
        .default_input_device()
        .ok_or_else(|| "No default input device".to_string())?;
    let device_name = device.name().unwrap_or_else(|_| "<unknown>".into());
    let supported = device
        .default_input_config()
        .map_err(|e| format!("default_input_config: {}", e))?;
    let device_rate = supported.sample_rate().0;
    let channels = supported.channels();
    let sample_format = supported.sample_format();
    eprintln!(
        "[cpal] device=\"{}\" rate={} channels={} format={:?} → resample to 16000",
        device_name, device_rate, channels, sample_format
    );

    let (stop_tx, stop_rx) = oneshot::channel::<()>();
    let device_name_for_thread = device_name.clone();

    let join = std::thread::spawn(move || {
        let stream = match build_stream(&device, device_rate, channels, sample_format, pcm_tx) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("[cpal] build_stream failed: {}", e);
                return;
            }
        };
        if let Err(e) = stream.play() {
            eprintln!("[cpal] stream.play() failed: {}", e);
            return;
        }
        eprintln!("[cpal] stream.play() OK — \"{}\" is now live", device_name_for_thread);
        // Hold stream alive until stop signal; cpal Stream owns OS resources.
        let _ = futures_executor::block_on(stop_rx);
        drop(stream);
        eprintln!("[cpal] stream stopped");
    });

    Ok(MicCapture {
        _stop: stop_tx,
        _stream_keepalive: StreamKeepAlive { _join: join },
    })
}

fn build_stream(
    device: &cpal::Device,
    device_rate: u32,
    channels: u16,
    sample_format: SampleFormat,
    pcm_tx: mpsc::Sender<Vec<i16>>,
) -> Result<Stream, String> {
    let config = StreamConfig {
        channels,
        sample_rate: SampleRate(device_rate),
        buffer_size: cpal::BufferSize::Default,
    };

    let resample_ratio = TARGET_SAMPLE_RATE as f64 / device_rate as f64;

    macro_rules! data_callback {
        ($sample_t:ty, $to_i16:expr) => {{
            let pcm_tx = pcm_tx.clone();
            // One-shot signal that CoreAudio has actually delivered samples;
            // periodic logging just adds noise once we know the path works.
            let logged_first = std::sync::atomic::AtomicBool::new(false);
            move |data: &[$sample_t], _info: &cpal::InputCallbackInfo| {
                let mut mono = Vec::with_capacity(data.len() / channels as usize);
                let mut frame: i32 = 0;
                let mut count: u16 = 0;
                for &sample in data {
                    frame += $to_i16(sample) as i32;
                    count += 1;
                    if count == channels {
                        mono.push((frame / channels as i32) as i16);
                        frame = 0;
                        count = 0;
                    }
                }
                let resampled = resample_linear(&mono, resample_ratio);
                if !logged_first.swap(true, std::sync::atomic::Ordering::Relaxed) {
                    eprintln!(
                        "[cpal] first callback: in_samples={} resampled={}",
                        data.len(),
                        resampled.len()
                    );
                }
                if !resampled.is_empty() {
                    let _ = pcm_tx.try_send(resampled);
                }
            }
        }};
    }

    let err_fn = |err| eprintln!("[audio] cpal stream error: {}", err);

    let stream = match sample_format {
        SampleFormat::I16 => device
            .build_input_stream(&config, data_callback!(i16, |s: i16| s), err_fn, None)
            .map_err(|e| format!("build_input_stream<i16>: {}", e))?,
        SampleFormat::U16 => device
            .build_input_stream(
                &config,
                data_callback!(u16, |s: u16| (s as i32 - 32768) as i16),
                err_fn,
                None,
            )
            .map_err(|e| format!("build_input_stream<u16>: {}", e))?,
        SampleFormat::F32 => device
            .build_input_stream(
                &config,
                data_callback!(f32, |s: f32| (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16),
                err_fn,
                None,
            )
            .map_err(|e| format!("build_input_stream<f32>: {}", e))?,
        other => return Err(format!("unsupported sample format: {:?}", other)),
    };

    Ok(stream)
}

/// Simple linear resample. Acceptable for ASR — Whisper/Volcano tolerate it.
fn resample_linear(input: &[i16], ratio: f64) -> Vec<i16> {
    if input.is_empty() {
        return Vec::new();
    }
    if (ratio - 1.0).abs() < f64::EPSILON {
        return input.to_vec();
    }
    let out_len = (input.len() as f64 * ratio).round() as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = i as f64 / ratio;
        let lo = pos.floor() as usize;
        let hi = (lo + 1).min(input.len() - 1);
        let frac = pos - lo as f64;
        let s = input[lo] as f64 * (1.0 - frac) + input[hi] as f64 * frac;
        out.push(s as i16);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resample_identity_when_ratio_one() {
        let input: Vec<i16> = (0..100).collect();
        let out = resample_linear(&input, 1.0);
        assert_eq!(out, input);
    }

    #[test]
    fn resample_downsample_2x() {
        let input: Vec<i16> = vec![100, 200, 300, 400, 500, 600];
        let out = resample_linear(&input, 0.5);
        assert_eq!(out.len(), 3);
    }

    #[test]
    fn resample_upsample_2x() {
        let input: Vec<i16> = vec![0, 1000];
        let out = resample_linear(&input, 2.0);
        assert_eq!(out.len(), 4);
    }

    #[test]
    fn resample_empty_input() {
        let out = resample_linear(&[], 0.5);
        assert!(out.is_empty());
    }
}
