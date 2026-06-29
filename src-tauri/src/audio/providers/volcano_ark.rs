//! Volcano Doubao SAUC bigmodel ASR provider.
//!
//! Wire protocol is the binary frame format defined in `doubao_protocol.rs`.
//! Authentication is via four `X-Api-*` request headers (NOT Bearer auth):
//!   - `X-Api-App-Key`     ← `cfg.asr.app_key`
//!   - `X-Api-Access-Key`  ← `cfg.asr.access_key`
//!   - `X-Api-Resource-Id` ← `cfg.asr.resource_id` (default `volc.bigasr.sauc.duration`)
//!   - `X-Api-Connect-Id`  ← random UUIDv4
//!
//! Frame sequence:
//!   1. Connect WSS to `cfg.asr.ws_url` (default `wss://openspeech.bytedance.com/api/v3/sauc/bigmodel_async`).
//!   2. Send `FULL_CLIENT_REQUEST` with audio config (16 kHz s16 mono PCM).
//!   3. Stream `AUDIO_ONLY_REQUEST` frames carrying raw PCM bytes.
//!   4. On shutdown, send an empty `AUDIO_ONLY_REQUEST` with `LAST_PACKET` flag.
//!   5. Each server `FULL_SERVER_RESPONSE` carries a JSON payload with
//!      `result.utterances[]`; per-utterance `definite=true` means the
//!      sentence is final, otherwise partial.

use std::time::{Duration, Instant};

use async_trait::async_trait;
use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};
use uuid::Uuid;

use crate::audio::providers::doubao_protocol::{
    build_audio_request, build_full_client_request, parse_server_message, DoubaoServerMessage,
};
use crate::audio::{AsrEvent, AsrLanguage, AsrProvider, AsrSession};
use crate::config::AsrSection;
use crate::state::TranscriptSegment;

const DEFAULT_WS_URL: &str = "wss://openspeech.bytedance.com/api/v3/sauc/bigmodel_async";
const DEFAULT_RESOURCE_ID: &str = "volc.bigasr.sauc.duration";
/// Maximum reconnect attempts on transient WS errors. Mirrors InstantAnswer
/// (audio.rs MAX_RECONNECTS = 5). Backoff is `500ms × attempt_index` so the
/// total wait before giving up is ~7.5 s.
const MAX_RECONNECTS: u32 = 5;

type DoubaoStream = WebSocketStream<MaybeTlsStream<TcpStream>>;
type DoubaoWriter = SplitSink<DoubaoStream, Message>;
type DoubaoReader = SplitStream<DoubaoStream>;

/// Outcome of `run_ws_loop`. `GracefulClose` and `ChannelClosed` mean the
/// caller wanted us to stop (drop pcm sender or server sent Close); the
/// outer loop exits without retrying. `Error` means a transient WS read or
/// write failure — the outer loop reconnects up to MAX_RECONNECTS.
enum LoopExit {
    GracefulClose,
    ChannelClosed,
    Error(String),
}

#[derive(Clone)]
pub struct VolcanoArkProvider {
    pub ws_url: String,
    /// New console: single `X-Api-Key` header (APP ID).
    pub api_key: Option<String>,
    /// Old console: `X-Api-Access-Key` header.
    pub access_key: Option<String>,
    /// Old console: `X-Api-App-Key` header.
    pub app_key: Option<String>,
    pub resource_id: String,
}

impl VolcanoArkProvider {
    pub fn from_config(cfg: &AsrSection) -> Result<Self, String> {
        let use_new = !cfg.api_key.is_empty();
        let use_old = !cfg.access_key.is_empty() && !cfg.app_key.is_empty();

        if !use_new && !use_old {
            return Err(
                "ASR credentials missing — set [asr] api_key (new console) \
                 or both access_key + app_key (old console) in config.toml"
                    .into(),
            );
        }

        Ok(Self {
            ws_url: pick(&cfg.ws_url, DEFAULT_WS_URL),
            api_key: if use_new { Some(cfg.api_key.clone()) } else { None },
            access_key: if use_old { Some(cfg.access_key.clone()) } else { None },
            app_key: if use_old { Some(cfg.app_key.clone()) } else { None },
            resource_id: pick(&cfg.resource_id, DEFAULT_RESOURCE_ID),
        })
    }
}

fn pick(value: &str, default: &str) -> String {
    if value.is_empty() {
        default.into()
    } else {
        value.into()
    }
}

