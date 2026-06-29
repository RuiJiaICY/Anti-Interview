//! Phase 3 / T3.6 — LLM client dispatch + prompt builders.

#![cfg(feature = "shared")]

use anti_interview_lib::config::LlmSection;
use anti_interview_lib::llm::client;
use anti_interview_lib::state::AudioRound;

#[test]
fn build_provider_openai() {
    let mut cfg = LlmSection::default();
    cfg.provider = "openai".into();
    cfg.api_key = "sk-test".into();
    cfg.model = "gpt-5".into();
    let p = client::build_provider(&cfg, reqwest::Client::new());
    assert!(p.is_ok());
}

#[test]
fn build_provider_azure_with_default_api_version() {
    let mut cfg = LlmSection::default();
    cfg.provider = "azure_openai".into();
    cfg.api_key = "az".into();
    cfg.model = "deploy".into();
    cfg.base_url = "https://contoso.openai.azure.com".into();
    let p = client::build_provider(&cfg, reqwest::Client::new());
    assert!(p.is_ok());
}

#[test]
fn build_provider_anthropic() {
    let mut cfg = LlmSection::default();
    cfg.provider = "anthropic".into();
    cfg.api_key = "claude".into();
    cfg.model = "claude-opus-4-7".into();
    let p = client::build_provider(&cfg, reqwest::Client::new());
    assert!(p.is_ok());
}

#[test]
fn build_provider_openrouter() {
    let mut cfg = LlmSection::default();
    cfg.provider = "openrouter".into();
    cfg.api_key = "or".into();
    cfg.model = "anthropic/claude-opus-4-7".into();
    let p = client::build_provider(&cfg, reqwest::Client::new());
    assert!(p.is_ok());
}

#[test]
fn build_provider_custom() {
    let mut cfg = LlmSection::default();
    cfg.provider = "custom".into();
    cfg.api_key = "k".into();
    cfg.model = "any".into();
    cfg.base_url = "http://localhost:1234/v1".into();
    let p = client::build_provider(&cfg, reqwest::Client::new());
    assert!(p.is_ok());
}

#[test]
fn build_provider_unknown_errors() {
    let mut cfg = LlmSection::default();
    cfg.provider = "no-such-provider".into();
    let res = client::build_provider(&cfg, reqwest::Client::new());
    let err = match res {
        Err(e) => e,
        Ok(_) => panic!("expected Err"),
    };
    assert!(err.contains("no-such-provider"));
}

use anti_interview_lib::llm::client::PromptLanguage;

#[test]
fn screenshot_prompt_chinese_includes_file_backed_guidance() {
    let p = client::build_prompt_for_screenshot("AAAA", "", "Python", PromptLanguage::Chinese);
    // InstantAnswer ships the screenshot prompt as a USER message (no system).
    assert_eq!(p.messages.len(), 1);
    let user = p.messages[0].content.as_str().unwrap_or("");
    assert!(user.contains("你是一个专业的笔试问题解答助手"));
    assert!(user.contains("## 问题分析"));
    assert!(user.contains("## 解决方案"));
    assert!(user.contains("## 关键要点"));
    assert!(user.contains("如果题目存在多种解法，请给出至少两种可行方案"));
    assert!(user.contains("先给出暴力递归，再给出带缓存的记忆化搜索，最后才给出严格按状态位置展开的动态规划解法"));
    assert!(user.contains("用户擅长的主语言是Python"));
    assert!(user.contains("请用中文回复"));
    assert!(!user.contains("${language}"), "language placeholder must be substituted");
    assert_eq!(p.image_b64.as_deref(), Some("AAAA"));
}

#[test]
fn screenshot_prompt_english_includes_file_backed_guidance() {
    let p = client::build_prompt_for_screenshot("AAAA", "", "Rust", PromptLanguage::English);
    let user = p.messages[0].content.as_str().unwrap_or("");
    assert!(user.contains("professional technical interview assistant"));
    assert!(user.contains("## Problem Analysis"));
    assert!(user.contains("## Solution"));
    assert!(user.contains("## Key Points"));
    assert!(user.contains("If the problem admits multiple valid approaches, provide at least two viable solution approaches"));
    assert!(user.contains("start with brute-force recursion, then memoized search with caching, and only then the strict position/state-based dynamic programming solution"));
    assert!(user.contains("the user's preferred language is Rust"));
    assert!(user.contains("Please respond in English"));
    assert!(!user.contains("${language}"));
}

