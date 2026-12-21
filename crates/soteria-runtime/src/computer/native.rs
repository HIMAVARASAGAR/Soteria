//! Native input is opt-in. Resolve one AX control in a pinned window.
//! No mouse, global keyboard or geometry-only fallback.
use super::{Preview, View};
use serde_json::{Value, json};
use soteria_agent_s::{HostDesktopEnvironment, macos_native::TargetWindowInfo};
use std::path::Path;
use tokio_util::sync::CancellationToken;
pub(super) struct Native {
    pub window: TargetWindowInfo,
    app: String,
    env: HostDesktopEnvironment,
}
impl Native {
    pub fn open(cwd: &Path, app: &str) -> Result<Self, String> {
        if !cfg!(target_os = "macos") {
            return Err("Native observation requires macOS".into());
        }
        let env = HostDesktopEnvironment::with_options(cwd, false, Some(app.into()), true);
        let window = env.resolve_target_window()?;
        if !window.on_screen || window.minimized || window.host_app {
            return Err("Choose one visible application window outside the host terminal".into());
        }
        // Check the bundle ID before even attaching the local preview.
        bridge(&window, app, json!({"check":true}), None)?;
        Ok(Self {
            window,
            app: app.into(),
            env,
        })
    }
    fn validate(&self) -> Result<(), String> {
        let now = self.env.resolve_target_window()?;
        let w = &self.window;
        if !now.on_screen
            || now.minimized
            || now.host_app
            || (now.x, now.y, now.width, now.height) != (w.x, w.y, w.width, w.height)
        {
            return Err("Window changed. Select it again.".into());
        }
        Ok(())
    }
    async fn inspect(&self, request: Value, gate: Option<DispatchGate>) -> Result<Value, String> {
        let win = self.window.clone();
        let app = self.app.clone();
        tokio::task::spawn_blocking(move || bridge(&win, &app, request, gate.as_ref()))
            .await
            .map_err(|e| e.to_string())?
    }
    pub async fn view(&self) -> Result<View, String> {
        self.validate()?;
        let out = self.inspect(json!({}), None).await?;
        self.validate()?;
        serde_json::from_value(out).map_err(|e| format!("Invalid AX observation: {e}"))
    }
    pub async fn dispatch(
        &self,
        request: Value,
        preview: &Preview,
        cancel: &CancellationToken,
        epoch: u64,
    ) -> Result<Value, String> {
        self.validate()?;
        let token = cancel.child_token();
        // A timed-out future must also invalidate work waiting in the blocking pool.
        let _guard = token.clone().drop_guard();
        let gate = DispatchGate {
            token,
            preview: preview.clone(),
            epoch,
        };
        self.inspect(request, Some(gate)).await
    }
    pub async fn wait(&self, ms: u64) -> Result<(), String> {
        self.inspect(json!({"wait":ms}), None).await?;
        Ok(())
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
