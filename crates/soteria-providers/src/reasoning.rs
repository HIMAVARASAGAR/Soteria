//! Reasoning controls qualified for each native transport and model.
use crate::ProviderKind;
use serde_json::{Value, json};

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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Reasoning {
    #[default]
    Default,
    Effort(&'static str),
    Budget(i32),
}

impl ReasoningCapability {
    pub fn for_model(kind: ProviderKind, endpoint: Option<&str>, model: &str) -> Self {
        match (kind, endpoint.map(|s| s.trim_end_matches('/')), model) {
            (
                ProviderKind::OpenAiCompatible,
                Some("https://api.openai.com/v1"),
                "o3" | "o3-2025-04-16" | "o4-mini" | "o4-mini-2025-04-16" | "o3-mini"
                | "o3-mini-2025-01-31",
            ) => Self::Effort(&["low", "medium", "high"]),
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
                    _ => Self::Unavailable,
                }
            }
            _ => Self::Unavailable,
        }
    }

    pub fn choices(self) -> Vec<&'static str> {
        let mut values = vec!["default"];
        match self {
            Self::Effort(levels) => {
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
            Self::Effort(_) if value == "auto" => Ok(Reasoning::Default),
            Self::Effort(levels) => levels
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
            (Self::Budget { .. }, Reasoning::Budget(n))
                if self.parse(&n.to_string()).is_ok() || n == -1 =>
            {
                payload["generationConfig"]["thinkingConfig"] = json!({"thinkingBudget": n});
            }
            _ => {}
        }
    }
}