#[test]
fn screenshot_prompt_includes_hints_when_present() {
    let p = client::build_prompt_for_screenshot("AAAA", "use BFS", "Python", PromptLanguage::Chinese);
    let user = p.messages[0].content.as_str().unwrap_or("");
    assert!(user.contains("use BFS"));
}

#[test]
fn audio_system_prompt_chinese_includes_three_section_template() {
    // Diverges from InstantAnswer's terse voice prompt: we keep the same
    // intent ("程序员面试题目解答助手") but append the 3-section format directive
    // so gpt-5.3-codex (our default model — a heavy reasoning/code model) emits
    // structured output matching the screenshot path. InstantAnswer ships with
    // doubao-seed-1.6-flash whose natural output is conversational; we don't.
    let p = client::build_prompt_for_audio("hello", None, &[], "", "Python", 5, PromptLanguage::Chinese);
    let system = p.messages[0].content.as_str().unwrap_or("");
    // Intent (ported verbatim from InstantAnswer)
    assert!(system.contains("你是一个专业的程序员面试题目解答助手"));
    assert!(system.contains("帮助用户回答面试遇到的问题，顺利的通过面试"));
    // Format directive (added to standardize gpt-5.3-codex output)
    assert!(system.contains("## 问题分析"));
    assert!(system.contains("## 解决方案"));
    assert!(system.contains("## 关键要点"));
    assert!(system.contains("请用中文回复"));
}

#[test]
fn audio_system_prompt_english_includes_three_section_template() {
    let p = client::build_prompt_for_audio("hello", None, &[], "", "Python", 5, PromptLanguage::English);
    let system = p.messages[0].content.as_str().unwrap_or("");
    assert!(system.contains("professional programmer interview question solving assistant"));
    assert!(system.contains("smoothly pass the interview"));
    assert!(system.contains("## Problem Analysis"));
    assert!(system.contains("## Solution"));
    assert!(system.contains("## Key Points"));
    assert!(system.contains("Please respond in English"));
}

#[test]
fn audio_prompt_sliding_window() {
    let history: Vec<AudioRound> = (0..10)
        .map(|i| AudioRound {
            round_number: i,
            segments: vec![],
            transcript: format!("turn {}", i),
            response: Some(format!("answer {}", i)),
        })
        .collect();
    let p = client::build_prompt_for_audio("now", None, &history, "", "Python", 3, PromptLanguage::Chinese);
    // 1 system + 3 user/assistant pairs (6) + 1 current user = 8
    assert_eq!(p.messages.len(), 1 + 3 * 2 + 1);
    let recent_user = p.messages[1].content.as_str().unwrap_or("");
    assert_eq!(recent_user, "turn 7"); // history[10-3..]
    let current = p.messages.last().unwrap().content.as_str().unwrap_or("");
    assert!(current.contains("now"));
}

#[test]
fn audio_prompt_with_screenshot_sets_image_b64() {
    let p = client::build_prompt_for_audio("hi", Some("BBBB"), &[], "", "Rust", 5, PromptLanguage::Chinese);
    assert_eq!(p.image_b64.as_deref(), Some("BBBB"));
}

#[test]
fn audio_prompt_no_history_when_window_zero() {
    let history = vec![AudioRound {
        round_number: 0,
        segments: vec![],
        transcript: "x".into(),
        response: Some("y".into()),
    }];
    let p = client::build_prompt_for_audio("now", None, &history, "", "Python", 0, PromptLanguage::Chinese);
    // 1 system + 1 current user, no history
    assert_eq!(p.messages.len(), 2);
}

#[test]
fn prompt_language_from_app_language_maps_correctly() {
    assert_eq!(PromptLanguage::from_app_language("Auto"), PromptLanguage::Chinese);
    assert_eq!(PromptLanguage::from_app_language(""), PromptLanguage::Chinese);
    assert_eq!(PromptLanguage::from_app_language("zh-CN"), PromptLanguage::Chinese);
    assert_eq!(PromptLanguage::from_app_language("zh"), PromptLanguage::Chinese);
    assert_eq!(PromptLanguage::from_app_language("en-US"), PromptLanguage::English);
    assert_eq!(PromptLanguage::from_app_language("en"), PromptLanguage::English);
    assert_eq!(PromptLanguage::from_app_language("EN"), PromptLanguage::English);
    // Unknown locales fall back to Chinese (matches InstantAnswer's
    // defaultChineseConfig fallback in CustomPromptsHelper.ts).
    assert_eq!(PromptLanguage::from_app_language("fr"), PromptLanguage::Chinese);
}