#[async_trait]
impl AsrProvider for VolcanoArkProvider {
    async fn connect(&self, language: AsrLanguage) -> Result<Box<dyn AsrSession>, String> {
        // Initial connection has to succeed — if the user's credentials are
        // wrong or the network is down at toggle time we want to fail fast,
        // not enter the reconnect loop and pretend a session is live.
        let (writer, reader, connect_id) = open_ws(self).await?;

        let (pcm_tx, pcm_rx) = mpsc::channel::<Vec<i16>>(256);
        let (event_tx, event_rx) = mpsc::channel::<AsrEvent>(64);

        let provider = self.clone();
        let language_code = language.as_code().to_string();

        // Single combined task that owns both halves of the WS, runs the
        // select! loop, and on transient errors reopens the WS up to
        // MAX_RECONNECTS times. Doubao's session is per-connection — each
        // reconnect issues a fresh connect_id and a new FULL_CLIENT_REQUEST
        // (lazily, on the next PCM chunk). Audio chunks queued on pcm_rx
        // during the reconnect window aren't dropped; they're consumed by
        // the next select! iteration once the new socket is up.
        tokio::spawn(async move {
            let mut writer = writer;
            let mut reader = reader;
            let mut connect_id = connect_id;
            let mut pcm_rx = pcm_rx;
            let mut session_started = false;
            let mut reconnect_count: u32 = 0;

            loop {
                let exit = run_ws_loop(
                    &mut writer,
                    &mut reader,
                    &mut pcm_rx,
                    &event_tx,
                    &mut session_started,
                    &connect_id,
                    &language_code,
                )
                .await;

                match exit {
                    LoopExit::GracefulClose | LoopExit::ChannelClosed => {
                        eprintln!(
                            "[doubao] graceful close (session_started={})",
                            session_started
                        );
                        break;
                    }
                    LoopExit::Error(initial_err) => {
                        // Reconnect inline. The crucial property is that we
                        // never re-enter `run_ws_loop` while writer/reader
                        // are still the dead halves: if we did, the next
                        // select! tick could pop a PCM frame off pcm_rx
                        // (committing the dequeue) and only THEN discover
                        // the socket is dead — that frame would be
                        // permanently lost since mpsc has no peek/rollback.
                        // Stay in this inner loop until either we have a
                        // live socket or we exhaust MAX_RECONNECTS, then
                        // break the outer loop.
                        let mut last_err = initial_err;
                        let connected = loop {
                            reconnect_count += 1;
                            if reconnect_count > MAX_RECONNECTS {
                                eprintln!(
                                    "[doubao] reconnects exhausted after {} attempts: {}",
                                    MAX_RECONNECTS, last_err
                                );
                                let _ = event_tx
                                    .send(AsrEvent::Error(format!(
                                        "ASR connection lost after {} retries: {}",
                                        MAX_RECONNECTS, last_err
                                    )))
                                    .await;
                                break false;
                            }
                            let delay_ms = 500u64 * reconnect_count as u64;
                            eprintln!(
                                "[doubao] reconnecting ({}/{}) in {}ms after: {}",
                                reconnect_count, MAX_RECONNECTS, delay_ms, last_err
                            );
                            tokio::time::sleep(Duration::from_millis(delay_ms)).await;

                            match open_ws(&provider).await {
                                Ok((new_w, new_r, new_id)) => {
                                    writer = new_w;
                                    reader = new_r;
                                    connect_id = new_id;
                                    // Brand-new Doubao session — re-send
                                    // FULL_CLIENT_REQUEST on the next PCM
                                    // chunk. PCM that queued up in pcm_rx
                                    // during the reconnect window is
                                    // preserved (mpsc is FIFO, cap 256);
                                    // run_ws_loop will drain it on the new
                                    // socket.
                                    session_started = false;
                                    eprintln!(
                                        "[doubao] reconnected ({}/{})",
                                        reconnect_count, MAX_RECONNECTS
                                    );
                                    break true;
                                }
                                Err(e) => {
                                    eprintln!("[doubao] reconnect attempt failed: {}", e);
                                    last_err = e;
                                    // Loop: bump count, sleep, retry open_ws.
                                    // Critically we do NOT fall through to
                                    // run_ws_loop — that would touch dead
                                    // halves and lose a PCM frame.
                                }
                            }
                        };
                        if !connected {
                            break;
                        }
                    }
                }
            }

            // Send LAST_PACKET on graceful close if we ever started a
            // session, then drop the socket. Skipped on reconnect-exhausted
            // exit (the WS is already broken).
            if session_started {
                let _ = writer
                    .send(Message::Binary(build_audio_request(&[], true)))
                    .await;
            }
            let _ = writer.close().await;
            let _ = event_tx.send(AsrEvent::Closed).await;
        });

        Ok(Box::new(VolcanoArkSession { pcm_tx, event_rx }))
    }
}

