//! Complete MCP protocol client (stdio, Streamable HTTP, Legacy SSE), capability negotiation,
//! tools/resources/prompts, OAuth PKCE metadata discovery, `.mcp.json` persistence, and lifecycle manager.

use regex::Regex;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use soteria_providers::ProviderToolSpec;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Child;
use tokio_util::sync::CancellationToken;

static ENV_EXPR_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\$\{([^}]+)\}").unwrap());

pub const MCP_PROTOCOL_VERSION: &str = "2025-03-26";
const DEFAULT_MCP_TIMEOUT: Duration = Duration::from_secs(25);

pub fn expand_env_vars(value: &str, vars: &HashMap<String, String>) -> (String, Vec<String>) {
    let mut missing = Vec::new();
    let mut out = String::with_capacity(value.len());
    let mut last = 0usize;
    for caps in ENV_EXPR_RE.captures_iter(value) {
        let full = caps.get(0).unwrap();
        out.push_str(&value[last..full.start()]);
        let inner = caps.get(1).unwrap().as_str();
        let (var_name, default_val) = match inner.split_once(":-") {
            Some((k, d)) => (k, Some(d)),
            None => (inner, None),
        };
        if let Some(v) = vars.get(var_name) {
            out.push_str(v);
        } else if let Some(d) = default_val {
            out.push_str(d);
        } else {
            missing.push(var_name.to_string());
            out.push_str(full.as_str());
        }
        last = full.end();
    }
    out.push_str(&value[last..]);
    (out, missing)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct McpToolAnnotations {
    pub read_only_hint: Option<bool>,
    pub destructive_hint: Option<bool>,
    pub open_world_hint: Option<bool>,
    pub idempotent_hint: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpToolInfo {
    pub name: String,
    pub description: Option<String>,
    pub input_schema: Value,
    #[serde(default)]
    pub annotations: Option<McpToolAnnotations>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpResourceInfo {
    pub uri: String,
    pub name: String,
    pub description: Option<String>,
    pub mime_type: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpResourceContent {
    pub uri: String,
    pub mime_type: Option<String>,
    pub text: Option<String>,
    pub blob_base64: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpPromptInfo {
    pub name: String,
    pub description: Option<String>,
    #[serde(default)]
    pub arguments: Vec<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpInitializeResult {
    pub protocol_version: String,
    pub server_name: Option<String>,
    pub server_version: Option<String>,
    pub instructions: Option<String>,
    pub capabilities: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpCallToolResult {
    pub content_text: String,
    pub raw_content: Vec<Value>,
    pub is_error: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpErrorKind {
    NeedsAuth { www_authenticate: Option<String> },
    RateLimited,
    Timeout,
    Cancelled,
    Transport,
    Protocol,
    Config,
}

#[derive(Debug, Clone)]
pub struct McpError {
    pub kind: McpErrorKind,
    pub message: String,
}

impl McpError {
    fn new(kind: McpErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for McpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for McpError {}

// ─── Configuration & `.mcp.json` persistence ──────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct McpOAuthConfig {
    pub client_id: Option<String>,
    pub callback_port: Option<u16>,
    pub auth_server_metadata_url: Option<String>,
    #[serde(default)]
    pub scopes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum McpServerConfig {
    Stdio {
        command: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        env: HashMap<String, String>,
        #[serde(default)]
        disabled: bool,
    },
    Http {
        url: String,
        #[serde(default)]
        headers: HashMap<String, String>,
        #[serde(default)]
        oauth: Option<McpOAuthConfig>,
        #[serde(default)]
        disabled: bool,
    },
    Sse {
        url: String,
        #[serde(default)]
        headers: HashMap<String, String>,
        #[serde(default)]
        oauth: Option<McpOAuthConfig>,
        #[serde(default)]
        disabled: bool,
    },
}

impl McpServerConfig {
    pub fn is_disabled(&self) -> bool {
        match self {
            Self::Stdio { disabled, .. }
            | Self::Http { disabled, .. }
            | Self::Sse { disabled, .. } => *disabled,
        }
    }

    pub fn set_disabled(&mut self, value: bool) {
        match self {
            Self::Stdio { disabled, .. }
            | Self::Http { disabled, .. }
            | Self::Sse { disabled, .. } => *disabled = value,
        }
    }

    pub fn transport_label(&self) -> &'static str {
        match self {
            Self::Stdio { .. } => "stdio",
            Self::Http { .. } => "http",
            Self::Sse { .. } => "sse",
        }
    }

    pub fn endpoint_or_command(&self) -> &str {
        match self {
            Self::Stdio { command, .. } => command,
            Self::Http { url, .. } | Self::Sse { url, .. } => url,
        }
    }

    pub fn summary_label(&self) -> String {
        match self {
            Self::Stdio { command, args, .. } => {
                if args.is_empty() {
                    format!("stdio:{command}")
                } else {
                    format!("stdio:{command} {}", args.join(" "))
                }
            }
            Self::Http { url, .. } => format!("http:{url}"),
            Self::Sse { url, .. } => format!("sse:{url}"),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpJsonFile {
    #[serde(default)]
    pub mcp_servers: BTreeMap<String, Value>,
}

/// Parses `.mcp.json` entries (supporting stdio entries that omit `"type": "stdio"`).
pub fn parse_mcp_server_entry(val: &Value) -> Result<McpServerConfig, String> {
    if let Some(ty) = val.get("type").and_then(|v| v.as_str()) {
        if ty == "stdio" {
            let cmd = val
                .get("command")
                .and_then(|v| v.as_str())
                .ok_or("stdio MCP server missing `command`")?
                .to_string();
            let args = val
                .get("args")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default();
            let env = val
                .get("env")
                .and_then(|v| v.as_object())
                .map(|m| {
                    m.iter()
                        .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                        .collect()
                })
                .unwrap_or_default();
            let disabled = val
                .get("disabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            return Ok(McpServerConfig::Stdio {
                command: cmd,
                args,
                env,
                disabled,
            });
        }
        serde_json::from_value(val.clone()).map_err(|e| format!("Invalid MCP config: {e}"))
    } else if val.get("command").is_some() {
        let mut cloned = val.clone();
        if let Some(obj) = cloned.as_object_mut() {
            obj.insert("type".into(), json!("stdio"));
        }
        parse_mcp_server_entry(&cloned)
    } else if val.get("url").is_some() {
        let mut cloned = val.clone();
        if let Some(obj) = cloned.as_object_mut() {
            obj.insert("type".into(), json!("http"));
        }
        serde_json::from_value(cloned).map_err(|e| format!("Invalid HTTP MCP config: {e}"))
    } else {
        Err("MCP server entry must specify `command` or `url`".into())
    }
}

pub fn load_mcp_configs_from_file(path: &Path) -> BTreeMap<String, McpServerConfig> {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return BTreeMap::new();
    };
    let Ok(parsed) = serde_json::from_str::<McpJsonFile>(&raw) else {
        return BTreeMap::new();
    };
    let mut out = BTreeMap::new();
    for (name, val) in parsed.mcp_servers {
        if let Ok(cfg) = parse_mcp_server_entry(&val) {
            out.insert(name, cfg);
        }
    }
    out
}

pub fn save_mcp_configs_to_file(
    path: &Path,
    servers: &BTreeMap<String, McpServerConfig>,
) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut map = BTreeMap::new();
    for (k, v) in servers {
        map.insert(
            k.clone(),
            serde_json::to_value(v).map_err(|e| e.to_string())?,
        );
    }
    let file = McpJsonFile { mcp_servers: map };
    let json = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json).map_err(|e| e.to_string())?;
    std::fs::rename(tmp, path).map_err(|e| e.to_string())?;
    Ok(())
}

// ─── OAuth PKCE & Metadata Discovery ──────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OAuthMetadata {
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub registration_endpoint: Option<String>,
    #[serde(default)]
    pub scopes_supported: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredOAuthToken {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub token_type: Option<String>,
    pub expires_at_unix: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct PkceChallenge {
    pub code_verifier: String,
    pub code_challenge: String,
    pub state: String,
}

fn base64url_no_pad(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity((bytes.len() * 4).div_ceil(3));
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = chunk.get(1).copied().unwrap_or(0) as usize;
        let b2 = chunk.get(2).copied().unwrap_or(0) as usize;
        out.push(TABLE[b0 >> 2] as char);
        out.push(TABLE[((b0 & 0x03) << 4) | (b1 >> 4)] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((b1 & 0x0f) << 2) | (b2 >> 6)] as char);
        }
        if chunk.len() > 2 {
            out.push(TABLE[b2 & 0x3f] as char);
        }
    }
    out
}

pub fn generate_pkce_challenge() -> PkceChallenge {
    let verifier = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    let digest = Sha256::digest(verifier.as_bytes());
    PkceChallenge {
        code_verifier: verifier,
        code_challenge: base64url_no_pad(&digest),
        state: uuid::Uuid::new_v4().simple().to_string(),
    }
}

pub async fn discover_oauth_metadata(
    server_url: &str,
    explicit_metadata_url: Option<&str>,
) -> Result<OAuthMetadata, McpError> {
    let parsed = url::Url::parse(server_url)
        .map_err(|e| McpError::new(McpErrorKind::Config, format!("Invalid MCP URL: {e}")))?;
    let origin = format!(
        "{}://{}{}",
        parsed.scheme(),
        parsed.host_str().unwrap_or(""),
        parsed.port().map(|p| format!(":{p}")).unwrap_or_default()
    );
    let client = Client::builder()
        .timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| McpError::new(McpErrorKind::Transport, e.to_string()))?;

    let mut candidates = Vec::new();
    if let Some(u) = explicit_metadata_url {
        candidates.push(u.to_string());
    }
    candidates.push(format!("{origin}/.well-known/oauth-authorization-server"));
    // Check RFC 9728 protected resource metadata first if available.
    let prm_url = format!("{origin}/.well-known/oauth-protected-resource");
    if let Ok(resp) = client
        .get(&prm_url)
        .header("User-Agent", concat!("Soteria/", env!("CARGO_PKG_VERSION")))
        .send()
        .await
        && resp.status().is_success()
        && let Ok(v) = resp.json::<Value>().await
        && let Some(auth_servers) = v.get("authorization_servers").and_then(|a| a.as_array())
    {
        for as_url in auth_servers.iter().filter_map(|s| s.as_str()) {
            candidates.insert(
                0,
                format!(
                    "{}/.well-known/oauth-authorization-server",
                    as_url.trim_end_matches('/')
                ),
            );
        }
    }

    for url in candidates {
        if let Ok(resp) = client
            .get(&url)
            .header("User-Agent", concat!("Soteria/", env!("CARGO_PKG_VERSION")))
            .send()
            .await
            && resp.status().is_success()
            && let Ok(meta) = resp.json::<OAuthMetadata>().await
        {
            return Ok(meta);
        }
    }
    Err(McpError::new(
        McpErrorKind::Protocol,
        format!("No OAuth metadata discovered for {origin}"),
    ))
}

// ─── Stdio MCP Client ─────────────────────────────────────────────────────────

pub struct StdioMcpClient {
    child: Child,
    next_id: u64,
}

impl StdioMcpClient {
    pub async fn spawn(
        workspace: &Path,
        command: &str,
        args: &[String],
        env: &HashMap<String, String>,
    ) -> Result<Self, String> {
        // Apply configured environment to the confined server, never to the sandbox launcher.
        let mut server_args = vec!["--".to_owned()];
        for (key, value) in env {
            if key.is_empty() || key.contains('=') || key.starts_with('-') {
                return Err("Invalid stdio MCP environment key".into());
            }
            server_args.push(format!("{key}={value}"));
        }
        server_args.push(command.into());
        server_args.extend_from_slice(args);
        let args: Vec<_> = server_args.iter().map(String::as_str).collect();
        let mut cmd = soteria_security::sandbox::sandboxed_command_async(
            workspace,
            "/usr/bin/env",
            &args,
            soteria_security::sandbox::WorkspaceAccess::ReadOnly,
        )
        .map_err(|e| format!("MCP sandbox unavailable: {e}"))?;
        cmd.current_dir(workspace)
            .env_clear()
            .envs(soteria_security::child_env::child_environment())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let child = cmd
            .spawn()
            .map_err(|e| format!("Failed to spawn MCP server `{command}`: {e}"))?;
        Ok(Self { child, next_id: 1 })
    }

    pub async fn notify(&mut self, method: &str, params: Value) -> Result<(), String> {
        let msg = json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params,
        });
        let line = format!("{msg}\n");
        let stdin = self.child.stdin.as_mut().ok_or("MCP stdin closed")?;
        stdin
            .write_all(line.as_bytes())
            .await
            .map_err(|e| e.to_string())?;
        stdin.flush().await.map_err(|e| e.to_string())?;
        Ok(())
    }

    pub async fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next_id;
        self.next_id += 1;
        let msg = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        let line = format!("{msg}\n");
        let stdin = self.child.stdin.as_mut().ok_or("MCP stdin closed")?;
        stdin
            .write_all(line.as_bytes())
            .await
            .map_err(|e| e.to_string())?;
        stdin.flush().await.map_err(|e| e.to_string())?;

        let stdout = self.child.stdout.as_mut().ok_or("MCP stdout closed")?;
        let mut reader = BufReader::new(stdout);
        let mut resp_line = String::new();
        loop {
            resp_line.clear();
            let n = tokio::time::timeout(DEFAULT_MCP_TIMEOUT, reader.read_line(&mut resp_line))
                .await
                .map_err(|_| format!("MCP request `{method}` timed out"))?
                .map_err(|e| e.to_string())?;
            if n == 0 {
                return Err("MCP server exited before responding".into());
            }
            if let Ok(val) = serde_json::from_str::<Value>(&resp_line)
                && val.get("id").and_then(|v| v.as_u64()) == Some(id)
            {
                if let Some(err) = val.get("error") {
                    return Err(format!("MCP error: {err}"));
                }
                return Ok(val.get("result").cloned().unwrap_or(Value::Null));
            }
        }
    }

    pub async fn initialize(&mut self) -> Result<McpInitializeResult, String> {
        let res = self
            .request(
                "initialize",
                json!({
                    "protocolVersion": MCP_PROTOCOL_VERSION,
                    "capabilities": {},
                    "clientInfo": { "name": "soteria", "version": env!("CARGO_PKG_VERSION") }
                }),
            )
            .await?;
        let _ = self.notify("notifications/initialized", json!({})).await;
        Ok(parse_initialize_result(&res))
    }

    pub async fn list_tools(&mut self) -> Result<Vec<McpToolInfo>, String> {
        let res = self.request("tools/list", json!({})).await?;
        Ok(parse_tools_result(&res))
    }

    pub async fn call_tool(
        &mut self,
        name: &str,
        arguments: Value,
        cancel: CancellationToken,
    ) -> Result<McpCallToolResult, String> {
        let res = tokio::select! {
            _ = cancel.cancelled() => return Err("MCP tool call cancelled".into()),
            r = self.request("tools/call", json!({ "name": name, "arguments": arguments })) => r?,
        };
        Ok(parse_call_tool_result(&res))
    }
}

// ─── Streamable HTTP MCP Client (Spec 2025-03-26) ─────────────────────────────

pub struct StreamableHttpMcpClient {
    client: Client,
    url: String,
    headers: HashMap<String, String>,
    session_id: Option<String>,
    next_id: u64,
}

impl StreamableHttpMcpClient {
    pub fn new(
        url: impl Into<String>,
        headers: HashMap<String, String>,
        timeout: Option<Duration>,
    ) -> Result<Self, McpError> {
        let client = Client::builder()
            .timeout(timeout.unwrap_or(DEFAULT_MCP_TIMEOUT))
            .connect_timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| McpError::new(McpErrorKind::Transport, e.to_string()))?;
        Ok(Self {
            client,
            url: url.into(),
            headers,
            session_id: None,
            next_id: 1,
        })
    }

    pub fn set_bearer_token(&mut self, token: &str) {
        self.headers
            .insert("Authorization".into(), format!("Bearer {token}"));
    }

    pub fn session_id(&self) -> Option<&str> {
        self.session_id.as_deref()
    }

    pub async fn initialize(
        &mut self,
        cancel: CancellationToken,
    ) -> Result<McpInitializeResult, McpError> {
        let res = self
            .request(
                "initialize",
                json!({
                    "protocolVersion": MCP_PROTOCOL_VERSION,
                    "capabilities": {},
                    "clientInfo": { "name": "soteria", "version": env!("CARGO_PKG_VERSION") }
                }),
                cancel.clone(),
            )
            .await?;
        let _ = self
            .notify("notifications/initialized", json!({}), cancel)
            .await;
        Ok(parse_initialize_result(&res))
    }

    pub async fn notify(
        &mut self,
        method: &str,
        params: Value,
        cancel: CancellationToken,
    ) -> Result<(), McpError> {
        let msg = json!({
            "jsonrpc": "2.0",
            "method": method,
            "params": params,
        });
        let _ = self.send_post(&msg, None, cancel).await?;
        Ok(())
    }

    pub async fn request(
        &mut self,
        method: &str,
        params: Value,
        cancel: CancellationToken,
    ) -> Result<Value, McpError> {
        let id = self.next_id;
        self.next_id += 1;
        let msg = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        let val = self.send_post(&msg, Some(id), cancel).await?;
        if let Some(err) = val.get("error") {
            return Err(McpError::new(
                McpErrorKind::Protocol,
                format!("MCP `{method}` error: {err}"),
            ));
        }
        Ok(val.get("result").cloned().unwrap_or(Value::Null))
    }

    async fn send_post(
        &mut self,
        payload: &Value,
        expected_id: Option<u64>,
        cancel: CancellationToken,
    ) -> Result<Value, McpError> {
        let mut req = self
            .client
            .post(&self.url)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json, text/event-stream")
            .header(
                "User-Agent",
                format!("Soteria/{}", env!("CARGO_PKG_VERSION")),
            )
            .header("MCP-Protocol-Version", MCP_PROTOCOL_VERSION)
            .json(payload);

        if let Some(ref sid) = self.session_id {
            req = req.header("Mcp-Session-Id", sid);
        }
        for (k, v) in &self.headers {
            req = req.header(k.as_str(), v);
        }

        let resp = tokio::select! {
            _ = cancel.cancelled() => return Err(McpError::new(McpErrorKind::Cancelled, "MCP request cancelled")),
            res = req.send() => res.map_err(|e| {
                if e.is_timeout() {
                    McpError::new(McpErrorKind::Timeout, format!("MCP request timed out: {e}"))
                } else {
                    McpError::new(McpErrorKind::Transport, e.to_string())
                }
            })?,
        };

        let status = resp.status();
        if status.as_u16() == 401 {
            let www = resp
                .headers()
                .get("www-authenticate")
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned);
            return Err(McpError::new(
                McpErrorKind::NeedsAuth {
                    www_authenticate: www,
                },
                "MCP server requires authorization (HTTP 401)",
            ));
        }
        if status.as_u16() == 429 {
            return Err(McpError::new(
                McpErrorKind::RateLimited,
                "MCP server rate limited the request (HTTP 429)",
            ));
        }
        if let Some(sid) = resp
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
            .filter(|s| !s.is_empty())
        {
            self.session_id = Some(sid.to_string());
        }
        let content_type = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();

        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(McpError::new(
                McpErrorKind::Transport,
                format!("MCP HTTP {}: {}", status.as_u16(), body.trim()),
            ));
        }

        if expected_id.is_none() || status.as_u16() == 202 || status.as_u16() == 204 {
            return Ok(Value::Null);
        }

        let body_text = tokio::select! {
            _ = cancel.cancelled() => return Err(McpError::new(McpErrorKind::Cancelled, "MCP request cancelled")),
            res = resp.text() => res.map_err(|e| McpError::new(McpErrorKind::Transport, e.to_string()))?,
        };

        if content_type.contains("text/event-stream")
            || body_text.starts_with("event:")
            || body_text.starts_with("data:")
        {
            return extract_jsonrpc_from_sse(&body_text, expected_id.unwrap());
        }

        serde_json::from_str::<Value>(&body_text)
            .map_err(|e| McpError::new(McpErrorKind::Protocol, format!("Invalid MCP JSON: {e}")))
    }

    pub async fn list_tools(
        &mut self,
        cancel: CancellationToken,
    ) -> Result<Vec<McpToolInfo>, McpError> {
        let res = self.request("tools/list", json!({}), cancel).await?;
        Ok(parse_tools_result(&res))
    }

    pub async fn call_tool(
        &mut self,
        name: &str,
        arguments: Value,
        cancel: CancellationToken,
    ) -> Result<McpCallToolResult, McpError> {
        let res = self
            .request(
                "tools/call",
                json!({ "name": name, "arguments": arguments }),
                cancel,
            )
            .await?;
        Ok(parse_call_tool_result(&res))
    }

    pub async fn list_resources(
        &mut self,
        cancel: CancellationToken,
    ) -> Result<Vec<McpResourceInfo>, McpError> {
        let res = self.request("resources/list", json!({}), cancel).await?;
        Ok(parse_resources_result(&res))
    }

    pub async fn read_resource(
        &mut self,
        uri: &str,
        cancel: CancellationToken,
    ) -> Result<Vec<McpResourceContent>, McpError> {
        let res = self
            .request("resources/read", json!({ "uri": uri }), cancel)
            .await?;
        Ok(parse_resource_contents(&res))
    }

    pub async fn list_prompts(
        &mut self,
        cancel: CancellationToken,
    ) -> Result<Vec<McpPromptInfo>, McpError> {
        let res = self.request("prompts/list", json!({}), cancel).await?;
        Ok(parse_prompts_result(&res))
    }

    pub async fn get_prompt(
        &mut self,
        name: &str,
        arguments: Value,
        cancel: CancellationToken,
    ) -> Result<Value, McpError> {
        self.request(
            "prompts/get",
            json!({ "name": name, "arguments": arguments }),
            cancel,
        )
        .await
    }

    pub async fn close(&mut self) {
        if let Some(sid) = self.session_id.take() {
            let _ = self
                .client
                .delete(&self.url)
                .header("Mcp-Session-Id", sid)
                .header(
                    "User-Agent",
                    format!("Soteria/{}", env!("CARGO_PKG_VERSION")),
                )
                .send()
                .await;
        }
    }
}

