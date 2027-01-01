use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{Mutex, mpsc, oneshot};

const FRAME_KIND_JSON: u8 = 0x01;
const MAX_FRAME_LEN: usize = 16 * 1024 * 1024;

#[cfg(target_os = "windows")]
const WDA_EXCLUDEFROMCAPTURE: u32 = 0x00000011;

type PendingMap = Arc<Mutex<HashMap<String, oneshot::Sender<Result<Value, String>>>>>;

#[derive(Clone)]
struct DaemonBridge {
    out_tx: Arc<Mutex<Option<mpsc::UnboundedSender<Value>>>>,
    pending: PendingMap,
    next_id: Arc<AtomicU64>,
    app: AppHandle,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaemonStatus {
    pub connected: bool,
    pub endpoint: String,
}

fn default_endpoint() -> String {
    #[cfg(target_os = "windows")]
    {
        let raw_user = std::env::var("USERNAME")
            .or_else(|_| std::env::var("USER"))
            .unwrap_or_else(|_| "default".into());
        let safe: String = raw_user
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        return format!(r"\\.\pipe\soteria-{safe}");
    }
    #[cfg(unix)]
    {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
        PathBuf::from(home)
            .join(".soteria")
            .join("run")
            .join("soteria.sock")
            .display()
            .to_string()
    }
}

fn locate_daemon_binary() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        for name in ["soteria.exe", "soteria"] {
            let cand = dir.join(name);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}

async fn write_frame<W: AsyncWrite + Unpin>(writer: &mut W, msg: &Value) -> Result<()> {
    let body = serde_json::to_vec(msg)?;
    let total_len = body
        .len()
        .checked_add(1)
        .filter(|&n| n <= MAX_FRAME_LEN)
        .context("frame exceeds limit")?;
    let mut header = [0u8; 5];
    header[..4].copy_from_slice(&(total_len as u32).to_be_bytes());
    header[4] = FRAME_KIND_JSON;
    writer.write_all(&header).await?;
    writer.write_all(&body).await?;
    writer.flush().await?;
    Ok(())
}

async fn read_frame<R: AsyncRead + Unpin>(reader: &mut R) -> Result<Option<Value>> {
    let mut header = [0u8; 5];
    match reader.read_exact(&mut header).await {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e.into()),
    }
    let total_len = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as usize;
    if !(1..=MAX_FRAME_LEN).contains(&total_len) {
        bail!("invalid frame length: {total_len}");
    }
    if header[4] != FRAME_KIND_JSON {
        bail!("unsupported frame kind: {}", header[4]);
    }
    let mut buf = vec![0u8; total_len - 1];
    reader.read_exact(&mut buf).await?;
    Ok(Some(serde_json::from_slice(&buf)?))
}

impl DaemonBridge {
    fn new(app: AppHandle) -> Self {
        Self {
            out_tx: Arc::new(Mutex::new(None)),
            pending: Arc::new(Mutex::new(HashMap::new())),
            next_id: Arc::new(AtomicU64::new(1)),
            app,
        }
    }

    async fn connect_stream(&self, endpoint: &str) -> Result<()> {
        #[cfg(target_os = "windows")]
        {
            use tokio::net::windows::named_pipe::ClientOptions;
            let client = ClientOptions::new().open(endpoint)?;
            self.attach_stream(client).await;
            return Ok(());
        }
        #[cfg(unix)]
        {
            let stream = tokio::net::UnixStream::connect(endpoint).await?;
            self.attach_stream(stream).await;
            return Ok(());
        }
    }

    async fn attach_stream<S>(&self, stream: S)
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let (mut reader, mut writer) = tokio::io::split(stream);
        let (tx, mut rx) = mpsc::unbounded_channel::<Value>();
        *self.out_tx.lock().await = Some(tx);

        let pending = Arc::clone(&self.pending);
        let app = self.app.clone();
        let out_tx_slot = Arc::clone(&self.out_tx);

        tokio::spawn(async move {
            while let Some(msg) = rx.recv().await {
                if write_frame(&mut writer, &msg).await.is_err() {
                    break;
                }
            }
        });

