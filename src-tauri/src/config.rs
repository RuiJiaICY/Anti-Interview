//! TOML config loader / saver.
//!
//! Production path (`dirs::config_dir()`):
//!   - macOS:   `~/Library/Application Support/anti_interview/config.toml`
//!   - Windows: `%APPDATA%\anti_interview\config.toml`
//!   - Linux:   `~/.config/anti_interview/config.toml`
//!
//! Dev override (debug builds only): if `<repo_root>/_local/config.toml`
//! exists, it takes precedence over the OS path. The `_local/` directory is
//! gitignored and meant to hold dev secrets that travel with the source tree
//! (e.g. for syncing between dev/test machines), so a single config works on
//! every platform without per-OS path juggling.
//!
//! Missing file → defaults. First save creates the file + parent directory.

use serde::{Deserialize, Serialize};
use specta::Type;
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq, Type)]
pub struct AppConfig {
    #[serde(default)]
    pub app: AppSection,
    #[serde(default)]
    pub overlay: OverlaySection,
    #[serde(default)]
    pub llm: LlmSection,
    #[serde(default)]
    pub asr: AsrSection,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Type)]
pub struct AppSection {
    pub language: String,
    pub programming_language: String,
    pub max_history_rounds: usize,
}

impl Default for AppSection {
    fn default() -> Self {
        Self {
            language: "Auto".into(),
            programming_language: "Python".into(),
            max_history_rounds: 5,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Type)]
pub struct OverlaySection {
    pub opacity: f64,
    pub position: String,
    #[serde(default)]
    pub last_x: Option<i32>,
    #[serde(default)]
    pub last_y: Option<i32>,
}

impl Default for OverlaySection {
    fn default() -> Self {
        Self {
            opacity: 0.95,
            position: "top-right".into(),
            last_x: None,
            last_y: None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Type)]
pub struct LlmSection {
    pub provider: String,
    pub api_key: String,
    pub model: String,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub api_version: String,
    #[serde(default)]
    pub extra_headers: Vec<(String, String)>,
}

impl Default for LlmSection {
    fn default() -> Self {
        Self {
            provider: "openai".into(),
            api_key: String::new(),
            model: "gpt-5".into(),
            base_url: String::new(),
            api_version: String::new(),
            extra_headers: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Type)]
pub struct AsrSection {
    pub provider: String,
    /// New console: `X-Api-Key` header (APP ID from new Volcano console).
    /// If set, uses single-header auth; `access_key`/`app_key` are ignored.
    #[serde(default)]
    pub api_key: String,
    /// Old console: `X-Api-Access-Key` header (Access Token).
    #[serde(default, alias = "access_token")]
    pub access_key: String,
    /// Old console: `X-Api-App-Key` header (was `app_id` pre-port).
    #[serde(default, alias = "app_id")]
    pub app_key: String,
    /// Volcano Doubao `X-Api-Resource-Id` header. Empty → falls back to the
    /// canonical `volc.bigasr.sauc.duration` (SAUC duration model).
    #[serde(default)]
    pub resource_id: String,
    pub language: String,
    /// WebSocket URL. Empty → falls back to the canonical Doubao bigmodel
    /// async endpoint at `connect()` time.
    #[serde(default)]
    pub ws_url: String,
}

impl Default for AsrSection {
    fn default() -> Self {
        Self {
            provider: "volcano_ark".into(),
            api_key: String::new(),
            access_key: String::new(),
            app_key: String::new(),
            resource_id: String::new(),
            language: "zh-CN".into(),
            ws_url: String::new(),
        }
    }
}

pub fn config_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("anti_interview")
}

pub fn config_path() -> PathBuf {
    #[cfg(debug_assertions)]
    {
        let dev = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("_local")
            .join("config.toml");
        if dev.exists() {
            return dev;
        }
    }
    config_dir().join("config.toml")
}

pub fn load_config() -> AppConfig {
    std::fs::read_to_string(config_path())
        .ok()
        .and_then(|s| toml::from_str::<AppConfig>(&s).ok())
        .unwrap_or_default()
}

pub fn save_config(cfg: &AppConfig) -> Result<(), String> {
    let dir = config_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("create config dir: {}", e))?;
    let s = toml::to_string_pretty(cfg).map_err(|e| format!("serialize toml: {}", e))?;
    std::fs::write(config_path(), s).map_err(|e| format!("write config: {}", e))?;
    Ok(())
}

/// Returns `Err` when the user has not yet configured an LLM API key.
/// The static-str error code mirrors what the frontend toast handler
/// expects (see `useIpcEvents.ts` `mapErrorMessage`).
pub fn require_llm_key(cfg: &AppConfig) -> Result<(), &'static str> {
    if cfg.llm.api_key.trim().is_empty() {
        Err("no_api_key")
    } else {
        Ok(())
    }
}

/// Returns `Err` when the user has not yet configured Volcano Doubao
/// credentials. Either `api_key` (new console) OR both `access_key` +
/// `app_key` (old console) must be set.
pub fn require_asr_token(cfg: &AppConfig) -> Result<(), &'static str> {
    let has_new = !cfg.asr.api_key.trim().is_empty();
    let has_old =
        !cfg.asr.access_key.trim().is_empty() && !cfg.asr.app_key.trim().is_empty();
    if has_new || has_old {
        Ok(())
    } else {
        Err("no_asr_key")
    }
}

/// Voice/ASR language helper, with Auto → zh-CN fallback (matching source).
pub fn load_voice_language() -> String {
    let cfg = load_config();
    if !cfg.asr.language.is_empty() && cfg.asr.language != "Auto" {
        return cfg.asr.language;
    }
    if !cfg.app.language.is_empty() && cfg.app.language != "Auto" {
        return cfg.app.language;
    }
    "zh-CN".to_string()
}
