//! End-to-end CP1 integration tests exercising `AgentSessionRuntime`, HTTP SSE mock streaming,
//! read-only & approval policy enforcement, cancellation, and SQLite semantic replay.

use soteria_core::events::RuntimeEvent;
use soteria_core::workbench::{ApprovalChoice, ToolCallState};
use soteria_providers::{OpenAiCompatibleAdapter, ProviderKind};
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

async fn read_http_request_body(socket: &mut tokio::net::TcpStream) -> String {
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
                    let lower = line.to_ascii_lowercase();
                    lower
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
            return String::from_utf8_lossy(&buf[header_end..]).to_string();
        }
    }
    String::new()
}

fn sse_chunk(delta_json: &str) -> String {
    format!("data: {delta_json}\n\n")
}

async fn spawn_mock_sse_server<F>(handler: F) -> String
where
    F: Fn(usize, String) -> (u16, String, Vec<String>) + Send + Sync + 'static,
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
                let body = read_http_request_body(&mut socket).await;
                let (status, content_type, frames) = h(idx, body);
                let reason = match status {
                    200 => "OK",
                    429 => "Too Many Requests",
                    _ => "Error",
                };
                let head = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nConnection: close\r\n\r\n"
                );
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
async fn e2e_read_only_allows_read_and_denies_edit_without_mutating_file() {
    let ws = TempDirGuard::new("soteria-e2e-ro");
    let target = ws.0.join("sample.txt");
    std::fs::write(&target, "alpha\nbeta\n").unwrap();

    let base_url = spawn_mock_sse_server(|call_idx, _body| {
        if call_idx == 0 {
            let frames = vec![
                sse_chunk(r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"tc_read","type":"function","function":{"name":"Read","arguments":"{\"path\":\"sample.txt\"}"}}]}}]}"#),
                sse_chunk(r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#),
                "data: [DONE]\n\n".into(),
            ];
            (200, "text/event-stream".into(), frames)
        } else if call_idx == 1 {
            let frames = vec![
                sse_chunk(r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"tc_edit","type":"function","function":{"name":"Edit","arguments":"{\"path\":\"sample.txt\",\"old_string\":\"beta\",\"new_string\":\"gamma\"}"}}]}}]}"#),
                sse_chunk(r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#),
                "data: [DONE]\n\n".into(),
            ];
            (200, "text/event-stream".into(), frames)
        } else {
            let frames = vec![
                sse_chunk(r#"{"choices":[{"delta":{"content":"Read succeeded; edit blocked by read-only mode."}}]}"#),
                sse_chunk(r#"{"choices":[{"delta":{},"finish_reason":"stop"}],"usage":{"prompt_tokens":42,"completion_tokens":11,"total_tokens":53}}"#),
                "data: [DONE]\n\n".into(),
            ];
            (200, "text/event-stream".into(), frames)
        }
    })
    .await;

    let storage = StorageDb::open_in_memory().unwrap();
    let runtime = AgentSessionRuntime::new(storage.clone());
    let adapter = Arc::new(
        OpenAiCompatibleAdapter::new(
            base_url,
            Some("test-key".into()),
            "mock-model",
            ProviderKind::OpenAiCompatible,
        )
        .unwrap(),
    );

    let session = runtime
        .create_session(&ws.0, TrustMode::ReadOnly, Some(adapter))
        .unwrap();

    let out = session
        .submit_user_turn("inspect sample.txt then edit beta")
        .await
        .expect("recoverable policy denial lets the model explain the restriction");
    assert!(out.contains("read-only"), "unexpected output: {out}");
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "alpha\nbeta\n");

    let replay = storage
        .replay_session_workbench(&session.session_id)
        .unwrap();
    assert_eq!(
        replay.tool_calls.get("tc_read").unwrap().state,
        ToolCallState::Succeeded
    );
    assert_eq!(
        replay.tool_calls.get("tc_edit").unwrap().state,
        ToolCallState::Failed
    );
    assert!(replay.file_changes.is_empty());
}

