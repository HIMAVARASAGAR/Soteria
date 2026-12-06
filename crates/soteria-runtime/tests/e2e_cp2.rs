//! CP2 contract and end-to-end integration tests:
//! Anthropic & Gemini SSE protocols, `<think>` separation, transient retry recovery,
//! tool failure loop guard, and SQLite session resume/replay.

use soteria_core::events::{RuntimeEvent, StreamDeltaKind};
use soteria_providers::{
    AnthropicAdapter, GeminiAdapter, OpenAiCompatibleAdapter, ProviderKind, ResolvedProviderConfig,
    discover_models,
};
use soteria_runtime::AgentSessionRuntime;
use soteria_security::trust::TrustMode;
use soteria_storage::StorageDb;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use uuid::Uuid;

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("{prefix}-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

async fn read_http_request(socket: &mut tokio::net::TcpStream) -> (String, String) {
    let mut buf = Vec::with_capacity(4096);
    let mut chunk = [0u8; 1024];
    loop {
        let n = socket.read(&mut chunk).await.unwrap_or(0);
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let header_end = pos + 4;
            let headers = String::from_utf8_lossy(&buf[..header_end]).to_string();
            let content_len = headers
                .lines()
                .find_map(|line| {
                    line.to_ascii_lowercase()
                        .strip_prefix("content-length:")
                        .and_then(|v| v.trim().parse::<usize>().ok())
                })
                .unwrap_or(0);
            while buf.len() < header_end + content_len {
                let m = socket.read(&mut chunk).await.unwrap_or(0);
                if m == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..m]);
            }
            return (
                headers,
                String::from_utf8_lossy(&buf[header_end..]).to_string(),
            );
        }
    }
    (String::new(), String::new())
}

async fn spawn_http_mock<F>(handler: F) -> String
where
    F: Fn(usize, String, String) -> (u16, String, Vec<(String, String)>, Vec<String>)
        + Send
        + Sync
        + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind mock");
    let addr = listener.local_addr().unwrap();
    let count = Arc::new(AtomicUsize::new(0));
    let handler = Arc::new(handler);

    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let idx = count.fetch_add(1, Ordering::SeqCst);
            let h = handler.clone();
            tokio::spawn(async move {
                let (headers, body) = read_http_request(&mut socket).await;
                let (status, content_type, extra_hdrs, frames) = h(idx, headers, body);
                let mut head = format!(
                    "HTTP/1.1 {status} OK\r\nContent-Type: {content_type}\r\nConnection: close\r\n"
                );
                for (k, v) in extra_hdrs {
                    head.push_str(&format!("{k}: {v}\r\n"));
                }
                head.push_str("\r\n");
                let _ = socket.write_all(head.as_bytes()).await;
                for f in frames {
                    let _ = socket.write_all(f.as_bytes()).await;
                    let _ = socket.flush().await;
                }
                let _ = socket.shutdown().await;
            });
        }
    });

    format!("http://{addr}")
}

#[tokio::test]
async fn cp2_anthropic_sse_streams_thinking_tool_use_and_cache_usage() {
    let ws = TempDirGuard::new("soteria-cp2-ant");
    std::fs::write(ws.0.join("Cargo.toml"), "[package]\nname = \"demo\"\n").unwrap();

    let base_url = spawn_http_mock(|call_idx, headers, body| {
        assert!(headers.to_ascii_lowercase().contains("x-api-key: sk-ant-mock"));
        if call_idx == 0 {
            let frames = vec![
                "data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":100,\"cache_read_input_tokens\":50}}}\n\n".into(),
                "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"thinking\"}}\n\n".into(),
                "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"Inspecting workspace manifest.\"}}\n\n".into(),
                "data: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"tool_use\",\"id\":\"toolu_1\",\"name\":\"Read\"}}\n\n".into(),
                "data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"file_path\\\": \\\"Cargo.toml\\\"}\"}}\n\n".into(),
                "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"tool_use\"},\"usage\":{\"output_tokens\":22}}\n\n".into(),
                "data: {\"type\":\"message_stop\"}\n\n".into(),
            ];
            (200, "text/event-stream".into(), vec![], frames)
        } else {
            assert!(body.contains("tool_result"), "expected merged tool_result in follow-up");
            let frames = vec![
                "data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":180}}}\n\n".into(),
                "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Package is demo.\"}}\n\n".into(),
                "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":12}}\n\n".into(),
            ];
            (200, "text/event-stream".into(), vec![], frames)
        }
    })
    .await;

    let adapter = Arc::new(
        AnthropicAdapter::from_config(&ResolvedProviderConfig {
            kind: ProviderKind::Anthropic,
            model: "claude-sonnet-4-6".into(),
            base_url: Some(base_url),
            api_key: Some("sk-ant-mock".into()),
        })
        .unwrap(),
    );
    let storage = StorageDb::open_in_memory().unwrap();
    let runtime = AgentSessionRuntime::new(storage);
    let session = runtime
        .create_session(&ws.0, TrustMode::ReadOnly, Some(adapter))
        .unwrap();

    let out = session.submit_user_turn("check Cargo.toml").await.unwrap();
    assert_eq!(out, "Package is demo.");
    let usage = session.last_usage().unwrap();
    assert_eq!(usage.input_tokens, 180);
    assert_eq!(usage.output_tokens, 12);
}

