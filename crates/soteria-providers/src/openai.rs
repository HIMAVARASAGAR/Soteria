//! Chat Completions request conversion and per-stream state.
use crate::sanitize::{ThinkFilterOutput, ThinkTagFilter};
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
        let lower_base = self.base_url.to_ascii_lowercase();
        let allow_google_extra =
            !lower_base.contains("api.openai.com") && !lower_base.contains("api.groq.com");
        let mut body = json!({
            "model": req.model,
            "messages": req
                .messages
                .iter()
                .map(|m| chat_turn_with_google_sig(m, allow_google_extra))
                .collect::<Vec<_>>(),
            "stream": true,
            "stream_options": {"include_usage": true}
        });
        if !req.tools.is_empty() {
            body["tools"] = Value::Array(
                req.tools
                    .iter()
                    .map(|spec| json!({"type":"function","function":spec}))
                    .collect(),
            );
        }
        let settings = crate::ReasoningCapability::for_model_resolved(
            self.kind(),
            self.endpoint(),
            &req.model,
            req.reasoning_override.unwrap_or_default(),
        );
        settings.apply(req.reasoning, &mut body);
        if let Some(max) = req.max_tokens {
            let key = match settings.uses_max_completion_tokens() {
                true => "max_completion_tokens",
                false => "max_tokens",
            };
            body[key] = max.into();
        }
        // Live-latency hygiene for OpenRouter and NVIDIA NIM fast visual-motor turns.
        let is_fast_live_turn = req.max_tokens.is_some_and(|m| m <= 768)
            && matches!(
                req.reasoning,
                crate::Reasoning::Effort("none" | "minimal" | "low")
            );
        if is_fast_live_turn {
            if lower_base.contains("openrouter.ai") && body.get("provider").is_none() {
                body["provider"] = json!({ "sort": "latency" });
            }
            let lower_model = req.model.to_ascii_lowercase();
            let is_nim = lower_base.contains("nvidia.com");
            let is_deepseek = lower_model.contains("deepseek");
            let supports_thinking_toggle =
                lower_model.contains("nemotron") || lower_model.contains("qwen3");
            if is_nim && supports_thinking_toggle && !is_deepseek {
                body["chat_template_kwargs"] = json!({ "enable_thinking": false });
            }
        }
        body
    }
}

fn chat_turn_with_google_sig(message: &ProviderMessage, allow_google_extra: bool) -> Value {
    use ProviderMessage::*;
    match message {
        Tool {
            tool_call_id,
            content,
            ..
        } => json!({"role":"tool","tool_call_id":tool_call_id,"content":content}),
        System { content } => json!({"role":"system","content":content}),
        User { content } => json!({"role":"user","content":content}),
        Assistant {
            content,
            tool_calls,
        } => {
            let mut row = json!({"role":"assistant","content":content});
            if !tool_calls.is_empty() {
                row["tool_calls"] = Value::Array(
                    tool_calls
                        .iter()
                        .map(|call| {
                            let mut obj = json!({
                                "id": call.id,
                                "type": "function",
                                "function": {
                                    "name": call.name,
                                    "arguments": call.arguments.to_string()
                                }
                            });
                            if allow_google_extra
                                && let Some(sig) =
                                    call.thought_signature.as_deref().filter(|s| !s.is_empty())
                            {
                                obj["extra_content"] = json!({
                                    "google": {
                                        "thought_signature": sig
                                    }
                                });
                            }
                            obj
                        })
                        .collect(),
                );
            }
            row
        }
        UserMultimodal {
            content,
            images,
            put_text_last,
        } => {
            let mut items: Vec<_> = images
                .iter()
                .map(|image| {
                    let data = format!("data:{};base64,{}", image.media_type, image.base64_data);
                    if image.media_type.eq_ignore_ascii_case("application/pdf") {
                        json!({"type":"file","file":{"filename":image.detail.as_deref().unwrap_or("document.pdf"),"file_data":data}})
                    } else {
                        json!({"type":"image_url","image_url":{"url":data,"detail":image.detail.as_deref().unwrap_or("high")}})
                    }
                })
                .collect();
            let pos = if *put_text_last { items.len() } else { 0 };
            items.insert(pos, json!({"type":"text","text":content}));
            json!({"role":"user","content":items})
        }
    }
}

fn metering(packet: &Value) -> Option<StreamChunk> {
    let usage = packet
        .get("usage")
        .or_else(|| packet.pointer("/x_groq/usage"))?;
    let read = |primary: &str, alias: &str| usage.get(primary).unwrap_or(&usage[alias]);
    let count = |v: &Value| v.as_u64().unwrap_or_default();
    let input_tokens = count(read("prompt_tokens", "input_tokens"));
    let output_tokens = count(read("completion_tokens", "output_tokens"));
    let details = read("prompt_tokens_details", "input_tokens_details");
    (input_tokens != 0 || output_tokens != 0).then(|| {
        StreamChunk::Usage(TokenUsage {
            input_tokens,
            output_tokens,
            cache_read_input_tokens: count(&details["cached_tokens"]),
            ..Default::default()
        })
    })
}

