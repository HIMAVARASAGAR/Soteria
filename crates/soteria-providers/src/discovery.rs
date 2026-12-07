//! Provider-authenticated, read-only catalog requests.
use crate::{ProviderError, ProviderKind, ResolvedProviderConfig};
use reqwest::{Client, RequestBuilder};
use serde_json::Value;
use std::collections::HashSet;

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

fn models_page(
    kind: ProviderKind,
    value: &Value,
) -> Result<(Vec<String>, Option<String>), ProviderError> {
    let named = matches!(kind, ProviderKind::Gemini | ProviderKind::Ollama);
    let rows = value[if named { "models" } else { "data" }]
        .as_array()
        .ok_or_else(|| ProviderError::Protocol("Missing model catalog array".into()))?;
    let ids = rows
        .iter()
        .filter(|row| {
            kind != ProviderKind::Gemini
                || row["supportedGenerationMethods"]
                    .as_array()
                    .is_none_or(|methods| methods.iter().any(|m| m == "generateContent"))
        })
        .filter_map(|row| row[if named { "name" } else { "id" }].as_str())
        .map(|id| {
            if kind == ProviderKind::Gemini {
                id.strip_prefix("models/").unwrap_or(id)
            } else {
                id
            }
        })
        .filter(|id| !id.is_empty() && id.len() <= 512 && !id.chars().any(char::is_control))
        .map(str::to_owned)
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
    Ok((ids, cursor.filter(|s| !s.is_empty()).map(str::to_owned)))
}

pub async fn discover_models(cfg: &ResolvedProviderConfig) -> Result<Vec<String>, ProviderError> {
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
            return Err(ProviderError::from_classified(
                crate::classify_http_failure(
                    resp.status().as_u16(),
                    "Model discovery failed",
                    resp.url().as_str(),
                    Some(resp.headers()),
                ),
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
        let (ids, next) = models_page(cfg.kind, &page)?;
        models.extend(ids.into_iter().filter(|id| seen.insert(id.clone())));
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
            models_page(cfg.kind, &json!({"models":[{"name":"local:latest"}]}))
                .unwrap()
                .0,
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
        let (models,next) = models_page(cfg.kind,&json!({"models":[{"name":"models/embed","supportedGenerationMethods":["embedContent"]},{"name":"models/chat","supportedGenerationMethods":["generateContent"]}],"nextPageToken":"next"})).unwrap();
        assert_eq!(models, ["chat"]);
        assert_eq!(next.as_deref(), Some("next"));
        assert!(models_page(cfg.kind, &json!({})).is_err());
    }
}
