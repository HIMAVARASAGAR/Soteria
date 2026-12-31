//! Scoped native macOS Accessibility & background CGEvent window control.
use super::{Preview, View};
use serde_json::{Value, json};
use soteria_agent_s::{
    HostDesktopEnvironment,
    macos_native::{self, TargetWindowInfo, WindowDiscoveryResult},
};
use std::{path::Path, sync::Mutex, time::Duration};
use tokio_util::sync::CancellationToken;

pub(super) struct Native {
    window: Mutex<TargetWindowInfo>,
    app: String,
    env: HostDesktopEnvironment,
    prefer_background: bool,
}

impl Native {
    pub fn open(
        cwd: &Path,
        app: &str,
        allow_launch: bool,
        prefer_background: bool,
    ) -> Result<Self, String> {
        if !cfg!(target_os = "macos") {
            return Err("Native observation requires macOS".into());
        }
        let env =
            HostDesktopEnvironment::with_options(cwd, false, Some(app.into()), prefer_background);
        let window = Self::discover_or_launch(&env, app, allow_launch)?;
        if !window.on_screen || window.minimized || window.host_app {
            return Err("Choose one visible application window outside Soteria".into());
        }
        // Probe AX availability opportunistically; never block coordinate/HID control on non-AX apps.
        let _ = bridge(&window, app, json!({"check":true}), None);
        Ok(Self {
            window: Mutex::new(window),
            app: app.into(),
            env,
            prefer_background,
        })
    }

    fn pick_best_window(windows: Vec<TargetWindowInfo>) -> Option<TargetWindowInfo> {
        windows
            .into_iter()
            .filter(|w| w.on_screen && !w.minimized && !w.host_app)
            .max_by(|a, b| {
                let key_a = (u8::from(a.is_main), (a.width * a.height) as i64);
                let key_b = (u8::from(b.is_main), (b.width * b.height) as i64);
                key_a.cmp(&key_b)
            })
    }

    fn try_resolve(env: &HostDesktopEnvironment, app: &str) -> Result<TargetWindowInfo, String> {
        if let Ok(w) = env.resolve_target_window()
            && w.on_screen
            && !w.minimized
            && !w.host_app
        {
            return Ok(w);
        }
        match macos_native::discover_windows(app, false, None, None) {
            WindowDiscoveryResult::Found(w) if w.on_screen && !w.minimized && !w.host_app => Ok(w),
            WindowDiscoveryResult::Ambiguous { windows, .. } => Self::pick_best_window(windows)
                .ok_or_else(|| format!("No visible window found for `{app}`")),
            WindowDiscoveryResult::AppNotRunning { .. } => {
                Err(format!("Application `{app}` is not running"))
            }
            WindowDiscoveryResult::NoWindows { .. } => {
                Err(format!("Application `{app}` has no open window"))
            }
            _ => env.resolve_target_window(),
        }
    }

    fn discover_or_launch(
        env: &HostDesktopEnvironment,
        app: &str,
        allow_launch: bool,
    ) -> Result<TargetWindowInfo, String> {
        match Self::try_resolve(env, app) {
            Ok(w) => Ok(w),
            Err(first_err) if allow_launch => {
                if macos_native::launch_target(app, false, None).is_err() {
                    let _ = std::process::Command::new("/usr/bin/open")
                        .args(["-a", app])
                        .status();
                }
                for attempt in 0..16 {
                    let backoff_ms = match attempt {
                        0 => 40,
                        1 => 60,
                        2 => 80,
                        3 => 120,
                        _ => 160,
                    };
                    std::thread::sleep(Duration::from_millis(backoff_ms));
                    if let Ok(w) = Self::try_resolve(env, app) {
                        return Ok(w);
                    }
                }
                Err(first_err)
            }
            Err(err) => Err(err),
        }
    }

    pub fn snapshot_window(&self) -> TargetWindowInfo {
        self.window.lock().expect("native window mutex").clone()
    }

