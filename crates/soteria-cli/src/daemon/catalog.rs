use serde_json::{Value, json};
use soteria_providers::discovery::first_party_catalog_fallback;
use soteria_providers::{DiscoveredModel, ModelCategory, ProviderKind};
use soteria_storage::{ProviderProfile, StorageDb};
use std::collections::{HashMap, HashSet};
use std::time::Duration;
use tokio::sync::Mutex;
use tokio::task::JoinSet;

const LIVE_PROBE_TIMEOUT: Duration = Duration::from_secs(12);

pub fn provider_kind_for(provider: &str, endpoint: &str) -> ProviderKind {
    match provider.trim().to_ascii_lowercase().as_str() {
        "anthropic" => ProviderKind::Anthropic,
        "gemini" | "google" => ProviderKind::Gemini,
        "ollama" => ProviderKind::Ollama,
        "github-models" | "github_models" | "github" => ProviderKind::GitHubModels,
        "mistral" => ProviderKind::Mistral,
        _ => {
            let ep = endpoint.to_ascii_lowercase();
            if ep.contains("api.anthropic.com") {
                ProviderKind::Anthropic
            } else if ep.contains("generativelanguage.googleapis.com") {
                ProviderKind::Gemini
            } else if ep.contains("api.mistral.ai") {
                ProviderKind::Mistral
            } else if ep.contains("models.inference.ai.azure.com") {
                ProviderKind::GitHubModels
            } else if ep.contains("localhost:11434") || ep.contains("127.0.0.1:11434") {
                ProviderKind::Ollama
            } else {
                ProviderKind::OpenAiCompatible
            }
        }
    }
}

pub fn endpoint_host(endpoint: &str) -> String {
    let trimmed = endpoint
        .trim()
        .strip_prefix("https://")
        .or_else(|| endpoint.trim().strip_prefix("http://"))
        .unwrap_or(endpoint.trim());
    trimmed.split('/').next().unwrap_or(trimmed).to_string()
}

pub fn short_model_label(id: &str) -> String {
    id.rsplit('/').next().unwrap_or(id).to_string()
}

pub fn curated_models_for(provider: &str, endpoint: &str) -> &'static [&'static str] {
    let p = provider.trim().to_ascii_lowercase();
    let ep = endpoint.trim().to_ascii_lowercase();

    if ep.contains("integrate.api.nvidia.com") || p == "nvidia-nim" || p == "nvidia" {
        &[
            "deepseek-ai/deepseek-v4.1-flash",
            "nvidia/nemotron-3.5-super-vl-120b-a12b",
            "nvidia/nemotron-3-nano-omni-30b-a3b-reasoning",
            "nvidia/nemotron-3-ultra-550b-a55b",
            "nvidia/nemotron-3-super-120b-a12b",
            "nvidia/nemotron-3.5-lightning-30b-a3b",
            "google/gemma-3-12b-it",
            "stepfun-ai/step-5-preview",
            "moonshotai/kimi-k3.1-pro",
            "moonshotai/kimi-k2.5",
            "z-ai/glm-5.3-flash",
            "minimaxai/minimax-m3.1-flash",
            "mistralai/mistral-large-4-1t-a52b",
        ]
    } else if ep.contains("api.groq.com") || p == "groq" {
        &[
            "openai/gpt-oss-120b",
            "openai/gpt-oss-20b",
            "qwen/qwen3.8-27b",
            "allam-2-7b",
        ]
    } else if ep.contains("api.openai.com") || p == "openai" {
        &[
            "gpt-5.4",
            "gpt-5.4-mini",
            "gpt-4.1",
            "gpt-4.1-mini",
            "gpt-4o",
            "gpt-4o-mini",
        ]
    } else if ep.contains("api.anthropic.com") || p == "anthropic" {
        &["claude-sonnet-4-6", "claude-opus-4-6", "claude-haiku-4-5"]
    } else if ep.contains("generativelanguage.googleapis.com") || p == "gemini" {
        &[
            "gemini-3.8-flash",
            "gemini-3.5-flash",
            "gemini-2.5-flash",
            "gemini-pro-latest",
            "gemini-flash-latest",
        ]
    } else if ep.contains("api.deepseek.com") || p == "deepseek" {
        &["deepseek-v4-flash", "deepseek-v4-pro"]
    } else if ep.contains("api.mistral.ai") || p == "mistral" {
        &[
            "mistral-large-latest",
            "codestral-latest",
            "mistral-small-latest",
        ]
    } else if ep.contains("openrouter.ai") || p == "openrouter" {
        &[
            "openai/gpt-4o",
            "anthropic/claude-sonnet-4.5",
            "google/gemini-3.8-flash",
            "deepseek/deepseek-r1",
        ]
    } else {
        &[]
    }
}

