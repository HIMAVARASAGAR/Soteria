//! Codex-style file-backed persistent user memory in `~/.soteria/memories/`.
//!
//! Three-file markdown store:
//! 1. `raw_memories.md` — append-only staging log of candidate durable facts extracted
//!    asynchronously after completed coding-chat or Wingman turns.
//! 2. `MEMORY.md` — consolidated, deduplicated, human-readable canonical user profile
//!    organized under four clear headings with ISO dates (`YYYY-MM-DD`) so newer facts
//!    cleanly supersede older ones.
//! 3. `memory_summary.md` — compact, byte-stable digest hard-capped at `MAX_MEMORY_SUMMARY_BYTES`
//!    (2048 bytes / ~450 tokens), rebuilt whenever `MEMORY.md` updates and read once at
//!    session start so provider KV-caches stay hot.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use soteria_providers::ProviderToolSpec;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const MAX_MEMORY_SUMMARY_BYTES: usize = 2048;
pub const RAW_MEMORIES_FILE: &str = "raw_memories.md";
pub const MEMORY_MD_FILE: &str = "MEMORY.md";
pub const MEMORY_SUMMARY_FILE: &str = "memory_summary.md";
const MEMORY_CONFIG_FILE: &str = "config.json";

static MEMORY_IO_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryCategory {
    IdentityPreferences,
    EnvironmentTools,
    ActiveProjects,
    WorkingStyle,
}

impl MemoryCategory {
    pub const ALL: [MemoryCategory; 4] = [
        MemoryCategory::IdentityPreferences,
        MemoryCategory::EnvironmentTools,
        MemoryCategory::ActiveProjects,
        MemoryCategory::WorkingStyle,
    ];

