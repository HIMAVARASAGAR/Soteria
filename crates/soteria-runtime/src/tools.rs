//! Typed built-in tools with strict containment, read-only tagging, and safe execution.

use crate::web_search::{WebFetchTool, WebSearchTool};
use async_trait::async_trait;
use globset::GlobBuilder;
use ignore::WalkBuilder;
use serde_json::{Value, json};
use similar::{ChangeTag, TextDiff};
use soteria_core::redaction::{redact_secrets, sanitize_terminal_text};
use soteria_core::workbench::FileOperation;
use soteria_providers::ProviderToolSpec;
use soteria_security::trust::ensure_contained_path;
use std::path::{Path, PathBuf};
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone)]
pub struct ToolFileDiff {
    pub operation: FileOperation,
    pub insertions: usize,
    pub deletions: usize,
    pub unified_diff: String,
}

#[derive(Debug, Clone)]
pub struct ToolExecutionResult {
    pub output: String,
    pub is_error: bool,
    pub summary: String,
    pub file_diff: Option<ToolFileDiff>,
}

fn ok_res(output: String, summary: String) -> ToolExecutionResult {
    ToolExecutionResult {
        output,
        is_error: false,
        summary,
        file_diff: None,
    }
}

fn err_res(output: String, summary: String) -> ToolExecutionResult {
    ToolExecutionResult {
        output,
        is_error: true,
        summary,
        file_diff: None,
    }
}

pub fn compute_unified_diff(path: &str, before: &str, after: &str) -> (usize, usize, String) {
    let diff = TextDiff::from_lines(before, after);
    let mut insertions = 0usize;
    let mut deletions = 0usize;
    for change in diff.iter_all_changes() {
        match change.tag() {
            ChangeTag::Insert => insertions += 1,
            ChangeTag::Delete => deletions += 1,
            ChangeTag::Equal => {}
        }
    }
    let unified = diff
        .unified_diff()
        .context_radius(3)
        .header(&format!("a/{path}"), &format!("b/{path}"))
        .to_string();
    let bounded = if unified.chars().count() > 8000 {
        let mut s: String = unified.chars().take(8000).collect();
        s.push_str("\n... [diff output truncated for display]");
        s
    } else {
        unified
    };
    (
        insertions,
        deletions,
        sanitize_terminal_text(&redact_secrets(&bounded)),
    )
}

fn bound_tool_output(raw: &str, max_bytes: usize) -> String {
    if raw.len() <= max_bytes {
        return raw.to_string();
    }
    let head_len = max_bytes / 3;
    let tail_len = (max_bytes * 2) / 3;
    let head = &raw[..raw.floor_char_boundary(head_len)];
    let tail_start = raw.ceil_char_boundary(raw.len().saturating_sub(tail_len));
    let tail = &raw[tail_start..];
    let omitted = tail_start.saturating_sub(head.len());
    format!("{head}\n... [{omitted} bytes omitted from tool output] ...\n{tail}")
}

#[async_trait]
pub trait RuntimeTool: Send + Sync {
    fn name(&self) -> &'static str;
    fn description(&self) -> &'static str;
    fn is_read_only(&self) -> bool;
    fn input_schema(&self) -> Value;

    fn target_path(&self, input: &Value) -> Option<PathBuf> {
        input
            .get("file_path")
            .or_else(|| input.get("path"))
            .and_then(|v| v.as_str())
            .map(PathBuf::from)
    }

    async fn execute(
        &self,
        workspace_root: &Path,
        input: &Value,
        cancel: CancellationToken,
    ) -> ToolExecutionResult;
}

pub struct ToolRegistry {
    tools: Vec<Box<dyn RuntimeTool>>,
}

impl ToolRegistry {
    pub fn default_cp1() -> Self {
        Self {
            tools: vec![
                Box::new(ReadFileTool),
                Box::new(GlobTool),
                Box::new(GrepTool),
                Box::new(EditFileTool),
                Box::new(WriteFileTool),
                Box::new(BashTool),
                Box::new(WebSearchTool),
                Box::new(WebFetchTool),
            ],
        }
    }

    pub fn get(&self, name: &str) -> Option<&dyn RuntimeTool> {
        self.tools
            .iter()
            .find(|t| t.name().eq_ignore_ascii_case(name))
            .map(|b| b.as_ref())
    }

