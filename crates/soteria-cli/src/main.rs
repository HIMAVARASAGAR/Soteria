//! Soteria CLI binary entrypoint wiring authoritative runtime, storage, provider, and Ratatui TUI.

mod daemon;
mod workbench_cli;

use anyhow::{Context, Result};
use clap::Parser;
use soteria_core::events::{RuntimeEvent, StreamDeltaKind};
use soteria_core::theme::SoteriaPaletteId;
use soteria_providers::{ProviderAdapter, ResolvedProviderConfig, build_provider_adapter};
use soteria_runtime::AgentSessionRuntime;
use soteria_security::trust::TrustMode;
use soteria_storage::{StorageDb, resolve_config_dir};
use soteria_tui::{RunTuiOptions, run_interactive_tui};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use workbench_cli::{WorkbenchCommand, run_workbench_subcommand};

#[derive(Debug, Parser)]
#[command(
    name = "soteria",
    version,
    about = "Soteria: native Rust agentic coding terminal and deterministic cybersecurity workbench"
)]
struct Cli {
    /// Non-interactive print mode query
    #[arg(short = 'p', long = "print")]
    print: Option<String>,

    /// Explicit config directory (overrides SOTERIA_CONFIG_DIR / CLAUDE_CONFIG_DIR)
    #[arg(long = "config-dir")]
    config_dir: Option<PathBuf>,

    /// Workspace directory (defaults to current working directory)
    #[arg(long = "cwd")]
    cwd: Option<PathBuf>,

    /// Theme name or legacy alias (lavender, paper, obsidian, midnight, ember, jade, dusk, retro)
    #[arg(long = "theme")]
    theme: Option<String>,

    /// Start in strict read-only inspection authority (no Trust dialog prompt)
    #[arg(long = "trust-read-only")]
    trust_read_only: bool,

    /// Automatically accept workspace trust for this session (only with explicit flag)
    #[arg(long = "trust-accept")]
    trust_accept: bool,

    /// Resume an existing session ID from local SQLite history
    #[arg(long = "resume")]
    resume: Option<String>,

    /// Permit requests for native AX input for this exact macOS bundle ID. Each action still needs approval.
    #[arg(long = "control-app", value_name = "BUNDLE_ID")]
    control_apps: Vec<String>,

    /// Disable terminal mouse capture
    #[arg(long = "no-mouse")]
    no_mouse: bool,

    /// Deterministic zero-LLM workbench subcommands
    #[command(subcommand)]
    command: Option<WorkbenchCommand>,
}

