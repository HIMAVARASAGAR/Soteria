//! OpenAI / OpenAI-compatible SSE streaming adapter (`reqwest` + normalized chunks).

use crate::error_classify::{classify_http_failure, classify_network_error, compute_retry_delay};
use crate::sanitize::{ThinkTagFilter, normalize_tool_arguments};
use crate::sse::{SseLineBuffer, next_chunk_with_timeout};
use crate::types::{
    ProviderAdapter, ProviderChatRequest, ProviderError, ProviderKind, ProviderMessage,
    ResolvedProviderConfig, StreamChunk, TokenUsage, ToolCallItem,
};
use async_trait::async_trait;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

pub struct OpenAiCompatibleAdapter {
    client: reqwest::Client,
    base_url: String,
    api_key: Option<String>,
    model: String,
    kind: ProviderKind,
    max_retries: u32,
}

impl OpenAiCompatibleAdapter {
    pub fn new(
        base_url: impl Into<String>,
        api_key: Option<String>,
        model: impl Into<String>,
        kind: ProviderKind,
    ) -> Result<Self, ProviderError> {
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(std::time::Duration::from_secs(15))
            .build()
            .map_err(|e| ProviderError::Transport(e.to_string()))?;
        Ok(Self {
            client,
            base_url: base_url.into().trim_end_matches('/').to_string(),
            api_key,
            model: model.into(),
            kind,
            max_retries: 2,
        })
    }

    pub fn with_max_retries(mut self, max_retries: u32) -> Self {
        self.max_retries = max_retries;
        self
    }

    pub fn from_config(cfg: &ResolvedProviderConfig) -> Result<Self, ProviderError> {
        let base_url = cfg
            .base_url
            .clone()
            .unwrap_or_else(|| "https://api.openai.com/v1".into());
        Self::new(base_url, cfg.api_key.clone(), cfg.model.clone(), cfg.kind)
    }

    fn build_payload(&self, req: &ProviderChatRequest) -> Value {
        let messages: Vec<Value> = req
            .messages
            .iter()
            .map(|m| match m {
                ProviderMessage::System { content } => {
                    json!({ "role": "system", "content": content })
                }
                ProviderMessage::User { content } => {
                    json!({ "role": "user", "content": content })
                }
                ProviderMessage::UserMultimodal {
                    content,
                    images,
                    put_text_last,
                } => {
                    let mut parts: Vec<Value> = Vec::new();
                    if !*put_text_last {
                        parts.push(json!({ "type": "text", "text": content }));
                    }
                    for img in images {
                        let detail = img.detail.as_deref().unwrap_or("high");
                        parts.push(json!({
                            "type": "image_url",
                            "image_url": {
                                "url": format!("data:{};base64,{}", img.media_type, img.base64_data),
                                "detail": detail,
                            }
                        }));
                    }
                    if *put_text_last {
                        parts.push(json!({ "type": "text", "text": content }));
                    }
                    json!({ "role": "user", "content": parts })
                }
                ProviderMessage::Assistant {
                    content,
                    tool_calls,
                } => {
                    let mut obj = serde_json::Map::new();
                    obj.insert("role".into(), json!("assistant"));
                    if let Some(c) = content {
                        obj.insert("content".into(), json!(c));
                    } else {
                        obj.insert("content".into(), Value::Null);
                    }
                    if !tool_calls.is_empty() {
                        let tcs: Vec<Value> = tool_calls
                            .iter()
                            .map(|tc| {
                                json!({
                                    "id": tc.id,
                                    "type": "function",
                                    "function": {
                                        "name": tc.name,
                                        "arguments": tc.arguments.to_string(),
                                    }
                                })
                            })
                            .collect();
                        obj.insert("tool_calls".into(), Value::Array(tcs));
                    }
                    Value::Object(obj)
                }
                ProviderMessage::Tool {
                    tool_call_id,
                    content,
                    ..
                } => json!({
                    "role": "tool",
                    "tool_call_id": tool_call_id,
                    "content": content,
                }),
            })
            .collect();

        let mut payload = json!({
            "model": req.model,
            "messages": messages,
            "stream": true,
            "stream_options": { "include_usage": true },
        });

        if !req.tools.is_empty() {
            let tools: Vec<Value> = req
                .tools
                .iter()
                .map(|t| {
                    json!({
                        "type": "function",
                        "function": {
                            "name": t.name,
                            "description": t.description,
                            "parameters": t.parameters,
                        }
                    })
                })
                .collect();
            payload["tools"] = Value::Array(tools);
        }
        let controls = crate::ReasoningCapability::for_model_resolved(
            self.kind(),
            self.endpoint(),
            &req.model,
            req.reasoning_override.unwrap_or_default(),
        );
        controls.apply(req.reasoning, &mut payload);
        if let Some(max_toks) = req.max_tokens {
            let field = if controls.uses_max_completion_tokens() {
                "max_completion_tokens"
            } else {
                "max_tokens"
            };
            payload[field] = json!(max_toks);
        }
        payload
    }
}