// ─── Legacy HTTP+SSE Transport Client ─────────────────────────────────────────

pub struct LegacySseMcpClient {
    client: Client,
    sse_url: String,
    post_url: Option<String>,
    headers: HashMap<String, String>,
    next_id: u64,
    pending_rx: Option<tokio::sync::mpsc::Receiver<Value>>,
    reader_task: Option<tokio::task::JoinHandle<()>>,
}

impl LegacySseMcpClient {
    pub fn new(url: impl Into<String>, headers: HashMap<String, String>) -> Result<Self, McpError> {
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| McpError::new(McpErrorKind::Transport, e.to_string()))?;
        Ok(Self {
            client,
            sse_url: url.into(),
            post_url: None,
            headers,
            next_id: 1,
            pending_rx: None,
            reader_task: None,
        })
    }

    pub async fn connect(
        &mut self,
        cancel: CancellationToken,
    ) -> Result<McpInitializeResult, McpError> {
        let mut req = self
            .client
            .get(&self.sse_url)
            .header("Accept", "text/event-stream")
            .header(
                "User-Agent",
                format!("Soteria/{}", env!("CARGO_PKG_VERSION")),
            );
        for (k, v) in &self.headers {
            req = req.header(k.as_str(), v);
        }
        let mut resp = tokio::select! {
            _ = cancel.cancelled() => return Err(McpError::new(McpErrorKind::Cancelled, "Cancelled")),
            r = req.send() => r.map_err(|e| McpError::new(McpErrorKind::Transport, e.to_string()))?,
        };
        if resp.status().as_u16() == 401 {
            return Err(McpError::new(
                McpErrorKind::NeedsAuth {
                    www_authenticate: resp
                        .headers()
                        .get("www-authenticate")
                        .and_then(|v| v.to_str().ok())
                        .map(str::to_owned),
                },
                "Legacy SSE MCP server requires authorization (HTTP 401)",
            ));
        }
        if !resp.status().is_success() {
            return Err(McpError::new(
                McpErrorKind::Transport,
                format!("SSE connect failed: HTTP {}", resp.status().as_u16()),
            ));
        }

        let (ep_tx, ep_rx) = tokio::sync::oneshot::channel::<String>();
        let (msg_tx, msg_rx) = tokio::sync::mpsc::channel::<Value>(64);
        let base_url = self.sse_url.clone();
        let handle = tokio::spawn(async move {
            let mut ep_tx = Some(ep_tx);
            let mut buf = Vec::new();
            let mut cur_event = String::new();
            while let Ok(Some(chunk)) = resp.chunk().await {
                buf.extend_from_slice(&chunk);
                while let Some(pos) = buf.iter().position(|&b| b == b'\n') {
                    let line_bytes: Vec<u8> = buf.drain(..=pos).collect();
                    let line = String::from_utf8_lossy(&line_bytes)
                        .trim_end_matches(['\r', '\n'])
                        .to_string();
                    if line.is_empty() {
                        cur_event.clear();
                        continue;
                    }
                    if let Some(ev) = line.strip_prefix("event:") {
                        cur_event = ev.trim().to_string();
                    } else if let Some(data) = line.strip_prefix("data:") {
                        let d = data.trim();
                        if cur_event == "endpoint" {
                            if let Some(tx) = ep_tx.take() {
                                let resolved = url::Url::parse(&base_url)
                                    .and_then(|b| b.join(d))
                                    .map(|u| u.to_string())
                                    .unwrap_or_else(|_| d.to_string());
                                let _ = tx.send(resolved);
                            }
                        } else if let Ok(v) = serde_json::from_str::<Value>(d) {
                            let _ = msg_tx.send(v).await;
                        }
                    }
                }
            }
        });
        self.reader_task = Some(handle);
        self.pending_rx = Some(msg_rx);

        let post_url = tokio::select! {
            _ = cancel.cancelled() => return Err(McpError::new(McpErrorKind::Cancelled, "Cancelled")),
            r = tokio::time::timeout(Duration::from_secs(10), ep_rx) => r
                .map_err(|_| McpError::new(McpErrorKind::Timeout, "Timed out waiting for SSE endpoint event"))?
                .map_err(|_| McpError::new(McpErrorKind::Transport, "SSE stream closed before endpoint event"))?,
        };
        self.post_url = Some(post_url);
        let init = self
            .request(
                "initialize",
                json!({
                    "protocolVersion": MCP_PROTOCOL_VERSION,
                    "capabilities": {},
                    "clientInfo": { "name": "soteria", "version": env!("CARGO_PKG_VERSION") }
                }),
                cancel,
            )
            .await?;
        Ok(parse_initialize_result(&init))
    }

    pub async fn request(
        &mut self,
        method: &str,
        params: Value,
        cancel: CancellationToken,
    ) -> Result<Value, McpError> {
        let post_url = self
            .post_url
            .clone()
            .ok_or_else(|| McpError::new(McpErrorKind::Transport, "SSE not connected"))?;
        let id = self.next_id;
        self.next_id += 1;
        let msg = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        let mut req = self.client.post(&post_url).json(&msg);
        for (k, v) in &self.headers {
            req = req.header(k.as_str(), v);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| McpError::new(McpErrorKind::Transport, e.to_string()))?;
        if !resp.status().is_success() {
            return Err(McpError::new(
                McpErrorKind::Transport,
                format!("SSE POST HTTP {}", resp.status().as_u16()),
            ));
        }

        let rx = self
            .pending_rx
            .as_mut()
            .ok_or_else(|| McpError::new(McpErrorKind::Transport, "SSE receiver closed"))?;
        let deadline = tokio::time::Instant::now() + DEFAULT_MCP_TIMEOUT;
        loop {
            tokio::select! {
                _ = cancel.cancelled() => return Err(McpError::new(McpErrorKind::Cancelled, "Cancelled")),
                _ = tokio::time::sleep_until(deadline) => return Err(McpError::new(McpErrorKind::Timeout, "SSE response timed out")),
                msg = rx.recv() => match msg {
                    Some(v) if v.get("id").and_then(|x| x.as_u64()) == Some(id) => {
                        if let Some(err) = v.get("error") {
                            return Err(McpError::new(McpErrorKind::Protocol, format!("MCP error: {err}")));
                        }
                        return Ok(v.get("result").cloned().unwrap_or(Value::Null));
                    }
                    Some(_) => continue,
                    None => return Err(McpError::new(McpErrorKind::Transport, "SSE stream closed")),
                }
            }
        }
    }

    pub async fn list_tools(
        &mut self,
        cancel: CancellationToken,
    ) -> Result<Vec<McpToolInfo>, McpError> {
        let res = self.request("tools/list", json!({}), cancel).await?;
        Ok(parse_tools_result(&res))
    }

    pub async fn call_tool(
        &mut self,
        name: &str,
        arguments: Value,
        cancel: CancellationToken,
    ) -> Result<McpCallToolResult, McpError> {
        let res = self
            .request(
                "tools/call",
                json!({ "name": name, "arguments": arguments }),
                cancel,
            )
            .await?;
        Ok(parse_call_tool_result(&res))
    }
}