fn is_obvious_non_chat_id(model_id: &str) -> bool {
    let lower = model_id.to_ascii_lowercase();
    lower == "aqa"
        || lower.contains("embed")
        || lower.contains("rerank")
        || lower.contains("whisper")
        || lower.contains("-tts")
        || lower.ends_with("tts")
        || lower.contains("prompt-guard")
        || lower.contains("safeguard")
        || lower.contains("safety-guard")
        || lower.contains("moderation")
        || lower.contains("imagen")
        || lower.contains("veo-")
        || lower.contains("lyria")
        || lower.contains("orpheus")
        || lower.contains("transcribe")
        || lower.contains("native-audio")
        || lower.contains("live-translate")
        || lower.contains("flash-image")
        || lower.contains("pro-image")
        || lower.contains("lite-image")
        || lower.contains("nano-banana")
}

fn is_chat_model_id(kind: ProviderKind, endpoint: &str, model_id: &str) -> bool {
    if is_obvious_non_chat_id(model_id) {
        return false;
    }
    if let Some((cat, _, _)) = first_party_catalog_fallback(kind, Some(endpoint), model_id) {
        return matches!(cat, ModelCategory::Chat | ModelCategory::Unknown);
    }
    let lower = model_id.to_ascii_lowercase();
    !(lower.contains("guard") || lower.contains("safety"))
}

pub fn is_discovered_chat_model(kind: ProviderKind, endpoint: &str, m: &DiscoveredModel) -> bool {
    if is_obvious_non_chat_id(&m.id) {
        return false;
    }
    match m.category {
        ModelCategory::Chat => true,
        ModelCategory::Unknown => is_chat_model_id(kind, endpoint, &m.id),
        ModelCategory::Embedding
        | ModelCategory::Rerank
        | ModelCategory::Image
        | ModelCategory::Video
        | ModelCategory::Audio
        | ModelCategory::Safety => false,
    }
}

fn model_entry_json(
    kind: ProviderKind,
    endpoint: &str,
    id: &str,
    active_model: &str,
    discovered: Option<&DiscoveredModel>,
    unavailable: bool,
    retired: bool,
) -> Value {
    let resolved =
        soteria_providers::resolve_model_capabilities(soteria_providers::CapabilityResolveInput {
            kind,
            endpoint: Some(endpoint),
            model_id: id,
            native_discovered: discovered,
            ..Default::default()
        });
    let supported_efforts = resolved
        .to_reasoning_capability(soteria_providers::ReasoningWireOverride::Auto)
        .slider_efforts();
    let lower = id.to_ascii_lowercase();
    let vision = resolved.supports_vision();
    let supports_pdf = resolved.supports_pdf();
    let reasoning = (!supported_efforts.is_empty())
        || resolved.capabilities.reasoning.unwrap_or_else(|| {
            lower.contains("reasoning")
                || lower.contains("reasoner")
                || lower.contains("r1")
                || lower.starts_with("o3")
                || lower.starts_with("o4")
        });
    let tools = resolved.capabilities.tools.unwrap_or(true);
    let deprecated = resolved.status.as_deref() == Some("deprecated");
    json!({
        "id": id,
        "label": short_model_label(id),
        "vision": vision,
        "supports_vision": vision,
        "supports_pdf": supports_pdf,
        "reasoning": reasoning,
        "tools": tools,
        "supported_efforts": supported_efforts,
        "active": id == active_model,
        "unavailable": unavailable || retired,
        "retired": retired,
        "deprecated": deprecated,
    })
}

