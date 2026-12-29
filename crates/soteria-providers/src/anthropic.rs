//! Messages API request and event conversion.
use crate::sse::{self, Decoder, PendingCall};
use crate::types::{
    ProviderAdapter, ProviderChatRequest, ProviderError, ProviderKind, ProviderMessage,
    ResolvedProviderConfig, StreamChunk, TokenUsage,
};
use async_trait::async_trait;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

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
        let raw_base = cfg
            .base_url
            .as_deref()
            .unwrap_or("https://api.anthropic.com");
        let base_url =
            crate::discovery::normalize_provider_base_url(ProviderKind::Anthropic, raw_base);
        Ok(Self {
            client,
            base_url,
            api_key,
            model: cfg.model.clone(),
            max_retries: 2,
        })
    }

    fn build_payload(&self, req: &ProviderChatRequest) -> Value {
        let mut turns: Vec<Value> = vec![];
        let mut guidance = vec![];
        for message in &req.messages {
            use ProviderMessage::*;
            match message {
                System { content } => guidance.push(content.as_str()),
                Tool {
                    tool_call_id,
                    content,
                    is_error,
                    ..
                } => {
                    let part = json!({"type":"tool_result","tool_use_id":tool_call_id,"content":content,"is_error":is_error});
                    let blocks = turns
                        .last_mut()
                        .filter(|row| row["role"] == "user")
                        .and_then(|row| row["content"].as_array_mut());
                    match blocks {
                        Some(list) => list.push(part),
                        None => turns.push(json!({"role":"user","content":[part]})),
                    }
                }
                User { content } => turns.push(json!({"role":"user","content":content})),
                Assistant {
                    tool_calls,
                    content,
                } => {
                    let mut items: Vec<_> = content
                        .iter()
                        .filter(|s| !s.is_empty())
                        .map(|s| json!({"type":"text","text":s}))
                        .collect();
                    items.extend(tool_calls.iter().map(
                        |c| json!({"type":"tool_use","id":c.id,"name":c.name,"input":c.arguments}),
                    ));
                    turns.push(json!({"role":"assistant","content":items}));
                }
                UserMultimodal {
                    images,
                    content,
                    put_text_last,
                } => {
                    let mut parts: Vec<_> = images
                        .iter()
                        .map(|i| {
                            if i.media_type.eq_ignore_ascii_case("application/pdf") {
                                json!({"type":"document","source":{"type":"base64","media_type":"application/pdf","data":i.base64_data}})
                            } else {
                                json!({"type":"image","source":{"type":"base64","media_type":i.media_type,"data":i.base64_data}})
                            }
                        })
                        .collect();
                    let position = if *put_text_last { parts.len() } else { 0 };
                    parts.insert(position, json!({"type":"text","text":content}));
                    turns.push(json!({"role":"user","content":parts}));
                }
            }
        }
        let mut body = json!({"model":req.model,"max_tokens":req.max_tokens.unwrap_or(4096),"stream":true,"messages":turns});
        if !guidance.is_empty() {
            body["system"] = Value::String(guidance.join("\n\n"));
        }
        if !req.tools.is_empty() {
            body["tools"]=Value::Array(req.tools.iter().map(|s|json!({"name":s.name,"description":s.description,"input_schema":s.parameters})).collect());
        }
        let capability = crate::ReasoningCapability::for_model_resolved(
            self.kind(),
            self.endpoint(),
            &req.model,
            req.reasoning_override.unwrap_or_default(),
        );
        capability.apply_anthropic(req.reasoning, &mut body);
        body
    }
}

