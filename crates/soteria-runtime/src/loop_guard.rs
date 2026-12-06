//! Tool failure loop guard preventing runaway identical failure retries (`src/query/toolFailureLoopGuard.ts`).

use serde_json::Value;
use std::collections::{HashMap, HashSet};

pub const DEFAULT_TOOL_FAILURE_LOOP_THRESHOLD: usize = 3;
const MAX_FALLBACK_CATEGORY_LENGTH: usize = 120;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoopGuardKind {
    Signature,
    Category,
    Path,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoopGuardDecision {
    Allow,
    Tripped {
        kind: LoopGuardKind,
        threshold: usize,
        message: String,
    },
}

#[derive(Debug, Default)]
pub struct ToolFailureLoopGuard {
    persistent_signature_counts: HashMap<String, usize>,
    signature_counts: HashMap<String, usize>,
    category_counts: HashMap<String, usize>,
    path_counts: HashMap<String, usize>,
    threshold: usize,
}

pub struct StepToolOutcome<'a> {
    pub tool_name: &'a str,
    pub arguments: &'a Value,
    pub output: &'a str,
    pub is_error: bool,
}

impl ToolFailureLoopGuard {
    pub fn from_env() -> Self {
        let threshold = std::env::var("CLAUDE_CODE_TOOL_FAILURE_LOOP_THRESHOLD")
            .ok()
            .and_then(|s| s.trim().parse::<usize>().ok())
            .unwrap_or(DEFAULT_TOOL_FAILURE_LOOP_THRESHOLD);
        Self::with_threshold(threshold)
    }

    pub fn with_threshold(threshold: usize) -> Self {
        Self {
            threshold,
            ..Self::default()
        }
    }

