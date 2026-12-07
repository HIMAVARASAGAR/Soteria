//! Deterministic zero-LLM cybersecurity scanners, host capability probes, context accounting,
//! repository intelligence, inspectors, and reporting.

pub mod capabilities;
pub mod context;
pub mod inspectors;
pub mod repo_intel;
pub mod reporting;
pub mod scanners;

pub use capabilities::{
    BinaryProbeResult, BuiltInCapabilityProbe, ExecutionEnvironmentProbe, HostCapabilityReport,
    format_capability_report, probe_host_capabilities,
};
pub use context::{
    AUTOCOMPACT_FAILURE_COOLDOWN_MS, AutoCompactCircuitBreaker, ContextAccountingReport,
    ContextBudget, ContextCategory, ContextContributorDetail, ContextDemandInputs,
    ContextLimitsInput, MAX_CONSECUTIVE_AUTOCOMPACT_FAILURES, RequestSizeContributor,
    RequestSizeReport, build_context_accounting_report,
    build_context_accounting_report_with_limits, build_request_size_report,
    default_context_window_for_model, estimate_text_tokens, plan_context_budget,
    sanitize_contributor_label,
};
pub use inspectors::{
    ArtifactInspectionResult, LogInspectionResult, UrlInspectionResult, inspect_artifact,
    inspect_security_log, inspect_url_pipeline,
};
pub use repo_intel::{
    CapabilityCandidate, CapabilitySelection, IndexedRepoFile, RefreshSummary, RepoMapResult,
    RepositoryIndex, discover_relevant_capabilities,
};
pub use reporting::{render_markdown_report, render_sarif_report};
pub use scanners::{
    SbomComponent, UnifiedScanMode, UnifiedScanResult, build_cyclonedx_sbom,
    build_investigation_from_scan, calculate_shannon_entropy, extract_sbom_components, mask_secret,
    run_deterministic_security_scan, verify_finding_remediation,
};
