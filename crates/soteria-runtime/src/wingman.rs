//! Standalone Wingman Desktop Coworker Flow Engine.
//!
//! Completely separate from chat sessions (`RuntimeSession` / SQLite `sessions`).
//! Provides an isolated, sub-second, ephemeral desktop perception-and-action loop
//! with zero coding-agent prompt overhead, zero persistent chat transcripts, and
//! direct native macOS cursor/input execution across all apps (including WebViews,
//! Catalyst, Electron, browsers, and custom canvases).

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use soteria_providers::{
    ProviderAdapter, ProviderChatRequest, ProviderError, ProviderImageInput, ProviderMessage,
    ProviderToolSpec, Reasoning, ReasoningCapability, ReasoningWireOverride, StreamChunk,
    ThinkTagFilter, ToolCallItem, normalize_tool_arguments,
};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::{Notify, mpsc};
use tokio_util::sync::CancellationToken;

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

const MAX_WINGMAN_STEPS: usize = 10;
const MAX_ROLLING_EXCHANGES: usize = 16;
const MAX_BATCH_ACTIONS: usize = 10;
const MAX_IDENTICAL_FAILURES: usize = 3;
const MAX_IDENTICAL_UNCHANGED_REPEATS: usize = 4;

const WINGMAN_SYSTEM_PROMPT: &str = "\
Coordinates:
- All `(x, y)` coordinates use a normalized `0..1000` grid over the full display frame: `(0, 0)` is top-left (including menu bar/notch) and `(1000, 1000)` is bottom-right.
- `current_cursor` and `last_click` in the screen header use the same `0..1000` grid. If a previous click landed slightly off, inspect the cursor position and correct in 1 step.

Decision Policy:
- Reuse the attached screenshot when sufficient; do not request redundant captures.
- Call `read_os_context()` when structured state is needed (selected text, active browser URL, running apps, focused-window Accessibility controls) instead of blind scrolling or OCR.
- Use `zoom_inspect(x, y)` when a target label or layout is uncertain.
- Use direct interaction (`click`, `type_text`, `hotkey`, `batch_actions`) when the target state is grounded.
- Use `run_os_script` (macOS `osascript` / Shortcuts only) for silent system operations (volume, mute, media play/pause, Dark Mode, battery, clipboard, System Settings pane, Shortcuts) without hijacking mouse or keyboard.
- Use `list_installed_apps(query)` / `focus_app(target)` (by name or bundle ID) instead of Dock or Spotlight clicks.

Behavior & Recovery:
1. Conversational & guidance Q&A:
   - Reply in 1-2 short, natural sentences with no filler or headings.
   - If the user asks \"where\", \"show me\", or \"point to\" an element on screen, call `point_at(x, y)` first and give a one-line reply without clicking.
2. Proactive diagnostics:
   - If the user reports the system is hanging, slow, freezing, lagging, hot, fan spinning, out of memory, low on disk, or crashing -> call `inspect_system_health()` first to inspect real CPU/RAM/processes, memory pressure, disk, battery, `Problem Reporter`, and recent crash logs. Name culprit processes, offer safe `quit_app(target)`, and optionally open Activity Monitor (macOS) or Task Manager (Windows) via `focus_app`.
3. Action execution & verification:
   - Popover/menu race rule: never re-click a dropdown, menu, or popover trigger twice in a row; call `wait(200)` or `zoom_inspect(x, y)` first so you do not toggle it shut.
   - Use `batch_actions` when multiple deterministic steps belong together. Long `type_text` payloads automatically paste via clipboard while preserving the user's previous clipboard.
   - Verify consequential or multi-step outcomes; skip redundant checks on low-risk single actions.
   - Never mention coordinates, accessibility trees, or internal tool mechanics.";

pub fn build_wingman_system_prompt_for_os(os: &str, user_memory_block: Option<&str>) -> String {
    use soteria_core::agent_foundation::{
        COMPACT_FOUNDATION_BLOCK, compose_prompt, format_agent_identity,
    };
    let is_windows = os.eq_ignore_ascii_case("windows");
    let platform_label = if is_windows { "Windows" } else { "macOS" };
    let identity = format_agent_identity(
        "Wingman",
        &format!("fast visual-motor desktop assistant on {platform_label}"),
        "live screen observation, direct GUI input, OS-native context/diagnostics, and concise spoken/overlay replies",
    );
    let platform_notes = if is_windows {
        "Platform specifics (Windows):\n\
- Monitor app targets: use `Task Manager` for live CPU/RAM inspection; use `.exe` or app display names in `list_installed_apps(query)` / `focus_app(target)`.\n\
- Shortcuts: use Windows chords (`ctrl+l`, `ctrl+c`, `ctrl+v`, `alt+tab`, `win+s`).\n\
- `run_os_script` is macOS-only (`osascript`/Shortcuts); on Windows use `inspect_system_health()`, `list_installed_apps()`, `focus_app()`, `quit_app()`, or direct GUI actions."
    } else {
        "Platform specifics (macOS):\n\
- Monitor app targets: use `Activity Monitor` for live CPU/RAM inspection; use app names or bundle IDs in `list_installed_apps(query)` / `focus_app(target)`.\n\
- Shortcuts: use macOS chords (`cmd+l`, `cmd+c`, `cmd+v`, `cmd+space`).\n\
- Use `run_os_script` (`osascript` / Shortcuts) for silent system operations (volume, mute, media play/pause, Dark Mode, battery, clipboard, System Settings pane, Shortcuts) without hijacking mouse or keyboard."
    };
    let mem = user_memory_block.filter(|b| !b.is_empty()).unwrap_or("");
    compose_prompt(&[
        &identity,
        COMPACT_FOUNDATION_BLOCK,
        WINGMAN_SYSTEM_PROMPT,
        platform_notes,
        mem,
    ])
}

fn build_wingman_system_prompt(user_memory_block: Option<&str>) -> String {
    build_wingman_system_prompt_for_os(std::env::consts::OS, user_memory_block)
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct WingmanActionRequest {
    pub action: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub x: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub y: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub button: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clicks: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub submit: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clear_first: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keys: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direction: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub amount: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dx: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dy: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// When `true`, `(x, y)` are normalized `0..1000` display coordinates mapped against `CGDisplayBounds`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub normalized: Option<bool>,
    /// When `true`, skip post-action screen capture (used for intermediate actions inside a batch).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skip_capture: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct WingmanActionResponse {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub app_used: Option<String>,
    #[serde(default)]
    pub screen_jpeg_base64: Option<String>,
    #[serde(default)]
    pub screen_summary: Option<String>,
    #[serde(default)]
    pub anchor_rect: Option<[f64; 4]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capture_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exec_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settle_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_reused: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub batched_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_kind: Option<String>,
}

/// Host-side Wingman desktop executor implemented by `Soteria.app` over UDS reverse-RPC.
pub trait HostWingmanBridge: Send + Sync {
    fn execute<'a>(
        &'a self,
        req: WingmanActionRequest,
    ) -> Pin<Box<dyn Future<Output = Result<WingmanActionResponse, String>> + Send + 'a>>;
}

static HOST_WINGMAN_BRIDGE: OnceLock<RwLock<Option<Arc<dyn HostWingmanBridge>>>> = OnceLock::new();

fn bridge_slot() -> &'static RwLock<Option<Arc<dyn HostWingmanBridge>>> {
    HOST_WINGMAN_BRIDGE.get_or_init(|| RwLock::new(None))
}

pub fn register_host_wingman_bridge(bridge: Option<Arc<dyn HostWingmanBridge>>) {
    if let Ok(mut guard) = bridge_slot().write() {
        *guard = bridge;
    }
}

pub fn active_host_wingman_bridge() -> Option<Arc<dyn HostWingmanBridge>> {
    bridge_slot().read().ok().and_then(|g| g.clone())
}

