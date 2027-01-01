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
use soteria_security::sandbox::sandboxed_command_async;
use soteria_security::trust::{
    ensure_contained_path, is_sensitive_credential_path, resolve_read_only_path,
};
use std::path::{Path, PathBuf};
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

pub(crate) fn bound_tool_output(raw: &str, max_bytes: usize) -> String {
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

/// Finds the closest matching line window in `haystack` for a failed `needle` snippet so the model
/// can self-correct in one turn instead of guessing blindly. Capped at ~15 lines.
fn nearest_snippet_hint(haystack: &str, needle: &str) -> Option<String> {
    use std::collections::HashSet;
    use std::fmt::Write;

    let file_lines: Vec<&str> = haystack.lines().collect();
    if file_lines.is_empty() {
        return None;
    }
    let needle_lines: Vec<&str> = needle
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if needle_lines.is_empty() {
        return None;
    }

    let tokenize = |s: &str| -> HashSet<String> {
        s.split(|c: char| !c.is_alphanumeric() && c != '_')
            .filter(|tok| tok.len() >= 3)
            .map(|tok| tok.to_ascii_lowercase())
            .collect()
    };
    let needle_tokens: Vec<HashSet<String>> = needle_lines.iter().map(|l| tokenize(l)).collect();
    let needle_lower: Vec<String> = needle_lines
        .iter()
        .map(|l| l.to_ascii_lowercase())
        .collect();

    let win_len = needle_lines.len().clamp(1, 11);
    let mut best_score = 0usize;
    let mut best_start = 0usize;

    for start in 0..file_lines.len() {
        let end = (start + win_len).min(file_lines.len());
        let mut score = 0usize;
        for (i, n_trim) in needle_lines.iter().enumerate() {
            let n_low = &needle_lower[i];
            let mut best_line_score = 0usize;
            for &fl in &file_lines[start..end] {
                let f_trim = fl.trim();
                if f_trim.is_empty() {
                    continue;
                }
                if f_trim == *n_trim {
                    best_line_score = best_line_score.max(6);
                    break;
                }
                let f_low = f_trim.to_ascii_lowercase();
                if f_low.contains(n_low.as_str()) || n_low.contains(f_low.as_str()) {
                    best_line_score = best_line_score.max(4);
                    continue;
                }
                if !needle_tokens[i].is_empty() {
                    let overlap = tokenize(f_trim).intersection(&needle_tokens[i]).count();
                    if overlap > 0 {
                        best_line_score = best_line_score.max(overlap.min(3));
                    }
                }
            }
            score += best_line_score;
        }
        if score > best_score {
            best_score = score;
            best_start = start;
        }
    }

    if best_score == 0 {
        return None;
    }

    let ctx_start = best_start.saturating_sub(2);
    let ctx_end = (best_start + win_len + 2)
        .min(file_lines.len())
        .min(ctx_start + 15);
    let mut out = String::from("\nNearest matching lines in file:\n");
    for (idx, line) in file_lines[ctx_start..ctx_end].iter().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        let _ = write!(&mut out, "{:>4} | {line}", ctx_start + idx + 1);
    }
    Some(out)
}

#[async_trait]
pub trait RuntimeTool: Send + Sync {
    fn name(&self) -> &'static str;
    fn description(&self) -> &'static str;
    fn is_read_only(&self) -> bool;
    fn input_schema(&self) -> Value;

    fn target_path(&self, input: &Value) -> Option<PathBuf> {
        file_argument(input).map(PathBuf::from)
    }

    async fn execute(
        &self,
        workspace_root: &Path,
        input: &Value,
        cancel: CancellationToken,
    ) -> ToolExecutionResult;
}

pub fn canonical_tool_name(name: &str) -> &str {
    match name.trim() {
        s if s.eq_ignore_ascii_case("read_file") => "Read",
        s if s.eq_ignore_ascii_case("edit_file") => "Edit",
        s if s.eq_ignore_ascii_case("write_file") => "Write",
        s if s.eq_ignore_ascii_case("apply_patch") => "ApplyPatch",
        s if s.eq_ignore_ascii_case("rg") || s.eq_ignore_ascii_case("ripgrep") => "Grep",
        other => other,
    }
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
                Box::new(ApplyPatchTool),
                Box::new(WriteFileTool),
                Box::new(BashTool),
                Box::new(WebSearchTool::new()),
                Box::new(WebFetchTool::new()),
                Box::new(crate::image_gen::GenerateImageTool::new()),
            ],
        }
    }

    pub fn get(&self, name: &str) -> Option<&dyn RuntimeTool> {
        let canonical = canonical_tool_name(name);
        self.tools
            .iter()
            .find(|t| t.name().eq_ignore_ascii_case(canonical))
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

// A present but malformed canonical path must not silently select another target.
fn file_argument(input: &Value) -> Option<&str> {
    match input.get("file_path") {
        Some(path) => path.as_str(),
        None => input.get("path")?.as_str(),
    }
}

fn parse_start_and_size(options: &Value) -> (usize, usize) {
    let start_1based = options
        .get("start_line")
        .and_then(Value::as_u64)
        .or_else(|| options.get("offset").and_then(Value::as_u64))
        .unwrap_or(1)
        .max(1);
    let start = start_1based.saturating_sub(1) as usize;
    let size = if let Some(end_1based) = options.get("end_line").and_then(Value::as_u64) {
        if end_1based < start_1based {
            0
        } else {
            let span = end_1based.saturating_sub(start_1based).saturating_add(1);
            let capped = options
                .get("limit")
                .and_then(Value::as_u64)
                .map_or(span, |lim| span.min(lim.max(1)));
            capped.clamp(1, 1000) as usize
        }
    } else {
        options["limit"].as_u64().unwrap_or(200).clamp(1, 1000) as usize
    };
    (start, size)
}

fn numbered_page(text: &str, options: &Value) -> (usize, String) {
    use std::fmt::Write;
    let (start, size) = parse_start_and_size(options);
    let mut page = String::new();
    let mut count = 0;
    for line in text.lines().skip(start).take(size) {
        if count > 0 {
            page.push('\n');
        }
        count += 1;
        write!(&mut page, "{:>4} | {line}", start + count).expect("string write");
    }
    (
        count,
        bound_tool_output(&sanitize_terminal_text(&page), 32768),
    )
}

fn should_skip_non_source_dir(name: &str) -> bool {
    matches!(
        name,
        ".git" | "target" | ".build" | "node_modules" | "DerivedData" | ".next" | "dist"
    )
}

fn workspace_files<'a>(
    workspace: &'a Path,
    root: &'a Path,
) -> impl Iterator<Item = ignore::DirEntry> + 'a {
    WalkBuilder::new(root)
        .hidden(false)
        .git_ignore(true)
        .git_global(true)
        .git_exclude(true)
        .filter_entry(|entry| {
            if entry.file_type().is_some_and(|ft| ft.is_dir())
                && let Some(name) = entry.file_name().to_str()
                && should_skip_non_source_dir(name)
            {
                return false;
            }
            true
        })
        .build()
        .filter_map(Result::ok)
        .filter(move |entry| {
            let Some(kind) = entry.file_type() else {
                return false;
            };
            if !kind.is_file() {
                return false;
            }
            let Ok(actual) = entry.path().canonicalize() else {
                return false;
            };
            actual.starts_with(root) && !is_sensitive_credential_path(workspace, &actual)
        })
}

