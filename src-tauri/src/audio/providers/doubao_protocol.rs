//! Volcano Doubao SAUC bigmodel binary protocol — frame builder & parser.
//!
//! Ported from InstantAnswer's `electron/DoubaoProtocol.ts` (Buffer-based JS)
//! into pure Rust with no I/O dependencies. The WebSocket transport sits on
//! top of this module in `volcano_ark.rs`.
//!
//! ## Frame format (no sequence)
//!
//! ```text
//! ┌────────────┬────────────┬────────────┬────────────┐
//! │ byte 0     │ byte 1     │ byte 2     │ byte 3     │
//! ├────────────┼────────────┼────────────┼────────────┤
//! │ ver | hsz  │ msgT | flg │ ser | comp │ reserved   │  Header (4B)
//! ├────────────┴────────────┴────────────┴────────────┤
//! │              payload size (BE u32)                │  PayloadSize (4B)
//! ├────────────────────────────────────────────────────┤
//! │              payload (UTF-8 JSON or PCM bytes)    │  Payload (var)
//! └────────────────────────────────────────────────────┘
//! ```
//!
//! `ver = 0b0001` (protocol v1), `hsz = 0b0001` (header size = 1×4 bytes),
//! `ser = 0b0001` (JSON), `comp = 0b0000` (no compression). The high nibble
//! of byte 1 carries the message type, the low nibble carries flags.
//!
//! Sequence-bearing frames (server-side) interleave a 4-byte big-endian i32
//! sequence between header and payload-size — handled in `parse_server_message`.

use serde_json::{json, Value};

// ── Bit-packing constants ────────────────────────────────────────────────────

const PROTOCOL_VERSION: u8 = 0b0001;
const HEADER_SIZE_4B: u8 = 0b0001;
const SERIALIZATION_JSON: u8 = 0b0001;
const COMPRESSION_NONE: u8 = 0b0000;

pub const MSG_FULL_CLIENT_REQUEST: u8 = 0b0001;
pub const MSG_AUDIO_ONLY_REQUEST: u8 = 0b0010;
pub const MSG_FULL_SERVER_RESPONSE: u8 = 0b1001;
pub const MSG_ERROR: u8 = 0b1111;

pub const FLAG_NORMAL: u8 = 0b0000;
pub const FLAG_WITH_SEQUENCE: u8 = 0b0001;
pub const FLAG_LAST_PACKET: u8 = 0b0010;

// ── Builders ─────────────────────────────────────────────────────────────────

/// Build a frame with no sequence number: `header + payload_size + payload`.
fn build_frame(message_type: u8, flags: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(8 + payload.len());
    out.push((PROTOCOL_VERSION << 4) | HEADER_SIZE_4B);
    out.push((message_type << 4) | flags);
    out.push((SERIALIZATION_JSON << 4) | COMPRESSION_NONE);
    out.push(0x00);
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(payload);
    out
}

/// Build a `FULL_CLIENT_REQUEST` frame carrying the session configuration.
/// Mirrors `DoubaoProtocol.buildFullClientRequest` in InstantAnswer:
/// 16 kHz mono pcm s16, ITN + punctuation enabled, single-utterance result
/// type, show utterances (so we can use `definite` to split partial/final).
/// `_language` is unused — the SAUC bigmodel resource auto-detects language
/// per InstantAnswer's tested behavior; kept in the signature for future
/// resource variants that do honor it.
pub fn build_full_client_request(uid: &str, _language: &str) -> Vec<u8> {
    let payload = json!({
        "user": {
            "uid": uid,
            "platform": std::env::consts::OS,
        },
        "audio": {
            "format": "pcm",
            "rate": 16000,
            "bits": 16,
            "channel": 1,
        },
        "request": {
            "model_name": "bigmodel",
            "enable_itn": true,
            "enable_punc": true,
            "enable_ddc": false,
            "result_type": "single",
            "show_utterances": true,
            "end_window_size": 800,
            "corpus": {},
        },
    });
    let bytes = serde_json::to_vec(&payload).expect("static json never fails");
    build_frame(MSG_FULL_CLIENT_REQUEST, FLAG_NORMAL, &bytes)
}