    fn refresh_and_validate(&self) -> Result<TargetWindowInfo, String> {
        let now = Self::try_resolve(&self.env, &self.app)?;
        if !now.on_screen || now.minimized || now.host_app {
            return Err("Target window is minimized or hidden. Bring it on screen first.".into());
        }
        let mut guard = self.window.lock().expect("native window mutex");
        *guard = now.clone();
        Ok(now)
    }

    async fn inspect(&self, request: Value, gate: Option<DispatchGate>) -> Result<Value, String> {
        let win = self.snapshot_window();
        let app = self.app.clone();
        tokio::task::spawn_blocking(move || bridge(&win, &app, request, gate.as_ref()))
            .await
            .map_err(|e| e.to_string())?
    }

    pub async fn view(&self) -> Result<View, String> {
        let win = self.refresh_and_validate()?;
        match self.inspect(json!({}), None).await {
            Ok(out) => {
                let _ = self.refresh_and_validate();
                serde_json::from_value(out).map_err(|e| format!("Invalid AX observation: {e}"))
            }
            Err(_) => Ok(View {
                title: win.title,
                width: win.width.round() as i32,
                height: win.height.round() as i32,
                elements: Vec::new(),
                unavailable: false,
            }),
        }
    }

    pub async fn dispatch(
        &self,
        request: Value,
        preview: &Preview,
        cancel: &CancellationToken,
        epoch: u64,
    ) -> Result<Value, String> {
        let current_win = self.refresh_and_validate()?;
        let token = cancel.child_token();
        // A timed-out future must also invalidate work waiting in the blocking pool.
        let _guard = token.clone().drop_guard();
        let gate = DispatchGate {
            token: token.clone(),
            preview: preview.clone(),
            epoch,
        };
        let hid_only = request["hid"] == true
            || (!self.prefer_background && request["action"].as_str() == Some("click"));
        if !hid_only
            && let Ok(res) = self.inspect(request.clone(), Some(gate)).await
            && res["dispatched"] == true
        {
            return Ok(res);
        }
        if token.is_cancelled() || !preview.current(epoch) {
            return Err("Control interrupted before cursor dispatch.".into());
        }
        let win = self.refresh_and_validate().unwrap_or(current_win);
        if let Some((abs_x, abs_y)) = target_point_from_request(&win, &request) {
            let op = request["action"].as_str().unwrap_or("action");
            let detail = match op {
                "type" => "Type text",
                "click" => "Click",
                "scroll" => "Scroll",
                _ => op,
            };
            preview.point_xy(
                abs_x - win.x,
                abs_y - win.y,
                win.width,
                win.height,
                op,
                detail,
            );
        }
        let req = request;
        let prefer_bg = self.prefer_background;
        tokio::task::spawn_blocking(move || dispatch_background(&win, &req, prefer_bg))
            .await
            .map_err(|e| e.to_string())?
    }

    pub async fn wait(&self, ms: u64) -> Result<(), String> {
        if self.inspect(json!({"wait":ms}), None).await.is_err() {
            tokio::time::sleep(Duration::from_millis(ms.min(200))).await;
        }
        Ok(())
    }
}

fn target_point_from_request(window: &TargetWindowInfo, request: &Value) -> Option<(f64, f64)> {
    if let (Some(x), Some(y)) = (request["x"].as_f64(), request["y"].as_f64()) {
        return Some((window.x + x, window.y + y));
    }
    if let Some(arr) = request["expected"]["rect"].as_array()
        && arr.len() == 4
        && let (Some(rx), Some(ry), Some(rw), Some(rh)) = (
            arr[0].as_f64(),
            arr[1].as_f64(),
            arr[2].as_f64(),
            arr[3].as_f64(),
        )
    {
        return Some((window.x + rx + rw / 2.0, window.y + ry + rh / 2.0));
    }
    None
}

