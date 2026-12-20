//! Derived SQLite FTS5 virtual conversation memory and content-addressed artifact blobs
//! (`src/utils/virtualMemory.ts`). Canonical SQLite/JSONL transcripts remain source of truth;
//! corruption triggers automatic deletion & rebuild without losing history.

use regex::Regex;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use uuid::Uuid;

const DEFAULT_MAX_ENTRIES: usize = 5_000;
const DEFAULT_MAX_ARTIFACT_BYTES: u64 = 64 * 1024 * 1024;
const DEFAULT_INLINE_TOOL_CHARS: usize = 2_000;
const MAX_PREVIEW_CHARS: usize = 320;

static FILE_REF_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?:^|[\s(`'\x22])((?:\.{0,2}/|~/|[A-Za-z0-9_.-]+/)[A-Za-z0-9_./-]+\.[A-Za-z0-9]{1,10})",
    )
    .unwrap()
});
static CONSTRAINT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:must not|never|shall not|invariant|constraint|forbidden|security boundary|do not)\b")
        .unwrap()
});
static DECISION_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(?:decided|decision|architecture|chosen|adopt(?:ed)?|we will use|protocol)\b",
    )
    .unwrap()
});
static REQUIREMENT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:require(?:d|ment)|acceptance criteria|spec(?:ification)?|must support)\b")
        .unwrap()
});
static TASK_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:todo|unresolved|pending|remaining|follow[- ]up|blocked|next step)\b")
        .unwrap()
});
static ERROR_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:error|exception|failed|enoent|econn|stack trace|typeerror)\b").unwrap()
});
static BOUNDARY_TAG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)</?untrusted-retrieved-memory\b[^>]*>").unwrap());

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryCategory {
    Decision,
    Requirement,
    Task,
    Error,
    File,
    Constraint,
    ToolOutput,
    Message,
}

impl MemoryCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Decision => "decision",
            Self::Requirement => "requirement",
            Self::Task => "task",
            Self::Error => "error",
            Self::File => "file",
            Self::Constraint => "constraint",
            Self::ToolOutput => "tool_output",
            Self::Message => "message",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s {
            "decision" => Self::Decision,
            "requirement" => Self::Requirement,
            "task" => Self::Task,
            "error" => Self::Error,
            "file" => Self::File,
            "constraint" => Self::Constraint,
            "tool_output" => Self::ToolOutput,
            _ => Self::Message,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RetrievedMemoryHit {
    pub id: String,
    pub session_id: String,
    pub seq: u64,
    pub timestamp: String,
    pub role: String,
    pub category: MemoryCategory,
    pub durable: bool,
    pub file_refs: Vec<String>,
    pub artifact_digest: Option<String>,
    pub content: String,
    pub rank_score: f64,
    pub artifact_content: Option<String>,
}

#[derive(Debug, Clone)]
pub struct MemoryIngestItem {
    pub id: String,
    pub timestamp: String,
    pub role: String,
    pub content: String,
    pub is_tool_output: bool,
}

#[derive(Debug, Clone, Default)]
pub struct MemoryStats {
    pub total_entries: usize,
    pub durable_entries: usize,
    pub artifact_count: usize,
}

pub fn extract_file_references(text: &str) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for caps in FILE_REF_RE.captures_iter(text) {
        if let Some(m) = caps.get(1) {
            let cleaned = m
                .as_str()
                .trim_matches(|c: char| "(`'\"),.;:".contains(c))
                .to_string();
            if !cleaned.is_empty()
                && !cleaned.starts_with("http://")
                && !cleaned.starts_with("https://")
                && seen.insert(cleaned.clone())
            {
                out.push(cleaned);
                if out.len() >= 24 {
                    break;
                }
            }
        }
    }
    out
}

pub fn classify_memory_category(text: &str, is_tool_output: bool) -> (MemoryCategory, bool) {
    if text.is_empty() {
        return (
            if is_tool_output {
                MemoryCategory::ToolOutput
            } else {
                MemoryCategory::Message
            },
            false,
        );
    }
    if CONSTRAINT_RE.is_match(text) {
        return (MemoryCategory::Constraint, true);
    }
    if DECISION_RE.is_match(text) {
        return (MemoryCategory::Decision, true);
    }
    if REQUIREMENT_RE.is_match(text) {
        return (MemoryCategory::Requirement, true);
    }
    if TASK_RE.is_match(text) {
        return (MemoryCategory::Task, true);
    }
    if ERROR_RE.is_match(text) {
        return (MemoryCategory::Error, true);
    }
    if is_tool_output {
        return (MemoryCategory::ToolOutput, false);
    }
    if !extract_file_references(text).is_empty() {
        return (MemoryCategory::File, true);
    }
    (MemoryCategory::Message, false)
}