fn separated(parts: ThinkFilterOutput, out: &mut Vec<StreamChunk>) {
    if !parts.thinking.is_empty() {
        out.push(StreamChunk::ThinkingDelta(parts.thinking))
    }
    if !parts.visible.is_empty() {
        out.push(StreamChunk::TextDelta(parts.visible))
    }
}

#[derive(Default)]
struct Responses {
    url: String,
    calls: BTreeMap<usize, PendingCall>,
    tags: ThinkTagFilter,
    finish: Option<String>,
    saw_done_marker: bool,
    saw_text: bool,
}

impl Responses {
    fn fragment(&mut self, part: &Value) -> Option<StreamChunk> {
        let index = part["index"].as_u64().unwrap_or_default() as usize;
        let pending = self.calls.entry(index).or_default();
        let new_id = part["id"].as_str();
        if let Some(id) = new_id {
            pending.id = id.into();
        }
        if let Some(sig) = part
            .pointer("/extra_content/google/thought_signature")
            .and_then(Value::as_str)
            .or_else(|| {
                part.pointer("/extra_content/google/thoughtSignature")
                    .and_then(Value::as_str)
            })
            .or_else(|| part.get("thought_signature").and_then(Value::as_str))
            .or_else(|| part.get("thoughtSignature").and_then(Value::as_str))
            .filter(|s| !s.is_empty())
        {
            pending.thought_signature = Some(sig.to_owned());
        }
        let function = &part["function"];
        let suffix = function["name"].as_str().unwrap_or_default();
        pending.name.push_str(suffix);
        let fragment = function["arguments"].as_str().filter(|s| !s.is_empty())?;
        pending.arguments.push_str(fragment);
        let current = if suffix.is_empty() {
            pending.name.as_str()
        } else {
            suffix
        };
        Some(StreamChunk::ToolInputDelta {
            index,
            id: new_id
                .or_else(|| (!pending.id.is_empty()).then_some(pending.id.as_str()))
                .map(str::to_owned),
            name: (!current.is_empty()).then(|| current.to_owned()),
            delta: fragment.into(),
        })
    }
}

impl Decoder for Responses {
    const STOP_AT_DONE: bool = true;
    fn event(&mut self, v: Value, out: &mut Vec<StreamChunk>) -> Result<(), ProviderError> {
        if !v["error"].is_null() {
            let status = v["error"]["code"]
                .as_u64()
                .and_then(|n| n.try_into().ok())
                .unwrap_or(502);
            let failure = crate::classify_http_failure(status, &v.to_string(), &self.url, None);
            return Err(ProviderError::from_classified(failure));
        }
        out.extend(metering(&v));
        let choice = &v["choices"][0];
        if let Some(stop) = choice["finish_reason"].as_str() {
            self.finish = Some(stop.into());
        }
        let delta = &choice["delta"];
        let direct = ["reasoning_content", "reasoning", "reasoning_text"]
            .into_iter()
            .map(|key| &delta[key]);
        let details = delta["reasoning_details"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|d| d.get("text").unwrap_or(&d["summary"]));
        out.extend(
            direct
                .chain(details)
                .filter_map(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(|s| StreamChunk::ThinkingDelta(s.into())),
        );
        if let Some(text) = delta["content"].as_str().filter(|s| !s.is_empty()) {
            let parts = self.tags.feed(text);
            if !parts.visible.is_empty() {
                self.saw_text = true;
            }
            separated(parts, out);
        }
        for item in delta["tool_calls"].as_array().into_iter().flatten() {
            out.extend(self.fragment(item));
        }
        Ok(())
    }
    fn on_done_marker(&mut self) {
        self.saw_done_marker = true;
    }
    fn finish(mut self) -> Result<Vec<StreamChunk>, ProviderError> {
        let mut out = Vec::new();
        let tail = self.tags.flush();
        if !tail.visible.is_empty() {
            self.saw_text = true;
        }
        separated(tail, &mut out);
        let has_calls = !self.calls.is_empty();
        for pending in self.calls.into_values() {
            let fallback = format!("call_{}", pending.name);
            out.push(pending.complete(fallback));
        }
        let finish_reason = match self.finish {
            Some(reason) => reason,
            None if self.saw_done_marker => "stop".into(),
            None if !self.saw_text && !has_calls => {
                return Err(ProviderError::Transport(
                    "Provider stream closed unexpectedly before producing output".into(),
                ));
            }
            None if self.saw_text && !has_calls => "incomplete".into(),
            None => "tool_calls".into(),
        };
        out.push(StreamChunk::Done { finish_reason });
        Ok(out)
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

        let response = sse::connect(&url, self.max_retries, &cancel, || {
            let request = self.client.post(&url).json(&payload);
            match &self.api_key {
                Some(key) => request.bearer_auth(key),
                None => request,
            }
        })
        .await?;
        sse::receive(
            response,
            &cancel,
            tx,
            Responses {
                url,
                ..Default::default()
            },
        )
        .await
    }
}

#[cfg(test)]
mod stream_tests {
    use super::*;
    #[test]
    fn ordered_calls_and_usage_aliases() {
        let mut stream = Responses::default();
        let mut events = vec![];
        for part in [
            json!({"index":3,"function":{"name":"Re","arguments":"{"}}),
            json!({"index":1,"id":"x","function":{"name":"Ping"}}),
            json!({"index":3,"function":{"name":"ad","arguments":"}"}}),
        ] {
            events.extend(stream.fragment(&part));
        }
        assert!(matches!(&events[1],StreamChunk::ToolInputDelta{name:Some(n),..} if n=="ad"));
        assert!(
            matches!(&stream.finish().unwrap()[..],[StreamChunk::ToolCall(a),StreamChunk::ToolCall(b),StreamChunk::Done{..}] if a.id=="x" && b.id=="call_Read" && b.arguments==json!({}))
        );
        let mut v = json!({"x_groq":{"usage":{"input_tokens":4}}});
        assert!(matches!(metering(&v),Some(StreamChunk::Usage(u)) if u.input_tokens==4));
        v["usage"] = Value::Null;
        assert!(metering(&v).is_none());
    }

