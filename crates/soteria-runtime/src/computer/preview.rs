//! The preview owns the task controls. Stop and loss of the preview cancel
//! the turn. Pausing invalidates outstanding element references.
use super::{Element, Shot, Surface, View};
use serde_json::{Value, json};
use std::{process::Stdio, sync::Arc};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    sync::{mpsc, oneshot, watch},
};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy, Default)]
struct State {
    paused: bool,
    epoch: u64,
}
type Reply = oneshot::Sender<Result<Value, String>>;
type Message = (Value, Option<Reply>);
struct Driver(tokio::task::JoinHandle<()>);
impl Drop for Driver {
    fn drop(&mut self) {
        self.0.abort()
    }
}
#[derive(Clone)]
enum PreviewBackend {
    Subprocess {
        updates: mpsc::Sender<Message>,
        driver: Arc<Driver>,
    },
    /// Zero-subprocess in-process preview for `Soteria.app` Wingman mode (eliminates `--cu-hud`
    /// cold-start latency and duplicate ObjC cursor windows while keeping window capture working).
    InProcess { window_id: u32 },
}

#[derive(Clone)]
pub(super) struct Preview {
    state: watch::Receiver<State>,
    backend: PreviewBackend,
    offset: Option<(f64, f64)>,
}

impl Preview {
    pub fn in_process(window_id: u32, offset: (f64, f64)) -> Self {
        let (_signal, state) = watch::channel(State::default());
        Self {
            state,
            backend: PreviewBackend::InProcess { window_id },
            offset: Some(offset),
        }
    }

