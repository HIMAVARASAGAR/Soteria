//! Reasoning controls qualified for each native transport and model.
use crate::ProviderKind;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReasoningSupportStatus {
    Supported,
    Unsupported,
    Unknown,
    ProviderControlled,
}

impl ReasoningSupportStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Supported => "supported",
            Self::Unsupported => "unsupported",
            Self::Unknown => "unknown",
            Self::ProviderControlled => "provider-controlled",
        }
    }
}

/// Hermes-aligned ordered effort ladder from lowest (disabled) to highest.
pub const EFFORT_LADDER: &[&str] = &[
    "none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra",
];

/// Canonical user-facing effort choices including provider/route default (`default`).
pub const CANONICAL_EFFORT_CHOICES: &[&str] = &[
    "default", "none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ReasoningWireOverride {
    #[default]
    Auto,
    OpenAiEffort,
    NvidiaNemotron,
    OpenRouterEffort,
    QwenChatTemplate,
    AnthropicBudget,
    Disabled,
}

impl ReasoningWireOverride {
    pub const ALL: &'static [Self] = &[
        Self::Auto,
        Self::OpenAiEffort,
        Self::NvidiaNemotron,
        Self::OpenRouterEffort,
        Self::QwenChatTemplate,
        Self::AnthropicBudget,
        Self::Disabled,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::OpenAiEffort => "openai-effort",
            Self::NvidiaNemotron => "nvidia-nemotron",
            Self::OpenRouterEffort => "openrouter-effort",
            Self::QwenChatTemplate => "qwen-chat-template",
            Self::AnthropicBudget => "anthropic-budget",
            Self::Disabled => "disabled",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "auto (route default)",
            Self::OpenAiEffort => "openai reasoning_effort",
            Self::NvidiaNemotron => "nvidia chat_template_kwargs",
            Self::OpenRouterEffort => "openrouter reasoning.effort",
            Self::QwenChatTemplate => "chat_template enable_thinking",
            Self::AnthropicBudget => "anthropic thinking.budget_tokens",
            Self::Disabled => "disabled",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "auto" | "default" | "" => Some(Self::Auto),
            "openai" | "openai-effort" | "reasoning_effort" => Some(Self::OpenAiEffort),
            "nvidia" | "nvidia-nemotron" | "nemotron" | "chat_template_kwargs" => {
                Some(Self::NvidiaNemotron)
            }
            "openrouter" | "openrouter-effort" => Some(Self::OpenRouterEffort),
            "qwen" | "qwen-chat-template" | "enable_thinking" => Some(Self::QwenChatTemplate),
            "anthropic" | "anthropic-budget" | "budget" => Some(Self::AnthropicBudget),
            "disabled" | "off" | "none" => Some(Self::Disabled),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VendorReasoningWire {
    OpenAiEffort,
    NvidiaChatTemplate,
    OpenRouterEffort,
    EnableThinking,
    DeepSeekThinking,
    AnthropicAdaptiveEffort,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReasoningCapability {
    #[default]
    Unavailable,
    Effort(&'static [&'static str]),
    Vendor {
        wire: VendorReasoningWire,
        levels: &'static [&'static str],
    },
    /// Bitmask over `EFFORT_LADDER` (`0..8`) for dynamically discovered Models.dev / catalog subsets.
    EffortMask {
        wire: VendorReasoningWire,
        mask: u8,
    },
    /// Bitmask over `EFFORT_LADDER` (`0..8`) for dynamically discovered Gemini `thinkingLevel` subsets.
    ThinkingLevelMask(u8),
    Budget {
        min: u32,
        max: u32,
        disable: bool,
    },
    ThinkingLevel(&'static [&'static str]),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Reasoning {
    #[default]
    Default,
    Effort(&'static str),
    Budget(i32),
}

pub fn canonical_effort_alias(input: &str) -> &str {
    match input.trim().to_ascii_lowercase().as_str() {
        "auto" | "unset" | "default" => "default",
        "off" | "false" | "disable" | "disabled" | "none" => "none",
        "min" | "minimal" => "minimal",
        "lo" | "low" => "low",
        "med" | "medium" => "medium",
        "hi" | "high" => "high",
        "xhigh" | "extra_high" | "extra-high" | "extrahigh" => "xhigh",
        "max" => "max",
        "ultra" => "ultra",
        _ => "",
    }
}

pub fn canonical_static_effort(input: &str) -> Option<&'static str> {
    let norm = canonical_effort_alias(input);
    EFFORT_LADDER.iter().copied().find(|&e| e == norm)
}