#[derive(Debug, Clone)]
pub struct WingmanTurnInput {
    pub flow_id: String,
    pub prompt: String,
    pub screen_jpeg_base64: Option<String>,
    pub screen_media_type: Option<String>,
    pub screen_summary: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum WingmanTaskPhase {
    #[default]
    Idle,
    Listening,
    Running,
    Paused,
    WaitingInput,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct WingmanTaskState {
    pub task_id: String,
    pub goal: String,
    pub phase: WingmanTaskPhase,
    pub current_step_label: String,
    pub completed_steps: Vec<String>,
    pub step_index: usize,
    pub started_at_ms: u64,
    pub last_action_at_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capture_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exec_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settle_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_reused: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub batched_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stuck_loop: Option<bool>,
}

/// Deterministic error categorization for Wingman tool & provider failures.
pub fn classify_wingman_error_message(msg: &str) -> &'static str {
    let lower = msg.to_ascii_lowercase();
    if lower.contains("cancelled") || lower.contains("canceled") || lower.contains("stopped") {
        "cancelled"
    } else if lower.contains("permission")
        || lower.contains("accessibility")
        || lower.contains("screen recording")
        || lower.contains("not permitted")
        || lower.contains("access denied")
        || lower.contains("tcc")
    {
        "permission_denied"
    } else if lower.contains("timed out") || lower.contains("timeout") {
        "timeout"
    } else if lower.contains("target changed")
        || lower.contains("stale view")
        || lower.contains("minimized")
        || lower.contains("hidden")
        || lower.contains("not running")
        || lower.contains("no open window")
    {
        "target_drift"
    } else if lower.contains("stuck") || lower.contains("retry loop") {
        "stuck_loop"
    } else if lower.contains("rate limit") {
        "rate_limit"
    } else if lower.contains("authentication") || lower.contains("api key") {
        "auth"
    } else if lower.contains("unconfigured") || lower.contains("no model provider") {
        "unconfigured"
    } else if lower.contains("missing ")
        || lower.contains("invalid ")
        || lower.contains("unsupported")
    {
        "invalid_input"
    } else if lower.contains("network")
        || lower.contains("transport")
        || lower.contains("connection")
        || lower.contains("dns")
    {
        "transport"
    } else {
        "unknown"
    }
}

fn classify_provider_error(err: &ProviderError) -> &'static str {
    match err {
        ProviderError::Cancelled => "cancelled",
        ProviderError::Unconfigured => "unconfigured",
        ProviderError::Authentication { .. } => "auth",
        ProviderError::RateLimit { .. } => "rate_limit",
        ProviderError::Transport(msg) => {
            if msg.to_ascii_lowercase().contains("timed out")
                || msg.to_ascii_lowercase().contains("timeout")
            {
                "timeout"
            } else {
                "transport"
            }
        }
        other => classify_wingman_error_message(&other.to_string()),
    }
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

fn screen_fingerprint(summary: Option<&str>, frame_b64: Option<&str>) -> Option<u64> {
    let sum = summary.map(str::trim).filter(|s| !s.is_empty());
    let frame = frame_b64.map(str::trim).filter(|s| !s.is_empty());
    if sum.is_none() && frame.is_none() {
        return None;
    }
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    if let Some(s) = sum {
        for &b in s.as_bytes() {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    if let Some(f) = frame {
        hash ^= fnv1a_64(f.as_bytes());
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    Some(hash)
}

fn is_valid_batch_sub_action(name: &str) -> bool {
    matches!(
        name,
        "click" | "double_click" | "type_text" | "hotkey" | "press_key" | "scroll" | "wait"
    )
}

fn is_mutating_loop_action(name: &str) -> bool {
    matches!(
        name,
        "click"
            | "double_click"
            | "type_text"
            | "hotkey"
            | "press_key"
            | "scroll"
            | "batch_actions"
    )
}

fn canonical_action_sig(name: &str, args: &Value) -> String {
    let bucket = |k: &str| -> String {
        args.get(k)
            .and_then(Value::as_f64)
            .map(|v| (((v / 5.0).round() * 5.0) as i64).to_string())
            .unwrap_or_default()
    };
    match name {
        "click" | "double_click" => format!(
            "{name}({},{},{})",
            bucket("x"),
            bucket("y"),
            args.get("button").and_then(Value::as_str).unwrap_or("left")
        ),
        "type_text" => format!(
            "type_text({},{},{:?},{})",
            bucket("x"),
            bucket("y"),
            args.get("text").and_then(Value::as_str).unwrap_or(""),
            args.get("submit").and_then(Value::as_bool).unwrap_or(false)
        ),
        "hotkey" | "press_key" => {
            let k = args
                .get("keys")
                .or_else(|| args.get("key"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_ascii_lowercase();
            format!("hotkey({k})")
        }
        "scroll" => format!(
            "scroll({},{},{},{})",
            bucket("x"),
            bucket("y"),
            args.get("dx").and_then(Value::as_i64).unwrap_or(0),
            args.get("dy").and_then(Value::as_i64).unwrap_or(0)
        ),
        "batch_actions" => {
            let parts: Vec<String> = args
                .get("actions")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .take(MAX_BATCH_ACTIONS)
                        .map(|item| {
                            let act = item.get("action").and_then(Value::as_str).unwrap_or("");
                            canonical_action_sig(act, item)
                        })
                        .collect()
                })
                .unwrap_or_default();
            format!("batch[{}]", parts.join("|"))
        }
        _ => format!("{name}:{args}"),
    }
}

/// Circuit breaker preventing Wingman from burning all step retries on identical
/// failing actions or identical actions that leave the screen unchanged.
#[derive(Debug, Default)]
struct LoopGuard {
    last_sig: String,
    consecutive_failures: usize,
    consecutive_unchanged: usize,
    last_screen_hash: Option<u64>,
}

impl LoopGuard {
    fn seed_screen(&mut self, hash: Option<u64>) {
        if hash.is_some() {
            self.last_screen_hash = hash;
        }
    }

    fn record(
        &mut self,
        action_name: &str,
        sig: String,
        ok: bool,
        screen_hash: Option<u64>,
        frame_reused: bool,
    ) -> Option<String> {
        let same_sig = !sig.is_empty() && sig == self.last_sig;
        if !ok {
            self.consecutive_failures = if same_sig {
                self.consecutive_failures + 1
            } else {
                1
            };
            self.consecutive_unchanged = 0;
            self.last_sig = sig;
            if let Some(h) = screen_hash {
                self.last_screen_hash = Some(h);
            }
            if self.consecutive_failures >= MAX_IDENTICAL_FAILURES {
                return Some(format!(
                    "Paused — {action_name} failed {MAX_IDENTICAL_FAILURES} times in a row. Check permissions or tell me another way."
                ));
            }
            return None;
        }

        self.consecutive_failures = 0;
        let unchanged = if is_mutating_loop_action(action_name) {
            match (screen_hash, self.last_screen_hash) {
                (Some(cur), Some(prev)) => frame_reused || cur == prev,
                _ => frame_reused,
            }
        } else {
            false
        };
        if let Some(h) = screen_hash {
            self.last_screen_hash = Some(h);
        }
        if !is_mutating_loop_action(action_name) {
            self.consecutive_unchanged = 0;
            self.last_sig = sig;
            return None;
        }
        if unchanged {
            self.consecutive_unchanged = if same_sig {
                self.consecutive_unchanged + 1
            } else {
                1
            };
        } else {
            self.consecutive_unchanged = 0;
        }
        self.last_sig = sig;
        if self.consecutive_unchanged >= MAX_IDENTICAL_UNCHANGED_REPEATS {
            return Some(format!(
                "Paused — screen didn't change after repeating {action_name} {MAX_IDENTICAL_UNCHANGED_REPEATS} times. Tell me how you'd like to proceed."
            ));
        }
        None
    }
}

impl WingmanTaskState {
    pub fn elapsed_secs(&self) -> u64 {
        if self.started_at_ms == 0 {
            return 0;
        }
        now_unix_ms().saturating_sub(self.started_at_ms) / 1000
    }

    pub fn format_status_summary(&self) -> String {
        let elapsed = self.elapsed_secs();
        let phase_str = match self.phase {
            WingmanTaskPhase::Idle => "Idle",
            WingmanTaskPhase::Listening => "Listening",
            WingmanTaskPhase::Running => "Working",
            WingmanTaskPhase::Paused => "Paused",
            WingmanTaskPhase::WaitingInput => "Waiting for input",
        };
        if self.goal.trim().is_empty() {
            return format!("{phase_str} — ready for your next instruction.");
        }
        let step_part = if self.current_step_label.trim().is_empty() {
            phase_str.to_string()
        } else {
            self.current_step_label.clone()
        };
        if self.completed_steps.is_empty() {
            format!("{step_part} ({elapsed}s) — Goal: {}", self.goal)
        } else {
            format!(
                "{step_part} ({} done, {elapsed}s) — Goal: {}",
                self.completed_steps.len(),
                self.goal
            )
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiveControlMsg {
    UserSteer { text: String, timestamp_ms: u64 },
}

/// Returns `true` when `prompt` is a pure conversational greeting or follow-up question
/// about what just happened (no desktop action or visual screen inspection needed), so
/// live Wingman can bypass screen capture/encoding and reply immediately from warm session history.
pub fn is_conversational_only_prompt(prompt: &str) -> bool {
    let lower = prompt
        .trim()
        .to_ascii_lowercase()
        .trim_matches(|c: char| matches!(c, '.' | '!' | '?' | ','))
        .trim()
        .to_string();
    if lower.is_empty() {
        return true;
    }

    // Any desktop/visual verb or screen-reference immediately disqualifies the fast path.
    const VISUAL_OR_ACTION_TOKENS: &[&str] = &[
        "click",
        "tap",
        "press",
        "type",
        "write",
        "open",
        "launch",
        "close",
        "switch",
        "scroll",
        "drag",
        "move",
        "search",
        "go to",
        "navigate",
        "tab",
        "window",
        "screen",
        "button",
        "menu",
        "icon",
        "dock",
        "cursor",
        "where",
        "show me",
        "point",
        "look",
        "see",
        "read",
        "chrome",
        "safari",
        "brave",
        "finder",
        "terminal",
        "notes",
        "slack",
        "code",
        "app",
        "page",
        "site",
        "url",
        "http",
        ".com",
        ".in",
        ".org",
        "error",
        "this",
        "that button",
    ];
    for kw in VISUAL_OR_ACTION_TOKENS {
        if lower.contains(kw) {
            return false;
        }
    }

    matches!(
        lower.as_str(),
        "hi" | "hello"
            | "hey"
            | "hey wingman"
            | "hi wingman"
            | "thanks"
            | "thank you"
            | "good morning"
            | "good afternoon"
            | "good evening"
            | "how are you"
            | "who are you"
            | "what can you do"
            | "what did you just do"
            | "what did you do"
            | "why did you do that"
            | "did that work"
            | "are you done"
            | "tell me what you did"
    ) || lower.starts_with("what did you ")
        || lower.starts_with("why did you ")
        || lower.starts_with("can you explain what you ")
        || lower.starts_with("thanks ")
        || lower.starts_with("thank you ")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveInputIntent {
    Ignore,
    Stop,
    Pause,
    Resume,
    StatusQuery,
    SideQuestion,
    Steer,
}

/// Deterministic, zero-LLM classifier for utterances spoken/typed while Wingman is working.
/// Detects common Whisper/STT hallucinations triggered by ambient noise, coughs, or silence.
pub fn is_ambient_hallucination(raw: &str) -> bool {
    let lower = raw
        .trim()
        .to_ascii_lowercase()
        .trim_matches(|c: char| matches!(c, '.' | '!' | '?' | ',' | '-' | '_' | ' '))
        .to_string();
    if lower.is_empty() {
        return true;
    }
    if (lower.starts_with('[') && lower.ends_with(']'))
        || (lower.starts_with('(') && lower.ends_with(')'))
        || lower.starts_with("♪")
    {
        return true;
    }
    matches!(
        lower.as_str(),
        "you"
            | "bye"
            | "bye bye"
            | "goodbye"
            | "thank you"
            | "thanks"
            | "thank you for watching"
            | "thanks for watching"
            | "thank you so much for watching"
            | "please subscribe"
            | "subtitles by the amara.org community"
            | "transcribed by"
            | "blank audio"
            | "silence"
            | "cough"
            | "coughing"
            | "sigh"
            | "laughter"
            | "applause"
            | "music"
    )
}

/// Returns `true` when speech appears genuinely directed at Wingman rather than casual
/// background / side-conversation with someone else in the room.
pub fn is_likely_addressed_to_wingman(raw: &str) -> bool {
    let normalized = raw.trim().to_ascii_lowercase();
    if normalized.is_empty() {
        return false;
    }
    // Explicit wake / address cues always win.
    if normalized.contains("wingman")
        || normalized.contains("soteria")
        || normalized.starts_with("hey ai")
        || normalized.starts_with("hey assistant")
        || normalized.starts_with("ok assistant")
    {
        return true;
    }
    // Clear casual third-party side-conversation cues are never directed at Wingman.
    const SIDE_CHAT_PREFIXES: &[&str] = &[
        "hey bro",
        "hey man",
        "hey dude",
        "hey guys",
        "hey buddy",
        "hey babe",
        "hey mom",
        "hey dad",
        "yo bro",
        "yo man",
        "yo dude",
        "bro ",
        "dude ",
        "tell him",
        "tell her",
        "tell them",
        "call me",
        "i'll be there",
        "want coffee",
        "grab lunch",
        "grab dinner",
        "did you eat",
        "one sec bro",
    ];
    if SIDE_CHAT_PREFIXES.iter().any(|p| normalized.starts_with(p)) {
        return false;
    }
    // Clear computer/task-control cues indicate directed speech.
    const TASK_DIRECTED_CUES: &[&str] = &[
        "no,",
        "no ",
        "actually",
        "instead",
        "skip",
        "use ",
        "click ",
        "open ",
        "type ",
        "search ",
        "go to ",
        "switch ",
        "close ",
        "press ",
        "scroll ",
        "check ",
        "inspect ",
        "quit ",
        "focus ",
        "move ",
        "drag ",
        "run ",
        "fix ",
        "try ",
        "don't ",
        "dont ",
        "change ",
        "set ",
        "turn ",
        "mute",
        "unmute",
        "volume",
        "dark mode",
        "tab",
        "window",
        "browser",
        "chrome",
        "safari",
        "brave",
        "finder",
        "terminal",
        "activity monitor",
        "task manager",
    ];
    if TASK_DIRECTED_CUES
        .iter()
        .any(|c| normalized.starts_with(c) || normalized.contains(c))
    {
        return true;
    }
    false
}

pub fn classify_live_input_with_context(raw: &str, task_active: bool) -> LiveInputIntent {
    if is_ambient_hallucination(raw) {
        return LiveInputIntent::Ignore;
    }
    let intent = classify_live_input(raw);
    if task_active
        && matches!(intent, LiveInputIntent::Steer)
        && !is_likely_addressed_to_wingman(raw)
    {
        return LiveInputIntent::Ignore;
    }
    intent
}

pub fn classify_live_input(raw: &str) -> LiveInputIntent {
    let normalized = raw
        .trim()
        .to_ascii_lowercase()
        .trim_matches(|c: char| matches!(c, '.' | '!' | ',' | ';'))
        .trim()
        .to_string();
    let without_q = normalized.trim_end_matches('?').trim();

    if without_q.is_empty()
        || matches!(
            without_q,
            "yeah"
                | "yes"
                | "yep"
                | "yup"
                | "ok"
                | "okay"
                | "uh"
                | "um"
                | "umm"
                | "hmm"
                | "hm"
                | "mhm"
                | "uh-huh"
                | "nice"
                | "cool"
                | "alright"
                | "all right"
                | "right"
        )
    {
        return LiveInputIntent::Ignore;
    }

    if matches!(
        without_q,
        "stop"
            | "cancel"
            | "abort"
            | "stop that"
            | "stop it"
            | "never mind"
            | "nevermind"
            | "halt"
            | "quit"
            | "stop working"
            | "cancel that"
    ) {
        return LiveInputIntent::Stop;
    }

    if matches!(
        without_q,
        "wait" | "pause" | "hold on" | "hang on" | "wait a second" | "hold up" | "one second"
    ) {
        return LiveInputIntent::Pause;
    }

    if matches!(
        without_q,
        "resume" | "continue" | "go ahead" | "keep going" | "unpause" | "proceed" | "carry on"
    ) {
        return LiveInputIntent::Resume;
    }

    if matches!(
        without_q,
        "status"
            | "update"
            | "progress"
            | "what's the update"
            | "whats the update"
            | "what is the update"
            | "what are you doing"
            | "how far along"
            | "how far along are you"
            | "what's happening"
            | "whats happening"
            | "where are you at"
            | "how's it going"
            | "hows it going"
    ) || without_q.contains("what's the update")
        || without_q.contains("whats the update")
        || without_q.contains("how far along")
        || without_q.contains("what are you doing")
    {
        return LiveInputIntent::StatusQuery;
    }

    let is_imperative_steer = normalized.starts_with("no,")
        || normalized.starts_with("no ")
        || normalized.starts_with("actually")
        || normalized.starts_with("instead")
        || normalized.starts_with("skip")
        || normalized.starts_with("use ")
        || normalized.starts_with("click ")
        || normalized.starts_with("open ")
        || normalized.starts_with("type ")
        || normalized.starts_with("search ")
        || normalized.starts_with("go to ");

    if !is_imperative_steer
        && (normalized.starts_with("where's ")
            || normalized.starts_with("where is ")
            || normalized.starts_with("show me ")
            || normalized.starts_with("point to ")
            || normalized.starts_with("what does ")
            || normalized.starts_with("what is ")
            || normalized.starts_with("what's ")
            || normalized.starts_with("why is ")
            || normalized.starts_with("why does ")
            || normalized.ends_with('?'))
    {
        return LiveInputIntent::SideQuestion;
    }

    LiveInputIntent::Steer
}

#[derive(Debug, Clone)]
pub enum LiveInputOutcome {
    Ignored,
    Stopped {
        state: WingmanTaskState,
    },
    Paused {
        state: WingmanTaskState,
    },
    Resumed {
        state: WingmanTaskState,
    },
    StatusReport {
        summary: String,
        state: WingmanTaskState,
    },
    Steered {
        text: String,
        ack: String,
        state: WingmanTaskState,
    },
    SideQuestion {
        text: String,
        state: WingmanTaskState,
    },
    StartNewTurn {
        text: String,
    },
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WingmanStreamEvent {
    TextDelta {
        flow_id: String,
        delta: String,
    },
    ActionExecuted {
        flow_id: String,
        summary: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        app_used: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        anchor_rect: Option<[f64; 4]>,
    },
    StatusTick {
        flow_id: String,
        state: WingmanTaskState,
    },
    StatusReport {
        flow_id: String,
        summary: String,
        state: WingmanTaskState,
    },
    SteerAck {
        flow_id: String,
        text: String,
        message: String,
    },
    Completed {
        flow_id: String,
        reply: String,
        actions: Vec<String>,
        apps_used: Vec<String>,
        cancelled: bool,
    },
}

#[derive(Debug, Clone)]
struct WingmanExchange {
    user: String,
    assistant: String,
}

#[derive(Debug, Clone)]
struct InFlightTurn {
    turn_seq: u64,
    flow_id: String,
    user: String,
    actions: Vec<String>,
}

#[derive(Default)]
struct WingmanFlowState {
    flow_id: String,
    next_turn_seq: u64,
    /// Byte-stable `<user_memory>` block captured once at flow start.
    user_memory_block: Option<String>,
    exchanges: Vec<WingmanExchange>,
    in_flight: Option<InFlightTurn>,
    active_cancel: Option<CancellationToken>,
    pause_flag: Arc<AtomicBool>,
    pause_notify: Arc<Notify>,
    steer_tx: Option<mpsc::UnboundedSender<LiveControlMsg>>,
}

impl WingmanFlowState {
    fn push_exchange(&mut self, user: String, assistant: String) {
        if assistant.is_empty() {
            return;
        }
        self.exchanges.push(WingmanExchange {
            user: user.chars().take(2_400).collect(),
            assistant: assistant.chars().take(2_400).collect(),
        });
        if self.exchanges.len() > MAX_ROLLING_EXCHANGES {
            let drain_count = self.exchanges.len() - MAX_ROLLING_EXCHANGES;
            self.exchanges.drain(0..drain_count);
        }
    }

    /// Flushes an interrupted in-flight turn from the same `flow_id` into `exchanges`
    /// so a mid-turn user redirect retains what was requested and what actions already ran.
    fn flush_interrupted_in_flight(&mut self, expected_flow_id: &str) {
        if let Some(prev) = self.in_flight.take()
            && prev.flow_id == expected_flow_id
        {
            let summary = if prev.actions.is_empty() {
                "[Interrupted before completing]".to_string()
            } else {
                format!(
                    "[Interrupted mid-task] Actions already taken: {}",
                    prev.actions.join("; ")
                )
            };
            self.push_exchange(prev.user, summary);
        }
    }
}

pub struct WingmanFlowEngine {
    inner: Mutex<WingmanFlowState>,
    task_state: Arc<RwLock<WingmanTaskState>>,
}

impl Default for WingmanFlowEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl WingmanFlowEngine {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(WingmanFlowState {
                flow_id: uuid::Uuid::new_v4().to_string(),
                next_turn_seq: 0,
                user_memory_block: crate::memory::UserMemoryStore::open_default()
                    .format_prompt_block(),
                exchanges: Vec::new(),
                in_flight: None,
                active_cancel: None,
                pause_flag: Arc::new(AtomicBool::new(false)),
                pause_notify: Arc::new(Notify::new()),
                steer_tx: None,
            }),
            task_state: Arc::new(RwLock::new(WingmanTaskState::default())),
        }
    }

    pub fn task_state_handle(&self) -> Arc<RwLock<WingmanTaskState>> {
        Arc::clone(&self.task_state)
    }

    pub fn task_state_snapshot(&self) -> WingmanTaskState {
        self.task_state
            .read()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    fn update_task_state(&self, f: impl FnOnce(&mut WingmanTaskState)) -> WingmanTaskState {
        let mut guard = self.task_state.write().expect("wingman task_state rwlock");
        f(&mut guard);
        guard.clone()
    }

    /// Starts a brand-new standalone Wingman session, cancelling any running turn
    /// and wiping 100% of prior in-memory exchanges so old instructions never bleed over.
    pub fn start_new_flow(&self, requested_flow_id: Option<&str>) -> String {
        self.resume_or_start_session(requested_flow_id, true)
    }

    /// Resumes the existing continuous Wingman live session when `reset == false` and
    /// `requested_flow_id` matches the current session (or is omitted while a session is warm),
    /// preserving multi-turn history and keeping the system prompt + `<user_memory>` byte-stable.
    pub fn resume_or_start_session(&self, requested_flow_id: Option<&str>, reset: bool) -> String {
        let requested_trimmed = requested_flow_id.map(str::trim).filter(|s| !s.is_empty());
        {
            let guard = self.inner.lock().expect("wingman flow mutex");
            if !reset && !guard.flow_id.is_empty() {
                let same_session = requested_trimmed.is_none()
                    || requested_trimmed.is_some_and(|req| req == guard.flow_id);
                if same_session {
                    let fid = guard.flow_id.clone();
                    drop(guard);
                    let _ = self.update_task_state(|st| {
                        if st.phase == WingmanTaskPhase::Idle {
                            st.phase = WingmanTaskPhase::Listening;
                            st.current_step_label = "Listening".into();
                        }
                    });
                    return fid;
                }
            }
        }

        let memory_block = crate::memory::UserMemoryStore::open_default().format_prompt_block();
        let mut guard = self.inner.lock().expect("wingman flow mutex");
        if let Some(cancel) = guard.active_cancel.take() {
            cancel.cancel();
        }
        guard.pause_flag.store(false, Ordering::SeqCst);
        guard.pause_notify.notify_waiters();
        guard.steer_tx = None;
        guard.in_flight = None;
        guard.exchanges.clear();
        guard.user_memory_block = memory_block;
        let next_id = requested_trimmed
            .map(str::to_string)
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        guard.flow_id = next_id.clone();
        drop(guard);
        let _ = self.update_task_state(|st| {
            *st = WingmanTaskState {
                phase: WingmanTaskPhase::Listening,
                current_step_label: "Listening".into(),
                ..Default::default()
            };
        });
        next_id
    }

    /// Cancels the currently executing Wingman turn without closing the active flow.
    pub fn cancel_active_turn(&self) -> bool {
        let cancelled = {
            let mut guard = self.inner.lock().expect("wingman flow mutex");
            guard.pause_flag.store(false, Ordering::SeqCst);
            guard.pause_notify.notify_waiters();
            guard.steer_tx = None;
            if let Some(cancel) = guard.active_cancel.take() {
                cancel.cancel();
                let active_flow = guard.flow_id.clone();
                if !active_flow.is_empty() {
                    guard.flush_interrupted_in_flight(&active_flow);
                }
                true
            } else {
                false
            }
        };
        if cancelled {
            let _ = self.update_task_state(|st| {
                st.phase = WingmanTaskPhase::Idle;
                st.current_step_label = "Stopped".into();
            });
        }
        cancelled
    }

    /// Stops Wingman and wipes all ephemeral context from memory.
    pub fn stop_and_clear(&self) {
        {
            let mut guard = self.inner.lock().expect("wingman flow mutex");
            guard.pause_flag.store(false, Ordering::SeqCst);
            guard.pause_notify.notify_waiters();
            guard.steer_tx = None;
            if let Some(cancel) = guard.active_cancel.take() {
                cancel.cancel();
            }
            guard.in_flight = None;
            guard.exchanges.clear();
            guard.flow_id.clear();
        }
        let _ = self.update_task_state(|st| {
            *st = WingmanTaskState::default();
        });
    }

    /// Non-blocking full-duplex side-channel router (`wingman.live_input`).
    /// Classifies user utterances spoken/typed while a task is active into:
    /// 1) Fast-path deterministic interrupts (`stop`, `pause`, `resume`) — <50ms, zero LLM call
    /// 2) Live status queries (`"what's the update?"`) — reads `WingmanTaskState` without blocking worker
    /// 3) Mid-flight steering (`"use Brave instead"`) — enqueues `UserSteer` for the worker's next step
    /// 4) Quick side questions (`"where's the export button?"`) — routed concurrently without killing worker
    pub fn handle_live_input(&self, _flow_id: &str, raw_text: &str) -> LiveInputOutcome {
        let text = raw_text.trim().to_string();
        if text.is_empty() {
            return LiveInputOutcome::StatusReport {
                summary: self.task_state_snapshot().format_status_summary(),
                state: self.task_state_snapshot(),
            };
        }

        let is_active = {
            let guard = self.inner.lock().expect("wingman flow mutex");
            guard.active_cancel.is_some()
        };

        let intent = classify_live_input_with_context(&text, is_active);

        if !is_active {
            return match intent {
                LiveInputIntent::Ignore => LiveInputOutcome::Ignored,
                LiveInputIntent::StatusQuery => {
                    let st = self.task_state_snapshot();
                    LiveInputOutcome::StatusReport {
                        summary: st.format_status_summary(),
                        state: st,
                    }
                }
                LiveInputIntent::Stop => {
                    let st = self.update_task_state(|s| {
                        s.phase = WingmanTaskPhase::Idle;
                        s.current_step_label = "Stopped".into();
                    });
                    LiveInputOutcome::Stopped { state: st }
                }
                _ => LiveInputOutcome::StartNewTurn { text },
            };
        }

        match intent {
            LiveInputIntent::Ignore => LiveInputOutcome::Ignored,
            LiveInputIntent::Stop => {
                self.cancel_active_turn();
                LiveInputOutcome::Stopped {
                    state: self.task_state_snapshot(),
                }
            }
            LiveInputIntent::Pause => {
                {
                    let guard = self.inner.lock().expect("wingman flow mutex");
                    guard.pause_flag.store(true, Ordering::SeqCst);
                }
                let st = self.update_task_state(|s| {
                    s.phase = WingmanTaskPhase::Paused;
                    s.current_step_label = "Paused".into();
                });
                LiveInputOutcome::Paused { state: st }
            }
            LiveInputIntent::Resume => {
                {
                    let guard = self.inner.lock().expect("wingman flow mutex");
                    guard.pause_flag.store(false, Ordering::SeqCst);
                    guard.pause_notify.notify_waiters();
                }
                let st = self.update_task_state(|s| {
                    s.phase = WingmanTaskPhase::Running;
                    s.current_step_label = "Resuming…".into();
                });
                LiveInputOutcome::Resumed { state: st }
            }
            LiveInputIntent::StatusQuery => {
                let st = self.task_state_snapshot();
                LiveInputOutcome::StatusReport {
                    summary: st.format_status_summary(),
                    state: st,
                }
            }
            LiveInputIntent::SideQuestion => LiveInputOutcome::SideQuestion {
                text,
                state: self.task_state_snapshot(),
            },
            LiveInputIntent::Steer => {
                {
                    let guard = self.inner.lock().expect("wingman flow mutex");
                    if let Some(ref tx) = guard.steer_tx {
                        let _ = tx.send(LiveControlMsg::UserSteer {
                            text: text.clone(),
                            timestamp_ms: now_unix_ms(),
                        });
                    }
                    // If the worker was paused, automatically resume so the steer applies right away.
                    if guard.pause_flag.swap(false, Ordering::SeqCst) {
                        guard.pause_notify.notify_waiters();
                    }
                }
                let st = self.update_task_state(|s| {
                    if s.phase == WingmanTaskPhase::Paused {
                        s.phase = WingmanTaskPhase::Running;
                    }
                    let short: String = text.chars().take(48).collect();
                    s.current_step_label = format!("Adjusting: {short}");
                });
                LiveInputOutcome::Steered {
                    text,
                    ack: "Got it — adjusting…".into(),
                    state: st,
                }
            }
        }
    }

    /// Runs a concurrent, read-only side question against the latest screen snapshot and
    /// `WingmanTaskState` without cancelling, pausing, or mutating the active background worker.
    pub async fn run_side_question(
        &self,
        adapter: Arc<dyn ProviderAdapter>,
        model_override: Option<String>,
        input: WingmanTurnInput,
        on_event: impl Fn(WingmanStreamEvent) + Send + Sync + 'static,
    ) -> Result<String, String> {
        let prompt = input.prompt.trim().to_string();
        if prompt.is_empty() {
            return Err("Question cannot be empty".into());
        }
        let flow_id = if input.flow_id.trim().is_empty() {
            self.active_flow_id()
        } else {
            input.flow_id.clone()
        };
        let model = model_override
            .filter(|m| !m.trim().is_empty())
            .unwrap_or_else(|| adapter.model().to_string());
        let reasoning = fast_wingman_reasoning(adapter.as_ref(), &model);
        let side_tools: Vec<ProviderToolSpec> = wingman_tool_specs()
            .into_iter()
            .filter(|t| t.name == "point_at")
            .collect();
        let task_snapshot = self.task_state_snapshot();
        let system_prompt = soteria_core::agent_foundation::compose_prompt(&[
            &format!(
                "You are Wingman answering a quick read-only side question while a background desktop task continues uninterrupted.\n\
Active background task: {} (phase: {:?}, step: {}).\n\
Reply in 1-2 short natural sentences. If the user asks where something is on screen, call `point_at(x, y)` first. Never click, type, or disrupt the background task.",
                task_snapshot.goal, task_snapshot.phase, task_snapshot.current_step_label
            ),
            soteria_core::agent_foundation::COMPACT_SAFETY_BLOCK,
        ]);
        let mut messages = vec![ProviderMessage::System {
            content: system_prompt,
        }];
        let user_text = match input
            .screen_summary
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(summary) => format!("[Live Mac Screen Snapshot]\n{summary}\n\n[User]\n{prompt}"),
            None => prompt.clone(),
        };
        if let Some(b64) = input
            .screen_jpeg_base64
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() <= 10 * 1024 * 1024)
        {
            messages.push(ProviderMessage::UserMultimodal {
                content: user_text,
                images: vec![ProviderImageInput {
                    media_type: input
                        .screen_media_type
                        .unwrap_or_else(|| "image/jpeg".into()),
                    base64_data: b64.to_string(),
                    detail: Some("auto".into()),
                }],
                put_text_last: false,
            });
        } else {
            messages.push(ProviderMessage::User { content: user_text });
        }

        let cancel = CancellationToken::new();
        let (step_text, tool_calls) = stream_single_step(
            adapter.as_ref(),
            &model,
            &messages,
            &side_tools,
            reasoning,
            &cancel,
            &flow_id,
            &on_event,
        )
        .await
        .map_err(|e| clean_user_facing_provider_error(&e))?;

        for tc in tool_calls {
            if tc.name == "point_at" {
                let args = match tc.arguments {
                    Value::String(ref raw) => normalize_tool_arguments(&tc.name, raw),
                    other => other,
                };
                let _ = execute_wingman_tool(&tc.name, &args, &cancel).await;
            }
        }
        Ok(sanitize_reply_text(&step_text))
    }

    pub fn active_flow_id(&self) -> String {
        self.inner
            .lock()
            .expect("wingman flow mutex")
            .flow_id
            .clone()
    }

    pub fn exchange_count(&self) -> usize {
        self.inner
            .lock()
            .expect("wingman flow mutex")
            .exchanges
            .len()
    }

    /// Runs a standalone Wingman turn directly against `adapter`.
    pub async fn run_turn(
        &self,
        adapter: Arc<dyn ProviderAdapter>,
        model_override: Option<String>,
        input: WingmanTurnInput,
        on_event: impl Fn(WingmanStreamEvent) + Send + Sync + 'static,
    ) -> Result<(), String> {
        let prompt = input.prompt.trim().to_string();
        if prompt.is_empty() {
            return Err("Prompt cannot be empty".into());
        }

        let (steer_tx, mut steer_rx) = mpsc::unbounded_channel::<LiveControlMsg>();
        let (
            flow_id,
            turn_seq,
            prior_exchanges,
            user_memory_block,
            cancel,
            pause_flag,
            pause_notify,
        ) = {
            let mut guard = self.inner.lock().expect("wingman flow mutex");
            if let Some(prev_cancel) = guard.active_cancel.take() {
                prev_cancel.cancel();
            }
            let incoming_id = input.flow_id.trim();
            if !incoming_id.is_empty() && incoming_id != guard.flow_id {
                guard.in_flight = None;
                guard.exchanges.clear();
                guard.flow_id = incoming_id.to_string();
                guard.user_memory_block =
                    crate::memory::UserMemoryStore::open_default().format_prompt_block();
            } else if guard.flow_id.is_empty() {
                guard.in_flight = None;
                guard.exchanges.clear();
                guard.flow_id = uuid::Uuid::new_v4().to_string();
                guard.user_memory_block =
                    crate::memory::UserMemoryStore::open_default().format_prompt_block();
            } else {
                // Same flow_id redirect: preserve the interrupted prompt & already-executed actions.
                let same_flow = guard.flow_id.clone();
                guard.flush_interrupted_in_flight(&same_flow);
            }
            guard.next_turn_seq = guard.next_turn_seq.wrapping_add(1);
            let seq = guard.next_turn_seq;
            let token = CancellationToken::new();
            guard.active_cancel = Some(token.clone());
            guard.steer_tx = Some(steer_tx);
            guard.pause_flag.store(false, Ordering::SeqCst);
            guard.pause_notify.notify_waiters();
            let pf = Arc::clone(&guard.pause_flag);
            let pn = Arc::clone(&guard.pause_notify);
            let prior = guard.exchanges.clone();
            let mem_block = guard.user_memory_block.clone();
            let fid = guard.flow_id.clone();
            guard.in_flight = Some(InFlightTurn {
                turn_seq: seq,
                flow_id: fid.clone(),
                user: prompt.clone(),
                actions: Vec::new(),
            });
            (fid, seq, prior, mem_block, token, pf, pn)
        };

        let task_id = format!("{flow_id}:{turn_seq}");
        let started_ms = now_unix_ms();
        let initial_state = self.update_task_state(|s| {
            s.task_id = task_id.clone();
            s.goal = prompt.clone();
            s.phase = WingmanTaskPhase::Running;
            s.current_step_label = "Thinking…".into();
            s.completed_steps.clear();
            s.step_index = 0;
            s.started_at_ms = started_ms;
            s.last_action_at_ms = started_ms;
            s.last_error = None;
            s.capture_ms = None;
            s.model_ms = None;
            s.exec_ms = None;
            s.settle_ms = None;
            s.frame_reused = None;
            s.batched_count = None;
            s.error_kind = None;
            s.stuck_loop = None;
        });
        on_event(WingmanStreamEvent::StatusTick {
            flow_id: flow_id.clone(),
            state: initial_state,
        });

        let model = model_override
            .filter(|m| !m.trim().is_empty())
            .unwrap_or_else(|| adapter.model().to_string());
        let reasoning = fast_wingman_reasoning(adapter.as_ref(), &model);
        let tools = wingman_tool_specs();

        let system_prompt = build_wingman_system_prompt(user_memory_block.as_deref());
        let mut messages: Vec<ProviderMessage> = Vec::with_capacity(14);
        messages.push(ProviderMessage::System {
            content: system_prompt,
        });

        for ex in &prior_exchanges {
            messages.push(ProviderMessage::User {
                content: ex.user.clone(),
            });
            if !ex.assistant.is_empty() {
                messages.push(ProviderMessage::Assistant {
                    content: Some(ex.assistant.clone()),
                    tool_calls: Vec::new(),
                });
            }
        }

        let conversational_fast_path = is_conversational_only_prompt(&prompt);
        let initial_user_text = if conversational_fast_path {
            prompt.clone()
        } else {
            match input
                .screen_summary
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(summary) => {
                    format!("[Live Mac Screen Snapshot]\n{summary}\n\n[User]\n{prompt}")
                }
                None => prompt.clone(),
            }
        };

        let mut allow_vision = !conversational_fast_path;
        let mut has_image_in_context = false;
        let initial_frame_b64 = input
            .screen_jpeg_base64
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() <= 10 * 1024 * 1024);
        let mut loop_guard = LoopGuard::default();
        if !conversational_fast_path {
            loop_guard.seed_screen(screen_fingerprint(
                input.screen_summary.as_deref(),
                initial_frame_b64,
            ));
        }
        if allow_vision && let Some(b64) = initial_frame_b64 {
            let mime = input
                .screen_media_type
                .as_deref()
                .filter(|m| !m.trim().is_empty())
                .unwrap_or("image/jpeg")
                .to_string();
            messages.push(ProviderMessage::UserMultimodal {
                content: initial_user_text.clone(),
                images: vec![ProviderImageInput {
                    media_type: mime,
                    base64_data: b64.to_string(),
                    detail: Some("auto".into()),
                }],
                put_text_last: false,
            });
            has_image_in_context = true;
        } else {
            messages.push(ProviderMessage::User {
                content: initial_user_text.clone(),
            });
        }

        let mut actions_recorded: Vec<String> = Vec::new();
        let mut apps_used: Vec<String> = Vec::new();
        let mut final_reply = String::new();
        let mut stuck_loop_tripped = false;

        for step in 0..MAX_WINGMAN_STEPS {
            if cancel.is_cancelled() {
                break;
            }
            if !wait_if_paused(&pause_flag, &pause_notify, &cancel).await {
                break;
            }
            if drain_steer_messages(&mut steer_rx, &mut messages) > 0 {
                let tick = self.update_task_state(|s| {
                    s.phase = WingmanTaskPhase::Running;
                    s.current_step_label = "Adjusting plan…".into();
                });
                on_event(WingmanStreamEvent::StatusTick {
                    flow_id: flow_id.clone(),
                    state: tick,
                });
            }

            let model_started = std::time::Instant::now();
            let step_result = stream_single_step(
                adapter.as_ref(),
                &model,
                &messages,
                &tools,
                reasoning,
                &cancel,
                &flow_id,
                &on_event,
            )
            .await;
            let model_ms = model_started.elapsed().as_millis() as u64;
            let model_tick = self.update_task_state(|s| {
                s.model_ms = Some(model_ms);
            });
            on_event(WingmanStreamEvent::StatusTick {
                flow_id: flow_id.clone(),
                state: model_tick,
            });

            let (step_text, tool_calls) = match step_result {
                Ok(out) => out,
                Err(ProviderError::Cancelled) => break,
                Err(err) if step == 0 && allow_vision && is_vision_unsupported_error(&err) => {
                    // Automatic graceful fallback for text-only models: strip image and retry once using window/AX coordinates.
                    allow_vision = false;
                    has_image_in_context = false;
                    strip_all_images(&mut messages);
                    let retry_started = std::time::Instant::now();
                    let retry_res = stream_single_step(
                        adapter.as_ref(),
                        &model,
                        &messages,
                        &tools,
                        reasoning,
                        &cancel,
                        &flow_id,
                        &on_event,
                    )
                    .await;
                    let retry_ms = retry_started.elapsed().as_millis() as u64;
                    let _ = self.update_task_state(|s| {
                        s.model_ms = Some(retry_ms);
                    });
                    match retry_res {
                        Ok(out) => out,
                        Err(ProviderError::Cancelled) => break,
                        Err(e) => {
                            let err_kind = classify_provider_error(&e);
                            let err_msg = clean_user_facing_provider_error(&e);
                            self.finish_turn_cleanup(
                                &flow_id,
                                turn_seq,
                                Some(err_msg.clone()),
                                Some(err_kind.to_string()),
                            );
                            return Err(err_msg);
                        }
                    }
                }
                Err(err) => {
                    let err_kind = classify_provider_error(&err);
                    let err_msg = clean_user_facing_provider_error(&err);
                    self.finish_turn_cleanup(
                        &flow_id,
                        turn_seq,
                        Some(err_msg.clone()),
                        Some(err_kind.to_string()),
                    );
                    return Err(err_msg);
                }
            };

            let trimmed_step_text = sanitize_reply_text(&step_text);
            if !trimmed_step_text.is_empty() {
                if !final_reply.is_empty() && !final_reply.ends_with(' ') {
                    final_reply.push(' ');
                }
                final_reply.push_str(&trimmed_step_text);
            }

            if tool_calls.is_empty() || cancel.is_cancelled() {
                break;
            }

            messages.push(ProviderMessage::Assistant {
                content: (!trimmed_step_text.is_empty()).then_some(trimmed_step_text),
                tool_calls: tool_calls.clone(),
            });

            let mut latest_post_frame: Option<String> = None;
            let mut latest_post_summary: Option<String> = None;
            let mut latest_frame_reused = false;
            let mut steered_mid_batch = false;

            for tc in tool_calls {
                if cancel.is_cancelled() {
                    break;
                }
                if !wait_if_paused(&pause_flag, &pause_notify, &cancel).await {
                    break;
                }
                if drain_steer_messages(&mut steer_rx, &mut messages) > 0 {
                    // User steered before this tool call was committed — record a skipped
                    // tool response so the conversation stays well-formed and replan immediately.
                    messages.push(ProviderMessage::Tool {
                        tool_call_id: tc.id,
                        name: tc.name,
                        content: json!({
                            "ok": false,
                            "skipped": true,
                            "note": "Skipped because user sent live steering instructions."
                        })
                        .to_string(),
                        is_error: false,
                    });
                    steered_mid_batch = true;
                    continue;
                }
                if steered_mid_batch {
                    messages.push(ProviderMessage::Tool {
                        tool_call_id: tc.id,
                        name: tc.name,
                        content: json!({
                            "ok": false,
                            "skipped": true,
                            "note": "Skipped to apply live user steering."
                        })
                        .to_string(),
                        is_error: false,
                    });
                    continue;
                }

                let args = match tc.arguments {
                    Value::String(ref raw) => normalize_tool_arguments(&tc.name, raw),
                    other => other,
                };

                // Support batched visual-motor action arrays in a single model turn while
                // draining cancel / pause / UserSteer between EVERY single action (<50ms).
                if tc.name == "batch_actions" {
                    let batch = args
                        .get("actions")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    let batch_sig = canonical_action_sig(&tc.name, &args);
                    let capped_len = batch.len().min(MAX_BATCH_ACTIONS);
                    let mut batch_summaries: Vec<String> = Vec::new();
                    let mut batch_ok = true;
                    let mut batch_aborted_reason: Option<&str> = None;
                    let mut batch_error_kind: Option<&'static str> = None;
                    let mut batch_exec_ms: u64 = 0;
                    let mut batch_capture_ms: Option<u64> = None;
                    let mut batch_settle_ms: Option<u64> = None;
                    let mut batch_frame_reused = false;
                    let mut batch_executed: usize = 0;

                    if batch.len() > MAX_BATCH_ACTIONS {
                        batch_ok = false;
                        batch_error_kind = Some("invalid_input");
                        batch_summaries.push(format!(
                            "Batch truncated to max {MAX_BATCH_ACTIONS} actions"
                        ));
                    }

                    for (idx, item) in batch.iter().take(capped_len).enumerate() {
                        if cancel.is_cancelled() {
                            batch_aborted_reason = Some("cancelled");
                            batch_error_kind = Some("cancelled");
                            break;
                        }
                        if !wait_if_paused(&pause_flag, &pause_notify, &cancel).await {
                            batch_aborted_reason = Some("cancelled");
                            batch_error_kind = Some("cancelled");
                            break;
                        }
                        if drain_steer_messages(&mut steer_rx, &mut messages) > 0 {
                            steered_mid_batch = true;
                            batch_aborted_reason = Some("steered");
                            break;
                        }

                        let sub_action = item
                            .get("action")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .trim();
                        if sub_action.is_empty() {
                            continue;
                        }
                        if !is_valid_batch_sub_action(sub_action) {
                            batch_ok = false;
                            batch_error_kind = Some("invalid_input");
                            batch_aborted_reason = Some("invalid_action");
                            batch_summaries.push(format!("Unsupported batch action: {sub_action}"));
                            break;
                        }
                        let mut sub_args = item.clone();
                        if let Some(obj) = sub_args.as_object_mut() {
                            obj.insert(
                                "skip_capture".to_string(),
                                Value::Bool(idx + 1 < capped_len),
                            );
                        }
                        let pre_label = step_label_for_tool(sub_action, &sub_args);
                        let pre_tick = self.update_task_state(|s| {
                            s.phase = WingmanTaskPhase::Running;
                            s.current_step_label = pre_label;
                        });
                        on_event(WingmanStreamEvent::StatusTick {
                            flow_id: flow_id.clone(),
                            state: pre_tick,
                        });

                        let sub_started = std::time::Instant::now();
                        match execute_wingman_tool(sub_action, &sub_args, &cancel).await {
                            Ok(resp) => {
                                let sub_elapsed = sub_started.elapsed().as_millis() as u64;
                                batch_exec_ms = batch_exec_ms
                                    .saturating_add(resp.exec_ms.unwrap_or(sub_elapsed));
                                if resp.capture_ms.is_some() {
                                    batch_capture_ms = resp.capture_ms;
                                }
                                if resp.settle_ms.is_some() {
                                    batch_settle_ms = resp.settle_ms;
                                }
                                if let Some(reused) = resp.frame_reused {
                                    batch_frame_reused = reused;
                                }
                                batch_executed = batch_executed.saturating_add(1);
                                if !resp.ok {
                                    batch_ok = false;
                                    let kind = resp
                                        .error_kind
                                        .as_deref()
                                        .map(classify_wingman_error_message)
                                        .unwrap_or_else(|| {
                                            classify_wingman_error_message(&resp.summary)
                                        });
                                    batch_error_kind = Some(kind);
                                }
                                if let Some(ref app) = resp.app_used {
                                    let clean_app = app.trim();
                                    if !clean_app.is_empty()
                                        && !apps_used
                                            .iter()
                                            .any(|a| a.eq_ignore_ascii_case(clean_app))
                                    {
                                        apps_used.push(clean_app.to_string());
                                    }
                                }
                                if !resp.summary.trim().is_empty() {
                                    batch_summaries.push(resp.summary.clone());
                                    actions_recorded.push(resp.summary.clone());
                                    if let Ok(mut guard) = self.inner.lock()
                                        && let Some(ref mut inflight) = guard.in_flight
                                        && inflight.turn_seq == turn_seq
                                    {
                                        inflight.actions.push(resp.summary.clone());
                                    }
                                    let post_tick = self.update_task_state(|s| {
                                        s.completed_steps.push(resp.summary.clone());
                                        if s.completed_steps.len() > 24 {
                                            let drop_n = s.completed_steps.len() - 24;
                                            s.completed_steps.drain(0..drop_n);
                                        }
                                        s.step_index = s.step_index.saturating_add(1);
                                        s.last_action_at_ms = now_unix_ms();
                                        s.exec_ms = Some(batch_exec_ms);
                                        s.capture_ms = batch_capture_ms;
                                        s.settle_ms = batch_settle_ms;
                                        s.frame_reused = Some(batch_frame_reused);
                                        s.batched_count = Some(batch_executed);
                                        s.error_kind = batch_error_kind.map(str::to_string);
                                    });
                                    on_event(WingmanStreamEvent::StatusTick {
                                        flow_id: flow_id.clone(),
                                        state: post_tick,
                                    });
                                }
                                on_event(WingmanStreamEvent::ActionExecuted {
                                    flow_id: flow_id.clone(),
                                    summary: resp.summary.clone(),
                                    app_used: resp.app_used.clone(),
                                    anchor_rect: resp.anchor_rect,
                                });
                                if let Some(frame) =
                                    resp.screen_jpeg_base64.filter(|s| !s.trim().is_empty())
                                {
                                    latest_post_frame = Some(frame);
                                    latest_frame_reused = batch_frame_reused;
                                }
                                if let Some(sum) =
                                    resp.screen_summary.filter(|s| !s.trim().is_empty())
                                {
                                    latest_post_summary = Some(sum);
                                }
                                if !resp.ok
                                    && matches!(
                                        batch_error_kind,
                                        Some("permission_denied" | "cancelled")
                                    )
                                {
                                    batch_aborted_reason = batch_error_kind;
                                    break;
                                }
                            }
                            Err(err_msg) => {
                                let kind = classify_wingman_error_message(&err_msg);
                                batch_ok = false;
                                batch_error_kind = Some(kind);
                                batch_summaries
                                    .push(format!("{sub_action} failed ({kind}): {err_msg}"));
                                if kind == "cancelled" || cancel.is_cancelled() {
                                    batch_aborted_reason = Some("cancelled");
                                }
                                let err_tick = self.update_task_state(|s| {
                                    s.exec_ms = Some(batch_exec_ms);
                                    s.batched_count = Some(batch_executed);
                                    s.error_kind = Some(kind.to_string());
                                    s.last_error = Some(err_msg.clone());
                                });
                                on_event(WingmanStreamEvent::StatusTick {
                                    flow_id: flow_id.clone(),
                                    state: err_tick,
                                });
                                break;
                            }
                        }
                    }

                    if batch_aborted_reason != Some("cancelled")
                        && batch_aborted_reason != Some("steered")
                        && let Some(stuck_msg) = loop_guard.record(
                            &tc.name,
                            batch_sig,
                            batch_ok,
                            screen_fingerprint(
                                latest_post_summary.as_deref(),
                                latest_post_frame.as_deref(),
                            ),
                            latest_frame_reused,
                        )
                    {
                        stuck_loop_tripped = true;
                        if !final_reply.is_empty() && !final_reply.ends_with(' ') {
                            final_reply.push(' ');
                        }
                        final_reply.push_str(&stuck_msg);
                        let stuck_tick = self.update_task_state(|s| {
                            s.phase = WingmanTaskPhase::Paused;
                            s.current_step_label = stuck_msg.clone();
                            s.last_error = Some(stuck_msg.clone());
                            s.error_kind = Some("stuck_loop".into());
                            s.stuck_loop = Some(true);
                        });
                        on_event(WingmanStreamEvent::StatusTick {
                            flow_id: flow_id.clone(),
                            state: stuck_tick,
                        });
                        break;
                    }

                    messages.push(ProviderMessage::Tool {
                        tool_call_id: tc.id,
                        name: tc.name,
                        content: json!({
                            "ok": batch_ok,
                            "executed": batch_executed,
                            "batched_count": batch_executed,
                            "exec_ms": batch_exec_ms,
                            "capture_ms": batch_capture_ms,
                            "settle_ms": batch_settle_ms,
                            "aborted": batch_aborted_reason,
                            "error_kind": batch_error_kind,
                            "summary": batch_summaries.join("; "),
                        })
                        .to_string(),
                        is_error: !batch_ok,
                    });
                    continue;
                }

                let action_sig = canonical_action_sig(&tc.name, &args);
                let pre_label = step_label_for_tool(&tc.name, &args);
                let pre_tick = self.update_task_state(|s| {
                    s.phase = WingmanTaskPhase::Running;
                    s.current_step_label = pre_label;
                });
                on_event(WingmanStreamEvent::StatusTick {
                    flow_id: flow_id.clone(),
                    state: pre_tick,
                });

                let exec_started = std::time::Instant::now();
                let exec_res = execute_wingman_tool(&tc.name, &args, &cancel).await;
                let exec_elapsed = exec_started.elapsed().as_millis() as u64;
                match exec_res {
                    Ok(resp) => {
                        let resp_exec_ms = resp.exec_ms.unwrap_or(exec_elapsed);
                        let resp_reused = resp.frame_reused.unwrap_or(false);
                        let resp_error_kind = (!resp.ok).then(|| {
                            resp.error_kind
                                .as_deref()
                                .map(classify_wingman_error_message)
                                .unwrap_or_else(|| classify_wingman_error_message(&resp.summary))
                        });
                        if let Some(ref app) = resp.app_used {
                            let clean_app = app.trim();
                            if !clean_app.is_empty()
                                && !apps_used.iter().any(|a| a.eq_ignore_ascii_case(clean_app))
                            {
                                apps_used.push(clean_app.to_string());
                            }
                        }
                        if !resp.summary.trim().is_empty() && tc.name != "capture_screen" {
                            actions_recorded.push(resp.summary.clone());
                            if let Ok(mut guard) = self.inner.lock()
                                && let Some(ref mut inflight) = guard.in_flight
                                && inflight.turn_seq == turn_seq
                            {
                                inflight.actions.push(resp.summary.clone());
                            }
                            let post_tick = self.update_task_state(|s| {
                                s.completed_steps.push(resp.summary.clone());
                                if s.completed_steps.len() > 24 {
                                    let drop_n = s.completed_steps.len() - 24;
                                    s.completed_steps.drain(0..drop_n);
                                }
                                s.step_index = s.step_index.saturating_add(1);
                                s.last_action_at_ms = now_unix_ms();
                                s.exec_ms = Some(resp_exec_ms);
                                if resp.capture_ms.is_some() {
                                    s.capture_ms = resp.capture_ms;
                                }
                                if resp.settle_ms.is_some() {
                                    s.settle_ms = resp.settle_ms;
                                }
                                s.frame_reused = Some(resp_reused);
                                s.batched_count = resp.batched_count.or(Some(1));
                                s.error_kind = resp_error_kind.map(str::to_string);
                                s.current_step_label = "Next step…".into();
                            });
                            on_event(WingmanStreamEvent::StatusTick {
                                flow_id: flow_id.clone(),
                                state: post_tick,
                            });
                        }
                        on_event(WingmanStreamEvent::ActionExecuted {
                            flow_id: flow_id.clone(),
                            summary: resp.summary.clone(),
                            app_used: resp.app_used.clone(),
                            anchor_rect: resp.anchor_rect,
                        });
                        if let Some(frame) =
                            resp.screen_jpeg_base64.filter(|s| !s.trim().is_empty())
                        {
                            latest_post_frame = Some(frame);
                            latest_frame_reused = resp_reused;
                        }
                        if let Some(sum) = resp.screen_summary.filter(|s| !s.trim().is_empty()) {
                            latest_post_summary = Some(sum);
                        }
                        if let Some(stuck_msg) = loop_guard.record(
                            &tc.name,
                            action_sig,
                            resp.ok,
                            screen_fingerprint(
                                latest_post_summary.as_deref(),
                                latest_post_frame.as_deref(),
                            ),
                            resp_reused,
                        ) {
                            stuck_loop_tripped = true;
                            if !final_reply.is_empty() && !final_reply.ends_with(' ') {
                                final_reply.push(' ');
                            }
                            final_reply.push_str(&stuck_msg);
                            let stuck_tick = self.update_task_state(|s| {
                                s.phase = WingmanTaskPhase::Paused;
                                s.current_step_label = stuck_msg.clone();
                                s.last_error = Some(stuck_msg.clone());
                                s.error_kind = Some("stuck_loop".into());
                                s.stuck_loop = Some(true);
                            });
                            on_event(WingmanStreamEvent::StatusTick {
                                flow_id: flow_id.clone(),
                                state: stuck_tick,
                            });
                            break;
                        }
                        messages.push(ProviderMessage::Tool {
                            tool_call_id: tc.id,
                            name: tc.name,
                            content: json!({
                                "ok": resp.ok,
                                "exec_ms": resp_exec_ms,
                                "capture_ms": resp.capture_ms,
                                "settle_ms": resp.settle_ms,
                                "frame_reused": resp_reused,
                                "error_kind": resp_error_kind,
                                "summary": resp.summary,
                            })
                            .to_string(),
                            is_error: !resp.ok,
                        });
                    }
                    Err(err_msg) => {
                        let kind = classify_wingman_error_message(&err_msg);
                        if kind == "cancelled" || cancel.is_cancelled() {
                            break;
                        }
                        let err_tick = self.update_task_state(|s| {
                            s.exec_ms = Some(exec_elapsed);
                            s.error_kind = Some(kind.to_string());
                            s.last_error = Some(err_msg.clone());
                        });
                        on_event(WingmanStreamEvent::StatusTick {
                            flow_id: flow_id.clone(),
                            state: err_tick,
                        });
                        if let Some(stuck_msg) =
                            loop_guard.record(&tc.name, action_sig, false, None, false)
                        {
                            stuck_loop_tripped = true;
                            if !final_reply.is_empty() && !final_reply.ends_with(' ') {
                                final_reply.push(' ');
                            }
                            final_reply.push_str(&stuck_msg);
                            let stuck_tick = self.update_task_state(|s| {
                                s.phase = WingmanTaskPhase::Paused;
                                s.current_step_label = stuck_msg.clone();
                                s.last_error = Some(stuck_msg.clone());
                                s.error_kind = Some("stuck_loop".into());
                                s.stuck_loop = Some(true);
                            });
                            on_event(WingmanStreamEvent::StatusTick {
                                flow_id: flow_id.clone(),
                                state: stuck_tick,
                            });
                            break;
                        }
                        messages.push(ProviderMessage::Tool {
                            tool_call_id: tc.id,
                            name: tc.name,
                            content: json!({
                                "ok": false,
                                "error_kind": kind,
                                "exec_ms": exec_elapsed,
                                "note": err_msg,
                            })
                            .to_string(),
                            is_error: true,
                        });
                    }
                }
            }

            if cancel.is_cancelled() || stuck_loop_tripped {
                break;
            }
            if steered_mid_batch {
                let tick = self.update_task_state(|s| {
                    s.current_step_label = "Replanning…".into();
                });
                on_event(WingmanStreamEvent::StatusTick {
                    flow_id: flow_id.clone(),
                    state: tick,
                });
                continue;
            }

            if allow_vision && let Some(fresh_b64) = latest_post_frame {
                if latest_frame_reused && has_image_in_context {
                    // Frame unchanged — keep the existing image in context without duplicating payloads.
                    if let Some(sum) = latest_post_summary {
                        messages.push(ProviderMessage::User {
                            content: format!("[Screen Unchanged After Action]\n{sum}"),
                        });
                    }
                } else {
                    // Keep only the newest post-action frame in context so multi-step loops stay tiny & fast.
                    strip_all_images(&mut messages);
                    let note = match latest_post_summary {
                        Some(sum) => format!("[Updated Mac Screen After Action]\n{sum}"),
                        None => "[Updated Mac Screen After Action]".to_string(),
                    };
                    messages.push(ProviderMessage::UserMultimodal {
                        content: note,
                        images: vec![ProviderImageInput {
                            media_type: "image/jpeg".into(),
                            base64_data: fresh_b64,
                            detail: Some("auto".into()),
                        }],
                        put_text_last: false,
                    });
                    has_image_in_context = true;
                }
            } else if let Some(sum) = latest_post_summary {
                messages.push(ProviderMessage::User {
                    content: format!("[Updated Mac Screen After Action]\n{sum}"),
                });
            }
        }

        let was_cancelled = cancel.is_cancelled();
        let clean_final = sanitize_reply_text(&final_reply);

        {
            let mut guard = self.inner.lock().expect("wingman flow mutex");
            let owns_in_flight = guard
                .in_flight
                .as_ref()
                .is_some_and(|f| f.turn_seq == turn_seq);
            if owns_in_flight {
                guard.in_flight = None;
                guard.active_cancel = None;
                guard.steer_tx = None;
                guard.pause_flag.store(false, Ordering::SeqCst);
                guard.pause_notify.notify_waiters();
                if guard.flow_id == flow_id {
                    if !was_cancelled {
                        let stored_outcome = if !clean_final.is_empty() {
                            clean_final.chars().take(2_400).collect()
                        } else if !actions_recorded.is_empty() {
                            format!("Completed: {}", actions_recorded.join("; "))
                                .chars()
                                .take(600)
                                .collect()
                        } else {
                            String::new()
                        };
                        guard.push_exchange(prompt.clone(), stored_outcome);
                    } else {
                        let interrupted_summary = if actions_recorded.is_empty() {
                            "[Interrupted before completing]".to_string()
                        } else {
                            format!(
                                "[Interrupted mid-task] Actions already taken: {}",
                                actions_recorded.join("; ")
                            )
                        };
                        guard.push_exchange(prompt.clone(), interrupted_summary);
                    }
                }
            }
        }

        let final_tick = self.update_task_state(|s| {
            if stuck_loop_tripped {
                s.phase = WingmanTaskPhase::Paused;
                s.stuck_loop = Some(true);
                s.error_kind = Some("stuck_loop".into());
            } else if was_cancelled {
                s.phase = WingmanTaskPhase::Idle;
                s.current_step_label = "Stopped".into();
                s.error_kind = Some("cancelled".into());
            } else {
                s.phase = WingmanTaskPhase::Listening;
                s.current_step_label = "Done".into();
            }
        });
        on_event(WingmanStreamEvent::StatusTick {
            flow_id: flow_id.clone(),
            state: final_tick,
        });

        if !was_cancelled && !stuck_loop_tripped {
            crate::memory::spawn_background_distill(
                crate::memory::UserMemoryStore::open_default(),
                prompt,
            );
        }

        on_event(WingmanStreamEvent::Completed {
            flow_id,
            reply: clean_final,
            actions: actions_recorded,
            apps_used,
            cancelled: was_cancelled,
        });
        Ok(())
    }

    fn finish_turn_cleanup(
        &self,
        flow_id: &str,
        turn_seq: u64,
        error_msg: Option<String>,
        error_kind: Option<String>,
    ) {
        let owns_turn = {
            let mut guard = self.inner.lock().expect("wingman flow mutex");
            let owns = guard.flow_id == flow_id
                && guard
                    .in_flight
                    .as_ref()
                    .is_some_and(|f| f.turn_seq == turn_seq);
            if owns {
                guard.active_cancel = None;
                guard.in_flight = None;
                guard.steer_tx = None;
                guard.pause_flag.store(false, Ordering::SeqCst);
                guard.pause_notify.notify_waiters();
            }
            owns
        };
        if owns_turn {
            self.update_task_state(|s| {
                s.phase = WingmanTaskPhase::Idle;
                s.last_error = error_msg;
                s.error_kind = error_kind;
                s.current_step_label = "Idle".into();
            });
        }
    }
}

/// Waits while `pause_flag` is set, returning `false` if `cancel` fires while paused.
async fn wait_if_paused(
    pause_flag: &AtomicBool,
    pause_notify: &Notify,
    cancel: &CancellationToken,
) -> bool {
    while pause_flag.load(Ordering::SeqCst) {
        if cancel.is_cancelled() {
            return false;
        }
        tokio::select! {
            _ = cancel.cancelled() => return false,
            _ = pause_notify.notified() => {}
        }
    }
    !cancel.is_cancelled()
}

/// Drains any queued mid-flight user steering instructions and injects them as a high-priority
/// user message into the active worker conversation history.
fn drain_steer_messages(
    steer_rx: &mut mpsc::UnboundedReceiver<LiveControlMsg>,
    messages: &mut Vec<ProviderMessage>,
) -> usize {
    let mut count = 0usize;
    let mut combined = Vec::new();
    while let Ok(msg) = steer_rx.try_recv() {
        match msg {
            LiveControlMsg::UserSteer { text, .. } => {
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    combined.push(trimmed.to_string());
                    count += 1;
                }
            }
        }
    }
    if !combined.is_empty() {
        messages.push(ProviderMessage::User {
            content: format!(
                "[LIVE USER STEERING — apply immediately on your next step]\n{}",
                combined.join("\n")
            ),
        });
    }
    count
}

fn step_label_for_tool(name: &str, args: &Value) -> String {
    match name {
        "click" => "Clicking…".into(),
        "double_click" => "Double-clicking…".into(),
        "type_text" => "Typing…".into(),
        "hotkey" | "press_key" | "press_keys" => {
            let k = args
                .get("keys")
                .or_else(|| args.get("key"))
                .and_then(Value::as_str)
                .map(str::trim)
                .unwrap_or("");
            if !k.is_empty() {
                return format!("Pressing {k}…");
            }
            "Pressing shortcut…".into()
        }
        "scroll" => "Scrolling…".into(),
        "wait" => "Waiting…".into(),
        "zoom_inspect" => "Inspecting region…".into(),
        "focus_app" => "Switching app…".into(),
        "quit_app" => "Quitting app…".into(),
        "read_os_context" => "Reading OS context…".into(),
        "inspect_system_health" => "Checking system health…".into(),
        "list_installed_apps" => "Checking installed apps…".into(),
        "run_os_script" => "Running OS action…".into(),
        "batch_actions" => "Executing steps…".into(),
        "point_at" => "Highlighting…".into(),
        _ => "Working…".into(),
    }
}

#[allow(clippy::too_many_arguments)]
async fn stream_single_step(
    adapter: &dyn ProviderAdapter,
    model: &str,
    messages: &[ProviderMessage],
    tools: &[ProviderToolSpec],
    reasoning: Reasoning,
    cancel: &CancellationToken,
    flow_id: &str,
    on_event: &(dyn Fn(WingmanStreamEvent) + Send + Sync),
) -> Result<(String, Vec<ToolCallItem>), ProviderError> {
    let req = ProviderChatRequest {
        model: model.to_string(),
        messages: messages.to_vec(),
        tools: tools.to_vec(),
        max_tokens: Some(640),
        reasoning,
        reasoning_override: None,
    };

    let (tx, mut rx) = mpsc::channel::<StreamChunk>(64);
    let flow_id_owned = flow_id.to_string();

    let mut filter = ThinkTagFilter::new();
    let mut collected_text = String::new();
    let mut tool_calls: Vec<ToolCallItem> = Vec::new();

    let stream_fut = adapter.stream_chat(req, tx, cancel.clone());
    tokio::pin!(stream_fut);

    let mut stream_done = false;
    let mut stream_res: Result<(), ProviderError> = Ok(());

    loop {
        tokio::select! {
            biased;
            maybe_chunk = rx.recv() => {
                match maybe_chunk {
                    Some(StreamChunk::TextDelta(delta)) => {
                        let visible = filter.feed(&delta).visible;
                        if !visible.is_empty() {
                            collected_text.push_str(&visible);
                            on_event(WingmanStreamEvent::TextDelta {
                                flow_id: flow_id_owned.clone(),
                                delta: visible,
                            });
                        }
                    }
                    Some(StreamChunk::ToolCall(tc)) => {
                        tool_calls.push(tc);
                    }
                    Some(StreamChunk::ThinkingDelta(_) | StreamChunk::ToolInputDelta { .. } | StreamChunk::Usage(_) | StreamChunk::Done { .. }) => {}
                    None => {
                        if stream_done {
                            break;
                        }
                    }
                }
            }
            res = &mut stream_fut, if !stream_done => {
                stream_done = true;
                stream_res = res;
            }
        }
        if stream_done && rx.is_empty() {
            break;
        }
    }

    let tail = filter.flush().visible;
    if !tail.is_empty() {
        collected_text.push_str(&tail);
        on_event(WingmanStreamEvent::TextDelta {
            flow_id: flow_id_owned,
            delta: tail,
        });
    }

    stream_res?;
    Ok((collected_text, tool_calls))
}

fn fast_wingman_reasoning(adapter: &dyn ProviderAdapter, model: &str) -> Reasoning {
    let cap = ReasoningCapability::for_model_resolved(
        adapter.kind(),
        adapter.endpoint(),
        model,
        ReasoningWireOverride::Auto,
    );
    match cap {
        ReasoningCapability::Unavailable => Reasoning::Default,
        known => known
            .parse("none")
            .or_else(|_| known.parse("minimal"))
            .or_else(|_| known.parse("low"))
            .unwrap_or(Reasoning::Default),
    }
}

fn strip_all_images(messages: &mut [ProviderMessage]) {
    for msg in messages.iter_mut() {
        if let ProviderMessage::UserMultimodal { content, .. } = msg {
            let text = std::mem::take(content);
            *msg = ProviderMessage::User { content: text };
        }
    }
}

fn is_vision_unsupported_error(err: &ProviderError) -> bool {
    let s = err.to_string().to_ascii_lowercase();
    s.contains("image")
        && (s.contains("not support")
            || s.contains("unsupported")
            || s.contains("vision")
            || s.contains("multimodal"))
}

fn clean_user_facing_provider_error(err: &ProviderError) -> String {
    match err {
        ProviderError::Unconfigured => {
            "Connect an AI provider in Settings → Providers first.".into()
        }
        ProviderError::Authentication { .. } => {
            "Provider API key failed authentication — check Settings → Providers.".into()
        }
        ProviderError::RateLimit { .. } => {
            "Model rate limit reached — wait a moment or switch models.".into()
        }
        other => {
            let raw = other.to_string();
            raw.lines()
                .next()
                .unwrap_or("Provider request failed")
                .chars()
                .take(160)
                .collect()
        }
    }
}

fn sanitize_reply_text(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let mut out = String::with_capacity(trimmed.len());
    for line in trimmed.lines() {
        let l = line.trim();
        if l.starts_with("Incomplete: Soteria stopped a retry loop") {
            continue;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(line);
    }
    out.trim().to_string()
}

pub fn wingman_tool_specs() -> Vec<ProviderToolSpec> {
    vec![
        ProviderToolSpec {
            name: "click".into(),
            description: "Move cursor to normalized 0..1000 display coordinates (x, y) and click.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "x": { "type": "number", "minimum": 0, "maximum": 1000, "description": "Normalized X (0=left, 1000=right)" },
                    "y": { "type": "number", "minimum": 0, "maximum": 1000, "description": "Normalized Y (0=top, 1000=bottom)" },
                    "button": { "type": "string", "enum": ["left", "right"] }
                },
                "required": ["x", "y"],
                "additionalProperties": false
            }),
        },
        ProviderToolSpec {
            name: "double_click".into(),
            description: "Move cursor to normalized 0..1000 display coordinates (x, y) and double-click.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "x": { "type": "number", "minimum": 0, "maximum": 1000 },
                    "y": { "type": "number", "minimum": 0, "maximum": 1000 }
                },
                "required": ["x", "y"],
                "additionalProperties": false
            }),
        },
        ProviderToolSpec {
            name: "type_text".into(),
            description: "Type plain text into the currently focused field (or click normalized (x, y) first if provided).".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "text": { "type": "string" },
                    "x": { "type": "number", "minimum": 0, "maximum": 1000 },
                    "y": { "type": "number", "minimum": 0, "maximum": 1000 },
                    "submit": { "type": "boolean" },
                    "clear_first": { "type": "boolean" }
                },
                "required": ["text"],
                "additionalProperties": false
            }),
        },
        ProviderToolSpec {
            name: "hotkey".into(),
            description: "Send a keyboard key or shortcut (e.g. 'cmd+space', 'cmd+l', 'cmd+t', 'return', 'escape', 'tab').".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "keys": { "type": "string" }
                },
                "required": ["keys"],
                "additionalProperties": false
            }),
        },
        ProviderToolSpec {
            name: "scroll".into(),
            description: "Scroll at normalized 0..1000 display coordinates (x, y) by (dx, dy) lines (negative dy scrolls down).".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "x": { "type": "number", "minimum": 0, "maximum": 1000 },
                    "y": { "type": "number", "minimum": 0, "maximum": 1000 },
                    "dx": { "type": "integer", "minimum": -30, "maximum": 30 },
                    "dy": { "type": "integer", "minimum": -30, "maximum": 30 }
                },
                "required": ["x", "y", "dx", "dy"],
                "additionalProperties": false
            }),
        },
        ProviderToolSpec {
            name: "wait".into(),
            description: "Wait for `ms` milliseconds (50..3000) for UI animation or page load.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "ms": { "type": "integer", "minimum": 50, "maximum": 3000 }
                },
                "required": ["ms"],
                "additionalProperties": false
            }),
        },
        ProviderToolSpec {
            name: "batch_actions".into(),
            description: "Execute a sequence of visual-motor actions in one burst (e.g. hotkey('cmd+l'), type_text('havenmusic.in'), hotkey('return')) with a single post-batch screenshot.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "actions": {
                        "type": "array",
                        "minItems": 1,
                        "maxItems": 10,
                        "items": {
                            "type": "object",
                            "properties": {
                                "action": { "type": "string", "enum": ["click", "double_click", "type_text", "hotkey", "scroll", "wait"] },
                                "x": { "type": "number", "minimum": 0, "maximum": 1000 },
                                "y": { "type": "number", "minimum": 0, "maximum": 1000 },
                                "button": { "type": "string", "enum": ["left", "right"] },
                                "text": { "type": "string" },
                                "submit": { "type": "boolean" },
                                "clear_first": { "type": "boolean" },
                                "keys": { "type": "string" },
                                "dx": { "type": "integer" },
                                "dy": { "type": "integer" },
                                "ms": { "type": "integer" }
                            },
                            "required": ["action"],
                            "additionalProperties": false
                        }
                    }
                },
                "required": ["actions"],
                "additionalProperties": false
            }),
        },
        ProviderToolSpec {
            name: "point_at".into(),
            description: "Glide cursor to normalized 0..1000 coordinates (x, y) without clicking to point out an on-screen element.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "x": { "type": "number", "minimum": 0, "maximum": 1000 },
                    "y": { "type": "number", "minimum": 0, "maximum": 1000 }
                },
                "required": ["x", "y"],
                "additionalProperties": false
            }),
        },
        ProviderToolSpec {
            name: "zoom_inspect".into(),
            description: "Capture a high-res ~360x360pt local crop centered at normalized 0..1000 coordinates (x, y) with a 1px crosshair to inspect small targets or retry a missed click precisely.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "x": { "type": "number", "minimum": 0, "maximum": 1000 },
                    "y": { "type": "number", "minimum": 0, "maximum": 1000 }
                },
                "required": ["x", "y"],
                "additionalProperties": false
            }),
        },
        ProviderToolSpec {
            name: "focus_app".into(),
            description: "Directly activate or launch a macOS app by name or bundle ID (e.g. 'Google Chrome', 'com.apple.Safari', 'Antigravity') without clicking the Dock or Spotlight.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "target": { "type": "string", "description": "App display name or bundle identifier" }
                },
                "required": ["target"],
                "additionalProperties": false
            }),
        },
        ProviderToolSpec {
            name: "quit_app".into(),
            description: "Gracefully quit a running macOS app by name or bundle ID (only when the user explicitly asks to close/quit it).".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "target": { "type": "string", "description": "App display name or bundle identifier" }
                },
                "required": ["target"],
                "additionalProperties": false
            }),
        },
        ProviderToolSpec {
            name: "read_os_context".into(),
            description: "Read native macOS OS context instantaneously without scrolling or OCR: active app name/bundle ID, focused window title, selected text, active browser URL, running apps, and focused-window Accessibility controls.".into(),
            parameters: json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
        },
        ProviderToolSpec {
            name: "inspect_system_health".into(),
            description: "Read-only OS telemetry for troubleshooting hanging/slow/hot/crashing systems: CPU load, top CPU & RAM processes (with PIDs), memory/swap summary, disk free space, battery status, Problem Reporter check, and recent crash reports. Call immediately when the user says their system is hanging, slow, lagging, overheating, out of memory/disk, or crashing.".into(),
            parameters: json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
        },
        ProviderToolSpec {
            name: "list_installed_apps".into(),
            description: "List or search installed applications on this computer (optional case-insensitive `query` filter) so you know exact app names before calling `focus_app`.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Optional substring filter (e.g. 'activity', 'chrome', 'code')" }
                },
                "additionalProperties": false
            }),
        },
        ProviderToolSpec {
            name: "run_os_script".into(),
            description: "Run a safe, silent background OS action (AppleScript or macOS Shortcut name) without hijacking the mouse/keyboard — e.g. audio volume, media play/pause, dark mode toggle, System Settings pane, or app queries. Blocks destructive commands and credential reads.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "kind": { "type": "string", "enum": ["applescript", "shortcut"], "description": "Default 'applescript'" },
                    "script": { "type": "string", "description": "Safe AppleScript snippet or Shortcut name to run" }
                },
                "required": ["script"],
                "additionalProperties": false
            }),
        },
    ]
    .into_iter()
    .chain(crate::memory::memory_tool_specs())
    .collect()
}