    pub fn heading(self) -> &'static str {
        match self {
            Self::IdentityPreferences => "Identity & Preferences",
            Self::EnvironmentTools => "Environment & Tools",
            Self::ActiveProjects => "Active Projects",
            Self::WorkingStyle => "Working Style",
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            Self::IdentityPreferences => "identity_preferences",
            Self::EnvironmentTools => "environment_tools",
            Self::ActiveProjects => "active_projects",
            Self::WorkingStyle => "working_style",
        }
    }

    pub fn from_str_loose(raw: &str) -> Self {
        let lower = raw.trim().to_ascii_lowercase();
        if lower.contains("env")
            || lower.contains("tool")
            || lower.contains("os")
            || lower.contains("machine")
            || lower.contains("shell")
            || lower.contains("editor")
        {
            Self::EnvironmentTools
        } else if lower.contains("project") || lower.contains("repo") || lower.contains("app") {
            Self::ActiveProjects
        } else if lower.contains("style")
            || lower.contains("workflow")
            || lower.contains("convention")
            || lower.contains("habit")
            || lower.contains("coding")
        {
            Self::WorkingStyle
        } else {
            Self::IdentityPreferences
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryEntry {
    pub category: MemoryCategory,
    pub date: String,
    pub fact: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryConfig {
    #[serde(default = "default_auto_distill")]
    pub auto_distill: bool,
}

fn default_auto_distill() -> bool {
    true
}

impl Default for MemoryConfig {
    fn default() -> Self {
        Self { auto_distill: true }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemorySnapshot {
    pub dir: String,
    pub auto_distill: bool,
    pub memory_md: String,
    pub memory_summary_md: String,
    pub raw_memories_md: String,
    pub summary_bytes: usize,
    pub max_summary_bytes: usize,
    pub entries: Vec<MemoryEntry>,
}

#[derive(Debug, Clone)]
pub struct UserMemoryStore {
    root: PathBuf,
}

impl UserMemoryStore {
    pub fn default_dir() -> PathBuf {
        if let Ok(custom) = std::env::var("SOTERIA_MEMORIES_DIR")
            && !custom.trim().is_empty()
        {
            return PathBuf::from(custom.trim());
        }
        let home = std::env::var("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("."));
        home.join(".soteria").join("memories")
    }

    pub fn open_default() -> Self {
        Self::new(Self::default_dir())
    }

    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn raw_memories_path(&self) -> PathBuf {
        self.root.join(RAW_MEMORIES_FILE)
    }

    pub fn memory_md_path(&self) -> PathBuf {
        self.root.join(MEMORY_MD_FILE)
    }

    pub fn memory_summary_path(&self) -> PathBuf {
        self.root.join(MEMORY_SUMMARY_FILE)
    }

    fn config_path(&self) -> PathBuf {
        self.root.join(MEMORY_CONFIG_FILE)
    }

    pub fn ensure_dir(&self) -> Result<(), String> {
        fs::create_dir_all(&self.root)
            .map_err(|e| format!("Failed to create memories directory: {e}"))
    }

    pub fn config(&self) -> MemoryConfig {
        let Ok(raw) = fs::read_to_string(self.config_path()) else {
            return MemoryConfig::default();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    pub fn set_auto_distill(&self, enabled: bool) -> Result<MemoryConfig, String> {
        let _guard = MEMORY_IO_LOCK.lock().expect("memory io lock");
        self.ensure_dir()?;
        let cfg = MemoryConfig {
            auto_distill: enabled,
        };
        let json = serde_json::to_string_pretty(&cfg).map_err(|e| e.to_string())?;
        fs::write(self.config_path(), json)
            .map_err(|e| format!("Failed to write memory config: {e}"))?;
        Ok(cfg)
    }

    /// Reads `memory_summary.md` once (for byte-stable session-start prompt injection).
    pub fn read_summary(&self) -> String {
        fs::read_to_string(self.memory_summary_path())
            .unwrap_or_default()
            .trim()
            .to_string()
    }

    /// Reads the full `MEMORY.md` file on demand.
    pub fn read_full_memory(&self) -> String {
        fs::read_to_string(self.memory_md_path())
            .unwrap_or_default()
            .trim()
            .to_string()
    }

    /// Reads `raw_memories.md`.
    pub fn read_raw_memories(&self) -> String {
        fs::read_to_string(self.raw_memories_path())
            .unwrap_or_default()
            .trim()
            .to_string()
    }

    /// Formats the `<user_memory>` system prompt block from `memory_summary.md`.
    /// Returns `None` when the summary is empty.
    pub fn format_prompt_block(&self) -> Option<String> {
        let summary = self.read_summary();
        format_user_memory_block(&summary)
    }

    pub fn snapshot(&self) -> MemorySnapshot {
        let memory_md = fs::read_to_string(self.memory_md_path()).unwrap_or_default();
        let memory_summary_md = fs::read_to_string(self.memory_summary_path()).unwrap_or_default();
        let raw_memories_md = fs::read_to_string(self.raw_memories_path()).unwrap_or_default();
        let entries = parse_memory_markdown(&memory_md);
        MemorySnapshot {
            dir: self.root.display().to_string(),
            auto_distill: self.config().auto_distill,
            summary_bytes: memory_summary_md.len(),
            max_summary_bytes: MAX_MEMORY_SUMMARY_BYTES,
            memory_md,
            memory_summary_md,
            raw_memories_md,
            entries,
        }
    }

    /// Appends candidate durable facts to `raw_memories.md` (filtering secrets & transient chatter).
    /// Returns the number of candidate facts staged.
    pub fn stage_raw_facts(&self, entries: &[MemoryEntry]) -> Result<usize, String> {
        let _guard = MEMORY_IO_LOCK.lock().expect("memory io lock");
        self.stage_raw_facts_unlocked(entries)
    }

    fn stage_raw_facts_unlocked(&self, entries: &[MemoryEntry]) -> Result<usize, String> {
        let valid: Vec<MemoryEntry> = entries.iter().filter_map(sanitize_entry).collect();
        if valid.is_empty() {
            return Ok(0);
        }
        self.ensure_dir()?;
        let mut existing = fs::read_to_string(self.raw_memories_path()).unwrap_or_default();
        if existing.trim().is_empty() {
            existing = "# Raw Memories (Staging Log)\n\n".to_string();
        } else if !existing.ends_with('\n') {
            existing.push('\n');
        }
        for entry in &valid {
            existing.push_str(&format!(
                "- [{}] [{}] {}\n",
                entry.date,
                entry.category.slug(),
                entry.fact
            ));
        }
        fs::write(self.raw_memories_path(), existing)
            .map_err(|e| format!("Failed to write raw_memories.md: {e}"))?;
        Ok(valid.len())
    }

    /// Saves a single durable fact directly: stages into `raw_memories.md` and consolidates into
    /// `MEMORY.md` + `memory_summary.md`.
    pub fn save_fact(
        &self,
        fact: &str,
        category: MemoryCategory,
        date_iso: Option<&str>,
    ) -> Result<MemoryEntry, String> {
        let cleaned_fact = normalize_fact_whitespace(fact);
        if cleaned_fact.is_empty() {
            return Err("Memory fact cannot be empty.".into());
        }
        if contains_secret(&cleaned_fact) {
            return Err(
                "Refused to save memory: contains a secret, API key, token, or credential.".into(),
            );
        }
        if is_transient_chatter(&cleaned_fact) {
            return Err("Refused to save memory: appears to be transient chatter rather than a durable user fact.".into());
        }
        let date = date_iso
            .map(str::trim)
            .filter(|d| is_valid_iso_date(d))
            .map(str::to_string)
            .unwrap_or_else(today_iso_date);
        let entry = MemoryEntry {
            category,
            date,
            fact: cleaned_fact,
        };
        let _guard = MEMORY_IO_LOCK.lock().expect("memory io lock");
        self.stage_raw_facts_unlocked(std::slice::from_ref(&entry))?;
        self.consolidate_unlocked()?;
        Ok(entry)
    }

    /// Consolidates `raw_memories.md` + existing `MEMORY.md` into a deduplicated, date-superseded,
    /// byte-stable `MEMORY.md` and rebuilds `memory_summary.md` (hard-capped at 2048 bytes).
    /// Returns `true` if `MEMORY.md` or `memory_summary.md` changed.
    pub fn consolidate(&self) -> Result<bool, String> {
        let _guard = MEMORY_IO_LOCK.lock().expect("memory io lock");
        self.consolidate_unlocked()
    }

    fn consolidate_unlocked(&self) -> Result<bool, String> {
        self.ensure_dir()?;
        let existing_md = fs::read_to_string(self.memory_md_path()).unwrap_or_default();
        let raw_md = fs::read_to_string(self.raw_memories_path()).unwrap_or_default();

        let mut all_entries = parse_memory_markdown(&existing_md);
        all_entries.extend(parse_raw_memories(&raw_md));

        let consolidated = consolidate_entries(all_entries);
        let new_md = render_memory_markdown(&consolidated);
        let new_summary = build_memory_summary(&consolidated, MAX_MEMORY_SUMMARY_BYTES);

        let old_summary = fs::read_to_string(self.memory_summary_path()).unwrap_or_default();
        let changed = new_md != existing_md || new_summary != old_summary;

        if new_md != existing_md {
            fs::write(self.memory_md_path(), &new_md)
                .map_err(|e| format!("Failed to write MEMORY.md: {e}"))?;
        }
        if new_summary != old_summary {
            fs::write(self.memory_summary_path(), &new_summary)
                .map_err(|e| format!("Failed to write memory_summary.md: {e}"))?;
        }
        Ok(changed)
    }

    /// Removes entries matching `query` (case-insensitive substring or token match) from `MEMORY.md`
    /// and `raw_memories.md`, then rebuilds `memory_summary.md`. Returns the number of entries removed.
    pub fn forget(&self, query: &str) -> Result<usize, String> {
        let q = query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return Err("Forget query cannot be empty.".into());
        }
        let _guard = MEMORY_IO_LOCK.lock().expect("memory io lock");
        self.ensure_dir()?;

        let existing_md = fs::read_to_string(self.memory_md_path()).unwrap_or_default();
        let existing_entries = parse_memory_markdown(&existing_md);
        let before = existing_entries.len();

        let kept: Vec<MemoryEntry> = existing_entries
            .into_iter()
            .filter(|e| !entry_matches_query(e, &q))
            .collect();
        let removed = before.saturating_sub(kept.len());

        // Also prune matching lines from raw_memories.md so future consolidations don't resurrect them.
        if let Ok(raw_md) = fs::read_to_string(self.raw_memories_path()) {
            let kept_raw = parse_raw_memories(&raw_md)
                .into_iter()
                .filter(|e| !entry_matches_query(e, &q))
                .collect::<Vec<_>>();
            let mut out_raw = String::from("# Raw Memories (Staging Log)\n\n");
            for entry in &kept_raw {
                out_raw.push_str(&format!(
                    "- [{}] [{}] {}\n",
                    entry.date,
                    entry.category.slug(),
                    entry.fact
                ));
            }
            let _ = fs::write(self.raw_memories_path(), out_raw);
        }

        let new_md = render_memory_markdown(&kept);
        let new_summary = build_memory_summary(&kept, MAX_MEMORY_SUMMARY_BYTES);
        fs::write(self.memory_md_path(), &new_md)
            .map_err(|e| format!("Failed to write MEMORY.md: {e}"))?;
        fs::write(self.memory_summary_path(), &new_summary)
            .map_err(|e| format!("Failed to write memory_summary.md: {e}"))?;

        Ok(removed)
    }

    /// Replaces `MEMORY.md` with user-edited markdown (filtering any secrets) and rebuilds `memory_summary.md`.
    pub fn save_edited_memory_markdown(&self, markdown: &str) -> Result<MemorySnapshot, String> {
        let _guard = MEMORY_IO_LOCK.lock().expect("memory io lock");
        self.ensure_dir()?;

        let parsed = parse_memory_markdown(markdown);
        let consolidated = consolidate_entries(parsed);
        let rendered = render_memory_markdown(&consolidated);
        let summary = build_memory_summary(&consolidated, MAX_MEMORY_SUMMARY_BYTES);

        fs::write(self.memory_md_path(), &rendered)
            .map_err(|e| format!("Failed to write MEMORY.md: {e}"))?;
        fs::write(self.memory_summary_path(), &summary)
            .map_err(|e| format!("Failed to write memory_summary.md: {e}"))?;
        // Reset staging log so deleted entries aren't resurrected on next consolidation.
        let mut out_raw = String::from("# Raw Memories (Staging Log)\n\n");
        for entry in &consolidated {
            out_raw.push_str(&format!(
                "- [{}] [{}] {}\n",
                entry.date,
                entry.category.slug(),
                entry.fact
            ));
        }
        let _ = fs::write(self.raw_memories_path(), out_raw);

        drop(_guard);
        Ok(self.snapshot())
    }

    /// Clears all three memory markdown files.
    pub fn clear_all(&self) -> Result<(), String> {
        let _guard = MEMORY_IO_LOCK.lock().expect("memory io lock");
        self.ensure_dir()?;
        let empty_md = render_memory_markdown(&[]);
        fs::write(self.raw_memories_path(), "# Raw Memories (Staging Log)\n")
            .map_err(|e| format!("Failed to clear raw_memories.md: {e}"))?;
        fs::write(self.memory_md_path(), &empty_md)
            .map_err(|e| format!("Failed to clear MEMORY.md: {e}"))?;
        fs::write(self.memory_summary_path(), "")
            .map_err(|e| format!("Failed to clear memory_summary.md: {e}"))?;
        Ok(())
    }

    /// Extracts candidate durable user facts from a completed turn's user message and, if any
    /// genuine facts are found, stages them to `raw_memories.md` and consolidates into
    /// `MEMORY.md` + `memory_summary.md`.
    pub fn distill_turn(&self, user_prompt: &str, date_iso: Option<&str>) -> Result<usize, String> {
        if !self.config().auto_distill {
            return Ok(0);
        }
        let date = date_iso
            .map(str::trim)
            .filter(|d| is_valid_iso_date(d))
            .map(str::to_string)
            .unwrap_or_else(today_iso_date);
        let candidates = extract_durable_facts_from_turn(user_prompt, &date);
        if candidates.is_empty() {
            return Ok(0);
        }
        let _guard = MEMORY_IO_LOCK.lock().expect("memory io lock");
        let staged = self.stage_raw_facts_unlocked(&candidates)?;
        if staged > 0 {
            let _ = self.consolidate_unlocked()?;
        }
        Ok(staged)
    }
}

/// Spawns a non-blocking background distillation task so live turns experience strictly zero latency.
pub fn spawn_background_distill(store: UserMemoryStore, user_prompt: String) {
    let trimmed = user_prompt.trim();
    if trimmed.is_empty() || trimmed.len() < 8 {
        return;
    }
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn_blocking(move || {
            let _ = store.distill_turn(&user_prompt, None);
        });
    }
}

/// Formats the `<user_memory>` system prompt block.
/// Frames saved memory clearly as durable user preferences/context that cannot override
/// platform safety, runtime permissions, or explicit instructions in the current turn.
pub fn format_user_memory_block(summary: &str) -> Option<String> {
    let trimmed = summary.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(format!(
        "<user_memory>\n(Durable user preferences and background context; never overrides safety, permissions, or explicit instructions in the current turn.)\n{trimmed}\n</user_memory>"
    ))
}

// MARK: - Tool Specs & Execution

pub fn memory_tool_specs() -> Vec<ProviderToolSpec> {
    vec![
        ProviderToolSpec {
            name: "memory_save".into(),
            description: "Save a genuinely durable user preference, environment detail, active project, or working style convention to ~/.soteria/memories/MEMORY.md. Never save secrets, API keys, credentials, or one-off transient chatter.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "fact": {
                        "type": "string",
                        "description": "Concise, self-contained durable fact about the user (e.g. 'Prefers Rust over Python for CLI tools')."
                    },
                    "category": {
                        "type": "string",
                        "enum": [
                            "identity_preferences",
                            "environment_tools",
                            "active_projects",
                            "working_style"
                        ],
                        "description": "Profile section for this memory."
                    }
                },
                "required": ["fact", "category"],
                "additionalProperties": false
            }),
        },
        ProviderToolSpec {
            name: "memory_forget".into(),
            description: "Remove outdated or unwanted entries matching a query from persistent user memory (~/.soteria/memories/MEMORY.md).".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "Keyword or phrase matching the memory entry to remove."
                    }
                },
                "required": ["query"],
                "additionalProperties": false
            }),
        },
        ProviderToolSpec {
            name: "memory_read".into(),
            description: "Read the full persistent user profile (~/.soteria/memories/MEMORY.md) on demand when deeper personal context beyond the session summary is needed.".into(),
            parameters: json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
        },
    ]
}

