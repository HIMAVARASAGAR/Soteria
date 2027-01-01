use soteria_storage::{MAX_AGENT_CHANGE_TEXT_BYTES, StorageDb};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use std::process::Command;

const MAX_WALK_FILES: usize = 1_500;
const SKIP_DIRS: &[&str] = &[
    ".git",
    "target",
    "node_modules",
    ".build",
    "dist",
    ".venv",
    "__pycache__",
    ".soteria",
];

#[derive(Debug, Clone)]
pub struct FileSnapshot {
    pub rel_path: String,
    pub exists: bool,
    pub content: String,
}

fn read_bounded_utf8(path: &Path) -> Option<(bool, String)> {
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some((false, String::new())),
        Err(_) => return None,
    };
    if !meta.is_file() || meta.len() > MAX_AGENT_CHANGE_TEXT_BYTES as u64 {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    if bytes.contains(&0) {
        return None; // binary file
    }
    let text = String::from_utf8(bytes).ok()?;
    Some((true, text))
}

/// Normalize `target` as a workspace-relative POSIX path, rejecting paths outside `workspace`.
pub fn workspace_rel_path(workspace: &Path, target: &Path) -> Option<String> {
    let ws_canon = std::fs::canonicalize(workspace).unwrap_or_else(|_| workspace.to_path_buf());
    let abs = if target.is_absolute() {
        target.to_path_buf()
    } else {
        ws_canon.join(target)
    };
    let normalized = if abs.exists() {
        std::fs::canonicalize(&abs).unwrap_or(abs)
    } else {
        // Canonicalize nearest existing parent so symlinks like /var -> /private/var match on macOS.
        let mut cur = abs.as_path();
        let mut tail = Vec::new();
        while !cur.exists() {
            if let Some(name) = cur.file_name() {
                tail.push(name.to_os_string());
            }
            match cur.parent() {
                Some(p) => cur = p,
                None => break,
            }
        }
        let mut base = std::fs::canonicalize(cur).unwrap_or_else(|_| cur.to_path_buf());
        for part in tail.into_iter().rev() {
            base.push(part);
        }
        base
    };
    let rel = normalized.strip_prefix(&ws_canon).ok()?;
    let mut parts = Vec::new();
    for comp in rel.components() {
        match comp {
            Component::Normal(p) => parts.push(p.to_string_lossy().into_owned()),
            Component::CurDir => {}
            _ => return None,
        }
    }
    if parts.is_empty() {
        return None;
    }
    let rel_str = parts.join("/");
    if rel_str.starts_with(".git/") || rel_str == ".git" {
        return None;
    }
    Some(rel_str)
}

pub fn snapshot_single_file(workspace: &Path, target: &Path) -> Option<FileSnapshot> {
    let rel_path = workspace_rel_path(workspace, target)?;
    let full = workspace.join(&rel_path);
    let (exists, content) = read_bounded_utf8(&full)?;
    Some(FileSnapshot {
        rel_path,
        exists,
        content,
    })
}

pub fn record_single_file_mutation(
    storage: &StorageDb,
    thread_id: &str,
    workspace: &Path,
    pre: FileSnapshot,
) {
    let full = workspace.join(&pre.rel_path);
    let Some((post_exists, post_content)) = read_bounded_utf8(&full) else {
        return;
    };
    if pre.exists == post_exists && pre.content == post_content {
        return;
    }
    let ws_str = std::fs::canonicalize(workspace)
        .unwrap_or_else(|_| workspace.to_path_buf())
        .display()
        .to_string();
    let _ = storage.record_thread_agent_change(
        thread_id,
        &ws_str,
        &pre.rel_path,
        pre.exists,
        &pre.content,
        post_exists,
        &post_content,
    );
}

#[derive(Debug)]
enum ShellSnapshotMode {
    Git {
        repo_root: PathBuf,
        pre_dirty: BTreeMap<String, (bool, String)>,
        has_head: bool,
    },
    Plain {
        files: BTreeMap<String, String>,
    },
}