struct EditHunk<'a> {
    old_string: &'a str,
    new_string: &'a str,
    replace_all: bool,
}

enum FileUpdate<'a> {
    Replace(Vec<EditHunk<'a>>),
    Patch(&'a str),
    Write(&'a str),
}

fn apply_patch_text(before: &str, patch: &str) -> Result<String, String> {
    let normalized = patch.replace("\r\n", "\n");
    if normalized.contains("<<<<<<< SEARCH") {
        let mut current = before.to_string();
        let mut rest = normalized.as_str();
        let mut applied = 0usize;
        while let Some(s_idx) = rest.find("<<<<<<< SEARCH") {
            let after_s = &rest[s_idx + "<<<<<<< SEARCH".len()..];
            let after_s = after_s.strip_prefix('\n').unwrap_or(after_s);
            let Some(eq_idx) = after_s.find("\n=======\n") else {
                return Err("Malformed SEARCH/REPLACE block: missing `=======`".into());
            };
            let needle = &after_s[..eq_idx];
            let after_eq = &after_s[eq_idx + "\n=======\n".len()..];
            let Some(end_idx) = after_eq
                .find("\n>>>>>>> REPLACE")
                .or_else(|| after_eq.starts_with(">>>>>>> REPLACE").then_some(0))
            else {
                return Err("Malformed SEARCH/REPLACE block: missing `>>>>>>> REPLACE`".into());
            };
            let replacement = &after_eq[..end_idx];
            let Some((left, right)) = current.split_once(needle) else {
                let hint = nearest_snippet_hint(&current, needle).unwrap_or_default();
                return Err(format!("SEARCH block target text not found in file{hint}"));
            };
            current = [left, replacement, right].concat();
            applied += 1;
            let skip = if end_idx == 0 {
                ">>>>>>> REPLACE".len()
            } else {
                end_idx + "\n>>>>>>> REPLACE".len()
            };
            rest = &after_eq[skip..];
        }
        if applied == 0 {
            return Err("No valid SEARCH/REPLACE blocks found in patch".into());
        }
        return Ok(current);
    }

    let trailing_newline = before.ends_with('\n');
    let mut file_lines: Vec<String> = before.lines().map(str::to_string).collect();
    let patch_lines: Vec<&str> = normalized.lines().collect();
    let mut idx = 0usize;
    let mut hunks_applied = 0usize;
    let mut line_offset: isize = 0;

    while idx < patch_lines.len() {
        let header = patch_lines[idx];
        if !header.starts_with("@@") {
            idx += 1;
            continue;
        }
        let orig_hint = header
            .split_whitespace()
            .find_map(|tok| tok.strip_prefix('-'))
            .and_then(|s| s.split(',').next())
            .and_then(|n| n.parse::<usize>().ok())
            .unwrap_or(1);
        idx += 1;
        let mut expected: Vec<&str> = Vec::new();
        let mut replacement: Vec<String> = Vec::new();
        while idx < patch_lines.len() && !patch_lines[idx].starts_with("@@") {
            let l = patch_lines[idx];
            if l.starts_with("--- ") || l.starts_with("+++ ") {
                break;
            }
            if l.starts_with('\\') {
                idx += 1;
                continue;
            }
            if let Some(s) = l.strip_prefix(' ') {
                expected.push(s);
                replacement.push(s.to_string());
            } else if let Some(s) = l.strip_prefix('-') {
                expected.push(s);
            } else if let Some(s) = l.strip_prefix('+') {
                replacement.push(s.to_string());
            } else if l.is_empty() {
                expected.push("");
                replacement.push(String::new());
            }
            idx += 1;
        }
        let pos = if expected.is_empty() {
            ((orig_hint.saturating_sub(1) as isize + line_offset).max(0) as usize)
                .min(file_lines.len())
        } else {
            let center = ((orig_hint.saturating_sub(1) as isize + line_offset).max(0) as usize)
                .min(file_lines.len());
            let matches_at = |start: usize| -> bool {
                start + expected.len() <= file_lines.len()
                    && expected
                        .iter()
                        .enumerate()
                        .all(|(k, exp)| file_lines[start + k] == *exp)
            };
            let mut found = None;
            let max_delta = file_lines.len();
            for delta in 0..=max_delta {
                if let Some(cand) = center.checked_sub(delta)
                    && matches_at(cand)
                {
                    found = Some(cand);
                    break;
                }
                let cand = center + delta;
                if cand <= file_lines.len() && matches_at(cand) {
                    found = Some(cand);
                    break;
                }
            }
            let Some(matched_pos) = found else {
                let joined_expected = expected.join("\n");
                let hint = nearest_snippet_hint(&file_lines.join("\n"), &joined_expected)
                    .unwrap_or_default();
                return Err(format!(
                    "Patch hunk #{}: context/removed lines did not match file content{hint}",
                    hunks_applied + 1
                ));
            };
            matched_pos
        };
        let old_len = expected.len();
        let new_len = replacement.len();
        file_lines.splice(pos..pos + old_len, replacement);
        line_offset += new_len as isize - old_len as isize;
        hunks_applied += 1;
    }

    if hunks_applied == 0 {
        return Err(
            "No unified diff hunks (`@@ ... @@`) or `<<<<<<< SEARCH` blocks found in patch".into(),
        );
    }
    let mut out = file_lines.join("\n");
    if trailing_newline && !out.is_empty() {
        out.push('\n');
    }
    Ok(out)
}

impl<'a> FileUpdate<'a> {
    fn parse(input: &'a Value, edit: bool) -> Result<(&'a str, Self), ToolExecutionResult> {
        let missing = |name: &str| err_res(format!("Missing `{name}`"), format!("Missing {name}"));
        let path = file_argument(input).ok_or_else(|| missing("file_path"))?;
        let field = |name: &str| {
            input
                .get(name)
                .and_then(Value::as_str)
                .ok_or_else(|| missing(name))
        };
        let change = if edit {
            if let Some(arr) = input.get("edits").and_then(Value::as_array) {
                if arr.is_empty() {
                    return Err(err_res(
                        "`edits` array cannot be empty".into(),
                        "Empty edits".into(),
                    ));
                }
                let mut hunks = Vec::with_capacity(arr.len());
                for item in arr {
                    let old_s = item
                        .get("old_string")
                        .and_then(Value::as_str)
                        .ok_or_else(|| missing("old_string"))?;
                    let new_s = item
                        .get("new_string")
                        .and_then(Value::as_str)
                        .ok_or_else(|| missing("new_string"))?;
                    let rep_all = item
                        .get("replace_all")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    hunks.push(EditHunk {
                        old_string: old_s,
                        new_string: new_s,
                        replace_all: rep_all,
                    });
                }
                Self::Replace(hunks)
            } else {
                let rep_all = input
                    .get("replace_all")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                Self::Replace(vec![EditHunk {
                    old_string: field("old_string")?,
                    new_string: field("new_string")?,
                    replace_all: rep_all,
                }])
            }
        } else {
            Self::Write(field("content")?)
        };
        Ok((path, change))
    }

    fn parse_patch(input: &'a Value) -> Result<(&'a str, Self), ToolExecutionResult> {
        let missing = |name: &str| err_res(format!("Missing `{name}`"), format!("Missing {name}"));
        let path = file_argument(input).ok_or_else(|| missing("file_path"))?;
        let patch = input
            .get("patch")
            .and_then(Value::as_str)
            .ok_or_else(|| missing("patch"))?;
        Ok((path, Self::Patch(patch)))
    }

    async fn apply(self, root: &Path, path: &str) -> ToolExecutionResult {
        let requested = Path::new(path);
        if is_sensitive_credential_path(root, requested) {
            return err_res(
                "Access to this credential path is blocked".into(),
                "Path blocked".into(),
            );
        }
        let destination = match ensure_contained_path(root, requested) {
            Err(reason) => return err_res(reason.to_string(), "Path blocked".into()),
            Ok(destination) => destination,
        };
        let previous = tokio::fs::read_to_string(&destination).await;
        let (before, after, operation, verb, detail) = match self {
            Self::Write(body) => {
                let (kind, label) = if previous.is_ok() {
                    (FileOperation::Edit, "Wrote")
                } else {
                    (FileOperation::Create, "Created")
                };
                (
                    previous.unwrap_or_default(),
                    std::borrow::Cow::Borrowed(body),
                    kind,
                    label,
                    format!("Wrote {} bytes to", body.len()),
                )
            }
            Self::Replace(hunks) => {
                let before = match previous {
                    Ok(text) => text,
                    Err(reason) => {
                        return err_res(
                            format!("Failed to read {path}: {reason}"),
                            "Read error".into(),
                        );
                    }
                };
                let mut current = before.clone();
                for hunk in hunks {
                    if hunk.old_string.is_empty() {
                        return err_res(
                            "`old_string` cannot be empty".into(),
                            "Empty old_string".into(),
                        );
                    }
                    if hunk.replace_all {
                        if !current.contains(hunk.old_string) {
                            let hint =
                                nearest_snippet_hint(&current, hunk.old_string).unwrap_or_default();
                            return err_res(
                                format!("`old_string` not found in {path}{hint}"),
                                "Target snippet not found".into(),
                            );
                        }
                        current = current.replace(hunk.old_string, hunk.new_string);
                    } else {
                        let match_offsets: Vec<usize> = current
                            .match_indices(hunk.old_string)
                            .map(|(idx, _)| idx)
                            .collect();
                        if match_offsets.is_empty() {
                            let hint =
                                nearest_snippet_hint(&current, hunk.old_string).unwrap_or_default();
                            return err_res(
                                format!("`old_string` not found in {path}{hint}"),
                                "Target snippet not found".into(),
                            );
                        }
                        if match_offsets.len() > 1 {
                            let line_nums: Vec<String> = match_offsets
                                .iter()
                                .take(10)
                                .map(|&off| {
                                    (current[..off].bytes().filter(|&b| b == b'\n').count() + 1)
                                        .to_string()
                                })
                                .collect();
                            let suffix = if match_offsets.len() > 10 {
                                format!(", ... ({} total)", match_offsets.len())
                            } else {
                                String::new()
                            };
                            return err_res(
                                format!(
                                    "`old_string` matched {} locations in {path} (lines {}{suffix}). Include more surrounding context to make the match unique, or set `replace_all: true`.",
                                    match_offsets.len(),
                                    line_nums.join(", ")
                                ),
                                "Ambiguous edit target".into(),
                            );
                        }
                        let pos = match_offsets[0];
                        let end = pos + hunk.old_string.len();
                        current = [&current[..pos], hunk.new_string, &current[end..]].concat();
                    }
                }
                (
                    before,
                    std::borrow::Cow::Owned(current),
                    FileOperation::Edit,
                    "Edited",
                    "Updated".to_owned(),
                )
            }
            Self::Patch(patch) => {
                let before = match previous {
                    Ok(text) => text,
                    Err(reason) => {
                        return err_res(
                            format!("Failed to read {path}: {reason}"),
                            "Read error".into(),
                        );
                    }
                };
                let patched = match apply_patch_text(&before, patch) {
                    Ok(out) => out,
                    Err(reason) => {
                        return err_res(
                            format!("Failed to apply patch to {path}: {reason}"),
                            "Patch failed".into(),
                        );
                    }
                };
                (
                    before,
                    std::borrow::Cow::Owned(patched),
                    FileOperation::Edit,
                    "Patched",
                    "Patched".to_owned(),
                )
            }
        };
        let (insertions, deletions, unified_diff) = compute_unified_diff(path, &before, &after);
        if let Err(reason) = write_workspace_file(root, &destination, after.as_bytes()) {
            return err_res(format!("Write failed: {reason}"), "Write failed".into());
        }
        ToolExecutionResult {
            summary: format!("{verb} {path} (+{insertions}/-{deletions})"),
            output: format!("{detail} {path} (+{insertions} -{deletions})\n{unified_diff}"),
            file_diff: Some(ToolFileDiff {
                operation,
                insertions,
                deletions,
                unified_diff,
            }),
            is_error: false,
        }
    }
}

pub struct ReadFileTool;

#[async_trait]
impl RuntimeTool for ReadFileTool {
    fn name(&self) -> &'static str {
        "Read"
    }
    fn description(&self) -> &'static str {
        "Read a text file with line numbers. Pass start_line and end_line to read targeted slices of large files."
    }
    fn is_read_only(&self) -> bool {
        true
    }
    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "file_path": { "type": "string", "description": "Path relative to workspace or absolute path" },
                "start_line": { "type": "integer", "description": "1-based inclusive start line" },
                "end_line": { "type": "integer", "description": "1-based inclusive end line" },
                "offset": { "type": "integer", "description": "1-based start line (alias for start_line)" },
                "limit": { "type": "integer", "description": "Maximum lines to read (default 200, max 1000)" }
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
        let Some(path) = file_argument(input) else {
            return err_res(
                "Missing required parameter `file_path`".into(),
                "Missing file_path".into(),
            );
        };
        let resolved = resolve_read_only_path(workspace_root, Path::new(path));
        let source = match resolved {
            Ok((source, _)) => source,
            Err(reason) => return err_res(reason.to_string(), "Path blocked".into()),
        };
        match tokio::fs::read_to_string(source).await {
            Err(reason) => {
                let rel = Path::new(path)
                    .strip_prefix(workspace_root)
                    .unwrap_or_else(|_| Path::new(path))
                    .display();
                err_res(
                    format!("Failed to read {rel}: {reason}"),
                    format!("Read failed: {rel} ({reason})"),
                )
            }
            Ok(data) => {
                let total_lines = data.lines().count();
                let (start_idx, _) = parse_start_and_size(input);
                let (lines, mut page) = numbered_page(&data, input);
                if total_lines > lines && lines > 0 {
                    let first = start_idx + 1;
                    let last = start_idx + lines;
                    page.push_str(&format!(
                        "\n[Showing lines {first}-{last} of {total_lines}. Use start_line/end_line to inspect further ranges.]"
                    ));
                    ok_res(
                        page,
                        format!("Read lines {first}-{last} of {total_lines} from {path}"),
                    )
                } else {
                    ok_res(page, format!("Read {lines} lines from {path}"))
                }
            }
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
        "Fast file path matching by glob pattern (prefer over Bash `find`)."
    }
    fn is_read_only(&self) -> bool {
        true
    }
    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "pattern": { "type": "string", "description": "Glob pattern such as `**/*.rs` or `src/**/*.swift`" },
                "path": { "type": "string", "description": "Optional directory to scope search (defaults to workspace root)" },
                "limit": { "type": "integer", "description": "Max matching paths to return (default 200, max 1000)" }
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
        let limit = input
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(200)
            .clamp(1, 1000) as usize;
        let glob = match GlobBuilder::new(pattern).build() {
            Ok(g) => g.compile_matcher(),
            Err(e) => {
                return err_res(format!("Invalid glob pattern: {e}"), "Invalid glob".into());
            }
        };
        let search_root = if let Some(sub) = input
            .get("path")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
        {
            match resolve_read_only_path(workspace_root, Path::new(sub)) {
                Ok((p, _)) => p,
                Err(reason) => return err_res(reason.to_string(), "Path blocked".into()),
            }
        } else {
            match std::fs::canonicalize(workspace_root) {
                Ok(p) => p,
                Err(e) => {
                    return err_res(format!("Invalid workspace: {e}"), "Workspace error".into());
                }
            }
        };
        let canon_ws =
            std::fs::canonicalize(workspace_root).unwrap_or_else(|_| workspace_root.to_path_buf());
        let matches: Vec<_> = workspace_files(workspace_root, &search_root)
            .filter_map(|entry| {
                let rel_to_search = entry.path().strip_prefix(&search_root).ok()?;
                if !glob.is_match(rel_to_search) {
                    return None;
                }
                let disp = entry
                    .path()
                    .strip_prefix(&canon_ws)
                    .unwrap_or(rel_to_search);
                Some(disp.to_string_lossy().replace('\\', "/"))
            })
            .take(limit)
            .collect();
        let count = matches.len();
        let output = bound_tool_output(&sanitize_terminal_text(&matches.join("\n")), 24 * 1024);
        ok_res(output, format!("{count} matching files"))
    }
}

