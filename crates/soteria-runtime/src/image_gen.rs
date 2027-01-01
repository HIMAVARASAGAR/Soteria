//! Provider-agnostic inline image generation pipeline for Soteria Coding Chat.
//!
//! Stores multiple user-configured backends in `~/.soteria/image_gen.json` with optional
//! API keys saved in macOS Keychain (`"Soteria Image Backend"`). Generated images are saved
//! under `~/.soteria/generated/<uuid>.png` and returned by absolute local path so the SwiftUI
//! host can render them inline.

use crate::tools::{RuntimeTool, ToolExecutionResult};
use async_trait::async_trait;
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

pub const IMAGE_GEN_TIMEOUT: Duration = Duration::from_secs(180);
pub const LOCAL_MLX_GEN_TIMEOUT: Duration = Duration::from_secs(300);
/// ~1 MP ceiling (`1024 * 1024`) applied strictly to `local_mlx` on <=18GB Apple Silicon
/// Macs so LLM-requested 1080p/2K/4K renders stay fast and swap-free (never affects cloud).
pub const LOCAL_MLX_16GB_MAX_PIXELS: u64 = 1_048_576;
pub const DEFAULT_LOCAL_MLX_QUANTIZE: u8 = 4;
pub const MFLUX_INSTALL_COMMAND: &str = "uv tool install mflux";
const KEYCHAIN_SERVICE: &str = "Soteria Image Backend";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ImageBackendKind {
    #[default]
    OpenaiCompatible,
    Agnes,
    LocalHttp,
    LocalMlx,
}

impl ImageBackendKind {
    pub fn from_str_loose(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "agnes" | "agnes_ai" => Self::Agnes,
            "local" | "local_http" | "localhttp" => Self::LocalHttp,
            "local_mlx" | "mlx" | "managed_local" | "local_managed" => Self::LocalMlx,
            _ => Self::OpenaiCompatible,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::OpenaiCompatible => "openai_compatible",
            Self::Agnes => "agnes",
            Self::LocalHttp => "local_http",
            Self::LocalMlx => "local_mlx",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImageBackendConfig {
    pub id: String,
    pub name: String,
    pub kind: ImageBackendKind,
    #[serde(default)]
    pub base_url: String,
    pub model: String,
    #[serde(default = "default_image_size")]
    pub default_size: String,
    #[serde(default = "default_image_ratio")]
    pub default_ratio: String,
    #[serde(default)]
    pub has_api_key: bool,
    #[serde(default)]
    pub quantize: Option<u8>,
    #[serde(default)]
    pub steps: Option<u32>,
    #[serde(default)]
    pub local_status: Option<String>,
    #[serde(default)]
    pub local_path: Option<String>,
    #[serde(default)]
    pub local_progress: Option<String>,
    #[serde(default)]
    pub local_progress_fraction: Option<f32>,
    #[serde(default)]
    pub local_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalMlxRuntimeStatus {
    pub mflux_available: bool,
    pub mflux_generate_path: Option<String>,
    pub mflux_save_path: Option<String>,
    pub uv_available: bool,
    pub uv_path: Option<String>,
    pub install_command: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct LocalPullState {
    status: String,
    progress_text: String,
    #[serde(default)]
    progress_fraction: Option<f32>,
    error: Option<String>,
    started_at_ms: u64,
}

struct ActivePullHandle {
    cancel_flag: std::sync::Arc<std::sync::atomic::AtomicBool>,
    cancel_notify: std::sync::Arc<tokio::sync::Notify>,
}

fn pull_tracker() -> &'static Mutex<HashMap<String, LocalPullState>> {
    static TRACKER: OnceLock<Mutex<HashMap<String, LocalPullState>>> = OnceLock::new();
    TRACKER.get_or_init(|| Mutex::new(HashMap::new()))
}

fn active_pulls() -> &'static Mutex<HashMap<String, ActivePullHandle>> {
    static ACTIVE: OnceLock<Mutex<HashMap<String, ActivePullHandle>>> = OnceLock::new();
    ACTIVE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn default_image_size() -> String {
    "1024x1024".into()
}

fn default_image_ratio() -> String {
    "1:1".into()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ImageGenConfigFile {
    #[serde(default)]
    pub active_backend_id: Option<String>,
    #[serde(default)]
    pub backends: Vec<ImageBackendConfig>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LocalModelEntry {
    pub slug: String,
    pub status: String,
    pub path: String,
    #[serde(default)]
    pub progress: Option<String>,
    #[serde(default)]
    pub progress_fraction: Option<f32>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub model_id: Option<String>,
    #[serde(default)]
    pub size_bytes: Option<u64>,
    #[serde(default = "default_local_source")]
    pub source: String,
}

fn default_local_source() -> String {
    "managed".into()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageBackendSummary {
    pub id: String,
    pub name: String,
    pub kind: ImageBackendKind,
    pub model: String,
    pub is_active: bool,
    #[serde(default)]
    pub local_status: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImageGenSnapshot {
    pub active_backend_id: Option<String>,
    pub backends: Vec<ImageBackendConfig>,
    pub runtime: LocalMlxRuntimeStatus,
    #[serde(default)]
    pub local_models: Vec<LocalModelEntry>,
}

pub fn default_config_dir() -> PathBuf {
    if let Some(home) = std::env::var_os("HOME") {
        PathBuf::from(home).join(".soteria")
    } else {
        PathBuf::from(".soteria")
    }
}

pub fn generated_images_dir(config_dir: &Path) -> PathBuf {
    config_dir.join("generated")
}

pub fn managed_models_dir(config_dir: &Path) -> PathBuf {
    config_dir.join("models").join("image")
}

/// Resolves the Hugging Face Hub cache directory (`$HF_HUB_CACHE`, `$HF_HOME/hub`, or
/// `~/.cache/huggingface/hub`).
pub fn default_hf_hub_dir() -> Option<PathBuf> {
    if let Some(hub) = std::env::var_os("HF_HUB_CACHE").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(hub));
    }
    if let Some(home) = std::env::var_os("HF_HOME").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(home).join("hub"));
    }
    std::env::var_os("HOME").map(|h| {
        PathBuf::from(h)
            .join(".cache")
            .join("huggingface")
            .join("hub")
    })
}

fn parse_model_id_from_managed_slug(slug: &str) -> String {
    let mut base = slug.to_string();
    for q in [3, 4, 5, 6, 8] {
        let suffix = format!("-q{q}");
        if base.ends_with(&format!("-mflux-q{q}")) {
            break;
        }
        if let Some(stripped) = base.strip_suffix(&suffix) {
            base = stripped.to_string();
            break;
        }
    }
    base.replace("__", "/")
}

fn parse_hf_model_id(dir_name: &str) -> Option<String> {
    let rest = dir_name.strip_prefix("models--")?;
    let (org, repo) = rest.split_once("--")?;
    if org.is_empty() || repo.is_empty() {
        return None;
    }
    Some(format!("{org}/{repo}"))
}

fn is_weight_filename(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase());
    matches!(ext.as_deref(), Some("safetensors" | "bin" | "gguf" | "npz"))
}

/// Computes total unique byte size under `root`, following symlinks safely while
/// deduplicating canonical target paths so HF cache symlinks/blobs are never double-counted.
fn compute_dir_size_and_has_weights(root: &Path) -> (u64, bool) {
    let mut seen: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();
    let mut stack = vec![root.to_path_buf()];
    let mut total_bytes: u64 = 0;
    let mut has_weights = false;
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = std::fs::metadata(&path) else {
                continue;
            };
            if meta.is_dir() {
                if let Ok(canon) = std::fs::canonicalize(&path)
                    && seen.insert(canon)
                {
                    stack.push(path);
                }
            } else if meta.is_file() {
                let len = meta.len();
                let key = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
                if seen.insert(key) {
                    total_bytes = total_bytes.saturating_add(len);
                }
                if len > 0 && is_weight_filename(&path) {
                    has_weights = true;
                }
            }
        }
    }
    (total_bytes, has_weights)
}

/// Scans both `~/.soteria/models/image/` (managed pulls) and `~/.cache/huggingface/hub/`
/// (`models--*` repos with actual weight snapshots) and returns all discovered models.
pub fn scan_local_models(managed_dir: &Path, hf_hub_dir: Option<&Path>) -> Vec<LocalModelEntry> {
    let mut by_slug: HashMap<String, LocalModelEntry> = HashMap::new();

    if let Ok(entries) = std::fs::read_dir(managed_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() || !is_model_dir_ready(&path) {
                continue;
            }
            let slug = entry.file_name().to_string_lossy().to_string();
            let (bytes, _) = compute_dir_size_and_has_weights(&path);
            let model_id = parse_model_id_from_managed_slug(&slug);
            by_slug.insert(
                slug.clone(),
                LocalModelEntry {
                    slug,
                    status: "ready".into(),
                    path: path.to_string_lossy().to_string(),
                    progress: None,
                    progress_fraction: Some(1.0),
                    error: None,
                    model_id: Some(model_id),
                    size_bytes: Some(bytes),
                    source: "managed".into(),
                },
            );
        }
    }

    if let Some(hf_hub) = hf_hub_dir
        && let Ok(entries) = std::fs::read_dir(hf_hub)
    {
        for entry in entries.flatten() {
            let repo_dir = entry.path();
            if !repo_dir.is_dir() {
                continue;
            }
            let dir_name = entry.file_name().to_string_lossy().to_string();
            let Some(model_id) = parse_hf_model_id(&dir_name) else {
                continue;
            };
            let snapshots_dir = repo_dir.join("snapshots");
            let Ok(snaps) = std::fs::read_dir(&snapshots_dir) else {
                continue;
            };
            let mut best_snap: Option<(PathBuf, u64)> = None;
            for snap_entry in snaps.flatten() {
                let snap_path = snap_entry.path();
                if !snap_path.is_dir() {
                    continue;
                }
                let (bytes, has_weights) = compute_dir_size_and_has_weights(&snap_path);
                if has_weights
                    && best_snap
                        .as_ref()
                        .is_none_or(|(_, prev_bytes)| bytes > *prev_bytes)
                {
                    best_snap = Some((snap_path, bytes));
                }
            }
            if let Some((snap_path, bytes)) = best_snap {
                let slug = format!("hf__{}", model_id.replace('/', "__"));
                by_slug.insert(
                    slug.clone(),
                    LocalModelEntry {
                        slug,
                        status: "ready".into(),
                        path: snap_path.to_string_lossy().to_string(),
                        progress: None,
                        progress_fraction: Some(1.0),
                        error: None,
                        model_id: Some(model_id),
                        size_bytes: Some(bytes),
                        source: "hf_cache".into(),
                    },
                );
            }
        }
    }

    let mut list: Vec<LocalModelEntry> = by_slug.into_values().collect();
    list.sort_by(|a, b| a.slug.cmp(&b.slug));
    list
}

/// Normalizes quantization values to valid mflux levels (`3`, `4`, `5`, `6`, `8`),
/// defaulting to `4` for 16GB Apple Silicon headroom.
pub fn normalize_quantize(q: Option<u8>) -> u8 {
    match q {
        Some(3 | 4 | 5 | 6 | 8) => q.unwrap(),
        _ => DEFAULT_LOCAL_MLX_QUANTIZE,
    }
}

/// Picks a sensible default inference step count for a local model ID when not overridden.
pub fn default_steps_for_model(model: &str, override_steps: Option<u32>) -> u32 {
    if let Some(s) = override_steps.filter(|&v| v > 0) {
        return s;
    }
    let lower = model.trim().to_ascii_lowercase();
    if lower.contains("schnell") || lower.contains("turbo") {
        4
    } else if lower.contains("dev") {
        20
    } else {
        4
    }
}

/// Validates and normalizes a managed local model ID before saving or calling `mflux-save`.
/// Catches accidental paste concatenations such as `schnellmflux-community/...`.
pub fn validate_local_model_id(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Model name is required.".into());
    }
    if trimmed.chars().any(char::is_whitespace) {
        return Err(
            "Model ID cannot contain whitespace — check for typos or leftover pasted text.".into(),
        );
    }
    if let Some(pos) = trimmed.find("mflux-community/")
        && pos > 0
    {
        return Err(format!(
            "Malformed model ID \"{trimmed}\" — two model names appear concatenated. Clear the field or pick a quick-select chip."
        ));
    }
    if !trimmed.starts_with('/') && trimmed.matches('/').count() > 1 {
        return Err(format!(
            "Malformed model ID \"{trimmed}\" — expected a built-in name (e.g. \"schnell\") or a single \"org/repo\" Hugging Face ID."
        ));
    }
    Ok(trimmed.to_string())
}

/// Strips ANSI escape sequences (e.g. `\x1b[32m`, `\x1b[K`) emitted by CLI progress bars.
fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for c in chars.by_ref() {
                    if ('@'..='~').contains(&c) {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(ch);
    }
    out
}

/// Splits raw stdout/stderr bytes on both `\r` and `\n` (critical for `tqdm` in-place updates),
/// buffering any incomplete trailing segment until the next delimiter or EOF.
pub fn drain_delimited_segments(pending: &mut String, chunk: &[u8]) -> Vec<String> {
    pending.push_str(&String::from_utf8_lossy(chunk));
    let mut segments = Vec::new();
    let mut start = 0;
    for (idx, ch) in pending.char_indices() {
        if ch == '\r' || ch == '\n' {
            let seg = strip_ansi(&pending[start..idx]);
            let trimmed = seg.trim();
            if !trimmed.is_empty() {
                segments.push(trimmed.to_string());
            }
            start = idx + ch.len_utf8();
        }
    }
    if start > 0 {
        pending.drain(..start);
    }
    segments
}

/// Parses a single `\r`/`\n` segment from `mflux-save` / `huggingface_hub` / `tqdm`.
/// Returns `None` for non-actionable noise lines (such as `WARNING:` or unauthenticated notices)
/// so they never pollute the Settings progress UI.
pub fn parse_pull_progress_segment(raw: &str) -> Option<(Option<f32>, String)> {
    let clean = strip_ansi(raw);
    let trimmed = clean.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();

    // Filter non-actionable warnings and traceback chatter from live progress.
    if lower.starts_with("warning:")
        || lower.starts_with("userwarning")
        || lower.starts_with("futurewarning")
        || lower.starts_with("deprecationwarning")
        || lower.starts_with("note:")
        || lower.contains("you are sending unauthenticated requests")
        || lower.contains("redirects are currently not supported")
        || lower.contains("torch/distributed/elastic/multiprocessing/redirects.py")
        || lower.starts_with("traceback (most recent")
        || lower.starts_with("file \"")
        || lower.starts_with("during handling of")
        || lower.starts_with("the above exception")
    {
        return None;
    }

    // Parse tqdm style: e.g. `42%|████      | 2.5G/5.9G [00:45<01:02, 55.2MB/s]`
    // or `Fetching 5 files:  60%|██████    | 3/5 [00:12<00:08]`.
    if let Some((before_bar, after_bar)) = trimmed.split_once('|') {
        let before_trim = before_bar.trim_end();
        if let Some(pct_str) = before_trim.strip_suffix('%') {
            let digits: String = pct_str
                .chars()
                .rev()
                .take_while(|c| c.is_ascii_digit())
                .collect::<String>()
                .chars()
                .rev()
                .collect();
            if let Ok(pct_raw) = digits.parse::<u32>() {
                let pct = pct_raw.min(100);
                let fraction = Some(pct as f32 / 100.0);

                let ratio_label = after_bar
                    .split_once('|')
                    .map(|(_, tail)| tail.trim())
                    .and_then(|tail| tail.split_whitespace().next())
                    .and_then(|token| {
                        let (a, b) = token.split_once('/')?;
                        let a_clean = a.trim();
                        let b_clean = b.trim().trim_end_matches([',', ']']);
                        if a_clean.is_empty() || b_clean.is_empty() {
                            return None;
                        }
                        if a_clean
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || c == '.')
                            && b_clean
                                .chars()
                                .all(|c| c.is_ascii_alphanumeric() || c == '.')
                        {
                            Some((a_clean.to_string(), b_clean.to_string()))
                        } else {
                            None
                        }
                    });

                let label = match ratio_label {
                    Some((cur, total)) => {
                        let is_bytes =
                            total.ends_with(['B', 'b', 'K', 'k', 'M', 'm', 'G', 'g', 'T', 't']);
                        if is_bytes {
                            format!("Downloading weights… {pct}% ({cur} / {total})")
                        } else {
                            format!("Downloading files… {pct}% ({cur} / {total})")
                        }
                    }
                    None => format!("Downloading weights… {pct}%"),
                };
                return Some((fraction, label));
            }
        }
    }

    if lower.contains("saving") || lower.contains("quantiz") {
        return Some((None, "Saving quantized model…".into()));
    }
    if lower.contains("fetching") {
        return Some((None, "Fetching model files…".into()));
    }
    if lower.starts_with("downloading") {
        return Some((None, "Downloading weights…".into()));
    }
    None
}

