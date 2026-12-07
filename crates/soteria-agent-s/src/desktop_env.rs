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

    pub fn encode_png(&self) -> Vec<u8> {
        let row_bytes = (self.width as usize) * 4;
        let mut raw = Vec::with_capacity((row_bytes + 1) * (self.height as usize));
        for y in 0..self.height as usize {
            raw.push(0); // filter type None
            raw.extend_from_slice(&self.data[y * row_bytes..(y + 1) * row_bytes]);
        }
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::fast());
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

/// Real host OS environment (macOS `screencapture`/`osascript`/Python PIL/PyAutoGUI or Linux `scrot`/`xdotool`)
/// strictly bounded to `workspace_root` for CodeAgent scripts and guarded by `TrustMode::Trusted`.
pub struct HostDesktopEnvironment {
    pub workspace_root: PathBuf,
    pub platform: String,
    pub screen_width: u32,
    pub screen_height: u32,
    pub enable_code_agent: bool,
}

impl HostDesktopEnvironment {
    pub fn probe(workspace_root: &Path, enable_code_agent: bool) -> Self {
        let platform = match std::env::consts::OS {
            "macos" => "darwin",
            other => other,
        }
        .to_string();
        Self {
            workspace_root: workspace_root.to_path_buf(),
            platform,
            screen_width: 1920,
            screen_height: 1080,
            enable_code_agent,
        }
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
    async fn capture_observation(&self) -> Result<Observation, String> {
        let tmp = std::env::temp_dir().join(format!("soteria-screen-{}.png", uuid::Uuid::new_v4()));
        let status = if cfg!(target_os = "macos") {
            Command::new("screencapture")
                .env_clear()
                .envs(child_environment())
                .args(["-x", "-t", "png"])
                .arg(&tmp)
                .status()
                .await
                .map_err(|e| format!("screencapture failed: {e}"))?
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
        Ok(Observation {
            screenshot_png: bytes,
            width: decoded.width,
            height: decoded.height,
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
            GroundedCommand::Open { target } | GroundedCommand::SwitchApp { app_code: target } => {
                if cfg!(target_os = "macos") {
                    let st = Command::new("open")
                        .env_clear()
                        .envs(child_environment())
                        .args(["-a", target])
                        .status()
                        .await
                        .map_err(|e| e.to_string())?;
                    if st.success() {
                        return Ok(format!("Opened `{target}` via macOS `open -a`"));
                    }
                }
                Err(format!(
                    "Host GUI launcher failed or unsupported on {} for `{target}`",
                    self.platform
                ))
            }
            _ => {
                // Delegate mouse/keyboard actions via Python `pyautogui` ONLY if explicitly installed;
                // parameters are serialized safely as JSON into argv rather than interpolated with eval().
                let payload = serde_json::to_string(cmd).map_err(|e| e.to_string())?;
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
    if cmd.get("overwrite"): pyautogui.hotkey("command" if sys.platform=="darwin" else "ctrl", "a"); pyautogui.press("backspace")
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
                    Ok(cmd.summary())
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
        match tokio::time::timeout(
            std::time::Duration::from_secs(30),
            Command::new("python3")
                .current_dir(&self.workspace_root)
                .env_clear()
                .envs(child_environment())
                .args(["-c", code])
                .output(),
        )
        .await
        {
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
        match tokio::time::timeout(
            std::time::Duration::from_secs(timeout_secs.clamp(1, 60)),
            Command::new("/bin/bash")
                .current_dir(&self.workspace_root)
                .env_clear()
                .envs(child_environment())
                .args(["-lc", code])
                .output(),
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
    }
}