    pub fn record_step(&mut self, outcomes: &[StepToolOutcome<'_>]) -> LoopGuardDecision {
        if self.threshold == 0 || outcomes.is_empty() {
            return LoopGuardDecision::Allow;
        }

        let mut has_success = false;
        let mut successful_tools: HashSet<&str> = HashSet::new();
        let mut successful_mutation_paths: HashSet<String> = HashSet::new();
        let mut failures: Vec<(&str, String, Option<String>)> = Vec::new();

        for o in outcomes {
            if !o.is_error {
                has_success = true;
                successful_tools.insert(o.tool_name);
                if is_mutating_file_tool(o.tool_name)
                    && let Some(p) = extract_normalized_path(o.arguments)
                {
                    successful_mutation_paths.insert(p);
                }
                continue;
            }
            if is_ignored_synthetic_result(o.output) {
                continue;
            }
            let category = normalize_error_category(o.output);
            let path = extract_normalized_path(o.arguments);
            failures.push((o.tool_name, category, path));
        }

        for tool in successful_tools {
            let prefix = format!("{tool}\0");
            self.persistent_signature_counts
                .retain(|k, _| !k.starts_with(&prefix));
        }

        for (tool, category, _) in &failures {
            let key = format!("{tool}\0{category}");
            let count = self.persistent_signature_counts.entry(key).or_insert(0);
            *count += 1;
            if *count >= self.threshold {
                return LoopGuardDecision::Tripped {
                    kind: LoopGuardKind::Signature,
                    threshold: self.threshold,
                    message: format!(
                        "Stopped repeated failure loop: `{tool}` failed {} times with `{category}`. Fix parameters or choose another approach.",
                        self.threshold
                    ),
                };
            }
        }

        for (_, _, path_opt) in &failures {
            if let Some(path) = path_opt
                && !successful_mutation_paths.contains(path)
            {
                let count = self.path_counts.entry(path.clone()).or_insert(0);
                *count += 1;
                if *count >= self.threshold {
                    return LoopGuardDecision::Tripped {
                        kind: LoopGuardKind::Path,
                        threshold: self.threshold,
                        message: format!(
                            "Stopped repeated failure loop on path `{path}` ({} consecutive failures).",
                            self.threshold
                        ),
                    };
                }
            }
        }

        if has_success {
            self.signature_counts.clear();
            self.category_counts.clear();
            for p in &successful_mutation_paths {
                self.path_counts.remove(p);
            }
            return LoopGuardDecision::Allow;
        }

        for (tool, category, _) in &failures {
            let sig_key = format!("{tool}\0{category}");
            let sig_count = self.signature_counts.entry(sig_key).or_insert(0);
            *sig_count += 1;
            if *sig_count >= self.threshold {
                return LoopGuardDecision::Tripped {
                    kind: LoopGuardKind::Signature,
                    threshold: self.threshold,
                    message: format!(
                        "Stopped repeated `{tool}` failures (`{category}` occurred {} times).",
                        self.threshold
                    ),
                };
            }
            let cat_count = self.category_counts.entry(category.clone()).or_insert(0);
            *cat_count += 1;
            if *cat_count >= self.threshold {
                return LoopGuardDecision::Tripped {
                    kind: LoopGuardKind::Category,
                    threshold: self.threshold,
                    message: format!(
                        "Stopped repeated error category `{category}` ({} consecutive failures).",
                        self.threshold
                    ),
                };
            }
        }

        LoopGuardDecision::Allow
    }
}

fn is_mutating_file_tool(name: &str) -> bool {
    matches!(
        name,
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" | "edit" | "write"
    )
}

fn extract_normalized_path(args: &Value) -> Option<String> {
    args.get("file_path")
        .or_else(|| args.get("path"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn is_ignored_synthetic_result(output: &str) -> bool {
    let lower = output.trim().to_ascii_lowercase();
    let stripped = lower
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim()
        .strip_prefix("error:")
        .unwrap_or(&lower)
        .trim();
    stripped == "interrupted by user"
        || stripped.starts_with("request interrupted by user")
        || stripped == "user rejected tool use"
        || stripped.starts_with("permission denied")
        || stripped.starts_with("tool blocked in read-only")
}

fn normalize_error_category(output: &str) -> String {
    let first_line = output
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("unknown_error")
        .trim()
        .to_ascii_lowercase();
    first_line
        .chars()
        .take(MAX_FALLBACK_CATEGORY_LENGTH)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn trips_after_threshold_identical_tool_failures() {
        let mut guard = ToolFailureLoopGuard::with_threshold(3);
        let args = json!({"file_path": "missing.rs"});
        for _ in 0..2 {
            assert_eq!(
                guard.record_step(&[StepToolOutcome {
                    tool_name: "Read",
                    arguments: &args,
                    output: "No such file or directory",
                    is_error: true,
                }]),
                LoopGuardDecision::Allow
            );
        }
        let d = guard.record_step(&[StepToolOutcome {
            tool_name: "Read",
            arguments: &args,
            output: "No such file or directory",
            is_error: true,
        }]);
        assert!(matches!(d, LoopGuardDecision::Tripped { .. }));
    }

    #[test]
    fn resets_persistent_signature_counts_when_tool_succeeds() {
        let mut guard = ToolFailureLoopGuard::with_threshold(3);
        let a = json!({"file_path": "a.rs"});
        let b = json!({"file_path": "b.rs"});
        let c = json!({"file_path": "c.rs"});
        let d = json!({"file_path": "d.rs"});
        for p in [&a, &b] {
            assert_eq!(
                guard.record_step(&[StepToolOutcome {
                    tool_name: "Read",
                    arguments: p,
                    output: "missing",
                    is_error: true,
                }]),
                LoopGuardDecision::Allow
            );
        }
        assert_eq!(
            guard.record_step(&[StepToolOutcome {
                tool_name: "Read",
                arguments: &c,
                output: "1 | fn main() {}",
                is_error: false,
            }]),
            LoopGuardDecision::Allow
        );
        // Two more failures on new paths must not trip because persistent signature counter reset on success.
        for p in [&c, &d] {
            assert_eq!(
                guard.record_step(&[StepToolOutcome {
                    tool_name: "Read",
                    arguments: p,
                    output: "missing",
                    is_error: true,
                }]),
                LoopGuardDecision::Allow
            );
        }
    }
}