/// Hermes-semantics effort clamping:
/// - `"default"` -> `None` (omit wire parameter so route uses its native default).
/// - `"none"` stays `"none"` only when supported (never silently upgraded).
/// - Otherwise verbatim if supported, else `overrides` if mapped, else nearest weaker
///   supported enabled level (`"none"` excluded), else lowest supported enabled level.
pub fn clamp_effort(
    requested: &str,
    supported: &[&str],
    overrides: &[(&str, &str)],
) -> Option<&'static str> {
    let norm = canonical_effort_alias(requested);
    if norm.is_empty() || norm == "default" {
        return None;
    }
    if norm == "none" {
        return supported.contains(&"none").then_some("none");
    }
    if let Some(&exact) = supported.iter().find(|&&s| s == norm) {
        return EFFORT_LADDER.iter().copied().find(|&e| e == exact);
    }
    if let Some(&(_, mapped)) = overrides.iter().find(|&&(from, _)| from == norm)
        && supported.contains(&mapped)
    {
        return EFFORT_LADDER.iter().copied().find(|&e| e == mapped);
    }
    let req_idx = EFFORT_LADDER.iter().position(|&e| e == norm)?;
    // Walk down strictly within enabled levels (index >= 1, skipping "none").
    for idx in (1..req_idx).rev() {
        let candidate = EFFORT_LADDER[idx];
        if supported.contains(&candidate) {
            return Some(candidate);
        }
    }
    // Requested is weaker than every enabled supported level -> weakest supported enabled level.
    EFFORT_LADDER[1..]
        .iter()
        .find(|&&candidate| supported.contains(&candidate))
        .copied()
        .map(|v| v as _)
}

pub fn effort_display_label(requested: &str, effective: Option<&str>) -> String {
    let norm = canonical_effort_alias(requested);
    if norm == "default" || norm.is_empty() {
        return "default".to_string();
    }
    match effective {
        Some(eff) if eff == norm => eff.to_string(),
        Some(eff) => format!("{norm} -> {eff} (clamped)"),
        None => format!("{norm} (unsupported/omitted)"),
    }
}

impl ReasoningCapability {
    pub fn support_status(
        kind: ProviderKind,
        endpoint: Option<&str>,
        model: &str,
    ) -> ReasoningSupportStatus {
        Self::support_status_with_override(kind, endpoint, model, ReasoningWireOverride::Auto)
    }

