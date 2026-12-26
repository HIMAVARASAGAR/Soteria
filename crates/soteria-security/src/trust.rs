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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionMode {
    /// Auto-approve read-only inspection across the machine; deny all writes and mutating shell commands.
    ReadOnly,
    /// Pause for approval on every mutating tool call and shell command (default when Trusted).
    #[default]
    Ask,
    /// Auto-approve reads and safe read-only commands (`ls`, `cat`, `rg`, `find`, `git status`, `git diff`, `cargo check`);
    /// pause for approval on file writes and arbitrary shell commands.
    #[serde(alias = "allow_basic_approve_writes")]
    AllowBasic,
    /// Auto-approve Write and Edit inside the workspace for this session (CLI/TUI preset).
    AllowEditsSession,
    /// Auto-approve workspace reads, writes, and routine shell commands scoped inside the active workspace root.
    FullAccess,
}

impl PermissionMode {
    pub fn as_wire(self) -> &'static str {
        match self {
            Self::FullAccess => "full_access",
            Self::ReadOnly => "read_only",
            Self::AllowBasic => "allow_basic",
            Self::Ask => "ask",
            Self::AllowEditsSession => "allow_edits_session",
        }
    }

    pub fn from_wire(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "full_access" | "full-access" | "full" => Some(Self::FullAccess),
            "read_only" | "read-only" | "readonly" | "read_only_computer" => Some(Self::ReadOnly),
            "allow_basic" | "allow-basic" | "basic" | "allow_basic_approve_writes" => {
                Some(Self::AllowBasic)
            }
            "ask" | "ask_every_time" | "ask-every-time" | "prompt" => Some(Self::Ask),
            "allow_edits_session" | "allow-edits" | "edits" => Some(Self::AllowEditsSession),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::ReadOnly => "Read-only (computer)",
            Self::Ask => "Ask every time",
            Self::AllowBasic => "Allow basic + approve writes",
            Self::AllowEditsSession => "Allow edits for session",
            Self::FullAccess => "Full access (workspace)",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::ReadOnly => {
                "Auto-approve read-only inspection across the machine; deny all writes and mutating shell commands."
            }
            Self::Ask => "Pause for approval on every mutating tool call and shell command.",
            Self::AllowBasic => {
                "Auto-approve reads and safe read-only commands (ls, cat, rg, find, git status/diff, cargo check); ask for writes and other commands."
            }
            Self::AllowEditsSession => "Allow Write and Edit. Ask for Bash.",
            Self::FullAccess => {
                "Auto-approve reads, writes, and routine shell commands inside the workspace root."
            }
        }
    }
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
    pub permission_mode: PermissionMode,
    pub workspace_root: PathBuf,
    session_grants: HashSet<String>,
}

impl WorkspaceTrustPolicy {
    pub fn new(workspace_root: impl Into<PathBuf>, trust_mode: TrustMode) -> Self {
        let permission_mode = match trust_mode {
            TrustMode::UntrustedReadOnly | TrustMode::ReadOnly => PermissionMode::ReadOnly,
            TrustMode::Trusted => PermissionMode::Ask,
        };
        Self {
            trust_mode,
            permission_mode,
            workspace_root: workspace_root.into(),
            session_grants: HashSet::new(),
        }
    }

    pub fn effective_permission_mode(&self) -> PermissionMode {
        if self.is_read_only() {
            PermissionMode::ReadOnly
        } else {
            self.permission_mode
        }
    }

