//! Provider-authenticated, read-only catalog requests with metadata-backed categorization.
use crate::{
    ProviderError, ProviderKind, ReasoningCapability, ReasoningSupportStatus,
    ResolvedProviderConfig,
};
use reqwest::{Client, RequestBuilder};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelCategory {
    Chat,
    Embedding,
    Rerank,
    Image,
    Video,
    Audio,
    Safety,
    Unknown,
}

impl ModelCategory {
    pub fn label(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::Embedding => "embed",
            Self::Rerank => "rerank",
            Self::Image => "image",
            Self::Video => "video",
            Self::Audio => "audio",
            Self::Safety => "safety",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ModelCapabilities {
    pub chat: Option<bool>,
    pub reasoning: Option<bool>,
    pub vision: Option<bool>,
    pub tools: Option<bool>,
}

impl ModelCapabilities {
    pub fn badges(self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.reasoning == Some(true) {
            out.push("reason");
        }
        if self.vision == Some(true) {
            out.push("vision");
        }
        if self.tools == Some(true) {
            out.push("tools");
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveredModel {
    pub id: String,
    pub provider: ProviderKind,
    pub category: ModelCategory,
    #[serde(default)]
    pub capabilities: ModelCapabilities,
    pub context_window: Option<u64>,
    pub reasoning_support: ReasoningSupportStatus,
    pub metadata_source: &'static str,
}

pub fn normalize_provider_base_url(kind: ProviderKind, raw: &str) -> String {
    let mut base = raw.trim().trim_end_matches('/');
    let strip_ci = |s: &str, suffix: &str| -> Option<usize> {
        if s.len() >= suffix.len() && s[s.len() - suffix.len()..].eq_ignore_ascii_case(suffix) {
            Some(s.len() - suffix.len())
        } else {
            None
        }
    };
    let suffixes: &[&str] = match kind {
        ProviderKind::Ollama => &["/v1/models", "/v1/chat/completions", "/v1"],
        ProviderKind::Anthropic => &["/v1/messages", "/v1/models", "/v1"],
        ProviderKind::Gemini => &[
            "/v1beta/openai/chat/completions",
            "/v1beta/openai/models",
            "/v1beta/openai",
            "/v1beta/models",
            "/v1beta",
            "/v1",
        ],
        ProviderKind::OpenAiCompatible | ProviderKind::Mistral | ProviderKind::GitHubModels => {
            &["/chat/completions", "/models"]
        }
        ProviderKind::DeterministicOnly => &[],
    };
    for suffix in suffixes {
        if let Some(len) = strip_ci(base, suffix) {
            base = base[..len].trim_end_matches('/');
            break;
        }
    }
    base.to_string()
}

fn request(
    client: &Client,
    cfg: &ResolvedProviderConfig,
    cursor: Option<&str>,
) -> Result<RequestBuilder, ProviderError> {
    use ProviderKind::*;
    let (default, suffix) = match cfg.kind {
        Anthropic => ("https://api.anthropic.com", "/v1/models"),
        Gemini => (
            "https://generativelanguage.googleapis.com",
            "/v1beta/models",
        ),
        Ollama => ("http://localhost:11434", "/api/tags"),
        Mistral => ("https://api.mistral.ai/v1", "/models"),
        GitHubModels => ("https://models.inference.ai.azure.com", "/models"),
        OpenAiCompatible => ("https://api.openai.com/v1", "/models"),
        DeterministicOnly => return Err(ProviderError::Unconfigured),
    };
    let raw_base = cfg.base_url.as_deref().unwrap_or(default);
    let base = normalize_provider_base_url(cfg.kind, raw_base);
    let mut url = url::Url::parse(&format!("{base}{suffix}"))
        .map_err(|_| ProviderError::Protocol("Invalid model discovery endpoint".into()))?;
    if cfg.kind == Gemini {
        url.query_pairs_mut().append_pair("pageSize", "1000");
    } else if cfg.kind == Anthropic {
        url.query_pairs_mut().append_pair("limit", "100");
    }
    if let Some(token) = cursor {
        url.query_pairs_mut().append_pair(
            if cfg.kind == Anthropic {
                "after_id"
            } else {
                "pageToken"
            },
            token,
        );
    }
    let mut req = client.get(url);
    if cfg.kind == Anthropic {
        req = req.header("anthropic-version", "2023-06-01");
    }
    if let Some(key) = &cfg.api_key {
        req = match cfg.kind {
            Anthropic => req.header("x-api-key", key),
            Gemini => req.header("x-goog-api-key", key),
            _ => req.bearer_auth(key),
        };
    }
    Ok(req)
}

fn category_from_metadata(kind: ProviderKind, row: &Value) -> (ModelCategory, &'static str) {
    if kind == ProviderKind::Gemini {
        if let Some(methods) = row
            .get("supportedGenerationMethods")
            .and_then(|v| v.as_array())
        {
            let strs: Vec<&str> = methods.iter().filter_map(|m| m.as_str()).collect();
            if strs.contains(&"generateContent") {
                return (ModelCategory::Chat, "supportedGenerationMethods");
            }
            if strs
                .iter()
                .any(|m| m.contains("embedContent") || m.contains("Embed"))
            {
                return (ModelCategory::Embedding, "supportedGenerationMethods");
            }
            if strs.iter().any(|m| m.contains("Video")) {
                return (ModelCategory::Video, "supportedGenerationMethods");
            }
            if strs.iter().any(|m| m.contains("Image") || *m == "predict") {
                return (ModelCategory::Image, "supportedGenerationMethods");
            }
        }
        return (ModelCategory::Unknown, "none");
    }

    if kind == ProviderKind::Anthropic {
        if row.get("type").and_then(|v| v.as_str()) == Some("model") {
            return (ModelCategory::Chat, "anthropic-models-api");
        }
        return (ModelCategory::Unknown, "none");
    }

    // OpenAI-compatible / OpenRouter / Mistral / NVIDIA NIM / Ollama explicit metadata fields only.
    if let Some(modality) = row
        .pointer("/architecture/modality")
        .or_else(|| row.get("modality"))
        .and_then(|v| v.as_str())
    {
        let m = modality.to_ascii_lowercase();
        if m.contains("->text") || m.contains("text->") {
            return (ModelCategory::Chat, "architecture.modality");
        }
        if m.contains("image") {
            return (ModelCategory::Image, "architecture.modality");
        }
    }

    for field in ["type", "model_type", "task", "pipeline_tag"] {
        if let Some(val) = row.get(field).and_then(|v| v.as_str()) {
            let lower = val.to_ascii_lowercase();
            if lower.contains("embed") {
                return (ModelCategory::Embedding, field);
            }
            if lower.contains("rerank") {
                return (ModelCategory::Rerank, field);
            }
            if lower.contains("image") || lower.contains("diffusion") {
                return (ModelCategory::Image, field);
            }
            if lower.contains("video") {
                return (ModelCategory::Video, field);
            }
            if lower.contains("audio") || lower.contains("speech") || lower.contains("asr") {
                return (ModelCategory::Audio, field);
            }
            if lower.contains("guard") || lower.contains("safety") || lower.contains("moderation") {
                return (ModelCategory::Safety, field);
            }
            if lower.contains("chat") || lower.contains("completion") || lower == "llm" {
                return (ModelCategory::Chat, field);
            }
        }
    }

    if let Some(caps) = row.get("capabilities").and_then(|v| v.as_object()) {
        if caps.get("completion_chat").and_then(|v| v.as_bool()) == Some(true)
            || caps.get("chat").and_then(|v| v.as_bool()) == Some(true)
        {
            return (ModelCategory::Chat, "capabilities");
        }
        if caps.get("embeddings").and_then(|v| v.as_bool()) == Some(true) {
            return (ModelCategory::Embedding, "capabilities");
        }
        if caps.get("rerank").and_then(|v| v.as_bool()) == Some(true) {
            return (ModelCategory::Rerank, "capabilities");
        }
    }

    if let Some(caps) = row.get("capabilities").and_then(|v| v.as_array()) {
        let items: Vec<&str> = caps.iter().filter_map(|v| v.as_str()).collect();
        if items
            .iter()
            .any(|s| matches!(*s, "completion" | "chat" | "tools" | "thinking"))
        {
            return (ModelCategory::Chat, "capabilities");
        }
        if items.iter().any(|s| s.contains("embed")) {
            return (ModelCategory::Embedding, "capabilities");
        }
    }

    if kind == ProviderKind::Ollama && row.get("details").is_some() {
        return (ModelCategory::Chat, "ollama-tags");
    }

    (ModelCategory::Unknown, "none")
}

/// Derives model capabilities strictly from authoritative API metadata fields
/// (never inferred from bare model IDs).
fn capabilities_from_metadata(
    kind: ProviderKind,
    row: &Value,
    category: ModelCategory,
) -> ModelCapabilities {
    let mut out = ModelCapabilities::default();
    if matches!(category, ModelCategory::Chat) {
        out.chat = Some(true);
    }

    if let Some(modality) = row
        .pointer("/architecture/modality")
        .or_else(|| row.get("modality"))
        .and_then(|v| v.as_str())
    {
        let m = modality.to_ascii_lowercase();
        let input_part = m.split("->").next().unwrap_or(&m);
        if input_part.contains("image") || input_part.contains("vision") {
            out.vision = Some(true);
        } else if input_part.contains("text") {
            out.vision = Some(false);
        }
    }

    if let Some(inputs) = row
        .pointer("/architecture/input_modalities")
        .or_else(|| row.get("input_modalities"))
        .and_then(|v| v.as_array())
    {
        let strs: Vec<String> = inputs
            .iter()
            .filter_map(|v| v.as_str().map(|s| s.to_ascii_lowercase()))
            .collect();
        if strs
            .iter()
            .any(|s| s == "image" || s == "vision" || s == "video")
        {
            out.vision = Some(true);
        } else if !strs.is_empty() {
            out.vision = Some(false);
        }
    }

    if let Some(params) = row.get("supported_parameters").and_then(|v| v.as_array()) {
        for p in params.iter().filter_map(|v| v.as_str()) {
            let p = p.to_ascii_lowercase();
            if matches!(
                p.as_str(),
                "reasoning" | "include_reasoning" | "reasoning_effort"
            ) {
                out.reasoning = Some(true);
            }
            if matches!(p.as_str(), "tools" | "tool_choice" | "functions") {
                out.tools = Some(true);
            }
        }
    }

    if let Some(caps) = row.get("capabilities").and_then(|v| v.as_object()) {
        if let Some(v) = caps.get("vision").and_then(|v| v.as_bool()) {
            out.vision = Some(v);
        }
        if let Some(v) = caps
            .get("reasoning")
            .or_else(|| caps.get("thinking"))
            .and_then(|v| v.as_bool())
        {
            out.reasoning = Some(v);
        }
        if let Some(v) = caps
            .get("function_calling")
            .or_else(|| caps.get("tools"))
            .or_else(|| caps.get("tool_use"))
            .and_then(|v| v.as_bool())
        {
            out.tools = Some(v);
        }
        if let Some(v) = caps
            .get("completion_chat")
            .or_else(|| caps.get("chat"))
            .and_then(|v| v.as_bool())
        {
            out.chat = Some(v);
        }
    } else if let Some(caps) = row.get("capabilities").and_then(|v| v.as_array()) {
        for s in caps.iter().filter_map(|v| v.as_str()) {
            match s.to_ascii_lowercase().as_str() {
                "completion" | "chat" => out.chat = Some(true),
                "vision" => out.vision = Some(true),
                "tools" | "tool_use" => out.tools = Some(true),
                "thinking" | "reasoning" => out.reasoning = Some(true),
                _ => {}
            }
        }
    }

    if let Some(thinking) = row.get("thinking").and_then(|v| v.as_bool()) {
        out.reasoning = Some(thinking);
    }

    if kind == ProviderKind::Anthropic && row.get("type").and_then(|v| v.as_str()) == Some("model")
    {
        out.chat = Some(true);
        out.tools = Some(true);
    }

    out
}

fn context_window_from_metadata(row: &Value) -> Option<u64> {
    row.get("context_length")
        .or_else(|| row.get("inputTokenLimit"))
        .or_else(|| row.get("max_context_length"))
        .or_else(|| row.pointer("/top_provider/context_length"))
        .and_then(|v| v.as_u64())
}

/// Endpoint-scoped metadata catalog ONLY for documented first-party providers whose
/// `/v1/models` API omits modality/capability fields (NVIDIA NIM & OpenAI).
/// Arbitrary custom endpoints NEVER hit this and stay `Unknown` when metadata is absent.
pub fn first_party_catalog_fallback(
    kind: ProviderKind,
    endpoint: Option<&str>,
    id: &str,
) -> Option<(ModelCategory, ModelCapabilities, &'static str)> {
    let ep = endpoint.map(|s| s.trim_end_matches('/'))?;
    let lower = id.to_ascii_lowercase();
    if kind == ProviderKind::OpenAiCompatible && ep.contains("integrate.api.nvidia.com") {
        let caps =
            |chat: bool, reasoning: Option<bool>, vision: Option<bool>, tools: Option<bool>| {
                ModelCapabilities {
                    chat: Some(chat),
                    reasoning,
                    vision,
                    tools,
                }
            };
        let entry = match lower.as_str() {
            "nvidia/nemotron-3.5-super-vl-120b-a12b"
            | "nvidia/nemotron-3-nano-omni-30b-a3b-reasoning" => (
                ModelCategory::Chat,
                caps(true, Some(true), Some(true), Some(true)),
            ),
            "nvidia/nemotron-3-ultra-550b-a55b"
            | "nvidia/nemotron-3-super-120b-a12b"
            | "nvidia/nemotron-3.5-lightning-30b-a3b" => (
                ModelCategory::Chat,
                caps(true, Some(true), Some(false), Some(true)),
            ),
            "nvidia/cosmos-reason2-8b" => (
                ModelCategory::Chat,
                caps(true, Some(true), Some(true), Some(false)),
            ),
            "nvidia/nemotron-3.5-bolt-e4b" | "nvidia/riva-translate-4b-instruct-v2" => (
                ModelCategory::Chat,
                caps(true, Some(false), Some(false), Some(false)),
            ),
            "google/gemma-3-12b-it" | "google/gemma-3-4b-it" => (
                ModelCategory::Chat,
                caps(true, Some(false), Some(true), Some(true)),
            ),
            "stepfun-ai/step-5-preview" => (
                ModelCategory::Chat,
                caps(true, Some(true), Some(true), Some(true)),
            ),
            "moonshotai/kimi-k3.1-pro"
            | "moonshotai/kimi-k2.5"
            | "z-ai/glm-5.3-flash"
            | "minimaxai/minimax-m3.1-flash"
            | "mistralai/mistral-large-4-1t-a52b" => (
                ModelCategory::Chat,
                caps(true, Some(true), None, Some(true)),
            ),
            "bigcode/starcoder2-15b"
            | "poolside/laguna-xs-2.1"
            | "thinkingmachines/inkling-2-small"
            | "perplexity-ai/pplx-decider-v1.3" => (
                ModelCategory::Chat,
                caps(true, Some(false), Some(false), Some(true)),
            ),
            "nvidia/nemotron-3.5-embed-1b"
            | "nvidia/nemotron-3.5-embed-8b"
            | "nvidia/embed-qa-4"
            | "nvidia/llama-3.2-nv-embedqa-1b-v1"
            | "nvidia/llama-3.2-nemoretriever-1b-vlm-embed-v1"
            | "nvidia/nv-embedqa-mistral-7b-v2"
            | "nvidia/nvclip"
            | "snowflake/arctic-embed-l" => (
                ModelCategory::Embedding,
                caps(false, Some(false), Some(false), Some(false)),
            ),
            "nvidia/nemotron-3.5-content-safety"
            | "nvidia/llama-3.1-nemotron-safety-guard-8b-v3"
            | "nvidia/llama-3.1-nemoguard-8b-topic-control"
            | "fastino/gliner2-pii" => (
                ModelCategory::Safety,
                caps(false, Some(false), Some(false), Some(false)),
            ),
            "nvidia/ai-synthetic-video-detector" => (
                ModelCategory::Video,
                caps(false, Some(false), Some(true), Some(false)),
            ),
            _ if lower.contains("embed") || lower.contains("nvclip") => (
                ModelCategory::Embedding,
                caps(false, Some(false), Some(false), Some(false)),
            ),
            _ if lower.contains("rerank") => (
                ModelCategory::Rerank,
                caps(false, Some(false), Some(false), Some(false)),
            ),
            _ if lower.contains("safety") || lower.contains("nemoguard") => (
                ModelCategory::Safety,
                caps(false, Some(false), Some(false), Some(false)),
            ),
            _ if lower.contains("parakeet")
                || lower.contains("canary")
                || lower.contains("whisper")
                || lower.contains("tts") =>
            {
                (
                    ModelCategory::Audio,
                    caps(false, Some(false), Some(false), Some(false)),
                )
            }
            _ if lower.contains("-vl") || lower.contains("_vl") || lower.contains("vision") => {
                (ModelCategory::Chat, caps(true, None, Some(true), None))
            }
            _ => return None,
        };
        return Some((entry.0, entry.1, "nvidia-nim-catalog"));
    }

    if kind == ProviderKind::OpenAiCompatible && ep == "https://api.openai.com/v1" {
        if lower.starts_with("text-embedding") {
            return Some((
                ModelCategory::Embedding,
                ModelCapabilities {
                    chat: Some(false),
                    reasoning: Some(false),
                    vision: Some(false),
                    tools: Some(false),
                },
                "openai-catalog",
            ));
        }
        if lower.starts_with("dall-e") || lower.starts_with("gpt-image") {
            return Some((
                ModelCategory::Image,
                ModelCapabilities {
                    chat: Some(false),
                    reasoning: Some(false),
                    vision: Some(false),
                    tools: Some(false),
                },
                "openai-catalog",
            ));
        }
        if lower.starts_with("whisper") || lower.starts_with("tts-") || lower.contains("-tts") {
            return Some((
                ModelCategory::Audio,
                ModelCapabilities {
                    chat: Some(false),
                    reasoning: Some(false),
                    vision: Some(false),
                    tools: Some(false),
                },
                "openai-catalog",
            ));
        }
        if lower.contains("moderation") {
            return Some((
                ModelCategory::Safety,
                ModelCapabilities {
                    chat: Some(false),
                    reasoning: Some(false),
                    vision: Some(false),
                    tools: Some(false),
                },
                "openai-catalog",
            ));
        }
        if lower.starts_with("gpt-")
            || lower.starts_with("o1")
            || lower.starts_with("o3")
            || lower.starts_with("o4")
        {
            let reason = lower.starts_with("o1")
                || lower.starts_with("o3")
                || lower.starts_with("o4")
                || lower.starts_with("gpt-5");
            return Some((
                ModelCategory::Chat,
                ModelCapabilities {
                    chat: Some(true),
                    reasoning: Some(reason),
                    vision: Some(!lower.starts_with("o3-mini")),
                    tools: Some(true),
                },
                "openai-catalog",
            ));
        }
    }
    None
}

fn models_page(
    cfg: &ResolvedProviderConfig,
    value: &Value,
) -> Result<(Vec<DiscoveredModel>, Option<String>), ProviderError> {
    let kind = cfg.kind;
    let named = matches!(kind, ProviderKind::Gemini | ProviderKind::Ollama);
    let rows = value[if named { "models" } else { "data" }]
        .as_array()
        .ok_or_else(|| ProviderError::Protocol("Missing model catalog array".into()))?;
    let models = rows
        .iter()
        .filter_map(|row| {
            let raw_id = row[if named { "name" } else { "id" }].as_str()?;
            let id = if kind == ProviderKind::Gemini {
                raw_id.strip_prefix("models/").unwrap_or(raw_id)
            } else {
                raw_id
            };
            if id.is_empty() || id.len() > 512 || id.chars().any(char::is_control) {
                return None;
            }
            let (mut category, mut metadata_source) = category_from_metadata(kind, row);
            let mut capabilities = capabilities_from_metadata(kind, row, category);
            if category == ModelCategory::Unknown
                && let Some((fb_cat, fb_caps, fb_src)) =
                    first_party_catalog_fallback(kind, cfg.base_url.as_deref(), id)
            {
                category = fb_cat;
                capabilities = fb_caps;
                metadata_source = fb_src;
            }
            let mut reasoning_support =
                ReasoningCapability::support_status(kind, cfg.base_url.as_deref(), id);
            if matches!(
                reasoning_support,
                ReasoningSupportStatus::Unknown | ReasoningSupportStatus::ProviderControlled
            ) {
                if capabilities.reasoning == Some(true)
                    && ReasoningCapability::for_model_resolved(
                        kind,
                        cfg.base_url.as_deref(),
                        id,
                        crate::ReasoningWireOverride::Auto,
                    ) != ReasoningCapability::Unavailable
                {
                    reasoning_support = ReasoningSupportStatus::Supported;
                } else if capabilities.reasoning == Some(true) {
                    reasoning_support = ReasoningSupportStatus::ProviderControlled;
                } else if capabilities.reasoning == Some(false) {
                    reasoning_support = ReasoningSupportStatus::Unsupported;
                }
            }
            Some(DiscoveredModel {
                id: id.to_owned(),
                provider: kind,
                category,
                capabilities,
                context_window: context_window_from_metadata(row),
                reasoning_support,
                metadata_source,
            })
        })
        .collect();
    let cursor = match kind {
        ProviderKind::Gemini => value["nextPageToken"].as_str(),
        ProviderKind::Anthropic if value["has_more"] == true => Some(
            value["last_id"]
                .as_str()
                .ok_or_else(|| ProviderError::Protocol("Missing model pagination cursor".into()))?,
        ),
        _ => None,
    };
    Ok((models, cursor.filter(|s| !s.is_empty()).map(str::to_owned)))
}

pub async fn discover_model_catalog(
    cfg: &ResolvedProviderConfig,
) -> Result<Vec<DiscoveredModel>, ProviderError> {
    if cfg.kind == ProviderKind::DeterministicOnly {
        return Ok(vec![]);
    }
    let _ = crate::capabilities::refresh_models_dev_cache_if_needed(
        false,
        tokio_util::sync::CancellationToken::new(),
    )
    .await;
    let client = Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| ProviderError::Transport(e.without_url().to_string()))?;
    let mut models = Vec::new();
    let mut seen = HashSet::new();
    let mut pages = HashSet::new();
    let mut cursor = None;
    for _ in 0..64 {
        let mut resp = request(&client, cfg, cursor.as_deref())?
            .send()
            .await
            .map_err(|e| ProviderError::Transport(e.without_url().to_string()))?;
        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let headers = resp.headers().clone();
            let url = resp.url().to_string();
            let body = resp.text().await.unwrap_or_default();
            let msg = if body.trim().is_empty() {
                "Model discovery failed"
            } else {
                &body
            };
            return Err(ProviderError::from_classified(
                crate::classify_http_failure(status, msg, &url, Some(&headers)),
            ));
        }
        let mut body = Vec::new();
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| ProviderError::Transport(e.without_url().to_string()))?
        {
            if body.len() + chunk.len() > 4 * 1024 * 1024 {
                return Err(ProviderError::Protocol(
                    "Model catalog page exceeds size limit".into(),
                ));
            }
            body.extend_from_slice(&chunk);
        }
        let page = serde_json::from_slice(&body)
            .map_err(|_| ProviderError::Protocol("Invalid model catalog JSON".into()))?;
        let (items, next) = models_page(cfg, &page)?;
        for mut item in items {
            if seen.insert(item.id.clone()) {
                let resolved = crate::capabilities::resolve_model_capabilities(
                    crate::capabilities::CapabilityResolveInput {
                        kind: cfg.kind,
                        endpoint: cfg.base_url.as_deref(),
                        model_id: &item.id,
                        native_discovered: Some(&item),
                        ..Default::default()
                    },
                );
                if resolved.category != ModelCategory::Unknown {
                    item.category = resolved.category;
                }
                item.capabilities = resolved.capabilities;
                if item.context_window.is_none() {
                    item.context_window = resolved.limits.context_window;
                }
                if let Some(status) = resolved.reasoning.support_status {
                    item.reasoning_support = status;
                }
                if item.metadata_source == "none" && resolved.models_dev_provider_id.is_some() {
                    item.metadata_source = "models.dev";
                }
                models.push(item);
            }
        }
        let Some(next) = next else { return Ok(models) };
        if !pages.insert(next.clone()) {
            break;
        }
        cursor = Some(next);
    }
    Err(ProviderError::Protocol(
        "Model catalog pagination limit or repeated cursor".into(),
    ))
}

pub async fn discover_models(cfg: &ResolvedProviderConfig) -> Result<Vec<String>, ProviderError> {
    let catalog = discover_model_catalog(cfg).await?;
    Ok(catalog
        .into_iter()
        .filter(|m| {
            cfg.kind != ProviderKind::Gemini
                || matches!(m.category, ModelCategory::Chat | ModelCategory::Unknown)
        })
        .map(|m| m.id)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn native_catalog_contracts() {
        let cfg = ResolvedProviderConfig {
            kind: ProviderKind::Ollama,
            model: "selected".into(),
            base_url: Some("http://localhost:11434/v1/".into()),
            api_key: None,
        };
        let client = Client::new();
        assert_eq!(
            request(&client, &cfg, None)
                .unwrap()
                .build()
                .unwrap()
                .url()
                .path(),
            "/api/tags"
        );
        assert_eq!(
            models_page(&cfg, &json!({"models":[{"name":"local:latest"}]}))
                .unwrap()
                .0
                .into_iter()
                .map(|m| m.id)
                .collect::<Vec<_>>(),
            ["local:latest"]
        );
        let cfg = ResolvedProviderConfig {
            kind: ProviderKind::Gemini,
            api_key: Some("test-marker".into()),
            base_url: None,
            ..cfg
        };
        let req = request(&client, &cfg, Some("next"))
            .unwrap()
            .build()
            .unwrap();
        assert_eq!(req.headers()["x-goog-api-key"], "test-marker");
        assert_eq!(req.url().query(), Some("pageSize=1000&pageToken=next"));
        assert!(!format!("{cfg:?}").contains("test-marker"));
        assert_eq!(
            normalize_provider_base_url(
                ProviderKind::Gemini,
                "https://generativelanguage.googleapis.com/v1beta/openai/"
            ),
            "https://generativelanguage.googleapis.com"
        );
        assert_eq!(
            normalize_provider_base_url(ProviderKind::Anthropic, "https://api.anthropic.com/v1/"),
            "https://api.anthropic.com"
        );
        assert_eq!(
            normalize_provider_base_url(
                ProviderKind::OpenAiCompatible,
                "https://api.groq.com/openai/v1/models"
            ),
            "https://api.groq.com/openai/v1"
        );
        let (models, next) = models_page(
            &cfg,
            &json!({
                "models":[
                    {"name":"models/embed","supportedGenerationMethods":["embedContent"]},
                    {"name":"models/chat","supportedGenerationMethods":["generateContent"]}
                ],
                "nextPageToken":"next"
            }),
        )
        .unwrap();
        assert_eq!(models[0].category, ModelCategory::Embedding);
        assert_eq!(models[1].category, ModelCategory::Chat);
        assert_eq!(next.as_deref(), Some("next"));
        assert!(models_page(&cfg, &json!({})).is_err());

        // Metadata-only OpenAI-compatible catalog checks (never guessing bare IDs).
        let custom_cfg = ResolvedProviderConfig {
            kind: ProviderKind::OpenAiCompatible,
            model: "selected".into(),
            base_url: Some("https://openrouter.ai/api/v1".into()),
            api_key: Some("k".into()),
        };
        let (oai_models, _) = models_page(
            &custom_cfg,
            &json!({
                "data": [
                    {
                        "id": "nvidia/nemotron-3-ultra-550b-a55b",
                        "architecture": { "input_modalities": ["text", "image"] },
                        "supported_parameters": ["reasoning", "tools"],
                        "type": "chat"
                    },
                    {
                        "id": "opaque-reasoning-sounding-model-r1",
                        "object": "model"
                    },
                    {
                        "id": "nv-rerank",
                        "model_type": "rerank"
                    }
                ]
            }),
        )
        .unwrap();
        assert_eq!(oai_models[0].category, ModelCategory::Chat);
        assert_eq!(oai_models[0].capabilities.vision, Some(true));
        assert_eq!(oai_models[0].capabilities.reasoning, Some(true));
        assert_eq!(oai_models[0].capabilities.tools, Some(true));
        // Bare ID without metadata stays Unknown instead of fabricating capabilities
        assert_eq!(oai_models[1].category, ModelCategory::Unknown);
        assert_eq!(oai_models[1].capabilities, ModelCapabilities::default());
        assert_eq!(oai_models[2].category, ModelCategory::Rerank);

        // First-party NVIDIA NIM catalog classifications work even when NVIDIA returns bare IDs.
        let nv_cfg = ResolvedProviderConfig {
            kind: ProviderKind::OpenAiCompatible,
            model: "selected".into(),
            base_url: Some("https://integrate.api.nvidia.com/v1".into()),
            api_key: Some("nvapi-test".into()),
        };
        let (nv_models, _) = models_page(
            &nv_cfg,
            &json!({
                "data": [
                    {"id": "nvidia/nemotron-3-ultra-550b-a55b", "object": "model"},
                    {"id": "nvidia/nemotron-3.5-super-vl-120b-a12b", "object": "model"},
                    {"id": "nvidia/llama-3.2-nv-embedqa-1b-v2", "object": "model"},
                    {"id": "nvidia/llama-3.2-nv-rerankqa-1b-v2", "object": "model"},
                    {"id": "nvidia/nemotron-content-safety-reasoning-4b", "object": "model"},
                    {"id": "nvidia/parakeet-ctc-1.1b", "object": "model"}
                ]
            }),
        )
        .unwrap();
        assert_eq!(nv_models[0].category, ModelCategory::Chat);
        assert_eq!(nv_models[0].capabilities.reasoning, Some(true));
        assert_eq!(nv_models[0].capabilities.vision, Some(false));
        assert_eq!(nv_models[1].category, ModelCategory::Chat);
        assert_eq!(nv_models[1].capabilities.vision, Some(true));
        assert_eq!(nv_models[1].capabilities.reasoning, Some(true));
        assert_eq!(nv_models[2].category, ModelCategory::Embedding);
        assert_eq!(nv_models[3].category, ModelCategory::Rerank);
        assert_eq!(nv_models[4].category, ModelCategory::Safety);
        assert_eq!(nv_models[5].category, ModelCategory::Audio);
    }
}
