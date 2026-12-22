//! Observation screenshots, pure-Rust PNG codec & visual marker canvas,
//! and ComputerEnvironment implementations (`MockComputerEnvironment`, `HostDesktopEnvironment`)
//! gated by Soteria TrustMode & structured user approval.
//! Soteria optimizes the screenshot codec and offloads blocking observation work.

use crate::aci::GroundedCommand;
use async_trait::async_trait;
use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use serde::{Deserialize, Serialize};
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
        // At exactly 2:1 every bilinear sample is centered on four source
        // pixels. Integer rounding gives the same RGBA values, including ties.
        if nw.checked_mul(2) == Some(self.width) && nh.checked_mul(2) == Some(self.height) {
            let stride = self.width as usize * 4;
            for (rows, dst) in self
                .data
                .chunks_exact(stride * 2)
                .zip(out.chunks_exact_mut(stride / 2))
            {
                let (top, bottom) = rows.split_at(stride);
                for ((a, b), pixel) in top
                    .chunks_exact(8)
                    .zip(bottom.chunks_exact(8))
                    .zip(dst.chunks_exact_mut(4))
                {
                    for c in 0..4 {
                        let sum = a[c] as u16 + a[c + 4] as u16 + b[c] as u16 + b[c + 4] as u16;
                        pixel[c] = ((sum + 2) / 4) as u8;
                    }
                }
            }
            return Self {
                width: nw,
                height: nh,
                data: out,
            };
        }
        let x_ratio = self.width as f64 / nw as f64;
        let y_ratio = self.height as f64 / nh as f64;
        let columns: Vec<_> = (0..nw)
            .map(|nx| {
                let sx = ((nx as f64 + 0.5) * x_ratio - 0.5).clamp(0.0, (self.width - 1) as f64);
                let x0 = sx.floor() as usize;
                (x0, (x0 + 1).min((self.width - 1) as usize), sx - x0 as f64)
            })
            .collect();
        for ny in 0..nh {
            let sy = ((ny as f64 + 0.5) * y_ratio - 0.5).clamp(0.0, (self.height - 1) as f64);
            let y0 = sy.floor() as usize;
            let y1 = (y0 + 1).min((self.height - 1) as usize);
            let fy = sy - y0 as f64;
            for (nx, &(x0, x1, fx)) in columns.iter().enumerate() {
                let w = self.width as usize;
                let i00 = (y0 * w + x0) * 4;
                let i10 = (y0 * w + x1) * 4;
                let i01 = (y1 * w + x0) * 4;
                let i11 = (y1 * w + x1) * 4;
                let dst = ((ny as usize) * (nw as usize) + nx) * 4;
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
        let mut raw = vec![0; (row_bytes + 1) * self.height as usize];
        for (y, scan) in raw.chunks_exact_mut(row_bytes + 1).enumerate() {
            scan[0] = 1; // PNG Sub filter
            let row = &self.data[y * row_bytes..(y + 1) * row_bytes];
            if !row.is_empty() {
                scan[1..5].copy_from_slice(&row[..4]);
                for ((dst, &val), &left) in scan[5..].iter_mut().zip(&row[4..]).zip(row) {
                    *dst = val.wrapping_sub(left);
                }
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
        if inflated.len() / (stride + 1) < height as usize {
            return Err("Truncated PNG scanline".into());
        }
        let mut data = vec![255u8; (width as usize) * (height as usize) * 4];
        let zeros = vec![0u8; stride];
        let mut prev: &[u8] = &zeros;
        for (scan, dst) in inflated
            .chunks_exact_mut(stride + 1)
            .zip(data.chunks_exact_mut(width as usize * 4))
        {
            let (filter, cur) = scan.split_first_mut().unwrap();
            match *filter {
                0 => {}
                1 => {
                    for i in bpp..stride {
                        cur[i] = cur[i].wrapping_add(cur[i - bpp]);
                    }
                }
                2 => {
                    for (v, &up) in cur.iter_mut().zip(prev) {
                        *v = v.wrapping_add(up);
                    }
                }
                3 | 4 => {
                    for i in 0..stride {
                        let left = if i >= bpp { cur[i - bpp] } else { 0 };
                        let predictor = if *filter == 3 {
                            ((left as u16 + prev[i] as u16) / 2) as u8
                        } else {
                            paeth(left, prev[i], if i >= bpp { prev[i - bpp] } else { 0 })
                        };
                        cur[i] = cur[i].wrapping_add(predictor);
                    }
                }
                other => return Err(format!("Unsupported PNG filter {other}")),
            }
            if bpp == 4 {
                dst.copy_from_slice(cur);
            } else {
                for (rgba, rgb) in dst.chunks_exact_mut(4).zip(cur.chunks_exact(3)) {
                    rgba[..3].copy_from_slice(rgb);
                }
            }
            prev = cur;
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
    fn is_read_only(&self) -> bool {
        false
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
        if self.native_quartz_hid_available && self.accessibility_granted != Some(false) {
            Some("macOS AX + CGEventPostToPid (background window-scoped)")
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

    let (screen_recording_granted, accessibility_granted, logical_screen_size) =
        crate::macos_native::capture_permissions();
    let native_quartz_hid_available = cfg!(target_os = "macos");
    let pyautogui_available = false;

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

fn prepare_frame(bytes: Vec<u8>) -> Result<Observation, String> {
    let decoded = RgbaCanvas::decode_png(&bytes)?;
    let resize = decoded.width.max(decoded.height) > 1280;
    let frame = if resize {
        decoded.downscale_max_dim(1280)
    } else {
        decoded
    };
    let encoded = frame.encode_png();
    Ok(Observation {
        screenshot_png: if resize || encoded.len() < bytes.len() {
            encoded
        } else {
            bytes
        },
        width: frame.width,
        height: frame.height,
    })
}

fn clean_observation(text: &str) -> String {
    use soteria_core::redaction::{redact_secrets, sanitize_terminal_text};
    redact_secrets(&sanitize_terminal_text(text))
}

fn blocked_script() -> ScriptExecResult {
    ScriptExecResult {
        status: "error".into(),
        return_code: -1,
        output: String::new(),
        error: "Blocked: scripts cannot operate a host observation session.".into(),
    }
}

struct CaptureFile(PathBuf);

impl Drop for CaptureFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Window-scoped ComputerUse execution environment with strict target isolation:
/// - Observation & `read_only` mode: window-scoped `/usr/sbin/screencapture -l <wid>` + `AXWebArea`/OCR.
/// - Interactive mode: background `AXPress`/`AXSetValue` and process-scoped `CGEventPostToPid`
///   without warping the user's physical cursor, touching global `kCGHIDEventTap`, or stealing focus.
/// - Host `CodeAgent` arbitrary scripts remain strictly blocked to preserve outside-workspace boundaries.
pub struct HostDesktopEnvironment {
    pub workspace_root: PathBuf,
    pub platform: String,
    pub screen_width: u32,
    pub screen_height: u32,
    pub enable_code_agent: bool,
    pub prefer_background: bool,
    allow_input: bool,
    target_app: Mutex<Option<String>>,
    window_id_filter: Mutex<Option<u32>>,
    window_title_filter: Mutex<Option<String>>,
    target_window: Mutex<Option<crate::macos_native::TargetWindowInfo>>,
    last_capture_dims: Mutex<Option<(u32, u32)>>,
    last_capture_bounds: Mutex<Option<(f64, f64, f64, f64)>>,
    last_norm_cursor: Mutex<Option<(f64, f64, bool)>>,
    preview_path: Mutex<Option<CaptureFile>>,
    hud: crate::macos_native::LiveOverlayHud,
}

impl HostDesktopEnvironment {
    pub fn probe(workspace_root: &Path, enable_code_agent: bool) -> Self {
        Self::with_target_options(
            workspace_root,
            enable_code_agent,
            None,
            false,
            true,
            None,
            None,
        )
    }

    pub fn with_options(
        workspace_root: &Path,
        enable_code_agent: bool,
        target_app: Option<String>,
        prefer_background: bool,
    ) -> Self {
        Self::with_target_options(
            workspace_root,
            enable_code_agent,
            target_app,
            prefer_background,
            true,
            None,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn with_target_options(
        workspace_root: &Path,
        enable_code_agent: bool,
        target_app: Option<String>,
        prefer_background: bool,
        read_only: bool,
        window_id_filter: Option<u32>,
        window_title_filter: Option<String>,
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
            allow_input: !read_only,
            target_app: Mutex::new(target_app),
            window_id_filter: Mutex::new(window_id_filter),
            window_title_filter: Mutex::new(window_title_filter),
            target_window: Mutex::new(None),
            last_capture_dims: Mutex::new(None),
            last_capture_bounds: Mutex::new(None),
            last_norm_cursor: Mutex::new(None),
            preview_path: Mutex::new(None),
            hud: crate::macos_native::LiveOverlayHud::new(),
        }
    }

    pub fn resolve_target_window(&self) -> Result<crate::macos_native::TargetWindowInfo, String> {
        use crate::macos_native::WindowDiscoveryResult;
        let app = self
            .target_app
            .lock()
            .expect("target app")
            .clone()
            .ok_or_else(|| {
                "Blocked: specify `target_app` (exact application name or 'agent-browser')."
                    .to_string()
            })?;
        let isolate_ab = app.eq_ignore_ascii_case("agent-browser");
        let name = normalize_macos_app_name(&app);
        let mut pinned = self.target_window.lock().expect("target window");
        let id_filter = pinned
            .as_ref()
            .map(|w| w.window_id)
            .or(*self.window_id_filter.lock().expect("wid filter"));
        let title_filter = self
            .window_title_filter
            .lock()
            .expect("title filter")
            .clone();

        let res = crate::macos_native::discover_windows(
            name,
            isolate_ab,
            id_filter,
            title_filter.as_deref(),
        );
        if let Some(previous) = pinned.as_ref()
            && !matches!(&res, WindowDiscoveryResult::Found(w) if w.pid == previous.pid && w.window_id == previous.window_id && w.title == previous.title)
        {
            return Err("Blocked: the selected window or document changed. Select the intended target again.".into());
        }
        match res {
            WindowDiscoveryResult::Found(win) => {
                *pinned = Some(win.clone());
                Ok(win)
            }
            WindowDiscoveryResult::AppNotRunning {
                app,
                agent_browser,
                running_apps,
            } => {
                if agent_browser {
                    Err("Application 'agent-browser' (isolated AgentBrowser Chrome profile) is not running yet. Launch it or target an open browser window.".into())
                } else {
                    Err(format_app_not_running(&app, &running_apps))
                }
            }
            WindowDiscoveryResult::NoWindows { app, pids } => Err(format!(
                "Application `{app}` IS running (pid={pids:?}), but has 0 capturable windows (no open or visible window on screen)."
            )),
            WindowDiscoveryResult::Ambiguous {
                app,
                windows,
                filter_miss,
            } => {
                let listing: Vec<_> = windows
                    .iter()
                    .take(8)
                    .map(|w| format!("window_id={}", w.window_id))
                    .collect();
                if filter_miss {
                    Err(format!(
                        "No window for `{app}` matched the specified window_id/window_title filter. Open windows: {}",
                        listing.join(", ")
                    ))
                } else {
                    Err(format!(
                        "Application `{app}` IS running with {} matching open windows: {}. Re-call ComputerUse with `window_id` or `window_title` to select one window cleanly.",
                        windows.len(),
                        listing.join(", ")
                    ))
                }
            }
            WindowDiscoveryResult::Unsupported(reason) => Err(reason),
        }
    }

    fn to_norm_cursor(&self, px: i32, py: i32) -> Option<(f64, f64)> {
        let (cw, ch) = (*self.last_capture_dims.lock().expect("capture dims"))?;
        if cw == 0 || ch == 0 {
            return None;
        }
        Some((
            (px as f64 / cw as f64).clamp(0.0, 1.0),
            (py as f64 / ch as f64).clamp(0.0, 1.0),
        ))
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

fn format_app_not_running(app: &str, running_apps: &[String]) -> String {
    let mut msg =
        format!("Application `{app}` is not running (no matching regular process found).");
    if running_apps.is_empty() {
        return msg;
    }
    let needle = app.trim().to_ascii_lowercase();
    let mut suggestions: Vec<&str> = Vec::new();
    if !needle.is_empty() {
        for entry in running_apps {
            if entry.to_ascii_lowercase().contains(&needle) {
                suggestions.push(entry.as_str());
            }
        }
    }
    if !suggestions.is_empty() {
        msg.push_str(&format!(
            " Did you mean: {}? Re-call with the exact app name or bundle ID.",
            suggestions.join(", ")
        ));
    } else {
        let preview: Vec<&str> = running_apps.iter().take(15).map(String::as_str).collect();
        msg.push_str(&format!(" Running regular apps: {}.", preview.join(", ")));
    }
    msg
}

fn normalize_macos_app_name(target: &str) -> &str {
    let t = target.trim();
    match t.to_ascii_lowercase().as_str() {
        "chrome" | "google-chrome" | "google chrome" | "agent-browser" => "Google Chrome",
        "brave" | "brave-browser" | "brave browser" => "Brave Browser",
        "edge" | "microsoft-edge" | "microsoft edge" => "Microsoft Edge",
        "firefox" | "mozilla-firefox" | "mozilla firefox" => "Firefox",
        "arc" => "Arc",
        "vscode" | "vs-code" | "vs code" | "visual studio code" => "Visual Studio Code",
        "safari" => "Safari",
        "terminal" => "Terminal",
        "finder" => "Finder",
        "calculator" => "Calculator",
        "notes" => "Notes",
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
        false
    }
    fn is_read_only(&self) -> bool {
        !self.allow_input
    }
    async fn ax_read_page(&self, max_chars: usize) -> Option<String> {
        let win = self.resolve_target_window().ok()?;
        let text = tokio::task::spawn_blocking(move || {
            crate::macos_native::read_ax_text(win.pid, win.window_id, max_chars)
        })
        .await
        .ok()??;
        self.resolve_target_window().ok()?;
        Some(clean_observation(&text))
    }
    fn mode_summary(&self) -> String {
        let app = self.target_app.lock().expect("target app");
        let name = app.as_deref().unwrap_or("No target");
        if self.allow_input {
            format!("{name} · interactive control")
        } else {
            format!("{name} · read-only observe")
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
        let title = format!("{mode} · {step}/{max_steps}");
        let norm = *self.last_norm_cursor.lock().expect("norm cursor");
        let p = self.preview_path.lock().expect("preview");
        self.hud.update(
            &title,
            detail,
            cursor,
            norm,
            p.as_ref().map(|f| f.0.as_path()),
        );
    }
    fn close_hud(&self) {
        self.hud.close();
        self.preview_path.lock().expect("preview").take();
        *self.last_norm_cursor.lock().expect("norm cursor") = None;
    }
    async fn capture_observation(&self) -> Result<Observation, String> {
        let win = self.resolve_target_window()?;
        // Capture and preview use an ordinary (non-dot) private filename inside workspace_root;
        // macOS `screencapture` rejects hidden dot-prefixed filenames.
        let preview_file = self
            .workspace_root
            .join(format!("soteria-preview-{}.png", uuid::Uuid::new_v4()));
        let mut file = std::fs::File::options();
        file.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            file.mode(0o600);
        }
        file.open(&preview_file).map_err(|e| {
            format!(
                "Failed to create preview capture file {}: {e}",
                preview_file.display()
            )
        })?;
        let frame = CaptureFile(preview_file);
        let output = Command::new("/usr/sbin/screencapture")
            .args(["-x", "-o", "-t", "png", "-l", &win.window_id.to_string()])
            .arg(&frame.0)
            .kill_on_drop(true)
            .output()
            .await
            .map_err(|e| {
                format!(
                    "Failed to invoke /usr/sbin/screencapture for wid={}: {e}",
                    win.window_id
                )
            })?;
        let stderr_str = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if !output.status.success() {
            return Err(format!(
                "Window capture failed for `{}` (wid={}, exit={}): {}",
                win.title,
                win.window_id,
                output.status,
                if stderr_str.is_empty() {
                    "no stderr output".into()
                } else {
                    stderr_str
                }
            ));
        }
        let after = self.resolve_target_window()?;
        if (win.x, win.y, win.width, win.height) != (after.x, after.y, after.width, after.height) {
            return Err("Window geometry changed during capture".into());
        }
        let bytes = std::fs::read(&frame.0)
            .map_err(|e| format!("Failed to read captured PNG {}: {e}", frame.0.display()))?;
        if bytes.len() <= 64 {
            return Err(format!(
                "screencapture exited 0 for `{}` (wid={}), but produced only {} bytes (stderr: {})",
                win.title,
                win.window_id,
                bytes.len(),
                if stderr_str.is_empty() {
                    "none"
                } else {
                    &stderr_str
                }
            ));
        }
        let len = bytes.len();
        let obs = tokio::task::spawn_blocking(move || prepare_frame(bytes))
            .await
            .map_err(|e| format!("Screenshot processing failed: {e}"))?
            .map_err(|e| {
                format!(
                    "Captured file for `{}` (wid={}, {len} bytes) was not a valid PNG: {e}",
                    win.title, win.window_id
                )
            })?;
        *self.preview_path.lock().expect("preview") = Some(frame);
        let norm = *self.last_norm_cursor.lock().expect("norm cursor");
        self.hud.refresh_frame(
            &win,
            self.preview_path
                .lock()
                .expect("preview")
                .as_ref()
                .map(|f| f.0.as_path()),
            norm,
        );
        *self.last_capture_dims.lock().expect("capture dims") = Some((obs.width, obs.height));
        *self.last_capture_bounds.lock().expect("capture bounds") =
            Some((win.x, win.y, win.width, win.height));
        Ok(obs)
    }

    async fn execute_grounded(&self, cmd: &GroundedCommand) -> Result<String, String> {
        if !self.allow_input && !cmd.is_read_only() {
            return Err(format!(
                "Blocked: `{}` is disabled in read-only window observation mode (launch with --control-app <bundle_id> to enable cursor and keyboard input).",
                cmd.summary()
            ));
        }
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
                if let Ok((_, els)) = crate::aci::read_ocr(&obs.screenshot_png).await {
                    let preview: String = els
                        .into_iter()
                        .map(|e| e.text.trim().to_string())
                        .filter(|t| !t.is_empty())
                        .collect::<Vec<_>>()
                        .join(" ");
                    let clipped: String = preview.chars().take(*max_chars).collect();
                    if !clipped.trim().is_empty() {
                        return Ok(clean_observation(&clipped));
                    }
                }
                Err("No readable AX or OCR page content available.".into())
            }
            GroundedCommand::Open {
                target: app_or_filename,
            } => {
                let req_norm = normalize_macos_app_name(app_or_filename);
                let approved = self.target_app.lock().expect("target app").clone();
                let is_agent_browser = app_or_filename.eq_ignore_ascii_case("agent-browser")
                    || approved
                        .as_deref()
                        .is_some_and(|t| t.eq_ignore_ascii_case("agent-browser"));
                if let Some(ref ap) = approved {
                    let ap_norm = normalize_macos_app_name(ap);
                    let looks_like_url = app_or_filename.starts_with("http://")
                        || app_or_filename.starts_with("https://");
                    if !looks_like_url
                        && !req_norm.eq_ignore_ascii_case(ap_norm)
                        && !app_or_filename.eq_ignore_ascii_case(ap)
                    {
                        return Err(format!(
                            "Blocked: `agent.open({app_or_filename})` cannot open an unapproved application (current approved target: `{ap}`)."
                        ));
                    }
                }
                let launch_name = approved.as_deref().unwrap_or(req_norm);
                let url = (app_or_filename.starts_with("http://")
                    || app_or_filename.starts_with("https://"))
                .then_some(app_or_filename.as_str());
                // Only launch if not already open with a window (or opening URL in AgentBrowser).
                if url.is_some() || self.resolve_target_window().is_err() {
                    crate::macos_native::launch_target(
                        normalize_macos_app_name(launch_name),
                        is_agent_browser,
                        url,
                    )?;
                    for _ in 0..16 {
                        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                        if self.resolve_target_window().is_ok() {
                            break;
                        }
                    }
                }
                Ok(format!(
                    "Open({}) [channel={}]",
                    app_or_filename,
                    if is_agent_browser {
                        "AgentBrowser"
                    } else {
                        "OpenNonActivating"
                    }
                ))
            }
            GroundedCommand::SwitchApp { app_code } => {
                let approved = self.target_app.lock().expect("target app").clone();
                if let Some(ref ap) = approved
                    && !normalize_macos_app_name(app_code)
                        .eq_ignore_ascii_case(normalize_macos_app_name(ap))
                {
                    return Err(format!(
                        "Blocked: `switch_applications({app_code})` cannot switch away from approved target `{ap}`."
                    ));
                }
                let win = self.resolve_target_window()?;
                Ok(format!(
                    "Pinned target `{}` (wid={}, pid={}) without foreground switch",
                    win.title, win.window_id, win.pid
                ))
            }
            GroundedCommand::Click {
                x,
                y,
                num_clicks,
                button: button_type,
                hold_keys,
            } => {
                let win = self.resolve_target_window()?;
                let (lx, ly) = self.to_logical_point(*x, *y);
                let norm = self.to_norm_cursor(*x, *y);
                *self.last_norm_cursor.lock().expect("norm cursor") =
                    norm.map(|(a, b)| (a, b, true));
                self.notify_hud(
                    1,
                    1,
                    &format!("Click ({lx}, {ly})"),
                    Some((lx as f64, ly as f64, true)),
                );
                let btn = match button_type {
                    crate::aci::MouseButton::Left => 0,
                    crate::aci::MouseButton::Right => 1,
                    crate::aci::MouseButton::Middle => 2,
                };
                let flags = crate::macos_native::macos_keycode_and_flags(hold_keys)
                    .map(|(_, f)| f)
                    .unwrap_or(0);
                let out = crate::macos_native::click(
                    win.pid,
                    win.window_id,
                    lx as f64,
                    ly as f64,
                    *num_clicks as i32,
                    btn,
                    flags,
                    true,
                )?;
                Ok(format!(
                    "Click ({lx}, {ly}) [channel={}, restored={}]",
                    out.channel, out.focus_restored
                ))
            }
            GroundedCommand::Type {
                click_xy,
                text,
                overwrite,
                enter,
            } => {
                let win = self.resolve_target_window()?;
                let xy = match click_xy {
                    Some((px, py)) => {
                        let (lx, ly) = self.to_logical_point(*px, *py);
                        let norm = self.to_norm_cursor(*px, *py);
                        *self.last_norm_cursor.lock().expect("norm cursor") =
                            norm.map(|(a, b)| (a, b, true));
                        self.notify_hud(
                            1,
                            1,
                            &format!("Type into ({lx}, {ly})"),
                            Some((lx as f64, ly as f64, true)),
                        );
                        Some((lx as f64, ly as f64))
                    }
                    _ => None,
                };
                let out = crate::macos_native::type_text(
                    win.pid,
                    win.window_id,
                    xy,
                    text,
                    *overwrite,
                    *enter,
                )?;
                Ok(format!(
                    "Typed {} chars [channel={}, enter={}, restored={}]",
                    text.len(),
                    out.channel,
                    enter,
                    out.focus_restored
                ))
            }
            GroundedCommand::Scroll {
                x,
                y,
                clicks,
                horizontal: shift,
            } => {
                let win = self.resolve_target_window()?;
                let (lx, ly) = self.to_logical_point(*x, *y);
                let norm = self.to_norm_cursor(*x, *y);
                *self.last_norm_cursor.lock().expect("norm cursor") =
                    norm.map(|(a, b)| (a, b, false));
                self.notify_hud(
                    1,
                    1,
                    &format!("Scroll ({lx}, {ly}) dy={clicks}"),
                    Some((lx as f64, ly as f64, false)),
                );
                let (dx, dy) = if *shift { (*clicks, 0) } else { (0, *clicks) };
                let out = crate::macos_native::key_or_scroll(
                    win.pid,
                    win.window_id,
                    true,
                    lx as f64,
                    ly as f64,
                    dx,
                    dy,
                    0,
                    0,
                )?;
                Ok(format!(
                    "Scroll ({lx}, {ly}) [channel={}, restored={}]",
                    out.channel, out.focus_restored
                ))
            }
            GroundedCommand::Hotkey { keys } => {
                let win = self.resolve_target_window()?;
                let (kc, flags) = crate::macos_native::macos_keycode_and_flags(keys)
                    .ok_or_else(|| format!("Unsupported hotkey sequence: {keys:?}"))?;
                let out = crate::macos_native::key_or_scroll(
                    win.pid,
                    win.window_id,
                    false,
                    0.0,
                    0.0,
                    0,
                    0,
                    kc,
                    flags,
                )?;
                Ok(format!(
                    "Hotkey {:?} [channel={}, restored={}]",
                    keys, out.channel, out.focus_restored
                ))
            }
            GroundedCommand::HoldAndPress {
                hold_keys,
                press_keys,
            } => {
                let win = self.resolve_target_window()?;
                let mut hold_flags = 0u64;
                if let Some((_, f)) = crate::macos_native::macos_keycode_and_flags(hold_keys) {
                    hold_flags = f;
                } else {
                    for hk in hold_keys {
                        if let Some((_, f)) =
                            crate::macos_native::macos_keycode_and_flags(std::slice::from_ref(hk))
                        {
                            hold_flags |= f;
                        }
                    }
                }
                for pk in press_keys {
                    let (kc, f) =
                        crate::macos_native::macos_keycode_and_flags(std::slice::from_ref(pk))
                            .ok_or_else(|| format!("Unsupported key `{pk}` in hold_and_press"))?;
                    crate::macos_native::key_or_scroll(
                        win.pid,
                        win.window_id,
                        false,
                        0.0,
                        0.0,
                        0,
                        0,
                        kc,
                        hold_flags | f,
                    )?;
                }
                Ok(format!(
                    "HoldAndPress({hold_keys:?}, {press_keys:?}) [channel=PidKey]"
                ))
            }
            other => Err(format!(
                "Blocked: `{}` is not yet supported safely via background target isolation on macOS.",
                other.summary()
            )),
        }
    }

    async fn run_python(&self, _: &str) -> ScriptExecResult {
        blocked_script()
    }

    async fn run_bash(&self, _: &str, _: u64) -> ScriptExecResult {
        blocked_script()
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
    fn retina_average_rounds_each_channel_and_preserves_transparency() {
        let frame = RgbaCanvas {
            width: 2,
            height: 2,
            data: vec![0, 0, 255, 0, 1, 1, 255, 255, 0, 1, 255, 0, 0, 0, 254, 255],
        };
        assert_eq!(frame.downscale_max_dim(1).data, [0, 1, 255, 128]);
    }

    #[test]
    fn decode_mixed_png_filters_with_rgb_and_alpha() {
        // Two pixels with identical channels per row. Encoded sample values
        // exercise None, Sub, Up, Average and Paeth in sequence.
        for (color, bpp) in [(2u8, 3), (6, 4)] {
            let mut raw = Vec::new();
            for (filter, left, right) in
                [(0, 10, 12), (1, 20, 2), (2, 10, 10), (3, 25, 6), (4, 10, 2)]
            {
                raw.push(filter);
                raw.extend(std::iter::repeat_n(left, bpp));
                raw.extend(std::iter::repeat_n(right, bpp));
            }
            let mut z = ZlibEncoder::new(Vec::new(), Compression::default());
            z.write_all(&raw).unwrap();
            let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
            push_png_chunk(
                &mut png,
                b"IHDR",
                &[0, 0, 0, 2, 0, 0, 0, 5, 8, color, 0, 0, 0],
            );
            push_png_chunk(&mut png, b"IDAT", &z.finish().unwrap());
            push_png_chunk(&mut png, b"IEND", &[]);
            let canvas = RgbaCanvas::decode_png(&png).unwrap();
            for (pixel, expected) in canvas
                .data
                .chunks_exact(4)
                .zip([10, 12, 20, 22, 30, 32, 40, 42, 50, 52])
            {
                assert_eq!(&pixel[..bpp], vec![expected; bpp]);
                if bpp == 3 {
                    assert_eq!(pixel[3], 255);
                }
            }
        }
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
            allow_input: false,
            target_app: Mutex::new(None),
            window_id_filter: Mutex::new(None),
            window_title_filter: Mutex::new(None),
            target_window: Mutex::new(None),
            last_capture_dims: Mutex::new(Some((3420, 2224))),
            last_capture_bounds: Mutex::new(None),
            last_norm_cursor: Mutex::new(None),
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

    #[test]
    fn normalizes_common_macos_app_aliases() {
        assert_eq!(normalize_macos_app_name("brave"), "Brave Browser");
        assert_eq!(normalize_macos_app_name(" Brave-Browser "), "Brave Browser");
        assert_eq!(normalize_macos_app_name("edge"), "Microsoft Edge");
        assert_eq!(normalize_macos_app_name("vscode"), "Visual Studio Code");
        assert_eq!(
            normalize_macos_app_name("com.brave.Browser"),
            "com.brave.Browser"
        );
    }

    #[test]
    fn app_not_running_suggests_matching_or_running_apps() {
        let running = vec![
            "Brave Browser (com.brave.Browser)".into(),
            "Finder (com.apple.finder)".into(),
        ];
        let matched = format_app_not_running("Brave", &running);
        assert!(matched.contains("Did you mean: Brave Browser (com.brave.Browser)?"));
        let unmatched = format_app_not_running("Nonexistent", &running);
        assert!(unmatched.contains(
            "Running regular apps: Brave Browser (com.brave.Browser), Finder (com.apple.finder)."
        ));
    }

    #[tokio::test]
    #[ignore = "Requires live macOS GUI desktop with Screen Recording permission"]
    async fn live_macos_capture_downscale_and_frontmost_probe() {
        let front = crate::macos_native::frontmost_app().expect("frontmost app");
        let env = HostDesktopEnvironment::with_target_options(
            Path::new("/tmp"),
            false,
            Some(front.name.clone()),
            true,
            true,
            None,
            None,
        );
        let obs = env
            .capture_observation()
            .await
            .expect("live capture_observation");
        assert!(
            obs.width.max(obs.height) <= 1280,
            "expected downscaled <= 1280, got {}x{}",
            obs.width,
            obs.height
        );
        assert!(
            obs.screenshot_png.len() < 4_000_000,
            "expected PNG < 4MB, got {} bytes",
            obs.screenshot_png.len()
        );
        println!(
            "LIVE CAPTURE ({}): {}x{}px, {} bytes PNG",
            front.name,
            obs.width,
            obs.height,
            obs.screenshot_png.len(),
        );
    }
}
