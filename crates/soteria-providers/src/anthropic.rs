//! Native Anthropic `/v1/messages` SSE streaming adapter (`src/services/api/claude.ts`).

use crate::error_classify::{classify_http_failure, classify_network_error, compute_retry_delay};
use crate::sanitize::normalize_tool_arguments;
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

#[derive(Default)]
struct AnthropicToolAcc {
    id: String,
    name: String,
    input_json: String,
}

pub struct AnthropicAdapter {
    client: reqwest::Client,
    base_url: String,
    api_key: String,
    model: String,
    max_retries: u32,
}

impl AnthropicAdapter {
    pub fn from_config(cfg: &ResolvedProviderConfig) -> Result<Self, ProviderError> {
        let api_key = cfg
            .api_key
            .clone()
            .filter(|k| !k.trim().is_empty())
            .ok_or(ProviderError::Unconfigured)?;
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(std::time::Duration::from_secs(15))
            .build()
            .map_err(|e| ProviderError::Transport(e.to_string()))?;
        let base_url = cfg
            .base_url
            .clone()
            .unwrap_or_else(|| "https://api.anthropic.com".into())
            .trim_end_matches('/')
            .to_string();
        Ok(Self {
            client,
            base_url,
            api_key,
            model: cfg.model.clone(),
            max_retries: 2,
        })
    }

    fn build_payload(&self, req: &ProviderChatRequest) -> Value {
        let mut system_parts: Vec<String> = Vec::new();
        let mut messages: Vec<Value> = Vec::new();

        for m in &req.messages {
            match m {
                ProviderMessage::System { content } => system_parts.push(content.clone()),
                ProviderMessage::User { content } => {
                    messages.push(json!({ "role": "user", "content": content }));
                }
                ProviderMessage::UserMultimodal {
                    content,
                    images,
                    put_text_last,
                } => {
                    let mut blocks: Vec<Value> = Vec::new();
                    if !*put_text_last {
                        blocks.push(json!({ "type": "text", "text": content }));
                    }
                    for img in images {
                        blocks.push(json!({
                            "type": "image",
                            "source": {
                                "type": "base64",
                                "media_type": img.media_type,
                                "data": img.base64_data,
                            }
                        }));
                    }
                    if *put_text_last {
                        blocks.push(json!({ "type": "text", "text": content }));
                    }
                    messages.push(json!({ "role": "user", "content": blocks }));
                }
                ProviderMessage::Assistant {
                    content,
                    tool_calls,
                } => {
                    let mut blocks: Vec<Value> = Vec::new();
                    if let Some(c) = content
                        && !c.is_empty()
                    {
                        blocks.push(json!({ "type": "text", "text": c }));
                    }
                    for tc in tool_calls {
                        blocks.push(json!({
                            "type": "tool_use",
                            "id": tc.id,
                            "name": tc.name,
                            "input": tc.arguments,
                        }));
                    }
                    messages.push(json!({ "role": "assistant", "content": blocks }));
                }
                ProviderMessage::Tool {
                    tool_call_id,
                    content,
                    is_error,
                    ..
                } => {
                    let block = json!({
                        "type": "tool_result",
                        "tool_use_id": tool_call_id,
                        "content": content,
                        "is_error": is_error,
                    });
                    // Merge adjacent tool_result blocks into one user message per Anthropic Messages spec.
                    if let Some(last) = messages.last_mut()
                        && last.get("role").and_then(|v| v.as_str()) == Some("user")
                        && last.get("content").and_then(|v| v.as_array()).is_some()
                        && let Some(arr) = last.get_mut("content").and_then(|v| v.as_array_mut())
                    {
                        arr.push(block);
                        continue;
                    }
                    messages.push(json!({ "role": "user", "content": [block] }));
                }
            }
        }

        let mut payload = json!({
            "model": req.model,
            "max_tokens": req.max_tokens.unwrap_or(4096),
            "stream": true,
            "messages": messages,
        });
        if !system_parts.is_empty() {
            payload["system"] = json!(system_parts.join("\n\n"));
        }
        if !req.tools.is_empty() {
            let tools: Vec<Value> = req
                .tools
                .iter()
                .map(|t| {
                    json!({
                        "name": t.name,
                        "description": t.description,
                        "input_schema": t.parameters,
                    })
                })
                .collect();
            payload["tools"] = json!(tools);
        }
        crate::ReasoningCapability::for_model_with_override(
            self.kind(),
            self.endpoint(),
            &req.model,
            req.reasoning_override.unwrap_or_default(),
        )
        .apply_anthropic(req.reasoning, &mut payload);
        payload
    }
}

