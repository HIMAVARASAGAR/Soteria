//! Safe Rust wrapper around documented macOS AppKit / CoreGraphics / Accessibility helpers
//! compiled from `native/macos_bridge.m` (and graceful no-op stubs on other OS targets).

#[cfg(target_os = "macos")]
use std::ffi::{CStr, CString};
use std::io::Write;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;

#[derive(Debug, Clone)]
pub struct TargetWindowInfo {
    pub window_id: u32,
    pub pid: i32,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub title: String,
}

#[derive(Debug, Clone)]
pub struct FrontmostAppInfo {
    pub pid: i32,
    pub name: String,
    pub bundle_id: String,
}

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn soteria_macos_frontmost_app(
        name_buf: *mut std::ffi::c_char,
        name_cap: std::ffi::c_int,
        bundle_buf: *mut std::ffi::c_char,
        bundle_cap: std::ffi::c_int,
    ) -> std::ffi::c_int;
    fn soteria_macos_find_window(
        app_query: *const std::ffi::c_char,
        isolate_agent_browser: std::ffi::c_int,
        pinned_pid: i32,
        pinned_wid: u32,
        out_wid: *mut u32,
        out_pid: *mut std::ffi::c_int,
        out_x: *mut f64,
        out_y: *mut f64,
        out_w: *mut f64,
        out_h: *mut f64,
        title_buf: *mut std::ffi::c_char,
        title_cap: std::ffi::c_int,
    ) -> std::ffi::c_int;
    fn soteria_macos_read_ax_text(
        pid: std::ffi::c_int,
        wid: u32,
        max_chars: std::ffi::c_int,
        out_buf: *mut std::ffi::c_char,
        out_cap: std::ffi::c_int,
    ) -> std::ffi::c_int;
    fn soteria_macos_cu_hud_run() -> std::ffi::c_int;
}

pub fn frontmost_app() -> Option<FrontmostAppInfo> {
    #[cfg(target_os = "macos")]
    {
        let mut name = vec![0i8; 256];
        let mut bundle = vec![0i8; 256];
        let pid = unsafe {
            soteria_macos_frontmost_app(name.as_mut_ptr(), 256, bundle.as_mut_ptr(), 256)
        };
        if pid <= 0 {
            return None;
        }
        let n = unsafe { CStr::from_ptr(name.as_ptr()) }
            .to_string_lossy()
            .into_owned();
        let b = unsafe { CStr::from_ptr(bundle.as_ptr()) }
            .to_string_lossy()
            .into_owned();
        Some(FrontmostAppInfo {
            pid,
            name: n,
            bundle_id: b,
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

pub fn find_window(
    app_query: &str,
    isolate_agent_browser: bool,
    pinned: Option<&TargetWindowInfo>,
) -> Option<TargetWindowInfo> {
    #[cfg(target_os = "macos")]
    {
        let c_query = CString::new(app_query).ok()?;
        let mut wid = 0u32;
        let mut pid = 0i32;
        let mut x = 0.0f64;
        let mut y = 0.0f64;
        let mut w = 0.0f64;
        let mut h = 0.0f64;
        let mut title = vec![0i8; 512];
        let rc = unsafe {
            soteria_macos_find_window(
                c_query.as_ptr(),
                i32::from(isolate_agent_browser),
                pinned.map_or(0, |w| w.pid),
                pinned.map_or(0, |w| w.window_id),
                &mut wid,
                &mut pid,
                &mut x,
                &mut y,
                &mut w,
                &mut h,
                title.as_mut_ptr(),
                512,
            )
        };
        if rc != 0 || wid == 0 {
            return None;
        }
        let t = unsafe { CStr::from_ptr(title.as_ptr()) }
            .to_string_lossy()
            .into_owned();
        Some(TargetWindowInfo {
            window_id: wid,
            pid,
            x,
            y,
            width: w,
            height: h,
            title: t,
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app_query, isolate_agent_browser, pinned);
        None
    }
}

pub fn read_ax_text(pid: i32, wid: u32, max_chars: usize) -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        let cap = max_chars.clamp(512, 32_768) + 1;
        let mut buf = vec![0i8; cap];
        let rc = unsafe {
            soteria_macos_read_ax_text(pid, wid, max_chars as i32, buf.as_mut_ptr(), cap as i32)
        };
        if rc != 0 {
            return None;
        }
        let s = unsafe { CStr::from_ptr(buf.as_ptr()) }
            .to_string_lossy()
            .into_owned();
        (!s.trim().is_empty()).then_some(s)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (pid, wid, max_chars);
        None
    }
}

pub fn run_cu_hud_process() -> i32 {
    #[cfg(target_os = "macos")]
    unsafe {
        soteria_macos_cu_hud_run()
    }
    #[cfg(not(target_os = "macos"))]
    {
        1
    }
}

/// Optional subprocess handle driving `soteria --cu-hud` for live floating preview + ghost cursor.
pub struct LiveOverlayHud {
    child: Mutex<Option<Child>>,
}

impl Default for LiveOverlayHud {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveOverlayHud {
    pub fn new() -> Self {
        Self {
            child: Mutex::new(None),
        }
    }

    fn ensure_started(&self) {
        if !cfg!(target_os = "macos") || std::env::var("SOTERIA_CU_OVERLAY").is_ok_and(|v| v == "0")
        {
            return;
        }
        let mut guard = self.child.lock().expect("hud child mutex");
        if guard.is_some() {
            return;
        }
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        // Avoid spawning inside unit test binaries unless explicitly `--cu-hud` is supported
        if exe.file_name().is_some_and(|n| n != "soteria") {
            return;
        }
        if let Ok(child) = Command::new(exe)
            .arg("--cu-hud")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            *guard = Some(child);
        }
    }

    pub fn update(
        &self,
        title: &str,
        detail: &str,
        cursor: Option<(f64, f64, bool)>,
        image_path: Option<&Path>,
    ) {
        self.ensure_started();
        let mut guard = self.child.lock().expect("hud child mutex");
        let Some(ref mut child) = *guard else {
            return;
        };
        let Some(ref mut stdin) = child.stdin else {
            return;
        };
        let mut obj = serde_json::json!({
            "type": "show",
            "title": title,
            "detail": detail,
        });
        if let Some((x, y, pulse)) = cursor {
            obj["cursor_x"] = serde_json::json!(x);
            obj["cursor_y"] = serde_json::json!(y);
            obj["click_pulse"] = serde_json::json!(pulse);
        }
        if let Some(p) = image_path {
            obj["image_path"] = serde_json::json!(p.display().to_string());
        }
        let _ = writeln!(stdin, "{}", obj);
        let _ = stdin.flush();
    }

    pub fn refresh_frame(&self, path: Option<&Path>) {
        let mut child = self.child.lock().expect("hud child");
        if let Some(stdin) = child.as_mut().and_then(|c| c.stdin.as_mut()) {
            let _ = writeln!(
                stdin,
                "{}",
                serde_json::json!({"type": "frame", "image_path": path})
            );
        }
    }

    pub fn close(&self) {
        let mut guard = self.child.lock().expect("hud child mutex");
        if let Some(mut child) = guard.take() {
            if let Some(ref mut stdin) = child.stdin {
                let _ = writeln!(stdin, "{{\"type\":\"quit\"}}");
                let _ = stdin.flush();
            }
            let _ = child.wait();
        }
    }
}

impl Drop for LiveOverlayHud {
    fn drop(&mut self) {
        self.close();
    }
}
