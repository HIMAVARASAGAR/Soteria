//! Lifecycle hook configuration and trust-gated execution (`PreToolUse`, `PostToolUse`, `UserPromptSubmit`).

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use soteria_core::redaction::{redact_secrets, sanitize_terminal_text};
use soteria_security::child_env::child_environment;
use soteria_security::sandbox::sandboxed_command_async;
use soteria_security::trust::TrustMode;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::AsyncWriteExt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum HookEvent {
    PreToolUse,
    PostToolUse,
    UserPromptSubmit,
    Stop,
}

impl HookEvent {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PreToolUse => "PreToolUse",
            Self::PostToolUse => "PostToolUse",
            Self::UserPromptSubmit => "UserPromptSubmit",
            Self::Stop => "Stop",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key.trim() {
            "PreToolUse" | "pre_tool_use" => Some(Self::PreToolUse),
            "PostToolUse" | "post_tool_use" => Some(Self::PostToolUse),
            "UserPromptSubmit" | "user_prompt_submit" => Some(Self::UserPromptSubmit),
            "Stop" | "stop" => Some(Self::Stop),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HookSourceKind {
    User,
    Workspace,
    Plugin,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HookRule {
    pub event: HookEvent,
    pub matcher: Option<String>,
    pub command: String,
    pub timeout_secs: u64,
    pub source: String,
    pub source_kind: HookSourceKind,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookExecutionOutcome {
    pub blocked: bool,
    pub reason: Option<String>,
    pub stdout: String,
    pub stderr: String,
    pub hooks_run: usize,
    pub skipped_untrusted: usize,
}

/// Parses Claude/Soteria-compatible `hooks.json` documents.
pub fn parse_hooks_json(
    raw: &str,
    source: &str,
    source_kind: HookSourceKind,
) -> Result<Vec<HookRule>, String> {
    let val: Value = serde_json::from_str(raw).map_err(|e| format!("Invalid hooks.json: {e}"))?;
    let root = val.get("hooks").unwrap_or(&val);
    let Some(obj) = root.as_object() else {
        return Err("hooks.json root must be a JSON object.".into());
    };

    let mut rules = Vec::new();
    for (event_key, list_val) in obj {
        let Some(event) = HookEvent::from_key(event_key) else {
            continue;
        };
        let Some(arr) = list_val.as_array() else {
            continue;
        };
        for item in arr {
            let matcher = item
                .get("matcher")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned);

            if let Some(nested) = item.get("hooks").and_then(|v| v.as_array()) {
                for h in nested {
                    if let Some(rule) =
                        parse_single_hook_entry(h, event, &matcher, source, source_kind)
                    {
                        rules.push(rule);
                    }
                }
            } else if let Some(rule) =
                parse_single_hook_entry(item, event, &matcher, source, source_kind)
            {
                rules.push(rule);
            }
        }
    }
    Ok(rules)
}

fn parse_single_hook_entry(
    entry: &Value,
    event: HookEvent,
    matcher: &Option<String>,
    source: &str,
    source_kind: HookSourceKind,
) -> Option<HookRule> {
    let ty = entry
        .get("type")
        .and_then(|v| v.as_str())
        .unwrap_or("command");
    if ty != "command" {
        return None;
    }
    let command = entry
        .get("command")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_string();
    let timeout_secs = entry
        .get("timeout")
        .or_else(|| entry.get("timeoutSecs"))
        .and_then(|v| v.as_u64())
        .unwrap_or(10)
        .clamp(1, 30);
    Some(HookRule {
        event,
        matcher: matcher.clone(),
        command,
        timeout_secs,
        source: source.to_string(),
        source_kind,
        enabled: true,
    })
}

fn matcher_matches(pattern: Option<&str>, target: &str) -> bool {
    let Some(pat) = pattern.map(str::trim).filter(|s| !s.is_empty()) else {
        return true;
    };
    if pat == "*" || pat.eq_ignore_ascii_case(target) {
        return true;
    }
    if let Ok(re) = Regex::new(pat) {
        return re.is_match(target);
    }
    target.contains(pat)
}

#[derive(Clone, Default)]
pub struct HookRegistry {
    rules: Arc<Mutex<Vec<HookRule>>>,
}

impl HookRegistry {
    pub fn load(config_dir: &Path, workspace_dir: &Path) -> Self {
        let reg = Self::default();
        reg.reload(config_dir, workspace_dir, &[]);
        reg
    }

    pub fn reload(&self, config_dir: &Path, workspace_dir: &Path, plugin_rules: &[HookRule]) {
        let mut all = Vec::new();
        for (path, label, kind) in [
            (
                config_dir.join("hooks.json"),
                "user:hooks.json".to_string(),
                HookSourceKind::User,
            ),
            (
                workspace_dir.join(".soteria").join("hooks.json"),
                "workspace:.soteria/hooks.json".to_string(),
                HookSourceKind::Workspace,
            ),
        ] {
            if let Ok(raw) = std::fs::read_to_string(&path)
                && let Ok(parsed) = parse_hooks_json(&raw, &label, kind)
            {
                all.extend(parsed);
            }
        }
        all.extend(plugin_rules.iter().cloned());
        *self.rules.lock().expect("hook rules") = all;
    }

    pub fn set_plugin_rules(&self, plugin_rules: Vec<HookRule>) {
        let mut g = self.rules.lock().expect("hook rules");
        g.retain(|r| r.source_kind != HookSourceKind::Plugin);
        g.extend(plugin_rules);
    }

    pub fn list(&self) -> Vec<HookRule> {
        self.rules.lock().expect("hook rules").clone()
    }

    pub fn set_enabled(&self, index: usize, enabled: bool) -> bool {
        let mut g = self.rules.lock().expect("hook rules");
        if let Some(rule) = g.get_mut(index) {
            rule.enabled = enabled;
            true
        } else {
            false
        }
    }

    pub fn summary_by_event(&self) -> BTreeMap<String, usize> {
        let mut map = BTreeMap::new();
        for rule in self.rules.lock().expect("hook rules").iter() {
            if rule.enabled {
                *map.entry(rule.event.as_str().to_string()).or_insert(0) += 1;
            }
        }
        map
    }

    pub async fn run_hooks(
        &self,
        event: HookEvent,
        target_name: &str,
        payload: Value,
        cwd: &Path,
        trust_mode: TrustMode,
    ) -> HookExecutionOutcome {
        let matching: Vec<HookRule> = {
            let g = self.rules.lock().expect("hook rules");
            g.iter()
                .filter(|r| {
                    r.enabled
                        && r.event == event
                        && matcher_matches(r.matcher.as_deref(), target_name)
                })
                .cloned()
                .collect()
        };

        let mut hooks_run = 0usize;
        let mut skipped_untrusted = 0usize;
        let mut stdout_acc = String::new();
        let mut stderr_acc = String::new();

        for rule in matching {
            // Workspace hooks require explicit Trusted mode.
            if trust_mode != TrustMode::Trusted {
                skipped_untrusted += 1;
                continue;
            }
            hooks_run += 1;
            let res = run_single_hook(&rule, target_name, &payload, cwd).await;
            match res {
                Ok(out) => {
                    if !out.stdout.is_empty() {
                        if !stdout_acc.is_empty() {
                            stdout_acc.push('\n');
                        }
                        stdout_acc.push_str(&out.stdout);
                    }
                    if !out.stderr.is_empty() {
                        if !stderr_acc.is_empty() {
                            stderr_acc.push('\n');
                        }
                        stderr_acc.push_str(&out.stderr);
                    }
                    if out.blocked {
                        return HookExecutionOutcome {
                            blocked: true,
                            reason: out.reason,
                            stdout: stdout_acc,
                            stderr: stderr_acc,
                            hooks_run,
                            skipped_untrusted,
                        };
                    }
                }
                Err(err) => {
                    if !stderr_acc.is_empty() {
                        stderr_acc.push('\n');
                    }
                    stderr_acc.push_str(&err);
                    if matches!(event, HookEvent::PreToolUse | HookEvent::UserPromptSubmit) {
                        return HookExecutionOutcome {
                            blocked: true,
                            reason: Some(err),
                            stdout: stdout_acc,
                            stderr: stderr_acc,
                            hooks_run,
                            skipped_untrusted,
                        };
                    }
                }
            }
        }

        HookExecutionOutcome {
            blocked: false,
            reason: None,
            stdout: stdout_acc,
            stderr: stderr_acc,
            hooks_run,
            skipped_untrusted,
        }
    }
}

struct SingleHookOutput {
    blocked: bool,
    reason: Option<String>,
    stdout: String,
    stderr: String,
}

async fn run_single_hook(
    rule: &HookRule,
    target_name: &str,
    payload: &Value,
    cwd: &Path,
) -> Result<SingleHookOutput, String> {
    let mut cmd = sandboxed_command_async(
        cwd,
        "/bin/sh",
        &["-c", &rule.command],
        soteria_security::sandbox::WorkspaceAccess::ReadOnly,
    )
    .map_err(|err| format!("Hook sandbox unavailable: {err}"))?;
    cmd.current_dir(cwd)
        .env_clear()
        .envs(child_environment())
        .env("SOTERIA_HOOK_EVENT", rule.event.as_str())
        .env("SOTERIA_TOOL_NAME", target_name)
        .env("SOTERIA_WORKSPACE_DIR", cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Hook `{}` failed to spawn: {e}", rule.source))?;

    if let Some(mut stdin) = child.stdin.take() {
        let input_bytes = serde_json::to_vec(&json!({
            "hook_event_name": rule.event.as_str(),
            "tool_name": target_name,
            "cwd": cwd.display().to_string(),
            "payload": payload,
        }))
        .unwrap_or_default();
        let _ = stdin.write_all(&input_bytes).await;
    }

    let output = tokio::time::timeout(
        Duration::from_secs(rule.timeout_secs),
        child.wait_with_output(),
    )
    .await
    .map_err(|_| {
        format!(
            "Hook `{}` timed out after {}s",
            rule.source, rule.timeout_secs
        )
    })?
    .map_err(|e| format!("Hook `{}` wait error: {e}", rule.source))?;

    let stdout_raw = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr_raw = String::from_utf8_lossy(&output.stderr).to_string();
    let stdout = sanitize_terminal_text(&redact_secrets(&stdout_raw))
        .trim()
        .to_string();
    let stderr = sanitize_terminal_text(&redact_secrets(&stderr_raw))
        .trim()
        .to_string();
    let code = output.status.code().ok_or_else(|| {
        format!(
            "Hook {} terminated before returning a decision",
            rule.source
        )
    })?;

    let mut blocked = code == 2;
    let mut reason = if blocked {
        Some(if !stderr.is_empty() {
            stderr.clone()
        } else if !stdout.is_empty() {
            stdout.clone()
        } else {
            format!("Blocked by {} hook ({})", rule.event.as_str(), rule.source)
        })
    } else {
        None
    };

    if let Ok(json_out) = serde_json::from_str::<Value>(&stdout_raw) {
        let decision = json_out
            .get("decision")
            .or_else(|| {
                json_out
                    .get("hookSpecificOutput")
                    .and_then(|v| v.get("permissionDecision"))
            })
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if matches!(decision, "deny" | "block") {
            blocked = true;
            reason = json_out
                .get("reason")
                .or_else(|| {
                    json_out
                        .get("hookSpecificOutput")
                        .and_then(|v| v.get("permissionDecisionReason"))
                })
                .and_then(|v| v.as_str())
                .map(ToOwned::to_owned)
                .or(reason);
        }
    }

    Ok(SingleHookOutput {
        blocked,
        reason,
        stdout,
        stderr,
    })
}

pub fn hooks_dir_display(config_dir: &Path, workspace_dir: &Path) -> Vec<PathBuf> {
    vec![
        config_dir.join("hooks.json"),
        workspace_dir.join(".soteria").join("hooks.json"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_claude_and_flat_hook_schemas() {
        let claude = r#"{
          "hooks": {
            "PreToolUse": [
              {
                "matcher": "Bash|Edit",
                "hooks": [{ "type": "command", "command": "echo check", "timeout": 5 }]
              }
            ]
          }
        }"#;
        let rules = parse_hooks_json(claude, "test", HookSourceKind::Plugin).unwrap();
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].event, HookEvent::PreToolUse);
        assert_eq!(rules[0].matcher.as_deref(), Some("Bash|Edit"));
        assert_eq!(rules[0].timeout_secs, 5);
        assert!(matcher_matches(rules[0].matcher.as_deref(), "Bash"));
        assert!(!matcher_matches(rules[0].matcher.as_deref(), "Read"));
    }
}
