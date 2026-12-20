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
        file_argument(input).map(PathBuf::from)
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

// A present but malformed canonical path must not silently select another target.
fn file_argument(input: &Value) -> Option<&str> {
    match input.get("file_path") {
        Some(path) => path.as_str(),
        None => input.get("path")?.as_str(),
    }
}

fn numbered_page(text: &str, options: &Value) -> (usize, String) {
    use std::fmt::Write;
    let start = options["offset"].as_u64().unwrap_or(1).saturating_sub(1) as usize;
    let size = options["limit"].as_u64().unwrap_or(200).clamp(1, 1000) as usize;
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

fn workspace_files<'a>(
    workspace: &'a Path,
    root: &'a Path,
) -> impl Iterator<Item = ignore::DirEntry> + 'a {
    WalkBuilder::new(root)
        .hidden(false)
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

enum FileUpdate<'a> {
    Replace(&'a str, &'a str),
    Write(&'a str),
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
            Self::Replace(field("old_string")?, field("new_string")?)
        } else {
            Self::Write(field("content")?)
        };
        Ok((path, change))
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
            Self::Replace(needle, replacement) => {
                let before = match previous {
                    Ok(text) => text,
                    Err(reason) => {
                        return err_res(
                            format!("Failed to read {path}: {reason}"),
                            "Read error".into(),
                        );
                    }
                };
                let Some((left, right)) = before.split_once(needle) else {
                    return err_res(
                        format!("`old_string` not found in {path}"),
                        "Target snippet not found".into(),
                    );
                };
                let body = std::borrow::Cow::Owned([left, replacement, right].concat());
                (
                    before,
                    body,
                    FileOperation::Edit,
                    "Edited",
                    "Updated".to_owned(),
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
            Err(reason) => err_res(
                format!("Failed to read {path}: {reason}"),
                format!("Read failed: {reason}"),
            ),
            Ok(data) => {
                let (lines, page) = numbered_page(&data, input);
                ok_res(page, format!("Read {lines} lines from {path}"))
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
        let matches: Vec<_> = workspace_files(workspace_root, &canon_root)
            .filter_map(|entry| {
                let local = entry.path().strip_prefix(&canon_root).ok()?;
                glob.is_match(local).then(|| local.display().to_string())
            })
            .take(200)
            .collect();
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
        match FileUpdate::parse(input, true) {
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

async fn drain_output(mut stream: impl tokio::io::AsyncRead + Unpin) -> std::io::Result<String> {
    use tokio::io::AsyncReadExt;
    let mut kept = Vec::new();
    let mut buf = [0; 4096];
    let mut truncated = false;
    loop {
        let n = stream.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        let keep = n.min((24 * 1024usize).saturating_sub(kept.len()));
        kept.extend_from_slice(&buf[..keep]);
        truncated |= keep < n;
    }
    let mut text = String::from_utf8_lossy(&kept).into_owned();
    if truncated {
        text.push_str("\n[output truncated]");
    }
    Ok(text)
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
        let mut cmd = match sandboxed_command_async(
            workspace_root,
            "/bin/sh",
            &["-c", command],
            soteria_security::sandbox::WorkspaceAccess::Writable,
        ) {
            Ok(cmd) => cmd,
            Err(err) => return err_res(err.to_string(), "Sandbox unavailable".into()),
        };
        cmd.env_clear()
            .envs(soteria_security::child_env::child_environment())
            .current_dir(workspace_root);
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
                let output = match (stdout.is_empty(), stderr.is_empty()) {
                    (true, true) => format!("(exit {code})"),
                    (_, true) => stdout,
                    (true, _) => format!("stderr:\n{stderr}"),
                    _ => format!("{stdout}\nstderr:\n{stderr}"),
                };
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
        let canon_root =
            std::fs::canonicalize(workspace_root).unwrap_or_else(|_| workspace_root.to_path_buf());
        let mut hits = Vec::new();
        for entry in workspace_files(workspace_root, &canon_root) {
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
    async fn invalid_edits_are_atomic_and_only_first_match_changes() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir(&dir).unwrap();
        let file = dir.join("a.txt");
        std::fs::write(&file, "abc abc").unwrap();
        for args in [
            json!({"path":"a.txt","old_string":"abc"}),
            json!({"path":"a.txt","old_string":"xyz","new_string":"β"}),
        ] {
            assert!(
                EditFileTool
                    .execute(&dir, &args, CancellationToken::new())
                    .await
                    .is_error
            );
            assert_eq!(std::fs::read_to_string(&file).unwrap(), "abc abc");
        }
        let args = json!({"path":"a.txt","old_string":"abc","new_string":"β"});
        let result = EditFileTool
            .execute(&dir, &args, CancellationToken::new())
            .await;
        assert!(result.file_diff.is_some());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "β abc");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