#[tokio::test]
async fn cp2_gemini_sse_translates_schema_to_uppercase_and_executes_function_calls() {
    let ws = TempDirGuard::new("soteria-cp2-gem");
    std::fs::write(ws.0.join("lib.rs"), "pub fn ok() -> bool { true }\n").unwrap();

    let base_url = spawn_http_mock(|call_idx, _headers, body| {
        if call_idx == 0 {
            assert!(
                body.contains("\"OBJECT\""),
                "expected uppercase OpenAPI schema conversion for Gemini, got: {body}"
            );
            let frames = vec![
                "data: {\"candidates\":[{\"content\":{\"parts\":[{\"thought\":true,\"text\":\"Reading lib.rs\"},{\"functionCall\":{\"name\":\"Read\",\"args\":{\"file_path\":\"lib.rs\"}}}]},\"finishReason\":\"STOP\"}],\"usageMetadata\":{\"promptTokenCount\":90,\"candidatesTokenCount\":14}}\n\n".into(),
            ];
            (200, "text/event-stream".into(), vec![], frames)
        } else {
            let frames = vec![
                "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"Gemini verified lib.rs returns true.\"}]},\"finishReason\":\"STOP\"}]}\n\n".into(),
            ];
            (200, "text/event-stream".into(), vec![], frames)
        }
    })
    .await;

    let adapter = Arc::new(
        GeminiAdapter::from_config(&ResolvedProviderConfig {
            kind: ProviderKind::Gemini,
            model: "gemini-2.5-pro".into(),
            base_url: Some(base_url),
            api_key: Some("gem-key".into()),
        })
        .unwrap(),
    );
    let storage = StorageDb::open_in_memory().unwrap();
    let runtime = AgentSessionRuntime::new(storage);
    let session = runtime
        .create_session(&ws.0, TrustMode::ReadOnly, Some(adapter))
        .unwrap();

    let out = session.submit_user_turn("inspect lib.rs").await.unwrap();
    assert_eq!(out, "Gemini verified lib.rs returns true.");
}