    pub async fn launch(browser: bool, cancel: &CancellationToken) -> Result<Self, String> {
        if !cfg!(target_os = "macos") {
            return Err("Computer controls require macOS".into());
        }
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        #[cfg(test)]
        let exe = std::env::var_os("SOTERIA_FIXTURE_BIN")
            .map(std::path::PathBuf::from)
            .unwrap_or(exe);
        if exe.file_name().is_none_or(|n| n != "soteria") {
            return Err("Launch ComputerUse from the soteria binary".into());
        }
        let mut child = tokio::process::Command::new(exe)
            .arg(if browser { "--cu-browser" } else { "--cu-hud" })
            .env_clear()
            .envs(soteria_security::child_env::child_environment())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| e.to_string())?;
        let mut input = child.stdin.take().ok_or("Preview unavailable")?;
        let mut output = BufReader::new(child.stdout.take().ok_or("Preview unavailable")?).lines();
        let cancel = cancel.clone();
        let (updates, mut queue) = mpsc::channel::<Message>(8);
        let (signal, state) = watch::channel(State::default());
        let task = tokio::spawn(async move {
            let _child = child;
            let mut pending = std::collections::HashMap::<u64, Reply>::new();
            let mut next = 0;
            loop {
                tokio::select! {
                    biased;
                    _=cancel.cancelled()=>return,
                    line=output.next_line()=>{
                        let Ok(Some(line))=line else {cancel.cancel();return};
                        let Ok(msg)=serde_json::from_str::<Value>(&line) else {cancel.cancel();return};
                        if let Some(id)=msg["id"].as_u64() {
                            if let Some(tx)=pending.remove(&id) {
                                let value=&msg["result"];
                                let _=tx.send(if let Some(err)=value["error"].as_str(){ Err(err.into()) }else{Ok(value.clone())});
                            }
                            continue
                        }
                        match msg["event"].as_str(){
                            Some("stop")=>{cancel.cancel();return},
                            Some("pause"|"resume")=>signal.send_modify(|s|{
                                s.paused=msg["event"]=="pause";s.epoch+=1;
                            }),
                            _=>{}
                        }
                    }
                    value=queue.recv()=>{
                        let Some((mut msg,reply))=value else{return};
                        if let Some(tx)=reply{
                            next+=1;
                            msg["id"]=next.into();
                            pending.insert(next,tx);
                        }
                        if input.write_all(format!("{msg}\n").as_bytes()).await.is_err(){cancel.cancel();return}
                    }
                }
            }
        });
        Ok(Self {
            state,
            backend: PreviewBackend::Subprocess {
                updates,
                driver: Arc::new(Driver(task)),
            },
            offset: None,
        })
    }
    pub async fn call(&self, msg: Value) -> Result<Value, String> {
        match &self.backend {
            PreviewBackend::Subprocess { updates, .. } => {
                let (tx, rx) = oneshot::channel();
                updates
                    .send((msg, Some(tx)))
                    .await
                    .map_err(|_| "Preview closed")?;
                rx.await.map_err(|_| "Preview closed")?
            }
            PreviewBackend::InProcess { .. } => Ok(json!({"ok": true})),
        }
    }
    pub async fn start_with_options(
        surface: &Surface,
        app: &str,
        in_process: bool,
        cancel: &CancellationToken,
    ) -> Result<Self, String> {
        match surface {
            Surface::Browser(b) => Ok(b.preview.clone()),
            Surface::Native(n) => {
                let w = n.snapshot_window();
                if in_process {
                    return Ok(Self::in_process(w.window_id, (w.x, w.y)));
                }
                let mut ui = Self::launch(false, cancel).await?;
                ui.offset = Some((w.x, w.y));
                ui.call(json!({"type":"controls","title":format!("Soteria · {app}"),"detail":"Observing",
                    "pid":w.pid,"wid":w.window_id,"window_title":w.title})).await?;
                Ok(ui)
            }
        }
    }
    pub async fn capture(&self) -> Result<Shot, String> {
        match &self.backend {
            PreviewBackend::Subprocess { .. } => {
                let image = self.call(json!({"type":"capture"})).await?;
                Ok(Shot {
                    base64: image["png"]
                        .as_str()
                        .filter(|v| !v.is_empty() && v.len() < 6 * 1024 * 1024)
                        .ok_or("Frame unavailable or too large")?
                        .to_string(),
                    media_type: "image/png",
                })
            }
            PreviewBackend::InProcess { window_id } => {
                let wid = *window_id;
                let jpg = tokio::task::spawn_blocking(move || capture_window_jpeg_base64(wid))
                    .await
                    .map_err(|e| e.to_string())??;
                Ok(Shot {
                    base64: jpg,
                    media_type: "image/jpeg",
                })
            }
        }
    }
    pub fn epoch(&self) -> u64 {
        self.state.borrow().epoch
    }
    pub fn current(&self, epoch: u64) -> bool {
        let state = self.state.borrow();
        let alive = match &self.backend {
            PreviewBackend::Subprocess { driver, .. } => !driver.0.is_finished(),
            PreviewBackend::InProcess { .. } => true,
        };
        !state.paused && state.epoch == epoch && alive
    }
    pub async fn ready(&self, cancel: &CancellationToken) -> Result<(), String> {
        if matches!(self.backend, PreviewBackend::InProcess { .. }) {
            if cancel.is_cancelled() {
                return Err("ComputerUse stopped".into());
            }
            return Ok(());
        }
        let mut state = self.state.clone();
        tokio::select! {
            biased;
            _=cancel.cancelled()=>Err("ComputerUse stopped".into()),
            r=state.wait_for(|s|!s.paused)=>r.map(|_|()).map_err(|_|"Preview closed".into())
        }
    }
    pub fn ensure_active(&self, cancel: &CancellationToken, epoch: u64) -> Result<(), String> {
        if cancel.is_cancelled() || !self.current(epoch) {
            return Err("ComputerUse interrupted. Observe again before continuing.".into());
        }
        Ok(())
    }
    pub fn point(&self, state: &View, el: &Element, op: &str) {
        if matches!(self.backend, PreviewBackend::InProcess { .. }) {
            return;
        }
        let [x, y, w, h] = el.rect;
        let x = x as f64 + w as f64 / 2.;
        let y = y as f64 + h as f64 / 2.;
        self.point_xy(
            x,
            y,
            f64::from(state.width.max(1)),
            f64::from(state.height.max(1)),
            op,
            &format!("{op} · {}", el.role),
        );
    }
    pub fn point_xy(&self, x: f64, y: f64, width: f64, height: f64, op: &str, detail: &str) {
        let PreviewBackend::Subprocess { updates, .. } = &self.backend else {
            return;
        };
        let mut update = json!({
            "type": "show",
            "title": "Soteria · ComputerUse",
            "detail": detail,
            "norm_x": x / width.max(1.0),
            "norm_y": y / height.max(1.0),
            "click_pulse": op == "click",
            "typing": op == "type",
        });
        if let Some((dx, dy)) = self.offset {
            update["cursor_x"] = (x + dx).into();
            update["cursor_y"] = (y + dy).into();
        }
        let _ = updates.try_send((update, None));
    }
}

fn capture_window_jpeg_base64(window_id: u32) -> Result<String, String> {
    use base64::Engine;
    let tmp = std::env::temp_dir().join(format!(
        "soteria-wingman-win-{window_id}-{}.jpg",
        uuid::Uuid::new_v4().simple()
    ));
    let wid_arg = window_id.to_string();
    let status = std::process::Command::new("/usr/sbin/screencapture")
        .args(["-x", "-o", "-t", "jpg", "-l", &wid_arg])
        .arg(&tmp)
        .status()
        .map_err(|e| format!("screencapture failed: {e}"))?;
    if !status.success() {
        let _ = std::fs::remove_file(&tmp);
        return Err("Window capture blocked (grant Screen Recording).".into());
    }
    let bytes = std::fs::read(&tmp).map_err(|e| format!("Failed reading window capture: {e}"))?;
    let _ = std::fs::remove_file(&tmp);
    if bytes.is_empty() || bytes.len() > 8 * 1024 * 1024 {
        return Err("Window capture unavailable or too large.".into());
    }
    Ok(base64::engine::general_purpose::STANDARD.encode(bytes))
}
