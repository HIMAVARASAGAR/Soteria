//! Bounded SubagentOrchestrator with monotonic permission inheritance,
//! cycle/depth limits, and scheduler concurrency control (`src/runtime/SubagentOrchestrator.ts`).

use crate::scheduler::ExecutionScheduler;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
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

#[derive(Debug, Clone)]
pub struct SubagentResult {
    pub task_id: String,
    pub agent_type: String,
    pub summary: String,
    pub evidence_refs: Vec<String>,
    pub duration_ms: u64,
    pub effective_permissions: EffectiveSubagentPermissions,
}

pub struct SubagentOrchestrator {
    scheduler: ExecutionScheduler,
    max_depth: usize,
}

impl SubagentOrchestrator {
    pub fn new(scheduler: ExecutionScheduler, max_depth: Option<usize>) -> Self {
        Self {
            scheduler,
            max_depth: max_depth.unwrap_or(DEFAULT_MAX_DEPTH).max(1),
        }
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
        let _exec_digest = {
            let mut h = Sha256::new();
            h.update(agent_type.as_bytes());
            h.update(prompt.as_bytes());
            hex::encode(h.finalize())
        };

        let started = Instant::now();
        let tid = task_id.clone();
        let eff_clone = effective.clone();
        let child_lin = child_lineage;

        let res: Result<Result<(String, Vec<String>), String>, _> = self
            .scheduler
            .execute(provider, &task_id, cancel, move |_, slot_cancel| {
                runner(tid, eff_clone, child_lin, slot_cancel)
            })
            .await;

        let (summary, evidence_refs) = match res {
            Ok(Ok(v)) => v,
            Ok(Err(e)) => return Err(e),
            Err(se) => return Err(se.to_string()),
        };

        Ok(SubagentResult {
            task_id,
            agent_type: agent_type.to_string(),
            summary,
            evidence_refs,
            duration_ms: started.elapsed().as_millis() as u64,
            effective_permissions: effective,
        })
    }
}
