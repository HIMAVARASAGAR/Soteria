//! Authoritative AgentSessionRuntime, ExecutionScheduler, loop guard, compaction, tools, and orchestration.

pub mod commands;
pub mod compact;
pub mod export;
pub mod loop_guard;
pub mod mcp;
pub mod orchestrator;
pub mod profiles;
pub mod scheduler;
pub mod session;
pub mod skills;
pub mod tasks;
pub mod tools;
pub mod worktree;

pub use compact::{CompactionOutcome, compact_conversation_history};
pub use loop_guard::{LoopGuardDecision, LoopGuardKind, ToolFailureLoopGuard};
pub use mcp::{McpToolInfo, StdioMcpClient, expand_env_vars};
pub use orchestrator::{
    EffectiveSubagentPermissions, PermissionBoundary, SubagentOrchestrator, SubagentResult,
    enforce_subagent_permission_boundary,
};
pub use scheduler::{ExecutionScheduler, SchedulerConfig, SchedulerDiagnostics, SchedulerError};
pub use session::{AgentSessionRuntime, RuntimeSession};
pub use skills::{ActiveSkillRegistry, SkillDefinition, discover_skills_in_dir};
pub use tasks::{TaskItem, TaskStatus, TaskStore};
pub use worktree::{WorktreeHandle, create_worktree, remove_worktree, validate_worktree_slug};
