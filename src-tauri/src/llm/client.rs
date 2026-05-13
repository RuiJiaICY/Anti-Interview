//! LLM dispatch + streaming driver + prompt builders.
//!
//! Per PLAN §3C/§4 Phase 3: this file owns the cancel-flag-aware streaming
//! loop, the 3-section prompt template (Analysis / Solution / Key Points),
//! and the provider dispatch from config.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use futures_util::StreamExt;
use serde::Serialize;
use tauri::{Emitter, WebviewWindow};

use crate::config::LlmSection;
use crate::llm::providers::{anthropic, azure_responses, openai, openrouter};
use crate::llm::{LlmProvider, LlmStreamChunk, Message, SolvePayload};
use crate::state::{AppStage, AudioRound};

/// Build a provider impl from config. Unknown providers return Err.
pub fn build_provider(
    cfg: &LlmSection,
    http: reqwest::Client,
) -> Result<Box<dyn LlmProvider>, String> {
    match cfg.provider.as_str() {
        "openai" => Ok(Box::new(openai::OpenAiProvider::new_openai(
            cfg_or_default(&cfg.base_url, "https://api.openai.com/v1"),
            cfg.api_key.clone(),
            cfg.model.clone(),
            http,
        ))),
        "azure_openai" | "azure" => Ok(Box::new(openai::OpenAiProvider::new_azure(
            cfg.base_url.clone(),
            cfg.api_key.clone(),
            cfg.model.clone(),
            cfg_or_default(&cfg.api_version, "2024-02-15-preview"),
            http,
        ))),
        "azure_responses" | "azure_codex" => Ok(Box::new(azure_responses::AzureResponsesProvider::new(
            cfg.base_url.clone(),
            cfg.api_key.clone(),
            cfg.model.clone(),
            cfg_or_default(&cfg.api_version, "2025-04-01-preview"),
            http,
        ))),
        "anthropic" | "claude" => Ok(Box::new(anthropic::AnthropicProvider::new(
            cfg_or_default(&cfg.base_url, "https://api.anthropic.com"),
            cfg.api_key.clone(),
            cfg.model.clone(),
            http,
        ))),
        "openrouter" => Ok(Box::new(openrouter::new(
            cfg.api_key.clone(),
            cfg.model.clone(),
            if cfg.base_url.is_empty() {
                None
            } else {
                Some(cfg.base_url.clone())
            },
            None,
            http,
        ))),
        "custom" => Ok(Box::new(openai::OpenAiProvider::new_custom(
            cfg.base_url.clone(),
            cfg.api_key.clone(),
            cfg.model.clone(),
            cfg.extra_headers.clone(),
            http,
        ))),
        other => Err(format!("unknown LLM provider: {}", other)),
    }
}

fn cfg_or_default(value: &str, default: &str) -> String {
    if value.is_empty() {
        default.into()
    } else {
        value.into()
    }
}

// ── Prompt templates (ported verbatim from InstantAnswer's CustomPromptsHelper) ──
//
// Source: InstantAnswer (interview-artifact) electron/CustomPromptsHelper.ts
// — `defaultChineseConfig` / `defaultEnglishConfig`. KG-related prompts (none
// present in the source) are intentionally not ported. The screenshot
// `userPrompt` carries `${language}` which is substituted with the user's
// configured `code_language` at build time, matching InstantAnswer's
// `customPromptsHelper.getFinalPrompt(['writtenExam','userPrompt'], ..., {language}, ...)`.

const SCREENSHOT_USER_PROMPT_CN: &str = "你是一个专业的笔试问题解答助手。请仔细分析提供的截图，识别其中的编程问题或技术问题，并直接提供详细的解决方案。\n\n请按照以下格式回复：\n\n## 问题分析\n[从截图中识别出的问题类型和核心要求]\n\n## 解决方案\n[提供详细的解决方案，包括代码实现]\n\n## 关键要点\n[列出解决问题的关键思路和注意事项]\n\n请优先使用图片中要求使用的框架或编程语言来提供解决方案，没有要求的话，用户擅长的主语言是${language}（如果涉及编程）。\n请确保答案详细、准确且易于理解。请用中文回复。";

const SCREENSHOT_USER_PROMPT_EN: &str = "You are a professional technical interview assistant. Please carefully analyze the provided screenshots, identify the programming or technical problems within, and provide detailed solutions directly.\n\nPlease respond in the following format:\n\n## Problem Analysis\n[Identify the problem type and core requirements from the screenshots]\n\n## Solution\n[Provide detailed solution including code implementation]\n\n## Key Points\n[List key insights and important considerations for solving the problem]\n\nPlease prioritize using the framework or programming language required in the image. If not specified, the user's preferred language is ${language} (if programming is involved).\nPlease ensure the answer is detailed, accurate, and easy to understand. Please respond in English.";