/// Condenses raw `mflux-save` / Hugging Face output into a concise, human-readable error
/// instead of dumping a raw Python traceback into Settings.
pub fn format_local_pull_error(lines: &[String]) -> String {
    let combined = lines.join("\n");
    let lower = combined.to_ascii_lowercase();
    if lower.contains("repositorynotfounderror")
        || lower.contains("repository not found")
        || lower.contains("401 client error")
    {
        return "Model repository not found on Hugging Face — check the model ID for typos or leftover text.".into();
    }
    if lower.contains("gatedrepoerror")
        || lower.contains("gated repo")
        || lower.contains("403 client error")
    {
        return "This Hugging Face repository is gated or requires authentication. Run `hf auth login` in Terminal and try again.".into();
    }
    if lower.contains("max retries exceeded")
        || lower.contains("temporary failure in name resolution")
        || lower.contains("connectionerror")
    {
        return "Network error while downloading model weights — check your internet connection and try again.".into();
    }
    let meaningful = lines.iter().rev().find(|l| {
        let t = l.trim();
        !t.is_empty()
            && !t.starts_with("Traceback")
            && !t.starts_with("File \"")
            && !t.starts_with("During handling of")
            && !t.starts_with("The above exception")
            && !t.starts_with("raise ")
            && !t.starts_with("^^^")
    });
    match meaningful {
        Some(line) => line.trim().chars().take(240).collect(),
        None => "Model download failed.".into(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MfluxRoute {
    pub binary: &'static str,
    pub base_model: Option<&'static str>,
}

/// Maps a local model ID or checkpoint path to the exact `mflux` CLI executable and built-in
/// `--base-model` architecture name so non-FLUX.1 checkpoints never hit `Flux1(...)`.
pub fn resolve_mflux_route(model: &str) -> MfluxRoute {
    let lower = model.trim().to_ascii_lowercase();
    if lower.contains("z-image-controlnet") || lower.contains("z_image_controlnet") {
        MfluxRoute {
            binary: "mflux-generate-z-image-controlnet",
            base_model: Some("z-image-turbo-controlnet-union-2.1"),
        }
    } else if lower.contains("z-image-turbo") || lower.contains("z_image_turbo") {
        MfluxRoute {
            binary: "mflux-generate-z-image-turbo",
            base_model: Some("z-image-turbo"),
        }
    } else if lower.contains("z-image") || lower.contains("z_image") {
        MfluxRoute {
            binary: "mflux-generate-z-image",
            base_model: Some("z-image"),
        }
    } else if lower.contains("flux3") || lower.contains("flux.3") {
        MfluxRoute {
            binary: "mflux-generate-flux3",
            base_model: if lower.contains("base") {
                Some("flux3-image-klein-base")
            } else {
                Some("flux3-image-klein")
            },
        }
    } else if lower.contains("flux2") || lower.contains("flux.2") {
        let base_model = if lower.contains("base-9b") {
            Some("flux2-klein-base-9b")
        } else if lower.contains("base-4b") {
            Some("flux2-klein-base-4b")
        } else if lower.contains("9b-kv") {
            Some("flux2-klein-9b-kv")
        } else if lower.contains("9b") {
            Some("flux2-klein-9b")
        } else if lower.contains("4b") {
            Some("flux2-klein-4b")
        } else {
            None
        };
        MfluxRoute {
            binary: "mflux-generate-flux2",
            base_model,
        }
    } else if lower.contains("qwen-image-2.1")
        || lower.contains("qwen-2.1")
        || lower.contains("qwen2.1")
    {
        MfluxRoute {
            binary: "mflux-generate-qwen-2.1",
            base_model: if lower.contains("turbo") {
                Some("qwen-image-2.1-turbo")
            } else {
                Some("qwen-image-2.1")
            },
        }
    } else if lower.contains("qwen-image") || lower.contains("qwen_image") || lower.contains("qwen")
    {
        MfluxRoute {
            binary: "mflux-generate-qwen",
            base_model: Some("qwen-image"),
        }
    } else if lower.contains("fibo2") || lower.contains("fibo-2") {
        MfluxRoute {
            binary: "mflux-generate-fibo2",
            base_model: Some("fibo2"),
        }
    } else if lower.contains("fibo-lite") {
        MfluxRoute {
            binary: "mflux-generate-fibo",
            base_model: Some("fibo-lite"),
        }
    } else if lower.contains("fibo") {
        MfluxRoute {
            binary: "mflux-generate-fibo",
            base_model: Some("fibo"),
        }
    } else if lower.contains("ernie-image-turbo") || lower.contains("ernie-turbo") {
        MfluxRoute {
            binary: "mflux-generate-ernie-image-turbo",
            base_model: Some("ernie-image-turbo"),
        }
    } else if lower.contains("ernie-image") || lower.contains("ernie") {
        MfluxRoute {
            binary: "mflux-generate-ernie-image",
            base_model: Some("ernie-image"),
        }
    } else if lower.contains("anima-turbo") {
        MfluxRoute {
            binary: "mflux-generate-anima",
            base_model: Some("anima-turbo"),
        }
    } else if lower.contains("anima-aesthetic") {
        MfluxRoute {
            binary: "mflux-generate-anima",
            base_model: Some("anima-aesthetic"),
        }
    } else if lower.contains("anima") {
        MfluxRoute {
            binary: "mflux-generate-anima",
            base_model: Some("anima-base"),
        }
    } else if lower.contains("boogu") {
        MfluxRoute {
            binary: "mflux-generate-boogu",
            base_model: Some("boogu-image-turbo"),
        }
    } else if lower.contains("moss-image") {
        MfluxRoute {
            binary: "mflux-generate-moss-image",
            base_model: if lower.contains("base") {
                Some("moss-image-base")
            } else {
                Some("moss-image-sft")
            },
        }
    } else if lower.contains("ming-image") || lower.contains("ming") {
        MfluxRoute {
            binary: "mflux-generate-ming",
            base_model: Some("ming-image-design"),
        }
    } else if lower.contains("lens-turbo") || lower.contains("lens") {
        MfluxRoute {
            binary: "mflux-generate-lens",
            base_model: Some("lens-turbo"),
        }
    } else if lower.contains("iris-3b") || lower.contains("iris") {
        MfluxRoute {
            binary: "mflux-generate-iris",
            base_model: if lower.contains("base") {
                Some("iris-3b-base")
            } else {
                Some("iris-3b")
            },
        }
    } else if lower.contains("ideogram-4") || lower.contains("ideogram4") {
        MfluxRoute {
            binary: "mflux-generate-ideogram4",
            base_model: Some("ideogram-4-fp8"),
        }
    } else if lower.contains("krea-2") || lower.contains("krea2") {
        MfluxRoute {
            binary: "mflux-generate-krea2",
            base_model: if lower.contains("raw") {
                Some("krea-2-raw")
            } else {
                Some("krea-2")
            },
        }
    } else if lower.contains("krea-dev") {
        MfluxRoute {
            binary: "mflux-generate",
            base_model: Some("krea-dev"),
        }
    } else if lower.contains("schnell") {
        MfluxRoute {
            binary: "mflux-generate",
            base_model: Some("schnell"),
        }
    } else if lower.contains("dev") {
        MfluxRoute {
            binary: "mflux-generate",
            base_model: Some("dev"),
        }
    } else {
        MfluxRoute {
            binary: "mflux-generate",
            base_model: None,
        }
    }
}

fn needs_explicit_base_model(model_target: &str) -> bool {
    let t = model_target.trim();
    t.contains('/') || t.starts_with('.') || t.starts_with('~')
}

fn has_quantization_suffix(raw: &str) -> bool {
    let lower = raw.trim().trim_end_matches('/').to_ascii_lowercase();
    for suffix in ["-q3", "-q4", "-q5", "-q6", "-q8", "-bf16", "-fp8", "-fp16"] {
        if lower.ends_with(suffix) {
            return true;
        }
    }
    false
}

fn checkpoint_declares_quantization(dir: &Path) -> bool {
    for rel in [
        "config.json",
        "model.safetensors.index.json",
        "transformer/config.json",
        "transformer/model.safetensors.index.json",
    ] {
        let path = dir.join(rel);
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(val) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        if val
            .get("metadata")
            .and_then(|m| m.get("quantization_level"))
            .is_some_and(|v| !v.is_null() && v.as_str() != Some("None") && v.as_str() != Some(""))
        {
            return true;
        }
        if val
            .get("quantization_level")
            .or_else(|| val.get("quantization"))
            .is_some_and(|v| !v.is_null())
        {
            return true;
        }
    }
    false
}

/// Returns `true` when the checkpoint name or on-disk metadata declares pre-quantized weights,
/// meaning `--quantize` must be omitted when invoking `mflux-generate*` or `mflux-save`.
pub fn is_model_prequantized(model_id: &str, model_target: &str) -> bool {
    if has_quantization_suffix(model_id) || has_quantization_suffix(model_target) {
        return true;
    }
    let target_path = Path::new(model_target);
    if target_path.is_dir() && checkpoint_declares_quantization(target_path) {
        return true;
    }
    false
}

/// Filesystem-safe slug for storing a managed local model and its quantization level,
/// without appending a duplicate `-q4-q4` suffix to pre-quantized model IDs.
pub fn local_model_slug(model: &str, quantize: u8) -> String {
    let sanitized: String = model
        .trim()
        .replace('/', "__")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = sanitized.trim_matches(['-', '.']);
    let base = if trimmed.is_empty() { "model" } else { trimmed };
    if has_quantization_suffix(base) {
        base.to_string()
    } else {
        format!("{base}-q{}", normalize_quantize(Some(quantize)))
    }
}

fn round_to_multiple_of_16(v: f64) -> u32 {
    let rounded = (v / 16.0).round() * 16.0;
    rounded.max(64.0) as u32
}

/// Converts optional `size` (e.g. `"1K"`, `"2K"`, `"1024x576"`, `"1536x1024"`, `"768"`)
/// and `ratio` (`"1:1"`, `"16:9"`, `"9:16"`, `"4:3"`, `"3:4"`, `"3:2"`, `"2:3"`) into concrete
/// integer `(width, height)` values aligned to multiples of 16 without artificially capping
/// the chat model's chosen resolution.
pub fn resolve_local_dimensions(size: Option<&str>, ratio: Option<&str>) -> (u32, u32) {
    let size_raw = size.unwrap_or("1024x1024").trim().to_ascii_lowercase();
    let ratio_raw = ratio.unwrap_or("1:1").trim();

    let parse_ratio = |r: &str| -> Option<(f64, f64)> {
        let (a, b) = r.split_once(':')?;
        let w: f64 = a.trim().parse().ok()?;
        let h: f64 = b.trim().parse().ok()?;
        if w > 0.0 && h > 0.0 {
            Some((w, h))
        } else {
            None
        }
    };

    let apply_ratio = |base: f64, rw: f64, rh: f64| -> (u32, u32) {
        if rw >= rh {
            let w = round_to_multiple_of_16(base);
            let h = round_to_multiple_of_16(base * (rh / rw));
            (w, h)
        } else {
            let h = round_to_multiple_of_16(base);
            let w = round_to_multiple_of_16(base * (rw / rh));
            (w, h)
        }
    };

    if let Some((w_str, h_str)) = size_raw.split_once('x')
        && let (Ok(w), Ok(h)) = (w_str.trim().parse::<u32>(), h_str.trim().parse::<u32>())
        && w >= 64
        && h >= 64
    {
        if w == h
            && let Some((rw, rh)) = parse_ratio(ratio_raw)
            && (rw - rh).abs() > f64::EPSILON
        {
            return apply_ratio(w as f64, rw, rh);
        }
        return (
            round_to_multiple_of_16(w as f64),
            round_to_multiple_of_16(h as f64),
        );
    }

    let base: f64 = match size_raw.as_str() {
        "4k" | "4096" => 4096.0,
        "2k" | "2048" => 2048.0,
        "1.5k" | "1536" => 1536.0,
        "1k" | "1024" | "" => 1024.0,
        "768" => 768.0,
        "512" => 512.0,
        other => other.parse::<f64>().unwrap_or(1024.0).max(64.0),
    };

    if let Some((rw, rh)) = parse_ratio(ratio_raw) {
        apply_ratio(base, rw, rh)
    } else {
        let side = round_to_multiple_of_16(base);
        (side, side)
    }
}

/// Resolves the final step count for a `generate_image` request, giving strict priority to
/// the chat model's per-request `steps` argument and falling back to the backend default.
pub fn resolve_effective_steps(backend: &ImageBackendConfig, requested_steps: Option<u32>) -> u32 {
    requested_steps
        .filter(|&v| v > 0)
        .unwrap_or_else(|| default_steps_for_model(&backend.model, backend.steps))
}

/// Detects host unified RAM / system memory in whole GiB (cached), used both for device
/// prompt guidance and for keeping `local_mlx` renders swap-free on 16GB Apple Silicon.
pub fn detect_host_ram_gb() -> Option<u64> {
    static RAM_GB: OnceLock<Option<u64>> = OnceLock::new();
    *RAM_GB.get_or_init(|| {
        #[cfg(target_os = "macos")]
        {
            std::process::Command::new("sysctl")
                .args(["-n", "hw.memsize"])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .and_then(|o| {
                    String::from_utf8_lossy(&o.stdout)
                        .trim()
                        .parse::<u64>()
                        .ok()
                })
                .map(|bytes| (bytes as f64 / (1024.0 * 1024.0 * 1024.0)).round() as u64)
                .filter(|&gb| gb > 0)
        }
        #[cfg(not(target_os = "macos"))]
        {
            None
        }
    })
}

/// Clamps excessive `local_mlx` dimensions down to an aspect-preserving multiple-of-16 size
/// within `LOCAL_MLX_16GB_MAX_PIXELS` (~1 MP) on <=18GB Macs. Leaves larger-memory Macs and
/// sizes already within budget untouched. Returns `(width, height, was_clamped)`.
pub fn clamp_local_mlx_dimensions_for_ram(
    width: u32,
    height: u32,
    ram_gb: Option<u64>,
) -> (u32, u32, bool) {
    let Some(gb) = ram_gb else {
        return (width, height, false);
    };
    if gb > 18 {
        return (width, height, false);
    }
    let pixels = u64::from(width) * u64::from(height);
    if pixels <= LOCAL_MLX_16GB_MAX_PIXELS || width == 0 || height == 0 {
        return (width, height, false);
    }
    let scale = (LOCAL_MLX_16GB_MAX_PIXELS as f64 / pixels as f64).sqrt();
    let mut cw = round_to_multiple_of_16(f64::from(width) * scale);
    let mut ch = round_to_multiple_of_16(f64::from(height) * scale);
    while u64::from(cw) * u64::from(ch) > LOCAL_MLX_16GB_MAX_PIXELS && (cw > 64 || ch > 64) {
        if cw >= ch && cw > 64 {
            cw -= 16;
        } else if ch > 64 {
            ch -= 16;
        } else {
            break;
        }
    }
    (cw, ch, cw != width || ch != height)
}

/// Detects a concise, cached host device capability summary (chip + total unified RAM) for
/// image-generation prompt guidance so the chat model sizes images/steps to the hardware.
pub fn detect_device_capability_summary() -> String {
    static SUMMARY: OnceLock<String> = OnceLock::new();
    SUMMARY
        .get_or_init(|| {
            #[cfg(target_os = "macos")]
            {
                let chip = std::process::Command::new("sysctl")
                    .args(["-n", "machdep.cpu.brand_string"])
                    .output()
                    .ok()
                    .filter(|o| o.status.success())
                    .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                    .filter(|s| !s.is_empty());
                let mem_gb = detect_host_ram_gb();
                match (chip, mem_gb) {
                    (Some(c), Some(gb)) => format!("{c} / {gb}GB unified RAM"),
                    (Some(c), None) => c,
                    (None, Some(gb)) => format!(
                        "{}/{}, {gb}GB RAM",
                        std::env::consts::OS,
                        std::env::consts::ARCH
                    ),
                    (None, None) => format!("{}/{}", std::env::consts::OS, std::env::consts::ARCH),
                }
            }
            #[cfg(not(target_os = "macos"))]
            {
                format!("{}/{}", std::env::consts::OS, std::env::consts::ARCH)
            }
        })
        .clone()
}

/// Builds the exact argument vector passed to an architecture-specific `mflux-generate*`
/// binary, adding `--base-model` for third-party/local checkpoints and omitting `--quantize`
/// when the model or checkpoint metadata is already quantized.
#[allow(clippy::too_many_arguments)]
pub fn build_local_mlx_generate_args_for_model(
    model_id: &str,
    model_target: &str,
    prompt: &str,
    output_path: &Path,
    width: u32,
    height: u32,
    steps: u32,
    quantize: u8,
) -> Vec<String> {
    let route = resolve_mflux_route(model_id);
    let mut args = vec!["--model".into(), model_target.to_string()];
    if (needs_explicit_base_model(model_id) || Path::new(model_target).is_dir())
        && let Some(base) = route.base_model
    {
        args.push("--base-model".into());
        args.push(base.to_string());
    }
    args.extend([
        "--prompt".into(),
        prompt.to_string(),
        "--output".into(),
        output_path.to_string_lossy().to_string(),
        "--width".into(),
        width.to_string(),
        "--height".into(),
        height.to_string(),
        "--steps".into(),
        steps.to_string(),
    ]);
    if !is_model_prequantized(model_id, model_target) {
        args.push("--quantize".into());
        args.push(normalize_quantize(Some(quantize)).to_string());
    }
    args.push("--low-ram".into());
    args
}

/// Builds the exact argument vector passed to `mflux-save`, adding `--base-model` for
/// third-party repo IDs and omitting `--quantize` when the checkpoint is already quantized.
pub fn build_local_mlx_save_args_for_model(
    model: &str,
    quantize: u8,
    output_dir: &Path,
) -> Vec<String> {
    let route = resolve_mflux_route(model);
    let mut args = vec!["--model".into(), model.to_string()];
    if needs_explicit_base_model(model)
        && let Some(base) = route.base_model
    {
        args.push("--base-model".into());
        args.push(base.to_string());
    }
    if !is_model_prequantized(model, model) {
        args.push("--quantize".into());
        args.push(normalize_quantize(Some(quantize)).to_string());
    }
    args.push("--path".into());
    args.push(output_dir.to_string_lossy().to_string());
    args
}

/// Builds the raw argument vector passed to `mflux-generate`.
#[allow(clippy::too_many_arguments)]
pub fn build_local_mlx_generate_args(
    model_target: &str,
    prompt: &str,
    output_path: &Path,
    width: u32,
    height: u32,
    steps: u32,
    quantize: u8,
) -> Vec<String> {
    vec![
        "--model".into(),
        model_target.to_string(),
        "--prompt".into(),
        prompt.to_string(),
        "--output".into(),
        output_path.to_string_lossy().to_string(),
        "--width".into(),
        width.to_string(),
        "--height".into(),
        height.to_string(),
        "--steps".into(),
        steps.to_string(),
        "--quantize".into(),
        normalize_quantize(Some(quantize)).to_string(),
        "--low-ram".into(),
    ]
}

/// Builds the raw argument vector passed to `mflux-save`.
pub fn build_local_mlx_save_args(model: &str, quantize: u8, output_dir: &Path) -> Vec<String> {
    vec![
        "--model".into(),
        model.to_string(),
        "--quantize".into(),
        normalize_quantize(Some(quantize)).to_string(),
        "--path".into(),
        output_dir.to_string_lossy().to_string(),
    ]
}

fn default_binary_search_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(path_var) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path_var));
    }
    if let Some(home) = std::env::var_os("HOME") {
        let home_pb = PathBuf::from(home);
        dirs.push(home_pb.join(".local").join("bin"));
        dirs.push(home_pb.join(".cargo").join("bin"));
    }
    dirs.push(PathBuf::from("/opt/homebrew/bin"));
    dirs.push(PathBuf::from("/usr/local/bin"));
    dirs
}

