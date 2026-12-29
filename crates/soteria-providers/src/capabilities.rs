//! Unified model capability resolution backed by native provider metadata,
//! `https://models.dev/api.json` local catalog cache, compatibility mappings,
//! controlled diagnostics, and explicit user overrides.

use crate::discovery::{
    DiscoveredModel, ModelCapabilities, ModelCategory, first_party_catalog_fallback,
};
use crate::reasoning::canonical_static_effort;
use crate::{
    ProviderError, ProviderKind, ReasoningCapability, ReasoningSupportStatus,
    ReasoningWireOverride, VendorReasoningWire,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};
use tokio_util::sync::CancellationToken;

pub const MODELS_DEV_API_URL: &str = "https://models.dev/api.json";
pub const MODELS_DEV_CACHE_TTL_SECS: i64 = 6 * 3600;
const MODELS_DEV_MAX_DOWNLOAD_BYTES: usize = 32 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilitySourceKind {
    UserOverride,
    NativeEndpoint,
    ProbeDiagnostic,
    ModelsDevCatalog,
    CompatibilityMapping,
}

impl CapabilitySourceKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::UserOverride => "user-override",
            Self::NativeEndpoint => "native-endpoint",
            Self::ProbeDiagnostic => "probe-diagnostic",
            Self::ModelsDevCatalog => "models.dev",
            Self::CompatibilityMapping => "compat-mapping",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityProvenance {
    pub source: CapabilitySourceKind,
    pub detail: String,
    pub fetched_at_unix: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityConflict {
    pub field: String,
    pub source_a: String,
    pub value_a: String,
    pub source_b: String,
    pub value_b: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ModelModalities {
    pub input: Vec<String>,
    pub output: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ModelPricing {
    pub input_per_million: Option<f64>,
    pub output_per_million: Option<f64>,
    pub reasoning_per_million: Option<f64>,
    pub cache_read_per_million: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ModelLimits {
    pub context_window: Option<u64>,
    pub max_input_tokens: Option<u64>,
    pub max_output_tokens: Option<u64>,
    pub effective_context_window: Option<u64>,
    pub user_context_cap: Option<u64>,
    pub source_label: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BudgetRange {
    pub min: i32,
    pub max: u32,
    pub can_disable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ResolvedReasoningProfile {
    pub supported: Option<bool>,
    pub effort_values: Vec<String>,
    pub budget: Option<BudgetRange>,
    pub toggle_supported: bool,
    pub interleaved_field: Option<String>,
    pub support_status: Option<ReasoningSupportStatus>,
    pub wire_hint: Option<VendorReasoningWire>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ResolvedSamplingProfile {
    pub temperature: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedModelInfo {
    pub id: String,
    pub canonical_id: Option<String>,
    pub name: Option<String>,
    pub family: Option<String>,
    pub status: Option<String>,
    pub provider_kind: ProviderKind,
    pub endpoint: Option<String>,
    pub models_dev_provider_id: Option<String>,
    pub category: ModelCategory,
    pub capabilities: ModelCapabilities,
    pub structured_output: Option<bool>,
    pub attachment: Option<bool>,
    pub modalities: ModelModalities,
    pub limits: ModelLimits,
    pub reasoning: ResolvedReasoningProfile,
    pub sampling: ResolvedSamplingProfile,
    pub pricing: Option<ModelPricing>,
    pub provenances: Vec<CapabilityProvenance>,
    pub conflicts: Vec<CapabilityConflict>,
}

impl ResolvedModelInfo {
    /// Returns whether this model accepts image inputs.
    ///
    /// Uses explicit capability metadata first (native/models.dev/probe), then
    /// input modalities, and finally accurate provider/model-id heuristics.
    /// Local/Ollama models default to `false` unless known vision-capable.
    pub fn supports_vision(&self) -> bool {
        if let Some(v) = self.capabilities.vision {
            return v;
        }
        if !self.modalities.input.is_empty() {
            return self
                .modalities
                .input
                .iter()
                .any(|m| m.eq_ignore_ascii_case("image"));
        }
        let lower = self.id.to_ascii_lowercase();
        let is_local = self.provider_kind == ProviderKind::Ollama
            || self.endpoint.as_deref().is_some_and(|ep| {
                let e = ep.to_ascii_lowercase();
                e.contains("localhost") || e.contains("127.0.0.1") || e.contains(":11434")
            });
        if is_local {
            return lower.contains("-vl")
                || lower.contains("vl:")
                || lower.contains("llava")
                || lower.contains("bakllava")
                || lower.contains("pixtral")
                || lower.contains("gemma3")
                || lower.contains("gemma-3")
                || lower.contains("moondream")
                || lower.contains("minicpm-v")
                || lower.contains("vision");
        }
        match self.provider_kind {
            ProviderKind::Gemini => {
                (lower.contains("gemini-") || lower.contains("gemini/"))
                    && !lower.contains("embedding")
                    && !lower.contains("aqa")
            }
            ProviderKind::Anthropic => {
                lower.contains("claude-3")
                    || lower.contains("claude-4")
                    || lower.contains("claude-sonnet-4")
                    || lower.contains("claude-opus-4")
                    || lower.contains("claude-haiku-4")
            }
            _ => {
                lower.contains("-vl")
                    || lower.contains("vision")
                    || lower.contains("llava")
                    || lower.contains("pixtral")
                    || lower.contains("gemma3")
                    || lower.contains("gemma-3")
                    || lower.contains("gpt-4o")
                    || lower.contains("gpt-4.1")
                    || lower.contains("gpt-4.5")
                    || lower.contains("gpt-5")
                    || lower.contains("gpt-4-turbo")
                    || lower.starts_with("o1")
                    || lower.starts_with("o3")
                    || lower.starts_with("o4")
                    || lower.contains("/o1")
                    || lower.contains("/o3")
                    || lower.contains("/o4")
                    || lower.contains("gemini-")
                    || lower.contains("claude-3")
                    || lower.contains("claude-4")
                    || lower.contains("claude-sonnet-4")
                    || lower.contains("claude-opus-4")
                    || lower.contains("claude-haiku-4")
            }
        }
    }

    /// Returns whether this model accepts native PDF document attachments.
    pub fn supports_pdf(&self) -> bool {
        if self
            .modalities
            .input
            .iter()
            .any(|m| m.eq_ignore_ascii_case("pdf"))
        {
            return true;
        }
        let lower = self.id.to_ascii_lowercase();
        let is_local = self.provider_kind == ProviderKind::Ollama
            || self.endpoint.as_deref().is_some_and(|ep| {
                let e = ep.to_ascii_lowercase();
                e.contains("localhost") || e.contains("127.0.0.1") || e.contains(":11434")
            });
        if is_local {
            return false;
        }
        match self.provider_kind {
            ProviderKind::Gemini => self.supports_vision(),
            ProviderKind::Anthropic => {
                lower.contains("claude-3-5")
                    || lower.contains("claude-3.5")
                    || lower.contains("claude-3-7")
                    || lower.contains("claude-3.7")
                    || lower.contains("claude-4")
                    || lower.contains("claude-sonnet-4")
                    || lower.contains("claude-opus-4")
                    || lower.contains("claude-haiku-4")
            }
            _ => {
                lower.contains("gpt-4o")
                    || lower.contains("gpt-4.1")
                    || lower.contains("gpt-5")
                    || lower.starts_with("o1")
                    || lower.starts_with("o3")
                    || lower.starts_with("o4")
                    || lower.contains("/o1")
                    || lower.contains("/o3")
                    || lower.contains("/o4")
                    || lower.contains("gemini-")
                    || lower.contains("claude-3-5")
                    || lower.contains("claude-3.5")
                    || lower.contains("claude-3-7")
                    || lower.contains("claude-3.7")
                    || lower.contains("claude-4")
            }
        }
    }

    pub fn to_reasoning_capability(
        &self,
        override_mode: ReasoningWireOverride,
    ) -> ReasoningCapability {
        if override_mode != ReasoningWireOverride::Auto {
            return ReasoningCapability::for_model_with_override(
                self.provider_kind,
                self.endpoint.as_deref(),
                &self.id,
                override_mode,
            );
        }

        if self.capabilities.reasoning == Some(false) || self.reasoning.supported == Some(false) {
            return ReasoningCapability::Unavailable;
        }

        let mut mask = effort_mask_from_slice(&self.reasoning.effort_values).unwrap_or(0);
        if mask != 0 && self.reasoning.toggle_supported {
            mask |= 1u8 << 0; // expose `"none"` (Off) when upstream catalog advertises `type: "toggle"`
        }

        if mask != 0 {
            return match self.provider_kind {
                ProviderKind::Gemini => ReasoningCapability::ThinkingLevelMask(mask),
                ProviderKind::Anthropic => ReasoningCapability::EffortMask {
                    wire: VendorReasoningWire::AnthropicAdaptiveEffort,
                    mask,
                },
                _ => {
                    let is_toggle_only = mask == ((1u8 << 0) | (1u8 << 4));
                    let wire = match self.reasoning.wire_hint {
                        Some(
                            VendorReasoningWire::EnableThinking
                            | VendorReasoningWire::DeepSeekThinking,
                        ) if !is_toggle_only => VendorReasoningWire::OpenAiEffort,
                        Some(w) => w,
                        None if self
                            .endpoint
                            .as_deref()
                            .is_some_and(|ep| ep.contains("openrouter.ai")) =>
                        {
                            VendorReasoningWire::OpenRouterEffort
                        }
                        None => VendorReasoningWire::OpenAiEffort,
                    };
                    ReasoningCapability::EffortMask { wire, mask }
                }
            };
        }

        if let Some(b) = self.reasoning.budget {
            let min = u32::try_from(b.min).unwrap_or(1).max(1);
            return ReasoningCapability::Budget {
                min,
                max: b.max,
                disable: b.can_disable || self.reasoning.toggle_supported,
            };
        }

        if self.reasoning.toggle_supported {
            let toggle_mask = (1u8 << 0) | (1u8 << 4);
            return match self.provider_kind {
                ProviderKind::Gemini => ReasoningCapability::Budget {
                    min: 1,
                    max: 24576,
                    disable: true,
                },
                ProviderKind::Anthropic => ReasoningCapability::EffortMask {
                    wire: VendorReasoningWire::AnthropicAdaptiveEffort,
                    mask: toggle_mask,
                },
                _ => {
                    let wire = self.reasoning.wire_hint.unwrap_or_else(|| {
                        if self
                            .endpoint
                            .as_deref()
                            .is_some_and(|ep| ep.contains("api.deepseek.com"))
                        {
                            VendorReasoningWire::DeepSeekThinking
                        } else {
                            VendorReasoningWire::EnableThinking
                        }
                    });
                    ReasoningCapability::EffortMask {
                        wire,
                        mask: toggle_mask,
                    }
                }
            };
        }

        ReasoningCapability::for_model_with_override(
            self.provider_kind,
            self.endpoint.as_deref(),
            &self.id,
            ReasoningWireOverride::Auto,
        )
    }

    pub fn effective_support_status(
        &self,
        override_mode: ReasoningWireOverride,
    ) -> ReasoningSupportStatus {
        if override_mode == ReasoningWireOverride::Disabled {
            return ReasoningSupportStatus::Unsupported;
        }
        if self.to_reasoning_capability(override_mode) != ReasoningCapability::Unavailable {
            return ReasoningSupportStatus::Supported;
        }
        if self.capabilities.reasoning == Some(false) || self.reasoning.supported == Some(false) {
            return ReasoningSupportStatus::Unsupported;
        }
        if self.capabilities.reasoning == Some(true) || self.reasoning.supported == Some(true) {
            return ReasoningSupportStatus::ProviderControlled;
        }
        ReasoningCapability::support_status_with_override(
            self.provider_kind,
            self.endpoint.as_deref(),
            &self.id,
            override_mode,
        )
    }
}

pub fn effort_mask_from_slice(values: &[String]) -> Option<u8> {
    let mut mask = 0u8;
    for v in values {
        if let Some(canon) = canonical_static_effort(v)
            && let Some(idx) = crate::EFFORT_LADDER.iter().position(|&e| e == canon)
            && idx < 8
        {
            mask |= 1u8 << idx;
        }
    }
    (mask != 0).then_some(mask)
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ModelsDevCatalog {
    pub fetched_at_unix: i64,
    pub providers: BTreeMap<String, ModelsDevProviderEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ModelsDevProviderEntry {
    pub id: String,
    pub name: Option<String>,
    pub api: Option<String>,
    pub models: BTreeMap<String, ModelsDevModelEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ModelsDevModelEntry {
    pub id: String,
    pub canonical_model_id: Option<String>,
    pub name: Option<String>,
    pub family: Option<String>,
    pub status: Option<String>,
    pub attachment: Option<bool>,
    pub reasoning: Option<bool>,
    pub effort_values: Vec<String>,
    pub budget: Option<BudgetRange>,
    pub toggle_supported: bool,
    pub interleaved_field: Option<String>,
    pub tool_call: Option<bool>,
    pub structured_output: Option<bool>,
    pub temperature: Option<bool>,
    pub modalities: ModelModalities,
    pub context_window: Option<u64>,
    pub max_input_tokens: Option<u64>,
    pub max_output_tokens: Option<u64>,
    pub pricing: Option<ModelPricing>,
}

impl ModelsDevCatalog {
    pub fn from_api_json_str(raw: &str, fetched_at_unix: i64) -> Result<Self, String> {
        let root: Value =
            serde_json::from_str(raw).map_err(|e| format!("Invalid Models.dev JSON: {e}"))?;
        let obj = root
            .as_object()
            .ok_or_else(|| "Models.dev root payload is not a JSON object".to_string())?;
        let mut providers = BTreeMap::new();
        for (pkey, pval) in obj {
            let Some(pobj) = pval.as_object() else {
                continue;
            };
            let id = pobj
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or(pkey)
                .to_string();
            let name = pobj
                .get("name")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let api = pobj
                .get("api")
                .and_then(|v| v.as_str())
                .map(|s| s.trim_end_matches('/').to_string())
                .filter(|s| !s.is_empty());
            let mut models = BTreeMap::new();
            if let Some(m_map) = pobj.get("models").and_then(|v| v.as_object()) {
                for (mkey, mval) in m_map {
                    if let Some(parsed) = parse_models_dev_model(mkey, mval) {
                        models.insert(mkey.clone(), parsed);
                    }
                }
            }
            providers.insert(
                id.clone(),
                ModelsDevProviderEntry {
                    id,
                    name,
                    api,
                    models,
                },
            );
        }
        Ok(Self {
            fetched_at_unix,
            providers,
        })
    }

    pub fn is_fresh(&self, now_unix: i64) -> bool {
        self.fetched_at_unix > 0
            && now_unix.saturating_sub(self.fetched_at_unix) < MODELS_DEV_CACHE_TTL_SECS
    }

    pub fn resolve_provider_id(
        &self,
        kind: ProviderKind,
        endpoint: Option<&str>,
    ) -> Option<String> {
        let norm_ep = endpoint
            .map(|e| e.trim().trim_end_matches('/').to_ascii_lowercase())
            .filter(|e| !e.is_empty());

        if let Some(ep) = norm_ep.as_deref() {
            if ep.contains("integrate.api.nvidia.com") || ep.contains("nvidia.com") {
                return Some("nvidia".into());
            }
            if ep.contains("api.openai.com") {
                return Some("openai".into());
            }
            if ep.contains("api.anthropic.com") {
                return Some("anthropic".into());
            }
            if ep.contains("generativelanguage.googleapis.com") {
                return Some("google".into());
            }
            if ep.contains("openrouter.ai") {
                return Some("openrouter".into());
            }
            if ep.contains("api.deepseek.com") {
                return Some("deepseek".into());
            }
            if ep.contains("api.mistral.ai") {
                return Some("mistral".into());
            }
            if ep.contains("api.groq.com") {
                return Some("groq".into());
            }
            if ep.contains("api.fireworks.ai") {
                return Some("fireworks-ai".into());
            }
            if ep.contains("api.together.xyz") {
                return Some("togetherai".into());
            }
            if ep.contains("api.moonshot.ai") || ep.contains("api.moonshot.cn") {
                return Some("moonshotai".into());
            }
            if ep.contains("api.x.ai") {
                return Some("xai".into());
            }
            if ep.contains("models.inference.ai.azure.com") || ep.contains("models.github.ai") {
                return Some("github-models".into());
            }
            // Match any provider entry in Models.dev whose published API base URL matches cleanly.
            for (pid, p) in &self.providers {
                if let Some(api) = p.api.as_deref()
                    && api.to_ascii_lowercase() == ep
                {
                    return Some(pid.clone());
                }
            }
            return None;
        }

        match kind {
            ProviderKind::Anthropic => Some("anthropic".into()),
            ProviderKind::Gemini => Some("google".into()),
            ProviderKind::Mistral => Some("mistral".into()),
            ProviderKind::GitHubModels => Some("github-models".into()),
            _ => None,
        }
    }

    pub fn lookup(
        &self,
        kind: ProviderKind,
        endpoint: Option<&str>,
        model_id: &str,
    ) -> Option<(String, &ModelsDevModelEntry)> {
        let pid = self.resolve_provider_id(kind, endpoint)?;
        let provider = self.providers.get(&pid)?;
        let trimmed = model_id.trim();
        let stripped = trimmed.strip_prefix("models/").unwrap_or(trimmed);
        let base_no_tag = stripped.split(':').next().unwrap_or(stripped);

        for candidate in [
            trimmed,
            stripped,
            base_no_tag,
            &format!("~{base_no_tag}-latest"),
        ] {
            if let Some(entry) = provider.models.get(candidate) {
                return Some((pid, entry));
            }
        }

        let lower_target = base_no_tag.to_ascii_lowercase();
        for (k, entry) in &provider.models {
            if k.eq_ignore_ascii_case(&lower_target)
                || entry.id.eq_ignore_ascii_case(&lower_target)
                || entry
                    .canonical_model_id
                    .as_deref()
                    .is_some_and(|c| c.eq_ignore_ascii_case(&lower_target))
            {
                return Some((pid, entry));
            }
        }

        // Multi-vendor routers (OpenRouter / GitHub Models) expose `<vendor>/<model>` IDs that
        // may only be indexed under the upstream vendor namespace in `models.dev`.
        if matches!(pid.as_str(), "openrouter" | "github-models")
            && let Some((vendor_raw, submodel)) = base_no_tag.split_once('/')
        {
            let upstream_pid = match vendor_raw.to_ascii_lowercase().as_str() {
                "google" | "gemini" => Some("google"),
                "openai" => Some("openai"),
                "anthropic" => Some("anthropic"),
                "deepseek" | "deepseek-ai" => Some("deepseek"),
                "x-ai" | "xai" => Some("xai"),
                "mistralai" | "mistral" => Some("mistral"),
                "moonshotai" => Some("moonshotai"),
                _ => None,
            };
            if let Some(up_id) = upstream_pid
                && let Some(up_prov) = self.providers.get(up_id)
            {
                if let Some(entry) = up_prov.models.get(submodel) {
                    return Some((pid, entry));
                }
                let sub_lower = submodel.to_ascii_lowercase();
                if let Some((_, entry)) = up_prov.models.iter().find(|(k, e)| {
                    k.eq_ignore_ascii_case(&sub_lower) || e.id.eq_ignore_ascii_case(&sub_lower)
                }) {
                    return Some((pid, entry));
                }
            }
        }

        None
    }
}

fn parse_models_dev_model(key: &str, val: &Value) -> Option<ModelsDevModelEntry> {
    let obj = val.as_object()?;
    let id = obj
        .get("id")
        .and_then(|v| v.as_str())
        .unwrap_or(key)
        .to_string();
    let canonical_model_id = obj
        .get("canonical_model_id")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let name = obj.get("name").and_then(|v| v.as_str()).map(str::to_string);
    let family = obj
        .get("family")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let status = obj
        .get("status")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let attachment = obj.get("attachment").and_then(|v| v.as_bool());
    let reasoning = obj.get("reasoning").and_then(|v| v.as_bool());
    let tool_call = obj.get("tool_call").and_then(|v| v.as_bool());
    let structured_output = obj.get("structured_output").and_then(|v| v.as_bool());
    let temperature = obj.get("temperature").and_then(|v| v.as_bool());
    let interleaved_field = obj
        .get("interleaved")
        .and_then(|v| v.get("field"))
        .and_then(|v| v.as_str())
        .map(str::to_string);

    let mut effort_values = Vec::new();
    let mut budget = None;
    let mut toggle_supported = false;
    if let Some(opts) = obj.get("reasoning_options").and_then(|v| v.as_array()) {
        for item in opts {
            let Some(ty) = item.get("type").and_then(|v| v.as_str()) else {
                continue;
            };
            match ty {
                "effort" => {
                    if let Some(vals) = item.get("values").and_then(|v| v.as_array()) {
                        for v in vals {
                            if let Some(s) = v.as_str() {
                                let trimmed = s.trim();
                                if !trimmed.is_empty()
                                    && !trimmed.eq_ignore_ascii_case("default")
                                    && !trimmed.eq_ignore_ascii_case("auto")
                                {
                                    effort_values.push(trimmed.to_string());
                                }
                            }
                        }
                    }
                }
                "budget_tokens" => {
                    let min = item
                        .get("min")
                        .and_then(|v| v.as_i64())
                        .and_then(|n| i32::try_from(n).ok())
                        .unwrap_or(0);
                    let max = item
                        .get("max")
                        .and_then(|v| v.as_u64())
                        .and_then(|n| u32::try_from(n).ok())
                        .unwrap_or(32_768);
                    budget = Some(BudgetRange {
                        min,
                        max,
                        can_disable: min <= 0,
                    });
                }
                "toggle" => {
                    toggle_supported = true;
                }
                _ => {}
            }
        }
    }

    if toggle_supported && let Some(ref mut b) = budget {
        b.can_disable = true;
    }

    let modalities = ModelModalities {
        input: obj
            .get("modalities")
            .and_then(|m| m.get("input"))
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default(),
        output: obj
            .get("modalities")
            .and_then(|m| m.get("output"))
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default(),
    };

    let limits_obj = obj.get("limit");
    let context_window = limits_obj
        .and_then(|l| l.get("context"))
        .and_then(|v| v.as_u64());
    let max_input_tokens = limits_obj
        .and_then(|l| l.get("input"))
        .and_then(|v| v.as_u64());
    let max_output_tokens = limits_obj
        .and_then(|l| l.get("output"))
        .and_then(|v| v.as_u64());

    let pricing = obj.get("cost").map(|c| ModelPricing {
        input_per_million: c.get("input").and_then(|v| v.as_f64()),
        output_per_million: c.get("output").and_then(|v| v.as_f64()),
        reasoning_per_million: c.get("reasoning").and_then(|v| v.as_f64()),
        cache_read_per_million: c.get("cache_read").and_then(|v| v.as_f64()),
    });

    Some(ModelsDevModelEntry {
        id,
        canonical_model_id,
        name,
        family,
        status,
        attachment,
        reasoning,
        effort_values,
        budget,
        toggle_supported,
        interleaved_field,
        tool_call,
        structured_output,
        temperature,
        modalities,
        context_window,
        max_input_tokens,
        max_output_tokens,
        pricing,
    })
}

#[derive(Default)]
struct GlobalCatalogState {
    cache_dir: Option<PathBuf>,
    catalog: Option<ModelsDevCatalog>,
}

fn global_state() -> &'static RwLock<GlobalCatalogState> {
    static STATE: OnceLock<RwLock<GlobalCatalogState>> = OnceLock::new();
    STATE.get_or_init(|| RwLock::new(GlobalCatalogState::default()))
}

pub fn set_models_dev_cache_dir(dir: &Path) {
    let cache_file = dir.join("models-dev-cache.json");
    let loaded = if cache_file.exists() {
        std::fs::read_to_string(&cache_file)
            .ok()
            .and_then(|raw| serde_json::from_str::<ModelsDevCatalog>(&raw).ok())
    } else {
        None
    };
    let mut g = global_state().write().expect("models.dev catalog lock");
    g.cache_dir = Some(dir.to_path_buf());
    if let Some(cat) = loaded {
        g.catalog = Some(cat);
    }
}

pub fn install_in_memory_models_dev_catalog(catalog: ModelsDevCatalog) {
    let mut g = global_state().write().expect("models.dev catalog lock");
    g.catalog = Some(catalog);
}

pub fn cached_models_dev_snapshot() -> Option<ModelsDevCatalog> {
    global_state()
        .read()
        .expect("models.dev catalog lock")
        .catalog
        .clone()
}

pub fn save_models_dev_catalog_to_dir(
    dir: &Path,
    catalog: &ModelsDevCatalog,
) -> Result<(), std::io::Error> {
    std::fs::create_dir_all(dir)?;
    let target = dir.join("models-dev-cache.json");
    let tmp = dir.join("models-dev-cache.json.tmp");
    let bytes = serde_json::to_vec(catalog).map_err(std::io::Error::other)?;
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(tmp, target)?;
    Ok(())
}

/// Convenience wrapper around `refresh_models_dev_cache_if_needed` with an uncancelled token.
pub async fn ensure_models_dev_cache_fresh(force: bool) -> Result<ModelsDevCatalog, ProviderError> {
    refresh_models_dev_cache_if_needed(force, CancellationToken::new()).await
}

/// Fetches `https://models.dev/api.json` when missing or stale (or when `force` is true),
/// persists a compact indexed cache in `<cache_dir>/models-dev-cache.json`, and falls back cleanly
/// to the last valid cached catalog on offline/network errors.
pub async fn refresh_models_dev_cache_if_needed(
    force: bool,
    cancel: CancellationToken,
) -> Result<ModelsDevCatalog, ProviderError> {
    let now = chrono::Utc::now().timestamp();
    let (existing, cache_dir) = {
        let g = global_state().read().expect("models.dev catalog lock");
        (g.catalog.clone(), g.cache_dir.clone())
    };
    if !force
        && let Some(ref cat) = existing
        && cat.is_fresh(now)
    {
        return Ok(cat.clone());
    }

    let client = reqwest::Client::builder()
        .user_agent(format!("Soteria/{}", env!("CARGO_PKG_VERSION")))
        .timeout(std::time::Duration::from_secs(12))
        .build()
        .map_err(|e| ProviderError::Transport(e.to_string()))?;
    let fetch_res = tokio::select! {
        _ = cancel.cancelled() => return Err(ProviderError::Cancelled),
        res = client.get(MODELS_DEV_API_URL).send() => res,
    };

    let resp = match fetch_res {
        Ok(r) if r.status().is_success() => r,
        Ok(r) => {
            if let Some(cat) = existing {
                return Ok(cat);
            }
            return Err(ProviderError::Http {
                status: r.status().as_u16(),
                message: "Models.dev catalog fetch failed".into(),
            });
        }
        Err(e) => {
            if let Some(cat) = existing {
                return Ok(cat);
            }
            return Err(ProviderError::Transport(format!(
                "Models.dev catalog fetch failed: {e}"
            )));
        }
    };

    if let Some(len) = resp.content_length()
        && len as usize > MODELS_DEV_MAX_DOWNLOAD_BYTES
    {
        if let Some(cat) = existing {
            return Ok(cat);
        }
        return Err(ProviderError::Protocol(
            "Models.dev catalog exceeded maximum size limit".into(),
        ));
    }

    let body = match tokio::select! {
        _ = cancel.cancelled() => return Err(ProviderError::Cancelled),
        b = resp.text() => b,
    } {
        Ok(t) => t,
        Err(e) => {
            if let Some(cat) = existing {
                return Ok(cat);
            }
            return Err(ProviderError::Transport(e.to_string()));
        }
    };

    let catalog = match ModelsDevCatalog::from_api_json_str(&body, now) {
        Ok(c) => c,
        Err(err) => {
            if let Some(cat) = existing {
                return Ok(cat);
            }
            return Err(ProviderError::Protocol(err));
        }
    };

    if let Some(dir) = cache_dir.as_deref() {
        let _ = save_models_dev_catalog_to_dir(dir, &catalog);
    }
    let mut g = global_state().write().expect("models.dev catalog lock");
    g.catalog = Some(catalog.clone());
    Ok(catalog)
}

#[derive(Debug, Clone)]
pub struct CapabilityResolveInput<'a> {
    pub kind: ProviderKind,
    pub endpoint: Option<&'a str>,
    pub model_id: &'a str,
    pub native_discovered: Option<&'a DiscoveredModel>,
    pub user_context_cap: Option<u64>,
    pub user_wire_override: ReasoningWireOverride,
    pub probe_capabilities: Option<&'a ModelCapabilities>,
    pub catalog: Option<&'a ModelsDevCatalog>,
}

impl Default for CapabilityResolveInput<'_> {
    fn default() -> Self {
        Self {
            kind: ProviderKind::DeterministicOnly,
            endpoint: None,
            model_id: "",
            native_discovered: None,
            user_context_cap: None,
            user_wire_override: ReasoningWireOverride::Auto,
            probe_capabilities: None,
            catalog: None,
        }
    }
}

/// Authoritative multi-source capability merger:
/// 1. Compatibility mappings (baseline when known)
/// 2. Provider-specific Models.dev catalog entry (`(kind, endpoint, model_id)`)
/// 3. Live native endpoint metadata (`DiscoveredModel`)
/// 4. Controlled probe diagnostics
/// 5. Explicit user overrides (`user_context_cap`, `user_wire_override`)
pub fn resolve_model_capabilities(input: CapabilityResolveInput<'_>) -> ResolvedModelInfo {
    let owned_snapshot = if input.catalog.is_none() {
        cached_models_dev_snapshot()
    } else {
        None
    };
    let catalog = input.catalog.or(owned_snapshot.as_ref());

    let mut info = ResolvedModelInfo {
        id: input.model_id.to_string(),
        canonical_id: None,
        name: None,
        family: None,
        status: None,
        provider_kind: input.provider_kind_norm(),
        endpoint: input.endpoint.map(str::to_string),
        models_dev_provider_id: None,
        category: ModelCategory::Unknown,
        capabilities: ModelCapabilities::default(),
        structured_output: None,
        attachment: None,
        modalities: ModelModalities::default(),
        limits: ModelLimits::default(),
        reasoning: ResolvedReasoningProfile::default(),
        sampling: ResolvedSamplingProfile::default(),
        pricing: None,
        provenances: Vec::new(),
        conflicts: Vec::new(),
    };

    // 1. Compatibility fallback for known first-party routes (NVIDIA, OpenAI, Gemini, Anthropic)
    if let Some((cat, caps, src)) =
        first_party_catalog_fallback(input.kind, input.endpoint, input.model_id)
    {
        info.category = cat;
        info.capabilities = caps;
        info.provenances.push(CapabilityProvenance {
            source: CapabilitySourceKind::CompatibilityMapping,
            detail: src.into(),
            fetched_at_unix: None,
        });
    }
    let md_match = catalog.and_then(|cat| {
        cat.lookup(input.kind, input.endpoint, input.model_id)
            .map(|(pid, md)| (cat.fetched_at_unix, pid, md))
    });

    let compat_reasoning = ReasoningCapability::for_model_with_override(
        input.kind,
        input.endpoint,
        input.model_id,
        ReasoningWireOverride::Auto,
    );
    match compat_reasoning {
        ReasoningCapability::Vendor { wire, .. } | ReasoningCapability::EffortMask { wire, .. } => {
            info.reasoning.wire_hint = Some(wire);
        }
        _ => {}
    }

    // Only use offline compatibility reasoning fallbacks when `models.dev` has no entry for this model.
    if md_match.is_none() && compat_reasoning != ReasoningCapability::Unavailable {
        info.reasoning.supported = Some(true);
        if info.capabilities.reasoning.is_none() {
            info.capabilities.reasoning = Some(true);
        }
        match compat_reasoning {
            ReasoningCapability::Vendor { levels, .. }
            | ReasoningCapability::Effort(levels)
            | ReasoningCapability::ThinkingLevel(levels) => {
                info.reasoning.effort_values = levels.iter().map(|s| (*s).into()).collect();
            }
            ReasoningCapability::Budget { min, max, disable } => {
                info.reasoning.budget = Some(BudgetRange {
                    min: min as i32,
                    max,
                    can_disable: disable,
                });
            }
            ReasoningCapability::EffortMask { .. }
            | ReasoningCapability::ThinkingLevelMask(_)
            | ReasoningCapability::Unavailable => {}
        }
    }

    // 2. Provider-specific Models.dev catalog entry
    if let Some((fetched_at_unix, pid, md)) = md_match {
        info.models_dev_provider_id = Some(pid.clone());
        info.canonical_id = md.canonical_model_id.clone();
        info.name = md.name.clone();
        info.family = md.family.clone();
        info.status = md.status.clone();
        info.attachment = md.attachment;
        info.structured_output = md.structured_output;
        info.sampling.temperature = md.temperature;
        info.pricing = md.pricing.clone();
        if !md.modalities.input.is_empty() || !md.modalities.output.is_empty() {
            info.modalities = md.modalities.clone();
        }
        let has_image_in = md.modalities.input.iter().any(|m| m == "image");
        let has_text_out = md.modalities.output.iter().any(|m| m == "text");
        let has_image_out = md.modalities.output.iter().any(|m| m == "image");
        let has_audio_out = md.modalities.output.iter().any(|m| m == "audio");
        if has_text_out || md.tool_call.is_some() || md.reasoning.is_some() {
            if info.category == ModelCategory::Unknown || has_text_out {
                info.category = if md.modalities.output.is_empty() || has_text_out {
                    ModelCategory::Chat
                } else {
                    ModelCategory::Unknown
                };
            }
            if has_text_out {
                info.capabilities.chat = Some(true);
            }
        } else if has_image_out && info.category == ModelCategory::Unknown {
            info.category = ModelCategory::Image;
        } else if has_audio_out && info.category == ModelCategory::Unknown {
            info.category = ModelCategory::Audio;
        }
        if let Some(r) = md.reasoning {
            if let Some(prev_r) = info.capabilities.reasoning
                && prev_r != r
            {
                info.conflicts.push(CapabilityConflict {
                    field: "reasoning".into(),
                    source_a: "compat-mapping".into(),
                    value_a: prev_r.to_string(),
                    source_b: format!("models.dev:{pid}"),
                    value_b: r.to_string(),
                });
            }
            info.capabilities.reasoning = Some(r);
            info.reasoning.supported = Some(r);
        }
        if !md.modalities.input.is_empty() {
            if let Some(prev_v) = info.capabilities.vision
                && prev_v != has_image_in
            {
                info.conflicts.push(CapabilityConflict {
                    field: "vision".into(),
                    source_a: "compat-mapping".into(),
                    value_a: prev_v.to_string(),
                    source_b: format!("models.dev:{pid}"),
                    value_b: has_image_in.to_string(),
                });
            }
            info.capabilities.vision = Some(has_image_in);
        }
        if let Some(t) = md.tool_call {
            info.capabilities.tools = Some(t);
        }
        if !md.effort_values.is_empty() {
            info.reasoning.effort_values = md.effort_values.clone();
        }
        if let Some(b) = md.budget {
            info.reasoning.budget = Some(b);
        }
        info.reasoning.toggle_supported |= md.toggle_supported;
        if let Some(ref field) = md.interleaved_field {
            info.reasoning.interleaved_field = Some(field.clone());
        }
        if md.context_window.is_some()
            || md.max_input_tokens.is_some()
            || md.max_output_tokens.is_some()
        {
            info.limits.context_window = md.context_window;
            info.limits.max_input_tokens = md.max_input_tokens;
            info.limits.max_output_tokens = md.max_output_tokens;
            info.limits.source_label = format!("models.dev ({pid})");
        }
        info.provenances.push(CapabilityProvenance {
            source: CapabilitySourceKind::ModelsDevCatalog,
            detail: format!("models.dev provider `{pid}`"),
            fetched_at_unix: Some(fetched_at_unix),
        });
    }

    // 3. Native provider catalog metadata (from `/v1/models` etc.)
    // Skip synthesized local compatibility fallbacks (`*-catalog`) so they never overwrite Models.dev.
    if let Some(native) = input.native_discovered
        && !matches!(
            native.metadata_source,
            "nvidia-nim-catalog" | "openai-catalog"
        )
    {
        if native.category != ModelCategory::Unknown {
            info.category = native.category;
        }
        if let Some(cw) = native.context_window {
            if let Some(md_cw) = info.limits.context_window
                && md_cw != cw
            {
                info.conflicts.push(CapabilityConflict {
                    field: "context_window".into(),
                    source_a: info.limits.source_label.clone(),
                    value_a: md_cw.to_string(),
                    source_b: format!("native:{}", native.metadata_source),
                    value_b: cw.to_string(),
                });
            }
            info.limits.context_window = Some(cw);
            info.limits.source_label = format!("native ({})", native.metadata_source);
        }
        if let Some(r) = native.capabilities.reasoning {
            if let Some(prev) = info.capabilities.reasoning
                && prev != r
            {
                info.conflicts.push(CapabilityConflict {
                    field: "reasoning".into(),
                    source_a: "models.dev".into(),
                    value_a: prev.to_string(),
                    source_b: format!("native:{}", native.metadata_source),
                    value_b: r.to_string(),
                });
            }
            info.capabilities.reasoning = Some(r);
            info.reasoning.supported = Some(r);
        }
        if let Some(v) = native.capabilities.vision {
            if let Some(prev) = info.capabilities.vision
                && prev != v
            {
                info.conflicts.push(CapabilityConflict {
                    field: "vision".into(),
                    source_a: "models.dev".into(),
                    value_a: prev.to_string(),
                    source_b: format!("native:{}", native.metadata_source),
                    value_b: v.to_string(),
                });
            }
            info.capabilities.vision = Some(v);
        }
        if let Some(t) = native.capabilities.tools {
            info.capabilities.tools = Some(t);
        }
        if let Some(c) = native.capabilities.chat {
            info.capabilities.chat = Some(c);
        }
        info.provenances.push(CapabilityProvenance {
            source: CapabilitySourceKind::NativeEndpoint,
            detail: native.metadata_source.into(),
            fetched_at_unix: None,
        });
    }

    // 4. Controlled probe diagnostics (authoritative runtime observation)
    if let Some(probe) = input.probe_capabilities {
        if let Some(v) = probe.vision {
            info.capabilities.vision = Some(v);
        }
        if let Some(r) = probe.reasoning {
            info.capabilities.reasoning = Some(r);
            info.reasoning.supported = Some(r);
        }
        if let Some(t) = probe.tools {
            info.capabilities.tools = Some(t);
        }
        info.provenances.push(CapabilityProvenance {
            source: CapabilitySourceKind::ProbeDiagnostic,
            detail: "controlled-probe".into(),
            fetched_at_unix: Some(chrono::Utc::now().timestamp()),
        });
    }

    // 5. Compute effective context window & apply explicit user caps/overrides
    info.limits.user_context_cap = input.user_context_cap;
    info.limits.effective_context_window =
        match (info.limits.context_window, input.user_context_cap) {
            (Some(pub_cw), Some(cap)) => Some(pub_cw.min(cap)),
            (Some(pub_cw), None) => Some(pub_cw),
            (None, Some(cap)) => Some(cap),
            (None, None) => None,
        };
    if info.limits.source_label.is_empty() {
        info.limits.source_label = "unknown (fallback budgeting active)".into();
    }
    if input.user_wire_override != ReasoningWireOverride::Auto {
        info.provenances.push(CapabilityProvenance {
            source: CapabilitySourceKind::UserOverride,
            detail: format!("wire={}", input.user_wire_override.as_str()),
            fetched_at_unix: None,
        });
    }
    info.reasoning.support_status = Some(info.effective_support_status(input.user_wire_override));
    info
}

impl<'a> CapabilityResolveInput<'a> {
    fn provider_kind_norm(&self) -> ProviderKind {
        self.kind
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE_CATALOG: &str = r#"{
      "nvidia": {
        "id": "nvidia",
        "name": "Nvidia",
        "api": "https://integrate.api.nvidia.com/v1",
        "models": {
          "stepfun-ai/step-5-preview": {
            "id": "stepfun-ai/step-5-preview",
            "name": "Step 5 Preview",
            "family": "step",
            "attachment": true,
            "reasoning": true,
            "reasoning_options": [
              { "type": "effort", "values": ["none", "minimal", "low", "medium", "high", "xhigh", "max"] }
            ],
            "tool_call": true,
            "interleaved": { "field": "reasoning_content" },
            "structured_output": false,
            "temperature": true,
            "modalities": { "input": ["text", "image"], "output": ["text"] },
            "limit": { "context": 1048576, "input": 1048576, "output": 1048576 },
            "cost": { "input": 0, "output": 0 },
            "canonical_model_id": "stepfun/step-5-preview"
          }
        }
      },
      "other-host": {
        "id": "other-host",
        "name": "Other Host",
        "api": "https://api.other-host.example/v1",
        "models": {
          "stepfun-ai/step-5-preview": {
            "id": "stepfun-ai/step-5-preview",
            "reasoning": false,
            "modalities": { "input": ["text"], "output": ["text"] },
            "limit": { "context": 65536 }
          }
        }
      }
    }"#;

    #[test]
    fn resolves_nvidia_step5_from_models_dev_without_cross_host_bleed() {
        let cat = ModelsDevCatalog::from_api_json_str(FIXTURE_CATALOG, 1_700_000_000).unwrap();

        let step5 = resolve_model_capabilities(CapabilityResolveInput {
            kind: ProviderKind::OpenAiCompatible,
            endpoint: Some("https://integrate.api.nvidia.com/v1"),
            model_id: "stepfun-ai/step-5-preview",
            catalog: Some(&cat),
            ..Default::default()
        });
        assert_eq!(step5.models_dev_provider_id.as_deref(), Some("nvidia"));
        assert_eq!(
            step5.canonical_id.as_deref(),
            Some("stepfun/step-5-preview")
        );
        assert_eq!(step5.family.as_deref(), Some("step"));
        assert_eq!(step5.capabilities.reasoning, Some(true));
        assert_eq!(step5.capabilities.vision, Some(true));
        assert_eq!(step5.capabilities.tools, Some(true));
        assert_eq!(step5.structured_output, Some(false));
        assert_eq!(
            step5.reasoning.interleaved_field.as_deref(),
            Some("reasoning_content")
        );
        assert_eq!(
            step5.reasoning.effort_values,
            vec!["none", "minimal", "low", "medium", "high", "xhigh", "max"]
        );
        assert_eq!(step5.limits.context_window, Some(1_048_576));
        assert_eq!(step5.limits.max_input_tokens, Some(1_048_576));
        assert_eq!(step5.limits.max_output_tokens, Some(1_048_576));

        let cap = step5.to_reasoning_capability(ReasoningWireOverride::Auto);
        assert_eq!(
            cap.choices(),
            vec![
                "default", "none", "minimal", "low", "medium", "high", "xhigh", "max"
            ]
        );

        // Other hosting provider gets its own distinct limits & capabilities
        let other = resolve_model_capabilities(CapabilityResolveInput {
            kind: ProviderKind::OpenAiCompatible,
            endpoint: Some("https://api.other-host.example/v1"),
            model_id: "stepfun-ai/step-5-preview",
            catalog: Some(&cat),
            ..Default::default()
        });
        assert_eq!(other.models_dev_provider_id.as_deref(), Some("other-host"));
        assert_eq!(other.capabilities.reasoning, Some(false));
        assert_eq!(other.capabilities.vision, Some(false));
        assert_eq!(other.limits.context_window, Some(65_536));

        // Unknown custom endpoint never borrows capabilities from nvidia or other-host
        let unknown = resolve_model_capabilities(CapabilityResolveInput {
            kind: ProviderKind::OpenAiCompatible,
            endpoint: Some("https://my-private-vllm.internal/v1"),
            model_id: "stepfun-ai/step-5-preview",
            catalog: Some(&cat),
            ..Default::default()
        });
        assert!(unknown.models_dev_provider_id.is_none());
        assert_eq!(unknown.limits.context_window, None);
        assert_eq!(unknown.capabilities.vision, None);
    }

    #[test]
    fn detects_conflicts_and_persists_offline_cache_roundtrip() {
        let dir = std::env::temp_dir().join(format!("soteria-md-{}", uuid::Uuid::new_v4()));
        let cat = ModelsDevCatalog::from_api_json_str(FIXTURE_CATALOG, 1_700_000_000).unwrap();
        save_models_dev_catalog_to_dir(&dir, &cat).unwrap();
        set_models_dev_cache_dir(&dir);
        let reloaded = cached_models_dev_snapshot().expect("cache loaded from disk");
        assert!(reloaded.providers.contains_key("nvidia"));

        let native = DiscoveredModel {
            id: "stepfun-ai/step-5-preview".into(),
            provider: ProviderKind::OpenAiCompatible,
            category: ModelCategory::Chat,
            capabilities: ModelCapabilities {
                chat: Some(true),
                reasoning: Some(false),
                vision: Some(true),
                tools: Some(true),
            },
            context_window: Some(131_072),
            reasoning_support: ReasoningSupportStatus::Unsupported,
            metadata_source: "custom-endpoint-models",
        };
        let merged = resolve_model_capabilities(CapabilityResolveInput {
            kind: ProviderKind::OpenAiCompatible,
            endpoint: Some("https://integrate.api.nvidia.com/v1"),
            model_id: "stepfun-ai/step-5-preview",
            native_discovered: Some(&native),
            catalog: Some(&reloaded),
            user_context_cap: Some(500_000),
            ..Default::default()
        });
        assert!(merged.conflicts.iter().any(|c| c.field == "context_window"));
        assert!(merged.conflicts.iter().any(|c| c.field == "reasoning"));
        assert_eq!(merged.limits.context_window, Some(131_072));
        assert_eq!(merged.limits.effective_context_window, Some(131_072));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fallback_catalog_never_downgrades_models_dev_vision_or_reasoning() {
        let cat = ModelsDevCatalog::from_api_json_str(FIXTURE_CATALOG, 1_700_000_000).unwrap();
        let fallback = DiscoveredModel {
            id: "stepfun-ai/step-5-preview".into(),
            provider: ProviderKind::OpenAiCompatible,
            category: ModelCategory::Chat,
            capabilities: ModelCapabilities {
                chat: Some(true),
                reasoning: Some(false),
                vision: Some(false),
                tools: Some(true),
            },
            context_window: Some(131_072),
            reasoning_support: ReasoningSupportStatus::Unsupported,
            metadata_source: "nvidia-nim-catalog",
        };
        let resolved = resolve_model_capabilities(CapabilityResolveInput {
            kind: ProviderKind::OpenAiCompatible,
            endpoint: Some("https://integrate.api.nvidia.com/v1"),
            model_id: "stepfun-ai/step-5-preview",
            native_discovered: Some(&fallback),
            catalog: Some(&cat),
            ..Default::default()
        });
        assert_eq!(resolved.capabilities.vision, Some(true));
        assert_eq!(resolved.capabilities.reasoning, Some(true));
        assert_eq!(resolved.limits.context_window, Some(1_048_576));
    }
}