#[derive(Default)]
struct PartialToolCall {
    id: String,
    name: String,
    arguments_buf: String,
}

#[async_trait]
impl ProviderAdapter for OpenAiCompatibleAdapter {
    fn kind(&self) -> ProviderKind {
        self.kind
    }

    fn model(&self) -> &str {
        &self.model
    }

    fn endpoint(&self) -> Option<&str> {
        Some(&self.base_url)
    }

    async fn list_models(&self) -> Result<Vec<String>, ProviderError> {
        crate::discover_models(&ResolvedProviderConfig {
            kind: self.kind(),
            model: self.model.clone(),
            base_url: Some(self.base_url.clone()),
            api_key: self.api_key.clone(),
        })
        .await
    }

    async fn list_model_catalog(&self) -> Result<Vec<crate::DiscoveredModel>, ProviderError> {
        crate::discover_model_catalog(&ResolvedProviderConfig {
            kind: self.kind(),
            model: self.model.clone(),
            base_url: Some(self.base_url.clone()),
            api_key: self.api_key.clone(),
        })
        .await
    }

    async fn stream_chat(
        &self,
        req: ProviderChatRequest,
        tx: mpsc::Sender<StreamChunk>,
        cancel: CancellationToken,
    ) -> Result<(), ProviderError> {
        let url = format!("{}/chat/completions", self.base_url);
        let payload = self.build_payload(&req);

        let mut response_opt = None;
        for attempt in 0..=self.max_retries {
            if cancel.is_cancelled() {
                return Err(ProviderError::Cancelled);
            }

            let mut builder = self.client.post(&url).json(&payload);
            if let Some(key) = &self.api_key {
                builder = builder.bearer_auth(key);
            }

            let sent = tokio::select! {
                _ = cancel.cancelled() => return Err(ProviderError::Cancelled),
                res = builder.send() => res,
            };

            let resp = match sent {
                Ok(r) => r,
                Err(e) => {
                    let cls = classify_network_error(&e, &url);
                    if cls.retryable && attempt < self.max_retries {
                        let delay = compute_retry_delay(attempt, None, 30_000);
                        tokio::select! {
                            _ = cancel.cancelled() => return Err(ProviderError::Cancelled),
                            _ = tokio::time::sleep(delay) => {}
                        }
                        continue;
                    }
                    return Err(ProviderError::from_classified(cls));
                }
            };

            let status = resp.status();
            if status.is_success() {
                response_opt = Some(resp);
                break;
            }

            let code = status.as_u16();
            let headers = resp.headers().clone();
            let text = resp.text().await.unwrap_or_default();
            let cls = classify_http_failure(code, &text, &url, Some(&headers));
            if cls.retryable && attempt < self.max_retries {
                let delay = compute_retry_delay(attempt, cls.retry_after, 30_000);
                tokio::select! {
                    _ = cancel.cancelled() => return Err(ProviderError::Cancelled),
                    _ = tokio::time::sleep(delay) => {}
                }
                continue;
            }
            return Err(ProviderError::from_classified(cls));
        }

        let mut response = response_opt.expect("success response");
        let mut line_buf = SseLineBuffer::new();
        let mut tool_acc: BTreeMap<usize, PartialToolCall> = BTreeMap::new();
        let mut think_filter = ThinkTagFilter::new();
        let mut saw_done = false;
        let mut finish_reason = String::from("stop");

        let process_line = async |line: &str,
                                  tool_acc: &mut BTreeMap<usize, PartialToolCall>,
                                  think_filter: &mut ThinkTagFilter,
                                  saw_done: &mut bool,
                                  finish_reason: &mut String|
               -> Result<(), ProviderError> {
            let Some(data) = line.strip_prefix("data:") else {
                return Ok(());
            };
            let trimmed = data.trim();
            if trimmed == "[DONE]" {
                *saw_done = true;
                return Ok(());
            }
            if trimmed.is_empty() {
                return Ok(());
            }
            let val: Value = serde_json::from_str(trimmed)
                .map_err(|e| ProviderError::Protocol(format!("{e}: {trimmed}")))?;

            if let Some(err_obj) = val.get("error").filter(|v| !v.is_null()) {
                let code = err_obj
                    .get("code")
                    .and_then(|v| v.as_u64())
                    .and_then(|c| u16::try_from(c).ok())
                    .unwrap_or(502);
                let body = val.to_string();
                return Err(ProviderError::from_classified(classify_http_failure(
                    code, &body, &url, None,
                )));
            }

            if let Some(usage) = val
                .get("usage")
                .or_else(|| val.get("x_groq").and_then(|g| g.get("usage")))
                .filter(|u| !u.is_null())
            {
                let in_tok = usage
                    .get("prompt_tokens")
                    .or_else(|| usage.get("input_tokens"))
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                let out_tok = usage
                    .get("completion_tokens")
                    .or_else(|| usage.get("output_tokens"))
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                let cached = usage
                    .get("prompt_tokens_details")
                    .or_else(|| usage.get("input_tokens_details"))
                    .and_then(|d| d.get("cached_tokens"))
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                if in_tok > 0 || out_tok > 0 {
                    let u = TokenUsage {
                        input_tokens: in_tok,
                        output_tokens: out_tok,
                        cache_read_input_tokens: cached,
                        cache_creation_input_tokens: 0,
                    };
                    let _ = tx.send(StreamChunk::Usage(u)).await;
                }
            }

            if let Some(choices) = val.get("choices").and_then(|c| c.as_array())
                && let Some(choice) = choices.first()
            {
                if let Some(fr) = choice.get("finish_reason").and_then(|f| f.as_str()) {
                    *finish_reason = fr.to_string();
                }
                if let Some(delta) = choice.get("delta") {
                    for key in ["reasoning_content", "reasoning", "reasoning_text"] {
                        if let Some(r) = delta
                            .get(key)
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.is_empty())
                        {
                            let _ = tx.send(StreamChunk::ThinkingDelta(r.to_string())).await;
                        }
                    }
                    if let Some(details) = delta.get("reasoning_details").and_then(|v| v.as_array())
                    {
                        for d in details {
                            if let Some(txt) = d
                                .get("text")
                                .or_else(|| d.get("summary"))
                                .and_then(|v| v.as_str())
                                .filter(|s| !s.is_empty())
                            {
                                let _ = tx.send(StreamChunk::ThinkingDelta(txt.to_string())).await;
                            }
                        }
                    }
                    if let Some(c) = delta
                        .get("content")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                    {
                        let separated = think_filter.feed(c);
                        if !separated.thinking.is_empty() {
                            let _ = tx
                                .send(StreamChunk::ThinkingDelta(separated.thinking))
                                .await;
                        }
                        if !separated.visible.is_empty() {
                            let _ = tx.send(StreamChunk::TextDelta(separated.visible)).await;
                        }
                    }
                    if let Some(tcs) = delta.get("tool_calls").and_then(|v| v.as_array()) {
                        for tc in tcs {
                            let idx =
                                tc.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                            let entry = tool_acc.entry(idx).or_default();
                            let id_delta = tc.get("id").and_then(|v| v.as_str()).map(str::to_owned);
                            if let Some(ref id) = id_delta {
                                entry.id = id.clone();
                            }
                            let mut name_delta = None;
                            let mut arg_delta = None;
                            if let Some(func) = tc.get("function") {
                                if let Some(n) = func.get("name").and_then(|v| v.as_str()) {
                                    entry.name.push_str(n);
                                    if !n.is_empty() {
                                        name_delta = Some(n.to_string());
                                    }
                                }
                                if let Some(args) = func.get("arguments").and_then(|v| v.as_str()) {
                                    entry.arguments_buf.push_str(args);
                                    if !args.is_empty() {
                                        arg_delta = Some(args.to_string());
                                    }
                                }
                            }
                            if let Some(delta_str) = arg_delta {
                                let _ = tx
                                    .send(StreamChunk::ToolInputDelta {
                                        index: idx,
                                        id: id_delta.or_else(|| {
                                            if entry.id.is_empty() {
                                                None
                                            } else {
                                                Some(entry.id.clone())
                                            }
                                        }),
                                        name: name_delta.or_else(|| {
                                            if entry.name.is_empty() {
                                                None
                                            } else {
                                                Some(entry.name.clone())
                                            }
                                        }),
                                        delta: delta_str,
                                    })
                                    .await;
                            }
                        }
                    }
                }
            }
            Ok(())
        };