#[async_trait]
impl ProviderAdapter for AnthropicAdapter {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Anthropic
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
            api_key: Some(self.api_key.clone()),
        })
        .await
    }

    async fn list_model_catalog(&self) -> Result<Vec<crate::DiscoveredModel>, ProviderError> {
        crate::discover_model_catalog(&ResolvedProviderConfig {
            kind: self.kind(),
            model: self.model.clone(),
            base_url: Some(self.base_url.clone()),
            api_key: Some(self.api_key.clone()),
        })
        .await
    }

    async fn stream_chat(
        &self,
        req: ProviderChatRequest,
        tx: mpsc::Sender<StreamChunk>,
        cancel: CancellationToken,
    ) -> Result<(), ProviderError> {
        let url = format!("{}/v1/messages", self.base_url);
        let payload = self.build_payload(&req);

        let mut response_opt = None;
        for attempt in 0..=self.max_retries {
            if cancel.is_cancelled() {
                return Err(ProviderError::Cancelled);
            }
            let builder = self
                .client
                .post(&url)
                .header("x-api-key", &self.api_key)
                .header("anthropic-version", "2023-06-01")
                .header("content-type", "application/json")
                .json(&payload);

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
        let mut tool_acc: BTreeMap<usize, AnthropicToolAcc> = BTreeMap::new();
        let mut usage = TokenUsage::default();
        let mut finish_reason = String::from("end_turn");

        let process_line = async |line: &str,
                                  tool_acc: &mut BTreeMap<usize, AnthropicToolAcc>,
                                  usage: &mut TokenUsage,
                                  finish_reason: &mut String|
               -> Result<(), ProviderError> {
            let Some(data) = line.strip_prefix("data:") else {
                return Ok(());
            };
            let trimmed = data.trim();
            if trimmed.is_empty() || trimmed == "[DONE]" {
                return Ok(());
            }
            let val: Value = serde_json::from_str(trimmed)
                .map_err(|e| ProviderError::Protocol(format!("{e}: {trimmed}")))?;

            let ev_type = val.get("type").and_then(|v| v.as_str()).unwrap_or("");
            match ev_type {
                "message_start" => {
                    if let Some(u) = val.get("message").and_then(|m| m.get("usage")) {
                        usage.input_tokens =
                            u.get("input_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
                        usage.cache_read_input_tokens = u
                            .get("cache_read_input_tokens")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(0);
                        usage.cache_creation_input_tokens = u
                            .get("cache_creation_input_tokens")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(0);
                    }
                }
                "content_block_start" => {
                    let idx = val.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                    if let Some(cb) = val.get("content_block")
                        && cb.get("type").and_then(|v| v.as_str()) == Some("tool_use")
                    {
                        let entry = tool_acc.entry(idx).or_default();
                        entry.id = cb
                            .get("id")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        entry.name = cb
                            .get("name")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                    }
                }
                "content_block_delta" => {
                    let idx = val.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                    if let Some(delta) = val.get("delta") {
                        match delta.get("type").and_then(|v| v.as_str()) {
                            Some("text_delta") => {
                                if let Some(txt) = delta.get("text").and_then(|v| v.as_str())
                                    && !txt.is_empty()
                                {
                                    let _ = tx.send(StreamChunk::TextDelta(txt.to_string())).await;
                                }
                            }
                            Some("thinking_delta") => {
                                if let Some(th) = delta.get("thinking").and_then(|v| v.as_str())
                                    && !th.is_empty()
                                {
                                    let _ =
                                        tx.send(StreamChunk::ThinkingDelta(th.to_string())).await;
                                }
                            }
                            Some("input_json_delta") => {
                                if let Some(part) =
                                    delta.get("partial_json").and_then(|v| v.as_str())
                                {
                                    let entry = tool_acc.entry(idx).or_default();
                                    entry.input_json.push_str(part);
                                    if !part.is_empty() {
                                        let _ = tx
                                            .send(StreamChunk::ToolInputDelta {
                                                index: idx,
                                                id: if entry.id.is_empty() {
                                                    None
                                                } else {
                                                    Some(entry.id.clone())
                                                },
                                                name: if entry.name.is_empty() {
                                                    None
                                                } else {
                                                    Some(entry.name.clone())
                                                },
                                                delta: part.to_string(),
                                            })
                                            .await;
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
                "message_delta" => {
                    if let Some(sr) = val
                        .get("delta")
                        .and_then(|d| d.get("stop_reason"))
                        .and_then(|v| v.as_str())
                    {
                        *finish_reason = sr.to_string();
                    }
                    if let Some(out_tok) = val
                        .get("usage")
                        .and_then(|u| u.get("output_tokens"))
                        .and_then(|v| v.as_u64())
                    {
                        usage.output_tokens = out_tok;
                    }
                }
                "error" => {
                    let msg = val
                        .get("error")
                        .and_then(|e| e.get("message"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("Anthropic stream error");
                    return Err(ProviderError::Protocol(msg.to_string()));
                }
                _ => {}
            }
            Ok(())
        };

        loop {
            match next_chunk_with_timeout(&mut response, &cancel).await? {
                None => {
                    if let Some(tail) = line_buf.flush_tail() {
                        process_line(&tail, &mut tool_acc, &mut usage, &mut finish_reason).await?;
                    }
                    break;
                }
                Some(bytes) => {
                    for line in line_buf.push_bytes(&bytes) {
                        process_line(&line, &mut tool_acc, &mut usage, &mut finish_reason).await?;
                    }
                }
            }
        }

        for (idx, tc) in tool_acc {
            if tc.name.is_empty() {
                continue;
            }
            let args = normalize_tool_arguments(&tc.name, &tc.input_json);
            let _ = tx
                .send(StreamChunk::ToolCall(ToolCallItem {
                    id: if tc.id.is_empty() {
                        format!("toolu_{idx}")
                    } else {
                        tc.id
                    },
                    name: tc.name,
                    arguments: args,
                }))
                .await;
        }
        let _ = tx.send(StreamChunk::Usage(usage)).await;
        let _ = tx.send(StreamChunk::Done { finish_reason }).await;
        Ok(())
    }
}
