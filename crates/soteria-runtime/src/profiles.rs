//! Resolve and activate named profiles without changing the process environment.
use crate::RuntimeSession;
use crate::session::validate_model;
#[cfg(target_os = "macos")]
use sha2::{Digest, Sha256};
use soteria_providers::{
    ProviderAdapter, ProviderKind, ResolvedProviderConfig, build_provider_adapter,
};
use soteria_storage::{ProviderProfile, StorageDb};
use std::sync::Arc;
use url::Url;
use uuid::Uuid;

pub struct Route {
    pub id: &'static str,
    pub kind: ProviderKind,
    pub endpoint: &'static str,
    pub model: &'static str,
    keys: &'static [&'static str],
    endpoint_var: &'static str,
}
pub const ROUTES: &[Route] = &[
    Route {
        id: "anthropic",
        kind: ProviderKind::Anthropic,
        endpoint: "https://api.anthropic.com",
        model: "claude-sonnet-4-6",
        keys: &["ANTHROPIC_API_KEY"],
        endpoint_var: "ANTHROPIC_BASE_URL",
    },
    Route {
        id: "openai",
        kind: ProviderKind::OpenAiCompatible,
        endpoint: "https://api.openai.com/v1",
        model: "gpt-4o",
        keys: &["OPENAI_API_KEY"],
        endpoint_var: "OPENAI_BASE_URL",
    },
    Route {
        id: "gemini",
        kind: ProviderKind::Gemini,
        endpoint: "https://generativelanguage.googleapis.com",
        model: "gemini-3.8-flash",
        keys: &["GEMINI_API_KEY", "GOOGLE_API_KEY"],
        endpoint_var: "GEMINI_BASE_URL",
    },
    Route {
        id: "mistral",
        kind: ProviderKind::Mistral,
        endpoint: "https://api.mistral.ai/v1",
        model: "mistral-large-latest",
        keys: &["MISTRAL_API_KEY"],
        endpoint_var: "MISTRAL_BASE_URL",
    },
    Route {
        id: "github-models",
        kind: ProviderKind::GitHubModels,
        endpoint: "https://models.inference.ai.azure.com",
        model: "gpt-4o",
        keys: &["GITHUB_TOKEN", "GH_TOKEN"],
        endpoint_var: "GITHUB_MODELS_BASE_URL",
    },
    Route {
        id: "ollama",
        kind: ProviderKind::Ollama,
        endpoint: "http://localhost:11434/v1",
        model: "llama3.1:8b",
        keys: &[],
        endpoint_var: "OLLAMA_HOST",
    },
    Route {
        id: "nvidia-nim",
        kind: ProviderKind::OpenAiCompatible,
        endpoint: "https://integrate.api.nvidia.com/v1",
        model: "nvidia/nemotron-3-ultra-550b-a55b",
        keys: &["NVIDIA_API_KEY", "NVIDIA_NIM_API_KEY"],
        endpoint_var: "NVIDIA_BASE_URL",
    },
    Route {
        id: "deepseek",
        kind: ProviderKind::OpenAiCompatible,
        endpoint: "https://api.deepseek.com/v1",
        model: "deepseek-chat",
        keys: &["DEEPSEEK_API_KEY"],
        endpoint_var: "DEEPSEEK_BASE_URL",
    },
    Route {
        id: "groq",
        kind: ProviderKind::OpenAiCompatible,
        endpoint: "https://api.groq.com/openai/v1",
        model: "openai/gpt-oss-120b",
        keys: &["GROQ_API_KEY"],
        endpoint_var: "GROQ_BASE_URL",
    },
    Route {
        id: "openrouter",
        kind: ProviderKind::OpenAiCompatible,
        endpoint: "https://openrouter.ai/api/v1",
        model: "openai/gpt-4o",
        keys: &["OPENROUTER_API_KEY"],
        endpoint_var: "OPENROUTER_BASE_URL",
    },
    Route {
        id: "xai",
        kind: ProviderKind::OpenAiCompatible,
        endpoint: "https://api.x.ai/v1",
        model: "grok-3-mini",
        keys: &["XAI_API_KEY"],
        endpoint_var: "XAI_BASE_URL",
    },
    Route {
        id: "fireworks",
        kind: ProviderKind::OpenAiCompatible,
        endpoint: "https://api.fireworks.ai/inference/v1",
        model: "accounts/fireworks/models/llama-v3p3-70b-instruct",
        keys: &["FIREWORKS_API_KEY"],
        endpoint_var: "FIREWORKS_BASE_URL",
    },
    Route {
        id: "together",
        kind: ProviderKind::OpenAiCompatible,
        endpoint: "https://api.together.xyz/v1",
        model: "meta-llama/Llama-3.3-70B-Instruct-Turbo",
        keys: &["TOGETHER_API_KEY"],
        endpoint_var: "TOGETHER_BASE_URL",
    },
    Route {
        id: "moonshot",
        kind: ProviderKind::OpenAiCompatible,
        endpoint: "https://api.moonshot.cn/v1",
        model: "moonshot-v1-8k",
        keys: &["MOONSHOT_API_KEY"],
        endpoint_var: "MOONSHOT_BASE_URL",
    },
    Route {
        id: "lmstudio",
        kind: ProviderKind::Ollama,
        endpoint: "http://localhost:1234/v1",
        model: "local-model",
        keys: &["LMSTUDIO_API_KEY"],
        endpoint_var: "LMSTUDIO_BASE_URL",
    },
    Route {
        id: "custom",
        kind: ProviderKind::OpenAiCompatible,
        endpoint: "",
        model: "",
        keys: &[],
        endpoint_var: "OPENAI_BASE_URL",
    },
];

