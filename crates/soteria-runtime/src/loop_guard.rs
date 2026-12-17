//! Per-turn retry limits for tools, files and recurring errors.

use serde_json::Value;
use std::collections::{HashMap, HashSet};

pub const DEFAULT_TOOL_FAILURE_LOOP_THRESHOLD: usize = 3;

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
    limit: usize,
    by_tool: HashMap<String, HashMap<String, usize>>,
    by_file: HashMap<String, usize>,
    consecutive: HashMap<String, usize>,
}

pub struct StepToolOutcome<'a> {
    pub tool_name: &'a str,
    pub arguments: &'a Value,
    pub output: &'a str,
    pub is_error: bool,
}

impl StepToolOutcome<'_> {
    fn file(&self) -> Option<&str> {
        let key = self
            .arguments
            .get("file_path")
            .or_else(|| self.arguments.get("path"))?;
        let value = key.as_str()?.trim();
        (!value.is_empty()).then_some(value)
    }

    fn failure(&self) -> Option<String> {
        if !self.is_error {
            return None;
        }
        let text = self.output.trim().to_ascii_lowercase();
        let event = text.trim_matches(['[', ']']).trim();
        let reason = event.strip_prefix("error:").unwrap_or(event).trim();
        // These results describe user decisions, not retries of a failed operation.
        if matches!(reason, "interrupted by user" | "user rejected tool use")
            || [
                "permission denied",
                "request interrupted by user",
                "tool blocked in read-only",
            ]
            .iter()
            .any(|prefix| reason.starts_with(prefix))
        {
            return None;
        }
        Some(
            text.lines()
                .next()
                .unwrap_or("unknown_error")
                .trim_end()
                .chars()
                .take(120)
                .collect(),
        )
    }
}

fn reached(counts: &mut HashMap<String, usize>, key: &str, limit: usize) -> bool {
    let total = counts.entry(key.to_owned()).or_default();
    *total += 1;
    *total >= limit
}

impl ToolFailureLoopGuard {
    pub fn from_env() -> Self {
        let setting = std::env::var("CLAUDE_CODE_TOOL_FAILURE_LOOP_THRESHOLD");
        Self::with_threshold(
            setting
                .ok()
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or(DEFAULT_TOOL_FAILURE_LOOP_THRESHOLD),
        )
    }

    pub fn with_threshold(limit: usize) -> Self {
        Self {
            limit,
            ..Self::default()
        }
    }

    fn stop(&self, kind: LoopGuardKind, detail: String) -> LoopGuardDecision {
        LoopGuardDecision::Tripped {
            kind,
            threshold: self.limit,
            message: format!(
                "Soteria stopped a retry loop after {} failures. {detail}",
                self.limit
            ),
        }
    }

    pub fn record_step(&mut self, outcomes: &[StepToolOutcome<'_>]) -> LoopGuardDecision {
        if self.limit == 0 {
            return LoopGuardDecision::Allow;
        }
        // A parallel batch has no completion order. Apply all resets before counting.
        let mut progress = false;
        let mut changed = HashSet::new();
        for item in outcomes.iter().filter(|o| !o.is_error) {
            progress = true;
            self.by_tool.remove(item.tool_name);
            if matches!(
                item.tool_name,
                "Write" | "write" | "Edit" | "edit" | "MultiEdit" | "NotebookEdit"
            ) && let Some(path) = item.file()
            {
                changed.insert(path);
                self.by_file.remove(path);
            }
        }
        if progress {
            self.consecutive.clear();
        }

        // Prefer a matching tool and error over a path, then a cross-tool error.
        let mut file_hit = None;
        let mut error_hit = None;
        for item in outcomes {
            let Some(reason) = item.failure() else {
                continue;
            };
            let tool = item.tool_name;
            let errors = self.by_tool.entry(tool.to_owned()).or_default();
            if reached(errors, &reason, self.limit) {
                return self.stop(
                    LoopGuardKind::Signature,
                    format!("Check the arguments for {tool} ({reason})."),
                );
            }
            if let Some(path) = item.file()
                && !changed.contains(path)
                && reached(&mut self.by_file, path, self.limit)
            {
                file_hit.get_or_insert(path);
            }
            if !progress && reached(&mut self.consecutive, &reason, self.limit) {
                error_hit.get_or_insert(reason);
            }
        }
        if let Some(path) = file_hit {
            return self.stop(
                LoopGuardKind::Path,
                format!("Review the target file `{path}`."),
            );
        }
        if let Some(reason) = error_hit {
            return self.stop(
                LoopGuardKind::Category,
                format!("The tools reported the same error ({reason})."),
            );
        }
        LoopGuardDecision::Allow
    }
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

    #[test]
    fn distinguishes_file_and_cross_tool_limits() {
        let args = json!({"path": "src/lib.rs"});
        let first = StepToolOutcome {
            tool_name: "Read",
            arguments: &args,
            output: "missing",
            is_error: true,
        };
        let other = StepToolOutcome {
            tool_name: "Edit",
            output: "invalid",
            ..first
        };
        let mut guard = ToolFailureLoopGuard::with_threshold(2);
        assert!(matches!(
            guard.record_step(&[first, other]),
            LoopGuardDecision::Tripped {
                kind: LoopGuardKind::Path,
                ..
            }
        ));
        let mut guard = ToolFailureLoopGuard::with_threshold(2);
        let empty = Value::Null;
        let a = StepToolOutcome {
            tool_name: "Read",
            arguments: &empty,
            output: "offline",
            is_error: true,
        };
        let b = StepToolOutcome {
            tool_name: "Fetch",
            ..a
        };
        assert!(matches!(
            guard.record_step(&[a, b]),
            LoopGuardDecision::Tripped {
                kind: LoopGuardKind::Category,
                ..
            }
        ));
    }

    #[test]
    fn successful_write_resets_file_and_user_cancellation_is_ignored() {
        let args = json!({"file_path": "notes"});
        let mut guard = ToolFailureLoopGuard::with_threshold(2);
        for _ in 0..3 {
            let read = StepToolOutcome {
                tool_name: "Read",
                arguments: &args,
                output: "missing",
                is_error: true,
            };
            let write = StepToolOutcome {
                tool_name: "Write",
                is_error: false,
                ..read
            };
            let reset = StepToolOutcome {
                is_error: false,
                ..read
            };
            let cancelled = StepToolOutcome {
                tool_name: "Edit",
                output: "[Interrupted by user]",
                ..read
            };
            assert_eq!(guard.record_step(&[read]), LoopGuardDecision::Allow);
            assert_eq!(
                guard.record_step(&[write, reset, cancelled]),
                LoopGuardDecision::Allow
            );
        }
    }
}