/// Build an `AUDIO_ONLY_REQUEST` frame carrying raw PCM bytes (s16 LE).
/// Set `is_last=true` for the empty terminator frame that signals end-of-stream.
pub fn build_audio_request(pcm_bytes: &[u8], is_last: bool) -> Vec<u8> {
    let flags = if is_last { FLAG_LAST_PACKET } else { FLAG_NORMAL };
    build_frame(MSG_AUDIO_ONLY_REQUEST, flags, pcm_bytes)
}

// ── Parser ───────────────────────────────────────────────────────────────────

#[derive(Debug)]
pub enum DoubaoServerMessage {
    /// Recognition payload (`result.text`, `result.utterances`).
    Result {
        sequence: Option<i32>,
        json: Value,
    },
    /// Server-emitted error (e.g. "task already finished").
    Error { code: u32, message: String },
}

/// Parse one server-side binary frame. Returns `Err` on malformed bytes or
/// unsupported protocol version. Compression is not supported (matches
/// InstantAnswer's parser) — server is expected to respond with comp=0 for
/// the `volc.bigasr.sauc.duration` resource.
pub fn parse_server_message(data: &[u8]) -> Result<DoubaoServerMessage, String> {
    if data.len() < 4 {
        return Err(format!("frame too short ({} bytes)", data.len()));
    }
    let protocol_version = (data[0] >> 4) & 0x0F;
    if protocol_version != 1 {
        return Err(format!("unsupported protocol version: {protocol_version}"));
    }
    let message_type = (data[1] >> 4) & 0x0F;
    let flags = data[1] & 0x0F;

    match message_type {
        MSG_ERROR => {
            // Header(4) + ErrorCode(4) + ErrorSize(4) + ErrorMessage(var)
            if data.len() < 12 {
                return Err(format!("error frame too short ({} bytes)", data.len()));
            }
            let code = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
            let size = u32::from_be_bytes([data[8], data[9], data[10], data[11]]) as usize;
            if data.len() < 12 + size {
                return Err(format!(
                    "error frame truncated (need {}, have {})",
                    12 + size,
                    data.len()
                ));
            }
            let message = String::from_utf8_lossy(&data[12..12 + size]).into_owned();
            Ok(DoubaoServerMessage::Error { code, message })
        }
        MSG_FULL_SERVER_RESPONSE => {
            let has_sequence = (flags & FLAG_WITH_SEQUENCE) != 0;
            let (sequence, payload_off) = if has_sequence {
                if data.len() < 12 {
                    return Err(format!(
                        "response with sequence too short ({} bytes)",
                        data.len()
                    ));
                }
                let seq = i32::from_be_bytes([data[4], data[5], data[6], data[7]]);
                (Some(seq), 8)
            } else {
                if data.len() < 8 {
                    return Err(format!("response too short ({} bytes)", data.len()));
                }
                (None, 4)
            };
            let payload_size = u32::from_be_bytes([
                data[payload_off],
                data[payload_off + 1],
                data[payload_off + 2],
                data[payload_off + 3],
            ]) as usize;
            let payload_start = payload_off + 4;
            if data.len() < payload_start + payload_size {
                return Err(format!(
                    "response payload truncated (need {}, have {})",
                    payload_start + payload_size,
                    data.len()
                ));
            }
            let json: Value = serde_json::from_slice(&data[payload_start..payload_start + payload_size])
                .map_err(|e| format!("json parse: {e}"))?;
            Ok(DoubaoServerMessage::Result { sequence, json })
        }
        other => Err(format!("unsupported message type: 0b{other:04b}")),
    }
}

