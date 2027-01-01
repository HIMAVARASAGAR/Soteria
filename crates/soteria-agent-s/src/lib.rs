//! Soteria Computer-Use & GUI Agent Subsystem (`soteria-agent-s`),
//! natively reengineered in Rust from Simular AI's `Agent-S` (`S2`/`S3`/`S4`, Apache-2.0).

pub mod aci;
pub mod agent_s;
pub mod bbon;
pub mod code_agent;
pub mod desktop_env;
pub mod formatters;
pub mod knowledge;
pub mod macos_native;
pub mod memory;
pub mod shadow_interface;
pub mod windows_native;
pub mod worker;

pub use aci::{
    AciAction, CoordinateConvention, GroundedCommand, GroundingConfig, GroundingTelemetry,
    MouseButton, extract_grounding_coords_with_convention, ground_element_coords_with_telemetry,
    parse_action_call,
};
pub use agent_s::{
    AgentS3, AgentSConfig, AgentSProgress, AgentSRunReport, AgentSStepRecord, AgentSTelemetry,
};
pub use bbon::{BehaviorNarrator, ComparativeJudge, FactCaption, TrajectorySummary};
pub use code_agent::{CodeAgent, CodeAgentResult};
pub use desktop_env::{
    ActionApprover, ComputerEnvironment, ComputerUseHostProbe, HostDesktopEnvironment,
    MockComputerEnvironment, Observation, RgbaCanvas, ScriptExecResult, TrustOnlyApprover,
    probe_host_computer_use,
};
pub use knowledge::{
    ExperienceMemoryStore, SubtaskDag, SubtaskNode, parse_dag, topological_subtasks,
};
pub use shadow_interface::{
    ShadowInterfaceVariant, select_best_variant, validate_split_disjointness,
};
pub use worker::{Worker, WorkerStepInfo, WorkerStepTelemetry};
