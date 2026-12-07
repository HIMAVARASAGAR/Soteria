//! Deterministic conversation export directly from persisted session messages and semantic events.
//! Never calls an LLM provider and never synthesizes or summarizes omitted content.

use crate::RuntimeSession;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use soteria_core::events::{SemanticEvent, SemanticEventEnvelope};
use soteria_core::redaction::redact_secrets;
use soteria_security::trust::ensure_contained_path;
use soteria_storage::{SessionRecord, StoredMessage};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportFormat {
    Markdown,
    Json,
    Jsonl,
}

impl ExportFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Markdown => "md",
            Self::Json => "json",
            Self::Jsonl => "jsonl",
        }
    }

    pub fn from_arg(arg: &str) -> Option<Self> {
        match arg.trim().to_ascii_lowercase().as_str() {
            "md" | "markdown" => Some(Self::Markdown),
            "json" => Some(Self::Json),
            "jsonl" | "ndjson" => Some(Self::Jsonl),
            _ => None,
        }
    }

    pub fn infer_from_path(path: &str) -> Option<Self> {
        let lower = path.trim().to_ascii_lowercase();
        if lower.ends_with(".jsonl") || lower.ends_with(".ndjson") {
            Some(Self::Jsonl)
        } else if lower.ends_with(".json") {
            Some(Self::Json)
        } else if lower.ends_with(".md") || lower.ends_with(".markdown") {
            Some(Self::Markdown)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportRecordEntry {
    pub kind: String,
    pub seq: u64,
    pub timestamp: String,
    pub role: Option<String>,
    pub content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token_usage_json: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub semantic_event: Option<SemanticEvent>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportDocument {
    pub schema_version: u16,
    pub verbatim: bool,
    pub exported_at: String,
    pub session_id: String,
    pub cwd: String,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub secret_redaction_applied: bool,
    pub entries: Vec<ExportRecordEntry>,
}

#[derive(Debug, Clone)]
pub struct ExportArtifact {
    pub format: ExportFormat,
    pub content: String,
    pub message_count: usize,
    pub semantic_event_count: usize,
    pub verbatim: bool,
}

pub fn parse_export_args(args: &str) -> Result<(ExportFormat, Option<String>), String> {
    let tokens: Vec<&str> = args.split_whitespace().collect();
    let mut format: Option<ExportFormat> = None;
    let mut path: Option<String> = None;
    for tok in tokens {
        if let Some(fmt) = ExportFormat::from_arg(tok) {
            if format.is_some() {
                return Err("Usage: /export [md|json|jsonl] [filename]".into());
            }
            format = Some(fmt);
        } else if path.is_none() {
            path = Some(tok.to_string());
        } else {
            return Err("Usage: /export [md|json|jsonl] [filename]".into());
        }
    }
    let resolved_format = format
        .or_else(|| path.as_deref().and_then(ExportFormat::infer_from_path))
        .unwrap_or(ExportFormat::Markdown);
    Ok((resolved_format, path))
}

fn sanitize_record_message(m: StoredMessage) -> ExportRecordEntry {
    ExportRecordEntry {
        kind: "message".into(),
        seq: m.seq,
        timestamp: m.created_at,
        role: Some(m.role),
        content: redact_secrets(&m.content),
        token_usage_json: m.token_usage_json,
        semantic_event: None,
    }
}

fn sanitize_semantic_event(env: SemanticEventEnvelope) -> ExportRecordEntry {
    let serialized = serde_json::to_string(&env.event).unwrap_or_default();
    let redacted = redact_secrets(&serialized);
    let event = serde_json::from_str::<SemanticEvent>(&redacted).ok();
    ExportRecordEntry {
        kind: "semantic_event".into(),
        seq: env.seq,
        timestamp: env.timestamp,
        role: None,
        content: redacted,
        token_usage_json: None,
        semantic_event: event,
    }
}

pub fn export_session_transcript(
    session: &RuntimeSession,
    format: ExportFormat,
) -> Result<ExportArtifact, String> {
    let db = session.storage();
    let record: Option<SessionRecord> =
        db.session(&session.session_id).map_err(|e| e.to_string())?;
    let messages = db
        .load_messages(&session.session_id)
        .map_err(|e| e.to_string())?;
    let semantic_events = db
        .load_semantic_events(&session.session_id)
        .map_err(|e| e.to_string())?;

    let message_count = messages.len();
    let semantic_event_count = semantic_events.len();

    let mut entries: Vec<ExportRecordEntry> =
        Vec::with_capacity(message_count + semantic_event_count);
    for m in messages {
        entries.push(sanitize_record_message(m));
    }
    for ev in semantic_events {
        entries.push(sanitize_semantic_event(ev));
    }
    entries.sort_by(|a, b| {
        a.timestamp
            .cmp(&b.timestamp)
            .then_with(|| a.seq.cmp(&b.seq))
            .then_with(|| a.kind.cmp(&b.kind))
    });

    let diag = session.diagnostics();
    let doc = ExportDocument {
        schema_version: 1,
        verbatim: true,
        exported_at: Utc::now().to_rfc3339(),
        session_id: session.session_id.clone(),
        cwd: record
            .as_ref()
            .map(|r| r.cwd.clone())
            .unwrap_or_else(|| session.cwd.display().to_string()),
        provider: record
            .as_ref()
            .and_then(|r| r.provider.clone())
            .or_else(|| session.provider_label()),
        model: record.as_ref().and_then(|r| r.model.clone()).or(diag.model),
        secret_redaction_applied: true,
        entries,
    };

    let content = match format {
        ExportFormat::Json => serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())?,
        ExportFormat::Jsonl => {
            let mut out = String::new();
            let header = serde_json::json!({
                "kind": "header",
                "schemaVersion": doc.schema_version,
                "verbatim": doc.verbatim,
                "exportedAt": doc.exported_at,
                "sessionId": doc.session_id,
                "cwd": doc.cwd,
                "provider": doc.provider,
                "model": doc.model,
                "secretRedactionApplied": doc.secret_redaction_applied,
            });
            out.push_str(&header.to_string());
            out.push('\n');
            for entry in &doc.entries {
                out.push_str(&serde_json::to_string(entry).map_err(|e| e.to_string())?);
                out.push('\n');
            }
            out
        }
        ExportFormat::Markdown => render_markdown_export(&doc),
    };

    Ok(ExportArtifact {
        format,
        content,
        message_count,
        semantic_event_count,
        verbatim: true,
    })
}

fn render_markdown_export(doc: &ExportDocument) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    writeln!(out, "# Soteria Verbatim Session Export").unwrap();
    writeln!(out).unwrap();
    writeln!(out, "- **Session ID**: `{}`", doc.session_id).unwrap();
    writeln!(out, "- **Workspace**: `{}`", doc.cwd).unwrap();
    writeln!(
        out,
        "- **Provider**: `{}`",
        doc.provider.as_deref().unwrap_or("none")
    )
    .unwrap();
    writeln!(
        out,
        "- **Model**: `{}`",
        doc.model.as_deref().unwrap_or("unconfigured")
    )
    .unwrap();
    writeln!(out, "- **Exported At**: `{}`", doc.exported_at).unwrap();
    writeln!(
        out,
        "- **Verbatim**: `{}` (deterministic runtime export without LLM inference; secret redaction applied)",
        doc.verbatim
    )
    .unwrap();
    writeln!(out).unwrap();
    writeln!(out, "---").unwrap();
    writeln!(out).unwrap();

    if doc.entries.is_empty() {
        writeln!(
            out,
            "_No recorded messages or semantic events in this session._"
        )
        .unwrap();
        return out;
    }

    for entry in &doc.entries {
        match entry.kind.as_str() {
            "message" => {
                let role = entry.role.as_deref().unwrap_or("unknown");
                match role {
                    "user" => {
                        writeln!(out, "## User ({})", entry.timestamp).unwrap();
                        writeln!(out).unwrap();
                        writeln!(out, "{}", entry.content).unwrap();
                        writeln!(out).unwrap();
                    }
                    "assistant" => {
                        writeln!(out, "## Assistant ({})", entry.timestamp).unwrap();
                        writeln!(out).unwrap();
                        writeln!(out, "{}", entry.content).unwrap();
                        writeln!(out).unwrap();
                    }
                    "thinking" => {
                        writeln!(out, "### Reasoning ({})", entry.timestamp).unwrap();
                        writeln!(out).unwrap();
                        writeln!(out, "```text\n{}\n```", entry.content).unwrap();
                        writeln!(out).unwrap();
                    }
                    "tool" => {
                        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&entry.content) {
                            let name = val
                                .get("tool_name")
                                .and_then(|v| v.as_str())
                                .unwrap_or("Tool");
                            let is_err = val
                                .get("is_error")
                                .and_then(|v| v.as_bool())
                                .unwrap_or(false);
                            let status = if is_err { "error" } else { "ok" };
                            writeln!(out, "### Tool: `{name}` [{status}] ({})", entry.timestamp)
                                .unwrap();
                            writeln!(out).unwrap();
                            if let Some(args) = val.get("arguments")
                                && !args.is_null()
                            {
                                let pretty_args = serde_json::to_string_pretty(args)
                                    .unwrap_or_else(|_| args.to_string());
                                writeln!(out, "**Arguments:**\n```json\n{pretty_args}\n```")
                                    .unwrap();
                                writeln!(out).unwrap();
                            }
                            if let Some(output_text) = val.get("output").and_then(|v| v.as_str())
                                && !output_text.trim().is_empty()
                            {
                                let char_count = output_text.chars().count();
                                let safe_out = output_text.replace("```", "` ` `");
                                if char_count > 600 {
                                    writeln!(
                                        out,
                                        "<details>\n<summary>Tool output ({char_count} chars)</summary>\n\n```text\n{safe_out}\n```\n\n</details>"
                                    )
                                    .unwrap();
                                } else {
                                    writeln!(out, "**Output:**\n```text\n{safe_out}\n```").unwrap();
                                }
                                writeln!(out).unwrap();
                            }
                        } else {
                            writeln!(out, "### Tool Record ({})", entry.timestamp).unwrap();
                            writeln!(out).unwrap();
                            writeln!(out, "```json\n{}\n```", entry.content).unwrap();
                            writeln!(out).unwrap();
                        }
                    }
                    other => {
                        writeln!(out, "## {} ({})", other, entry.timestamp).unwrap();
                        writeln!(out).unwrap();
                        writeln!(out, "{}", entry.content).unwrap();
                        writeln!(out).unwrap();
                    }
                }
            }
            _ => {
                if let Some(ref ev) = entry.semantic_event {
                    match ev {
                        SemanticEvent::FileChanged { change } => {
                            writeln!(
                                out,
                                "- `[{}] FileChanged`: `{}` ({:?}, +{} -{})",
                                entry.timestamp,
                                change.path,
                                change.operation,
                                change.insertions.unwrap_or(0),
                                change.deletions.unwrap_or(0)
                            )
                            .unwrap();
                            if let Some(ref diff) = change.diff_text {
                                writeln!(out, "\n```diff\n{diff}\n```\n").unwrap();
                            }
                        }
                        _ => {
                            writeln!(out, "- `[{}] Event`: `{}`", entry.timestamp, entry.content)
                                .unwrap();
                        }
                    }
                }
            }
        }
    }
    out
}

pub fn write_export_file(
    session: &RuntimeSession,
    format: ExportFormat,
    requested_path: Option<&str>,
) -> Result<(PathBuf, ExportArtifact), String> {
    let artifact = export_session_transcript(session, format)?;
    let short_id = &session.session_id[..8.min(session.session_id.len())];
    let stamp = Utc::now().format("%Y%m%d-%H%M%S");
    let default_name = format!(
        "soteria-transcript-{short_id}-{stamp}.{}",
        format.extension()
    );
    let raw_path = requested_path.unwrap_or(&default_name);
    let resolved = ensure_contained_path(&session.cwd, Path::new(raw_path))
        .map_err(|e| format!("Export path rejected: {e}"))?;
    if let Some(parent) = resolved.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Create parent failed: {e}"))?;
    }
    std::fs::write(&resolved, &artifact.content)
        .map_err(|e| format!("Failed to write export: {e}"))?;
    Ok((resolved, artifact))
}