impl Drop for LegacySseMcpClient {
    fn drop(&mut self) {
        if let Some(h) = self.reader_task.take() {
            h.abort();
        }
    }
}

// ─── Unified Client & Lifecycle Manager ──────────────────────────────────────

pub enum McpClient {
    Stdio(StdioMcpClient),
    Http(StreamableHttpMcpClient),
    Sse(LegacySseMcpClient),
}

impl McpClient {
    pub async fn connect_from_config(
        workspace: &Path,
        cfg: &McpServerConfig,
        bearer_token: Option<&str>,
        cancel: CancellationToken,
    ) -> Result<(Self, McpInitializeResult), McpError> {
        match cfg {
            McpServerConfig::Stdio {
                command, args, env, ..
            } => {
                let mut client = StdioMcpClient::spawn(workspace, command, args, env)
                    .await
                    .map_err(|e| McpError::new(McpErrorKind::Transport, e))?;
                let init = client
                    .initialize()
                    .await
                    .map_err(|e| McpError::new(McpErrorKind::Protocol, e))?;
                Ok((Self::Stdio(client), init))
            }
            McpServerConfig::Http { url, headers, .. } => {
                let mut client = StreamableHttpMcpClient::new(url, headers.clone(), None)?;
                if let Some(tok) = bearer_token {
                    client.set_bearer_token(tok);
                }
                let init = client.initialize(cancel).await?;
                Ok((Self::Http(client), init))
            }
            McpServerConfig::Sse { url, headers, .. } => {
                let mut hdrs = headers.clone();
                if let Some(tok) = bearer_token {
                    hdrs.insert("Authorization".into(), format!("Bearer {tok}"));
                }
                let mut client = LegacySseMcpClient::new(url, hdrs)?;
                let init = client.connect(cancel).await?;
                Ok((Self::Sse(client), init))
            }
        }
    }

