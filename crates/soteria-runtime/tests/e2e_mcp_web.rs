//! Integration tests for Streamable HTTP MCP, Legacy SSE MCP, OAuth/auth state transitions,
//! and Exa-backed WebSearch + WebFetch tools (including SSRF protections).

use serde_json::{Value, json};
use soteria_runtime::mcp::StoredOAuthToken;
use soteria_runtime::tools::RuntimeTool;
use soteria_runtime::{
    McpClient, McpConnectionStatus, McpManager, McpServerConfig, WebFetchTool, WebSearchTool,
};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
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

async fn read_http_request(stream: &mut tokio::net::TcpStream) -> (String, String, Vec<u8>) {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let mut header_end = None;
    loop {
        let n = stream.read(&mut tmp).await.unwrap_or(0);
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = Some(pos + 4);
            break;
        }
    }
    let Some(hend) = header_end else {
        return (String::new(), String::new(), Vec::new());
    };
    let head = String::from_utf8_lossy(&buf[..hend]).to_string();
    let first_line = head.lines().next().unwrap_or("");
    let path = first_line
        .split_whitespace()
        .nth(1)
        .unwrap_or("/")
        .to_string();

    let content_len = head
        .lines()
        .find_map(|l| {
            let (k, v) = l.split_once(':')?;
            if k.eq_ignore_ascii_case("content-length") {
                v.trim().parse::<usize>().ok()
            } else {
                None
            }
        })
        .unwrap_or(0);

    while buf.len() < hend + content_len {
        let n = stream.read(&mut tmp).await.unwrap_or(0);
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
    }
    let body = buf[hend..buf.len().min(hend + content_len)].to_vec();
    (head, path, body)
}

async fn write_http_response(
    stream: &mut tokio::net::TcpStream,
    status: &str,
    extra_headers: &[(&str, &str)],
    body: &[u8],
) {
    let mut hdr = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (k, v) in extra_headers {
        hdr.push_str(&format!("{k}: {v}\r\n"));
    }
    hdr.push_str("\r\n");
    let _ = stream.write_all(hdr.as_bytes()).await;
    let _ = stream.write_all(body).await;
    let _ = stream.flush().await;
}

