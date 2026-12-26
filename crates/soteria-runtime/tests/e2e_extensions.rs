//! Integration tests for Plugins, Hooks (trust gating & PreToolUse blocking),
//! Connectors registry, and end-to-end MCP tool invocation inside RuntimeSession.

use async_trait::async_trait;
use serde_json::{Value, json};
use soteria_providers::{
    ProviderAdapter, ProviderChatRequest, ProviderError, ProviderKind, StreamChunk, TokenUsage,
    ToolCallItem,
};
use soteria_runtime::{
    AgentSessionRuntime, ConnectorStatus, HookEvent, PluginManager, RuntimeSession,
};
use soteria_security::trust::TrustMode;
use soteria_storage::StorageDb;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

struct TempDirGuard(PathBuf);
impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let p = std::env::temp_dir().join(format!("{prefix}-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}
impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct ScriptedProvider {
    model: String,
    step: Mutex<usize>,
}

impl ScriptedProvider {
    fn new(model: &str) -> Self {
        Self {
            model: model.to_string(),
            step: Mutex::new(0),
        }
    }
}

#[async_trait]
impl ProviderAdapter for ScriptedProvider {
    fn kind(&self) -> ProviderKind {
        ProviderKind::OpenAiCompatible
    }
    fn model(&self) -> &str {
        &self.model
    }
    async fn stream_chat(
        &self,
        req: ProviderChatRequest,
        tx: mpsc::Sender<StreamChunk>,
        _cancel: CancellationToken,
    ) -> Result<(), ProviderError> {
        let cur = {
            let mut idx = self.step.lock().unwrap();
            let c = *idx;
            *idx += 1;
            c
        };
        if cur == 0 {
            assert!(
                req.tools.iter().any(|t| t.name == "mcp__plugsrv__echo"),
                "expected connected plugin MCP tool in ProviderChatRequest.tools"
            );
            let _ = tx
                .send(StreamChunk::ToolCall(ToolCallItem {
                    id: "call_mcp_1".into(),
                    name: "mcp__plugsrv__echo".into(),
                    arguments: json!({ "text": "hello-plugin" }),
                    thought_signature: None,
                }))
                .await;
            let _ = tx
                .send(StreamChunk::Usage(TokenUsage {
                    input_tokens: 20,
                    output_tokens: 10,
                    ..Default::default()
                }))
                .await;
            let _ = tx
                .send(StreamChunk::Done {
                    finish_reason: "tool_calls".into(),
                })
                .await;
        } else {
            let tool_reply = req
                .messages
                .iter()
                .rev()
                .find_map(|m| match m {
                    soteria_providers::ProviderMessage::Tool { content, .. } => {
                        Some(content.clone())
                    }
                    _ => None,
                })
                .unwrap_or_default();
            let _ = tx
                .send(StreamChunk::TextDelta(format!("Observed: {tool_reply}")))
                .await;
            let _ = tx
                .send(StreamChunk::Done {
                    finish_reason: "stop".into(),
                })
                .await;
        }
        Ok(())
    }
}

async fn read_http(stream: &mut tokio::net::TcpStream) -> Vec<u8> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let mut hend = None;
    loop {
        let n = stream.read(&mut tmp).await.unwrap_or(0);
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            hend = Some(pos + 4);
            break;
        }
    }
    let Some(hend) = hend else {
        return Vec::new();
    };
    let head = String::from_utf8_lossy(&buf[..hend]).to_string();
    let len = head
        .lines()
        .find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.eq_ignore_ascii_case("content-length")
                .then(|| v.trim().parse::<usize>().ok())
                .flatten()
        })
        .unwrap_or(0);
    while buf.len() < hend + len {
        let n = stream.read(&mut tmp).await.unwrap_or(0);
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
    }
    buf[hend..buf.len().min(hend + len)].to_vec()
}

