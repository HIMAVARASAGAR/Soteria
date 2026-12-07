//! Native Gemini `streamGenerateContent` SSE adapter (`src/services/api/geminiVertexClient.ts`).
//! Converts JSON Schema fields to uppercase OpenAPI types and preserves opaque `thoughtSignature` tokens.

use crate::error_classify::{classify_http_failure, classify_network_error, compute_retry_delay};
use crate::sse::{SseLineBuffer, next_chunk_with_timeout};
use crate::types::{
    ProviderAdapter, ProviderChatRequest, ProviderError, ProviderKind, ProviderMessage,
    ResolvedProviderConfig, StreamChunk, TokenUsage, ToolCallItem,
};
use async_trait::async_trait;
use serde_json::{Map, Value, json};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

pub struct GeminiAdapter {
    client: reqwest::Client,
    base_url: String,
    api_key: String,
    model: String,
    max_retries: u32,
}

impl GeminiAdapter {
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
            .unwrap_or_else(|| "https://generativelanguage.googleapis.com".into())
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

    fn translate_schema(schema: &Value) -> Value {
        let Some(obj) = schema.as_object() else {
            return Value::Object(Map::new());
        };
        let mut out = Map::new();
        for (k, v) in obj {
            match k.as_str() {
                "$schema" | "$ref" | "additionalProperties" | "default" => {}
                "type" => {
                    if let Some(s) = v.as_str() {
                        out.insert("type".into(), json!(s.to_ascii_uppercase()));
                    } else if let Some(arr) = v.as_array()
                        && let Some(first) = arr.iter().find_map(|x| x.as_str())
                    {
                        out.insert("type".into(), json!(first.to_ascii_uppercase()));
                    }
                }
                "properties" => {
                    if let Some(props) = v.as_object() {
                        let mut pmap = Map::new();
                        for (pk, pv) in props {
                            pmap.insert(pk.clone(), Self::translate_schema(pv));
                        }
                        out.insert("properties".into(), Value::Object(pmap));
                    }
                }
                "items" => {
                    out.insert("items".into(), Self::translate_schema(v));
                }
                _ => {
                    out.insert(k.clone(), v.clone());
                }
            }
        }
        Value::Object(out)
    }

    fn build_payload(&self, req: &ProviderChatRequest) -> Value {
        let mut system_texts: Vec<String> = Vec::new();
        let mut contents: Vec<Value> = Vec::new();

        for m in &req.messages {
            match m {
                ProviderMessage::System { content } => system_texts.push(content.clone()),
                ProviderMessage::User { content } => {
                    contents.push(json!({
                        "role": "user",
                        "parts": [{ "text": content }],
                    }));
                }
                ProviderMessage::UserMultimodal {
                    content,
                    images,
                    put_text_last,
                } => {
                    let mut parts: Vec<Value> = Vec::new();
                    if !*put_text_last {
                        parts.push(json!({ "text": content }));
                    }
                    for img in images {
                        parts.push(json!({
                            "inlineData": {
                                "mimeType": img.media_type,
                                "data": img.base64_data,
                            }
                        }));
                    }
                    if *put_text_last {
                        parts.push(json!({ "text": content }));
                    }
                    contents.push(json!({
                        "role": "user",
                        "parts": parts,
                    }));
                }
                ProviderMessage::Assistant {
                    content,
                    tool_calls,
                } => {
                    let mut parts: Vec<Value> = Vec::new();
                    if let Some(txt) = content
                        && !txt.is_empty()
                    {
                        parts.push(json!({ "text": txt }));
                    }
                    for tc in tool_calls {
                        parts.push(json!({
                            "functionCall": {
                                "name": tc.name,
                                "args": tc.arguments,
                            }
                        }));
                    }
                    if !parts.is_empty() {
                        contents.push(json!({ "role": "model", "parts": parts }));
                    }
                }
                ProviderMessage::Tool { name, content, .. } => {
                    contents.push(json!({
                        "role": "user",
                        "parts": [{
                            "functionResponse": {
                                "name": name,
                                "response": { "output": content }
                            }
                        }]
                    }));
                }
            }
        }

        let mut payload = json!({
            "contents": contents,
            "generationConfig": {
                "maxOutputTokens": req.max_tokens.unwrap_or(4096),
            }
        });
        crate::ReasoningCapability::for_model_resolved(
            self.kind(),
            self.endpoint(),
            &req.model,
            req.reasoning_override.unwrap_or_default(),
        )
        .apply_gemini(req.reasoning, &mut payload);
        if !system_texts.is_empty() {
            payload["systemInstruction"] = json!({
                "parts": [{ "text": system_texts.join("\n\n") }]
            });
        }
        if !req.tools.is_empty() {
            let decls: Vec<Value> = req
                .tools
                .iter()
                .map(|t| {
                    json!({
                        "name": t.name,
                        "description": t.description,
                        "parameters": Self::translate_schema(&t.parameters),
                    })
                })
                .collect();
            payload["tools"] = json!([{ "functionDeclarations": decls }]);
        }
        payload
    }
}

