//! Normalized LLM provider adapters, error classification, retry/backoff, and explicit configuration validation.

pub mod anthropic;
pub mod discovery;
pub mod error_classify;
pub mod gemini;
pub mod openai;
pub mod reasoning;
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