#[derive(Debug)]
pub struct WorkspaceShellSnapshot {
    workspace: PathBuf,
    mode: ShellSnapshotMode,
}

fn git_root_for(workspace: &Path) -> Option<PathBuf> {
    let out = Command::new("git")
        .arg("-C")
        .arg(workspace)
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() {
        return None;
    }
    Some(PathBuf::from(s))
}

fn git_has_head(repo: &Path) -> bool {
    Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["rev-parse", "--verify", "HEAD"])
        .output()
        .is_ok_and(|o| o.status.success())
}

fn git_dirty_paths(repo: &Path) -> Option<BTreeSet<String>> {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["status", "--porcelain=v1", "-z", "-uall"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let mut paths = BTreeSet::new();
    let mut iter = out.stdout.split(|&b| b == 0);
    while let Some(entry) = iter.next() {
        if entry.len() < 4 {
            continue;
        }
        let status = &entry[..2];
        let path_bytes = &entry[3..];
        let rel = String::from_utf8_lossy(path_bytes).into_owned();
        if !rel.is_empty() {
            paths.insert(rel);
        }
        // Renames/copies emit an extra NUL-separated source path.
        if (status.contains(&b'R') || status.contains(&b'C'))
            && let Some(orig) = iter.next()
        {
            let orig_rel = String::from_utf8_lossy(orig).into_owned();
            if !orig_rel.is_empty() {
                paths.insert(orig_rel);
            }
        }
    }
    Some(paths)
}

fn git_head_content(repo: &Path, rel_path: &str) -> (bool, String) {
    let spec = format!("HEAD:{rel_path}");
    let Ok(out) = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["show", &spec])
        .output()
    else {
        return (false, String::new());
    };
    if !out.status.success() {
        return (false, String::new());
    }
    if out.stdout.len() > MAX_AGENT_CHANGE_TEXT_BYTES || out.stdout.contains(&0) {
        return (false, String::new());
    }
    match String::from_utf8(out.stdout) {
        Ok(text) => (true, text),
        Err(_) => (false, String::new()),
    }
}

fn walk_plain_files(root: &Path, current: &Path, out: &mut BTreeMap<String, String>) {
    if out.len() >= MAX_WALK_FILES {
        return;
    }
    let Ok(entries) = std::fs::read_dir(current) else {
        return;
    };
    for entry in entries.flatten() {
        if out.len() >= MAX_WALK_FILES {
            break;
        }
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Ok(ft) = entry.file_type() {
            if ft.is_dir() {
                if !SKIP_DIRS.contains(&name.as_str()) {
                    walk_plain_files(root, &path, out);
                }
            } else if ft.is_file()
                && let Some(rel) = workspace_rel_path(root, &path)
                && let Some((true, text)) = read_bounded_utf8(&path)
            {
                out.insert(rel, text);
            }
        }
    }
}

impl WorkspaceShellSnapshot {
    pub fn capture(workspace: &Path) -> Option<Self> {
        if !workspace.is_dir() {
            return None;
        }
        let ws = std::fs::canonicalize(workspace).unwrap_or_else(|_| workspace.to_path_buf());
        if let Some(repo_root) = git_root_for(&ws) {
            let dirty = git_dirty_paths(&repo_root)?;
            let mut pre_dirty = BTreeMap::new();
            for rel in dirty {
                let full = repo_root.join(&rel);
                if let Some(snap) = read_bounded_utf8(&full) {
                    pre_dirty.insert(rel, snap);
                }
            }
            let has_head = git_has_head(&repo_root);
            Some(Self {
                workspace: ws,
                mode: ShellSnapshotMode::Git {
                    repo_root,
                    pre_dirty,
                    has_head,
                },
            })
        } else {
            let mut files = BTreeMap::new();
            walk_plain_files(&ws, &ws, &mut files);
            Some(Self {
                workspace: ws,
                mode: ShellSnapshotMode::Plain { files },
            })
        }
    }