fn route(id: &str) -> Result<&'static Route, String> {
    ROUTES
        .iter()
        .find(|r| r.id == id)
        .ok_or_else(|| "Unsupported provider route.".into())
}

fn endpoint(value: &str) -> Result<String, String> {
    let url = Url::parse(value).map_err(|_| "Invalid provider endpoint.")?;
    if url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("Use a provider base URL without credentials, a query or a fragment.".into());
    }
    let loopback = match url.host() {
        Some(url::Host::Domain(name)) => name == "localhost",
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    };
    if !(url.scheme() == "https" || (url.scheme() == "http" && loopback)) {
        return Err("Use HTTPS or a loopback HTTP endpoint.".into());
    }
    Ok(url.to_string().trim_end_matches('/').into())
}

pub fn draft(route_id: &str) -> Result<ProviderProfile, String> {
    let r = route(route_id)?;
    let initial_endpoint = match std::env::var(r.endpoint_var) {
        Ok(value) => endpoint(&value)?,
        Err(_) => r.endpoint.into(),
    };
    Ok(ProviderProfile {
        id: Uuid::new_v4().to_string(),
        name: r.id.into(),
        provider: r.id.into(),
        endpoint: initial_endpoint,
        model: r.model.into(),
        credential: if r.keys.is_empty() {
            "none"
        } else {
            "environment"
        }
        .into(),
    })
}

#[cfg(target_os = "macos")]
fn account(db: &StorageDb, p: &ProviderProfile) -> Result<String, String> {
    let context = format!(
        "{:?}\0{}\0{}\0{}\0{}",
        db.config_dir()
            .canonicalize()
            .map_err(|_| "Cannot identify provider configuration directory.")?,
        p.id,
        p.provider,
        p.endpoint,
        p.credential
    );
    Ok(hex::encode(Sha256::digest(context.as_bytes())))
}

#[cfg(target_os = "macos")]
fn store_key(db: &StorageDb, p: &ProviderProfile, key: &str) -> Result<(), String> {
    security_framework::passwords::set_generic_password(
        "Soteria Provider",
        &account(db, p)?,
        key.as_bytes(),
    )
    .map_err(|_| "Could not store API key in macOS Keychain.".into())
}
#[cfg(not(target_os = "macos"))]
fn store_key(_: &StorageDb, _: &ProviderProfile, _: &str) -> Result<(), String> {
    Err("Platform credential storage unavailable. Use the provider environment credential.".into())
}