/// Open one WS to Doubao. Auth mode:
///   - New console: single `X-Api-Key` header (api_key = APP ID)
///   - Old console: `X-Api-App-Key` + `X-Api-Access-Key` headers
/// Both modes also send `X-Api-Resource-Id` and `X-Api-Connect-Id`.
async fn open_ws(
    provider: &VolcanoArkProvider,
) -> Result<(DoubaoWriter, DoubaoReader, String), String> {
    let connect_id = Uuid::new_v4().to_string();

    let mut req = provider
        .ws_url
        .as_str()
        .into_client_request()
        .map_err(|e| format!("ws request: {}", e))?;
    let h = req.headers_mut();

    // Auth headers: new console (single key) vs old console (dual key)
    if let Some(api_key) = &provider.api_key {
        h.insert(
            "X-Api-Key",
            api_key
                .parse()
                .map_err(|e| format!("X-Api-Key header: {}", e))?,
        );
        eprintln!("[doubao] using new console auth (X-Api-Key)");
    } else if let (Some(app_key), Some(access_key)) = (&provider.app_key, &provider.access_key) {
        h.insert(
            "X-Api-App-Key",
            app_key
                .parse()
                .map_err(|e| format!("X-Api-App-Key header: {}", e))?,
        );
        h.insert(
            "X-Api-Access-Key",
            access_key
                .parse()
                .map_err(|e| format!("X-Api-Access-Key header: {}", e))?,
        );
        eprintln!("[doubao] using old console auth (X-Api-App-Key + X-Api-Access-Key)");
    }

    h.insert(
        "X-Api-Resource-Id",
        provider
            .resource_id
            .parse()
            .map_err(|e| format!("X-Api-Resource-Id header: {}", e))?,
    );
    h.insert(
        "X-Api-Connect-Id",
        connect_id
            .parse()
            .map_err(|e| format!("X-Api-Connect-Id header: {}", e))?,
    );

    eprintln!(
        "[doubao] connecting url={} resource_id={} connect_id={}",
        provider.ws_url, provider.resource_id, connect_id
    );
    let (ws, _resp) = tokio_tungstenite::connect_async(req)
        .await
        .map_err(|e| format!("connect: {}", e))?;
    eprintln!("[doubao] WS handshake ok");

    let (writer, reader) = ws.split();
    Ok((writer, reader, connect_id))
}