    #[test]
    fn openai_compat_gemini_round_trip_preserves_extra_content_thought_signature() {
        let mut stream = Responses::default();
        let sig = "sig_google_oai_compat_99";
        let _ = stream.fragment(&json!({
            "index": 0,
            "id": "call_rt_1",
            "type": "function",
            "function": {
                "name": "RuntimeStatus",
                "arguments": "{\"section\":\"all\"}"
            },
            "extra_content": {
                "google": {
                    "thought_signature": sig
                }
            }
        }));
        let finished = stream.finish().unwrap();
        let StreamChunk::ToolCall(tc) = &finished[0] else {
            panic!("expected ToolCall");
        };
        assert_eq!(tc.thought_signature.as_deref(), Some(sig));

        let adapter = OpenAiCompatibleAdapter::new(
            "https://generativelanguage.googleapis.com/v1beta/openai",
            Some("test-key".into()),
            "gemini-4-carbon",
            ProviderKind::OpenAiCompatible,
        )
        .unwrap();
        let req = ProviderChatRequest {
            model: "gemini-4-carbon".into(),
            messages: vec![
                ProviderMessage::User {
                    content: "status".into(),
                },
                ProviderMessage::Assistant {
                    content: None,
                    tool_calls: vec![tc.clone()],
                },
                ProviderMessage::Tool {
                    tool_call_id: tc.id.clone(),
                    name: "RuntimeStatus".into(),
                    content: "ok".into(),
                    is_error: false,
                },
            ],
            tools: vec![],
            max_tokens: Some(1024),
            reasoning: crate::Reasoning::Effort("medium"),
            reasoning_override: None,
        };
        let payload = adapter.build_payload(&req);
        assert_eq!(
            payload
                .pointer("/messages/1/tool_calls/0/extra_content/google/thought_signature")
                .and_then(Value::as_str),
            Some(sig)
        );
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

    #[test]
    fn detects_abrupt_eof_and_preserves_clean_done_fallback() {
        // 1. Abrupt EOF with zero output and no [DONE] / finish_reason -> retryable Transport error
        let empty = Responses::default();
        let err = empty.finish().unwrap_err();
        assert!(
            matches!(err, ProviderError::Transport(_)),
            "expected Transport error on empty abrupt EOF, got {err:?}"
        );

        // 2. Abrupt EOF mid-text without [DONE] / finish_reason -> finish_reason: "incomplete"
        let mut mid_text = Responses::default();
        let mut out = Vec::new();
        mid_text
            .event(
                json!({ "choices": [{ "delta": { "content": "partial reply" } }] }),
                &mut out,
            )
            .unwrap();
        let fin = mid_text.finish().unwrap();
        assert!(matches!(
            fin.last(),
            Some(StreamChunk::Done { finish_reason }) if finish_reason == "incomplete"
        ));

        // 3. Clean [DONE] without finish_reason -> preserves "stop" fallback
        let mut clean_done = Responses::default();
        clean_done.on_done_marker();
        let fin_done = clean_done.finish().unwrap();
        assert!(matches!(
            fin_done.last(),
            Some(StreamChunk::Done { finish_reason }) if finish_reason == "stop"
        ));
    }
}