fn erase_key(db: &StorageDb, p: &ProviderProfile) -> Result<(), String> {
    if Uuid::parse_str(&p.credential).is_err() {
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    match security_framework::passwords::delete_generic_password(
        "Soteria Provider",
        &account(db, p)?,
    ) {
        Ok(()) => Ok(()),
        Err(e) if e.code() == -25300 => Ok(()),
        Err(_) => Err("Could not remove the provider credential from Keychain.".into()),
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = db;
        Err("Remove the stored key on its original platform.".into())
    }
}

fn credential(db: &StorageDb, p: &ProviderProfile, r: &Route) -> Result<Option<String>, String> {
    match p.credential.as_str() {
        "none" => Ok(None),
        "environment" => {
            let authorized = std::env::var(r.endpoint_var).unwrap_or_else(|_| r.endpoint.into());
            if endpoint(&authorized)? != endpoint(&p.endpoint)? {
                return Err(
                    "This endpoint needs its own credential. Enter a key for this profile.".into(),
                );
            }
            r.keys.iter().find_map(|key|std::env::var(key).ok().filter(|v| !v.trim().is_empty())).map(Some)
              .ok_or_else(||format!("Missing provider credential. Configure {} or enter a key for this profile.",r.keys.join(" or ")))
        }
        key if Uuid::parse_str(key).is_ok() => {
            #[cfg(target_os = "macos")]
            {
                let key = security_framework::passwords::get_generic_password(
                    "Soteria Provider",
                    &account(db, p)?,
                )
                .map_err(|err| {
                    let code = err.code();
                    if matches!(code, -128 | -25293 | -25308) {
                        format!(
                            "macOS Keychain authorization denied or binary signature changed after rebuild (err {code}). Re-launch and choose 'Always Allow', re-save key in /provider, or use environment credential."
                        )
                    } else {
                        "Provider credential unavailable in Keychain. Edit the profile in /provider to authenticate.".to_string()
                    }
                })?;
                String::from_utf8(key)
                    .map(Some)
                    .map_err(|_| "Invalid provider credential.".into())
            }
            #[cfg(not(target_os = "macos"))]
            {
                let _ = db;
                Err("This credential requires macOS Keychain.".into())
            }
        }
        _ => Err("Unknown credential reference.".into()),
    }
}

fn adapter(
    db: &StorageDb,
    p: &ProviderProfile,
    key: Option<&str>,
) -> Result<Arc<dyn ProviderAdapter>, String> {
    let r = route(&p.provider)?;
    let endpoint = endpoint(&p.endpoint)?;
    validate_model(&p.model)?;
    let api_key = match key {
        Some(key) => Some(key.to_owned()),
        None => credential(db, p, r)?,
    };
    if api_key.is_none() && !r.keys.is_empty() && r.id != "openai" {
        return Err("This provider requires authentication.".into());
    }
    build_provider_adapter(&ResolvedProviderConfig {
        kind: r.kind,
        model: p.model.clone(),
        base_url: Some(endpoint),
        api_key,
    })
    .map_err(|e| e.to_string())
}

pub type Adapter = Arc<dyn ProviderAdapter>;

pub fn load_profile_adapter(
    db: &StorageDb,
    profile_id: &str,
    model_override: Option<&str>,
) -> Result<Arc<dyn ProviderAdapter>, String> {
    let mut profile = db
        .profiles()
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|p| p.id == profile_id)
        .ok_or_else(|| format!("ComputerUse profile `{profile_id}` not found."))?;
    if let Some(m) = model_override
        && !m.trim().is_empty()
    {
        profile.model = m.trim().to_string();
    }
    adapter(db, &profile, None)
}

pub fn build_role_adapter(
    route_id: &str,
    endpoint_url: &str,
    model: &str,
    api_key: Option<&str>,
) -> Result<Arc<dyn ProviderAdapter>, String> {
    let r = route(route_id)?;
    let ep = endpoint(endpoint_url)?;
    validate_model(model)?;
    build_provider_adapter(&ResolvedProviderConfig {
        kind: r.kind,
        model: model.to_string(),
        base_url: Some(ep),
        api_key: api_key.map(str::to_string),
    })
    .map_err(|e| e.to_string())
}
pub fn saved_provider(db: &StorageDb, session: &str) -> Result<Option<Option<Adapter>>, String> {
    match db.profile_assignment(session).map_err(|e| e.to_string())? {
        None => Ok(None),
        Some(None) => Ok(Some(None)),
        Some(Some(id)) => {
            let p = db
                .profiles()
                .map_err(|e| e.to_string())?
                .into_iter()
                .find(|p| p.id == id)
                .ok_or("Saved provider profile not found.")?;
            Ok(Some(Some(adapter(db, &p, None)?)))
        }
    }
}

pub async fn probe(db: StorageDb, profile: ProviderProfile) -> Result<Vec<String>, String> {
    adapter(&db, &profile, None)?
        .list_models()
        .await
        .map_err(|e| e.to_string())
}

pub async fn probe_catalog(
    db: StorageDb,
    profile: ProviderProfile,
) -> Result<Vec<soteria_providers::DiscoveredModel>, String> {
    adapter(&db, &profile, None)?
        .list_model_catalog()
        .await
        .map_err(|e| e.to_string())
}