pub struct EditFileTool;

#[async_trait]
impl RuntimeTool for EditFileTool {
    fn name(&self) -> &'static str {
        "Edit"
    }
    fn description(&self) -> &'static str {
        "Targeted string or multi-hunk replacement inside an existing workspace file (prefer over rewriting whole files or Bash sed/python)."
    }
    fn is_read_only(&self) -> bool {
        false
    }
    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "file_path": { "type": "string", "description": "Workspace file path to modify" },
                "old_string": { "type": "string", "description": "Exact snippet to replace" },
                "new_string": { "type": "string", "description": "Replacement snippet" },
                "replace_all": { "type": "boolean", "description": "Replace every occurrence instead of first match" },
                "edits": {
                    "type": "array",
                    "description": "Optional atomic batch of {old_string, new_string, replace_all?} replacements",
                    "items": {
                        "type": "object",
                        "properties": {
                            "old_string": { "type": "string" },
                            "new_string": { "type": "string" },
                            "replace_all": { "type": "boolean" }
                        },
                        "required": ["old_string", "new_string"]
                    }
                }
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
        match FileUpdate::parse(input, true) {
            Err(invalid) => invalid,
            Ok((path, update)) => update.apply(workspace_root, path).await,
        }
    }
}

pub struct ApplyPatchTool;