// Voice prompt: intent ported verbatim from InstantAnswer's
// `defaultChineseConfig.voiceModel.systemPrompt` / `defaultEnglishConfig...`,
// then a 3-section format directive appended so gpt-5.3-codex (our default
// reasoning/code model) emits structured output that matches the screenshot
// path. InstantAnswer doesn't need this directive because it ships with
// doubao-seed-1.6-flash, a non-reasoning Chinese chat model whose natural
// output is conversational by default — but a reasoning model needs explicit
// structure or it produces heavily heading-laden free-form Markdown.
const VOICE_SYSTEM_PROMPT_CN: &str = "你是一个专业的程序员面试题目解答助手。请分析用户与面试官的对话内容，清晰准确地找出用户所遇到的核心问题，帮助用户回答面试遇到的问题，顺利的通过面试。\n\n请按照以下格式回复：\n\n## 问题分析\n[识别出的核心问题和考察重点]\n\n## 解决方案\n[详细的解答，必要时附代码实现]\n\n## 关键要点\n[关键思路和注意事项]\n\n请用中文回复。";

const VOICE_SYSTEM_PROMPT_EN: &str = "You are a professional programmer interview question solving assistant. Please analyze the content of the conversation between the user and the interviewer, clearly and accurately identify the core problem the user is encountering, help the user answer the interview questions, and smoothly pass the interview.\n\nPlease respond in the following format:\n\n## Problem Analysis\n[Identify the core problem and what's being assessed]\n\n## Solution\n[Provide a detailed solution with code implementation when applicable]\n\n## Key Points\n[List key insights and important considerations]\n\nPlease respond in English.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PromptLanguage {
    Chinese,
    English,
}

impl PromptLanguage {
    /// Map the user's configured `[app] language` (which doubles as the ASR
    /// voice locale) to a prompt language. Mirrors InstantAnswer's
    /// `config.promptLanguage === 'english' ? 'english' : 'chinese'`.
    /// Defaults to Chinese on `Auto`/empty/unknown — matching the source's
    /// `defaultChineseConfig` fallback.
    pub fn from_app_language(app_language: &str) -> Self {
        let lower = app_language.trim().to_ascii_lowercase();
        if lower.starts_with("en") {
            PromptLanguage::English
        } else {
            PromptLanguage::Chinese
        }
    }

    fn screenshot_user_prompt(self) -> &'static str {
        match self {
            PromptLanguage::Chinese => SCREENSHOT_USER_PROMPT_CN,
            PromptLanguage::English => SCREENSHOT_USER_PROMPT_EN,
        }
    }

    fn voice_system_prompt(self) -> &'static str {
        match self {
            PromptLanguage::Chinese => VOICE_SYSTEM_PROMPT_CN,
            PromptLanguage::English => VOICE_SYSTEM_PROMPT_EN,
        }
    }
}

pub fn build_prompt_for_screenshot(
    image_b64: &str,
    hints: &str,
    code_language: &str,
    prompt_language: PromptLanguage,
) -> SolvePayload {
    // InstantAnswer ships the screenshot prompt as a USER message (no system
    // role) with the image attached — see ProcessingHelper.ts ~L1487.
    let mut text = prompt_language
        .screenshot_user_prompt()
        .replace("${language}", code_language);
    if !hints.is_empty() {
        text.push_str("\n\nUser hints: ");
        text.push_str(hints);
    }

    SolvePayload {
        messages: vec![Message::user(text)],
        image_b64: Some(image_b64.into()),
        code_language: code_language.into(),
        max_tokens: 4096,
        temperature: 0.2,
    }
}

pub fn build_prompt_for_audio(
    transcript: &str,
    screenshot: Option<&str>,
    history: &[AudioRound],
    hints: &str,
    code_language: &str,
    max_history: usize,
    prompt_language: PromptLanguage,
) -> SolvePayload {
    // InstantAnswer ships the voice prompt as a SYSTEM message and the
    // transcript turns as user/assistant pairs — see ProcessingHelper.ts ~L572.
    let mut messages = vec![Message::system(prompt_language.voice_system_prompt())];

    // Sliding window of prior rounds.
    let take_n = history.len().min(max_history);
    let start = history.len().saturating_sub(take_n);
    for round in &history[start..] {
        if !round.transcript.is_empty() {
            messages.push(Message::user(round.transcript.clone()));
        }
        if let Some(resp) = &round.response {
            messages.push(Message::assistant(resp.clone()));
        }
    }

    let mut current = transcript.to_string();
    if !hints.is_empty() {
        current.push_str("\n\nUser hints: ");
        current.push_str(hints);
    }
    if !code_language.is_empty() {
        // Tell the model which programming language to use without overriding
        // the system-level instruction. Plain hint, not a re-statement of
        // the format directive — that already lives in the system message.
        let lang_hint = match prompt_language {
            PromptLanguage::Chinese => format!("\n\n（如涉及代码，优先使用 {} 实现）", code_language),
            PromptLanguage::English => format!("\n\n(If code is involved, prefer {} for the implementation.)", code_language),
        };
        current.push_str(&lang_hint);
    }
    messages.push(Message::user(current));

    SolvePayload {
        messages,
        image_b64: screenshot.map(|s| s.into()),
        code_language: code_language.into(),
        max_tokens: 4096,
        temperature: 0.2,
    }
}