    pub fn specs(&self) -> Vec<ProviderToolSpec> {
        self.tools
            .iter()
            .map(|t| ProviderToolSpec {
                name: t.name().into(),
                description: t.description().into(),
                parameters: t.input_schema(),
            })
            .collect()
    }
}

pub struct ReadFileTool;

#[async_trait]
impl RuntimeTool for ReadFileTool {
    fn name(&self) -> &'static str {
        "Read"
    }
    fn description(&self) -> &'static str {
        "Read a text file within the authorized workspace."
    }
    fn is_read_only(&self) -> bool {
        true
    }
    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "file_path": { "type": "string", "description": "Path relative to workspace or absolute inside workspace" },
                "offset": { "type": "integer", "description": "1-based start line" },
                "limit": { "type": "integer", "description": "Maximum lines to read" }
            },
            "required": ["file_path"]
        })
    }

    async fn execute(
        &self,
        workspace_root: &Path,
        input: &Value,
        _cancel: CancellationToken,
    ) -> ToolExecutionResult {
        let Some(raw_path) = input
            .get("file_path")
            .or_else(|| input.get("path"))
            .and_then(|v| v.as_str())
        else {
            return err_res(
                "Missing required parameter `file_path`".into(),
                "Missing file_path".into(),
            );
        };
        let resolved = match ensure_contained_path(workspace_root, Path::new(raw_path)) {
            Ok(p) => p,
            Err(e) => {
                return err_res(e.to_string(), "Path blocked".into());
            }
        };
        match tokio::fs::read_to_string(&resolved).await {
            Ok(content) => {
                let offset = input
                    .get("offset")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(1)
                    .max(1) as usize;
                let limit = input
                    .get("limit")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(200)
                    .clamp(1, 1000) as usize;
                let lines: Vec<String> = content
                    .lines()
                    .enumerate()
                    .skip(offset - 1)
                    .take(limit)
                    .map(|(idx, line)| format!("{:>4} | {line}", idx + 1))
                    .collect();
                let count = lines.len();
                let body = bound_tool_output(&sanitize_terminal_text(&lines.join("\n")), 32 * 1024);
                ok_res(body, format!("Read {count} lines from {raw_path}"))
            }
            Err(e) => err_res(
                format!("Failed to read {raw_path}: {e}"),
                format!("Read failed: {e}"),
            ),
        }
    }
}

pub struct GlobTool;

#[async_trait]
impl RuntimeTool for GlobTool {
    fn name(&self) -> &'static str {
        "Glob"
    }
    fn description(&self) -> &'static str {
        "List matching files inside the workspace."
    }
    fn is_read_only(&self) -> bool {
        true
    }
    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "pattern": { "type": "string" }
            },
            "required": ["pattern"]
        })
    }

    async fn execute(
        &self,
        workspace_root: &Path,
        input: &Value,
        _cancel: CancellationToken,
    ) -> ToolExecutionResult {
        let pattern = input
            .get("pattern")
            .and_then(|v| v.as_str())
            .unwrap_or("**/*");
        let glob = match GlobBuilder::new(pattern).build() {
            Ok(g) => g.compile_matcher(),
            Err(e) => {
                return err_res(format!("Invalid glob pattern: {e}"), "Invalid glob".into());
            }
        };
        let canon_root = match std::fs::canonicalize(workspace_root) {
            Ok(p) => p,
            Err(e) => {
                return err_res(format!("Invalid workspace: {e}"), "Workspace error".into());
            }
        };
        let mut matches = Vec::new();
        for entry in WalkBuilder::new(&canon_root)
            .hidden(false)
            .build()
            .flatten()
        {
            if entry.file_type().is_some_and(|ft| ft.is_file())
                && let Ok(rel) = entry.path().strip_prefix(&canon_root)
                && glob.is_match(rel)
            {
                matches.push(rel.display().to_string());
                if matches.len() >= 200 {
                    break;
                }
            }
        }
        let count = matches.len();
        ok_res(matches.join("\n"), format!("{count} matching files"))
    }
}

pub struct EditFileTool;

