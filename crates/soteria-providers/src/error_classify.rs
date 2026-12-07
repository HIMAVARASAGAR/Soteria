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
    ModelRetired,
    ModelNotFound,
    EndpointNotFound,
    UnsupportedParameter,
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

    pub fn label(self) -> &'static str {
        match self {
            Self::ConnectionRefused => "Connection refused",
            Self::LocalhostResolutionFailed => "Localhost DNS failure",
            Self::RequestTimeout => "Request timed out",
            Self::NetworkError => "Network error",
            Self::AuthInvalid => "Authentication failed",
            Self::RateLimited => "Rate limit exceeded",
            Self::ModelRetired => "Model retired or deprecated",
            Self::ModelNotFound => "Model unavailable",
            Self::EndpointNotFound => "Endpoint not found",
            Self::UnsupportedParameter => "Unsupported request parameter",
            Self::VisionNotSupported => "Vision not supported",
            Self::RequestTooLarge => "Request payload too large",
            Self::TokenRateLimit => "Tokens-per-minute limit",
            Self::ContextOverflow => "Context window exceeded",
            Self::ToolCallIncompatible => "Tool calling unsupported",
            Self::MalformedProviderResponse => "Malformed provider response",
            Self::ProviderUnavailable => "Provider temporarily unavailable",
            Self::Unknown => "Provider error",
        }
    }

    pub fn recovery_actions(self) -> Vec<String> {
        match self {
            Self::AuthInvalid => vec![
                "/provider (verify or rotate API key)".into(),
                "Check environment credentials".into(),
            ],
            Self::ModelRetired | Self::ModelNotFound => vec![
                "/model (select an active model)".into(),
                "/model refresh (reload provider catalog)".into(),
            ],
            Self::UnsupportedParameter => vec![
                "/effort auto (reset reasoning control)".into(),
                "/model (switch to a compatible model)".into(),
            ],
            Self::ToolCallIncompatible => vec![
                "/model (select a tool-capable model)".into(),
                "/provider (verify endpoint compatibility)".into(),
            ],
            Self::ContextOverflow | Self::RequestTooLarge => vec![
                "/compact (archive older turns into memory)".into(),
                "/request-size (inspect largest context contributors)".into(),
            ],
            Self::RateLimited | Self::TokenRateLimit | Self::ProviderUnavailable => vec![
                "Wait briefly and retry".into(),
                "/model (switch to an alternate model or route)".into(),
            ],
            Self::ConnectionRefused
            | Self::LocalhostResolutionFailed
            | Self::RequestTimeout
            | Self::NetworkError
            | Self::EndpointNotFound => vec![
                "/provider (check base URL and endpoint health)".into(),
                "Retry request".into(),
            ],
            Self::VisionNotSupported => {
                vec!["/model (select a vision-capable model)".into()]
            }
            Self::MalformedProviderResponse | Self::Unknown => vec![
                "/provider (inspect endpoint configuration)".into(),
                "Retry request".into(),
            ],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClassifiedFailure {
    pub category: FailureCategory,
    pub retryable: bool,
    pub status: Option<u16>,
    pub message: String,
    pub hint: Option<String>,
    pub retry_after: Option<Duration>,
    #[serde(default)]
    pub raw_detail: Option<String>,
    #[serde(default)]
    pub recovery_actions: Vec<String>,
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

fn is_model_retired(body_lower: &str) -> bool {
    (body_lower.contains("retired")
        || body_lower.contains("deprecated")
        || body_lower.contains("decommissioned")
        || body_lower.contains("shut down")
        || body_lower.contains("end of life")
        || body_lower.contains("no longer supported")
        || body_lower.contains("no longer available"))
        && (body_lower.contains("model")
            || body_lower.contains("version")
            || body_lower.contains("snapshot"))
}

fn is_model_not_found(body_lower: &str) -> bool {
    body_lower.contains("model")
        && (body_lower.contains("not found")
            || body_lower.contains("does not exist")
            || body_lower.contains("unknown model")
            || body_lower.contains("unavailable model")
            || body_lower.contains("invalid model"))
}

fn is_unsupported_param(body_lower: &str) -> bool {
    body_lower.contains("unsupported parameter")
        || body_lower.contains("unsupported value")
        || body_lower.contains("unknown field")
        || body_lower.contains("extra inputs are not permitted")
        || body_lower.contains("unrecognized request argument")
        || (body_lower.contains("not supported")
            && (body_lower.contains("reasoning_effort")
                || body_lower.contains("thinking")
                || body_lower.contains("max_completion_tokens")
                || body_lower.contains("stream_options")
                || body_lower.contains("parameter")))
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
        message: msg.clone(),
        hint: Some(hint),
        retry_after: None,
        raw_detail: Some(format!("url={url} error={msg}")),
        recovery_actions: category.recovery_actions(),
    }
}

fn failure(
    category: FailureCategory,
    status: Option<u16>,
    message: String,
    hint: Option<String>,
    retryable: bool,
    retry_after: Option<Duration>,
    raw_detail: Option<String>,
) -> ClassifiedFailure {
    ClassifiedFailure {
        category,
        retryable,
        status,
        message,
        hint,
        retry_after,
        raw_detail,
        recovery_actions: category.recovery_actions(),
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
    let raw_snippet: String = body.trim().chars().take(1600).collect();
    let raw_detail = if raw_snippet.is_empty() {
        Some(format!("HTTP {status} from {url}"))
    } else {
        Some(format!("HTTP {status} from {url}: {raw_snippet}"))
    };

    if status == 401 || status == 403 {
        let expired = lower.contains("token expired")
            || lower.contains("token has expired")
            || lower.contains("token revoked");
        return failure(
            FailureCategory::AuthInvalid,
            Some(status),
            message,
            Some(if expired {
                "OAuth token expired. Re-authenticate and retry.".into()
            } else {
                "Authentication failed. Verify API key or credential configuration.".into()
            }),
            false,
            None,
            raw_detail,
        );
    }

    if (status == 413 || status == 429)
        && (lower.contains("tokens per minute") || lower.contains(" tpm "))
        && (lower.contains("too large") || lower.contains("limit"))
    {
        return failure(
            FailureCategory::TokenRateLimit,
            Some(status),
            message,
            Some(
                "Request exceeds provider tokens-per-minute allowance. Reduce context or active skills."
                    .into(),
            ),
            false,
            retry_after,
            raw_detail,
        );
    }

    if status == 413 && !is_context_overflow(&lower) {
        return failure(
            FailureCategory::RequestTooLarge,
            Some(status),
            message,
            Some("Provider request payload limit exceeded.".into()),
            false,
            None,
            raw_detail,
        );
    }

    if status == 429 {
        let quota_zero =
            lower.contains("limit: 0") || lower.contains("exceeded your current quota");
        return failure(
            FailureCategory::RateLimited,
            Some(status),
            message,
            Some(if quota_zero {
                "Quota exhausted on provider account.".into()
            } else {
                "Provider rate-limited the request. Retrying with backoff.".into()
            }),
            !quota_zero,
            retry_after,
            raw_detail,
        );
    }

    if (status == 404 || status == 410 || status == 400) && is_model_retired(&lower) {
        return failure(
            FailureCategory::ModelRetired,
            Some(status),
            message,
            Some("This model has been retired or deprecated by the provider. Select an active replacement model with /model.".into()),
            false,
            None,
            raw_detail,
        );
    }

    if (status == 404 || status == 400) && is_model_not_found(&lower) {
        return failure(
            FailureCategory::ModelNotFound,
            Some(status),
            message,
            Some("Selected model is unavailable or not installed on this endpoint.".into()),
            false,
            None,
            raw_detail,
        );
    }

    if status == 404 {
        let hint = match hostname {
            Some(h) if !is_local => format!(
                "Endpoint at {h} returned 404. Verify provider base URL and model compatibility."
            ),
            _ => "Endpoint not found (404). Confirm base URL includes /v1 for OpenAI-compatible servers.".into(),
        };
        return failure(
            FailureCategory::EndpointNotFound,
            Some(status),
            message,
            Some(hint),
            false,
            None,
            raw_detail,
        );
    }

    if (status == 413 || status == 400 || status >= 500) && is_context_overflow(&lower) {
        return failure(
            FailureCategory::ContextOverflow,
            Some(status),
            message,
            Some("Prompt context exceeded model limit. Compact history or reduce context.".into()),
            false,
            None,
            raw_detail,
        );
    }

    if status == 400 && is_tool_incompat(&lower) {
        return failure(
            FailureCategory::ToolCallIncompatible,
            Some(status),
            message,
            Some(
                "Provider rejected tool-calling schema; verify model supports function/tool calls."
                    .into(),
            ),
            false,
            None,
            raw_detail,
        );
    }

    if (status == 400 || status == 422) && is_unsupported_param(&lower) {
        return failure(
            FailureCategory::UnsupportedParameter,
            Some(status),
            message,
            Some(
                "Provider rejected a request parameter (e.g. reasoning or token setting). Reset controls or switch model.".into(),
            ),
            false,
            None,
            raw_detail,
        );
    }

    if status >= 400 && is_malformed(&lower) {
        return failure(
            FailureCategory::MalformedProviderResponse,
            Some(status),
            message,
            Some("Provider returned HTML or non-JSON where JSON was expected.".into()),
            false,
            None,
            raw_detail,
        );
    }

    if status >= 500 || status == 529 {
        return failure(
            FailureCategory::ProviderUnavailable,
            Some(status),
            message,
            Some("Provider temporarily unavailable; transient retry applies.".into()),
            true,
            retry_after,
            raw_detail,
        );
    }

    failure(
        FailureCategory::Unknown,
        Some(status),
        message,
        None,
        false,
        None,
        raw_detail,
    )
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