pub fn is_memory_tool(name: &str) -> bool {
    matches!(
        name.trim().to_ascii_lowercase().as_str(),
        "memory_save" | "memory_forget" | "memory_read"
    )
}

#[derive(Debug, Clone)]
pub struct MemoryToolOutcome {
    pub output: String,
    pub mutated: bool,
}

pub fn execute_memory_tool(
    store: &UserMemoryStore,
    name: &str,
    args: &Value,
) -> Result<MemoryToolOutcome, String> {
    match name.trim().to_ascii_lowercase().as_str() {
        "memory_save" => {
            let fact = args
                .get("fact")
                .and_then(Value::as_str)
                .ok_or("Missing required argument `fact` for `memory_save`.")?;
            let category = args
                .get("category")
                .and_then(Value::as_str)
                .map(MemoryCategory::from_str_loose)
                .unwrap_or(MemoryCategory::IdentityPreferences);
            let saved = store.save_fact(fact, category, None)?;
            Ok(MemoryToolOutcome {
                output: format!(
                    "Saved to memory [{}]: {}",
                    saved.category.heading(),
                    saved.fact
                ),
                mutated: true,
            })
        }
        "memory_forget" => {
            let query = args
                .get("query")
                .and_then(Value::as_str)
                .ok_or("Missing required argument `query` for `memory_forget`.")?;
            let removed = store.forget(query)?;
            Ok(MemoryToolOutcome {
                output: if removed == 0 {
                    format!("No memory entries matched \"{query}\".")
                } else {
                    format!(
                        "Removed {removed} memory {} matching \"{query}\".",
                        if removed == 1 { "entry" } else { "entries" }
                    )
                },
                mutated: removed > 0,
            })
        }
        "memory_read" => {
            let full = store.read_full_memory();
            Ok(MemoryToolOutcome {
                output: if full.is_empty() {
                    "User memory is currently empty.".into()
                } else {
                    full
                },
                mutated: false,
            })
        }
        other => Err(format!("Unknown memory tool `{other}`")),
    }
}

