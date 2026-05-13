//! OpenRouter — wraps the OpenAI provider with a pinned base URL and the
//! HTTP-Referer header that OpenRouter's anti-abuse layer requires.

use crate::llm::providers::openai::OpenAiProvider;

/// Default base URL used unless the user overrides it in config.
pub const DEFAULT_BASE_URL: &str = "https://openrouter.ai/api/v1";
/// Recommended `HTTP-Referer` value for non-browser clients.
pub const DEFAULT_REFERER: &str = "https://github.com/AntiInterview";

pub fn new(
    api_key: String,
    model: String,
    base_url: Option<String>,
    http_referer: Option<String>,
    http: reqwest::Client,
) -> OpenAiProvider {
    let base = base_url.unwrap_or_else(|| DEFAULT_BASE_URL.into());
    let referer = http_referer.unwrap_or_else(|| DEFAULT_REFERER.into());
    OpenAiProvider::new_custom(
        base,
        api_key,
        model,
        vec![
            ("HTTP-Referer".into(), referer),
            ("X-Title".into(), "AntiInterview".into()),
        ],
        http,
    )
}
