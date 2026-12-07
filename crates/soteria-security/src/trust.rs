//! Universal workspace trust, strict read-only mode enforcement, and path/symlink containment.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrustMode {
    /// Workspace trust has not been accepted yet; restricted read-only inspection.
    UntrustedReadOnly,
    /// User explicitly chose "Continue read-only" for this workspace/session.
    ReadOnly,
    /// User accepted workspace trust; mutating tools still require explicit approval policy.
    Trusted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolAuthorization {
    Allow,
    NeedsApproval,
    Deny(&'static str),
}

#[derive(Debug, Clone)]
pub struct WorkspaceTrustPolicy {
    pub trust_mode: TrustMode,
    pub workspace_root: PathBuf,
    pub session_allowed_tools: HashSet<String>,
}

impl WorkspaceTrustPolicy {
    pub fn new(workspace_root: impl Into<PathBuf>, trust_mode: TrustMode) -> Self {
        Self {
            trust_mode,
            workspace_root: workspace_root.into(),
            session_allowed_tools: HashSet::new(),
        }
    }

    pub fn is_read_only(&self) -> bool {
        matches!(
            self.trust_mode,
            TrustMode::UntrustedReadOnly | TrustMode::ReadOnly
        )
    }

    /// Evaluates tool access; enforces read-only BEFORE permissive allowlists or bypasses.
    pub fn evaluate_tool(
        &self,
        tool_name: &str,
        is_tool_read_only: bool,
        target_path: Option<&Path>,
    ) -> ToolAuthorization {
        if self.is_read_only() && !is_tool_read_only {
            return ToolAuthorization::Deny(
                "Tool blocked in read-only workspace mode. Accept workspace trust to perform mutating or shell operations.",
            );
        }

        if let Some(p) = target_path
            && ensure_contained_path(&self.workspace_root, p).is_err()
        {
            if is_tool_read_only && self.is_read_only() {
                return ToolAuthorization::Deny("Path outside authorized workspace scope");
            }
            return ToolAuthorization::NeedsApproval;
        }

        if is_tool_read_only {
            return ToolAuthorization::Allow;
        }

        if self.session_allowed_tools.contains(tool_name) {
            ToolAuthorization::Allow
        } else {
            ToolAuthorization::NeedsApproval
        }
    }

    pub fn allow_for_session(&mut self, tool_name: impl Into<String>) {
        if !self.is_read_only() {
            self.session_allowed_tools.insert(tool_name.into());
        }
    }
}

#[derive(Debug, Error)]
pub enum ContainmentError {
    #[error("Path escapes workspace boundary: {0}")]
    EscapesWorkspace(String),
    #[error("Failed to inspect path {path}: {reason}")]
    Io { path: String, reason: String },
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(p) => out.push(p.as_os_str()),
            Component::RootDir => out.push(Component::RootDir.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(s) => out.push(s),
        }
    }
    out
}

/// Resolves symlinks (walking up to the nearest existing ancestor when creating a file)
/// and ensures the resulting path stays strictly inside `workspace_root`.
pub fn ensure_contained_path(
    workspace_root: &Path,
    candidate: &Path,
) -> Result<PathBuf, ContainmentError> {
    let canon_root = std::fs::canonicalize(workspace_root).map_err(|e| ContainmentError::Io {
        path: workspace_root.display().to_string(),
        reason: e.to_string(),
    })?;

    let joined = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        canon_root.join(candidate)
    };

    let resolved = if joined.exists() {
        std::fs::canonicalize(&joined).map_err(|e| ContainmentError::Io {
            path: joined.display().to_string(),
            reason: e.to_string(),
        })?
    } else {
        // Walk up to deepest existing ancestor so symlinks in parent dirs are still caught.
        let mut cursor = joined.as_path();
        let mut remainder: Vec<std::ffi::OsString> = Vec::new();
        while std::fs::symlink_metadata(cursor)
            .is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound)
        {
            if let Some(name) = cursor.file_name() {
                remainder.push(name.to_os_string());
                cursor = cursor.parent().ok_or_else(|| {
                    ContainmentError::EscapesWorkspace(candidate.display().to_string())
                })?;
            } else {
                break;
            }
        }
        let mut base = std::fs::canonicalize(cursor).map_err(|e| ContainmentError::Io {
            path: cursor.display().to_string(),
            reason: e.to_string(),
        })?;
        for part in remainder.into_iter().rev() {
            base.push(part);
        }
        normalize_lexical(&base)
    };

    if resolved.starts_with(&canon_root) {
        Ok(resolved)
    } else {
        Err(ContainmentError::EscapesWorkspace(
            resolved.display().to_string(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn read_only_blocks_mutations_even_when_tool_is_allowlisted() {
        let dir = std::env::temp_dir().join(format!("soteria-ro-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let mut pol = WorkspaceTrustPolicy::new(&dir, TrustMode::ReadOnly);
        pol.allow_for_session("Edit");
        assert!(matches!(
            pol.evaluate_tool("Edit", false, None),
            ToolAuthorization::Deny(_)
        ));
        assert_eq!(
            pol.evaluate_tool("Read", true, None),
            ToolAuthorization::Allow
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn dangling_symlinks_cannot_authorize_new_file_targets() {
        let base = std::env::temp_dir().join(format!("soteria-dangling-{}", std::process::id()));
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        std::os::unix::fs::symlink(base.join("missing"), ws.join("link")).unwrap();
        assert!(ensure_contained_path(&ws, Path::new("link")).is_err());
        assert!(ensure_contained_path(&ws, Path::new("link/file")).is_err());
        fs::remove_dir_all(base).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_escape_outside_workspace() {
        use std::os::unix::fs::symlink;
        let base = std::env::temp_dir().join(format!("soteria-sym-{}", std::process::id()));
        let ws = base.join("ws");
        let outside = base.join("secret");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&ws).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("flag.txt"), "topsecret").unwrap();
        symlink(&outside, ws.join("escape")).unwrap();

        let res = ensure_contained_path(&ws, Path::new("escape/flag.txt"));
        assert!(matches!(res, Err(ContainmentError::EscapesWorkspace(_))));
        let _ = fs::remove_dir_all(&base);
    }
}