    pub fn support_status_with_override(
        kind: ProviderKind,
        endpoint: Option<&str>,
        model: &str,
        override_mode: ReasoningWireOverride,
    ) -> ReasoningSupportStatus {
        if override_mode == ReasoningWireOverride::Disabled {
            return ReasoningSupportStatus::Unsupported;
        }
        if Self::for_model_with_override(kind, endpoint, model, override_mode) != Self::Unavailable
        {
            return ReasoningSupportStatus::Supported;
        }
        let lower = model.to_ascii_lowercase();
        let ep = endpoint.map(|s| s.trim_end_matches('/'));
        match (kind, ep) {
            (ProviderKind::DeterministicOnly, _) => ReasoningSupportStatus::Unsupported,
            (ProviderKind::OpenAiCompatible, Some("https://api.openai.com/v1")) => {
                if lower.starts_with("gpt-4")
                    || lower.starts_with("gpt-3.5")
                    || lower.contains("embedding")
                    || lower.contains("whisper")
                    || lower.contains("tts")
                    || lower.contains("dall-e")
                    || lower.contains("moderation")
                {
                    ReasoningSupportStatus::Unsupported
                } else {
                    ReasoningSupportStatus::Unknown
                }
            }
            (ProviderKind::Gemini, ep_opt)
                if ep_opt.is_none_or(|u| u.contains("generativelanguage.googleapis.com")) =>
            {
                if lower.starts_with("gemini-1.")
                    || lower.starts_with("gemini-2.0")
                    || lower.contains("embedding")
                    || lower.contains("imagen")
                    || lower.contains("veo")
                {
                    ReasoningSupportStatus::Unsupported
                } else {
                    ReasoningSupportStatus::Unknown
                }
            }
            (ProviderKind::Anthropic, _) => {
                if lower.starts_with("claude-3-5")
                    || lower.starts_with("claude-3-haiku")
                    || lower.starts_with("claude-3-sonnet")
                    || lower.starts_with("claude-3-opus")
                {
                    ReasoningSupportStatus::Unsupported
                } else {
                    ReasoningSupportStatus::Unknown
                }
            }
            (ProviderKind::OpenAiCompatible, Some(url)) if url.contains("nvidia.com") => {
                ReasoningSupportStatus::ProviderControlled
            }
            (
                ProviderKind::OpenAiCompatible
                | ProviderKind::Ollama
                | ProviderKind::GitHubModels
                | ProviderKind::Mistral,
                _,
            ) => ReasoningSupportStatus::Unknown,
            _ => ReasoningSupportStatus::Unknown,
        }
    }

    pub fn for_model(kind: ProviderKind, endpoint: Option<&str>, model: &str) -> Self {
        Self::for_model_with_override(kind, endpoint, model, ReasoningWireOverride::Auto)
    }

    pub fn for_model_with_override(
        kind: ProviderKind,
        endpoint: Option<&str>,
        model: &str,
        override_mode: ReasoningWireOverride,
    ) -> Self {
        match override_mode {
            ReasoningWireOverride::OpenAiEffort => {
                return Self::Vendor {
                    wire: VendorReasoningWire::OpenAiEffort,
                    levels: &["none", "minimal", "low", "medium", "high", "xhigh", "max"],
                };
            }
            ReasoningWireOverride::NvidiaNemotron => {
                return Self::Vendor {
                    wire: VendorReasoningWire::NvidiaChatTemplate,
                    levels: &["none", "minimal", "low", "medium", "high"],
                };
            }
            ReasoningWireOverride::OpenRouterEffort => {
                return Self::Vendor {
                    wire: VendorReasoningWire::OpenRouterEffort,
                    levels: &["none", "minimal", "low", "medium", "high", "xhigh"],
                };
            }
            ReasoningWireOverride::QwenChatTemplate => {
                return Self::Vendor {
                    wire: VendorReasoningWire::EnableThinking,
                    levels: &["none", "high"],
                };
            }
            ReasoningWireOverride::AnthropicBudget => {
                return Self::Budget {
                    min: 1024,
                    max: 32768,
                    disable: true,
                };
            }
            ReasoningWireOverride::Disabled => return Self::Unavailable,
            ReasoningWireOverride::Auto => {}
        }

        // Minimal offline wire-format baselines used ONLY when `https://models.dev/api.json`
        // has no catalog entry for `(kind, endpoint, model)` (e.g. air-gapped tests).
        // Per-model discrete thinking levels are sourced dynamically from `models.dev/api.json`.
        let ep = endpoint.map(|s| s.trim_end_matches('/'));
        let lower = model.to_ascii_lowercase();
        match (kind, ep, model) {
            (
                ProviderKind::OpenAiCompatible,
                Some("https://api.openai.com/v1"),
                "o1" | "o1-2024-12-17" | "o3" | "o3-2025-04-16" | "o3-pro" | "o4-mini"
                | "o4-mini-2025-04-16" | "o3-mini" | "o3-mini-2025-01-31",
            ) => Self::Effort(&["low", "medium", "high"]),
            (ProviderKind::OpenAiCompatible, Some(url), _)
                if url.contains("integrate.api.nvidia.com") || url.contains("nvidia.com") =>
            {
                if lower.contains("nemotron-3-ultra")
                    || lower.contains("nemotron-3-super")
                    || lower.contains("nemotron-3.5")
                    || lower.contains("nemotron-3-nano")
                {
                    Self::Vendor {
                        wire: VendorReasoningWire::NvidiaChatTemplate,
                        levels: &["none", "minimal", "low", "medium", "high"],
                    }
                } else if lower.contains("qwen3")
                    || lower.contains("deepseek-r1")
                    || lower.contains("deepseek-v3.1")
                {
                    Self::Vendor {
                        wire: VendorReasoningWire::EnableThinking,
                        levels: &["none", "high"],
                    }
                } else {
                    Self::Unavailable
                }
            }
            (ProviderKind::OpenAiCompatible, Some(url), _) if url.contains("openrouter.ai") => {
                Self::Vendor {
                    wire: VendorReasoningWire::OpenRouterEffort,
                    levels: &["none", "minimal", "low", "medium", "high", "xhigh"],
                }
            }
            (ProviderKind::OpenAiCompatible, Some(url), _)
                if url.contains("api.deepseek.com") && lower.contains("reasoner") =>
            {
                Self::Vendor {
                    wire: VendorReasoningWire::DeepSeekThinking,
                    levels: &["none", "high"],
                }
            }
            (ProviderKind::Gemini, ep_opt, _)
                if ep_opt.is_none_or(|u| u.contains("generativelanguage.googleapis.com")) =>
            {
                let bare = lower.strip_prefix("models/").unwrap_or(lower.as_str());
                match bare {
                    "gemini-2.5-flash" => Self::Budget {
                        min: 1,
                        max: 24576,
                        disable: true,
                    },
                    "gemini-2.5-flash-lite" => Self::Budget {
                        min: 512,
                        max: 24576,
                        disable: true,
                    },
                    "gemini-2.5-pro" => Self::Budget {
                        min: 128,
                        max: 32768,
                        disable: false,
                    },
                    _ => Self::Unavailable,
                }
            }
            (ProviderKind::Anthropic, _, _) if lower.starts_with("claude-3-7-sonnet") => {
                Self::Budget {
                    min: 1024,
                    max: 32768,
                    disable: true,
                }
            }
            _ => Self::Unavailable,
        }
    }

