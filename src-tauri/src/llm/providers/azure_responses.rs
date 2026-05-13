//! Azure OpenAI `/openai/responses` endpoint — used by gpt-5.x deployments
//! (e.g. `gpt-5.3-codex`) that don't expose `/chat/completions`.
//!
//! Wire format differs from chat-completions:
//!   - URL: `{endpoint}/openai/responses?api-version={version}`
//!   - Auth: `api-key: {key}`
//!   - Body: `{model, stream, max_output_tokens, input: [{role,content}]}`
//!     where content is a list of `{type: input_text|input_image, ...}` parts.
//!   - SSE: `response.output_text.delta` carries token text in `delta` field.
//!     Many other event types (`response.created`, `response.output_item.*`,
//!     `response.completed`, `response.error`) are observed and ignored.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use async_stream::try_stream;
use async_trait::async_trait;
use futures_util::StreamExt;
use serde::Deserialize;

use crate::llm::{ChunkStream, LlmProvider, LlmStreamChunk, Message, SolvePayload};

#[derive(Clone)]
pub struct AzureResponsesProvider {
    pub endpoint: String,
    pub api_key: String,
    pub deployment: String,
    pub api_version: String,
    pub http: reqwest::Client,
}

impl AzureResponsesProvider {
    pub fn new(
        endpoint: String,
        api_key: String,
        deployment: String,
        api_version: String,
        http: reqwest::Client,
    ) -> Self {
        Self {
            endpoint,
            api_key,
            deployment,
            api_version,
            http,
        }
    }

    fn build_url(&self) -> String {
        let base = self.endpoint.trim_end_matches('/');
        format!(
            "{}/openai/responses?api-version={}",
            base, self.api_version
        )
    }

    fn build_body(&self, payload: &SolvePayload) -> serde_json::Value {
        // Pull system prompts into the input as a separate user-content part
        // (Azure /responses only supports role="user" in input list shape we use).
        let mut system_text = String::new();
        let mut user_segments: Vec<&Message> = Vec::new();
        for m in &payload.messages {
            if m.role == "system" {
                if let Some(t) = m.content.as_str() {
                    if !system_text.is_empty() {
                        system_text.push_str("\n\n");
                    }
                    system_text.push_str(t);
                }
            } else if m.role == "user" {
                user_segments.push(m);
            }
        }

        // Combine all user text + the prepended system context.
        let mut joined_text = String::new();
        if !system_text.is_empty() {
            joined_text.push_str(&system_text);
            joined_text.push_str("\n\n");
        }
        for (i, m) in user_segments.iter().enumerate() {
            if let Some(t) = m.content.as_str() {
                if i > 0 {
                    joined_text.push_str("\n\n");
                }
                joined_text.push_str(t);
            }
        }

        let mut content = vec![serde_json::json!({"type": "input_text", "text": joined_text})];
        if let Some(b64) = &payload.image_b64 {
            content.push(serde_json::json!({
                "type": "input_image",
                "image_url": format!("data:image/jpeg;base64,{}", b64)
            }));
        }

        serde_json::json!({
            "model": self.deployment,
            "stream": true,
            "max_output_tokens": payload.max_tokens,
            "input": [{
                "role": "user",
                "content": content,
            }],
        })
    }
}

#[derive(Deserialize, Debug)]
#[serde(tag = "type")]
enum AzureEvent {
    #[serde(rename = "response.output_text.delta")]
    OutputTextDelta { delta: String },
    #[serde(rename = "response.completed")]
    Completed,
    #[serde(rename = "response.error")]
    Error { error: serde_json::Value },
    #[serde(other)]
    Other,
}

fn parse_event(data_line: &str) -> Option<Result<LlmStreamChunk, String>> {
    let payload = data_line.trim();
    if payload.is_empty() || payload == "[DONE]" {
        return None;
    }
    let evt: AzureEvent = serde_json::from_str(payload).ok()?;
    match evt {
        AzureEvent::OutputTextDelta { delta } if !delta.is_empty() => {
            Some(Ok(LlmStreamChunk::Token(delta)))
        }
        AzureEvent::Completed => Some(Ok(LlmStreamChunk::Done)),
        AzureEvent::Error { error } => Some(Err(format!("azure error: {}", error))),
        _ => None,
    }
}

#[async_trait]
impl LlmProvider for AzureResponsesProvider {
    async fn start_stream(
        &self,
        payload: SolvePayload,
        cancel: Arc<AtomicBool>,
    ) -> Result<ChunkStream, String> {
        let body = self.build_body(&payload);
        let req = self
            .http
            .post(self.build_url())
            .header("api-key", &self.api_key)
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
                                Some(Ok(LlmStreamChunk::Done)) => {
                                    yield LlmStreamChunk::Done;
                                    return;
                                }
                                Some(Ok(c)) => yield c,
                                Some(Err(e)) => {
                                    Err(e)?;
                                }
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
