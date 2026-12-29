//! UTF-8-safe SSE line buffering and stall-bounded chunk reading shared by provider adapters.

use crate::types::ProviderError;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// Prefill / Time-to-First-Token timeout (90–120s window) so large-context prefills
/// and slow reasoning providers (OpenRouter / NIM) do not abort prematurely.
pub const STREAM_TTFT_TIMEOUT: Duration = Duration::from_secs(105);

/// Inter-chunk idle timeout (35–45s window) to reap genuinely hung sockets while
/// allowing active long-running generations to stream indefinitely.
pub const STREAM_CHUNK_IDLE_TIMEOUT: Duration = Duration::from_secs(40);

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

pub async fn next_chunk_with_budget(
    response: &mut reqwest::Response,
    cancel: &CancellationToken,
    timeout: Duration,
) -> Result<Option<Vec<u8>>, ProviderError> {
    tokio::select! {
        _ = cancel.cancelled() => Err(ProviderError::Cancelled),
        res = tokio::time::timeout(timeout, response.chunk()) => match res {
            Ok(Ok(opt)) => Ok(opt.map(|b| b.to_vec())),
            Ok(Err(e)) => Err(ProviderError::Transport(e.to_string())),
            Err(_) => Err(ProviderError::Transport(format!(
                "Provider stream stalled (no SSE chunk received within {}s).",
                timeout.as_secs()
            ))),
        },
    }
}

use crate::error_classify::{classify_http_failure, classify_network_error, compute_retry_delay};
use crate::{StreamChunk, ToolCallItem};
use serde_json::Value;

/// Only retry before a stream starts. Rebuild each request with its own auth policy.
/// Uses `STREAM_TTFT_TIMEOUT` for prefill/connection wait.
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
            _ = cancellation.cancelled() => return Err(ProviderError::Cancelled),
            res = tokio::time::timeout(STREAM_TTFT_TIMEOUT, request().send()) => match res {
                Ok(r) => r,
                Err(_) => {
                    let problem = crate::error_classify::ClassifiedFailure {
                        category: crate::error_classify::FailureCategory::RequestTimeout,
                        retryable: true,
                        status: None,
                        message: format!(
                            "Timed out waiting for model prefill/TTFT ({}s).",
                            STREAM_TTFT_TIMEOUT.as_secs()
                        ),
                        hint: Some("Retrying transient prefill timeout.".into()),
                        retry_after: None,
                        raw_detail: Some(format!("url={url} ttft_timeout={}s", STREAM_TTFT_TIMEOUT.as_secs())),
                        recovery_actions: vec![],
                    };
                    if used == retries {
                        return Err(ProviderError::from_classified(problem));
                    }
                    let sleep = tokio::time::sleep(compute_retry_delay(used, None, 30_000));
                    used += 1;
                    tokio::select! { _ = cancellation.cancelled() => return Err(ProviderError::Cancelled), _ = sleep => {} }
                    continue;
                }
            },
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
    fn on_done_marker(&mut self) {}
    fn finish(self) -> Result<Vec<StreamChunk>, ProviderError>;
}

pub(crate) async fn receive<D: Decoder>(
    mut response: reqwest::Response,
    cancel: &CancellationToken,
    tx: tokio::sync::mpsc::Sender<StreamChunk>,
    mut decoder: D,
) -> Result<(), ProviderError> {
    let started = std::time::Instant::now();
    let mut first_chunk = true;
    let mut ttft_ms: Option<u64> = None;
    let mut buffer = SseLineBuffer::new();
    let mut outgoing = Vec::new();
    'read: loop {
        let budget = if first_chunk {
            STREAM_TTFT_TIMEOUT
        } else {
            STREAM_CHUNK_IDLE_TIMEOUT
        };
        let chunk = next_chunk_with_budget(&mut response, cancel, budget).await?;
        if first_chunk && chunk.is_some() {
            first_chunk = false;
            ttft_ms = Some(started.elapsed().as_millis() as u64);
        }
        let lines = match &chunk {
            Some(bytes) => buffer.push_bytes(bytes),
            None => buffer.flush_tail().into_iter().collect(),
        };
        for line in lines {
            match line.strip_prefix("data:").map(str::trim) {
                Some("[DONE]") if D::STOP_AT_DONE => {
                    decoder.on_done_marker();
                    break 'read;
                }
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
    for event in decoder.finish()? {
        let _ = tx.send(event).await;
    }
    let total_ms = started.elapsed().as_millis() as u64;
    let _ = (ttft_ms, total_ms);
    if std::env::var_os("SOTERIA_LOG_TIMINGS").is_some() {
        eprintln!(
            "[soteria-stream] ttft_ms={} total_ms={total_ms}",
            ttft_ms.unwrap_or(total_ms)
        );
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
