//! Persistent SQLite store for sessions, messages, semantic events, FTS5 memory, and config/theme preferences.

pub mod memory;
mod profiles;
pub mod usage;
mod workspace_trust;
pub use profiles::ProviderProfile;
pub use usage::{
    DailyUsage, ModelUsageRow, ProjectUsageRow, ProviderUsageRow, TurnReliabilitySummary,
    UsageSummary,
};

pub use memory::{
    MemoryCategory, MemoryIngestItem, MemoryStats, RetrievedMemoryHit, VirtualConversationMemory,
};

/// Reserved non-chat session identifier for Wingman's standalone desktop coworker lane.
/// Never persisted as a user chat session or returned in `workspace.list`.
pub const WINGMAN_STANDALONE_SESSION_ID: &str = "__wingman_standalone__";
pub const WINGMAN_EPHEMERAL_TAG: &str = "wingman_ephemeral";

use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use soteria_core::events::{
    SEMANTIC_EVENT_SCHEMA_VERSION, SemanticEvent, SemanticEventEnvelope, replay_semantic_events,
};
use soteria_core::theme::{SoteriaPaletteId, SoteriaThemeDefinition};
use soteria_core::workbench::WorkbenchState;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Serialization error: {0}")]
    Serde(#[from] serde_json::Error),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SessionRecord {
    pub id: String,
    pub cwd: String,
    #[serde(default)]
    pub workspace_root: Option<String>,
    pub model: Option<String>,
    pub provider: Option<String>,
    pub trust_mode: String,
    pub status: String,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub tag: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectGroup {
    pub root: String,
    pub name: String,
    pub sessions: Vec<SessionRecord>,
}

/// Maximum file size tracked verbatim inside `thread_agent_changes` (256 KiB).
pub const MAX_AGENT_CHANGE_TEXT_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AgentDiffSummary {
    pub added: usize,
    pub removed: usize,
    pub changed_files: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ThreadAgentChangeRecord {
    pub thread_id: String,
    pub workspace_path: String,
    pub rel_path: String,
    pub baseline_exists: bool,
    pub baseline_content: String,
    pub latest_exists: bool,
    pub latest_content: String,
    pub added_lines: usize,
    pub removed_lines: usize,
    pub updated_at: String,
}

/// Exact net line diff counts (`added`, `removed`) between two UTF-8 snapshots.
pub fn compute_line_diff_counts(before: &str, after: &str) -> (usize, usize) {
    if before == after {
        return (0, 0);
    }
    let diff = similar::TextDiff::from_lines(before, after);
    let mut added = 0usize;
    let mut removed = 0usize;
    for change in diff.iter_all_changes() {
        match change.tag() {
            similar::ChangeTag::Insert => added += 1,
            similar::ChangeTag::Delete => removed += 1,
            similar::ChangeTag::Equal => {}
        }
    }
    (added, removed)
}

fn session_record(row: &rusqlite::Row<'_>) -> rusqlite::Result<SessionRecord> {
    Ok(SessionRecord {
        id: row.get(0)?,
        cwd: row.get(1)?,
        workspace_root: row.get(10).ok().flatten(),
        model: row.get(2)?,
        provider: row.get(3)?,
        trust_mode: row.get(4)?,
        status: row.get(5)?,
        created_at: row.get(6)?,
        updated_at: row.get(7)?,
        title: row.get(8).ok().flatten(),
        tag: row.get(9).ok().flatten(),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoordinateConvention {
    #[default]
    Auto,
    Normalized1000,
    ImagePixels,
    LogicalPixels,
    UnitFloat,
}

impl CoordinateConvention {
    pub const ALL: &'static [Self] = &[
        Self::Auto,
        Self::Normalized1000,
        Self::ImagePixels,
        Self::LogicalPixels,
        Self::UnitFloat,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Normalized1000 => "normalized-1000 (0..1000)",
            Self::ImagePixels => "image-pixels (captured PNG)",
            Self::LogicalPixels => "logical-pixels (screen)",
            Self::UnitFloat => "unit-float (0..1)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComputerUseQualificationStatus {
    #[default]
    Unconfigured,
    Configured,
    Compatible,
    Qualified,
    Operational,
}

impl ComputerUseQualificationStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Unconfigured => "unconfigured",
            Self::Configured => "configured",
            Self::Compatible => "compatible",
            Self::Qualified => "qualified",
            Self::Operational => "operational",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ComputerUseRoleConfig {
    pub profile_id: Option<String>,
    pub provider_kind: Option<String>,
    pub endpoint: Option<String>,
    pub model: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ComputerUseQualificationRecord {
    #[serde(default)]
    pub configuration_key: Option<String>,
    pub status: ComputerUseQualificationStatus,
    pub worker_latency_ms: Option<u64>,
    pub grounding_latency_ms: Option<u64>,
    pub grounding_accuracy_px: Option<f64>,
    #[serde(default)]
    pub detected_convention: CoordinateConvention,
    pub verified_at: Option<String>,
    #[serde(default)]
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComputerUseConfig {
    pub worker: Option<ComputerUseRoleConfig>,
    pub grounding: Option<ComputerUseRoleConfig>,
    pub reflection: Option<ComputerUseRoleConfig>,
    pub code_agent: Option<ComputerUseRoleConfig>,
    #[serde(default)]
    pub grounding_width: u32,
    #[serde(default)]
    pub grounding_height: u32,
    #[serde(default)]
    pub coordinate_convention: CoordinateConvention,
    #[serde(default = "default_cu_max_steps")]
    pub max_steps: usize,
    #[serde(default = "default_cu_traj")]
    pub max_trajectory_length: usize,
    #[serde(default = "default_true")]
    pub enable_reflection: bool,
    #[serde(default = "default_true")]
    pub enable_code_agent: bool,
    #[serde(default)]
    pub qualification: Option<ComputerUseQualificationRecord>,
}

fn default_cu_max_steps() -> usize {
    15
}
fn default_cu_traj() -> usize {
    2
}
fn default_true() -> bool {
    true
}

impl Default for ComputerUseConfig {
    fn default() -> Self {
        Self {
            worker: None,
            grounding: None,
            reflection: None,
            code_agent: None,
            grounding_width: 0,
            grounding_height: 0,
            coordinate_convention: CoordinateConvention::Auto,
            max_steps: 15,
            max_trajectory_length: 4,
            enable_reflection: true,
            enable_code_agent: true,
            qualification: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StoredMessage {
    pub id: String,
    pub session_id: String,
    pub seq: u64,
    pub role: String,
    pub content: String,
    pub token_usage_json: Option<String>,
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct GlobalPreferences {
    pub theme: Option<SoteriaPaletteId>,
    pub custom_theme: Option<SoteriaThemeDefinition>,
    pub onboarding_completed: bool,
    pub trusted_workspaces: BTreeMap<String, bool>,
    #[serde(default)]
    pub default_permission_mode: Option<String>,
}

/// Resolves config directory with strict override isolation (`SOTERIA_CONFIG_DIR` or `CLAUDE_CONFIG_DIR`).
pub fn resolve_config_dir() -> PathBuf {
    if let Ok(v) = std::env::var("SOTERIA_CONFIG_DIR")
        && !v.trim().is_empty()
    {
        return PathBuf::from(v);
    }
    if let Ok(v) = std::env::var("CLAUDE_CONFIG_DIR")
        && !v.trim().is_empty()
    {
        return PathBuf::from(v);
    }
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".soteria")
}

#[derive(Clone)]
pub struct StorageDb {
    conn: Arc<Mutex<Connection>>,
    config_dir: PathBuf,
}

impl StorageDb {
    pub fn open_in_dir(config_dir: impl AsRef<Path>) -> Result<Self, StorageError> {
        let dir = config_dir.as_ref().to_path_buf();
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(&dir)?;
        let db_path = dir.join("soteria.db");
        let conn = Connection::open(&db_path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.busy_timeout(std::time::Duration::from_millis(5000))?;
        Self::init_schema(&conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            config_dir: dir,
        })
    }

    pub fn open_in_memory() -> Result<Self, StorageError> {
        let conn = Connection::open_in_memory()?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        Self::init_schema(&conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            config_dir: std::env::temp_dir(),
        })
    }

    fn init_schema(conn: &Connection) -> Result<(), StorageError> {
        conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS provider_profiles (
                id TEXT PRIMARY KEY, name TEXT NOT NULL COLLATE NOCASE UNIQUE, provider TEXT NOT NULL,
                endpoint TEXT NOT NULL, model TEXT NOT NULL, credential TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS retired_credentials (
                id TEXT NOT NULL, name TEXT NOT NULL, provider TEXT NOT NULL,
                endpoint TEXT NOT NULL, model TEXT NOT NULL, credential TEXT PRIMARY KEY
            );
            CREATE TRIGGER IF NOT EXISTS retire_changed_key AFTER UPDATE ON provider_profiles
            WHEN OLD.credential NOT IN ('none','environment') AND OLD.credential != NEW.credential
            BEGIN
                INSERT OR IGNORE INTO retired_credentials VALUES
                    (OLD.id,OLD.name,OLD.provider,OLD.endpoint,OLD.model,OLD.credential);
            END;
            CREATE TRIGGER IF NOT EXISTS retire_deleted_key AFTER DELETE ON provider_profiles
            WHEN OLD.credential NOT IN ('none','environment')
            BEGIN
                INSERT OR IGNORE INTO retired_credentials VALUES
                    (OLD.id,OLD.name,OLD.provider,OLD.endpoint,OLD.model,OLD.credential);
            END;
            CREATE TABLE IF NOT EXISTS provider_assignments (
                scope TEXT PRIMARY KEY,
                profile TEXT REFERENCES provider_profiles(id) ON DELETE SET NULL
            );
            CREATE TABLE IF NOT EXISTS reasoning_preferences (
                route TEXT NOT NULL, model TEXT NOT NULL, session TEXT NOT NULL,
                value TEXT NOT NULL, PRIMARY KEY(route,model,session)
            );
            CREATE TABLE IF NOT EXISTS route_reasoning_overrides (
                route TEXT PRIMARY KEY,
                mode TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS model_preferences (
                route TEXT NOT NULL,
                session_id TEXT NOT NULL,
                model TEXT NOT NULL,
                PRIMARY KEY (route, session_id)
            );
            CREATE TABLE IF NOT EXISTS workspace_decisions (
                path BLOB PRIMARY KEY,
                identity TEXT NOT NULL,
                trusted INTEGER NOT NULL CHECK (trusted IN (0, 1))
            );

            CREATE TABLE IF NOT EXISTS sessions (
                id TEXT PRIMARY KEY,
                cwd TEXT NOT NULL,
                workspace_root TEXT,
                model TEXT,
                provider TEXT,
                trust_mode TEXT NOT NULL,
                status TEXT NOT NULL,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                title TEXT,
                tag TEXT
            );

            CREATE TABLE IF NOT EXISTS messages (
                id TEXT PRIMARY KEY,
                session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                seq INTEGER NOT NULL,
                role TEXT NOT NULL,
                content TEXT NOT NULL,
                token_usage_json TEXT,
                provider TEXT,
                model TEXT,
                created_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_messages_session_seq ON messages(session_id, seq);

            CREATE TABLE IF NOT EXISTS computer_use_config (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                config_json TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS semantic_events (
                session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                seq INTEGER NOT NULL,
                schema_version INTEGER NOT NULL,
                timestamp TEXT NOT NULL,
                event_type TEXT NOT NULL,
                payload_json TEXT NOT NULL,
                PRIMARY KEY (session_id, seq)
            );

            CREATE TABLE IF NOT EXISTS thread_agent_changes (
                thread_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                workspace_path TEXT NOT NULL,
                rel_path TEXT NOT NULL,
                baseline_exists INTEGER NOT NULL CHECK (baseline_exists IN (0, 1)),
                baseline_content TEXT NOT NULL,
                latest_exists INTEGER NOT NULL CHECK (latest_exists IN (0, 1)),
                latest_content TEXT NOT NULL,
                added_lines INTEGER NOT NULL,
                removed_lines INTEGER NOT NULL,
                updated_at TEXT NOT NULL,
                PRIMARY KEY (thread_id, rel_path)
            );
            CREATE INDEX IF NOT EXISTS idx_thread_agent_changes_thread
                ON thread_agent_changes(thread_id);
            ",
        )?;
        let _ = conn.execute("ALTER TABLE sessions ADD COLUMN title TEXT", []);
        let _ = conn.execute("ALTER TABLE sessions ADD COLUMN tag TEXT", []);
        if conn
            .execute("ALTER TABLE sessions ADD COLUMN workspace_root TEXT", [])
            .is_ok()
        {
            let _ = conn.execute(
                "UPDATE sessions SET workspace_root = cwd WHERE workspace_root IS NULL AND trim(cwd) <> ''",
                [],
            );
        }
        let _ = conn.execute("ALTER TABLE messages ADD COLUMN provider TEXT", []);
        let _ = conn.execute("ALTER TABLE messages ADD COLUMN model TEXT", []);
        Ok(())
    }

    pub fn config_dir(&self) -> &Path {
        &self.config_dir
    }

    pub fn load_preferences(&self) -> Result<GlobalPreferences, StorageError> {
        let path = self.config_dir.join("preferences.json");
        if !path.exists() {
            return Ok(GlobalPreferences::default());
        }
        let raw = std::fs::read_to_string(path)?;
        Ok(serde_json::from_str(&raw).unwrap_or_default())
    }

    pub fn save_preferences(&self, prefs: &GlobalPreferences) -> Result<(), StorageError> {
        std::fs::create_dir_all(&self.config_dir)?;
        let path = self.config_dir.join("preferences.json");
        let tmp = self.config_dir.join("preferences.json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(prefs)?)?;
        std::fs::rename(tmp, path)?;
        Ok(())
    }

    pub fn upsert_session(&self, rec: &SessionRecord) -> Result<(), StorageError> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.execute(
            "INSERT INTO sessions (id, cwd, workspace_root, model, provider, trust_mode, status, created_at, updated_at, title, tag)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT(id) DO UPDATE SET
               cwd = excluded.cwd,
               workspace_root = COALESCE(excluded.workspace_root, sessions.workspace_root),
               model = excluded.model,
               provider = excluded.provider,
               trust_mode = excluded.trust_mode,
               status = excluded.status,
               updated_at = excluded.updated_at,
               title = COALESCE(excluded.title, sessions.title),
               tag = COALESCE(excluded.tag, sessions.tag)",
            params![
                rec.id,
                rec.cwd,
                rec.workspace_root,
                rec.model,
                rec.provider,
                rec.trust_mode,
                rec.status,
                rec.created_at,
                rec.updated_at,
                rec.title,
                rec.tag
            ],
        )?;
        Ok(())
    }

    pub fn rename_session(&self, id: &str, title: &str) -> Result<(), StorageError> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.execute(
            "UPDATE sessions SET title = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, title, Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    pub fn tag_session(&self, id: &str, tag: Option<&str>) -> Result<(), StorageError> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.execute(
            "UPDATE sessions SET tag = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, tag, Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    pub fn fork_session_messages(
        &self,
        source_id: &str,
        target_id: &str,
    ) -> Result<usize, StorageError> {
        let mut conn = self.conn.lock().expect("db mutex poisoned");
        let tx = conn.transaction()?;
        let mut copied = 0usize;
        {
            type ForkMessageRow = (
                i64,
                String,
                String,
                Option<String>,
                Option<String>,
                Option<String>,
                String,
            );
            let mut stmt = tx.prepare(
                "SELECT seq, role, content, token_usage_json, provider, model, created_at FROM messages WHERE session_id = ?1 ORDER BY seq ASC",
            )?;
            let rows: Vec<ForkMessageRow> = stmt
                .query_map(params![source_id], |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                        row.get(6)?,
                    ))
                })?
                .collect::<Result<_, _>>()?;
            for (seq, role, content, usage, provider, model, created_at) in rows {
                let msg_id = uuid::Uuid::new_v4().to_string();
                tx.execute(
                    "INSERT INTO messages (id, session_id, seq, role, content, token_usage_json, provider, model, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    params![
                        msg_id, target_id, seq, role, content, usage, provider, model, created_at
                    ],
                )?;
                copied += 1;
            }
        }
        tx.commit()?;
        Ok(copied)
    }

    pub fn reasoning_preference(
        &self,
        route: &str,
        model: &str,
        session: &str,
    ) -> Result<Option<String>, StorageError> {
        Ok(self.conn.lock().expect("db mutex").query_row(
            "SELECT value FROM reasoning_preferences WHERE route=?1 AND model=?2 AND session IN ('',?3) ORDER BY (session=?3) DESC LIMIT 1",
            params![route, model, session], |row| row.get(0)
        ).optional()?)
    }

    pub fn save_reasoning(
        &self,
        route: &str,
        model: &str,
        session: &str,
        value: &str,
        persistent: bool,
    ) -> Result<(), StorageError> {
        let mut conn = self.conn.lock().expect("db mutex");
        let tx = conn.transaction()?;
        let sql = "INSERT INTO reasoning_preferences(route,model,session,value) VALUES(?1,?2,?3,?4)
                   ON CONFLICT(route,model,session) DO UPDATE SET value=excluded.value";
        if persistent {
            tx.execute(sql, params![route, model, "", value])?;
        }
        tx.execute(sql, params![route, model, session, value])?;
        tx.commit()?;
        Ok(())
    }

    pub fn route_reasoning_override(&self, route: &str) -> Result<Option<String>, StorageError> {
        Ok(self
            .conn
            .lock()
            .expect("db mutex")
            .query_row(
                "SELECT mode FROM route_reasoning_overrides WHERE route=?1",
                [route],
                |row| row.get(0),
            )
            .optional()?)
    }

    pub fn save_route_reasoning_override(
        &self,
        route: &str,
        mode: Option<&str>,
    ) -> Result<(), StorageError> {
        let conn = self.conn.lock().expect("db mutex");
        match mode {
            Some(m) => {
                conn.execute(
                    "INSERT INTO route_reasoning_overrides(route,mode) VALUES(?1,?2)
                     ON CONFLICT(route) DO UPDATE SET mode=excluded.mode",
                    params![route, m],
                )?;
            }
            None => {
                conn.execute(
                    "DELETE FROM route_reasoning_overrides WHERE route=?1",
                    [route],
                )?;
            }
        }
        Ok(())
    }

    pub fn preferred_model(
        &self,
        route: &str,
        session: &str,
    ) -> Result<Option<String>, StorageError> {
        Ok(self.conn.lock().expect("db mutex").query_row(
            "SELECT model FROM model_preferences WHERE route=?1 AND session_id IN (?2,'') ORDER BY (session_id=?2) DESC LIMIT 1",
            params![route,session], |row| row.get(0)).optional()?)
    }

    pub fn save_model_choice(
        &self,
        route: &str,
        session: &str,
        model: &str,
        persist_default: bool,
    ) -> Result<(), StorageError> {
        let mut conn = self.conn.lock().expect("db mutex");
        let tx = conn.transaction()?;
        let sql = "INSERT INTO model_preferences(route,session_id,model) VALUES (?1,?2,?3) ON CONFLICT(route,session_id) DO UPDATE SET model=excluded.model";
        if persist_default {
            tx.execute(sql, params![route, "", model])?;
        }
        tx.execute(sql, params![route, session, model])?;
        tx.execute(
            "UPDATE sessions SET model=?2 WHERE id=?1",
            params![session, model],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn attach_session_workspace(
        &self,
        id: &str,
        workspace_root: &Path,
    ) -> Result<(), StorageError> {
        let root_str = workspace_root.display().to_string();
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.execute(
            "UPDATE sessions SET workspace_root = ?2, cwd = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, root_str, Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    pub fn detach_session_workspace(&self, id: &str) -> Result<(), StorageError> {
        let fallback_cwd = resolve_config_dir().display().to_string();
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.execute(
            "UPDATE sessions SET workspace_root = NULL, cwd = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, fallback_cwd, Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    pub fn delete_session(&self, id: &str) -> Result<bool, StorageError> {
        let mut conn = self.conn.lock().expect("db mutex poisoned");
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM model_preferences WHERE session_id = ?1", [id])?;
        tx.execute("DELETE FROM reasoning_preferences WHERE session = ?1", [id])?;
        tx.execute("DELETE FROM provider_assignments WHERE scope = ?1", [id])?;
        let deleted = tx.execute("DELETE FROM sessions WHERE id = ?1", [id])?;
        tx.commit()?;
        Ok(deleted > 0)
    }

    pub fn session(&self, id: &str) -> Result<Option<SessionRecord>, StorageError> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        Ok(conn
            .query_row(
                "SELECT id, cwd, model, provider, trust_mode, status, created_at, updated_at, title, tag, workspace_root FROM sessions WHERE id = ?1",
                [id],
                session_record,
            )
            .optional()?)
    }

    pub fn workspace_sessions(
        &self,
        cwd: &Path,
        excluding: &str,
    ) -> Result<Vec<SessionRecord>, StorageError> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT id, cwd, model, provider, trust_mode, status, created_at, updated_at, title, tag, workspace_root
             FROM sessions WHERE workspace_root = ?1 AND id <> ?2 ORDER BY updated_at DESC, id",
        )?;
        Ok(stmt
            .query_map(params![cwd.to_string_lossy(), excluding], session_record)?
            .collect::<Result<_, _>>()?)
    }

    pub fn list_recent_sessions(&self, limit: usize) -> Result<Vec<SessionRecord>, StorageError> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT id, cwd, model, provider, trust_mode, status, created_at, updated_at, title, tag, workspace_root
             FROM sessions
             WHERE id <> '__wingman_standalone__' AND COALESCE(tag, '') <> 'wingman_ephemeral'
             ORDER BY updated_at DESC LIMIT ?1",
        )?;
        let rows = stmt
            .query_map(params![limit as i64], session_record)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn list_project_groups(&self, limit: usize) -> Result<Vec<ProjectGroup>, StorageError> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT s.id, s.cwd, s.model, s.provider, s.trust_mode, s.status, s.created_at, s.updated_at,
                    COALESCE(
                        NULLIF(trim(s.title), ''),
                        (SELECT trim(substr(replace(trim(m.content), char(10), ' '), 1, 56))
                         FROM messages m
                         WHERE m.session_id = s.id AND m.role = 'user' AND trim(m.content) <> ''
                         ORDER BY m.seq ASC LIMIT 1)
                    ) AS title,
                    s.tag, s.workspace_root
             FROM sessions s
             WHERE s.workspace_root IS NOT NULL AND trim(s.workspace_root) <> ''
               AND s.id <> '__wingman_standalone__'
               AND COALESCE(s.tag, '') <> 'wingman_ephemeral'
             ORDER BY s.updated_at DESC LIMIT ?1",
        )?;
        let rows = stmt
            .query_map(params![limit as i64], session_record)?
            .collect::<Result<Vec<_>, _>>()?;
        let mut groups: BTreeMap<String, Vec<SessionRecord>> = BTreeMap::new();
        for rec in rows {
            if let Some(root) = rec.workspace_root.clone() {
                groups.entry(root).or_default().push(rec);
            }
        }
        let mut out: Vec<ProjectGroup> = groups
            .into_iter()
            .map(|(root, sessions)| {
                let name = Path::new(&root)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&root)
                    .to_string();
                ProjectGroup {
                    root,
                    name,
                    sessions,
                }
            })
            .collect();
        out.sort_by(|a, b| {
            let a_ts = a
                .sessions
                .first()
                .map(|s| s.updated_at.as_str())
                .unwrap_or("");
            let b_ts = b
                .sessions
                .first()
                .map(|s| s.updated_at.as_str())
                .unwrap_or("");
            b_ts.cmp(a_ts).then_with(|| a.name.cmp(&b.name))
        });
        Ok(out)
    }

    /// Record an agent-authored mutation for `(thread_id, rel_path)`.
    ///
    /// Preserves the very first pre-edit baseline captured for that file within the thread so
    /// repeated edits compute exact net `+added / -removed` without double-counting. If the
    /// latest content reverts exactly to the baseline, the record is deleted.
    #[allow(clippy::too_many_arguments)]
    pub fn record_thread_agent_change(
        &self,
        thread_id: &str,
        workspace_path: &str,
        rel_path: &str,
        pre_exists: bool,
        pre_content: &str,
        post_exists: bool,
        post_content: &str,
    ) -> Result<(), StorageError> {
        let rel = rel_path.trim().replace('\\', "/");
        if thread_id.trim().is_empty() || rel.is_empty() {
            return Ok(());
        }
        if pre_content.len() > MAX_AGENT_CHANGE_TEXT_BYTES
            || post_content.len() > MAX_AGENT_CHANGE_TEXT_BYTES
        {
            return Ok(());
        }
        let conn = self.conn.lock().expect("db mutex poisoned");
        let session_exists: bool = conn
            .query_row(
                "SELECT 1 FROM sessions WHERE id = ?1 LIMIT 1",
                params![thread_id],
                |_| Ok(true),
            )
            .optional()?
            .unwrap_or(false);
        if !session_exists {
            return Ok(());
        }

        let existing: Option<(i64, String)> = conn
            .query_row(
                "SELECT baseline_exists, baseline_content
                 FROM thread_agent_changes
                 WHERE thread_id = ?1 AND rel_path = ?2",
                params![thread_id, &rel],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;

        let (base_exists, base_content) = match existing {
            Some((exists_int, content)) => (exists_int != 0, content),
            None => (pre_exists, pre_content.to_string()),
        };

        if base_exists == post_exists && base_content == post_content {
            conn.execute(
                "DELETE FROM thread_agent_changes WHERE thread_id = ?1 AND rel_path = ?2",
                params![thread_id, &rel],
            )?;
            return Ok(());
        }

        let old_text = if base_exists {
            base_content.as_str()
        } else {
            ""
        };
        let new_text = if post_exists { post_content } else { "" };
        let (added_lines, removed_lines) = compute_line_diff_counts(old_text, new_text);
        let now = Utc::now().to_rfc3339();

        conn.execute(
            "INSERT INTO thread_agent_changes (
                thread_id, workspace_path, rel_path,
                baseline_exists, baseline_content,
                latest_exists, latest_content,
                added_lines, removed_lines, updated_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
            ON CONFLICT(thread_id, rel_path) DO UPDATE SET
                workspace_path = excluded.workspace_path,
                latest_exists = excluded.latest_exists,
                latest_content = excluded.latest_content,
                added_lines = excluded.added_lines,
                removed_lines = excluded.removed_lines,
                updated_at = excluded.updated_at",
            params![
                thread_id,
                workspace_path,
                &rel,
                if base_exists { 1i64 } else { 0i64 },
                base_content,
                if post_exists { 1i64 } else { 0i64 },
                post_content,
                added_lines as i64,
                removed_lines as i64,
                now,
            ],
        )?;
        Ok(())
    }

    pub fn thread_agent_diff_summary(
        &self,
        thread_id: &str,
    ) -> Result<AgentDiffSummary, StorageError> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let (added, removed, changed_files): (i64, i64, i64) = conn.query_row(
            "SELECT COALESCE(SUM(added_lines), 0), COALESCE(SUM(removed_lines), 0), COUNT(*)
             FROM thread_agent_changes
             WHERE thread_id = ?1",
            params![thread_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        Ok(AgentDiffSummary {
            added: added.max(0) as usize,
            removed: removed.max(0) as usize,
            changed_files: changed_files.max(0) as usize,
        })
    }

    pub fn all_thread_agent_diff_summaries(
        &self,
    ) -> Result<BTreeMap<String, AgentDiffSummary>, StorageError> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT thread_id, COALESCE(SUM(added_lines), 0), COALESCE(SUM(removed_lines), 0), COUNT(*)
             FROM thread_agent_changes
             GROUP BY thread_id",
        )?;
        let rows = stmt.query_map([], |row| {
            let id: String = row.get(0)?;
            let added: i64 = row.get(1)?;
            let removed: i64 = row.get(2)?;
            let changed_files: i64 = row.get(3)?;
            Ok((
                id,
                AgentDiffSummary {
                    added: added.max(0) as usize,
                    removed: removed.max(0) as usize,
                    changed_files: changed_files.max(0) as usize,
                },
            ))
        })?;
        let mut map = BTreeMap::new();
        for item in rows {
            let (id, summary) = item?;
            map.insert(id, summary);
        }
        Ok(map)
    }

    pub fn list_thread_agent_changes(
        &self,
        thread_id: &str,
    ) -> Result<Vec<ThreadAgentChangeRecord>, StorageError> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT thread_id, workspace_path, rel_path,
                    baseline_exists, baseline_content,
                    latest_exists, latest_content,
                    added_lines, removed_lines, updated_at
             FROM thread_agent_changes
             WHERE thread_id = ?1
             ORDER BY rel_path ASC",
        )?;
        let rows = stmt
            .query_map(params![thread_id], |row| {
                Ok(ThreadAgentChangeRecord {
                    thread_id: row.get(0)?,
                    workspace_path: row.get(1)?,
                    rel_path: row.get(2)?,
                    baseline_exists: row.get::<_, i64>(3)? != 0,
                    baseline_content: row.get(4)?,
                    latest_exists: row.get::<_, i64>(5)? != 0,
                    latest_content: row.get(6)?,
                    added_lines: row.get::<_, i64>(7)?.max(0) as usize,
                    removed_lines: row.get::<_, i64>(8)?.max(0) as usize,
                    updated_at: row.get(9)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn list_standalone_sessions(
        &self,
        limit: usize,
    ) -> Result<Vec<SessionRecord>, StorageError> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT s.id, s.cwd, s.model, s.provider, s.trust_mode, s.status, s.created_at, s.updated_at,
                    COALESCE(
                        NULLIF(trim(s.title), ''),
                        (SELECT trim(substr(replace(trim(m.content), char(10), ' '), 1, 56))
                         FROM messages m
                         WHERE m.session_id = s.id AND m.role = 'user' AND trim(m.content) <> ''
                         ORDER BY m.seq ASC LIMIT 1)
                    ) AS title,
                    s.tag, s.workspace_root
             FROM sessions s
             WHERE (s.workspace_root IS NULL OR trim(s.workspace_root) = '')
               AND s.id <> '__wingman_standalone__'
               AND COALESCE(s.tag, '') <> 'wingman_ephemeral'
               AND (
                   EXISTS (
                       SELECT 1 FROM messages m
                       WHERE m.session_id = s.id AND m.role = 'user' AND trim(m.content) <> ''
                   )
                   OR (
                       NULLIF(trim(s.title), '') IS NOT NULL
                       AND lower(trim(s.title)) <> 'new chat'
                   )
               )
             ORDER BY s.updated_at DESC LIMIT ?1",
        )?;
        let rows = stmt
            .query_map(params![limit as i64], session_record)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Finds an existing unused standalone session (no user messages and untitled / "New chat")
    /// so repeated New chat or settings RPC calls reuse it instead of accumulating empty rows.
    pub fn find_empty_standalone_session(&self) -> Result<Option<SessionRecord>, StorageError> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        Ok(conn
            .query_row(
                "SELECT s.id, s.cwd, s.model, s.provider, s.trust_mode, s.status, s.created_at, s.updated_at, s.title, s.tag, s.workspace_root
                 FROM sessions s
                 WHERE (s.workspace_root IS NULL OR trim(s.workspace_root) = '')
                   AND s.id <> '__wingman_standalone__'
                   AND COALESCE(s.tag, '') <> 'wingman_ephemeral'
                   AND (s.title IS NULL OR trim(s.title) = '' OR lower(trim(s.title)) = 'new chat')
                   AND NOT EXISTS (
                       SELECT 1 FROM messages m
                       WHERE m.session_id = s.id AND m.role = 'user' AND trim(m.content) <> ''
                   )
                 ORDER BY s.updated_at DESC LIMIT 1",
                [],
                session_record,
            )
            .optional()?)
    }

    /// Ensures no ephemeral Wingman session rows or chat transcripts ever linger in SQLite.
    pub fn purge_wingman_ephemeral_session(&self) -> Result<(), StorageError> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        conn.execute(
            "DELETE FROM sessions WHERE id = ?1 OR COALESCE(tag, '') = ?2",
            params![WINGMAN_STANDALONE_SESSION_ID, WINGMAN_EPHEMERAL_TAG],
        )?;
        Ok(())
    }

    pub fn append_message(
        &self,
        session_id: &str,
        id: &str,
        role: &str,
        content: &str,
        token_usage_json: Option<&str>,
    ) -> Result<u64, StorageError> {
        self.append_message_with_meta(session_id, id, role, content, token_usage_json, None, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn append_message_with_meta(
        &self,
        session_id: &str,
        id: &str,
        role: &str,
        content: &str,
        token_usage_json: Option<&str>,
        provider: Option<&str>,
        model: Option<&str>,
    ) -> Result<u64, StorageError> {
        let mut conn = self.conn.lock().expect("db mutex poisoned");
        let tx = conn.transaction()?;
        let next_seq: i64 = tx.query_row(
            "SELECT COALESCE(MAX(seq), 0) + 1 FROM messages WHERE session_id = ?1",
            params![session_id],
            |r| r.get(0),
        )?;
        let now = Utc::now().to_rfc3339();
        tx.execute(
            "INSERT INTO messages (id, session_id, seq, role, content, token_usage_json, provider, model, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                id,
                session_id,
                next_seq,
                role,
                content,
                token_usage_json,
                provider,
                model,
                now
            ],
        )?;
        tx.execute(
            "UPDATE sessions SET updated_at = ?2 WHERE id = ?1",
            params![session_id, now],
        )?;
        tx.commit()?;
        Ok(next_seq as u64)
    }

    pub fn load_messages(&self, session_id: &str) -> Result<Vec<StoredMessage>, StorageError> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT id, session_id, seq, role, content, token_usage_json, provider, model, created_at
             FROM messages WHERE session_id = ?1 ORDER BY seq ASC",
        )?;
        let rows = stmt
            .query_map(params![session_id], |r| {
                let seq: i64 = r.get(2)?;
                Ok(StoredMessage {
                    id: r.get(0)?,
                    session_id: r.get(1)?,
                    seq: seq as u64,
                    role: r.get(3)?,
                    content: r.get(4)?,
                    token_usage_json: r.get(5)?,
                    provider: r.get(6)?,
                    model: r.get(7)?,
                    created_at: r.get(8)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn load_computer_use_config(&self) -> Result<ComputerUseConfig, StorageError> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let json_opt: Option<String> = conn
            .query_row(
                "SELECT config_json FROM computer_use_config WHERE id = 1",
                [],
                |r| r.get(0),
            )
            .optional()?;
        Ok(match json_opt {
            Some(raw) => serde_json::from_str(&raw).unwrap_or_default(),
            None => ComputerUseConfig::default(),
        })
    }

    pub fn save_computer_use_config(&self, cfg: &ComputerUseConfig) -> Result<(), StorageError> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let raw = serde_json::to_string(cfg)?;
        conn.execute(
            "INSERT INTO computer_use_config (id, config_json, updated_at)
             VALUES (1, ?1, ?2)
             ON CONFLICT(id) DO UPDATE SET
               config_json = excluded.config_json,
               updated_at = excluded.updated_at",
            params![raw, Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    pub fn append_semantic_event(
        &self,
        session_id: &str,
        event: &SemanticEvent,
    ) -> Result<SemanticEventEnvelope, StorageError> {
        let mut conn = self.conn.lock().expect("db mutex poisoned");
        let tx = conn.transaction()?;
        let max_seq: Option<i64> = tx
            .query_row(
                "SELECT MAX(seq) FROM semantic_events WHERE session_id = ?1",
                params![session_id],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        let next_seq = (max_seq.unwrap_or(0) + 1) as u64;
        let now = Utc::now().to_rfc3339();
        let envelope = SemanticEventEnvelope {
            seq: next_seq,
            schema_version: SEMANTIC_EVENT_SCHEMA_VERSION,
            timestamp: now.clone(),
            session_id: session_id.to_string(),
            event: event.clone(),
        };
        let payload_json = serde_json::to_string(&envelope)?;
        let val = serde_json::to_value(event)?;
        let event_type = val
            .get("type")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .to_string();

        tx.execute(
            "INSERT INTO semantic_events (session_id, seq, schema_version, timestamp, event_type, payload_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                session_id,
                next_seq as i64,
                i64::from(SEMANTIC_EVENT_SCHEMA_VERSION),
                now,
                event_type,
                payload_json
            ],
        )?;
        tx.commit()?;
        Ok(envelope)
    }

    pub fn load_semantic_events(
        &self,
        session_id: &str,
    ) -> Result<Vec<SemanticEventEnvelope>, StorageError> {
        let conn = self.conn.lock().expect("db mutex poisoned");
        let mut stmt = conn.prepare(
            "SELECT payload_json FROM semantic_events WHERE session_id = ?1 ORDER BY seq ASC",
        )?;
        let rows = stmt
            .query_map(params![session_id], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        let mut out = Vec::with_capacity(rows.len());
        for raw in rows {
            if let Ok(env) = serde_json::from_str::<SemanticEventEnvelope>(&raw) {
                out.push(env);
            }
        }
        Ok(out)
    }

    pub fn replay_session_workbench(
        &self,
        session_id: &str,
    ) -> Result<WorkbenchState, StorageError> {
        let events = self.load_semantic_events(session_id)?;
        Ok(replay_semantic_events(session_id, &events))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use soteria_core::workbench::{ExecutionTier, ToolCallState};

    #[test]
    fn persists_and_replays_sessions_messages_and_semantic_events() {
        let db = StorageDb::open_in_memory().expect("in-memory db");
        let now = Utc::now().to_rfc3339();
        db.upsert_session(&SessionRecord {
            id: "sess-1".into(),
            cwd: "/tmp/repo".into(),
            workspace_root: Some("/tmp/repo".into()),
            model: Some("gpt-4o".into()),
            provider: Some("openai".into()),
            trust_mode: "trusted".into(),
            status: "idle".into(),
            created_at: now.clone(),
            updated_at: now,
            title: None,
            tag: None,
        })
        .unwrap();

        db.append_message("sess-1", "m1", "user", "check src/app.ts", None)
            .unwrap();
        db.append_semantic_event(
            "sess-1",
            &SemanticEvent::SessionStarted {
                session_id: "sess-1".into(),
                cwd: "/tmp/repo".into(),
                resumed: false,
            },
        )
        .unwrap();
        db.append_semantic_event(
            "sess-1",
            &SemanticEvent::ToolStarted {
                tool_use_id: "tu-1".into(),
                tool_name: "Read".into(),
                execution_tier: ExecutionTier::Host,
                summary: Some("src/app.ts".into()),
            },
        )
        .unwrap();
        db.append_semantic_event(
            "sess-1",
            &SemanticEvent::ToolCompleted {
                tool_use_id: "tu-1".into(),
                tool_name: Some("Read".into()),
                summary: Some("Read 10 lines".into()),
            },
        )
        .unwrap();

        let msgs = db.load_messages("sess-1").unwrap();
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].content, "check src/app.ts");

        let replayed = db.replay_session_workbench("sess-1").unwrap();
        assert_eq!(replayed.cwd.as_deref(), Some("/tmp/repo"));
        let tc = replayed.tool_calls.get("tu-1").unwrap();
        assert_eq!(tc.state, ToolCallState::Succeeded);

        db.rename_session("sess-1", "Security review").unwrap();
        db.tag_session("sess-1", Some("audit")).unwrap();
        let rec = db.session("sess-1").unwrap().unwrap();
        assert_eq!(rec.title.as_deref(), Some("Security review"));
        assert_eq!(rec.tag.as_deref(), Some("audit"));

        db.upsert_session(&SessionRecord {
            id: "sess-2".into(),
            cwd: "/tmp/repo".into(),
            workspace_root: Some("/tmp/repo".into()),
            model: Some("gpt-4o".into()),
            provider: Some("openai".into()),
            trust_mode: "trusted".into(),
            status: "idle".into(),
            created_at: Utc::now().to_rfc3339(),
            updated_at: Utc::now().to_rfc3339(),
            title: Some("Branch".into()),
            tag: None,
        })
        .unwrap();
        let copied = db.fork_session_messages("sess-1", "sess-2").unwrap();
        assert_eq!(copied, 1);
        assert_eq!(
            db.load_messages("sess-2").unwrap()[0].content,
            "check src/app.ts"
        );

        db.upsert_session(&SessionRecord {
            id: "chat-solo".into(),
            cwd: "/tmp/scratch".into(),
            workspace_root: None,
            model: Some("gpt-4o".into()),
            provider: Some("openai".into()),
            trust_mode: "read_only".into(),
            status: "idle".into(),
            created_at: Utc::now().to_rfc3339(),
            updated_at: Utc::now().to_rfc3339(),
            title: Some("Quick question".into()),
            tag: None,
        })
        .unwrap();
        let groups = db.list_project_groups(20).unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].root, "/tmp/repo");
        assert_eq!(groups[0].sessions.len(), 2);
        let standalone = db.list_standalone_sessions(20).unwrap();
        assert_eq!(standalone.len(), 1);
        assert_eq!(standalone[0].id, "chat-solo");
        db.attach_session_workspace("chat-solo", Path::new("/tmp/repo"))
            .unwrap();
        assert!(db.list_standalone_sessions(20).unwrap().is_empty());
        assert_eq!(db.list_project_groups(20).unwrap()[0].sessions.len(), 3);
    }
}