        tokio::spawn(async move {
            while let Ok(Some(raw)) = read_frame(&mut reader).await {
                if let Some(method) = raw.get("method").and_then(Value::as_str) {
                    let params = raw.get("params").cloned().unwrap_or(Value::Null);
                    let _ = app.emit(
                        "soteria://daemon-event",
                        json!({ "method": method, "params": params }),
                    );
                    continue;
                }
                if let Some(id_str) = raw.get("id").and_then(Value::as_str)
                    && let Some(waiter) = pending.lock().await.remove(id_str)
                {
                    if let Some(err) = raw.get("error") {
                        let msg = err
                            .get("message")
                            .and_then(Value::as_str)
                            .unwrap_or("Daemon RPC error")
                            .to_string();
                        let _ = waiter.send(Err(msg));
                    } else {
                        let _ = waiter.send(Ok(raw.get("result").cloned().unwrap_or(Value::Null)));
                    }
                }
            }
            *out_tx_slot.lock().await = None;
            let mut p = pending.lock().await;
            for (_, tx) in p.drain() {
                let _ = tx.send(Err("Daemon connection closed".into()));
            }
            let _ = app.emit("soteria://daemon-disconnected", json!({}));
        });
    }

    async fn ensure_connected(&self) -> Result<String> {
        let endpoint = default_endpoint();
        if self.out_tx.lock().await.is_some() {
            return Ok(endpoint);
        }
        if self.connect_stream(&endpoint).await.is_ok() {
            let _ = self
                .call(
                    "handshake.hello",
                    json!({
                        "client_name": "soteria-windows",
                        "client_version": env!("CARGO_PKG_VERSION"),
                        "capabilities": ["wingman", "stt"]
                    }),
                )
                .await;
            return Ok(endpoint);
        }
        if let Some(bin) = locate_daemon_binary() {
            let _ = Command::new(bin)
                .args(["daemon", "run"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
            for _ in 0..16 {
                tokio::time::sleep(std::time::Duration::from_millis(150)).await;
                if self.connect_stream(&endpoint).await.is_ok() {
                    let _ = self
                        .call(
                            "handshake.hello",
                            json!({
                                "client_name": "soteria-windows",
                                "client_version": env!("CARGO_PKG_VERSION"),
                                "capabilities": ["wingman", "stt"]
                            }),
                        )
                        .await;
                    return Ok(endpoint);
                }
            }
        }
        bail!("Could not connect to soteria daemon at {endpoint}")
    }

    async fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        let tx = self
            .out_tx
            .lock()
            .await
            .clone()
            .ok_or_else(|| "Daemon is not connected".to_string())?;
        let id = format!("w{}", self.next_id.fetch_add(1, Ordering::Relaxed));
        let (resp_tx, resp_rx) = oneshot::channel();
        self.pending.lock().await.insert(id.clone(), resp_tx);
        let msg = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        });
        if tx.send(msg).is_err() {
            self.pending.lock().await.remove(&id);
            return Err("Failed to send RPC frame to daemon".into());
        }
        resp_rx
            .await
            .map_err(|_| "Daemon response channel dropped".to_string())?
    }
}

#[tauri::command]
async fn daemon_connect(state: State<'_, DaemonBridge>) -> Result<DaemonStatus, String> {
    let endpoint = state
        .ensure_connected()
        .await
        .map_err(|e| e.to_string())?;
    Ok(DaemonStatus {
        connected: true,
        endpoint,
    })
}

#[tauri::command]
async fn daemon_rpc(
    state: State<'_, DaemonBridge>,
    method: String,
    params: Value,
) -> Result<Value, String> {
    if state.out_tx.lock().await.is_none() {
        let _ = state.ensure_connected().await;
    }
    state.call(&method, params).await
}

#[tauri::command]
async fn toggle_wingman_window(app: AppHandle) -> Result<bool, String> {
    let Some(win) = app.get_webview_window("wingman") else {
        return Err("Wingman window unavailable".into());
    };
    let visible = win.is_visible().unwrap_or(false);
    if visible {
        win.hide().map_err(|e| e.to_string())?;
        Ok(false)
    } else {
        exclude_window_from_capture(&win);
        win.show().map_err(|e| e.to_string())?;
        let _ = win.set_always_on_top(true);
        let _ = win.set_focus();
        Ok(true)
    }
}

#[cfg(target_os = "windows")]
fn exclude_window_from_capture(win: &tauri::WebviewWindow) {
    use windows_sys::Win32::UI::WindowsAndMessaging::SetWindowDisplayAffinity;
    if let Ok(hwnd) = win.hwnd() {
        unsafe {
            let _ = SetWindowDisplayAffinity(hwnd.0 as _, WDA_EXCLUDEFROMCAPTURE);
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn exclude_window_from_capture(_win: &tauri::WebviewWindow) {}

pub fn run() {
    tauri::Builder::default()
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state == ShortcutState::Pressed {
                        let handle = app.clone();
                        tauri::async_runtime::spawn(async move {
                            let _ = toggle_wingman_window(handle).await;
                        });
                    }
                })
                .build(),
        )
        .setup(|app| {
            let bridge = DaemonBridge::new(app.handle().clone());
            app.manage(bridge);
            if let Some(wingman) = app.get_webview_window("wingman") {
                exclude_window_from_capture(&wingman);
            }
            let shortcut = "CommandOrControl+Space";
            let _ = app.global_shortcut().register(shortcut);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            daemon_connect,
            daemon_rpc,
            toggle_wingman_window
        ])
        .run(tauri::generate_context!())
        .expect("error while running Soteria Windows app");
}