#[async_trait]
impl RuntimeTool for EditFileTool {
    fn name(&self) -> &'static str {
        "Edit"
    }
    fn description(&self) -> &'static str {
        "Replace an exact string inside an existing workspace file."
    }
    fn is_read_only(&self) -> bool {
        false
    }
    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "file_path": { "type": "string" },
                "old_string": { "type": "string" },
                "new_string": { "type": "string" }
            },
            "required": ["file_path", "old_string", "new_string"]
        })
    }

    async fn execute(
        &self,
        workspace_root: &Path,
        input: &Value,
        _cancel: CancellationToken,
    ) -> ToolExecutionResult {
        let Some(raw_path) = input
            .get("file_path")
            .or_else(|| input.get("path"))
            .and_then(|v| v.as_str())
        else {
            return err_res("Missing `file_path`".into(), "Missing file_path".into());
        };
        let Some(old_s) = input.get("old_string").and_then(|v| v.as_str()) else {
            return err_res("Missing `old_string`".into(), "Missing old_string".into());
        };
        let Some(new_s) = input.get("new_string").and_then(|v| v.as_str()) else {
            return err_res("Missing `new_string`".into(), "Missing new_string".into());
        };
        let resolved = match ensure_contained_path(workspace_root, Path::new(raw_path)) {
            Ok(p) => p,
            Err(e) => {
                return err_res(e.to_string(), "Path blocked".into());
            }
        };
        let existing = match tokio::fs::read_to_string(&resolved).await {
            Ok(c) => c,
            Err(e) => {
                return err_res(
                    format!("Failed to read {raw_path}: {e}"),
                    "Read error".into(),
                );
            }
        };
        if !existing.contains(old_s) {
            return err_res(
                format!("`old_string` not found in {raw_path}"),
                "Target snippet not found".into(),
            );
        }
        let updated = existing.replacen(old_s, new_s, 1);
        let (insertions, deletions, unified_diff) =
            compute_unified_diff(raw_path, &existing, &updated);
        match tokio::fs::write(&resolved, updated).await {
            Ok(()) => ToolExecutionResult {
                output: format!("Updated {raw_path} (+{insertions} -{deletions})\n{unified_diff}"),
                is_error: false,
                summary: format!("Edited {raw_path} (+{insertions}/-{deletions})"),
                file_diff: Some(ToolFileDiff {
                    operation: FileOperation::Edit,
                    insertions,
                    deletions,
                    unified_diff,
                }),
            },
            Err(e) => err_res(format!("Write failed: {e}"), "Write failed".into()),
        }
    }
}

pub struct BashTool;

#[async_trait]
impl RuntimeTool for BashTool {
    fn name(&self) -> &'static str {
        "Bash"
    }
    fn description(&self) -> &'static str {
        "Execute a bounded shell command inside the workspace."
    }
    fn is_read_only(&self) -> bool {
        false
    }
    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "command": { "type": "string" },
                "description": { "type": "string" }
            },
            "required": ["command"]
        })
    }

    async fn execute(
        &self,
        workspace_root: &Path,
        input: &Value,
        cancel: CancellationToken,
    ) -> ToolExecutionResult {
        let Some(command) = input.get("command").and_then(|v| v.as_str()) else {
            return err_res("Missing `command`".into(), "Missing command".into());
        };

        let mut cmd = Command::new("/bin/sh");
        cmd.env_clear()
            .envs(soteria_security::child_env::child_environment())
            .arg("-c")
            .arg(command)
            .current_dir(workspace_root);
        cmd.kill_on_drop(true);

        let child = tokio::select! {
            _ = cancel.cancelled() => {
                return err_res("Shell execution cancelled".into(), "Cancelled".into());
            }
            res = cmd.output() => res,
        };
        match child {
            Ok(out) => {
                let code = out.status.code().unwrap_or(-1);
                let stdout = String::from_utf8_lossy(&out.stdout);
                let stderr = String::from_utf8_lossy(&out.stderr);
                let combined = format!("{stdout}{stderr}");
                let safe = bound_tool_output(
                    &sanitize_terminal_text(&redact_secrets(&combined)),
                    24 * 1024,
                );
                ToolExecutionResult {
                    output: if safe.is_empty() {
                        format!("(exit {code})")
                    } else {
                        safe
                    },
                    is_error: !out.status.success(),
                    summary: format!("Exit {code}"),
                    file_diff: None,
                }
            }
            Err(e) => err_res(format!("Spawn failed: {e}"), "Spawn failed".into()),
        }
    }
}

pub struct WriteFileTool;

