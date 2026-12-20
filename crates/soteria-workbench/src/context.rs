//! Input budget, usage accounting and compaction cooldown.

use serde::{Deserialize, Serialize};
use soteria_core::redaction::redact_secrets;

pub const COMPACTION_MAX_SUMMARY_TOKENS: u64 = 20_000;
pub const AUTOCOMPACT_FAILURE_COOLDOWN_MS: u64 = 300_000;
pub const MAX_CONSECUTIVE_AUTOCOMPACT_FAILURES: u32 = 3;

pub fn estimate_text_tokens(text: &str) -> u64 {
    if text.is_empty() {
        return 0;
    }
    ((text.len() as f64) / 4.0).round() as u64
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ContextBudget {
    pub context_window: u64,
    pub output_reservation: u64,
    pub input_budget: u64,
    pub compaction_threshold: u64,
    pub warning_threshold: u64,
    pub blocking_threshold: u64,
}

pub fn plan_context_budget(context_window: u64, requested_output: u64) -> ContextBudget {
    fn reserve(capacity: u64, divisor: u64, ceiling: u64) -> u64 {
        let headroom = (capacity / divisor).min(ceiling);
        (capacity - headroom).max(1)
    }
    let context_window = context_window.max(1);
    let output_reservation =
        (context_window / 4).min(requested_output.min(COMPACTION_MAX_SUMMARY_TOKENS));
    let input_budget = context_window - output_reservation;
    let compaction_threshold = reserve(input_budget, 10, 13000);
    ContextBudget {
        warning_threshold: reserve(compaction_threshold, 10, 20000),
        blocking_threshold: reserve(input_budget, 20, 3000),
        input_budget,
        compaction_threshold,
        context_window,
        output_reservation,
    }
}

pub fn default_context_window_for_model(model: &str) -> u64 {
    let lower = model.to_ascii_lowercase();
    if lower.contains("claude") {
        200_000
    } else if lower.contains("gemini-2")
        || lower.contains("gemini-1.5")
        || lower.contains("gemini-3")
    {
        1_000_000
    } else if lower.contains("gpt-5")
        || lower.contains("gpt-4o")
        || lower.contains("gpt-4.1")
        || lower.contains("mistral")
    {
        128_000
    } else {
        32_768
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ContextCategory {
    pub name: String,
    pub tokens: u64,
    pub is_deferred: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ContextLimitsInput {
    pub published_context_window: Option<u64>,
    pub published_max_input: Option<u64>,
    pub published_max_output: Option<u64>,
    pub user_context_cap: Option<u64>,
    pub metadata_source: String,
    #[serde(default)]
    pub conflicts: Vec<String>,
}

/// Canonical context usage snapshot guaranteeing:
/// 1. `estimated_total_tokens` == exact sum of all non-deferred `categories`.
/// 2. `provider_measured_input_tokens` stays strictly separated from heuristic estimates.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ContextAccountingReport {
    pub model: String,
    pub budget: ContextBudget,
    #[serde(default)]
    pub published_context_window: Option<u64>,
    #[serde(default)]
    pub published_max_output: Option<u64>,
    #[serde(default)]
    pub user_context_cap: Option<u64>,
    #[serde(default)]
    pub metadata_source: String,
    #[serde(default)]
    pub conflicts: Vec<String>,
    pub categories: Vec<ContextCategory>,
    pub estimated_total_tokens: u64,
    pub provider_measured_input_tokens: Option<u64>,
    pub provider_measured_output_tokens: Option<u64>,
    pub should_warn: bool,
    pub should_auto_compact: bool,
    pub at_blocking_limit: bool,
}

#[derive(Debug, Clone, Default)]
pub struct ContextDemandInputs {
    pub system_prompt_tokens: u64,
    pub tool_schema_tokens: u64,
    pub mcp_tool_schema_tokens: u64,
    pub conversation_history_tokens: u64,
    pub tool_call_tokens: u64,
    pub tool_result_tokens: u64,
    pub attachment_tokens: u64,
    pub memory_tokens: u64,
    pub agent_tokens: u64,
    pub skill_tokens: u64,
    pub deferred_mcp_tokens: u64,
    pub deferred_system_tool_tokens: u64,
}

pub fn build_context_accounting_report(
    model: &str,
    demand: &ContextDemandInputs,
    provider_measured: Option<(u64, u64)>,
) -> ContextAccountingReport {
    let fallback_cw = default_context_window_for_model(model);
    let limits = ContextLimitsInput {
        published_context_window: None,
        published_max_input: None,
        published_max_output: None,
        user_context_cap: None,
        metadata_source: format!("heuristic fallback ({fallback_cw} tok)"),
        conflicts: Vec::new(),
    };
    build_context_accounting_report_with_limits(model, demand, &limits, provider_measured)
}

pub fn build_context_accounting_report_with_limits(
    model: &str,
    demand: &ContextDemandInputs,
    limits: &ContextLimitsInput,
    provider_measured: Option<(u64, u64)>,
) -> ContextAccountingReport {
    let published = limits
        .published_max_input
        .or(limits.published_context_window)
        .unwrap_or_else(|| default_context_window_for_model(model));
    let window = published.min(limits.user_context_cap.unwrap_or(u64::MAX).max(1));
    let output = limits.published_max_output.unwrap_or(4096).max(1024);
    let budget = plan_context_budget(window, output);
    let sections = [
        ("System prompt", demand.system_prompt_tokens, false),
        ("System tools", demand.tool_schema_tokens, false),
        ("MCP tools", demand.mcp_tool_schema_tokens, false),
        (
            "Conversation history",
            demand.conversation_history_tokens,
            false,
        ),
        ("Tool calls", demand.tool_call_tokens, false),
        ("Tool results", demand.tool_result_tokens, false),
        ("Attachments", demand.attachment_tokens, false),
        ("Memory", demand.memory_tokens, false),
        ("Agents", demand.agent_tokens, false),
        ("Active skills", demand.skill_tokens, false),
        ("Deferred MCP tools", demand.deferred_mcp_tokens, true),
        (
            "Deferred system tools",
            demand.deferred_system_tool_tokens,
            true,
        ),
    ];
    let estimated_total_tokens = sections
        .iter()
        .filter_map(|&(_, n, deferred)| (!deferred).then_some(n))
        .sum();
    let categories = sections
        .into_iter()
        .map(|(label, tokens, is_deferred)| ContextCategory {
            name: label.into(),
            tokens,
            is_deferred,
        })
        .collect();
    let (provider_measured_input_tokens, provider_measured_output_tokens) =
        provider_measured.unzip();
    let governing_tokens = provider_measured_input_tokens.unwrap_or(estimated_total_tokens);
    ContextAccountingReport {
        model: model.to_string(),
        published_context_window: limits.published_context_window,
        published_max_output: limits.published_max_output,
        user_context_cap: limits.user_context_cap,
        metadata_source: if limits.metadata_source.is_empty() {
            "unknown".into()
        } else {
            limits.metadata_source.clone()
        },
        conflicts: limits.conflicts.clone(),
        should_warn: governing_tokens >= budget.warning_threshold,
        should_auto_compact: governing_tokens >= budget.compaction_threshold,
        at_blocking_limit: governing_tokens >= budget.blocking_threshold,
        budget,
        categories,
        estimated_total_tokens,
        provider_measured_input_tokens,
        provider_measured_output_tokens,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequestSizeContributor {
    pub label: String,
    pub tokens: u64,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContextContributorDetail {
    pub label: String,
    pub item_kind: String,
    pub tokens: u64,
    pub bytes: u64,
    pub preview: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequestSizeReport {
    pub estimated_tokens: u64,
    pub estimated_bytes: u64,
    pub contributors: Vec<RequestSizeContributor>,
    #[serde(default)]
    pub provider_measured_input_tokens: Option<u64>,
    #[serde(default)]
    pub provider_measured_output_tokens: Option<u64>,
    #[serde(default)]
    pub contributor_details: Vec<ContextContributorDetail>,
    #[serde(default)]
    pub diagnostics_notes: Vec<String>,
}

pub fn build_request_size_report(report: &ContextAccountingReport) -> RequestSizeReport {
    let mut contributors: Vec<RequestSizeContributor> = report
        .categories
        .iter()
        .filter(|c| !c.is_deferred && c.tokens > 0)
        .map(|c| RequestSizeContributor {
            label: sanitize_label(&c.name),
            tokens: c.tokens,
            bytes: c.tokens.saturating_mul(4),
        })
        .collect();
    contributors.sort_by(|a, b| b.tokens.cmp(&a.tokens).then_with(|| a.label.cmp(&b.label)));
    RequestSizeReport {
        estimated_tokens: report.estimated_total_tokens,
        estimated_bytes: report.estimated_total_tokens.saturating_mul(4),
        contributors,
        provider_measured_input_tokens: report.provider_measured_input_tokens,
        provider_measured_output_tokens: report.provider_measured_output_tokens,
        contributor_details: Vec::new(),
        diagnostics_notes: Vec::new(),
    }
}

pub fn sanitize_contributor_label(raw: &str) -> String {
    sanitize_label(raw)
}

fn sanitize_label(raw: &str) -> String {
    let clean = redact_secrets(raw);
    clean.chars().take(80).collect()
}

/// Track consecutive failures independently from the next allowed attempt.
#[derive(Debug, Clone, Default)]
pub struct AutoCompactCircuitBreaker {
    pub consecutive_failures: u32,
    pub next_retry_at_ms: Option<u64>,
}

impl AutoCompactCircuitBreaker {
    pub fn should_allow(&self, now_ms: u64) -> bool {
        self.consecutive_failures < MAX_CONSECUTIVE_AUTOCOMPACT_FAILURES
            || matches!(self.next_retry_at_ms,Some(until) if until<=now_ms)
    }

    pub fn record_success(&mut self) {
        *self = Self::default();
    }

    pub fn record_failure(&mut self, now_ms: u64, cooldown_ms: u64) {
        let next = self.consecutive_failures.saturating_add(1);
        if next >= MAX_CONSECUTIVE_AUTOCOMPACT_FAILURES {
            self.next_retry_at_ms = Some(cooldown_ms.saturating_add(now_ms));
        }
        self.consecutive_failures = next;
    }
}

impl std::fmt::Display for RequestSizeReport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(f, "Soteria request budget")?;
        writeln!(
            f,
            "Estimated context load: {} tokens (roughly {} bytes at 4 bytes/token)",
            self.estimated_tokens, self.estimated_bytes
        )?;
        if let (Some(inp), Some(out)) = (
            self.provider_measured_input_tokens,
            self.provider_measured_output_tokens,
        ) {
            writeln!(
                f,
                "Provider measured usage: {inp} input / {out} output tokens"
            )?;
        }
        writeln!(f, "Wire size depends on provider encoding and attachments.")?;
        if self.contributors.is_empty() {
            return write!(f, "There are no items to measure in this turn.");
        }
        writeln!(f, "\nTop contributors")?;
        for row in self.contributors.iter().take(10) {
            let pct = if self.estimated_tokens > 0 {
                (row.tokens as f64 / self.estimated_tokens as f64) * 100.0
            } else {
                0.0
            };
            writeln!(
                f,
                "{}   {} tokens ({:.1}%)   ~{} bytes",
                row.label, row.tokens, pct, row.bytes
            )?;
        }
        if !self.contributor_details.is_empty() {
            writeln!(f, "\nLargest items")?;
            for item in self.contributor_details.iter().take(10) {
                writeln!(
                    f,
                    "[{}] {}   {} tokens   ~{} bytes",
                    item.item_kind, item.label, item.tokens, item.bytes
                )?;
            }
        }
        if !self.diagnostics_notes.is_empty() {
            writeln!(f, "\nObservations")?;
            for note in &self.diagnostics_notes {
                writeln!(f, "• {note}")?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimated_total_equals_sum_of_non_deferred_categories_and_stays_distinct_from_provider() {
        let demand = ContextDemandInputs {
            system_prompt_tokens: 1200,
            tool_schema_tokens: 800,
            conversation_history_tokens: 4500,
            tool_result_tokens: 1500,
            deferred_mcp_tokens: 9000,
            ..Default::default()
        };
        let report =
            build_context_accounting_report("claude-sonnet-4-6", &demand, Some((8412, 310)));
        let non_deferred_sum: u64 = report
            .categories
            .iter()
            .filter(|c| !c.is_deferred)
            .map(|c| c.tokens)
            .sum();
        assert_eq!(report.estimated_total_tokens, non_deferred_sum);
        assert_eq!(report.estimated_total_tokens, 8000);
        assert_eq!(report.provider_measured_input_tokens, Some(8412));
    }

    #[test]
    fn autocompact_circuit_breaker_opens_after_three_failures() {
        let mut cb = AutoCompactCircuitBreaker::default();
        assert!(cb.should_allow(1000));
        cb.record_failure(1000, AUTOCOMPACT_FAILURE_COOLDOWN_MS);
        cb.record_failure(2000, AUTOCOMPACT_FAILURE_COOLDOWN_MS);
        assert!(cb.should_allow(3000));
        cb.record_failure(4000, AUTOCOMPACT_FAILURE_COOLDOWN_MS);
        assert!(!cb.should_allow(5000));
        assert!(cb.should_allow(4000 + AUTOCOMPACT_FAILURE_COOLDOWN_MS));
    }

    #[test]
    fn resolved_limits_replace_conservative_32k_fallback() {
        let demand = ContextDemandInputs {
            system_prompt_tokens: 1500,
            conversation_history_tokens: 500,
            ..Default::default()
        };
        let limits = ContextLimitsInput {
            published_context_window: Some(1_048_576),
            published_max_input: Some(1_048_576),
            published_max_output: Some(1_048_576),
            user_context_cap: None,
            metadata_source: "models.dev (nvidia)".into(),
            conflicts: Vec::new(),
        };
        let report = build_context_accounting_report_with_limits(
            "stepfun-ai/step-5-preview",
            &demand,
            &limits,
            None,
        );
        assert_eq!(report.published_context_window, Some(1_048_576));
        assert_eq!(report.budget.context_window, 1_048_576);
        assert_eq!(report.metadata_source, "models.dev (nvidia)");
        assert!(!report.should_warn);
    }
}

#[cfg(test)]
mod threshold_tests {
    use super::*;
    #[test]
    fn tiny_window_and_saturated_cooldown() {
        let budget = plan_context_budget(0, u64::MAX);
        assert_eq!(
            (budget.output_reservation, budget.blocking_threshold),
            (0, 1)
        );
        let mut cb = AutoCompactCircuitBreaker::default();
        for _ in 0..3 {
            cb.record_failure(u64::MAX - 2, 5);
        }
        assert!(!cb.should_allow(u64::MAX - 1));
        assert!(cb.should_allow(u64::MAX));
        cb.record_success();
        assert!(cb.should_allow(0));
    }
}