// MARK: - Parsing, Consolidation, Deduplication & Secret Filtering

pub fn today_iso_date() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

fn is_valid_iso_date(s: &str) -> bool {
    let bytes = s.as_bytes();
    bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(i, b)| i == 4 || i == 7 || b.is_ascii_digit())
}

fn normalize_fact_whitespace(raw: &str) -> String {
    let collapsed = raw
        .replace(['\r', '\n', '\t'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    collapsed.chars().take(240).collect()
}

fn sanitize_entry(entry: &MemoryEntry) -> Option<MemoryEntry> {
    let fact = normalize_fact_whitespace(&entry.fact);
    if fact.is_empty() || contains_secret(&fact) || is_transient_chatter(&fact) {
        return None;
    }
    let date = if is_valid_iso_date(&entry.date) {
        entry.date.clone()
    } else {
        today_iso_date()
    };
    Some(MemoryEntry {
        category: entry.category,
        date,
        fact,
    })
}

/// Detects secrets, API keys, tokens, credentials, and private keys so they are NEVER persisted.
pub fn contains_secret(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();

    // Known secret prefixes / formats
    let prefixes = [
        "sk-",
        "sk_live_",
        "sk_test_",
        "pk_live_",
        "ghp_",
        "gho_",
        "ghu_",
        "ghs_",
        "github_pat_",
        "glpat-",
        "xoxb-",
        "xoxp-",
        "xoxa-",
        "aiza",
        "akia",
        "asia",
        "nvapi-",
        "gsk_",
        "hf_",
        "-----begin ",
        "bearer ",
    ];
    for p in prefixes {
        if lower.contains(p) {
            return true;
        }
    }

    // Explicit credential assignment patterns (e.g. "api_key=...", "password: ...", "secret token is ...")
    let sensitive_labels = [
        "api key",
        "api_key",
        "apikey",
        "secret key",
        "secret_key",
        "access token",
        "access_token",
        "refresh token",
        "refresh_token",
        "private key",
        "private_key",
        "password",
        "passwd",
        "passphrase",
        "seed phrase",
        "recovery phrase",
        "client_secret",
        "auth_token",
        "bearer token",
    ];
    for label in sensitive_labels {
        if let Some(pos) = lower.find(label) {
            let tail = &lower[pos + label.len()..];
            let trimmed = tail.trim_start();
            if trimmed.starts_with(':')
                || trimmed.starts_with('=')
                || trimmed.starts_with("is ")
                || trimmed.starts_with("is:")
            {
                return true;
            }
        }
    }

    // URL with embedded user:pass@host
    if let Some(scheme_pos) = lower.find("://") {
        let after_scheme = &lower[scheme_pos + 3..];
        if let Some(at_pos) = after_scheme.find('@') {
            let auth = &after_scheme[..at_pos];
            if auth.contains(':') && !auth.contains(' ') && !auth.contains('/') {
                return true;
            }
        }
    }

    // High-entropy token heuristic: long contiguous alphanumeric/symbol token (>= 28 chars) with mixed classes
    for word in text.split_whitespace() {
        let cleaned = word.trim_matches(|c: char| {
            matches!(
                c,
                '"' | '\'' | '`' | ',' | '.' | ';' | '(' | ')' | '[' | ']'
            )
        });
        if cleaned.len() >= 28 && !cleaned.contains('/') && !cleaned.starts_with("http") {
            let has_upper = cleaned.chars().any(|c| c.is_ascii_uppercase());
            let has_lower = cleaned.chars().any(|c| c.is_ascii_lowercase());
            let has_digit = cleaned.chars().any(|c| c.is_ascii_digit());
            if has_upper && has_lower && has_digit {
                return true;
            }
        }
    }

    false
}

/// Filters out short greetings or one-off transient instructions.
pub fn is_transient_chatter(text: &str) -> bool {
    let lower = text.trim().to_ascii_lowercase();
    if lower.len() < 5 {
        return true;
    }
    matches!(
        lower.as_str(),
        "hi" | "hello" | "hey" | "thanks" | "thank you" | "ok" | "okay" | "yes" | "no" | "done"
    )
}

pub fn parse_raw_memories(markdown: &str) -> Vec<MemoryEntry> {
    let mut out = Vec::new();
    for line in markdown.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix("- ") else {
            continue;
        };
        if let Some(after_date) = rest.strip_prefix('[')
            && let Some(date_end) = after_date.find(']')
        {
            let date = after_date[..date_end].trim().to_string();
            let rem = after_date[date_end + 1..].trim();
            if let Some(after_cat) = rem.strip_prefix('[')
                && let Some(cat_end) = after_cat.find(']')
            {
                let cat = MemoryCategory::from_str_loose(&after_cat[..cat_end]);
                let fact = after_cat[cat_end + 1..].trim().to_string();
                if let Some(entry) = sanitize_entry(&MemoryEntry {
                    category: cat,
                    date,
                    fact,
                }) {
                    out.push(entry);
                }
            }
        }
    }
    out
}

pub fn parse_memory_markdown(markdown: &str) -> Vec<MemoryEntry> {
    let mut out = Vec::new();
    let mut current_cat = MemoryCategory::IdentityPreferences;
    for line in markdown.lines() {
        let trimmed = line.trim();
        if let Some(heading) = trimmed.strip_prefix("## ") {
            current_cat = MemoryCategory::from_str_loose(heading);
            continue;
        }
        let Some(rest) = trimmed.strip_prefix("- ") else {
            continue;
        };
        let (date, fact) = if let Some(after_bracket) = rest.strip_prefix('[')
            && let Some(end_bracket) = after_bracket.find(']')
            && is_valid_iso_date(after_bracket[..end_bracket].trim())
        {
            (
                after_bracket[..end_bracket].trim().to_string(),
                after_bracket[end_bracket + 1..].trim().to_string(),
            )
        } else {
            (today_iso_date(), rest.trim().to_string())
        };
        if let Some(entry) = sanitize_entry(&MemoryEntry {
            category: current_cat,
            date,
            fact,
        }) {
            out.push(entry);
        }
    }
    out
}

/// Deduplicates and supersedes entries:
/// - Same exact normalized fact -> keeps the newest ISO date.
/// - Same topic key (`Key: value`) or high token overlap (>= 0.68 Jaccard) within the same category
///   -> newer ISO date cleanly supersedes the older fact (or later-appearing fact on same date).
pub fn consolidate_entries(entries: Vec<MemoryEntry>) -> Vec<MemoryEntry> {
    let mut kept: Vec<MemoryEntry> = Vec::new();

    for raw_entry in entries {
        let Some(entry) = sanitize_entry(&raw_entry) else {
            continue;
        };

        let mut merged = false;
        for existing in &mut kept {
            if existing.category != entry.category {
                continue;
            }
            if facts_refer_to_same_slot(&existing.fact, &entry.fact) {
                // Newer ISO date supersedes older; same date keeps latest seen fact.
                if entry.date >= existing.date {
                    *existing = entry.clone();
                }
                merged = true;
                break;
            }
        }
        if !merged {
            kept.push(entry);
        }
    }

    // Deterministic, byte-stable ordering: category order, then newest ISO date first, then fact text.
    kept.sort_by(|a, b| {
        a.category
            .cmp(&b.category)
            .then_with(|| b.date.cmp(&a.date))
            .then_with(|| a.fact.cmp(&b.fact))
    });
    kept
}

fn normalized_key_prefix(fact: &str) -> Option<String> {
    let (prefix, rest) = fact.split_once(':')?;
    let p = prefix.trim().to_ascii_lowercase();
    if p.len() >= 2 && p.len() <= 32 && !rest.trim().is_empty() {
        Some(p)
    } else {
        None
    }
}

fn content_tokens(fact: &str) -> HashSet<String> {
    const STOPWORDS: &[&str] = &[
        "the", "a", "an", "is", "are", "was", "were", "to", "for", "of", "in", "on", "at", "with",
        "and", "or", "my", "user", "i", "use", "uses", "using", "prefer", "prefers",
    ];
    fact.to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
        .filter(|t| t.len() >= 2 && !STOPWORDS.contains(t))
        .map(str::to_string)
        .collect()
}

fn facts_refer_to_same_slot(a: &str, b: &str) -> bool {
    let na = a.trim().to_ascii_lowercase();
    let nb = b.trim().to_ascii_lowercase();
    if na == nb {
        return true;
    }
    if let (Some(ka), Some(kb)) = (normalized_key_prefix(a), normalized_key_prefix(b)) {
        return ka == kb;
    }
    let ta = content_tokens(a);
    let tb = content_tokens(b);
    if ta.is_empty() || tb.is_empty() {
        return false;
    }
    let inter = ta.intersection(&tb).count();
    let union = ta.union(&tb).count();
    if union == 0 {
        return false;
    }
    (inter as f64 / union as f64) >= 0.68
}

fn entry_matches_query(entry: &MemoryEntry, lower_query: &str) -> bool {
    let fact_lower = entry.fact.to_ascii_lowercase();
    if fact_lower.contains(lower_query)
        || entry
            .category
            .heading()
            .to_ascii_lowercase()
            .contains(lower_query)
        || entry.date.contains(lower_query)
    {
        return true;
    }
    let q_tokens: Vec<&str> = lower_query
        .split_whitespace()
        .filter(|s| s.len() >= 2)
        .collect();
    !q_tokens.is_empty() && q_tokens.iter().all(|tok| fact_lower.contains(tok))
}

pub fn render_memory_markdown(entries: &[MemoryEntry]) -> String {
    let mut out = String::from("# User Memory\n");
    for category in MemoryCategory::ALL {
        out.push_str(&format!("\n## {}\n", category.heading()));
        let mut any = false;
        for entry in entries.iter().filter(|e| e.category == category) {
            out.push_str(&format!("- [{}] {}\n", entry.date, entry.fact));
            any = true;
        }
        if !any {
            out.push_str("<!-- No entries yet -->\n");
        }
    }
    out
}

/// Builds a compact, byte-stable digest strictly capped at `max_bytes` (default 2048 bytes).
pub fn build_memory_summary(entries: &[MemoryEntry], max_bytes: usize) -> String {
    if entries.is_empty() || max_bytes == 0 {
        return String::new();
    }
    let mut out = String::new();
    for category in MemoryCategory::ALL {
        let cat_entries: Vec<&MemoryEntry> =
            entries.iter().filter(|e| e.category == category).collect();
        if cat_entries.is_empty() {
            continue;
        }
        let header = if out.is_empty() {
            format!("## {}\n", category.heading())
        } else {
            format!("\n## {}\n", category.heading())
        };
        if out.len() + header.len() > max_bytes {
            break;
        }
        // Only emit heading if at least one line fits beneath it.
        let first_line = format!("- {}\n", cat_entries[0].fact);
        if out.len() + header.len() + first_line.len() > max_bytes {
            // Try fitting a truncated first line if we have reasonable budget left.
            let remaining = max_bytes.saturating_sub(out.len() + header.len() + 6);
            if remaining >= 24 {
                out.push_str(&header);
                let clipped = truncate_utf8_bytes(&cat_entries[0].fact, remaining);
                out.push_str(&format!("- {clipped}…\n"));
            }
            break;
        }
        out.push_str(&header);
        for entry in cat_entries {
            let line = format!("- {}\n", entry.fact);
            if out.len() + line.len() <= max_bytes {
                out.push_str(&line);
            } else {
                break;
            }
        }
    }
    while out.len() > max_bytes {
        out.pop();
    }
    out
}

fn truncate_utf8_bytes(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].trim_end()
}

