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
pub struct ExecutionEnvironmentProbe {
    pub tier: ExecutionTier,
    pub available: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostCapabilityReport {
    pub platform: &'static str,
    pub arch: &'static str,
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
    let envs = vec![
        ExecutionEnvironmentProbe {
            tier: ExecutionTier::Host,
            available: true,
            detail: format!("{} ({}) native host", caps.platform, std::env::consts::ARCH),
        },
        ExecutionEnvironmentProbe {
            tier: ExecutionTier::Container,
            available: container_ready,
            detail: match container_bin {
                Some(b) if container_ready => format!("{b} daemon responsive"),
                Some(b) => format!("{b} CLI present but daemon is not running"),
                None => "Neither docker nor podman found on PATH".into(),
            },
        },
        ExecutionEnvironmentProbe {
            tier: ExecutionTier::Lab,
            available: caps.has_lab,
            detail: if caps.has_lab {
                "SOTERIA_LAB_ENDPOINT configured".into()
            } else {
                "No authorized lab endpoint configured".into()
            },
        },
    ];

    HostCapabilityReport {
        platform: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        binaries,
        execution_environments: envs,
        limitations: vec![
            "Static & inspector pipelines never execute untrusted target binaries automatically."
                .into(),
        ],
    }
}

pub fn format_capability_report(report: &HostCapabilityReport) -> String {
    let mut lines = vec![
        format!(
            "Soteria Host Capabilities ({} / {})",
            report.platform, report.arch
        ),
        String::new(),
        "Execution Tiers:".into(),
    ];
    for e in &report.execution_environments {
        lines.push(format!(
            "  [{:?}] {} — {}",
            e.tier,
            if e.available { "ready" } else { "unavailable" },
            e.detail
        ));
    }
    lines.push(String::new());
    lines.push("Probed Tooling:".into());
    for (name, b) in &report.binaries {
        lines.push(format!(
            "  {:14} {}",
            name,
            b.path.as_deref().unwrap_or("missing")
        ));
    }
    lines.join("\n")
}
