//! Plugin manifest, discovery, installation, enable/disable, trust gating, and component loading
//! (commands, skills, agents, hooks, MCP servers).

use crate::hooks::{HookRule, HookSourceKind, parse_hooks_json};
use crate::mcp::{McpServerConfig, load_mcp_configs_from_file};
use crate::skills::{SkillDefinition, discover_skills_in_dir};
use serde::{Deserialize, Serialize};
use soteria_security::child_env::child_environment;
use soteria_security::trust::TrustMode;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginManifest {
    pub name: String,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub author: Option<serde_json::Value>,
    #[serde(default)]
    pub license: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginScope {
    User,
    Workspace,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginCommandDef {
    pub plugin_name: String,
    pub command_name: String,
    pub description: String,
    pub body: String,
    pub source_path: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginAgentDef {
    pub plugin_name: String,
    pub agent_name: String,
    pub description: String,
    pub prompt: String,
    pub source_path: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct InstalledPluginRecord {
    pub name: String,
    pub install_path: PathBuf,
    pub source: String,
    pub scope: PluginScope,
    pub enabled: bool,
    pub installed_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadedPlugin {
    pub name: String,
    pub version: Option<String>,
    pub description: Option<String>,
    pub source: String,
    pub install_path: PathBuf,
    pub scope: PluginScope,
    pub enabled: bool,
    pub trusted: bool,
    pub commands: Vec<PluginCommandDef>,
    pub skills: Vec<SkillDefinition>,
    pub agents: Vec<PluginAgentDef>,
    pub hooks: Vec<HookRule>,
    pub mcp_servers: BTreeMap<String, McpServerConfig>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct InstalledPluginsFile {
    #[serde(default)]
    plugins: Vec<InstalledPluginRecord>,
}

fn validate_plugin_name(name: &str) -> Result<(), String> {
    let valid = !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.');
    if !valid || name.contains("..") {
        return Err(format!("Invalid plugin name `{name}`."));
    }
    Ok(())
}

pub fn load_plugin_manifest(root: &Path) -> Result<PluginManifest, String> {
    for rel in [
        ".claude-plugin/plugin.json",
        "soteria-plugin.json",
        "plugin.json",
    ] {
        let candidate = root.join(rel);
        if candidate.is_file() {
            let raw = std::fs::read_to_string(&candidate)
                .map_err(|e| format!("Failed reading {}: {e}", candidate.display()))?;
            let manifest: PluginManifest = serde_json::from_str(&raw)
                .map_err(|e| format!("Malformed manifest {}: {e}", candidate.display()))?;
            validate_plugin_name(&manifest.name)?;
            return Ok(manifest);
        }
    }
    Err(format!(
        "No plugin manifest (.claude-plugin/plugin.json or soteria-plugin.json) found in {}",
        root.display()
    ))
}

fn discover_markdown_commands(plugin_name: &str, dir: &Path) -> Vec<PluginCommandDef> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    let mut out = Vec::new();
    for e in entries {
        let p = e.path();
        if p.extension().and_then(|s| s.to_str()) == Some("md")
            && p.is_file()
            && let Ok(raw) = std::fs::read_to_string(&p)
        {
            let stem = p
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("cmd")
                .to_string();
            let desc = raw
                .lines()
                .find(|l| l.starts_with("description:") || l.starts_with("# "))
                .map(|l| {
                    l.trim_start_matches("description:")
                        .trim_start_matches("# ")
                        .trim()
                        .to_string()
                })
                .unwrap_or_else(|| format!("Plugin command from {plugin_name}"));
            out.push(PluginCommandDef {
                plugin_name: plugin_name.to_string(),
                command_name: format!("{plugin_name}:{stem}"),
                description: desc,
                body: raw,
                source_path: p,
            });
        }
    }
    out
}

fn discover_markdown_agents(plugin_name: &str, dir: &Path) -> Vec<PluginAgentDef> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    let mut out = Vec::new();
    for e in entries {
        let p = e.path();
        if p.extension().and_then(|s| s.to_str()) == Some("md")
            && p.is_file()
            && let Ok(raw) = std::fs::read_to_string(&p)
        {
            let stem = p
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("agent")
                .to_string();
            let desc = raw
                .lines()
                .find(|l| l.starts_with("description:") || l.starts_with("# "))
                .map(|l| {
                    l.trim_start_matches("description:")
                        .trim_start_matches("# ")
                        .trim()
                        .to_string()
                })
                .unwrap_or_else(|| format!("Plugin agent {stem}"));
            out.push(PluginAgentDef {
                plugin_name: plugin_name.to_string(),
                agent_name: stem,
                description: desc,
                prompt: raw,
                source_path: p,
            });
        }
    }
    out
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dst).map_err(|e| format!("create dir {}: {e}", dst.display()))?;
    for entry in std::fs::read_dir(src).map_err(|e| format!("read dir {}: {e}", src.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let src_path = entry.path();
        let file_name = entry.file_name();
        if file_name == ".git" || file_name == "node_modules" || file_name == "target" {
            continue;
        }
        let dst_path = dst.join(file_name);
        let meta = std::fs::symlink_metadata(&src_path).map_err(|e| e.to_string())?;
        if meta.file_type().is_symlink() {
            // Skip external symlinks during install for safety.
            continue;
        }
        if meta.is_dir() {
            copy_dir_recursive(&src_path, &dst_path)?;
        } else {
            std::fs::copy(&src_path, &dst_path).map_err(|e| {
                format!("copy {} -> {}: {e}", src_path.display(), dst_path.display())
            })?;
        }
    }
    Ok(())
}

#[derive(Clone)]
pub struct PluginManager {
    config_dir: PathBuf,
    workspace_dir: PathBuf,
    plugins: Arc<Mutex<Vec<LoadedPlugin>>>,
}

impl PluginManager {
    pub fn load(config_dir: &Path, workspace_dir: &Path, trust_mode: TrustMode) -> Self {
        let mgr = Self {
            config_dir: config_dir.to_path_buf(),
            workspace_dir: workspace_dir.to_path_buf(),
            plugins: Arc::new(Mutex::new(Vec::new())),
        };
        mgr.reload(trust_mode);
        mgr
    }

    fn registry_path(&self) -> PathBuf {
        self.config_dir.join("plugins").join("installed.json")
    }

    fn cache_root(&self) -> PathBuf {
        self.config_dir.join("plugins").join("cache")
    }

    fn load_records(&self) -> Vec<InstalledPluginRecord> {
        let path = self.registry_path();
        let Ok(raw) = std::fs::read_to_string(&path) else {
            return Vec::new();
        };
        serde_json::from_str::<InstalledPluginsFile>(&raw)
            .map(|f| f.plugins)
            .unwrap_or_default()
    }

    fn save_records(&self, records: &[InstalledPluginRecord]) -> Result<(), String> {
        let path = self.registry_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let body = serde_json::to_string_pretty(&InstalledPluginsFile {
            plugins: records.to_vec(),
        })
        .map_err(|e| e.to_string())?;
        std::fs::write(&path, body).map_err(|e| e.to_string())
    }

    pub fn reload(&self, trust_mode: TrustMode) {
        let mut loaded = Vec::new();
        for rec in self.load_records() {
            let trusted = rec.scope == PluginScope::User || trust_mode == TrustMode::Trusted;
            if let Some(p) = Self::inspect_plugin_dir(
                &rec.install_path,
                &rec.source,
                rec.scope,
                rec.enabled,
                trusted,
            ) {
                loaded.push(p);
            }
        }

        // Discover workspace-local plugins inside `.soteria/plugins/*`.
        let ws_plugins_dir = self.workspace_dir.join(".soteria").join("plugins");
        if let Ok(rd) = std::fs::read_dir(&ws_plugins_dir) {
            let mut dirs: Vec<_> = rd.flatten().collect();
            dirs.sort_by_key(|d| d.file_name());
            for d in dirs {
                if d.path().is_dir() {
                    let trusted = trust_mode == TrustMode::Trusted;
                    if let Some(p) = Self::inspect_plugin_dir(
                        &d.path(),
                        "workspace:.soteria/plugins",
                        PluginScope::Workspace,
                        true,
                        trusted,
                    ) && !loaded.iter().any(|existing| existing.name == p.name)
                    {
                        loaded.push(p);
                    }
                }
            }
        }
        *self.plugins.lock().expect("plugins mutex") = loaded;
    }

    fn inspect_plugin_dir(
        dir: &Path,
        source: &str,
        scope: PluginScope,
        enabled: bool,
        trusted: bool,
    ) -> Option<LoadedPlugin> {
        let manifest = load_plugin_manifest(dir).ok()?;
        let commands = discover_markdown_commands(&manifest.name, &dir.join("commands"));
        let skills = discover_skills_in_dir(&dir.join("skills"));
        let agents = discover_markdown_agents(&manifest.name, &dir.join("agents"));
        let hooks = if enabled && trusted {
            let hpath = dir.join("hooks").join("hooks.json");
            std::fs::read_to_string(&hpath)
                .ok()
                .and_then(|raw| {
                    parse_hooks_json(
                        &raw,
                        &format!("plugin:{}", manifest.name),
                        if scope == PluginScope::Workspace {
                            HookSourceKind::Workspace
                        } else {
                            HookSourceKind::Plugin
                        },
                    )
                    .ok()
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let mcp_servers = if enabled && trusted {
            load_mcp_configs_from_file(&dir.join(".mcp.json"))
        } else {
            BTreeMap::new()
        };

        Some(LoadedPlugin {
            name: manifest.name,
            version: manifest.version,
            description: manifest.description,
            source: source.to_string(),
            install_path: dir.to_path_buf(),
            scope,
            enabled,
            trusted,
            commands,
            skills,
            agents,
            hooks,
            mcp_servers,
        })
    }

    pub fn install_local(
        &self,
        source_dir: &Path,
        trust_mode: TrustMode,
    ) -> Result<LoadedPlugin, String> {
        let manifest = load_plugin_manifest(source_dir)?;
        let dest = self.cache_root().join(&manifest.name);
        if dest.exists() {
            std::fs::remove_dir_all(&dest).map_err(|e| e.to_string())?;
        }
        copy_dir_recursive(source_dir, &dest)?;

        let mut records = self.load_records();
        records.retain(|r| r.name != manifest.name);
        records.push(InstalledPluginRecord {
            name: manifest.name.clone(),
            install_path: dest.clone(),
            source: source_dir.display().to_string(),
            scope: PluginScope::User,
            enabled: true,
            installed_at: chrono::Utc::now().to_rfc3339(),
        });
        self.save_records(&records)?;
        self.reload(trust_mode);
        self.list()
            .into_iter()
            .find(|p| p.name == manifest.name)
            .ok_or_else(|| "Installed plugin failed to reload.".into())
    }

    pub fn install_git(
        &self,
        repo_url: &str,
        trust_mode: TrustMode,
    ) -> Result<LoadedPlugin, String> {
        if !(repo_url.starts_with("https://")
            || repo_url.starts_with("http://")
            || repo_url.starts_with("file://"))
        {
            return Err("Git plugin source must use https://, http://, or file://".into());
        }
        let staging = self
            .config_dir
            .join("plugins")
            .join(format!(".staging-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
        let out = Command::new("git")
            .env_clear()
            .envs(child_environment())
            .args(["clone", "--depth", "1", "--", repo_url])
            .arg(&staging)
            .output()
            .map_err(|e| format!("Failed spawning git clone: {e}"))?;
        if !out.status.success() {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(format!(
                "git clone failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        let installed = self.install_local(&staging, trust_mode);
        let _ = std::fs::remove_dir_all(&staging);
        installed
    }

    pub fn set_enabled(
        &self,
        name: &str,
        enabled: bool,
        trust_mode: TrustMode,
    ) -> Result<(), String> {
        let mut records = self.load_records();
        let Some(rec) = records.iter_mut().find(|r| r.name == name) else {
            return Err(format!(
                "Plugin `{name}` is not installed in user registry."
            ));
        };
        rec.enabled = enabled;
        self.save_records(&records)?;
        self.reload(trust_mode);
        Ok(())
    }

    pub fn remove(&self, name: &str, trust_mode: TrustMode) -> Result<bool, String> {
        let mut records = self.load_records();
        let before = records.len();
        if let Some(rec) = records.iter().find(|r| r.name == name)
            && rec.install_path.starts_with(self.cache_root())
            && rec.install_path.exists()
        {
            let _ = std::fs::remove_dir_all(&rec.install_path);
        }
        records.retain(|r| r.name != name);
        let removed = records.len() != before;
        if removed {
            self.save_records(&records)?;
            self.reload(trust_mode);
        }
        Ok(removed)
    }

    pub fn list(&self) -> Vec<LoadedPlugin> {
        self.plugins.lock().expect("plugins mutex").clone()
    }

    pub fn active_commands(&self) -> Vec<PluginCommandDef> {
        self.plugins
            .lock()
            .expect("plugins mutex")
            .iter()
            .filter(|p| p.enabled)
            .flat_map(|p| p.commands.iter().cloned())
            .collect()
    }

    pub fn active_skills(&self) -> Vec<SkillDefinition> {
        self.plugins
            .lock()
            .expect("plugins mutex")
            .iter()
            .filter(|p| p.enabled)
            .flat_map(|p| p.skills.iter().cloned())
            .collect()
    }

    pub fn active_hooks(&self) -> Vec<HookRule> {
        self.plugins
            .lock()
            .expect("plugins mutex")
            .iter()
            .filter(|p| p.enabled && p.trusted)
            .flat_map(|p| p.hooks.iter().cloned())
            .collect()
    }

    pub fn active_mcp_servers(&self) -> Vec<(String, BTreeMap<String, McpServerConfig>)> {
        self.plugins
            .lock()
            .expect("plugins mutex")
            .iter()
            .filter(|p| p.enabled && p.trusted && !p.mcp_servers.is_empty())
            .map(|p| (p.name.clone(), p.mcp_servers.clone()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn installs_loads_disables_and_removes_local_plugin() {
        let base = std::env::temp_dir().join(format!("soteria-plugin-{}", Uuid::new_v4()));
        let cfg = base.join("cfg");
        let ws = base.join("ws");
        let src = base.join("sample-plugin");
        std::fs::create_dir_all(src.join(".claude-plugin")).unwrap();
        std::fs::create_dir_all(src.join("commands")).unwrap();
        std::fs::create_dir_all(src.join("skills/sec-audit")).unwrap();
        std::fs::create_dir_all(src.join("hooks")).unwrap();
        std::fs::create_dir_all(&ws).unwrap();

        std::fs::write(
            src.join(".claude-plugin/plugin.json"),
            r#"{"name":"sec-kit","version":"0.2.0","description":"Security helpers"}"#,
        )
        .unwrap();
        std::fs::write(
            src.join("commands/scan.md"),
            "# Quick Scan\nRun quick checks",
        )
        .unwrap();
        std::fs::write(
            src.join("skills/sec-audit/SKILL.md"),
            "description: Audit workflow\nCheck boundaries.",
        )
        .unwrap();
        std::fs::write(
            src.join("hooks/hooks.json"),
            r#"{"hooks":{"PreToolUse":[{"matcher":"Bash","hooks":[{"type":"command","command":"echo ok"}]}]}}"#,
        )
        .unwrap();

        let mgr = PluginManager::load(&cfg, &ws, TrustMode::Trusted);
        let installed = mgr.install_local(&src, TrustMode::Trusted).unwrap();
        assert_eq!(installed.name, "sec-kit");
        assert_eq!(installed.commands.len(), 1);
        assert_eq!(installed.skills.len(), 1);
        assert_eq!(installed.hooks.len(), 1);

        mgr.set_enabled("sec-kit", false, TrustMode::Trusted)
            .unwrap();
        assert!(mgr.active_commands().is_empty());

        assert!(mgr.remove("sec-kit", TrustMode::Trusted).unwrap());
        assert!(mgr.list().is_empty());
        let _ = std::fs::remove_dir_all(&base);
    }
}
