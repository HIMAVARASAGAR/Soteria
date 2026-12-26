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
    Warn {
        message: String,
    },
    Tripped {
        kind: LoopGuardKind,
        threshold: usize,
        message: String,
    },
}

#[derive(Debug, PartialEq, Eq, Hash)]
enum Counter {
    Operation(String, String),
    File(String),
    Streak(String),
}

#[derive(Debug, Default)]
pub struct ToolFailureLoopGuard {
    limit: usize,
    totals: HashMap<Counter, usize>,
}

pub struct StepToolOutcome<'a> {
    pub tool_name: &'a str,
    pub arguments: &'a Value,
    pub output: &'a str,
    pub is_error: bool,
}

fn target(args: &Value) -> Option<&str> {
    ["file_path", "path"]
        .into_iter()
        .find_map(|key| args.get(key))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

// Ignore policy and user decisions only for counting. Other errors retain
// their original wrappers in the signature, even when they share a cause.
fn fingerprint(output: &str) -> Option<String> {
    let normalized = output.trim().to_ascii_lowercase();
    let inner = normalized.trim_matches(&['[', ']'][..]).trim();
    let decision = inner.strip_prefix("error:").map_or(inner, str::trim);
    match decision {
        "user rejected tool use" | "interrupted by user" => return None,
        s if s.starts_with("request interrupted by user")
            || s.starts_with("tool blocked in read-only")
            || s.starts_with("permission denied") =>
        {
            return None;
        }
        _ => {}
    }
    let line = normalized
        .lines()
        .next()
        .unwrap_or("unknown_error")
        .trim_end();
    let end = line
        .char_indices()
        .nth(120)
        .map_or(line.len(), |(offset, _)| offset);
    Some(line[..end].to_owned())
}

#[derive(Default)]
struct Progress<'a> {
    tools: HashSet<&'a str>,
    files: HashSet<&'a str>,
}