    pub fn attribute_changes(self, storage: &StorageDb, thread_id: &str) {
        let ws_str = self.workspace.display().to_string();
        match self.mode {
            ShellSnapshotMode::Git {
                repo_root,
                pre_dirty,
                has_head,
            } => {
                let Some(post_dirty_paths) = git_dirty_paths(&repo_root) else {
                    return;
                };
                let mut candidates: BTreeSet<String> = pre_dirty.keys().cloned().collect();
                candidates.extend(post_dirty_paths);

                for rel in candidates {
                    let full = repo_root.join(&rel);
                    let Some((post_exists, post_content)) = read_bounded_utf8(&full) else {
                        continue;
                    };
                    let (pre_exists, pre_content) = match pre_dirty.get(&rel) {
                        Some(snap) => snap.clone(),
                        None if has_head => git_head_content(&repo_root, &rel),
                        None => (false, String::new()),
                    };
                    if pre_exists == post_exists && pre_content == post_content {
                        continue;
                    }
                    let _ = storage.record_thread_agent_change(
                        thread_id,
                        &ws_str,
                        &rel,
                        pre_exists,
                        &pre_content,
                        post_exists,
                        &post_content,
                    );
                }
            }
            ShellSnapshotMode::Plain { files: pre_files } => {
                let mut post_files = BTreeMap::new();
                walk_plain_files(&self.workspace, &self.workspace, &mut post_files);
                let mut candidates: BTreeSet<String> = pre_files.keys().cloned().collect();
                candidates.extend(post_files.keys().cloned());

                for rel in candidates {
                    let pre = pre_files.get(&rel);
                    let post = post_files.get(&rel);
                    if pre == post {
                        continue;
                    }
                    let (pre_exists, pre_content) = match pre {
                        Some(s) => (true, s.as_str()),
                        None => (false, ""),
                    };
                    let (post_exists, post_content) = match post {
                        Some(s) => (true, s.as_str()),
                        None => (false, ""),
                    };
                    let _ = storage.record_thread_agent_change(
                        thread_id,
                        &ws_str,
                        &rel,
                        pre_exists,
                        pre_content,
                        post_exists,
                        post_content,
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use soteria_storage::SessionRecord;

    fn seed_session(storage: &StorageDb, id: &str, ws: &Path) {
        storage
            .upsert_session(&SessionRecord {
                id: id.into(),
                cwd: ws.display().to_string(),
                workspace_root: Some(ws.display().to_string()),
                model: Some("test-model".into()),
                provider: Some("test".into()),
                trust_mode: "trusted".into(),
                status: "idle".into(),
                created_at: Utc::now().to_rfc3339(),
                updated_at: Utc::now().to_rfc3339(),
                title: Some("Agent Diff Test".into()),
                tag: None,
            })
            .unwrap();
    }

    fn run_git(dir: &Path, args: &[&str]) {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .expect("git");
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn direct_file_edits_track_net_diff_without_double_counting() {
        let id = &uuid::Uuid::new_v4().to_string()[..8];
        let dir = PathBuf::from(format!("/tmp/soteria-agent-direct-{id}"));
        std::fs::create_dir_all(&dir).unwrap();
        let storage = StorageDb::open_in_memory().unwrap();
        seed_session(&storage, "t-1", &dir);

        let target = dir.join("app.rs");
        std::fs::write(&target, "a\nb\nc\n").unwrap();

        // First edit: replace "b" with "b1\nb2" (+2 -1)
        let pre1 = snapshot_single_file(&dir, &target).unwrap();
        std::fs::write(&target, "a\nb1\nb2\nc\n").unwrap();
        record_single_file_mutation(&storage, "t-1", &dir, pre1);

        let s1 = storage.thread_agent_diff_summary("t-1").unwrap();
        assert_eq!((s1.added, s1.removed, s1.changed_files), (2, 1, 1));

        // Second edit to same file: replace "b2" with "b3\nb4" -> net vs original baseline ("a\nb\nc\n") is +3 -1
        let pre2 = snapshot_single_file(&dir, &target).unwrap();
        std::fs::write(&target, "a\nb1\nb3\nb4\nc\n").unwrap();
        record_single_file_mutation(&storage, "t-1", &dir, pre2);

        let s2 = storage.thread_agent_diff_summary("t-1").unwrap();
        assert_eq!((s2.added, s2.removed, s2.changed_files), (3, 1, 1));

        // Revert file back to original baseline -> net change drops to 0 / 0 files
        let pre3 = snapshot_single_file(&dir, &target).unwrap();
        std::fs::write(&target, "a\nb\nc\n").unwrap();
        record_single_file_mutation(&storage, "t-1", &dir, pre3);

        let s3 = storage.thread_agent_diff_summary("t-1").unwrap();
        assert_eq!((s3.added, s3.removed, s3.changed_files), (0, 0, 0));

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn external_edits_to_untouched_files_are_excluded() {
        let id = &uuid::Uuid::new_v4().to_string()[..8];
        let dir = PathBuf::from(format!("/tmp/soteria-agent-ext-{id}"));
        std::fs::create_dir_all(&dir).unwrap();
        run_git(&dir, &["init", "-b", "main"]);
        run_git(&dir, &["config", "user.email", "test@soteria.local"]);
        run_git(&dir, &["config", "user.name", "Soteria Test"]);
        std::fs::write(dir.join("agent.rs"), "one\n").unwrap();
        std::fs::write(dir.join("manual.rs"), "keep\n").unwrap();
        run_git(&dir, &["add", "."]);
        run_git(&dir, &["commit", "-m", "init"]);

        let storage = StorageDb::open_in_memory().unwrap();
        seed_session(&storage, "t-ext", &dir);

        // External manual edit to manual.rs and a brand-new external untracked file BEFORE agent acts
        std::fs::write(dir.join("manual.rs"), "keep\nuser_edit_1\nuser_edit_2\n").unwrap();
        std::fs::write(dir.join("user_notes.txt"), "external note\n").unwrap();

        // Agent edits only agent.rs
        let snap = WorkspaceShellSnapshot::capture(&dir).unwrap();
        std::fs::write(dir.join("agent.rs"), "one\ntwo\n").unwrap();
        snap.attribute_changes(&storage, "t-ext");

        let summary = storage.thread_agent_diff_summary("t-ext").unwrap();
        assert_eq!(summary.added, 1);
        assert_eq!(summary.removed, 0);
        assert_eq!(summary.changed_files, 1);
        let rows = storage.list_thread_agent_changes("t-ext").unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].rel_path, "agent.rs");

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn shell_tool_file_edits_and_new_files_are_attributed() {
        let id = &uuid::Uuid::new_v4().to_string()[..8];
        let dir = PathBuf::from(format!("/tmp/soteria-agent-shell-{id}"));
        std::fs::create_dir_all(&dir).unwrap();
        run_git(&dir, &["init", "-b", "main"]);
        run_git(&dir, &["config", "user.email", "test@soteria.local"]);
        run_git(&dir, &["config", "user.name", "Soteria Test"]);
        std::fs::write(dir.join("tracked.txt"), "alpha\nbeta\ngamma\n").unwrap();
        run_git(&dir, &["add", "."]);
        run_git(&dir, &["commit", "-m", "init"]);

        let storage = StorageDb::open_in_memory().unwrap();
        seed_session(&storage, "t-shell", &dir);

        let snap = WorkspaceShellSnapshot::capture(&dir).unwrap();
        // Simulate a shell command modifying tracked.txt (-1 +1) and creating created.txt (+2)
        std::fs::write(dir.join("tracked.txt"), "alpha\nBETA\ngamma\n").unwrap();
        std::fs::write(dir.join("created.txt"), "new line 1\nnew line 2\n").unwrap();
        snap.attribute_changes(&storage, "t-shell");

        let summary = storage.thread_agent_diff_summary("t-shell").unwrap();
        assert_eq!(summary.added, 3);
        assert_eq!(summary.removed, 1);
        assert_eq!(summary.changed_files, 2);

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