#[tokio::main]
async fn main() -> Result<()> {
    if std::env::args().nth(1).as_deref() == Some("--cu-browser") {
        std::process::exit(soteria_agent_s::macos_native::run_private_browser());
    }
    if std::env::args().nth(1).as_deref() == Some("--cu-hud") {
        std::process::exit(soteria_agent_s::macos_native::run_cu_hud_process());
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .with_writer(std::io::stderr)
        .init();

    // Backwards-compatible argv[0] dispatch if invoked via a `soteria-daemon` symlink.
    if std::env::args()
        .next()
        .as_deref()
        .and_then(|p| std::path::Path::new(p).file_name())
        .and_then(|n| n.to_str())
        == Some("soteria-daemon")
    {
        #[derive(Parser)]
        struct LegacyDaemonCli {
            #[command(flatten)]
            args: daemon::DaemonArgs,
        }
        let legacy = LegacyDaemonCli::parse();
        return daemon::run_daemon(legacy.args, None).await;
    }

    let cli = Cli::parse();

    if let Some(WorkbenchCommand::Daemon(daemon_args)) = cli.command {
        return daemon::run_daemon(daemon_args, cli.config_dir).await;
    }
    if let Some(WorkbenchCommand::App { path }) = cli.command {
        return launch_macos_app(path.or(cli.cwd));
    }

    let cwd = match cli.cwd {
        Some(p) => p,
        None => std::env::current_dir().context("resolve current directory")?,
    };
    let cwd = std::fs::canonicalize(&cwd).unwrap_or(cwd);

    let config_dir = cli.config_dir.unwrap_or_else(resolve_config_dir);
    let storage = StorageDb::open_in_dir(&config_dir)
        .with_context(|| format!("open storage DB in {}", config_dir.display()))?;

    if let Some(subcmd) = cli.command {
        let code = run_workbench_subcommand(subcmd, &storage).await?;
        if code != 0 {
            std::process::exit(code);
        }
        return Ok(());
    }

    let prefs = storage.load_preferences().unwrap_or_default();

    let palette = cli
        .theme
        .as_deref()
        .and_then(SoteriaPaletteId::from_name_or_alias)
        .or(prefs.theme)
        .unwrap_or(SoteriaPaletteId::Lavender);

    let cwd = if let Some(id) = &cli.resume {
        let record = storage.session(id)?.context("Conversation not found")?;
        std::fs::canonicalize(record.cwd).context("resolve saved workspace")?
    } else {
        cwd
    };
    let decision = storage.workspace_decision(&cwd)?;
    let (initial_trust, show_trust_dialog) = if cli.trust_read_only {
        (TrustMode::ReadOnly, false)
    } else if cli.trust_accept || decision == Some(true) {
        (TrustMode::Trusted, false)
    } else if decision == Some(false) {
        (TrustMode::ReadOnly, false)
    } else {
        (TrustMode::UntrustedReadOnly, true)
    };

    let is_slash_print = cli
        .print
        .as_deref()
        .is_some_and(|s| s.trim_start().starts_with('/'));
    let mut startup_notice = None;
    let saved = if is_slash_print {
        Ok(None)
    } else {
        soteria_runtime::profiles::saved_provider(&storage, cli.resume.as_deref().unwrap_or(""))
    };
    let provider: Option<Arc<dyn ProviderAdapter>> = match saved {
        Ok(Some(adapter)) => adapter,
        Ok(None) => ResolvedProviderConfig::from_env()
            .as_ref()
            .map(build_provider_adapter)
            .transpose()
            .context("initialize provider client")?,
        Err(err)
            if cli
                .print
                .as_ref()
                .is_some_and(|s| !s.trim_start().starts_with('/')) =>
        {
            anyhow::bail!("{err}")
        }
        Err(err) => {
            startup_notice = Some(format!(
                "Provider needs attention: {err} Open /provider to edit or switch profiles."
            ));
            None
        }
    };

    let runtime = AgentSessionRuntime::new(storage);
    let session = if let Some(ref sid) = cli.resume {
        runtime
            .resume_session_with_trust(sid, provider, initial_trust)
            .map_err(|e| anyhow::anyhow!(e))?
    } else {
        runtime
            .create_session(&cwd, initial_trust, provider)
            .map_err(|e| anyhow::anyhow!(e))?
    };

    let session = session.with_control_apps(cli.control_apps);
    if let Some(prompt) = cli.print {
        if prompt.trim_start().starts_with('/') {
            if let Some(target) = prompt.trim().strip_prefix("/computer-use inspect ") {
                let text = session
                    .inspect_computer_window(target.trim())
                    .await
                    .map_err(anyhow::Error::msg)?;
                println!("{text}");
                return Ok(());
            }
            let report = soteria_runtime::commands::print_command(&session, prompt.trim_start())
                .map_err(anyhow::Error::msg)?;
            println!("{}", report.trim_end());
            return Ok(());
        }
        if session.diagnostics().model.is_none() {
            anyhow::bail!(
                "No LLM provider configured. Set OPENAI_API_KEY (or OPENAI_BASE_URL + OPENAI_MODEL for local endpoints); Soteria never injects an implicit upstream gateway."
            );
        }

        let mut rx = session.subscribe();
        let print_session = session.clone();
        let printer = tokio::spawn(async move {
            let mut stdout = std::io::stdout();
            loop {
                let ev = match rx.recv().await {
                    Ok(ev) => ev,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        print_session.cancel_active_turn();
                        break;
                    }
                };
                match ev {
                    RuntimeEvent::StreamDelta {
                        delta_type: StreamDeltaKind::Text,
                        delta,
                        ..
                    } => {
                        let _ = stdout.write_all(delta.as_bytes());
                        let _ = stdout.flush();
                    }
                    RuntimeEvent::PermissionRequested { request_id, .. } => {
                        print_session.resolve_permission(
                            &request_id,
                            soteria_core::workbench::ApprovalChoice::Deny,
                        );
                    }
                    RuntimeEvent::TurnCompleted { .. } => break,
                    _ => {}
                }
            }
            let _ = writeln!(stdout);
        });

        let result = session.submit_user_turn(&prompt).await;
        if let Err(err) = result {
            printer.abort();
            let _ = printer.await;
            anyhow::bail!("{err}");
        }
        printer.await.context("print stream failed")?;
        return Ok(());
    }

    run_interactive_tui(
        &runtime,
        session,
        RunTuiOptions {
            initial_palette: palette,
            force_read_only: cli.trust_read_only,
            startup_notice,
            show_trust_dialog,
            mouse_enabled: !cli.no_mouse,
        },
    )
    .await
    .context("interactive TUI failed")?;

    Ok(())
}

fn launch_macos_app(workspace: Option<PathBuf>) -> Result<()> {
    #[cfg(not(target_os = "macos"))]
    {
        let _ = workspace;
        anyhow::bail!("Soteria.app is only available on macOS");
    }
    #[cfg(target_os = "macos")]
    {
        let mut bundle: Option<PathBuf> = None;
        if let Ok(exe) = std::env::current_exe() {
            let resolved = std::fs::canonicalize(&exe).unwrap_or(exe);
            for ancestor in resolved.ancestors() {
                if ancestor.extension().and_then(|e| e.to_str()) == Some("app") && ancestor.is_dir()
                {
                    bundle = Some(ancestor.to_path_buf());
                    break;
                }
            }
            if bundle.is_none() {
                // Check sibling target/macos/Soteria.app for dev builds
                for ancestor in resolved.ancestors() {
                    let candidate = ancestor.join("target/macos/Soteria.app");
                    if candidate.is_dir() {
                        bundle = Some(candidate);
                        break;
                    }
                }
            }
        }
        if bundle.is_none() {
            for candidate in [
                PathBuf::from("/Applications/Soteria.app"),
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .unwrap_or_default()
                    .join("Applications/Soteria.app"),
            ] {
                if candidate.is_dir() {
                    bundle = Some(candidate);
                    break;
                }
            }
        }

        let mut cmd = std::process::Command::new("/usr/bin/open");
        if let Some(app_path) = bundle {
            cmd.arg("-a").arg(app_path);
        } else {
            cmd.args(["-b", "in.himavarasagar.soteria"]);
        }
        if let Some(ws) = workspace {
            let resolved_ws = std::fs::canonicalize(&ws).unwrap_or(ws);
            cmd.arg(resolved_ws);
        }
        let status = cmd.status().context("launch Soteria.app via open")?;
        if !status.success() {
            anyhow::bail!("Could not launch Soteria.app (exit {status})");
        }
        Ok(())
    }
}
