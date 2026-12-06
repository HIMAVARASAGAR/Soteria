//! Normalized LLM provider adapters, SSE stream parsing, and explicit configuration validation.

pub mod openai;
pub mod types;

pub use openai::OpenAiCompatibleAdapter;
pub use types::{
    ProviderAdapter, ProviderChatRequest, ProviderError, ProviderKind, ProviderMessage,
    ProviderToolSpec, ResolvedProviderConfig, StreamChunk, TokenUsage, ToolCallItem,
};
