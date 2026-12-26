//! Structured approval request classifier (`src/workbench/approvalClassifier.ts`).

use crate::trust::ensure_contained_path;
use chrono::Utc;
use regex::Regex;
use serde_json::Value;
use soteria_core::workbench::{
    ApprovalAuthority, ApprovalChoice, ApprovalEffects, ExecutionTier, StructuredApprovalRequest,
};
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::LazyLock;

// Match complete command phrases anywhere in the input, including pipelines.
// Keep Unicode case folding and word boundaries for both approval paths.
fn destructive_shell(command: &str) -> bool {
    static RULES: LazyLock<regex::RegexSet> = LazyLock::new(|| {
        let phrases = [
            "chmod -r",
            "chown -r",
            "dd if=",
            "drop table",
            "git clean -fd",
            "git push --force",
            "git reset --hard",
            "mkfs",
            "rm -r",
            "rm -rf",
            "truncate table",
        ];
        regex::RegexSetBuilder::new(phrases.map(|phrase| {
            let words = phrase
                .split_ascii_whitespace()
                .map(regex::escape)
                .collect::<Vec<_>>();
            format!(r"\b{}\b", words.join(r"\s+"))
        }))
        .case_insensitive(true)
        .build()
        .expect("fixed command vocabulary")
    });
    RULES.is_match(command)
}
static NETWORK_SHELL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:curl|wget|fetch|nc|ncat|nmap|ssh|scp|rsync|git\s+(?:clone|fetch|pull|push)|npm\s+install|pip\s+install)\b").unwrap()
});
static PRIVILEGE_SHELL_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(?:sudo|doas|su\s+-|pkexec|runas)\b").unwrap());
static URL_HOST_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"https?://([a-zA-Z0-9.-]+(?::\d+)?)").unwrap());

/// Early rejection of recognizable host-control requests. The OS sandbox also
/// restricts indirect or computed commands, which textual classification cannot decide.
pub fn host_shell_denial(command: &str) -> Option<&'static str> {
    static HOST_CONTROL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r#"(?im)(?:^|[;&|(\n])\s*(?:[^\s;&|()]+/)?(?:osascript|open|pkill|killall|launchctl|screencapture|cliclick|sudo|doas)(?:\s|$)|--(?:no-sandbox|disable-setuid-sandbox|disable-process-singleton|remote-debugging-(?:port|pipe))(?:[=\s'"]|$)"#
    ).unwrap()
    });
    HOST_CONTROL.is_match(command.trim()).then_some("Host automation, host process control and browser security overrides are disabled in the workspace shell.")
}

fn extract_hosts(text: &str) -> Vec<String> {
    let mut set = BTreeSet::new();
    for cap in URL_HOST_RE.captures_iter(text) {
        if let Some(m) = cap.get(1) {
            set.insert(m.as_str().to_ascii_lowercase());
            if set.len() >= 16 {
                break;
            }
        }
    }
    set.into_iter().collect()
}

fn str_field<'a>(obj: &'a Value, key: &str) -> Option<&'a str> {
    obj.get(key)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// Returns `true` when `command` consists solely of non-mutating, non-networked,
