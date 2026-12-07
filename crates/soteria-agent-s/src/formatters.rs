//! LLM output extraction, validation formatters, and feedback retry loop
//! derived from `gui_agents/s3/utils/{common_utils.py, formatters.py}`.

use crate::memory::FORMATTING_FEEDBACK_PROMPT;
use regex::Regex;
use soteria_providers::{
    ProviderAdapter, ProviderChatRequest, ProviderError, ProviderMessage, Reasoning, StreamChunk,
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
    let has_thoughts =
        full_response.contains("<thoughts>") && full_response.contains("</thoughts>");
    let has_answer = full_response.contains("<answer>") && full_response.contains("</answer>");
    if !has_thoughts || !has_answer {
        return (full_response.to_string(), String::new());
    }
    let thoughts = full_response
        .rsplit("<thoughts>")
        .next()
        .and_then(|s| s.split("</thoughts>").next())
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    let answer = full_response
        .rsplit("<answer>")
        .next()
        .and_then(|s| s.split("</answer>").next())
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    (answer, thoughts)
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

/// Executes a non-tool chat request returning `(visible_text, thinking_text)`.
pub async fn call_llm_once_with_thinking(
    provider: &dyn ProviderAdapter,
    model: &str,
    messages: Vec<ProviderMessage>,
    max_tokens: Option<u32>,
    reasoning: Reasoning,
    cancel: CancellationToken,
) -> Result<(String, String), ProviderError> {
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
        while let Some(chunk) = rx.recv().await {
            match chunk {
                StreamChunk::TextDelta(d) => text_out.push_str(&d),
                StreamChunk::ThinkingDelta(d) => think_out.push_str(&d),
                _ => {}
            }
        }
        (text_out, think_out)
    });
    res?;
    Ok(collected)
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

/// Calls LLM with up to 3 attempts, injecting `FORMATTING_FEEDBACK_PROMPT` on format failure.
pub async fn call_llm_formatted(
    provider: &dyn ProviderAdapter,
    model: &str,
    base_messages: Vec<ProviderMessage>,
    checkers: &[FormatChecker],
    reasoning: Reasoning,
    cancel: CancellationToken,
) -> Result<String, ProviderError> {
    let mut messages = base_messages;
    let mut last_response = String::new();
    for attempt in 0..3 {
        let response = call_llm_once(
            provider,
            model,
            messages.clone(),
            Some(2048),
            reasoning,
            cancel.clone(),
        )
        .await?;
        last_response = response.clone();
        let mut errors = Vec::new();
        for checker in checkers {
            if let Err(msg) = checker(&response).await {
                errors.push(msg);
            }
        }
        if errors.is_empty() {
            return Ok(response);
        }
        if attempt < 2 {
            let feedback = errors
                .into_iter()
                .map(|e| format!("- {e}"))
                .collect::<Vec<_>>()
                .join("\n");
            messages.push(ProviderMessage::Assistant {
                content: Some(response),
                tool_calls: Vec::new(),
            });
            messages.push(ProviderMessage::User {
                content: FORMATTING_FEEDBACK_PROMPT.replace("FORMATTING_FEEDBACK", &feedback),
            });
        }
    }
    Ok(last_response)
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
    }
}
