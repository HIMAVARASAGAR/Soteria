//! Bounded SubagentOrchestrator with monotonic permission inheritance,
//! cycle/depth limits, and scheduler concurrency control (`src/runtime/SubagentOrchestrator.ts`).

use crate::scheduler::ExecutionScheduler;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

pub const DEFAULT_MAX_DEPTH: usize = 3;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PermissionBoundary {
    pub allowed_tools: Option<Vec<String>>,
    pub denied_tools: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectiveSubagentPermissions {
    pub allowed_tools: Option<Vec<String>>,
    pub denied_tools: Vec<String>,
}

/// Enforces monotonic narrowing: child inherits all parent denials and cannot escalate beyond parent allowlist.
pub fn enforce_subagent_permission_boundary(
    parent: Option<&PermissionBoundary>,
    requested_tools: Option<&[String]>,
) -> EffectiveSubagentPermissions {
    let denied_set: HashSet<String> = parent
        .map(|p| p.denied_tools.iter().cloned().collect())
        .unwrap_or_default();
    let parent_allowed: Option<HashSet<String>> = parent
        .and_then(|p| p.allowed_tools.as_ref())
        .map(|v| v.iter().cloned().collect());

    let allowed_tools = if let Some(req) = requested_tools {
        Some(
            req.iter()
                .filter(|t| {
                    !denied_set.contains(*t)
                        && parent_allowed.as_ref().is_none_or(|pa| pa.contains(*t))
                })
                .cloned()
                .collect(),
        )
    } else {
        parent_allowed.map(|pa| pa.into_iter().filter(|t| !denied_set.contains(t)).collect())
    };

    let mut denied: Vec<String> = denied_set.into_iter().collect();
    denied.sort();
    EffectiveSubagentPermissions {
        allowed_tools,
        denied_tools: denied,
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SubagentExecutionTelemetry {
    pub task_id: String,
    pub agent_type: String,
    pub depth: usize,
    pub wall_time_ms: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub tool_calls: usize,
    pub redundant_reads: usize,
    pub failed_tools: usize,
    pub retries: usize,
    pub completion_verified: bool,
    pub summary_bytes: usize,
    pub succeeded: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OrchestrationMetricsSnapshot {
    pub total_runs: usize,
    pub succeeded_runs: usize,
    pub failed_runs: usize,
    pub deduplicated_hits: usize,
    pub total_wall_time_ms: u64,
    pub total_input_tokens: u64,
    pub total_output_tokens: u64,
    pub total_tool_calls: usize,
    pub total_redundant_reads: usize,
    pub total_failed_tools: usize,
    pub recent: Vec<SubagentExecutionTelemetry>,
}

#[derive(Clone, Default)]
pub struct OrchestrationTelemetryCollector {
    inner: Arc<Mutex<OrchestrationTelemetryInner>>,
}

#[derive(Default)]
struct OrchestrationTelemetryInner {
    deduplicated_hits: usize,
    records: Vec<SubagentExecutionTelemetry>,
}

impl OrchestrationTelemetryCollector {
    pub fn record(&self, item: SubagentExecutionTelemetry) {
        let mut g = self.inner.lock().expect("telemetry mutex");
        g.records.push(item);
        if g.records.len() > 256 {
            let excess = g.records.len() - 256;
            g.records.drain(..excess);
        }
    }

    pub fn record_dedup_hit(&self) {
        self.inner
            .lock()
            .expect("telemetry mutex")
            .deduplicated_hits += 1;
    }

    pub fn snapshot(&self) -> OrchestrationMetricsSnapshot {
        let g = self.inner.lock().expect("telemetry mutex");
        let total_runs = g.records.len();
        let succeeded_runs = g.records.iter().filter(|r| r.succeeded).count();
        let failed_runs = total_runs - succeeded_runs;
        let recent = g.records.iter().rev().take(10).cloned().collect();
        OrchestrationMetricsSnapshot {
            total_runs,
            succeeded_runs,
            failed_runs,
            deduplicated_hits: g.deduplicated_hits,
            total_wall_time_ms: g.records.iter().map(|r| r.wall_time_ms).sum(),
            total_input_tokens: g.records.iter().map(|r| r.input_tokens).sum(),
            total_output_tokens: g.records.iter().map(|r| r.output_tokens).sum(),
            total_tool_calls: g.records.iter().map(|r| r.tool_calls).sum(),
            total_redundant_reads: g.records.iter().map(|r| r.redundant_reads).sum(),
            total_failed_tools: g.records.iter().map(|r| r.failed_tools).sum(),
            recent,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SubagentRunOutput {
    pub summary: String,
    pub evidence_refs: Vec<String>,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub tool_calls: usize,
    pub redundant_reads: usize,
    pub failed_tools: usize,
    pub retries: usize,
    pub completion_verified: bool,
}

#[derive(Debug, Clone)]
pub struct SubagentResult {
    pub task_id: String,
    pub agent_type: String,
    pub summary: String,
    pub evidence_refs: Vec<String>,
    pub duration_ms: u64,
    pub effective_permissions: EffectiveSubagentPermissions,
    pub telemetry: SubagentExecutionTelemetry,
}

#[derive(Clone)]
pub struct SubagentOrchestrator {
    scheduler: ExecutionScheduler,
    max_depth: usize,
    telemetry: OrchestrationTelemetryCollector,
    completed_cache: Arc<Mutex<HashMap<String, SubagentResult>>>,
}

impl SubagentOrchestrator {
    pub fn new(scheduler: ExecutionScheduler, max_depth: Option<usize>) -> Self {
        Self {
            scheduler,
            max_depth: max_depth.unwrap_or(DEFAULT_MAX_DEPTH).max(1),
            telemetry: OrchestrationTelemetryCollector::default(),
            completed_cache: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn telemetry(&self) -> OrchestrationMetricsSnapshot {
        self.telemetry.snapshot()
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn delegate<F, Fut>(
        &self,
        agent_type: &str,
        prompt: &str,
        cwd: &str,
        provider: &str,
        lineage: &[String],
        parent_permissions: Option<&PermissionBoundary>,
        requested_tools: Option<&[String]>,
        cancel: CancellationToken,
        runner: F,
    ) -> Result<SubagentResult, String>
    where
        F: FnOnce(String, EffectiveSubagentPermissions, Vec<String>, CancellationToken) -> Fut
            + Send
            + 'static,
        Fut: std::future::Future<Output = Result<(String, Vec<String>), String>> + Send + 'static,
    {
        self.delegate_with_telemetry(
            agent_type,
            prompt,
            cwd,
            provider,
            lineage,
            parent_permissions,
            requested_tools,
            false,
            cancel,
            |tid, eff, lin, sc| async move {
                let (summary, evidence_refs) = runner(tid, eff, lin, sc).await?;
                Ok(SubagentRunOutput {
                    summary,
                    evidence_refs,
                    input_tokens: 0,
                    output_tokens: 0,
                    tool_calls: 0,
                    redundant_reads: 0,
                    failed_tools: 0,
                    retries: 0,
                    completion_verified: false,
                })
            },
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn delegate_with_telemetry<F, Fut>(
        &self,
        agent_type: &str,
        prompt: &str,
        cwd: &str,
        provider: &str,
        lineage: &[String],
        parent_permissions: Option<&PermissionBoundary>,
        requested_tools: Option<&[String]>,
        allow_cached_reuse: bool,
        cancel: CancellationToken,
        runner: F,
    ) -> Result<SubagentResult, String>
    where
        F: FnOnce(String, EffectiveSubagentPermissions, Vec<String>, CancellationToken) -> Fut
            + Send
            + 'static,
        Fut: std::future::Future<Output = Result<SubagentRunOutput, String>> + Send + 'static,
    {
        if lineage.len() >= self.max_depth {
            return Err(format!(
                "Subagent depth limit ({}) exceeded: {} -> {}",
                self.max_depth,
                lineage.join(" -> "),
                agent_type
            ));
        }

        let cycle_key = format!("{agent_type}:{cwd}");
        if lineage.contains(&cycle_key) {
            return Err(format!(
                "Recursive subagent delegation cycle detected for \"{cycle_key}\""
            ));
        }

        let effective = enforce_subagent_permission_boundary(parent_permissions, requested_tools);
        let mut child_lineage = lineage.to_vec();
        child_lineage.push(cycle_key);

        let task_id = Uuid::new_v4().to_string();
        let exec_digest = {
            let mut h = Sha256::new();
            h.update(agent_type.as_bytes());
            h.update(b":");
            h.update(cwd.as_bytes());
            h.update(b":");
            h.update(prompt.as_bytes());
            hex::encode(h.finalize())
        };
        if allow_cached_reuse
            && let Some(cached) = self
                .completed_cache
                .lock()
                .expect("orchestrator cache")
                .get(&exec_digest)
                .cloned()
        {
            self.telemetry.record_dedup_hit();
            return Ok(cached);
        }

        let started = Instant::now();
        let tid = task_id.clone();
        let eff_clone = effective.clone();
        let child_lin = child_lineage;

        let res: Result<Result<SubagentRunOutput, String>, _> = self
            .scheduler
            .execute(provider, &task_id, cancel, move |_, slot_cancel| {
                runner(tid, eff_clone, child_lin, slot_cancel)
            })
            .await;

        let wall_time_ms = started.elapsed().as_millis() as u64;
        let out = match res {
            Ok(Ok(v)) => v,
            Ok(Err(e)) => {
                self.telemetry.record(SubagentExecutionTelemetry {
                    task_id,
                    agent_type: agent_type.to_string(),
                    depth: lineage.len() + 1,
                    wall_time_ms,
                    succeeded: false,
                    ..Default::default()
                });
                return Err(e);
            }
            Err(se) => {
                self.telemetry.record(SubagentExecutionTelemetry {
                    task_id,
                    agent_type: agent_type.to_string(),
                    depth: lineage.len() + 1,
                    wall_time_ms,
                    succeeded: false,
                    ..Default::default()
                });
                return Err(se.to_string());
            }
        };

        let telemetry = SubagentExecutionTelemetry {
            task_id: task_id.clone(),
            agent_type: agent_type.to_string(),
            depth: lineage.len() + 1,
            wall_time_ms,
            input_tokens: out.input_tokens,
            output_tokens: out.output_tokens,
            tool_calls: out.tool_calls,
            redundant_reads: out.redundant_reads,
            failed_tools: out.failed_tools,
            retries: out.retries,
            completion_verified: out.completion_verified,
            summary_bytes: out.summary.len(),
            succeeded: true,
        };
        self.telemetry.record(telemetry.clone());

        let result = SubagentResult {
            task_id,
            agent_type: agent_type.to_string(),
            summary: out.summary,
            evidence_refs: out.evidence_refs,
            duration_ms: wall_time_ms,
            effective_permissions: effective,
            telemetry,
        };
        if allow_cached_reuse {
            self.completed_cache
                .lock()
                .expect("orchestrator cache")
                .insert(exec_digest, result.clone());
        }
        Ok(result)
    }
}