#[tokio::test]
async fn e2e_trusted_edit_requests_structured_approval_and_persists_file_change() {
    let ws = TempDirGuard::new("soteria-e2e-trusted");
    let target = ws.0.join("app.rs");
    std::fs::write(&target, "fn port() -> u16 { 8080 }\n").unwrap();

    let base_url = spawn_mock_sse_server(|call_idx, _body| {
        if call_idx == 0 {
            let frames = vec![
                sse_chunk(r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"tc_edit_1","type":"function","function":{"name":"Edit","arguments":"{\"path\":\"app.rs\",\"old_string\":\"8080\",\"new_string\":\"9090\"}"}}]}}]}"#),
                sse_chunk(r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#),
                "data: [DONE]\n\n".into(),
            ];
            (200, "text/event-stream".into(), frames)
        } else {
            let frames = vec![
                sse_chunk(r#"{"choices":[{"delta":{"content":"Updated app.rs port to 9090."}}]}"#),
                sse_chunk(r#"{"choices":[{"delta":{},"finish_reason":"stop"}]}"#),
                "data: [DONE]\n\n".into(),
            ];
            (200, "text/event-stream".into(), frames)
        }
    })
    .await;

    let storage = StorageDb::open_in_memory().unwrap();
    let runtime = AgentSessionRuntime::new(storage.clone());
    let adapter = Arc::new(
        OpenAiCompatibleAdapter::new(
            base_url,
            Some("test-key".into()),
            "mock-model",
            ProviderKind::OpenAiCompatible,
        )
        .unwrap(),
    );

    let session = runtime
        .create_session(&ws.0, TrustMode::Trusted, Some(adapter))
        .unwrap();

    let mut rx = session.subscribe();
    let sess_for_approver = session.clone();
    let approver = tokio::spawn(async move {
        while let Ok(ev) = rx.recv().await {
            if let RuntimeEvent::PermissionRequested {
                request_id,
                approval,
                ..
            } = ev
            {
                assert_eq!(approval.tool_name, "Edit");
                sess_for_approver.resolve_permission(&request_id, ApprovalChoice::AllowOnce);
                break;
            }
        }
    });

    let out = session
        .submit_user_turn("change port to 9090")
        .await
        .expect("turn succeeds");
    approver.await.unwrap();

    assert!(out.contains("9090"));
    assert_eq!(
        std::fs::read_to_string(&target).unwrap(),
        "fn port() -> u16 { 9090 }\n"
    );

    let replay = storage
        .replay_session_workbench(&session.session_id)
        .unwrap();
    assert_eq!(replay.file_changes.len(), 1);
    assert_eq!(
        replay.tool_calls.get("tc_edit_1").unwrap().state,
        ToolCallState::Succeeded
    );
}

#[tokio::test]
async fn e2e_rate_limit_emits_single_clear_error_and_cancels_cleanly() {
    let ws = TempDirGuard::new("soteria-e2e-429");
    let base_url = spawn_mock_sse_server(|_idx, _body| {
        (
            429,
            "application/json".into(),
            vec![r#"{"error":{"message":"rate limit exceeded"}}"#.into()],
        )
    })
    .await;

    let storage = StorageDb::open_in_memory().unwrap();
    let runtime = AgentSessionRuntime::new(storage);
    let adapter = Arc::new(
        OpenAiCompatibleAdapter::new(
            base_url,
            Some("test-key".into()),
            "mock-model",
            ProviderKind::OpenAiCompatible,
        )
        .unwrap(),
    );
    let session = runtime
        .create_session(&ws.0, TrustMode::ReadOnly, Some(adapter))
        .unwrap();

    let mut rx = session.subscribe();
    let err = session.submit_user_turn("hello").await.unwrap_err();
    assert!(err.to_lowercase().contains("rate limit"));

    let mut error_events = 0;
    while let Ok(ev) = rx.try_recv() {
        if matches!(ev, RuntimeEvent::Error { .. }) {
            error_events += 1;
        }
    }
    assert_eq!(error_events, 1, "must emit exactly one RuntimeEvent::Error");
}
