//! Unified Soteria workbench domain types (`src/workbench/types.ts`).

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum ExecutionTier {
    Host,
    Container,
    Wsl,
    Vm,
    Lab,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ExecutionProfile {
    InspectOnly,
    NetworkIsolated,
    NetworkTargetOnly,
    DisposableContainer,
    DisposableVm,
    AuthorizedLab,
    HostNative,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NetworkEgressClass {
    None = 0,
    Dns = 1,
    TargetOnly = 2,
    ProviderApi = 3,
    Unrestricted = 4,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrustLevel {
    SystemPolicy,
    UserAuthorization,
    SoteriaWorkflow,
    TrustedToolOutput,
    UntrustedExternal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolCallState {
    Queued,
    Running,
    AwaitingApproval,
    Background,
    Succeeded,
    Failed,
    Cancelled,
    TimedOut,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentLifecycleState {
    Idle,
    Working,
    Blocked,
    WaitingUser,
    WaitingAgent,
    Paused,
    Done,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Queued,
    Active,
    Blocked,
    Done,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkbenchTask {
    pub id: String,
    pub title: String,
    pub status: TaskStatus,
    pub owner_agent_id: Option<String>,
    pub dependencies: Vec<String>,
    pub worktree: Option<String>,
    pub artifacts: Vec<String>,
    pub summary: Option<String>,
    pub linked_finding_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ApprovalAuthority {
    WorkspaceWrite,
    Network,
    OutsideWorkspace,
    Privilege,
    ExternalSubmission,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalChoice {
    AllowOnce,
    AllowSession,
    AllowPersistent,
    EditScope,
    Deny,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalEffects {
    pub paths_read: Vec<String>,
    pub paths_written: Vec<String>,
    pub network_hosts: Vec<String>,
    pub destructive: bool,
    pub reversible: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StructuredApprovalRequest {
    pub id: String,
    pub session_id: String,
    pub tool_name: String,
    pub tool_use_id: String,
    pub reason: String,
    pub authority_required: ApprovalAuthority,
    pub execution_tier: ExecutionTier,
    pub effects: ApprovalEffects,
    pub policy_source: String,
    pub choices: Vec<ApprovalChoice>,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Scope {
    pub id: String,
    pub created_at: String,
    pub updated_at: String,
    pub authorized_targets: Vec<String>,
    pub allowed_domains: Vec<String>,
    pub allowed_cidrs: Vec<String>,
    pub allow_private_networks: bool,
    pub workspace_roots: Vec<String>,
    pub network_egress: NetworkEgressClass,
    pub execution_profile: ExecutionProfile,
    pub active: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObservableKind {
    Url,
    Domain,
    Ip,
    File,
    Hash,
    Certificate,
    Package,
    Process,
    Endpoint,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Observable {
    pub id: String,
    pub kind: ObservableKind,
    pub value: String,
    pub normalized_value: String,
    pub first_seen_at: String,
    pub source_tool_use_id: Option<String>,
    pub metadata: Option<BTreeMap<String, serde_json::Value>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Evidence {
    pub id: String,
    pub observable_ids: Vec<String>,
    pub trust: TrustLevel,
    pub origin: String,
    pub content_type: Option<String>,
    pub hash: String,
    pub retrieved_at: String,
    pub execution: String,
    pub execution_tier: ExecutionTier,
    pub summary: String,
    pub raw_artifact_ref: Option<String>,
    pub redacted_data: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum FindingSeverity {
    Critical,
    High,
    Medium,
    Low,
    Info,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingConfidence {
    Confirmed,
    High,
    Medium,
    Low,
    Heuristic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingStatus {
    Open,
    Triaged,
    InRemediation,
    Remediated,
    FalsePositive,
    AcceptedRisk,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FindingTimestamps {
    pub created_at: String,
    pub updated_at: String,
    pub verified_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub id: String,
    pub title: String,
    pub severity: FindingSeverity,
    pub confidence: FindingConfidence,
    pub confidence_score: Option<f64>,
    pub scanner: String,
    pub rule: String,
    pub target: String,
    pub file: Option<String>,
    pub line: Option<usize>,
    pub evidence_ids: Vec<String>,
    pub timestamps: FindingTimestamps,
    pub tool_version: String,
    pub environment: ExecutionTier,
    pub raw_artifact_ref: Option<String>,
    pub fingerprint: Option<String>,
    pub masked_value: Option<String>,
    pub interpretation: Option<String>,
    pub remediation: Option<String>,
    pub status: FindingStatus,
    pub linked_task_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReportFormat {
    Markdown,
    Json,
    Sarif,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkbenchReport {
    pub id: String,
    pub investigation_id: String,
    pub format: ReportFormat,
    pub generated_at: String,
    pub path: Option<String>,
    pub summary: String,
    pub counts_by_severity: BTreeMap<FindingSeverity, usize>,
    pub limitations: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InvestigationStatus {
    Active,
    Remediated,
    Closed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Investigation {
    pub id: String,
    pub session_id: String,
    pub title: String,
    pub status: InvestigationStatus,
    pub scope: Scope,
    pub observables: HashMap<String, Observable>,
    pub evidence: HashMap<String, Evidence>,
    pub findings: HashMap<String, Finding>,
    pub reports: Vec<WorkbenchReport>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityStatusSummary {
    pub id: String,
    pub available: bool,
    pub tier: ExecutionTier,
    pub version: Option<String>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FileOperation {
    Create,
    Edit,
    Delete,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileChangeRecord {
    pub path: String,
    pub operation: FileOperation,
    pub insertions: Option<usize>,
    pub deletions: Option<usize>,
    pub tool_use_id: Option<String>,
    pub timestamp: String,
    #[serde(default)]
    pub diff_text: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestRunRecord {
    pub id: String,
    pub command: String,
    pub passed: bool,
    pub passed_count: Option<usize>,
    pub failed_count: Option<usize>,
    pub duration_ms: u64,
    pub timestamp: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckpointRecord {
    pub id: String,
    pub label: String,
    pub files_tracked: usize,
    pub timestamp: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolExecutionRecord {
    pub tool_use_id: String,
    pub tool_name: String,
    pub state: ToolCallState,
    pub execution_tier: ExecutionTier,
    pub summary: Option<String>,
    pub is_error: Option<bool>,
    pub started_at: String,
    pub completed_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkbenchState {
    pub session_id: String,
    pub cwd: Option<String>,
    pub started_at: Option<String>,
    pub capabilities: HashMap<String, CapabilityStatusSummary>,
    pub tool_calls: HashMap<String, ToolExecutionRecord>,
    pub pending_approvals: HashMap<String, StructuredApprovalRequest>,
    pub tasks: HashMap<String, WorkbenchTask>,
    pub file_changes: Vec<FileChangeRecord>,
    pub test_runs: Vec<TestRunRecord>,
    pub checkpoints: Vec<CheckpointRecord>,
    pub investigation: Option<Investigation>,
}

impl WorkbenchState {
    pub fn new(session_id: impl Into<String>) -> Self {
        Self {
            session_id: session_id.into(),
            cwd: None,
            started_at: None,
            capabilities: HashMap::new(),
            tool_calls: HashMap::new(),
            pending_approvals: HashMap::new(),
            tasks: HashMap::new(),
            file_changes: Vec::new(),
            test_runs: Vec::new(),
            checkpoints: Vec::new(),
            investigation: None,
        }
    }
}
