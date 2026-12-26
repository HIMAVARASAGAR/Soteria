//! Normalized LLM provider adapters, error classification, retry/backoff, and explicit configuration validation.

pub mod anthropic;
pub mod capabilities;
pub mod discovery;
pub mod error_classify;
pub mod gemini;
pub mod openai;
pub mod reasoning;
pub use capabilities::{
    BudgetRange, CapabilityConflict, CapabilityProvenance, CapabilityResolveInput,
    CapabilitySourceKind, ModelLimits, ModelModalities, ModelPricing, ModelsDevCatalog,
    ModelsDevModelEntry, ModelsDevProviderEntry, ResolvedModelInfo, ResolvedReasoningProfile,
    ResolvedSamplingProfile, cached_models_dev_snapshot, ensure_models_dev_cache_fresh,
    install_in_memory_models_dev_catalog, refresh_models_dev_cache_if_needed,
    resolve_model_capabilities, save_models_dev_catalog_to_dir, set_models_dev_cache_dir,
};
pub use discovery::{DiscoveredModel, ModelCapabilities, ModelCategory, discover_model_catalog};
pub use reasoning::{
    CANONICAL_EFFORT_CHOICES, EFFORT_LADDER, Reasoning, ReasoningCapability,
    ReasoningSupportStatus, ReasoningWireOverride, VendorReasoningWire, clamp_effort,
    effort_display_label,
};
pub mod sanitize;
mod sse;
pub mod types;

pub use anthropic::AnthropicAdapter;
pub use error_classify::{ClassifiedFailure, FailureCategory, classify_http_failure};
pub use gemini::GeminiAdapter;
pub use openai::OpenAiCompatibleAdapter;
pub use sanitize::{ThinkTagFilter, normalize_tool_arguments};
pub use types::{
    ProviderAdapter, ProviderChatRequest, ProviderError, ProviderImageInput, ProviderKind,
    ProviderMessage, ProviderToolSpec, ResolvedProviderConfig, StreamChunk, TokenUsage,
    ToolCallItem, build_provider_adapter, discover_models,
};