#[async_trait]
impl RuntimeTool for WriteFileTool {
    fn name(&self) -> &'static str {
        "Write"
    }
    fn description(&self) -> &'static str {
        "Create or overwrite a text file inside the authorized workspace."
    }
    fn is_read_only(&self) -> bool {
        false
    }
    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "file_path": { "type": "string" },
                "content": { "type": "string" }
            },
            "required": ["file_path", "content"]
        })
    }

    async fn execute(
        &self,
        workspace_root: &Path,
        input: &Value,
        _cancel: CancellationToken,
    ) -> ToolExecutionResult {
        let Some(raw_path) = input
            .get("file_path")
            .or_else(|| input.get("path"))
            .and_then(|v| v.as_str())
        else {
            return err_res("Missing `file_path`".into(), "Missing file_path".into());
        };
        let Some(content) = input.get("content").and_then(|v| v.as_str()) else {
            return err_res("Missing `content`".into(), "Missing content".into());
        };
        let resolved = match ensure_contained_path(workspace_root, Path::new(raw_path)) {
            Ok(p) => p,
            Err(e) => {
                return err_res(e.to_string(), "Path blocked".into());
            }
        };
        let prior = tokio::fs::read_to_string(&resolved).await.ok();
        let operation = if prior.is_some() {
            FileOperation::Edit
        } else {
            FileOperation::Create
        };
        let (insertions, deletions, unified_diff) =
            compute_unified_diff(raw_path, prior.as_deref().unwrap_or(""), content);
        if let Some(parent) = resolved.parent() {
            let _ = tokio::fs::create_dir_all(parent).await;
        }
        match tokio::fs::write(&resolved, content).await {
            Ok(()) => ToolExecutionResult {
                output: format!(
                    "Wrote {} bytes to {raw_path} (+{insertions} -{deletions})\n{unified_diff}",
                    content.len()
                ),
                is_error: false,
                summary: format!(
                    "{} {raw_path} (+{insertions}/-{deletions})",
                    if operation == FileOperation::Create {
                        "Created"
                    } else {
                        "Wrote"
                    }
                ),
                file_diff: Some(ToolFileDiff {
                    operation,
                    insertions,
                    deletions,
                    unified_diff,
                }),
            },
            Err(e) => err_res(format!("Write failed: {e}"), "Write failed".into()),
        }
    }
}

pub struct GrepTool;

#[async_trait]
impl RuntimeTool for GrepTool {
    fn name(&self) -> &'static str {
        "Grep"
    }
    fn description(&self) -> &'static str {
        "Search workspace files for a regex pattern."
    }
    fn is_read_only(&self) -> bool {
        true
    }
    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "pattern": { "type": "string" }
            },
            "required": ["pattern"]
        })
    }

    async fn execute(
        &self,
        workspace_root: &Path,
        input: &Value,
        _cancel: CancellationToken,
    ) -> ToolExecutionResult {
        let Some(pat) = input.get("pattern").and_then(|v| v.as_str()) else {
            return err_res("Missing `pattern`".into(), "Missing pattern".into());
        };
        let re = match regex::Regex::new(pat) {
            Ok(r) => r,
            Err(e) => {
                return err_res(format!("Invalid regex: {e}"), "Invalid regex".into());
            }
        };
        let mut hits = Vec::new();
        for entry in ignore::WalkBuilder::new(workspace_root)
            .hidden(false)
            .build()
            .flatten()
        {
            if !entry.file_type().is_some_and(|ft| ft.is_file()) {
                continue;
            }
            if entry.metadata().is_ok_and(|m| m.len() > 512 * 1024) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(entry.path()) else {
                continue;
            };
            let rel = entry
                .path()
                .strip_prefix(workspace_root)
                .unwrap_or(entry.path())
                .to_string_lossy()
                .to_string();
            for (idx, line) in text.lines().enumerate() {
                if re.is_match(line) {
                    hits.push(format!("{rel}:{}: {}", idx + 1, line.trim()));
                    if hits.len() >= 100 {
                        break;
                    }
                }
            }
            if hits.len() >= 100 {
                break;
            }
        }
        let count = hits.len();
        let output = bound_tool_output(&sanitize_terminal_text(&hits.join("\n")), 24 * 1024);
        ok_res(output, format!("{count} matches"))
    }
}
