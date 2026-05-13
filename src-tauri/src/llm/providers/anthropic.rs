//! Anthropic Claude provider — `/v1/messages` endpoint with SSE.
//!
//! Wire format differs from OpenAI:
//!  - URL: `{base}/v1/messages` (default base `https://api.anthropic.com`)
//!  - Auth: `x-api-key: {key}` + `anthropic-version: 2023-06-01`
//!  - Body: `{model, max_tokens, messages, system, stream}` — system prompt
//!    is a top-level field, NOT a message in the array.
//!  - SSE events have `event: <type>` lines; we filter on
//!    `content_block_delta` and extract `delta.text` for token chunks.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use async_stream::try_stream;
use async_trait::async_trait;
use futures_util::StreamExt;
use serde::Deserialize;

use crate::llm::{ChunkStream, LlmProvider, LlmStreamChunk, Message, SolvePayload};

#[derive(Clone)]
pub struct AnthropicProvider {
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    pub anthropic_version: String,
    pub http: reqwest::Client,
}

impl AnthropicProvider {
    pub fn new(base_url: String, api_key: String, model: String, http: reqwest::Client) -> Self {
        Self {
            base_url,
            api_key,
            model,
            anthropic_version: "2023-06-01".into(),
            http,
        }
    }

    fn build_url(&self) -> String {
        format!("{}/v1/messages", self.base_url.trim_end_matches('/'))
    }

    fn build_body(&self, payload: &SolvePayload) -> serde_json::Value {
        // Pull system messages out; everything else goes into messages array.
        let mut system_text = String::new();
        let mut user_msgs: Vec<&Message> = Vec::new();
        for m in &payload.messages {
            if m.role == "system" {
                if let Some(t) = m.content.as_str() {
                    if !system_text.is_empty() {
                        system_text.push_str("\n\n");
                    }
                    system_text.push_str(t);
                }
            } else {
                user_msgs.push(m);
            }
        }

        // Build messages array; inline image into the LAST user message as
        // multi-modal content (Claude vision format).
        let last_user_idx = user_msgs.iter().rposition(|m| m.role == "user");
        let messages: Vec<serde_json::Value> = user_msgs
            .iter()
            .enumerate()
            .map(|(i, m)| {
                if Some(i) == last_user_idx && payload.image_b64.is_some() {
                    let txt = m.content.as_str().unwrap_or("");
                    let b64 = payload.image_b64.as_deref().unwrap_or("");
                    serde_json::json!({
                        "role": m.role,
                        "content": [
                            {"type": "image", "source": {"type": "base64", "media_type": "image/jpeg", "data": b64}},
                            {"type": "text", "text": txt},
                        ],
                    })
                } else {
                    serde_json::json!({"role": m.role, "content": m.content})
                }
            })
            .collect();

        let mut body = serde_json::json!({
            "model": self.model,
            "max_tokens": payload.max_tokens,
            "temperature": payload.temperature,
            "messages": messages,
            "stream": true,
        });
        if !system_text.is_empty() {
            body["system"] = serde_json::Value::String(system_text);
        }
        body
    }
}

// ── SSE parsing ─────────────────────────────────────────────────────────────

#[derive(Deserialize, Debug)]
#[serde(tag = "type")]
enum AnthropicEvent {
    #[serde(rename = "content_block_delta")]
    ContentBlockDelta { delta: AnthropicDelta },
    #[serde(rename = "message_stop")]
    MessageStop,
    // Other event types (message_start, content_block_start, ping, etc.) are
    // ignored.
    #[serde(other)]
    Other,
}

#[derive(Deserialize, Debug)]
#[serde(tag = "type")]
enum AnthropicDelta {
    #[serde(rename = "text_delta")]
    TextDelta { text: String },
    #[serde(other)]
    Other,
}

fn parse_event(data_line: &str) -> Option<LlmStreamChunk> {
    let payload = data_line.trim();
    if payload.is_empty() {
        return None;
    }
    let event: AnthropicEvent = serde_json::from_str(payload).ok()?;
    match event {
        AnthropicEvent::ContentBlockDelta {
            delta: AnthropicDelta::TextDelta { text },
        } if !text.is_empty() => Some(LlmStreamChunk::Token(text)),
        AnthropicEvent::MessageStop => Some(LlmStreamChunk::Done),
        _ => None,
    }
}

#[async_trait]
impl LlmProvider for AnthropicProvider {
    async fn start_stream(
        &self,
        payload: SolvePayload,
        cancel: Arc<AtomicBool>,
    ) -> Result<ChunkStream, String> {
        let body = self.build_body(&payload);
        let req = self
            .http
            .post(self.build_url())
            .header("x-api-key", &self.api_key)
            .header("anthropic-version", &self.anthropic_version)
            .header("content-type", "application/json")
            .json(&body);

        let resp = req.send().await.map_err(|e| format!("network: {}", e))?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(format!(
                "provider returned {}: {}",
                status.as_u16(),
                truncate(&body, 256)
            ));
        }

        let mut byte_stream = resp.bytes_stream();
        let stream = try_stream! {
            let mut buf = String::new();
            while let Some(chunk) = byte_stream.next().await {
                if cancel.load(Ordering::SeqCst) {
                    yield LlmStreamChunk::Done;
                    return;
                }
                let bytes = chunk.map_err(|e| format!("read: {}", e))?;
                buf.push_str(&String::from_utf8_lossy(&bytes));
                while let Some(idx) = buf.find("\n\n") {
                    let event: String = buf.drain(..idx + 2).collect();
                    for line in event.lines() {
                        if let Some(rest) = line.strip_prefix("data: ").or_else(|| line.strip_prefix("data:")) {
                            match parse_event(rest) {
                                Some(LlmStreamChunk::Done) => {
                                    yield LlmStreamChunk::Done;
                                    return;
                                }
                                Some(c) => yield c,
                                None => {}
                            }
                        }
                    }
                }
            }
            yield LlmStreamChunk::Done;
        };

        Ok(Box::pin(stream))
    }
}

fn truncate(s: &str, max: usize) -> String {
    if s.len() <= max {
        s.into()
    } else {
        format!("{}…", &s[..max])
    }
}
