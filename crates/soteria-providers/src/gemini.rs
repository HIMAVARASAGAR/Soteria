//! Convert provider messages and Gemini events at the HTTP boundary.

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

    fn build_payload(&self, req: &ProviderChatRequest) -> Value {
        let mut body = json!({
            "contents":req.messages.iter().filter_map(turn).collect::<Vec<_>>(),
            "generationConfig":{"maxOutputTokens":req.max_tokens.unwrap_or(4096)}
        });
        let policy = crate::ReasoningCapability::for_model_resolved(
            self.kind(),
            self.endpoint(),
            &req.model,
            req.reasoning_override.unwrap_or_default(),
        );
        policy.apply_gemini(req.reasoning, &mut body);
        let instructions: Vec<_> = req
            .messages
            .iter()
            .filter_map(|m| match m {
                ProviderMessage::System { content } => Some(content.as_str()),
                _ => None,
            })
            .collect();
        if !instructions.is_empty() {
            body["systemInstruction"] = json!({"parts":[{"text":instructions.join("\n\n")}]});
        }
        if !req.tools.is_empty() {
            let declarations = req
                .tools
                .iter()
                .map(|spec| {
                    json!({
                        "name":spec.name, "description":spec.description,
                        "parameters":schema(&spec.parameters)
                    })
                })
                .collect::<Vec<_>>();
            body["tools"] = json!([{"functionDeclarations":declarations}]);
        }
        body
    }

    async fn open_stream(
        &self,
        url: &str,
        body: &Value,
        cancel: &CancellationToken,
    ) -> Result<reqwest::Response, ProviderError> {
        let mut retries = 0;
        loop {
            if cancel.is_cancelled() {
                return Err(ProviderError::Cancelled);
            }
            let send = self
                .client
                .post(url)
                .header("x-goog-api-key", &self.api_key)
                .json(body)
                .send();
            let result = tokio::select! {
                result=send=>result,
                _=cancel.cancelled()=>return Err(ProviderError::Cancelled),
            };
            let failure = match result {
                Ok(response) if response.status().is_success() => return Ok(response),
                Ok(response) => {
                    let status = response.status().as_u16();
                    let headers = response.headers().clone();
                    let explanation = response.text().await.unwrap_or_default();
                    classify_http_failure(status, &explanation, url, Some(&headers))
                }
                Err(error) => classify_network_error(&error, url),
            };
            if !failure.retryable || retries >= self.max_retries {
                return Err(ProviderError::from_classified(failure));
            }
            let pause = compute_retry_delay(retries, failure.retry_after, 30_000);
            retries += 1;
            tokio::select! {
                _=cancel.cancelled()=>return Err(ProviderError::Cancelled),
                _=tokio::time::sleep(pause)=>{},
            }
        }
    }
}

// Restrict recursion to schema nodes, leaving arbitrary annotations alone.
fn schema(node: &Value) -> Value {
    let fields = node
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(key, value)| {
            let mapped = match key.as_str() {
                "items" => schema(value),
                "properties" => Value::Object(
                    value
                        .as_object()?
                        .iter()
                        .map(|(name, child)| (name.clone(), schema(child)))
                        .collect(),
                ),
                "type" => {
                    let ty = value
                        .as_str()
                        .or_else(|| value.as_array()?.iter().find_map(Value::as_str))?;
                    Value::String(ty.to_ascii_uppercase())
                }
                "$ref" | "$schema" | "default" | "additionalProperties" => return None,
                _ => value.clone(),
            };
            Some((key.clone(), mapped))
        });
    Value::Object(fields.collect::<Map<_, _>>())
}

fn turn(message: &ProviderMessage) -> Option<Value> {
    use ProviderMessage::*;
    let (role, parts) = match message {
        System { .. } => return None,
        Tool { name, content, .. } => (
            "user",
            vec![json!({"functionResponse":{"name":name,"response":{"output":content}}})],
        ),
        Assistant {
            content,
            tool_calls,
        } => {
            let prose = content
                .iter()
                .filter(|s| !s.is_empty())
                .map(|s| json!({"text":s}));
            let calls = tool_calls
                .iter()
                .map(|call| json!({"functionCall":{"name":call.name,"args":call.arguments}}));
            ("model", prose.chain(calls).collect())
        }
        User { content } => ("user", vec![json!({"text":content})]),
        UserMultimodal {
            content,
            images,
            put_text_last,
        } => {
            let mut parts: Vec<_> = images
                .iter()
                .map(|image| {
                    json!({"inlineData":{
                        "mimeType":image.media_type,"data":image.base64_data
                    }})
                })
                .collect();
            let position = if *put_text_last { parts.len() } else { 0 };
            parts.insert(position, json!({"text":content}));
            ("user", parts)
        }
    };
    (!parts.is_empty()).then(|| json!({"role":role,"parts":parts}))
}

struct Events {
    sink: mpsc::Sender<StreamChunk>,
    reason: String,
}

impl Events {
    async fn part(&self, part: &Value) {
        if let Some(text) = part["text"].as_str().filter(|s| !s.is_empty()) {
            let delta = match part["thought"].as_bool() {
                Some(true) => StreamChunk::ThinkingDelta(text.into()),
                _ => StreamChunk::TextDelta(text.into()),
            };
            let _ = self.sink.send(delta).await;
        }
        let call = &part["functionCall"];
        if let Some(name) = call["name"].as_str() {
            let item = ToolCallItem {
                arguments: call.get("args").cloned().unwrap_or_else(|| json!({})),
                name: name.into(),
                id: format!("gem_{}", Uuid::new_v4().simple()),
            };
            let _ = self.sink.send(StreamChunk::ToolCall(item)).await;
        }
    }