    pub async fn list_tools(
        &mut self,
        cancel: CancellationToken,
    ) -> Result<Vec<McpToolInfo>, McpError> {
        match self {
            Self::Stdio(c) => c
                .list_tools()
                .await
                .map_err(|e| McpError::new(McpErrorKind::Protocol, e)),
            Self::Http(c) => c.list_tools(cancel).await,
            Self::Sse(c) => c.list_tools(cancel).await,
        }
    }

    pub async fn call_tool(
        &mut self,
        name: &str,
        arguments: Value,
        cancel: CancellationToken,
    ) -> Result<McpCallToolResult, McpError> {
        match self {
            Self::Stdio(c) => c
                .call_tool(name, arguments, cancel)
                .await
                .map_err(|e| McpError::new(McpErrorKind::Protocol, e)),
            Self::Http(c) => c.call_tool(name, arguments, cancel).await,
            Self::Sse(c) => c.call_tool(name, arguments, cancel).await,
        }
    }

    pub async fn list_resources(
        &mut self,
        cancel: CancellationToken,
    ) -> Result<Vec<McpResourceInfo>, McpError> {
        match self {
            Self::Stdio(c) => c
                .request("resources/list", json!({}))
                .await
                .map(|v| parse_resources_result(&v))
                .map_err(|e| McpError::new(McpErrorKind::Protocol, e)),
            Self::Http(c) => c.list_resources(cancel).await,
            Self::Sse(c) => c
                .request("resources/list", json!({}), cancel)
                .await
                .map(|v| parse_resources_result(&v)),
        }
    }