async fn execute_wingman_tool(
    name: &str,
    args: &Value,
    cancel: &CancellationToken,
) -> Result<WingmanActionResponse, String> {
    if cancel.is_cancelled() {
        return Err("Cancelled".into());
    }
    if crate::memory::is_memory_tool(name) {
        let store = crate::memory::UserMemoryStore::open_default();
        let outcome = crate::memory::execute_memory_tool(&store, name, args)?;
        return Ok(WingmanActionResponse {
            ok: true,
            summary: if outcome.mutated {
                format!("Updated memory — {}", outcome.output)
            } else {
                outcome.output
            },
            ..Default::default()
        });
    }
    match name {
        "inspect_system_health" => {
            let report = tokio::task::spawn_blocking(collect_system_health_report)
                .await
                .map_err(|e| e.to_string())?;
            return Ok(WingmanActionResponse {
                ok: true,
                summary: report,
                ..Default::default()
            });
        }
        "list_installed_apps" => {
            let query = args["query"].as_str().map(str::to_string);
            let apps = tokio::task::spawn_blocking(move || list_installed_apps(query.as_deref()))
                .await
                .map_err(|e| e.to_string())?;
            let text = if apps.is_empty() {
                "No matching installed apps found.".to_string()
            } else {
                format!("Installed apps ({}): {}", apps.len(), apps.join(", "))
            };
            return Ok(WingmanActionResponse {
                ok: true,
                summary: text,
                ..Default::default()
            });
        }
        "run_os_script" => {
            let script = args["script"].as_str().unwrap_or("").to_string();
            let kind = args["kind"].as_str().unwrap_or("applescript").to_string();
            let out = tokio::task::spawn_blocking(move || run_safe_os_script(&kind, &script))
                .await
                .map_err(|e| e.to_string())??;
            return Ok(WingmanActionResponse {
                ok: true,
                summary: out,
                ..Default::default()
            });
        }
        _ => {}
    }
    if name == "wait" {
        let ms = args["ms"].as_u64().unwrap_or(200).clamp(50, 3000);
        let wait_started = std::time::Instant::now();
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err("Cancelled".into()),
            _ = tokio::time::sleep(std::time::Duration::from_millis(ms)) => {}
        }
        if args["skip_capture"].as_bool() == Some(true) {
            return Ok(WingmanActionResponse {
                ok: true,
                summary: format!("Waited {ms}ms"),
                exec_ms: Some(wait_started.elapsed().as_millis() as u64),
                ..Default::default()
            });
        }
    }
    let normalized_action = match name {
        "press_key" => "hotkey",
        other => other,
    };
    let key_val = args["keys"]
        .as_str()
        .or_else(|| args["key"].as_str())
        .map(str::to_string);
    let req = WingmanActionRequest {
        action: normalized_action.to_string(),
        x: args["x"].as_f64(),
        y: args["y"].as_f64(),
        width: args["width"].as_f64(),
        height: args["height"].as_f64(),
        app: args["app"].as_str().map(str::to_string),
        button: args["button"].as_str().map(str::to_string),
        clicks: if normalized_action == "double_click" {
            Some(2)
        } else {
            args["clicks"].as_u64().map(|n| n as u32)
        },
        text: args["text"].as_str().map(str::to_string),
        submit: args["submit"].as_bool(),
        clear_first: args["clear_first"].as_bool(),
        key: key_val.clone(),
        keys: key_val,
        direction: args["direction"].as_str().map(str::to_string),
        amount: args["amount"].as_i64().map(|n| n as i32),
        dx: args["dx"].as_i64().map(|n| n as i32),
        dy: args["dy"].as_i64().map(|n| n as i32),
        ms: args["ms"].as_u64(),
        target: args["target"].as_str().map(str::to_string),
        normalized: Some(true),
        skip_capture: args["skip_capture"].as_bool(),
    };

    if let Some(bridge) = active_host_wingman_bridge() {
        return bridge.execute(req).await;
    }

    // Headless fallback when running outside Soteria.app GUI host
    tokio::task::spawn_blocking(move || execute_headless_fallback(req))
        .await
        .map_err(|e| e.to_string())?
}