pub fn select(session: &RuntimeSession, p: &ProviderProfile) -> Result<(), String> {
    let adapter = adapter(session.storage(), p, None)?;
    let route = crate::session::route_key(adapter.as_ref(), Some(&p.id));
    let model = session
        .storage()
        .preferred_model(&route, &session.session_id)
        .map_err(|e| e.to_string())?
        .unwrap_or_else(|| p.model.clone());
    session.install_profile(adapter, model.clone(), || {
        session
            .storage()
            .activate_profile(&session.session_id, &p.id, None, &route, &model)
            .map_err(|e| e.to_string())
    })
}

pub fn select_model(
    session: &RuntimeSession,
    p: &ProviderProfile,
    model_override: &str,
) -> Result<String, String> {
    let model = model_override.trim();
    validate_model(model)?;
    let mut updated = p.clone();
    updated.model = model.to_string();
    let adapter = adapter(session.storage(), &updated, None)?;
    let route = crate::session::route_key(adapter.as_ref(), Some(&updated.id));
    session.install_profile(adapter, model.to_string(), || {
        session
            .storage()
            .activate_profile(
                &session.session_id,
                &updated.id,
                Some(&updated),
                &route,
                model,
            )
            .map_err(|e| e.to_string())
    })?;
    Ok(model.to_string())
}

fn normalize_form(form: &mut ProviderProfile) -> Result<(), String> {
    let label = form.name.trim();
    if !(1..=128).contains(&label.len()) || label.contains(char::is_control) {
        return Err("Enter a profile name of 1–128 bytes.".into());
    }
    form.name = label.to_owned();
    form.endpoint = endpoint(form.endpoint.trim())?;
    form.model = form.model.trim().to_owned();
    Ok(())
}

pub fn save(
    session: &RuntimeSession,
    mut p: ProviderProfile,
    key: Option<&str>,
) -> Result<(), String> {
    normalize_form(&mut p)?;
    let db = session.storage();
    cleanup_credentials(db)?;
    let key = match key.unwrap_or_default().trim() {
        "" => None,
        secret if secret.contains(char::is_control) => {
            return Err("API key cannot contain control characters.".into());
        }
        secret => Some(secret),
    };
    if key.is_some() {
        p.credential = Uuid::new_v4().to_string();
    }
    let client = adapter(db, &p, key)?;
    if let Some(key) = key {
        store_key(db, &p, key)?;
    }
    let route = crate::session::route_key(client.as_ref(), Some(&p.id));
    let result = session.install_profile(client, p.model.clone(), || {
        db.activate_profile(&session.session_id, &p.id, Some(&p), &route, &p.model)
            .map_err(|e| e.to_string())
    });
    if result.is_err() && key.is_some() {
        erase_key(db, &p)?;
    }
    result?;
    cleanup_credentials(db)
}

pub fn remove(session: &RuntimeSession, p: &ProviderProfile) -> Result<(), String> {
    if session.diagnostics().active_turn_id.is_some() {
        return Err("Finish the active turn before removing a provider.".into());
    }
    let db = session.storage();
    let active = db
        .profile_assignment(&session.session_id)
        .map_err(|e| e.to_string())?
        .flatten()
        .as_deref()
        == Some(&p.id);
    if db.remove_profile(&p.id).map_err(|e| e.to_string())? && active {
        session.set_provider(None)
    }
    cleanup_credentials(db)
}

/// Returns the discrete thinking-level ticks supported by `(kind, endpoint, model_id)`
/// (e.g. `["low", "medium", "high"]` for Gemini 4, `["minimal", "low", "medium", "high"]`
/// for `gemini-helium`, and `[]` for non-reasoning models).
pub fn supported_efforts_for(
    kind: ProviderKind,
    endpoint: Option<&str>,
    model_id: &str,
) -> Vec<&'static str> {
    soteria_providers::ReasoningCapability::for_model_resolved(
        kind,
        endpoint,
        model_id,
        soteria_providers::ReasoningWireOverride::Auto,
    )
    .slider_efforts()
}

/// Retired references survive a locked Keychain or an interruption after the SQLite commit.
pub fn cleanup_credentials(db: &StorageDb) -> Result<(), String> {
    for p in db.retired_credentials().map_err(|e| e.to_string())? {
        erase_key(db, &p)
            .map_err(|e| format!("Provider settings saved. {e} Reopen /provider to retry."))?;
        db.forget_retired_credential(&p.credential)
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}
