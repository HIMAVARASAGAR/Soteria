//! OpenAI / OpenAI-compatible SSE streaming adapter (`reqwest` + normalized chunks).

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
}

impl OpenAiCompatibleAdapter {
    pub fn new(
        base_url: impl Into<String>,
        api_key: Option<String>,
        model: impl Into<String>,
        kind: ProviderKind,
    ) -> Result<Self, ProviderError> {
        let client = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(15))
            .build()
            .map_err(|e| ProviderError::Transport(e.to_string()))?;
        Ok(Self {
            client,
            base_url: base_url.into().trim_end_matches('/').to_string(),
            api_key,
            model: model.into(),
            kind,
        })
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
        if let Some(max_toks) = req.max_tokens {
            payload["max_tokens"] = json!(max_toks);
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

fn extract_error_message(body: &str, status: u16) -> String {
    if let Ok(v) = serde_json::from_str::<Value>(body)
        && let Some(msg) = v
            .get("error")
            .and_then(|e| e.get("message"))
            .and_then(|m| m.as_str())
    {
        return msg.to_string();
    }
    if body.trim().is_empty() {
        format!("HTTP {status}")
    } else {
        body.chars().take(240).collect()
    }
}

#[async_trait]
impl ProviderAdapter for OpenAiCompatibleAdapter {
    fn kind(&self) -> ProviderKind {
        self.kind
    }

    fn model(&self) -> &str {
        &self.model
    }

    async fn stream_chat(
        &self,
        req: ProviderChatRequest,
        tx: mpsc::Sender<StreamChunk>,
        cancel: CancellationToken,
    ) -> Result<(), ProviderError> {
        let url = format!("{}/chat/completions", self.base_url);
        let payload = self.build_payload(&req);

        let mut builder = self.client.post(&url).json(&payload);
        if let Some(key) = &self.api_key {
            builder = builder.bearer_auth(key);
        }

        let mut response = tokio::select! {
            _ = cancel.cancelled() => return Err(ProviderError::Cancelled),
            res = builder.send() => res.map_err(|e| ProviderError::Transport(e.to_string()))?,
        };

        let status = response.status();
        if !status.is_success() {
            let code = status.as_u16();
            let text = response.text().await.unwrap_or_default();
            let message = extract_error_message(&text, code);
            return Err(match code {
                429 => ProviderError::RateLimit {
                    status: code,
                    message,
                },
                401 | 403 => ProviderError::Authentication {
                    status: code,
                    message,
                },
                _ => ProviderError::Http {
                    status: code,
                    message,
                },
            });
        }

        let mut line_buf = String::new();
        let mut tool_acc: BTreeMap<usize, PartialToolCall> = BTreeMap::new();
        let mut saw_done = false;
        let mut finish_reason = String::from("stop");

        loop {
            let next_bytes = tokio::select! {
                _ = cancel.cancelled() => return Err(ProviderError::Cancelled),
                chunk = response.chunk() => chunk,
            };

            match next_bytes {
                Ok(None) => break,
                Err(e) => return Err(ProviderError::Transport(e.to_string())),
                Ok(Some(bytes)) => {
                    let s = String::from_utf8_lossy(&bytes);
                    line_buf.push_str(&s);
                    while let Some(pos) = line_buf.find('\n') {
                        let line = line_buf[..pos].trim_end_matches('\r').to_string();
                        line_buf.drain(..=pos);
                        if let Some(data) = line.strip_prefix("data:") {
                            let trimmed = data.trim();
                            if trimmed == "[DONE]" {
                                saw_done = true;
                                break;
                            }
                            if trimmed.is_empty() {
                                continue;
                            }
                            let val: Value = serde_json::from_str(trimmed)
                                .map_err(|e| ProviderError::Protocol(format!("{e}: {trimmed}")))?;

                            if let Some(usage) = val.get("usage").filter(|u| !u.is_null()) {
                                let u = TokenUsage {
                                    input_tokens: usage
                                        .get("prompt_tokens")
                                        .and_then(|v| v.as_u64())
                                        .unwrap_or(0),
                                    output_tokens: usage
                                        .get("completion_tokens")
                                        .and_then(|v| v.as_u64())
                                        .unwrap_or(0),
                                    cache_read_input_tokens: usage
                                        .get("prompt_tokens_details")
                                        .and_then(|d| d.get("cached_tokens"))
                                        .and_then(|v| v.as_u64())
                                        .unwrap_or(0),
                                    cache_creation_input_tokens: 0,
                                };
                                let _ = tx.send(StreamChunk::Usage(u)).await;
                            }

                            if let Some(choices) = val.get("choices").and_then(|c| c.as_array())
                                && let Some(choice) = choices.first()
                            {
                                if let Some(fr) =
                                    choice.get("finish_reason").and_then(|f| f.as_str())
                                {
                                    finish_reason = fr.to_string();
                                }
                                if let Some(delta) = choice.get("delta") {
                                    if let Some(r) = delta
                                        .get("reasoning_content")
                                        .and_then(|v| v.as_str())
                                        .filter(|s| !s.is_empty())
                                    {
                                        let _ = tx
                                            .send(StreamChunk::ThinkingDelta(r.to_string()))
                                            .await;
                                    }
                                    if let Some(c) = delta
                                        .get("content")
                                        .and_then(|v| v.as_str())
                                        .filter(|s| !s.is_empty())
                                    {
                                        let _ =
                                            tx.send(StreamChunk::TextDelta(c.to_string())).await;
                                    }
                                    if let Some(tcs) =
                                        delta.get("tool_calls").and_then(|v| v.as_array())
                                    {
                                        for tc in tcs {
                                            let idx = tc
                                                .get("index")
                                                .and_then(|v| v.as_u64())
                                                .unwrap_or(0)
                                                as usize;
                                            let entry = tool_acc.entry(idx).or_default();
                                            if let Some(id) = tc.get("id").and_then(|v| v.as_str())
                                            {
                                                entry.id = id.to_string();
                                            }
                                            if let Some(func) = tc.get("function") {
                                                if let Some(n) =
                                                    func.get("name").and_then(|v| v.as_str())
                                                {
                                                    entry.name.push_str(n);
                                                }
                                                if let Some(args) =
                                                    func.get("arguments").and_then(|v| v.as_str())
                                                {
                                                    entry.arguments_buf.push_str(args);
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if saw_done {
                        break;
                    }
                }
            }
        }

        for (_, tc) in tool_acc {
            let parsed_args = if tc.arguments_buf.trim().is_empty() {
                json!({})
            } else {
                serde_json::from_str(&tc.arguments_buf)
                    .unwrap_or_else(|_| json!({ "_raw": tc.arguments_buf }))
            };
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
