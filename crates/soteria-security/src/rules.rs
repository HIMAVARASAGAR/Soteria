//! Decode configured tool selectors and evaluate them under workspace policy.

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
    const ALIASES: [(&str, &str); 4] = [
        ("AgentOutputTool", "TaskOutput"),
        ("BashOutputTool", "TaskOutput"),
        ("KillShell", "TaskStop"),
        ("Task", "Agent"),
    ];
    ALIASES
        .iter()
        .find_map(|&(old, current)| (old == name).then_some(current))
        .unwrap_or(name)
}

fn reserved(c: char) -> bool {
    matches!(c, '(' | ')' | '\\')
}

pub fn escape_rule_content(content: &str) -> String {
    let mut encoded = String::new();
    for c in content.chars() {
        if reserved(c) {
            encoded.push('\\');
        }
        encoded.push(c);
    }
    encoded
}

pub fn unescape_rule_content(content: &str) -> String {
    let mut decoded = String::new();
    let mut quoted = false;
    for c in content.chars() {
        if quoted {
            if !reserved(c) {
                decoded.push('\\');
            }
            quoted = false;
        } else if c == '\\' {
            quoted = true;
            continue;
        }
        decoded.push(c);
    }
    if quoted {
        decoded.push('\\');
    }
    decoded
}

pub fn parse_permission_rule(raw: &str, behavior: RuleBehavior) -> Option<PermissionRule> {
    let input = raw.trim();
    if input.is_empty() {
        return None;
    }
    // Non-envelope forms are literal tool names, never implicit unrestricted selectors.
    let selector = input
        .strip_suffix(')')
        .and_then(|s| s.split_once('('))
        .filter(|(name, _)| !name.is_empty());
    let (name, rule_content) = match selector {
        Some((name, body)) => (name.trim(), Some(unescape_rule_content(body))),
        None => (input, None),
    };
    Some(PermissionRule {
        behavior,
        rule_content,
        tool_name: normalize_legacy_tool_name(name).into(),
    })
}

fn target_matches(pattern: &str, value: &str) -> bool {
    if let Some(command) = pattern.strip_suffix(":*") {
        return value
            .strip_prefix(command)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '));
    }
    value == pattern
        || (pattern.contains(['*', '?'])
            && Glob::new(pattern).is_ok_and(|glob| glob.compile_matcher().is_match(value)))
}

fn rule_matches(rule: &PermissionRule, tool_name: &str, target: Option<&str>) -> bool {
    let canonical = normalize_legacy_tool_name(tool_name);
    canonical.eq_ignore_ascii_case(&rule.tool_name)
        && rule
            .rule_content
            .as_deref()
            .is_none_or(|pattern| target.is_some_and(|value| target_matches(pattern, value)))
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

#[cfg(test)]
mod regression {
    use super::*;
    use crate::trust::TrustMode;

    #[test]
    fn grammar_and_aliases() {
        for value in ["", r"\q", r"a(b)\c", "λ\\", "(x(y))"] {
            let raw = format!(" Task ({}) ", escape_rule_content(value));
            let rule = parse_permission_rule(&raw, RuleBehavior::Ask).unwrap();
            assert_eq!(rule.tool_name, "Agent");
            assert_eq!(rule.rule_content.as_deref(), Some(value));
        }
        assert_eq!(unescape_rule_content(r"\z"), r"\z");
        assert!(parse_permission_rule("  ", RuleBehavior::Deny).is_none());
        let bad = parse_permission_rule("Read(foo", RuleBehavior::Allow).unwrap();
        assert!(!rule_matches(&bad, "Read", Some("foo")));
    }

    #[test]
    fn targets_are_specific() {
        let matches = |pattern, target| {
            rule_matches(
                &parse_permission_rule(pattern, RuleBehavior::Ask).unwrap(),
                "read",
                target,
            )
        };
        assert!(matches("Read(alpha:*)", Some("alpha beta")));
        assert!(!matches("Read(alpha:*)", Some("alphabet")));
        assert!(matches("Read(*.rs)", Some("lib.rs")));
        assert!(!matches("Read(*)", None));
        assert!(matches("Read([*)", Some("[*")));
        assert!(!matches("Read([*)", Some("other")));
    }

    #[test]
    fn policy_overrides_and_priority_survive_parsing() {
        let check = |rules: &PermissionRuleSet, mode, tool| {
            rules.evaluate(
                &WorkspaceTrustPolicy::new(".", mode),
                tool,
                false,
                None,
                None,
            )
        };
        let mut rules = PermissionRuleSet::default();
        for tool in ["Edit", "Bash"] {
            rules
                .allow
                .push(parse_permission_rule(tool, RuleBehavior::Allow).unwrap());
        }
        assert_eq!(
            check(&rules, TrustMode::Trusted, "Edit"),
            ToolAuthorization::Allow
        );
        assert_eq!(
            check(&rules, TrustMode::Trusted, "Bash"),
            ToolAuthorization::NeedsApproval
        );
        assert!(matches!(
            check(&rules, TrustMode::ReadOnly, "Edit"),
            ToolAuthorization::Deny(_)
        ));
        rules
            .ask
            .push(parse_permission_rule("Edit", RuleBehavior::Ask).unwrap());
        assert_eq!(
            check(&rules, TrustMode::Trusted, "Edit"),
            ToolAuthorization::NeedsApproval
        );
        rules
            .deny
            .push(parse_permission_rule("Edit", RuleBehavior::Deny).unwrap());
        assert!(matches!(
            check(&rules, TrustMode::Trusted, "Edit"),
            ToolAuthorization::Deny(_)
        ));
    }
}