        loop {
            let next_bytes = next_chunk_with_timeout(&mut response, &cancel).await?;
            match next_bytes {
                None => {
                    if let Some(tail_line) = line_buf.flush_tail() {
                        process_line(
                            &tail_line,
                            &mut tool_acc,
                            &mut think_filter,
                            &mut saw_done,
                            &mut finish_reason,
                        )
                        .await?;
                    }
                    break;
                }
                Some(bytes) => {
                    for line in line_buf.push_bytes(&bytes) {
                        process_line(
                            &line,
                            &mut tool_acc,
                            &mut think_filter,
                            &mut saw_done,
                            &mut finish_reason,
                        )
                        .await?;
                        if saw_done {
                            break;
                        }
                    }
                    if saw_done {
                        break;
                    }
                }
            }
        }

        let tail = think_filter.flush();
        if !tail.thinking.is_empty() {
            let _ = tx.send(StreamChunk::ThinkingDelta(tail.thinking)).await;
        }
        if !tail.visible.is_empty() {
            let _ = tx.send(StreamChunk::TextDelta(tail.visible)).await;
        }

        for (_, tc) in tool_acc {
            let parsed_args = normalize_tool_arguments(&tc.name, &tc.arguments_buf);
            let _ = tx
                .send(StreamChunk::ToolCall(ToolCallItem {
                    id: if tc.id.is_empty() {
                        format!("call_{}", tc.name)
                    } else {
                        tc.id
                    },
                    name: tc.name,
                    arguments: parsed_args,
                }))
                .await;
        }