fn is_retired_model(retired_ids: Option<&HashSet<String>>, model_id: &str) -> bool {
    let Some(set) = retired_ids else {
        return false;
    };
    let normalized = model_id
        .trim()
        .strip_prefix("models/")
        .unwrap_or(model_id.trim())
        .to_ascii_lowercase();
    set.contains(&normalized)
}

fn collect_profile_models(
    profile: &ProviderProfile,
    active_model: &str,
    cached_live: Option<&Vec<DiscoveredModel>>,
    retired_ids: Option<&HashSet<String>>,
    kind: ProviderKind,
) -> Vec<Value> {
    let mut seen = HashSet::new();
    let mut out: Vec<Value> = Vec::new();

    if let Some(live) = cached_live {
        let live_chat: Vec<&DiscoveredModel> = live
            .iter()
            .filter(|m| is_discovered_chat_model(kind, &profile.endpoint, m))
            .collect();
        if !live_chat.is_empty() {
            let live_by_id: HashMap<&str, &DiscoveredModel> =
                live_chat.iter().map(|m| (m.id.as_str(), *m)).collect();
            let active_trimmed = active_model.trim();
            if !active_trimmed.is_empty() && seen.insert(active_trimmed.to_string()) {
                let matched = live_by_id.get(active_trimmed).copied();
                let retired = is_retired_model(retired_ids, active_trimmed);
                out.push(model_entry_json(
                    kind,
                    &profile.endpoint,
                    active_trimmed,
                    active_model,
                    matched,
                    matched.is_none(),
                    retired,
                ));
            }
            for m in live_chat {
                let trimmed = m.id.trim();
                if is_retired_model(retired_ids, trimmed) {
                    continue;
                }
                if !trimmed.is_empty() && seen.insert(trimmed.to_string()) {
                    out.push(model_entry_json(
                        kind,
                        &profile.endpoint,
                        trimmed,
                        active_model,
                        Some(m),
                        false,
                        false,
                    ));
                }
            }
            return out;
        }
    }

    let mut push_fallback = |raw: &str, allow_if_retired: bool| {
        let trimmed = raw.trim();
        let retired = is_retired_model(retired_ids, trimmed);
        if retired && !allow_if_retired {
            return;
        }
        if trimmed.is_empty() || !seen.insert(trimmed.to_string()) {
            return;
        }
        out.push(model_entry_json(
            kind,
            &profile.endpoint,
            trimmed,
            active_model,
            None,
            false,
            retired,
        ));
    };

    push_fallback(active_model, true);
    push_fallback(&profile.model, false);
    for curated in curated_models_for(&profile.provider, &profile.endpoint) {
        push_fallback(curated, false);
    }
    out
}