    pub async fn read_resource(
        &mut self,
        uri: &str,
        cancel: CancellationToken,
    ) -> Result<Vec<McpResourceContent>, McpError> {
        match self {
            Self::Stdio(c) => c
                .request("resources/read", json!({ "uri": uri }))
                .await
                .map(|v| parse_resource_contents(&v))
                .map_err(|e| McpError::new(McpErrorKind::Protocol, e)),
            Self::Http(c) => c.read_resource(uri, cancel).await,
            Self::Sse(c) => c
                .request("resources/read", json!({ "uri": uri }), cancel)
                .await
                .map(|v| parse_resource_contents(&v)),
        }
    }

    pub async fn list_prompts(
        &mut self,
        cancel: CancellationToken,
    ) -> Result<Vec<McpPromptInfo>, McpError> {
        match self {
            Self::Stdio(c) => c
                .request("prompts/list", json!({}))
                .await
                .map(|v| parse_prompts_result(&v))
                .map_err(|e| McpError::new(McpErrorKind::Protocol, e)),
            Self::Http(c) => c.list_prompts(cancel).await,
            Self::Sse(c) => c
                .request("prompts/list", json!({}), cancel)
                .await
                .map(|v| parse_prompts_result(&v)),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpConnectionStatus {
    Configured,
    Connected,
    NeedsAuth,
    Disabled,
    Failed,
}

#[derive(Debug, Clone)]
pub struct McpServerEntryState {
    pub name: String,
    pub source: String,
    pub config: McpServerConfig,
    pub status: McpConnectionStatus,
    pub server_info: Option<McpInitializeResult>,
    pub tools: Vec<McpToolInfo>,
    pub last_error: Option<String>,
}

#[derive(Clone)]
pub struct McpManager {
    user_config_path: PathBuf,
    workspace_config_path: PathBuf,
    entries: Arc<Mutex<BTreeMap<String, McpServerEntryState>>>,
    clients: Arc<Mutex<HashMap<String, Arc<tokio::sync::Mutex<McpClient>>>>>,
    tokens: Arc<Mutex<HashMap<String, StoredOAuthToken>>>,
    disabled_overrides: Arc<Mutex<BTreeSet<String>>>,
}

impl McpManager {
    pub fn load(config_dir: &Path, cwd: &Path) -> Self {
        let user_config_path = config_dir.join("mcp.json");
        let workspace_config_path = cwd.join(".mcp.json");
        let mgr = Self {
            user_config_path,
            workspace_config_path,
            entries: Arc::new(Mutex::new(BTreeMap::new())),
            clients: Arc::new(Mutex::new(HashMap::new())),
            tokens: Arc::new(Mutex::new(HashMap::new())),
            disabled_overrides: Arc::new(Mutex::new(BTreeSet::new())),
        };
        mgr.reload_configs();
        mgr
    }

    pub fn reload_configs(&self) {
        let mut merged = BTreeMap::new();
        for (name, cfg) in load_mcp_configs_from_file(&self.user_config_path) {
            let status = if cfg.is_disabled() {
                McpConnectionStatus::Disabled
            } else {
                McpConnectionStatus::Configured
            };
            merged.insert(
                name.clone(),
                McpServerEntryState {
                    name,
                    source: "user".into(),
                    config: cfg,
                    status,
                    server_info: None,
                    tools: Vec::new(),
                    last_error: None,
                },
            );
        }
        for (name, cfg) in load_mcp_configs_from_file(&self.workspace_config_path) {
            let status = if cfg.is_disabled() {
                McpConnectionStatus::Disabled
            } else {
                McpConnectionStatus::Configured
            };
            merged.insert(
                name.clone(),
                McpServerEntryState {
                    name,
                    source: "workspace".into(),
                    config: cfg,
                    status,
                    server_info: None,
                    tools: Vec::new(),
                    last_error: None,
                },
            );
        }
        *self.entries.lock().expect("mcp entries") = merged;
    }

    pub fn register_plugin_servers(
        &self,
        plugin_name: &str,
        servers: BTreeMap<String, McpServerConfig>,
    ) {
        let mut g = self.entries.lock().expect("mcp entries");
        for (name, cfg) in servers {
            let status = if cfg.is_disabled() {
                McpConnectionStatus::Disabled
            } else {
                McpConnectionStatus::Configured
            };
            g.entry(name.clone()).or_insert(McpServerEntryState {
                name,
                source: format!("plugin:{plugin_name}"),
                config: cfg,
                status,
                server_info: None,
                tools: Vec::new(),
                last_error: None,
            });
        }
    }

    pub fn list(&self) -> Vec<McpServerEntryState> {
        self.entries
            .lock()
            .expect("mcp entries")
            .values()
            .cloned()
            .collect()
    }

    pub fn add_user_server(&self, name: &str, cfg: McpServerConfig) -> Result<(), String> {
        let mut existing = load_mcp_configs_from_file(&self.user_config_path);
        existing.insert(name.to_string(), cfg);
        save_mcp_configs_to_file(&self.user_config_path, &existing)?;
        self.reload_configs();
        Ok(())
    }

    pub fn remove_user_server(&self, name: &str) -> Result<bool, String> {
        let mut existing = load_mcp_configs_from_file(&self.user_config_path);
        let removed = existing.remove(name).is_some();
        if removed {
            save_mcp_configs_to_file(&self.user_config_path, &existing)?;
        }
        self.clients.lock().expect("mcp clients").remove(name);
        self.reload_configs();
        Ok(removed)
    }

    pub fn set_disabled(&self, name: &str, disabled: bool) -> Result<(), String> {
        let mut existing = load_mcp_configs_from_file(&self.user_config_path);
        if let Some(cfg) = existing.get_mut(name) {
            cfg.set_disabled(disabled);
            save_mcp_configs_to_file(&self.user_config_path, &existing)?;
        } else {
            let mut g = self.entries.lock().expect("mcp entries");
            let Some(entry) = g.get_mut(name) else {
                return Err(format!("MCP server `{name}` not found."));
            };
            entry.config.set_disabled(disabled);
            entry.status = if disabled {
                McpConnectionStatus::Disabled
            } else {
                McpConnectionStatus::Configured
            };
            let mut overrides = self.disabled_overrides.lock().expect("mcp disabled");
            if disabled {
                overrides.insert(name.to_string());
            } else {
                overrides.remove(name);
            }
            if disabled {
                self.clients.lock().expect("mcp clients").remove(name);
            }
            return Ok(());
        }
        if disabled {
            self.clients.lock().expect("mcp clients").remove(name);
        }
        self.reload_configs();
        Ok(())
    }

    pub fn set_token(&self, name: &str, token: StoredOAuthToken) {
        self.tokens
            .lock()
            .expect("mcp tokens")
            .insert(name.to_string(), token);
    }

    pub fn revoke_token(&self, name: &str) {
        self.tokens.lock().expect("mcp tokens").remove(name);
        self.clients.lock().expect("mcp clients").remove(name);
        if let Some(entry) = self.entries.lock().expect("mcp entries").get_mut(name) {
            entry.status = McpConnectionStatus::NeedsAuth;
            entry.tools.clear();
        }
    }

    pub async fn connect(
        &self,
        name: &str,
        cancel: CancellationToken,
    ) -> Result<Vec<McpToolInfo>, McpError> {
        let cfg = {
            let g = self.entries.lock().expect("mcp entries");
            let entry = g.get(name).ok_or_else(|| {
                McpError::new(McpErrorKind::Config, format!("Unknown MCP server `{name}`"))
            })?;
            if entry.config.is_disabled() {
                return Err(McpError::new(
                    McpErrorKind::Config,
                    format!("MCP server `{name}` is disabled"),
                ));
            }
            entry.config.clone()
        };
        let bearer = self
            .tokens
            .lock()
            .expect("mcp tokens")
            .get(name)
            .map(|t| t.access_token.clone());
        match McpClient::connect_from_config(
            self.workspace_config_path
                .parent()
                .expect("workspace config parent"),
            &cfg,
            bearer.as_deref(),
            cancel.clone(),
        )
        .await
        {
            Ok((mut client, init)) => {
                let tools = client.list_tools(cancel).await?;
                self.clients
                    .lock()
                    .expect("mcp clients")
                    .insert(name.to_string(), Arc::new(tokio::sync::Mutex::new(client)));
                if let Some(entry) = self.entries.lock().expect("mcp entries").get_mut(name) {
                    entry.status = McpConnectionStatus::Connected;
                    entry.server_info = Some(init);
                    entry.tools = tools.clone();
                    entry.last_error = None;
                }
                Ok(tools)
            }
            Err(err) => {
                if let Some(entry) = self.entries.lock().expect("mcp entries").get_mut(name) {
                    entry.status = match err.kind {
                        McpErrorKind::NeedsAuth { .. } => McpConnectionStatus::NeedsAuth,
                        _ => McpConnectionStatus::Failed,
                    };
                    entry.last_error = Some(err.message.clone());
                }
                Err(err)
            }
        }
    }

    pub async fn call_server_tool(
        &self,
        server_name: &str,
        tool_name: &str,
        arguments: Value,
        cancel: CancellationToken,
    ) -> Result<McpCallToolResult, McpError> {
        let client_arc = self.ensure_client_arc(server_name, cancel.clone()).await?;
        let mut guard = client_arc.lock().await;
        guard.call_tool(tool_name, arguments, cancel).await
    }

    async fn ensure_client_arc(
        &self,
        server_name: &str,
        cancel: CancellationToken,
    ) -> Result<Arc<tokio::sync::Mutex<McpClient>>, McpError> {
        let client_arc = {
            self.clients
                .lock()
                .expect("mcp clients")
                .get(server_name)
                .cloned()
        };
        match client_arc {
            Some(c) => Ok(c),
            None => {
                self.connect(server_name, cancel).await?;
                self.clients
                    .lock()
                    .expect("mcp clients")
                    .get(server_name)
                    .cloned()
                    .ok_or_else(|| McpError::new(McpErrorKind::Transport, "MCP client unavailable"))
            }
        }
    }

    pub async fn list_server_resources(
        &self,
        server_name: &str,
        cancel: CancellationToken,
    ) -> Result<Vec<McpResourceInfo>, McpError> {
        let client_arc = self.ensure_client_arc(server_name, cancel.clone()).await?;
        let mut guard = client_arc.lock().await;
        guard.list_resources(cancel).await
    }

    pub async fn read_server_resource(
        &self,
        server_name: &str,
        uri: &str,
        cancel: CancellationToken,
    ) -> Result<Vec<McpResourceContent>, McpError> {
        let client_arc = self.ensure_client_arc(server_name, cancel.clone()).await?;
        let mut guard = client_arc.lock().await;
        guard.read_resource(uri, cancel).await
    }

    pub async fn list_server_prompts(
        &self,
        server_name: &str,
        cancel: CancellationToken,
    ) -> Result<Vec<McpPromptInfo>, McpError> {
        let client_arc = self.ensure_client_arc(server_name, cancel.clone()).await?;
        let mut guard = client_arc.lock().await;
        guard.list_prompts(cancel).await
    }

    /// Returns connected MCP tools exposed under canonical `mcp__<server>__<tool>` names.
    pub fn connected_tool_specs(&self) -> Vec<ProviderToolSpec> {
        let g = self.entries.lock().expect("mcp entries");
        let mut specs = Vec::new();
        for entry in g.values() {
            if entry.status != McpConnectionStatus::Connected {
                continue;
            }
            let safe_server = entry.name.replace("__", "_");
            for tool in &entry.tools {
                specs.push(ProviderToolSpec {
                    name: format!("mcp__{safe_server}__{}", tool.name),
                    description: tool.description.clone().unwrap_or_else(|| {
                        format!("MCP tool `{}` on server `{}`", tool.name, entry.name)
                    }),
                    parameters: tool.input_schema.clone(),
                });
            }
        }
        specs
    }

    /// Resolves `mcp__<server>__<tool>` back into `(server_name, tool_name, is_read_only)`.
    pub fn resolve_qualified_tool(&self, qualified: &str) -> Option<(String, String, bool)> {
        let rest = qualified.strip_prefix("mcp__")?;
        let (server_part, tool_part) = rest.split_once("__")?;
        let g = self.entries.lock().expect("mcp entries");
        for entry in g.values() {
            if entry.name.replace("__", "_") == server_part
                && let Some(tool) = entry.tools.iter().find(|t| t.name == tool_part)
            {
                let read_only = tool
                    .annotations
                    .as_ref()
                    .and_then(|a| a.read_only_hint)
                    .unwrap_or(false);
                return Some((entry.name.clone(), tool.name.clone(), read_only));
            }
        }
        None
    }
}

// ─── JSON-RPC / SSE Parsing Helpers ───────────────────────────────────────────

fn extract_jsonrpc_from_sse(raw: &str, expected_id: u64) -> Result<Value, McpError> {
    let mut last_json: Option<Value> = None;
    for line in raw.lines() {
        let line = line.trim();
        let Some(data) = line.strip_prefix("data:") else {
            continue;
        };
        let payload = data.trim();
        if payload.is_empty() || payload == "[DONE]" {
            continue;
        }
        if let Ok(v) = serde_json::from_str::<Value>(payload) {
            if v.get("id").and_then(|x| x.as_u64()) == Some(expected_id) {
                return Ok(v);
            }
            last_json = Some(v);
        }
    }
    last_json.ok_or_else(|| {
        McpError::new(
            McpErrorKind::Protocol,
            "No JSON-RPC payload found in SSE stream",
        )
    })
}

fn parse_initialize_result(res: &Value) -> McpInitializeResult {
    McpInitializeResult {
        protocol_version: res
            .get("protocolVersion")
            .and_then(|v| v.as_str())
            .unwrap_or(MCP_PROTOCOL_VERSION)
            .to_string(),
        server_name: res
            .pointer("/serverInfo/name")
            .and_then(|v| v.as_str())
            .map(String::from),
        server_version: res
            .pointer("/serverInfo/version")
            .and_then(|v| v.as_str())
            .map(String::from),
        instructions: res
            .get("instructions")
            .and_then(|v| v.as_str())
            .map(String::from),
        capabilities: res
            .get("capabilities")
            .cloned()
            .unwrap_or_else(|| json!({})),
    }
}

fn parse_tools_result(res: &Value) -> Vec<McpToolInfo> {
    let arr = res
        .get("tools")
        .and_then(|t| t.as_array())
        .cloned()
        .unwrap_or_default();
    arr.into_iter()
        .filter_map(|v| {
            let name = v.get("name")?.as_str()?.to_string();
            let description = v
                .get("description")
                .and_then(|d| d.as_str())
                .map(String::from);
            let input_schema = v
                .get("inputSchema")
                .cloned()
                .unwrap_or_else(|| json!({"type":"object"}));
            let annotations = v
                .get("annotations")
                .and_then(|a| serde_json::from_value::<McpToolAnnotations>(a.clone()).ok());
            Some(McpToolInfo {
                name,
                description,
                input_schema,
                annotations,
            })
        })
        .collect()
}

fn parse_call_tool_result(res: &Value) -> McpCallToolResult {
    let is_error = res
        .get("isError")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let raw_content = res
        .get("content")
        .and_then(|c| c.as_array())
        .cloned()
        .unwrap_or_default();
    let mut texts = Vec::new();
    for item in &raw_content {
        if let Some(txt) = item.get("text").and_then(|v| v.as_str()) {
            texts.push(txt.to_string());
        } else if let Some(res_text) = item.pointer("/resource/text").and_then(|v| v.as_str()) {
            texts.push(res_text.to_string());
        }
    }
    McpCallToolResult {
        content_text: texts.join("\n"),
        raw_content,
        is_error,
    }
}

fn parse_resources_result(res: &Value) -> Vec<McpResourceInfo> {
    res.get("resources")
        .and_then(|r| r.as_array())
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|v| serde_json::from_value(v).ok())
        .collect()
}

fn parse_resource_contents(res: &Value) -> Vec<McpResourceContent> {
    res.get("contents")
        .and_then(|c| c.as_array())
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|v| {
            Some(McpResourceContent {
                uri: v.get("uri")?.as_str()?.to_string(),
                mime_type: v.get("mimeType").and_then(|x| x.as_str()).map(String::from),
                text: v.get("text").and_then(|x| x.as_str()).map(String::from),
                blob_base64: v.get("blob").and_then(|x| x.as_str()).map(String::from),
            })
        })
        .collect()
}

fn parse_prompts_result(res: &Value) -> Vec<McpPromptInfo> {
    res.get("prompts")
        .and_then(|p| p.as_array())
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|v| serde_json::from_value(v).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_legacy_stdio_and_http_mcp_configs() {
        let stdio = parse_mcp_server_entry(&json!({
            "command": "npx",
            "args": ["-y", "@modelcontextprotocol/server-filesystem", "."],
            "env": { "TOKEN": "${MY_VAR:-fallback}" }
        }))
        .unwrap();
        assert_eq!(stdio.transport_label(), "stdio");

        let http = parse_mcp_server_entry(&json!({
            "type": "http",
            "url": "https://mcp.exa.ai/mcp"
        }))
        .unwrap();
        assert_eq!(http.transport_label(), "http");
        assert_eq!(http.endpoint_or_command(), "https://mcp.exa.ai/mcp");
    }

    #[test]
    fn pkce_challenge_generates_valid_s256_pair() {
        let pkce = generate_pkce_challenge();
        assert!(!pkce.code_verifier.is_empty());
        assert!(!pkce.code_challenge.contains('='));
        assert!(!pkce.code_challenge.contains('+'));
        assert!(!pkce.code_challenge.contains('/'));
    }
}