    async fn accept(&mut self, line: &str) -> Result<(), ProviderError> {
        let data = match line.strip_prefix("data:").map(str::trim) {
            None | Some("" | "[DONE]") => return Ok(()),
            Some(data) => data,
        };
        let envelope: Value = serde_json::from_str(data)
            .map_err(|err| ProviderError::Protocol(format!("{err}: {data}")))?;
        if let Some(reason) = envelope
            .pointer("/promptFeedback/blockReason")
            .and_then(Value::as_str)
        {
            return Err(ProviderError::Http {
                status: 400,
                message: format!("Gemini blocked prompt: {reason}"),
            });
        }
        if let Some(metrics) = envelope.get("usageMetadata") {
            let count = |key: &str| metrics[key].as_u64().unwrap_or_default();
            let usage = TokenUsage {
                input_tokens: count("promptTokenCount"),
                output_tokens: count("candidatesTokenCount"),
                cache_read_input_tokens: count("cachedContentTokenCount"),
                ..Default::default()
            };
            let _ = self.sink.send(StreamChunk::Usage(usage)).await;
        }
        let primary = &envelope["candidates"][0];
        if let Some(end) = primary["finishReason"].as_str() {
            self.reason = end.into();
        }
        for part in primary["content"]["parts"].as_array().into_iter().flatten() {
            self.part(part).await;
        }
        Ok(())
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
        let model = req
            .model
            .strip_prefix("models/")
            .unwrap_or(req.model.as_str());
        let url = format!(
            "{}/v1beta/models/{model}:streamGenerateContent?alt=sse",
            self.base_url
        );
        let mut response = self
            .open_stream(&url, &self.build_payload(&req), &cancel)
            .await?;
        let mut events = Events {
            sink: tx,
            reason: "STOP".into(),
        };
        let mut buffer = SseLineBuffer::new();
        while let Some(chunk) = next_chunk_with_timeout(&mut response, &cancel).await? {
            for record in buffer.push_bytes(&chunk) {
                events.accept(&record).await?;
            }
        }
        if let Some(last) = buffer.flush_tail() {
            events.accept(&last).await?;
        }
        let _ = events
            .sink
            .send(StreamChunk::Done {
                finish_reason: events.reason,
            })
            .await;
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

#[cfg(test)]
mod regression {
    use super::*;

    #[test]
    fn recursive_schema_ignores_unknown_shape_only_at_schema_boundaries() {
        let input = json!({"type":[false,"array","null"],"$ref":"unused","default":[],
        "items":{"properties":{"id":{"type":"integer","default":4},"bad":null},"additionalProperties":false},
        "examples":[{"type":"unchanged"}]});
        assert_eq!(
            schema(&input),
            json!({"type":"ARRAY","items":{"properties":{"id":{"type":"INTEGER"},"bad":{}}},"examples":[{"type":"unchanged"}]})
        );
    }

    #[test]
    fn image_placement_and_empty_turns() {
        for last in [true, false] {
            let message = ProviderMessage::UserMultimodal {
                content: "caption".into(),
                images: vec![crate::ProviderImageInput {
                    media_type: "image/png".into(),
                    base64_data: "YQ==".into(),
                    detail: None,
                }],
                put_text_last: last,
            };
            let row = turn(&message).unwrap();
            assert_eq!(row["parts"][usize::from(last)]["text"], "caption");
            assert_eq!(
                row["parts"][usize::from(!last)]["inlineData"]["data"],
                "YQ=="
            );
        }
        assert!(
            turn(&ProviderMessage::Assistant {
                content: Some(String::new()),
                tool_calls: vec![]
            })
            .is_none()
        );
    }

    #[tokio::test]
    async fn usage_precedes_first_candidate_and_text_precedes_call() {
        let (sink, mut rx) = mpsc::channel(8);
        let mut e = Events {
            sink,
            reason: "STOP".into(),
        };
        let packet = json!({"usageMetadata":{"promptTokenCount":7},"candidates":[
            {"finishReason":"LIMIT","content":{"parts":[{"text":"t","thought":true},{"text":"λ","functionCall":{"name":"probe"}}]}},
            {"content":{"parts":[{"text":"ignored"}]}}]});
        e.accept(&format!("data: {packet}")).await.unwrap();
        assert!(
            matches!(rx.try_recv(),Ok(StreamChunk::Usage(u)) if u.input_tokens==7 && u.output_tokens==0)
        );
        assert!(matches!(rx.try_recv(),Ok(StreamChunk::ThinkingDelta(s)) if s=="t"));
        assert!(matches!(rx.try_recv(),Ok(StreamChunk::TextDelta(s)) if s=="λ"));
        assert!(
            matches!(rx.try_recv(),Ok(StreamChunk::ToolCall(c)) if c.name=="probe" && c.arguments==json!({}) && c.id.starts_with("gem_"))
        );
        assert_eq!(e.reason, "LIMIT");
        assert!(rx.is_empty());
    }

    #[tokio::test]
    async fn ignored_frames_and_failures_emit_nothing() {
        let (sink, rx) = mpsc::channel(4);
        let mut e = Events {
            sink,
            reason: "STOP".into(),
        };
        for line in [": heartbeat", "data: ", "data: [DONE]", "data: null"] {
            e.accept(line).await.unwrap();
        }
        assert!(matches!(
            e.accept("data: {").await,
            Err(ProviderError::Protocol(_))
        ));
        assert!(matches!(
            e.accept(r#"data: {"promptFeedback":{"blockReason":"policy"},"usageMetadata":{}}"#)
                .await,
            Err(ProviderError::Http { status: 400, .. })
        ));
        assert!(rx.is_empty());
    }
}
