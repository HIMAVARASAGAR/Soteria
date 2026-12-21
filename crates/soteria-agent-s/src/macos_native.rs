//! Safe Rust wrapper around documented macOS AppKit / CoreGraphics / Accessibility helpers
//! compiled from `native/macos_bridge.m` (and graceful stubs on other OS targets).
//! Soteria reaps the preview as soon as it exits.

use serde::Deserialize;
#[cfg(target_os = "macos")]
use std::ffi::{CStr, CString};
use std::io::Write;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;

#[derive(Debug, Clone, Deserialize)]
pub struct TargetWindowInfo {
    pub window_id: u32,
    pub pid: i32,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub title: String,
    #[serde(default)]
    pub on_screen: bool,
    #[serde(default)]
    pub standard_ax: bool,
    #[serde(default)]
    pub is_main: bool,
    #[serde(default)]
    pub minimized: bool,
    #[serde(default)]
    pub host_app: bool,
}

#[derive(Debug, Clone)]
pub enum WindowDiscoveryResult {
    Found(TargetWindowInfo),
    AppNotRunning {
        app: String,
        agent_browser: bool,
        running_apps: Vec<String>,
    },
    NoWindows {
        app: String,
        pids: Vec<i32>,
    },
    Ambiguous {
        app: String,
        windows: Vec<TargetWindowInfo>,
        filter_miss: bool,
    },
    Unsupported(String),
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
    fn soteria_macos_discover_windows(
        app_query: *const std::ffi::c_char,
        isolate_agent_browser: std::ffi::c_int,
        window_id_filter: u32,
        window_title_filter: *const std::ffi::c_char,
        json_out: *mut std::ffi::c_char,
        json_cap: std::ffi::c_int,
    ) -> std::ffi::c_int;
    fn soteria_macos_launch_target(
        app_query: *const std::ffi::c_char,
        isolate_agent_browser: std::ffi::c_int,
        optional_url: *const std::ffi::c_char,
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
    #[allow(dead_code)]
    fn soteria_macos_click(
        pid: std::ffi::c_int,
        wid: u32,
        x: f64,
        y: f64,
        num_clicks: std::ffi::c_int,
        button_type: std::ffi::c_int,
        hold_flags: u64,
        allow_pid_event: std::ffi::c_int,
        channel_buf: *mut std::ffi::c_char,
        channel_cap: std::ffi::c_int,
        out_restored: *mut std::ffi::c_int,
    ) -> std::ffi::c_int;
    #[allow(dead_code)]
    fn soteria_macos_type_text(
        pid: std::ffi::c_int,
        wid: u32,
        has_xy: std::ffi::c_int,
        x: f64,
        y: f64,
        text_cstr: *const std::ffi::c_char,
        overwrite: std::ffi::c_int,
        press_enter: std::ffi::c_int,
        channel_buf: *mut std::ffi::c_char,
        channel_cap: std::ffi::c_int,
        out_restored: *mut std::ffi::c_int,
    ) -> std::ffi::c_int;
    #[allow(dead_code)]
    fn soteria_macos_key_and_scroll(
        pid: std::ffi::c_int,
        wid: u32,
        is_scroll: std::ffi::c_int,
        x: f64,
        y: f64,
        dx: std::ffi::c_int,
        dy: std::ffi::c_int,
        keycode: std::ffi::c_int,
        cg_flags: u64,
        channel_buf: *mut std::ffi::c_char,
        channel_cap: std::ffi::c_int,
        out_restored: *mut std::ffi::c_int,
    ) -> std::ffi::c_int;
    fn soteria_macos_cu_hud_run() -> std::ffi::c_int;
    fn soteria_macos_hid_click(
        pid: std::ffi::c_int,
        wid: u32,
        x: f64,
        y: f64,
        num_clicks: std::ffi::c_int,
        button_type: std::ffi::c_int,
        hold_flags: u64,
        channel_buf: *mut std::ffi::c_char,
        channel_cap: std::ffi::c_int,
    ) -> std::ffi::c_int;
    fn soteria_macos_hid_type_text(
        pid: std::ffi::c_int,
        wid: u32,
        has_xy: std::ffi::c_int,
        x: f64,
        y: f64,
        text_cstr: *const std::ffi::c_char,
        overwrite: std::ffi::c_int,
        press_enter: std::ffi::c_int,
        channel_buf: *mut std::ffi::c_char,
        channel_cap: std::ffi::c_int,
    ) -> std::ffi::c_int;
    fn soteria_macos_hid_key_and_scroll(
        pid: std::ffi::c_int,
        wid: u32,
        is_scroll: std::ffi::c_int,
        x: f64,
        y: f64,
        dx: std::ffi::c_int,
        dy: std::ffi::c_int,
        keycode: std::ffi::c_int,
        cg_flags: u64,
        channel_buf: *mut std::ffi::c_char,
        channel_cap: std::ffi::c_int,
    ) -> std::ffi::c_int;
}

#[derive(Debug, Deserialize)]
struct DiscoverWindowsJson {
    status: String,
    #[serde(default)]
    app: String,
    #[serde(default)]
    agent_browser: bool,
    #[serde(default)]
    pids: Vec<i32>,
    #[serde(default)]
    windows: Vec<TargetWindowInfo>,
    #[serde(default)]
    running_apps: Vec<String>,
}

type CapturePermissions = (Option<bool>, Option<bool>, Option<(u32, u32)>);

pub(crate) fn capture_permissions() -> CapturePermissions {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn soteria_capture_permissions(
                screen: *mut bool,
                ax: *mut bool,
                width: *mut u32,
                height: *mut u32,
            );
        }
        let (mut screen, mut ax, mut width, mut height) = (false, false, 0, 0);
        unsafe {
            soteria_capture_permissions(&mut screen, &mut ax, &mut width, &mut height);
        }
        (
            Some(screen),
            Some(ax),
            (width > 0 && height > 0).then_some((width, height)),
        )
    }
    #[cfg(not(target_os = "macos"))]
    {
        (None, None, None)
    }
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

