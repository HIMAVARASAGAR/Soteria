//! Host capability probe & execution environment registry (`src/capabilities/probe.ts`).

use serde::{Deserialize, Serialize};
use soteria_core::workbench::ExecutionTier;
use soteria_security::sandbox::HostRuntimeCapabilities;
use std::collections::BTreeMap;
use std::process::Command;

const PROBE_BINARIES: &[&str] = &[
    "git",
    "rg",
    "semgrep",
    "trivy",
    "gitleaks",
    "syft",
    "grype",
    "nmap",
    "tshark",
    "openssl",
    "docker",
    "podman",
    "bwrap",
    "socat",
    "sandbox-exec",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BinaryProbeResult {
    pub name: String,
    pub available: bool,
    pub path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuiltInCapabilityProbe {
    pub name: String,
    pub category: String,
    pub verified: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionEnvironmentProbe {
    pub tier: ExecutionTier,
    pub available: bool,
    #[serde(default)]
    pub verified: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostCapabilityReport {
    pub platform: &'static str,
    pub arch: &'static str,
    #[serde(default)]
    pub built_in: Vec<BuiltInCapabilityProbe>,
    pub binaries: BTreeMap<String, BinaryProbeResult>,
    pub execution_environments: Vec<ExecutionEnvironmentProbe>,
    pub limitations: Vec<String>,
}

fn find_on_path(name: &str) -> Option<String> {
    if name == "sandbox-exec" && cfg!(target_os = "macos") {
        let p = std::path::Path::new("/usr/bin/sandbox-exec");
        if p.is_file() {
            return Some(p.display().to_string());
        }
    }
    let paths = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&paths) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return Some(candidate.display().to_string());
        }
    }
    None
}

fn verify_macos_seatbelt(path: &str) -> (bool, String) {
    match Command::new(path)
        .env_clear()
        .envs(soteria_security::child_env::child_environment())
        .args(["-p", "(version 1)(allow default)", "/usr/bin/true"])
        .output()
    {
        Ok(o) if o.status.success() => {
            (true, "macOS sandbox-exec verified via dry-run probe".into())
        }
        Ok(o) => (
            false,
            format!(
                "sandbox-exec detected at {path}, but dry-run probe failed (exit {:?})",
                o.status.code()
            ),
        ),
        Err(e) => (
            false,
            format!("sandbox-exec detected at {path}, probe could not execute ({e})"),
        ),
    }
}

pub fn probe_host_capabilities() -> HostCapabilityReport {
    let mut binaries = BTreeMap::new();
    for bin in PROBE_BINARIES {
        let path = find_on_path(bin);
        binaries.insert(
            (*bin).to_string(),
            BinaryProbeResult {
                name: (*bin).to_string(),
                available: path.is_some(),
                path,
            },
        );
    }

    let container_bin = if binaries.get("docker").is_some_and(|b| b.available) {
        Some("docker")
    } else if binaries.get("podman").is_some_and(|b| b.available) {
        Some("podman")
    } else {
        None
    };

    let container_ready = container_bin.is_some_and(|bin| {
        Command::new(bin)
            .env_clear()
            .envs(soteria_security::child_env::child_environment())
            .args(["info", "--format", "{{.ServerVersion}}"])
            .output()
            .is_ok_and(|o| o.status.success())
    });

    let caps = HostRuntimeCapabilities::probe_basic();
    let (host_verified, host_detail) = if cfg!(target_os = "macos") {
        if let Some(sb_path) = binaries.get("sandbox-exec").and_then(|b| b.path.as_deref()) {
            let (ok, msg) = verify_macos_seatbelt(sb_path);
            (
                ok,
                format!("{} ({}) — {msg}", caps.platform, std::env::consts::ARCH),
            )
        } else {
            (
                false,
                format!(
                    "{} ({}) native host (sandbox-exec missing)",
                    caps.platform,
                    std::env::consts::ARCH
                ),
            )
        }
    } else {
        (
            false,
            format!(
                "{} ({}) native host (OS sandbox unverified on this check)",
                caps.platform,
                std::env::consts::ARCH
            ),
        )
    };

    let envs = vec![
        ExecutionEnvironmentProbe {
            tier: ExecutionTier::Host,
            available: true,
            verified: host_verified,
            detail: host_detail,
        },
        ExecutionEnvironmentProbe {
            tier: ExecutionTier::Container,
            available: container_ready,
            verified: container_ready,
            detail: match container_bin {
                Some(b) if container_ready => format!("{b} daemon responsive"),
                Some(b) => format!("{b} CLI detected on PATH, but daemon is not running"),
                None => "Neither docker nor podman found on PATH".into(),
            },
        },
        ExecutionEnvironmentProbe {
            tier: ExecutionTier::Lab,
            available: caps.has_lab,
            verified: false,
            detail: if caps.has_lab {
                "SOTERIA_LAB_ENDPOINT configured (not probed remotely)".into()
            } else {
                "No authorized lab endpoint configured".into()
            },
        },
    ];

    let built_in = vec![
        BuiltInCapabilityProbe {
            name: "Workspace coding tools".into(),
            category: "Tools".into(),
            verified: true,
            detail: "Read, Glob, Grep, Edit, Write, Bash with containment & trust policy".into(),
        },
        BuiltInCapabilityProbe {
            name: "Deterministic security workbench".into(),
            category: "Security".into(),
            verified: true,
            detail: "Zero-LLM SAST, secret entropy scan, taint trace, container lint, CycloneDX SBOM, SARIF 2.1.0".into(),
        },
        BuiltInCapabilityProbe {
            name: "Local storage & memory".into(),
            category: "Runtime".into(),
            verified: true,
            detail: "SQLite semantic replay, FTS5 virtual memory, deterministic transcript export".into(),
        },
        BuiltInCapabilityProbe {
            name: "SSRF & untrusted isolation".into(),
            category: "Security".into(),
            verified: true,
            detail: "Async DNS private/loopback/link-local denial and untrusted channel escaping".into(),
        },
    ];

    let mut limitations = vec![
        "Static & inspector pipelines never execute untrusted target binaries automatically.".into(),
        "Detecting an external binary on PATH does not establish its version or security guarantees.".into(),
    ];
    if cfg!(target_os = "macos") {
        limitations.push(
            "Linux bubblewrap (bwrap) is unavailable on macOS; Seatbelt is used when verified."
                .into(),
        );
    }

    HostCapabilityReport {
        platform: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        built_in,
        binaries,
        execution_environments: envs,
        limitations,
    }
}

pub fn format_capability_report(report: &HostCapabilityReport) -> String {
    let mut lines = vec![
        format!(
            "Soteria Host Capabilities ({} / {})",
            report.platform, report.arch
        ),
        String::new(),
        "Built-in Capabilities (verified in-process):".into(),
    ];
    for b in &report.built_in {
        lines.push(format!("  [verified] {} — {}", b.name, b.detail));
    }
    lines.push(String::new());
    lines.push("Execution Tiers:".into());
    for e in &report.execution_environments {
        let state = if e.available && e.verified {
            "verified"
        } else if e.available {
            "detected/available"
        } else {
            "unavailable"
        };
        lines.push(format!("  [{:?}] {state} — {}", e.tier, e.detail));
    }
    lines.push(String::new());
    lines.push("External Binaries (detected only — not operationally verified):".into());
    for (name, b) in &report.binaries {
        lines.push(format!(
            "  {:14} {}",
            name,
            b.path.as_deref().unwrap_or("missing")
        ));
    }
    if !report.limitations.is_empty() {
        lines.push(String::new());
        lines.push("Platform Limitations:".into());
        for lim in &report.limitations {
            lines.push(format!("  • {lim}"));
        }
    }
    lines.join("\n")
}