pub async fn build_model_catalog(
    storage: &StorageDb,
    model_cache: &Mutex<HashMap<String, Vec<DiscoveredModel>>>,
    retired_models: &Mutex<HashMap<String, HashSet<String>>>,
    session_id: &str,
    refresh_live: bool,
) -> Value {
    let profiles = storage.profiles().unwrap_or_default();
    let active_profile_id = storage
        .profile_assignment(session_id)
        .ok()
        .flatten()
        .flatten();
    let session_model = if !session_id.is_empty() {
        storage
            .session(session_id)
            .ok()
            .flatten()
            .and_then(|s| s.model)
            .filter(|m| !m.trim().is_empty())
    } else {
        None
    };

    let mut refresh_errors: HashMap<String, String> = HashMap::new();
    if refresh_live || soteria_providers::cached_models_dev_snapshot().is_none() {
        let _ = soteria_providers::ensure_models_dev_cache_fresh(false).await;
    }
    if refresh_live {
        let mut join_set = JoinSet::new();
        for profile in profiles.clone() {
            let db = storage.clone();
            join_set.spawn(async move {
                let pid = profile.id.clone();
                let res = tokio::time::timeout(
                    LIVE_PROBE_TIMEOUT,
                    soteria_runtime::profiles::probe_catalog(db, profile),
                )
                .await;
                match res {
                    Ok(Ok(models)) => (pid, Ok(models)),
                    Ok(Err(err)) => (pid, Err(err)),
                    Err(_) => (pid, Err("Timed out fetching models".to_string())),
                }
            });
        }
        let mut cache = model_cache.lock().await;
        while let Some(joined) = join_set.join_next().await {
            if let Ok((pid, outcome)) = joined {
                match outcome {
                    Ok(models) => {
                        cache.insert(pid, models);
                    }
                    Err(err) => {
                        refresh_errors.insert(pid, err);
                    }
                }
            }
        }
    }

    let cache_snapshot = model_cache.lock().await.clone();
    let retired_snapshot = retired_models.lock().await.clone();
    let mut active_supported_efforts: Vec<&'static str> = Vec::new();
    let mut active_effort: String = "default".to_string();
    let groups: Vec<Value> = profiles
        .into_iter()
        .map(|p| {
            let kind = provider_kind_for(&p.provider, &p.endpoint);
            let is_active = active_profile_id.as_deref() == Some(p.id.as_str());
            let active_model = if is_active {
                session_model.clone().unwrap_or_else(|| p.model.clone())
            } else {
                p.model.clone()
            };
            if is_active {
                active_supported_efforts = soteria_runtime::profiles::supported_efforts_for(
                    kind,
                    Some(&p.endpoint),
                    &active_model,
                );
                let route = format!("profile:{}", p.id);
                if let Ok(Some(saved)) =
                    storage.reasoning_preference(&route, &active_model, session_id)
                {
                    active_effort = saved;
                }
            }
            let live_entry = cache_snapshot.get(&p.id);
            let retired_entry = retired_snapshot.get(&p.id);
            let models = collect_profile_models(&p, &active_model, live_entry, retired_entry, kind);
            let error = refresh_errors.get(&p.id).cloned();
            json!({
                "profile_id": p.id,
                "name": p.name,
                "provider": p.provider,
                "endpoint": p.endpoint,
                "host": endpoint_host(&p.endpoint),
                "is_active_profile": is_active,
                "active_model": active_model,
                "live_loaded": live_entry.is_some(),
                "error": error,
                "models": models,
            })
        })
        .collect();

    json!({
        "groups": groups,
        "live_refreshed": refresh_live,
        "active_effort": active_effort,
        "active_supported_efforts": active_supported_efforts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use soteria_providers::{ModelCapabilities, ReasoningSupportStatus};

    fn disc(
        id: &str,
        kind: ProviderKind,
        category: ModelCategory,
        vision: Option<bool>,
        reasoning: Option<bool>,
    ) -> DiscoveredModel {
        DiscoveredModel {
            id: id.into(),
            provider: kind,
            category,
            capabilities: ModelCapabilities {
                chat: Some(category == ModelCategory::Chat),
                reasoning,
                vision,
                tools: Some(true),
            },
            context_window: None,
            reasoning_support: ReasoningSupportStatus::Unknown,
            metadata_source: "test",
        }
    }

    #[test]
    fn live_catalog_replaces_stale_curated_models_and_flags_retired_active() {
        let profile = ProviderProfile {
            id: "gem-1".into(),
            name: "Google".into(),
            provider: "gemini".into(),
            endpoint: "https://generativelanguage.googleapis.com/v1beta/openai".into(),
            model: "gemini-2.5-pro".into(),
            credential: "none".into(),
        };
        let live = vec![
            disc(
                "gemini-3.8-flash",
                ProviderKind::Gemini,
                ModelCategory::Chat,
                Some(true),
                Some(true),
            ),
            disc(
                "gemini-embedding-001",
                ProviderKind::Gemini,
                ModelCategory::Embedding,
                Some(false),
                Some(false),
            ),
            disc(
                "gemini-3.1-flash-tts-preview",
                ProviderKind::Gemini,
                ModelCategory::Chat,
                Some(false),
                Some(false),
            ),
            disc(
                "whisper-large-v3",
                ProviderKind::OpenAiCompatible,
                ModelCategory::Chat,
                Some(false),
                Some(false),
            ),
            disc(
                "meta-llama/llama-prompt-guard-2-86m",
                ProviderKind::OpenAiCompatible,
                ModelCategory::Chat,
                Some(false),
                Some(false),
            ),
            disc(
                "gemini-3-pro-image",
                ProviderKind::Gemini,
                ModelCategory::Chat,
                Some(true),
                Some(false),
            ),
        ];
        let entries = collect_profile_models(
            &profile,
            "gemini-2.5-pro",
            Some(&live),
            None,
            ProviderKind::Gemini,
        );
        let ids: Vec<&str> = entries.iter().filter_map(|e| e["id"].as_str()).collect();
        // Active retired model stays pinned & flagged unavailable; stale curated models (like gemini-flash-latest) are NOT mixed in; embedding/tts dropped.
        assert_eq!(ids, vec!["gemini-2.5-pro", "gemini-3.8-flash"]);
        assert_eq!(entries[0]["unavailable"], true);
        assert_eq!(entries[0]["retired"], false);
        assert_eq!(entries[1]["unavailable"], false);
        assert_eq!(entries[1]["vision"], true);
        assert_eq!(entries[1]["reasoning"], true);
    }

    #[test]
    fn runtime_retired_model_flagged_when_active_and_hidden_after_switch() {
        let profile = ProviderProfile {
            id: "gem-1".into(),
            name: "Google".into(),
            provider: "gemini".into(),
            endpoint: "https://generativelanguage.googleapis.com".into(),
            model: "gemini-4-argon".into(),
            credential: "none".into(),
        };
        let live = vec![
            disc(
                "gemini-4-argon",
                ProviderKind::Gemini,
                ModelCategory::Chat,
                Some(true),
                Some(true),
            ),
            disc(
                "gemini-4-carbon",
                ProviderKind::Gemini,
                ModelCategory::Chat,
                Some(true),
                Some(true),
            ),
        ];
        let mut retired = HashSet::new();
        retired.insert("gemini-4-argon".to_string());

        // While active, stays pinned at top and marked retired + unavailable
        let active_entries = collect_profile_models(
            &profile,
            "gemini-4-argon",
            Some(&live),
            Some(&retired),
            ProviderKind::Gemini,
        );
        assert_eq!(active_entries.len(), 2);
        assert_eq!(active_entries[0]["id"], "gemini-4-argon");
        assert_eq!(active_entries[0]["retired"], true);
        assert_eq!(active_entries[0]["unavailable"], true);

        // Once user switches to gemini-4-carbon, retired gemini-4-argon is excluded
        let switched_entries = collect_profile_models(
            &profile,
            "gemini-4-carbon",
            Some(&live),
            Some(&retired),
            ProviderKind::Gemini,
        );
        let ids: Vec<&str> = switched_entries
            .iter()
            .filter_map(|e| e["id"].as_str())
            .collect();
        assert_eq!(ids, vec!["gemini-4-carbon"]);
    }

    #[test]
    fn fallback_curated_models_used_only_when_no_live_cache() {
        let profile = ProviderProfile {
            id: "gem-2".into(),
            name: "Google".into(),
            provider: "gemini".into(),
            endpoint: "https://generativelanguage.googleapis.com".into(),
            model: "gemini-3.8-flash".into(),
            credential: "none".into(),
        };
        let entries = collect_profile_models(
            &profile,
            "gemini-3.8-flash",
            None,
            None,
            ProviderKind::Gemini,
        );
        assert!(entries.iter().any(|e| e["id"] == "gemini-3.8-flash"));
        assert!(!entries.iter().any(|e| e["id"] == "gemini-2.5-pro"));
    }
}