pub fn discover_windows(
    app_query: &str,
    isolate_agent_browser: bool,
    window_id_filter: Option<u32>,
    window_title_filter: Option<&str>,
) -> WindowDiscoveryResult {
    #[cfg(target_os = "macos")]
    {
        let Ok(c_query) = CString::new(app_query) else {
            return WindowDiscoveryResult::Unsupported("Invalid app name".into());
        };
        let Ok(c_title) = window_title_filter.map(CString::new).transpose() else {
            return WindowDiscoveryResult::Unsupported("Invalid window title filter".into());
        };
        let mut out = vec![0i8; 32_768];
        let rc = unsafe {
            soteria_macos_discover_windows(
                c_query.as_ptr(),
                i32::from(isolate_agent_browser),
                window_id_filter.unwrap_or(0),
                c_title.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
                out.as_mut_ptr(),
                out.len() as std::ffi::c_int,
            )
        };
        let raw = unsafe { CStr::from_ptr(out.as_ptr()) }.to_string_lossy();
        let Ok(parsed) = serde_json::from_str::<DiscoverWindowsJson>(&raw) else {
            return WindowDiscoveryResult::Unsupported(format!(
                "Window discovery bridge error (rc={rc})"
            ));
        };
        let app_label = if parsed.app.is_empty() {
            app_query.to_string()
        } else {
            parsed.app
        };
        match parsed.status.as_str() {
            "ok" => {
                if let Some(w) = parsed.windows.into_iter().next() {
                    WindowDiscoveryResult::Found(w)
                } else {
                    WindowDiscoveryResult::NoWindows {
                        app: app_label,
                        pids: parsed.pids,
                    }
                }
            }
            "app_not_running" => WindowDiscoveryResult::AppNotRunning {
                app: app_label,
                agent_browser: parsed.agent_browser,
                running_apps: parsed.running_apps,
            },
            "no_windows" => WindowDiscoveryResult::NoWindows {
                app: app_label,
                pids: parsed.pids,
            },
            "ambiguous" | "filter_no_match" => WindowDiscoveryResult::Ambiguous {
                app: app_label,
                windows: parsed.windows,
                filter_miss: parsed.status == "filter_no_match",
            },
            other => WindowDiscoveryResult::Unsupported(format!("Discovery status `{other}`")),
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (
            app_query,
            isolate_agent_browser,
            window_id_filter,
            window_title_filter,
        );
        WindowDiscoveryResult::Unsupported("Window discovery requires macOS".into())
    }
}

pub fn find_window(
    app_query: &str,
    isolate_agent_browser: bool,
    pinned: Option<&TargetWindowInfo>,
) -> Option<TargetWindowInfo> {
    match discover_windows(
        app_query,
        isolate_agent_browser,
        pinned.map(|w| w.window_id),
        None,
    ) {
        WindowDiscoveryResult::Found(w) => Some(w),
        _ => None,
    }
}

pub(crate) fn launch_target(
    app_query: &str,
    isolate_agent_browser: bool,
    url: Option<&str>,
) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let c_query = CString::new(app_query).map_err(|_| "Invalid app query".to_string())?;
        let c_url = url.and_then(|u| CString::new(u).ok());
        let mut err_buf = vec![0i8; 512];
        let rc = unsafe {
            soteria_macos_launch_target(
                c_query.as_ptr(),
                i32::from(isolate_agent_browser),
                c_url.as_ref().map_or(std::ptr::null(), |u| u.as_ptr()),
                err_buf.as_mut_ptr(),
                512,
            )
        };
        if rc != 0 {
            let msg = unsafe { CStr::from_ptr(err_buf.as_ptr()) }
                .to_string_lossy()
                .into_owned();
            return Err(if msg.is_empty() {
                format!("Failed to launch `{app_query}` non-activating.")
            } else {
                msg
            });
        }
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app_query, isolate_agent_browser, url);
        Err("macOS native launch unavailable".into())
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