/// One iteration of the read+write select-loop. Runs until either:
///   - the caller drops the pcm sender (GracefulClose / ChannelClosed)
///   - the WebSocket reads/writes fail (Error → caller reconnects)
///
/// Doubao server-side `MSG_ERROR` frames are NOT classified as Error —
/// those mean auth/protocol issues that won't recover from a reconnect, so
/// we surface them as AsrEvent::Error and exit gracefully.
///
/// Frame format / FULL_CLIENT_REQUEST timing logic mirrors the original
/// pre-refactor writer task: deferred init, log every 5th + every 25th
/// audio frame, swallow per-frame parse errors instead of killing the
/// session.
async fn run_ws_loop(
    writer: &mut DoubaoWriter,
    reader: &mut DoubaoReader,
    pcm_rx: &mut mpsc::Receiver<Vec<i16>>,
    event_tx: &mpsc::Sender<AsrEvent>,
    session_started: &mut bool,
    connect_id: &str,
    language_code: &str,
) -> LoopExit {
    let mut frame_count: u64 = 0;
    let mut rx_count: u64 = 0;

    loop {
        tokio::select! {
            cmd = pcm_rx.recv() => {
                match cmd {
                    None => return LoopExit::ChannelClosed,
                    Some(pcm) => {
                        let mut bytes = Vec::with_capacity(pcm.len() * 2);
                        let mut sum_sq: u64 = 0;
                        for s in &pcm {
                            bytes.extend_from_slice(&s.to_le_bytes());
                            sum_sq += (*s as i64 * *s as i64) as u64;
                        }
                        let rms = if pcm.is_empty() {
                            0.0
                        } else {
                            ((sum_sq as f64) / pcm.len() as f64).sqrt()
                        };

                        if !*session_started {
                            let init = build_full_client_request(connect_id, language_code);
                            eprintln!(
                                "[doubao] (deferred) sending FULL_CLIENT_REQUEST ({} bytes) on first PCM",
                                init.len()
                            );
                            if let Err(e) = writer.send(Message::Binary(init)).await {
                                return LoopExit::Error(format!("full-client-request: {}", e));
                            }
                            *session_started = true;
                        }

                        let frame = build_audio_request(&bytes, false);
                        if let Err(e) = writer.send(Message::Binary(frame)).await {
                            return LoopExit::Error(format!("audio frame send: {}", e));
                        }
                        frame_count += 1;
                        if frame_count <= 5 || frame_count % 25 == 0 {
                            eprintln!(
                                "[doubao] tx audio frame #{} samples={} bytes={} rms={:.0}",
                                frame_count,
                                pcm.len(),
                                bytes.len(),
                                rms
                            );
                        }
                    }
                }
            }
            msg = reader.next() => {
                match msg {
                    Some(Ok(Message::Binary(bytes))) => {
                        rx_count += 1;
                        match parse_server_message(&bytes) {
                            Ok(DoubaoServerMessage::Result { sequence, json }) => {
                                let result = json.get("result");
                                let text_preview = result
                                    .and_then(|r| r.get("text"))
                                    .and_then(|t| t.as_str())
                                    .unwrap_or("<no text>");
                                let utt_count = result
                                    .and_then(|r| r.get("utterances"))
                                    .and_then(|u| u.as_array())
                                    .map(|a| a.len())
                                    .unwrap_or(0);
                                eprintln!(
                                    "[doubao] rx #{} Result seq={:?} utterances={} text=\"{}\"",
                                    rx_count, sequence, utt_count, text_preview
                                );
                                let events = json_to_events(&json);
                                if events.is_empty() && (utt_count > 0 || !text_preview.is_empty())
                                {
                                    eprintln!(
                                        "[doubao] rx #{} produced 0 events, raw: {}",
                                        rx_count, json
                                    );
                                }
                                for evt in events {
                                    if event_tx.send(evt).await.is_err() {
                                        return LoopExit::ChannelClosed;
                                    }
                                }
                            }
                            Ok(DoubaoServerMessage::Error { code, message }) => {
                                eprintln!(
                                    "[doubao] rx #{} server error code={} msg={}",
                                    rx_count, code, message
                                );
                                let _ = event_tx
                                    .send(AsrEvent::Error(format!("doubao {}: {}", code, message)))
                                    .await;
                                // Server-side errors (auth, malformed
                                // FULL_CLIENT_REQUEST, etc.) won't recover
                                // from a reconnect — exit gracefully.
                                return LoopExit::GracefulClose;
                            }
                            Err(e) => {
                                eprintln!(
                                    "[doubao] rx #{} parse FAIL: {} (first 32 bytes: {:02x?})",
                                    rx_count,
                                    e,
                                    &bytes[..bytes.len().min(32)]
                                );
                                let _ = event_tx
                                    .send(AsrEvent::Error(format!("frame parse: {}", e)))
                                    .await;
                                // Continue reading; protocol mishap on one
                                // frame shouldn't kill the whole session.
                            }
                        }
                    }
                    Some(Ok(Message::Close(frame))) => {
                        eprintln!("[doubao] WS close from server: {:?}", frame);
                        return LoopExit::GracefulClose;
                    }
                    Some(Ok(Message::Text(t))) => {
                        eprintln!("[doubao] unexpected Text frame: {}", t);
                    }
                    Some(Err(e)) => {
                        return LoopExit::Error(format!("ws read: {}", e));
                    }
                    None => {
                        return LoopExit::Error("ws stream ended".into());
                    }
                    _ => {}
                }
            }
        }
    }
}

pub struct VolcanoArkSession {
    pcm_tx: mpsc::Sender<Vec<i16>>,
    event_rx: mpsc::Receiver<AsrEvent>,
}

impl VolcanoArkSession {
    /// Test-only constructor — wires the inner channels directly so unit
    /// tests can exercise the trait contract without a real WSS connection.
    pub fn new_for_test(
        pcm_tx: mpsc::Sender<Vec<i16>>,
        event_rx: mpsc::Receiver<AsrEvent>,
    ) -> Self {
        Self { pcm_tx, event_rx }
    }
}

#[async_trait]
impl AsrSession for VolcanoArkSession {
    fn pcm_sender(&self) -> mpsc::Sender<Vec<i16>> {
        self.pcm_tx.clone()
    }

    async fn send_pcm(&self, pcm: &[i16]) -> Result<(), String> {
        if pcm.is_empty() {
            return Ok(());
        }
        self.pcm_tx
            .send(pcm.to_vec())
            .await
            .map_err(|_| "pcm channel closed".into())
    }

    async fn recv_event(&mut self) -> Option<AsrEvent> {
        self.event_rx.recv().await
    }

    async fn close(self: Box<Self>) {
        // Drop pcm_tx → writer task drains and sends the LAST_PACKET frame.
        let _ = self;
    }
}

