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

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum ReasoningCapability {
    #[default]
    Unavailable,
    Effort(&'static [&'static str]),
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

impl ReasoningCapability {
    pub fn support_status(
        kind: ProviderKind,
        endpoint: Option<&str>,
        model: &str,
    ) -> ReasoningSupportStatus {
        if Self::for_model(kind, endpoint, model) != Self::Unavailable {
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
            (ProviderKind::Gemini, Some("https://generativelanguage.googleapis.com")) => {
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
            (
                ProviderKind::OpenAiCompatible
                | ProviderKind::Ollama
                | ProviderKind::GitHubModels
                | ProviderKind::Mistral,
                _,
            ) => ReasoningSupportStatus::ProviderControlled,
            _ => ReasoningSupportStatus::Unknown,
        }
    }

    pub fn for_model(kind: ProviderKind, endpoint: Option<&str>, model: &str) -> Self {
        let ep = endpoint.map(|s| s.trim_end_matches('/'));
        match (kind, ep, model) {
            (
                ProviderKind::OpenAiCompatible,
                Some("https://api.openai.com/v1"),
                "o1" | "o1-2024-12-17" | "o3" | "o3-2025-04-16" | "o3-pro" | "o4-mini"
                | "o4-mini-2025-04-16" | "o3-mini" | "o3-mini-2025-01-31",
            ) => Self::Effort(&["low", "medium", "high"]),
            (ProviderKind::OpenAiCompatible, Some("https://api.openai.com/v1"), m)
                if m.starts_with("gpt-5") =>
            {
                Self::Effort(&["minimal", "low", "medium", "high"])
            }
            (ProviderKind::Gemini, Some("https://generativelanguage.googleapis.com"), model) => {
                match model {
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
                    m if m.starts_with("gemini-3") => {
                        Self::ThinkingLevel(&["minimal", "low", "medium", "high"])
                    }
                    _ => Self::Unavailable,
                }
            }
            (ProviderKind::Anthropic, _, m)
                if m.starts_with("claude-3-7-sonnet")
                    || m.starts_with("claude-sonnet-4")
                    || m.starts_with("claude-opus-4")
                    || m.starts_with("claude-haiku-4") =>
            {
                Self::Budget {
                    min: 1024,
                    max: 32768,
                    disable: true,
                }
            }
            _ => Self::Unavailable,
        }
    }

    pub fn choices(self) -> Vec<&'static str> {
        let mut values = vec!["default"];
        match self {
            Self::Effort(levels) | Self::ThinkingLevel(levels) => {
                values[0] = "auto";
                values.extend_from_slice(levels);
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

    pub fn parse(self, value: &str) -> Result<Reasoning, String> {
        if self == Self::Unavailable {
            return Err(
                "The selected provider and model have no qualified reasoning controls.".into(),
            );
        }
        if matches!(value, "default" | "unset") {
            return Ok(Reasoning::Default);
        }
        match self {
            Self::Effort(_) | Self::ThinkingLevel(_) if value == "auto" => Ok(Reasoning::Default),
            Self::Effort(levels) | Self::ThinkingLevel(levels) => levels
                .iter()
                .find(|&&s| s == value)
                .map(|&s| Reasoning::Effort(s))
                .ok_or_else(|| format!("Choose auto or {}.", levels.join(", "))),
            Self::Budget { min, max, disable } => match value {
                "auto" => Ok(Reasoning::Budget(-1)),
                "off" | "0" if disable => Ok(Reasoning::Budget(0)),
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
            (Self::ThinkingLevel(levels), Reasoning::Effort(value)) if levels.contains(&value) => {
                payload["generationConfig"]["thinkingConfig"] = json!({"thinkingLevel": value});
            }
            (Self::Budget { .. }, Reasoning::Budget(n))
                if self.parse(&n.to_string()).is_ok() || n == -1 =>
            {
                payload["generationConfig"]["thinkingConfig"] = json!({"thinkingBudget": n});
            }
            _ => {}
        }
    }

    pub(crate) fn apply_anthropic(self, reasoning: Reasoning, payload: &mut Value) {
        if let (Self::Budget { min, max, disable }, Reasoning::Budget(n)) = (self, reasoning) {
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
    }
}