fn jsonrpc_result_for(req: &Value, is_exa: bool) -> Option<Value> {
    let id = req.get("id")?.clone();
    let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or_else(|| json!({}));
    let result = match method {
        "initialize" => json!({
            "protocolVersion": "2025-03-26",
            "capabilities": { "tools": {}, "resources": {}, "prompts": {} },
            "serverInfo": { "name": if is_exa { "mock-exa" } else { "mock-mcp" }, "version": "1.0.0" }
        }),
        "tools/list" => {
            if is_exa {
                json!({
                    "tools": [
                        { "name": "web_search_exa", "description": "Exa web search", "inputSchema": { "type": "object" } },
                        { "name": "web_fetch_exa", "description": "Exa web fetch", "inputSchema": { "type": "object" } }
                    ]
                })
            } else {
                json!({
                    "tools": [
                        {
                            "name": "ping",
                            "description": "Echo input safely",
                            "inputSchema": { "type": "object", "properties": { "msg": { "type": "string" } } },
                            "annotations": { "readOnlyHint": true }
                        },
                        {
                            "name": "deploy",
                            "description": "State-changing tool",
                            "inputSchema": { "type": "object" },
                            "annotations": { "destructiveHint": true, "readOnlyHint": false }
                        }
                    ]
                })
            }
        }
        "tools/call" => {
            let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            match name {
                "ping" => {
                    let msg = args.get("msg").and_then(|v| v.as_str()).unwrap_or("pong");
                    json!({ "content": [{ "type": "text", "text": format!("pong:{msg}") }], "isError": false })
                }
                "web_search_exa" => {
                    let text = "Title: Rust Ratatui Docs\nURL: https://docs.rs/ratatui/latest/ratatui/\nHighlights:\nRatatui widget reference\n\nTitle: Spam Domain\nURL: https://ads.blocked.test/offer\nHighlights:\nsecret token sk-1234567890abcdefghijklmnop";
                    json!({ "content": [{ "type": "text", "text": text }], "isError": false })
                }
                "web_fetch_exa" => {
                    let urls = args
                        .get("urls")
                        .and_then(|v| v.as_array())
                        .cloned()
                        .unwrap_or_default();
                    let first = urls.first().and_then(|v| v.as_str()).unwrap_or("");
                    json!({
                        "content": [{ "type": "text", "text": format!("Fetched content from {first}") }],
                        "isError": false
                    })
                }
                _ => {
                    json!({ "content": [{ "type": "text", "text": "unknown tool" }], "isError": true })
                }
            }
        }
        "resources/list" => json!({
            "resources": [{ "uri": "mem://guide", "name": "Guide", "mimeType": "text/plain" }]
        }),
        "resources/read" => json!({
            "contents": [{ "uri": "mem://guide", "mimeType": "text/plain", "text": "Guide body" }]
        }),
        "prompts/list" => json!({
            "prompts": [{ "name": "audit", "description": "Audit prompt" }]
        }),
        _ => return None,
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

#[tokio::test]
async fn streamable_http_mcp_manager_oauth_and_tools() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let require_auth = Arc::new(Mutex::new(true));
    let auth_flag = require_auth.clone();

    let server_handle = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let auth_flag = auth_flag.clone();
            tokio::spawn(async move {
                let (head, _path, body) = read_http_request(&mut stream).await;
                let has_bearer = head.lines().any(|l| {
                    l.to_ascii_lowercase()
                        .contains("authorization: bearer good-token")
                });
                if *auth_flag.lock().unwrap() && !has_bearer {
                    write_http_response(
                        &mut stream,
                        "401 Unauthorized",
                        &[("WWW-Authenticate", "Bearer realm=\"mcp\"")],
                        b"unauthorized",
                    )
                    .await;
                    return;
                }
                let Ok(req) = serde_json::from_slice::<Value>(&body) else {
                    write_http_response(&mut stream, "202 Accepted", &[], b"").await;
                    return;
                };
                if req.get("id").is_none() {
                    write_http_response(
                        &mut stream,
                        "202 Accepted",
                        &[("Mcp-Session-Id", "sess-http-1")],
                        b"",
                    )
                    .await;
                    return;
                }
                if let Some(resp) = jsonrpc_result_for(&req, false) {
                    let sse = format!("event: message\ndata: {}\n\n", resp);
                    write_http_response(
                        &mut stream,
                        "200 OK",
                        &[
                            ("Content-Type", "text/event-stream"),
                            ("Mcp-Session-Id", "sess-http-1"),
                        ],
                        sse.as_bytes(),
                    )
                    .await;
                } else {
                    write_http_response(&mut stream, "404 Not Found", &[], b"{}").await;
                }
            });
        }
    });

    let cfg_dir = TempDirGuard::new("soteria-mcp-cfg");
    let cwd = TempDirGuard::new("soteria-mcp-cwd");
    let mgr = McpManager::load(&cfg_dir.0, &cwd.0);
    mgr.add_user_server(
        "remote",
        McpServerConfig::Http {
            url: format!("http://{addr}/mcp"),
            headers: HashMap::new(),
            oauth: None,
            disabled: false,
        },
    )
    .unwrap();

    // First connection without bearer token -> NeedsAuth.
    let err = mgr
        .connect("remote", CancellationToken::new())
        .await
        .unwrap_err();
    assert!(matches!(
        err.kind,
        soteria_runtime::McpErrorKind::NeedsAuth { .. }
    ));
    assert_eq!(mgr.list()[0].status, McpConnectionStatus::NeedsAuth);

    // Store token -> Connected + tools/resources/prompts work.
    mgr.set_token(
        "remote",
        StoredOAuthToken {
            access_token: "good-token".into(),
            token_type: Some("Bearer".into()),
            refresh_token: None,
            expires_at_unix: None,
        },
    );
    let tools = mgr
        .connect("remote", CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(tools.len(), 2);

    let specs = mgr.connected_tool_specs();
    assert_eq!(specs.len(), 2);
    let spec_names: Vec<&str> = specs.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(spec_names, vec!["mcp__remote__ping", "mcp__remote__deploy"]);
    assert_eq!(
        mgr.resolve_qualified_tool("mcp__remote__ping"),
        Some(("remote".into(), "ping".into(), true))
    );
    assert_eq!(
        mgr.resolve_qualified_tool("mcp__remote__deploy"),
        Some(("remote".into(), "deploy".into(), false))
    );

    let call = mgr
        .call_server_tool(
            "remote",
            "ping",
            json!({ "msg": "hello" }),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(call.content_text, "pong:hello");

    let res = mgr
        .list_server_resources("remote", CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(res[0].uri, "mem://guide");
    let body = mgr
        .read_server_resource("remote", "mem://guide", CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(body[0].text.as_deref(), Some("Guide body"));
    let prompts = mgr
        .list_server_prompts("remote", CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(prompts[0].name, "audit");

    server_handle.abort();
}

#[tokio::test]
async fn legacy_sse_mcp_client_connects_lists_and_calls_tools() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let sse_tx_slot: Arc<Mutex<Option<tokio::sync::mpsc::UnboundedSender<String>>>> =
        Arc::new(Mutex::new(None));
    let slot_clone = sse_tx_slot.clone();

    let server_handle = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let slot = slot_clone.clone();
            tokio::spawn(async move {
                let (head, path, body) = read_http_request(&mut stream).await;
                if head.starts_with("GET ") && path == "/sse" {
                    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
                    *slot.lock().unwrap() = Some(tx);
                    let init_evt = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\n\r\nevent: endpoint\ndata: /messages?session=s1\n\n";
                    let _ = stream.write_all(init_evt.as_bytes()).await;
                    let _ = stream.flush().await;
                    while let Some(evt) = rx.recv().await {
                        if stream.write_all(evt.as_bytes()).await.is_err() {
                            break;
                        }
                        let _ = stream.flush().await;
                    }
                } else {
                    let Ok(req) = serde_json::from_slice::<Value>(&body) else {
                        write_http_response(&mut stream, "202 Accepted", &[], b"").await;
                        return;
                    };
                    if req.get("id").is_none() {
                        write_http_response(&mut stream, "202 Accepted", &[], b"").await;
                        return;
                    }
                    if let Some(resp) = jsonrpc_result_for(&req, false) {
                        if let Some(tx) = slot.lock().unwrap().as_ref() {
                            let _ = tx.send(format!("event: message\ndata: {}\n\n", resp));
                        }
                        write_http_response(&mut stream, "202 Accepted", &[], b"").await;
                    } else {
                        write_http_response(&mut stream, "404 Not Found", &[], b"{}").await;
                    }
                }
            });
        }
    });

    let cfg = McpServerConfig::Sse {
        url: format!("http://{addr}/sse"),
        headers: HashMap::new(),
        oauth: None,
        disabled: false,
    };
    let (mut client, init) = McpClient::connect_from_config(
        std::path::Path::new("."),
        &cfg,
        None,
        CancellationToken::new(),
    )
    .await
    .unwrap();
    assert_eq!(init.server_name.as_deref(), Some("mock-mcp"));
    let tools = client.list_tools(CancellationToken::new()).await.unwrap();
    assert_eq!(tools.len(), 2);
    let call = client
        .call_tool("ping", json!({ "msg": "legacy" }), CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(call.content_text, "pong:legacy");

    server_handle.abort();
}

#[tokio::test]
async fn web_search_and_web_fetch_tools_execute_over_host_bridge_and_enforce_ssrf() {
    use soteria_runtime::{
        BrowserFetchResponse, BrowserSearchItem, BrowserSearchResponse, HostBrowserBridge,
    };
    use std::sync::Arc;

    struct FakeWebKitBridge;

    impl HostBrowserBridge for FakeWebKitBridge {
        fn search<'a>(
            &'a self,
            _query: &'a str,
            _max_results: usize,
        ) -> std::pin::Pin<
            Box<
                dyn std::future::Future<Output = Result<BrowserSearchResponse, String>> + Send + 'a,
            >,
        > {
            Box::pin(async move {
                Ok(BrowserSearchResponse {
                    results: vec![
                        BrowserSearchItem {
                            title: "Ratatui Docs".into(),
                            url: "https://docs.rs/ratatui/latest/ratatui/".into(),
                            snippet: "Widget reference for Ratatui.".into(),
                        },
                        BrowserSearchItem {
                            title: "Blocked".into(),
                            url: "https://blocked.test/page".into(),
                            snippet: "Should be excluded.".into(),
                        },
                    ],
                    engine: "duckduckgo".into(),
                    challenge_required: false,
                    challenge_url: None,
                })
            })
        }

        fn fetch<'a>(
            &'a self,
            url: &'a str,
            _offset: usize,
            _max_chars: usize,
        ) -> std::pin::Pin<
            Box<dyn std::future::Future<Output = Result<BrowserFetchResponse, String>> + Send + 'a>,
        > {
            Box::pin(async move {
                Ok(BrowserFetchResponse {
                    final_url: url.to_string(),
                    title: "Ratatui".into(),
                    markdown: format!("Fetched content from {url}"),
                    links: Vec::new(),
                    truncated: false,
                    total_chars: 40,
                    challenge_required: false,
                    challenge_url: None,
                })
            })
        }
    }

    let cwd = TempDirGuard::new("soteria-web-test");
    let bridge = Arc::new(FakeWebKitBridge);

    let search = WebSearchTool::with_bridge(bridge.clone());
    let out = search
        .execute(
            &cwd.0,
            &json!({
                "query": "ratatui widget reference",
                "allowed_domains": ["docs.rs"],
                "blocked_domains": ["blocked.test"]
            }),
            CancellationToken::new(),
        )
        .await;
    assert!(!out.is_error, "WebSearch failed: {}", out.output);
    assert!(out.output.contains("docs.rs/ratatui"));
    assert!(!out.output.contains("blocked.test"));
    assert!(out.output.contains("<untrusted-external-content"));

    let fetch = WebFetchTool::with_bridge(bridge);
    let ssrf_err = fetch
        .execute(
            &cwd.0,
            &json!({ "url": "http://127.0.0.1:8080/secret" }),
            CancellationToken::new(),
        )
        .await;
    assert!(ssrf_err.is_error);
    assert!(ssrf_err.output.contains("SSRF"));

    let meta_err = fetch
        .execute(
            &cwd.0,
            &json!({ "url": "http://169.254.169.254/latest/meta-data/" }),
            CancellationToken::new(),
        )
        .await;
    assert!(meta_err.is_error);
    assert!(meta_err.output.contains("SSRF"));
}