fn find_executable_in(name: &str, search_dirs: &[PathBuf]) -> Option<PathBuf> {
    for dir in search_dirs {
        let candidate = dir.join(name);
        if candidate.is_file() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if let Ok(meta) = candidate.metadata()
                    && (meta.permissions().mode() & 0o111) != 0
                {
                    return Some(candidate);
                }
            }
            #[cfg(not(unix))]
            {
                return Some(candidate);
            }
        }
    }
    None
}

pub fn check_local_runtime_in(search_dirs: &[PathBuf]) -> LocalMlxRuntimeStatus {
    let gen_path = find_executable_in("mflux-generate", search_dirs);
    let save_path = find_executable_in("mflux-save", search_dirs);
    let uv_path = find_executable_in("uv", search_dirs);
    LocalMlxRuntimeStatus {
        mflux_available: gen_path.is_some(),
        mflux_generate_path: gen_path.map(|p| p.to_string_lossy().to_string()),
        mflux_save_path: save_path.map(|p| p.to_string_lossy().to_string()),
        uv_available: uv_path.is_some(),
        uv_path: uv_path.map(|p| p.to_string_lossy().to_string()),
        install_command: MFLUX_INSTALL_COMMAND.to_string(),
    }
}

pub fn check_local_runtime() -> LocalMlxRuntimeStatus {
    let dirs = default_binary_search_dirs();
    check_local_runtime_in(&dirs)
}

pub fn missing_mflux_error_message() -> String {
    format!(
        "Local MLX image runner (mflux-generate) is not installed. Install it with `{MFLUX_INSTALL_COMMAND}` or `pip install mflux`, then try again."
    )
}

pub fn is_model_dir_ready(dir: &Path) -> bool {
    let Ok(mut entries) = std::fs::read_dir(dir) else {
        return false;
    };
    entries.next().is_some()
}

#[derive(Debug, Clone)]
pub struct ImageGenerationStore {
    config_dir: PathBuf,
    hf_hub_override: Option<Option<PathBuf>>,
}

impl ImageGenerationStore {
    pub fn open_default() -> Self {
        Self {
            config_dir: default_config_dir(),
            hf_hub_override: None,
        }
    }

    pub fn open_in_dir(config_dir: impl Into<PathBuf>) -> Self {
        Self {
            config_dir: config_dir.into(),
            hf_hub_override: None,
        }
    }

    pub fn open_in_dir_with_hf_hub(
        config_dir: impl Into<PathBuf>,
        hf_hub_dir: Option<PathBuf>,
    ) -> Self {
        Self {
            config_dir: config_dir.into(),
            hf_hub_override: Some(hf_hub_dir),
        }
    }

    fn effective_hf_hub_dir(&self) -> Option<PathBuf> {
        match &self.hf_hub_override {
            Some(explicit) => explicit.clone(),
            None => default_hf_hub_dir(),
        }
    }

    pub fn config_path(&self) -> PathBuf {
        self.config_dir.join("image_gen.json")
    }

    pub fn generated_dir(&self) -> PathBuf {
        generated_images_dir(&self.config_dir)
    }

    pub fn models_dir(&self) -> PathBuf {
        managed_models_dir(&self.config_dir)
    }

    pub fn local_model_dir(&self, model: &str, quantize: u8) -> PathBuf {
        self.models_dir().join(local_model_slug(model, quantize))
    }

