use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffScope {
    Agent,
    Uncommitted,
    Branch,
}

impl DiffScope {
    pub fn parse(raw: Option<&str>) -> Self {
        match raw.map(str::trim).unwrap_or("uncommitted") {
            "agent" => Self::Agent,
            "branch" => Self::Branch,
            _ => Self::Uncommitted,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Agent => "agent",
            Self::Uncommitted => "uncommitted",
            Self::Branch => "branch",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WorkspaceDiffSummary {
    pub is_git: bool,
    pub added: usize,
    pub removed: usize,
    pub changed_files: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffLine {
    pub kind: String,
    pub old_line: Option<u32>,
    pub new_line: Option<u32>,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffHunk {
    pub header: String,
    pub lines: Vec<DiffLine>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffFileEntry {
    pub path: String,
    pub status: String,
    pub added: usize,
    pub removed: usize,
    pub hunks: Vec<DiffHunk>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceDiffReport {
    pub is_git: bool,
    pub root: String,
    pub branch: Option<String>,
    pub base_branch: Option<String>,
    pub scope: String,
    pub total_added: usize,
    pub total_removed: usize,
    pub file_count: usize,
    pub untracked_count: usize,
    pub truncated: bool,
    pub files: Vec<DiffFileEntry>,
}

fn is_root_or_home(path: &Path) -> bool {
    if path == Path::new("/") {
        return true;
    }
    if let Some(home) = std::env::var_os("HOME")
        && path == Path::new(&home)
    {
        return true;
    }
    false
}

fn git_stdout(repo: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn resolve_repo_root(path: &Path) -> Option<PathBuf> {
    if !path.is_dir() || is_root_or_home(path) {
        return None;
    }
    let out = git_stdout(path, &["rev-parse", "--show-toplevel"])?;
    let trimmed = out.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(PathBuf::from(trimmed))
}

fn has_head_commit(repo: &Path) -> bool {
    Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["rev-parse", "--verify", "HEAD"])
        .output()
        .is_ok_and(|o| o.status.success())
}

fn resolve_base_branch(repo: &Path) -> Option<(String, String)> {
    for candidate in ["origin/main", "main", "origin/master", "master"] {
        if let Some(base) = git_stdout(repo, &["merge-base", "HEAD", candidate]) {
            let sha = base.trim();
            if !sha.is_empty() {
                return Some((candidate.to_string(), sha.to_string()));
            }
        }
    }
    None
}

fn parse_numstat(text: &str) -> BTreeMap<String, (usize, usize)> {
    let mut map = BTreeMap::new();
    for line in text.lines() {
        let mut parts = line.splitn(3, '\t');
        let (Some(a), Some(r), Some(p)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        let added = a.parse::<usize>().unwrap_or(0);
        let removed = r.parse::<usize>().unwrap_or(0);
        map.insert(p.to_string(), (added, removed));
    }
    map
}

fn parse_name_status(text: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for line in text.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() >= 2 {
            let code = parts[0].chars().next().unwrap_or('M').to_string();
            let path = parts.last().copied().unwrap_or("").to_string();
            if !path.is_empty() {
                map.insert(path, code);
            }
        }
    }
    map
}

fn parse_hunk_header(line: &str) -> (u32, u32) {
    // @@ -old_start,old_len +new_start,new_len @@
    let mut old_start = 1u32;
    let mut new_start = 1u32;
    for tok in line.split_whitespace() {
        if let Some(rest) = tok.strip_prefix('-') {
            let num = rest.split(',').next().unwrap_or("1");
            old_start = num.parse::<u32>().unwrap_or(1);
        } else if let Some(rest) = tok.strip_prefix('+') {
            let num = rest.split(',').next().unwrap_or("1");
            new_start = num.parse::<u32>().unwrap_or(1);
        }
    }
    (old_start, new_start)
}

fn parse_unified_diff(raw: &str, max_lines: usize) -> (BTreeMap<String, Vec<DiffHunk>>, bool) {
    let mut by_file: BTreeMap<String, Vec<DiffHunk>> = BTreeMap::new();
    let mut current_file: Option<String> = None;
    let mut current_hunk: Option<DiffHunk> = None;
    let mut old_line = 0u32;
    let mut new_line = 0u32;
    let mut line_budget = max_lines;
    let mut truncated = false;

    let flush_hunk = |file: &Option<String>,
                      hunk: &mut Option<DiffHunk>,
                      out: &mut BTreeMap<String, Vec<DiffHunk>>| {
        if let (Some(f), Some(h)) = (file, hunk.take()) {
            out.entry(f.clone()).or_default().push(h);
        }
    };

    for line in raw.lines() {
        if line.starts_with("diff --git ") {
            flush_hunk(&current_file, &mut current_hunk, &mut by_file);
            current_file = line
                .split(" b/")
                .nth(1)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            continue;
        }
        if line.starts_with("+++ ") {
            if let Some(p) = line.strip_prefix("+++ b/") {
                current_file = Some(p.to_string());
            }
            continue;
        }
        if line.starts_with("--- ")
            || line.starts_with("index ")
            || line.starts_with("new file mode")
            || line.starts_with("deleted file mode")
            || line.starts_with("similarity index")
            || line.starts_with("rename from")
            || line.starts_with("rename to")
            || line.starts_with("Binary files")
        {
            continue;
        }
        if line.starts_with("@@ ") {
            flush_hunk(&current_file, &mut current_hunk, &mut by_file);
            let (o, n) = parse_hunk_header(line);
            old_line = o;
            new_line = n;
            current_hunk = Some(DiffHunk {
                header: line.to_string(),
                lines: Vec::new(),
            });
            continue;
        }

        if let Some(hunk) = current_hunk.as_mut() {
            if line_budget == 0 {
                truncated = true;
                break;
            }
            if let Some(rest) = line.strip_prefix('+') {
                hunk.lines.push(DiffLine {
                    kind: "add".to_string(),
                    old_line: None,
                    new_line: Some(new_line),
                    text: rest.to_string(),
                });
                new_line += 1;
                line_budget -= 1;
            } else if let Some(rest) = line.strip_prefix('-') {
                hunk.lines.push(DiffLine {
                    kind: "del".to_string(),
                    old_line: Some(old_line),
                    new_line: None,
                    text: rest.to_string(),
                });
                old_line += 1;
                line_budget -= 1;
            } else if let Some(rest) = line.strip_prefix(' ') {
                hunk.lines.push(DiffLine {
                    kind: "ctx".to_string(),
                    old_line: Some(old_line),
                    new_line: Some(new_line),
                    text: rest.to_string(),
                });
                old_line += 1;
                new_line += 1;
                line_budget -= 1;
            }
        }
    }
    flush_hunk(&current_file, &mut current_hunk, &mut by_file);
    (by_file, truncated)
}

/// Shared size limit so `workspace.list` and `workspace.diff` always agree on untracked files.
const MAX_UNTRACKED_TEXT_BYTES: u64 = 256 * 1024;

/// Fast working-tree diff line count summary used in project sidebars/headers.
pub fn compute_workspace_summary(workspace_root: &Path) -> WorkspaceDiffSummary {
    let Some(repo) = resolve_repo_root(workspace_root) else {
        return WorkspaceDiffSummary::default();
    };
    let numstat_raw = if has_head_commit(&repo) {
        git_stdout(&repo, &["diff", "HEAD", "--numstat"]).unwrap_or_default()
    } else {
        git_stdout(&repo, &["diff", "--cached", "--numstat"]).unwrap_or_default()
    };
    let stats = parse_numstat(&numstat_raw);
    let mut added: usize = stats.values().map(|v| v.0).sum();
    let removed: usize = stats.values().map(|v| v.1).sum();
    let mut changed_files = stats.len();

    if let Some(untracked) = git_stdout(&repo, &["ls-files", "--others", "--exclude-standard"]) {
        for rel in untracked.lines().take(50) {
            let trimmed = rel.trim();
            if trimmed.is_empty() {
                continue;
            }
            changed_files += 1;
            let full = repo.join(trimmed);
            if let Ok(meta) = std::fs::metadata(&full)
                && meta.len() <= MAX_UNTRACKED_TEXT_BYTES
                && let Ok(text) = std::fs::read_to_string(&full)
            {
                added += text.lines().count();
            }
        }
    }

    WorkspaceDiffSummary {
        is_git: true,
        added,
        removed,
        changed_files,
    }
}

/// Full structured git diff report (`uncommitted` or `branch`) for the Codex-style Review pane.
pub fn compute_workspace_diff(
    workspace_root: &Path,
    scope: DiffScope,
    max_lines: usize,
) -> WorkspaceDiffReport {
    let Some(repo) = resolve_repo_root(workspace_root) else {
        return WorkspaceDiffReport {
            is_git: false,
            root: workspace_root.display().to_string(),
            branch: None,
            base_branch: None,
            scope: scope.as_str().to_string(),
            total_added: 0,
            total_removed: 0,
            file_count: 0,
            untracked_count: 0,
            truncated: false,
            files: Vec::new(),
        };
    };

    let branch = git_stdout(&repo, &["rev-parse", "--abbrev-ref", "HEAD"])
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && s != "HEAD");

    let mut base_branch = None;
    let (numstat_raw, status_raw, diff_raw) = match scope {
        DiffScope::Agent => (String::new(), String::new(), String::new()),
        DiffScope::Branch => {
            if let Some((cand, sha)) = resolve_base_branch(&repo) {
                base_branch = Some(cand);
                let range = format!("{sha}..HEAD");
                (
                    git_stdout(&repo, &["diff", "--numstat", &range]).unwrap_or_default(),
                    git_stdout(&repo, &["diff", "--name-status", &range]).unwrap_or_default(),
                    git_stdout(&repo, &["diff", "-U3", "--no-color", &range]).unwrap_or_default(),
                )
            } else {
                (String::new(), String::new(), String::new())
            }
        }
        DiffScope::Uncommitted => {
            if has_head_commit(&repo) {
                (
                    git_stdout(&repo, &["diff", "HEAD", "--numstat"]).unwrap_or_default(),
                    git_stdout(&repo, &["diff", "HEAD", "--name-status"]).unwrap_or_default(),
                    git_stdout(&repo, &["diff", "HEAD", "-U3", "--no-color"]).unwrap_or_default(),
                )
            } else {
                (
                    git_stdout(&repo, &["diff", "--cached", "--numstat"]).unwrap_or_default(),
                    git_stdout(&repo, &["diff", "--cached", "--name-status"]).unwrap_or_default(),
                    git_stdout(&repo, &["diff", "--cached", "-U3", "--no-color"])
                        .unwrap_or_default(),
                )
            }
        }
    };

    let stats = parse_numstat(&numstat_raw);
    let statuses = parse_name_status(&status_raw);
    let (mut hunks_map, mut truncated) = parse_unified_diff(&diff_raw, max_lines);

    let mut files: Vec<DiffFileEntry> = Vec::new();
    let mut total_added = 0usize;
    let mut total_removed = 0usize;

    let mut all_paths: BTreeMap<String, (usize, usize)> = stats;
    for p in statuses.keys() {
        all_paths.entry(p.clone()).or_insert((0, 0));
    }

    for (path, (added, removed)) in all_paths {
        total_added += added;
        total_removed += removed;
        let status = statuses
            .get(&path)
            .cloned()
            .unwrap_or_else(|| "M".to_string());
        let hunks = hunks_map.remove(&path).unwrap_or_default();
        files.push(DiffFileEntry {
            path,
            status,
            added,
            removed,
            hunks,
        });
    }

    let mut untracked_count = 0usize;
    if scope == DiffScope::Uncommitted
        && let Some(untracked) = git_stdout(&repo, &["ls-files", "--others", "--exclude-standard"])
    {
        for rel in untracked.lines().take(50) {
            let trimmed = rel.trim();
            if trimmed.is_empty() {
                continue;
            }
            untracked_count += 1;
            let full = repo.join(trimmed);
            let mut added = 0usize;
            let mut hunks = Vec::new();
            if let Ok(meta) = std::fs::metadata(&full)
                && meta.len() <= MAX_UNTRACKED_TEXT_BYTES
                && let Ok(text) = std::fs::read_to_string(&full)
            {
                let lines: Vec<DiffLine> = text
                    .lines()
                    .take(200)
                    .enumerate()
                    .map(|(idx, l)| DiffLine {
                        kind: "add".to_string(),
                        old_line: None,
                        new_line: Some((idx + 1) as u32),
                        text: l.to_string(),
                    })
                    .collect();
                added = text.lines().count();
                if added > lines.len() {
                    truncated = true;
                }
                if !lines.is_empty() {
                    hunks.push(DiffHunk {
                        header: format!("@@ -0,0 +1,{} @@ (new file)", lines.len()),
                        lines,
                    });
                }
            }
            total_added += added;
            files.push(DiffFileEntry {
                path: trimmed.to_string(),
                status: "?".to_string(),
                added,
                removed: 0,
                hunks,
            });
        }
    }

    let file_count = files.len();
    WorkspaceDiffReport {
        is_git: true,
        root: repo.display().to_string(),
        branch,
        base_branch,
        scope: scope.as_str().to_string(),
        total_added,
        total_removed,
        file_count,
        untracked_count,
        truncated,
        files,
    }
}

/// Build a structured unified diff report strictly from a thread's persisted agent-authored
/// baseline-to-latest snapshots (works in both git and non-git workspaces).
pub fn compute_thread_agent_diff(
    changes: &[soteria_storage::ThreadAgentChangeRecord],
    workspace_root: Option<&Path>,
    max_lines: usize,
) -> WorkspaceDiffReport {
    let root_path = workspace_root
        .map(PathBuf::from)
        .or_else(|| changes.first().map(|c| PathBuf::from(&c.workspace_path)))
        .unwrap_or_default();
    let repo = resolve_repo_root(&root_path);
    let is_git = repo.is_some();
    let branch = repo
        .as_deref()
        .and_then(|r| git_stdout(r, &["rev-parse", "--abbrev-ref", "HEAD"]))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && s != "HEAD");

    let mut files = Vec::with_capacity(changes.len());
    let mut total_added = 0usize;
    let mut total_removed = 0usize;
    let mut untracked_count = 0usize;
    let mut remaining_budget = max_lines;
    let mut truncated = false;

    for rec in changes {
        let status = match (rec.baseline_exists, rec.latest_exists) {
            (false, true) => {
                untracked_count += 1;
                "A".to_string()
            }
            (true, false) => "D".to_string(),
            _ => "M".to_string(),
        };
        let old_text = if rec.baseline_exists {
            rec.baseline_content.as_str()
        } else {
            ""
        };
        let new_text = if rec.latest_exists {
            rec.latest_content.as_str()
        } else {
            ""
        };
        let mut hunks = Vec::new();
        if remaining_budget > 0 {
            let unified = similar::TextDiff::from_lines(old_text, new_text)
                .unified_diff()
                .context_radius(3)
                .header(
                    &format!("a/{}", rec.rel_path),
                    &format!("b/{}", rec.rel_path),
                )
                .to_string();
            let raw_with_git_header =
                format!("diff --git a/{p} b/{p}\n{unified}", p = rec.rel_path);
            let (mut parsed, did_trunc) =
                parse_unified_diff(&raw_with_git_header, remaining_budget);
            if did_trunc {
                truncated = true;
            }
            if let Some(fh) = parsed.remove(&rec.rel_path) {
                let used: usize = fh.iter().map(|h| h.lines.len()).sum();
                remaining_budget = remaining_budget.saturating_sub(used);
                hunks = fh;
            }
        } else {
            truncated = true;
        }
        total_added += rec.added_lines;
        total_removed += rec.removed_lines;
        files.push(DiffFileEntry {
            path: rec.rel_path.clone(),
            status,
            added: rec.added_lines,
            removed: rec.removed_lines,
            hunks,
        });
    }

    let file_count = files.len();
    WorkspaceDiffReport {
        is_git,
        root: repo.unwrap_or(root_path).display().to_string(),
        branch,
        base_branch: None,
        scope: DiffScope::Agent.as_str().to_string(),
        total_added,
        total_removed,
        file_count,
        untracked_count,
        truncated,
        files,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_git(dir: &Path, args: &[&str]) {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .expect("git invocation");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn computes_added_removed_counts_and_untracked_files() {
        let id = &uuid::Uuid::new_v4().to_string()[..8];
        let dir = PathBuf::from(format!("/tmp/soteria-diff-{id}"));
        std::fs::create_dir_all(&dir).unwrap();

        run_git(&dir, &["init", "-b", "main"]);
        run_git(&dir, &["config", "user.email", "test@soteria.local"]);
        run_git(&dir, &["config", "user.name", "Soteria Test"]);

        std::fs::write(dir.join("lib.rs"), "line1\nline2\nline3\n").unwrap();
        run_git(&dir, &["add", "lib.rs"]);
        run_git(&dir, &["commit", "-m", "init"]);

        // Modify tracked file (-1 +2) and add an untracked file (+2)
        std::fs::write(dir.join("lib.rs"), "line1\nchanged_a\nchanged_b\nline3\n").unwrap();
        std::fs::write(dir.join("extra.txt"), "hello\nworld\n").unwrap();

        let summary = compute_workspace_summary(&dir);
        assert!(summary.is_git);
        assert_eq!(summary.added, 4);
        assert_eq!(summary.removed, 1);
        assert_eq!(summary.changed_files, 2);

        let report = compute_workspace_diff(&dir, DiffScope::Uncommitted, 500);
        assert_eq!(report.total_added, 4);
        assert_eq!(report.total_removed, 1);
        assert_eq!(report.untracked_count, 1);
        assert_eq!(report.files.len(), 2);
        assert!(!report.files[0].hunks.is_empty());

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn summary_and_diff_agree_on_large_untracked_files() {
        let id = &uuid::Uuid::new_v4().to_string()[..8];
        let dir = PathBuf::from(format!("/tmp/soteria-diff-large-{id}"));
        std::fs::create_dir_all(&dir).unwrap();

        run_git(&dir, &["init", "-b", "main"]);
        run_git(&dir, &["config", "user.email", "test@soteria.local"]);
        run_git(&dir, &["config", "user.name", "Soteria Test"]);
        std::fs::write(dir.join("seed.rs"), "fn main() {}\n").unwrap();
        run_git(&dir, &["add", "seed.rs"]);
        run_git(&dir, &["commit", "-m", "init"]);

        // 140 KB untracked file (previously included by summary 256 KB cap but skipped by diff 128 KB cap)
        let line = "let sample_value = 1234567890;\n";
        let large_text = line.repeat(4_800);
        assert!(large_text.len() > 128 * 1024 && large_text.len() <= 256 * 1024);
        std::fs::write(dir.join("large_generated.rs"), &large_text).unwrap();

        let summary = compute_workspace_summary(&dir);
        let report = compute_workspace_diff(&dir, DiffScope::Uncommitted, 3000);
        assert_eq!(summary.added, 4_800);
        assert_eq!(report.total_added, summary.added);
        assert_eq!(report.total_removed, summary.removed);
        assert_eq!(report.file_count, summary.changed_files);

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