#[async_trait]
impl RuntimeTool for ApplyPatchTool {
    fn name(&self) -> &'static str {
        "ApplyPatch"
    }
    fn description(&self) -> &'static str {
        "Apply unified diff hunks (`@@ ... @@`) or `<<<<<<< SEARCH` / `>>>>>>> REPLACE` blocks to an existing workspace file."
    }
    fn is_read_only(&self) -> bool {
        false
    }
    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "file_path": { "type": "string", "description": "Workspace file path to patch" },
                "patch": { "type": "string", "description": "Unified diff hunks or SEARCH/REPLACE blocks" }
            },
            "required": ["file_path", "patch"]
        })
    }

    async fn execute(
        &self,
        workspace_root: &Path,
        input: &Value,
        _cancel: CancellationToken,
    ) -> ToolExecutionResult {
        match FileUpdate::parse_patch(input) {
            Err(invalid) => invalid,
            Ok((path, update)) => update.apply(workspace_root, path).await,
        }
    }
}

#[cfg(unix)]
struct ShellProcessGroup(i32);

#[cfg(unix)]
impl Drop for ShellProcessGroup {
    fn drop(&mut self) {
        // The child is spawned as leader of a new process group for this call.
        unsafe {
            libc::killpg(self.0, libc::SIGKILL);
        }
    }
}

const BASH_STREAM_MAX_BYTES: usize = 24 * 1024;

