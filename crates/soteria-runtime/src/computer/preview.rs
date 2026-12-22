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
pub(super) struct Preview {
    state: watch::Receiver<State>,
    updates: mpsc::Sender<Message>,
    driver: Arc<Driver>,
    offset: Option<(f64, f64)>,
}

impl Preview {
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
            updates,
            driver: Arc::new(Driver(task)),
            offset: None,
        })
    }
    pub async fn call(&self, msg: Value) -> Result<Value, String> {
        let (tx, rx) = oneshot::channel();
        self.updates
            .send((msg, Some(tx)))
            .await
            .map_err(|_| "Preview closed")?;
        rx.await.map_err(|_| "Preview closed")?
    }
    pub async fn start(
        surface: &Surface,
        app: &str,
        cancel: &CancellationToken,
    ) -> Result<Self, String> {
        match surface {
            Surface::Browser(b) => Ok(b.preview.clone()),
            Surface::Native(n) => {
                let w = &n.window;
                let mut ui = Self::launch(false, cancel).await?;
                ui.offset = Some((w.x, w.y));
                ui.call(json!({"type":"controls","title":format!("Soteria · {app}"),"detail":"Observing",
                    "pid":w.pid,"wid":w.window_id,"window_title":w.title})).await?;
                Ok(ui)
            }
        }
    }
    pub async fn capture(&self) -> Result<Shot, String> {
        let image = self.call(json!({"type":"capture"})).await?;
        Ok(Shot(
            image["png"]
                .as_str()
                .filter(|v| !v.is_empty() && v.len() < 6 * 1024 * 1024)
                .ok_or("Frame unavailable or too large")?
                .to_string(),
        ))
    }
    pub fn epoch(&self) -> u64 {
        self.state.borrow().epoch
    }
    pub fn current(&self, epoch: u64) -> bool {
        let state = self.state.borrow();
        !state.paused && state.epoch == epoch && !self.driver.0.is_finished()
    }
    pub async fn ready(&self, cancel: &CancellationToken) -> Result<(), String> {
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
        let _ = self.updates.try_send((update, None));
    }
}
