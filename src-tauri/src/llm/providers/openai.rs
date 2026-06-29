//! OpenAI / Azure OpenAI / OpenAI-compatible custom provider.
//!
//! One impl serves three SPEC providers because Azure OpenAI exposes the
//! same Chat Completions wire format. Differences:
//!
//! | Variant   | URL                                                                                  | Auth header        |
//! |-----------|--------------------------------------------------------------------------------------|--------------------|
//! | OpenAI    | `{base_url}/chat/completions`                                                        | `Authorization: Bearer {key}` |
//! | Azure     | `{base_url}/openai/deployments/{model}/chat/completions?api-version={api_version}`   | `api-key: {key}`   |
//! | Custom    | `{base_url}/chat/completions`                                                        | configurable via `extra_headers` |

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use async_stream::try_stream;
use async_trait::async_trait;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};

use crate::llm::{ChunkStream, LlmProvider, LlmStreamChunk, Message, SolvePayload};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    OpenAi,
    Azure,
    Custom,
}

#[derive(Clone)]
pub struct OpenAiProvider {
    pub variant: Variant,
    pub base_url: String,
    pub api_key: String,
    pub model: String,
    pub api_version: String,
    pub extra_headers: Vec<(String, String)>,
    pub http: reqwest::Client,
}

impl OpenAiProvider {
    pub fn new_openai(base_url: String, api_key: String, model: String, http: reqwest::Client) -> Self {
        Self {
            variant: Variant::OpenAi,
            base_url,
            api_key,
            model,
            api_version: String::new(),
            extra_headers: Vec::new(),
            http,
        }
    }

    pub fn new_azure(
        base_url: String,
        api_key: String,
        deployment: String,
        api_version: String,
        http: reqwest::Client,
    ) -> Self {
        Self {
            variant: Variant::Azure,
            base_url,
            api_key,
            model: deployment,
            api_version,
            extra_headers: Vec::new(),
            http,
        }
    }

    pub fn new_custom(
        base_url: String,
        api_key: String,
        model: String,
        extra_headers: Vec<(String, String)>,
        http: reqwest::Client,
    ) -> Self {
        Self {
            variant: Variant::Custom,
            base_url,
            api_key,
            model,
            api_version: String::new(),
            extra_headers,
            http,
        }
    }

    fn build_url(&self) -> String {
        let base = self.base_url.trim_end_matches('/');
        match self.variant {
            Variant::Azure => format!(
                "{}/openai/deployments/{}/chat/completions?api-version={}",
                base, self.model, self.api_version
            ),
            Variant::OpenAi | Variant::Custom => format!("{}/chat/completions", base),
        }
    }

    fn build_request(&self, payload: &SolvePayload) -> Result<reqwest::RequestBuilder, String> {
        let url = self.build_url();
        let mut req = self.http.post(&url);

        match self.variant {
            Variant::Azure => {
                req = req.header("api-key", &self.api_key);
            }
            Variant::OpenAi | Variant::Custom => {
                if !self.api_key.is_empty() {
                    req = req.header(
                        reqwest::header::AUTHORIZATION,
                        format!("Bearer {}", self.api_key),
                    );
                }
            }
        }

        for (k, v) in &self.extra_headers {
            req = req.header(k.as_str(), v.as_str());
        }

        let messages_with_image = inline_image(&payload.messages, payload.image_b64.as_deref());

        let body = if uses_max_completion_tokens(&self.model) {
            serde_json::json!({
                "model": self.model,
                "messages": messages_with_image,
                "max_completion_tokens": payload.max_tokens,
                "temperature": payload.temperature,
                "stream": true,
            })
        } else {
            serde_json::json!({
                "model": self.model,
                "messages": messages_with_image,
                "max_tokens": payload.max_tokens,
                "temperature": payload.temperature,
                "stream": true,
            })
        };
        req = req.json(&body);

        Ok(req)
    }
}

/// Inline a base64 JPEG into the last user message as multi-modal content.
fn inline_image(messages: &[Message], image_b64: Option<&str>) -> Vec<serde_json::Value> {
    let mut out: Vec<serde_json::Value> = messages
        .iter()
        .map(|m| serde_json::json!({"role": m.role, "content": m.content}))
        .collect();

    if let Some(b64) = image_b64 {
        if let Some(last_user_idx) = out.iter().rposition(|m| m["role"] == "user") {
            let existing_text = out[last_user_idx]["content"].as_str().unwrap_or("");
            out[last_user_idx] = serde_json::json!({
                "role": "user",
                "content": [
                    {"type": "text", "text": existing_text},
                    {"type": "image_url", "image_url": {"url": format!("data:image/jpeg;base64,{}", b64)}},
                ],
            });
        }
    }

    out
}

// ── SSE chunk parsing ───────────────────────────────────────────────────────

#[derive(Deserialize, Debug)]
struct ChatChunk {
    #[serde(default)]
    choices: Vec<ChoiceDelta>,
}

#[derive(Deserialize, Debug)]
struct ChoiceDelta {
    #[serde(default)]
    delta: Delta,
}

#[derive(Deserialize, Debug, Default)]
struct Delta {
    #[serde(default)]
    content: Option<String>,
}

#[derive(Serialize, Debug)]
#[allow(dead_code)]
struct PingChunk {} // some servers send empty data: events as keepalives

fn parse_sse_event(data_line: &str) -> Option<LlmStreamChunk> {
    let payload = data_line.trim();
    if payload.is_empty() {
        return None;
    }
    if payload == "[DONE]" {
        return Some(LlmStreamChunk::Done);
    }
    let chunk: ChatChunk = serde_json::from_str(payload).ok()?;
    let token = chunk
        .choices
        .into_iter()
        .next()?
        .delta
        .content
        .filter(|s| !s.is_empty())?;
    Some(LlmStreamChunk::Token(token))
}

#[async_trait]
impl LlmProvider for OpenAiProvider {
    async fn start_stream(
        &self,
        payload: SolvePayload,
        cancel: Arc<AtomicBool>,
    ) -> Result<ChunkStream, String> {
        let req = self.build_request(&payload)?;
        let resp = req
            .send()
            .await
            .map_err(|e| format!("network: {}", e))?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(format!("provider returned {}: {}", status.as_u16(), truncate(&body, 256)));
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

                // SSE events are separated by blank lines.
                while let Some(idx) = buf.find("\n\n") {
                    let event: String = buf.drain(..idx + 2).collect();
                    for line in event.lines() {
                        if let Some(rest) = line.strip_prefix("data: ").or_else(|| line.strip_prefix("data:")) {
                            match parse_sse_event(rest) {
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

/// GPT-5.x and o-series models use `max_completion_tokens` instead of `max_tokens`.
fn uses_max_completion_tokens(model: &str) -> bool {
    let m = model.to_lowercase();
    m.contains("gpt-5") || m.starts_with("o1") || m.starts_with("o3") || m.starts_with("o4")
}
