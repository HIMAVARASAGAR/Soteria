//! HTTP diagnostics, transport errors and retry timing.

use reqwest::header::HeaderMap;
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureCategory {
    AuthInvalid,
    ConnectionRefused,
    ContextOverflow,
    EndpointNotFound,
    LocalhostResolutionFailed,
    MalformedProviderResponse,
    ModelNotFound,
    ModelRetired,
    NetworkError,
    ProviderUnavailable,
    RateLimited,
    RequestTimeout,
    RequestTooLarge,
    TokenRateLimit,
    ToolCallIncompatible,
    Unknown,
    UnsupportedParameter,
    VisionNotSupported,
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
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(body) {
        let root = value
            .as_array()
            .and_then(|arr| arr.first())
            .unwrap_or(&value);
        let field = &root["error"];
        let candidate = field
            .get("message")
            .unwrap_or(field)
            .as_str()
            .or_else(|| root["message"].as_str());
        if let Some(text) = candidate.filter(|s| !s.trim().is_empty()) {
            return text.into();
        }
    }
    match body.trim() {
        "" => format!("HTTP {status}"),
        other => other.chars().take(400).collect(),
    }
}

pub fn parse_retry_after(headers: Option<&HeaderMap>) -> Option<Duration> {
    let headers = headers?;
    let number = |key: &str| headers.get(key)?.to_str().ok().map(str::trim);
    let seconds = number("retry-after")
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v >= 0.);
    let interval = match seconds {
        Some(delay) => Duration::from_secs_f64(delay.min(300.)),
        None => Duration::from_millis(number("retry-after-ms")?.parse::<u64>().ok()?.min(300000)),
    };
    Some(interval)
}