        let _ = tx.send(StreamChunk::Done { finish_reason }).await;
        Ok(())
    }
}

#[cfg(test)]
mod reasoning_contract {
    use super::*;
    use crate::Reasoning;

    #[test]
    fn chat_effort_is_model_and_transport_specific() {
        let adapter = OpenAiCompatibleAdapter::new(
            "https://api.openai.com/v1",
            None,
            "gpt-4o",
            ProviderKind::OpenAiCompatible,
        )
        .unwrap();
        let mut req = ProviderChatRequest {
            model: "o4-mini".into(),
            messages: vec![],
            tools: vec![],
            max_tokens: Some(4096),
            reasoning: Reasoning::Effort("high"),
            reasoning_override: None,
        };
        let body = adapter.build_payload(&req);
        assert_eq!(body["reasoning_effort"], "high");
        assert_eq!(body["max_completion_tokens"], 4096);
        assert!(body.get("max_tokens").is_none());
        req.reasoning = Reasoning::Default;
        assert!(
            adapter
                .build_payload(&req)
                .get("reasoning_effort")
                .is_none()
        );
        req.model = "gpt-4o".into();
        req.reasoning = Reasoning::Effort("high");
        let body = adapter.build_payload(&req);
        assert_eq!(body["max_tokens"], 4096);
        assert!(body.get("reasoning_effort").is_none());
    }
}