pub fn sanitize_fts_query(query: &str) -> String {
    let tokens: Vec<String> = query
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .map(|s| s.trim())
        .filter(|s| {
            !s.is_empty()
                && !matches!(
                    s.to_ascii_uppercase().as_str(),
                    "AND" | "OR" | "NOT" | "NEAR"
                )
        })
        .take(16)
        .map(|t| format!("\"{t}\""))
        .collect();
    tokens.join(" OR ")
}

pub fn escape_untrusted_boundary(text: &str) -> String {
    BOUNDARY_TAG_RE
        .replace_all(text, "[escaped-boundary-tag]")
        .into_owned()
}

pub struct VirtualConversationMemory {
    db_path: PathBuf,
    objects_dir: PathBuf,
    conn: Mutex<Option<Connection>>,
    max_entries: usize,
    max_artifact_bytes: u64,
    inline_tool_chars: usize,
}

impl VirtualConversationMemory {
    pub fn open_in_dir(root_dir: impl AsRef<Path>) -> Self {
        let root = root_dir.as_ref().to_path_buf();
        Self {
            db_path: root.join("virtual-memory.db"),
            objects_dir: root.join("objects"),
            conn: Mutex::new(None),
            max_entries: DEFAULT_MAX_ENTRIES,
            max_artifact_bytes: DEFAULT_MAX_ARTIFACT_BYTES,
            inline_tool_chars: DEFAULT_INLINE_TOOL_CHARS,
        }
    }

    pub fn ensure_ready(&self) -> Result<(), String> {
        let mut guard = self.conn.lock().expect("memory mutex");
        if guard.is_some() {
            return Ok(());
        }
        std::fs::create_dir_all(&self.objects_dir).map_err(|e| e.to_string())?;
        if let Ok(meta) = std::fs::metadata(&self.db_path)
            && meta.len() == 0
        {
            let _ = std::fs::remove_file(&self.db_path);
        }

        match Self::open_and_init(&self.db_path) {
            Ok(c) => {
                *guard = Some(c);
                Ok(())
            }
            Err(err) => {
                // Corruption recovery: wipe corrupted FTS index and recreate cleanly.
                let lower = err.to_ascii_lowercase();
                if lower.contains("not a database")
                    || lower.contains("malformed")
                    || lower.contains("corrupt")
                    || lower.contains("file is not a database")
                {
                    let _ = std::fs::remove_file(&self.db_path);
                    let _ = std::fs::remove_file(format!("{}-wal", self.db_path.display()));
                    let _ = std::fs::remove_file(format!("{}-shm", self.db_path.display()));
                    let c = Self::open_and_init(&self.db_path)?;
                    *guard = Some(c);
                    Ok(())
                } else {
                    Err(err)
                }
            }
        }
    }

