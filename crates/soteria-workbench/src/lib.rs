//! Deterministic zero-LLM cybersecurity scanners, host capability probes, context accounting,
//! repository intelligence, and reporting.

pub mod context;
pub mod repo_intel;

pub use context::{
    AUTOCOMPACT_FAILURE_COOLDOWN_MS, AutoCompactCircuitBreaker, ContextAccountingReport,
    ContextBudget, ContextCategory, ContextDemandInputs, MAX_CONSECUTIVE_AUTOCOMPACT_FAILURES,
    RequestSizeContributor, RequestSizeReport, build_context_accounting_report,
    build_request_size_report, default_context_window_for_model, estimate_text_tokens,
    plan_context_budget,
};
pub use repo_intel::{
    CapabilityCandidate, CapabilitySelection, IndexedRepoFile, RefreshSummary, RepoMapResult,
    RepositoryIndex, discover_relevant_capabilities,
};