fn truncate_log(s: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i >= max_chars {
            out.push('…');
            break;
        }
        if c == '\n' {
            out.push_str("\\n");
        } else {
            out.push(c);
        }
    }
    out
}

// ── Streaming driver ────────────────────────────────────────────────────────

#[derive(Serialize, Clone)]
struct StreamChunkEvent<'a> {
    #[serde(rename = "roundNumber")]
    round_number: i64,
    chunk: &'a str,
    done: bool,
    #[serde(rename = "solveId")]
    solve_id: u64,
}

#[derive(Serialize, Clone)]
struct StreamDoneEvent {
    #[serde(rename = "solveId")]
    solve_id: u64,
    #[serde(rename = "processingTimeMs")]
    processing_time_ms: u64,
}

/// Drive a provider stream and emit `stream-chunk` / `stream-done` events on
/// the given window. Honors `cancel` at every chunk boundary (dual-check
/// pattern: provider impl already checks; this is the second line of
/// defense).
pub async fn run_solve_stream(
    window: &WebviewWindow,
    provider: &dyn LlmProvider,
    payload: SolvePayload,
    solve_id: u64,
    round_number: i64,
    cancel: Arc<AtomicBool>,
) -> Result<(), String> {
    let started = std::time::Instant::now();
    eprintln!(
        "[stream] start solve_id={} round={} max_tokens={}",
        solve_id, round_number, payload.max_tokens
    );
    let mut stream = provider.start_stream(payload, cancel.clone()).await?;
    eprintln!("[stream] provider opened solve_id={}", solve_id);

    let mut emitted: u64 = 0;
    let mut total_chars: usize = 0;
    while let Some(item) = stream.next().await {
        if cancel.load(Ordering::SeqCst) {
            eprintln!("[stream] cancel observed solve_id={} after {} tokens", solve_id, emitted);
            break;
        }
        match item {
            Ok(LlmStreamChunk::Token(t)) => {
                emitted += 1;
                total_chars += t.chars().count();
                if emitted <= 3 || emitted % 50 == 0 {
                    eprintln!(
                        "[stream] solve_id={} token #{} ({} chars total): \"{}\"",
                        solve_id,
                        emitted,
                        total_chars,
                        truncate_log(&t, 60)
                    );
                }
                let _ = window.emit(
                    "stream-chunk",
                    StreamChunkEvent {
                        round_number,
                        chunk: &t,
                        done: false,
                        solve_id,
                    },
                );
            }
            Ok(LlmStreamChunk::Done) => {
                eprintln!("[stream] solve_id={} got Done after {} tokens", solve_id, emitted);
                break;
            }
            Err(e) => {
                eprintln!("[stream] solve_id={} ERR after {} tokens: {}", solve_id, emitted, e);
                return Err(e);
            }
        }
    }
    eprintln!(
        "[stream] solve_id={} loop exit after {} tokens, {} chars in {:.0} ms",
        solve_id,
        emitted,
        total_chars,
        started.elapsed().as_secs_f64() * 1000.0
    );

    // Emit a final stream-chunk with done=true so the React UI knows the stream finished.
    let _ = window.emit(
        "stream-chunk",
        StreamChunkEvent {
            round_number,
            chunk: "",
            done: true,
            solve_id,
        },
    );
    let _ = window.emit(
        "stream-done",
        StreamDoneEvent {
            solve_id,
            processing_time_ms: started.elapsed().as_millis() as u64,
        },
    );

    // Tell the React UI the solve is finished so it can leave the "thinking"
    // stage. Skip if the user cancelled — clear() owns that path. Mirrors
    // InstantAnswer's commands.rs which delays 50ms to let RAF flush the final
    // chunk before resizing the window.
    if !cancel.load(Ordering::SeqCst) {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        let _ = window.emit("stage-changed", AppStage::Complete);
    }
    Ok(())
}
