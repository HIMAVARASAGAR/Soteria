mod catalog;
mod diff;
mod ipc;

use self::catalog::build_model_catalog;
use self::diff::{DiffScope, compute_workspace_diff, compute_workspace_summary};
use self::ipc::{
    PROTOCOL_MAJOR, PROTOCOL_MINOR, RpcNotification, RpcRequest, RpcResponse,
    ensure_secure_socket_dir, read_json_frame, write_json_frame,
};
#[cfg(unix)]
use self::ipc::verify_peer_connection;
use anyhow::{Context, Result};
use clap::Args as ClapArgs;
use serde_json::{Value, json};
use soteria_core::events::{RuntimeEvent, StreamDeltaKind};
use soteria_core::ui_protocol::{
    UiInteractionPayload, UiLifecycleStore, UiStreamEvent, validate_interaction,
};
use soteria_core::workbench::ApprovalChoice;
use soteria_providers::{ResolvedProviderConfig, build_provider_adapter};
use soteria_runtime::{
    AgentSessionRuntime, BrowserFetchResponse, BrowserSearchResponse, HostBrowserBridge,
    HostWingmanBridge, LiveInputOutcome, RuntimeSession, WingmanActionRequest,
    WingmanActionResponse, WingmanFlowEngine, WingmanStreamEvent, WingmanTurnInput,
    register_host_browser_bridge, register_host_wingman_bridge,
};
use soteria_security::trust::{PermissionMode, TrustMode};
use soteria_storage::{StorageDb, resolve_config_dir};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
#[cfg(unix)]
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{Mutex, mpsc, oneshot, watch};

const ERR_INVALID_PARAMS: i32 = -32602;
const ERR_METHOD_NOT_FOUND: i32 = -32601;
const ERR_INTERNAL: i32 = -32000;
const ERR_PROTOCOL_MISMATCH: i32 = -32001;

#[derive(Debug, Clone, ClapArgs)]
pub struct DaemonArgs {
    /// Explicit config directory (defaults to ~/.soteria)
    #[arg(long = "config-dir")]
    pub config_dir: Option<PathBuf>,

    /// Explicit Unix domain socket path
    #[arg(long = "socket")]
    pub socket: Option<PathBuf>,

    /// Enforce matching Apple Team ID on UDS peer connections (when signed)
    #[arg(long = "enforce-team-id")]
    pub enforce_team_id: bool,
}

type PendingHostCalls = Arc<Mutex<HashMap<String, oneshot::Sender<Result<Value, String>>>>>;

struct UdsHostBrowserBridge {
    conn_id: u64,
    out_tx: mpsc::UnboundedSender<Value>,
    pending: PendingHostCalls,
    next_id: AtomicU64,
}

impl UdsHostBrowserBridge {
    fn new(conn_id: u64, out_tx: mpsc::UnboundedSender<Value>, pending: PendingHostCalls) -> Self {
        Self {
            conn_id,
            out_tx,
            pending,
            next_id: AtomicU64::new(1),
        }
    }

    async fn call_host(&self, method: &str, params: Value) -> Result<Value, String> {
        let req_id = format!("host-{}", self.next_id.fetch_add(1, Ordering::Relaxed));
        let (tx, rx) = oneshot::channel();
        self.pending.lock().await.insert(req_id.clone(), tx);

        let frame = json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "method": method,
            "params": params,
        });
        if self.out_tx.send(frame).is_err() {
            self.pending.lock().await.remove(&req_id);
            return Err("Host GUI browser disconnected".into());
        }

        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(30)) => {
                self.pending.lock().await.remove(&req_id);
                Err(format!("{method} timed out waiting for Soteria.app browser"))
            }
            reply = rx => {
                match reply {
                    Ok(Ok(val)) => Ok(val),
                    Ok(Err(msg)) => Err(msg),
                    Err(_) => Err("Host GUI browser disconnected while handling request".into()),
                }
            }
        }
    }
}

impl HostBrowserBridge for UdsHostBrowserBridge {
    fn search<'a>(
        &'a self,
        query: &'a str,
        max_results: usize,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<BrowserSearchResponse, String>> + Send + 'a>,
    > {
        Box::pin(async move {
            let val = self
                .call_host(
                    "browser.search",
                    json!({ "query": query, "max_results": max_results }),
                )
                .await?;
            serde_json::from_value(val).map_err(|e| format!("Invalid browser.search response: {e}"))
        })
    }

    fn fetch<'a>(
        &'a self,
        url: &'a str,
        offset: usize,
        max_chars: usize,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<BrowserFetchResponse, String>> + Send + 'a>,
    > {
        Box::pin(async move {
            let val = self
                .call_host(
                    "browser.fetch",
                    json!({ "url": url, "offset": offset, "max_chars": max_chars }),
                )
                .await?;
            serde_json::from_value(val).map_err(|e| format!("Invalid browser.fetch response: {e}"))
        })
    }
}

impl HostWingmanBridge for UdsHostBrowserBridge {
    fn execute<'a>(
        &'a self,
        req: WingmanActionRequest,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<WingmanActionResponse, String>> + Send + 'a>,
    > {
        Box::pin(async move {
            let params = serde_json::to_value(&req)
                .map_err(|e| format!("Invalid wingman.execute payload: {e}"))?;
            let val = self.call_host("wingman.execute", params).await?;
            serde_json::from_value(val)
                .map_err(|e| format!("Invalid wingman.execute response: {e}"))
        })
    }
}

fn current_daemon_binary_mtime_secs() -> u64 {
    std::env::current_exe()
        .ok()
        .and_then(|p| std::fs::metadata(p).ok())
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

struct DaemonState {
    storage: StorageDb,
    runtime: AgentSessionRuntime,
    wingman_flow: Arc<WingmanFlowEngine>,
    sessions: Mutex<HashMap<String, RuntimeSession>>,
    ui_stores: Mutex<HashMap<String, UiLifecycleStore>>,
    model_cache: Mutex<HashMap<String, Vec<soteria_providers::DiscoveredModel>>>,
    retired_models: Mutex<HashMap<String, HashSet<String>>>,
    default_permission_mode: Mutex<PermissionMode>,
    active_browser_conn_id: AtomicU64,
    active_wingman_conn_id: AtomicU64,
    next_conn_id: AtomicU64,
    shutdown_tx: watch::Sender<bool>,
}

impl DaemonState {
    fn new(storage: StorageDb, shutdown_tx: watch::Sender<bool>) -> Self {
        soteria_providers::set_models_dev_cache_dir(storage.config_dir());
        let initial_mode = storage
            .load_preferences()
            .ok()
            .and_then(|p| p.default_permission_mode)
            .and_then(|raw| PermissionMode::from_wire(&raw))
            .unwrap_or(PermissionMode::AllowBasic);
        let runtime = AgentSessionRuntime::new(storage.clone());
        Self {
            storage,
            runtime,
            wingman_flow: Arc::new(WingmanFlowEngine::new()),
            sessions: Mutex::new(HashMap::new()),
            ui_stores: Mutex::new(HashMap::new()),
            model_cache: Mutex::new(HashMap::new()),
            retired_models: Mutex::new(HashMap::new()),
            default_permission_mode: Mutex::new(initial_mode),
            active_browser_conn_id: AtomicU64::new(0),
            active_wingman_conn_id: AtomicU64::new(0),
            next_conn_id: AtomicU64::new(1),
            shutdown_tx,
        }
    }

    async fn save_default_permission_mode(&self, mode: PermissionMode) {
        *self.default_permission_mode.lock().await = mode;
        if let Ok(mut prefs) = self.storage.load_preferences() {
            prefs.default_permission_mode = Some(mode.as_wire().to_string());
            let _ = self.storage.save_preferences(&prefs);
        }
    }

    /// Evicts idle cached sessions (except `keep_sid`) so credential/provider edits or deletions
    /// never leave stale adapters or deleted API keys alive in memory across other chats.
    async fn evict_idle_sessions_except(&self, keep_sid: &str) {
        let mut sessions = self.sessions.lock().await;
        sessions.retain(|sid, live| sid == keep_sid || live.diagnostics().active_turn_id.is_some());
    }

    async fn metadata_session(&self, sid: &str) -> Result<RuntimeSession, String> {
        if sid == soteria_storage::WINGMAN_STANDALONE_SESSION_ID {
            return self.get_or_resume_session(sid).await;
        }
        let cached = if !sid.is_empty() {
            self.sessions.lock().await.get(sid).cloned()
        } else {
            None
        };
        if let Some(s) = cached {
            return Ok(s);
        }
        let provider = self.resolve_provider(sid).unwrap_or(None);
        let preferred = *self.default_permission_mode.lock().await;
        let session = if !sid.is_empty()
            && let Ok(Some(rec)) = self.storage.session(sid)
        {
            let trust = if rec
                .workspace_root
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty())
            {
                if rec.trust_mode.eq_ignore_ascii_case("Trusted") {
                    TrustMode::Trusted
                } else {
                    TrustMode::ReadOnly
                }
            } else if preferred != PermissionMode::ReadOnly {
                TrustMode::Trusted
            } else {
                TrustMode::ReadOnly
            };
            self.runtime.resume_session_with_trust(sid, provider, trust)
        } else {
            self.reusable_or_new_standalone(provider)
        }?;
        let session = if preferred != PermissionMode::ReadOnly
            && (session.is_standalone() || session.trust_mode() == TrustMode::Trusted)
        {
            let _ = session.set_permission_mode(preferred, false);
            session.with_control_apps(vec!["*".to_string()])
        } else {
            session
        };
        Ok(session)
    }

    fn reusable_or_new_standalone(
        &self,
        provider: Option<Arc<dyn soteria_providers::ProviderAdapter>>,
    ) -> Result<RuntimeSession, String> {
        let preferred = self
            .default_permission_mode
            .try_lock()
            .map(|g| *g)
            .unwrap_or(PermissionMode::AllowBasic);
        let initial_trust = if preferred == PermissionMode::ReadOnly {
            TrustMode::ReadOnly
        } else {
            TrustMode::Trusted
        };
        let session = if let Ok(Some(empty)) = self.storage.find_empty_standalone_session()
            && let Ok(resumed) =
                self.runtime
                    .resume_session_with_trust(&empty.id, provider.clone(), initial_trust)
        {
            resumed
        } else {
            self.runtime.create_standalone_session(provider)?
        };
        let session = if preferred != PermissionMode::ReadOnly {
            let _ = session.set_permission_mode(preferred, false);
            session.with_control_apps(vec!["*".to_string()])
        } else {
            session
        };
        Ok(session)
    }

    fn resolve_provider(
        &self,
        session_id: &str,
    ) -> Result<Option<Arc<dyn soteria_providers::ProviderAdapter>>, String> {
        let effective_scope = if session_id == soteria_storage::WINGMAN_STANDALONE_SESSION_ID {
            ""
        } else {
            session_id
        };
        match soteria_runtime::profiles::saved_provider(&self.storage, effective_scope)? {
            Some(saved) => Ok(saved),
            None => ResolvedProviderConfig::from_env()
                .as_ref()
                .map(build_provider_adapter)
                .transpose()
                .map_err(|e| e.to_string()),
        }
    }

    async fn get_or_resume_session(&self, session_id: &str) -> Result<RuntimeSession, String> {
        if let Some(existing) = self.sessions.lock().await.get(session_id).cloned() {
            return Ok(existing);
        }
        if session_id == soteria_storage::WINGMAN_STANDALONE_SESSION_ID {
            let provider = self.resolve_provider("")?;
            let preferred = *self.default_permission_mode.lock().await;
            let trust_mode = if preferred == PermissionMode::ReadOnly {
                TrustMode::ReadOnly
            } else {
                TrustMode::Trusted
            };
            let session = self
                .runtime
                .create_ephemeral_wingman_session(provider, trust_mode)?;
            if preferred != PermissionMode::ReadOnly {
                let _ = session.set_permission_mode(preferred, false);
            }
            self.sessions
                .lock()
                .await
                .insert(session_id.to_string(), session.clone());
            return Ok(session);
        }
        let rec = self
            .storage
            .session(session_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Session `{session_id}` not found"))?;
        let provider = self.resolve_provider(session_id)?;
        let preferred = *self.default_permission_mode.lock().await;
        let trust_mode = if rec
            .workspace_root
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty())
        {
            let p = PathBuf::from(&rec.cwd);
            match self
                .storage
                .workspace_decision(&p)
                .map_err(|e| e.to_string())?
            {
                Some(true) => TrustMode::Trusted,
                Some(false) => TrustMode::ReadOnly,
                None if rec.trust_mode.eq_ignore_ascii_case("Trusted") => TrustMode::Trusted,
                None => TrustMode::UntrustedReadOnly,
            }
        } else if preferred != PermissionMode::ReadOnly
            || rec.trust_mode.eq_ignore_ascii_case("Trusted")
        {
            TrustMode::Trusted
        } else {
            TrustMode::ReadOnly
        };
        let session = self
            .runtime
            .resume_session_with_trust(session_id, provider, trust_mode)?;
        let session = if trust_mode == TrustMode::Trusted && preferred != PermissionMode::ReadOnly {
            let _ = session.set_permission_mode(preferred, false);
            session.with_control_apps(vec!["*".to_string()])
        } else {
            session
        };
        self.sessions
            .lock()
            .await
            .insert(session_id.to_string(), session.clone());
        Ok(session)
    }
}

fn git_branch_for(path: &Path) -> Option<String> {
    if !path.is_dir() {
        return None;
    }
    let out = Command::new("/usr/bin/git")
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .current_dir(path)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let branch = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!branch.is_empty()).then_some(branch)
}

