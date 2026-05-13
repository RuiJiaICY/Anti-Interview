//! Concrete LLM provider implementations. M1 ships:
//!  - `openai` — covers OpenAI, Azure OpenAI, OpenAI-compatible custom (LM
//!    Studio / Ollama / etc.)
//!  - `anthropic` — Claude (T3.4)
//!  - `openrouter` — wraps OpenAI wire format with pinned base URL + Referer (T3.5)

pub mod anthropic;
pub mod azure_responses;
pub mod openai;
pub mod openrouter;