    pub fn for_model_resolved(
        kind: ProviderKind,
        endpoint: Option<&str>,
        model: &str,
        override_mode: ReasoningWireOverride,
    ) -> Self {
        let info = crate::capabilities::resolve_model_capabilities(
            crate::capabilities::CapabilityResolveInput {
                kind,
                endpoint,
                model_id: model,
                user_wire_override: override_mode,
                ..Default::default()
            },
        );
        info.to_reasoning_capability(override_mode)
    }

    pub fn supports_effort_picker(self) -> bool {
        matches!(
            self,
            Self::Effort(_)
                | Self::Vendor { .. }
                | Self::EffortMask { .. }
                | Self::ThinkingLevel(_)
                | Self::ThinkingLevelMask(_)
        )
    }

    pub fn uses_max_completion_tokens(self) -> bool {
        matches!(self, Self::Effort(_))
            || matches!(
                self,
                Self::EffortMask {
                    wire: VendorReasoningWire::OpenAiEffort,
                    ..
                }
            )
    }

    pub fn supported_levels(self) -> &'static [&'static str] {
        match self {
            Self::Effort(levels) | Self::Vendor { levels, .. } | Self::ThinkingLevel(levels) => {
                levels
            }
            Self::EffortMask { .. }
            | Self::ThinkingLevelMask(_)
            | Self::Budget { .. }
            | Self::Unavailable => &[],
        }
    }

    /// Discrete thinking-level ticks for UI effort sliders, preserving `"none"` when the
    /// upstream catalog advertises an explicit off/toggle tier and returning `[]` for
    /// non-reasoning or budget-only models.
    pub fn slider_efforts(self) -> Vec<&'static str> {
        match self {
            Self::Effort(levels) | Self::Vendor { levels, .. } | Self::ThinkingLevel(levels) => {
                levels.to_vec()
            }
            Self::EffortMask { mask, .. } | Self::ThinkingLevelMask(mask) => {
                Self::mask_levels(mask)
            }
            Self::Budget { .. } | Self::Unavailable => Vec::new(),
        }
    }

    fn mask_levels(mask: u8) -> Vec<&'static str> {
        EFFORT_LADDER
            .iter()
            .enumerate()
            .filter_map(|(i, &lvl)| ((mask & (1u8 << i)) != 0).then_some(lvl))
            .collect()
    }

    pub fn choices(self) -> Vec<&'static str> {
        let mut values = vec!["default"];
        match self {
            Self::Effort(levels) | Self::ThinkingLevel(levels) => {
                values[0] = "auto";
                values.extend_from_slice(levels);
            }
            Self::ThinkingLevelMask(mask) => {
                values[0] = "auto";
                values.extend(Self::mask_levels(mask));
            }
            Self::Vendor { levels, .. } => {
                values.extend_from_slice(levels);
            }
            Self::EffortMask { mask, .. } => {
                values.extend(Self::mask_levels(mask));
            }
            Self::Budget { disable, .. } => {
                values.push("auto");
                if disable {
                    values.push("off");
                }
            }
            Self::Unavailable => values.clear(),
        }
        values
    }

    pub fn effective_effort_for(self, configured: &str) -> Option<&'static str> {
        if let Self::EffortMask { mask, .. } | Self::ThinkingLevelMask(mask) = self {
            let levels = Self::mask_levels(mask);
            if levels.is_empty() {
                return None;
            }
            return clamp_effort(configured, &levels, &[]);
        }
        let levels = self.supported_levels();
        if levels.is_empty() {
            return None;
        }
        clamp_effort(configured, levels, &[])
    }

    pub fn display_for(self, configured: &str) -> String {
        let norm = canonical_effort_alias(configured);
        if norm == "default" || norm.is_empty() {
            return "default".into();
        }
        if matches!(self, Self::Budget { .. }) {
            return configured.to_string();
        }
        if self == Self::Unavailable {
            return "unavailable".into();
        }
        effort_display_label(norm, self.effective_effort_for(norm))
    }

    pub fn parse(self, value: &str) -> Result<Reasoning, String> {
        if self == Self::Unavailable {
            return Err(
                "The selected provider and model have no qualified reasoning controls.".into(),
            );
        }
        let raw_lower = value.trim().to_ascii_lowercase();
        if matches!(raw_lower.as_str(), "default" | "unset") {
            return Ok(Reasoning::Default);
        }
        match self {
            Self::Effort(_) | Self::ThinkingLevel(_) if raw_lower == "auto" => {
                Ok(Reasoning::Default)
            }
            Self::Effort(levels) | Self::ThinkingLevel(levels) => {
                let norm = canonical_effort_alias(&raw_lower);
                levels
                    .iter()
                    .find(|&&s| s == norm)
                    .map(|&s| Reasoning::Effort(s))
                    .ok_or_else(|| format!("Choose auto or {}.", levels.join(", ")))
            }
            Self::Vendor { levels, .. } => {
                if raw_lower == "auto" {
                    return Ok(Reasoning::Default);
                }
                let norm = canonical_effort_alias(&raw_lower);
                levels
                    .iter()
                    .find(|&&s| s == norm)
                    .map(|&s| Reasoning::Effort(s))
                    .ok_or_else(|| format!("Choose default or {}.", levels.join(", ")))
            }
            Self::EffortMask { mask, .. } => {
                if raw_lower == "auto" {
                    return Ok(Reasoning::Default);
                }
                let levels = Self::mask_levels(mask);
                let norm = canonical_effort_alias(&raw_lower);
                levels
                    .iter()
                    .find(|&&s| s == norm)
                    .map(|&s| Reasoning::Effort(s))
                    .ok_or_else(|| format!("Choose default or {}.", levels.join(", ")))
            }
            Self::ThinkingLevelMask(mask) => {
                if raw_lower == "auto" {
                    return Ok(Reasoning::Default);
                }
                let levels = Self::mask_levels(mask);
                let norm = canonical_effort_alias(&raw_lower);
                levels
                    .iter()
                    .find(|&&s| s == norm)
                    .map(|&s| Reasoning::Effort(s))
                    .ok_or_else(|| format!("Choose auto or {}.", levels.join(", ")))
            }
            Self::Budget { min, max, disable } => match raw_lower.as_str() {
                "auto" => Ok(Reasoning::Budget(-1)),
                "off" | "0" | "none" if disable => Ok(Reasoning::Budget(0)),
                n => n
                    .parse::<u32>()
                    .ok()
                    .filter(|n| (min..=max).contains(n))
                    .map(|n| Reasoning::Budget(n as i32))
                    .ok_or_else(|| {
                        format!(
                            "Choose {} or a budget of {min}–{max} tokens.",
                            self.choices().join(", ")
                        )
                    }),
            },
            Self::Unavailable => unreachable!(),
        }
    }

    pub(crate) fn apply(self, reasoning: Reasoning, payload: &mut Value) {
        match (self, reasoning) {
            (Self::Effort(levels), Reasoning::Effort(value)) if levels.contains(&value) => {
                payload["reasoning_effort"] = json!(value);
            }
            (Self::Vendor { wire, levels }, Reasoning::Effort(value)) => {
                Self::apply_vendor(wire, levels, value, payload);
            }
            (Self::EffortMask { wire, mask }, Reasoning::Effort(value)) => {
                let levels = Self::mask_levels(mask);
                Self::apply_vendor(wire, &levels, value, payload);
            }
            (Self::Budget { .. }, Reasoning::Budget(n))
                if self.parse(&n.to_string()).is_ok() || n == -1 =>
            {
                if n == 0 {
                    payload["chat_template_kwargs"] = json!({ "enable_thinking": false });
                } else if n > 0 {
                    payload["chat_template_kwargs"] = json!({ "enable_thinking": true });
                    payload["reasoning_budget"] = json!(n);
                }
            }
            _ => {}
        }
    }

    pub fn apply_gemini(self, reasoning: Reasoning, payload: &mut Value) {
        match (self, reasoning) {
            (Self::ThinkingLevel(levels), Reasoning::Effort(value)) => {
                if let Some(eff) = clamp_effort(value, levels, &[]) {
                    payload["generationConfig"]["thinkingConfig"] = if eff == "none" {
                        json!({"thinkingBudget": 0})
                    } else {
                        json!({"thinkingLevel": eff})
                    };
                }
            }
            (Self::ThinkingLevelMask(mask), Reasoning::Effort(value)) => {
                let levels = Self::mask_levels(mask);
                if let Some(eff) = clamp_effort(value, &levels, &[]) {
                    payload["generationConfig"]["thinkingConfig"] = if eff == "none" {
                        json!({"thinkingBudget": 0})
                    } else {
                        json!({"thinkingLevel": eff})
                    };
                }
            }
            (Self::Budget { .. }, Reasoning::Budget(n))
                if self.parse(&n.to_string()).is_ok() || n == -1 =>
            {
                payload["generationConfig"]["thinkingConfig"] = json!({"thinkingBudget": n});
            }
            _ => {}
        }
    }

    fn apply_vendor(wire: VendorReasoningWire, levels: &[&str], value: &str, payload: &mut Value) {
        let Some(eff) = clamp_effort(value, levels, &[]) else {
            return;
        };
        match wire {
            VendorReasoningWire::OpenAiEffort => {
                payload["reasoning_effort"] = json!(eff);
            }
            VendorReasoningWire::NvidiaChatTemplate => match eff {
                "none" => {
                    payload["chat_template_kwargs"] = json!({
                        "enable_thinking": false
                    });
                }
                "minimal" => {
                    payload["chat_template_kwargs"] = json!({
                        "enable_thinking": true,
                        "low_effort": true
                    });
                    payload["reasoning_budget"] = json!(1024);
                }
                "low" => {
                    payload["chat_template_kwargs"] = json!({
                        "enable_thinking": true,
                        "low_effort": true
                    });
                }
                "medium" => {
                    payload["chat_template_kwargs"] = json!({
                        "enable_thinking": true
                    });
                    payload["reasoning_budget"] = json!(4096);
                }
                _ => {
                    payload["chat_template_kwargs"] = json!({
                        "enable_thinking": true
                    });
                }
            },
            VendorReasoningWire::OpenRouterEffort => {
                payload["reasoning"] = json!({ "effort": eff });
            }
            VendorReasoningWire::EnableThinking => {
                payload["chat_template_kwargs"] = json!({
                    "enable_thinking": eff != "none"
                });
            }
            VendorReasoningWire::DeepSeekThinking => {
                payload["thinking"] = json!({
                    "type": if eff == "none" { "disabled" } else { "enabled" }
                });
            }
            VendorReasoningWire::AnthropicAdaptiveEffort => {}
        }
    }

    pub(crate) fn apply_anthropic(self, reasoning: Reasoning, payload: &mut Value) {
        match (self, reasoning) {
            (
                Self::EffortMask {
                    wire: VendorReasoningWire::AnthropicAdaptiveEffort,
                    mask,
                },
                Reasoning::Effort(value),
            ) => {
                let levels = Self::mask_levels(mask);
                if let Some(eff) = clamp_effort(value, &levels, &[]) {
                    if eff == "none" {
                        payload["thinking"] = json!({ "type": "disabled" });
                    } else {
                        payload["thinking"] = json!({ "type": "adaptive" });
                        payload["output_config"] = json!({ "effort": eff });
                    }
                }
            }
            (Self::Budget { min, max, disable }, Reasoning::Budget(n)) => {
                if n == 0 && disable {
                    payload["thinking"] = json!({ "type": "disabled" });
                } else if n > 0 && (min..=max).contains(&(n as u32)) {
                    payload["thinking"] = json!({
                        "type": "enabled",
                        "budget_tokens": n,
                    });
                    let cur_max = payload
                        .get("max_tokens")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(4096);
                    let needed = (n as u64).saturating_add(1024);
                    if cur_max < needed {
                        payload["max_tokens"] = json!(needed);
                    }
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hermes_clamping_and_nvidia_nemotron_wire_contracts() {
        assert_eq!(clamp_effort("default", &["low", "high"], &[]), None);
        assert_eq!(clamp_effort("none", &["low", "high"], &[]), None);
        assert_eq!(
            clamp_effort("none", &["none", "low", "high"], &[]),
            Some("none")
        );
        assert_eq!(
            clamp_effort("xhigh", &["none", "minimal", "low", "medium", "high"], &[]),
            Some("high")
        );
        assert_eq!(clamp_effort("minimal", &["low", "high"], &[]), Some("low"));

        let cap = ReasoningCapability::for_model(
            ProviderKind::OpenAiCompatible,
            Some("https://integrate.api.nvidia.com/v1"),
            "nvidia/nemotron-3-ultra-550b-a55b",
        );
        assert_eq!(
            cap.display_for("xhigh"),
            "xhigh -> high (clamped)".to_string()
        );

        let mut body = json!({});
        cap.apply(Reasoning::Effort("none"), &mut body);
        assert_eq!(body["chat_template_kwargs"]["enable_thinking"], false);

        let mut body_low = json!({});
        cap.apply(Reasoning::Effort("low"), &mut body_low);
        assert_eq!(body_low["chat_template_kwargs"]["enable_thinking"], true);
        assert_eq!(body_low["chat_template_kwargs"]["low_effort"], true);

        // Custom unknown endpoint without override stays Unknown/Unavailable (no name guessing)
        assert_eq!(
            ReasoningCapability::for_model(
                ProviderKind::OpenAiCompatible,
                Some("https://custom.local/v1"),
                "nvidia/nemotron-3-ultra-550b-a55b",
            ),
            ReasoningCapability::Unavailable
        );
        // With explicit override, it honors user's chosen wire format
        let custom_cap = ReasoningCapability::for_model_with_override(
            ProviderKind::OpenAiCompatible,
            Some("https://custom.local/v1"),
            "custom-model",
            ReasoningWireOverride::NvidiaNemotron,
        );
        let mut custom_body = json!({});
        custom_cap.apply(Reasoning::Effort("minimal"), &mut custom_body);
        assert_eq!(custom_body["reasoning_budget"], 1024);

        // Dynamic thinking levels come from `models.dev/api.json` (not hardcoded model tables).
        let catalog = crate::capabilities::ModelsDevCatalog::from_api_json_str(
            r#"{
              "google": {
                "id": "google",
                "models": {
                  "gemini-helium": {
                    "id": "gemini-helium",
                    "reasoning": true,
                    "reasoning_options": [
                      { "type": "effort", "values": ["minimal", "low", "medium", "high", "xhigh"] }
                    ]
                  },
                  "gemini-4-neon": {
                    "id": "gemini-4-neon",
                    "reasoning": true,
                    "reasoning_options": [
                      { "type": "effort", "values": ["low", "medium", "high", "xhigh"] }
                    ]
                  },
                  "gemini-4-carbon": {
                    "id": "gemini-4-carbon",
                    "reasoning": true,
                    "reasoning_options": [
                      { "type": "effort", "values": ["low", "medium", "high"] }
                    ]
                  }
                }
              },
              "anthropic": {
                "id": "anthropic",
                "models": {
                  "claude-opus-4-7": {
                    "id": "claude-opus-4-7",
                    "reasoning": true,
                    "reasoning_options": [
                      { "type": "toggle" },
                      { "type": "effort", "values": ["low", "medium", "high", "xhigh", "max"] }
                    ]
                  }
                }
              },
              "openai": {
                "id": "openai",
                "models": {
                  "gpt-4o": {
                    "id": "gpt-4o",
                    "reasoning": false
                  }
                }
              }
            }"#,
            1_700_000_000,
        )
        .unwrap();

        let resolve_cap = |kind: ProviderKind, endpoint: &str, model: &str| {
            crate::capabilities::resolve_model_capabilities(
                crate::capabilities::CapabilityResolveInput {
                    kind,
                    endpoint: Some(endpoint),
                    model_id: model,
                    catalog: Some(&catalog),
                    ..Default::default()
                },
            )
            .to_reasoning_capability(ReasoningWireOverride::Auto)
        };

        let helium = resolve_cap(
            ProviderKind::Gemini,
            "https://generativelanguage.googleapis.com",
            "gemini-helium",
        );
        assert_eq!(
            helium.slider_efforts(),
            vec!["minimal", "low", "medium", "high", "xhigh"]
        );
        let mut gem_payload = json!({});
        helium.apply_gemini(Reasoning::Effort("xhigh"), &mut gem_payload);
        assert_eq!(
            gem_payload["generationConfig"]["thinkingConfig"]["thinkingLevel"],
            "xhigh"
        );

        let neon = resolve_cap(
            ProviderKind::Gemini,
            "https://generativelanguage.googleapis.com",
            "models/gemini-4-neon",
        );
        assert_eq!(
            neon.slider_efforts(),
            vec!["low", "medium", "high", "xhigh"]
        );

        let carbon = resolve_cap(
            ProviderKind::Gemini,
            "https://generativelanguage.googleapis.com",
            "gemini-4-carbon",
        );
        assert_eq!(carbon.slider_efforts(), vec!["low", "medium", "high"]);

        let opus = resolve_cap(
            ProviderKind::Anthropic,
            "https://api.anthropic.com",
            "claude-opus-4-7",
        );
        assert_eq!(
            opus.slider_efforts(),
            vec!["none", "low", "medium", "high", "xhigh", "max"]
        );
        let mut anth_on = json!({});
        opus.apply_anthropic(Reasoning::Effort("xhigh"), &mut anth_on);
        assert_eq!(anth_on["thinking"]["type"], "adaptive");
        assert_eq!(anth_on["output_config"]["effort"], "xhigh");

        let mut anth_off = json!({});
        opus.apply_anthropic(Reasoning::Effort("none"), &mut anth_off);
        assert_eq!(anth_off["thinking"]["type"], "disabled");

        let gpt4o = resolve_cap(
            ProviderKind::OpenAiCompatible,
            "https://api.openai.com/v1",
            "gpt-4o",
        );
        assert!(gpt4o.slider_efforts().is_empty());
    }
}
