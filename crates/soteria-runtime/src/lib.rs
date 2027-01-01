//! Authoritative AgentSessionRuntime, ExecutionScheduler, loop guard, compaction, tools, and orchestration.

pub mod agent_changes;
pub mod commands;
pub mod compact;
mod computer;
pub mod computer_use;
pub mod connectors;
pub mod export;
pub mod hooks;
pub mod image_gen;
pub mod loop_guard;
pub mod mcp;
pub mod memory;
pub mod orchestrator;
pub mod plugins;
pub mod profiles;
pub mod scheduler;
pub mod session;
pub mod skills;
pub mod tasks;
pub mod tools;
pub mod web_search;
pub mod wingman;
pub mod worktree;

pub use compact::{CompactionOutcome, compact_conversation_history};
pub use computer::WingmanOperatingMode;
pub use connectors::{ConnectorAuthState, ConnectorDescriptor, ConnectorRegistry, ConnectorStatus};
pub use hooks::{HookEvent, HookExecutionOutcome, HookRegistry, HookRule, HookSourceKind};
pub use image_gen::{
    DEFAULT_LOCAL_MLX_QUANTIZE, GenerateImageTool, IMAGE_GEN_TIMEOUT, ImageBackendConfig,
    ImageBackendKind, ImageBackendSummary, ImageGenConfigFile, ImageGenSnapshot,
    ImageGenerationStore, LOCAL_MLX_GEN_TIMEOUT, LocalMlxRuntimeStatus, MFLUX_INSTALL_COMMAND,
    build_image_generation_payload, build_image_generation_payload_with_steps,
    build_local_mlx_generate_args, build_local_mlx_save_args, cancel_local_model_pull,
    check_local_runtime, check_local_runtime_in, default_hf_hub_dir, default_steps_for_model,
    delete_local_model, detect_device_capability_summary, drain_delimited_segments,
    format_image_gen_prompt_hint, format_image_gen_prompt_hint_from_snapshot,
    format_image_gen_prompt_hint_with_device, format_local_pull_error, generate_image_local_mlx,
    generate_image_local_mlx_in, generate_image_with_backend, generate_image_with_backend_steps,
    local_model_slug, managed_models_dir, normalize_quantize, parse_pull_progress_segment,
    resolve_effective_steps, resolve_image_endpoint_url, resolve_local_dimensions,
    scan_local_models, start_local_model_pull, validate_local_model_id,
};
pub use loop_guard::{LoopGuardDecision, LoopGuardKind, ToolFailureLoopGuard};
pub use mcp::{
    McpClient, McpConnectionStatus, McpError, McpErrorKind, McpManager, McpPromptInfo,
    McpResourceContent, McpResourceInfo, McpServerConfig, McpServerEntryState, McpToolAnnotations,
    McpToolInfo, StdioMcpClient, StreamableHttpMcpClient, expand_env_vars,
};
pub use memory::{
    MAX_MEMORY_SUMMARY_BYTES, MemoryCategory, MemoryConfig, MemoryEntry, MemorySnapshot,
    MemoryToolOutcome, UserMemoryStore, build_memory_summary, consolidate_entries, contains_secret,
    execute_memory_tool, extract_durable_facts_from_turn, format_user_memory_block, is_memory_tool,
    memory_tool_specs, spawn_background_distill,
};
pub use orchestrator::{
    EffectiveSubagentPermissions, OrchestrationMetricsSnapshot, OrchestrationTelemetryCollector,
    PermissionBoundary, SubagentExecutionTelemetry, SubagentOrchestrator, SubagentResult,
    SubagentRunOutput, enforce_subagent_permission_boundary,
};
pub use plugins::{
    LoadedPlugin, PluginAgentDef, PluginCommandDef, PluginManager, PluginManifest, PluginScope,
};
pub use scheduler::{ExecutionScheduler, SchedulerConfig, SchedulerDiagnostics, SchedulerError};
pub use session::{AgentSessionRuntime, LiveScreenTurnContext, RuntimeSession, UserTurnAttachment};
pub use skills::{ActiveSkillRegistry, SkillDefinition, discover_skills_in_dir};
pub use tasks::{TaskItem, TaskStatus, TaskStore};
pub use web_search::{
    BrowserFetchResponse, BrowserLinkItem, BrowserSearchItem, BrowserSearchResponse,
    HostBrowserBridge, WebFetchTool, WebSearchTool, active_host_browser_bridge,
    register_host_browser_bridge,
};
pub use wingman::{
    HostWingmanBridge, LiveControlMsg, LiveInputIntent, LiveInputOutcome, WingmanActionRequest,
    WingmanActionResponse, WingmanFlowEngine, WingmanStreamEvent, WingmanTaskPhase,
    WingmanTaskState, WingmanTurnInput, active_host_wingman_bridge, classify_live_input,
    is_conversational_only_prompt, register_host_wingman_bridge, wingman_tool_specs,
};
pub use worktree::{WorktreeHandle, create_worktree, remove_worktree, validate_worktree_slug};