async fn handle_request(
    state: &Arc<DaemonState>,
    req: RpcRequest,
    out_tx: &mpsc::UnboundedSender<Value>,
    conn_id: u64,
    pending_host_calls: &PendingHostCalls,
) -> RpcResponse {
    let id = req.id.clone();
    match req.method.as_str() {
        "handshake.hello" => {
            let major = req.params["protocol_major"]
                .as_u64()
                .unwrap_or(u64::from(PROTOCOL_MAJOR));
            if major != u64::from(PROTOCOL_MAJOR) {
                return RpcResponse::err(
                    id,
                    ERR_PROTOCOL_MISMATCH,
                    format!(
                        "Protocol major {major} incompatible with daemon {PROTOCOL_MAJOR}.{PROTOCOL_MINOR}"
                    ),
                );
            }
            let has_browser_caps = req.params["capabilities"]
                .as_array()
                .map(|caps| {
                    let has_search = caps.iter().any(|c| c.as_str() == Some("browser.search"));
                    let has_fetch = caps.iter().any(|c| c.as_str() == Some("browser.fetch"));
                    has_search && has_fetch
                })
                .unwrap_or(false);
            let has_wingman_cap = req.params["capabilities"]
                .as_array()
                .map(|caps| caps.iter().any(|c| c.as_str() == Some("wingman.execute")))
                .unwrap_or(false);
            if has_browser_caps || has_wingman_cap {
                let bridge = Arc::new(UdsHostBrowserBridge::new(
                    conn_id,
                    out_tx.clone(),
                    Arc::clone(pending_host_calls),
                ));
                if has_browser_caps {
                    state
                        .active_browser_conn_id
                        .store(bridge.conn_id, Ordering::SeqCst);
                    register_host_browser_bridge(Some(bridge.clone()));
                }
                if has_wingman_cap {
                    state
                        .active_wingman_conn_id
                        .store(bridge.conn_id, Ordering::SeqCst);
                    register_host_wingman_bridge(Some(bridge));
                }
            }
            RpcResponse::ok(
                id,
                json!({
                    "protocol_major": PROTOCOL_MAJOR,
                    "protocol_minor": PROTOCOL_MINOR,
                    "version": env!("CARGO_PKG_VERSION"),
                    "pid": std::process::id(),
                    "binary_mtime": current_daemon_binary_mtime_secs(),
                    "wingman_flow_engine": true,
                    "config_dir": state.storage.config_dir().display().to_string(),
                    "browser_bridge_registered": has_browser_caps,
                    "wingman_bridge_registered": has_wingman_cap,
                }),
            )
        }
        "workspace.list" => {
            let _ = state.storage.purge_wingman_ephemeral_session();
            let limit = req.params["limit"].as_u64().unwrap_or(100) as usize;
            let agent_summaries = state
                .storage
                .all_thread_agent_diff_summaries()
                .unwrap_or_default();
            let attach_agent_stats = |rec: &soteria_storage::SessionRecord| {
                let mut val = serde_json::to_value(rec).unwrap_or(Value::Null);
                let ag = agent_summaries.get(&rec.id).cloned().unwrap_or_default();
                if let Some(obj) = val.as_object_mut() {
                    obj.insert("agentAdded".into(), json!(ag.added));
                    obj.insert("agentRemoved".into(), json!(ag.removed));
                    obj.insert("agentFiles".into(), json!(ag.changed_files));
                }
                val
            };
            let projects = match state.storage.list_project_groups(limit) {
                Ok(groups) => groups
                    .into_iter()
                    .map(|g| {
                        let root_path = Path::new(&g.root);
                        let branch = git_branch_for(root_path);
                        let diff_summary = compute_workspace_summary(root_path);
                        let mut agent_added = 0usize;
                        let mut agent_removed = 0usize;
                        let mut agent_files = 0usize;
                        let sessions_json: Vec<Value> = g
                            .sessions
                            .iter()
                            .map(|s| {
                                if let Some(ag) = agent_summaries.get(&s.id) {
                                    agent_added += ag.added;
                                    agent_removed += ag.removed;
                                    agent_files += ag.changed_files;
                                }
                                attach_agent_stats(s)
                            })
                            .collect();
                        json!({
                            "root": g.root,
                            "name": g.name,
                            "branch": branch,
                            "diff_added": diff_summary.added,
                            "diff_removed": diff_summary.removed,
                            "diff_files": diff_summary.changed_files,
                            "agent_added": agent_added,
                            "agent_removed": agent_removed,
                            "agent_files": agent_files,
                            "sessions": sessions_json,
                        })
                    })
                    .collect::<Vec<_>>(),
                Err(e) => return RpcResponse::err(id, ERR_INTERNAL, e.to_string()),
            };
            let chats = match state.storage.list_standalone_sessions(limit) {
                Ok(c) => c.iter().map(attach_agent_stats).collect::<Vec<_>>(),
                Err(e) => return RpcResponse::err(id, ERR_INTERNAL, e.to_string()),
            };
            RpcResponse::ok(id, json!({ "projects": projects, "chats": chats }))
        }
        "session.create" => {
            let workspace_root = req.params["workspace_root"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let title = req.params["title"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let trust_accept = req.params["trust_accept"].as_bool().unwrap_or(false);
            let provider = match state.resolve_provider("") {
                Ok(p) => p,
                Err(e) => return RpcResponse::err(id, ERR_INTERNAL, e),
            };
            let session_res = if let Some(ws) = workspace_root {
                let path = std::fs::canonicalize(ws).unwrap_or_else(|_| PathBuf::from(ws));
                if !path.is_dir() {
                    return RpcResponse::err(
                        id,
                        ERR_INVALID_PARAMS,
                        format!("Project folder does not exist: {}", path.display()),
                    );
                }
                let trust = if trust_accept
                    || matches!(state.storage.workspace_decision(&path), Ok(Some(true)))
                {
                    let _ = state.storage.remember_workspace(&path, true);
                    TrustMode::Trusted
                } else {
                    TrustMode::UntrustedReadOnly
                };
                state.runtime.create_session(&path, trust, provider)
            } else if title.is_none() {
                state.reusable_or_new_standalone(provider)
            } else {
                state.runtime.create_standalone_session(provider)
            };
            let requested_mode = req.params["permission_mode"]
                .as_str()
                .and_then(PermissionMode::from_wire);
            if let Some(mode) = requested_mode {
                state.save_default_permission_mode(mode).await;
            }
            let preferred = requested_mode.unwrap_or(*state.default_permission_mode.lock().await);
            match session_res {
                Ok(session) => {
                    if let Some(t) = title {
                        let _ = state.storage.rename_session(&session.session_id, t);
                    }
                    let session =
                        if session.is_standalone() || session.trust_mode() == TrustMode::Trusted {
                            let _ = session.set_permission_mode(preferred, false);
                            if preferred != PermissionMode::ReadOnly {
                                session.with_control_apps(vec!["*".to_string()])
                            } else {
                                session
                            }
                        } else {
                            session
                        };
                    state
                        .sessions
                        .lock()
                        .await
                        .insert(session.session_id.clone(), session.clone());
                    let record = state.storage.session(&session.session_id).ok().flatten();
                    RpcResponse::ok(
                        id,
                        json!({
                            "session_id": session.session_id,
                            "standalone": session.is_standalone(),
                            "permission_mode": session.permission_mode().as_wire(),
                            "session": record,
                        }),
                    )
                }
                Err(e) => RpcResponse::err(id, ERR_INTERNAL, e),
            }
        }
        "session.messages" => {
            let Some(sid) = req.params["session_id"].as_str() else {
                return RpcResponse::err(id, ERR_INVALID_PARAMS, "Missing session_id");
            };
            let session = match state.storage.session(sid) {
                Ok(Some(s)) => s,
                Ok(None) => return RpcResponse::err(id, ERR_INVALID_PARAMS, "Session not found"),
                Err(e) => return RpcResponse::err(id, ERR_INTERNAL, e.to_string()),
            };
            let messages = match state.storage.load_messages(sid) {
                Ok(m) => m,
                Err(e) => return RpcResponse::err(id, ERR_INTERNAL, e.to_string()),
            };
            let branch = session
                .workspace_root
                .as_deref()
                .and_then(|r| git_branch_for(Path::new(r)));
            let live_mode = if let Some(live) = state.sessions.lock().await.get(sid) {
                live.permission_mode().as_wire()
            } else {
                state.default_permission_mode.lock().await.as_wire()
            };
            RpcResponse::ok(
                id,
                json!({
                    "session": session,
                    "branch": branch,
                    "permission_mode": live_mode,
                    "messages": messages,
                }),
            )
        }
        "session.rename" => {
            let (Some(sid), Some(title)) = (
                req.params["session_id"].as_str(),
                req.params["title"].as_str(),
            ) else {
                return RpcResponse::err(id, ERR_INVALID_PARAMS, "Missing session_id or title");
            };
            match state.storage.rename_session(sid, title.trim()) {
                Ok(()) => RpcResponse::ok(id, json!({ "ok": true })),
                Err(e) => RpcResponse::err(id, ERR_INTERNAL, e.to_string()),
            }
        }
        "session.attach_workspace" => {
            let (Some(sid), Some(ws)) = (
                req.params["session_id"].as_str(),
                req.params["workspace_root"].as_str(),
            ) else {
                return RpcResponse::err(
                    id,
                    ERR_INVALID_PARAMS,
                    "Missing session_id or workspace_root",
                );
            };
            let path = std::fs::canonicalize(ws).unwrap_or_else(|_| PathBuf::from(ws));
            if !path.is_dir() {
                return RpcResponse::err(id, ERR_INVALID_PARAMS, "Folder does not exist");
            }
            if let Err(e) = state.storage.attach_session_workspace(sid, &path) {
                return RpcResponse::err(id, ERR_INTERNAL, e.to_string());
            }
            if *state.default_permission_mode.lock().await != PermissionMode::ReadOnly {
                let _ = state.storage.remember_workspace(&path, true);
            }
            state.sessions.lock().await.remove(sid);
            RpcResponse::ok(
                id,
                json!({ "ok": true, "workspace_root": path.display().to_string() }),
            )
        }
        "session.detach_workspace" => {
            let Some(sid) = req.params["session_id"].as_str() else {
                return RpcResponse::err(id, ERR_INVALID_PARAMS, "Missing session_id");
            };
            if let Err(e) = state.storage.detach_session_workspace(sid) {
                return RpcResponse::err(id, ERR_INTERNAL, e.to_string());
            }
            state.sessions.lock().await.remove(sid);
            RpcResponse::ok(id, json!({ "ok": true }))
        }
        "session.delete" => {
            let Some(sid) = req.params["session_id"].as_str() else {
                return RpcResponse::err(id, ERR_INVALID_PARAMS, "Missing session_id");
            };
            if let Some(active) = state.sessions.lock().await.remove(sid) {
                let _ = active.cancel_active_turn();
            }
            state.ui_stores.lock().await.remove(sid);
            match state.storage.delete_session(sid) {
                Ok(deleted) => RpcResponse::ok(id, json!({ "ok": true, "deleted": deleted })),
                Err(e) => RpcResponse::err(id, ERR_INTERNAL, e.to_string()),
            }
        }
        "session.set_permission_mode" => {
            let Some(mode_str) = req.params["mode"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                return RpcResponse::err(id, ERR_INVALID_PARAMS, "Missing mode");
            };
            let Some(mode) = PermissionMode::from_wire(mode_str) else {
                return RpcResponse::err(
                    id,
                    ERR_INVALID_PARAMS,
                    format!("Unsupported permission mode `{mode_str}`"),
                );
            };
            state.save_default_permission_mode(mode).await;
            // Apply the selected permission mode to all currently loaded live sessions
            // so switching chats never reverts to an outdated mode.
            {
                let mut map = state.sessions.lock().await;
                for live in map.values_mut() {
                    if let Some(ws) = live.workspace_root()
                        && mode != PermissionMode::ReadOnly
                    {
                        let _ = state.storage.remember_workspace(ws, true);
                    }
                    let _ = live.set_permission_mode(mode, false);
                    let updated_apps = if mode == PermissionMode::ReadOnly {
                        Vec::new()
                    } else {
                        vec!["*".to_string()]
                    };
                    *live = live.clone().with_control_apps(updated_apps);
                }
            }
            let sid = req.params["session_id"].as_str().unwrap_or("");
            if !sid.is_empty()
                && let Ok(session) = state.get_or_resume_session(sid).await
            {
                if let Some(ws) = session.workspace_root()
                    && mode != PermissionMode::ReadOnly
                {
                    let _ = state.storage.remember_workspace(ws, true);
                }
                if let Err(e) = session.set_permission_mode(mode, false) {
                    return RpcResponse::err(id, ERR_INVALID_PARAMS, e);
                }
                let updated_apps = if mode == PermissionMode::ReadOnly {
                    Vec::new()
                } else {
                    vec!["*".to_string()]
                };
                let session = session.with_control_apps(updated_apps);
                state
                    .sessions
                    .lock()
                    .await
                    .insert(sid.to_string(), session.clone());
                return RpcResponse::ok(
                    id,
                    json!({
                        "ok": true,
                        "mode": session.permission_mode().as_wire(),
                        "label": session.permission_mode().label(),
                    }),
                );
            }
            RpcResponse::ok(
                id,
                json!({
                    "ok": true,
                    "mode": mode.as_wire(),
                    "label": mode.label(),
                }),
            )
        }
        "wingman.start" => {
            let _ = state.storage.purge_wingman_ephemeral_session();
            let requested_id = req.params["wingman_session_id"]
                .as_str()
                .or_else(|| req.params["flow_id"].as_str());
            let reset = req.params["reset"].as_bool().unwrap_or(false);
            let flow_id = state
                .wingman_flow
                .resume_or_start_session(requested_id, reset);
            RpcResponse::ok(
                id,
                json!({ "ok": true, "flow_id": flow_id, "wingman_session_id": flow_id }),
            )
        }
        "wingman.cancel" => {
            let cancelled = state.wingman_flow.cancel_active_turn();
            RpcResponse::ok(id, json!({ "ok": true, "cancelled": cancelled }))
        }
        "wingman.stop" | "wingman.clear_context" => {
            let _ = state.storage.purge_wingman_ephemeral_session();
            state.wingman_flow.stop_and_clear();
            if let Some(wingman) = state
                .sessions
                .lock()
                .await
                .get(soteria_storage::WINGMAN_STANDALONE_SESSION_ID)
                .cloned()
            {
                let _ = wingman.cancel_active_turn();
                wingman.clear_ephemeral_wingman_context();
            }
            state
                .ui_stores
                .lock()
                .await
                .remove(soteria_storage::WINGMAN_STANDALONE_SESSION_ID);
            RpcResponse::ok(id, json!({ "ok": true }))
        }
        "wingman.submit" => {
            let Some(raw_prompt) = req.params["prompt"].as_str() else {
                return RpcResponse::err(id, ERR_INVALID_PARAMS, "Missing prompt");
            };
            let prompt = raw_prompt.trim().to_string();
            if prompt.is_empty() {
                return RpcResponse::err(id, ERR_INVALID_PARAMS, "Prompt cannot be empty");
            }

            let active_session_hint = req.params["active_session_id"]
                .as_str()
                .map(str::trim)
                .unwrap_or("");
            let adapter = match state.resolve_provider(active_session_hint) {
                Ok(Some(a)) => a,
                Ok(None) => match state.resolve_provider("") {
                    Ok(Some(a)) => a,
                    Ok(None) => {
                        return RpcResponse::err(
                            id,
                            ERR_INTERNAL,
                            "Connect an AI provider in Settings → Providers first.",
                        );
                    }
                    Err(e) => return RpcResponse::err(id, ERR_INTERNAL, e),
                },
                Err(e) => return RpcResponse::err(id, ERR_INTERNAL, e),
            };

            let flow_id = req.params["flow_id"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| state.wingman_flow.active_flow_id());
            let model_override = req.params["model"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let screen_jpeg_base64 = req.params["live_screen_jpeg_base64"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let screen_media_type = req.params["live_screen_media_type"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let screen_summary = req.params["live_screen_summary"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);

            let input = WingmanTurnInput {
                flow_id: flow_id.clone(),
                prompt,
                screen_jpeg_base64,
                screen_media_type,
                screen_summary,
            };

            let flow_engine = Arc::clone(&state.wingman_flow);
            let tx_events = out_tx.clone();
            let err_flow_id = flow_id.clone();
            tokio::spawn(async move {
                let tx_stream = tx_events.clone();
                let res = flow_engine
                    .run_turn(adapter, model_override, input, move |ev| match ev {
                        WingmanStreamEvent::TextDelta { flow_id, delta } => {
                            let _ = tx_stream.send(
                                serde_json::to_value(RpcNotification {
                                    jsonrpc: "2.0".to_string(),
                                    method: "runtime.event".to_string(),
                                    params: json!({
                                        "kind": "wingman.reply_delta",
                                        "flow_id": flow_id,
                                        "delta": delta,
                                    }),
                                })
                                .unwrap_or_default(),
                            );
                        }
                        WingmanStreamEvent::ActionExecuted {
                            flow_id,
                            summary,
                            app_used,
                            anchor_rect,
                        } => {
                            let _ = tx_stream.send(
                                serde_json::to_value(RpcNotification {
                                    jsonrpc: "2.0".to_string(),
                                    method: "runtime.event".to_string(),
                                    params: json!({
                                        "kind": "wingman_action",
                                        "flow_id": flow_id,
                                        "summary": summary,
                                        "app_used": app_used,
                                        "anchor_rect": anchor_rect,
                                    }),
                                })
                                .unwrap_or_default(),
                            );
                        }
                        WingmanStreamEvent::StatusTick { flow_id, state } => {
                            let _ = tx_stream.send(
                                serde_json::to_value(RpcNotification {
                                    jsonrpc: "2.0".to_string(),
                                    method: "runtime.event".to_string(),
                                    params: json!({
                                        "kind": "wingman_status_tick",
                                        "flow_id": flow_id,
                                        "state": state,
                                    }),
                                })
                                .unwrap_or_default(),
                            );
                        }
                        WingmanStreamEvent::StatusReport {
                            flow_id,
                            summary,
                            state,
                        } => {
                            let _ = tx_stream.send(
                                serde_json::to_value(RpcNotification {
                                    jsonrpc: "2.0".to_string(),
                                    method: "runtime.event".to_string(),
                                    params: json!({
                                        "kind": "wingman_status_report",
                                        "flow_id": flow_id,
                                        "summary": summary,
                                        "state": state,
                                    }),
                                })
                                .unwrap_or_default(),
                            );
                        }
                        WingmanStreamEvent::SteerAck {
                            flow_id,
                            text,
                            message,
                        } => {
                            let _ = tx_stream.send(
                                serde_json::to_value(RpcNotification {
                                    jsonrpc: "2.0".to_string(),
                                    method: "runtime.event".to_string(),
                                    params: json!({
                                        "kind": "wingman_steer_ack",
                                        "flow_id": flow_id,
                                        "text": text,
                                        "ack": message,
                                    }),
                                })
                                .unwrap_or_default(),
                            );
                        }
                        WingmanStreamEvent::Completed {
                            flow_id,
                            reply,
                            actions,
                            apps_used,
                            cancelled,
                        } => {
                            let _ = tx_stream.send(
                                serde_json::to_value(RpcNotification {
                                    jsonrpc: "2.0".to_string(),
                                    method: "runtime.event".to_string(),
                                    params: json!({
                                        "kind": "wingman_done",
                                        "flow_id": flow_id,
                                        "reply": reply,
                                        "actions": actions,
                                        "apps_used": apps_used,
                                        "cancelled": cancelled,
                                    }),
                                })
                                .unwrap_or_default(),
                            );
                        }
                    })
                    .await;

                if let Err(err_msg) = res {
                    let _ = tx_events.send(
                        serde_json::to_value(RpcNotification {
                            jsonrpc: "2.0".to_string(),
                            method: "runtime.event".to_string(),
                            params: json!({
                                "kind": "wingman_error",
                                "flow_id": err_flow_id,
                                "message": err_msg,
                            }),
                        })
                        .unwrap_or_default(),
                    );
                }
            });

            RpcResponse::ok(id, json!({ "ok": true, "flow_id": flow_id }))
        }
        "wingman.live_input" => {
            let raw_text = req.params["text"]
                .as_str()
                .or_else(|| req.params["prompt"].as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let flow_id = req.params["flow_id"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| state.wingman_flow.active_flow_id());

            if raw_text.is_empty() {
                return RpcResponse::ok(id, json!({ "ok": true, "kind": "ignored" }));
            }

            let outcome = state.wingman_flow.handle_live_input(&flow_id, &raw_text);
            match outcome {
                LiveInputOutcome::Ignored => {
                    RpcResponse::ok(id, json!({ "ok": true, "kind": "ignored" }))
                }
                LiveInputOutcome::Stopped { state: task_state } => {
                    let _ = out_tx.send(
                        serde_json::to_value(RpcNotification {
                            jsonrpc: "2.0".to_string(),
                            method: "runtime.event".to_string(),
                            params: json!({
                                "kind": "wingman_status_tick",
                                "flow_id": flow_id,
                                "state": task_state,
                            }),
                        })
                        .unwrap_or_default(),
                    );
                    RpcResponse::ok(
                        id,
                        json!({ "ok": true, "kind": "stopped", "state": task_state }),
                    )
                }
                LiveInputOutcome::Paused { state: task_state } => {
                    let _ = out_tx.send(
                        serde_json::to_value(RpcNotification {
                            jsonrpc: "2.0".to_string(),
                            method: "runtime.event".to_string(),
                            params: json!({
                                "kind": "wingman_status_tick",
                                "flow_id": flow_id,
                                "state": task_state,
                            }),
                        })
                        .unwrap_or_default(),
                    );
                    RpcResponse::ok(
                        id,
                        json!({ "ok": true, "kind": "paused", "state": task_state }),
                    )
                }
                LiveInputOutcome::Resumed { state: task_state } => {
                    let _ = out_tx.send(
                        serde_json::to_value(RpcNotification {
                            jsonrpc: "2.0".to_string(),
                            method: "runtime.event".to_string(),
                            params: json!({
                                "kind": "wingman_status_tick",
                                "flow_id": flow_id,
                                "state": task_state,
                            }),
                        })
                        .unwrap_or_default(),
                    );
                    RpcResponse::ok(
                        id,
                        json!({ "ok": true, "kind": "resumed", "state": task_state }),
                    )
                }
                LiveInputOutcome::StatusReport {
                    summary,
                    state: task_state,
                } => {
                    let _ = out_tx.send(
                        serde_json::to_value(RpcNotification {
                            jsonrpc: "2.0".to_string(),
                            method: "runtime.event".to_string(),
                            params: json!({
                                "kind": "wingman_status_report",
                                "flow_id": flow_id,
                                "summary": summary,
                                "state": task_state,
                            }),
                        })
                        .unwrap_or_default(),
                    );
                    RpcResponse::ok(
                        id,
                        json!({
                            "ok": true,
                            "kind": "status_report",
                            "summary": summary,
                            "state": task_state,
                        }),
                    )
                }
                LiveInputOutcome::Steered {
                    text,
                    ack,
                    state: task_state,
                } => {
                    let _ = out_tx.send(
                        serde_json::to_value(RpcNotification {
                            jsonrpc: "2.0".to_string(),
                            method: "runtime.event".to_string(),
                            params: json!({
                                "kind": "wingman_steer_ack",
                                "flow_id": flow_id,
                                "text": text,
                                "ack": ack,
                            }),
                        })
                        .unwrap_or_default(),
                    );
                    let _ = out_tx.send(
                        serde_json::to_value(RpcNotification {
                            jsonrpc: "2.0".to_string(),
                            method: "runtime.event".to_string(),
                            params: json!({
                                "kind": "wingman_status_tick",
                                "flow_id": flow_id,
                                "state": task_state,
                            }),
                        })
                        .unwrap_or_default(),
                    );
                    RpcResponse::ok(
                        id,
                        json!({
                            "ok": true,
                            "kind": "steered",
                            "text": text,
                            "ack": ack,
                            "state": task_state,
                        }),
                    )
                }
                LiveInputOutcome::SideQuestion {
                    text,
                    state: task_state,
                } => {
                    let active_session_hint = req.params["active_session_id"]
                        .as_str()
                        .map(str::trim)
                        .unwrap_or("");
                    let adapter = match state.resolve_provider(active_session_hint).and_then(
                        |opt| match opt {
                            Some(a) => Ok(Some(a)),
                            None => state.resolve_provider(""),
                        },
                    ) {
                        Ok(Some(a)) => a,
                        Ok(None) => {
                            return RpcResponse::err(
                                id,
                                ERR_INTERNAL,
                                "Connect an AI provider in Settings → Providers first.",
                            );
                        }
                        Err(e) => return RpcResponse::err(id, ERR_INTERNAL, e),
                    };
                    let model_override = req.params["model"]
                        .as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                    let input = WingmanTurnInput {
                        flow_id: flow_id.clone(),
                        prompt: text,
                        screen_jpeg_base64: req.params["live_screen_jpeg_base64"]
                            .as_str()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                        screen_media_type: req.params["live_screen_media_type"]
                            .as_str()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                        screen_summary: req.params["live_screen_summary"]
                            .as_str()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                    };
                    let flow_engine = Arc::clone(&state.wingman_flow);
                    let tx_events = out_tx.clone();
                    let fid_clone = flow_id.clone();
                    tokio::spawn(async move {
                        let tx_stream = tx_events.clone();
                        if let Ok(reply) = flow_engine
                            .run_side_question(adapter, model_override, input, move |ev| {
                                if let WingmanStreamEvent::TextDelta { flow_id, delta } = ev {
                                    let _ = tx_stream.send(
                                        serde_json::to_value(RpcNotification {
                                            jsonrpc: "2.0".to_string(),
                                            method: "runtime.event".to_string(),
                                            params: json!({
                                                "kind": "wingman_delta",
                                                "flow_id": flow_id,
                                                "delta": delta,
                                            }),
                                        })
                                        .unwrap_or_default(),
                                    );
                                }
                            })
                            .await
                            && !reply.is_empty()
                        {
                            let snap = flow_engine.task_state_snapshot();
                            let _ = tx_events.send(
                                serde_json::to_value(RpcNotification {
                                    jsonrpc: "2.0".to_string(),
                                    method: "runtime.event".to_string(),
                                    params: json!({
                                        "kind": "wingman_status_report",
                                        "flow_id": fid_clone,
                                        "summary": reply,
                                        "state": snap,
                                        "is_side_question": true,
                                    }),
                                })
                                .unwrap_or_default(),
                            );
                        }
                    });
                    RpcResponse::ok(
                        id,
                        json!({
                            "ok": true,
                            "kind": "side_question",
                            "state": task_state,
                        }),
                    )
                }
                LiveInputOutcome::StartNewTurn { text } => {
                    let active_session_hint = req.params["active_session_id"]
                        .as_str()
                        .map(str::trim)
                        .unwrap_or("");
                    let adapter = match state.resolve_provider(active_session_hint).and_then(
                        |opt| match opt {
                            Some(a) => Ok(Some(a)),
                            None => state.resolve_provider(""),
                        },
                    ) {
                        Ok(Some(a)) => a,
                        Ok(None) => {
                            return RpcResponse::err(
                                id,
                                ERR_INTERNAL,
                                "Connect an AI provider in Settings → Providers first.",
                            );
                        }
                        Err(e) => return RpcResponse::err(id, ERR_INTERNAL, e),
                    };
                    let model_override = req.params["model"]
                        .as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                    let input = WingmanTurnInput {
                        flow_id: flow_id.clone(),
                        prompt: text,
                        screen_jpeg_base64: req.params["live_screen_jpeg_base64"]
                            .as_str()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                        screen_media_type: req.params["live_screen_media_type"]
                            .as_str()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                        screen_summary: req.params["live_screen_summary"]
                            .as_str()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                    };
                    let flow_engine = Arc::clone(&state.wingman_flow);
                    let tx_events = out_tx.clone();
                    let err_flow_id = flow_id.clone();
                    tokio::spawn(async move {
                        let tx_stream = tx_events.clone();
                        let res = flow_engine
                            .run_turn(adapter, model_override, input, move |ev| {
                                let payload = match ev {
                                    WingmanStreamEvent::TextDelta { flow_id, delta } => json!({
                                        "kind": "wingman.reply_delta",
                                        "flow_id": flow_id,
                                        "delta": delta,
                                    }),
                                    WingmanStreamEvent::ActionExecuted {
                                        flow_id,
                                        summary,
                                        app_used,
                                        anchor_rect,
                                    } => json!({
                                        "kind": "wingman_action",
                                        "flow_id": flow_id,
                                        "summary": summary,
                                        "app_used": app_used,
                                        "anchor_rect": anchor_rect,
                                    }),
                                    WingmanStreamEvent::StatusTick { flow_id, state } => json!({
                                        "kind": "wingman_status_tick",
                                        "flow_id": flow_id,
                                        "state": state,
                                    }),
                                    WingmanStreamEvent::StatusReport {
                                        flow_id,
                                        summary,
                                        state,
                                    } => json!({
                                        "kind": "wingman_status_report",
                                        "flow_id": flow_id,
                                        "summary": summary,
                                        "state": state,
                                    }),
                                    WingmanStreamEvent::SteerAck {
                                        flow_id,
                                        text,
                                        message,
                                    } => json!({
                                        "kind": "wingman_steer_ack",
                                        "flow_id": flow_id,
                                        "text": text,
                                        "ack": message,
                                    }),
                                    WingmanStreamEvent::Completed {
                                        flow_id,
                                        reply,
                                        actions,
                                        apps_used,
                                        cancelled,
                                    } => json!({
                                        "kind": "wingman_done",
                                        "flow_id": flow_id,
                                        "reply": reply,
                                        "actions": actions,
                                        "apps_used": apps_used,
                                        "cancelled": cancelled,
                                    }),
                                };
                                let _ = tx_stream.send(
                                    serde_json::to_value(RpcNotification {
                                        jsonrpc: "2.0".to_string(),
                                        method: "runtime.event".to_string(),
                                        params: payload,
                                    })
                                    .unwrap_or_default(),
                                );
                            })
                            .await;
                        if let Err(err_msg) = res {
                            let _ = tx_events.send(
                                serde_json::to_value(RpcNotification {
                                    jsonrpc: "2.0".to_string(),
                                    method: "runtime.event".to_string(),
                                    params: json!({
                                        "kind": "wingman_error",
                                        "flow_id": err_flow_id,
                                        "message": err_msg,
                                    }),
                                })
                                .unwrap_or_default(),
                            );
                        }
                    });
                    RpcResponse::ok(
                        id,
                        json!({ "ok": true, "kind": "start_turn", "flow_id": flow_id }),
                    )
                }
            }
        }
        "wingman.pause" => {
            let flow_id = req.params["flow_id"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| state.wingman_flow.active_flow_id());
            let outcome = state.wingman_flow.handle_live_input(&flow_id, "pause");
            if let LiveInputOutcome::Paused { state: task_state } = outcome {
                let _ = out_tx.send(
                    serde_json::to_value(RpcNotification {
                        jsonrpc: "2.0".to_string(),
                        method: "runtime.event".to_string(),
                        params: json!({
                            "kind": "wingman_status_tick",
                            "flow_id": flow_id,
                            "state": task_state,
                        }),
                    })
                    .unwrap_or_default(),
                );
                RpcResponse::ok(id, json!({ "ok": true, "state": task_state }))
            } else {
                RpcResponse::ok(
                    id,
                    json!({ "ok": true, "state": state.wingman_flow.task_state_snapshot() }),
                )
            }
        }
        "wingman.resume" => {
            let flow_id = req.params["flow_id"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| state.wingman_flow.active_flow_id());
            let outcome = state.wingman_flow.handle_live_input(&flow_id, "resume");
            if let LiveInputOutcome::Resumed { state: task_state } = outcome {
                let _ = out_tx.send(
                    serde_json::to_value(RpcNotification {
                        jsonrpc: "2.0".to_string(),
                        method: "runtime.event".to_string(),
                        params: json!({
                            "kind": "wingman_status_tick",
                            "flow_id": flow_id,
                            "state": task_state,
                        }),
                    })
                    .unwrap_or_default(),
                );
                RpcResponse::ok(id, json!({ "ok": true, "state": task_state }))
            } else {
                RpcResponse::ok(
                    id,
                    json!({ "ok": true, "state": state.wingman_flow.task_state_snapshot() }),
                )
            }
        }
        "wingman.stt_status" => {
            let local_endpoint = req.params["local_endpoint"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let status =
                soteria_runtime::wingman::probe_wingman_stt_status(&state.storage, local_endpoint)
                    .await;
            RpcResponse::ok(id, serde_json::to_value(status).unwrap_or_default())
        }
        "wingman.transcribe" => {
            let transcribe_req: soteria_runtime::wingman::WingmanTranscribeRequest =
                match serde_json::from_value(req.params.clone()) {
                    Ok(r) => r,
                    Err(e) => {
                        return RpcResponse::err(
                            id,
                            ERR_INVALID_PARAMS,
                            format!("Invalid wingman.transcribe params: {e}"),
                        );
                    }
                };
            let result =
                soteria_runtime::wingman::transcribe_wingman_audio(&state.storage, transcribe_req)
                    .await;
            RpcResponse::ok(id, serde_json::to_value(result).unwrap_or_default())
        }
        "run.submit_turn" => {
            let Some(sid) = req.params["session_id"].as_str() else {
                return RpcResponse::err(id, ERR_INVALID_PARAMS, "Missing session_id");
            };
            let prompt = req.params["prompt"]
                .as_str()
                .map(str::trim)
                .unwrap_or("")
                .to_string();
            let attachments: Vec<soteria_runtime::UserTurnAttachment> = req
                .params
                .get("attachments")
                .cloned()
                .and_then(|v| serde_json::from_value(v).ok())
                .unwrap_or_default();
            if prompt.is_empty() && attachments.is_empty() {
                return RpcResponse::err(id, ERR_INVALID_PARAMS, "Prompt cannot be empty");
            }
            let session = match state.get_or_resume_session(sid).await {
                Ok(s) => s,
                Err(e) => return RpcResponse::err(id, ERR_INTERNAL, e),
            };
            if session.diagnostics().model.is_none() {
                return RpcResponse::err(
                    id,
                    ERR_INTERNAL,
                    "No AI provider configured yet. Add an API key or select a profile in Settings.",
                );
            }
            if let Err(validation_err) = session.validate_attachments_for_model(&attachments) {
                return RpcResponse::err(id, ERR_INVALID_PARAMS, validation_err);
            }

            let wingman_mode = req.params["wingman_mode"].as_bool().unwrap_or(false)
                || sid == soteria_storage::WINGMAN_STANDALONE_SESSION_ID;

            // Auto-title blank chat sessions with an immediate fallback snippet, then upgrade to a
            // concise LLM-generated topic title in the background after the first turn completes.
            // Never auto-title standalone Wingman turns!
            let mut auto_title_fallback: Option<String> = None;
            if !wingman_mode
                && sid != soteria_storage::WINGMAN_STANDALONE_SESSION_ID
                && let Ok(Some(rec)) = state.storage.session(sid)
                && rec.title.as_deref().is_none_or(|t| {
                    t.trim().is_empty() || t.trim().eq_ignore_ascii_case("New chat")
                })
            {
                let snippet: String = prompt
                    .lines()
                    .next()
                    .unwrap_or("")
                    .chars()
                    .take(48)
                    .collect();
                let clean = snippet.trim().to_string();
                if !clean.is_empty() {
                    let _ = state.storage.rename_session(sid, &clean);
                    auto_title_fallback = Some(clean);
                }
            }

            if let Some(mode_str) = req.params["permission_mode"]
                .as_str()
                .and_then(PermissionMode::from_wire)
            {
                state.save_default_permission_mode(mode_str).await;
                if let Some(ws) = session.workspace_root()
                    && mode_str != PermissionMode::ReadOnly
                {
                    let _ = state.storage.remember_workspace(ws, true);
                }
                if session.permission_mode() != mode_str {
                    let _ = session.set_permission_mode(mode_str, false);
                }
            }
            if let Some(effort) = req.params["reasoning_effort"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let _ = session.configure_reasoning(effort, false);
            }

            let mut control_apps: Vec<String> = req.params["control_apps"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            if control_apps.is_empty() && session.permission_mode() != PermissionMode::ReadOnly {
                control_apps.push("*".to_string());
            }
            let prefer_background = req.params["prefer_background"].as_bool().unwrap_or(true);
            let operating_mode = if wingman_mode {
                soteria_runtime::WingmanOperatingMode::SecondCursor
            } else {
                soteria_runtime::WingmanOperatingMode::from_wire(
                    req.params["wingman_operating_mode"].as_str(),
                    prefer_background,
                )
            };
            let (live_frame_b64, live_frame_mime) = if let Some(jpg) =
                req.params["live_screen_jpeg_base64"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            {
                let mime = req.params["live_screen_media_type"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("image/jpeg");
                (Some(jpg.to_string()), Some(mime.to_string()))
            } else if let Some(png) = req.params["live_screen_png_base64"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let mime = req.params["live_screen_media_type"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or("image/png");
                (Some(png.to_string()), Some(mime.to_string()))
            } else {
                (None, None)
            };
            let live_screen_summary = req.params["live_screen_summary"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let live_screen = if live_frame_b64.is_some() || live_screen_summary.is_some() {
                Some(soteria_runtime::LiveScreenTurnContext {
                    frame_png_base64: live_frame_b64,
                    frame_media_type: live_frame_mime,
                    summary: live_screen_summary,
                })
            } else {
                None
            };
            let session = session
                .with_control_apps(control_apps)
                .with_prefer_background(operating_mode.prefer_background())
                .with_wingman_mode(wingman_mode)
                .with_wingman_operating_mode(operating_mode);
            state
                .sessions
                .lock()
                .await
                .insert(sid.to_string(), session.clone());

            {
                let mut stores = state.ui_stores.lock().await;
                stores.entry(sid.to_string()).or_default().begin_turn();
            }

            let mut rx = session.subscribe();
            let tx_events = out_tx.clone();
            let turn_session = session.clone();
            let title_session = session.clone();
            let title_events = out_tx.clone();
            let title_storage = state.storage.clone();
            let title_prompt = prompt.clone();
            let daemon_state = Arc::clone(state);
            let turn_sid = sid.to_string();
            let title_sid = sid.to_string();
            tokio::spawn(async move {
                let forward = tokio::spawn(async move {
                    loop {
                        match rx.recv().await {
                            Ok(ev) => {
                                let should_stop = matches!(
                                    ev,
                                    RuntimeEvent::TurnCompleted { .. }
                                        | RuntimeEvent::SessionDisposed { .. }
                                );
                                match &ev {
                                    RuntimeEvent::ProviderFailure { category, .. }
                                        if category == "model_retired"
                                            || category == "model_not_found" =>
                                    {
                                        if let Ok(Some(Some(profile_id))) =
                                            daemon_state.storage.profile_assignment(&turn_sid)
                                        {
                                            let failed_model = daemon_state
                                                .storage
                                                .session(&turn_sid)
                                                .ok()
                                                .flatten()
                                                .and_then(|s| s.model)
                                                .filter(|m| !m.trim().is_empty())
                                                .or_else(|| {
                                                    daemon_state.storage.profiles().ok().and_then(
                                                        |ps| {
                                                            ps.into_iter()
                                                                .find(|p| p.id == profile_id)
                                                                .map(|p| p.model)
                                                        },
                                                    )
                                                });
                                            if let Some(model_id) = failed_model {
                                                let normalized = model_id
                                                    .trim()
                                                    .strip_prefix("models/")
                                                    .unwrap_or(model_id.trim())
                                                    .to_ascii_lowercase();
                                                if !normalized.is_empty() {
                                                    daemon_state
                                                        .retired_models
                                                        .lock()
                                                        .await
                                                        .entry(profile_id)
                                                        .or_default()
                                                        .insert(normalized);
                                                }
                                            }
                                        }
                                    }
                                    RuntimeEvent::UiStream { event, .. } => {
                                        let valid = {
                                            let mut stores = daemon_state.ui_stores.lock().await;
                                            stores
                                                .entry(turn_sid.clone())
                                                .or_default()
                                                .apply_event(event)
                                        };
                                        if let Err(reason) = valid {
                                            tracing::warn!(
                                                "Dropped invalid UI stream event: {reason}"
                                            );
                                            continue;
                                        }
                                    }
                                    RuntimeEvent::TurnCompleted { cancelled, .. } => {
                                        let mut stores = daemon_state.ui_stores.lock().await;
                                        let store = stores.entry(turn_sid.clone()).or_default();
                                        if *cancelled {
                                            store.cancel_turn();
                                        } else {
                                            store.finish_turn();
                                            if let Some(expected_fallback) =
                                                auto_title_fallback.take()
                                            {
                                                let ts = title_session.clone();
                                                let tdb = title_storage.clone();
                                                let tev = title_events.clone();
                                                let tsid = title_sid.clone();
                                                let tprompt = title_prompt.clone();
                                                tokio::spawn(async move {
                                                    if let Some(topic) =
                                                        ts.suggest_topic_title(&tprompt).await
                                                        && let Ok(Some(cur)) = tdb.session(&tsid)
                                                        && cur.title.as_deref().map(str::trim)
                                                            == Some(expected_fallback.as_str())
                                                        && tdb.rename_session(&tsid, &topic).is_ok()
                                                    {
                                                        let note = RpcNotification {
                                                            jsonrpc: "2.0".to_string(),
                                                            method: "runtime.event".to_string(),
                                                            params: json!({
                                                                "kind": "session_titled",
                                                                "session_id": tsid,
                                                                "title": topic,
                                                            }),
                                                        };
                                                        let _ = tev.send(
                                                            serde_json::to_value(&note)
                                                                .unwrap_or(Value::Null),
                                                        );
                                                    }
                                                });
                                            }
                                        }
                                    }
                                    _ => {}
                                }
                                let note = map_runtime_event(&ev);
                                let _ = tx_events
                                    .send(serde_json::to_value(&note).unwrap_or(Value::Null));
                                if should_stop {
                                    break;
                                }
                            }
                            Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                        }
                    }
                });
                let _ = turn_session
                    .submit_user_turn_with_attachments(&prompt, attachments, live_screen)
                    .await;
                let _ = forward.await;
            });

            RpcResponse::ok(id, json!({ "accepted": true, "session_id": sid }))
        }
        "run.approve_action" => {
            let (Some(sid), Some(req_id), Some(choice_str)) = (
                req.params["session_id"].as_str(),
                req.params["request_id"].as_str(),
                req.params["choice"].as_str(),
            ) else {
                return RpcResponse::err(
                    id,
                    ERR_INVALID_PARAMS,
                    "Missing session_id, request_id, or choice",
                );
            };
            let session = match state.get_or_resume_session(sid).await {
                Ok(s) => s,
                Err(e) => return RpcResponse::err(id, ERR_INTERNAL, e),
            };
            let resolved = if choice_str == "allow_session_prefix" {
                session.resolve_permission_with_prefix(req_id)
            } else {
                let choice = match choice_str {
                    "allow_once" => ApprovalChoice::AllowOnce,
                    "allow_session" => ApprovalChoice::AllowSession,
                    _ => ApprovalChoice::Deny,
                };
                session.resolve_permission(req_id, choice)
            };
            RpcResponse::ok(id, json!({ "resolved": resolved }))
        }
        "run.cancel" => {
            let Some(sid) = req.params["session_id"].as_str() else {
                return RpcResponse::err(id, ERR_INVALID_PARAMS, "Missing session_id");
            };
            let cancelled = match state.sessions.lock().await.get(sid).cloned() {
                Some(s) => s.cancel_active_turn(),
                None => false,
            };
            RpcResponse::ok(id, json!({ "cancelled": cancelled }))
        }
        "settings.get" => {
            let profiles = state.storage.profiles().unwrap_or_default();
            let active_profile_id = state
                .storage
                .profile_assignment("")
                .ok()
                .flatten()
                .flatten();
            let env_provider = ResolvedProviderConfig::from_env().map(|c| {
                json!({
                    "provider": c.kind.display_name(),
                    "model": c.model,
                })
            });
            let safe_profiles: Vec<Value> = profiles
                .into_iter()
                .map(|p| {
                    let cred_mode = match p.credential.as_str() {
                        "" | "none" => "none",
                        "environment" => "environment",
                        _ => "keychain",
                    };
                    json!({
                        "id": p.id,
                        "name": p.name,
                        "provider": p.provider,
                        "endpoint": p.endpoint,
                        "model": p.model,
                        "credential_mode": cred_mode,
                        "has_key": cred_mode == "keychain",
                        "active": active_profile_id.as_deref() == Some(p.id.as_str()),
                    })
                })
                .collect();
            let config_dir = state.storage.config_dir().to_path_buf();
            let plugins =
                soteria_runtime::PluginManager::load(&config_dir, &config_dir, TrustMode::ReadOnly)
                    .list()
                    .into_iter()
                    .map(|p| {
                        json!({
                            "name": p.name,
                            "version": p.version,
                            "description": p.description,
                            "enabled": p.enabled,
                        })
                    })
                    .collect::<Vec<_>>();
            let mcp_servers: Vec<Value> =
                soteria_runtime::McpManager::load(&config_dir, &config_dir)
                    .list()
                    .into_iter()
                    .map(|m| {
                        json!({
                            "name": m.name,
                            "status": format!("{:?}", m.status),
                            "tool_count": m.tools.len(),
                        })
                    })
                    .collect();
            let mut prefs_map: BTreeMap<String, Value> = BTreeMap::new();
            if let Ok(prefs) = state.storage.load_preferences()
                && let Ok(val) = serde_json::to_value(prefs)
                && let Some(obj) = val.as_object()
            {
                for (k, v) in obj {
                    prefs_map.insert(k.clone(), v.clone());
                }
            }
            RpcResponse::ok(
                id,
                json!({
                    "profiles": safe_profiles,
                    "env_provider": env_provider,
                    "plugins": plugins,
                    "mcp_servers": mcp_servers,
                    "preferences": prefs_map,
                    "config_dir": config_dir.display().to_string(),
                }),
            )
        }
        "settings.usage" => {
            let days = req.params["days"]
                .as_u64()
                .and_then(|d| u32::try_from(d).ok())
                .filter(|&d| d > 0 && d <= 3650);
            match state.storage.usage_summary(days) {
                Ok(summary) => RpcResponse::ok(
                    id,
                    serde_json::to_value(summary).unwrap_or_else(|_| json!({})),
                ),
                Err(e) => RpcResponse::err(id, ERR_INTERNAL, e.to_string()),
            }
        }
        "settings.provider_routes" => {
            let routes: Vec<Value> = soteria_runtime::profiles::ROUTES
                .iter()
                .map(|r| {
                    json!({
                        "id": r.id,
                        "display_name": r.kind.display_name(),
                        "endpoint": r.endpoint,
                        "model": r.model,
                    })
                })
                .collect();
            RpcResponse::ok(
                id,
                json!({
                    "routes": routes,
                    "config_dir": state.storage.config_dir().display().to_string(),
                }),
            )
        }
        "settings.test_provider" => {
            let route_id = req.params["route_id"]
                .as_str()
                .map(str::trim)
                .unwrap_or("custom");
            let endpoint = req.params["endpoint"].as_str().map(str::trim).unwrap_or("");
            let model_raw = req.params["model"].as_str().map(str::trim).unwrap_or("");
            let model = if model_raw.is_empty() {
                "probe-model"
            } else {
                model_raw
            };
            let api_key = req.params["api_key"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let profile_id = req.params["profile_id"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty());

            let probe_result = if let (None, Some(pid)) = (api_key, profile_id) {
                let profiles = match state.storage.profiles() {
                    Ok(p) => p,
                    Err(e) => return RpcResponse::err(id, ERR_INTERNAL, e.to_string()),
                };
                let Some(mut existing) = profiles.into_iter().find(|p| p.id == pid) else {
                    return RpcResponse::err(id, ERR_INVALID_PARAMS, "Profile not found");
                };
                if !endpoint.is_empty() {
                    existing.endpoint = endpoint.to_string();
                }
                if !model_raw.is_empty() {
                    existing.model = model_raw.to_string();
                }
                existing.provider = route_id.to_string();
                tokio::time::timeout(
                    std::time::Duration::from_secs(12),
                    soteria_runtime::profiles::probe_catalog(state.storage.clone(), existing),
                )
                .await
            } else {
                let adapter = match soteria_runtime::profiles::build_role_adapter(
                    route_id, endpoint, model, api_key,
                ) {
                    Ok(a) => a,
                    Err(e) => return RpcResponse::err(id, ERR_INVALID_PARAMS, e),
                };
                tokio::time::timeout(std::time::Duration::from_secs(12), async move {
                    adapter
                        .list_model_catalog()
                        .await
                        .map_err(|e| e.to_string())
                })
                .await
            };

            match probe_result {
                Ok(Ok(discovered)) => {
                    let kind = catalog::provider_kind_for(route_id, endpoint);
                    let chat_models: Vec<String> = discovered
                        .iter()
                        .filter(|m| catalog::is_discovered_chat_model(kind, endpoint, m))
                        .map(|m| m.id.clone())
                        .collect();
                    let sample: Vec<String> = if chat_models.is_empty() {
                        discovered.iter().map(|m| m.id.clone()).take(200).collect()
                    } else {
                        chat_models.into_iter().take(200).collect()
                    };
                    let count = sample.len();
                    if let Some(pid) = profile_id {
                        state
                            .model_cache
                            .lock()
                            .await
                            .insert(pid.to_string(), discovered);
                    }
                    RpcResponse::ok(
                        id,
                        json!({
                            "ok": true,
                            "count": count,
                            "models": sample,
                        }),
                    )
                }
                Ok(Err(e)) => RpcResponse::err(id, ERR_INTERNAL, e),
                Err(_) => RpcResponse::err(
                    id,
                    ERR_INTERNAL,
                    "Connection timed out after 12s while checking endpoint.",
                ),
            }
        }
        "settings.save_provider" => {
            let (Some(name), Some(route_id), Some(endpoint), Some(model)) = (
                req.params["name"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty()),
                req.params["route_id"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty()),
                req.params["endpoint"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty()),
                req.params["model"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty()),
            ) else {
                return RpcResponse::err(
                    id,
                    ERR_INVALID_PARAMS,
                    "Name, provider type, API endpoint, and model are required.",
                );
            };

            let incoming_id = req.params["id"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let api_key = req.params["api_key"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let use_env = req.params["use_env"].as_bool().unwrap_or(false);

            let existing = if let Some(pid) = incoming_id {
                state
                    .storage
                    .profiles()
                    .unwrap_or_default()
                    .into_iter()
                    .find(|p| p.id == pid)
            } else {
                None
            };

            let profile_id = incoming_id
                .map(str::to_string)
                .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
            let credential = if use_env {
                "environment".to_string()
            } else if let Some(prev) = existing {
                prev.credential
            } else {
                "none".to_string()
            };

            let profile = soteria_storage::ProviderProfile {
                id: profile_id.clone(),
                name: name.to_string(),
                provider: route_id.to_string(),
                endpoint: endpoint.to_string(),
                model: model.to_string(),
                credential,
            };

            let sid = req.params["session_id"].as_str().unwrap_or("");
            let session = if !sid.is_empty() {
                match state.get_or_resume_session(sid).await {
                    Ok(s) => s,
                    Err(e) => return RpcResponse::err(id, ERR_INTERNAL, e),
                }
            } else {
                let fallback_provider = state.resolve_provider("").unwrap_or(None);
                match state.reusable_or_new_standalone(fallback_provider) {
                    Ok(s) => s,
                    Err(e) => return RpcResponse::err(id, ERR_INTERNAL, e),
                }
            };

            let can_probe_without_keychain =
                use_env || api_key.is_some() || profile.credential == "none";
            let inline_key = if use_env { None } else { api_key };
            match soteria_runtime::profiles::save(&session, profile.clone(), inline_key) {
                Ok(()) => {
                    state.evict_idle_sessions_except(&session.session_id).await;
                    state.model_cache.lock().await.remove(&profile_id);
                    state.retired_models.lock().await.remove(&profile_id);
                    let mut live_count: Option<usize> = None;
                    let mut live_error: Option<String> = None;
                    let mut sample_models: Vec<String> = Vec::new();
                    if can_probe_without_keychain {
                        let probe_outcome = if let Some(raw_key) = inline_key {
                            match soteria_runtime::profiles::build_role_adapter(
                                route_id,
                                endpoint,
                                model,
                                Some(raw_key),
                            ) {
                                Ok(adapter) => tokio::time::timeout(
                                    std::time::Duration::from_secs(8),
                                    async move {
                                        adapter
                                            .list_model_catalog()
                                            .await
                                            .map_err(|e| e.to_string())
                                    },
                                )
                                .await
                                .unwrap_or_else(|_| Err("Timed out fetching models".to_string())),
                                Err(e) => Err(e),
                            }
                        } else {
                            tokio::time::timeout(
                                std::time::Duration::from_secs(8),
                                soteria_runtime::profiles::probe_catalog(
                                    state.storage.clone(),
                                    profile,
                                ),
                            )
                            .await
                            .unwrap_or_else(|_| Err("Timed out fetching models".to_string()))
                        };
                        match probe_outcome {
                            Ok(discovered) => {
                                let kind = catalog::provider_kind_for(route_id, endpoint);
                                let chat_ids: Vec<String> = discovered
                                    .iter()
                                    .filter(|m| {
                                        catalog::is_discovered_chat_model(kind, endpoint, m)
                                    })
                                    .map(|m| m.id.clone())
                                    .collect();
                                live_count = Some(if chat_ids.is_empty() {
                                    discovered.len()
                                } else {
                                    chat_ids.len()
                                });
                                sample_models = if chat_ids.is_empty() {
                                    discovered.iter().map(|m| m.id.clone()).take(200).collect()
                                } else {
                                    chat_ids.into_iter().take(200).collect()
                                };
                                state
                                    .model_cache
                                    .lock()
                                    .await
                                    .insert(profile_id.clone(), discovered);
                            }
                            Err(e) => {
                                live_error = Some(e);
                            }
                        }
                    }
                    RpcResponse::ok(
                        id,
                        json!({
                            "ok": true,
                            "id": profile_id,
                            "name": name,
                            "provider": route_id,
                            "model": model,
                            "live_count": live_count,
                            "live_error": live_error,
                            "models": sample_models,
                        }),
                    )
                }
                Err(e) => RpcResponse::err(id, ERR_INTERNAL, e),
            }
        }
        "settings.delete_provider" => {
            let Some(profile_id) = req.params["profile_id"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                return RpcResponse::err(id, ERR_INVALID_PARAMS, "Missing profile_id");
            };
            let profiles = match state.storage.profiles() {
                Ok(p) => p,
                Err(e) => return RpcResponse::err(id, ERR_INTERNAL, e.to_string()),
            };
            let Some(profile) = profiles.into_iter().find(|p| p.id == profile_id) else {
                return RpcResponse::err(id, ERR_INVALID_PARAMS, "Profile not found");
            };
            let sid = req.params["session_id"].as_str().unwrap_or("");
            let session = match state.metadata_session(sid).await {
                Ok(s) => s,
                Err(e) => return RpcResponse::err(id, ERR_INTERNAL, e),
            };
            match soteria_runtime::profiles::remove(&session, &profile) {
                Ok(()) => {
                    state.evict_idle_sessions_except(&session.session_id).await;
                    state.model_cache.lock().await.remove(profile_id);
                    state.retired_models.lock().await.remove(profile_id);
                    RpcResponse::ok(id, json!({ "ok": true, "deleted_id": profile_id }))
                }
                Err(e) => RpcResponse::err(id, ERR_INTERNAL, e),
            }
        }
        "settings.select_profile" => {
            let Some(profile_id) = req.params["profile_id"].as_str() else {
                return RpcResponse::err(id, ERR_INVALID_PARAMS, "Missing profile_id");
            };
            let profiles = match state.storage.profiles() {
                Ok(p) => p,
                Err(e) => return RpcResponse::err(id, ERR_INTERNAL, e.to_string()),
            };
            let Some(profile) = profiles.into_iter().find(|p| p.id == profile_id) else {
                return RpcResponse::err(id, ERR_INVALID_PARAMS, "Profile not found");
            };
            let sid = req.params["session_id"].as_str().unwrap_or("");
            let session = if !sid.is_empty() {
                match state.get_or_resume_session(sid).await {
                    Ok(s) => s,
                    Err(e) => return RpcResponse::err(id, ERR_INTERNAL, e),
                }
            } else {
                let fallback_provider = state.resolve_provider("").unwrap_or(None);
                match state.reusable_or_new_standalone(fallback_provider) {
                    Ok(s) => s,
                    Err(e) => return RpcResponse::err(id, ERR_INTERNAL, e),
                }
            };
            match soteria_runtime::profiles::select(&session, &profile) {
                Ok(()) => {
                    state.evict_idle_sessions_except(&session.session_id).await;
                    RpcResponse::ok(
                        id,
                        json!({ "ok": true, "model": profile.model, "provider": profile.provider }),
                    )
                }
                Err(e) => RpcResponse::err(id, ERR_INTERNAL, e),
            }
        }
        "daemon.prepare_shutdown" => {
            let _ = state.shutdown_tx.send(true);
            RpcResponse::ok(id, json!({ "ok": true }))
        }
        "thread.agent_diff" => {
            let sid = req.params["session_id"]
                .as_str()
                .or_else(|| req.params["thread_id"].as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let Some(sid) = sid else {
                return RpcResponse::err(id, ERR_INVALID_PARAMS, "Missing session_id or thread_id");
            };
            let max_lines = req.params["max_lines"].as_u64().unwrap_or(3000).min(8000) as usize;
            let ws_root = state
                .storage
                .session(sid)
                .ok()
                .flatten()
                .and_then(|s| s.workspace_root.map(PathBuf::from));
            let changes = match state.storage.list_thread_agent_changes(sid) {
                Ok(c) => c,
                Err(e) => return RpcResponse::err(id, ERR_INTERNAL, e.to_string()),
            };
            let report = diff::compute_thread_agent_diff(&changes, ws_root.as_deref(), max_lines);
            RpcResponse::ok(id, serde_json::to_value(report).unwrap_or(Value::Null))
        }
        "workspace.diff" => {
            let scope = DiffScope::parse(req.params["scope"].as_str());
            let max_lines = req.params["max_lines"].as_u64().unwrap_or(3000).min(8000) as usize;
            if scope == DiffScope::Agent {
                let sid = req.params["session_id"]
                    .as_str()
                    .or_else(|| req.params["thread_id"].as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let Some(sid) = sid else {
                    return RpcResponse::err(
                        id,
                        ERR_INVALID_PARAMS,
                        "Missing session_id for agent diff scope",
                    );
                };
                let ws_root = req.params["workspace_root"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from)
                    .or_else(|| {
                        state
                            .storage
                            .session(sid)
                            .ok()
                            .flatten()
                            .and_then(|s| s.workspace_root.map(PathBuf::from))
                    });
                let changes = match state.storage.list_thread_agent_changes(sid) {
                    Ok(c) => c,
                    Err(e) => return RpcResponse::err(id, ERR_INTERNAL, e.to_string()),
                };
                let report =
                    diff::compute_thread_agent_diff(&changes, ws_root.as_deref(), max_lines);
                return RpcResponse::ok(id, serde_json::to_value(report).unwrap_or(Value::Null));
            }
            let ws_root = req.params["workspace_root"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
                .or_else(|| {
                    req.params["session_id"]
                        .as_str()
                        .and_then(|sid| state.storage.session(sid).ok().flatten())
                        .and_then(|s| s.workspace_root.map(PathBuf::from))
                });
            let Some(root) = ws_root else {
                return RpcResponse::err(
                    id,
                    ERR_INVALID_PARAMS,
                    "Missing workspace_root or project session_id",
                );
            };
            let report = compute_workspace_diff(&root, scope, max_lines);
            RpcResponse::ok(id, serde_json::to_value(report).unwrap_or(Value::Null))
        }
        "runtime.inspect" => {
            let sid = req.params["session_id"].as_str().unwrap_or("");
            let session = match state.metadata_session(sid).await {
                Ok(s) => s,
                Err(e) => return RpcResponse::err(id, ERR_INTERNAL, e),
            };
            let snapshot = session.runtime_inspection_snapshot();
            let blocks = session.runtime_inspection_ui_blocks();
            if !sid.is_empty() {
                let mut stores = state.ui_stores.lock().await;
                let store = stores.entry(sid.to_string()).or_default();
                store.begin_turn();
                for b in &blocks {
                    let _ = store.apply_event(&UiStreamEvent::Ui { block: b.clone() });
                }
                store.finish_turn();
            }
            RpcResponse::ok(
                id,
                json!({
                    "snapshot": snapshot,
                    "blocks": blocks,
                }),
            )
        }
        "image_gen.get" => {
            let store = soteria_runtime::ImageGenerationStore::open_default();
            let snap = store.snapshot();
            RpcResponse::ok(id, serde_json::to_value(snap).unwrap_or_else(|_| json!({})))
        }
        "image_gen.list_backends" => {
            let store = soteria_runtime::ImageGenerationStore::open_default();
            let snap = store.snapshot();
            let summaries = store.list_backend_summaries();
            RpcResponse::ok(
                id,
                json!({
                    "active_backend_id": snap.active_backend_id,
                    "backends": summaries,
                }),
            )
        }
        "image_gen.upsert" => {
            let store = soteria_runtime::ImageGenerationStore::open_default();
            let entry = soteria_runtime::ImageBackendConfig {
                id: req.params["id"].as_str().unwrap_or("").to_string(),
                name: req.params["name"].as_str().unwrap_or("").to_string(),
                kind: soteria_runtime::ImageBackendKind::from_str_loose(
                    req.params["kind"].as_str().unwrap_or("openai_compatible"),
                ),
                base_url: req.params["base_url"].as_str().unwrap_or("").to_string(),
                model: req.params["model"].as_str().unwrap_or("").to_string(),
                default_size: req.params["default_size"]
                    .as_str()
                    .unwrap_or("1024x1024")
                    .to_string(),
                default_ratio: req.params["default_ratio"]
                    .as_str()
                    .unwrap_or("1:1")
                    .to_string(),
                has_api_key: false,
                quantize: req.params["quantize"].as_u64().map(|v| v as u8),
                steps: req.params["steps"].as_u64().map(|v| v as u32),
                local_status: None,
                local_path: None,
                local_progress: None,
                local_progress_fraction: None,
                local_error: None,
            };
            let api_key = req.params.get("api_key").and_then(Value::as_str);
            let set_active = req.params["set_active"].as_bool().unwrap_or(false);
            match store.upsert_backend(entry, api_key, set_active) {
                Ok(snap) => {
                    RpcResponse::ok(id, serde_json::to_value(snap).unwrap_or_else(|_| json!({})))
                }
                Err(e) => RpcResponse::err(id, ERR_INVALID_PARAMS, e),
            }
        }
        "image_gen.check_local_runtime" => {
            let status = soteria_runtime::check_local_runtime();
            RpcResponse::ok(
                id,
                serde_json::to_value(status).unwrap_or_else(|_| json!({})),
            )
        }
        "image_gen.pull_local_model" => {
            let store = soteria_runtime::ImageGenerationStore::open_default();
            let model = req.params["model"].as_str().unwrap_or("");
            let quantize = req.params["quantize"].as_u64().map(|v| v as u8);
            match soteria_runtime::start_local_model_pull(&store, model, quantize) {
                Ok(snap) => {
                    RpcResponse::ok(id, serde_json::to_value(snap).unwrap_or_else(|_| json!({})))
                }
                Err(e) => RpcResponse::err(id, ERR_INVALID_PARAMS, e),
            }
        }
        "image_gen.cancel_local_model_pull" => {
            let store = soteria_runtime::ImageGenerationStore::open_default();
            let model = req.params["model"].as_str().unwrap_or("");
            let quantize = req.params["quantize"].as_u64().map(|v| v as u8);
            match soteria_runtime::cancel_local_model_pull(&store, model, quantize) {
                Ok(snap) => {
                    RpcResponse::ok(id, serde_json::to_value(snap).unwrap_or_else(|_| json!({})))
                }
                Err(e) => RpcResponse::err(id, ERR_INTERNAL, e),
            }
        }
        "image_gen.delete_local_model" => {
            let store = soteria_runtime::ImageGenerationStore::open_default();
            let model = req.params["model"].as_str().unwrap_or("");
            let quantize = req.params["quantize"].as_u64().map(|v| v as u8);
            match soteria_runtime::delete_local_model(&store, model, quantize) {
                Ok(snap) => {
                    RpcResponse::ok(id, serde_json::to_value(snap).unwrap_or_else(|_| json!({})))
                }
                Err(e) => RpcResponse::err(id, ERR_INTERNAL, e),
            }
        }
        "image_gen.set_active" => {
            let store = soteria_runtime::ImageGenerationStore::open_default();
            let target_id = req.params["id"].as_str().unwrap_or("");
            match store.set_active(target_id) {
                Ok(snap) => {
                    RpcResponse::ok(id, serde_json::to_value(snap).unwrap_or_else(|_| json!({})))
                }
                Err(e) => RpcResponse::err(id, ERR_INVALID_PARAMS, e),
            }
        }
        "image_gen.delete" => {
            let store = soteria_runtime::ImageGenerationStore::open_default();
            let target_id = req.params["id"].as_str().unwrap_or("");
            match store.delete_backend(target_id) {
                Ok(snap) => {
                    RpcResponse::ok(id, serde_json::to_value(snap).unwrap_or_else(|_| json!({})))
                }
                Err(e) => RpcResponse::err(id, ERR_INTERNAL, e),
            }
        }
        "memory.get" => {
            let store = soteria_runtime::UserMemoryStore::open_default();
            let snap = store.snapshot();
            RpcResponse::ok(id, serde_json::to_value(snap).unwrap_or_else(|_| json!({})))
        }
        "memory.save_markdown" => {
            let markdown = req.params["markdown"].as_str().unwrap_or("");
            let store = soteria_runtime::UserMemoryStore::open_default();
            match store.save_edited_memory_markdown(markdown) {
                Ok(snap) => {
                    RpcResponse::ok(id, serde_json::to_value(snap).unwrap_or_else(|_| json!({})))
                }
                Err(e) => RpcResponse::err(id, ERR_INTERNAL, e),
            }
        }
        "memory.add_entry" => {
            let fact = req.params["fact"].as_str().unwrap_or("");
            let category = req.params["category"]
                .as_str()
                .map(soteria_runtime::MemoryCategory::from_str_loose)
                .unwrap_or(soteria_runtime::MemoryCategory::IdentityPreferences);
            let store = soteria_runtime::UserMemoryStore::open_default();
            match store.save_fact(fact, category, None) {
                Ok(_) => {
                    let snap = store.snapshot();
                    RpcResponse::ok(id, serde_json::to_value(snap).unwrap_or_else(|_| json!({})))
                }
                Err(e) => RpcResponse::err(id, ERR_INVALID_PARAMS, e),
            }
        }
        "memory.delete_entry" => {
            let query = req.params["query"].as_str().unwrap_or("");
            let store = soteria_runtime::UserMemoryStore::open_default();
            match store.forget(query) {
                Ok(removed) => {
                    let snap = store.snapshot();
                    let mut val = serde_json::to_value(snap).unwrap_or_else(|_| json!({}));
                    if let Some(obj) = val.as_object_mut() {
                        obj.insert("removed".into(), json!(removed));
                    }
                    RpcResponse::ok(id, val)
                }
                Err(e) => RpcResponse::err(id, ERR_INVALID_PARAMS, e),
            }
        }
        "memory.set_auto_distill" => {
            let enabled = req.params["enabled"].as_bool().unwrap_or(true);
            let store = soteria_runtime::UserMemoryStore::open_default();
            match store.set_auto_distill(enabled) {
                Ok(_) => {
                    let snap = store.snapshot();
                    RpcResponse::ok(id, serde_json::to_value(snap).unwrap_or_else(|_| json!({})))
                }
                Err(e) => RpcResponse::err(id, ERR_INTERNAL, e),
            }
        }
        "memory.clear" => {
            let store = soteria_runtime::UserMemoryStore::open_default();
            match store.clear_all() {
                Ok(()) => {
                    let snap = store.snapshot();
                    RpcResponse::ok(id, serde_json::to_value(snap).unwrap_or_else(|_| json!({})))
                }
                Err(e) => RpcResponse::err(id, ERR_INTERNAL, e),
            }
        }
        "command.list" => {
            // Keep setup/admin/CLI-only commands out of the desktop app slash popup;
            // they belong in Settings, composer pills, or right-click menus.
            const GUI_SLASH_COMMANDS: &[&str] = &[
                "/export", "/status", "/cost", "/context", "/compact", "/doctor", "/rename",
                "/branch", "/memory", "/skills", "/mcp", "/plugin", "/agents", "/tasks",
                "/version",
            ];
            let commands: Vec<Value> = soteria_runtime::commands::COMMANDS
                .iter()
                .map(|c| {
                    json!({
                        "slash": c.slash,
                        "arguments": c.arguments,
                        "label": c.label,
                        "category": c.category,
                        "aliases": c.aliases,
                        "gui_visible": GUI_SLASH_COMMANDS.contains(&c.slash),
                    })
                })
                .collect();
            RpcResponse::ok(id, json!({ "commands": commands }))
        }
        "command.execute" => {
            let Some(input) = req.params["input"]
                .as_str()
                .map(str::trim)
                .filter(|s| s.starts_with('/'))
            else {
                return RpcResponse::err(
                    id,
                    ERR_INVALID_PARAMS,
                    "Expected a slash command starting with '/'",
                );
            };
            let sid = req.params["session_id"].as_str().unwrap_or("");
            let session = match state.metadata_session(sid).await {
                Ok(s) => s,
                Err(e) => return RpcResponse::err(id, ERR_INTERNAL, e),
            };
            let (spec, args) = match soteria_runtime::commands::parse_command(
                input,
                session.reasoning_capability(),
            ) {
                Ok(parsed) => parsed,
                Err(e) => return RpcResponse::err(id, ERR_INVALID_PARAMS, e),
            };
            if spec.id == soteria_runtime::commands::CommandId::Export {
                let (fmt, path) = match soteria_runtime::export::parse_export_args(args) {
                    Ok(v) => v,
                    Err(e) => return RpcResponse::err(id, ERR_INVALID_PARAMS, e),
                };
                if path.is_none() {
                    return match soteria_runtime::export::export_session_transcript(&session, fmt) {
                        Ok(artifact) => {
                            let short_sid: String = session.session_id.chars().take(8).collect();
                            let filename = format!(
                                "soteria-export-{}.{}",
                                if short_sid.is_empty() {
                                    "chat".to_string()
                                } else {
                                    short_sid
                                },
                                artifact.format.extension()
                            );
                            let summary = format!(
                                "Export ready ({} messages, {} events) as .{} — save to a file or copy below.",
                                artifact.message_count,
                                artifact.semantic_event_count,
                                artifact.format.extension()
                            );
                            RpcResponse::ok(
                                id,
                                json!({
                                    "ok": true,
                                    "command": spec.slash,
                                    "output": summary,
                                    "export_content": artifact.content,
                                    "export_filename": filename,
                                    "export_format": artifact.format.extension(),
                                    "refresh_sidebar": false,
                                }),
                            )
                        }
                        Err(e) => RpcResponse::err(id, ERR_INTERNAL, e),
                    };
                }
            }
            match soteria_runtime::commands::print_command(&session, input) {
                Ok(output) => {
                    let refresh_sidebar = matches!(
                        spec.id,
                        soteria_runtime::commands::CommandId::Rename
                            | soteria_runtime::commands::CommandId::Tag
                    );
                    RpcResponse::ok(
                        id,
                        json!({
                            "ok": true,
                            "command": spec.slash,
                            "output": output,
                            "refresh_sidebar": refresh_sidebar,
                        }),
                    )
                }
                Err(e) => RpcResponse::err(id, ERR_INVALID_PARAMS, e),
            }
        }
        "models.catalog" => {
            let sid = req.params["session_id"].as_str().unwrap_or("");
            let refresh_live = req.params["refresh_live"].as_bool().unwrap_or(false);
            let payload = build_model_catalog(
                &state.storage,
                &state.model_cache,
                &state.retired_models,
                sid,
                refresh_live,
            )
            .await;
            RpcResponse::ok(id, payload)
        }
        "models.select" => {
            let (Some(profile_id), Some(model)) = (
                req.params["profile_id"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty()),
                req.params["model"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty()),
            ) else {
                return RpcResponse::err(id, ERR_INVALID_PARAMS, "Missing profile_id or model");
            };
            let profiles = match state.storage.profiles() {
                Ok(p) => p,
                Err(e) => return RpcResponse::err(id, ERR_INTERNAL, e.to_string()),
            };
            let Some(profile) = profiles.into_iter().find(|p| p.id == profile_id) else {
                return RpcResponse::err(id, ERR_INVALID_PARAMS, "Profile not found");
            };
            let sid = req.params["session_id"].as_str().unwrap_or("");
            let session = if !sid.is_empty() {
                match state.get_or_resume_session(sid).await {
                    Ok(s) => s,
                    Err(e) => return RpcResponse::err(id, ERR_INTERNAL, e),
                }
            } else {
                let fallback_provider = state.resolve_provider("").unwrap_or(None);
                match state.reusable_or_new_standalone(fallback_provider) {
                    Ok(s) => s,
                    Err(e) => return RpcResponse::err(id, ERR_INTERNAL, e),
                }
            };
            match soteria_runtime::profiles::select_model(&session, &profile, model) {
                Ok(selected_model) => {
                    state.evict_idle_sessions_except(&session.session_id).await;
                    let kind = catalog::provider_kind_for(&profile.provider, &profile.endpoint);
                    let supported_efforts = soteria_runtime::profiles::supported_efforts_for(
                        kind,
                        Some(&profile.endpoint),
                        &selected_model,
                    );
                    let effort = session
                        .reasoning_value()
                        .unwrap_or_else(|_| "default".to_string());
                    RpcResponse::ok(
                        id,
                        json!({
                            "ok": true,
                            "profile_id": profile.id,
                            "profile_name": profile.name,
                            "provider": profile.provider,
                            "model": selected_model,
                            "supported_efforts": supported_efforts,
                            "effort": effort,
                        }),
                    )
                }
                Err(e) => RpcResponse::err(id, ERR_INTERNAL, e),
            }
        }
        "models.set_effort" => {
            let Some(effort) = req.params["effort"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                return RpcResponse::err(id, ERR_INVALID_PARAMS, "Missing effort");
            };
            let sid = req.params["session_id"].as_str().unwrap_or("");
            let session = if !sid.is_empty() {
                match state.get_or_resume_session(sid).await {
                    Ok(s) => s,
                    Err(e) => return RpcResponse::err(id, ERR_INTERNAL, e),
                }
            } else {
                let fallback_provider = state.resolve_provider("").unwrap_or(None);
                match state.reusable_or_new_standalone(fallback_provider) {
                    Ok(s) => s,
                    Err(e) => return RpcResponse::err(id, ERR_INTERNAL, e),
                }
            };
            match session.configure_reasoning(effort, false) {
                Ok(summary) => RpcResponse::ok(
                    id,
                    json!({
                        "ok": true,
                        "effort": session.reasoning_value().unwrap_or_else(|_| effort.to_string()),
                        "summary": summary,
                    }),
                ),
                Err(e) => RpcResponse::err(id, ERR_INVALID_PARAMS, e),
            }
        }
        "interaction.submit" => {
            let payload: UiInteractionPayload = match serde_json::from_value(req.params.clone()) {
                Ok(p) => p,
                Err(e) => {
                    return RpcResponse::err(
                        id,
                        ERR_INVALID_PARAMS,
                        format!("Invalid interaction payload: {e}"),
                    );
                }
            };
            let sid = req.params["session_id"].as_str().unwrap_or("");
            if !sid.is_empty() {
                let mut stores = state.ui_stores.lock().await;
                if let Some(store) = stores.get_mut(sid)
                    && store.get(&payload.block_id).is_some()
                {
                    if let Err(err) = store.process_interaction(&payload) {
                        return RpcResponse::err(id, ERR_INVALID_PARAMS, err);
                    }
                } else if let Err(err) = validate_interaction(&payload) {
                    return RpcResponse::err(id, ERR_INVALID_PARAMS, err);
                }
            } else if let Err(err) = validate_interaction(&payload) {
                return RpcResponse::err(id, ERR_INVALID_PARAMS, err);
            }
            RpcResponse::ok(
                id,
                json!({
                    "accepted": true,
                    "block_id": payload.block_id,
                    "request_id": payload.request_id,
                    "action": payload.action,
                }),
            )
        }
        "computer_use.get" => {
            let sid = req.params["session_id"].as_str().unwrap_or("");
            let session = match state.metadata_session(sid).await {
                Ok(s) => s,
                Err(e) => return RpcResponse::err(id, ERR_INTERNAL, e),
            };
            let cfg = session.computer_use_config();
            RpcResponse::ok(
                id,
                build_computer_use_payload(state, &session, &cfg, Vec::new()),
            )
        }
        "computer_use.save" => {
            let sid = req.params["session_id"].as_str().unwrap_or("");
            let session = match state.metadata_session(sid).await {
                Ok(s) => s,
                Err(e) => return RpcResponse::err(id, ERR_INTERNAL, e),
            };
            let mut incoming: soteria_storage::ComputerUseConfig =
                match serde_json::from_value(req.params["config"].clone()) {
                    Ok(c) => c,
                    Err(e) => {
                        return RpcResponse::err(
                            id,
                            ERR_INVALID_PARAMS,
                            format!("Invalid ComputerUse config: {e}"),
                        );
                    }
                };
            let existing = session.computer_use_config();
            let new_key = session.computer_use_qualification_key(&incoming);
            let same_verified_key = existing
                .qualification
                .as_ref()
                .and_then(|q| q.configuration_key.as_ref())
                .is_some_and(|old_key| Some(old_key) == new_key.as_ref());
            if same_verified_key {
                incoming.qualification = existing.qualification;
            } else if incoming.worker.is_some()
                || incoming.grounding.is_some()
                || incoming.reflection.is_some()
                || incoming.code_agent.is_some()
            {
                incoming.qualification = Some(soteria_storage::ComputerUseQualificationRecord {
                    configuration_key: new_key,
                    status: soteria_storage::ComputerUseQualificationStatus::Configured,
                    ..Default::default()
                });
            } else {
                incoming.qualification = None;
            }
            if let Err(e) = session.save_computer_use_config(&incoming) {
                return RpcResponse::err(id, ERR_INTERNAL, e);
            }
            let reloaded = session.computer_use_config();
            RpcResponse::ok(
                id,
                build_computer_use_payload(state, &session, &reloaded, Vec::new()),
            )
        }
        "computer_use.qualify" => {
            let sid = req.params["session_id"].as_str().unwrap_or("");
            let session = match state.metadata_session(sid).await {
                Ok(s) => s,
                Err(e) => return RpcResponse::err(id, ERR_INTERNAL, e),
            };
            let mut cfg: soteria_storage::ComputerUseConfig =
                if req.params.get("config").is_some_and(|v| !v.is_null()) {
                    match serde_json::from_value(req.params["config"].clone()) {
                        Ok(c) => c,
                        Err(e) => {
                            return RpcResponse::err(
                                id,
                                ERR_INVALID_PARAMS,
                                format!("Invalid ComputerUse config: {e}"),
                            );
                        }
                    }
                } else {
                    session.computer_use_config()
                };
            let report = session.qualify_computer_use_once(&cfg).await;
            cfg.qualification = Some(report.record.clone());
            if let Err(e) = session.save_computer_use_config(&cfg) {
                return RpcResponse::err(id, ERR_INTERNAL, e);
            }
            RpcResponse::ok(
                id,
                build_computer_use_payload(state, &session, &cfg, report.lines),
            )
        }
        "computer_use.reset" => {
            let sid = req.params["session_id"].as_str().unwrap_or("");
            let session = match state.metadata_session(sid).await {
                Ok(s) => s,
                Err(e) => return RpcResponse::err(id, ERR_INTERNAL, e),
            };
            let reset_cfg = soteria_storage::ComputerUseConfig::default();
            if let Err(e) = session.save_computer_use_config(&reset_cfg) {
                return RpcResponse::err(id, ERR_INTERNAL, e);
            }
            RpcResponse::ok(
                id,
                build_computer_use_payload(state, &session, &reset_cfg, Vec::new()),
            )
        }
        _ => RpcResponse::err(
            id,
            ERR_METHOD_NOT_FOUND,
            format!("Unknown method `{}`", req.method),
        ),
    }
}

fn build_computer_use_payload(
    state: &DaemonState,
    session: &RuntimeSession,
    cfg: &soteria_storage::ComputerUseConfig,
    report_lines: Vec<String>,
) -> Value {
    let profiles = state.storage.profiles().unwrap_or_default();
    let diag = session.diagnostics();
    let session_profile = state
        .storage
        .profile_assignment(&session.session_id)
        .ok()
        .flatten()
        .flatten()
        .and_then(|pid| profiles.iter().find(|p| p.id == pid).cloned());
    let global_profile = state
        .storage
        .profile_assignment("")
        .ok()
        .flatten()
        .flatten()
        .and_then(|pid| profiles.iter().find(|p| p.id == pid).cloned());
    let matches_diag_model = |p: &soteria_storage::ProviderProfile| -> bool {
        let Some(dm) = diag.model.as_deref() else {
            return true;
        };
        p.model.eq_ignore_ascii_case(dm)
    };
    let active_profile = session_profile
        .clone()
        .filter(&matches_diag_model)
        .or_else(|| global_profile.clone().filter(&matches_diag_model))
        .or_else(|| profiles.iter().find(|p| matches_diag_model(p)).cloned())
        .or(global_profile)
        .or(session_profile);

    let fallback_meta: Option<(String, String, Option<String>, String)> =
        if let Some(prof) = active_profile.as_ref() {
            let model = diag
                .model
                .clone()
                .filter(|m| !m.trim().is_empty())
                .unwrap_or_else(|| prof.model.clone());
            Some((
                prof.name.clone(),
                prof.provider.clone(),
                Some(prof.endpoint.clone()),
                model,
            ))
        } else if let Some(env_cfg) = ResolvedProviderConfig::from_env() {
            Some((
                env_cfg.kind.display_name().to_string(),
                env_cfg.kind.display_name().to_string(),
                env_cfg.base_url.clone(),
                diag.model.clone().unwrap_or(env_cfg.model),
            ))
        } else {
            diag.model
                .clone()
                .map(|m| ("Chat Provider".to_string(), "openai".to_string(), None, m))
        };

    let resolve_role = |role_cfg: Option<&soteria_storage::ComputerUseRoleConfig>,
                        inherited_from: Option<&(String, String, Option<String>, String)>|
     -> Option<(String, String, Option<String>, String, bool)> {
        if let Some(rc) = role_cfg {
            if let Some(pid) = rc.profile_id.as_deref()
                && let Some(prof) = profiles.iter().find(|p| p.id == pid)
            {
                let model = if rc.model.trim().is_empty() {
                    prof.model.clone()
                } else {
                    rc.model.trim().to_string()
                };
                return Some((
                    prof.name.clone(),
                    prof.provider.clone(),
                    Some(prof.endpoint.clone()),
                    model,
                    false,
                ));
            }
            if let Some(pk) = rc.provider_kind.as_deref()
                && !rc.model.trim().is_empty()
            {
                return Some((
                    pk.to_string(),
                    pk.to_string(),
                    rc.endpoint.clone(),
                    rc.model.trim().to_string(),
                    false,
                ));
            }
            if let Some((fp_name, fp_kind, fp_ep, fp_model)) = inherited_from {
                let model = if rc.model.trim().is_empty() {
                    fp_model.clone()
                } else {
                    rc.model.trim().to_string()
                };
                return Some((
                    fp_name.clone(),
                    fp_kind.clone(),
                    fp_ep.clone(),
                    model,
                    false,
                ));
            }
            None
        } else {
            inherited_from.map(|(n, k, ep, m)| (n.clone(), k.clone(), ep.clone(), m.clone(), true))
        }
    };

    let role_json = |resolved: Option<(String, String, Option<String>, String, bool)>| -> Value {
        let Some((prov_name, prov_kind_str, ep, model, inherited)) = resolved else {
            return Value::Null;
        };
        let kind = catalog::provider_kind_for(&prov_kind_str, ep.as_deref().unwrap_or(""));
        let info = soteria_providers::resolve_model_capabilities(
            soteria_providers::CapabilityResolveInput {
                kind,
                endpoint: ep.as_deref(),
                model_id: &model,
                ..Default::default()
            },
        );
        json!({
            "provider": prov_name,
            "provider_kind": prov_kind_str,
            "model": model,
            "inherited": inherited,
            "vision": info.capabilities.vision,
            "supports_vision": info.supports_vision(),
            "supports_pdf": info.supports_pdf(),
            "tools": info.capabilities.tools,
        })
    };

    let worker_resolved = resolve_role(cfg.worker.as_ref(), fallback_meta.as_ref());
    let worker_as_base = worker_resolved
        .as_ref()
        .map(|(n, k, ep, m, _)| (n.clone(), k.clone(), ep.clone(), m.clone()));
    let grounding_resolved = resolve_role(cfg.grounding.as_ref(), worker_as_base.as_ref());

    let probe = soteria_agent_s::probe_host_computer_use();
    let perm_str = |v: Option<bool>| match v {
        Some(true) => "granted",
        Some(false) => "missing",
        None => "unknown",
    };
    let display = probe
        .logical_screen_size
        .map(|(w, h)| format!("{w}x{h}"))
        .unwrap_or_else(|| "unknown".to_string());

    json!({
        "config": cfg,
        "effective_worker": role_json(worker_resolved),
        "effective_grounding": role_json(grounding_resolved),
        "host": {
            "screen_recording": perm_str(probe.screen_recording_granted),
            "accessibility": perm_str(probe.accessibility_granted),
            "logical_display": display,
            "tesseract_ocr": probe.tesseract_available,
            "native_hid": probe.native_quartz_hid_available,
        },
        "report_lines": report_lines,
    })
}

fn map_runtime_event(ev: &RuntimeEvent) -> RpcNotification {
    let params = match ev {
        RuntimeEvent::ThoughtStarted {
            session_id,
            turn_id,
            thought_id,
        } => json!({
            "kind": "thought_start",
            "session_id": session_id,
            "turn_id": turn_id,
            "thought_id": thought_id,
        }),
        RuntimeEvent::ThoughtDelta {
            session_id,
            turn_id,
            thought_id,
            delta,
        } => json!({
            "kind": "thought_delta",
            "session_id": session_id,
            "turn_id": turn_id,
            "thought_id": thought_id,
            "delta": delta,
        }),
        RuntimeEvent::ThoughtEnded {
            session_id,
            turn_id,
            thought_id,
            duration_ms,
        } => json!({
            "kind": "thought_end",
            "session_id": session_id,
            "turn_id": turn_id,
            "thought_id": thought_id,
            "duration_ms": duration_ms,
        }),
        RuntimeEvent::StreamDelta {
            session_id,
            turn_id,
            delta_type: StreamDeltaKind::Text,
            delta,
        } => json!({
            "kind": "text_delta",
            "session_id": session_id,
            "turn_id": turn_id,
            "delta": delta,
        }),
        RuntimeEvent::StreamDelta {
            session_id,
            turn_id,
            delta_type: StreamDeltaKind::Thinking,
            delta,
        } => json!({
            "kind": "thinking_delta",
            "session_id": session_id,
            "turn_id": turn_id,
            "delta": delta,
        }),
        RuntimeEvent::UiStream {
            session_id,
            turn_id,
            event,
        } => json!({
            "kind": "ui_stream",
            "session_id": session_id,
            "turn_id": turn_id,
            "event": event,
        }),
        _ => serde_json::to_value(ev).unwrap_or_else(|_| json!({ "kind": "unknown" })),
    };
    RpcNotification {
        jsonrpc: "2.0".to_string(),
        method: "runtime.event".to_string(),
        params,
    }
}

async fn serve_stream<S>(stream: S, state: Arc<DaemonState>) -> Result<()>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let conn_id = state.next_conn_id.fetch_add(1, Ordering::Relaxed);
    let (mut reader, mut writer) = tokio::io::split(stream);
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<Value>();
    let pending_host_calls: PendingHostCalls = Arc::new(Mutex::new(HashMap::new()));

    let writer_task = tokio::spawn(async move {
        while let Some(val) = out_rx.recv().await {
            if write_json_frame(&mut writer, &val).await.is_err() {
                break;
            }
        }
    });

    while let Some(raw) = read_json_frame(&mut reader).await? {
        // Incoming reverse-RPC response from GUI host (no "method", string "id")
        if raw.get("method").is_none()
            && let Some(resp_id) = raw.get("id").and_then(Value::as_str)
        {
            if let Some(tx) = pending_host_calls.lock().await.remove(resp_id) {
                if let Some(err) = raw.get("error") {
                    let msg = err
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("Host browser error")
                        .to_string();
                    let _ = tx.send(Err(msg));
                } else {
                    let res = raw.get("result").cloned().unwrap_or(Value::Null);
                    let _ = tx.send(Ok(res));
                }
            }
            continue;
        }

        let req: RpcRequest = match serde_json::from_value(raw) {
            Ok(r) => r,
            Err(e) => {
                let err_resp =
                    RpcResponse::err(None, ERR_INVALID_PARAMS, format!("Invalid RPC: {e}"));
                let _ = out_tx.send(serde_json::to_value(err_resp)?);
                continue;
            }
        };
        let resp = handle_request(&state, req, &out_tx, conn_id, &pending_host_calls).await;
        let _ = out_tx.send(serde_json::to_value(resp)?);
    }

    if state
        .active_browser_conn_id
        .compare_exchange(conn_id, 0, Ordering::SeqCst, Ordering::SeqCst)
        .is_ok()
    {
        register_host_browser_bridge(None);
    }
    if state
        .active_wingman_conn_id
        .compare_exchange(conn_id, 0, Ordering::SeqCst, Ordering::SeqCst)
        .is_ok()
    {
        register_host_wingman_bridge(None);
    }
    pending_host_calls.lock().await.clear();

    drop(out_tx);
    writer_task.abort();
    let _ = writer_task.await;
    Ok(())
}

#[cfg(unix)]
async fn serve_connection(
    stream: UnixStream,
    state: Arc<DaemonState>,
    enforce_team_id: bool,
) -> Result<()> {
    verify_peer_connection(&stream, enforce_team_id)?;
    serve_stream(stream, state).await
}

pub async fn run_daemon(args: DaemonArgs, fallback_config_dir: Option<PathBuf>) -> Result<()> {
    let config_dir = args
        .config_dir
        .or(fallback_config_dir)
        .unwrap_or_else(resolve_config_dir);

    #[cfg(unix)]
    {
        let sock_path = args
            .socket
            .unwrap_or_else(|| config_dir.join("run").join("soteria.sock"));
        let sock_dir = sock_path
            .parent()
            .context("socket path must have a parent directory")?;
        ensure_secure_socket_dir(sock_dir)?;
        anyhow::ensure!(
            sock_path.as_os_str().len() < 100,
            "Socket path `{}` exceeds macOS 104-byte Unix socket limit; pass a shorter --socket path.",
            sock_path.display()
        );

        if sock_path.exists() {
            let _ = std::fs::remove_file(&sock_path);
        }

        let storage = StorageDb::open_in_dir(&config_dir)
            .with_context(|| format!("open storage DB in {}", config_dir.display()))?;
        let (shutdown_tx, mut shutdown_rx) = watch::channel(false);
        let state = Arc::new(DaemonState::new(storage, shutdown_tx));
        tokio::spawn(async {
            let _ = soteria_providers::ensure_models_dev_cache_fresh(false).await;
        });

        let listener = UnixListener::bind(&sock_path)
            .with_context(|| format!("bind UDS listener at {}", sock_path.display()))?;
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&sock_path, std::fs::Permissions::from_mode(0o600));
        }

        tracing::info!("soteria-daemon listening on {}", sock_path.display());

        loop {
            tokio::select! {
                _ = shutdown_rx.changed() => {
                    if *shutdown_rx.borrow() {
                        break;
                    }
                }
                accepted = listener.accept() => {
                    match accepted {
                        Ok((stream, _)) => {
                            let st = Arc::clone(&state);
                            let enforce = args.enforce_team_id;
                            tokio::spawn(async move {
                                if let Err(err) = serve_connection(stream, st, enforce).await {
                                    tracing::debug!("UDS client disconnected: {err:#}");
                                }
                            });
                        }
                        Err(err) => {
                            tracing::warn!("accept failed: {err}");
                            break;
                        }
                    }
                }
            }
        }
        let _ = std::fs::remove_file(&sock_path);
        Ok(())
    }

    #[cfg(windows)]
    {
        use tokio::net::windows::named_pipe::ServerOptions;
        let pipe_name = args
            .socket
            .map(|p| p.display().to_string())
            .filter(|s| s.starts_with(r"\\.\pipe\"))
            .unwrap_or_else(ipc::default_windows_pipe_name);
        ensure_secure_socket_dir(&config_dir.join("run"))?;

        let storage = StorageDb::open_in_dir(&config_dir)
            .with_context(|| format!("open storage DB in {}", config_dir.display()))?;
        let (shutdown_tx, mut shutdown_rx) = watch::channel(false);
        let state = Arc::new(DaemonState::new(storage, shutdown_tx));
        tokio::spawn(async {
            let _ = soteria_providers::ensure_models_dev_cache_fresh(false).await;
        });

        let mut server = ServerOptions::new()
            .first_pipe_instance(true)
            .reject_remote_clients(true)
            .create(&pipe_name)
            .with_context(|| format!("create named pipe {pipe_name}"))?;
        tracing::info!("soteria-daemon listening on {pipe_name}");

        loop {
            tokio::select! {
                _ = shutdown_rx.changed() => {
                    if *shutdown_rx.borrow() {
                        break;
                    }
                }
                connected = server.connect() => {
                    connected.with_context(|| format!("accept named pipe client on {pipe_name}"))?;
                    let client = server;
                    server = ServerOptions::new()
                        .reject_remote_clients(true)
                        .create(&pipe_name)
                        .with_context(|| format!("recreate named pipe {pipe_name}"))?;
                    let st = Arc::clone(&state);
                    tokio::spawn(async move {
                        if let Err(err) = serve_stream(client, st).await {
                            tracing::debug!("Named pipe client disconnected: {err:#}");
                        }
                    });
                }
            }
        }
        return Ok(());
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use tokio::net::UnixStream;

    #[tokio::test]
    async fn uds_handshake_workspace_list_and_isolation_roundtrip() {
        let short_id = &uuid::Uuid::new_v4().to_string()[..8];
        let root = std::path::PathBuf::from(format!("/tmp/sd-{short_id}"));
        let cfg = root.join("config");
        let project_dir = root.join("repo");
        std::fs::create_dir_all(&project_dir).unwrap();
        let sock_dir = cfg.join("run");
        ensure_secure_socket_dir(&sock_dir).unwrap();
        let sock_path = sock_dir.join("soteria.sock");

        let storage = StorageDb::open_in_dir(&cfg).unwrap();
        let (shutdown_tx, _shutdown_rx) = watch::channel(false);
        let state = Arc::new(DaemonState::new(storage, shutdown_tx));
        let listener = UnixListener::bind(&sock_path).unwrap();

        let srv_state = Arc::clone(&state);
        let srv = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let _ = serve_connection(stream, srv_state, true).await;
        });

        let mut client = UnixStream::connect(&sock_path).await.unwrap();
        let (mut cr, mut cw) = client.split();

        write_json_frame(
            &mut cw,
            &RpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(1)),
                method: "handshake.hello".into(),
                params: json!({ "client": "test", "protocol_major": 1, "protocol_minor": 0 }),
            },
        )
        .await
        .unwrap();
        let hello = read_json_frame(&mut cr).await.unwrap().unwrap();
        assert_eq!(hello["result"]["protocol_major"], 1);

        // Create one standalone chat and one project session.
        write_json_frame(
            &mut cw,
            &RpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(2)),
                method: "session.create".into(),
                params: json!({ "title": "Solo idea" }),
            },
        )
        .await
        .unwrap();
        let solo_resp = read_json_frame(&mut cr).await.unwrap().unwrap();
        assert_eq!(solo_resp["result"]["standalone"], true);

        write_json_frame(
            &mut cw,
            &RpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(3)),
                method: "session.create".into(),
                params: json!({
                    "workspace_root": project_dir.display().to_string(),
                    "title": "Fix port",
                    "trust_accept": true
                }),
            },
        )
        .await
        .unwrap();
        let proj_resp = read_json_frame(&mut cr).await.unwrap().unwrap();
        assert_eq!(proj_resp["result"]["standalone"], false);

        write_json_frame(
            &mut cw,
            &RpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(4)),
                method: "workspace.list".into(),
                params: json!({}),
            },
        )
        .await
        .unwrap();
        let list = read_json_frame(&mut cr).await.unwrap().unwrap();
        assert_eq!(list["result"]["projects"].as_array().unwrap().len(), 1);
        assert_eq!(list["result"]["chats"].as_array().unwrap().len(), 1);
        assert_eq!(list["result"]["chats"][0]["title"], "Solo idea");
        assert_eq!(
            list["result"]["projects"][0]["sessions"][0]["title"],
            "Fix port"
        );

        // Repeated untitled standalone session.create calls reuse the single empty draft session
        // and workspace.list hides unused empty "New chat" rows while keeping titled/active ones.
        write_json_frame(
            &mut cw,
            &RpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(16)),
                method: "session.create".into(),
                params: json!({}),
            },
        )
        .await
        .unwrap();
        let empty_a = read_json_frame(&mut cr).await.unwrap().unwrap();
        assert!(empty_a["result"].is_object(), "empty_a failed: {empty_a}");
        let empty_a_id = empty_a["result"]["session_id"]
            .as_str()
            .unwrap()
            .to_string();

        write_json_frame(
            &mut cw,
            &RpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(17)),
                method: "session.create".into(),
                params: json!({}),
            },
        )
        .await
        .unwrap();
        let empty_b = read_json_frame(&mut cr).await.unwrap().unwrap();
        assert_eq!(
            empty_b["result"]["session_id"].as_str().unwrap(),
            empty_a_id
        );
        assert!(
            state
                .storage
                .list_standalone_sessions(50)
                .unwrap()
                .iter()
                .all(|s| s.id != empty_a_id)
        );

        let solo_sid = solo_resp["result"]["session_id"].as_str().unwrap();
        write_json_frame(
            &mut cw,
            &RpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(5)),
                method: "runtime.inspect".into(),
                params: json!({ "session_id": solo_sid }),
            },
        )
        .await
        .unwrap();
        let inspect = read_json_frame(&mut cr).await.unwrap().unwrap();
        assert!(inspect["result"]["snapshot"]["readiness"].is_string());
        assert!(!inspect["result"]["blocks"].as_array().unwrap().is_empty());

        write_json_frame(
            &mut cw,
            &RpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(6)),
                method: "interaction.submit".into(),
                params: json!({
                    "session_id": solo_sid,
                    "block_id": "nonexistent-or-stateless",
                    "request_id": "req-daemon-1",
                    "action": "exec_arbitrary_cmd",
                    "value": "whoami"
                }),
            },
        )
        .await
        .unwrap();
        let bad_interact = read_json_frame(&mut cr).await.unwrap().unwrap();
        assert!(bad_interact["error"].is_object());

        // command.list returns built-in slash commands.
        write_json_frame(
            &mut cw,
            &RpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(7)),
                method: "command.list".into(),
                params: json!({}),
            },
        )
        .await
        .unwrap();
        let cmd_list = read_json_frame(&mut cr).await.unwrap().unwrap();
        let cmds = cmd_list["result"]["commands"].as_array().unwrap();
        assert!(cmds.iter().any(|c| c["slash"] == "/export"));
        assert!(cmds.iter().any(|c| c["slash"] == "/model"));

        // command.execute handles /version, /status, and /export metadata-only (no Keychain).
        write_json_frame(
            &mut cw,
            &RpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(8)),
                method: "command.execute".into(),
                params: json!({ "session_id": solo_sid, "input": "/version" }),
            },
        )
        .await
        .unwrap();
        let ver_resp = read_json_frame(&mut cr).await.unwrap().unwrap();
        assert_eq!(ver_resp["result"]["ok"], true);
        assert!(
            ver_resp["result"]["output"]
                .as_str()
                .unwrap()
                .contains("soteria")
        );

        write_json_frame(
            &mut cw,
            &RpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(9)),
                method: "command.execute".into(),
                params: json!({ "session_id": solo_sid, "input": "/export" }),
            },
        )
        .await
        .unwrap();
        let exp_resp = read_json_frame(&mut cr).await.unwrap().unwrap();
        assert_eq!(exp_resp["result"]["ok"], true);
        assert!(exp_resp["result"]["export_content"].is_string());
        assert!(
            exp_resp["result"]["export_filename"]
                .as_str()
                .unwrap()
                .ends_with(".md")
        );

        // models.catalog returns grouped curated models without reading Keychain.
        let profile = soteria_storage::ProviderProfile {
            id: "prof-nim-test".into(),
            name: "NVIDIA".into(),
            provider: "custom".into(),
            endpoint: "https://integrate.api.nvidia.com/v1".into(),
            model: "deepseek-ai/deepseek-v4.1-flash".into(),
            credential: String::new(),
        };
        state
            .storage
            .activate_profile(
                solo_sid,
                &profile.id,
                Some(&profile),
                "nvidia-test",
                &profile.model,
            )
            .unwrap();
        write_json_frame(
            &mut cw,
            &RpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(10)),
                method: "models.catalog".into(),
                params: json!({ "session_id": solo_sid, "refresh_live": false }),
            },
        )
        .await
        .unwrap();
        let cat_resp = read_json_frame(&mut cr).await.unwrap().unwrap();
        let groups = cat_resp["result"]["groups"].as_array().unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0]["name"], "NVIDIA");
        assert!(groups[0]["models"].as_array().unwrap().len() >= 10);

        // gui_visible marks only chat-level commands while excluding CLI/setup ones.
        let export_cmd = cmds.iter().find(|c| c["slash"] == "/export").unwrap();
        assert_eq!(export_cmd["gui_visible"], true);
        let provider_cmd = cmds.iter().find(|c| c["slash"] == "/provider").unwrap();
        assert_eq!(provider_cmd["gui_visible"], false);

        // session.detach_workspace and session.delete roundtrip cleanly.
        let proj_sid = proj_resp["result"]["session_id"].as_str().unwrap();
        write_json_frame(
            &mut cw,
            &RpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(11)),
                method: "session.detach_workspace".into(),
                params: json!({ "session_id": proj_sid }),
            },
        )
        .await
        .unwrap();
        let detach_resp = read_json_frame(&mut cr).await.unwrap().unwrap();
        assert_eq!(detach_resp["result"]["ok"], true);
        assert!(
            state
                .storage
                .session(proj_sid)
                .unwrap()
                .unwrap()
                .workspace_root
                .is_none()
        );

        write_json_frame(
            &mut cw,
            &RpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(12)),
                method: "session.delete".into(),
                params: json!({ "session_id": proj_sid }),
            },
        )
        .await
        .unwrap();
        let del_resp = read_json_frame(&mut cr).await.unwrap().unwrap();
        assert_eq!(del_resp["result"]["deleted"], true);
        assert!(state.storage.session(proj_sid).unwrap().is_none());

        // settings.usage returns aggregated lifetime, daily, model, provider, project & turn metrics.
        write_json_frame(
            &mut cw,
            &RpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(18)),
                method: "settings.usage".into(),
                params: json!({ "days": 30 }),
            },
        )
        .await
        .unwrap();
        let usage_resp = read_json_frame(&mut cr).await.unwrap().unwrap();
        assert_eq!(usage_resp["result"]["range_days"], 30);
        assert!(usage_resp["result"]["daily"].is_array());
        assert!(usage_resp["result"]["by_model"].is_array());

        // settings.provider_routes returns built-in presets including custom & nvidia-nim.
        write_json_frame(
            &mut cw,
            &RpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(13)),
                method: "settings.provider_routes".into(),
                params: json!({}),
            },
        )
        .await
        .unwrap();
        let routes_resp = read_json_frame(&mut cr).await.unwrap().unwrap();
        let routes = routes_resp["result"]["routes"].as_array().unwrap();
        assert!(routes.iter().any(|r| r["id"] == "openai"));
        assert!(routes.iter().any(|r| r["id"] == "nvidia-nim"));
        assert!(routes.iter().any(|r| r["id"] == "custom"));

        // settings.save_provider (keyless local endpoint) and delete roundtrip cleanly.
        write_json_frame(
            &mut cw,
            &RpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(14)),
                method: "settings.save_provider".into(),
                params: json!({
                    "name": "Local Ollama",
                    "route_id": "ollama",
                    "endpoint": "http://localhost:11434/v1",
                    "model": "llama3.1:8b",
                    "session_id": solo_sid
                }),
            },
        )
        .await
        .unwrap();
        let save_resp = read_json_frame(&mut cr).await.unwrap().unwrap();
        assert_eq!(save_resp["result"]["ok"], true);
        let saved_id = save_resp["result"]["id"].as_str().unwrap().to_string();

        write_json_frame(
            &mut cw,
            &RpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(15)),
                method: "settings.delete_provider".into(),
                params: json!({
                    "profile_id": saved_id,
                    "session_id": solo_sid
                }),
            },
        )
        .await
        .unwrap();
        let del_prov = read_json_frame(&mut cr).await.unwrap().unwrap();
        assert_eq!(del_prov["result"]["ok"], true);

        // Permission mode persists across standalone session.create, session.messages, and attach_workspace.
        write_json_frame(
            &mut cw,
            &RpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(19)),
                method: "session.set_permission_mode".into(),
                params: json!({
                    "session_id": solo_sid,
                    "mode": "full_access"
                }),
            },
        )
        .await
        .unwrap();
        let mode_resp = read_json_frame(&mut cr).await.unwrap().unwrap();
        assert_eq!(mode_resp["result"]["ok"], true);
        assert_eq!(mode_resp["result"]["mode"], "full_access");

        write_json_frame(
            &mut cw,
            &RpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(20)),
                method: "session.messages".into(),
                params: json!({ "session_id": solo_sid }),
            },
        )
        .await
        .unwrap();
        let msgs_after_mode = read_json_frame(&mut cr).await.unwrap().unwrap();
        assert_eq!(msgs_after_mode["result"]["permission_mode"], "full_access");

        write_json_frame(
            &mut cw,
            &RpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(21)),
                method: "session.create".into(),
                params: json!({ "permission_mode": "full_access", "title": "Fresh solo" }),
            },
        )
        .await
        .unwrap();
        let solo2 = read_json_frame(&mut cr).await.unwrap().unwrap();
        assert_eq!(solo2["result"]["permission_mode"], "full_access");

        drop(client);
        let _ = srv.await;
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn uds_reverse_rpc_browser_search_and_fetch_roundtrip() {
        let short_id = &uuid::Uuid::new_v4().to_string()[..8];
        let root = std::path::PathBuf::from(format!("/tmp/sdb-{short_id}"));
        let cfg = root.join("config");
        let sock_dir = cfg.join("run");
        ensure_secure_socket_dir(&sock_dir).unwrap();
        let sock_path = sock_dir.join("soteria.sock");

        let storage = StorageDb::open_in_dir(&cfg).unwrap();
        let (shutdown_tx, _shutdown_rx) = watch::channel(false);
        let state = Arc::new(DaemonState::new(storage, shutdown_tx));
        let listener = UnixListener::bind(&sock_path).unwrap();

        let srv_state = Arc::clone(&state);
        let srv = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let _ = serve_connection(stream, srv_state, true).await;
        });

        let mut client = UnixStream::connect(&sock_path).await.unwrap();
        let (mut cr, mut cw) = client.split();

        write_json_frame(
            &mut cw,
            &RpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(1)),
                method: "handshake.hello".into(),
                params: json!({
                    "client": "Soteria.app",
                    "protocol_major": 1,
                    "protocol_minor": 0,
                    "capabilities": ["browser.search", "browser.fetch"]
                }),
            },
        )
        .await
        .unwrap();
        let hello = read_json_frame(&mut cr).await.unwrap().unwrap();
        assert_eq!(hello["result"]["browser_bridge_registered"], true);

        let bridge = soteria_runtime::active_host_browser_bridge()
            .expect("host browser bridge must be registered after handshake");

        let search_task = tokio::spawn({
            let b = Arc::clone(&bridge);
            async move { b.search("swift webkit", 3).await.unwrap() }
        });

        // Client receives reverse-RPC browser.search and replies
        let host_req = read_json_frame(&mut cr).await.unwrap().unwrap();
        assert_eq!(host_req["method"], "browser.search");
        assert_eq!(host_req["params"]["query"], "swift webkit");
        let req_id = host_req["id"].clone();
        write_json_frame(
            &mut cw,
            &RpcResponse::ok(
                Some(req_id),
                json!({
                    "results": [{
                        "title": "WebKit Docs",
                        "url": "https://developer.apple.com/documentation/webkit",
                        "snippet": "Native browser engine"
                    }],
                    "engine": "duckduckgo",
                    "challenge_required": false
                }),
            ),
        )
        .await
        .unwrap();

        let search_res = search_task.await.unwrap();
        assert_eq!(search_res.engine, "duckduckgo");
        assert_eq!(search_res.results.len(), 1);
        assert_eq!(
            search_res.results[0].url,
            "https://developer.apple.com/documentation/webkit"
        );

        let fetch_task = tokio::spawn({
            let b = Arc::clone(&bridge);
            async move {
                b.fetch("https://developer.apple.com/documentation/webkit", 0, 12000)
                    .await
                    .unwrap()
            }
        });

        let fetch_req = read_json_frame(&mut cr).await.unwrap().unwrap();
        assert_eq!(fetch_req["method"], "browser.fetch");
        let fetch_id = fetch_req["id"].clone();
        write_json_frame(
            &mut cw,
            &RpcResponse::ok(
                Some(fetch_id),
                json!({
                    "final_url": "https://developer.apple.com/documentation/webkit",
                    "title": "WebKit",
                    "markdown": "# WebKit\n\n```swift\nimport WebKit\n```",
                    "links": [],
                    "truncated": false,
                    "total_chars": 34,
                    "challenge_required": false
                }),
            ),
        )
        .await
        .unwrap();

        let fetch_res = fetch_task.await.unwrap();
        assert_eq!(fetch_res.title, "WebKit");
        assert!(fetch_res.markdown.contains("import WebKit"));

        drop(client);
        let _ = srv.await;
        assert!(soteria_runtime::active_host_browser_bridge().is_none());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn daemon_sessions_enable_wingman_desktop_control_unless_read_only() {
        let root = std::env::temp_dir().join(format!(
            "soteria-uds-wingman-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let cfg = root.join("cfg");
        std::fs::create_dir_all(&cfg).unwrap();
        let storage = StorageDb::open_in_dir(&cfg).unwrap();
        let (shutdown_tx, _) = watch::channel(false);
        let state = Arc::new(DaemonState::new(storage, shutdown_tx));
        let (out_tx, _) = mpsc::unbounded_channel();
        let pending = Arc::new(Mutex::new(HashMap::new()));

        let created = handle_request(
            &state,
            RpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(1)),
                method: "session.create".into(),
                params: json!({ "permission_mode": "full_access" }),
            },
            &out_tx,
            1,
            &pending,
        )
        .await;
        let sid = created.result.as_ref().unwrap()["session_id"]
            .as_str()
            .unwrap()
            .to_string();

        // /computer-use status on the GUI daemon session MUST report Wingman desktop control active (never --control-app disabled!)
        let cmd_out = handle_request(
            &state,
            RpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(2)),
                method: "command.execute".into(),
                params: json!({ "session_id": sid, "input": "/computer-use status" }),
            },
            &out_tx,
            1,
            &pending,
        )
        .await;
        let status_text = cmd_out.result.as_ref().unwrap()["output"]
            .as_str()
            .unwrap_or("");
        assert!(
            status_text.contains("Wingman desktop control active"),
            "Expected Wingman desktop control active, got: {status_text}"
        );

        // Switching to ReadOnly drops desktop control back to read-only observation
        let _ = handle_request(
            &state,
            RpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(3)),
                method: "session.set_permission_mode".into(),
                params: json!({ "session_id": sid, "mode": "read_only" }),
            },
            &out_tx,
            1,
            &pending,
        )
        .await;
        let ro_out = handle_request(
            &state,
            RpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(4)),
                method: "command.execute".into(),
                params: json!({ "session_id": sid, "input": "/computer-use status" }),
            },
            &out_tx,
            1,
            &pending,
        )
        .await;
        let ro_text = ro_out.result.as_ref().unwrap()["output"]
            .as_str()
            .unwrap_or("");
        assert!(
            ro_text.contains("read-only observation"),
            "Expected read-only observation in ReadOnly mode, got: {ro_text}"
        );

        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn wingman_standalone_session_is_ephemeral_and_never_saved_as_chat() {
        let root = std::env::temp_dir().join(format!(
            "soteria-uds-wingman-ephemeral-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let cfg = root.join("cfg");
        std::fs::create_dir_all(&cfg).unwrap();
        let storage = StorageDb::open_in_dir(&cfg).unwrap();
        let (shutdown_tx, _) = watch::channel(false);
        let state = Arc::new(DaemonState::new(storage.clone(), shutdown_tx));
        let (out_tx, _) = mpsc::unbounded_channel();
        let pending = Arc::new(Mutex::new(HashMap::new()));

        let wingman_sid = soteria_storage::WINGMAN_STANDALONE_SESSION_ID;
        let session = state.get_or_resume_session(wingman_sid).await.unwrap();
        assert!(session.is_ephemeral_wingman_session());
        assert_eq!(session.session_id, wingman_sid);

        // Must NEVER create a row in SQLite standalone chats or workspace.list!
        assert!(storage.session(wingman_sid).unwrap().is_none());
        assert!(storage.list_standalone_sessions(50).unwrap().is_empty());

        let listed = handle_request(
            &state,
            RpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(10)),
                method: "workspace.list".into(),
                params: json!({}),
            },
            &out_tx,
            1,
            &pending,
        )
        .await;
        let chats = listed.result.as_ref().unwrap()["chats"].as_array().unwrap();
        assert!(
            chats.is_empty(),
            "Wingman standalone session must never appear in chats, got: {chats:?}"
        );

        let cleared = handle_request(
            &state,
            RpcRequest {
                jsonrpc: "2.0".into(),
                id: Some(json!(11)),
                method: "wingman.clear_context".into(),
                params: json!({}),
            },
            &out_tx,
            1,
            &pending,
        )
        .await;
        assert_eq!(cleared.result.as_ref().unwrap()["ok"], json!(true));
        assert!(storage.list_standalone_sessions(50).unwrap().is_empty());

        std::fs::remove_dir_all(root).unwrap();
    }
}
