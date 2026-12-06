//! Provider HTTP & network error classification and retry/backoff policy
//! (`src/services/api/openaiErrorClassification.ts` & `src/services/api/withRetry.ts`).

use reqwest::header::HeaderMap;
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureCategory {
    ConnectionRefused,
    LocalhostResolutionFailed,
    RequestTimeout,
    NetworkError,
    AuthInvalid,
    RateLimited,
    ModelNotFound,
    EndpointNotFound,
    VisionNotSupported,
    RequestTooLarge,
    TokenRateLimit,
    ContextOverflow,
    ToolCallIncompatible,
    MalformedProviderResponse,
    ProviderUnavailable,
    Unknown,
}

impl FailureCategory {
    pub fn is_retryable(self) -> bool {
        matches!(
            self,
            Self::ConnectionRefused
                | Self::LocalhostResolutionFailed
                | Self::RequestTimeout
                | Self::NetworkError
                | Self::RateLimited
                | Self::ProviderUnavailable
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassifiedFailure {
    pub category: FailureCategory,
    pub retryable: bool,
    pub status: Option<u16>,
    pub message: String,
    pub hint: Option<String>,
    pub retry_after: Option<Duration>,
}

fn is_localhost_url(url: &str) -> bool {
    if let Ok(parsed) = url::Url::parse(url)
        && let Some(host) = parsed.host_str()
    {
        let h = host.to_ascii_lowercase();
        return h == "localhost" || h == "127.0.0.1" || h == "::1" || h.starts_with("127.");
    }
    false
}

fn host_from_url(url: &str) -> Option<String> {
    url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
}

pub fn extract_error_message(body: &str, status: u16) -> String {
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(body)
        && let Some(msg) = v
            .get("error")
            .and_then(|e| e.get("message").or(Some(e)))
            .and_then(|m| m.as_str())
            .or_else(|| v.get("message").and_then(|m| m.as_str()))
        && !msg.trim().is_empty()
    {
        return msg.to_string();
    }
    let trimmed = body.trim();
    if trimmed.is_empty() {
        format!("HTTP {status}")
    } else {
        trimmed.chars().take(400).collect()
    }
}

pub fn parse_retry_after(headers: Option<&HeaderMap>) -> Option<Duration> {
    let hdrs = headers?;
    if let Some(raw) = hdrs.get("retry-after").and_then(|v| v.to_str().ok()) {
        let trimmed = raw.trim();
        if let Ok(secs) = trimmed.parse::<f64>()
            && secs.is_finite()
            && secs >= 0.0
        {
            return Some(Duration::from_secs_f64(secs.min(300.0)));
        }
    }
    if let Some(raw_ms) = hdrs.get("retry-after-ms").and_then(|v| v.to_str().ok())
        && let Ok(ms) = raw_ms.trim().parse::<u64>()
    {
        return Some(Duration::from_millis(ms.min(300_000)));
    }
    None
}

fn is_context_overflow(body_lower: &str) -> bool {
    body_lower.contains("too many tokens")
        || body_lower.contains("context length")
        || body_lower.contains("maximum context")
        || body_lower.contains("input length")
        || body_lower.contains("prompt is too long")
        || body_lower.contains("context_length_exceeded")
}

fn is_tool_incompat(body_lower: &str) -> bool {
    body_lower.contains("tool_calls")
        || body_lower.contains("tool_call")
        || body_lower.contains("tool_use")
        || body_lower.contains("tool_result")
        || body_lower.contains("function calling")
        || body_lower.contains("function call")
}

fn is_malformed(body_lower: &str) -> bool {
    body_lower.contains("<!doctype html")
        || body_lower.contains("<html")
        || body_lower.contains("invalid json")
        || body_lower.contains("malformed")
        || body_lower.contains("unexpected token")
        || body_lower.contains("not valid json")
}

fn is_model_not_found(body_lower: &str) -> bool {
    body_lower.contains("model")
        && (body_lower.contains("not found")
            || body_lower.contains("does not exist")
            || body_lower.contains("unknown model")
            || body_lower.contains("unavailable model"))
}

pub fn classify_network_error(err: &reqwest::Error, url: &str) -> ClassifiedFailure {
    let msg = err.to_string();
    let lower = msg.to_ascii_lowercase();
    let is_local = is_localhost_url(url);

    let (category, hint) = if err.is_timeout()
        || lower.contains("timed out")
        || lower.contains("timeout")
    {
        (
            FailureCategory::RequestTimeout,
            "Provider took too long to respond. Check local model load time or increase timeout."
                .to_string(),
        )
    } else if is_local
        && (lower.contains("dns") || lower.contains("resolve") || lower.contains("nodename"))
    {
        (
            FailureCategory::LocalhostResolutionFailed,
            "Localhost resolution failed. Retry with 127.0.0.1 and confirm your local server is listening."
                .to_string(),
        )
    } else if err.is_connect() || lower.contains("connection refused") {
        (
            FailureCategory::ConnectionRefused,
            if is_local {
                "Connection to local provider refused. Ensure the local endpoint is running."
                    .to_string()
            } else {
                "Connection refused by provider endpoint. Verify base URL and network access."
                    .to_string()
            },
        )
    } else {
        (
            FailureCategory::NetworkError,
            "Network transport failed before a provider response was received.".to_string(),
        )
    };

    ClassifiedFailure {
        category,
        retryable: category.is_retryable(),
        status: None,
        message: msg,
        hint: Some(hint),
        retry_after: None,
    }
}

pub fn classify_http_failure(
    status: u16,
    body: &str,
    url: &str,
    headers: Option<&HeaderMap>,
) -> ClassifiedFailure {
    let message = extract_error_message(body, status);
    let lower = body.to_ascii_lowercase();
    let retry_after = parse_retry_after(headers);
    let is_local = is_localhost_url(url);
    let hostname = host_from_url(url);

    if status == 401 || status == 403 {
        let expired = lower.contains("token expired")
            || lower.contains("token has expired")
            || lower.contains("token revoked");
        return ClassifiedFailure {
            category: FailureCategory::AuthInvalid,
            retryable: false,
            status: Some(status),
            message,
            hint: Some(if expired {
                "OAuth token expired. Re-authenticate and retry.".into()
            } else {
                "Authentication failed. Verify API key or credential configuration.".into()
            }),
            retry_after: None,
        };
    }

    if (status == 413 || status == 429)
        && (lower.contains("tokens per minute") || lower.contains(" tpm "))
        && (lower.contains("too large") || lower.contains("limit"))
    {
        return ClassifiedFailure {
            category: FailureCategory::TokenRateLimit,
            retryable: false,
            status: Some(status),
            message,
            hint: Some(
                "Request exceeds provider tokens-per-minute allowance. Reduce context or active skills."
                    .into(),
            ),
            retry_after,
        };
    }

    if status == 413 && !is_context_overflow(&lower) {
        return ClassifiedFailure {
            category: FailureCategory::RequestTooLarge,
            retryable: false,
            status: Some(status),
            message,
            hint: Some("Provider request payload limit exceeded.".into()),
            retry_after: None,
        };
    }

    if status == 429 {
        let quota_zero =
            lower.contains("limit: 0") || lower.contains("exceeded your current quota");
        return ClassifiedFailure {
            category: FailureCategory::RateLimited,
            retryable: !quota_zero,
            status: Some(status),
            message,
            hint: Some(if quota_zero {
                "Quota exhausted on provider account.".into()
            } else {
                "Provider rate-limited the request. Retrying with backoff.".into()
            }),
            retry_after,
        };
    }

    if status == 404 && is_model_not_found(&lower) {
        return ClassifiedFailure {
            category: FailureCategory::ModelNotFound,
            retryable: false,
            status: Some(status),
            message,
            hint: Some("Selected model is unavailable or not installed on this endpoint.".into()),
            retry_after: None,
        };
    }

    if status == 404 {
        let hint = match hostname {
            Some(h) if !is_local => format!(
                "Endpoint at {h} returned 404. Verify provider base URL and model compatibility."
            ),
            _ => "Endpoint not found (404). Confirm base URL includes /v1 for OpenAI-compatible servers.".into(),
        };
        return ClassifiedFailure {
            category: FailureCategory::EndpointNotFound,
            retryable: false,
            status: Some(status),
            message,
            hint: Some(hint),
            retry_after: None,
        };
    }

    if (status == 413 || status == 400 || status >= 500) && is_context_overflow(&lower) {
        return ClassifiedFailure {
            category: FailureCategory::ContextOverflow,
            retryable: false,
            status: Some(status),
            message,
            hint: Some(
                "Prompt context exceeded model limit. Compact history or reduce context.".into(),
            ),
            retry_after: None,
        };
    }

    if status == 400 && is_tool_incompat(&lower) {
        return ClassifiedFailure {
            category: FailureCategory::ToolCallIncompatible,
            retryable: false,
            status: Some(status),
            message,
            hint: Some(
                "Provider rejected tool-calling schema; verify model supports function/tool calls."
                    .into(),
            ),
            retry_after: None,
        };
    }

    if status >= 400 && is_malformed(&lower) {
        return ClassifiedFailure {
            category: FailureCategory::MalformedProviderResponse,
            retryable: false,
            status: Some(status),
            message,
            hint: Some("Provider returned HTML or non-JSON where JSON was expected.".into()),
            retry_after: None,
        };
    }

    if status >= 500 || status == 529 {
        return ClassifiedFailure {
            category: FailureCategory::ProviderUnavailable,
            retryable: true,
            status: Some(status),
            message,
            hint: Some("Provider temporarily unavailable; transient retry applies.".into()),
            retry_after,
        };
    }

    ClassifiedFailure {
        category: FailureCategory::Unknown,
        retryable: false,
        status: Some(status),
        message,
        hint: None,
        retry_after: None,
    }
}

/// Computes backoff delay in milliseconds honoring explicit Retry-After server directives.
pub fn compute_retry_delay(
    attempt: u32,
    retry_after: Option<Duration>,
    max_delay_ms: u64,
) -> Duration {
    if let Some(d) = retry_after {
        return d.min(Duration::from_millis(max_delay_ms));
    }
    let exp = 500u64.saturating_mul(1u64 << attempt.min(10));
    let capped = exp.min(max_delay_ms);
    // Deterministic slight jitter (15%) based on attempt & nanos parity to avoid thundering herd.
    let jitter_pct = (attempt as u64 * 7 + 3) % 15;
    Duration::from_millis(capped + (capped * jitter_pct) / 100)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_auth_rate_limit_overflow_and_404_accurately() {
        let auth = classify_http_failure(
            401,
            r#"{"error":{"message":"token expired"}}"#,
            "https://api.openai.com/v1",
            None,
        );
        assert_eq!(auth.category, FailureCategory::AuthInvalid);
        assert!(!auth.retryable);

        let rl = classify_http_failure(
            429,
            r#"{"error":{"message":"slow down"}}"#,
            "https://api.openai.com/v1",
            None,
        );
        assert_eq!(rl.category, FailureCategory::RateLimited);
        assert!(rl.retryable);

        let ov = classify_http_failure(
            400,
            r#"{"error":{"message":"maximum context length exceeded"}}"#,
            "https://api.openai.com/v1",
            None,
        );
        assert_eq!(ov.category, FailureCategory::ContextOverflow);
        assert!(!ov.retryable);

        let nf = classify_http_failure(
            404,
            r#"{"error":{"message":"Model foo does not exist"}}"#,
            "http://127.0.0.1:11434/v1",
            None,
        );
        assert_eq!(nf.category, FailureCategory::ModelNotFound);
        assert!(!nf.retryable);
    }
}
