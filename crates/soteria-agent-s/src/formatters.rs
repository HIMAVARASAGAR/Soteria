//! LLM output extraction, validation formatters, and feedback retry loop
//! derived from `gui_agents/s3/utils/{common_utils.py, formatters.py}`.

use crate::memory::FORMATTING_FEEDBACK_PROMPT;
use regex::Regex;
use soteria_providers::{
    ProviderAdapter, ProviderChatRequest, ProviderError, ProviderMessage, Reasoning, StreamChunk,
    TokenUsage,
};
use std::future::Future;
use std::pin::Pin;
use std::sync::LazyLock;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

static CODE_BLOCK_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)```(?:\w+\s+)?(.*?)```").unwrap());
static AGENT_FN_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"agent\.\w+\(.*\)").unwrap());

pub fn split_thinking_response(full_response: &str) -> (String, String) {
    let extract_tag = |tag: &str| -> Option<String> {
        let open = format!("<{tag}>");
        let close = format!("</{tag}>");
        if !full_response.contains(&open) || !full_response.contains(&close) {
            return None;
        }
        full_response
            .rsplit(&open)
            .next()
            .and_then(|s| s.split(&close).next())
            .map(|s| s.trim().to_string())
    };
    let answer = match extract_tag("answer") {
        Some(a) => a,
        None => return (full_response.to_string(), String::new()),
    };
    let detail = extract_tag("evidence")
        .or_else(|| extract_tag("summary"))
        .or_else(|| extract_tag("thoughts"));
    match detail {
        Some(d) => (answer, d),
        None => (full_response.to_string(), String::new()),
    }
}

pub fn parse_code_from_string(input: &str) -> String {
    let trimmed = input.trim();
    let mut last = String::new();
    for caps in CODE_BLOCK_RE.captures_iter(trimmed) {
        if let Some(m) = caps.get(1) {
            last = m.as_str().trim().to_string();
        }
    }
    last
}

pub fn extract_agent_functions(code: &str) -> Vec<String> {
    AGENT_FN_RE
        .find_iter(code)
        .map(|m| m.as_str().to_string())
        .collect()
}

pub fn single_action_check(response: &str) -> Result<(), &'static str> {
    let code = parse_code_from_string(response);
    if extract_agent_functions(&code).len() == 1 {
        Ok(())
    } else {
        Err("Incorrect code: There must be a single agent action in the code response.")
    }
}

pub fn bounded_action_sequence_check(response: &str) -> Result<(), &'static str> {
    let code = parse_code_from_string(response);
    let count = extract_agent_functions(&code).len();
    if (1..=6).contains(&count) {
        Ok(())
    } else {
        Err(
            "Incorrect code: Provide 1 to 6 valid `agent.<method>(...)` calls inside a single ```python``` block.",
        )
    }
}

pub fn thoughts_answer_tag_check(response: &str) -> Result<(), &'static str> {
    let (_answer, thoughts) = split_thinking_response(response);
    if thoughts.is_empty() {
        Err(
            "Incorrect response: The response must contain both <thoughts>...</thoughts> and <answer>...</answer> tags.",
        )
    } else {
        Ok(())
    }
}

pub fn evidence_answer_tag_check(response: &str) -> Result<(), &'static str> {
    let (_answer, detail) = split_thinking_response(response);
    if detail.is_empty() {
        Err(
            "Incorrect response: The response must contain <evidence>...</evidence> (or <summary>...</summary>) and <answer>...</answer> tags.",
        )
    } else {
        Ok(())
    }
}

pub fn integer_answer_check(response: &str) -> Result<(), &'static str> {
    let (answer, _) = split_thinking_response(response);
    let clean = answer.trim();
    if !clean.is_empty() && clean.chars().all(|c| c.is_ascii_digit()) {
        Ok(())
    } else {
        Err("Incorrect response: The <answer>...</answer> tag must contain a single integer.")
    }
}

pub type FormatChecker =
    Box<dyn Fn(&str) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send>> + Send + Sync>;