#[allow(dead_code, clippy::too_many_arguments)]
pub(crate) fn click(
    pid: i32,
    wid: u32,
    x: f64,
    y: f64,
    num_clicks: i32,
    button_type: i32,
    hold_flags: u64,
    allow_pid_event: bool,
) -> Result<MacActionOutcome, String> {
    #[cfg(target_os = "macos")]
    {
        let mut chan = vec![0i8; 64];
        let mut restored = 0i32;
        let rc = unsafe {
            soteria_macos_click(
                pid,
                wid,
                x,
                y,
                num_clicks,
                button_type,
                hold_flags,
                i32::from(allow_pid_event),
                chan.as_mut_ptr(),
                64,
                &mut restored,
            )
        };
        let channel = unsafe { CStr::from_ptr(chan.as_ptr()) }
            .to_string_lossy()
            .into_owned();
        if rc != 0 {
            return Err(format!("Background click on wid={wid} failed ({channel})"));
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
            wid,
            x,
            y,
            num_clicks,
            button_type,
            hold_flags,
            allow_pid_event,
        );
        Err("macOS native bridge unavailable".into())
    }
}

#[allow(dead_code, clippy::too_many_arguments)]
pub(crate) fn type_text(
    pid: i32,
    wid: u32,
    xy: Option<(f64, f64)>,
    text: &str,
    overwrite: bool,
    enter: bool,
) -> Result<MacActionOutcome, String> {
    #[cfg(target_os = "macos")]
    {
        let c_text =
            CString::new(text).map_err(|_| "Text contains interior NUL byte".to_string())?;
        let mut chan = vec![0i8; 64];
        let mut restored = 0i32;
        let (has_xy, x, y) = match xy {
            Some((px, py)) => (1, px, py),
            None => (0, 0.0, 0.0),
        };
        let rc = unsafe {
            soteria_macos_type_text(
                pid,
                wid,
                has_xy,
                x,
                y,
                c_text.as_ptr(),
                i32::from(overwrite),
                i32::from(enter),
                chan.as_mut_ptr(),
                64,
                &mut restored,
            )
        };
        let channel = unsafe { CStr::from_ptr(chan.as_ptr()) }
            .to_string_lossy()
            .into_owned();
        if rc != 0 {
            return Err(format!(
                "Background text input on wid={wid} failed ({channel})"
            ));
        }
        Ok(MacActionOutcome {
            channel,
            focus_restored: restored != 0,
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (pid, wid, xy, text, overwrite, enter);
        Err("macOS native bridge unavailable".into())
    }
}

#[allow(clippy::too_many_arguments)]
pub fn hid_click(
    pid: i32,
    wid: u32,
    x: f64,
    y: f64,
    num_clicks: i32,
    button_type: i32,
    hold_flags: u64,
) -> Result<MacActionOutcome, String> {
    #[cfg(target_os = "macos")]
    {
        let mut chan = vec![0i8; 64];
        let rc = unsafe {
            soteria_macos_hid_click(
                pid,
                wid,
                x,
                y,
                num_clicks,
                button_type,
                hold_flags,
                chan.as_mut_ptr(),
                64,
            )
        };
        let channel = unsafe { CStr::from_ptr(chan.as_ptr()) }
            .to_string_lossy()
            .into_owned();
        if rc != 0 {
            return Err(format!("Cursor click on wid={wid} failed ({channel})"));
        }
        Ok(MacActionOutcome {
            channel,
            focus_restored: false,
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (pid, wid, x, y, num_clicks, button_type, hold_flags);
        Err("macOS native bridge unavailable".into())
    }
}

#[allow(clippy::too_many_arguments)]
pub fn hid_type_text(
    pid: i32,
    wid: u32,
    xy: Option<(f64, f64)>,
    text: &str,
    overwrite: bool,
    enter: bool,
) -> Result<MacActionOutcome, String> {
    #[cfg(target_os = "macos")]
    {
        let c_text =
            CString::new(text).map_err(|_| "Text contains interior NUL byte".to_string())?;
        let mut chan = vec![0i8; 64];
        let (has_xy, x, y) = match xy {
            Some((px, py)) => (1, px, py),
            None => (0, 0.0, 0.0),
        };
        let rc = unsafe {
            soteria_macos_hid_type_text(
                pid,
                wid,
                has_xy,
                x,
                y,
                c_text.as_ptr(),
                i32::from(overwrite),
                i32::from(enter),
                chan.as_mut_ptr(),
                64,
            )
        };
        let channel = unsafe { CStr::from_ptr(chan.as_ptr()) }
            .to_string_lossy()
            .into_owned();
        if rc != 0 {
            return Err(format!("Keyboard input on wid={wid} failed ({channel})"));
        }
        Ok(MacActionOutcome {
            channel,
            focus_restored: false,
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (pid, wid, xy, text, overwrite, enter);
        Err("macOS native bridge unavailable".into())
    }
}

#[allow(clippy::too_many_arguments)]
pub fn hid_key_or_scroll(
    pid: i32,
    wid: u32,
    is_scroll: bool,
    x: f64,
    y: f64,
    dx: i32,
    dy: i32,
    keycode: i32,
    cg_flags: u64,
) -> Result<MacActionOutcome, String> {
    #[cfg(target_os = "macos")]
    {
        let mut chan = vec![0i8; 64];
        let rc = unsafe {
            soteria_macos_hid_key_and_scroll(
                pid,
                wid,
                i32::from(is_scroll),
                x,
                y,
                dx,
                dy,
                keycode,
                cg_flags,
                chan.as_mut_ptr(),
                64,
            )
        };
        let channel = unsafe { CStr::from_ptr(chan.as_ptr()) }
            .to_string_lossy()
            .into_owned();
        if rc != 0 {
            return Err(format!("HID key/scroll on wid={wid} failed ({channel})"));
        }
        Ok(MacActionOutcome {
            channel,
            focus_restored: false,
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (pid, wid, is_scroll, x, y, dx, dy, keycode, cg_flags);
        Err("macOS native bridge unavailable".into())
    }
}

pub fn macos_keycode_and_flags(keys: &[String]) -> Option<(i32, u64)> {
    const CMD_MASK: u64 = 1 << 20;
    const SHIFT_MASK: u64 = 1 << 17;
    const CTRL_MASK: u64 = 1 << 18;
    const ALT_MASK: u64 = 1 << 19;

    let mut flags = 0u64;
    let mut main_code: Option<i32> = None;
    for k in keys {
        match k.trim().to_ascii_lowercase().as_str() {
            "cmd" | "command" | "meta" | "win" | "super" => flags |= CMD_MASK,
            "shift" => flags |= SHIFT_MASK,
            "alt" | "option" | "opt" => flags |= ALT_MASK,
            "ctrl" | "control" => flags |= CTRL_MASK,
            "enter" | "return" => main_code = Some(36),
            "tab" => main_code = Some(48),
            "space" => main_code = Some(49),
            "delete" | "backspace" => main_code = Some(51),
            "forwarddelete" => main_code = Some(117),
            "esc" | "escape" => main_code = Some(53),
            "home" => main_code = Some(115),
            "end" => main_code = Some(119),
            "pageup" | "page_up" => main_code = Some(116),
            "pagedown" | "page_down" => main_code = Some(121),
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
            "0" => main_code = Some(29),
            "1" => main_code = Some(18),
            "2" => main_code = Some(19),
            "3" => main_code = Some(20),
            "4" => main_code = Some(21),
            "5" => main_code = Some(23),
            "6" => main_code = Some(22),
            "7" => main_code = Some(26),
            "8" => main_code = Some(28),
            "9" => main_code = Some(25),
            "-" | "minus" => main_code = Some(27),
            "=" | "plus" => main_code = Some(24),
            "[" => main_code = Some(33),
            "]" => main_code = Some(30),
            ";" => main_code = Some(41),
            "'" => main_code = Some(39),
            "," => main_code = Some(43),
            "." => main_code = Some(47),
            "/" => main_code = Some(44),
            "\\" => main_code = Some(42),
            "`" => main_code = Some(50),
            "f1" => main_code = Some(122),
            "f2" => main_code = Some(120),
            "f3" => main_code = Some(99),
            "f4" => main_code = Some(118),
            "f5" => main_code = Some(96),
            "f6" => main_code = Some(97),
            "f7" => main_code = Some(98),
            "f8" => main_code = Some(100),
            "f9" => main_code = Some(101),
            "f10" => main_code = Some(109),
            "f11" => main_code = Some(103),
            "f12" => main_code = Some(111),
            _ => return None,
        }
    }
    main_code.map(|kc| (kc, flags))
}

#[allow(dead_code, clippy::too_many_arguments)]
pub(crate) fn key_or_scroll(
    pid: i32,
    wid: u32,
    is_scroll: bool,
    x: f64,
    y: f64,
    dx: i32,
    dy: i32,
    keycode: i32,
    cg_flags: u64,
) -> Result<MacActionOutcome, String> {
    #[cfg(target_os = "macos")]
    {
        let mut chan = vec![0i8; 64];
        let mut restored = 0i32;
        let rc = unsafe {
            soteria_macos_key_and_scroll(
                pid,
                wid,
                i32::from(is_scroll),
                x,
                y,
                dx,
                dy,
                keycode,
                cg_flags,
                chan.as_mut_ptr(),
                64,
                &mut restored,
            )
        };
        let channel = unsafe { CStr::from_ptr(chan.as_ptr()) }
            .to_string_lossy()
            .into_owned();
        if rc != 0 {
            return Err(format!(
                "Background key/scroll on wid={wid} failed ({channel})"
            ));
        }
        Ok(MacActionOutcome {
            channel,
            focus_restored: restored != 0,
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (pid, wid, is_scroll, x, y, dx, dy, keycode, cg_flags);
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

/// Subprocess handle driving `soteria --cu-hud` for floating preview + ghost cursor.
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
        norm_cursor: Option<(f64, f64, bool)>,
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
        if let Some((nx, ny, pulse)) = norm_cursor {
            obj["norm_x"] = serde_json::json!(nx);
            obj["norm_y"] = serde_json::json!(ny);
            obj["click_pulse"] = serde_json::json!(pulse);
        }
        if let Some(p) = image_path {
            obj["image_path"] = serde_json::json!(p.display().to_string());
        }
        let _ = writeln!(stdin, "{}", obj);
        let _ = stdin.flush();
    }

    pub fn refresh_frame(
        &self,
        window: &TargetWindowInfo,
        path: Option<&Path>,
        norm_cursor: Option<(f64, f64, bool)>,
    ) {
        let mut child = self.child.lock().expect("hud child");
        if let Some(stdin) = child.as_mut().and_then(|c| c.stdin.as_mut()) {
            let mut obj = serde_json::json!({"type": "frame", "image_path": path, "pid": window.pid, "wid": window.window_id, "window_title": window.title});
            if let Some((nx, ny, pulse)) = norm_cursor {
                obj["norm_x"] = serde_json::json!(nx);
                obj["norm_y"] = serde_json::json!(ny);
                obj["click_pulse"] = serde_json::json!(pulse);
            }
            let _ = writeln!(stdin, "{}", obj);
            let _ = stdin.flush();
        }
    }

    pub fn close(&self) {
        let mut guard = self.child.lock().expect("hud child mutex");
        if let Some(mut child) = guard.take() {
            if let Some(ref mut stdin) = child.stdin {
                let _ = writeln!(stdin, "{{\"type\":\"quit\"}}");
                let _ = stdin.flush();
            }
            // Keep the original shutdown grace period for a busy preview, but
            // return immediately once the process has exited.
            let deadline = std::time::Instant::now() + std::time::Duration::from_millis(40);
            while std::time::Instant::now() < deadline {
                match child.try_wait() {
                    Ok(Some(_)) => return,
                    Ok(None) => std::thread::sleep(std::time::Duration::from_millis(2)),
                    Err(_) => break,
                }
            }
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for LiveOverlayHud {
    fn drop(&mut self) {
        self.close();
    }
}

/// Private WebKit helper. Only the static isolated-world program is executable.
pub fn run_private_browser() -> i32 {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn soteria_web_window(js: *const std::ffi::c_char) -> i32;
        }
        let program = CString::new(include_str!("../native/dom.js")).expect("static DOM reader");
        // SAFETY: the NUL-terminated program lives until the AppKit loop exits.
        unsafe { soteria_web_window(program.as_ptr()) }
    }
    #[cfg(not(target_os = "macos"))]
    {
        1
    }
}
