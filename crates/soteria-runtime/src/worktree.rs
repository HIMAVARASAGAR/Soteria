//! Validate slash-separated worktree names before invoking Git.

use std::path::{Path, PathBuf};
use std::process::Command;

pub fn validate_worktree_slug(slug: &str) -> Result<(), String> {
    if !(1..=64).contains(&slug.len()) {
        return Err("Invalid worktree name: must be 1..=64 characters".into());
    }
    // A component becomes usable after a non-dot or a third dot.
    // A synthetic separator validates the final component too.
    let mut width = 0;
    let mut usable = false;
    for byte in slug.bytes().chain([b'/']) {
        match byte {
            b'/' if !usable => {
                return Err(format!(
                    "Invalid worktree name \"{slug}\": empty, \".\", or \"..\" path segments forbidden"
                ));
            }
            b'/' => {
                width = 0;
                usable = false;
            }
            b'.' => {
                width += 1;
                usable |= width >= 3;
            }
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' => usable = true,
            _ => {
                return Err(format!(
                    "Invalid worktree name \"{slug}\": contains disallowed characters"
                ));
            }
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

#[cfg(test)]
mod regression {
    use super::*;

    #[test]
    fn valid_component_and_total_limits() {
        for name in ["a/b_c-3", ".hidden/...", "-/a./..b", &"x".repeat(64)] {
            assert!(validate_worktree_slug(name).is_ok(), "{name}");
        }
        assert!(validate_worktree_slug(&format!("a/{}", "x".repeat(63))).is_err());
    }

    #[test]
    fn rejects_bad_components_before_git() {
        for name in [
            "", "/a", "a/", "a//b", "a/./b", "a/..", "../b", "a\\b", "a:b", "a b", "λ", "b\0",
        ] {
            assert!(validate_worktree_slug(name).is_err(), "{name:?}");
        }
    }
}
