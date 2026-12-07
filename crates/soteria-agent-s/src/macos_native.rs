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

#[derive(Debug, Clone)]
pub struct MacActionOutcome {
    pub channel: String,
    pub focus_restored: bool,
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
        out_wid: *mut u32,
        out_pid: *mut std::ffi::c_int,
        out_x: *mut f64,
        out_y: *mut f64,
        out_w: *mut f64,
        out_h: *mut f64,
        title_buf: *mut std::ffi::c_char,
        title_cap: std::ffi::c_int,
    ) -> std::ffi::c_int;
    fn soteria_macos_launch_agent_browser(
        profile_dir: *const std::ffi::c_char,
        initial_url: *const std::ffi::c_char,
        err_buf: *mut std::ffi::c_char,
        err_cap: std::ffi::c_int,
    ) -> std::ffi::c_int;
    fn soteria_macos_read_ax_text(
        pid: std::ffi::c_int,
        wid: u32,
        max_chars: std::ffi::c_int,
        out_buf: *mut std::ffi::c_char,
        out_cap: std::ffi::c_int,
    ) -> std::ffi::c_int;
    fn soteria_macos_click(
        pid: std::ffi::c_int,
        screen_x: f64,
        screen_y: f64,
        num_clicks: std::ffi::c_int,
        button: std::ffi::c_int,
        allow_global: std::ffi::c_int,
        channel_buf: *mut std::ffi::c_char,
        channel_cap: std::ffi::c_int,
        out_focus_restored: *mut std::ffi::c_int,
    ) -> std::ffi::c_int;
    fn soteria_macos_type_text(
        pid: std::ffi::c_int,
        opt_x: f64,
        opt_y: f64,
        has_xy: std::ffi::c_int,
        text_utf8: *const std::ffi::c_char,
        overwrite: std::ffi::c_int,
        enter_key: std::ffi::c_int,
        allow_global: std::ffi::c_int,
        channel_buf: *mut std::ffi::c_char,
        channel_cap: std::ffi::c_int,
        out_focus_restored: *mut std::ffi::c_int,
    ) -> std::ffi::c_int;
    fn soteria_macos_key_and_scroll(
        pid: std::ffi::c_int,
        is_scroll: std::ffi::c_int,
        x: f64,
        y: f64,
        dx: i32,
        dy: i32,
        keycode: i32,
        cg_flags: u64,
        allow_global: std::ffi::c_int,
        channel_buf: *mut std::ffi::c_char,
        channel_cap: std::ffi::c_int,
        out_focus_restored: *mut std::ffi::c_int,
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

pub fn find_window(app_query: &str, isolate_agent_browser: bool) -> Option<TargetWindowInfo> {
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
        let _ = (app_query, isolate_agent_browser);
        None
    }
}