fn dispatch_background(
    window: &TargetWindowInfo,
    request: &Value,
    prefer_background: bool,
) -> Result<Value, String> {
    use soteria_agent_s::macos_native;
    let action = request["action"].as_str().unwrap_or("");
    match action {
        "click" => {
            let (x, y) = target_point_from_request(window, request)
                .ok_or("Missing coordinates for background click")?;
            let out = macos_native::click(
                window.pid,
                window.window_id,
                x,
                y,
                1,
                0,
                0,
                prefer_background,
            )?;
            Ok(json!({"dispatched": true, "channel": out.channel}))
        }
        "type" => {
            let text = request["text"].as_str().ok_or("Missing text to type")?;
            let xy = target_point_from_request(window, request);
            let overwrite = request["overwrite"].as_bool().unwrap_or(true);
            let enter = request["enter"].as_bool().unwrap_or(false);
            let out =
                macos_native::type_text(window.pid, window.window_id, xy, text, overwrite, enter)?;
            Ok(json!({"dispatched": true, "channel": out.channel}))
        }
        "press" => {
            let raw_key = request["key"].as_str().ok_or("Missing key")?;
            let keys: Vec<String> = raw_key
                .split('+')
                .map(|part| part.trim().to_ascii_lowercase())
                .collect();
            let (kc, flags) = macos_native::macos_keycode_and_flags(&keys)
                .ok_or_else(|| format!("Unsupported key `{raw_key}`"))?;
            let out = macos_native::key_or_scroll(
                window.pid,
                window.window_id,
                false,
                0.0,
                0.0,
                0,
                0,
                kc,
                flags,
            )?;
            Ok(json!({"dispatched": true, "channel": out.channel}))
        }
        "scroll" => {
            let (x, y) = target_point_from_request(window, request).unwrap_or((
                window.x + window.width / 2.0,
                window.y + window.height / 2.0,
            ));
            let dy = if request["direction"].as_str() == Some("up") {
                6
            } else {
                -6
            };
            let out =
                macos_native::key_or_scroll(window.pid, window.window_id, true, x, y, 0, dy, 0, 0)?;
            Ok(json!({"dispatched": true, "channel": out.channel}))
        }
        _ => Err(format!("Unsupported background action `{action}`")),
    }
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
struct DispatchGate {
    token: CancellationToken,
    preview: Preview,
    epoch: u64,
}

#[cfg(target_os = "macos")]
fn bridge(
    window: &TargetWindowInfo,
    app: &str,
    request: Value,
    gate: Option<&DispatchGate>,
) -> Result<Value, String> {
    use std::ffi::c_void;
    unsafe extern "C" {
        fn soteria_controls(
            pid: i32,
            wid: u32,
            bytes: *const u8,
            len: usize,
            out: *mut u8,
            cap: usize,
            active: extern "C" fn(*const c_void) -> i32,
            gate: *const c_void,
        ) -> i32;
    }
    extern "C" fn active(ptr: *const c_void) -> i32 {
        // SAFETY: soteria_controls invokes this synchronously while gate is borrowed.
        let Some(gate) = (unsafe { ptr.cast::<DispatchGate>().as_ref() }) else {
            return 0;
        };
        i32::from(!gate.token.is_cancelled() && gate.preview.current(gate.epoch))
    }
    let input = serde_json::to_vec(&json!({"app":app,"title":window.title,"request":request}))
        .map_err(|e| e.to_string())?;
    let mut out = vec![0u8; 512 * 1024];
    let ptr = gate.map_or(std::ptr::null(), |g| std::ptr::from_ref(g).cast());
    // SAFETY: both buffers and the optional gate live through this synchronous
    // bridge call. The bridge copies the result and retains no pointers.
    let n = unsafe {
        soteria_controls(
            window.pid,
            window.window_id,
            input.as_ptr(),
            input.len(),
            out.as_mut_ptr(),
            out.len(),
            active,
            ptr,
        )
    };
    if n <= 0 || n as usize > out.len() {
        return Err("AX target unavailable, changed, or unsupported. No automatic retry.".into());
    }
    serde_json::from_slice(&out[..n as usize]).map_err(|e| e.to_string())
}
#[cfg(not(target_os = "macos"))]
fn bridge(
    _: &TargetWindowInfo,
    _: &str,
    _: Value,
    _: Option<&DispatchGate>,
) -> Result<Value, String> {
    Err("Unsupported host".into())
}
