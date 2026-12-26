//! UTF-8-safe SSE line buffering and stall-bounded chunk reading shared by provider adapters.

use crate::types::ProviderError;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const STREAM_CHUNK_IDLE_TIMEOUT: Duration = Duration::from_secs(120);

/// Buffers raw HTTP response bytes across TCP frames so multi-byte UTF-8 codepoints
/// are never split and corrupted at chunk boundaries.
#[derive(Default)]
pub struct SseLineBuffer {
    bytes: Vec<u8>,
}

impl SseLineBuffer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push_bytes(&mut self, chunk: &[u8]) -> Vec<String> {
        self.bytes.extend_from_slice(chunk);
        let mut lines = Vec::new();
        while let Some(pos) = self.bytes.iter().position(|&b| b == b'\n') {
            let line_bytes: Vec<u8> = self.bytes.drain(..=pos).collect();
            let trimmed = line_bytes.strip_suffix(b"\n").unwrap_or(&line_bytes);
            let trimmed = trimmed.strip_suffix(b"\r").unwrap_or(trimmed);
            lines.push(String::from_utf8_lossy(trimmed).into_owned());
        }
        lines
    }

    pub fn flush_tail(&mut self) -> Option<String> {
        if self.bytes.is_empty() {
            return None;
        }
        let raw = std::mem::take(&mut self.bytes);
        let trimmed = raw.strip_suffix(b"\r").unwrap_or(&raw);
        let s = String::from_utf8_lossy(trimmed).into_owned();
        if s.trim().is_empty() { None } else { Some(s) }
    }
}

pub async fn next_chunk_with_timeout(
    response: &mut reqwest::Response,
    cancel: &CancellationToken,
) -> Result<Option<Vec<u8>>, ProviderError> {
    tokio::select! {
        _ = cancel.cancelled() => Err(ProviderError::Cancelled),
        res = tokio::time::timeout(STREAM_CHUNK_IDLE_TIMEOUT, response.chunk()) => match res {
            Ok(Ok(opt)) => Ok(opt.map(|b| b.to_vec())),
            Ok(Err(e)) => Err(ProviderError::Transport(e.to_string())),
            Err(_) => Err(ProviderError::Transport(
                "Provider stream stalled (no SSE chunk received within 120s).".into(),
            )),
        },
    }
}

use crate::error_classify::{classify_http_failure, classify_network_error, compute_retry_delay};
use crate::{StreamChunk, ToolCallItem};
use serde_json::Value;

/// Only retry before a stream starts. Rebuild each request with its own auth policy.
pub(crate) async fn connect(
    url: &str,
    retries: u32,
    cancellation: &CancellationToken,
    request: impl Fn() -> reqwest::RequestBuilder,
) -> Result<reqwest::Response, ProviderError> {
    let mut used = 0;
    loop {
        if cancellation.is_cancelled() {
            return Err(ProviderError::Cancelled);
        }
        let reply = tokio::select! {
            _=cancellation.cancelled()=>return Err(ProviderError::Cancelled),
            reply=request().send()=>reply,
        };
        let (problem, wait) = match reply {
            Ok(response) if response.status().is_success() => return Ok(response),
            Err(err) => (classify_network_error(&err, url), None),
            Ok(response) => {
                let headers = response.headers().clone();
                let status = response.status().as_u16();
                let body = response.text().await.unwrap_or_default();
                let problem = classify_http_failure(status, &body, url, Some(&headers));
                let wait = problem.retry_after;
                (problem, wait)
            }
        };
        if used == retries || !problem.retryable {
            return Err(ProviderError::from_classified(problem));
        }
        let sleep = tokio::time::sleep(compute_retry_delay(used, wait, 30_000));
        used += 1;
        tokio::select! {_=cancellation.cancelled()=>return Err(ProviderError::Cancelled),_=sleep=>{}}
    }
}

#[derive(Default)]
pub(crate) struct PendingCall {
    pub id: String,
    pub name: String,
    pub arguments: String,
    pub thought_signature: Option<String>,
}
impl PendingCall {
    pub fn complete(self, fallback: String) -> StreamChunk {
        let args = crate::normalize_tool_arguments(&self.name, &self.arguments);
        StreamChunk::ToolCall(ToolCallItem {
            id: if self.id.is_empty() {
                fallback
            } else {
                self.id
            },
            name: self.name,
            arguments: args,
            thought_signature: self.thought_signature,
        })
    }
}

pub(crate) trait Decoder: Send {
    const STOP_AT_DONE: bool;
    fn event(&mut self, value: Value, out: &mut Vec<StreamChunk>) -> Result<(), ProviderError>;
    fn finish(self) -> Vec<StreamChunk>;
}

pub(crate) async fn receive<D: Decoder>(
    mut response: reqwest::Response,
    cancel: &CancellationToken,
    tx: tokio::sync::mpsc::Sender<StreamChunk>,
    mut decoder: D,
) -> Result<(), ProviderError> {
    let mut buffer = SseLineBuffer::new();
    let mut outgoing = Vec::new();
    'read: loop {
        let chunk = next_chunk_with_timeout(&mut response, cancel).await?;
        let lines = match &chunk {
            Some(bytes) => buffer.push_bytes(bytes),
            None => buffer.flush_tail().into_iter().collect(),
        };
        for line in lines {
            match line.strip_prefix("data:").map(str::trim) {
                Some("[DONE]") if D::STOP_AT_DONE => break 'read,
                None | Some("" | "[DONE]") => continue,
                Some(data) => {
                    let value = serde_json::from_str(data)
                        .map_err(|e| ProviderError::Protocol(format!("{e}: {data}")))?;
                    decoder.event(value, &mut outgoing)?;
                    for event in outgoing.drain(..) {
                        let _ = tx.send(event).await;
                    }
                }
            }
        }
        if chunk.is_none() {
            break;
        }
    }
    for event in decoder.finish() {
        let _ = tx.send(event).await;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_multibyte_utf8_split_across_chunks() {
        let mut buf = SseLineBuffer::new();
        let line = "data: {\"text\":\"héllo 🚀\"}\n".as_bytes();
        // Split right inside the 4-byte rocket emoji.
        let split = line.len() - 5;
        assert!(buf.push_bytes(&line[..split]).is_empty());
        let out = buf.push_bytes(&line[split..]);
        assert_eq!(out, vec!["data: {\"text\":\"héllo 🚀\"}"]);
    }
}
