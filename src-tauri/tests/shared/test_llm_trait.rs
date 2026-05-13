//! Phase 3 / T3.2 — LLM trait + types smoke.

#![cfg(feature = "shared")]

use anti_interview_lib::llm::{LlmStreamChunk, Message, SolvePayload};

#[test]
fn message_helpers() {
    let m = Message::system("you are helpful");
    assert_eq!(m.role, "system");
    let m = Message::user("hi");
    assert_eq!(m.role, "user");
    let m = Message::assistant("hello");
    assert_eq!(m.role, "assistant");
}

#[test]
fn solve_payload_defaults() {
    let p = SolvePayload::default();
    assert_eq!(p.code_language, "Python");
    assert_eq!(p.max_tokens, 4096);
    assert!((p.temperature - 0.2).abs() < f64::EPSILON);
    assert!(p.image_b64.is_none());
    assert!(p.messages.is_empty());
}

#[test]
fn solve_payload_serde_roundtrip() {
    let mut p = SolvePayload::default();
    p.messages.push(Message::system("hi"));
    p.messages.push(Message::user("solve this"));
    p.image_b64 = Some("aGVsbG8=".into());
    let s = serde_json::to_string(&p).unwrap();
    let back: SolvePayload = serde_json::from_str(&s).unwrap();
    assert_eq!(back, p);
}

#[test]
fn stream_chunk_equality() {
    assert_eq!(LlmStreamChunk::Token("a".into()), LlmStreamChunk::Token("a".into()));
    assert_ne!(LlmStreamChunk::Token("a".into()), LlmStreamChunk::Done);
}