#[derive(Default)]
struct Blocks {
    calls: BTreeMap<usize, PendingCall>,
    usage: TokenUsage,
    stop: Option<String>,
}
impl Decoder for Blocks {
    const STOP_AT_DONE: bool = false;
    fn event(&mut self, v: Value, out: &mut Vec<StreamChunk>) -> Result<(), ProviderError> {
        let index = v["index"].as_u64().unwrap_or_default() as usize;
        let delta = &v["delta"];
        match v["type"].as_str().unwrap_or_default() {
            "error" => {
                return Err(ProviderError::Protocol(
                    v["error"]["message"]
                        .as_str()
                        .unwrap_or("Anthropic stream error")
                        .into(),
                ));
            }
            "message_start" => {
                if let Some(row) = v["message"].get("usage") {
                    let count = |key: &str| row[key].as_u64().unwrap_or_default();
                    self.usage.input_tokens = count("input_tokens");
                    self.usage.cache_creation_input_tokens = count("cache_creation_input_tokens");
                    self.usage.cache_read_input_tokens = count("cache_read_input_tokens");
                }
            }
            "message_delta" => {
                if let Some(end) = delta["stop_reason"].as_str() {
                    self.stop = Some(end.into())
                }
                if let Some(n) = v["usage"]["output_tokens"].as_u64() {
                    self.usage.output_tokens = n
                }
            }
            "content_block_start" if v["content_block"]["type"] == "tool_use" => {
                let fields = &v["content_block"];
                let call = self.calls.entry(index).or_default();
                call.name = fields["name"].as_str().unwrap_or_default().into();
                call.id = fields["id"].as_str().unwrap_or_default().into();
            }
            "content_block_delta" => {
                let field = |k: &str| {
                    delta[k]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                };
                let next = match delta["type"].as_str() {
                    Some("text_delta") => field("text").map(StreamChunk::TextDelta),
                    Some("thinking_delta") => field("thinking").map(StreamChunk::ThinkingDelta),
                    Some("input_json_delta") => field("partial_json").map(|delta| {
                        let call = self.calls.entry(index).or_default();
                        call.arguments.push_str(&delta);
                        StreamChunk::ToolInputDelta {
                            index,
                            id: (!call.id.is_empty()).then(|| call.id.clone()),
                            name: (!call.name.is_empty()).then(|| call.name.clone()),
                            delta,
                        }
                    }),
                    _ => None,
                };
                out.extend(next);
            }
            _ => {}
        }
        Ok(())
    }
    fn finish(self) -> Result<Vec<StreamChunk>, ProviderError> {
        let mut result: Vec<_> = self
            .calls
            .into_iter()
            .filter(|(_, c)| !c.name.is_empty())
            .map(|(idx, c)| c.complete(format!("toolu_{idx}")))
            .collect();
        result.push(StreamChunk::Usage(self.usage));
        result.push(StreamChunk::Done {
            finish_reason: self.stop.unwrap_or_else(|| "end_turn".into()),
        });
        Ok(result)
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

        let response = sse::connect(&url, self.max_retries, &cancel, || {
            self.client
                .post(&url)
                .header("x-api-key", &self.api_key)
                .header("anthropic-version", "2023-06-01")
                .header("content-type", "application/json")
                .json(&payload)
        })
        .await?;
        sse::receive(response, &cancel, tx, Blocks::default()).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sparse_calls_and_usage() {
        let mut blocks = Blocks::default();
        let mut out = vec![];
        for packet in [
            json!({"type":"message_start","message":{"usage":{"input_tokens":11}}}),
            json!({"type":"content_block_start","index":7,"content_block":{"type":"tool_use","name":"demo"}}),
            json!({"type":"content_block_delta","index":7,"delta":{"type":"input_json_delta","partial_json":"{}"}}),
            json!({"type":"message_delta","usage":{"output_tokens":5},"delta":{"stop_reason":"tool_use"}}),
        ] {
            blocks.event(packet, &mut out).unwrap();
        }
        assert_eq!(out.len(), 1);
        let result = blocks.finish().unwrap();
        assert!(
            matches!(&result[..],[StreamChunk::ToolCall(c),StreamChunk::Usage(u),StreamChunk::Done{finish_reason}] if c.id=="toolu_7" && u.input_tokens==11 && u.output_tokens==5 && finish_reason=="tool_use")
        );
    }
}