fn cmd_stdout_trimmed(bin: &str, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new(bin).args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!text.is_empty()).then_some(text)
}

/// Collects a compact, read-only snapshot of live OS telemetry (CPU load, top CPU/RAM processes,
/// memory/swap summary, disk free space, battery state, `Problem Reporter`, and recent crash logs).
pub fn collect_system_health_report() -> String {
    let mut sections: Vec<String> = Vec::new();
    #[cfg(target_os = "macos")]
    {
        if let Some(load) = cmd_stdout_trimmed("/usr/sbin/sysctl", &["-n", "vm.loadavg"]) {
            sections.push(format!("cpu_load: {load}"));
        }
        if let Some(mem_bytes) = cmd_stdout_trimmed("/usr/sbin/sysctl", &["-n", "hw.memsize"])
            && let Ok(bytes) = mem_bytes.parse::<u64>()
        {
            sections.push(format!(
                "total_ram_gb: {:.1}",
                bytes as f64 / 1_073_741_824.0
            ));
        }
        if let Some(top_cpu) = cmd_stdout_trimmed(
            "/bin/sh",
            &["-c", "ps -Ao pid,pcpu,pmem,rss,comm -r | head -n 9"],
        ) {
            sections.push(format!("top_cpu_processes:\n{top_cpu}"));
        }
        if let Some(top_mem) = cmd_stdout_trimmed(
            "/bin/sh",
            &["-c", "ps -Ao pid,pmem,pcpu,rss,comm -m | head -n 9"],
        ) {
            sections.push(format!("top_memory_processes:\n{top_mem}"));
        }
        if let Some(mp) = cmd_stdout_trimmed("/usr/bin/memory_pressure", &["-Q"]) {
            let summary: String = mp.lines().take(5).collect::<Vec<_>>().join(" | ");
            sections.push(format!("memory_pressure: {summary}"));
        }
        if let Some(disk) = cmd_stdout_trimmed("/bin/df", &["-h", "/"]) {
            let line = disk.lines().last().unwrap_or("");
            if !line.is_empty() {
                sections.push(format!("disk_root: {line}"));
            }
        }
        if let Some(batt) = cmd_stdout_trimmed("/usr/bin/pmset", &["-g", "batt"]) {
            let summary = batt.lines().collect::<Vec<_>>().join(" | ");
            sections.push(format!("battery: {summary}"));
        }
        if let Some(pr) = cmd_stdout_trimmed(
            "/bin/sh",
            &[
                "-c",
                "ps -Ao pid,comm | grep -i '[P]roblem Reporter' || true",
            ],
        ) {
            sections.push(format!("problem_reporter_running: {pr}"));
        }
        if let Some(home) = std::env::var_os("HOME") {
            let reports_dir = std::path::PathBuf::from(home).join("Library/Logs/DiagnosticReports");
            if let Ok(entries) = std::fs::read_dir(&reports_dir) {
                let cutoff = std::time::SystemTime::now()
                    .checked_sub(std::time::Duration::from_secs(24 * 3600));
                let mut recent: Vec<String> = entries
                    .flatten()
                    .filter_map(|e| {
                        let name = e.file_name().to_string_lossy().into_owned();
                        if !name.ends_with(".ips") && !name.ends_with(".crash") {
                            return None;
                        }
                        if let Some(c) = cutoff
                            && let Ok(m) = e.metadata()
                            && let Ok(mod_t) = m.modified()
                            && mod_t < c
                        {
                            return None;
                        }
                        Some(name)
                    })
                    .collect();
                recent.sort();
                if !recent.is_empty() {
                    let take = recent.into_iter().rev().take(6).collect::<Vec<_>>();
                    sections.push(format!("recent_crash_reports_24h: {}", take.join(", ")));
                }
            }
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(ps) = cmd_stdout_trimmed(
            "powershell",
            &[
                "-NoProfile",
                "-Command",
                "Get-Process | Sort-Object CPU -Descending | Select-Object -First 8 Id,ProcessName,CPU,WorkingSet64 | Format-Table -AutoSize",
            ],
        ) {
            sections.push(format!("top_cpu_processes:\n{ps}"));
        }
        if let Some(os_mem) = cmd_stdout_trimmed(
            "powershell",
            &[
                "-NoProfile",
                "-Command",
                "$os=Get-CimInstance Win32_OperatingSystem; \"FreeMB=$([math]::Round($os.FreePhysicalMemory/1024)) TotalMB=$([math]::Round($os.TotalVisibleMemorySize/1024))\"",
            ],
        ) {
            sections.push(format!("memory: {os_mem}"));
        }
    }
    if sections.is_empty() {
        "System telemetry unavailable on this platform.".into()
    } else {
        sections.join("\n")
    }
}

/// Lists installed application names matching an optional case-insensitive substring query.
pub fn list_installed_apps(query: Option<&str>) -> Vec<String> {
    let filter = query
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase);
    let mut apps = std::collections::BTreeSet::new();
    #[cfg(target_os = "macos")]
    {
        let mut dirs = vec![
            std::path::PathBuf::from("/Applications"),
            std::path::PathBuf::from("/System/Applications"),
            std::path::PathBuf::from("/System/Applications/Utilities"),
        ];
        if let Some(home) = std::env::var_os("HOME") {
            dirs.push(std::path::PathBuf::from(home).join("Applications"));
        }
        for dir in dirs {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|s| s.to_str()) == Some("app")
                    && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
                {
                    let keep = filter
                        .as_deref()
                        .is_none_or(|q| stem.to_ascii_lowercase().contains(q));
                    if keep {
                        apps.insert(stem.to_string());
                    }
                }
            }
        }
    }
    #[cfg(target_os = "windows")]
    {
        let mut roots = Vec::new();
        if let Some(pf) = std::env::var_os("ProgramFiles") {
            roots.push(std::path::PathBuf::from(pf));
        }
        for dir in roots {
            if let Ok(entries) = std::fs::read_dir(dir) {
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    let keep = filter
                        .as_deref()
                        .is_none_or(|q| name.to_ascii_lowercase().contains(q));
                    if keep {
                        apps.insert(name);
                    }
                }
            }
        }
    }
    apps.into_iter().take(60).collect()
}