/// injection-free inspection commands eligible for auto-approval in `PermissionMode::AllowBasic`
/// (`ls`, `cat`, `rg`, `grep`, `find` without `-exec`/`-delete`, `git status`/`diff`/`log`, `cargo check`).
pub fn is_safe_basic_shell_command(command: &str) -> bool {
    let trimmed = command.trim();
    if trimmed.is_empty()
        || host_shell_denial(trimmed).is_some()
        || destructive_shell(trimmed)
        || PRIVILEGE_SHELL_RE.is_match(trimmed)
        || NETWORK_SHELL_RE.is_match(trimmed)
        || trimmed
            .chars()
            .any(|c| matches!(c, '>' | '<' | '`' | '$' | '\n' | '\r' | '(' | ')'))
    {
        return false;
    }

    // Split top-level `&&`, `||`, `;`, or `|` segments while honoring single/double quotes.
    let mut segments: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut chars = trimmed.chars().peekable();
    let mut in_single = false;
    let mut in_double = false;
    while let Some(c) = chars.next() {
        match c {
            '\'' if !in_double => {
                in_single = !in_single;
                cur.push(c);
            }
            '"' if !in_single => {
                in_double = !in_double;
                cur.push(c);
            }
            '\\' if !in_single => {
                cur.push(c);
                if let Some(next) = chars.next() {
                    cur.push(next);
                }
            }
            ';' if !in_single && !in_double => {
                segments.push(std::mem::take(&mut cur));
            }
            '|' | '&' if !in_single && !in_double => {
                if chars.peek().copied() == Some(c) {
                    let _ = chars.next();
                }
                segments.push(std::mem::take(&mut cur));
            }
            _ => cur.push(c),
        }
    }
    if in_single || in_double {
        return false;
    }
    segments.push(cur);

    segments.iter().all(|seg| {
        let tokens: Vec<&str> = seg.split_ascii_whitespace().collect();
        let Some(&first) = tokens.first() else {
            return false;
        };
        if first.contains('=') || first.contains('/') {
            return false;
        }
        match first {
            "ls" | "cat" | "head" | "tail" | "wc" | "pwd" | "which" | "whoami" | "uname"
            | "stat" | "file" => true,
            "rg" | "grep" => !tokens.iter().any(|t| t.starts_with("--pre")),
            "find" => !tokens.iter().any(|t| {
                matches!(
                    t.to_ascii_lowercase().as_str(),
                    "-delete"
                        | "-exec"
                        | "-execdir"
                        | "-ok"
                        | "-okdir"
                        | "-fls"
                        | "-fprint"
                        | "-fprint0"
                        | "-fprintf"
                )
            }),
            "git" => {
                let mut idx = 1;
                while idx < tokens.len() {
                    match tokens[idx] {
                        "--no-pager" => idx += 1,
                        "-C" => idx += 2,
                        sub => {
                            return matches!(
                                sub,
                                "status"
                                    | "diff"
                                    | "log"
                                    | "show"
                                    | "branch"
                                    | "rev-parse"
                                    | "ls-files"
                            );
                        }
                    }
                }
                false
            }
            "cargo" => {
                matches!(
                    tokens.get(1).copied(),
                    Some("check" | "clippy" | "metadata" | "version" | "--version")
                ) && !tokens.contains(&"--fix")
            }
            _ => false,
        }
    })
}

/// Extracts a normalized command prefix (e.g. `"cargo test"`, `"git status"`, `"ls"`)
/// for session-scoped command-prefix whitelisting when safe.
pub fn bash_command_prefix(command: &str) -> Option<String> {
    let trimmed = command.trim();
    if trimmed.is_empty()
        || host_shell_denial(trimmed).is_some()
        || PRIVILEGE_SHELL_RE.is_match(trimmed)
        || destructive_shell(trimmed)
        || NETWORK_SHELL_RE.is_match(trimmed)
    {
        return None;
    }
    let tokens: Vec<&str> = trimmed
        .split(|c: char| c.is_ascii_whitespace() || matches!(c, ';' | '|' | '&'))
        .filter(|s| !s.is_empty() && !s.contains('='))
        .collect();
    let first = (*tokens.first()?).rsplit('/').next()?;
    if first.is_empty() {
        return None;
    }
    let two_word = matches!(
        first,
        "git" | "cargo" | "swift" | "npm" | "pnpm" | "yarn" | "python" | "python3" | "uv" | "go"
    );
    if two_word
        && let Some(&second) = tokens.get(1)
        && !second.starts_with('-')
    {
        Some(format!("{first} {second}"))
    } else {
        Some(first.to_string())
    }
}