#[derive(Debug, Clone)]
pub struct LlmCallOutcome {
    pub text: String,
    pub thinking: String,
    pub usage: Option<TokenUsage>,
    pub payload_bytes: usize,
    pub latency_ms: u64,
    pub retries: usize,
}

fn estimate_messages_payload_bytes(messages: &[ProviderMessage]) -> usize {
    serde_json::to_vec(messages).map(|v| v.len()).unwrap_or(0)
}

/// Executes a non-tool chat request returning `(visible_text, thinking_text, usage, payload_bytes, latency_ms)`.
pub async fn call_llm_once_with_outcome(
    provider: &dyn ProviderAdapter,
    model: &str,
    messages: Vec<ProviderMessage>,
    max_tokens: Option<u32>,
    reasoning: Reasoning,
    cancel: CancellationToken,
) -> Result<LlmCallOutcome, ProviderError> {
    if cancel.is_cancelled() {
        return Err(ProviderError::Cancelled);
    }
    let started = std::time::Instant::now();
    let payload_bytes = estimate_messages_payload_bytes(&messages);
    let (tx, mut rx) = mpsc::channel::<StreamChunk>(128);
    let req = ProviderChatRequest {
        model: model.to_string(),
        messages,
        tools: Vec::new(),
        max_tokens: max_tokens.or(Some(2048)),
        reasoning,
        reasoning_override: None,
    };
    let (res, collected) = tokio::join!(provider.stream_chat(req, tx, cancel), async move {
        let mut text_out = String::new();
        let mut think_out = String::new();
        let mut usage_out: Option<TokenUsage> = None;
        while let Some(chunk) = rx.recv().await {
            match chunk {
                StreamChunk::TextDelta(d) => text_out.push_str(&d),
                StreamChunk::ThinkingDelta(d) => think_out.push_str(&d),
                StreamChunk::Usage(u) if u.input_tokens > 0 || u.output_tokens > 0 => {
                    usage_out = Some(u);
                }
                _ => {}
            }
        }
        (text_out, think_out, usage_out)
    });
    res?;
    Ok(LlmCallOutcome {
        text: collected.0,
        thinking: collected.1,
        usage: collected.2,
        payload_bytes,
        latency_ms: started.elapsed().as_millis() as u64,
        retries: 0,
    })
}

/// Executes a non-tool chat request returning `(visible_text, thinking_text)`.
pub async fn call_llm_once_with_thinking(
    provider: &dyn ProviderAdapter,
    model: &str,
    messages: Vec<ProviderMessage>,
    max_tokens: Option<u32>,
    reasoning: Reasoning,
    cancel: CancellationToken,
) -> Result<(String, String), ProviderError> {
    let out = call_llm_once_with_outcome(provider, model, messages, max_tokens, reasoning, cancel)
        .await?;
    Ok((out.text, out.thinking))
}

/// Executes a non-tool chat request against a Soteria `ProviderAdapter`, collecting full text.
pub async fn call_llm_once(
    provider: &dyn ProviderAdapter,
    model: &str,
    messages: Vec<ProviderMessage>,
    max_tokens: Option<u32>,
    reasoning: Reasoning,
    cancel: CancellationToken,
) -> Result<String, ProviderError> {
    let (text, _thinking) =
        call_llm_once_with_thinking(provider, model, messages, max_tokens, reasoning, cancel)
            .await?;
    Ok(text)
}

