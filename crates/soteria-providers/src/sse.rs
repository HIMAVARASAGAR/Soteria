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
