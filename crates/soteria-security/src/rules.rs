//! Permission rule parser and evaluator (`src/utils/permissions/permissionRuleParser.ts`).
//! Parses `ToolName` and `ToolName(escaped content)` rules, normalizes legacy names,
//! and enforces `deny` > `ask` > `allow` precedence strictly secondary to read-only guarantees.

use crate::trust::{ToolAuthorization, WorkspaceTrustPolicy};
use globset::Glob;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleBehavior {
    Allow,
    Ask,
    Deny,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionRule {
    pub tool_name: String,
    pub rule_content: Option<String>,
    pub behavior: RuleBehavior,
}

pub fn normalize_legacy_tool_name(name: &str) -> &str {
    match name {
        "Task" => "Agent",
        "KillShell" => "TaskStop",
        "AgentOutputTool" | "BashOutputTool" => "TaskOutput",
        _ => name,
    }
}

pub fn escape_rule_content(content: &str) -> String {
    content
        .replace('\\', "\\\\")
        .replace('(', "\\(")
        .replace(')', "\\)")
}

pub fn unescape_rule_content(content: &str) -> String {
    let mut out = String::with_capacity(content.len());
    let mut chars = content.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\'
            && let Some(&next) = chars.peek()
            && matches!(next, '(' | ')' | '\\')
        {
            out.push(next);
            chars.next();
            continue;
        }
        out.push(c);
    }
    out
}

pub fn parse_permission_rule(raw: &str, behavior: RuleBehavior) -> Option<PermissionRule> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    if let Some(open_idx) = trimmed.find('(')
        && trimmed.ends_with(')')
        && open_idx > 0
    {
        let tool_part = normalize_legacy_tool_name(trimmed[..open_idx].trim());
        let content_raw = &trimmed[open_idx + 1..trimmed.len() - 1];
        return Some(PermissionRule {
            tool_name: tool_part.to_string(),
            rule_content: Some(unescape_rule_content(content_raw)),
            behavior,
        });
    }

    Some(PermissionRule {
        tool_name: normalize_legacy_tool_name(trimmed).to_string(),
        rule_content: None,
        behavior,
    })
}

fn rule_matches(rule: &PermissionRule, tool_name: &str, target: Option<&str>) -> bool {
    if !rule
        .tool_name
        .eq_ignore_ascii_case(normalize_legacy_tool_name(tool_name))
    {
        return false;
    }
    let Some(ref pat) = rule.rule_content else {
        return true;
    };
    let Some(t) = target else {
        return false;
    };
    if let Some(prefix) = pat.strip_suffix(":*") {
        return t == prefix || t.starts_with(&format!("{prefix} "));
    }
    if (pat.contains('*') || pat.contains('?'))
        && let Ok(g) = Glob::new(pat)
        && g.compile_matcher().is_match(t)
    {
        return true;
    }
    t == pat
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PermissionRuleSet {
    pub deny: Vec<PermissionRule>,
    pub ask: Vec<PermissionRule>,
    pub allow: Vec<PermissionRule>,
}

impl PermissionRuleSet {
    pub fn evaluate(
        &self,
        policy: &WorkspaceTrustPolicy,
        tool_name: &str,
        is_read_only: bool,
        target_path: Option<&Path>,
        target_detail: Option<&str>,
    ) -> ToolAuthorization {
        // Universal read-only enforcement ALWAYS precedes any allow rule.
        if policy.is_read_only() && !is_read_only {
            return ToolAuthorization::Deny(
                "Tool blocked in read-only workspace mode despite permission rules.",
            );
        }

        let base = policy.evaluate_tool(tool_name, is_read_only, target_path);
        if matches!(base, ToolAuthorization::Deny(_)) {
            return base;
        }
        let target_str = target_detail.or_else(|| target_path.and_then(|p| p.to_str()));
        if self
            .deny
            .iter()
            .any(|r| rule_matches(r, tool_name, target_str))
        {
            return ToolAuthorization::Deny("Blocked by explicit deny permission rule");
        }
        if self
            .ask
            .iter()
            .any(|r| rule_matches(r, tool_name, target_str))
        {
            return ToolAuthorization::NeedsApproval;
        }

        match base {
            ToolAuthorization::Deny(msg) => ToolAuthorization::Deny(msg),
            ToolAuthorization::Allow => ToolAuthorization::Allow,
            ToolAuthorization::NeedsApproval => {
                // Shell syntax cannot be safely authorized by a prefix/glob: expansions
                // and chained commands may execute independently of the matched prefix.
                if !tool_name.eq_ignore_ascii_case("Bash")
                    && self
                        .allow
                        .iter()
                        .any(|r| rule_matches(r, tool_name, target_str))
                {
                    ToolAuthorization::Allow
                } else {
                    ToolAuthorization::NeedsApproval
                }
            }
        }
    }
}