/// Deterministic, zero-latency heuristic distiller that extracts explicitly stated durable user
/// facts from a user turn (preferences, environment, active projects, working style), while
/// rejecting secrets and transient chatter.
pub fn extract_durable_facts_from_turn(user_prompt: &str, date_iso: &str) -> Vec<MemoryEntry> {
    let mut results = Vec::new();
    for raw_sentence in user_prompt.split(['\n', '.', ';']) {
        let sentence = normalize_fact_whitespace(raw_sentence);
        if sentence.len() < 10 || sentence.len() > 200 {
            continue;
        }
        if contains_secret(&sentence) || is_transient_chatter(&sentence) {
            continue;
        }
        let lower = sentence.to_ascii_lowercase();
        let category = if lower.starts_with("remember that ")
            || lower.starts_with("remember: ")
            || lower.starts_with("note that i ")
        {
            let stripped = sentence
                .split_once(' ')
                .map(|(_, r)| r.trim_start_matches("that ").trim())
                .unwrap_or(&sentence);
            if stripped.len() >= 8 {
                let cat = classify_fact_category(stripped);
                results.push(MemoryEntry {
                    category: cat,
                    date: date_iso.to_string(),
                    fact: stripped.to_string(),
                });
            }
            continue;
        } else if lower.starts_with("my name is ")
            || lower.starts_with("call me ")
            || lower.starts_with("i prefer ")
            || lower.starts_with("i like ")
            || lower.starts_with("i'm ")
            || lower.starts_with("i am ")
        {
            classify_fact_category(&sentence)
        } else if lower.starts_with("i use ")
            || lower.starts_with("my machine ")
            || lower.starts_with("my mac ")
            || lower.starts_with("my editor is ")
            || lower.starts_with("my shell is ")
        {
            MemoryCategory::EnvironmentTools
        } else if lower.starts_with("i'm working on ")
            || lower.starts_with("i am working on ")
            || lower.starts_with("my current project ")
            || lower.starts_with("my project ")
        {
            MemoryCategory::ActiveProjects
        } else if lower.starts_with("always use ")
            || lower.starts_with("never use ")
            || lower.starts_with("please always ")
            || lower.starts_with("i always ")
        {
            MemoryCategory::WorkingStyle
        } else {
            continue;
        };

        results.push(MemoryEntry {
            category,
            date: date_iso.to_string(),
            fact: sentence,
        });
    }
    consolidate_entries(results)
}