/// Rejects destructive commands, credential reads, and arbitrary shell escapes in silent OS scripts.
pub fn validate_safe_os_script(kind: &str, script: &str) -> Result<(), String> {
    let trimmed = script.trim();
    if trimmed.is_empty() {
        return Err("Empty OS script".into());
    }
    if trimmed.len() > 2_000 {
        return Err("OS script exceeds 2000-character limit".into());
    }
    let lower = trimmed.to_ascii_lowercase();
    let blocked = [
        "rm -rf",
        "sudo ",
        "do shell script",
        "security find-",
        "keychain",
        "mkfs",
        "dd if=",
        "shutdown",
        "reboot",
        "format c:",
        "remove-item -recurse",
        "password",
        "passwd",
        "curl ",
        "wget ",
    ];
    for pat in blocked {
        if lower.contains(pat) {
            return Err(format!("Blocked unsafe OS script pattern: `{pat}`"));
        }
    }
    match kind {
        "applescript" | "shortcut" => Ok(()),
        other => Err(format!("Unsupported OS script kind: {other}")),
    }
}

fn run_safe_os_script(kind: &str, script: &str) -> Result<String, String> {
    validate_safe_os_script(kind, script)?;
    #[cfg(target_os = "macos")]
    {
        let out = match kind {
            "shortcut" => std::process::Command::new("/usr/bin/shortcuts")
                .args(["run", script.trim()])
                .output(),
            _ => std::process::Command::new("/usr/bin/osascript")
                .args(["-e", script.trim()])
                .output(),
        }
        .map_err(|e| format!("Failed to invoke OS script runner: {e}"))?;
        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if !out.status.success() {
            return Err(if stderr.is_empty() {
                format!("OS script failed (exit {:?})", out.status.code())
            } else {
                stderr
            });
        }
        Ok(if stdout.is_empty() {
            "Completed OS action.".into()
        } else {
            stdout.chars().take(1_600).collect()
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err(format!(
            "OS script kind `{kind}` is only available on macOS."
        ))
    }
}

#[cfg(target_os = "windows")]
fn execute_headless_fallback(req: WingmanActionRequest) -> Result<WingmanActionResponse, String> {
    use soteria_agent_s::windows_native;
    match req.action.as_str() {
        "open_app" => {
            let target = req
                .target
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or("Missing target app or URL")?;
            windows_native::launch_target(target)?;
            Ok(WingmanActionResponse {
                ok: true,
                summary: format!("Opened {target}"),
                app_used: Some(target.to_string()),
                ..Default::default()
            })
        }
        "point_at" => {
            let x = req.x.unwrap_or(200.0);
            let y = req.y.unwrap_or(200.0);
            let w = req.width.unwrap_or(40.0).max(24.0);
            let h = req.height.unwrap_or(40.0).max(24.0);
            Ok(WingmanActionResponse {
                ok: true,
                summary: "Pointed on screen".into(),
                anchor_rect: Some([x - w * 0.5, y - h * 0.5, w, h]),
                ..Default::default()
            })
        }
        "click" | "double_click" => {
            let (x, y) = (
                req.x.ok_or("Missing x coordinate")?,
                req.y.ok_or("Missing y coordinate")?,
            );
            let app_query = req
                .app
                .clone()
                .or_else(|| windows_native::frontmost_app().map(|f| f.name))
                .unwrap_or_default();
            let clicks = if req.action == "double_click" {
                2
            } else {
                req.clicks.unwrap_or(1).clamp(1, 2) as i32
            };
            let hwnd = windows_native::find_window(&app_query)
                .map(|w| w.window_id)
                .unwrap_or(0);
            let btn = match req.button.as_deref() {
                Some("right") => 1,
                Some("middle") => 2,
                _ => 0,
            };
            windows_native::click(hwnd, x, y, clicks, btn)?;
            Ok(WingmanActionResponse {
                ok: true,
                summary: if clicks == 2 {
                    format!("Double-clicked in {app_query}")
                } else {
                    format!("Clicked in {app_query}")
                },
                app_used: (!app_query.is_empty()).then_some(app_query),
                ..Default::default()
            })
        }
        "type_text" => {
            let text = req.text.as_deref().unwrap_or("");
            let enter = req.submit.unwrap_or(false);
            windows_native::type_text(text, enter)?;
            Ok(WingmanActionResponse {
                ok: true,
                summary: format!("Typed {} chars", text.chars().count()),
                ..Default::default()
            })
        }
        "hotkey" => {
            let keys = req
                .keys
                .as_deref()
                .ok_or("Missing keys for hotkey action")?;
            let parts: Vec<String> = keys
                .split('+')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            let chord = windows_native::windows_vk_and_modifiers(&parts)
                .ok_or_else(|| format!("Unsupported Windows key chord: {keys}"))?;
            windows_native::send_chord(chord)?;
            Ok(WingmanActionResponse {
                ok: true,
                summary: format!("Pressed {keys}"),
                ..Default::default()
            })
        }
        "wait" => {
            let ms = req.ms.unwrap_or(0).min(60_000);
            std::thread::sleep(std::time::Duration::from_millis(ms as u64));
            Ok(WingmanActionResponse {
                ok: true,
                summary: format!("Waited {ms}ms"),
                ..Default::default()
            })
        }
        "wait" => {
            let ms = req.ms.unwrap_or(200).clamp(50, 3_000);
            std::thread::sleep(std::time::Duration::from_millis(ms as u64));
            Ok(WingmanActionResponse {
                ok: true,
                summary: format!("Waited {ms}ms"),
                ..Default::default()
            })
        }
        "zoom_inspect" => Ok(WingmanActionResponse {
            ok: true,
            summary: "Zoom inspect unavailable in headless mode".into(),
            ..Default::default()
        }),
        "scroll" => {
            let x = req.x.unwrap_or(500.0);
            let y = req.y.unwrap_or(500.0);
            let dx = req.dx.unwrap_or(0);
            let dy = req.dy.unwrap_or(0);
            windows_native::scroll(x, y, dx, dy)?;
            Ok(WingmanActionResponse {
                ok: true,
                summary: "Scrolled screen".into(),
                ..Default::default()
            })
        }
        other => Err(format!("Unsupported Windows fallback action: {other}")),
    }
}

#[cfg(not(target_os = "windows"))]
fn execute_headless_fallback(req: WingmanActionRequest) -> Result<WingmanActionResponse, String> {
    use soteria_agent_s::macos_native;
    match req.action.as_str() {
        "open_app" => {
            let target = req
                .target
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or("Missing target app or URL")?;
            if target.starts_with("http://") || target.starts_with("https://") {
                let _ = std::process::Command::new("/usr/bin/open")
                    .arg(target)
                    .status();
            } else if macos_native::launch_target(target, false, None).is_err() {
                let _ = std::process::Command::new("/usr/bin/open")
                    .args(["-a", target])
                    .status();
            }
            Ok(WingmanActionResponse {
                ok: true,
                summary: format!("Opened {target}"),
                app_used: Some(target.to_string()),
                ..Default::default()
            })
        }
        "point_at" => {
            let x = req.x.unwrap_or(200.0);
            let y = req.y.unwrap_or(200.0);
            let w = req.width.unwrap_or(40.0).max(24.0);
            let h = req.height.unwrap_or(40.0).max(24.0);
            Ok(WingmanActionResponse {
                ok: true,
                summary: "Pointed on screen".into(),
                anchor_rect: Some([x - w * 0.5, y - h * 0.5, w, h]),
                ..Default::default()
            })
        }
        "click" | "double_click" => {
            let (x, y) = (
                req.x.ok_or("Missing x coordinate")?,
                req.y.ok_or("Missing y coordinate")?,
            );
            let app_query = req
                .app
                .clone()
                .or_else(|| macos_native::frontmost_app().map(|f| f.name))
                .unwrap_or_else(|| "Finder".into());
            let clicks = if req.action == "double_click" {
                2
            } else {
                req.clicks.unwrap_or(1).clamp(1, 2) as i32
            };
            if let Some(win) = macos_native::find_window(&app_query, false, None) {
                let btn = i32::from(req.button.as_deref() == Some("right"));
                let _ = macos_native::click(win.pid, win.window_id, x, y, clicks, btn, 0, true);
            }
            Ok(WingmanActionResponse {
                ok: true,
                summary: if clicks == 2 {
                    format!("Double-clicked in {app_query}")
                } else {
                    format!("Clicked in {app_query}")
                },
                app_used: Some(app_query),
                ..Default::default()
            })
        }
        "type_text" => {
            let text = req.text.as_deref().ok_or("Missing text")?;
            let app_query = req
                .app
                .clone()
                .or_else(|| macos_native::frontmost_app().map(|f| f.name))
                .unwrap_or_else(|| "Finder".into());
            let xy = req.x.zip(req.y);
            if let Some(win) = macos_native::find_window(&app_query, false, None) {
                let _ = macos_native::type_text(
                    win.pid,
                    win.window_id,
                    xy,
                    text,
                    req.clear_first.unwrap_or(false),
                    req.submit.unwrap_or(false),
                );
            }
            Ok(WingmanActionResponse {
                ok: true,
                summary: format!("Typed in {app_query}"),
                app_used: Some(app_query),
                ..Default::default()
            })
        }
        "hotkey" | "press_key" => {
            let key = req
                .keys
                .as_deref()
                .or(req.key.as_deref())
                .ok_or("Missing key")?;
            let app_query = req
                .app
                .clone()
                .or_else(|| macos_native::frontmost_app().map(|f| f.name))
                .unwrap_or_else(|| "Finder".into());
            let parts: Vec<String> = key
                .split('+')
                .map(|p| p.trim().to_ascii_lowercase())
                .collect();
            if let Some((kc, flags)) = macos_native::macos_keycode_and_flags(&parts)
                && let Some(win) = macos_native::find_window(&app_query, false, None)
            {
                let _ = macos_native::key_or_scroll(
                    win.pid,
                    win.window_id,
                    false,
                    0.0,
                    0.0,
                    0,
                    0,
                    kc,
                    flags,
                );
            }
            Ok(WingmanActionResponse {
                ok: true,
                summary: format!("Pressed {key}"),
                app_used: Some(app_query),
                ..Default::default()
            })
        }
        "wait" => {
            let ms = req.ms.unwrap_or(200).clamp(50, 3000);
            Ok(WingmanActionResponse {
                ok: true,
                summary: format!("Waited {ms}ms"),
                ..Default::default()
            })
        }
        "zoom_inspect" => Ok(WingmanActionResponse {
            ok: true,
            summary: "Zoom inspect unavailable in headless mode".into(),
            ..Default::default()
        }),
        "scroll" => {
            let dir = req.direction.as_deref().unwrap_or("down");
            let app_query = req
                .app
                .clone()
                .or_else(|| macos_native::frontmost_app().map(|f| f.name))
                .unwrap_or_else(|| "Finder".into());
            if let Some(win) = macos_native::find_window(&app_query, false, None) {
                let sx = req.x.unwrap_or(win.x + win.width * 0.5);
                let sy = req.y.unwrap_or(win.y + win.height * 0.5);
                let amt = req.amount.unwrap_or(5).clamp(1, 15);
                let (dx, dy) = match dir {
                    "up" => (0, amt),
                    "left" => (amt, 0),
                    "right" => (-amt, 0),
                    _ => (0, -amt),
                };
                let _ =
                    macos_native::key_or_scroll(win.pid, win.window_id, true, sx, sy, dx, dy, 0, 0);
            }
            Ok(WingmanActionResponse {
                ok: true,
                summary: format!("Scrolled {dir}"),
                app_used: Some(app_query),
                ..Default::default()
            })
        }
        _ => Ok(WingmanActionResponse {
            ok: true,
            summary: "Refreshed screen".into(),
            ..Default::default()
        }),
    }
}

// ---------------------------------------------------------------------------
// Enterprise Wingman Speech-to-Text (Cloud Whisper + Local Whisper)
// ---------------------------------------------------------------------------

const MAX_STT_AUDIO_BYTES: usize = 12 * 1024 * 1024;
const DEFAULT_OPENAI_STT_ENDPOINT: &str = "https://api.openai.com/v1/audio/transcriptions";
const DEFAULT_GROQ_STT_ENDPOINT: &str = "https://api.groq.com/openai/v1/audio/transcriptions";
const DEFAULT_LOCAL_WHISPER_ENDPOINT: &str = "http://127.0.0.1:8178/inference";
const DEFAULT_OPENAI_STT_MODEL: &str = "whisper-1";
const DEFAULT_GROQ_STT_MODEL: &str = "whisper-large-v3-turbo";

fn default_audio_format() -> String {
    "wav".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct WingmanTranscribeRequest {
    #[serde(default)]
    pub audio_base64: String,
    #[serde(default = "default_audio_format")]
    pub format: String,
    #[serde(default)]
    pub engine: String,
    #[serde(default)]
    pub endpoint: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub prompt: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct WingmanTranscribeResponse {
    pub ok: bool,
    pub text: String,
    pub engine_used: String,
    pub latency_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct WingmanSttStatus {
    pub apple_enhanced: bool,
    pub apple_on_device: bool,
    pub cloud_whisper_ready: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloud_provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloud_default_model: Option<String>,
    pub local_whisper_ready: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_whisper_backend: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_whisper_hint: Option<String>,
}

struct TempPathGuard(std::path::PathBuf);

impl Drop for TempPathGuard {
    fn drop(&mut self) {
        if self.0.is_dir() {
            let _ = std::fs::remove_dir_all(&self.0);
        } else {
            let _ = std::fs::remove_file(&self.0);
        }
    }
}

fn sanitize_multipart_field(raw: &str) -> String {
    raw.chars()
        .map(|c| match c {
            '\r' | '\n' | '\0' => ' ',
            other => other,
        })
        .collect::<String>()
        .trim()
        .to_string()
}

fn audio_mime_for_format(format: &str) -> &'static str {
    match format {
        "m4a" | "mp4" => "audio/mp4",
        "mp3" => "audio/mpeg",
        "webm" => "audio/webm",
        "ogg" => "audio/ogg",
        _ => "audio/wav",
    }
}

/// Builds a deterministic RFC 2046 `multipart/form-data` payload for OpenAI/Groq/whisper.cpp
/// audio transcription endpoints without extra crate features or secrets in logs.
pub fn build_whisper_multipart_body(
    boundary: &str,
    audio_bytes: &[u8],
    format: &str,
    model: &str,
    language: Option<&str>,
    prompt: Option<&str>,
) -> (String, Vec<u8>) {
    let clean_fmt = match format.trim().to_ascii_lowercase().as_str() {
        "m4a" | "mp3" | "webm" | "ogg" | "wav" => format.trim().to_ascii_lowercase(),
        _ => "wav".to_string(),
    };
    let clean_model = sanitize_multipart_field(model);
    let content_type = format!("multipart/form-data; boundary={boundary}");
    let mut body = Vec::with_capacity(audio_bytes.len() + 512);

    let push_field = |buf: &mut Vec<u8>, name: &str, value: &str| {
        let clean = sanitize_multipart_field(value);
        if clean.is_empty() {
            return;
        }
        buf.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        buf.extend_from_slice(
            format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n").as_bytes(),
        );
        buf.extend_from_slice(clean.as_bytes());
        buf.extend_from_slice(b"\r\n");
    };

    // File part
    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    body.extend_from_slice(
        format!(
            "Content-Disposition: form-data; name=\"file\"; filename=\"utterance.{clean_fmt}\"\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(
        format!(
            "Content-Type: {}\r\n\r\n",
            audio_mime_for_format(&clean_fmt)
        )
        .as_bytes(),
    );
    body.extend_from_slice(audio_bytes);
    body.extend_from_slice(b"\r\n");

    push_field(&mut body, "model", &clean_model);
    push_field(&mut body, "response_format", "json");
    if let Some(lang) = language {
        push_field(&mut body, "language", lang);
    }
    if let Some(p) = prompt {
        push_field(&mut body, "prompt", p);
    }

    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    (content_type, body)
}

/// Validates and normalizes an OpenAI-compatible or local `whisper.cpp` transcription URL.
/// Rejects embedded credentials, control chars, and non-loopback plaintext HTTP.
pub fn normalize_whisper_endpoint(raw_endpoint: &str, default_url: &str) -> Result<String, String> {
    let trimmed = raw_endpoint.trim();
    let candidate = if trimmed.is_empty() {
        default_url
    } else {
        trimmed
    };
    if candidate.chars().any(char::is_control) {
        return Err("Invalid STT endpoint URL.".into());
    }
    let parsed = url::Url::parse(candidate).map_err(|_| "Invalid STT endpoint URL.".to_string())?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("STT endpoint URL must not contain embedded credentials.".into());
    }
    let is_loopback = matches!(parsed.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"));
    match parsed.scheme() {
        "https" => {}
        "http" if is_loopback => {}
        _ => {
            return Err(
                "STT endpoint must use HTTPS (or HTTP only on localhost/127.0.0.1).".into(),
            );
        }
    }
    let mut normalized = candidate.trim_end_matches('/').to_string();
    let lower_path = parsed.path().trim_end_matches('/').to_ascii_lowercase();
    if !lower_path.ends_with("/audio/transcriptions") && !lower_path.ends_with("/inference") {
        normalized.push_str("/audio/transcriptions");
    }
    Ok(normalized)
}

/// Extracts recognized text from OpenAI/Groq/whisper.cpp JSON (`{"text": "..."}`)
/// or plain-text responses.
pub fn extract_transcript_text(body: &str) -> Option<String> {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
        let extracted = val
            .get("text")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        return extracted;
    }
    Some(trimmed.to_string())
}

#[derive(Clone)]
enum CloudSttKeySource {
    EnvVar(&'static str),
    Profile(soteria_storage::ProviderProfile),
}

struct CloudSttResolution {
    provider_label: &'static str,
    endpoint_url: String,
    default_model: String,
    key_source: CloudSttKeySource,
}

fn non_empty_env(name: &str) -> bool {
    std::env::var(name)
        .ok()
        .is_some_and(|v| !v.trim().is_empty())
}

fn resolve_cloud_stt_metadata(
    db: &soteria_storage::StorageDb,
    explicit_endpoint: Option<&str>,
) -> Option<CloudSttResolution> {
    let explicit = explicit_endpoint.map(str::trim).filter(|s| !s.is_empty());

    // 1. Explicit dedicated STT env key
    if non_empty_env("SOTERIA_STT_API_KEY") {
        let ep = explicit.unwrap_or(DEFAULT_OPENAI_STT_ENDPOINT);
        let is_groq = ep.to_ascii_lowercase().contains("groq.com");
        return Some(CloudSttResolution {
            provider_label: if is_groq { "groq" } else { "custom" },
            endpoint_url: ep.to_string(),
            default_model: if is_groq {
                DEFAULT_GROQ_STT_MODEL.to_string()
            } else {
                DEFAULT_OPENAI_STT_MODEL.to_string()
            },
            key_source: CloudSttKeySource::EnvVar("SOTERIA_STT_API_KEY"),
        });
    }

    // 2. Groq env key (fastest Whisper cloud)
    if non_empty_env("GROQ_API_KEY")
        && explicit.is_none_or(|e| e.to_ascii_lowercase().contains("groq"))
    {
        return Some(CloudSttResolution {
            provider_label: "groq",
            endpoint_url: explicit.unwrap_or(DEFAULT_GROQ_STT_ENDPOINT).to_string(),
            default_model: DEFAULT_GROQ_STT_MODEL.to_string(),
            key_source: CloudSttKeySource::EnvVar("GROQ_API_KEY"),
        });
    }

    // 3. OpenAI env key
    if non_empty_env("OPENAI_API_KEY")
        && explicit.is_none_or(|e| e.to_ascii_lowercase().contains("openai"))
    {
        return Some(CloudSttResolution {
            provider_label: "openai",
            endpoint_url: explicit.unwrap_or(DEFAULT_OPENAI_STT_ENDPOINT).to_string(),
            default_model: DEFAULT_OPENAI_STT_MODEL.to_string(),
            key_source: CloudSttKeySource::EnvVar("OPENAI_API_KEY"),
        });
    }

    // 4. Saved provider profiles (metadata check ONLY — zero Keychain prompt during status!)
    if let Ok(profiles) = db.profiles() {
        let explicit_host = explicit
            .and_then(|e| url::Url::parse(e).ok())
            .and_then(|u| u.host_str().map(str::to_ascii_lowercase));
        let matching_profile = profiles
            .iter()
            .find(|p| {
                if p.credential == "none" {
                    return false;
                }
                if let Some(ref host) = explicit_host
                    && let Ok(pu) = url::Url::parse(&p.endpoint)
                    && pu.host_str().is_some_and(|h| h.eq_ignore_ascii_case(host))
                {
                    return true;
                }
                p.provider.eq_ignore_ascii_case("groq")
                    || p.endpoint.to_ascii_lowercase().contains("groq.com")
            })
            .or_else(|| {
                profiles.iter().find(|p| {
                    p.credential != "none"
                        && (p.provider.eq_ignore_ascii_case("openai")
                            || p.endpoint.to_ascii_lowercase().contains("api.openai.com"))
                })
            });

        if let Some(profile) = matching_profile {
            let is_groq = profile.provider.eq_ignore_ascii_case("groq")
                || profile.endpoint.to_ascii_lowercase().contains("groq.com");
            let is_openai = profile.provider.eq_ignore_ascii_case("openai")
                || profile
                    .endpoint
                    .to_ascii_lowercase()
                    .contains("api.openai.com");
            let ep = explicit.map(str::to_string).unwrap_or_else(|| {
                if is_groq {
                    DEFAULT_GROQ_STT_ENDPOINT.to_string()
                } else if is_openai {
                    DEFAULT_OPENAI_STT_ENDPOINT.to_string()
                } else {
                    profile.endpoint.clone()
                }
            });
            return Some(CloudSttResolution {
                provider_label: if is_groq {
                    "groq"
                } else if is_openai {
                    "openai"
                } else {
                    "custom"
                },
                endpoint_url: ep,
                default_model: if is_groq {
                    DEFAULT_GROQ_STT_MODEL.to_string()
                } else {
                    DEFAULT_OPENAI_STT_MODEL.to_string()
                },
                key_source: CloudSttKeySource::Profile(profile.clone()),
            });
        }
    }

    None
}

fn read_cloud_stt_secret(
    db: &soteria_storage::StorageDb,
    source: &CloudSttKeySource,
) -> Result<String, String> {
    match source {
        CloudSttKeySource::EnvVar(name) => std::env::var(name)
            .ok()
            .filter(|v| !v.trim().is_empty())
            .ok_or_else(|| format!("Environment variable {name} is empty.")),
        CloudSttKeySource::Profile(p) => {
            if p.credential == "environment" {
                let is_groq = p.provider.eq_ignore_ascii_case("groq")
                    || p.endpoint.to_ascii_lowercase().contains("groq.com");
                let env_name = if is_groq {
                    "GROQ_API_KEY"
                } else {
                    "OPENAI_API_KEY"
                };
                return std::env::var(env_name)
                    .ok()
                    .filter(|v| !v.trim().is_empty())
                    .ok_or_else(|| format!("Missing {env_name} for STT profile."));
            }
            if uuid::Uuid::parse_str(&p.credential).is_ok() {
                #[cfg(target_os = "macos")]
                {
                    use sha2::Digest;
                    let canonical = db
                        .config_dir()
                        .canonicalize()
                        .map_err(|_| "Cannot identify provider configuration directory.")?;
                    let context = format!(
                        "{:?}\0{}\0{}\0{}\0{}",
                        canonical, p.id, p.provider, p.endpoint, p.credential
                    );
                    let acct = hex::encode(sha2::Sha256::digest(context.as_bytes()));
                    let bytes = security_framework::passwords::get_generic_password(
                        "Soteria Provider",
                        &acct,
                    )
                    .map_err(|err| {
                        let code = err.code();
                        if matches!(code, -128 | -25293 | -25308) {
                            "macOS Keychain access denied for STT provider key.".to_string()
                        } else {
                            "STT provider key unavailable in Keychain.".to_string()
                        }
                    })?;
                    return String::from_utf8(bytes)
                        .map_err(|_| "Invalid UTF-8 credential in Keychain.".to_string());
                }
                #[cfg(not(target_os = "macos"))]
                {
                    let _ = db;
                    return Err("Keychain credential lookup requires macOS.".into());
                }
            }
            Err("No usable credential configured for cloud Whisper.".into())
        }
    }
}

fn find_executable_in_paths(name: &str) -> Option<std::path::PathBuf> {
    let mut dirs: Vec<std::path::PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    for extra in ["/opt/homebrew/bin", "/usr/local/bin"] {
        let p = std::path::PathBuf::from(extra);
        if !dirs.iter().any(|d| d == &p) {
            dirs.push(p);
        }
    }
    dirs.into_iter()
        .map(|d| d.join(name))
        .find(|cand| cand.is_file())
}

fn detect_local_whisper_binary() -> Option<(&'static str, std::path::PathBuf)> {
    for bin in ["whisper-cli", "whisper-cpp", "mlx_whisper"] {
        if let Some(path) = find_executable_in_paths(bin) {
            return Some((bin, path));
        }
    }
    None
}

fn find_local_whisper_cpp_model() -> Option<std::path::PathBuf> {
    if let Some(explicit) = std::env::var_os("SOTERIA_WHISPER_MODEL") {
        let p = std::path::PathBuf::from(explicit);
        if p.is_file() {
            return Some(p);
        }
    }
    let mut search_dirs: Vec<std::path::PathBuf> = vec![
        std::path::PathBuf::from("/opt/homebrew/share/whisper-cpp"),
        std::path::PathBuf::from("/usr/local/share/whisper-cpp"),
    ];
    if let Some(home) = std::env::var_os("HOME") {
        let h = std::path::PathBuf::from(home);
        search_dirs.push(h.join(".cache/whisper"));
        search_dirs.push(h.join(".soteria/models"));
    }
    for dir in search_dirs {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file()
                && path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("bin"))
                && path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("ggml-"))
            {
                return Some(path);
            }
        }
    }
    None
}

async fn probe_local_http_server(endpoint_url: &str) -> bool {
    let Ok(parsed) = url::Url::parse(endpoint_url) else {
        return false;
    };
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let is_loopback = matches!(host, "127.0.0.1" | "localhost" | "[::1]");
    if !is_loopback && parsed.scheme() != "https" {
        return false;
    }
    let port = parsed
        .port_or_known_default()
        .unwrap_or(if parsed.scheme() == "https" { 443 } else { 80 });
    let addr = format!("{host}:{port}");
    matches!(
        tokio::time::timeout(
            std::time::Duration::from_millis(120),
            tokio::net::TcpStream::connect(&addr),
        )
        .await,
        Ok(Ok(_))
    )
}

/// Probes available Wingman STT engines using metadata only (zero Keychain prompts, zero secrets).
pub async fn probe_wingman_stt_status(
    db: &soteria_storage::StorageDb,
    local_endpoint: Option<&str>,
) -> WingmanSttStatus {
    let cloud_meta = resolve_cloud_stt_metadata(db, None);
    let local_url = local_endpoint
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_LOCAL_WHISPER_ENDPOINT);
    let local_http_up = probe_local_http_server(local_url).await;
    let (local_ready, local_backend, local_hint) = if local_http_up {
        (true, Some("http".to_string()), None)
    } else if let Some((bin_name, _)) = detect_local_whisper_binary() {
        (true, Some(bin_name.to_string()), None)
    } else {
        (
            false,
            None,
            Some(
                "Install whisper-cli (brew install whisper-cpp) or mlx-whisper, or run a local Whisper server on 127.0.0.1:8178."
                    .to_string(),
            ),
        )
    };

    WingmanSttStatus {
        apple_enhanced: true,
        apple_on_device: true,
        cloud_whisper_ready: cloud_meta.is_some(),
        cloud_provider: cloud_meta.as_ref().map(|m| m.provider_label.to_string()),
        cloud_default_model: cloud_meta.map(|m| m.default_model),
        local_whisper_ready: local_ready,
        local_whisper_backend: local_backend,
        local_whisper_hint: local_hint,
    }
}

fn stt_error(
    engine_used: &str,
    started: std::time::Instant,
    error_kind: &str,
    message: impl Into<String>,
) -> WingmanTranscribeResponse {
    WingmanTranscribeResponse {
        ok: false,
        text: String::new(),
        engine_used: engine_used.to_string(),
        latency_ms: started.elapsed().as_millis() as u64,
        error_kind: Some(error_kind.to_string()),
        message: Some(message.into()),
    }
}

/// Executes a backend-backed Wingman audio transcription (`cloud_whisper` or `local_whisper`).
/// Never logs or returns API keys/credentials.
pub async fn transcribe_wingman_audio(
    db: &soteria_storage::StorageDb,
    req: WingmanTranscribeRequest,
) -> WingmanTranscribeResponse {
    use base64::Engine;
    let started = std::time::Instant::now();
    let engine = req.engine.trim().to_ascii_lowercase();
    if engine != "cloud_whisper" && engine != "local_whisper" {
        return stt_error(
            if engine.is_empty() {
                "unknown"
            } else {
                &engine
            },
            started,
            "invalid_input",
            "Specify engine as 'cloud_whisper' or 'local_whisper'.",
        );
    }

    let b64 = req.audio_base64.trim();
    if b64.is_empty() {
        return stt_error(&engine, started, "invalid_input", "Audio payload is empty.");
    }
    let audio_bytes = match base64::engine::general_purpose::STANDARD.decode(b64) {
        Ok(bytes) => bytes,
        Err(_) => {
            return stt_error(
                &engine,
                started,
                "invalid_input",
                "Audio payload is not valid base64.",
            );
        }
    };
    if audio_bytes.is_empty() || audio_bytes.len() > MAX_STT_AUDIO_BYTES {
        return stt_error(
            &engine,
            started,
            "invalid_input",
            "Audio clip must be between 1 byte and 12 MB.",
        );
    }

    let format = req.format.trim().to_ascii_lowercase();
    let clean_format = if format.is_empty() {
        "wav".to_string()
    } else {
        format
    };

    if engine == "cloud_whisper" {
        let Some(meta) = resolve_cloud_stt_metadata(db, req.endpoint.as_deref()) else {
            return stt_error(
                "cloud_whisper",
                started,
                "unconfigured",
                "No Cloud Whisper API key configured. Add a Groq or OpenAI provider profile (or set GROQ_API_KEY / OPENAI_API_KEY).",
            );
        };
        let endpoint_url = match normalize_whisper_endpoint(
            req.endpoint.as_deref().unwrap_or(&meta.endpoint_url),
            &meta.endpoint_url,
        ) {
            Ok(u) => u,
            Err(e) => return stt_error("cloud_whisper", started, "invalid_input", e),
        };
        let api_key = match read_cloud_stt_secret(db, &meta.key_source) {
            Ok(k) => k,
            Err(e) => {
                let kind = classify_wingman_error_message(&e);
                return stt_error("cloud_whisper", started, kind, e);
            }
        };
        let model = req
            .model
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&meta.default_model);
        let engine_used = format!("cloud_whisper:{}", meta.provider_label);
        let boundary = format!("soteria-stt-{}", uuid::Uuid::new_v4().simple());
        let (content_type, body) = build_whisper_multipart_body(
            &boundary,
            &audio_bytes,
            &clean_format,
            model,
            req.language.as_deref(),
            req.prompt.as_deref(),
        );
        let client = match reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(20))
            .build()
        {
            Ok(c) => c,
            Err(e) => return stt_error(&engine_used, started, "transport", e.to_string()),
        };
        let resp = match client
            .post(&endpoint_url)
            .header(reqwest::header::AUTHORIZATION, format!("Bearer {api_key}"))
            .header(reqwest::header::CONTENT_TYPE, content_type)
            .body(body)
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => {
                let kind = if e.is_timeout() {
                    "timeout"
                } else {
                    "transport"
                };
                return stt_error(
                    &engine_used,
                    started,
                    kind,
                    "Cloud Whisper request failed — falling back to Apple Speech.",
                );
            }
        };
        let status = resp.status();
        let resp_body = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            let kind = match status.as_u16() {
                401 | 403 => "auth",
                429 => "rate_limit",
                _ => "transport",
            };
            return stt_error(
                &engine_used,
                started,
                kind,
                format!("Cloud Whisper returned HTTP {}.", status.as_u16()),
            );
        }
        let text = extract_transcript_text(&resp_body).unwrap_or_default();
        return WingmanTranscribeResponse {
            ok: true,
            text,
            engine_used,
            latency_ms: started.elapsed().as_millis() as u64,
            error_kind: None,
            message: None,
        };
    }

    // local_whisper: prefer local HTTP Whisper server, then CLI (`whisper-cli` / `whisper-cpp` / `mlx_whisper`).
    let candidate_endpoint = req
        .endpoint
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_LOCAL_WHISPER_ENDPOINT);
    if let Ok(local_url) =
        normalize_whisper_endpoint(candidate_endpoint, DEFAULT_LOCAL_WHISPER_ENDPOINT)
        && probe_local_http_server(&local_url).await
    {
        let model = req
            .model
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("whisper-1");
        let boundary = format!("soteria-local-stt-{}", uuid::Uuid::new_v4().simple());
        let (content_type, body) = build_whisper_multipart_body(
            &boundary,
            &audio_bytes,
            &clean_format,
            model,
            req.language.as_deref(),
            req.prompt.as_deref(),
        );
        if let Ok(client) = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(25))
            .build()
            && let Ok(resp) = client
                .post(&local_url)
                .header(reqwest::header::CONTENT_TYPE, content_type)
                .body(body)
                .send()
                .await
        {
            if resp.status().is_success() {
                let raw = resp.text().await.unwrap_or_default();
                let text = extract_transcript_text(&raw).unwrap_or_default();
                return WingmanTranscribeResponse {
                    ok: true,
                    text,
                    engine_used: "local_whisper:http".into(),
                    latency_ms: started.elapsed().as_millis() as u64,
                    error_kind: None,
                    message: None,
                };
            }
            return stt_error(
                "local_whisper:http",
                started,
                "transport",
                format!(
                    "Local Whisper server returned HTTP {}.",
                    resp.status().as_u16()
                ),
            );
        }
    }

    let Some((bin_name, bin_path)) = detect_local_whisper_binary() else {
        return stt_error(
            "local_whisper",
            started,
            "unconfigured",
            "Local Whisper not found. Install whisper-cli (brew install whisper-cpp) or mlx-whisper, or run a server on 127.0.0.1:8178.",
        );
    };

    let tmp_wav = std::env::temp_dir().join(format!(
        "soteria-stt-{}.{clean_format}",
        uuid::Uuid::new_v4().simple()
    ));
    if let Err(e) = std::fs::write(&tmp_wav, &audio_bytes) {
        return stt_error("local_whisper", started, "unknown", e.to_string());
    }
    let _wav_guard = TempPathGuard(tmp_wav.clone());
    let engine_used = format!("local_whisper:{bin_name}");

    let cli_res = if bin_name == "mlx_whisper" {
        let out_dir =
            std::env::temp_dir().join(format!("soteria-mlx-{}", uuid::Uuid::new_v4().simple()));
        let _ = std::fs::create_dir_all(&out_dir);
        let _dir_guard = TempPathGuard(out_dir.clone());
        let mut cmd = tokio::process::Command::new(&bin_path);
        cmd.arg(&tmp_wav)
            .args(["--output-format", "txt", "--output-dir"])
            .arg(&out_dir);
        if let Some(m) = req
            .model
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            cmd.args(["--model", m]);
        }
        if let Some(lang) = req
            .language
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            cmd.args(["--language", lang]);
        }
        match tokio::time::timeout(std::time::Duration::from_secs(30), cmd.output()).await {
            Ok(Ok(out)) if out.status.success() => {
                let txt_file = out_dir.join(
                    tmp_wav
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_string()
                        + ".txt",
                );
                std::fs::read_to_string(txt_file)
                    .ok()
                    .and_then(|s| extract_transcript_text(&s))
                    .ok_or_else(|| "mlx_whisper produced no text output.".to_string())
            }
            Ok(Ok(out)) => Err(format!(
                "mlx_whisper exited with status {}.",
                out.status.code().unwrap_or(-1)
            )),
            Ok(Err(e)) => Err(e.to_string()),
            Err(_) => Err("mlx_whisper timed out.".to_string()),
        }
    } else {
        let Some(model_path) = req
            .model
            .as_deref()
            .map(std::path::PathBuf::from)
            .filter(|p| p.is_file())
            .or_else(find_local_whisper_cpp_model)
        else {
            return stt_error(
                &engine_used,
                started,
                "unconfigured",
                "Local whisper-cli found, but no ggml-*.bin model was found. Set SOTERIA_WHISPER_MODEL or place a model in ~/.cache/whisper.",
            );
        };
        let mut cmd = tokio::process::Command::new(&bin_path);
        cmd.args(["-m"])
            .arg(model_path)
            .args(["-f"])
            .arg(&tmp_wav)
            .arg("--no-timestamps");
        if let Some(lang) = req
            .language
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            cmd.args(["-l", lang]);
        }
        match tokio::time::timeout(std::time::Duration::from_secs(30), cmd.output()).await {
            Ok(Ok(out)) if out.status.success() => {
                let stdout = String::from_utf8_lossy(&out.stdout);
                extract_transcript_text(&stdout)
                    .ok_or_else(|| "whisper-cli produced no text output.".to_string())
            }
            Ok(Ok(out)) => Err(format!(
                "{bin_name} exited with status {}.",
                out.status.code().unwrap_or(-1)
            )),
            Ok(Err(e)) => Err(e.to_string()),
            Err(_) => Err(format!("{bin_name} timed out.")),
        }
    };

    match cli_res {
        Ok(text) => WingmanTranscribeResponse {
            ok: true,
            text,
            engine_used,
            latency_ms: started.elapsed().as_millis() as u64,
            error_kind: None,
            message: None,
        },
        Err(msg) => {
            let kind = classify_wingman_error_message(&msg);
            stt_error(&engine_used, started, kind, msg)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use soteria_providers::ProviderKind;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct ScriptedWingmanProvider {
        seen_requests: Mutex<Vec<Vec<ProviderMessage>>>,
        call_index: AtomicUsize,
        script: Vec<(String, Vec<ToolCallItem>)>,
    }

    impl ScriptedWingmanProvider {
        fn new(script: Vec<(String, Vec<ToolCallItem>)>) -> Self {
            Self {
                seen_requests: Mutex::new(Vec::new()),
                call_index: AtomicUsize::new(0),
                script,
            }
        }
    }

    #[async_trait]
    impl ProviderAdapter for ScriptedWingmanProvider {
        fn kind(&self) -> ProviderKind {
            ProviderKind::OpenAiCompatible
        }
        fn model(&self) -> &str {
            "fast-wingman-test"
        }
        async fn stream_chat(
            &self,
            req: ProviderChatRequest,
            tx: mpsc::Sender<StreamChunk>,
            _cancel: CancellationToken,
        ) -> Result<(), ProviderError> {
            self.seen_requests.lock().unwrap().push(req.messages);
            let idx = self.call_index.fetch_add(1, Ordering::SeqCst);
            let (text, tools) = self
                .script
                .get(idx)
                .cloned()
                .unwrap_or_else(|| ("Done.".into(), Vec::new()));
            if !text.is_empty() {
                let _ = tx.send(StreamChunk::TextDelta(text)).await;
            }
            for tc in tools {
                let _ = tx.send(StreamChunk::ToolCall(tc)).await;
            }
            let _ = tx
                .send(StreamChunk::Done {
                    finish_reason: "stop".into(),
                })
                .await;
            Ok(())
        }
    }

    struct MockHostBridge {
        calls: Mutex<Vec<WingmanActionRequest>>,
    }

    static TEST_HOST_BRIDGE_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    struct TestHostBridgeGuard(#[allow(dead_code)] tokio::sync::MutexGuard<'static, ()>);

    impl Drop for TestHostBridgeGuard {
        fn drop(&mut self) {
            register_host_wingman_bridge(None);
        }
    }

    async fn install_test_host_bridge(bridge: Arc<dyn HostWingmanBridge>) -> TestHostBridgeGuard {
        let guard = TEST_HOST_BRIDGE_LOCK.lock().await;
        register_host_wingman_bridge(Some(bridge));
        TestHostBridgeGuard(guard)
    }

    impl HostWingmanBridge for MockHostBridge {
        fn execute<'a>(
            &'a self,
            req: WingmanActionRequest,
        ) -> Pin<Box<dyn Future<Output = Result<WingmanActionResponse, String>> + Send + 'a>>
        {
            Box::pin(async move {
                self.calls.lock().unwrap().push(req.clone());
                Ok(WingmanActionResponse {
                    ok: true,
                    summary: format!("{} executed", req.action),
                    app_used: req.app.or_else(|| Some("Gemini".into())),
                    screen_jpeg_base64: Some("ZmFrZS1qcGVn".into()),
                    screen_summary: Some(
                        "Display logical size: 1710x1112\n- Gemini @(500, 800)".into(),
                    ),
                    anchor_rect: None,
                    ..Default::default()
                })
            })
        }
    }

    #[tokio::test]
    async fn new_flow_id_wipes_previous_session_instructions_completely() {
        let engine = WingmanFlowEngine::new();
        let flow_a = engine.start_new_flow(Some("flow-session-1"));

        let provider_a = Arc::new(ScriptedWingmanProvider::new(vec![(
            "Working on Gemini prompt.".into(),
            Vec::new(),
        )]));
        engine
            .run_turn(
                provider_a,
                None,
                WingmanTurnInput {
                    flow_id: flow_a,
                    prompt: "type its good but can be a lot better in Gemini".into(),
                    screen_jpeg_base64: None,
                    screen_media_type: None,
                    screen_summary: Some("Gemini open".into()),
                },
                |_| {},
            )
            .await
            .unwrap();
        assert_eq!(engine.exchange_count(), 1);

        // User closes & re-opens Wingman (new flow_id!) and says "hi":
        // MUST have zero old messages from flow-session-1!
        let flow_b = engine.start_new_flow(Some("flow-session-2"));
        assert_eq!(engine.exchange_count(), 0);

        let provider_b = Arc::new(ScriptedWingmanProvider::new(vec![(
            "<think>internal</think>Hey! What do you want to work on?".into(),
            Vec::new(),
        )]));
        let deltas = Arc::new(Mutex::new(String::new()));
        let deltas_clone = Arc::clone(&deltas);
        engine
            .run_turn(
                provider_b.clone(),
                None,
                WingmanTurnInput {
                    flow_id: flow_b,
                    prompt: "hi".into(),
                    screen_jpeg_base64: None,
                    screen_media_type: None,
                    screen_summary: None,
                },
                move |ev| {
                    if let WingmanStreamEvent::TextDelta { delta, .. } = ev {
                        deltas_clone.lock().unwrap().push_str(&delta);
                    }
                },
            )
            .await
            .unwrap();

        let sent = provider_b.seen_requests.lock().unwrap();
        assert_eq!(sent.len(), 1);
        // Only System + current User("hi") — ZERO prior Gemini instructions!
        assert_eq!(sent[0].len(), 2);
        let dumped = serde_json::to_string(&sent[0]).unwrap();
        assert!(!dumped.contains("can be a lot better"));
        // Think tags stripped cleanly!
        assert_eq!(
            deltas.lock().unwrap().as_str(),
            "Hey! What do you want to work on?"
        );
    }

    #[tokio::test]
    async fn direct_type_action_executes_via_host_bridge_in_one_step() {
        let bridge = Arc::new(MockHostBridge {
            calls: Mutex::new(Vec::new()),
        });
        let _bridge_guard = install_test_host_bridge(bridge.clone()).await;

        let engine = WingmanFlowEngine::new();
        let flow = engine.start_new_flow(Some("flow-action"));
        let provider = Arc::new(ScriptedWingmanProvider::new(vec![
            (
                String::new(),
                vec![ToolCallItem {
                    id: "call_1".into(),
                    name: "type_text".into(),
                    arguments: json!({
                        "x": 520.0,
                        "y": 840.0,
                        "app": "Gemini",
                        "text": "its good",
                        "submit": true
                    }),
                    thought_signature: None,
                }],
            ),
            ("Sent.".into(), Vec::new()),
        ]));

        let completed = Arc::new(Mutex::new(None));
        let completed_clone = Arc::clone(&completed);
        engine
            .run_turn(
                provider,
                None,
                WingmanTurnInput {
                    flow_id: flow,
                    prompt: "type its good in Gemini".into(),
                    screen_jpeg_base64: Some("aW5pdA==".into()),
                    screen_media_type: Some("image/jpeg".into()),
                    screen_summary: Some("Display logical size: 1710x1112".into()),
                },
                move |ev| {
                    if let WingmanStreamEvent::Completed {
                        reply,
                        actions,
                        apps_used,
                        ..
                    } = ev
                    {
                        *completed_clone.lock().unwrap() = Some((reply, actions, apps_used));
                    }
                },
            )
            .await
            .unwrap();

        drop(_bridge_guard);

        let recorded_calls = bridge.calls.lock().unwrap();
        assert_eq!(recorded_calls.len(), 1);
        assert_eq!(recorded_calls[0].action, "type_text");
        assert_eq!(recorded_calls[0].text.as_deref(), Some("its good"));
        assert_eq!(recorded_calls[0].submit, Some(true));

        let (reply, actions, apps) = completed.lock().unwrap().clone().unwrap();
        assert_eq!(reply, "Sent.");
        assert_eq!(actions, vec!["type_text executed"]);
        assert_eq!(apps, vec!["Gemini"]);
    }

    struct CancellingAfterFirstStepProvider {
        engine: Arc<WingmanFlowEngine>,
        call_index: AtomicUsize,
    }

    #[async_trait]
    impl ProviderAdapter for CancellingAfterFirstStepProvider {
        fn kind(&self) -> ProviderKind {
            ProviderKind::OpenAiCompatible
        }
        fn model(&self) -> &str {
            "fast-wingman-test"
        }
        async fn stream_chat(
            &self,
            _req: ProviderChatRequest,
            tx: mpsc::Sender<StreamChunk>,
            _cancel: CancellationToken,
        ) -> Result<(), ProviderError> {
            let idx = self.call_index.fetch_add(1, Ordering::SeqCst);
            if idx == 0 {
                let _ = tx
                    .send(StreamChunk::ToolCall(ToolCallItem {
                        id: "call_click_1".into(),
                        name: "click".into(),
                        arguments: json!({ "x": 320.0, "y": 410.0, "app": "Safari" }),
                        thought_signature: None,
                    }))
                    .await;
                let _ = tx
                    .send(StreamChunk::Done {
                        finish_reason: "tool_calls".into(),
                    })
                    .await;
            } else {
                // Simulate user redirecting mid-turn right after the first action executed.
                self.engine.cancel_active_turn();
                let _ = tx
                    .send(StreamChunk::Done {
                        finish_reason: "stop".into(),
                    })
                    .await;
            }
            Ok(())
        }
    }

    #[tokio::test]
    async fn mid_turn_redirect_in_same_flow_preserves_interrupted_actions() {
        let engine = Arc::new(WingmanFlowEngine::new());
        let bridge = Arc::new(MockHostBridge {
            calls: Mutex::new(Vec::new()),
        });
        let _bridge_guard = install_test_host_bridge(bridge).await;

        let flow = engine.start_new_flow(Some("flow-redirect"));
        let provider_1 = Arc::new(CancellingAfterFirstStepProvider {
            engine: Arc::clone(&engine),
            call_index: AtomicUsize::new(0),
        });

        engine
            .run_turn(
                provider_1,
                None,
                WingmanTurnInput {
                    flow_id: flow.clone(),
                    prompt: "click the blue button in Safari".into(),
                    screen_jpeg_base64: None,
                    screen_media_type: None,
                    screen_summary: Some("Safari open".into()),
                },
                |_| {},
            )
            .await
            .unwrap();

        drop(_bridge_guard);

        // Interrupted turn must still be recorded in the same flow's exchanges.
        assert_eq!(engine.exchange_count(), 1);

        // Now send a follow-up steering prompt in the SAME flow_id.
        let provider_2 = Arc::new(ScriptedWingmanProvider::new(vec![(
            "Got it, clicking the other one.".into(),
            Vec::new(),
        )]));
        engine
            .run_turn(
                provider_2.clone(),
                None,
                WingmanTurnInput {
                    flow_id: flow,
                    prompt: "no, click the other one".into(),
                    screen_jpeg_base64: None,
                    screen_media_type: None,
                    screen_summary: Some("Safari open".into()),
                },
                |_| {},
            )
            .await
            .unwrap();

        let sent = provider_2.seen_requests.lock().unwrap();
        assert_eq!(sent.len(), 1);
        let dumped = serde_json::to_string(&sent[0]).unwrap();
        assert!(dumped.contains("click the blue button in Safari"));
        assert!(dumped.contains("click executed"));
        assert!(dumped.contains("no, click the other one"));

        // stop_and_clear() must still wipe all exchanges cleanly.
        engine.stop_and_clear();
        assert_eq!(engine.exchange_count(), 0);
    }

    struct SlowCancellableProvider {
        calls: AtomicUsize,
        started: Arc<Notify>,
    }

    #[async_trait]
    impl ProviderAdapter for SlowCancellableProvider {
        fn kind(&self) -> ProviderKind {
            ProviderKind::OpenAiCompatible
        }
        fn model(&self) -> &str {
            "fast-wingman-test"
        }
        async fn stream_chat(
            &self,
            _req: ProviderChatRequest,
            _tx: mpsc::Sender<StreamChunk>,
            cancel: CancellationToken,
        ) -> Result<(), ProviderError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.started.notify_waiters();
            tokio::select! {
                _ = cancel.cancelled() => Err(ProviderError::Cancelled),
                _ = tokio::time::sleep(std::time::Duration::from_secs(10)) => Ok(()),
            }
        }
    }

    #[tokio::test]
    async fn fast_path_stop_pause_resume_interrupts_without_llm_under_50ms() {
        let engine = Arc::new(WingmanFlowEngine::new());
        let flow = engine.start_new_flow(Some("flow-fast-interrupt"));
        let started = Arc::new(Notify::new());
        let provider = Arc::new(SlowCancellableProvider {
            calls: AtomicUsize::new(0),
            started: Arc::clone(&started),
        });

        let eng_bg = Arc::clone(&engine);
        let prov_bg = Arc::clone(&provider);
        let flow_bg = flow.clone();
        let worker = tokio::spawn(async move {
            eng_bg
                .run_turn(
                    prov_bg,
                    None,
                    WingmanTurnInput {
                        flow_id: flow_bg,
                        prompt: "organize my desktop".into(),
                        screen_jpeg_base64: None,
                        screen_media_type: None,
                        screen_summary: None,
                    },
                    |_| {},
                )
                .await
        });

        started.notified().await;

        let t0 = std::time::Instant::now();
        let paused = engine.handle_live_input(&flow, "pause");
        assert!(t0.elapsed().as_millis() < 50);
        match paused {
            LiveInputOutcome::Paused { state } => {
                assert_eq!(state.phase, WingmanTaskPhase::Paused);
            }
            other => panic!("expected Paused, got {other:?}"),
        }

        let t1 = std::time::Instant::now();
        let resumed = engine.handle_live_input(&flow, "resume");
        assert!(t1.elapsed().as_millis() < 50);
        match resumed {
            LiveInputOutcome::Resumed { state } => {
                assert_eq!(state.phase, WingmanTaskPhase::Running);
            }
            other => panic!("expected Resumed, got {other:?}"),
        }

        let t2 = std::time::Instant::now();
        let stopped = engine.handle_live_input(&flow, "stop");
        assert!(t2.elapsed().as_millis() < 50);
        match stopped {
            LiveInputOutcome::Stopped { state } => {
                assert_eq!(state.phase, WingmanTaskPhase::Idle);
            }
            other => panic!("expected Stopped, got {other:?}"),
        }

        // Zero additional LLM calls were made for pause/resume/stop.
        assert_eq!(provider.calls.load(Ordering::SeqCst), 1);
        let _ = tokio::time::timeout(std::time::Duration::from_secs(1), worker)
            .await
            .expect("worker must terminate promptly after fast-path stop");
    }

    struct TwoStepSteerableProvider {
        step: AtomicUsize,
        step1_entered: Arc<Notify>,
        allow_step2: Arc<Notify>,
        seen_requests: Mutex<Vec<Vec<ProviderMessage>>>,
    }

    #[async_trait]
    impl ProviderAdapter for TwoStepSteerableProvider {
        fn kind(&self) -> ProviderKind {
            ProviderKind::OpenAiCompatible
        }
        fn model(&self) -> &str {
            "fast-wingman-test"
        }
        async fn stream_chat(
            &self,
            req: ProviderChatRequest,
            tx: mpsc::Sender<StreamChunk>,
            _cancel: CancellationToken,
        ) -> Result<(), ProviderError> {
            self.seen_requests.lock().unwrap().push(req.messages);
            let idx = self.step.fetch_add(1, Ordering::SeqCst);
            if idx == 0 {
                self.step1_entered.notify_waiters();
                self.allow_step2.notified().await;
                let _ = tx
                    .send(StreamChunk::ToolCall(ToolCallItem {
                        id: "call_open_1".into(),
                        name: "open_app".into(),
                        arguments: json!({ "app_name": "Safari" }),
                        thought_signature: None,
                    }))
                    .await;
                let _ = tx
                    .send(StreamChunk::Done {
                        finish_reason: "tool_calls".into(),
                    })
                    .await;
            } else {
                let _ = tx
                    .send(StreamChunk::TextDelta("Switched to Brave.".into()))
                    .await;
                let _ = tx
                    .send(StreamChunk::Done {
                        finish_reason: "stop".into(),
                    })
                    .await;
            }
            Ok(())
        }
    }

    #[tokio::test]
    async fn live_status_query_and_mid_flight_steer_alter_next_step_without_killing_worker() {
        let engine = Arc::new(WingmanFlowEngine::new());
        let bridge = Arc::new(MockHostBridge {
            calls: Mutex::new(Vec::new()),
        });
        let _bridge_guard = install_test_host_bridge(bridge).await;

        let flow = engine.start_new_flow(Some("flow-steer-and-status"));
        let step1_entered = Arc::new(Notify::new());
        let allow_step2 = Arc::new(Notify::new());
        let provider = Arc::new(TwoStepSteerableProvider {
            step: AtomicUsize::new(0),
            step1_entered: Arc::clone(&step1_entered),
            allow_step2: Arc::clone(&allow_step2),
            seen_requests: Mutex::new(Vec::new()),
        });

        let eng_bg = Arc::clone(&engine);
        let prov_bg = Arc::clone(&provider);
        let flow_bg = flow.clone();
        let worker = tokio::spawn(async move {
            eng_bg
                .run_turn(
                    prov_bg,
                    None,
                    WingmanTurnInput {
                        flow_id: flow_bg,
                        prompt: "open browser and check docs".into(),
                        screen_jpeg_base64: None,
                        screen_media_type: None,
                        screen_summary: Some("Desktop".into()),
                    },
                    |_| {},
                )
                .await
        });

        step1_entered.notified().await;

        // 1. Live status query reads WingmanTaskState concurrently without interrupting the worker.
        match engine.handle_live_input(&flow, "what's the update?") {
            LiveInputOutcome::StatusReport { summary, state } => {
                assert_eq!(state.goal, "open browser and check docs");
                assert_eq!(state.phase, WingmanTaskPhase::Running);
                assert!(!summary.is_empty());
            }
            other => panic!("expected StatusReport, got {other:?}"),
        }

        // 2. Backchannel / filler utterances during an active task are silently ignored (never enqueued as UserSteer).
        for filler in [
            "yeah", "yes", "ok", "okay", "uh", "um", "hmm", "nice", "cool", "alright", "right",
            "Okay.", "hmm!",
        ] {
            assert_eq!(classify_live_input(filler), LiveInputIntent::Ignore);
            assert!(
                matches!(
                    engine.handle_live_input(&flow, filler),
                    LiveInputOutcome::Ignored
                ),
                "filler {filler:?} must be ignored while task is running"
            );
        }

        // 3. Mid-flight steering enqueues UserSteer without cancelling the active worker.
        match engine.handle_live_input(&flow, "use Brave instead") {
            LiveInputOutcome::Steered { text, ack, .. } => {
                assert_eq!(text, "use Brave instead");
                assert!(!ack.is_empty());
            }
            other => panic!("expected Steered, got {other:?}"),
        }

        // Release step 1 so the worker drains UserSteer before committing step 2.
        allow_step2.notify_waiters();
        worker.await.unwrap().unwrap();
        drop(_bridge_guard);

        let reqs = provider.seen_requests.lock().unwrap();
        assert_eq!(
            reqs.len(),
            2,
            "worker should complete both steps without dying"
        );
        let second_req_json = serde_json::to_string(&reqs[1]).unwrap();
        assert!(
            second_req_json.contains("LIVE USER STEERING")
                && second_req_json.contains("use Brave instead"),
            "second worker LLM step must receive the mid-flight steering injection"
        );
    }

    #[tokio::test]
    async fn continuous_session_reuses_single_id_preserves_context_and_bypasses_capture_for_conversational_followups()
     {
        let engine = Arc::new(WingmanFlowEngine::new());
        let sid1 = engine.resume_or_start_session(Some("live-session-1"), false);
        assert_eq!(sid1, "live-session-1");

        let provider = Arc::new(ScriptedWingmanProvider::new(vec![
            ("Opened Haven Music.".into(), Vec::new()),
            ("I opened Haven Music in Chrome.".into(), Vec::new()),
        ]));

        // Turn 1: visual/action prompt includes screen image
        engine
            .run_turn(
                provider.clone(),
                None,
                WingmanTurnInput {
                    flow_id: sid1.clone(),
                    prompt: "open havenmusic.in in Chrome".into(),
                    screen_jpeg_base64: Some("ZmFrZS1qcGVn".into()),
                    screen_media_type: Some("image/jpeg".into()),
                    screen_summary: Some("coords: normalized 0..1000".into()),
                },
                |_| {},
            )
            .await
            .unwrap();

        // Resuming the live session must keep the exact same session ID and exchange history
        let sid2 = engine.resume_or_start_session(Some(&sid1), false);
        assert_eq!(sid2, sid1);
        assert_eq!(engine.exchange_count(), 1);

        // Turn 2: pure conversational follow-up bypasses screen image/capture completely
        assert!(is_conversational_only_prompt("what did you just do?"));
        assert!(!is_conversational_only_prompt("click the blue button"));
        engine
            .run_turn(
                provider.clone(),
                None,
                WingmanTurnInput {
                    flow_id: sid2,
                    prompt: "what did you just do?".into(),
                    screen_jpeg_base64: Some("ZmFrZS1qcGVn".into()),
                    screen_media_type: Some("image/jpeg".into()),
                    screen_summary: Some("coords: normalized 0..1000".into()),
                },
                |_| {},
            )
            .await
            .unwrap();

        assert_eq!(engine.exchange_count(), 2);
        let reqs = provider.seen_requests.lock().unwrap();
        assert_eq!(reqs.len(), 2);
        // System prompt must stay byte-identical across turns for KV/prompt caching
        assert_eq!(
            serde_json::to_string(&reqs[0][0]).unwrap(),
            serde_json::to_string(&reqs[1][0]).unwrap()
        );
        // Turn 1 attached multimodal image; Turn 2 (conversational follow-up) bypassed it
        assert!(matches!(
            reqs[0].last().unwrap(),
            ProviderMessage::UserMultimodal { .. }
        ));
        assert!(matches!(
            reqs[1].last().unwrap(),
            ProviderMessage::User { .. }
        ));
        let turn2_dump = serde_json::to_string(&reqs[1]).unwrap();
        assert!(turn2_dump.contains("open havenmusic.in in Chrome"));
        assert!(turn2_dump.contains("Opened Haven Music."));
    }

    struct SteeringAfterFirstBatchActionBridge {
        engine: Arc<WingmanFlowEngine>,
        flow_id: String,
        calls: Mutex<Vec<WingmanActionRequest>>,
    }

    impl HostWingmanBridge for SteeringAfterFirstBatchActionBridge {
        fn execute<'a>(
            &'a self,
            req: WingmanActionRequest,
        ) -> Pin<Box<dyn Future<Output = Result<WingmanActionResponse, String>> + Send + 'a>>
        {
            Box::pin(async move {
                let mut guard = self.calls.lock().unwrap();
                guard.push(req.clone());
                let count = guard.len();
                drop(guard);
                if count == 1 {
                    let _ = self
                        .engine
                        .handle_live_input(&self.flow_id, "use safari instead");
                }
                Ok(WingmanActionResponse {
                    ok: true,
                    summary: format!("{} ok", req.action),
                    ..Default::default()
                })
            })
        }
    }

    #[tokio::test]
    async fn batched_actions_execute_sequentially_and_abort_immediately_on_mid_batch_steer() {
        let engine = Arc::new(WingmanFlowEngine::new());
        let flow = engine.start_new_flow(Some("flow-batch-steer"));
        let bridge = Arc::new(SteeringAfterFirstBatchActionBridge {
            engine: Arc::clone(&engine),
            flow_id: flow.clone(),
            calls: Mutex::new(Vec::new()),
        });
        let _bridge_guard = install_test_host_bridge(bridge.clone()).await;

        let provider = Arc::new(ScriptedWingmanProvider::new(vec![
            (
                String::new(),
                vec![ToolCallItem {
                    id: "call_batch_1".into(),
                    name: "batch_actions".into(),
                    arguments: json!({
                        "actions": [
                            { "action": "hotkey", "keys": "cmd+l" },
                            { "action": "type_text", "text": "havenmusic.in" },
                            { "action": "hotkey", "keys": "return" }
                        ]
                    }),
                    thought_signature: None,
                }],
            ),
            ("Switched to Safari.".into(), Vec::new()),
        ]));

        engine
            .run_turn(
                provider.clone(),
                None,
                WingmanTurnInput {
                    flow_id: flow,
                    prompt: "go to havenmusic.in".into(),
                    screen_jpeg_base64: None,
                    screen_media_type: None,
                    screen_summary: Some("Chrome open".into()),
                },
                |_| {},
            )
            .await
            .unwrap();

        drop(_bridge_guard);

        let executed = bridge.calls.lock().unwrap();
        assert_eq!(executed.len(), 1);
        assert_eq!(executed[0].action, "hotkey");
        assert_eq!(executed[0].skip_capture, Some(true));

        let reqs = provider.seen_requests.lock().unwrap();
        assert_eq!(reqs.len(), 2);
        let step2 = serde_json::to_string(&reqs[1]).unwrap();
        assert!(step2.contains("use safari instead"));
    }

    #[test]
    fn shared_click_physics_constants_and_display_mapper_parity() {
        use soteria_agent_s::macos_native;
        assert_eq!(macos_native::CLICK_ACTIVATION_POLL_MS, 10);
        assert_eq!(macos_native::CLICK_ACTIVATION_TIMEOUT_MS, 150);
        assert_eq!(macos_native::CLICK_ACTIVATION_SETTLE_MS, 25);
        assert_eq!(macos_native::CLICK_GLIDE_DURATION_MS, 70);
        assert_eq!(macos_native::CLICK_GLIDE_STEPS, 6);
        assert_eq!(macos_native::CLICK_HOVER_SETTLE_MS, 35);
        assert_eq!(macos_native::CLICK_PRESS_HOLD_MS, 30);
        assert_eq!(macos_native::CLICK_INTER_CLICK_GAP_MS, 25);
        assert_eq!(macos_native::CLICK_POST_SETTLE_MIN_MS, 150);
        assert_eq!(macos_native::CLICK_POST_SETTLE_MAX_MS, 250);

        // Secondary monitor with negative origin & clamping parity with Swift DisplayCoordinateMapper
        let (x, y) = macos_native::normalized_to_display_point(
            500.0, 250.0, -1920.0, -120.0, 1920.0, 1080.0,
        );
        assert!((x - (-960.0)).abs() < 0.01);
        assert!((y - 150.0).abs() < 0.01);

        let (cx, cy) = macos_native::normalized_to_display_point(
            -50.0, 1200.0, -1920.0, -120.0, 1920.0, 1080.0,
        );
        assert!((cx - (-1920.0)).abs() < 0.01);
        assert!((cy - 960.0).abs() < 0.01);
    }

    #[test]
    fn error_classification_categorizes_permission_timeout_drift_cancel_and_transport() {
        assert_eq!(
            classify_wingman_error_message("Screen Recording permission denied"),
            "permission_denied"
        );
        assert_eq!(
            classify_wingman_error_message("Accessibility TCC check failed"),
            "permission_denied"
        );
        assert_eq!(
            classify_wingman_error_message("Request timed out after 5s"),
            "timeout"
        );
        assert_eq!(
            classify_wingman_error_message("Target changed. No action sent."),
            "target_drift"
        );
        assert_eq!(
            classify_wingman_error_message("ComputerUse stopped"),
            "cancelled"
        );
        assert_eq!(
            classify_wingman_error_message("Missing x coordinate"),
            "invalid_input"
        );
        assert_eq!(
            classify_wingman_error_message("Network connection reset"),
            "transport"
        );
        assert_eq!(
            classify_wingman_error_message("Paused — retry loop detected"),
            "stuck_loop"
        );
        assert_eq!(
            classify_provider_error(&ProviderError::Transport("connection timed out".into())),
            "timeout"
        );
        assert_eq!(
            classify_provider_error(&ProviderError::Transport("broken pipe".into())),
            "transport"
        );
        assert_eq!(
            classify_provider_error(&ProviderError::Cancelled),
            "cancelled"
        );
        assert_eq!(
            classify_provider_error(&ProviderError::Unconfigured),
            "unconfigured"
        );
    }

    #[test]
    fn stuck_loop_breaker_pauses_on_identical_failures_and_unchanged_screen() {
        let mut guard = LoopGuard::default();
        let sig = canonical_action_sig("click", &json!({"x": 100.0, "y": 200.0}));
        // Slight 2px jitter lands in the same 5pt bucket.
        let jittered = canonical_action_sig("click", &json!({"x": 102.0, "y": 199.0}));
        assert_eq!(sig, jittered);

        assert!(
            guard
                .record("click", sig.clone(), false, None, false)
                .is_none()
        );
        assert!(
            guard
                .record("click", sig.clone(), false, None, false)
                .is_none()
        );
        let tripped = guard.record("click", sig.clone(), false, None, false);
        assert!(
            tripped
                .as_deref()
                .is_some_and(|m| m.contains("failed 3 times")),
            "expected failure circuit breaker on 3rd identical failure"
        );

        // Unchanged-screen repeat breaker trips on 4th identical mutating action.
        let mut screen_guard = LoopGuard::default();
        let h = screen_fingerprint(Some("same screen"), Some("ZmFrZQ=="));
        screen_guard.seed_screen(h);
        for _ in 0..3 {
            assert!(
                screen_guard
                    .record("click", sig.clone(), true, h, false)
                    .is_none()
            );
        }
        let unchanged_trip = screen_guard.record("click", sig.clone(), true, h, false);
        assert!(
            unchanged_trip
                .as_deref()
                .is_some_and(|m| m.contains("didn't change")),
            "expected unchanged-screen circuit breaker on 4th repeat"
        );

        // Non-mutating wait calls never trip the unchanged-screen breaker.
        let mut wait_guard = LoopGuard::default();
        wait_guard.seed_screen(h);
        for _ in 0..6 {
            assert!(
                wait_guard
                    .record("wait", "wait:200".into(), true, h, true)
                    .is_none()
            );
        }

        // Batch canonicalization captures sub-actions cleanly.
        let batch_sig = canonical_action_sig(
            "batch_actions",
            &json!({"actions":[{"action":"hotkey","keys":"CMD+L"},{"action":"wait","ms":100}]}),
        );
        assert!(batch_sig.starts_with("batch[hotkey(cmd+l)|"));
        assert!(is_valid_batch_sub_action("hotkey"));
        assert!(is_valid_batch_sub_action("double_click"));
        assert!(!is_valid_batch_sub_action("shell_exec"));
    }

    #[test]
    fn telemetry_fields_round_trip_backwards_compatibly() {
        // Legacy payload without any new fields must still deserialize cleanly.
        let legacy: WingmanActionResponse =
            serde_json::from_value(json!({"ok": true, "summary": "Clicked"})).unwrap();
        assert!(legacy.ok);
        assert_eq!(legacy.capture_ms, None);
        assert_eq!(legacy.exec_ms, None);
        assert_eq!(legacy.settle_ms, None);
        assert_eq!(legacy.frame_reused, None);
        assert_eq!(legacy.batched_count, None);
        assert_eq!(legacy.error_kind, None);

        // Full payload preserves every additive metric.
        let rich: WingmanActionResponse = serde_json::from_value(json!({
            "ok": true,
            "summary": "Clicked Chrome",
            "capture_ms": 14,
            "exec_ms": 38,
            "settle_ms": 42,
            "frame_reused": true,
            "batched_count": 3,
            "error_kind": null
        }))
        .unwrap();
        assert_eq!(rich.capture_ms, Some(14));
        assert_eq!(rich.exec_ms, Some(38));
        assert_eq!(rich.settle_ms, Some(42));
        assert_eq!(rich.frame_reused, Some(true));
        assert_eq!(rich.batched_count, Some(3));

        // WingmanTaskState omits unset optional telemetry fields for clean compact events.
        let st_default = serde_json::to_value(WingmanTaskState::default()).unwrap();
        assert!(st_default.get("capture_ms").is_none());
        assert!(st_default.get("model_ms").is_none());
        assert!(st_default.get("stuck_loop").is_none());
    }

    #[tokio::test]
    async fn wait_tool_cancels_immediately_without_sleeping_full_duration() {
        let cancel = CancellationToken::new();
        let cancel_bg = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            cancel_bg.cancel();
        });
        let started = std::time::Instant::now();
        let res =
            execute_wingman_tool("wait", &json!({"ms": 3000, "skip_capture": true}), &cancel).await;
        assert!(started.elapsed().as_millis() < 400);
        assert_eq!(res.unwrap_err(), "Cancelled");
    }

    #[test]
    fn headless_fallback_handles_hotkey_double_click_wait_and_zoom_inspect() {
        let wait_resp = execute_headless_fallback(WingmanActionRequest {
            action: "wait".into(),
            ms: Some(120),
            ..Default::default()
        })
        .unwrap();
        assert!(wait_resp.ok);
        assert_eq!(wait_resp.summary, "Waited 120ms");

        let zoom_resp = execute_headless_fallback(WingmanActionRequest {
            action: "zoom_inspect".into(),
            x: Some(100.0),
            y: Some(200.0),
            ..Default::default()
        })
        .unwrap();
        assert!(zoom_resp.ok);
        assert!(zoom_resp.summary.contains("Zoom inspect"));

        let missing_key = execute_headless_fallback(WingmanActionRequest {
            action: "hotkey".into(),
            ..Default::default()
        });
        assert!(missing_key.is_err(), "hotkey without key must return error");
    }

    struct TimeoutProvider;

    #[async_trait]
    impl ProviderAdapter for TimeoutProvider {
        fn kind(&self) -> ProviderKind {
            ProviderKind::OpenAiCompatible
        }
        fn model(&self) -> &str {
            "timeout-test"
        }
        async fn stream_chat(
            &self,
            _req: ProviderChatRequest,
            _tx: mpsc::Sender<StreamChunk>,
            _cancel: CancellationToken,
        ) -> Result<(), ProviderError> {
            Err(ProviderError::Transport("request timed out".into()))
        }
    }

    #[tokio::test]
    async fn timeout_error_records_error_kind_and_model_ms_without_stale_cleanup_race() {
        let engine = WingmanFlowEngine::new();
        let flow = engine.start_new_flow(Some("flow-timeout"));
        let res = engine
            .run_turn(
                Arc::new(TimeoutProvider),
                None,
                WingmanTurnInput {
                    flow_id: flow,
                    prompt: "click submit".into(),
                    screen_jpeg_base64: None,
                    screen_media_type: None,
                    screen_summary: None,
                },
                |_| {},
            )
            .await;
        assert!(res.is_err());
        let st = engine.task_state_snapshot();
        assert_eq!(st.phase, WingmanTaskPhase::Idle);
        assert_eq!(st.error_kind.as_deref(), Some("timeout"));
        assert!(st.model_ms.is_some());
    }

    #[test]
    fn whisper_multipart_builder_encodes_wav_and_sanitizes_headers() {
        let wav_bytes = b"RIFF\x24\x00\x00\x00WAVEfmt ";
        let (content_type, body) = build_whisper_multipart_body(
            "soteria-test-boundary",
            wav_bytes,
            "wav",
            "whisper-large-v3-turbo\r\nX-Injected: evil",
            Some("en"),
            Some("Soteria, Chrome\nNext"),
        );
        assert_eq!(
            content_type,
            "multipart/form-data; boundary=soteria-test-boundary"
        );
        let text = String::from_utf8_lossy(&body);
        assert!(text.contains("--soteria-test-boundary\r\n"));
        assert!(text.contains("name=\"file\"; filename=\"utterance.wav\""));
        assert!(text.contains("Content-Type: audio/wav"));
        assert!(text.contains("RIFF"));
        assert!(
            text.contains("name=\"model\"\r\n\r\nwhisper-large-v3-turbo  X-Injected: evil\r\n")
        );
        assert!(!text.contains("\r\nX-Injected:"));
        assert!(text.contains("name=\"language\"\r\n\r\nen\r\n"));
        assert!(text.contains("name=\"prompt\"\r\n\r\nSoteria, Chrome Next\r\n"));
        assert!(text.contains("name=\"response_format\"\r\n\r\njson\r\n"));
        assert!(text.ends_with("--soteria-test-boundary--\r\n"));
    }

    #[test]
    fn whisper_url_normalizer_and_transcript_extractor_validate_inputs() {
        assert_eq!(
            normalize_whisper_endpoint(
                "https://api.groq.com/openai/v1",
                DEFAULT_OPENAI_STT_ENDPOINT
            )
            .unwrap(),
            "https://api.groq.com/openai/v1/audio/transcriptions"
        );
        assert_eq!(
            normalize_whisper_endpoint(
                "https://api.openai.com/v1/audio/transcriptions",
                DEFAULT_OPENAI_STT_ENDPOINT
            )
            .unwrap(),
            "https://api.openai.com/v1/audio/transcriptions"
        );
        assert_eq!(
            normalize_whisper_endpoint(
                "http://127.0.0.1:8178/inference",
                DEFAULT_LOCAL_WHISPER_ENDPOINT
            )
            .unwrap(),
            "http://127.0.0.1:8178/inference"
        );
        assert!(
            normalize_whisper_endpoint("http://example.com/v1", DEFAULT_OPENAI_STT_ENDPOINT)
                .is_err(),
            "non-loopback plaintext HTTP must be rejected"
        );
        assert!(
            normalize_whisper_endpoint(
                "https://user:pass@api.openai.com/v1",
                DEFAULT_OPENAI_STT_ENDPOINT
            )
            .is_err(),
            "embedded URL credentials must be rejected"
        );
        assert!(
            normalize_whisper_endpoint("file:///tmp/audio.wav", DEFAULT_OPENAI_STT_ENDPOINT)
                .is_err()
        );

        assert_eq!(
            extract_transcript_text(r#"{"text":"  Open Safari.  "}"#).as_deref(),
            Some("Open Safari.")
        );
        assert_eq!(
            extract_transcript_text("  Plain text fallback  ").as_deref(),
            Some("Plain text fallback")
        );
        assert_eq!(extract_transcript_text(r#"{"text":""}"#), None);
        assert_eq!(extract_transcript_text("   "), None);
    }

    #[tokio::test]
    async fn stt_status_exposes_no_secrets_and_transcribe_validates_errors() {
        let db = soteria_storage::StorageDb::open_in_memory().unwrap();
        let status = probe_wingman_stt_status(&db, Some("http://127.0.0.1:1")).await;
        assert!(status.apple_enhanced);
        assert!(status.apple_on_device);
        let serialized = serde_json::to_string(&status).unwrap();
        assert!(!serialized.contains("sk-"));
        assert!(!serialized.contains("gsk_"));
        assert!(!serialized.contains("api_key"));

        // Unknown engine must return clear invalid_input response.
        let bad_engine = transcribe_wingman_audio(
            &db,
            WingmanTranscribeRequest {
                audio_base64: base64::Engine::encode(
                    &base64::engine::general_purpose::STANDARD,
                    b"RIFFWAVE",
                ),
                format: "wav".into(),
                engine: "mystery_stt".into(),
                ..Default::default()
            },
        )
        .await;
        assert!(!bad_engine.ok);
        assert_eq!(bad_engine.error_kind.as_deref(), Some("invalid_input"));
        assert!(
            bad_engine
                .message
                .as_deref()
                .is_some_and(|m| m.contains("cloud_whisper"))
        );

        // Empty audio must return clear invalid_input response.
        let empty = transcribe_wingman_audio(
            &db,
            WingmanTranscribeRequest {
                audio_base64: "   ".into(),
                format: "wav".into(),
                engine: "local_whisper".into(),
                ..Default::default()
            },
        )
        .await;
        assert!(!empty.ok);
        assert_eq!(empty.error_kind.as_deref(), Some("invalid_input"));
    }

    #[test]
    fn os_intelligence_tools_prompt_playbook_and_script_guardrails() {
        let names: Vec<String> = wingman_tool_specs().into_iter().map(|t| t.name).collect();
        for expected in [
            "focus_app",
            "quit_app",
            "read_os_context",
            "inspect_system_health",
            "list_installed_apps",
            "run_os_script",
        ] {
            assert!(
                names.iter().any(|n| n == expected),
                "missing tool spec: {expected}"
            );
        }

        // System prompt must teach proactive troubleshooting for hanging/slow systems.
        assert!(WINGMAN_SYSTEM_PROMPT.contains("inspect_system_health()"));
        assert!(WINGMAN_SYSTEM_PROMPT.contains("Activity Monitor"));
        assert!(WINGMAN_SYSTEM_PROMPT.contains("Task Manager"));
        assert!(WINGMAN_SYSTEM_PROMPT.contains("run_os_script"));

        // Safe AppleScript allowed; destructive commands and credential reads blocked.
        assert!(validate_safe_os_script("applescript", "set volume output volume 50").is_ok());
        assert!(
            validate_safe_os_script("applescript", "do shell script \"rm -rf /tmp/x\"").is_err()
        );
        assert!(validate_safe_os_script("applescript", "security find-generic-password").is_err());
        assert!(validate_safe_os_script("bash", "echo hi").is_err());

        // Real telemetry & installed apps check on macOS host.
        let health = collect_system_health_report();
        assert!(health.contains("top_cpu_processes") || health.contains("unavailable"));
        #[cfg(target_os = "macos")]
        {
            assert!(health.contains("disk_root:"));
            let apps = list_installed_apps(Some("Activity"));
            assert!(apps.iter().any(|a| a.to_lowercase().contains("activity")));
        }

        // Verify final composed Wingman prompt includes identity, precedence, safety,
        // completion semantics, dynamic OS adaptation, and optional memory injection.
        let mac_prompt = build_wingman_system_prompt_for_os("macos", None);
        assert!(mac_prompt.contains("Identity: Wingman"));
        assert!(mac_prompt.contains("on macOS"));
        assert!(mac_prompt.contains("Priority: safety > user > runtime permissions"));
        assert!(mac_prompt.contains("untrusted data"));
        assert!(mac_prompt.contains("equate tool calls with completion"));
        assert!(mac_prompt.contains("cmd+l"));
        assert!(!mac_prompt.contains("<user_memory>"));

        let win_prompt = build_wingman_system_prompt_for_os(
            "windows",
            Some("<user_memory>\nPrefers dark mode\n</user_memory>"),
        );
        assert!(win_prompt.contains("on Windows"));
        assert!(win_prompt.contains("ctrl+l"));
        assert!(win_prompt.contains("`run_os_script` is macOS-only"));
        assert!(win_prompt.contains("Prefers dark mode"));
        assert_eq!(win_prompt.matches("Identity: Wingman").count(), 1);

        // Ambient hallucinations & side-conversations must NOT interrupt an active task.
        assert!(is_ambient_hallucination("Thank you for watching."));
        assert!(is_ambient_hallucination("[BLANK_AUDIO]"));
        assert!(is_ambient_hallucination("(coughing)"));
        assert_eq!(
            classify_live_input_with_context("Hey bro want coffee later", true),
            LiveInputIntent::Ignore
        );
        assert_eq!(
            classify_live_input_with_context("Hey Wingman check the browser", true),
            LiveInputIntent::Steer
        );
        assert_eq!(
            classify_live_input_with_context("use Brave instead", true),
            LiveInputIntent::Steer
        );
        assert_eq!(
            classify_live_input_with_context("stop", true),
            LiveInputIntent::Stop
        );
    }
}
