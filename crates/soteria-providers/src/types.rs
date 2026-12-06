//! Provider contracts, explicit configuration resolution, and normalized stream events.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProviderKind {
    OpenAiCompatible,
    Anthropic,
    Gemini,
    Ollama,
    DeterministicOnly,
}

impl ProviderKind {
    pub fn display_name(self) -> &'static str {
        match self {
            Self::OpenAiCompatible => "openai-compatible",
            Self::Anthropic => "anthropic",
            Self::Gemini => "gemini",
            Self::Ollama => "ollama",
            Self::DeterministicOnly => "deterministic",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolvedProviderConfig {
    pub kind: ProviderKind,
    pub model: String,
    pub base_url: Option<String>,
    pub api_key: Option<String>,
}

impl ResolvedProviderConfig {
    /// Resolves provider configuration strictly from explicit environment/config.
    /// Never injects hidden gateways or performs silent cross-provider fallback.
    pub fn from_env() -> Option<Self> {
        let vars: Vec<(String, String)> = std::env::vars().collect();
        Self::from_pairs(&vars)
    }

    pub fn from_pairs<'a>(vars: impl IntoIterator<Item = &'a (String, String)>) -> Option<Self> {
        use std::collections::HashMap;
        let map: HashMap<&str, &str> = vars
            .into_iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        let non_empty = |k: &str| -> Option<String> {
            map.get(k)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        };
        let truthy = |k: &str| -> bool {
            non_empty(k)
                .map(|v| {
                    let l = v.to_ascii_lowercase();
                    l != "0" && l != "false" && l != "no"
                })
                .unwrap_or(false)
        };

        if truthy("CLAUDE_CODE_USE_OPENAI")
            || non_empty("OPENAI_BASE_URL").is_some()
            || non_empty("OPENAI_API_KEY").is_some()
        {
            let model = non_empty("OPENAI_MODEL").unwrap_or_else(|| "gpt-4o".into());
            let base_url = non_empty("OPENAI_BASE_URL")
                .or_else(|| non_empty("OPENAI_API_BASE"))
                .unwrap_or_else(|| "https://api.openai.com/v1".into());
            let api_key = non_empty("OPENAI_API_KEY");
            let is_local = base_url.contains("127.0.0.1") || base_url.contains("localhost");
            if api_key.is_some() || is_local {
                return Some(Self {
                    kind: ProviderKind::OpenAiCompatible,
                    model,
                    base_url: Some(base_url),
                    api_key,
                });
            }
        }

        if let Some(key) = non_empty("ANTHROPIC_API_KEY") {
            return Some(Self {
                kind: ProviderKind::Anthropic,
                model: non_empty("ANTHROPIC_MODEL").unwrap_or_else(|| "claude-sonnet-4-6".into()),
                base_url: non_empty("ANTHROPIC_BASE_URL")
                    .or_else(|| Some("https://api.anthropic.com".into())),
                api_key: Some(key),
            });
        }

        if (truthy("CLAUDE_CODE_USE_GEMINI") || non_empty("GEMINI_API_KEY").is_some())
            && let Some(key) = non_empty("GEMINI_API_KEY").or_else(|| non_empty("GOOGLE_API_KEY"))
        {
            return Some(Self {
                kind: ProviderKind::Gemini,
                model: non_empty("GEMINI_MODEL").unwrap_or_else(|| "gemini-2.5-pro".into()),
                base_url: non_empty("GEMINI_BASE_URL"),
                api_key: Some(key),
            });
        }

        if truthy("CLAUDE_CODE_USE_OLLAMA") || non_empty("OLLAMA_HOST").is_some() {
            return Some(Self {
                kind: ProviderKind::Ollama,
                model: non_empty("OLLAMA_MODEL").unwrap_or_else(|| "qwen2.5-coder:7b".into()),
                base_url: Some(
                    non_empty("OLLAMA_HOST").unwrap_or_else(|| "http://127.0.0.1:11434/v1".into()),
                ),
                api_key: None,
            });
        }

        None
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolCallItem {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "role", rename_all = "snake_case")]
pub enum ProviderMessage {
    System {
        content: String,
    },
    User {
        content: String,
    },
    Assistant {
        content: Option<String>,
        tool_calls: Vec<ToolCallItem>,
    },
    Tool {
        tool_call_id: String,
        name: String,
        content: String,
        is_error: bool,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderToolSpec {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

#[derive(Debug, Clone)]
pub struct ProviderChatRequest {
    pub model: String,
    pub messages: Vec<ProviderMessage>,
    pub tools: Vec<ProviderToolSpec>,
    pub max_tokens: Option<u32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct TokenUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_input_tokens: u64,
    pub cache_creation_input_tokens: u64,
}

#[derive(Debug, Clone)]
pub enum StreamChunk {
    ThinkingDelta(String),
    TextDelta(String),
    ToolCall(ToolCallItem),
    Usage(TokenUsage),
    Done { finish_reason: String },
}

#[derive(Debug, Error)]
pub enum ProviderError {
    #[error(
        "No model provider configured. Run /provider or use deterministic commands without a model."
    )]
    Unconfigured,
    #[error("Rate limit exceeded (HTTP {status}): {message}")]
    RateLimit { status: u16, message: String },
    #[error("Authentication failed (HTTP {status}): {message}")]
    Authentication { status: u16, message: String },
    #[error("Provider HTTP {status} error: {message}")]
    Http { status: u16, message: String },
    #[error("Network/transport error: {0}")]
    Transport(String),
    #[error("Protocol parse error: {0}")]
    Protocol(String),
    #[error("Request cancelled")]
    Cancelled,
}

#[async_trait]
pub trait ProviderAdapter: Send + Sync {
    fn kind(&self) -> ProviderKind;
    fn model(&self) -> &str;

    async fn stream_chat(
        &self,
        req: ProviderChatRequest,
        tx: mpsc::Sender<StreamChunk>,
        cancel: CancellationToken,
    ) -> Result<(), ProviderError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_env_never_invents_a_provider() {
        let empty: Vec<(String, String)> = Vec::new();
        assert_eq!(ResolvedProviderConfig::from_pairs(&empty), None);
    }

    #[test]
    fn explicit_local_openai_endpoint_resolves_without_silent_fallback() {
        let vars = vec![
            ("CLAUDE_CODE_USE_OPENAI".into(), "1".into()),
            ("OPENAI_BASE_URL".into(), "http://127.0.0.1:4010/v1".into()),
            ("OPENAI_MODEL".into(), "gpt-4o".into()),
        ];
        let cfg = ResolvedProviderConfig::from_pairs(&vars).expect("resolved");
        assert_eq!(cfg.kind, ProviderKind::OpenAiCompatible);
        assert_eq!(cfg.model, "gpt-4o");
    }
}