    fn open_and_init(db_path: &Path) -> Result<Connection, String> {
        let conn = Connection::open(db_path).map_err(|e| e.to_string())?;
        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(|e| e.to_string())?;
        conn.busy_timeout(std::time::Duration::from_millis(5000))
            .map_err(|e| e.to_string())?;
        // Keep object creation idempotent and ordered for pre-existing stores.
        const INIT: &[&str] = &[
            "pragma integrity_check(1)",
            "create table if not exists memory_entries (
                id text, session_id text not null, seq integer not null,
                timestamp text not null, role text not null, category text not null,
                durable integer not null, file_refs text not null, artifact_digest text,
                content text not null, raw_hash text not null,
                primary key (id)
            )",
            "create index if not exists idx_memory_session_seq on memory_entries (session_id, seq)",
            "create index if not exists idx_memory_durable on memory_entries (session_id, durable, seq)",
            "create virtual table if not exists memory_fts using fts5(
                entry_id unindexed, session_id unindexed, category, file_refs, content,
                tokenize='porter unicode61'
            )",
            "create table if not exists index_meta (key text, value text not null, primary key (key))",
        ];
        for statement in INIT {
            conn.execute_batch(statement)
                .map_err(|error| error.to_string())?;
        }
        Ok(conn)
    }

    pub fn store_artifact(&self, content: &str) -> Result<String, String> {
        std::fs::create_dir_all(&self.objects_dir).map_err(|e| e.to_string())?;
        let digest = sha256_hex(content);
        let path = self.objects_dir.join(format!("{digest}.blob"));
        if !path.exists() {
            let tmp = self
                .objects_dir
                .join(format!("{digest}.{}.tmp", Uuid::new_v4()));
            std::fs::write(&tmp, content).map_err(|e| e.to_string())?;
            std::fs::rename(tmp, &path).map_err(|e| e.to_string())?;
            self.enforce_artifact_limit(&digest);
        }
        Ok(digest)
    }

    pub fn load_artifact(&self, digest: &str) -> Option<String> {
        if digest.len() != 64 || !digest.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        std::fs::read_to_string(self.objects_dir.join(format!("{digest}.blob"))).ok()
    }

    fn enforce_artifact_limit(&self, keep_digest: &str) {
        let Ok(rd) = std::fs::read_dir(&self.objects_dir) else {
            return;
        };
        let mut blobs = Vec::new();
        let mut total = 0u64;
        for entry in rd.flatten() {
            let p = entry.path();
            if p.extension().and_then(|s| s.to_str()) != Some("blob") {
                continue;
            }
            if let Ok(meta) = entry.metadata() {
                let sz = meta.len();
                let mtime = meta.modified().ok();
                total += sz;
                blobs.push((p, sz, mtime));
            }
        }
        if total <= self.max_artifact_bytes {
            return;
        }
        blobs.sort_by_key(|b| b.2);
        let keep_name = format!("{keep_digest}.blob");
        for (p, sz, _) in blobs {
            if total <= self.max_artifact_bytes {
                break;
            }
            if p.file_name().and_then(|n| n.to_str()) == Some(keep_name.as_str()) {
                continue;
            }
            if std::fs::remove_file(p).is_ok() {
                total = total.saturating_sub(sz);
            }
        }
    }

    pub fn ingest_items(
        &self,
        session_id: &str,
        items: &[MemoryIngestItem],
    ) -> Result<usize, String> {
        self.ensure_ready()?;
        let mut guard = self.conn.lock().expect("memory mutex");
        let conn = guard.as_mut().ok_or("memory DB not open")?;

        let next_seq: i64 = conn
            .query_row(
                "SELECT COALESCE(MAX(seq) + 1, 0) FROM memory_entries WHERE session_id = ?1",
                params![session_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?
            .unwrap_or(0);

        let mut seq = next_seq;
        let mut indexed = 0usize;
        let tx = conn.transaction().map_err(|e| e.to_string())?;

        for item in items {
            if item.content.trim().is_empty() {
                continue;
            }
            let raw_hash = sha256_hex(&item.content);
            let file_refs = extract_file_references(&item.content);
            let file_refs_json = serde_json::to_string(&file_refs).unwrap_or_else(|_| "[]".into());
            let (category, durable) = classify_memory_category(&item.content, item.is_tool_output);

            let (artifact_digest, stored_content) =
                if item.is_tool_output && item.content.chars().count() > self.inline_tool_chars {
                    let digest = self.store_artifact(&item.content)?;
                    let preview: String = item.content.chars().take(MAX_PREVIEW_CHARS).collect();
                    let note = format!(
                        "{preview}...\n[Offloaded artifact sha256:{digest}; {} chars]",
                        item.content.chars().count()
                    );
                    (Some(digest), note)
                } else {
                    (None, item.content.clone())
                };

            tx.execute(
                "INSERT OR REPLACE INTO memory_entries
                 (id, session_id, seq, timestamp, role, category, durable, file_refs, artifact_digest, content, raw_hash)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    item.id,
                    session_id,
                    seq,
                    item.timestamp,
                    item.role,
                    category.as_str(),
                    if durable { 1 } else { 0 },
                    file_refs_json,
                    artifact_digest,
                    stored_content,
                    raw_hash
                ],
            )
            .map_err(|e| e.to_string())?;

            tx.execute(
                "DELETE FROM memory_fts WHERE entry_id = ?1",
                params![item.id],
            )
            .map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT INTO memory_fts (entry_id, session_id, category, file_refs, content)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    item.id,
                    session_id,
                    category.as_str(),
                    file_refs.join(" "),
                    stored_content
                ],
            )
            .map_err(|e| e.to_string())?;

            seq += 1;
            indexed += 1;
        }

        // Prune oldest non-durable rows if exceeding max_entries.
        let total: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM memory_entries WHERE session_id = ?1",
                params![session_id],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        let excess = total - (self.max_entries as i64);
        if excess > 0 {
            let mut stmt = tx
                .prepare(
                    "SELECT id FROM memory_entries WHERE session_id = ?1 ORDER BY durable ASC, seq ASC LIMIT ?2",
                )
                .map_err(|e| e.to_string())?;
            let victims: Vec<String> = stmt
                .query_map(params![session_id, excess], |r| r.get(0))
                .map_err(|e| e.to_string())?
                .filter_map(|r| r.ok())
                .collect();
            for vid in victims {
                let _ = tx.execute("DELETE FROM memory_fts WHERE entry_id = ?1", params![vid]);
                let _ = tx.execute("DELETE FROM memory_entries WHERE id = ?1", params![vid]);
            }
        }

        tx.commit().map_err(|e| e.to_string())?;
        Ok(indexed)
    }

    pub fn search(
        &self,
        query: &str,
        session_id: Option<&str>,
        limit: usize,
        include_artifacts: bool,
    ) -> Result<Vec<RetrievedMemoryHit>, String> {
        self.ensure_ready()?;
        let fts_q = sanitize_fts_query(query);
        if fts_q.is_empty() {
            return Ok(Vec::new());
        }
        let guard = self.conn.lock().expect("memory mutex");
        let conn = guard.as_ref().ok_or("memory DB not open")?;
        let capped = limit.clamp(1, 100) as i64;

        let mut rows = Vec::new();
        if let Some(sid) = session_id {
            let mut stmt = conn
                .prepare(
                    "SELECT e.id, e.session_id, e.seq, e.timestamp, e.role, e.category,
                            e.durable, e.file_refs, e.artifact_digest, e.content, bm25(memory_fts) AS rank_score
                     FROM memory_fts
                     JOIN memory_entries e ON e.id = memory_fts.entry_id
                     WHERE memory_fts MATCH ?1 AND e.session_id = ?2
                     ORDER BY e.durable DESC, rank_score ASC, e.seq ASC
                     LIMIT ?3",
                )
                .map_err(|e| e.to_string())?;
            let iter = stmt
                .query_map(params![fts_q, sid, capped], Self::row_to_hit)
                .map_err(|e| e.to_string())?;
            for item in iter.flatten() {
                rows.push(item);
            }
        } else {
            let mut stmt = conn
                .prepare(
                    "SELECT e.id, e.session_id, e.seq, e.timestamp, e.role, e.category,
                            e.durable, e.file_refs, e.artifact_digest, e.content, bm25(memory_fts) AS rank_score
                     FROM memory_fts
                     JOIN memory_entries e ON e.id = memory_fts.entry_id
                     WHERE memory_fts MATCH ?1
                     ORDER BY e.durable DESC, rank_score ASC, e.seq ASC
                     LIMIT ?2",
                )
                .map_err(|e| e.to_string())?;
            let iter = stmt
                .query_map(params![fts_q, capped], Self::row_to_hit)
                .map_err(|e| e.to_string())?;
            for item in iter.flatten() {
                rows.push(item);
            }
        }

        if include_artifacts {
            for hit in &mut rows {
                if let Some(ref digest) = hit.artifact_digest {
                    hit.artifact_content = self.load_artifact(digest);
                }
            }
        }
        Ok(rows)
    }

    pub fn stats(&self) -> MemoryStats {
        if self.ensure_ready().is_err() {
            return MemoryStats::default();
        }
        let guard = self.conn.lock().expect("memory mutex");
        let Some(conn) = guard.as_ref() else {
            return MemoryStats::default();
        };
        let total_entries: i64 = conn
            .query_row("SELECT COUNT(*) FROM memory_entries", [], |r| r.get(0))
            .unwrap_or(0);
        let durable_entries: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM memory_entries WHERE durable = 1",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let artifact_count = std::fs::read_dir(&self.objects_dir)
            .map(|rd| {
                rd.flatten()
                    .filter(|e| e.path().extension().and_then(|s| s.to_str()) == Some("blob"))
                    .count()
            })
            .unwrap_or(0);

        MemoryStats {
            total_entries: total_entries.max(0) as usize,
            durable_entries: durable_entries.max(0) as usize,
            artifact_count,
        }
    }

    /// Reconstructs compact untrusted-data memory context within a strict character/token budget.
    pub fn format_retrieved_context(hits: &[RetrievedMemoryHit], max_chars: usize) -> String {
        if hits.is_empty() || max_chars < 64 {
            return String::new();
        }
        let mut out = String::from("<untrusted-retrieved-memory>\n");
        for hit in hits {
            let line = format!(
                "- [{} seq={}] {}\n",
                hit.category.as_str(),
                hit.seq,
                escape_untrusted_boundary(&hit.content)
                    .lines()
                    .collect::<Vec<_>>()
                    .join(" ")
            );
            if out.len() + line.len() + 32 > max_chars {
                break;
            }
            out.push_str(&line);
        }
        out.push_str("</untrusted-retrieved-memory>");
        out
    }

    fn row_to_hit(r: &rusqlite::Row<'_>) -> rusqlite::Result<RetrievedMemoryHit> {
        let seq: i64 = r.get(2)?;
        let cat_str: String = r.get(5)?;
        let durable: i64 = r.get(6)?;
        let refs_json: String = r.get(7)?;
        let file_refs: Vec<String> = serde_json::from_str(&refs_json).unwrap_or_default();
        Ok(RetrievedMemoryHit {
            id: r.get(0)?,
            session_id: r.get(1)?,
            seq: seq.max(0) as u64,
            timestamp: r.get(3)?,
            role: r.get(4)?,
            category: MemoryCategory::from_str_lossy(&cat_str),
            durable: durable != 0,
            file_refs,
            artifact_digest: r.get(8)?,
            content: r.get(9)?,
            rank_score: r.get(10)?,
            artifact_content: None,
        })
    }
}