impl<'a> Progress<'a> {
    fn in_batch(batch: &'a [StepToolOutcome<'_>]) -> Self {
        let mut progress = Self::default();
        for entry in batch {
            if entry.is_error {
                continue;
            }
            progress.tools.insert(entry.tool_name);
            if [
                "Edit",
                "Write",
                "MultiEdit",
                "NotebookEdit",
                "edit",
                "write",
            ]
            .contains(&entry.tool_name)
            {
                progress.files.extend(target(entry.arguments));
            }
        }
        progress
    }

    fn preserves(&self, key: &Counter) -> bool {
        match key {
            Counter::Operation(tool, _) => !self.tools.contains(tool.as_str()),
            Counter::File(file) => !self.files.contains(file.as_str()),
            Counter::Streak(_) => false,
        }
    }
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

    fn count(&mut self, key: Counter) -> usize {
        let n = self.totals.entry(key).or_insert(0);
        *n += 1;
        *n
    }

    pub fn record_step(&mut self, outcomes: &[StepToolOutcome<'_>]) -> LoopGuardDecision {
        if self.limit == 0 {
            return LoopGuardDecision::Allow;
        }
        let progress = Progress::in_batch(outcomes);
        let stalled = progress.tools.is_empty();
        if !stalled {
            self.totals.retain(|key, _| progress.preserves(key));
        }

        // Delay lower-priority decisions while still recording subsequent failures.
        let mut pending = None;
        let mut warning: Option<String> = None;
        let warn_at = (self.limit >= 3).then_some(self.limit - 1);

        for failure in outcomes.iter().filter(|item| item.is_error) {
            let Some(error) = fingerprint(failure.output) else {
                continue;
            };
            let name = failure.tool_name;
            let op_count = self.count(Counter::Operation(name.into(), error.clone()));
            if op_count >= self.limit {
                return self.stop(
                    LoopGuardKind::Signature,
                    format!("Check the arguments for {name} ({error})."),
                );
            }
            if warn_at == Some(op_count) {
                warning.get_or_insert_with(|| {
                    format!(
                        "Warning: `{name}` failed {op_count}/{} times with the same error ({error}). Change approach, re-read the target file, or inspect the error before retrying—one more identical failure will stop this turn.",
                        self.limit
                    )
                });
            }
            if let Some(file) = target(failure.arguments)
                && !progress.files.contains(file)
            {
                let file_count = self.count(Counter::File(file.into()));
                if file_count >= self.limit && !matches!(pending, Some(Counter::File(_))) {
                    pending = Some(Counter::File(file.into()));
                } else if warn_at == Some(file_count) {
                    warning.get_or_insert_with(|| {
                        format!(
                            "Warning: operations on `{file}` have failed {file_count}/{} times. Re-read `{file}` to verify its exact contents before retrying.",
                            self.limit
                        )
                    });
                }
            }
            if stalled {
                let streak_count = self.count(Counter::Streak(error.clone()));
                if streak_count >= self.limit {
                    pending.get_or_insert(Counter::Streak(error));
                } else if warn_at == Some(streak_count) {
                    warning.get_or_insert_with(|| {
                        format!(
                            "Warning: repeated tool failure ({streak_count}/{}) ({error}). Change approach before retrying.",
                            self.limit
                        )
                    });
                }
            }
        }
        match pending {
            Some(Counter::File(file)) => self.stop(
                LoopGuardKind::Path,
                format!("Review the target file `{file}`."),
            ),
            Some(Counter::Streak(error)) => self.stop(
                LoopGuardKind::Category,
                format!("The tools reported the same error ({error})."),
            ),
            _ => match warning {
                Some(message) => LoopGuardDecision::Warn { message },
                None => LoopGuardDecision::Allow,
            },
        }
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
        assert_eq!(
            guard.record_step(&[StepToolOutcome {
                tool_name: "Read",
                arguments: &args,
                output: "No such file or directory",
                is_error: true,
            }]),
            LoopGuardDecision::Allow
        );
        let warn = guard.record_step(&[StepToolOutcome {
            tool_name: "Read",
            arguments: &args,
            output: "No such file or directory",
            is_error: true,
        }]);
        assert!(matches!(warn, LoopGuardDecision::Warn { .. }));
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
        assert_eq!(
            guard.record_step(&[StepToolOutcome {
                tool_name: "Read",
                arguments: &a,
                output: "missing",
                is_error: true,
            }]),
            LoopGuardDecision::Allow
        );
        assert!(matches!(
            guard.record_step(&[StepToolOutcome {
                tool_name: "Read",
                arguments: &b,
                output: "missing",
                is_error: true,
            }]),
            LoopGuardDecision::Warn { .. }
        ));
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
        assert_eq!(
            guard.record_step(&[StepToolOutcome {
                tool_name: "Read",
                arguments: &c,
                output: "missing",
                is_error: true,
            }]),
            LoopGuardDecision::Allow
        );
        assert!(matches!(
            guard.record_step(&[StepToolOutcome {
                tool_name: "Read",
                arguments: &d,
                output: "missing",
                is_error: true,
            }]),
            LoopGuardDecision::Warn { .. }
        ));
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

#[cfg(test)]
mod batch_regression {
    use super::*;
    use serde_json::json;
    #[test]
    fn first_signature_overrides_pending_file_and_category() {
        let ctx = json!({"path":"x"});
        let fail = |name| StepToolOutcome {
            tool_name: name,
            arguments: &ctx,
            output: "same",
            is_error: true,
        };
        let mut g = ToolFailureLoopGuard::with_threshold(2);
        assert!(matches!(
            g.record_step(&[fail("a"), fail("b"), fail("b")]),
            LoopGuardDecision::Tripped {
                kind: LoopGuardKind::Signature,
                ..
            }
        ));
        assert_eq!(
            ToolFailureLoopGuard::default().record_step(&[fail("a"), fail("a")]),
            LoopGuardDecision::Allow
        );
    }
    #[test]
    fn decisions_and_unicode_are_distinct() {
        assert_eq!(fingerprint(" [ERROR: User rejected tool use] "), None);
        assert_eq!(fingerprint("Permission denied: x"), None);
        assert_eq!(fingerprint("   "), Some("unknown_error".into()));
        assert_eq!(
            fingerprint(&format!("{}z\nmore", "λ".repeat(120))),
            Some("λ".repeat(120))
        );
        assert_eq!(target(&json!({"file_path":null,"path":"a"})), None);
    }
    #[test]
    fn batch_resets_are_order_independent() {
        for reverse in [true, false] {
            let args = json!({"file_path":" a "});
            let mut batch = ["Read", "Edit"].map(|tool_name| StepToolOutcome {
                tool_name,
                arguments: &args,
                output: "oops",
                is_error: tool_name == "Read",
            });
            if reverse {
                batch.reverse();
            }
            let mut g = ToolFailureLoopGuard::with_threshold(2);
            let old = StepToolOutcome {
                tool_name: "Other",
                arguments: &args,
                output: "oops",
                is_error: true,
            };
            g.record_step(&[old]);
            assert_eq!(g.record_step(&batch), LoopGuardDecision::Allow);
        }
    }
}
