//! Observation screenshots, pure-Rust PNG codec & visual marker canvas,
//! and ComputerEnvironment implementations (`MockComputerEnvironment`, `HostDesktopEnvironment`)
//! gated by Soteria TrustMode & structured user approval.

use crate::aci::GroundedCommand;
use async_trait::async_trait;
use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use serde::{Deserialize, Serialize};
use soteria_security::child_env::child_environment;
use soteria_security::trust::TrustMode;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tokio::process::Command;

#[derive(Debug, Clone)]
pub struct Observation {
    pub screenshot_png: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// Pure-Rust RGBA image buffer with PNG decode/encode, cropping, upscaling, and visual overlays
/// (`BehaviorNarrator` click/drag markers & zoomed crops without Python PIL/OpenCV dependencies).
#[derive(Debug, Clone)]
pub struct RgbaCanvas {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl RgbaCanvas {
    pub fn filled(width: u32, height: u32, rgba: [u8; 4]) -> Self {
        let mut data = vec![0u8; (width as usize) * (height as usize) * 4];
        for px in data.chunks_exact_mut(4) {
            px.copy_from_slice(&rgba);
        }
        Self {
            width,
            height,
            data,
        }
    }

    pub fn set_pixel(&mut self, x: i32, y: i32, rgba: [u8; 4]) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        self.data[idx..idx + 4].copy_from_slice(&rgba);
    }