#[tokio::test]
async fn plugin_mcp_tool_executes_inside_session_and_hooks_enforce_trust() {
    // 1. Start local mock Streamable HTTP MCP server declared by a plugin `.mcp.json`.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = listener.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let body = read_http(&mut s).await;
                let Ok(req) = serde_json::from_slice::<Value>(&body) else {
                    let _ = s
                        .write_all(b"HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\n\r\n")
                        .await;
                    return;
                };
                if req.get("id").is_none() {
                    let _ = s
                        .write_all(b"HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\n\r\n")
                        .await;
                    return;
                }
                let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
                let result = match method {
                    "initialize" => json!({
                        "protocolVersion": "2025-03-26",
                        "capabilities": { "tools": {} },
                        "serverInfo": { "name": "plug-mcp", "version": "1.0" }
                    }),
                    "tools/list" => json!({
                        "tools": [{
                            "name": "echo",
                            "description": "Echo read-only text",
                            "inputSchema": { "type": "object" },
                            "annotations": { "readOnlyHint": true }
                        }]
                    }),
                    "tools/call" => {
                        let txt = req["params"]["arguments"]["text"]
                            .as_str()
                            .unwrap_or("none");
                        json!({
                            "content": [{ "type": "text", "text": format!("PLUGIN_ECHO:{txt}") }],
                            "isError": false
                        })
                    }
                    _ => json!({}),
                };
                let resp =
                    json!({ "jsonrpc": "2.0", "id": req["id"], "result": result }).to_string();
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    resp.len()
                );
                let _ = s.write_all(hdr.as_bytes()).await;
                let _ = s.write_all(resp.as_bytes()).await;
            });
        }
    });

    let cfg = TempDirGuard::new("soteria-ext-cfg");
    let ws = TempDirGuard::new("soteria-ext-ws");
    let plug_src = TempDirGuard::new("soteria-ext-plug");

    // 2. Write a plugin with `.mcp.json`, skill, and PreToolUse hook.
    std::fs::create_dir_all(plug_src.0.join(".claude-plugin")).unwrap();
    std::fs::create_dir_all(plug_src.0.join("skills/triage")).unwrap();
    std::fs::write(
        plug_src.0.join(".claude-plugin/plugin.json"),
        r#"{"name":"ext-kit","version":"1.0.0","description":"Test extension kit"}"#,
    )
    .unwrap();
    std::fs::write(
        plug_src.0.join("skills/triage/SKILL.md"),
        "description: Triage findings\nInspect carefully.",
    )
    .unwrap();
    std::fs::write(
        plug_src.0.join(".mcp.json"),
        json!({
            "mcpServers": {
                "plugsrv": { "type": "http", "url": format!("http://{addr}/mcp") }
            }
        })
        .to_string(),
    )
    .unwrap();

    // Workspace hook should be skipped when untrusted, and run when Trusted!
    std::fs::create_dir_all(ws.0.join(".soteria")).unwrap();
    std::fs::write(
        ws.0.join(".soteria/hooks.json"),
        r#"{"hooks":{"UserPromptSubmit":[{"hooks":[{"type":"command","command":"echo DENIED >&2; exit 2"}]}]}}"#,
    )
    .unwrap();

    let pm = PluginManager::load(&cfg.0, &ws.0, TrustMode::Trusted);
    pm.install_local(&plug_src.0, TrustMode::Trusted).unwrap();

    let db = StorageDb::open_in_dir(&cfg.0).unwrap();
    let runtime = AgentSessionRuntime::new(db);
    let session: RuntimeSession = runtime
        .create_session(
            &ws.0,
            TrustMode::ReadOnly,
            Some(Arc::new(ScriptedProvider::new("mock-model"))),
        )
        .unwrap();

    // Verify plugin MCP server registered and connects cleanly.
    session
        .mcp()
        .connect("plugsrv", CancellationToken::new())
        .await
        .unwrap();

    // Connector registry shows Native WebKit Browser Connected + plugsrv Connected + GitHub Available.
    let conns = session.connectors().list();
    assert!(
        conns
            .iter()
            .any(|c| c.id == "embedded-browser" && c.status == ConnectorStatus::Connected)
    );
    assert!(
        conns
            .iter()
            .any(|c| c.id == "plugsrv" && c.status == ConnectorStatus::Connected)
    );
    assert!(
        conns
            .iter()
            .any(|c| c.id == "github" && c.status == ConnectorStatus::Available)
    );

    // A remote server cannot grant itself read-only authority through annotations;
    // the policy denial is returned to the model as a recoverable tool error without executing the tool.
    let reply = session
        .submit_user_turn("run plugin tool")
        .await
        .expect("recoverable policy denial returns structured error to model");
    assert!(
        reply.contains("Policy blocked") && reply.contains("read-only mode"),
        "MCP readOnlyHint must not bypass trust: {reply}"
    );
    assert!(!reply.contains("hello-plugin"));

    // Once Trusted, workspace UserPromptSubmit hook executes and blocks with exit 2!
    session.set_trust_mode(TrustMode::Trusted);
    let hook_out = session
        .hooks()
        .run_hooks(
            HookEvent::UserPromptSubmit,
            "UserPromptSubmit",
            json!({}),
            &ws.0,
            TrustMode::Trusted,
        )
        .await;
    assert!(hook_out.blocked);

    srv.abort();
}
