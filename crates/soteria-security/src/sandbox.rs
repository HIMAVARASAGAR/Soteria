//! OS-level sandboxing & hardened container runner (`src/execution/tiers.ts`, `src/execution/containerRunner.ts`).
//! Fail-closed argument builders for Docker/Podman containers, macOS Seatbelt (`sandbox-exec`),
//! and Linux Bubblewrap (`bwrap`).

use regex::Regex;
use soteria_core::workbench::{ExecutionProfile, ExecutionTier};
use std::path::Path;
use std::sync::LazyLock;

static BAD_IMAGE_CHARS_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\s;&|`$<>]").unwrap());

#[derive(Debug, Clone)]
pub struct HostRuntimeCapabilities {
    pub has_docker: bool,
    pub has_podman: bool,
    pub has_seatbelt: bool,
    pub has_bwrap: bool,
    pub has_lab: bool,
    pub platform: &'static str,
}

impl HostRuntimeCapabilities {
    pub fn probe_basic() -> Self {
        let which = |bin: &str| -> bool {
            std::env::var_os("PATH")
                .is_some_and(|paths| std::env::split_paths(&paths).any(|d| d.join(bin).is_file()))
        };
        let lab = std::env::var("SOTERIA_LAB_ENDPOINT")
            .ok()
            .is_some_and(|v| !v.trim().is_empty());
        Self {
            has_docker: which("docker"),
            has_podman: which("podman"),
            has_seatbelt: cfg!(target_os = "macos") && Path::new("/usr/bin/sandbox-exec").is_file(),
            has_bwrap: cfg!(target_os = "linux") && which("bwrap"),
            has_lab: lab,
            platform: std::env::consts::OS,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TierResolution {
    Allowed {
        tier: ExecutionTier,
        profile: ExecutionProfile,
        note: String,
    },
    Denied {
        reason: String,
        alternatives: Vec<String>,
    },
}

pub fn resolve_execution_tier(
    requested: ExecutionProfile,
    caps: &HostRuntimeCapabilities,
    require_container: bool,
) -> TierResolution {
    if requested == ExecutionProfile::DisposableContainer || require_container {
        if caps.has_docker || caps.has_podman {
            return TierResolution::Allowed {
                tier: ExecutionTier::Container,
                profile: ExecutionProfile::DisposableContainer,
                note: "Executing inside ephemeral hardened container (--read-only --cap-drop=ALL)"
                    .into(),
            };
        }
        return TierResolution::Denied {
            reason: "Container runtime (Docker/Podman) is unavailable on this host.".into(),
            alternatives: vec![
                "Start Docker Desktop or Podman daemon".into(),
                "Use inspect-only static host analysis where safe".into(),
            ],
        };
    }

    if requested == ExecutionProfile::AuthorizedLab {
        if caps.has_lab {
            return TierResolution::Allowed {
                tier: ExecutionTier::Lab,
                profile: ExecutionProfile::AuthorizedLab,
                note: "Executing against explicitly authorized lab environment".into(),
            };
        }
        return TierResolution::Denied {
            reason: "No authorized lab environment configured.".into(),
            alternatives: vec!["Configure SOTERIA_LAB_ENDPOINT and explicit scope".into()],
        };
    }

    if requested == ExecutionProfile::DisposableVm {
        return TierResolution::Denied {
            reason: "No disposable VM hypervisor backend provisioned.".into(),
            alternatives: if caps.has_docker || caps.has_podman {
                vec!["Use disposable-container tier instead".into()]
            } else {
                vec!["Install Docker/Podman or provision a local VM".into()]
            },
        };
    }

    TierResolution::Allowed {
        tier: ExecutionTier::Host,
        profile: requested,
        note: format!("Executing on {} host ({requested:?})", caps.platform),
    }
}

#[derive(Debug, Clone)]
pub struct HardenedContainerConfig {
    pub runtime: &'static str,
    pub image: String,
    pub args: Vec<String>,
    pub mount_dir: Option<std::path::PathBuf>,
    pub mount_read_only: bool,
    pub network_none: bool,
    pub memory_limit: String,
    pub pids_limit: u32,
}

/// Fail-closed hardened container argument builder:
/// `--rm --init --read-only --cap-drop=ALL --security-opt=no-new-privileges:true --network=none`.
pub fn build_hardened_container_args(cfg: &HardenedContainerConfig) -> Result<Vec<String>, String> {
    if cfg.image.trim().is_empty() || BAD_IMAGE_CHARS_RE.is_match(&cfg.image) {
        return Err(format!("Invalid container image specifier: {}", cfg.image));
    }

    let mut out = vec![
        "run".into(),
        "--rm".into(),
        "--init".into(),
        "--read-only".into(),
        "--cap-drop=ALL".into(),
        "--security-opt=no-new-privileges:true".into(),
        format!(
            "--network={}",
            if cfg.network_none { "none" } else { "bridge" }
        ),
        format!("--memory={}", cfg.memory_limit),
        format!("--pids-limit={}", cfg.pids_limit),
    ];

    if let Some(ref dir) = cfg.mount_dir {
        let abs = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.clone());
        let mode = if cfg.mount_read_only { "ro" } else { "rw" };
        out.push("-v".into());
        out.push(format!("{}:/workspace:{mode}", abs.display()));
        out.push("-w".into());
        out.push("/workspace".into());
    }

    out.push(cfg.image.clone());
    out.extend(cfg.args.clone());
    Ok(out)
}

/// Generates a minimal macOS Seatbelt (`sandbox-exec -p`) profile confining writes to `writable_dir`
/// and blocking outbound network when `allow_network == false`.
pub fn build_macos_seatbelt_profile(writable_dir: Option<&Path>, allow_network: bool) -> String {
    let denied = crate::trust::sensitive_credential_dirs();
    build_macos_seatbelt_profile_with_denies(writable_dir, allow_network, &denied)
}

pub fn build_macos_seatbelt_profile_with_denies(
    writable_dir: Option<&Path>,
    allow_network: bool,
    denied_read_paths: &[std::path::PathBuf],
) -> String {
    let mut profile = String::from(
        "(version 1)\n(deny default)\n(allow process*)\n(allow sysctl-read)\n(allow mach*)\n(allow ipc*)\n(allow file-read*)\n",
    );
    for denied in denied_read_paths {
        let escaped = denied.display().to_string().replace('"', "\\\"");
        profile.push_str(&format!("(deny file-read* (subpath \"{escaped}\"))\n"));
    }
    profile.push_str(
        "(allow file-write* (literal \"/dev/null\") (literal \"/dev/tty\") (literal \"/dev/zero\") (literal \"/dev/dtracehelper\"))\n",
    );
    if let Some(dir) = writable_dir {
        let abs = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        let escaped = abs.display().to_string().replace('"', "\\\"");
        profile.push_str(&format!("(allow file-write* (subpath \"{escaped}\"))\n"));
    }
    if allow_network {
        profile.push_str("(allow network*)\n");
    } else {
        profile.push_str("(deny network*)\n");
    }
    profile
}

/// Builds a `tokio::process::Command` confined by macOS Seatbelt (`sandbox-exec`) when available so
/// writes outside `workspace_root` and reads of sensitive credentials fail at the OS kernel level.
pub fn sandboxed_command_async(
    workspace_root: &Path,
    program: &str,
    args: &[&str],
    allow_network: bool,
) -> tokio::process::Command {
    if cfg!(target_os = "macos") && Path::new("/usr/bin/sandbox-exec").is_file() {
        let profile = build_macos_seatbelt_profile(Some(workspace_root), allow_network);
        let mut cmd = tokio::process::Command::new("/usr/bin/sandbox-exec");
        cmd.arg("-p").arg(profile).arg(program).args(args);
        cmd
    } else {
        let mut cmd = tokio::process::Command::new(program);
        cmd.args(args);
        cmd
    }
}

/// Synchronous `std::process::Command` confined identically to `sandboxed_command_async`.
pub fn sandboxed_command_std(
    workspace_root: &Path,
    program: &str,
    args: &[&str],
    allow_network: bool,
) -> std::process::Command {
    if cfg!(target_os = "macos") && Path::new("/usr/bin/sandbox-exec").is_file() {
        let profile = build_macos_seatbelt_profile(Some(workspace_root), allow_network);
        let mut cmd = std::process::Command::new("/usr/bin/sandbox-exec");
        cmd.arg("-p").arg(profile).arg(program).args(args);
        cmd
    } else {
        let mut cmd = std::process::Command::new(program);
        cmd.args(args);
        cmd
    }
}

/// Generates Linux Bubblewrap (`bwrap`) sandbox args pinning read-only host mounts and network unsharing.
pub fn build_linux_bwrap_args(
    workspace_dir: &Path,
    writable: bool,
    command: &[String],
) -> Vec<String> {
    let abs = std::fs::canonicalize(workspace_dir).unwrap_or_else(|_| workspace_dir.to_path_buf());
    let bind_flag = if writable { "--bind" } else { "--ro-bind" };
    let mut args = vec![
        "--unshare-all".into(),
        "--die-with-parent".into(),
        "--ro-bind".into(),
        "/usr".into(),
        "/usr".into(),
        "--ro-bind".into(),
        "/bin".into(),
        "/bin".into(),
        "--proc".into(),
        "/proc".into(),
        "--dev".into(),
        "/dev".into(),
        bind_flag.into(),
        abs.display().to_string(),
        abs.display().to_string(),
        "--chdir".into(),
        abs.display().to_string(),
    ];
    args.extend(command.iter().cloned());
    args
}