fn sha256_hex(text: &str) -> String {
    let mut h = Sha256::new();
    h.update(text.as_bytes());
    hex::encode(h.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_filter_and_stemming_survive_reopen() {
        let root = std::env::temp_dir().join(Uuid::new_v4().to_string());
        for id in ["east", "west"] {
            let store = VirtualConversationMemory::open_in_dir(&root);
            let row = MemoryIngestItem {
                id: id.into(),
                timestamp: "2026-01-01T00:00:00Z".into(),
                role: "user".into(),
                content: "running laps".into(),
                is_tool_output: false,
            };
            assert_eq!(store.ingest_items(id, &[row]).unwrap(), 1);
        }
        let store = VirtualConversationMemory::open_in_dir(&root);
        let results = store.search("run", Some("east"), 5, false).unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].id, "east");
        assert!(store.search("west", None, 5, false).unwrap().is_empty());
        drop(store);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn fts5_indexes_offloads_large_artifacts_and_recovers_from_corruption() {
        let dir = std::env::temp_dir().join(format!("soteria-mem-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();

        let mem = VirtualConversationMemory::open_in_dir(&dir);
        let big_tool = "line ".repeat(600);
        mem.ingest_items(
            "sess-1",
            &[
                MemoryIngestItem {
                    id: "m1".into(),
                    timestamp: "2026-01-01T00:00:00Z".into(),
                    role: "user".into(),
                    content: "We decided to enforce strict SSRF check in src/ssrf.rs".into(),
                    is_tool_output: false,
                },
                MemoryIngestItem {
                    id: "m2".into(),
                    timestamp: "2026-01-01T00:00:01Z".into(),
                    role: "tool".into(),
                    content: big_tool,
                    is_tool_output: true,
                },
            ],
        )
        .unwrap();

        let hits = mem.search("SSRF", Some("sess-1"), 10, false).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].category, MemoryCategory::Decision);
        assert!(hits[0].durable);
        assert_eq!(hits[0].file_refs, vec!["src/ssrf.rs"]);

        let stats = mem.stats();
        assert_eq!(stats.total_entries, 2);
        assert_eq!(stats.artifact_count, 1);

        // Simulate corrupt DB bytes on disk and verify seamless corruption recovery.
        drop(mem);
        std::fs::write(dir.join("virtual-memory.db"), b"CORRUPTED_HEADER_BYTES").unwrap();
        let mem2 = VirtualConversationMemory::open_in_dir(&dir);
        mem2.ensure_ready().expect("recovers automatically");
        assert_eq!(mem2.stats().total_entries, 0);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