// Choose a category before constructing display and retry metadata. Within
// each status the first matching policy wins, including ambiguous responses.
fn category_for(status: u16, text: &str) -> FailureCategory {
    use FailureCategory::*;
    let any = |words: &[&str]| words.iter().any(|word| text.contains(word));
    let overflow = || {
        any(&[
            "context length",
            "context_length_exceeded",
            "input length",
            "maximum context",
            "prompt is too long",
            "too many tokens",
        ])
    };
    let retired = || {
        any(&["version", "snapshot", "model"])
            && any(&[
                "decommissioned",
                "deprecated",
                "end of life",
                "no longer available",
                "no longer supported",
                "retired",
                "shut down",
            ])
    };
    let unavailable = || {
        text.contains("model")
            && any(&[
                "unknown model",
                "unavailable model",
                "does not exist",
                "not found",
                "invalid model",
            ])
    };
    let parameter = || {
        any(&[
            "unknown field",
            "unsupported value",
            "unsupported parameter",
            "extra inputs are not permitted",
            "unrecognized request argument",
        ]) || text.contains("not supported")
            && any(&[
                "parameter",
                "reasoning_effort",
                "max_completion_tokens",
                "stream_options",
                "thinking",
            ])
    };
    match status {
        401 | 403 => AuthInvalid,
        413 | 429 if any(&[" tpm ", "tokens per minute"]) && any(&["limit", "too large"]) => {
            TokenRateLimit
        }
        429 => RateLimited,
        413 => {
            if overflow() {
                ContextOverflow
            } else {
                RequestTooLarge
            }
        }
        400 | 404 | 410 if retired() => ModelRetired,
        404 | 400 if unavailable() => ModelNotFound,
        404 => EndpointNotFound,
        400 | 500.. if overflow() => ContextOverflow,
        400 if any(&[
            "function call",
            "function calling",
            "tool_call",
            "tool_calls",
            "tool_result",
            "tool_use",
        ]) =>
        {
            ToolCallIncompatible
        }
        400 | 422 if parameter() => UnsupportedParameter,
        400..
            if any(&[
                "<!doctype html",
                "<html",
                "invalid json",
                "malformed",
                "not valid json",
                "unexpected token",
            ]) =>
        {
            MalformedProviderResponse
        }
        500.. => ProviderUnavailable,
        _ => Unknown,
    }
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
            "Soteria timed out waiting for the model. Try again once it has loaded or extend the timeout."
                .to_string(),
        )
    } else if is_local
        && (lower.contains("dns") || lower.contains("resolve") || lower.contains("nodename"))
    {
        (
            FailureCategory::LocalhostResolutionFailed,
            "Use 127.0.0.1 in the provider URL if localhost does not resolve. Check the server port."
                .to_string(),
        )
    } else if err.is_connect() || lower.contains("connection refused") {
        (
            FailureCategory::ConnectionRefused,
            if is_local {
                "Start your local model server and check its port in /provider.".to_string()
            } else {
                "The endpoint refused the connection. Check the URL in /provider and your network settings."
                    .to_string()
            },
        )
    } else {
        (
            FailureCategory::NetworkError,
            "The connection ended before Soteria received an answer.".to_string(),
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

    use FailureCategory::*;
    let category = category_for(status, &lower);
    let exhausted = [
        "exceeded your current quota",
        "limit: 0",
        "spending cap",
        "spend cap",
        "insufficient_quota",
        "quota exceeded",
        "credit balance",
        "billing",
    ]
    .iter()
    .any(|needle| lower.contains(needle));
    let retryable = category == ProviderUnavailable || (category == RateLimited && !exhausted);
    let delay = match category {
        ProviderUnavailable | TokenRateLimit => retry_after,
        RateLimited if !exhausted => retry_after,
        _ => None,
    };
    let hint: String = match category {
        AuthInvalid if ["token has expired","token expired","token revoked"]
            .iter().any(|s| lower.contains(s)) => "Sign in again to renew your OAuth access.".into(),
        AuthInvalid => "The provider rejected the credentials. Review the key in /provider.".into(),
        EndpointNotFound => match hostname.filter(|_|!is_local) {
            Some(host) => format!("HTTP 404 from {host}. Check the model and route in /provider."),
            None => "HTTP 404. Check the endpoint path in /provider. Some servers need a /v1 suffix.".into()
        },
        RateLimited if exhausted => "Account spending cap or quota reached. Update billing limits or switch providers.".into(),
        RateLimited => "Provider rate-limited the request. Retrying with backoff.".into(),
        TokenRateLimit => "Request exceeds provider tokens-per-minute allowance. Reduce context or active skills.".into(),
        RequestTooLarge => "Provider request payload limit exceeded.".into(),
        ModelRetired => "This model has been retired or deprecated by the provider. Select an active replacement model with /model.".into(),
        ModelNotFound => "Selected model is unavailable or not installed on this endpoint.".into(),
        ContextOverflow => "Prompt context exceeded model limit. Compact history or reduce context.".into(),
        ToolCallIncompatible => "Provider rejected tool-calling schema; verify model supports function/tool calls.".into(),
        UnsupportedParameter => "Provider rejected a request parameter (e.g. reasoning or token setting). Reset controls or switch model.".into(),
        MalformedProviderResponse => "Provider returned HTML or non-JSON where JSON was expected.".into(),
        ProviderUnavailable => "Provider temporarily unavailable; transient retry applies.".into(),
        _ => String::new()
    };
    failure(
        category,
        Some(status),
        message,
        (!hint.is_empty()).then_some(hint),
        retryable,
        delay,
        raw_detail,
    )
}

pub fn compute_retry_delay(
    attempt: u32,
    retry_after: Option<Duration>,
    max_delay_ms: u64,
) -> Duration {
    let cap = Duration::from_millis(max_delay_ms);
    if let Some(server) = retry_after {
        return server.min(cap);
    }
    // The cap precedes the compatibility adjustment for locally computed delays.
    let base = (500_u64 << attempt.min(10)).min(max_delay_ms);
    let adjustment = (u64::from(attempt) * 7 + 3) % 15;
    Duration::from_millis(base + base * adjustment / 100)
}

#[cfg(test)]
mod policy_tests {
    use super::*;
    #[test]
    fn ambiguous_responses_follow_status_specific_order() {
        use FailureCategory::*;
        for (code, text, want) in [
            (401, "model retired", AuthInvalid),
            (404, "model not found and retired", ModelRetired),
            (400, "tool_calls context length", ContextOverflow),
            (429, "limit: 0 tokens per minute", TokenRateLimit),
            (503, "invalid json", MalformedProviderResponse),
            (413, "unsupported parameter", RequestTooLarge),
        ] {
            assert_eq!(category_for(code, text), want);
        }
    }
    #[test]
    fn delay_falls_back_to_milliseconds() {
        let mut headers = HeaderMap::new();
        headers.insert("retry-after", "NaN".parse().unwrap());
        headers.insert("retry-after-ms", "250".parse().unwrap());
        assert_eq!(
            parse_retry_after(Some(&headers)),
            Some(Duration::from_millis(250))
        );
        assert_eq!(
            compute_retry_delay(0, None, 100),
            Duration::from_millis(103)
        );
    }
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

    #[test]
    fn unwraps_gemini_array_error_and_marks_spend_cap_non_retryable() {
        let retired = classify_http_failure(
            404,
            r#"[{"error":{"code":404,"message":"This model models/gemini-4-argon is no longer available to new users. Please update your code to use models/gemini-4-carbon.","status":"NOT_FOUND"}}]"#,
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-4-argon:streamGenerateContent",
            None,
        );
        assert_eq!(retired.category, FailureCategory::ModelRetired);
        assert!(!retired.retryable);
        assert!(
            retired
                .message
                .starts_with("This model models/gemini-4-argon")
        );
        assert!(!retired.message.contains('{'));

        let spend_cap = classify_http_failure(
            429,
            r#"[{"error":{"code":429,"message":"Your project has exceeded its monthly spending cap. Please go to AI Studio at https://aistudio.google.com/spend.","status":"RESOURCE_EXHAUSTED"}}]"#,
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-3.8-flash:streamGenerateContent",
            None,
        );
        assert_eq!(spend_cap.category, FailureCategory::RateLimited);
        assert!(!spend_cap.retryable);
        assert!(
            spend_cap
                .hint
                .as_deref()
                .unwrap_or_default()
                .contains("spending cap")
        );
        assert!(
            !spend_cap
                .hint
                .as_deref()
                .unwrap_or_default()
                .contains("Retrying")
        );
    }
}