    pub fn draw_circle(&mut self, cx: i32, cy: i32, radius: i32, rgba: [u8; 4]) {
        let r2 = radius * radius;
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                if dx * dx + dy * dy <= r2 {
                    self.set_pixel(cx + dx, cy + dy, rgba);
                }
            }
        }
    }

    pub fn draw_line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, rgba: [u8; 4], thickness: i32) {
        let steps = (x1 - x0).abs().max((y1 - y0).abs()).max(1);
        for s in 0..=steps {
            let t = s as f64 / steps as f64;
            let x = (x0 as f64 + (x1 - x0) as f64 * t).round() as i32;
            let y = (y0 as f64 + (y1 - y0) as f64 * t).round() as i32;
            self.draw_circle(x, y, (thickness / 2).max(1), rgba);
        }
    }

    pub fn draw_rect(
        &mut self,
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
        rgba: [u8; 4],
        w: i32,
    ) {
        self.draw_line(left, top, right, top, rgba, w);
        self.draw_line(right, top, right, bottom, rgba, w);
        self.draw_line(right, bottom, left, bottom, rgba, w);
        self.draw_line(left, bottom, left, top, rgba, w);
    }

    pub fn crop(&self, x: u32, y: u32, cw: u32, ch: u32) -> Self {
        let cw = cw.min(self.width.saturating_sub(x)).max(1);
        let ch = ch.min(self.height.saturating_sub(y)).max(1);
        let mut out = vec![0u8; (cw as usize) * (ch as usize) * 4];
        for row in 0..ch {
            let src_start = (((y + row) as usize) * (self.width as usize) + (x as usize)) * 4;
            let dst_start = (row as usize) * (cw as usize) * 4;
            let len = (cw as usize) * 4;
            out[dst_start..dst_start + len].copy_from_slice(&self.data[src_start..src_start + len]);
        }
        Self {
            width: cw,
            height: ch,
            data: out,
        }
    }

    pub fn upscale_bilinear(&self, scale: u32) -> Self {
        let scale = scale.max(1);
        let nw = self.width * scale;
        let nh = self.height * scale;
        let mut out = vec![0u8; (nw as usize) * (nh as usize) * 4];
        for ny in 0..nh {
            for nx in 0..nw {
                let sx = (nx as f64 / scale as f64).min((self.width.saturating_sub(1)) as f64);
                let sy = (ny as f64 / scale as f64).min((self.height.saturating_sub(1)) as f64);
                let x0 = sx.floor() as usize;
                let y0 = sy.floor() as usize;
                let idx = (y0 * (self.width as usize) + x0) * 4;
                let dst = ((ny as usize) * (nw as usize) + (nx as usize)) * 4;
                out[dst..dst + 4].copy_from_slice(&self.data[idx..idx + 4]);
            }
        }
        Self {
            width: nw,
            height: nh,
            data: out,
        }
    }

    pub fn downscale_max_dim(&self, max_dim: u32) -> Self {
        let max_side = self.width.max(self.height);
        if max_dim == 0 || max_side <= max_dim {
            return self.clone();
        }
        let scale = max_dim as f64 / max_side as f64;
        let nw = ((self.width as f64) * scale).round().max(1.0) as u32;
        let nh = ((self.height as f64) * scale).round().max(1.0) as u32;
        let mut out = vec![0u8; (nw as usize) * (nh as usize) * 4];
        let x_ratio = self.width as f64 / nw as f64;
        let y_ratio = self.height as f64 / nh as f64;
        for ny in 0..nh {
            let sy = ((ny as f64 + 0.5) * y_ratio - 0.5).clamp(0.0, (self.height - 1) as f64);
            let y0 = sy.floor() as usize;
            let y1 = (y0 + 1).min((self.height - 1) as usize);
            let fy = sy - y0 as f64;
            for nx in 0..nw {
                let sx = ((nx as f64 + 0.5) * x_ratio - 0.5).clamp(0.0, (self.width - 1) as f64);
                let x0 = sx.floor() as usize;
                let x1 = (x0 + 1).min((self.width - 1) as usize);
                let fx = sx - x0 as f64;
                let w = self.width as usize;
                let i00 = (y0 * w + x0) * 4;
                let i10 = (y0 * w + x1) * 4;
                let i01 = (y1 * w + x0) * 4;
                let i11 = (y1 * w + x1) * 4;
                let dst = ((ny as usize) * (nw as usize) + (nx as usize)) * 4;
                for c in 0..4 {
                    let top =
                        self.data[i00 + c] as f64 * (1.0 - fx) + self.data[i10 + c] as f64 * fx;
                    let bot =
                        self.data[i01 + c] as f64 * (1.0 - fx) + self.data[i11 + c] as f64 * fx;
                    out[dst + c] = (top * (1.0 - fy) + bot * fy).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
        Self {
            width: nw,
            height: nh,
            data: out,
        }
    }

    pub fn encode_png(&self) -> Vec<u8> {
        let row_bytes = (self.width as usize) * 4;
        let mut raw = Vec::with_capacity((row_bytes + 1) * (self.height as usize));
        for y in 0..self.height as usize {
            raw.push(1); // PNG Sub filter drastically reduces UI screenshot payload sizes
            let row = &self.data[y * row_bytes..(y + 1) * row_bytes];
            for x in 0..row_bytes {
                let left = if x >= 4 { row[x - 4] } else { 0 };
                raw.push(row[x].wrapping_sub(left));
            }
        }
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
        enc.write_all(&raw).expect("zlib write");
        let compressed = enc.finish().expect("zlib finish");

        let mut png = Vec::with_capacity(64 + compressed.len());
        png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
        let mut ihdr = Vec::with_capacity(13);
        ihdr.extend_from_slice(&self.width.to_be_bytes());
        ihdr.extend_from_slice(&self.height.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit RGBA
        push_png_chunk(&mut png, b"IHDR", &ihdr);
        push_png_chunk(&mut png, b"IDAT", &compressed);
        push_png_chunk(&mut png, b"IEND", &[]);
        png
    }

    pub fn decode_png(bytes: &[u8]) -> Result<Self, String> {
        if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err("Invalid PNG signature".into());
        }
        let mut pos = 8usize;
        let mut width = 0u32;
        let mut height = 0u32;
        let mut color_type = 6u8;
        let mut idat = Vec::new();
        while pos + 12 <= bytes.len() {
            let len = u32::from_be_bytes(bytes[pos..pos + 4].try_into().unwrap()) as usize;
            let ty = &bytes[pos + 4..pos + 8];
            let data_end = pos + 8 + len;
            if data_end + 4 > bytes.len() {
                break;
            }
            let payload = &bytes[pos + 8..data_end];
            if ty == b"IHDR" && payload.len() >= 13 {
                width = u32::from_be_bytes(payload[0..4].try_into().unwrap());
                height = u32::from_be_bytes(payload[4..8].try_into().unwrap());
                color_type = payload[9];
            } else if ty == b"IDAT" {
                idat.extend_from_slice(payload);
            } else if ty == b"IEND" {
                break;
            }
            pos = data_end + 4;
        }
        if width == 0 || height == 0 || idat.is_empty() {
            return Err("Missing IHDR or IDAT chunk in PNG".into());
        }
        let bpp: usize = match color_type {
            6 => 4, // RGBA
            2 => 3, // RGB
            _ => return Err(format!("Unsupported PNG color type {color_type}")),
        };
        let mut dec = ZlibDecoder::new(&idat[..]);
        let mut inflated = Vec::new();
        dec.read_to_end(&mut inflated)
            .map_err(|e| format!("PNG zlib decode failed: {e}"))?;
        let stride = (width as usize) * bpp;
        let mut data = vec![255u8; (width as usize) * (height as usize) * 4];
        let mut prev_row = vec![0u8; stride];
        for y in 0..height as usize {
            let row_start = y * (stride + 1);
            if row_start + 1 + stride > inflated.len() {
                return Err("Truncated PNG scanline".into());
            }
            let filter = inflated[row_start];
            let mut cur = inflated[row_start + 1..row_start + 1 + stride].to_vec();
            for i in 0..stride {
                let left = if i >= bpp { cur[i - bpp] } else { 0 };
                let up = prev_row[i];
                let up_left = if i >= bpp { prev_row[i - bpp] } else { 0 };
                cur[i] = match filter {
                    0 => cur[i],
                    1 => cur[i].wrapping_add(left),
                    2 => cur[i].wrapping_add(up),
                    3 => cur[i].wrapping_add(((left as u16 + up as u16) / 2) as u8),
                    4 => cur[i].wrapping_add(paeth(left, up, up_left)),
                    other => return Err(format!("Unsupported PNG filter {other}")),
                };
            }
            for x in 0..width as usize {
                let dst = (y * (width as usize) + x) * 4;
                if bpp == 4 {
                    data[dst..dst + 4].copy_from_slice(&cur[x * 4..x * 4 + 4]);
                } else {
                    data[dst] = cur[x * 3];
                    data[dst + 1] = cur[x * 3 + 1];
                    data[dst + 2] = cur[x * 3 + 2];
                    data[dst + 3] = 255;
                }
            }
            prev_row = cur;
        }
        Ok(Self {
            width,
            height,
            data,
        })
    }
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let a = a as i32;
    let b = b as i32;
    let c = c as i32;
    let p = a + b - c;
    let pa = (p - a).abs();
    let pb = (p - b).abs();
    let pc = (p - c).abs();
    if pa <= pb && pa <= pc {
        a as u8
    } else if pb <= pc {
        b as u8
    } else {
        c as u8
    }
}

fn push_png_chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(tag);
    out.extend_from_slice(data);
    let mut hasher = crc32fast::Hasher::new();
    hasher.update(tag);
    hasher.update(data);
    out.extend_from_slice(&hasher.finalize().to_be_bytes());
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScriptExecResult {
    pub status: String,
    pub return_code: i32,
    pub output: String,
    pub error: String,
}

#[async_trait]
pub trait ActionApprover: Send + Sync {
    async fn authorize_action(&self, description: &str, read_only: bool) -> Result<(), String>;
}

pub struct TrustOnlyApprover {
    pub trust_mode: TrustMode,
}

#[async_trait]
impl ActionApprover for TrustOnlyApprover {
    async fn authorize_action(&self, description: &str, read_only: bool) -> Result<(), String> {
        if read_only || self.trust_mode == TrustMode::Trusted {
            Ok(())
        } else {
            Err(format!(
                "Computer-use action `{description}` blocked: requires Trusted workspace permission."
            ))
        }
    }
}

#[async_trait]
pub trait ComputerEnvironment: Send + Sync {
    fn platform_name(&self) -> &str;
    fn screen_dimensions(&self) -> (u32, u32);
    fn code_controller_enabled(&self) -> bool;
    async fn frontmost_app(&self) -> Option<String> {
        None
    }
    async fn ax_read_page(&self, _max_chars: usize) -> Option<String> {
        None
    }
    fn mode_summary(&self) -> String {
        "foreground".into()
    }
    fn notify_hud(
        &self,
        _step: usize,
        _max_steps: usize,
        _detail: &str,
        _cursor: Option<(f64, f64, bool)>,
    ) {
    }
    fn close_hud(&self) {}
    async fn capture_observation(&self) -> Result<Observation, String>;
    async fn execute_grounded(&self, cmd: &GroundedCommand) -> Result<String, String>;
    async fn run_python(&self, code: &str) -> ScriptExecResult;
    async fn run_bash(&self, code: &str, timeout_secs: u64) -> ScriptExecResult;
}

/// Deterministic headless desktop simulator for behavioral verification & CI tests.
pub struct MockComputerEnvironment {
    platform: String,
    width: u32,
    height: u32,
    code_enabled: bool,
    executed: Mutex<Vec<GroundedCommand>>,
    notes: Mutex<Vec<String>>,
    canvas: Mutex<RgbaCanvas>,
}

impl MockComputerEnvironment {
    pub fn new(platform: &str, width: u32, height: u32, code_enabled: bool) -> Self {
        let mut canvas = RgbaCanvas::filled(width, height, [28, 30, 38, 255]);
        // Draw a distinct UI button region so screenshots have concrete features.
        for y in 40..90 {
            for x in 40..180 {
                canvas.set_pixel(x, y, [72, 130, 220, 255]);
            }
        }
        Self {
            platform: platform.to_string(),
            width,
            height,
            code_enabled,
            executed: Mutex::new(Vec::new()),
            notes: Mutex::new(Vec::new()),
            canvas: Mutex::new(canvas),
        }
    }

    pub fn recorded_commands(&self) -> Vec<GroundedCommand> {
        self.executed.lock().expect("mock executed").clone()
    }
}

#[async_trait]
impl ComputerEnvironment for MockComputerEnvironment {
    fn platform_name(&self) -> &str {
        &self.platform
    }
    fn screen_dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }
    fn code_controller_enabled(&self) -> bool {
        self.code_enabled
    }
    async fn capture_observation(&self) -> Result<Observation, String> {
        let png = self.canvas.lock().expect("canvas").encode_png();
        Ok(Observation {
            screenshot_png: png,
            width: self.width,
            height: self.height,
        })
    }
    async fn execute_grounded(&self, cmd: &GroundedCommand) -> Result<String, String> {
        self.executed
            .lock()
            .expect("mock executed")
            .push(cmd.clone());
        match cmd {
            GroundedCommand::Click { x, y, .. } => {
                self.canvas
                    .lock()
                    .expect("canvas")
                    .draw_circle(*x, *y, 6, [255, 80, 80, 255]);
            }
            GroundedCommand::SaveNote { notes } => {
                self.notes.lock().expect("notes").extend(notes.clone());
            }
            GroundedCommand::Wait { seconds } => {
                tokio::time::sleep(std::time::Duration::from_secs_f64((*seconds).min(0.05))).await;
            }
            _ => {}
        }
        Ok(cmd.summary())
    }
    async fn run_python(&self, code: &str) -> ScriptExecResult {
        ScriptExecResult {
            status: "ok".into(),
            return_code: 0,
            output: format!("[mock python executed {} bytes]", code.len()),
            error: String::new(),
        }
    }
    async fn run_bash(&self, code: &str, _timeout_secs: u64) -> ScriptExecResult {
        ScriptExecResult {
            status: "ok".into(),
            return_code: 0,
            output: format!("[mock bash executed {} bytes]", code.len()),
            error: String::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ComputerUseHostProbe {
    pub os: &'static str,
    pub capture_binary: &'static str,
    pub capture_available: bool,
    pub tesseract_available: bool,
    pub python3_available: bool,
    pub native_quartz_hid_available: bool,
    pub pyautogui_available: bool,
    pub screen_recording_granted: Option<bool>,
    pub accessibility_granted: Option<bool>,
    pub logical_screen_size: Option<(u32, u32)>,
    pub chrome_installed: bool,
}

impl ComputerUseHostProbe {
    pub fn operational_hid_backend(&self) -> Option<&'static str> {
        if self.native_quartz_hid_available {
            Some("macOS CoreGraphics + System Events (native)")
        } else if self.pyautogui_available {
            Some("python3 + pyautogui")
        } else {
            None
        }
    }
}

fn which_on_path(bin: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|paths| std::env::split_paths(&paths).any(|d| d.join(bin).is_file()))
}

/// Probes real host binaries, macOS TCC permissions (Screen Recording + Accessibility),
/// logical screen dimensions, and HID backends without simulating readiness.
pub fn probe_host_computer_use() -> ComputerUseHostProbe {
    let capture_binary = if cfg!(target_os = "macos") {
        "screencapture"
    } else {
        "scrot"
    };
    let capture_available = which_on_path(capture_binary);
    let tesseract_available = which_on_path("tesseract");
    let python3_available = which_on_path("python3");
    let chrome_installed = if cfg!(target_os = "macos") {
        Path::new("/Applications/Google Chrome.app").exists()
    } else {
        which_on_path("google-chrome") || which_on_path("chromium")
    };

    let mut native_quartz_hid_available = false;
    let mut pyautogui_available = false;
    let mut screen_recording_granted = None;
    let mut accessibility_granted = None;
    let mut logical_screen_size = None;

    if cfg!(target_os = "macos") && python3_available {
        let probe_script = r#"
import ctypes, json, os
out = {"quartz": False, "screen": None, "ax": None, "w": None, "h": None, "pyautogui": False}
try:
    cg = ctypes.CDLL("/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics")
    app = ctypes.CDLL("/System/Library/Frameworks/ApplicationServices.framework/ApplicationServices")
    if hasattr(cg, "CGPreflightScreenCaptureAccess"):
        out["screen"] = bool(cg.CGPreflightScreenCaptureAccess())
    if hasattr(app, "AXIsProcessTrusted"):
        out["ax"] = bool(app.AXIsProcessTrusted())
    if hasattr(cg, "CGMainDisplayID") and hasattr(cg, "CGEventCreateMouseEvent"):
        mid = cg.CGMainDisplayID()
        cg.CGDisplayPixelsWide.argtypes = [ctypes.c_uint32]
        cg.CGDisplayPixelsWide.restype = ctypes.c_size_t
        cg.CGDisplayPixelsHigh.argtypes = [ctypes.c_uint32]
        cg.CGDisplayPixelsHigh.restype = ctypes.c_size_t
        out["w"] = int(cg.CGDisplayPixelsWide(mid))
        out["h"] = int(cg.CGDisplayPixelsHigh(mid))
        out["quartz"] = os.path.exists("/usr/bin/osascript")
except Exception:
    pass
try:
    import pyautogui  # noqa: F401
    out["pyautogui"] = True
except Exception:
    pass
print(json.dumps(out))
"#;
        if let Ok(out) = std::process::Command::new("python3")
            .env_clear()
            .envs(child_environment())
            .args(["-c", probe_script])
            .output()
            && out.status.success()
            && let Ok(v) = serde_json::from_slice::<serde_json::Value>(&out.stdout)
        {
            native_quartz_hid_available = v["quartz"].as_bool().unwrap_or(false);
            pyautogui_available = v["pyautogui"].as_bool().unwrap_or(false);
            screen_recording_granted = v["screen"].as_bool();
            accessibility_granted = v["ax"].as_bool();
            if let (Some(w), Some(h)) = (v["w"].as_u64(), v["h"].as_u64())
                && w > 0
                && h > 0
            {
                logical_screen_size = Some((w as u32, h as u32));
            }
        }
    } else if python3_available {
        pyautogui_available = std::process::Command::new("python3")
            .env_clear()
            .envs(child_environment())
            .args(["-c", "import pyautogui"])
            .output()
            .is_ok_and(|o| o.status.success());
    }

    ComputerUseHostProbe {
        os: std::env::consts::OS,
        capture_binary,
        capture_available,
        tesseract_available,
        python3_available,
        native_quartz_hid_available,
        pyautogui_available,
        screen_recording_granted,
        accessibility_granted,
        logical_screen_size,
        chrome_installed,
    }
}

/// Real host OS environment (macOS `screencapture` + CoreGraphics Quartz / `osascript` or Linux `scrot`/`pyautogui`)
/// strictly bounded to `workspace_root` for CodeAgent scripts and guarded by `TrustMode::Trusted`.
pub struct HostDesktopEnvironment {
    pub workspace_root: PathBuf,
    pub platform: String,
    pub screen_width: u32,
    pub screen_height: u32,
    pub enable_code_agent: bool,
    pub prefer_background: bool,
    target_app: Mutex<Option<String>>,
    target_window: Mutex<Option<crate::macos_native::TargetWindowInfo>>,
    last_capture_dims: Mutex<Option<(u32, u32)>>,
    last_capture_bounds: Mutex<Option<(f64, f64, f64, f64)>>,
    preview_path: Mutex<Option<PathBuf>>,
    hud: crate::macos_native::LiveOverlayHud,
}

impl HostDesktopEnvironment {
    pub fn probe(workspace_root: &Path, enable_code_agent: bool) -> Self {
        Self::with_options(workspace_root, enable_code_agent, None, false)
    }

    pub fn with_options(
        workspace_root: &Path,
        enable_code_agent: bool,
        target_app: Option<String>,
        prefer_background: bool,
    ) -> Self {
        let platform = match std::env::consts::OS {
            "macos" => "darwin",
            other => other,
        }
        .to_string();
        let host = probe_host_computer_use();
        let (screen_width, screen_height) = host.logical_screen_size.unwrap_or((1920, 1080));
        Self {
            workspace_root: workspace_root.to_path_buf(),
            platform,
            screen_width,
            screen_height,
            enable_code_agent,
            prefer_background,
            target_app: Mutex::new(target_app),
            target_window: Mutex::new(None),
            last_capture_dims: Mutex::new(None),
            last_capture_bounds: Mutex::new(None),
            preview_path: Mutex::new(None),
            hud: crate::macos_native::LiveOverlayHud::new(),
        }
    }

    fn current_target_window(&self) -> Option<crate::macos_native::TargetWindowInfo> {
        let app_q = self.target_app.lock().expect("target_app").clone();
        if let Some(ref q) = app_q {
            let iso = q.eq_ignore_ascii_case("agent-browser")
                || (self.prefer_background && q.to_ascii_lowercase().contains("chrome"));
            if let Some(win) = crate::macos_native::find_window(q, iso) {
                *self.target_window.lock().expect("target_window") = Some(win.clone());
                return Some(win);
            }
        }
        self.target_window.lock().expect("target_window").clone()
    }

    pub fn to_logical_point(&self, px: i32, py: i32) -> (i32, i32) {
        let cap = *self.last_capture_dims.lock().expect("capture dims");
        let win_bounds = *self.last_capture_bounds.lock().expect("capture bounds");
        if let Some((cw, ch)) = cap
            && cw > 0
            && ch > 0
        {
            if let Some((wx, wy, ww, wh)) = win_bounds
                && ww > 0.0
                && wh > 0.0
            {
                let lx = (wx + (px as f64) * ww / (cw as f64)).round() as i32;
                let ly = (wy + (py as f64) * wh / (ch as f64)).round() as i32;
                return (lx.max(0), ly.max(0));
            }
            if cw != self.screen_width || ch != self.screen_height {
                let lx = ((px as f64) * (self.screen_width as f64) / (cw as f64)).round() as i32;
                let ly = ((py as f64) * (self.screen_height as f64) / (ch as f64)).round() as i32;
                return (lx.max(0), ly.max(0));
            }
        }
        (px.max(0), py.max(0))
    }
}

fn agent_browser_profile_dir() -> PathBuf {
    if let Ok(custom) = std::env::var("SOTERIA_AGENT_BROWSER_PROFILE")
        && !custom.trim().is_empty()
    {
        return PathBuf::from(custom);
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    PathBuf::from(home).join("Library/Application Support/Soteria/AgentBrowser")
}

fn normalize_macos_app_name(target: &str) -> &str {
    let t = target.trim();
    match t.to_ascii_lowercase().as_str() {
        "chrome" | "google-chrome" | "google chrome" | "agent-browser" => "Google Chrome",
        "safari" => "Safari",
        "terminal" => "Terminal",
        "finder" => "Finder",
        _ => t,
    }
}

#[async_trait]
impl ComputerEnvironment for HostDesktopEnvironment {
    fn platform_name(&self) -> &str {
        &self.platform
    }
    fn screen_dimensions(&self) -> (u32, u32) {
        (self.screen_width, self.screen_height)
    }
    fn code_controller_enabled(&self) -> bool {
        self.enable_code_agent
    }
    async fn frontmost_app(&self) -> Option<String> {
        if !cfg!(target_os = "macos") {
            return None;
        }
        crate::macos_native::frontmost_app().map(|f| f.name)
    }
    async fn ax_read_page(&self, max_chars: usize) -> Option<String> {
        if !cfg!(target_os = "macos") {
            return None;
        }
        if let Some(win) = self.current_target_window()
            && let Some(txt) = crate::macos_native::read_ax_text(win.pid, win.window_id, max_chars)
        {
            return Some(txt);
        }
        let front = crate::macos_native::frontmost_app()?;
        crate::macos_native::read_ax_text(front.pid, 0, max_chars)
    }
    fn mode_summary(&self) -> String {
        let tgt = self.target_app.lock().expect("target_app").clone();
        match (self.prefer_background, tgt) {
            (true, Some(a)) => format!("background-isolated ({a})"),
            (true, None) => "background-guarded".into(),
            (false, Some(a)) => format!("window-scoped ({a})"),
            (false, None) => "foreground".into(),
        }
    }
    fn notify_hud(
        &self,
        step: usize,
        max_steps: usize,
        detail: &str,
        cursor: Option<(f64, f64, bool)>,
    ) {
        if !cfg!(target_os = "macos") {
            return;
        }
        let mode = self.mode_summary();
        let title = format!("Soteria Agent-S · {step}/{max_steps} ({mode})");
        let p = self.preview_path.lock().expect("preview").clone();
        self.hud.update(&title, detail, cursor, p.as_deref());
    }
    fn close_hud(&self) {
        self.hud.close();
        if let Some(p) = self.preview_path.lock().expect("preview").take() {
            let _ = std::fs::remove_file(p);
        }
    }
    async fn capture_observation(&self) -> Result<Observation, String> {
        let preview_file =
            std::env::temp_dir().join(format!("soteria-hud-{}.png", std::process::id()));
        let tmp = std::env::temp_dir().join(format!("soteria-screen-{}.png", uuid::Uuid::new_v4()));
        let win_opt = if cfg!(target_os = "macos") {
            self.current_target_window()
        } else {
            None
        };

        let mut captured_window_bounds: Option<(f64, f64, f64, f64)> = None;
        let status = if cfg!(target_os = "macos") {
            let mut used_win = false;
            let mut st = None;
            if let Some(ref win) = win_opt {
                let wid_arg = win.window_id.to_string();
                let res = Command::new("screencapture")
                    .env_clear()
                    .envs(child_environment())
                    .args(["-l", &wid_arg, "-x", "-o", "-t", "png"])
                    .arg(&tmp)
                    .status()
                    .await;
                if let Ok(s) = res
                    && s.success()
                    && tmp.exists()
                {
                    captured_window_bounds = Some((win.x, win.y, win.width, win.height));
                    used_win = true;
                    st = Some(s);
                }
            }
            if !used_win {
                captured_window_bounds = None;
                Command::new("screencapture")
                    .env_clear()
                    .envs(child_environment())
                    .args(["-x", "-t", "png"])
                    .arg(&tmp)
                    .status()
                    .await
                    .map_err(|e| format!("screencapture failed: {e}"))?
            } else {
                st.expect("checked above")
            }
        } else {
            Command::new("scrot")
                .env_clear()
                .envs(child_environment())
                .arg(&tmp)
                .status()
                .await
                .map_err(|e| format!("scrot failed: {e}"))?
        };
        if !status.success() {
            let _ = std::fs::remove_file(&tmp);
            return Err(
                "Screen capture command exited non-zero (check OS Screen Recording permissions)."
                    .into(),
            );
        }
        let bytes = std::fs::read(&tmp).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_file(&tmp);
        let decoded = RgbaCanvas::decode_png(&bytes)?;
        let (orig_w, orig_h) = (decoded.width, decoded.height);
        let scaled = if orig_w.max(orig_h) > 1280 {
            decoded.downscale_max_dim(1280)
        } else {
            decoded
        };
        let encoded = scaled.encode_png();
        let final_bytes =
            if scaled.width != orig_w || scaled.height != orig_h || encoded.len() < bytes.len() {
                encoded
            } else {
                bytes
            };
        if cfg!(target_os = "macos") && std::fs::write(&preview_file, &final_bytes).is_ok() {
            *self.preview_path.lock().expect("preview") = Some(preview_file);
        }
        *self.last_capture_dims.lock().expect("capture dims") = Some((scaled.width, scaled.height));
        *self.last_capture_bounds.lock().expect("capture bounds") = captured_window_bounds;
        Ok(Observation {
            screenshot_png: final_bytes,
            width: scaled.width,
            height: scaled.height,
        })
    }

    async fn execute_grounded(&self, cmd: &GroundedCommand) -> Result<String, String> {
        match cmd {
            GroundedCommand::Wait { seconds } => {
                tokio::time::sleep(std::time::Duration::from_secs_f64(*seconds)).await;
                Ok(cmd.summary())
            }
            GroundedCommand::Done | GroundedCommand::Fail | GroundedCommand::SaveNote { .. } => {
                Ok(cmd.summary())
            }
            GroundedCommand::ReadPage { max_chars } => {
                if let Some(ax_text) = self.ax_read_page(*max_chars).await {
                    return Ok(ax_text);
                }
                let obs = self.capture_observation().await?;
                if let Ok((_, els)) =
                    crate::aci::extract_ocr_elements_with_tesseract(&obs.screenshot_png)
                {
                    let preview: String = els
                        .into_iter()
                        .map(|e| e.text.trim().to_string())
                        .filter(|t| !t.is_empty())
                        .collect::<Vec<_>>()
                        .join(" ");
                    let clipped: String = preview.chars().take(*max_chars).collect();
                    if !clipped.trim().is_empty() {
                        return Ok(format!("[OCR fallback] {clipped}"));
                    }
                }
                Ok("No readable AX or OCR page content available.".into())
            }
            GroundedCommand::Open { target } | GroundedCommand::SwitchApp { app_code: target } => {
                if cfg!(target_os = "macos") {
                    let normalized = normalize_macos_app_name(target);
                    let is_chrome = normalized == "Google Chrome";
                    if is_chrome && self.prefer_background {
                        let profile = agent_browser_profile_dir();
                        let pid = crate::macos_native::launch_agent_browser(&profile, None)?;
                        let win = crate::macos_native::find_window("agent-browser", true);
                        *self.target_app.lock().expect("target_app") = Some("agent-browser".into());
                        *self.target_window.lock().expect("target_window") = win.clone();
                        return Ok(format!(
                            "Opened isolated AgentBrowser Chrome window in background (pid={pid}, wid={}) without disturbing personal Chrome or stealing focus",
                            win.as_ref().map(|w| w.window_id).unwrap_or(0)
                        ));
                    }

                    let mut args = vec!["-a", normalized];
                    if self.prefer_background {
                        args = vec!["-g", "-a", normalized];
                    }
                    let st = Command::new("open")
                        .env_clear()
                        .envs(child_environment())
                        .args(&args)
                        .status()
                        .await
                        .map_err(|e| e.to_string())?;
                    if st.success() {
                        if !self.prefer_background {
                            let esc = normalized.replace('\\', "\\\\").replace('"', "\\\"");
                            let _ = Command::new("osascript")
                                .env_clear()
                                .envs(child_environment())
                                .args(["-e", &format!(r#"tell application "{esc}" to activate"#)])
                                .status()
                                .await;
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(350)).await;
                        *self.target_app.lock().expect("target_app") = Some(normalized.to_string());
                        let win = crate::macos_native::find_window(normalized, false);
                        *self.target_window.lock().expect("target_window") = win.clone();
                        let active = self
                            .frontmost_app()
                            .await
                            .unwrap_or_else(|| normalized.to_string());
                        return Ok(format!(
                            "Attached `{normalized}` (wid={}, frontmost=`{active}`, background={})",
                            win.as_ref().map(|w| w.window_id).unwrap_or(0),
                            self.prefer_background
                        ));
                    }
                }
                Err(format!(
                    "Host GUI launcher failed or unsupported on {} for `{target}`",
                    self.platform
                ))
            }
            other => {
                // Normalize screenshot coordinates (window-relative or full-display) to global logical coordinates.
                let adjusted = match other {
                    GroundedCommand::Click {
                        x,
                        y,
                        num_clicks,
                        button,
                        hold_keys,
                    } => {
                        let (lx, ly) = self.to_logical_point(*x, *y);
                        GroundedCommand::Click {
                            x: lx,
                            y: ly,
                            num_clicks: *num_clicks,
                            button: button.clone(),
                            hold_keys: hold_keys.clone(),
                        }
                    }
                    GroundedCommand::Type {
                        click_xy,
                        text,
                        overwrite,
                        enter,
                    } => GroundedCommand::Type {
                        click_xy: click_xy.map(|(x, y)| self.to_logical_point(x, y)),
                        text: text.clone(),
                        overwrite: *overwrite,
                        enter: *enter,
                    },
                    GroundedCommand::DragAndDrop {
                        x1,
                        y1,
                        x2,
                        y2,
                        hold_keys,
                    } => {
                        let (lx1, ly1) = self.to_logical_point(*x1, *y1);
                        let (lx2, ly2) = self.to_logical_point(*x2, *y2);
                        GroundedCommand::DragAndDrop {
                            x1: lx1,
                            y1: ly1,
                            x2: lx2,
                            y2: ly2,
                            hold_keys: hold_keys.clone(),
                        }
                    }
                    GroundedCommand::Scroll {
                        x,
                        y,
                        clicks,
                        horizontal,
                    } => {
                        let (lx, ly) = self.to_logical_point(*x, *y);
                        GroundedCommand::Scroll {
                            x: lx,
                            y: ly,
                            clicks: *clicks,
                            horizontal: *horizontal,
                        }
                    }
                    passthrough => passthrough.clone(),
                };
                if cfg!(target_os = "macos") {
                    let target_pid = self.current_target_window().map(|w| w.pid).unwrap_or(0);
                    let allow_global = !self.prefer_background || target_pid <= 0;
                    match &adjusted {
                        GroundedCommand::Click {
                            x,
                            y,
                            num_clicks,
                            button,
                            ..
                        } => {
                            let btn_id = match button {
                                crate::aci::MouseButton::Left => 0,
                                crate::aci::MouseButton::Right => 1,
                                crate::aci::MouseButton::Middle => 2,
                            };
                            self.notify_hud(
                                0,
                                0,
                                &format!("Click ({x}, {y})"),
                                Some((*x as f64, *y as f64, true)),
                            );
                            let out = crate::macos_native::click(
                                target_pid,
                                *x as f64,
                                *y as f64,
                                *num_clicks as i32,
                                btn_id,
                                allow_global,
                            )?;
                            return Ok(format!(
                                "{} [via {}, focus_restored={}]",
                                adjusted.summary(),
                                out.channel,
                                out.focus_restored
                            ));
                        }
                        GroundedCommand::Type {
                            click_xy,
                            text,
                            overwrite,
                            enter,
                        } => {
                            let xy_f = click_xy.map(|(x, y)| (x as f64, y as f64));
                            if let Some((cx, cy)) = xy_f {
                                self.notify_hud(0, 0, &adjusted.summary(), Some((cx, cy, true)));
                            }
                            let out = crate::macos_native::type_text(
                                target_pid,
                                xy_f,
                                text,
                                *overwrite,
                                *enter,
                                allow_global,
                            )?;
                            return Ok(format!(
                                "{} [via {}, focus_restored={}]",
                                adjusted.summary(),
                                out.channel,
                                out.focus_restored
                            ));
                        }
                        GroundedCommand::Scroll {
                            x,
                            y,
                            clicks,
                            horizontal,
                        } => {
                            let (dx, dy) = if *horizontal {
                                (*clicks, 0)
                            } else {
                                (0, *clicks)
                            };
                            let out = crate::macos_native::key_or_scroll(
                                target_pid,
                                true,
                                *x as f64,
                                *y as f64,
                                dx,
                                dy,
                                0,
                                0,
                                allow_global,
                            )?;
                            return Ok(format!(
                                "{} [via {}, focus_restored={}]",
                                adjusted.summary(),
                                out.channel,
                                out.focus_restored
                            ));
                        }
                        GroundedCommand::Hotkey { keys } => {
                            if let Some((kc, flags)) = crate::macos_native::map_macos_hotkey(keys) {
                                let out = crate::macos_native::key_or_scroll(
                                    target_pid,
                                    false,
                                    0.0,
                                    0.0,
                                    0,
                                    0,
                                    kc,
                                    flags,
                                    allow_global,
                                )?;
                                return Ok(format!(
                                    "{} [via {}, focus_restored={}]",
                                    adjusted.summary(),
                                    out.channel,
                                    out.focus_restored
                                ));
                            }
                        }
                        _ => {}
                    }
                }
                let payload = serde_json::to_string(&adjusted).map_err(|e| e.to_string())?;
                if cfg!(target_os = "macos") {
                    let helper = r#"
import ctypes, json, subprocess, sys, time

class CGPoint(ctypes.Structure):
    _fields_ = [("x", ctypes.c_double), ("y", ctypes.c_double)]

cg = ctypes.CDLL("/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics")
cf = ctypes.CDLL("/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation")
cg.CGEventCreateMouseEvent.argtypes = [ctypes.c_void_p, ctypes.c_uint32, CGPoint, ctypes.c_uint32]
cg.CGEventCreateMouseEvent.restype = ctypes.c_void_p
cg.CGEventPost.argtypes = [ctypes.c_uint32, ctypes.c_void_p]
cg.CGEventSetIntegerValueField.argtypes = [ctypes.c_void_p, ctypes.c_uint32, ctypes.c_int64]
cg.CGEventCreateScrollWheelEvent.argtypes = [ctypes.c_void_p, ctypes.c_uint32, ctypes.c_uint32, ctypes.c_int32, ctypes.c_int32]
cg.CGEventCreateScrollWheelEvent.restype = ctypes.c_void_p
cg.CGWarpMouseCursorPosition.argtypes = [CGPoint]
cf.CFRelease.argtypes = [ctypes.c_void_p]

def post_mouse(ev_type, x, y, btn=0, click_state=1):
    pt = CGPoint(float(x), float(y))
    ev = cg.CGEventCreateMouseEvent(None, ev_type, pt, btn)
    cg.CGEventSetIntegerValueField(ev, 1, int(click_state))
    cg.CGEventPost(0, ev)
    cf.CFRelease(ev)

def do_click(x, y, clicks=1, button="left"):
    pt = CGPoint(float(x), float(y))
    cg.CGWarpMouseCursorPosition(pt)
    if button == "right":
        down, up, btn = 3, 4, 1
    elif button == "middle":
        down, up, btn = 25, 26, 2
    else:
        down, up, btn = 1, 2, 0
    for c in range(1, max(1, int(clicks)) + 1):
        post_mouse(down, x, y, btn, c)
        time.sleep(0.03)
        post_mouse(up, x, y, btn, c)
        time.sleep(0.04)

def osascript(lines):
    args = ["osascript"]
    for line in lines:
        args.extend(["-e", line])
    res = subprocess.run(args, capture_output=True, text=True)
    if res.returncode != 0:
        raise RuntimeError(res.stderr.strip() or "osascript failed")

MOD_MAP = {
    "cmd": "command down", "command": "command down", "win": "command down", "super": "command down",
    "ctrl": "control down", "control": "control down",
    "alt": "option down", "option": "option down",
    "shift": "shift down",
}
KEY_CODES = {
    "enter": 36, "return": 36, "tab": 48, "space": 49, "delete": 51, "backspace": 51,
    "esc": 53, "escape": 53, "left": 123, "right": 124, "down": 125, "up": 126,
}

def press_keys_osa(keys):
    mods = []
    regular = []
    for k in keys:
        kl = str(k).lower()
        if kl in MOD_MAP:
            mods.append(MOD_MAP[kl])
        else:
            regular.append(k)
    using = f" using {{{', '.join(mods)}}}" if mods else ""
    cmds = ['tell application "System Events"']
    for k in regular:
        kl = str(k).lower()
        if kl in KEY_CODES:
            cmds.append(f"  key code {KEY_CODES[kl]}{using}")
        else:
            esc = str(k).replace("\\", "\\\\").replace('"', '\\"')
            cmds.append(f'  keystroke "{esc}"{using}')
    cmds.append("end tell")
    osascript(cmds)

cmd = json.loads(sys.argv[1])
t = cmd.get("type")
if t == "drag_and_drop":
    x1, y1, x2, y2 = cmd["x1"], cmd["y1"], cmd["x2"], cmd["y2"]
    cg.CGWarpMouseCursorPosition(CGPoint(float(x1), float(y1)))
    post_mouse(1, x1, y1, 0, 1)
    time.sleep(0.08)
    steps = 12
    for i in range(1, steps + 1):
        ix = x1 + (x2 - x1) * i / steps
        iy = y1 + (y2 - y1) * i / steps
        post_mouse(6, ix, iy, 0, 1)
        time.sleep(0.02)
    post_mouse(2, x2, y2, 0, 1)
elif t == "hold_and_press":
    press_keys_osa(list(cmd.get("hold_keys", [])) + list(cmd.get("press_keys", [])))
"#;
                    let out = Command::new("python3")
                        .env_clear()
                        .envs(child_environment())
                        .args(["-c", helper, &payload])
                        .output()
                        .await
                        .map_err(|e| format!("macOS Quartz/System Events HID failed: {e}"))?;
                    if out.status.success() {
                        tokio::time::sleep(std::time::Duration::from_millis(120)).await;
                        return Ok(adjusted.summary());
                    } else {
                        return Err(format!(
                            "macOS HID action failed (check Accessibility permission): {}",
                            String::from_utf8_lossy(&out.stderr).trim()
                        ));
                    }
                }

                // Linux / Windows fallback via pyautogui when installed.
                let helper = r#"
import json, sys, pyautogui
cmd = json.loads(sys.argv[1])
t = cmd.get("type")
if t == "click":
    for k in cmd.get("hold_keys", []): pyautogui.keyDown(k)
    pyautogui.click(cmd["x"], cmd["y"], clicks=cmd["num_clicks"], button=cmd["button"])
    for k in cmd.get("hold_keys", []): pyautogui.keyUp(k)
elif t == "type":
    if cmd.get("click_xy"): pyautogui.click(cmd["click_xy"][0], cmd["click_xy"][1])
    if cmd.get("overwrite"): pyautogui.hotkey("ctrl", "a"); pyautogui.press("backspace")
    pyautogui.write(cmd.get("text", ""))
    if cmd.get("enter"): pyautogui.press("enter")
elif t == "drag_and_drop":
    pyautogui.moveTo(cmd["x1"], cmd["y1"])
    for k in cmd.get("hold_keys", []): pyautogui.keyDown(k)
    pyautogui.dragTo(cmd["x2"], cmd["y2"], duration=0.5, button="left")
    pyautogui.mouseUp()
    for k in cmd.get("hold_keys", []): pyautogui.keyUp(k)
elif t == "scroll":
    pyautogui.moveTo(cmd["x"], cmd["y"])
    pyautogui.hscroll(cmd["clicks"]) if cmd.get("horizontal") else pyautogui.vscroll(cmd["clicks"])
elif t == "hotkey":
    pyautogui.hotkey(*cmd.get("keys", []))
elif t == "hold_and_press":
    for k in cmd.get("hold_keys", []): pyautogui.keyDown(k)
    pyautogui.press(cmd.get("press_keys", []))
    for k in cmd.get("hold_keys", []): pyautogui.keyUp(k)
"#;
                let out = Command::new("python3")
                    .env_clear()
                    .envs(child_environment())
                    .args(["-c", helper, &payload])
                    .output()
                    .await
                    .map_err(|e| format!("Host GUI HID backend unavailable: {e}"))?;
                if out.status.success() {
                    Ok(adjusted.summary())
                } else {
                    Err(format!(
                        "Host GUI action failed (ensure pyautogui & Accessibility permission): {}",
                        String::from_utf8_lossy(&out.stderr).trim()
                    ))
                }
            }
        }
    }

    async fn run_python(&self, code: &str) -> ScriptExecResult {
        let mut cmd = soteria_security::sandbox::sandboxed_command_async(
            &self.workspace_root,
            "python3",
            &["-c", code],
            true,
        );
        cmd.current_dir(&self.workspace_root)
            .env_clear()
            .envs(child_environment());
        match tokio::time::timeout(std::time::Duration::from_secs(30), cmd.output()).await {
            Ok(Ok(out)) => ScriptExecResult {
                status: if out.status.success() { "ok" } else { "error" }.into(),
                return_code: out.status.code().unwrap_or(-1),
                output: String::from_utf8_lossy(&out.stdout).to_string(),
                error: String::from_utf8_lossy(&out.stderr).to_string(),
            },
            Ok(Err(e)) => ScriptExecResult {
                status: "error".into(),
                return_code: -1,
                output: String::new(),
                error: e.to_string(),
            },
            Err(_) => ScriptExecResult {
                status: "error".into(),
                return_code: -1,
                output: String::new(),
                error: "Python script timed out after 30s".into(),
            },
        }
    }

    async fn run_bash(&self, code: &str, timeout_secs: u64) -> ScriptExecResult {
        let mut cmd = soteria_security::sandbox::sandboxed_command_async(
            &self.workspace_root,
            "/bin/bash",
            &["-lc", code],
            true,
        );
        cmd.current_dir(&self.workspace_root)
            .env_clear()
            .envs(child_environment());
        match tokio::time::timeout(
            std::time::Duration::from_secs(timeout_secs.clamp(1, 60)),
            cmd.output(),
        )
        .await
        {
            Ok(Ok(out)) => ScriptExecResult {
                status: if out.status.success() { "ok" } else { "error" }.into(),
                return_code: out.status.code().unwrap_or(-1),
                output: format!(
                    "{}{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                ),
                error: String::new(),
            },
            Ok(Err(e)) => ScriptExecResult {
                status: "error".into(),
                return_code: -1,
                output: String::new(),
                error: e.to_string(),
            },
            Err(_) => ScriptExecResult {
                status: "error".into(),
                return_code: -1,
                output: String::new(),
                error: format!("Bash script timed out after {timeout_secs}s"),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_png_crop_upscale_and_markers() {
        let mut c = RgbaCanvas::filled(100, 80, [10, 20, 30, 255]);
        c.draw_circle(50, 40, 4, [255, 0, 0, 255]);
        let bytes = c.encode_png();
        let decoded = RgbaCanvas::decode_png(&bytes).unwrap();
        assert_eq!(decoded.width, 100);
        assert_eq!(decoded.height, 80);
        let cropped = decoded.crop(40, 30, 20, 20);
        assert_eq!(cropped.width, 20);
        let zoomed = cropped.upscale_bilinear(4);
        assert_eq!(zoomed.width, 80);
        assert_eq!(zoomed.height, 80);
        let scaled = RgbaCanvas::filled(2880, 1800, [42, 42, 42, 255]).downscale_max_dim(1440);
        assert_eq!(scaled.width, 1440);
        assert_eq!(scaled.height, 900);
        let roundtrip = RgbaCanvas::decode_png(&scaled.encode_png()).unwrap();
        assert_eq!((roundtrip.width, roundtrip.height), (1440, 900));
    }

    #[test]
    fn retina_coordinates_scale_to_logical_points_and_probe_runs() {
        let env = HostDesktopEnvironment {
            workspace_root: PathBuf::from("/tmp"),
            platform: "darwin".into(),
            screen_width: 1710,
            screen_height: 1112,
            enable_code_agent: false,
            prefer_background: false,
            target_app: Mutex::new(None),
            target_window: Mutex::new(None),
            last_capture_dims: Mutex::new(Some((3420, 2224))),
            last_capture_bounds: Mutex::new(None),
            preview_path: Mutex::new(None),
            hud: crate::macos_native::LiveOverlayHud::new(),
        };
        assert_eq!(env.to_logical_point(1710, 1112), (855, 556));
        let env_win = HostDesktopEnvironment {
            last_capture_dims: Mutex::new(Some((1280, 800))),
            last_capture_bounds: Mutex::new(Some((200.0, 100.0, 1280.0, 800.0))),
            ..env
        };
        assert_eq!(env_win.to_logical_point(100, 50), (300, 150));
        let probe = probe_host_computer_use();
        assert_eq!(probe.os, std::env::consts::OS);
    }

    #[tokio::test]
    #[ignore = "Requires live macOS GUI desktop with Screen Recording permission"]
    async fn live_macos_capture_downscale_and_frontmost_probe() {
        let env = HostDesktopEnvironment::probe(Path::new("/tmp"), false);
        let obs = env
            .capture_observation()
            .await
            .expect("live capture_observation");
        assert!(
            obs.width.max(obs.height) <= 1440,
            "expected downscaled <= 1440, got {}x{}",
            obs.width,
            obs.height
        );
        assert!(
            obs.screenshot_png.len() < 4_000_000,
            "expected PNG < 4MB, got {} bytes",
            obs.screenshot_png.len()
        );
        let front = env.frontmost_app().await;
        println!(
            "LIVE CAPTURE: {}x{}px, {} bytes PNG, frontmost={:?}",
            obs.width,
            obs.height,
            obs.screenshot_png.len(),
            front
        );
        assert!(front.is_some());
    }
}