    pub fn load(&self) -> ImageGenConfigFile {
        let path = self.config_path();
        let Ok(raw) = std::fs::read_to_string(path) else {
            return ImageGenConfigFile::default();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    pub fn save(&self, cfg: &ImageGenConfigFile) -> Result<(), String> {
        std::fs::create_dir_all(&self.config_dir)
            .map_err(|e| format!("Failed to create config dir: {e}"))?;
        let text = serde_json::to_string_pretty(cfg)
            .map_err(|e| format!("Failed to serialize image config: {e}"))?;
        std::fs::write(self.config_path(), text)
            .map_err(|e| format!("Failed to write image config: {e}"))?;
        Ok(())
    }

    fn hydrate_local_status(&self, backend: &mut ImageBackendConfig) {
        if backend.kind != ImageBackendKind::LocalMlx {
            return;
        }
        let q = normalize_quantize(backend.quantize);
        backend.quantize = Some(q);
        let slug = local_model_slug(&backend.model, q);
        let dir = self.models_dir().join(&slug);
        backend.local_path = Some(dir.to_string_lossy().to_string());

        let tracked = pull_tracker()
            .lock()
            .ok()
            .and_then(|map| map.get(&slug).cloned());

        if let Some(st) = tracked {
            if st.status == "downloading" {
                backend.local_status = Some("downloading".into());
                backend.local_progress = Some(st.progress_text);
                backend.local_progress_fraction = st.progress_fraction;
                backend.local_error = None;
                return;
            }
            if st.status == "error" && !is_model_dir_ready(&dir) {
                backend.local_status = Some("error".into());
                backend.local_progress = None;
                backend.local_progress_fraction = None;
                backend.local_error = st.error;
                return;
            }
        }

        if is_model_dir_ready(&dir) {
            backend.local_status = Some("ready".into());
            backend.local_progress = None;
            backend.local_progress_fraction = None;
            backend.local_error = None;
        } else if let Some(hf_entry) =
            scan_local_models(&self.models_dir(), self.effective_hf_hub_dir().as_deref())
                .into_iter()
                .find(|e| {
                    e.source == "hf_cache" && e.model_id.as_deref() == Some(backend.model.trim())
                })
        {
            backend.local_status = Some("ready".into());
            backend.local_path = Some(hf_entry.path);
            backend.local_progress = None;
            backend.local_progress_fraction = Some(1.0);
            backend.local_error = None;
        } else {
            backend.local_status = Some("not_downloaded".into());
            backend.local_progress = None;
            backend.local_progress_fraction = None;
            backend.local_error = None;
        }
    }

    fn collect_local_models(&self) -> Vec<LocalModelEntry> {
        let mut by_slug: HashMap<String, LocalModelEntry> = HashMap::new();
        let models_root = self.models_dir();
        for entry in scan_local_models(&models_root, self.effective_hf_hub_dir().as_deref()) {
            by_slug.insert(entry.slug.clone(), entry);
        }
        if let Ok(map) = pull_tracker().lock() {
            for (slug, st) in map.iter() {
                let path = models_root.join(slug).to_string_lossy().to_string();
                let dir_ready = is_model_dir_ready(&models_root.join(slug));
                if st.status == "downloading" || (st.status == "error" && !dir_ready) {
                    by_slug.insert(
                        slug.clone(),
                        LocalModelEntry {
                            slug: slug.clone(),
                            status: st.status.clone(),
                            path,
                            progress: if st.progress_text.is_empty() {
                                None
                            } else {
                                Some(st.progress_text.clone())
                            },
                            progress_fraction: st.progress_fraction,
                            error: st.error.clone(),
                            model_id: Some(parse_model_id_from_managed_slug(slug)),
                            size_bytes: None,
                            source: "managed".into(),
                        },
                    );
                }
            }
        }
        let mut list: Vec<LocalModelEntry> = by_slug.into_values().collect();
        list.sort_by(|a, b| a.slug.cmp(&b.slug));
        list
    }

    pub fn snapshot(&self) -> ImageGenSnapshot {
        let mut cfg = self.load();
        for backend in &mut cfg.backends {
            self.hydrate_local_status(backend);
        }
        ImageGenSnapshot {
            active_backend_id: cfg.active_backend_id,
            backends: cfg.backends,
            runtime: check_local_runtime(),
            local_models: self.collect_local_models(),
        }
    }

    pub fn upsert_backend(
        &self,
        mut entry: ImageBackendConfig,
        api_key: Option<&str>,
        set_active: bool,
    ) -> Result<ImageGenSnapshot, String> {
        entry.name = entry.name.trim().to_string();
        entry.base_url = entry.base_url.trim().trim_end_matches('/').to_string();
        entry.model = entry.model.trim().to_string();
        entry.local_status = None;
        entry.local_path = None;
        entry.local_progress = None;
        entry.local_progress_fraction = None;
        entry.local_error = None;

        if entry.name.is_empty() {
            return Err("Backend name is required.".into());
        }
        if entry.kind != ImageBackendKind::LocalMlx && entry.base_url.is_empty() {
            return Err("Base URL is required.".into());
        }
        if entry.model.is_empty() {
            return Err("Model name is required.".into());
        }
        if entry.kind == ImageBackendKind::LocalMlx {
            entry.model = validate_local_model_id(&entry.model)?;
            entry.base_url.clear();
            entry.quantize = Some(normalize_quantize(entry.quantize));
            entry.steps = Some(default_steps_for_model(&entry.model, entry.steps));
            entry.has_api_key = false;
        }
        if entry.id.trim().is_empty() {
            entry.id = Uuid::new_v4().to_string();
        }
        if entry.default_size.trim().is_empty() {
            entry.default_size = default_image_size();
        }
        if entry.default_ratio.trim().is_empty() {
            entry.default_ratio = default_image_ratio();
        }

        let mut cfg = self.load();
        let existing_has_key = cfg
            .backends
            .iter()
            .find(|b| b.id == entry.id)
            .is_some_and(|b| b.has_api_key);

        if entry.kind == ImageBackendKind::LocalMlx {
            erase_backend_key(&entry.id);
            entry.has_api_key = false;
        } else if let Some(raw_key) = api_key {
            let trimmed = raw_key.trim();
            if trimmed.is_empty() {
                erase_backend_key(&entry.id);
                entry.has_api_key = false;
            } else {
                store_backend_key(&entry.id, trimmed)?;
                entry.has_api_key = true;
            }
        } else {
            entry.has_api_key = existing_has_key;
        }

        if let Some(pos) = cfg.backends.iter().position(|b| b.id == entry.id) {
            cfg.backends[pos] = entry.clone();
        } else {
            cfg.backends.push(entry.clone());
        }
        if set_active || cfg.active_backend_id.is_none() {
            cfg.active_backend_id = Some(entry.id);
        }
        self.save(&cfg)?;
        Ok(self.snapshot())
    }

    pub fn set_active(&self, id: &str) -> Result<ImageGenSnapshot, String> {
        let mut cfg = self.load();
        let target = id.trim();
        if target.is_empty() {
            cfg.active_backend_id = None;
        } else if cfg.backends.iter().any(|b| b.id == target) {
            cfg.active_backend_id = Some(target.to_string());
        } else {
            return Err("Selected image backend not found.".into());
        }
        self.save(&cfg)?;
        Ok(self.snapshot())
    }

    pub fn delete_backend(&self, id: &str) -> Result<ImageGenSnapshot, String> {
        let mut cfg = self.load();
        let before = cfg.backends.len();
        cfg.backends.retain(|b| b.id != id);
        if cfg.backends.len() < before {
            erase_backend_key(id);
        }
        if cfg.active_backend_id.as_deref() == Some(id) {
            cfg.active_backend_id = cfg.backends.first().map(|b| b.id.clone());
        }
        self.save(&cfg)?;
        Ok(self.snapshot())
    }

    pub fn active_backend(&self) -> Option<ImageBackendConfig> {
        let cfg = self.load();
        let active_id = cfg.active_backend_id?;
        cfg.backends.into_iter().find(|b| b.id == active_id)
    }

    /// Resolves a backend for a single `generate_image` request, supporting both configured
    /// backends (by ID/name/model) and ready on-disk local models (by slug, full repo ID, or
    /// short repo name) even when not yet saved as a configured backend.
    pub fn resolve_backend(&self, backend_ref: Option<&str>) -> Result<ImageBackendConfig, String> {
        self.resolve_backend_or_local(backend_ref, None)
    }

    pub fn resolve_backend_or_local(
        &self,
        backend_ref: Option<&str>,
        model_ref: Option<&str>,
    ) -> Result<ImageBackendConfig, String> {
        let snap = self.snapshot();
        let b_clean = backend_ref.map(str::trim).filter(|s| !s.is_empty());
        let m_clean = model_ref.map(str::trim).filter(|s| !s.is_empty());

        let ready_locals: Vec<&LocalModelEntry> = snap
            .local_models
            .iter()
            .filter(|e| e.status == "ready")
            .collect();

        let match_configured_by_id_or_name = |needle: &str| -> Option<ImageBackendConfig> {
            snap.backends
                .iter()
                .find(|b| b.id == needle)
                .or_else(|| {
                    snap.backends
                        .iter()
                        .find(|b| b.id.eq_ignore_ascii_case(needle))
                })
                .or_else(|| {
                    snap.backends
                        .iter()
                        .find(|b| b.name.eq_ignore_ascii_case(needle))
                })
                .cloned()
        };

        let match_configured_by_model = |needle: &str| -> Option<ImageBackendConfig> {
            snap.backends
                .iter()
                .find(|b| b.model.trim().eq_ignore_ascii_case(needle))
                .or_else(|| {
                    snap.backends.iter().find(|b| {
                        let short = b.model.trim().split('/').next_back().unwrap_or("");
                        !short.is_empty() && short.eq_ignore_ascii_case(needle)
                    })
                })
                .cloned()
        };

        let match_ready_local = |needle: &str| -> Option<ImageBackendConfig> {
            let trimmed = needle.strip_prefix("local:").unwrap_or(needle);
            ready_locals
                .iter()
                .find(|e| {
                    let mid = e.model_id.as_deref().unwrap_or("");
                    let short = mid.split('/').next_back().unwrap_or("");
                    e.slug.eq_ignore_ascii_case(trimmed)
                        || (!mid.is_empty() && mid.eq_ignore_ascii_case(trimmed))
                        || (!short.is_empty() && short.eq_ignore_ascii_case(trimmed))
                })
                .map(|e| synthetic_local_backend(e))
        };

        if let Some(m) = m_clean {
            // If an explicit backend was also provided and matches, only override when it's local.
            if let Some(b_name) = b_clean
                && let Some(cfg) = match_configured_by_id_or_name(b_name)
                && cfg.kind != ImageBackendKind::LocalMlx
            {
                return Ok(cfg);
            }
            if let Some(cfg) = match_configured_by_model(m) {
                return Ok(cfg);
            }
            if let Some(local) = match_ready_local(m) {
                return Ok(local);
            }
            return Err(format_backend_not_found_error(
                m,
                &snap.backends,
                &ready_locals,
            ));
        }

        if let Some(raw) = b_clean {
            if let Some(cfg) = match_configured_by_id_or_name(raw) {
                return Ok(cfg);
            }
            if let Some(cfg) = match_configured_by_model(raw) {
                return Ok(cfg);
            }
            if let Some(local) = match_ready_local(raw) {
                return Ok(local);
            }
            return Err(format_backend_not_found_error(
                raw,
                &snap.backends,
                &ready_locals,
            ));
        }

        if snap.backends.is_empty() {
            if !ready_locals.is_empty() {
                let names: Vec<String> = ready_locals
                    .iter()
                    .map(|e| format!("\"{}\"", e.model_id.as_deref().unwrap_or(&e.slug)))
                    .collect();
                return Err(format!(
                    "No image generation model is configured. Add and activate one in Settings → Image Generation, or pass one of the ready on-disk local models via `model`: {}.",
                    names.join(", ")
                ));
            }
            return Err("No image generation model is configured. Add and activate one in Settings → Image Generation.".into());
        }

        if snap.backends.len() == 1 {
            return Ok(snap.backends[0].clone());
        }

        if let Some(active_id) = snap.active_backend_id.as_deref()
            && let Some(active) = snap.backends.iter().find(|b| b.id == active_id)
        {
            return Ok(active.clone());
        }

        Ok(snap.backends[0].clone())
    }

    pub fn list_backend_summaries(&self) -> Vec<ImageBackendSummary> {
        let snap = self.snapshot();
        snap.backends
            .into_iter()
            .map(|b| {
                let is_active = snap.active_backend_id.as_deref() == Some(b.id.as_str());
                ImageBackendSummary {
                    id: b.id,
                    name: b.name,
                    kind: b.kind,
                    model: b.model,
                    is_active,
                    local_status: b.local_status,
                }
            })
            .collect()
    }
}

fn parse_quantize_from_slug_or_model(slug: &str, model_id: &str) -> u8 {
    for candidate in [slug, model_id] {
        let lower = candidate.trim().to_ascii_lowercase();
        for q in [3u8, 4, 5, 6, 8] {
            if lower.ends_with(&format!("-q{q}")) {
                return q;
            }
        }
    }
    DEFAULT_LOCAL_MLX_QUANTIZE
}

fn format_bytes_compact(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

fn synthetic_local_backend(entry: &LocalModelEntry) -> ImageBackendConfig {
    let model_id = entry.model_id.clone().unwrap_or_else(|| entry.slug.clone());
    let quantize = parse_quantize_from_slug_or_model(&entry.slug, &model_id);
    let display_name = model_id
        .split('/')
        .next_back()
        .unwrap_or(&model_id)
        .to_string();
    ImageBackendConfig {
        id: format!("local:{}", entry.slug),
        name: display_name,
        kind: ImageBackendKind::LocalMlx,
        base_url: String::new(),
        model: model_id.clone(),
        default_size: default_image_size(),
        default_ratio: default_image_ratio(),
        has_api_key: false,
        quantize: Some(quantize),
        steps: Some(default_steps_for_model(&model_id, None)),
        local_status: Some("ready".into()),
        local_path: Some(entry.path.clone()),
        local_progress: None,
        local_progress_fraction: Some(1.0),
        local_error: None,
    }
}

fn format_backend_not_found_error(
    raw: &str,
    backends: &[ImageBackendConfig],
    ready_locals: &[&LocalModelEntry],
) -> String {
    let mut parts = Vec::new();
    if !backends.is_empty() {
        let configured: Vec<String> = backends.iter().map(|b| format!("\"{}\"", b.name)).collect();
        parts.push(format!("Configured backends: {}", configured.join(", ")));
    }
    if !ready_locals.is_empty() {
        let locals: Vec<String> = ready_locals
            .iter()
            .map(|e| format!("\"{}\"", e.model_id.as_deref().unwrap_or(&e.slug)))
            .collect();
        parts.push(format!("Ready on-disk local models: {}", locals.join(", ")));
    }
    if parts.is_empty() {
        format!(
            "Image backend \"{raw}\" was not found. No image generation model is configured yet."
        )
    } else {
        format!(
            "Image backend \"{raw}\" was not found. {}.",
            parts.join("; ")
        )
    }
}

/// Builds provider-agnostic system-prompt guidance for `generate_image` strictly from the
/// user's configured backend display names/IDs, ready on-disk local models, and host device
/// capabilities (never hardcoding any image-model vendor name).
pub fn format_image_gen_prompt_hint_from_snapshot(snap: &ImageGenSnapshot) -> String {
    format_image_gen_prompt_hint_with_device(snap, &detect_device_capability_summary())
}

pub fn format_image_gen_prompt_hint_with_device(
    snap: &ImageGenSnapshot,
    device_summary: &str,
) -> String {
    let base = format!(
        "- For image generation, call `generate_image`. Host device: {device_summary}. Choose `size`/`ratio` to match the request and choose `steps` dynamically for the model/RAM (Settings values are fallbacks). Verify the returned file path succeeded before replying with `![Generated image](<path>)`, no raw base64."
    );

    // Collect ready on-disk local models that aren't already represented by a configured LocalMlx backend.
    let extra_ready_locals: Vec<&LocalModelEntry> = snap
        .local_models
        .iter()
        .filter(|e| e.status == "ready")
        .filter(|e| {
            let mid = e.model_id.as_deref().unwrap_or(&e.slug).trim();
            !snap.backends.iter().any(|b| {
                b.kind == ImageBackendKind::LocalMlx && b.model.trim().eq_ignore_ascii_case(mid)
            })
        })
        .collect();

    if snap.backends.is_empty() && extra_ready_locals.is_empty() {
        return format!(
            "{base} If no image model is configured, tell the user to add one in **Settings → Image Generation**."
        );
    }

    if snap.backends.len() == 1 && extra_ready_locals.is_empty() {
        return format!(
            "{base} Only one image backend is configured, so call `generate_image` immediately without asking the user to pick one."
        );
    }

    let mut sections = Vec::new();
    if !snap.backends.is_empty() {
        let entries: Vec<String> = snap
            .backends
            .iter()
            .map(|b| {
                let is_default = snap.active_backend_id.as_deref() == Some(b.id.as_str());
                let location = match b.kind {
                    ImageBackendKind::LocalMlx => {
                        let st = b.local_status.as_deref().unwrap_or("not_downloaded");
                        format!("local/{st}")
                    }
                    ImageBackendKind::LocalHttp => "local".to_string(),
                    ImageBackendKind::OpenaiCompatible | ImageBackendKind::Agnes => {
                        "cloud".to_string()
                    }
                };
                if is_default {
                    format!(
                        "{} ({}) — {location}, default, model: {}",
                        b.name, b.id, b.model
                    )
                } else {
                    format!("{} ({}) — {location}, model: {}", b.name, b.id, b.model)
                }
            })
            .collect();
        sections.push(format!(
            "Configured image backends: {}.",
            entries.join("; ")
        ));
    }
    if !extra_ready_locals.is_empty() {
        let local_entries: Vec<String> = extra_ready_locals
            .iter()
            .map(|e| {
                let mid = e.model_id.as_deref().unwrap_or(&e.slug);
                let src = if e.source == "hf_cache" {
                    "hf_cache"
                } else {
                    "managed"
                };
                match e.size_bytes.filter(|&b| b > 0) {
                    Some(bytes) => format!("{mid} ({src}, {})", format_bytes_compact(bytes)),
                    None => format!("{mid} ({src})"),
                }
            })
            .collect();
        sections.push(format!(
            "Ready on-disk local models: {}.",
            local_entries.join("; ")
        ));
    }

    let selection_rule = if snap.backends.is_empty() {
        "No default backend saved; pass a ready local model ID via `backend` or `model`."
    } else if snap.active_backend_id.is_some() {
        "If asked to switch models or try local, pick or list only the entries above — never ask the user to name generic external image models. Ready local models run via `backend` or `model` even if unsaved. Use the configured default backend when the user does not ask to choose; otherwise ask briefly which configured backend to use, then call `generate_image`."
    } else {
        "If asked to switch models or try local, pick or list only the entries above — never ask the user to name generic external image models. Ready local models run via `backend` or `model` even if unsaved. Otherwise ask briefly which configured backend to use, then call `generate_image`."
    };

    format!("{base} {} {selection_rule}", sections.join(" "))
}

pub fn format_image_gen_prompt_hint(store: &ImageGenerationStore) -> String {
    format_image_gen_prompt_hint_from_snapshot(&store.snapshot())
}

#[cfg(target_os = "macos")]
fn store_backend_key(backend_id: &str, key: &str) -> Result<(), String> {
    security_framework::passwords::set_generic_password(
        KEYCHAIN_SERVICE,
        backend_id,
        key.as_bytes(),
    )
    .map_err(|_| "Could not store image backend API key in macOS Keychain.".into())
}

#[cfg(not(target_os = "macos"))]
fn store_backend_key(_backend_id: &str, _key: &str) -> Result<(), String> {
    Err("Platform Keychain storage unavailable.".into())
}

#[cfg(target_os = "macos")]
fn load_backend_key(backend_id: &str) -> Option<String> {
    security_framework::passwords::get_generic_password(KEYCHAIN_SERVICE, backend_id)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .filter(|s| !s.trim().is_empty())
}

#[cfg(not(target_os = "macos"))]
fn load_backend_key(_backend_id: &str) -> Option<String> {
    None
}

#[cfg(target_os = "macos")]
fn erase_backend_key(backend_id: &str) {
    let _ = security_framework::passwords::delete_generic_password(KEYCHAIN_SERVICE, backend_id);
}

#[cfg(not(target_os = "macos"))]
fn erase_backend_key(_backend_id: &str) {}

pub fn resolve_image_endpoint_url(base_url: &str) -> String {
    let trimmed = base_url.trim().trim_end_matches('/');
    if trimmed.ends_with("/images/generations") {
        trimmed.to_string()
    } else {
        format!("{trimmed}/images/generations")
    }
}

/// Builds the JSON payload for `/images/generations` according to the configured backend kind.
/// - `agnes`: sets `"return_base64": true` and **omits** top-level `response_format`.
/// - `openai_compatible`: sends standard `"response_format": "b64_json"`.
/// - `local_http`: sends minimal compatible payload without requiring an API key.
pub fn build_image_generation_payload(
    backend: &ImageBackendConfig,
    prompt: &str,
    size: Option<&str>,
    ratio: Option<&str>,
) -> Value {
    let effective_size = size
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&backend.default_size);
    let effective_ratio = ratio
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&backend.default_ratio);

    let mut payload = json!({
        "model": backend.model,
        "prompt": prompt,
        "size": effective_size,
    });

    match backend.kind {
        ImageBackendKind::Agnes => {
            payload["return_base64"] = json!(true);
            if !effective_ratio.is_empty() {
                payload["aspect_ratio"] = json!(effective_ratio);
            }
            // Explicitly omit top-level `response_format` for Agnes compatibility.
        }
        ImageBackendKind::OpenaiCompatible => {
            payload["response_format"] = json!("b64_json");
        }
        ImageBackendKind::LocalHttp | ImageBackendKind::LocalMlx => {
            if !effective_ratio.is_empty() {
                payload["aspect_ratio"] = json!(effective_ratio);
            }
        }
    }
    payload
}

pub fn build_image_generation_payload_with_steps(
    backend: &ImageBackendConfig,
    prompt: &str,
    size: Option<&str>,
    ratio: Option<&str>,
    steps: Option<u32>,
) -> Value {
    let mut payload = build_image_generation_payload(backend, prompt, size, ratio);
    if let Some(s) = steps.filter(|&v| v > 0)
        && matches!(
            backend.kind,
            ImageBackendKind::LocalHttp | ImageBackendKind::LocalMlx
        )
    {
        payload["steps"] = json!(s);
    }
    payload
}

fn decode_base64_image_bytes(raw: &str) -> Result<Vec<u8>, String> {
    let stripped = match raw.trim().split_once(";base64,") {
        Some((_, b64)) => b64.trim(),
        None => raw.trim(),
    };
    base64::engine::general_purpose::STANDARD
        .decode(stripped)
        .map_err(|e| format!("Failed to decode base64 image data: {e}"))
}

pub async fn generate_image_with_backend(
    backend: &ImageBackendConfig,
    api_key: Option<&str>,
    output_dir: &Path,
    prompt: &str,
    size: Option<&str>,
    ratio: Option<&str>,
    cancel: &CancellationToken,
) -> Result<PathBuf, String> {
    generate_image_with_backend_steps(
        backend, api_key, output_dir, prompt, size, ratio, None, cancel,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn generate_image_with_backend_steps(
    backend: &ImageBackendConfig,
    api_key: Option<&str>,
    output_dir: &Path,
    prompt: &str,
    size: Option<&str>,
    ratio: Option<&str>,
    steps_override: Option<u32>,
    cancel: &CancellationToken,
) -> Result<PathBuf, String> {
    let prompt_trimmed = prompt.trim();
    if prompt_trimmed.is_empty() {
        return Err("Image prompt cannot be empty.".into());
    }
    let url = resolve_image_endpoint_url(&backend.base_url);
    let payload = build_image_generation_payload_with_steps(
        backend,
        prompt_trimmed,
        size,
        ratio,
        steps_override,
    );

    let client = reqwest::Client::builder()
        .timeout(IMAGE_GEN_TIMEOUT)
        .connect_timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| format!("Failed to build HTTP client: {e}"))?;

    let mut req = client.post(&url).json(&payload);
    if let Some(key) = api_key.map(str::trim).filter(|s| !s.is_empty()) {
        req = req.bearer_auth(key);
    }

    let response = tokio::select! {
        _ = cancel.cancelled() => return Err("Image generation cancelled.".into()),
        res = req.send() => res.map_err(|e| format!("Image request failed: {e}"))?,
    };

    let status = response.status();
    if !status.is_success() {
        let body = response.text().await.unwrap_or_default();
        let snippet: String = body.chars().take(400).collect();
        return Err(format!(
            "Image generation failed (HTTP {}): {}",
            status.as_u16(),
            snippet
        ));
    }

    let json_body: Value = tokio::select! {
        _ = cancel.cancelled() => return Err("Image generation cancelled.".into()),
        res = response.json() => res.map_err(|e| format!("Invalid image API JSON response: {e}"))?,
    };

    let first = json_body
        .get("data")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .ok_or_else(|| "Image API response missing `data[0]` entry.".to_string())?;

    let png_bytes: Vec<u8> = if let Some(b64) = first
        .get("b64_json")
        .or_else(|| first.get("image"))
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
    {
        decode_base64_image_bytes(b64)?
    } else if let Some(img_url) = first
        .get("url")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
    {
        if img_url.starts_with("http://") || img_url.starts_with("https://") {
            let dl = tokio::select! {
                _ = cancel.cancelled() => return Err("Image download cancelled.".into()),
                res = client.get(img_url).send() => res.map_err(|e| format!("Failed to download generated image: {e}"))?,
            };
            if !dl.status().is_success() {
                return Err(format!(
                    "Failed to download generated image (HTTP {}).",
                    dl.status().as_u16()
                ));
            }
            dl.bytes()
                .await
                .map_err(|e| format!("Failed to read generated image bytes: {e}"))?
                .to_vec()
        } else {
            let local = PathBuf::from(img_url.trim_start_matches("file://"));
            tokio::fs::read(&local)
                .await
                .map_err(|e| format!("Failed to read local image path {}: {e}", local.display()))?
        }
    } else {
        return Err("Image API response contained neither `b64_json` nor `url`.".into());
    };

    tokio::fs::create_dir_all(output_dir)
        .await
        .map_err(|e| format!("Failed to create generated image directory: {e}"))?;
    let out_path = output_dir.join(format!("{}.png", Uuid::new_v4()));
    tokio::fs::write(&out_path, &png_bytes)
        .await
        .map_err(|e| format!("Failed to save generated image: {e}"))?;
    Ok(out_path)
}

/// Starts a background download + quantization pass via `mflux-save` into
/// `~/.soteria/models/image/<slug>`.
pub fn start_local_model_pull(
    store: &ImageGenerationStore,
    model: &str,
    quantize: Option<u8>,
) -> Result<ImageGenSnapshot, String> {
    let model_trimmed = validate_local_model_id(model)?;
    let q = normalize_quantize(quantize);
    let search_dirs = default_binary_search_dirs();
    let (program, prefix_args): (PathBuf, Vec<String>) =
        if let Some(direct) = find_executable_in("mflux-save", &search_dirs) {
            (direct, Vec::new())
        } else if let Some(uv) = find_executable_in("uv", &search_dirs) {
            (
                uv,
                vec![
                    "tool".into(),
                    "run".into(),
                    "--from".into(),
                    "mflux".into(),
                    "mflux-save".into(),
                ],
            )
        } else {
            return Err(missing_mflux_error_message());
        };

    let slug = local_model_slug(&model_trimmed, q);
    let target_dir = store.models_dir().join(&slug);
    if let Ok(map) = pull_tracker().lock()
        && let Some(existing) = map.get(&slug)
        && existing.status == "downloading"
    {
        return Ok(store.snapshot());
    }

    if let Ok(mut map) = pull_tracker().lock() {
        map.insert(
            slug.clone(),
            LocalPullState {
                status: "downloading".into(),
                progress_text: format!("Starting download for {model_trimmed} ({q}-bit)…"),
                progress_fraction: None,
                error: None,
                started_at_ms: now_epoch_ms(),
            },
        );
    }

    let cancel_flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let cancel_notify = std::sync::Arc::new(tokio::sync::Notify::new());
    if let Ok(mut active) = active_pulls().lock() {
        active.insert(
            slug.clone(),
            ActivePullHandle {
                cancel_flag: cancel_flag.clone(),
                cancel_notify: cancel_notify.clone(),
            },
        );
    }

    let save_args = build_local_mlx_save_args_for_model(&model_trimmed, q, &target_dir);
    tokio::spawn(async move {
        if let Err(e) = tokio::fs::create_dir_all(&target_dir).await {
            if let Ok(mut active) = active_pulls().lock() {
                active.remove(&slug);
            }
            if !cancel_flag.load(std::sync::atomic::Ordering::SeqCst)
                && let Ok(mut map) = pull_tracker().lock()
            {
                map.insert(
                    slug,
                    LocalPullState {
                        status: "error".into(),
                        progress_text: String::new(),
                        progress_fraction: None,
                        error: Some(format!("Failed to create model directory: {e}")),
                        started_at_ms: now_epoch_ms(),
                    },
                );
            }
            return;
        }

        let mut cmd = tokio::process::Command::new(&program);
        cmd.args(&prefix_args)
            .args(&save_args)
            .env("PYTHONUNBUFFERED", "1")
            .env("HF_HUB_DISABLE_PROGRESS_BARS", "0")
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        if let Some(path_val) = augmented_path_env() {
            cmd.env("PATH", path_val);
        }

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                if let Ok(mut active) = active_pulls().lock() {
                    active.remove(&slug);
                }
                if !cancel_flag.load(std::sync::atomic::Ordering::SeqCst)
                    && let Ok(mut map) = pull_tracker().lock()
                {
                    map.insert(
                        slug,
                        LocalPullState {
                            status: "error".into(),
                            progress_text: String::new(),
                            progress_fraction: None,
                            error: Some(format!("Failed to launch mflux-save: {e}")),
                            started_at_ms: now_epoch_ms(),
                        },
                    );
                }
                return;
            }
        };

        let last_lines = std::sync::Arc::new(Mutex::new(Vec::<String>::new()));
        let handle_stream = |slug_c: String,
                             lines_c: std::sync::Arc<Mutex<Vec<String>>>,
                             flag_c: std::sync::Arc<std::sync::atomic::AtomicBool>,
                             seg: String| {
            if flag_c.load(std::sync::atomic::Ordering::SeqCst) {
                return;
            }
            if let Ok(mut l) = lines_c.lock() {
                l.push(seg.clone());
                if l.len() > 32 {
                    l.remove(0);
                }
            }
            if let Some((fraction, label)) = parse_pull_progress_segment(&seg)
                && let Ok(mut map) = pull_tracker().lock()
                && let Some(st) = map.get_mut(&slug_c)
            {
                st.progress_text = label;
                if fraction.is_some()
                    || seg.to_ascii_lowercase().contains("saving")
                    || seg.to_ascii_lowercase().contains("quantiz")
                {
                    st.progress_fraction = fraction;
                }
            }
        };

        let stdout_task = child.stdout.take().map(|mut stdout| {
            let slug_c = slug.clone();
            let lines_c = last_lines.clone();
            let flag_c = cancel_flag.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let mut pending = String::new();
                while let Ok(n) = stdout.read(&mut buf).await {
                    if n == 0 || flag_c.load(std::sync::atomic::Ordering::SeqCst) {
                        break;
                    }
                    for seg in drain_delimited_segments(&mut pending, &buf[..n]) {
                        handle_stream(slug_c.clone(), lines_c.clone(), flag_c.clone(), seg);
                    }
                }
                let tail = strip_ansi(&pending);
                let tail = tail.trim();
                if !tail.is_empty() && !flag_c.load(std::sync::atomic::Ordering::SeqCst) {
                    handle_stream(slug_c, lines_c, flag_c, tail.to_string());
                }
            })
        });
        let stderr_task = child.stderr.take().map(|mut stderr| {
            let slug_c = slug.clone();
            let lines_c = last_lines.clone();
            let flag_c = cancel_flag.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let mut pending = String::new();
                while let Ok(n) = stderr.read(&mut buf).await {
                    if n == 0 || flag_c.load(std::sync::atomic::Ordering::SeqCst) {
                        break;
                    }
                    for seg in drain_delimited_segments(&mut pending, &buf[..n]) {
                        handle_stream(slug_c.clone(), lines_c.clone(), flag_c.clone(), seg);
                    }
                }
                let tail = strip_ansi(&pending);
                let tail = tail.trim();
                if !tail.is_empty() && !flag_c.load(std::sync::atomic::Ordering::SeqCst) {
                    handle_stream(slug_c, lines_c, flag_c, tail.to_string());
                }
            })
        });

        let mut was_cancelled = false;
        let wait_res = tokio::select! {
            _ = cancel_notify.notified() => {
                was_cancelled = true;
                let _ = child.kill().await;
                let _ = child.wait().await;
                None
            }
            res = child.wait() => Some(res),
        };
        if let Some(t) = stdout_task {
            t.abort();
        }
        if let Some(t) = stderr_task {
            t.abort();
        }
        if let Ok(mut active) = active_pulls().lock() {
            active.remove(&slug);
        }

        if was_cancelled || cancel_flag.load(std::sync::atomic::Ordering::SeqCst) {
            if target_dir.exists() {
                let _ = std::fs::remove_dir_all(&target_dir);
            }
            if let Ok(mut map) = pull_tracker().lock() {
                map.remove(&slug);
            }
            return;
        }

        let succeeded = matches!(wait_res, Some(Ok(status)) if status.success())
            && is_model_dir_ready(&target_dir);
        if let Ok(mut map) = pull_tracker().lock() {
            if succeeded {
                map.insert(
                    slug,
                    LocalPullState {
                        status: "ready".into(),
                        progress_text: "Ready".into(),
                        progress_fraction: Some(1.0),
                        error: None,
                        started_at_ms: now_epoch_ms(),
                    },
                );
            } else {
                let captured = last_lines
                    .lock()
                    .ok()
                    .map(|l| l.clone())
                    .unwrap_or_default();
                let err_msg = format_local_pull_error(&captured);
                map.insert(
                    slug,
                    LocalPullState {
                        status: "error".into(),
                        progress_text: String::new(),
                        progress_fraction: None,
                        error: Some(err_msg),
                        started_at_ms: now_epoch_ms(),
                    },
                );
            }
        }
    });

    Ok(store.snapshot())
}