async fn drain_output(mut stream: impl tokio::io::AsyncRead + Unpin) -> std::io::Result<String> {
    use std::collections::VecDeque;
    use tokio::io::AsyncReadExt;

    let head_cap = BASH_STREAM_MAX_BYTES / 3;
    let tail_cap = BASH_STREAM_MAX_BYTES - head_cap;
    let mut head = Vec::with_capacity(head_cap.min(4096));
    let mut tail = VecDeque::new();
    let mut omitted: usize = 0;
    let mut buf = [0u8; 4096];

    loop {
        let n = stream.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        let mut slice = &buf[..n];
        if head.len() < head_cap {
            let take = slice.len().min(head_cap - head.len());
            head.extend_from_slice(&slice[..take]);
            slice = &slice[take..];
        }
        if !slice.is_empty() {
            if slice.len() >= tail_cap {
                omitted = omitted
                    .saturating_add(tail.len())
                    .saturating_add(slice.len() - tail_cap);
                tail.clear();
                tail.extend(&slice[slice.len() - tail_cap..]);
            } else {
                let overflow = (tail.len() + slice.len()).saturating_sub(tail_cap);
                if overflow > 0 {
                    tail.drain(..overflow);
                    omitted = omitted.saturating_add(overflow);
                }
                tail.extend(slice);
            }
        }
    }

    if omitted == 0 {
        head.extend(tail);
        return Ok(String::from_utf8_lossy(&head).into_owned());
    }

    let mut tail_bytes: Vec<u8> = tail.into_iter().collect();
    // Avoid splitting in the middle of a multi-byte UTF-8 sequence at the start of tail.
    let leading_cont = tail_bytes
        .iter()
        .take(3)
        .take_while(|&&b| (b & 0b1100_0000) == 0b1000_0000)
        .count();
    if leading_cont > 0 {
        tail_bytes.drain(..leading_cont);
        omitted = omitted.saturating_add(leading_cont);
    }

    let head_text = String::from_utf8_lossy(&head);
    let tail_text = String::from_utf8_lossy(&tail_bytes);
    Ok(format!(
        "{head_text}\n... [{omitted} bytes omitted from stream] ...\n{tail_text}"
    ))
}

fn format_bash_output(code: i32, stdout: &str, stderr: &str, seatbelt_confined: bool) -> String {
    let mut out = match (stdout.is_empty(), stderr.is_empty()) {
        (true, true) => format!("Exit code: {code}"),
        (false, true) => format!("{stdout}\nExit code: {code}"),
        (true, false) => format!("stderr:\n{stderr}\nExit code: {code}"),
        (false, false) => format!("{stdout}\nstderr:\n{stderr}\nExit code: {code}"),
    };
    if seatbelt_confined && code != 0 {
        let lower = stderr.to_ascii_lowercase();
        if lower.contains("operation not permitted")
            || lower.contains("eperm")
            || lower.contains("erofs")
            || lower.contains("read-only file system")
        {
            out.push_str("\nNote: Command ran inside the macOS Seatbelt sandbox (writes are restricted to the workspace root and outbound network access is disabled).");
        }
    }
    out
}

pub fn resolve_safe_cwd(workspace_root: &Path) -> PathBuf {
    if let Ok(canon) = std::fs::canonicalize(workspace_root)
        && canon.is_dir()
    {
        return canon;
    }
    std::fs::canonicalize("/tmp").unwrap_or_else(|_| PathBuf::from("/tmp"))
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

        if let Some(reason) = soteria_security::approval::host_shell_denial(command) {
            return err_res(reason.into(), "Denied by policy".into());
        }
        let safe_cwd = resolve_safe_cwd(workspace_root);
        let mut cmd = match sandboxed_command_async(
            &safe_cwd,
            "/bin/sh",
            &["-c", command],
            soteria_security::sandbox::WorkspaceAccess::Writable,
        ) {
            Ok(cmd) => cmd,
            Err(err) => return err_res(err.to_string(), "Sandbox unavailable".into()),
        };
        cmd.env_clear()
            .envs(soteria_security::child_env::child_environment())
            .current_dir(&safe_cwd)
            .env("PWD", &safe_cwd);
        cmd.kill_on_drop(true);

        cmd.stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        #[cfg(unix)]
        cmd.process_group(0);
        let mut child = match cmd.spawn() {
            Ok(child) => child,
            Err(err) => {
                return err_res(
                    format!("Confined shell could not start: {err}"),
                    "Sandbox unavailable".into(),
                );
            }
        };
        #[cfg(unix)]
        let group = ShellProcessGroup(child.id().expect("spawned child") as i32);
        let stdout = child.stdout.take().expect("piped stdout");
        let stderr = child.stderr.take().expect("piped stderr");
        let wait = async {
            let status = child.wait().await;
            #[cfg(unix)]
            drop(group);
            status
        };
        let result = tokio::select! {
            biased;
            _ = cancel.cancelled() => return err_res("Shell execution cancelled".into(), "Cancelled".into()),
            _ = tokio::time::sleep(std::time::Duration::from_secs(120)) => return err_res("Shell exceeded its 120 second deadline".into(), "Timed out".into()),
            result = async { tokio::try_join!(wait, drain_output(stdout), drain_output(stderr)) } => result,
        };
        match result {
            Ok((status, stdout, stderr)) => {
                let code = status.code().unwrap_or(-1);
                let output = format_bash_output(code, &stdout, &stderr, cfg!(target_os = "macos"));
                ToolExecutionResult {
                    output: sanitize_terminal_text(&redact_secrets(&output)),
                    is_error: !status.success(),
                    summary: format!("Exit {code}"),
                    file_diff: None,
                }
            }
            Err(err) => err_res(format!("Shell failed: {err}"), "Shell failed".into()),
        }
    }
}