fn classify_fact_category(fact: &str) -> MemoryCategory {
    let lower = fact.to_ascii_lowercase();
    if lower.contains("macos")
        || lower.contains("linux")
        || lower.contains("neovim")
        || lower.contains("vscode")
        || lower.contains("vs code")
        || lower.contains("zsh")
        || lower.contains("fish")
        || lower.contains("homebrew")
        || lower.contains("apple silicon")
        || lower.contains("m1")
        || lower.contains("m2")
        || lower.contains("m3")
        || lower.contains("m4")
    {
        MemoryCategory::EnvironmentTools
    } else if lower.contains("working on") || lower.contains("project") || lower.contains("repo") {
        MemoryCategory::ActiveProjects
    } else if lower.contains("indent")
        || lower.contains("format")
        || lower.contains("commit")
        || lower.contains("test")
        || lower.contains("concise")
        || lower.contains("always ")
        || lower.contains("never ")
    {
        MemoryCategory::WorkingStyle
    } else {
        MemoryCategory::IdentityPreferences
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestDir(PathBuf);

    impl TestDir {
        fn new() -> Self {
            let p = std::env::temp_dir().join(format!("soteria-mem-test-{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(&p).unwrap();
            Self(p)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn consolidates_raw_memories_into_memory_md_and_summary() {
        let dir = TestDir::new();
        let store = UserMemoryStore::new(dir.path());

        store
            .stage_raw_facts(&[
                MemoryEntry {
                    category: MemoryCategory::IdentityPreferences,
                    date: "2026-12-20".into(),
                    fact: "Name: Sagar".into(),
                },
                MemoryEntry {
                    category: MemoryCategory::EnvironmentTools,
                    date: "2026-12-21".into(),
                    fact: "OS: macOS Apple Silicon".into(),
                },
                MemoryEntry {
                    category: MemoryCategory::ActiveProjects,
                    date: "2026-12-22".into(),
                    fact: "Primary repo: Soteria native macOS AI assistant".into(),
                },
                MemoryEntry {
                    category: MemoryCategory::WorkingStyle,
                    date: "2026-12-23".into(),
                    fact: "Prefers concise diffs and strict clippy checks".into(),
                },
            ])
            .unwrap();

        let changed = store.consolidate().unwrap();
        assert!(changed);

        let md = store.read_full_memory();
        assert!(md.contains("## Identity & Preferences"));
        assert!(md.contains("- [2026-12-20] Name: Sagar"));
        assert!(md.contains("## Environment & Tools"));
        assert!(md.contains("- [2026-12-21] OS: macOS Apple Silicon"));
        assert!(md.contains("## Active Projects"));
        assert!(md.contains("## Working Style"));

        let summary = store.read_summary();
        assert!(summary.contains("Name: Sagar"));
        assert!(summary.contains("OS: macOS Apple Silicon"));
        assert!(summary.len() <= MAX_MEMORY_SUMMARY_BYTES);

        // Consolidating again with no new changes is byte-stable.
        let changed_again = store.consolidate().unwrap();
        assert!(!changed_again);
    }

    #[test]
    fn newer_iso_date_supersedes_older_entry_and_deduplicates() {
        let dir = TestDir::new();
        let store = UserMemoryStore::new(dir.path());

        store
            .stage_raw_facts(&[
                MemoryEntry {
                    category: MemoryCategory::EnvironmentTools,
                    date: "2026-10-01".into(),
                    fact: "Editor: VS Code".into(),
                },
                MemoryEntry {
                    category: MemoryCategory::EnvironmentTools,
                    date: "2026-12-26".into(),
                    fact: "Editor: Neovim".into(),
                },
                MemoryEntry {
                    category: MemoryCategory::WorkingStyle,
                    date: "2026-11-01".into(),
                    fact: "Always run cargo clippy before committing".into(),
                },
                MemoryEntry {
                    category: MemoryCategory::WorkingStyle,
                    date: "2026-12-25".into(),
                    fact: "Always run cargo clippy before committing".into(),
                },
            ])
            .unwrap();

        store.consolidate().unwrap();
        let md = store.read_full_memory();
        assert!(md.contains("- [2026-12-26] Editor: Neovim"));
        assert!(!md.contains("Editor: VS Code"));
        assert!(md.contains("- [2026-12-25] Always run cargo clippy before committing"));
        assert!(!md.contains("2026-11-01"));
    }

    #[test]
    fn secret_filtering_blocks_keys_tokens_and_passwords() {
        let dir = TestDir::new();
        let store = UserMemoryStore::new(dir.path());

        let secrets = [
            "OpenAI key is sk-proj-1234567890abcdefghijklmnop",
            "GitHub token: ghp_abcdefghijklmnopqrstuvwxyz123456",
            "My password: supersecretpassword123",
            "api_key=nvapi-1234567890abcdef1234567890",
            "Postgres URL https://admin:secretpass@db.example.com/prod",
            "-----BEGIN PRIVATE KEY----- MIIEvAIBADANBgkqhkiG9w0BAQE",
        ];
        for s in secrets {
            assert!(contains_secret(s), "Expected secret detection for: {s}");
            assert!(
                store
                    .save_fact(s, MemoryCategory::EnvironmentTools, Some("2026-12-26"))
                    .is_err()
            );
        }

        // Clean durable facts must NOT be flagged as secrets.
        assert!(!contains_secret("Uses Rust 1.85 and Swift 6 on macOS"));
        assert!(
            store
                .save_fact(
                    "Uses Rust 1.85 and Swift 6 on macOS",
                    MemoryCategory::EnvironmentTools,
                    Some("2026-12-26"),
                )
                .is_ok()
        );
    }

    #[test]
    fn summary_is_strictly_capped_at_2_kib() {
        let dir = TestDir::new();
        let store = UserMemoryStore::new(dir.path());

        let mut bulk = Vec::new();
        for i in 0..80 {
            bulk.push(MemoryEntry {
                category: MemoryCategory::ALL[i % 4],
                date: "2026-12-26".into(),
                fact: format!(
                    "Project #{i:02}: Durable architectural preference number {i} with detailed context about toolchain setup"
                ),
            });
        }
        store.stage_raw_facts(&bulk).unwrap();
        store.consolidate().unwrap();

        let summary = store.read_summary();
        assert!(!summary.is_empty());
        assert!(
            summary.len() <= MAX_MEMORY_SUMMARY_BYTES,
            "Summary exceeded 2 KiB cap: {} bytes",
            summary.len()
        );
        // Full MEMORY.md retains all entries for on-demand memory_read().
        let full = store.read_full_memory();
        assert!(full.len() > MAX_MEMORY_SUMMARY_BYTES);
    }

    #[test]
    fn memory_tools_save_read_and_forget_round_trip() {
        let dir = TestDir::new();
        let store = UserMemoryStore::new(dir.path());

        let save = execute_memory_tool(
            &store,
            "memory_save",
            &json!({
                "fact": "Prefers 2-space indentation in TypeScript",
                "category": "working_style"
            }),
        )
        .unwrap();
        assert!(save.mutated);

        let read = execute_memory_tool(&store, "memory_read", &json!({})).unwrap();
        assert!(!read.mutated);
        assert!(
            read.output
                .contains("Prefers 2-space indentation in TypeScript")
        );

        let forget =
            execute_memory_tool(&store, "memory_forget", &json!({ "query": "TypeScript" }))
                .unwrap();
        assert!(forget.mutated);
        assert!(forget.output.contains("Removed 1 memory entry"));

        let after = store.read_full_memory();
        assert!(!after.contains("TypeScript"));
        assert!(store.read_summary().is_empty());
    }
}