// ── Tests ────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_client_request_header_layout() {
        let frame = build_full_client_request("test-uid", "zh-CN");
        // Header byte 0: protocol_version(1) << 4 | header_size(1) = 0x11
        assert_eq!(frame[0], 0x11);
        // Header byte 1: msg_type(0b0001) << 4 | flags(0b0000) = 0x10
        assert_eq!(frame[1], 0x10);
        // Header byte 2: serialization(JSON=1) << 4 | compression(none=0) = 0x10
        assert_eq!(frame[2], 0x10);
        // Header byte 3: reserved
        assert_eq!(frame[3], 0x00);
        // Payload size starts at byte 4 (BE u32)
        let size = u32::from_be_bytes([frame[4], frame[5], frame[6], frame[7]]) as usize;
        assert_eq!(size, frame.len() - 8);
        // Payload is valid UTF-8 JSON containing the uid + audio rate
        let payload = &frame[8..];
        let s = std::str::from_utf8(payload).expect("utf-8");
        assert!(s.contains("test-uid"));
        assert!(s.contains("\"rate\":16000"));
    }

    #[test]
    fn audio_request_layout_normal_and_last() {
        let pcm = [0x01u8, 0x02, 0x03, 0x04];
        let normal = build_audio_request(&pcm, false);
        // msg_type(AUDIO_ONLY=0b0010) << 4 | flags(NORMAL=0) = 0x20
        assert_eq!(normal[1], 0x20);
        // payload is the raw PCM appended verbatim
        assert_eq!(&normal[8..], &pcm);

        let last = build_audio_request(&[], true);
        // msg_type(0b0010) << 4 | flags(LAST_PACKET=0b0010) = 0x22
        assert_eq!(last[1], 0x22);
        // Empty payload → size = 0
        let size = u32::from_be_bytes([last[4], last[5], last[6], last[7]]);
        assert_eq!(size, 0);
        assert_eq!(last.len(), 8);
    }

    #[test]
    fn parse_response_no_sequence() {
        // Build a synthetic FULL_SERVER_RESPONSE frame with no sequence flag
        let payload = br#"{"result":{"text":"hello"}}"#;
        let mut frame = vec![
            0x11,                    // ver=1, hsz=1
            (MSG_FULL_SERVER_RESPONSE << 4) | FLAG_NORMAL,
            0x10,                    // ser=JSON, comp=none
            0x00,
        ];
        frame.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        frame.extend_from_slice(payload);

        let msg = parse_server_message(&frame).unwrap();
        match msg {
            DoubaoServerMessage::Result { sequence, json } => {
                assert!(sequence.is_none());
                assert_eq!(json["result"]["text"], "hello");
            }
            other => panic!("expected Result, got {other:?}"),
        }
    }

    #[test]
    fn parse_response_with_sequence() {
        let payload = br#"{"result":{"text":"world"}}"#;
        let mut frame = vec![
            0x11,
            (MSG_FULL_SERVER_RESPONSE << 4) | FLAG_WITH_SEQUENCE,
            0x10,
            0x00,
        ];
        frame.extend_from_slice(&42i32.to_be_bytes());
        frame.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        frame.extend_from_slice(payload);

        let msg = parse_server_message(&frame).unwrap();
        match msg {
            DoubaoServerMessage::Result { sequence, json } => {
                assert_eq!(sequence, Some(42));
                assert_eq!(json["result"]["text"], "world");
            }
            other => panic!("expected Result, got {other:?}"),
        }
    }

    #[test]
    fn parse_error_message() {
        let err_text = b"task already finished";
        let mut frame = vec![
            0x11,
            (MSG_ERROR << 4) | FLAG_NORMAL,
            0x10,
            0x00,
        ];
        frame.extend_from_slice(&45000u32.to_be_bytes());
        frame.extend_from_slice(&(err_text.len() as u32).to_be_bytes());
        frame.extend_from_slice(err_text);

        let msg = parse_server_message(&frame).unwrap();
        match msg {
            DoubaoServerMessage::Error { code, message } => {
                assert_eq!(code, 45000);
                assert_eq!(message, "task already finished");
            }
            other => panic!("expected Error, got {other:?}"),
        }
    }

    #[test]
    fn parse_rejects_short_frame() {
        assert!(parse_server_message(&[0x11, 0x90]).is_err());
    }

    #[test]
    fn parse_rejects_unsupported_version() {
        let frame = vec![0x21, 0x90, 0x10, 0x00, 0, 0, 0, 0];
        let err = parse_server_message(&frame).unwrap_err();
        assert!(err.contains("protocol version"), "got: {err}");
    }
}
