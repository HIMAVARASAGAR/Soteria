//! Versioned typed semantic event stream, deterministic replay reducer, and runtime events.

use crate::workbench::{
    ApprovalChoice, CapabilityStatusSummary, CheckpointRecord, Evidence, ExecutionProfile,
    ExecutionTier, FileChangeRecord, Finding, FindingStatus, Investigation, InvestigationStatus,
    NetworkEgressClass, Observable, Scope, StructuredApprovalRequest, TaskStatus, TestRunRecord,
    ToolCallState, ToolExecutionRecord, WorkbenchReport, WorkbenchState, WorkbenchTask,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const SEMANTIC_EVENT_SCHEMA_VERSION: u16 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionPhase {
    Queued,
    Preparation,
    Connect,
    ProviderWait,
    Reasoning,
    Generation,
    Tool,
    Approval,
    RetryBackoff,
    Compaction,
    Cancelled,
    Completed,
}

impl ExecutionPhase {
    pub fn display_label(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Preparation => "preparation",
            Self::Connect => "connect",
            Self::ProviderWait => "provider wait",
            Self::Reasoning => "reasoning",
            Self::Generation => "generation",
            Self::Tool => "tool",
            Self::Approval => "approval",
            Self::RetryBackoff => "retry backoff",
            Self::Compaction => "compaction",
            Self::Cancelled => "cancelled",
            Self::Completed => "completed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SemanticEvent {
    #[serde(rename = "session.started")]
    SessionStarted {
        session_id: String,
        cwd: String,
        resumed: bool,
    },
    #[serde(rename = "trust.decision_changed")]
    TrustDecisionChanged {
        trust_mode: String,
        scope: String,
        persistence: String,
    },
    #[serde(rename = "scope.created")]
    ScopeCreated {
        investigation_id: String,
        title: String,
        scope: Scope,
    },
    #[serde(rename = "scope.updated")]
    ScopeUpdated { scope: Scope },
    #[serde(rename = "capability.detected")]
    CapabilityDetected { capability: CapabilityStatusSummary },
    #[serde(rename = "tool.queued")]
    ToolQueued {
        tool_use_id: String,
        tool_name: String,
        execution_tier: ExecutionTier,
        summary: Option<String>,
    },
    #[serde(rename = "tool.started")]
    ToolStarted {
        tool_use_id: String,
        tool_name: String,
        execution_tier: ExecutionTier,
        summary: Option<String>,
    },
    #[serde(rename = "tool.progress")]
    ToolProgress {
        tool_use_id: String,
        summary: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail_line: Option<String>,
    },
    #[serde(rename = "tool.completed")]
    ToolCompleted {
        tool_use_id: String,
        tool_name: Option<String>,
        summary: Option<String>,
    },
    #[serde(rename = "tool.failed")]
    ToolFailed { tool_use_id: String, error: String },
    #[serde(rename = "tool.cancelled")]
    ToolCancelled {
        tool_use_id: String,
        reason: Option<String>,
    },
    #[serde(rename = "tool.timed_out")]
    ToolTimedOut {
        tool_use_id: String,
        timeout_ms: Option<u64>,
    },
    #[serde(rename = "observable.discovered")]
    ObservableDiscovered { observable: Observable },
    #[serde(rename = "evidence.recorded")]
    EvidenceRecorded { evidence: Evidence },
    #[serde(rename = "finding.created")]
    FindingCreated { finding: Finding },
    #[serde(rename = "finding.updated")]
    FindingUpdated {
        finding_id: String,
        status: Option<FindingStatus>,
        interpretation: Option<String>,
        remediation: Option<String>,
        linked_task_id: Option<String>,
        verified_at: Option<String>,
    },
    #[serde(rename = "approval.requested")]
    ApprovalRequested { approval: StructuredApprovalRequest },
    #[serde(rename = "approval.granted")]
    ApprovalGranted {
        request_id: String,
        choice: ApprovalChoice,
    },
    #[serde(rename = "approval.denied")]
    ApprovalDenied {
        request_id: String,
        reason: Option<String>,
    },
    #[serde(rename = "file.changed")]
    FileChanged { change: FileChangeRecord },
    #[serde(rename = "test.completed")]
    TestCompleted { test_run: TestRunRecord },
    #[serde(rename = "task.created")]
    TaskCreated { task: WorkbenchTask },
    #[serde(rename = "task.assigned")]
    TaskAssigned {
        task_id: String,
        owner_agent_id: String,
        worktree: Option<String>,
    },
    #[serde(rename = "task.updated")]
    TaskUpdated {
        task_id: String,
        status: TaskStatus,
        summary: Option<String>,
        artifacts: Option<Vec<String>>,
    },
    #[serde(rename = "task.completed")]
    TaskCompleted {
        task_id: String,
        status: TaskStatus,
        summary: Option<String>,
        artifacts: Option<Vec<String>>,
    },
    #[serde(rename = "checkpoint.created")]
    CheckpointCreated { checkpoint: CheckpointRecord },
    #[serde(rename = "report.generated")]
    ReportGenerated { report: WorkbenchReport },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SemanticEventEnvelope {
    pub seq: u64,
    #[serde(default = "default_schema_version")]
    pub schema_version: u16,
    pub timestamp: String,
    pub session_id: String,
    pub event: SemanticEvent,
}

fn default_schema_version() -> u16 {
    SEMANTIC_EVENT_SCHEMA_VERSION
}

fn ensure_investigation<'a>(
    state: &'a mut WorkbenchState,
    timestamp: &str,
) -> &'a mut Investigation {
    if state.investigation.is_none() {
        let workspace_roots = state.cwd.iter().cloned().collect();
        let scope = Scope {
            id: format!("scope-{}", state.session_id),
            created_at: timestamp.to_string(),
            updated_at: timestamp.to_string(),
            authorized_targets: Vec::new(),
            allowed_domains: Vec::new(),
            allowed_cidrs: Vec::new(),
            allow_private_networks: false,
            workspace_roots,
            network_egress: NetworkEgressClass::None,
            execution_profile: ExecutionProfile::InspectOnly,
            active: true,
        };
        state.investigation = Some(Investigation {
            id: format!("inv-{}", state.session_id),
            session_id: state.session_id.clone(),
            title: "Default Session Investigation".into(),
            status: InvestigationStatus::Active,
            scope,
            observables: HashMap::new(),
            evidence: HashMap::new(),
            findings: HashMap::new(),
            reports: Vec::new(),
            created_at: timestamp.to_string(),
            updated_at: timestamp.to_string(),
        });
    }
    state.investigation.as_mut().expect("initialized")
}

/// Pure, side-effect-free deterministic reducer mirroring `applySemanticEvent` in TypeScript.
pub fn apply_semantic_event(state: &mut WorkbenchState, envelope: &SemanticEventEnvelope) {
    let ts = &envelope.timestamp;
    match &envelope.event {
        SemanticEvent::SessionStarted {
            session_id,
            cwd,
            resumed: _,
        } => {
            state.session_id = session_id.clone();
            state.cwd = Some(cwd.clone());
            if state.started_at.is_none() {
                state.started_at = Some(ts.clone());
            }
        }
        // A session audit record must never restore privileges on replay.
        SemanticEvent::TrustDecisionChanged { .. } => {}
        SemanticEvent::ScopeCreated {
            investigation_id,
            title,
            scope,
        } => {
            let existing = state.investigation.take();
            state.investigation = Some(Investigation {
                id: investigation_id.clone(),
                session_id: state.session_id.clone(),
                title: title.clone(),
                status: existing
                    .as_ref()
                    .map(|i| i.status)
                    .unwrap_or(InvestigationStatus::Active),
                scope: scope.clone(),
                observables: existing
                    .as_ref()
                    .map(|i| i.observables.clone())
                    .unwrap_or_default(),
                evidence: existing
                    .as_ref()
                    .map(|i| i.evidence.clone())
                    .unwrap_or_default(),
                findings: existing
                    .as_ref()
                    .map(|i| i.findings.clone())
                    .unwrap_or_default(),
                reports: existing
                    .as_ref()
                    .map(|i| i.reports.clone())
                    .unwrap_or_default(),
                created_at: existing
                    .as_ref()
                    .map(|i| i.created_at.clone())
                    .unwrap_or_else(|| ts.clone()),
                updated_at: ts.clone(),
            });
        }
        SemanticEvent::ScopeUpdated { scope } => {
            let inv = ensure_investigation(state, ts);
            inv.scope = scope.clone();
            inv.scope.updated_at = ts.clone();
            inv.updated_at = ts.clone();
        }
        SemanticEvent::CapabilityDetected { capability } => {
            state
                .capabilities
                .insert(capability.id.clone(), capability.clone());
        }
        SemanticEvent::ToolQueued {
            tool_use_id,
            tool_name,
            execution_tier,
            summary,
        } => {
            state.tool_calls.insert(
                tool_use_id.clone(),
                ToolExecutionRecord {
                    tool_use_id: tool_use_id.clone(),
                    tool_name: tool_name.clone(),
                    state: ToolCallState::Queued,
                    execution_tier: *execution_tier,
                    summary: summary.clone(),
                    is_error: None,
                    started_at: ts.clone(),
                    completed_at: None,
                },
            );
        }
        SemanticEvent::ToolStarted {
            tool_use_id,
            tool_name,
            execution_tier,
            summary,
        } => {
            let prev = state.tool_calls.get(tool_use_id);
            let started_at = prev
                .map(|p| p.started_at.clone())
                .unwrap_or_else(|| ts.clone());
            let next_summary = summary
                .clone()
                .or_else(|| prev.and_then(|p| p.summary.clone()));
            state.tool_calls.insert(
                tool_use_id.clone(),
                ToolExecutionRecord {
                    tool_use_id: tool_use_id.clone(),
                    tool_name: tool_name.clone(),
                    state: ToolCallState::Running,
                    execution_tier: *execution_tier,
                    summary: next_summary,
                    is_error: None,
                    started_at,
                    completed_at: None,
                },
            );
        }
        SemanticEvent::ToolProgress {
            tool_use_id,
            summary,
            ..
        } => {
            if let Some(prev) = state.tool_calls.get_mut(tool_use_id) {
                prev.summary = Some(summary.clone());
            }
        }
        SemanticEvent::ToolCompleted {
            tool_use_id,
            tool_name,
            summary,
        } => {
            let prev = state.tool_calls.get(tool_use_id);
            let record = ToolExecutionRecord {
                tool_use_id: tool_use_id.clone(),
                tool_name: tool_name
                    .clone()
                    .or_else(|| prev.map(|p| p.tool_name.clone()))
                    .unwrap_or_else(|| "unknown".into()),
                state: ToolCallState::Succeeded,
                execution_tier: prev
                    .map(|p| p.execution_tier)
                    .unwrap_or(ExecutionTier::Host),
                summary: summary
                    .clone()
                    .or_else(|| prev.and_then(|p| p.summary.clone())),
                is_error: Some(false),
                started_at: prev
                    .map(|p| p.started_at.clone())
                    .unwrap_or_else(|| ts.clone()),
                completed_at: Some(ts.clone()),
            };
            state.tool_calls.insert(tool_use_id.clone(), record);
        }
        SemanticEvent::ToolFailed { tool_use_id, error } => {
            let prev = state.tool_calls.get(tool_use_id);
            let record = ToolExecutionRecord {
                tool_use_id: tool_use_id.clone(),
                tool_name: prev
                    .map(|p| p.tool_name.clone())
                    .unwrap_or_else(|| "unknown".into()),
                state: ToolCallState::Failed,
                execution_tier: prev
                    .map(|p| p.execution_tier)
                    .unwrap_or(ExecutionTier::Host),
                summary: Some(error.clone()),
                is_error: Some(true),
                started_at: prev
                    .map(|p| p.started_at.clone())
                    .unwrap_or_else(|| ts.clone()),
                completed_at: Some(ts.clone()),
            };
            state.tool_calls.insert(tool_use_id.clone(), record);
        }
        SemanticEvent::ToolCancelled {
            tool_use_id,
            reason,
        } => {
            let prev = state.tool_calls.get(tool_use_id);
            let record = ToolExecutionRecord {
                tool_use_id: tool_use_id.clone(),
                tool_name: prev
                    .map(|p| p.tool_name.clone())
                    .unwrap_or_else(|| "unknown".into()),
                state: ToolCallState::Cancelled,
                execution_tier: prev
                    .map(|p| p.execution_tier)
                    .unwrap_or(ExecutionTier::Host),
                summary: reason
                    .clone()
                    .or_else(|| prev.and_then(|p| p.summary.clone())),
                is_error: Some(true),
                started_at: prev
                    .map(|p| p.started_at.clone())
                    .unwrap_or_else(|| ts.clone()),
                completed_at: Some(ts.clone()),
            };
            state.tool_calls.insert(tool_use_id.clone(), record);
        }
        SemanticEvent::ToolTimedOut {
            tool_use_id,
            timeout_ms,
        } => {
            let prev = state.tool_calls.get(tool_use_id);
            let summary = timeout_ms
                .map(|ms| format!("Timed out after {ms}ms"))
                .or_else(|| prev.and_then(|p| p.summary.clone()));
            let record = ToolExecutionRecord {
                tool_use_id: tool_use_id.clone(),
                tool_name: prev
                    .map(|p| p.tool_name.clone())
                    .unwrap_or_else(|| "unknown".into()),
                state: ToolCallState::TimedOut,
                execution_tier: prev
                    .map(|p| p.execution_tier)
                    .unwrap_or(ExecutionTier::Host),
                summary,
                is_error: Some(true),
                started_at: prev
                    .map(|p| p.started_at.clone())
                    .unwrap_or_else(|| ts.clone()),
                completed_at: Some(ts.clone()),
            };
            state.tool_calls.insert(tool_use_id.clone(), record);
        }
        SemanticEvent::ObservableDiscovered { observable } => {
            let inv = ensure_investigation(state, ts);
            inv.observables
                .insert(observable.id.clone(), observable.clone());
            inv.updated_at = ts.clone();
        }
        SemanticEvent::EvidenceRecorded { evidence } => {
            let inv = ensure_investigation(state, ts);
            inv.evidence.insert(evidence.id.clone(), evidence.clone());
            inv.updated_at = ts.clone();
        }
        SemanticEvent::FindingCreated { finding } => {
            let inv = ensure_investigation(state, ts);
            inv.findings.insert(finding.id.clone(), finding.clone());
            inv.updated_at = ts.clone();
        }
        SemanticEvent::FindingUpdated {
            finding_id,
            status,
            interpretation,
            remediation,
            linked_task_id,
            verified_at,
        } => {
            let inv = ensure_investigation(state, ts);
            if let Some(cur) = inv.findings.get_mut(finding_id) {
                if let Some(s) = status {
                    cur.status = *s;
                }
                if let Some(interp) = interpretation {
                    cur.interpretation = Some(interp.clone());
                }
                if let Some(rem) = remediation {
                    cur.remediation = Some(rem.clone());
                }
                if let Some(tid) = linked_task_id {
                    cur.linked_task_id = Some(tid.clone());
                }
                cur.timestamps.updated_at = ts.clone();
                if let Some(v) = verified_at {
                    cur.timestamps.verified_at = Some(v.clone());
                }
                inv.updated_at = ts.clone();
            }
        }
        SemanticEvent::ApprovalRequested { approval } => {
            let tool_use_id = approval.tool_use_id.clone();
            state
                .pending_approvals
                .insert(approval.id.clone(), approval.clone());
            if let Some(tool) = state.tool_calls.get_mut(&tool_use_id)
                && tool.state == ToolCallState::Running
            {
                tool.state = ToolCallState::AwaitingApproval;
            }
        }
        SemanticEvent::ApprovalGranted {
            request_id,
            choice: _,
        } => {
            if let Some(req) = state.pending_approvals.remove(request_id)
                && let Some(tool) = state.tool_calls.get_mut(&req.tool_use_id)
                && tool.state == ToolCallState::AwaitingApproval
            {
                tool.state = ToolCallState::Running;
            }
        }
        SemanticEvent::ApprovalDenied {
            request_id,
            reason: _,
        } => {
            if let Some(req) = state.pending_approvals.remove(request_id)
                && let Some(tool) = state.tool_calls.get_mut(&req.tool_use_id)
                && tool.state == ToolCallState::AwaitingApproval
            {
                tool.state = ToolCallState::Cancelled;
                tool.is_error = Some(true);
            }
        }
        SemanticEvent::FileChanged { change } => {
            state.file_changes.push(change.clone());
        }
        SemanticEvent::TestCompleted { test_run } => {
            state.test_runs.push(test_run.clone());
        }
        SemanticEvent::TaskCreated { task } => {
            state.tasks.insert(task.id.clone(), task.clone());
        }
        SemanticEvent::TaskAssigned {
            task_id,
            owner_agent_id,
            worktree,
        } => {
            if let Some(task) = state.tasks.get_mut(task_id) {
                task.owner_agent_id = Some(owner_agent_id.clone());
                if let Some(wt) = worktree {
                    task.worktree = Some(wt.clone());
                }
                task.updated_at = ts.clone();
            }
        }
        SemanticEvent::TaskUpdated {
            task_id,
            status,
            summary,
            artifacts,
        }
        | SemanticEvent::TaskCompleted {
            task_id,
            status,
            summary,
            artifacts,
        } => {
            if let Some(task) = state.tasks.get_mut(task_id) {
                task.status = *status;
                if let Some(s) = summary {
                    task.summary = Some(s.clone());
                }
                if let Some(a) = artifacts {
                    task.artifacts = a.clone();
                }
                task.updated_at = ts.clone();
            }
        }
        SemanticEvent::CheckpointCreated { checkpoint } => {
            state.checkpoints.push(checkpoint.clone());
        }
        SemanticEvent::ReportGenerated { report } => {
            let inv = ensure_investigation(state, ts);
            inv.reports.push(report.clone());
            inv.updated_at = ts.clone();
        }
    }
}

/// Deterministically replays semantic event envelopes ordered by `seq` without side effects.
pub fn replay_semantic_events(
    session_id: impl Into<String>,
    envelopes: &[SemanticEventEnvelope],
) -> WorkbenchState {
    let mut state = WorkbenchState::new(session_id);
    let mut ordered: Vec<&SemanticEventEnvelope> = envelopes.iter().collect();
    ordered.sort_by_key(|e| e.seq);
    for env in ordered {
        apply_semantic_event(&mut state, env);
    }
    state
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeSessionStatus {
    Idle,
    Running,
    AwaitingPermission,
    Compacting,
    Error,
    Disposed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeSessionDiagnostics {
    pub session_id: String,
    pub status: RuntimeSessionStatus,
    pub phase: ExecutionPhase,
    pub cwd: String,
    pub model: Option<String>,
    pub turn_count: u64,
    pub message_count: usize,
    pub pending_permissions: usize,
    pub active_turn_id: Option<String>,
    pub last_turn_duration_ms: Option<u64>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamDeltaKind {
    Text,
    Thinking,
    ToolInput,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolTimelineKind {
    Read,
    Search,
    Edit,
    Command,
    Web,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolTimelineStatus {
    Running,
    Done,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolDiffStats {
    pub added: u32,
    pub removed: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnOutcome {
    #[default]
    Completed,
    Blocked,
    Partial,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RuntimeEvent {
    SessionCreated {
        session_id: String,
        cwd: String,
        resumed: bool,
    },
    SessionStatus {
        session_id: String,
        status: RuntimeSessionStatus,
    },
    TurnStarted {
        session_id: String,
        turn_id: String,
    },
    ThoughtStarted {
        session_id: String,
        turn_id: String,
        thought_id: String,
    },
    ThoughtDelta {
        session_id: String,
        turn_id: String,
        thought_id: String,
        delta: String,
    },
    ThoughtEnded {
        session_id: String,
        turn_id: String,
        thought_id: String,
        duration_ms: u64,
    },
    StreamDelta {
        session_id: String,
        turn_id: String,
        delta_type: StreamDeltaKind,
        delta: String,
    },
    ToolRequested {
        session_id: String,
        tool_name: String,
        tool_use_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        arguments: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<ToolTimelineKind>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        summary: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        status: Option<ToolTimelineStatus>,
    },
    ToolProgress {
        session_id: String,
        tool_use_id: String,
        summary: String,
        detail_line: Option<String>,
    },
    ToolCompleted {
        session_id: String,
        tool_use_id: String,
        is_error: bool,
        summary: Option<String>,
        output: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<ToolTimelineKind>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        diff_stats: Option<ToolDiffStats>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        duration_ms: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        status: Option<ToolTimelineStatus>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail_output: Option<String>,
    },
    PermissionRequested {
        session_id: String,
        request_id: String,
        approval: Box<StructuredApprovalRequest>,
    },
    PermissionResolved {
        session_id: String,
        request_id: String,
        approved: bool,
    },
    SemanticEventEmitted {
        session_id: String,
        envelope: Box<SemanticEventEnvelope>,
    },
    PhaseChanged {
        session_id: String,
        phase: ExecutionPhase,
        detail: Option<String>,
    },
    TurnCompleted {
        session_id: String,
        turn_id: String,
        duration_ms: u64,
        cancelled: bool,
        #[serde(default)]
        outcome: TurnOutcome,
    },
    Error {
        session_id: String,
        message: String,
    },
    ProviderFailure {
        session_id: String,
        category: String,
        status: Option<u16>,
        message: String,
        hint: Option<String>,
        retryable: bool,
        raw_detail: Option<String>,
        recovery_actions: Vec<String>,
    },
    QueueUpdated {
        session_id: String,
        queued_prompts: Vec<String>,
    },
    UiStream {
        session_id: String,
        turn_id: String,
        event: Box<crate::ui_protocol::UiStreamEvent>,
    },
    SessionDisposed {
        session_id: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workbench::{ApprovalAuthority, ApprovalEffects};

    #[test]
    fn trust_record_round_trips_without_restoring_authority() {
        let envelope = SemanticEventEnvelope {
            seq: 1,
            schema_version: SEMANTIC_EVENT_SCHEMA_VERSION,
            timestamp: "2026-01-01T00:00:00Z".into(),
            session_id: "local".into(),
            event: SemanticEvent::TrustDecisionChanged {
                trust_mode: "Trusted".into(),
                scope: "FullAccess".into(),
                persistence: "session".into(),
            },
        };
        let wire = serde_json::to_value(&envelope).unwrap();
        assert_eq!(wire["event"]["type"], "trust.decision_changed");
        let restored: SemanticEventEnvelope = serde_json::from_value(wire).unwrap();
        assert_eq!(restored, envelope);
        assert_eq!(
            replay_semantic_events("local", &[restored]),
            WorkbenchState::new("local")
        );
    }

    #[test]
    fn replay_reconstructs_tool_and_approval_lifecycle_deterministically() {
        let envelopes = vec![
            SemanticEventEnvelope {
                seq: 1,
                schema_version: SEMANTIC_EVENT_SCHEMA_VERSION,
                timestamp: "2026-01-01T00:00:00Z".into(),
                session_id: "s1".into(),
                event: SemanticEvent::SessionStarted {
                    session_id: "s1".into(),
                    cwd: "/tmp/ws".into(),
                    resumed: false,
                },
            },
            SemanticEventEnvelope {
                seq: 2,
                schema_version: SEMANTIC_EVENT_SCHEMA_VERSION,
                timestamp: "2026-01-01T00:00:01Z".into(),
                session_id: "s1".into(),
                event: SemanticEvent::ToolStarted {
                    tool_use_id: "tu1".into(),
                    tool_name: "Bash".into(),
                    execution_tier: ExecutionTier::Host,
                    summary: Some("echo ok".into()),
                },
            },
            SemanticEventEnvelope {
                seq: 3,
                schema_version: SEMANTIC_EVENT_SCHEMA_VERSION,
                timestamp: "2026-01-01T00:00:02Z".into(),
                session_id: "s1".into(),
                event: SemanticEvent::ApprovalRequested {
                    approval: StructuredApprovalRequest {
                        id: "req1".into(),
                        session_id: "s1".into(),
                        tool_name: "Bash".into(),
                        tool_use_id: "tu1".into(),
                        reason: "Run echo ok".into(),
                        authority_required: ApprovalAuthority::WorkspaceWrite,
                        execution_tier: ExecutionTier::Host,
                        effects: ApprovalEffects::default(),
                        policy_source: "session-policy".into(),
                        choices: vec![ApprovalChoice::AllowOnce, ApprovalChoice::Deny],
                        created_at_ms: 1000,
                    },
                },
            },
            SemanticEventEnvelope {
                seq: 4,
                schema_version: SEMANTIC_EVENT_SCHEMA_VERSION,
                timestamp: "2026-01-01T00:00:03Z".into(),
                session_id: "s1".into(),
                event: SemanticEvent::ApprovalDenied {
                    request_id: "req1".into(),
                    reason: Some("Denied by operator".into()),
                },
            },
        ];

        // Reverse order to verify seq-based replay ordering.
        let mut reversed = envelopes.clone();
        reversed.reverse();
        let state = replay_semantic_events("s1", &reversed);
        assert_eq!(state.cwd.as_deref(), Some("/tmp/ws"));
        assert!(state.pending_approvals.is_empty());
        let tc = state.tool_calls.get("tu1").expect("tool recorded");
        assert_eq!(tc.state, ToolCallState::Cancelled);
        assert_eq!(tc.is_error, Some(true));
    }
}