/// Cancels an active `mflux-save` pull for the given model ID/slug, terminates the child
/// process cleanly, removes any partial directory under `~/.soteria/models/image/<slug>`,
/// and resets status back to `not_downloaded`.
pub fn cancel_local_model_pull(
    store: &ImageGenerationStore,
    model_id: &str,
    quantize: Option<u8>,
) -> Result<ImageGenSnapshot, String> {
    let q = normalize_quantize(quantize);
    let slug = local_model_slug(model_id, q);
    let maybe_handle = active_pulls()
        .lock()
        .ok()
        .and_then(|mut map| map.remove(&slug).or_else(|| map.remove(model_id.trim())));
    if let Some(handle) = maybe_handle {
        handle
            .cancel_flag
            .store(true, std::sync::atomic::Ordering::SeqCst);
        handle.cancel_notify.notify_waiters();
    }
    let dir = store.models_dir().join(&slug);
    if dir.exists() {
        std::fs::remove_dir_all(&dir)
            .map_err(|e| format!("Failed to clean partial model directory: {e}"))?;
    }
    if let Ok(mut map) = pull_tracker().lock() {
        map.remove(&slug);
        map.remove(model_id.trim());
    }
    Ok(store.snapshot())
}

/// Removes a cached managed local model directory (or an HF cache `models--org--repo`
/// directory when `model` matches one) to free disk space.
pub fn delete_local_model(
    store: &ImageGenerationStore,
    model: &str,
    quantize: Option<u8>,
) -> Result<ImageGenSnapshot, String> {
    let q = normalize_quantize(quantize);
    let slug = local_model_slug(model, q);
    if let Some(handle) = active_pulls().lock().ok().and_then(|mut m| m.remove(&slug)) {
        handle
            .cancel_flag
            .store(true, std::sync::atomic::Ordering::SeqCst);
        handle.cancel_notify.notify_waiters();
    }
    let dir = store.models_dir().join(&slug);
    let mut removed_any = false;
    if dir.exists() {
        std::fs::remove_dir_all(&dir)
            .map_err(|e| format!("Failed to delete local model cache: {e}"))?;
        removed_any = true;
    }
    if !removed_any && let Some(hf_hub) = default_hf_hub_dir() {
        let normalized_id = model
            .trim()
            .strip_prefix("hf__")
            .map(|s| s.replace("__", "/"))
            .unwrap_or_else(|| model.trim().to_string());
        if let Some((org, repo)) = normalized_id.split_once('/') {
            let repo_dir = hf_hub.join(format!("models--{org}--{repo}"));
            if repo_dir.exists() {
                // Collect canonical symlink targets owned by this repo so shared blobs stay safe.
                let candidate_blobs = collect_symlink_targets(&repo_dir.join("snapshots"));
                std::fs::remove_dir_all(&repo_dir)
                    .map_err(|e| format!("Failed to delete Hugging Face cache: {e}"))?;
                // Remove any blob file no longer referenced by any sibling repo snapshot.
                let still_referenced = collect_all_sibling_refs(&hf_hub, &repo_dir);
                for blob in candidate_blobs {
                    if blob.starts_with(hf_hub.join("blobs"))
                        && !still_referenced.contains(&blob)
                        && blob.exists()
                    {
                        let _ = std::fs::remove_file(&blob);
                    }
                }
            }
        }
    }
    if let Ok(mut map) = pull_tracker().lock() {
        map.remove(&slug);
    }
    Ok(store.snapshot())
}