/// Walk a Doubao `FULL_SERVER_RESPONSE` payload and yield one `AsrEvent` per
/// utterance. `result.utterances[i].definite=true` ⇒ Final, else Partial.
/// If `utterances` is missing or empty but `result.text` exists, fall back
/// to a single Partial event with the full text (better than dropping it).
fn json_to_events(payload: &Value) -> Vec<AsrEvent> {
    let result = match payload.get("result") {
        Some(r) => r,
        None => return Vec::new(),
    };

    if let Some(utts) = result.get("utterances").and_then(Value::as_array) {
        if !utts.is_empty() {
            let mut out = Vec::with_capacity(utts.len());
            for u in utts {
                let text = u.get("text").and_then(Value::as_str).unwrap_or("").trim();
                if text.is_empty() {
                    continue;
                }
                let definite = u.get("definite").and_then(Value::as_bool).unwrap_or(false);
                let seg = TranscriptSegment {
                    speaker: "user".into(),
                    text: text.into(),
                    timestamp: now_ms(),
                    is_final: definite,
                };
                out.push(if definite {
                    AsrEvent::Final(seg)
                } else {
                    AsrEvent::Partial(seg)
                });
            }
            return out;
        }
    }

    if let Some(text) = result.get("text").and_then(Value::as_str) {
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            return vec![AsrEvent::Partial(TranscriptSegment {
                speaker: "user".into(),
                text: trimmed.into(),
                timestamp: now_ms(),
                is_final: false,
            })];
        }
    }

    Vec::new()
}

fn now_ms() -> f64 {
    static EPOCH: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    let epoch = EPOCH.get_or_init(Instant::now);
    epoch.elapsed().as_secs_f64() * 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn from_config_requires_access_and_app_keys() {
        let cfg = AsrSection::default();
        assert!(VolcanoArkProvider::from_config(&cfg).is_err());

        let mut cfg = AsrSection::default();
        cfg.access_key = "ak".into();
        assert!(VolcanoArkProvider::from_config(&cfg).is_err(), "app_key still missing");

        let mut cfg = AsrSection::default();
        cfg.app_key = "pk".into();
        assert!(VolcanoArkProvider::from_config(&cfg).is_err(), "access_key still missing");

        let mut cfg = AsrSection::default();
        cfg.access_key = "ak".into();
        cfg.app_key = "pk".into();
        let p = VolcanoArkProvider::from_config(&cfg).unwrap();
        assert_eq!(p.ws_url, DEFAULT_WS_URL);
        assert_eq!(p.resource_id, DEFAULT_RESOURCE_ID);
    }

    #[test]
    fn from_config_overrides_url_and_resource() {
        let mut cfg = AsrSection::default();
        cfg.access_key = "ak".into();
        cfg.app_key = "pk".into();
        cfg.ws_url = "wss://example.com/ws".into();
        cfg.resource_id = "custom".into();
        let p = VolcanoArkProvider::from_config(&cfg).unwrap();
        assert_eq!(p.ws_url, "wss://example.com/ws");
        assert_eq!(p.resource_id, "custom");
    }

    #[test]
    fn json_to_events_emits_final_for_definite_utterance() {
        let payload = json!({
            "result": {
                "text": "你好世界",
                "utterances": [
                    {"text": "你好", "definite": true},
                    {"text": "世界", "definite": false},
                ]
            }
        });
        let events = json_to_events(&payload);
        assert_eq!(events.len(), 2);
        match &events[0] {
            AsrEvent::Final(s) => {
                assert_eq!(s.text, "你好");
                assert!(s.is_final);
            }
            other => panic!("expected Final, got {other:?}"),
        }
        match &events[1] {
            AsrEvent::Partial(s) => {
                assert_eq!(s.text, "世界");
                assert!(!s.is_final);
            }
            other => panic!("expected Partial, got {other:?}"),
        }
    }

    #[test]
    fn json_to_events_falls_back_to_text_when_no_utterances() {
        let payload = json!({"result": {"text": "fallback"}});
        let events = json_to_events(&payload);
        assert_eq!(events.len(), 1);
        match &events[0] {
            AsrEvent::Partial(s) => assert_eq!(s.text, "fallback"),
            other => panic!("expected Partial, got {other:?}"),
        }
    }

    #[test]
    fn json_to_events_drops_empty_text() {
        let payload = json!({"result": {"text": "", "utterances": [{"text": "  ", "definite": true}]}});
        assert!(json_to_events(&payload).is_empty());
    }

    #[test]
    fn json_to_events_no_result_field() {
        let payload = json!({});
        assert!(json_to_events(&payload).is_empty());
    }
}