/// Calls LLM with up to 3 attempts, injecting `FORMATTING_FEEDBACK_PROMPT` on format failure,
/// returning full text + aggregated usage, payload bytes, latency, and format retries.
pub async fn call_llm_formatted_with_outcome(
    provider: &dyn ProviderAdapter,
    model: &str,
    base_messages: Vec<ProviderMessage>,
    checkers: &[FormatChecker],
    reasoning: Reasoning,
    cancel: CancellationToken,
) -> Result<LlmCallOutcome, ProviderError> {
    let mut messages = base_messages;
    let mut total_bytes = 0usize;
    let mut total_latency = 0u64;
    let mut retries = 0usize;
    let mut total_usage = TokenUsage::default();
    let mut saw_usage = false;
    for attempt in 0..3 {
        if cancel.is_cancelled() {
            return Err(ProviderError::Cancelled);
        }
        let outcome = call_llm_once_with_outcome(
            provider,
            model,
            messages.clone(),
            Some(2048),
            reasoning,
            cancel.clone(),
        )
        .await?;
        total_bytes += outcome.payload_bytes;
        total_latency += outcome.latency_ms;
        if let Some(u) = outcome.usage {
            saw_usage = true;
            total_usage.input_tokens += u.input_tokens;
            total_usage.output_tokens += u.output_tokens;
            total_usage.cache_read_input_tokens += u.cache_read_input_tokens;
            total_usage.cache_creation_input_tokens += u.cache_creation_input_tokens;
        }
        let mut errors = Vec::new();
        for checker in checkers {
            if let Err(msg) = checker(&outcome.text).await {
                errors.push(msg);
            }
        }
        if errors.is_empty() {
            return Ok(LlmCallOutcome {
                text: outcome.text,
                thinking: outcome.thinking,
                usage: saw_usage.then_some(total_usage),
                payload_bytes: total_bytes,
                latency_ms: total_latency,
                retries,
            });
        }
        if attempt < 2 {
            retries += 1;
            let feedback = errors
                .into_iter()
                .map(|e| format!("- {e}"))
                .collect::<Vec<_>>()
                .join("\n");
            messages.push(ProviderMessage::Assistant {
                content: Some(outcome.text),
                tool_calls: Vec::new(),
            });
            messages.push(ProviderMessage::User {
                content: FORMATTING_FEEDBACK_PROMPT.replace("FORMATTING_FEEDBACK", &feedback),
            });
        }
    }
    Err(ProviderError::Protocol(
        "Model did not return a valid action after three format attempts".into(),
    ))
}

/// Calls LLM with up to 3 attempts, injecting `FORMATTING_FEEDBACK_PROMPT` on format failure.
pub async fn call_llm_formatted(
    provider: &dyn ProviderAdapter,
    model: &str,
    base_messages: Vec<ProviderMessage>,
    checkers: &[FormatChecker],
    reasoning: Reasoning,
    cancel: CancellationToken,
) -> Result<String, ProviderError> {
    let out = call_llm_formatted_with_outcome(
        provider,
        model,
        base_messages,
        checkers,
        reasoning,
        cancel,
    )
    .await?;
    Ok(out.text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_code_and_thinking_tags_cleanly() {
        let raw = "(Next Action)\nClick Save\n```python\nagent.click(\"The Save button at top left\", 1, \"left\")\n```";
        let code = parse_code_from_string(raw);
        assert_eq!(
            code,
            "agent.click(\"The Save button at top left\", 1, \"left\")"
        );
        assert!(single_action_check(raw).is_ok());

        let tagged = "<thoughts>step 1</thoughts>\n<answer>2</answer>";
        let (ans, thoughts) = split_thinking_response(tagged);
        assert_eq!(ans, "2");
        assert_eq!(thoughts, "step 1");
        assert!(thoughts_answer_tag_check(tagged).is_ok());
        assert!(integer_answer_check(tagged).is_ok());
        assert!(evidence_answer_tag_check(tagged).is_ok());

        let evidenced = "<evidence>Transition: expected_state_transition</evidence>\n<answer>Opened menu</answer>";
        let (ans, ev) = split_thinking_response(evidenced);
        assert_eq!(ans, "Opened menu");
        assert_eq!(ev, "Transition: expected_state_transition");
        assert!(evidence_answer_tag_check(evidenced).is_ok());

        let summarized = "<summary>Checked CSV schema</summary>\n<answer>DONE</answer>";
        let (ans, sum) = split_thinking_response(summarized);
        assert_eq!(ans, "DONE");
        assert_eq!(sum, "Checked CSV schema");
        assert!(evidence_answer_tag_check(summarized).is_ok());

        assert!(evidence_answer_tag_check("<answer>DONE</answer>").is_err());
    }
}