fn collect_symlink_targets(root: &Path) -> std::collections::HashSet<PathBuf> {
    let mut targets = std::collections::HashSet::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if let Ok(meta) = std::fs::symlink_metadata(&path) {
                if meta.file_type().is_symlink() {
                    if let Ok(canon) = std::fs::canonicalize(&path) {
                        targets.insert(canon);
                    }
                } else if meta.is_dir() {
                    stack.push(path);
                }
            }
        }
    }
    targets
}

fn collect_all_sibling_refs(hf_hub: &Path, skip_repo: &Path) -> std::collections::HashSet<PathBuf> {
    let mut refs = std::collections::HashSet::new();
    let Ok(entries) = std::fs::read_dir(hf_hub) else {
        return refs;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path == skip_repo || !path.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.starts_with("models--") {
            continue;
        }
        refs.extend(collect_symlink_targets(&path.join("snapshots")));
    }
    refs
}

fn augmented_path_env() -> Option<std::ffi::OsString> {
    let dirs = default_binary_search_dirs();
    std::env::join_paths(dirs).ok()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalRenderOutput {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub requested_width: u32,
    pub requested_height: u32,
    pub clamped_for_ram: bool,
}

pub async fn generate_image_local_mlx(
    backend: &ImageBackendConfig,
    store: &ImageGenerationStore,
    prompt: &str,
    size: Option<&str>,
    ratio: Option<&str>,
    steps_override: Option<u32>,
    cancel: &CancellationToken,
) -> Result<PathBuf, String> {
    generate_image_local_mlx_detailed(backend, store, prompt, size, ratio, steps_override, cancel)
        .await
        .map(|r| r.path)
}

pub async fn generate_image_local_mlx_detailed(
    backend: &ImageBackendConfig,
    store: &ImageGenerationStore,
    prompt: &str,
    size: Option<&str>,
    ratio: Option<&str>,
    steps_override: Option<u32>,
    cancel: &CancellationToken,
) -> Result<LocalRenderOutput, String> {
    let search_dirs = default_binary_search_dirs();
    generate_image_local_mlx_detailed_in(
        backend,
        store,
        prompt,
        size,
        ratio,
        steps_override,
        &search_dirs,
        cancel,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn generate_image_local_mlx_in(
    backend: &ImageBackendConfig,
    store: &ImageGenerationStore,
    prompt: &str,
    size: Option<&str>,
    ratio: Option<&str>,
    steps_override: Option<u32>,
    search_dirs: &[PathBuf],
    cancel: &CancellationToken,
) -> Result<PathBuf, String> {
    generate_image_local_mlx_detailed_in(
        backend,
        store,
        prompt,
        size,
        ratio,
        steps_override,
        search_dirs,
        cancel,
    )
    .await
    .map(|r| r.path)
}

#[allow(clippy::too_many_arguments)]
pub async fn generate_image_local_mlx_detailed_in(
    backend: &ImageBackendConfig,
    store: &ImageGenerationStore,
    prompt: &str,
    size: Option<&str>,
    ratio: Option<&str>,
    steps_override: Option<u32>,
    search_dirs: &[PathBuf],
    cancel: &CancellationToken,
) -> Result<LocalRenderOutput, String> {
    let prompt_trimmed = prompt.trim();
    if prompt_trimmed.is_empty() {
        return Err("Image prompt cannot be empty.".into());
    }
    let route = resolve_mflux_route(&backend.model);
    let (program, prefix_args): (PathBuf, Vec<String>) = if let Some(direct) =
        find_executable_in(route.binary, search_dirs)
    {
        (direct, Vec::new())
    } else if route.binary == "mflux-generate" {
        return Err(missing_mflux_error_message());
    } else {
        return Err(format!(
            "Local MLX binary `{}` (required for `{}`) was not found. Upgrade mflux with `uv tool install --upgrade mflux`.",
            route.binary, backend.model
        ));
    };
    let q = normalize_quantize(backend.quantize);
    let steps = resolve_effective_steps(backend, steps_override);
    let cached_dir = store.local_model_dir(&backend.model, q);
    let model_target = if is_model_dir_ready(&cached_dir) {
        cached_dir.to_string_lossy().to_string()
    } else if let Some(lp) = backend
        .local_path
        .as_deref()
        .map(Path::new)
        .filter(|p| is_model_dir_ready(p))
    {
        lp.to_string_lossy().to_string()
    } else {
        backend.model.trim().to_string()
    };

    let effective_size = size
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&backend.default_size);
    let effective_ratio = ratio
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&backend.default_ratio);
    let (requested_width, requested_height) =
        resolve_local_dimensions(Some(effective_size), Some(effective_ratio));
    let (width, height, clamped_for_ram) =
        clamp_local_mlx_dimensions_for_ram(requested_width, requested_height, detect_host_ram_gb());

    let output_dir = store.generated_dir();
    tokio::fs::create_dir_all(&output_dir)
        .await
        .map_err(|e| format!("Failed to create generated image directory: {e}"))?;
    let out_path = output_dir.join(format!("{}.png", Uuid::new_v4()));

    let gen_args = build_local_mlx_generate_args_for_model(
        &backend.model,
        &model_target,
        prompt_trimmed,
        &out_path,
        width,
        height,
        steps,
        q,
    );

    let mut cmd = tokio::process::Command::new(&program);
    cmd.args(&prefix_args)
        .args(&gen_args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    if let Some(path_val) = augmented_path_env() {
        cmd.env("PATH", path_val);
    }

    let child = cmd
        .spawn()
        .map_err(|e| format!("Failed to start local image runner: {e}"))?;

    let output = tokio::select! {
        _ = cancel.cancelled() => return Err("Image generation cancelled.".into()),
        res = tokio::time::timeout(LOCAL_MLX_GEN_TIMEOUT, child.wait_with_output()) => {
            match res {
                Ok(Ok(out)) => out,
                Ok(Err(e)) => return Err(format!("Local image runner failed: {e}")),
                Err(_) => return Err(format!(
                    "Local image generation timed out after {}s ({} at {}x{}, {} steps).",
                    LOCAL_MLX_GEN_TIMEOUT.as_secs(),
                    route.binary,
                    width,
                    height,
                    steps
                )),
            }
        }
    };

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let snippet: String = stderr.trim().chars().take(400).collect();
        #[cfg(unix)]
        {
            use std::os::unix::process::ExitStatusExt;
            if let Some(sig) = output.status.signal() {
                if sig == 9 {
                    return Err(format!(
                        "Local image generation was killed by the OS (SIGKILL — likely out of memory at {width}x{height}). Try a smaller size like 1024x1024 or 1344x768."
                    ));
                }
                return Err(if snippet.is_empty() {
                    format!("Local image generation terminated by signal {sig}.")
                } else {
                    format!("Local image generation terminated by signal {sig}: {snippet}")
                });
            }
        }
        return Err(if snippet.is_empty() {
            format!(
                "Local image generation failed (exit {}).",
                output
                    .status
                    .code()
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| "unknown".into())
            )
        } else {
            format!("Local image generation failed: {snippet}")
        });
    }

    if !out_path.exists() {
        return Err("Local image runner finished without writing the output PNG.".into());
    }
    Ok(LocalRenderOutput {
        path: out_path,
        width,
        height,
        requested_width,
        requested_height,
        clamped_for_ram,
    })
}

pub struct GenerateImageTool {
    store: ImageGenerationStore,
}

impl GenerateImageTool {
    pub fn new() -> Self {
        Self {
            store: ImageGenerationStore::open_default(),
        }
    }

    pub fn with_store(store: ImageGenerationStore) -> Self {
        Self { store }
    }
}

impl Default for GenerateImageTool {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl RuntimeTool for GenerateImageTool {
    fn name(&self) -> &'static str {
        "generate_image"
    }