#[tokio::test]
async fn cp2_retries_transient_503_honoring_retry_after_and_strips_chunked_think_tags() {
    let ws = TempDirGuard::new("soteria-cp2-retry");
    let base_url = spawn_http_mock(|call_idx, headers, _body| {
        if headers.contains("GET /models") {
            return (
                200,
                "application/json".into(),
                vec![],
                vec![r#"{"data":[{"id":"mock-v2"}]}"#.into()],
            );
        }
        if call_idx == 1 {
            return (
                503,
                "application/json".into(),
                vec![("Retry-After".into(), "0".into())],
                vec![r#"{"error":{"message":"temporarily overloaded"}}"#.into()],
            );
        }
        let frames = vec![
            "data: {\"choices\":[{\"delta\":{\"content\":\"<th\"}}]}\n\n".into(),
            "data: {\"choices\":[{\"delta\":{\"content\":\"ink>hidden scratch</th\"}}]}\n\n".into(),
            "data: {\"choices\":[{\"delta\":{\"content\":\"ink>Final answer.\"}}]}\n\n".into(),
            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n".into(),
            "data: [DONE]\n\n".into(),
        ];
        (200, "text/event-stream".into(), vec![], frames)
    })
    .await;

    let cfg = ResolvedProviderConfig {
        kind: ProviderKind::OpenAiCompatible,
        model: "mock-v2".into(),
        base_url: Some(base_url.clone()),
        api_key: Some("test-key".into()),
    };
    let models = discover_models(&cfg).await.unwrap();
    assert_eq!(models, vec!["mock-v2"]);

    let adapter = Arc::new(OpenAiCompatibleAdapter::from_config(&cfg).unwrap());
    let storage = StorageDb::open_in_memory().unwrap();
    let runtime = AgentSessionRuntime::new(storage);
    let session = runtime
        .create_session(&ws.0, TrustMode::ReadOnly, Some(adapter))
        .unwrap();

    let mut rx = session.subscribe();
    let collector = tokio::spawn(async move {
        let mut thinking = String::new();
        while let Ok(ev) = rx.recv().await {
            match ev {
                RuntimeEvent::StreamDelta {
                    delta_type: StreamDeltaKind::Thinking,
                    delta,
                    ..
                } => thinking.push_str(&delta),
                RuntimeEvent::TurnCompleted { .. } => break,
                _ => {}
            }
        }
        thinking
    });

    let out = session.submit_user_turn("explain").await.unwrap();
    let thinking = collector.await.unwrap();
    assert_eq!(out, "Final answer.");
    assert_eq!(thinking, "hidden scratch");
}

#[tokio::test]
async fn cp2_loop_guard_breaks_repeated_missing_file_loop_and_resume_restores_history() {
    let ws = TempDirGuard::new("soteria-cp2-loop");
    let cfg_dir = TempDirGuard::new("soteria-cp2-cfg");

    let base_url = spawn_http_mock(|call_idx, _headers, _body| {
        if call_idx < 5 {
            let frames = vec![
                format!("data: {{\"choices\":[{{\"delta\":{{\"tool_calls\":[{{\"index\":0,\"id\":\"tc_{call_idx}\",\"type\":\"function\",\"function\":{{\"name\":\"Read\",\"arguments\":\"{{\\\"file_path\\\":\\\"nonexistent.rs\\\"}}\"}}}}]}}}}]}}\n\n"),
                "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}]}\n\n".into(),
                "data: [DONE]\n\n".into(),
            ];
            (200, "text/event-stream".into(), vec![], frames)
        } else {
            let frames = vec![
                "data: {\"choices\":[{\"delta\":{\"content\":\"Resumed greeting.\"}}]}\n\n".into(),
                "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n".into(),
                "data: [DONE]\n\n".into(),
            ];
            (200, "text/event-stream".into(), vec![], frames)
        }
    })
    .await;

    let adapter = Arc::new(
        OpenAiCompatibleAdapter::new(
            base_url,
            Some("k".into()),
            "gpt-4o",
            ProviderKind::OpenAiCompatible,
        )
        .unwrap(),
    );
    let db = StorageDb::open_in_dir(&cfg_dir.0).unwrap();
    let rt1 = AgentSessionRuntime::new(db.clone());
    let s1 = rt1
        .create_session(&ws.0, TrustMode::ReadOnly, Some(adapter.clone()))
        .unwrap();
    let sid = s1.session_id.clone();

    let err = s1
        .submit_user_turn("keep reading missing file")
        .await
        .unwrap_err();
    assert!(
        err.contains("loop"),
        "expected loop guard error, got: {err}"
    );

    // Reopen fresh runtime over the same SQLite directory and resume session!
    let db2 = StorageDb::open_in_dir(&cfg_dir.0).unwrap();
    let rt2 = AgentSessionRuntime::new(db2);
    let sessions = rt2.list_sessions(10).unwrap();
    assert_eq!(sessions.len(), 1);
    let s2 = rt2.resume_session(&sid, Some(adapter)).unwrap();
    assert!(
        !s2.messages().is_empty(),
        "resumed session must load persisted user message"
    );
}
