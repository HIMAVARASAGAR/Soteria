//! Git worktree isolation and strict slug traversal validation (`src/utils/worktree.ts`).

use std::path::{Path, PathBuf};
use std::process::Command;

const MAX_WORKTREE_SLUG_LENGTH: usize = 64;

pub fn validate_worktree_slug(slug: &str) -> Result<(), String> {
    if slug.is_empty() || slug.len() > MAX_WORKTREE_SLUG_LENGTH {
        return Err(format!(
            "Invalid worktree name: must be 1..={MAX_WORKTREE_SLUG_LENGTH} characters"
        ));
    }
    for segment in slug.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(format!(
                "Invalid worktree name \"{slug}\": empty, \".\", or \"..\" path segments forbidden"
            ));
        }
        if !segment
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        {
            return Err(format!(
                "Invalid worktree name \"{slug}\": contains disallowed characters"
            ));
        }
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct WorktreeHandle {
    pub slug: String,
    pub path: PathBuf,
    pub branch: String,
}

pub fn create_worktree(repo_root: &Path, slug: &str) -> Result<WorktreeHandle, String> {
    validate_worktree_slug(slug)?;
    let wt_dir = repo_root.join(".soteria").join("worktrees").join(slug);
    if let Some(parent) = wt_dir.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let branch = format!("worktree-{slug}");
    let out = Command::new("git")
        .env_clear()
        .envs(soteria_security::child_env::child_environment())
        .args([
            "worktree",
            "add",
            "-b",
            &branch,
            &wt_dir.display().to_string(),
            "HEAD",
        ])
        .current_dir(repo_root)
        .output()
        .map_err(|e| format!("git worktree failed: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(WorktreeHandle {
        slug: slug.to_string(),
        path: wt_dir,
        branch,
    })
}

pub fn remove_worktree(repo_root: &Path, handle: &WorktreeHandle) -> Result<(), String> {
    let out = Command::new("git")
        .env_clear()
        .envs(soteria_security::child_env::child_environment())
        .args([
            "worktree",
            "remove",
            "--force",
            &handle.path.display().to_string(),
        ])
        .current_dir(repo_root)
        .output()
        .map_err(|e| format!("git worktree remove failed: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    let _ = Command::new("git")
        .env_clear()
        .envs(soteria_security::child_env::child_environment())
        .args(["branch", "-D", &handle.branch])
        .current_dir(repo_root)
        .output();
    Ok(())
}