    fn description(&self) -> &'static str {
        "Generate an image from a text prompt using any configured image generation backend or ready on-disk local model (invoked automatically even if not saved as the default backend). Saves a PNG under ~/.soteria/generated/ and returns its local path."
    }

    fn is_read_only(&self) -> bool {
        true
    }

    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "prompt": { "type": "string", "description": "Detailed description of the image to generate." },
                "backend": { "type": "string", "description": "Optional configured backend ID/name OR ready on-disk local model ID/slug (case-insensitive) to use for this request." },
                "model": { "type": "string", "description": "Optional model ID or slug (including any ready on-disk local model) to run directly on-device even when not saved as the default backend." },
                "size": { "type": "string", "description": "Optional image size chosen for the user request (e.g. '1024x576', '768x768', '1536x1024', '2K'). Falls back to Settings only if omitted." },
                "ratio": { "type": "string", "description": "Optional aspect ratio (e.g. '1:1', '16:9', '9:16', '4:3')." },
                "steps": { "type": "integer", "minimum": 1, "description": "Optional inference step count chosen dynamically for the active model type (e.g., 4–8 for fast/turbo models, higher for detailed models). Overrides the backend fallback when provided." }
            },
            "required": ["prompt"],
            "additionalProperties": false
        })
    }

    async fn execute(
        &self,
        _workspace_root: &Path,
        input: &Value,
        cancel: CancellationToken,
    ) -> ToolExecutionResult {
        let Some(prompt) = input
            .get("prompt")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            return ToolExecutionResult {
                output: "Missing required parameter `prompt`.".into(),
                is_error: true,
                summary: "Image generation failed".into(),
                file_diff: None,
            };
        };

        let backend_arg = input.get("backend").and_then(Value::as_str);
        let model_arg = input.get("model").and_then(Value::as_str);
        let backend = match self.store.resolve_backend_or_local(backend_arg, model_arg) {
            Ok(b) => b,
            Err(err) => {
                let summary = if err.contains("No image generation model") {
                    "No image model configured"
                } else {
                    "Image backend not found"
                };
                return ToolExecutionResult {
                    output: err,
                    is_error: true,
                    summary: summary.into(),
                    file_diff: None,
                };
            }
        };

        let size = input.get("size").and_then(Value::as_str);
        let ratio = input.get("ratio").and_then(Value::as_str);
        let steps_override = input
            .get("steps")
            .and_then(Value::as_u64)
            .filter(|&v| v > 0)
            .map(|v| v as u32);

        let result: Result<(PathBuf, Option<LocalRenderOutput>), String> =
            if backend.kind == ImageBackendKind::LocalMlx {
                generate_image_local_mlx_detailed(
                    &backend,
                    &self.store,
                    prompt,
                    size,
                    ratio,
                    steps_override,
                    &cancel,
                )
                .await
                .map(|r| (r.path.clone(), Some(r)))
            } else {
                let api_key = if backend.has_api_key {
                    load_backend_key(&backend.id)
                } else {
                    None
                };
                generate_image_with_backend_steps(
                    &backend,
                    api_key.as_deref(),
                    &self.store.generated_dir(),
                    prompt,
                    size,
                    ratio,
                    steps_override,
                    &cancel,
                )
                .await
                .map(|p| (p, None))
            };

        match result {
            Ok((path, local_meta)) => {
                let abs = path.to_string_lossy().to_string();
                let mut payload = json!({
                    "ok": true,
                    "path": abs,
                    "backend_id": backend.id,
                    "backend_name": backend.name,
                    "model": backend.model,
                    "markdown": format!("![Generated image]({abs})")
                });
                if let Some(meta) = local_meta {
                    payload["width"] = json!(meta.width);
                    payload["height"] = json!(meta.height);
                    payload["rendered_size"] = json!(format!("{}x{}", meta.width, meta.height));
                    if meta.clamped_for_ram {
                        payload["requested_size"] = json!(format!(
                            "{}x{}",
                            meta.requested_width, meta.requested_height
                        ));
                        payload["clamped_for_ram"] = json!(true);
                        payload["note"] = json!(format!(
                            "Clamped from {}x{} to {}x{} to stay within unified memory headroom.",
                            meta.requested_width, meta.requested_height, meta.width, meta.height
                        ));
                    }
                }
                ToolExecutionResult {
                    output: payload.to_string(),
                    is_error: false,
                    summary: "Generated image".into(),
                    file_diff: None,
                }
            }
            Err(err) => ToolExecutionResult {
                output: err,
                is_error: true,
                summary: "Image generation failed".into(),
                file_diff: None,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    async fn spawn_mock_image_server(
        response_json: String,
    ) -> (String, tokio::sync::oneshot::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = vec![0u8; 8192];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let _ = tx.send(req);
                let reply = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    response_json.len(),
                    response_json
                );
                let _ = sock.write_all(reply.as_bytes()).await;
            }
        });
        (format!("http://127.0.0.1:{}/v1", addr.port()), rx)
    }

    #[tokio::test]
    async fn agnes_backend_sends_return_base64_and_omits_response_format() {
        let fake_png = base64::engine::general_purpose::STANDARD.encode(b"\x89PNG\r\n\x1a\nfake");
        let (base_url, rx) =
            spawn_mock_image_server(json!({ "data": [{ "b64_json": fake_png }] }).to_string())
                .await;
        let dir = std::env::temp_dir().join(format!("soteria-img-agnes-{}", Uuid::new_v4()));
        let store = ImageGenerationStore::open_in_dir(&dir);
        let backend = ImageBackendConfig {
            id: "agnes-test".into(),
            name: "Custom Fast Image".into(),
            kind: ImageBackendKind::Agnes,
            base_url,
            model: "agnes-image-2.1-flash".into(),
            default_size: "1K".into(),
            default_ratio: "16:9".into(),
            has_api_key: false,
            quantize: None,
            steps: None,
            local_status: None,
            local_path: None,
            local_progress: None,
            local_progress_fraction: None,
            local_error: None,
        };
        let out_path = generate_image_with_backend(
            &backend,
            Some("test-token"),
            &store.generated_dir(),
            "minimalist alpine cabin at sunrise",
            None,
            None,
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        assert!(out_path.exists());
        assert_eq!(out_path.extension().and_then(|s| s.to_str()), Some("png"));
        let raw_req = rx.await.unwrap();
        assert!(raw_req.contains("POST /v1/images/generations"));
        assert!(raw_req.contains("\"return_base64\":true"));
        assert!(
            !raw_req.contains("\"response_format\""),
            "agnes payload must omit top-level response_format: {raw_req}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn local_http_backend_works_with_empty_api_key_and_no_auth_header() {
        let fake_png = base64::engine::general_purpose::STANDARD.encode(b"\x89PNG\r\n\x1a\nlocal");
        let (base_url, rx) =
            spawn_mock_image_server(json!({ "data": [{ "b64_json": fake_png }] }).to_string())
                .await;
        let dir = std::env::temp_dir().join(format!("soteria-img-local-{}", Uuid::new_v4()));
        let store = ImageGenerationStore::open_in_dir(&dir);
        let backend = ImageBackendConfig {
            id: "local-test".into(),
            name: "Local Flux".into(),
            kind: ImageBackendKind::LocalHttp,
            base_url,
            model: "flux-schnell".into(),
            default_size: "1024x1024".into(),
            default_ratio: "1:1".into(),
            has_api_key: false,
            quantize: None,
            steps: None,
            local_status: None,
            local_path: None,
            local_progress: None,
            local_progress_fraction: None,
            local_error: None,
        };
        let out_path = generate_image_with_backend(
            &backend,
            None,
            &store.generated_dir(),
            "geometric icon",
            None,
            None,
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        assert!(out_path.exists());
        let raw_req = rx.await.unwrap();
        assert!(
            !raw_req.to_ascii_lowercase().contains("authorization:"),
            "local empty-key backend must omit Authorization header: {raw_req}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn openai_compatible_payload_sets_b64_json_response_format() {
        let backend = ImageBackendConfig {
            id: "oai".into(),
            name: "Cloud Images".into(),
            kind: ImageBackendKind::OpenaiCompatible,
            base_url: "https://example.invalid/v1".into(),
            model: "img-model".into(),
            default_size: "1024x1024".into(),
            default_ratio: "1:1".into(),
            has_api_key: false,
            quantize: None,
            steps: None,
            local_status: None,
            local_path: None,
            local_progress: None,
            local_progress_fraction: None,
            local_error: None,
        };
        let payload = build_image_generation_payload(&backend, "a sketch", None, None);
        assert_eq!(payload["response_format"], "b64_json");
        assert!(payload.get("return_base64").is_none());
    }

    #[test]
    fn local_mlx_generate_and_save_args_include_low_ram_and_quantize() {
        let out = PathBuf::from("/tmp/out.png");
        let args = build_local_mlx_generate_args(
            "/Users/test/.soteria/models/image/schnell-q4",
            "warm minimalist studio",
            &out,
            1024,
            576,
            4,
            4,
        );
        assert_eq!(
            args,
            vec![
                "--model",
                "/Users/test/.soteria/models/image/schnell-q4",
                "--prompt",
                "warm minimalist studio",
                "--output",
                "/tmp/out.png",
                "--width",
                "1024",
                "--height",
                "576",
                "--steps",
                "4",
                "--quantize",
                "4",
                "--low-ram",
            ]
        );
        let save_args =
            build_local_mlx_save_args("schnell", 8, Path::new("/tmp/models/schnell-q8"));
        assert_eq!(
            save_args,
            vec![
                "--model",
                "schnell",
                "--quantize",
                "8",
                "--path",
                "/tmp/models/schnell-q8",
            ]
        );
        assert_eq!(normalize_quantize(None), 4);
        assert_eq!(normalize_quantize(Some(99)), 4);
        assert_eq!(default_steps_for_model("schnell", None), 4);
        assert_eq!(default_steps_for_model("dev", None), 20);
    }

    #[test]
    fn local_mlx_ratio_and_size_convert_to_multiples_of_16() {
        assert_eq!(
            resolve_local_dimensions(Some("1K"), Some("1:1")),
            (1024, 1024)
        );
        assert_eq!(
            resolve_local_dimensions(Some("1024x1024"), Some("16:9")),
            (1024, 576)
        );
        assert_eq!(
            resolve_local_dimensions(Some("1K"), Some("9:16")),
            (576, 1024)
        );
        assert_eq!(
            resolve_local_dimensions(Some("1K"), Some("4:3")),
            (1024, 768)
        );
        assert_eq!(
            resolve_local_dimensions(Some("1280x720"), Some("1:1")),
            (1280, 720)
        );
        assert_eq!(
            resolve_local_dimensions(Some("512"), Some("1:1")),
            (512, 512)
        );
    }

    #[tokio::test]
    async fn local_mlx_errors_gracefully_with_install_hint_when_mflux_missing() {
        let dir = std::env::temp_dir().join(format!("soteria-img-nomflux-{}", Uuid::new_v4()));
        let store = ImageGenerationStore::open_in_dir(&dir);
        let backend = ImageBackendConfig {
            id: "mlx-local".into(),
            name: "Local Managed".into(),
            kind: ImageBackendKind::LocalMlx,
            base_url: String::new(),
            model: "schnell".into(),
            default_size: "1024x1024".into(),
            default_ratio: "1:1".into(),
            has_api_key: false,
            quantize: Some(4),
            steps: None,
            local_status: None,
            local_path: None,
            local_progress: None,
            local_progress_fraction: None,
            local_error: None,
        };
        let empty_dir = dir.join("empty-bin");
        let _ = std::fs::create_dir_all(&empty_dir);
        let status = check_local_runtime_in(std::slice::from_ref(&empty_dir));
        assert!(!status.mflux_available);
        assert_eq!(status.install_command, "uv tool install mflux");

        let err = generate_image_local_mlx_in(
            &backend,
            &store,
            "alpine lake",
            None,
            None,
            None,
            &[empty_dir],
            &CancellationToken::new(),
        )
        .await
        .unwrap_err();
        assert!(err.contains("uv tool install mflux"));
        assert!(err.contains("pip install mflux"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn local_mlx_upsert_requires_no_base_url_or_api_key() {
        let dir = std::env::temp_dir().join(format!("soteria-img-upsert-{}", Uuid::new_v4()));
        let store = ImageGenerationStore::open_in_dir(&dir);
        let snap = store
            .upsert_backend(
                ImageBackendConfig {
                    id: String::new(),
                    name: "Local Schnell".into(),
                    kind: ImageBackendKind::LocalMlx,
                    base_url: String::new(),
                    model: "schnell".into(),
                    default_size: "1024x1024".into(),
                    default_ratio: "1:1".into(),
                    has_api_key: false,
                    quantize: None,
                    steps: None,
                    local_status: None,
                    local_path: None,
                    local_progress: None,
                    local_progress_fraction: None,
                    local_error: None,
                },
                None,
                true,
            )
            .unwrap();
        assert_eq!(snap.backends.len(), 1);
        assert_eq!(snap.backends[0].kind, ImageBackendKind::LocalMlx);
        assert_eq!(snap.backends[0].quantize, Some(4));
        assert_eq!(snap.backends[0].steps, Some(4));
        assert_eq!(
            snap.backends[0].local_status.as_deref(),
            Some("not_downloaded")
        );
        assert!(!snap.backends[0].has_api_key);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn generate_image_tool_errors_cleanly_without_vendor_names_when_unconfigured() {
        let dir = std::env::temp_dir().join(format!("soteria-img-empty-{}", Uuid::new_v4()));
        let tool = GenerateImageTool::with_store(ImageGenerationStore::open_in_dir_with_hf_hub(
            &dir, None,
        ));
        let res = tool
            .execute(
                &dir,
                &json!({ "prompt": "a sunset" }),
                CancellationToken::new(),
            )
            .await;
        assert!(res.is_error);
        assert!(res.output.contains("Settings → Image Generation"));
        assert!(!res.output.to_ascii_lowercase().contains("agnes"));
        assert!(!res.output.to_ascii_lowercase().contains("openai"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_backend_matches_id_and_case_insensitive_display_name() {
        let dir = std::env::temp_dir().join(format!("soteria-img-resolve-{}", Uuid::new_v4()));
        let store = ImageGenerationStore::open_in_dir(&dir);
        store
            .upsert_backend(
                ImageBackendConfig {
                    id: "studio-fast".into(),
                    name: "Fast Cloud".into(),
                    kind: ImageBackendKind::OpenaiCompatible,
                    base_url: "https://example.invalid/v1".into(),
                    model: "fast-v1".into(),
                    default_size: "1024x1024".into(),
                    default_ratio: "1:1".into(),
                    has_api_key: false,
                    quantize: None,
                    steps: None,
                    local_status: None,
                    local_path: None,
                    local_progress: None,
                    local_progress_fraction: None,
                    local_error: None,
                },
                None,
                true,
            )
            .unwrap();
        store
            .upsert_backend(
                ImageBackendConfig {
                    id: "on-device".into(),
                    name: "Local Studio".into(),
                    kind: ImageBackendKind::LocalMlx,
                    base_url: String::new(),
                    model: "schnell".into(),
                    default_size: "1024x1024".into(),
                    default_ratio: "1:1".into(),
                    has_api_key: false,
                    quantize: Some(4),
                    steps: None,
                    local_status: None,
                    local_path: None,
                    local_progress: None,
                    local_progress_fraction: None,
                    local_error: None,
                },
                None,
                false,
            )
            .unwrap();

        assert_eq!(
            store.resolve_backend(Some("on-device")).unwrap().id,
            "on-device"
        );
        assert_eq!(
            store.resolve_backend(Some("local studio")).unwrap().id,
            "on-device"
        );
        assert_eq!(
            store.resolve_backend(Some("FAST CLOUD")).unwrap().id,
            "studio-fast"
        );
        assert_eq!(store.resolve_backend(None).unwrap().id, "studio-fast");
        let err = store.resolve_backend(Some("unknown")).unwrap_err();
        assert!(err.contains("Fast Cloud"));
        assert!(err.contains("Local Studio"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn prompt_hint_lists_display_names_only_and_omits_chooser_for_single_backend() {
        let rt = LocalMlxRuntimeStatus {
            mflux_available: true,
            mflux_generate_path: None,
            mflux_save_path: None,
            uv_available: true,
            uv_path: None,
            install_command: MFLUX_INSTALL_COMMAND.into(),
        };
        let one = ImageGenSnapshot {
            active_backend_id: Some("b1".into()),
            backends: vec![ImageBackendConfig {
                id: "b1".into(),
                name: "Primary Canvas".into(),
                kind: ImageBackendKind::OpenaiCompatible,
                base_url: "https://example.invalid/v1".into(),
                model: "m1".into(),
                default_size: "1024x1024".into(),
                default_ratio: "1:1".into(),
                has_api_key: false,
                quantize: None,
                steps: None,
                local_status: None,
                local_path: None,
                local_progress: None,
                local_progress_fraction: None,
                local_error: None,
            }],
            runtime: rt.clone(),
            local_models: vec![],
        };
        let single_hint = format_image_gen_prompt_hint_from_snapshot(&one);
        assert!(single_hint.contains("immediately without asking"));
        assert!(!single_hint.contains("Configured image backends:"));

        let two = ImageGenSnapshot {
            active_backend_id: Some("b1".into()),
            backends: vec![
                one.backends[0].clone(),
                ImageBackendConfig {
                    id: "b2".into(),
                    name: "Draft Sketcher".into(),
                    kind: ImageBackendKind::LocalMlx,
                    base_url: String::new(),
                    model: "schnell".into(),
                    default_size: "1024x1024".into(),
                    default_ratio: "1:1".into(),
                    has_api_key: false,
                    quantize: Some(4),
                    steps: Some(4),
                    local_status: Some("ready".into()),
                    local_path: None,
                    local_progress: None,
                    local_progress_fraction: None,
                    local_error: None,
                },
            ],
            runtime: rt,
            local_models: vec![],
        };
        let multi_hint = format_image_gen_prompt_hint_from_snapshot(&two);
        assert!(multi_hint.contains("Primary Canvas (b1) — cloud, default"));
        assert!(multi_hint.contains("Draft Sketcher (b2) — local/ready"));
        assert!(multi_hint.contains("ask briefly which configured backend"));
        let lower = multi_hint.to_ascii_lowercase();
        for forbidden in ["agnes", "openai", "dall-e", "midjourney", "imagen", "flux"] {
            assert!(!lower.contains(forbidden), "found forbidden {forbidden:?}");
        }
    }

    #[test]
    fn dynamic_steps_and_uncapped_dimensions_pass_through_without_overrides() {
        let backend = ImageBackendConfig {
            id: "local-1".into(),
            name: "Local Studio".into(),
            kind: ImageBackendKind::LocalMlx,
            base_url: String::new(),
            model: "schnell".into(),
            default_size: "1024x1024".into(),
            default_ratio: "1:1".into(),
            has_api_key: false,
            quantize: Some(4),
            steps: Some(4),
            local_status: Some("ready".into()),
            local_path: None,
            local_progress: None,
            local_progress_fraction: None,
            local_error: None,
        };
        // Explicit model-chosen steps win over Settings fallback
        assert_eq!(resolve_effective_steps(&backend, Some(12)), 12);
        assert_eq!(resolve_effective_steps(&backend, Some(28)), 28);
        // Omitted steps fall back cleanly to backend default
        assert_eq!(resolve_effective_steps(&backend, None), 4);
        assert_eq!(resolve_effective_steps(&backend, Some(0)), 4);

        // No artificial 2048px cap; rounded strictly to multiples of 16
        assert_eq!(
            resolve_local_dimensions(Some("2K"), Some("16:9")),
            (2048, 1152)
        );
        assert_eq!(
            resolve_local_dimensions(Some("3072x1728"), None),
            (3072, 1728)
        );
        assert_eq!(
            resolve_local_dimensions(Some("1536x1024"), Some("1:1")),
            (1536, 1024)
        );

        // Payload forwards steps for local_http only, keeping openai_compatible clean
        let local_http = ImageBackendConfig {
            kind: ImageBackendKind::LocalHttp,
            base_url: "http://127.0.0.1:8000/v1".into(),
            ..backend.clone()
        };
        let p_local = build_image_generation_payload_with_steps(
            &local_http,
            "banner",
            Some("1536x1024"),
            Some("3:2"),
            Some(16),
        );
        assert_eq!(p_local["steps"], 16);
        assert_eq!(p_local["size"], "1536x1024");

        let cloud = ImageBackendConfig {
            kind: ImageBackendKind::OpenaiCompatible,
            base_url: "https://example.invalid/v1".into(),
            ..backend
        };
        let p_cloud = build_image_generation_payload_with_steps(
            &cloud,
            "icon",
            Some("1024x1024"),
            Some("1:1"),
            Some(16),
        );
        assert!(p_cloud.get("steps").is_none());
    }

    #[test]
    fn prompt_hint_includes_device_summary_without_vendor_names() {
        let rt = LocalMlxRuntimeStatus {
            mflux_available: true,
            mflux_generate_path: None,
            mflux_save_path: None,
            uv_available: true,
            uv_path: None,
            install_command: MFLUX_INSTALL_COMMAND.into(),
        };
        let snap = ImageGenSnapshot {
            active_backend_id: None,
            backends: vec![],
            runtime: rt,
            local_models: vec![],
        };
        let hint = format_image_gen_prompt_hint_with_device(&snap, "Apple M4 / 16GB unified RAM");
        assert!(hint.contains("Host device: Apple M4 / 16GB unified RAM."));
        assert!(hint.contains("Choose `size`/`ratio`"));
        assert!(hint.contains("choose `steps` dynamically"));
        let lower = hint.to_ascii_lowercase();
        for forbidden in ["agnes", "openai", "dall-e", "midjourney", "imagen", "flux"] {
            assert!(!lower.contains(forbidden), "found forbidden {forbidden:?}");
        }
        assert!(!detect_device_capability_summary().is_empty());
    }

    #[test]
    fn validate_local_model_id_rejects_concatenated_and_malformed_ids() {
        assert_eq!(validate_local_model_id("  schnell  ").unwrap(), "schnell");
        assert_eq!(
            validate_local_model_id("mflux-community/z-image-turbo-mflux-q4").unwrap(),
            "mflux-community/z-image-turbo-mflux-q4"
        );
        let concat_err =
            validate_local_model_id("schnellmflux-community/z-image-turbo-mflux-q4").unwrap_err();
        assert!(concat_err.contains("concatenated"));
        assert!(validate_local_model_id("schnell dev").is_err());
        assert!(validate_local_model_id("org/repo/extra").is_err());
        assert!(validate_local_model_id("   ").is_err());
    }

    #[test]
    fn format_local_pull_error_condenses_hf_tracebacks() {
        let lines = vec![
            "Traceback (most recent call last):".into(),
            "  File \"/opt/hf/hub.py\", line 42, in hf_hub_download".into(),
            "huggingface_hub.errors.RepositoryNotFoundError: 401 Client Error. (Request ID: abc)".into(),
            "Repository Not Found for url: https://huggingface.co/api/models/schnellmflux-community/foo".into(),
        ];
        let friendly = format_local_pull_error(&lines);
        assert!(friendly.contains("Model repository not found on Hugging Face"));
        assert!(!friendly.contains("Traceback"));

        let gated = format_local_pull_error(&[
            "GatedRepoError: 403 Client Error: Cannot access gated repo".into(),
        ]);
        assert!(gated.contains("gated or requires authentication"));
    }

    #[test]
    fn pull_progress_filters_warnings_and_parses_cr_delimited_tqdm() {
        // WARNING / unauthenticated noise must be filtered out of live progress
        assert!(
            parse_pull_progress_segment(
                "WARNING: Warning: You are sending unauthenticated requests to the HF Hub."
            )
            .is_none()
        );
        assert!(
            parse_pull_progress_segment(
                "W1229 15:43:00.509 torch/distributed/elastic/multiprocessing/redirects.py:35] NOTE: Redirects are currently not supported"
            )
            .is_none()
        );
        assert!(parse_pull_progress_segment("   ").is_none());

        // Split CR-delimited tqdm updates and parse byte size + percentage
        let mut pending = String::new();
        let raw_bytes = b"WARNING: noise\rFetching 5 files:  42%|####      | 2.5G/5.9G [00:45<01:02, 55.2MB/s]\r";
        let segs = drain_delimited_segments(&mut pending, raw_bytes);
        assert_eq!(segs.len(), 2);
        assert!(pending.is_empty());
        assert!(parse_pull_progress_segment(&segs[0]).is_none());
        let (frac, label) = parse_pull_progress_segment(&segs[1]).unwrap();
        assert!((frac.unwrap() - 0.42).abs() < 0.001);
        assert_eq!(label, "Downloading weights… 42% (2.5G / 5.9G)");

        // File-count tqdm line
        let (f2, l2) =
            parse_pull_progress_segment("Fetching 5 files:  60%|██████    | 3/5 [00:12<00:08]")
                .unwrap();
        assert!((f2.unwrap() - 0.60).abs() < 0.001);
        assert_eq!(l2, "Downloading files… 60% (3 / 5)");

        // Saving / quantizing phase
        let (fs, ls) = parse_pull_progress_segment("Saving quantized model to disk...").unwrap();
        assert!(fs.is_none());
        assert_eq!(ls, "Saving quantized model…");
    }

    #[test]
    fn cancel_local_model_pull_removes_partial_dir_and_resets_status() {
        let dir = std::env::temp_dir().join(format!("soteria-img-cancel-{}", Uuid::new_v4()));
        let store = ImageGenerationStore::open_in_dir(&dir);
        let slug = local_model_slug("cancel-test-model", 4);
        let partial_dir = store.models_dir().join(&slug);
        std::fs::create_dir_all(&partial_dir).unwrap();
        std::fs::write(partial_dir.join("partial.bin"), b"incomplete").unwrap();

        if let Ok(mut map) = pull_tracker().lock() {
            map.insert(
                slug.clone(),
                LocalPullState {
                    status: "downloading".into(),
                    progress_text: "Downloading weights… 12%".into(),
                    progress_fraction: Some(0.12),
                    error: None,
                    started_at_ms: now_epoch_ms(),
                },
            );
        }

        let snap = cancel_local_model_pull(&store, "cancel-test-model", Some(4)).unwrap();
        assert!(!partial_dir.exists());
        assert!(snap.local_models.iter().all(|m| m.slug != slug));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scan_local_models_discovers_managed_and_hf_cache_with_sizes() {
        let dir = std::env::temp_dir().join(format!("soteria-img-scan-{}", Uuid::new_v4()));
        let managed = dir.join("managed");
        let managed_model = managed.join("schnell-q4");
        std::fs::create_dir_all(&managed_model).unwrap();
        std::fs::write(managed_model.join("weights.safetensors"), vec![0u8; 2048]).unwrap();

        let hf_hub = dir.join("hf_hub");
        let shared_blob = hf_hub.join("blobs").join("aa").join("blob1");
        std::fs::create_dir_all(shared_blob.parent().unwrap()).unwrap();
        std::fs::write(&shared_blob, vec![1u8; 4096]).unwrap();

        let hf_snap = hf_hub
            .join("models--mflux-community--z-image-turbo-mflux-q4")
            .join("snapshots")
            .join("rev1")
            .join("transformer");
        std::fs::create_dir_all(&hf_snap).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&shared_blob, hf_snap.join("0.safetensors")).unwrap();
        #[cfg(not(unix))]
        std::fs::write(hf_snap.join("0.safetensors"), vec![1u8; 4096]).unwrap();

        // Empty/incomplete HF repo (no weight files in snapshots/) must be skipped
        std::fs::create_dir_all(
            hf_hub
                .join("models--org--incomplete-empty")
                .join("snapshots"),
        )
        .unwrap();

        let discovered = scan_local_models(&managed, Some(&hf_hub));
        assert_eq!(discovered.len(), 2);

        let m_entry = discovered.iter().find(|e| e.source == "managed").unwrap();
        assert_eq!(m_entry.model_id.as_deref(), Some("schnell"));
        assert_eq!(m_entry.size_bytes, Some(2048));
        assert_eq!(m_entry.status, "ready");

        let hf_entry = discovered.iter().find(|e| e.source == "hf_cache").unwrap();
        assert_eq!(
            hf_entry.model_id.as_deref(),
            Some("mflux-community/z-image-turbo-mflux-q4")
        );
        assert_eq!(hf_entry.size_bytes, Some(4096));
        assert_eq!(hf_entry.status, "ready");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn prompt_hint_and_resolver_include_configured_and_ready_hf_cache_models() {
        let dir = std::env::temp_dir().join(format!("soteria-img-ctx-{}", Uuid::new_v4()));
        let hf_hub = dir.join("hf_hub");
        let z_snap = hf_hub
            .join("models--mflux-community--z-image-turbo-mflux-q4")
            .join("snapshots")
            .join("rev-abc")
            .join("transformer");
        std::fs::create_dir_all(&z_snap).unwrap();
        std::fs::write(z_snap.join("0.safetensors"), vec![7u8; 4096]).unwrap();

        let store = ImageGenerationStore::open_in_dir_with_hf_hub(&dir, Some(hf_hub));
        store
            .upsert_backend(
                ImageBackendConfig {
                    id: "cloud-main".into(),
                    name: "Cloud Studio".into(),
                    kind: ImageBackendKind::OpenaiCompatible,
                    base_url: "https://example.invalid/v1".into(),
                    model: "studio-v1".into(),
                    default_size: "1024x1024".into(),
                    default_ratio: "1:1".into(),
                    has_api_key: false,
                    quantize: None,
                    steps: None,
                    local_status: None,
                    local_path: None,
                    local_progress: None,
                    local_progress_fraction: None,
                    local_error: None,
                },
                None,
                true,
            )
            .unwrap();

        let snap = store.snapshot();
        let hint = format_image_gen_prompt_hint_with_device(&snap, "Apple M4 / 16GB unified RAM");
        assert!(hint.contains("Configured image backends: Cloud Studio (cloud-main) — cloud, default, model: studio-v1."));
        assert!(hint.contains(
            "Ready on-disk local models: mflux-community/z-image-turbo-mflux-q4 (hf_cache, 4 KB)."
        ));
        assert!(hint.contains("never ask the user to name generic external image models"));

        // Direct resolution by full HF repo ID via `model`
        let by_model = store
            .resolve_backend_or_local(None, Some("mflux-community/z-image-turbo-mflux-q4"))
            .unwrap();
        assert_eq!(by_model.kind, ImageBackendKind::LocalMlx);
        assert_eq!(by_model.model, "mflux-community/z-image-turbo-mflux-q4");
        assert_eq!(by_model.quantize, Some(4));
        assert_eq!(by_model.local_status.as_deref(), Some("ready"));
        assert!(
            by_model
                .local_path
                .as_deref()
                .unwrap()
                .contains("models--mflux-community--z-image-turbo-mflux-q4")
        );

        // Direct resolution by short repo name via `backend`
        let by_short = store
            .resolve_backend_or_local(Some("z-image-turbo-mflux-q4"), None)
            .unwrap();
        assert_eq!(by_short.kind, ImageBackendKind::LocalMlx);
        assert_eq!(by_short.model, "mflux-community/z-image-turbo-mflux-q4");

        // Configured backend still resolves by name
        let by_name = store
            .resolve_backend_or_local(Some("cloud studio"), None)
            .unwrap();
        assert_eq!(by_name.id, "cloud-main");

        // Already-configured LocalMlx model is not duplicated in Ready on-disk local models
        store
            .upsert_backend(
                ImageBackendConfig {
                    id: "local-z".into(),
                    name: "Local Z".into(),
                    kind: ImageBackendKind::LocalMlx,
                    base_url: String::new(),
                    model: "mflux-community/z-image-turbo-mflux-q4".into(),
                    default_size: "1024x1024".into(),
                    default_ratio: "1:1".into(),
                    has_api_key: false,
                    quantize: Some(4),
                    steps: Some(4),
                    local_status: None,
                    local_path: None,
                    local_progress: None,
                    local_progress_fraction: None,
                    local_error: None,
                },
                None,
                false,
            )
            .unwrap();
        let snap2 = store.snapshot();
        let hint2 = format_image_gen_prompt_hint_with_device(&snap2, "Apple M4 / 16GB unified RAM");
        assert!(hint2.contains(
            "Local Z (local-z) — local/ready, model: mflux-community/z-image-turbo-mflux-q4"
        ));
        assert!(!hint2.contains("Ready on-disk local models:"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mflux_routing_and_prequantized_flags_across_architectures() {
        // FLUX.1 built-in models route to mflux-generate with --quantize and no --base-model
        let schnell = resolve_mflux_route("schnell");
        assert_eq!(schnell.binary, "mflux-generate");
        assert_eq!(schnell.base_model, Some("schnell"));
        let schnell_args = build_local_mlx_generate_args_for_model(
            "schnell",
            "schnell",
            "mountain lake",
            Path::new("/tmp/s.png"),
            1024,
            1024,
            4,
            4,
        );
        assert!(!schnell_args.contains(&"--base-model".to_string()));
        assert!(schnell_args.contains(&"--quantize".to_string()));

        // Z-Image Turbo pre-quantized HF repo routes to mflux-generate-z-image-turbo,
        // adds --base-model z-image-turbo, and omits --quantize.
        let z_id = "mflux-community/z-image-turbo-mflux-q4";
        let z_route = resolve_mflux_route(z_id);
        assert_eq!(z_route.binary, "mflux-generate-z-image-turbo");
        assert_eq!(z_route.base_model, Some("z-image-turbo"));
        let z_args = build_local_mlx_generate_args_for_model(
            z_id,
            "/cache/models--mflux-community--z-image-turbo-mflux-q4/snapshots/abc",
            "ceramic cup",
            Path::new("/tmp/z.png"),
            1024,
            1024,
            4,
            4,
        );
        assert!(
            z_args
                .windows(2)
                .any(|w| w == ["--base-model", "z-image-turbo"])
        );
        assert!(!z_args.contains(&"--quantize".to_string()));

        // Slug and save args must not duplicate -q4-q4 or pass --quantize on pre-quantized repos
        assert_eq!(
            local_model_slug(z_id, 4),
            "mflux-community__z-image-turbo-mflux-q4"
        );
        assert_eq!(
            parse_model_id_from_managed_slug("mflux-community__z-image-turbo-mflux-q4"),
            z_id
        );
        let z_save = build_local_mlx_save_args_for_model(z_id, 4, Path::new("/tmp/out"));
        assert!(
            z_save
                .windows(2)
                .any(|w| w == ["--base-model", "z-image-turbo"])
        );
        assert!(!z_save.contains(&"--quantize".to_string()));

        // FLUX.2 klein 4B routes to mflux-generate-flux2
        let f2 = resolve_mflux_route("flux2-klein-4b");
        assert_eq!(f2.binary, "mflux-generate-flux2");
        assert_eq!(f2.base_model, Some("flux2-klein-4b"));
        let f2_q4 = resolve_mflux_route("mflux-community/flux2-klein-4b-mflux-q4");
        assert_eq!(f2_q4.binary, "mflux-generate-flux2");
        assert_eq!(f2_q4.base_model, Some("flux2-klein-4b"));
        assert_eq!(
            local_model_slug("mflux-community/flux2-klein-4b-mflux-q4", 4),
            "mflux-community__flux2-klein-4b-mflux-q4"
        );

        // Qwen Image and Qwen Image 2.1 route to their respective binaries
        let qwen = resolve_mflux_route("qwen-image");
        assert_eq!(qwen.binary, "mflux-generate-qwen");
        assert_eq!(qwen.base_model, Some("qwen-image"));
        let qwen21 = resolve_mflux_route("qwen-image-2.1-turbo");
        assert_eq!(qwen21.binary, "mflux-generate-qwen-2.1");
        assert_eq!(qwen21.base_model, Some("qwen-image-2.1-turbo"));

        // Local checkpoint metadata declaring quantization_level also suppresses --quantize
        let dir = std::env::temp_dir().join(format!("soteria-img-qmeta-{}", Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("transformer")).unwrap();
        std::fs::write(
            dir.join("transformer").join("model.safetensors.index.json"),
            r#"{"metadata":{"quantization_level":"4"}}"#,
        )
        .unwrap();
        assert!(is_model_prequantized(
            "custom-z-image-turbo",
            &dir.to_string_lossy()
        ));
        let meta_args = build_local_mlx_generate_args_for_model(
            "custom-z-image-turbo",
            &dir.to_string_lossy(),
            "test",
            Path::new("/tmp/m.png"),
            512,
            512,
            4,
            4,
        );
        assert!(!meta_args.contains(&"--quantize".to_string()));
        assert!(
            meta_args
                .windows(2)
                .any(|w| w == ["--base-model", "z-image-turbo"])
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn local_mlx_clamps_excessive_dimensions_for_16gb_without_touching_cloud() {
        // 1920x1080 on 16GB clamps to aspect-preserving multiple-of-16 <= ~1MP
        let (w16, h16, clamped16) = clamp_local_mlx_dimensions_for_ram(1920, 1080, Some(16));
        assert!(clamped16);
        assert_eq!(w16 % 16, 0);
        assert_eq!(h16 % 16, 0);
        assert!(u64::from(w16) * u64::from(h16) <= LOCAL_MLX_16GB_MAX_PIXELS);
        assert_eq!((w16, h16), (1360, 768));

        // 2K square and 4K widescreen clamp cleanly too
        assert_eq!(
            clamp_local_mlx_dimensions_for_ram(2048, 2048, Some(16)),
            (1024, 1024, true)
        );
        let (w4k, h4k, c4k) = clamp_local_mlx_dimensions_for_ram(3840, 2160, Some(16));
        assert!(c4k);
        assert_eq!((w4k, h4k), (1360, 768));

        // Portrait 1080x1920 preserves tall orientation
        assert_eq!(
            clamp_local_mlx_dimensions_for_ram(1080, 1920, Some(16)),
            (768, 1360, true)
        );

        // Already <= 1MP stays untouched
        assert_eq!(
            clamp_local_mlx_dimensions_for_ram(1024, 1024, Some(16)),
            (1024, 1024, false)
        );
        assert_eq!(
            clamp_local_mlx_dimensions_for_ram(1280, 720, Some(16)),
            (1280, 720, false)
        );

        // Higher-memory Macs (e.g. 32GB/64GB) and unknown RAM are unclamped
        assert_eq!(
            clamp_local_mlx_dimensions_for_ram(1920, 1080, Some(32)),
            (1920, 1080, false)
        );
        assert_eq!(
            clamp_local_mlx_dimensions_for_ram(1920, 1080, None),
            (1920, 1080, false)
        );

        // Cloud payloads remain completely unclamped
        let cloud = ImageBackendConfig {
            id: "cloud-1".into(),
            name: "Cloud".into(),
            kind: ImageBackendKind::OpenaiCompatible,
            base_url: "https://example.invalid/v1".into(),
            model: "cloud-img".into(),
            default_size: "1024x1024".into(),
            default_ratio: "1:1".into(),
            has_api_key: false,
            quantize: None,
            steps: None,
            local_status: None,
            local_path: None,
            local_progress: None,
            local_progress_fraction: None,
            local_error: None,
        };
        let payload = build_image_generation_payload(
            &cloud,
            "wide landscape",
            Some("1920x1080"),
            Some("16:9"),
        );
        assert_eq!(payload["size"], "1920x1080");
    }
}
