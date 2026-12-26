//! Deterministic zero-LLM workbench CLI subcommands (`src/cli/workbenchCli.ts`).

use anyhow::{Context, Result};
use clap::Subcommand;
use soteria_storage::StorageDb;
use soteria_workbench::{
    UnifiedScanMode, build_investigation_from_scan, format_capability_report, inspect_artifact,
    inspect_security_log, inspect_url_pipeline, probe_host_capabilities, render_markdown_report,
    render_sarif_report, run_deterministic_security_scan,
};
use std::path::PathBuf;

#[derive(Debug, Subcommand)]
pub enum WorkbenchCommand {
    /// Probe host capabilities and execution environments
    Capabilities {
        #[arg(long)]
        json: bool,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Run deterministic zero-LLM security scanners (code, secrets, taint, container, deps, all)
    Scan {
        /// Scanner mode (code|secrets|taint|container|deps|all)
        #[arg(default_value = "all")]
        mode: String,
        /// Target file or directory
        path: Option<PathBuf>,
        #[arg(long)]
        offline: bool,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        sarif: bool,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Safely inspect URL/DNS/HTTP metadata with SSRF enforcement
    InspectUrl {
        url: String,
        #[arg(long)]
        get: bool,
        #[arg(long)]
        allow_private: bool,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Safely inspect binary or archive artifact without extraction or execution
    InspectArtifact {
        path: PathBuf,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Safely inspect and sanitize security log file (strips ANSI & secrets)
    InspectLog {
        path: PathBuf,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Generate Markdown, JSON, or SARIF 2.1.0 workbench report
    Report {
        #[arg(long, default_value = "markdown")]
        format: String,
        path: Option<PathBuf>,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Export deterministic semantic event ledger for a session ID
    Evidence {
        session_id: String,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Run the single-writer SQLite WAL & UDS background daemon for Soteria.app
    Daemon(crate::daemon::DaemonArgs),
    /// Open or focus the macOS Soteria.app desktop interface
    App {
        /// Optional project folder to open
        path: Option<PathBuf>,
    },
}

fn emit_output(content: &str, out: Option<&PathBuf>) -> Result<()> {
    if let Some(p) = out {
        if let Some(parent) = p.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(p, content).with_context(|| format!("write {}", p.display()))?;
        println!("Wrote output to {}", p.display());
    } else {
        println!("{content}");
    }
    Ok(())
}

pub async fn run_workbench_subcommand(cmd: WorkbenchCommand, storage: &StorageDb) -> Result<i32> {
    match cmd {
        WorkbenchCommand::Daemon(_) | WorkbenchCommand::App { .. } => {
            unreachable!("handled before StorageDb open in main")
        }
        WorkbenchCommand::Capabilities { json, out } => {
            let report = probe_host_capabilities();
            let text = if json {
                serde_json::to_string_pretty(&report)?
            } else {
                format_capability_report(&report)
            };
            emit_output(&text, out.as_ref())?;
            Ok(0)
        }
        WorkbenchCommand::Scan {
            mode,
            path,
            offline,
            json,
            sarif,
            out,
        } => {
            let (parsed_mode, target) = if let Some(m) = UnifiedScanMode::from_cli_str(&mode) {
                (m, path.unwrap_or_else(|| PathBuf::from(".")))
            } else {
                (UnifiedScanMode::All, PathBuf::from(mode))
            };
            let scan = run_deterministic_security_scan(&target, parsed_mode, offline)
                .await
                .map_err(|e| anyhow::anyhow!(e))?;
            let inv = build_investigation_from_scan(&scan);
            let output = if sarif {
                serde_json::to_string_pretty(&render_sarif_report(&inv))?
            } else if json {
                serde_json::to_string_pretty(&scan)?
            } else {
                render_markdown_report(&inv, &scan.limitations)
            };
            emit_output(&output, out.as_ref())?;
            let criticals = scan
                .counts_by_severity
                .get("CRITICAL")
                .copied()
                .unwrap_or(0);
            Ok(if criticals > 0 { 2 } else { 0 })
        }
        WorkbenchCommand::InspectUrl {
            url,
            get,
            allow_private,
            json,
            out,
        } => {
            let res = inspect_url_pipeline(&url, allow_private, get)
                .await
                .map_err(|e| anyhow::anyhow!(e))?;
            let text = if json {
                serde_json::to_string_pretty(&res)?
            } else {
                render_markdown_report(&res.investigation, &res.errors)
            };
            emit_output(&text, out.as_ref())?;
            Ok(0)
        }
        WorkbenchCommand::InspectArtifact { path, json, out } => {
            let res = inspect_artifact(&path).map_err(|e| anyhow::anyhow!(e))?;
            let text = if json {
                serde_json::to_string_pretty(&res)?
            } else {
                format!(
                    "Artifact: {}\nType: {}\nSize: {} B\nSHA-256: {}\nArchive entries: {}\nZip bomb flagged: {}",
                    res.file_path,
                    res.magic_type,
                    res.size_bytes,
                    res.sha256,
                    res.archive_entries.len(),
                    res.zip_bomb_flagged
                )
            };
            emit_output(&text, out.as_ref())?;
            Ok(0)
        }
        WorkbenchCommand::InspectLog { path, json, out } => {
            let res = inspect_security_log(&path).map_err(|e| anyhow::anyhow!(e))?;
            let text = if json {
                serde_json::to_string_pretty(&res)?
            } else {
                format!(
                    "Log: {}\nLines: {} (error/auth: {})\nTop IPs: {:?}\n\n{}",
                    res.file_path,
                    res.total_lines,
                    res.error_lines,
                    res.top_ips,
                    res.sanitized_excerpt.join("\n")
                )
            };
            emit_output(&text, out.as_ref())?;
            Ok(0)
        }
        WorkbenchCommand::Report { format, path, out } => {
            let target = path.unwrap_or_else(|| PathBuf::from("."));
            let scan = run_deterministic_security_scan(&target, UnifiedScanMode::All, true)
                .await
                .map_err(|e| anyhow::anyhow!(e))?;
            let inv = build_investigation_from_scan(&scan);
            let output = match format.to_ascii_lowercase().as_str() {
                "sarif" => serde_json::to_string_pretty(&render_sarif_report(&inv))?,
                "json" => serde_json::to_string_pretty(&inv)?,
                _ => render_markdown_report(&inv, &scan.limitations),
            };
            emit_output(&output, out.as_ref())?;
            Ok(0)
        }
        WorkbenchCommand::Evidence { session_id, out } => {
            let events = storage
                .load_semantic_events(&session_id)
                .map_err(|e| anyhow::anyhow!(e))?;
            let replayed = storage
                .replay_session_workbench(&session_id)
                .map_err(|e| anyhow::anyhow!(e))?;
            let payload = serde_json::json!({
                "sessionId": session_id,
                "eventCount": events.len(),
                "workbenchState": replayed,
                "events": events,
            });
            emit_output(&serde_json::to_string_pretty(&payload)?, out.as_ref())?;
            Ok(0)
        }
    }
}