    pub fn set_permission_mode(
        &mut self,
        mode: PermissionMode,
        force_read_only: bool,
    ) -> Result<(), &'static str> {
        if force_read_only && mode != PermissionMode::ReadOnly {
            return Err(
                "Cannot leave ReadOnly mode when --trust-read-only was specified at launch.",
            );
        }
        // A deliberate mode selection resets exceptions, including Ask -> Ask.
        self.session_grants.clear();
        match mode {
            PermissionMode::ReadOnly => {
                self.trust_mode = TrustMode::ReadOnly;
                self.permission_mode = PermissionMode::ReadOnly;
            }
            PermissionMode::Ask
            | PermissionMode::AllowBasic
            | PermissionMode::AllowEditsSession
            | PermissionMode::FullAccess => {
                self.trust_mode = TrustMode::Trusted;
                self.permission_mode = mode;
            }
        }
        Ok(())
    }

    pub fn is_read_only(&self) -> bool {
        matches!(
            self.trust_mode,
            TrustMode::UntrustedReadOnly | TrustMode::ReadOnly
        )
    }

    /// Evaluates tool access; enforces read-only and outside-workspace write bans
    /// BEFORE permissive allowlists or bypasses.
    pub fn evaluate_tool(
        &self,
        tool_name: &str,
        is_tool_read_only: bool,
        target_path: Option<&Path>,
    ) -> ToolAuthorization {
        if self.is_read_only() && !is_tool_read_only {
            return ToolAuthorization::Deny(
                "Tool blocked in read-only mode. Trust this workspace and select a mode that permits commands or edits.",
            );
        }

        if let Some(p) = target_path {
            if is_sensitive_credential_path(&self.workspace_root, p) {
                return ToolAuthorization::Deny(
                    "Access to sensitive credentials, keys, or authentication stores is blocked by policy.",
                );
            }
            if ensure_contained_path(&self.workspace_root, p).is_err() {
                if !is_tool_read_only {
                    return ToolAuthorization::Deny(
                        "Mutations outside the authorized workspace boundary are strictly prohibited (workspace trust never overrides outside-workspace read-only policy).",
                    );
                }
                if self.trust_mode == TrustMode::UntrustedReadOnly {
                    return ToolAuthorization::Deny("Path outside authorized workspace scope");
                }
                if self.trust_mode == TrustMode::ReadOnly {
                    return ToolAuthorization::Allow;
                }
                return ToolAuthorization::NeedsApproval;
            }
        }

        if is_tool_read_only {
            return ToolAuthorization::Allow;
        }

        match self.effective_permission_mode() {
            PermissionMode::ReadOnly => ToolAuthorization::Deny(
                "Tool blocked in read-only mode. Select a workspace write mode to run commands or edits.",
            ),
            PermissionMode::FullAccess
                if matches!(
                    tool_name,
                    "Write" | "Edit" | "ApplyPatch" | "Bash" | "ComputerUse"
                ) =>
            {
                ToolAuthorization::Allow
            }
            PermissionMode::AllowEditsSession
                if matches!(tool_name, "Write" | "Edit" | "ApplyPatch") =>
            {
                ToolAuthorization::Allow
            }
            _ => ToolAuthorization::NeedsApproval,
        }
    }

    pub fn has_session_grant(&self, key: &str) -> bool {
        !self.is_read_only() && self.session_grants.contains(key)
    }

    pub fn granted_tools(&self) -> Vec<&'static str> {
        ["Write", "Edit", "ApplyPatch", "Bash", "ComputerUse"]
            .into_iter()
            .filter(|name| self.has_session_grant(&format!("tool:{name}")))
            .collect()
    }

    pub fn grant_exact_request(&mut self, key: String) {
        if !self.is_read_only() {
            self.session_grants.insert(key);
        }
    }

    pub fn clear_session_grants(&mut self) {
        self.session_grants.clear();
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

/// Sensitive user/host credential directories that must remain protected from tool and shell reads.
pub fn sensitive_credential_dirs() -> Vec<PathBuf> {
    let mut dirs_out = Vec::new();
    let home = dirs::home_dir().or_else(|| std::env::var_os("HOME").map(PathBuf::from));
    if let Some(home) = home {
        for rel in [
            ".ssh",
            ".aws",
            ".gnupg",
            ".kube",
            ".docker",
            ".netrc",
            ".git-credentials",
            ".npmrc",
            ".pypirc",
            ".config/gh",
            ".config/soteria",
            ".soteria",
            ".local/share/keyrings",
            "Library/Keychains",
            "Library/Application Support/Google/Chrome",
        ] {
            let p = home.join(rel);
            dirs_out.push(std::fs::canonicalize(&p).unwrap_or_else(|_| normalize_lexical(&p)));
        }
    }
    dirs_out
}

fn canonicalize_best_effort(workspace_root: &Path, candidate: &Path) -> PathBuf {
    let base =
        std::fs::canonicalize(workspace_root).unwrap_or_else(|_| normalize_lexical(workspace_root));
    let joined = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        base.join(candidate)
    };
    if let Ok(c) = std::fs::canonicalize(&joined) {
        return c;
    }
    // Walk up existing ancestor to catch symlinks even on non-existent targets.
    let mut cursor = joined.as_path();
    let mut remainder: Vec<std::ffi::OsString> = Vec::new();
    while std::fs::symlink_metadata(cursor)
        .is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound)
    {
        if let Some(name) = cursor.file_name() {
            remainder.push(name.to_os_string());
            if let Some(parent) = cursor.parent() {
                cursor = parent;
            } else {
                break;
            }
        } else {
            break;
        }
    }
    let mut resolved = std::fs::canonicalize(cursor).unwrap_or_else(|_| normalize_lexical(cursor));
    for part in remainder.into_iter().rev() {
        resolved.push(part);
    }
    normalize_lexical(&resolved)
}

