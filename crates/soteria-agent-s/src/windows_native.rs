//! Windows native Win32 computer-use primitives (`SendInput`, `EnumWindows`, `GetForegroundWindow`,
//! `ShellExecuteW`, `BitBlt` primary display capture) matching `macos_native.rs` semantics.
//!
//! Pure helpers (`windows_vk_and_modifiers`, `normalized_to_screen_point`) compile and are
//! unit-tested on all platforms; Win32 FFI calls compile strictly on `target_os = "windows"`.

use crate::macos_native::{
    CLICK_GLIDE_DURATION_MS, CLICK_GLIDE_STEPS, CLICK_HOVER_SETTLE_MS, CLICK_INTER_CLICK_GAP_MS,
    CLICK_PRESS_HOLD_MS,
};
#[cfg(target_os = "windows")]
use crate::macos_native::{FrontmostAppInfo, TargetWindowInfo, WindowDiscoveryResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowsKeyChord {
    pub vk: u16,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
}

/// Converts normalized `0..1000` coordinates into virtual-screen physical pixel coordinates.
pub fn normalized_to_screen_point(
    nx: f64,
    ny: f64,
    origin_x: i32,
    origin_y: i32,
    width: i32,
    height: i32,
) -> (i32, i32) {
    let cu = nx.clamp(0.0, 1000.0) / 1000.0;
    let cv = ny.clamp(0.0, 1000.0) / 1000.0;
    let max_x = origin_x.saturating_add(width.max(1) - 1);
    let max_y = origin_y.saturating_add(height.max(1) - 1);
    let x = (origin_x as f64 + cu * (width.max(1) as f64)).round() as i32;
    let y = (origin_y as f64 + cv * (height.max(1) as f64)).round() as i32;
    (x.clamp(origin_x, max_x), y.clamp(origin_y, max_y))
}

/// Maps key chord strings (`["ctrl", "shift", "p"]`, `["cmd", "c"]`, `["return"]`, etc.)
/// to Win32 virtual-key codes (`VK_*`) and modifier flags.
pub fn windows_vk_and_modifiers(parts: &[String]) -> Option<WindowsKeyChord> {
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    let mut win = false;
    let mut primary: Option<u16> = None;

    for raw in parts {
        let tok = raw.trim().to_ascii_lowercase();
        match tok.as_str() {
            "ctrl" | "control" => ctrl = true,
            "alt" | "option" | "opt" => alt = true,
            "shift" => shift = true,
            "win" | "windows" | "super" | "meta" | "cmd" | "command" => {
                // Map macOS-style "cmd" to Ctrl unless explicitly requesting the Windows key.
                if tok == "cmd" || tok == "command" {
                    ctrl = true;
                } else {
                    win = true;
                }
            }
            "return" | "enter" => primary = Some(0x0D),
            "tab" => primary = Some(0x09),
            "escape" | "esc" => primary = Some(0x1B),
            "space" | " " => primary = Some(0x20),
            "backspace" | "delete" | "del" => {
                primary = Some(if tok == "del" { 0x2E } else { 0x08 })
            }
            "up" | "arrowup" => primary = Some(0x26),
            "down" | "arrowdown" => primary = Some(0x28),
            "left" | "arrowleft" => primary = Some(0x25),
            "right" | "arrowright" => primary = Some(0x27),
            "home" => primary = Some(0x24),
            "end" => primary = Some(0x23),
            "pageup" | "pgup" => primary = Some(0x21),
            "pagedown" | "pgdn" => primary = Some(0x22),
            s if s.starts_with('f') && s.len() >= 2 => {
                if let Ok(n) = s[1..].parse::<u16>()
                    && (1..=12).contains(&n)
                {
                    primary = Some(0x70 + (n - 1));
                }
            }
            s if s.len() == 1 => {
                let b = s.as_bytes()[0];
                if b.is_ascii_alphanumeric() {
                    primary = Some(b.to_ascii_uppercase() as u16);
                } else {
                    let oem = match b {
                        b'-' | b'_' => Some(0xBD),
                        b'=' | b'+' => Some(0xBB),
                        b'[' | b'{' => Some(0xDB),
                        b']' | b'}' => Some(0xDD),
                        b';' | b':' => Some(0xBA),
                        b'\'' | b'"' => Some(0xDE),
                        b',' | b'<' => Some(0xBC),
                        b'.' | b'>' => Some(0xBE),
                        b'/' | b'?' => Some(0xBF),
                        b'\\' | b'|' => Some(0xDC),
                        b'`' | b'~' => Some(0xC0),
                        _ => None,
                    };
                    if oem.is_some() {
                        primary = oem;
                    }
                }
            }
            _ => {}
        }
    }

    primary.map(|vk| WindowsKeyChord {
        vk,
        ctrl,
        alt,
        shift,
        win,
    })
}

/// Primary click/glide physics constants re-exported for parity with macOS Wingman.
pub const WIN_CLICK_GLIDE_MS: u64 = CLICK_GLIDE_DURATION_MS;
pub const WIN_CLICK_GLIDE_STEPS: usize = CLICK_GLIDE_STEPS;
pub const WIN_CLICK_HOVER_SETTLE_MS: u64 = CLICK_HOVER_SETTLE_MS;
pub const WIN_CLICK_PRESS_HOLD_MS: u64 = CLICK_PRESS_HOLD_MS;
pub const WIN_CLICK_INTER_CLICK_GAP_MS: u64 = CLICK_INTER_CLICK_GAP_MS;

#[cfg(target_os = "windows")]
mod imp {
    use super::*;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::thread;
    use std::time::Duration;
    use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, POINT, RECT};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_KEYUP,
        KEYEVENTF_UNICODE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
        MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP,
        MOUSEEVENTF_WHEEL, MOUSEINPUT, SendInput, VK_CONTROL, VK_LWIN, VK_MENU, VK_SHIFT,
    };
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetCursorPos, GetForegroundWindow, GetWindowRect, GetWindowTextLengthW,
        GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, SW_RESTORE,
        SW_SHOWNORMAL, SetCursorPos, SetForegroundWindow, ShowWindow,
    };

    fn to_wide_null(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn process_name_for_pid(pid: u32) -> String {
        if pid == 0 {
            return String::new();
        }
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return String::new();
            }
            let mut buf = [0u16; 512];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len);
            windows_sys::Win32::Foundation::CloseHandle(handle);
            if ok == 0 || len == 0 {
                return String::new();
            }
            let full = String::from_utf16_lossy(&buf[..len as usize]);
            std::path::Path::new(&full)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(&full)
                .to_string()
        }
    }

    fn window_title(hwnd: HWND) -> String {
        unsafe {
            let len = GetWindowTextLengthW(hwnd);
            if len <= 0 {
                return String::new();
            }
            let mut buf = vec![0u16; len as usize + 1];
            let got = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
            if got <= 0 {
                return String::new();
            }
            String::from_utf16_lossy(&buf[..got as usize])
        }
    }

    pub fn frontmost_app() -> Option<FrontmostAppInfo> {
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.is_null() {
                return None;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, &mut pid);
            let name = process_name_for_pid(pid);
            let title = window_title(hwnd);
            Some(FrontmostAppInfo {
                pid: pid as i32,
                name: if name.is_empty() { title } else { name.clone() },
                bundle_id: name,
            })
        }
    }

    pub fn enumerate_windows() -> Vec<TargetWindowInfo> {
        unsafe extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
            unsafe {
                if IsWindowVisible(hwnd) == 0 {
                    return 1;
                }
                let mut rect = RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                };
                if GetWindowRect(hwnd, &mut rect) == 0 {
                    return 1;
                }
                let w = rect.right - rect.left;
                let h = rect.bottom - rect.top;
                if w < 48 || h < 36 {
                    return 1;
                }
                let mut pid = 0u32;
                GetWindowThreadProcessId(hwnd, &mut pid);
                let title = window_title(hwnd);
                let out = &mut *(lparam as *mut Vec<TargetWindowInfo>);
                out.push(TargetWindowInfo {
                    window_id: hwnd as usize as u32,
                    pid: pid as i32,
                    x: rect.left as f64,
                    y: rect.top as f64,
                    width: w as f64,
                    height: h as f64,
                    title,
                    on_screen: true,
                    standard_ax: true,
                    is_main: false,
                    minimized: IsIconic(hwnd) != 0,
                    host_app: false,
                });
                1
            }
        }
        let mut windows = Vec::new();
        unsafe {
            EnumWindows(Some(cb), &mut windows as *mut _ as LPARAM);
        }
        windows
    }

    pub fn find_window(app_query: &str) -> Option<TargetWindowInfo> {
        let q = app_query.trim().to_ascii_lowercase();
        let all = enumerate_windows();
        if q.is_empty() || q == "frontmost" || q == "desktop" {
            let fg = unsafe { GetForegroundWindow() } as usize as u32;
            return all
                .iter()
                .find(|w| w.window_id == fg)
                .cloned()
                .or_else(|| all.into_iter().next());
        }
        all.into_iter().find(|w| {
            let pname = process_name_for_pid(w.pid as u32).to_ascii_lowercase();
            pname.contains(&q) || w.title.to_ascii_lowercase().contains(&q)
        })
    }

    pub fn discover_windows(app_query: &str) -> WindowDiscoveryResult {
        if let Some(win) = find_window(app_query) {
            WindowDiscoveryResult::Found(win)
        } else {
            WindowDiscoveryResult::AppNotRunning {
                app: app_query.to_string(),
                agent_browser: false,
                running_apps: Vec::new(),
            }
        }
    }

    pub fn launch_target(target: &str) -> Result<(), String> {
        let trimmed = target.trim();
        if trimmed.is_empty() {
            return Err("Empty launch target".into());
        }
        let op = to_wide_null("open");
        let file = to_wide_null(trimmed);
        let rc = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                op.as_ptr(),
                file.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        if (rc as isize) <= 32 {
            return Err(format!(
                "ShellExecuteW failed for `{trimmed}` (code {})",
                rc as isize
            ));
        }
        Ok(())
    }

    fn send_mouse(flags: u32, mouse_data: u32) {
        let input = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: 0,
                    dy: 0,
                    mouseData: mouse_data,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        unsafe {
            SendInput(1, &input, std::mem::size_of::<INPUT>() as i32);
        }
    }

    fn glide_cursor(target_x: i32, target_y: i32) {
        let mut cur = POINT {
            x: target_x,
            y: target_y,
        };
        unsafe {
            let _ = GetCursorPos(&mut cur);
        }
        let steps = WIN_CLICK_GLIDE_STEPS.max(1);
        let sleep_each = Duration::from_millis((WIN_CLICK_GLIDE_MS / steps as u64).max(1));
        for i in 1..=steps {
            let t = i as f64 / steps as f64;
            let eased = 1.0 - (1.0 - t).powi(3);
            let x = (cur.x as f64 + (target_x - cur.x) as f64 * eased).round() as i32;
            let y = (cur.y as f64 + (target_y - cur.y) as f64 * eased).round() as i32;
            unsafe {
                SetCursorPos(x, y);
            }
            thread::sleep(sleep_each);
        }
    }

    pub fn click(hwnd: u32, x: f64, y: f64, clicks: i32, button: i32) -> Result<(), String> {
        if hwnd != 0 {
            let h = hwnd as usize as HWND;
            unsafe {
                if IsIconic(h) != 0 {
                    ShowWindow(h, SW_RESTORE);
                }
                SetForegroundWindow(h);
            }
        }
        glide_cursor(x.round() as i32, y.round() as i32);
        thread::sleep(Duration::from_millis(WIN_CLICK_HOVER_SETTLE_MS));
        let (down, up) = match button {
            1 => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
            2 => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
            _ => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
        };
        for c in 0..clicks.clamp(1, 3) {
            if c > 0 {
                thread::sleep(Duration::from_millis(WIN_CLICK_INTER_CLICK_GAP_MS));
            }
            send_mouse(down, 0);
            thread::sleep(Duration::from_millis(WIN_CLICK_PRESS_HOLD_MS));
            send_mouse(up, 0);
        }
        Ok(())
    }

    fn send_vk(vk: u16, key_up: bool) {
        let input = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: if key_up { KEYEVENTF_KEYUP } else { 0 },
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        unsafe {
            SendInput(1, &input, std::mem::size_of::<INPUT>() as i32);
        }
    }

    pub fn type_text(text: &str, press_enter: bool) -> Result<(), String> {
        let mut inputs = Vec::with_capacity(text.len() * 2 + 2);
        for code_unit in text.encode_utf16() {
            inputs.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: 0,
                        wScan: code_unit,
                        dwFlags: KEYEVENTF_UNICODE,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            });
            inputs.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: 0,
                        wScan: code_unit,
                        dwFlags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            });
        }
        if !inputs.is_empty() {
            unsafe {
                SendInput(
                    inputs.len() as u32,
                    inputs.as_ptr(),
                    std::mem::size_of::<INPUT>() as i32,
                );
            }
        }
        if press_enter {
            send_vk(0x0D, false);
            send_vk(0x0D, true);
        }
        Ok(())
    }

    pub fn send_chord(chord: WindowsKeyChord) -> Result<(), String> {
        if chord.ctrl {
            send_vk(VK_CONTROL, false);
        }
        if chord.alt {
            send_vk(VK_MENU, false);
        }
        if chord.shift {
            send_vk(VK_SHIFT, false);
        }
        if chord.win {
            send_vk(VK_LWIN, false);
        }
        send_vk(chord.vk, false);
        thread::sleep(Duration::from_millis(16));
        send_vk(chord.vk, true);
        if chord.win {
            send_vk(VK_LWIN, true);
        }
        if chord.shift {
            send_vk(VK_SHIFT, true);
        }
        if chord.alt {
            send_vk(VK_MENU, true);
        }
        if chord.ctrl {
            send_vk(VK_CONTROL, true);
        }
        Ok(())
    }

    pub fn scroll(x: f64, y: f64, dx: i32, dy: i32) -> Result<(), String> {
        unsafe {
            SetCursorPos(x.round() as i32, y.round() as i32);
        }
        if dy != 0 {
            send_mouse(MOUSEEVENTF_WHEEL, (dy * 120) as u32);
        }
        if dx != 0 {
            send_mouse(MOUSEEVENTF_HWHEEL, (dx * 120) as u32);
        }
        Ok(())
    }
}

#[cfg(target_os = "windows")]
pub use imp::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_windows_key_chords_and_normalizes_screen_coords() {
        let chord = windows_vk_and_modifiers(&["cmd".into(), "shift".into(), "p".into()]).unwrap();
        assert_eq!(chord.vk, b'P' as u16);
        assert!(chord.ctrl);
        assert!(chord.shift);
        assert!(!chord.alt);
        assert!(!chord.win);

        let f5 = windows_vk_and_modifiers(&["f5".into()]).unwrap();
        assert_eq!(f5.vk, 0x74);

        let (x, y) = normalized_to_screen_point(500.0, 500.0, -1920, 0, 1920, 1080);
        assert_eq!((x, y), (-960, 540));
    }
}