/// Commit through the resolved parent directory. A swapped symlink cannot redirect
/// the operation and an existing hard link is replaced without changing other links.
#[cfg(unix)]
fn write_workspace_file(root: &Path, path: &Path, content: &[u8]) -> std::io::Result<()> {
    use rustix::fs::{AtFlags, Mode, OFlags, mkdirat, open, openat, renameat, unlinkat};
    use std::io::Write;
    let root = root.canonicalize()?;
    let relative = path.strip_prefix(&root).map_err(std::io::Error::other)?;
    let name = relative
        .file_name()
        .ok_or_else(|| std::io::Error::other("Expected file name"))?;
    let dirs = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC | OFlags::NOFOLLOW;
    let mut dir = open(&root, dirs, Mode::empty())?;
    for component in relative.parent().into_iter().flat_map(Path::components) {
        let std::path::Component::Normal(child) = component else {
            return Err(std::io::Error::other("Expected resolved directory"));
        };
        dir = match openat(&dir, child, dirs, Mode::empty()) {
            Err(rustix::io::Errno::NOENT) => {
                match mkdirat(&dir, child, Mode::from_raw_mode(0o755)) {
                    Ok(()) | Err(rustix::io::Errno::EXIST) => {}
                    Err(err) => return Err(err.into()),
                }
                openat(&dir, child, dirs, Mode::empty())?
            }
            result => result?,
        };
    }
    let mode = match rustix::fs::statat(&dir, name, AtFlags::SYMLINK_NOFOLLOW) {
        Ok(st)
            if rustix::fs::FileType::from_raw_mode(st.st_mode)
                == rustix::fs::FileType::RegularFile =>
        {
            Some(st.st_mode & 0o777)
        }
        Ok(_) => return Err(std::io::Error::other("Expected regular file")),
        Err(rustix::io::Errno::NOENT) => None,
        Err(err) => return Err(err.into()),
    };
    let temp = format!(".soteria-write-{}", uuid::Uuid::new_v4());
    let fd = openat(
        &dir,
        temp.as_str(),
        OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC,
        Mode::from_raw_mode(0o600),
    )?;
    let mut file = std::fs::File::from(fd);
    let result = (|| {
        file.write_all(content)?;
        if let Some(mode) = mode {
            rustix::fs::fchmod(&file, Mode::from_raw_mode(mode))?;
        }
        renameat(&dir, temp.as_str(), &dir, name)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = unlinkat(&dir, temp.as_str(), AtFlags::empty());
    }
    result
}

#[cfg(not(unix))]
fn write_workspace_file(root: &Path, path: &Path, content: &[u8]) -> std::io::Result<()> {
    let resolved = ensure_contained_path(root, path).map_err(std::io::Error::other)?;
    if let Some(parent) = resolved.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(resolved, content)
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
        match FileUpdate::parse(input, false) {
            Err(invalid) => invalid,
            Ok((path, update)) => update.apply(workspace_root, path).await,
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
        "Fast regex code search across files with line numbers (prefer over Bash `grep`/`rg`)."
    }
    fn is_read_only(&self) -> bool {
        true
    }
    fn input_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "pattern": { "type": "string", "description": "Regular expression pattern to search for" },
                "path": { "type": "string", "description": "Optional file or directory path to scope search" },
                "glob": { "type": "string", "description": "Optional file glob filter such as `*.rs` or `**/*.swift`" },
                "case_insensitive": { "type": "boolean", "description": "Case-insensitive regex matching" },
                "limit": { "type": "integer", "description": "Maximum matching lines to return (default 100, max 500)" }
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
        let ci = input
            .get("case_insensitive")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let limit = input
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(100)
            .clamp(1, 500) as usize;
        let re = match regex::RegexBuilder::new(pat).case_insensitive(ci).build() {
            Ok(r) => r,
            Err(e) => {
                return err_res(format!("Invalid regex: {e}"), "Invalid regex".into());
            }
        };
        let glob_filter = match input
            .get("glob")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
        {
            Some(g) => match GlobBuilder::new(g).build() {
                Ok(compiled) => Some(compiled.compile_matcher()),
                Err(e) => {
                    return err_res(format!("Invalid glob filter: {e}"), "Invalid glob".into());
                }
            },
            None => None,
        };
        let canon_ws =
            std::fs::canonicalize(workspace_root).unwrap_or_else(|_| workspace_root.to_path_buf());
        let search_target = if let Some(sub) = input
            .get("path")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
        {
            match resolve_read_only_path(workspace_root, Path::new(sub)) {
                Ok((p, _)) => p,
                Err(reason) => return err_res(reason.to_string(), "Path blocked".into()),
            }
        } else {
            canon_ws.clone()
        };

        let mut hits = Vec::new();
        if search_target.is_file() {
            if let Ok(text) = std::fs::read_to_string(&search_target) {
                let rel = search_target
                    .strip_prefix(&canon_ws)
                    .unwrap_or(&search_target)
                    .to_string_lossy()
                    .to_string();
                for (idx, line) in text.lines().enumerate() {
                    if re.is_match(line) {
                        hits.push(format!("{rel}:{}: {}", idx + 1, line.trim()));
                        if hits.len() >= limit {
                            break;
                        }
                    }
                }
            }
        } else {
            for entry in workspace_files(workspace_root, &search_target) {
                if entry.metadata().is_ok_and(|m| m.len() > 512 * 1024) {
                    continue;
                }
                if let Some(ref matcher) = glob_filter {
                    let rel_search = entry
                        .path()
                        .strip_prefix(&search_target)
                        .unwrap_or(entry.path());
                    let file_name = entry.path().file_name().map(Path::new);
                    if !matcher.is_match(rel_search)
                        && !file_name.is_some_and(|n| matcher.is_match(n))
                    {
                        continue;
                    }
                }
                let Ok(text) = std::fs::read_to_string(entry.path()) else {
                    continue;
                };
                let rel = entry
                    .path()
                    .strip_prefix(&canon_ws)
                    .or_else(|_| entry.path().strip_prefix(workspace_root))
                    .unwrap_or(entry.path())
                    .to_string_lossy()
                    .to_string();
                for (idx, line) in text.lines().enumerate() {
                    if re.is_match(line) {
                        hits.push(format!("{rel}:{}: {}", idx + 1, line.trim()));
                        if hits.len() >= limit {
                            break;
                        }
                    }
                }
                if hits.len() >= limit {
                    break;
                }
            }
        }
        let count = hits.len();
        let output = bound_tool_output(&sanitize_terminal_text(&hits.join("\n")), 24 * 1024);
        ok_res(output, format!("{count} matches"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn enforces_outside_workspace_write_and_credential_denials() {
        let base = std::env::temp_dir().join(format!("soteria-tools-sec-{}", uuid::Uuid::new_v4()));
        let ws = base.join("ws");
        let outside = base.join("outside.txt");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&ws).unwrap();
        std::fs::write(&outside, "safe-read-content").unwrap();

        // Direct Write & Edit outside workspace fail containment
        let w = WriteFileTool
            .execute(
                &ws,
                &json!({"file_path": outside.to_string_lossy(), "content": "hacked"}),
                CancellationToken::new(),
            )
            .await;
        assert!(w.is_error);
        let ed = EditFileTool
            .execute(
                &ws,
                &json!({"file_path": outside.to_string_lossy(), "old_string": "safe", "new_string": "evil"}),
                CancellationToken::new(),
            )
            .await;
        assert!(ed.is_error);
        assert_eq!(
            std::fs::read_to_string(&outside).unwrap(),
            "safe-read-content"
        );

        // Bash write outside workspace fails under macOS Seatbelt
        #[cfg(target_os = "macos")]
        if Path::new("/usr/bin/sandbox-exec").is_file() {
            let cmd_str = format!("echo evil > {}", outside.display());
            let b = BashTool
                .execute(&ws, &json!({"command": cmd_str}), CancellationToken::new())
                .await;
            assert!(
                b.is_error,
                "Seatbelt must reject outside write: {}",
                b.output
            );
            assert_eq!(
                std::fs::read_to_string(&outside).unwrap(),
                "safe-read-content"
            );
        }

        // Read on safe non-credential outside file works read-only (policy gates via NeedsApproval in session)
        let r = ReadFileTool
            .execute(
                &ws,
                &json!({"file_path": outside.to_string_lossy()}),
                CancellationToken::new(),
            )
            .await;
        assert!(!r.is_error);
        assert!(r.output.contains("safe-read-content"));

        // Read on credential file fails strictly even with Read tool
        let cred = base.join("id_ed25519");
        std::fs::write(&cred, "PRIVATE KEY").unwrap();
        let cr = ReadFileTool
            .execute(
                &ws,
                &json!({"file_path": cred.to_string_lossy()}),
                CancellationToken::new(),
            )
            .await;
        assert!(cr.is_error);

        let _ = std::fs::remove_dir_all(&base);
    }
}

#[cfg(test)]
mod batch_regression {
    use super::*;
    #[test]
    fn canonical_path_wins_even_if_invalid() {
        let v = json!({"path":"spare","file_path":null});
        assert_eq!(ReadFileTool.target_path(&v), None);
        assert!(FileUpdate::parse(&v, true).is_err());
        assert_eq!(
            file_argument(&json!({"path":"a","file_path":"b"})),
            Some("b")
        );
    }
    #[test]
    fn read_pages_keep_numbers_and_unicode() {
        let (count, page) = numbered_page("a\r\nβ\nc", &json!({"offset":2,"limit":0}));
        assert_eq!((count, page), (1, "   2 | β".into()));
        assert_eq!(
            numbered_page(&"x\n".repeat(1100), &json!({"limit":3000})).0,
            1000
        );
        assert_eq!(numbered_page("x", &json!({"offset":u64::MAX})).0, 0);
    }
    #[tokio::test]
    async fn invalid_edits_are_atomic_and_duplicates_require_replace_all() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir(&dir).unwrap();
        let file = dir.join("a.txt");
        std::fs::write(&file, "abc abc").unwrap();
        for args in [
            json!({"path":"a.txt","old_string":"abc"}),
            json!({"path":"a.txt","old_string":"xyz","new_string":"β"}),
            json!({"path":"a.txt","old_string":"abc","new_string":"β"}),
        ] {
            assert!(
                EditFileTool
                    .execute(&dir, &args, CancellationToken::new())
                    .await
                    .is_error
            );
            assert_eq!(std::fs::read_to_string(&file).unwrap(), "abc abc");
        }
        let args = json!({"path":"a.txt","old_string":"abc","new_string":"β","replace_all":true});
        let result = EditFileTool
            .execute(&dir, &args, CancellationToken::new())
            .await;
        assert!(result.file_diff.is_some());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "β β");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn start_end_pagination_multi_hunk_edit_and_apply_patch_work() {
        let dir =
            std::env::temp_dir().join(format!("soteria-tools-modern-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("sample.rs");
        std::fs::write(&file, "line1\nline2\nline3\nline4\nline5\n").unwrap();

        let page = ReadFileTool
            .execute(
                &dir,
                &json!({"file_path": "sample.rs", "start_line": 2, "end_line": 4}),
                CancellationToken::new(),
            )
            .await;
        assert!(!page.is_error);
        assert!(page.output.contains("   2 | line2"));
        assert!(page.output.contains("   4 | line4"));
        assert!(!page.output.contains("   1 | line1"));
        assert!(page.output.contains("[Showing lines 2-4 of 5"));

        let multi = EditFileTool
            .execute(
                &dir,
                &json!({
                    "file_path": "sample.rs",
                    "edits": [
                        {"old_string": "line2", "new_string": "two"},
                        {"old_string": "line4", "new_string": "four"}
                    ]
                }),
                CancellationToken::new(),
            )
            .await;
        assert!(!multi.is_error, "{}", multi.output);
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "line1\ntwo\nline3\nfour\nline5\n"
        );

        let patched = ApplyPatchTool
            .execute(
                &dir,
                &json!({
                    "file_path": "sample.rs",
                    "patch": "@@ -2,3 +2,3 @@\n two\n-line3\n+three\n four"
                }),
                CancellationToken::new(),
            )
            .await;
        assert!(!patched.is_error, "{}", patched.output);
        assert!(patched.file_diff.is_some());
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "line1\ntwo\nthree\nfour\nline5\n"
        );

        let reg = ToolRegistry::default_cp1();
        assert_eq!(reg.get("read_file").unwrap().name(), "Read");
        assert_eq!(reg.get("edit_file").unwrap().name(), "Edit");
        assert_eq!(reg.get("apply_patch").unwrap().name(), "ApplyPatch");
        assert_eq!(reg.get("rg").unwrap().name(), "Grep");

        let grep_res = GrepTool
            .execute(
                &dir,
                &json!({"pattern": "THREE", "glob": "*.rs", "case_insensitive": true}),
                CancellationToken::new(),
            )
            .await;
        assert!(!grep_res.is_error);
        assert!(grep_res.output.contains("sample.rs:3: three"));

        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn bash_drain_output_preserves_head_and_tail_and_exit_code_and_seatbelt_hint() {
        let mut payload = String::from("HEAD_START_MARKER\n");
        for i in 0..4000 {
            payload.push_str(&format!("middle filler line {i:04} 0123456789abcdef\n"));
        }
        payload.push_str("FINAL_COMPILER_ERROR: cannot find value `foo` in this scope\n");

        let drained = drain_output(std::io::Cursor::new(payload.as_bytes()))
            .await
            .unwrap();
        assert!(drained.contains("HEAD_START_MARKER"));
        assert!(drained.contains("FINAL_COMPILER_ERROR: cannot find value `foo` in this scope"));
        assert!(drained.contains("bytes omitted from stream"));

        let out_ok = format_bash_output(0, "hello world", "", true);
        assert!(out_ok.contains("hello world"));
        assert!(out_ok.contains("Exit code: 0"));
        assert!(!out_ok.contains("Seatbelt sandbox"));

        let out_eperm =
            format_bash_output(1, "", "touch: /etc/test: Operation not permitted", true);
        assert!(out_eperm.contains("Exit code: 1"));
        assert!(out_eperm.contains("macOS Seatbelt sandbox"));
    }

    #[tokio::test]
    async fn edit_rejects_ambiguous_duplicate_and_hints_nearest_lines_when_not_found() {
        let dir =
            std::env::temp_dir().join(format!("soteria-edit-hardening-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("dup.rs");
        std::fs::write(
            &file,
            "fn alpha() {\n    let x = 1;\n}\nfn beta() {\n    let x = 1;\n}\n",
        )
        .unwrap();

        // Ambiguous match without replace_all must fail with line numbers instead of silently editing the first match.
        let dup = EditFileTool
            .execute(
                &dir,
                &json!({
                    "file_path": "dup.rs",
                    "old_string": "let x = 1;",
                    "new_string": "let x = 2;"
                }),
                CancellationToken::new(),
            )
            .await;
        assert!(dup.is_error);
        assert!(dup.output.contains("matched 2 locations"), "{}", dup.output);
        assert!(dup.output.contains("lines 2, 5"), "{}", dup.output);
        assert!(dup.output.contains("replace_all: true"), "{}", dup.output);
        // File must remain untouched.
        assert_eq!(
            std::fs::read_to_string(&file)
                .unwrap()
                .matches("let x = 1;")
                .count(),
            2
        );

        // Not-found old_string must return nearest matching lines hint.
        let miss = EditFileTool
            .execute(
                &dir,
                &json!({
                    "file_path": "dup.rs",
                    "old_string": "fn beta() {\n    let x = 999;\n}",
                    "new_string": "fn beta() {\n    let x = 2;\n}"
                }),
                CancellationToken::new(),
            )
            .await;
        assert!(miss.is_error);
        assert!(
            miss.output.contains("Nearest matching lines in file:"),
            "{}",
            miss.output
        );
        assert!(miss.output.contains("fn beta()"), "{}", miss.output);

        // ApplyPatch SEARCH block miss must also include nearest lines hint.
        let patch_miss = ApplyPatchTool
            .execute(
                &dir,
                &json!({
                    "file_path": "dup.rs",
                    "patch": "<<<<<<< SEARCH\nfn alpha() {\n    let x = 42;\n}\n=======\nfn alpha() {}\n>>>>>>> REPLACE"
                }),
                CancellationToken::new(),
            )
            .await;
        assert!(patch_miss.is_error);
        assert!(
            patch_miss
                .output
                .contains("Nearest matching lines in file:"),
            "{}",
            patch_miss.output
        );
        assert!(
            patch_miss.output.contains("fn alpha()"),
            "{}",
            patch_miss.output
        );

        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn glob_skips_heavy_non_source_dirs_and_read_error_includes_path() {
        let dir = std::env::temp_dir().join(format!("soteria-glob-skip-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::create_dir_all(dir.join(".git/objects")).unwrap();
        std::fs::create_dir_all(dir.join("target/debug")).unwrap();
        std::fs::create_dir_all(dir.join(".build/checkouts")).unwrap();
        std::fs::create_dir_all(dir.join("node_modules/pkg")).unwrap();
        std::fs::write(dir.join("src/main.rs"), "fn main() {}").unwrap();
        std::fs::write(dir.join(".git/objects/a.rs"), "").unwrap();
        std::fs::write(dir.join("target/debug/b.rs"), "").unwrap();
        std::fs::write(dir.join(".build/checkouts/c.rs"), "").unwrap();
        std::fs::write(dir.join("node_modules/pkg/d.rs"), "").unwrap();

        let res = GlobTool
            .execute(
                &dir,
                &json!({ "pattern": "**/*.rs" }),
                CancellationToken::new(),
            )
            .await;
        assert!(!res.is_error);
        assert!(res.output.contains("src/main.rs"), "output: {}", res.output);
        assert!(!res.output.contains(".git/"), "output: {}", res.output);
        assert!(!res.output.contains("target/"), "output: {}", res.output);
        assert!(!res.output.contains(".build/"), "output: {}", res.output);
        assert!(
            !res.output.contains("node_modules/"),
            "output: {}",
            res.output
        );

        let missing_res = ReadFileTool
            .execute(
                &dir,
                &json!({ "file_path": "src/does_not_exist.rs" }),
                CancellationToken::new(),
            )
            .await;
        assert!(missing_res.is_error);
        assert!(
            missing_res.summary.contains("src/does_not_exist.rs"),
            "Read failed summary should include relative path: {}",
            missing_res.summary
        );

        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn bash_in_soteria_scratch_avoids_getcwd_eperm_and_blocks_parent_secrets() {
        let base = std::env::temp_dir().join(format!("soteria-sb-{}", uuid::Uuid::new_v4()));
        let dot_soteria = base.join(".soteria");
        let scratch = dot_soteria.join("scratch");
        let secret = dot_soteria.join("secret.txt");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&scratch).unwrap();
        std::fs::write(&secret, "TOP_SECRET_VALUE").unwrap();

        let safe_cwd = resolve_safe_cwd(&scratch);
        let profile = soteria_security::sandbox::build_macos_seatbelt_profile_with_denies(
            Some(&safe_cwd),
            false,
            &[std::fs::canonicalize(&dot_soteria).unwrap()],
        );
        let mut cmd = std::process::Command::new("/usr/bin/sandbox-exec");
        cmd.arg("-p")
            .arg(&profile)
            .arg("/bin/sh")
            .arg("-c")
            .arg("pwd")
            .env_clear()
            .envs(soteria_security::child_env::child_environment())
            .current_dir(&safe_cwd)
            .env("PWD", &safe_cwd);
        let ok_out = cmd.output().unwrap();
        let ok_err = String::from_utf8_lossy(&ok_out.stderr);
        let ok_stdout = String::from_utf8_lossy(&ok_out.stdout);
        assert!(ok_out.status.success(), "stderr: {ok_err}");
        assert!(
            !ok_err.contains("getcwd") && !ok_err.contains("Operation not permitted"),
            "unexpected getcwd stderr: {ok_err}"
        );
        assert!(
            ok_stdout.trim().ends_with(".soteria/scratch"),
            "stdout: {ok_stdout}"
        );

        // Sibling credential file in .soteria must remain strictly unreadable.
        let mut deny_cmd = std::process::Command::new("/usr/bin/sandbox-exec");
        deny_cmd
            .arg("-p")
            .arg(&profile)
            .arg("/bin/sh")
            .arg("-c")
            .arg(format!("cat {}", secret.display()))
            .env_clear()
            .envs(soteria_security::child_env::child_environment())
            .current_dir(&safe_cwd)
            .env("PWD", &safe_cwd);
        let deny_out = deny_cmd.output().unwrap();
        assert!(
            !deny_out.status.success(),
            "sibling secret must stay denied"
        );
        assert!(!String::from_utf8_lossy(&deny_out.stdout).contains("TOP_SECRET_VALUE"));

        // Nonexistent workspace falls back safely to canonical /tmp.
        let missing = base.join("missing-dir");
        let fallback = resolve_safe_cwd(&missing);
        assert!(fallback.is_dir());
        assert!(fallback.ends_with("tmp"));

        let _ = std::fs::remove_dir_all(&base);
    }
}