/// Returns `true` if `candidate` resolves inside a host credential/key directory or secret key file.
pub fn is_sensitive_credential_path(workspace_root: &Path, candidate: &Path) -> bool {
    let resolved = canonicalize_best_effort(workspace_root, candidate);
    let canon_ws =
        std::fs::canonicalize(workspace_root).unwrap_or_else(|_| normalize_lexical(workspace_root));
    let inside_ws = resolved.starts_with(&canon_ws);

    for cred in sensitive_credential_dirs() {
        if resolved.starts_with(&cred) {
            return true;
        }
    }

    if let Some(name) = resolved.file_name().and_then(|s| s.to_str()) {
        let lower = name.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "id_rsa"
                | "id_ed25519"
                | "id_ecdsa"
                | "id_dsa"
                | ".netrc"
                | ".git-credentials"
                | ".npmrc"
                | ".pypirc"
                | "credentials.json"
                | "service-account.json"
        ) {
            return true;
        }
        if !inside_ws
            && (lower == ".env"
                || (lower.starts_with(".env.")
                    && !lower.ends_with(".example")
                    && !lower.ends_with(".sample"))
                || lower.ends_with(".pem")
                || lower.ends_with(".p12")
                || lower.ends_with(".pfx")
                || lower.ends_with(".key")
                || lower.ends_with(".kdbx"))
        {
            return true;
        }
    }
    false
}

/// Resolves a read-only path (allowing non-sensitive outside-workspace inspection when permitted by trust policy,
/// while strictly rejecting all sensitive credential/key locations).
pub fn resolve_read_only_path(
    workspace_root: &Path,
    candidate: &Path,
) -> Result<(PathBuf, bool), ContainmentError> {
    if is_sensitive_credential_path(workspace_root, candidate) {
        return Err(ContainmentError::EscapesWorkspace(
            "Sensitive credential or key path blocked by policy".into(),
        ));
    }
    let resolved = canonicalize_best_effort(workspace_root, candidate);
    let canon_ws = std::fs::canonicalize(workspace_root).map_err(|e| ContainmentError::Io {
        path: workspace_root.display().to_string(),
        reason: e.to_string(),
    })?;
    let inside = resolved.starts_with(&canon_ws);
    Ok((resolved, inside))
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
        pol.grant_exact_request("Edit".into());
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

    #[test]
    fn trusted_mode_never_overrides_outside_workspace_write_or_credential_ban() {
        let base = std::env::temp_dir().join(format!("soteria-boundary-{}", std::process::id()));
        let ws = base.join("ws");
        let outside = base.join("outside.txt");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&ws).unwrap();
        let mut pol = WorkspaceTrustPolicy::new(&ws, TrustMode::Trusted);
        pol.grant_exact_request("Write".into());
        pol.grant_exact_request("Edit".into());

        // Outside-workspace writes stay strictly DENIED even in Trusted mode + session allowlist
        assert!(matches!(
            pol.evaluate_tool("Write", false, Some(&outside)),
            ToolAuthorization::Deny(_)
        ));
        assert!(matches!(
            pol.evaluate_tool("Edit", false, Some(&outside)),
            ToolAuthorization::Deny(_)
        ));
        // Safe outside-workspace read triggers approval in Trusted mode
        assert_eq!(
            pol.evaluate_tool("Read", true, Some(&outside)),
            ToolAuthorization::NeedsApproval
        );
        // Credential paths stay strictly DENIED even in Trusted mode
        let cred = base.join("id_ed25519");
        assert!(matches!(
            pol.evaluate_tool("Read", true, Some(&cred)),
            ToolAuthorization::Deny(_)
        ));
        let _ = fs::remove_dir_all(&base);
    }
}