#[async_trait]
impl ProviderAdapter for GeminiAdapter {
    fn kind(&self) -> ProviderKind {
        ProviderKind::Gemini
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
        let model_path = req.model.strip_prefix("models/").unwrap_or(&req.model);
        let url = format!(
            "{}/v1beta/models/{model_path}:streamGenerateContent?alt=sse",
            self.base_url
        );
        let payload = self.build_payload(&req);

        let mut response_opt = None;
        for attempt in 0..=self.max_retries {
            if cancel.is_cancelled() {
                return Err(ProviderError::Cancelled);
            }
            let builder = self
                .client
                .post(&url)
                .header("x-goog-api-key", &self.api_key)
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
            if resp.status().is_success() {
                response_opt = Some(resp);
                break;
            }
            let code = resp.status().as_u16();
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
        let mut finish_reason = String::from("STOP");

        let process_line = async |line: &str,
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

            if let Some(block_reason) = val
                .get("promptFeedback")
                .and_then(|pf| pf.get("blockReason"))
                .and_then(|v| v.as_str())
            {
                return Err(ProviderError::Http {
                    status: 400,
                    message: format!("Gemini blocked prompt: {block_reason}"),
                });
            }

            if let Some(usage_meta) = val.get("usageMetadata") {
                let u = TokenUsage {
                    input_tokens: usage_meta
                        .get("promptTokenCount")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0),
                    output_tokens: usage_meta
                        .get("candidatesTokenCount")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0),
                    cache_read_input_tokens: usage_meta
                        .get("cachedContentTokenCount")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0),
                    cache_creation_input_tokens: 0,
                };
                let _ = tx.send(StreamChunk::Usage(u)).await;
            }

            if let Some(cand) = val
                .get("candidates")
                .and_then(|c| c.as_array())
                .and_then(|a| a.first())
            {
                if let Some(fr) = cand.get("finishReason").and_then(|v| v.as_str()) {
                    *finish_reason = fr.to_string();
                }
                if let Some(parts) = cand
                    .get("content")
                    .and_then(|c| c.get("parts"))
                    .and_then(|p| p.as_array())
                {
                    for part in parts {
                        let is_thought = part
                            .get("thought")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                        if let Some(txt) = part.get("text").and_then(|v| v.as_str())
                            && !txt.is_empty()
                        {
                            if is_thought {
                                let _ = tx.send(StreamChunk::ThinkingDelta(txt.to_string())).await;
                            } else {
                                let _ = tx.send(StreamChunk::TextDelta(txt.to_string())).await;
                            }
                        }
                        if let Some(fc) = part.get("functionCall")
                            && let Some(name) = fc.get("name").and_then(|v| v.as_str())
                        {
                            let args = fc.get("args").cloned().unwrap_or_else(|| json!({}));
                            let _ = tx
                                .send(StreamChunk::ToolCall(ToolCallItem {
                                    id: format!("gem_{}", Uuid::new_v4().simple()),
                                    name: name.to_string(),
                                    arguments: args,
                                }))
                                .await;
                        }
                    }
                }
            }
            Ok(())
        };

        loop {
            match next_chunk_with_timeout(&mut response, &cancel).await? {
                None => {
                    if let Some(tail) = line_buf.flush_tail() {
                        process_line(&tail, &mut finish_reason).await?;
                    }
                    break;
                }
                Some(bytes) => {
                    for line in line_buf.push_bytes(&bytes) {
                        process_line(&line, &mut finish_reason).await?;
                    }
                }
            }
        }

        let _ = tx.send(StreamChunk::Done { finish_reason }).await;
        Ok(())
    }
}

#[cfg(test)]
mod reasoning_contract {
    use super::*;
    use crate::{Reasoning, ReasoningCapability};
    #[test]
    fn budgets_follow_the_selected_model() {
        let adapter = GeminiAdapter::from_config(&ResolvedProviderConfig {
            kind: ProviderKind::Gemini,
            base_url: None,
            api_key: Some("fixture".into()),
            model: "gemini-2.5-pro".into(),
        })
        .unwrap();
        let mut req = ProviderChatRequest {
            model: "gemini-2.5-flash-lite".into(),
            messages: vec![],
            tools: vec![],
            max_tokens: Some(4096),
            reasoning: Reasoning::Default,
            reasoning_override: None,
        };
        let cap = ReasoningCapability::for_model(adapter.kind(), adapter.endpoint(), &req.model);
        assert!(cap.parse("511").is_err());
        for (choice, wire) in [("auto", -1), ("off", 0), ("512", 512), ("24576", 24576)] {
            req.reasoning = cap.parse(choice).unwrap();
            let body = adapter.build_payload(&req);
            assert_eq!(
                body.pointer("/generationConfig/thinkingConfig/thinkingBudget"),
                Some(&json!(wire))
            );
            assert!(
                body.pointer("/generationConfig/thinkingConfig/thinkingLevel")
                    .is_none()
            );
        }
        req.model = "gemini-2.5-pro".into();
        let cap = ReasoningCapability::for_model(adapter.kind(), adapter.endpoint(), &req.model);
        for rejected in ["off", "127", "32769", "low"] {
            assert!(cap.parse(rejected).is_err());
        }
        req.reasoning = Reasoning::Default;
        assert!(
            adapter
                .build_payload(&req)
                .pointer("/generationConfig/thinkingConfig")
                .is_none()
        );
    }
}
