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
                note: "The temporary container uses a read-only root filesystem and drops all capabilities."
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

/// Build a restricted launch with process and memory limits. Network access
/// and mount permissions follow the explicit settings in the request.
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

/// Generates a read-only computer-wide macOS Seatbelt profile that permits non-credential
/// inspection across the machine while blocking all filesystem writes and network egress.
pub fn build_readonly_computer_seatbelt_profile() -> String {
    let denied = crate::trust::sensitive_credential_dirs();
    let mut profile = String::from(
        "(version 1)\n(deny default)\n(allow process-fork)\n(allow process-exec*)\n(allow sysctl-read)\n(allow file-read*)\n(deny file-write*)\n(allow file-write* (literal \"/dev/null\") (literal \"/dev/zero\"))\n(deny network*)\n",
    );
    for d in denied {
        let escaped = d
            .display()
            .to_string()
            .replace('\\', "\\\\")
            .replace('"', "\\\"");
        profile.push_str(&format!(
            "(deny file-read* file-write* (subpath \"{escaped}\"))\n"
        ));
    }
    profile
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
        "(version 1)\n(deny default)\n(allow process-fork)\n(allow process-exec*)\n(allow sysctl-read)\n(allow file-read-metadata)\n(allow file-read* (literal \"/\") (subpath \"/System/Library\") (subpath \"/System/Cryptexes\") (subpath \"/System/Volumes/Preboot/Cryptexes\") (subpath \"/usr\") (subpath \"/bin\") (subpath \"/sbin\") (subpath \"/Library/Developer\") (subpath \"/Applications/Xcode.app\") (subpath \"/opt/homebrew\") (subpath \"/private/etc\") (literal \"/dev/null\") (literal \"/dev/zero\") (literal \"/dev/urandom\") (literal \"/dev/random\"))\n",
    );
    profile.push_str("(allow file-write* (literal \"/dev/null\") (literal \"/dev/zero\"))\n");
    if let Some(dir) = writable_dir {
        let abs = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        let escaped = abs
            .display()
            .to_string()
            .replace('\\', "\\\\")
            .replace('"', "\\\"");
        profile.push_str(&format!(
            "(allow file-read* file-write* (subpath \"{escaped}\"))\n"
        ));
    }
    for denied in denied_read_paths {
        let escaped = denied
            .display()
            .to_string()
            .replace('\\', "\\\\")
            .replace('"', "\\\"");
        profile.push_str(&format!(
            "(deny file-read* file-write* (subpath \"{escaped}\"))\n"
        ));
    }
    // In Seatbelt, later rules win. When a standalone session's dedicated `scratch` directory
    // lives inside `~/.soteria` (which is denied above to protect config/DB/keys), re-allow
    // metadata traversal on the ancestor directories and full read/write ONLY on `scratch`
    // itself so `getcwd()` succeeds without exposing sibling credentials.
    if let Some(dir) = writable_dir {
        let abs = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        let is_soteria_scratch = abs.file_name().and_then(|n| n.to_str()) == Some("scratch")
            && abs
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
                == Some(".soteria");
        if is_soteria_scratch {
            for denied in denied_read_paths {
                if abs.starts_with(denied) && abs != *denied {
                    let mut cursor = abs.parent();
                    while let Some(ancestor) = cursor {
                        let esc_anc = ancestor
                            .display()
                            .to_string()
                            .replace('\\', "\\\\")
                            .replace('"', "\\\"");
                        profile.push_str(&format!(
                            "(allow file-read-metadata (literal \"{esc_anc}\"))\n"
                        ));
                        if ancestor == denied {
                            break;
                        }
                        cursor = ancestor.parent();
                    }
                    let esc_scratch = abs
                        .display()
                        .to_string()
                        .replace('\\', "\\\\")
                        .replace('"', "\\\"");
                    profile.push_str(&format!(
                        "(allow file-read* file-write* (subpath \"{esc_scratch}\"))\n"
                    ));
                }
            }
        }
    }
    if allow_network {
        profile.push_str("(allow network*)\n");
    } else {
        profile.push_str("(deny network*)\n");
    }
    profile
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceAccess {
    ReadOnly,
    Writable,
}

/// Build both command variants from one fail-closed backend selection. Resolve the
/// workspace before generating the profile, including when a caller supplies a symlink.
pub fn sandboxed_command_std(
    workspace_root: &Path,
    program: &str,
    args: &[&str],
    access: WorkspaceAccess,
) -> std::io::Result<std::process::Command> {
    let root = workspace_root.canonicalize()?;
    if !root.is_dir() || root.parent().is_none() {
        return Err(std::io::Error::other(
            "Invalid workspace for confined execution",
        ));
    }
    if cfg!(target_os = "macos") {
        let mut cmd = std::process::Command::new("/usr/bin/sandbox-exec");
        let mut profile = build_macos_seatbelt_profile(Some(&root), false);
        if access == WorkspaceAccess::ReadOnly {
            profile.push_str("(deny file-write*)\n(allow file-write* (literal \"/dev/null\"))\n");
        }
        cmd.arg("-p").arg(profile).arg(program).args(args);
        return Ok(cmd);
    }
    if cfg!(target_os = "linux") {
        let mut cmd = std::process::Command::new("/usr/bin/bwrap");
        cmd.args(build_linux_bwrap_args(
            &root,
            access == WorkspaceAccess::Writable,
            &[],
        ))
        .arg("--")
        .arg(program)
        .args(args);
        return Ok(cmd);
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "A supported process sandbox is required",
    ))
}

pub fn sandboxed_command_async(
    workspace_root: &Path,
    program: &str,
    args: &[&str],
    access: WorkspaceAccess,
) -> std::io::Result<tokio::process::Command> {
    sandboxed_command_std(workspace_root, program, args, access).map(Into::into)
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
        "--new-session".into(),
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
    for lib in ["/lib", "/lib64"] {
        if Path::new(lib).is_dir() {
            args.extend(["--ro-bind".into(), lib.into(), lib.into()]);
        }
    }
    args.extend(command.iter().cloned());
    args
}