/// Deterministic workspace tools and ComputerUse support reusable tool-scoped approvals for the active session.
pub fn session_grant_key(tool: &str, input: &Value) -> Option<String> {
    if matches!(tool, "Write" | "Edit" | "ApplyPatch" | "ComputerUse") {
        return Some(format!("tool:{tool}"));
    }
    if tool == "Bash" {
        let cmd = str_field(input, "command").unwrap_or("");
        if !cmd.trim().is_empty()
            && host_shell_denial(cmd).is_none()
            && !NETWORK_SHELL_RE.is_match(cmd)
            && !PRIVILEGE_SHELL_RE.is_match(cmd)
            && !destructive_shell(cmd)
        {
            return Some("tool:Bash".into());
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
pub fn build_structured_approval_request(
    id: impl Into<String>,
    session_id: impl Into<String>,
    tool_name: &str,
    tool_use_id: impl Into<String>,
    input: &Value,
    cwd: Option<&str>,
    execution_tier: ExecutionTier,
    policy_source: Option<&str>,
) -> StructuredApprovalRequest {
    let mut paths_read = Vec::new();
    let mut paths_written = Vec::new();
    let mut network_hosts = Vec::new();
    let mut destructive = false;
    let mut reversible = true;
    let mut authority_required = ApprovalAuthority::WorkspaceWrite;

    let file_path = str_field(input, "file_path")
        .or_else(|| str_field(input, "path"))
        .or_else(|| str_field(input, "notebook_path"))
        .or_else(|| str_field(input, "target"));
    let url = str_field(input, "url");
    let command = str_field(input, "command");

    let lower = tool_name.to_ascii_lowercase();
    if lower.contains("computeruse") || lower.contains("computer_use") || lower.contains("agent_s")
    {
        authority_required = ApprovalAuthority::Privilege;
        destructive = true;
        reversible = false;
    } else if lower.contains("webfetch")
        || lower.contains("websearch")
        || lower.contains("inspect_url")
        || lower.contains("url")
    {
        authority_required = ApprovalAuthority::Network;
        if let Some(u) = url {
            network_hosts.extend(extract_hosts(u));
        }
        if lower.contains("submit") || lower.contains("urlscan") || lower.contains("virustotal") {
            authority_required = ApprovalAuthority::ExternalSubmission;
            reversible = false;
        }
    } else if lower.contains("bash") || lower.contains("powershell") || lower.contains("shell") {
        let cmd = command.unwrap_or("");
        if PRIVILEGE_SHELL_RE.is_match(cmd) {
            authority_required = ApprovalAuthority::Privilege;
            reversible = false;
        } else if NETWORK_SHELL_RE.is_match(cmd) {
            authority_required = ApprovalAuthority::Network;
            network_hosts.extend(extract_hosts(cmd));
        } else {
            authority_required = ApprovalAuthority::WorkspaceWrite;
        }
        if destructive_shell(cmd) {
            destructive = true;
            reversible = false;
        }
    } else if lower.contains("edit") || lower.contains("write") || lower.contains("notebook") {
        authority_required = ApprovalAuthority::WorkspaceWrite;
        if let Some(fp) = file_path {
            paths_written.push(fp.to_string());
            if let Some(root) = cwd
                && ensure_contained_path(Path::new(root), Path::new(fp)).is_err()
            {
                authority_required = ApprovalAuthority::OutsideWorkspace;
            }
        }
    } else if (lower.contains("read")
        || lower.contains("grep")
        || lower.contains("glob")
        || lower.contains("scan")
        || lower.contains("audit")
        || lower.contains("sbom")
        || lower.contains("taint"))
        && let Some(fp) = file_path
    {
        paths_read.push(fp.to_string());
        if let Some(root) = cwd
            && ensure_contained_path(Path::new(root), Path::new(fp)).is_err()
        {
            authority_required = ApprovalAuthority::OutsideWorkspace;
        }
    }

    let reason = if lower.contains("computeruse")
        || lower.contains("computer_use")
        || lower.contains("agent_s")
    {
        let goal = str_field(input, "instruction").unwrap_or("window observation");
        let target = str_field(input, "target_app").unwrap_or("(unspecified)");
        let request = str_field(input,"control_reason").map(str::to_owned).unwrap_or_else(||format!(
            "Observe {target} and send selected window pixels and extracted text to the vision provider for this request: {goal}"
        ));
        soteria_core::redaction::redact_secrets(&soteria_core::redaction::sanitize_terminal_text(
            &request,
        ))
    } else if let Some(cmd) = command {
        format!("Execute {tool_name}: {cmd}")
    } else if let Some(u) = url {
        format!("Access {u}")
    } else if let Some(fp) = file_path {
        format!("{tool_name} on {fp}")
    } else {
        format!("Invoke {tool_name}")
    };

    let mut choices = vec![ApprovalChoice::Deny, ApprovalChoice::AllowOnce];
    let allow_session_eligible = session_grant_key(tool_name, input).is_some()
        && (tool_name == "ComputerUse"
            || (authority_required != ApprovalAuthority::OutsideWorkspace
                && authority_required != ApprovalAuthority::Privilege
                && authority_required != ApprovalAuthority::ExternalSubmission
                && !destructive));
    if allow_session_eligible {
        choices.push(ApprovalChoice::AllowSession);
    }

    StructuredApprovalRequest {
        id: id.into(),
        session_id: session_id.into(),
        tool_name: tool_name.to_string(),
        tool_use_id: tool_use_id.into(),
        reason,
        authority_required,
        execution_tier,
        effects: ApprovalEffects {
            paths_read,
            paths_written,
            network_hosts,
            destructive,
            reversible,
        },
        policy_source: policy_source.unwrap_or("session-policy").into(),
        choices,
        created_at_ms: Utc::now().timestamp_millis(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn classifies_destructive_privilege_and_network_commands() {
        let req = build_structured_approval_request(
            "r1",
            "s1",
            "Bash",
            "tu1",
            &json!({"command": "sudo rm -rf /tmp/x"}),
            Some("/repo"),
            ExecutionTier::Host,
            None,
        );
        assert_eq!(req.authority_required, ApprovalAuthority::Privilege);
        assert!(req.effects.destructive);
        assert!(!req.effects.reversible);

        let net = build_structured_approval_request(
            "r2",
            "s1",
            "Bash",
            "tu2",
            &json!({"command": "curl https://api.example.com/v1"}),
            Some("/repo"),
            ExecutionTier::Host,
            None,
        );
        assert_eq!(net.authority_required, ApprovalAuthority::Network);
        assert_eq!(net.effects.network_hosts, vec!["api.example.com"]);

        let cu = build_structured_approval_request(
            "r3",
            "s1",
            "ComputerUse",
            "tu3",
            &json!({"instruction": "Open Google Chrome"}),
            Some("/repo"),
            ExecutionTier::Host,
            None,
        );
        assert_eq!(cu.authority_required, ApprovalAuthority::Privilege);
        assert!(cu.effects.destructive);
        assert!(!cu.effects.reversible);
        assert!(cu.reason.contains("vision provider"));
        assert!(cu.reason.contains("pixels and extracted text"));
        assert_eq!(
            cu.choices,
            vec![
                ApprovalChoice::Deny,
                ApprovalChoice::AllowOnce,
                ApprovalChoice::AllowSession
            ]
        );
        assert_eq!(
            session_grant_key("ComputerUse", &json!({})),
            Some("tool:ComputerUse".into())
        );
    }
}

#[test]
fn destructive_phrase_boundaries_prevent_grant_reuse() {
    for command in [
        "RM\t-Rf x",
        "git  reset\n--hard",
        "dd if=input",
        "drop\u{2003}table a",
    ] {
        assert!(destructive_shell(command));
        assert!(session_grant_key("Bash", &serde_json::json!({"command":command})).is_none());
    }
    assert!(!destructive_shell("platform -r"));
    assert!(!destructive_shell("git reset --harder"));
}

#[test]
fn safe_basic_shell_commands_allow_readonly_and_reject_mutations_or_redirections() {
    for safe in [
        "ls -la",
        "cat Cargo.toml",
        "rg PermissionMode crates/",
        "find crates -name '*.rs'",
        "git status && git diff --stat",
        "cargo check -p soteria-security",
    ] {
        assert!(is_safe_basic_shell_command(safe), "expected safe: {safe}");
    }
    for unsafe_cmd in [
        "ls > out.txt",
        "cat $(whoami)",
        "find . -delete",
        "find . -exec rm {} ;",
        "git commit -m test",
        "git push origin main",
        "cargo clippy --fix",
        "cargo build",
        "rm foo.txt",
        "python3 -c 'open(\"a\",\"w\")'",
    ] {
        assert!(
            !is_safe_basic_shell_command(unsafe_cmd),
            "expected unsafe: {unsafe_cmd}"
        );
    }
    assert_eq!(
        bash_command_prefix("cargo check --workspace"),
        Some("cargo check".into())
    );
}
