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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveredModel {
    pub id: String,
    pub provider: ProviderKind,
    pub category: ModelCategory,
    pub context_window: Option<u64>,
    pub reasoning_support: ReasoningSupportStatus,
    pub metadata_source: &'static str,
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
    let base = cfg
        .base_url
        .as_deref()
        .unwrap_or(default)
        .trim_end_matches('/');
    let base = if cfg.kind == Ollama {
        base.strip_suffix("/v1").unwrap_or(base)
    } else {
        base
    };
    let mut url = url::Url::parse(&format!("{base}{suffix}"))
        .map_err(|_| ProviderError::Protocol("Invalid model discovery endpoint".into()))?;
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
    }

    if kind == ProviderKind::Ollama && row.get("details").is_some() {
        return (ModelCategory::Chat, "ollama-tags");
    }

    (ModelCategory::Unknown, "none")
}

fn context_window_from_metadata(row: &Value) -> Option<u64> {
    row.get("context_length")
        .or_else(|| row.get("inputTokenLimit"))
        .or_else(|| row.get("max_context_length"))
        .or_else(|| row.pointer("/top_provider/context_length"))
        .and_then(|v| v.as_u64())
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
            let (category, metadata_source) = category_from_metadata(kind, row);
            let reasoning_support =
                ReasoningCapability::support_status(kind, cfg.base_url.as_deref(), id);
            Some(DiscoveredModel {
                id: id.to_owned(),
                provider: kind,
                category,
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
        for item in items {
            if seen.insert(item.id.clone()) {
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
        assert_eq!(req.url().query(), Some("pageToken=next"));
        assert!(!format!("{cfg:?}").contains("test-marker"));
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
    }
}
