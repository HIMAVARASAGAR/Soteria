//! Provider contracts, explicit configuration resolution, factory, model discovery, and normalized stream events.

use crate::anthropic::AnthropicAdapter;
use crate::error_classify::{ClassifiedFailure, FailureCategory};
use crate::gemini::GeminiAdapter;
use crate::openai::OpenAiCompatibleAdapter;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;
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
    GitHubModels,
    Mistral,
    DeterministicOnly,
}

impl ProviderKind {
    pub fn display_name(self) -> &'static str {
        match self {
            Self::OpenAiCompatible => "openai-compatible",
            Self::Anthropic => "anthropic",
            Self::Gemini => "gemini",
            Self::Ollama => "ollama",
            Self::GitHubModels => "github-models",
            Self::Mistral => "mistral",
            Self::DeterministicOnly => "deterministic",
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct ResolvedProviderConfig {
    pub kind: ProviderKind,
    pub model: String,
    pub base_url: Option<String>,
    pub api_key: Option<String>,
}

impl std::fmt::Debug for ResolvedProviderConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResolvedProviderConfig")
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

impl ResolvedProviderConfig {
    /// Resolves provider configuration strictly from explicit environment/config.
    /// Never injects hidden gateways (`opengateway.gitlawb.com`) or performs silent cross-provider fallback.
    pub fn from_env() -> Option<Self> {
        let vars: Vec<_> = [
            "CLAUDE_CODE_USE_GITHUB",
            "GITHUB_TOKEN",
            "GH_TOKEN",
            "GITHUB_MODEL",
            "GITHUB_MODELS_BASE_URL",
            "CLAUDE_CODE_USE_MISTRAL",
            "MISTRAL_API_KEY",
            "MISTRAL_MODEL",
            "MISTRAL_BASE_URL",
            "CLAUDE_CODE_USE_OPENAI",
            "OPENAI_BASE_URL",
            "OPENAI_API_BASE",
            "OPENAI_MODEL",
            "OPENAI_API_KEY",
            "ANTHROPIC_API_KEY",
            "ANTHROPIC_BASE_URL",
            "ANTHROPIC_MODEL",
            "CLAUDE_CODE_USE_GEMINI",
            "GEMINI_API_KEY",
            "GOOGLE_API_KEY",
            "GEMINI_MODEL",
            "GEMINI_BASE_URL",
            "CLAUDE_CODE_USE_OLLAMA",
            "OLLAMA_HOST",
            "OLLAMA_MODEL",
        ]
        .into_iter()
        .filter_map(|key| {
            std::env::var(key)
                .ok()
                .map(|value| (key.to_string(), value))
        })
        .collect();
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

        if truthy("CLAUDE_CODE_USE_GITHUB")
            && let Some(key) = non_empty("GITHUB_TOKEN").or_else(|| non_empty("GH_TOKEN"))
        {
            return Some(Self {
                kind: ProviderKind::GitHubModels,
                model: non_empty("GITHUB_MODEL")
                    .or_else(|| non_empty("OPENAI_MODEL"))
                    .unwrap_or_else(|| "gpt-4o".into()),
                base_url: Some(
                    non_empty("GITHUB_MODELS_BASE_URL")
                        .unwrap_or_else(|| "https://models.inference.ai.azure.com".into()),
                ),
                api_key: Some(key),
            });
        }

        if truthy("CLAUDE_CODE_USE_MISTRAL")
            && let Some(key) = non_empty("MISTRAL_API_KEY")
        {
            return Some(Self {
                kind: ProviderKind::Mistral,
                model: non_empty("MISTRAL_MODEL").unwrap_or_else(|| "mistral-large-latest".into()),
                base_url: Some(
                    non_empty("MISTRAL_BASE_URL")
                        .unwrap_or_else(|| "https://api.mistral.ai/v1".into()),
                ),
                api_key: Some(key),
            });
        }

        if truthy("CLAUDE_CODE_USE_OPENAI")
            || non_empty("OPENAI_BASE_URL").is_some()
            || non_empty("OPENAI_API_KEY").is_some()
        {
            let model = non_empty("OPENAI_MODEL").unwrap_or_else(|| "gpt-4o".into());
            let base_url = non_empty("OPENAI_BASE_URL")
                .or_else(|| non_empty("OPENAI_API_BASE"))
                .unwrap_or_else(|| "https://api.openai.com/v1".into());
            let api_key = non_empty("OPENAI_API_KEY");
            let is_local = url::Url::parse(&base_url).is_ok_and(|url| {
                matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
            });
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

/// Builds the authoritative `ProviderAdapter` matching the resolved configuration without silent cross-provider fallback.
pub fn build_provider_adapter(
    cfg: &ResolvedProviderConfig,
) -> Result<Arc<dyn ProviderAdapter>, ProviderError> {
    match cfg.kind {
        ProviderKind::Anthropic => Ok(Arc::new(AnthropicAdapter::from_config(cfg)?)),
        ProviderKind::Gemini => {
            if let Some(ref b) = cfg.base_url
                && b.contains("/openai")
            {
                return Ok(Arc::new(OpenAiCompatibleAdapter::from_config(cfg)?));
            }
            Ok(Arc::new(GeminiAdapter::from_config(cfg)?))
        }
        ProviderKind::OpenAiCompatible
        | ProviderKind::Ollama
        | ProviderKind::GitHubModels
        | ProviderKind::Mistral => Ok(Arc::new(OpenAiCompatibleAdapter::from_config(cfg)?)),
        ProviderKind::DeterministicOnly => Err(ProviderError::Unconfigured),
    }
}

pub use crate::discovery::discover_models;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolCallItem {
    pub id: String,
    pub name: String,
    pub arguments: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thought_signature: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderImageInput {
    pub media_type: String,
    pub base64_data: String,
    #[serde(default)]
    pub detail: Option<String>,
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
    UserMultimodal {
        content: String,
        images: Vec<ProviderImageInput>,
        #[serde(default)]
        put_text_last: bool,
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
    pub reasoning: crate::Reasoning,
    pub reasoning_override: Option<crate::ReasoningWireOverride>,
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
    ToolInputDelta {
        index: usize,
        id: Option<String>,
        name: Option<String>,
        delta: String,
    },
    ToolCall(ToolCallItem),
    Usage(TokenUsage),
    Done {
        finish_reason: String,
    },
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
    #[error("Context overflow (HTTP {status}): {message}")]
    ContextOverflow { status: u16, message: String },
    #[error("Provider HTTP {status} error: {message}")]
    Http { status: u16, message: String },
    #[error("Network/transport error: {0}")]
    Transport(String),
    #[error("Protocol parse error: {0}")]
    Protocol(String),
    #[error("{summary}")]
    Classified {
        summary: String,
        detail: Box<ClassifiedFailure>,
    },
    #[error("Request cancelled")]
    Cancelled,
}

impl ProviderError {
    pub fn from_classified(cls: ClassifiedFailure) -> Self {
        let with_hint = match cls.hint {
            Some(ref h) if !h.is_empty() => format!("{} ({h})", cls.message),
            _ => cls.message.clone(),
        };
        let summary = match cls.category {
            FailureCategory::RateLimited | FailureCategory::TokenRateLimit => {
                format!(
                    "Rate limit exceeded (HTTP {}): {with_hint}",
                    cls.status.unwrap_or(429)
                )
            }
            FailureCategory::AuthInvalid => {
                format!(
                    "Authentication failed (HTTP {}): {with_hint}",
                    cls.status.unwrap_or(401)
                )
            }
            FailureCategory::ContextOverflow | FailureCategory::RequestTooLarge => {
                format!(
                    "Context overflow (HTTP {}): {with_hint}",
                    cls.status.unwrap_or(400)
                )
            }
            FailureCategory::ConnectionRefused
            | FailureCategory::LocalhostResolutionFailed
            | FailureCategory::RequestTimeout
            | FailureCategory::NetworkError => {
                format!("Network/transport error: {with_hint}")
            }
            _ => match cls.status {
                Some(status) => format!("Provider HTTP {status} error: {with_hint}"),
                None => format!("{}: {with_hint}", cls.category.label()),
            },
        };
        Self::Classified {
            summary,
            detail: Box::new(cls),
        }
    }

    pub fn classified_detail(&self) -> Option<&ClassifiedFailure> {
        match self {
            Self::Classified { detail, .. } => Some(detail.as_ref()),
            _ => None,
        }
    }
}

#[async_trait]
pub trait ProviderAdapter: Send + Sync {
    fn kind(&self) -> ProviderKind;
    fn model(&self) -> &str;
    fn endpoint(&self) -> Option<&str> {
        None
    }

    async fn list_models(&self) -> Result<Vec<String>, ProviderError> {
        Err(ProviderError::Protocol(
            "Model discovery is unavailable for this provider".into(),
        ))
    }

    async fn list_model_catalog(&self) -> Result<Vec<crate::DiscoveredModel>, ProviderError> {
        let ids = self.list_models().await?;
        Ok(ids
            .into_iter()
            .map(|id| crate::DiscoveredModel {
                reasoning_support: crate::ReasoningCapability::support_status(
                    self.kind(),
                    self.endpoint(),
                    &id,
                ),
                id,
                provider: self.kind(),
                category: crate::ModelCategory::Unknown,
                capabilities: crate::ModelCapabilities::default(),
                context_window: None,
                metadata_source: "list_models",
            })
            .collect())
    }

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
        assert!(!cfg.base_url.as_deref().unwrap().contains("gitlawb"));
    }

    #[test]
    fn anthropic_gemini_and_github_resolve_isolated() {
        let ant = ResolvedProviderConfig::from_pairs(&[(
            "ANTHROPIC_API_KEY".into(),
            "sk-ant-test".into(),
        )])
        .unwrap();
        assert_eq!(ant.kind, ProviderKind::Anthropic);

        let gem =
            ResolvedProviderConfig::from_pairs(&[("GEMINI_API_KEY".into(), "AIzaTest".into())])
                .unwrap();
        assert_eq!(gem.kind, ProviderKind::Gemini);

        let gh = ResolvedProviderConfig::from_pairs(&[
            ("CLAUDE_CODE_USE_GITHUB".into(), "1".into()),
            ("GITHUB_TOKEN".into(), "ghp_test".into()),
        ])
        .unwrap();
        assert_eq!(gh.kind, ProviderKind::GitHubModels);
    }
}