pub fn launch_agent_browser(profile_dir: &Path, initial_url: Option<&str>) -> Result<i32, String> {
    #[cfg(target_os = "macos")]
    {
        let p = CString::new(profile_dir.to_string_lossy().as_ref()).map_err(|e| e.to_string())?;
        let u = CString::new(initial_url.unwrap_or("")).map_err(|e| e.to_string())?;
        let mut err = vec![0i8; 512];
        let pid = unsafe {
            soteria_macos_launch_agent_browser(p.as_ptr(), u.as_ptr(), err.as_mut_ptr(), 512)
        };
        if pid <= 0 {
            let msg = unsafe { CStr::from_ptr(err.as_ptr()) }
                .to_string_lossy()
                .into_owned();
            return Err(if msg.is_empty() {
                "Failed launching isolated agent browser".into()
            } else {
                msg
            });
        }
        Ok(pid)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (profile_dir, initial_url);
        Err("Isolated AgentBrowser is currently implemented for macOS only.".into())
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

pub fn click(
    pid: i32,
    screen_x: f64,
    screen_y: f64,
    num_clicks: i32,
    button: i32,
    allow_global: bool,
) -> Result<MacActionOutcome, String> {
    #[cfg(target_os = "macos")]
    {
        let mut chan = vec![0i8; 64];
        let mut restored = 0i32;
        let rc = unsafe {
            soteria_macos_click(
                pid,
                screen_x,
                screen_y,
                num_clicks,
                button,
                i32::from(allow_global),
                chan.as_mut_ptr(),
                64,
                &mut restored,
            )
        };
        let channel = unsafe { CStr::from_ptr(chan.as_ptr()) }
            .to_string_lossy()
            .into_owned();
        if rc != 0 {
            return Err(format!("Native macOS click blocked/failed ({channel})"));
        }
        Ok(MacActionOutcome {
            channel,
            focus_restored: restored != 0,
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (pid, screen_x, screen_y, num_clicks, button, allow_global);
        Err("macOS native bridge unavailable".into())
    }
}

#[allow(clippy::too_many_arguments)]
pub fn type_text(
    pid: i32,
    opt_xy: Option<(f64, f64)>,
    text: &str,
    overwrite: bool,
    enter_key: bool,
    allow_global: bool,
) -> Result<MacActionOutcome, String> {
    #[cfg(target_os = "macos")]
    {
        let c_text = CString::new(text).map_err(|e| e.to_string())?;
        let mut chan = vec![0i8; 64];
        let mut restored = 0i32;
        let (has_xy, x, y) = match opt_xy {
            Some((px, py)) => (1, px, py),
            None => (0, 0.0, 0.0),
        };
        let rc = unsafe {
            soteria_macos_type_text(
                pid,
                x,
                y,
                has_xy,
                c_text.as_ptr(),
                i32::from(overwrite),
                i32::from(enter_key),
                i32::from(allow_global),
                chan.as_mut_ptr(),
                64,
                &mut restored,
            )
        };
        let channel = unsafe { CStr::from_ptr(chan.as_ptr()) }
            .to_string_lossy()
            .into_owned();
        if rc != 0 {
            return Err(format!("Native macOS type failed ({channel})"));
        }
        Ok(MacActionOutcome {
            channel,
            focus_restored: restored != 0,
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (pid, opt_xy, text, overwrite, enter_key, allow_global);
        Err("macOS native bridge unavailable".into())
    }
}

pub fn map_macos_hotkey(keys: &[String]) -> Option<(i32, u64)> {
    const CMD_MASK: u64 = 1 << 20; // kCGEventFlagMaskCommand
    const SHIFT_MASK: u64 = 1 << 17; // kCGEventFlagMaskShift
    const ALT_MASK: u64 = 1 << 19; // kCGEventFlagMaskAlternate
    const CTRL_MASK: u64 = 1 << 18; // kCGEventFlagMaskControl

    let mut flags = 0u64;
    let mut main_code: Option<i32> = None;
    for k in keys {
        match k.trim().to_ascii_lowercase().as_str() {
            "cmd" | "command" | "win" | "super" => flags |= CMD_MASK,
            "shift" => flags |= SHIFT_MASK,
            "alt" | "option" => flags |= ALT_MASK,
            "ctrl" | "control" => flags |= CTRL_MASK,
            "enter" | "return" => main_code = Some(36),
            "tab" => main_code = Some(48),
            "space" => main_code = Some(49),
            "delete" | "backspace" => main_code = Some(51),
            "esc" | "escape" => main_code = Some(53),
            "left" => main_code = Some(123),
            "right" => main_code = Some(124),
            "down" => main_code = Some(125),
            "up" => main_code = Some(126),
            "a" => main_code = Some(0),
            "b" => main_code = Some(11),
            "c" => main_code = Some(8),
            "d" => main_code = Some(2),
            "e" => main_code = Some(14),
            "f" => main_code = Some(3),
            "g" => main_code = Some(5),
            "h" => main_code = Some(4),
            "i" => main_code = Some(34),
            "j" => main_code = Some(38),
            "k" => main_code = Some(40),
            "l" => main_code = Some(37),
            "m" => main_code = Some(46),
            "n" => main_code = Some(45),
            "o" => main_code = Some(31),
            "p" => main_code = Some(35),
            "q" => main_code = Some(12),
            "r" => main_code = Some(15),
            "s" => main_code = Some(1),
            "t" => main_code = Some(17),
            "u" => main_code = Some(32),
            "v" => main_code = Some(9),
            "w" => main_code = Some(13),
            "x" => main_code = Some(7),
            "y" => main_code = Some(16),
            "z" => main_code = Some(6),
            _ => return None,
        }
    }
    main_code.map(|kc| (kc, flags))
}

#[allow(clippy::too_many_arguments)]
pub fn key_or_scroll(
    pid: i32,
    is_scroll: bool,
    x: f64,
    y: f64,
    dx: i32,
    dy: i32,
    keycode: i32,
    cg_flags: u64,
    allow_global: bool,
) -> Result<MacActionOutcome, String> {
    #[cfg(target_os = "macos")]
    {
        let mut chan = vec![0i8; 64];
        let mut restored = 0i32;
        let rc = unsafe {
            soteria_macos_key_and_scroll(
                pid,
                i32::from(is_scroll),
                x,
                y,
                dx,
                dy,
                keycode,
                cg_flags,
                i32::from(allow_global),
                chan.as_mut_ptr(),
                64,
                &mut restored,
            )
        };
        let channel = unsafe { CStr::from_ptr(chan.as_ptr()) }
            .to_string_lossy()
            .into_owned();
        if rc != 0 {
            return Err(format!("Native macOS key/scroll failed ({channel})"));
        }
        Ok(MacActionOutcome {
            channel,
            focus_restored: restored != 0,
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (
            pid,
            is_scroll,
            x,
            y,
            dx,
            dy,
            keycode,
            cg_flags,
            allow_global,
        );
        Err("macOS native bridge unavailable".into())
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
        if exe
            .file_name()
            .is_some_and(|n| !n.to_string_lossy().starts_with("soteria"))
        {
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
