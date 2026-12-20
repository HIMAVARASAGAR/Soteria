//! Zero-LLM deterministic cybersecurity scanners: SAST (`CWE-89`, `CWE-78`, `CWE-295`, `CWE-79`, `CWE-94`),
//! secret scanner with Shannon entropy & safe masking, single-file taint analyzer, container linter,
//! CycloneDX 1.5 SBOM builder, and OSV vulnerability audit (`src/workbench/scanners.ts`).

use chrono::Utc;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use soteria_core::workbench::{
    Evidence, ExecutionTier, Finding, FindingConfidence, FindingSeverity, FindingStatus,
    FindingTimestamps, Investigation, InvestigationStatus, TrustLevel,
};
use soteria_security::scope::create_default_inspection_scope;
use soteria_security::trust::ensure_contained_path;
use soteria_security::untrusted::fingerprint_secret;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

const IGNORED_SCAN_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "dist",
    "build",
    "coverage",
    ".next",
];
const MAX_SCAN_FILE_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnifiedScanMode {
    Code,
    Secrets,
    Taint,
    Container,
    Deps,
    All,
}

impl UnifiedScanMode {
    pub fn from_cli_str(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "code" => Some(Self::Code),
            "secrets" => Some(Self::Secrets),
            "taint" => Some(Self::Taint),
            "container" => Some(Self::Container),
            "deps" => Some(Self::Deps),
            "all" => Some(Self::All),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedScanResult {
    pub target_dir: String,
    pub mode: UnifiedScanMode,
    pub files_scanned: usize,
    pub components_tracked: usize,
    pub findings: Vec<Finding>,
    pub evidence: Vec<Evidence>,
    pub limitations: Vec<String>,
    pub counts_by_severity: BTreeMap<String, usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SbomComponent {
    pub name: String,
    pub version: String,
    pub purl: String,
    pub ecosystem: String,
}

fn github_token_pattern() -> Regex {
    // Group 1 is the complete value consumed by the masking path.
    let tail = "[[:alnum:]_]";
    let classic = format!("gh[oprsu]_{tail}{{36}}");
    let fine_grained = format!("github_pat_{tail}{{60,82}}");
    Regex::new(&format!(r"\b({classic}|{fine_grained})\b")).expect("token formats")
}

static SECRET_RULES: LazyLock<Vec<(&'static str, &'static str, FindingSeverity, Regex)>> =
    LazyLock::new(|| {
        vec![
            (
                "aws-access-key",
                "AWS Access Key ID",
                FindingSeverity::Critical,
                Regex::new(r"\b(A(?:[BKS]IA|CCA|3T[A-Z0-9])[0-9A-Z]{16})\b").unwrap(),
            ),
            (
                "github-pat",
                "GitHub Personal Access Token",
                FindingSeverity::Critical,
                github_token_pattern(),
            ),
            (
                "gcp-api-key",
                "Google Cloud API Key",
                FindingSeverity::Critical,
                Regex::new(r"\b(AIza[0-9A-Za-z\-_]{35})\b").unwrap(),
            ),
            (
                "openai-api-key",
                "OpenAI API Key",
                FindingSeverity::Critical,
                Regex::new(
                    r"\b(sk-(?:proj|svcacct|admin)-[a-zA-Z0-9_-]{32,}|sk-[a-zA-Z0-9]{32,})\b",
                )
                .unwrap(),
            ),
            (
                "anthropic-api-key",
                "Anthropic API Key",
                FindingSeverity::Critical,
                Regex::new(r"\b(sk-ant-api03-[a-zA-Z0-9_-]{40,})\b").unwrap(),
            ),
            (
                "private-key-pem",
                "Private Key Block Header",
                FindingSeverity::Critical,
                Regex::new(r"(-----BEGIN (?:RSA |EC |DSA |OPENSSH )?PRIVATE KEY-----)").unwrap(),
            ),
        ]
    });

type SastRuleEntry = (
    &'static str,
    &'static str,
    FindingSeverity,
    &'static str,
    Regex,
);

static SAST_RULES: LazyLock<Vec<SastRuleEntry>> = LazyLock::new(|| {
    vec![
            (
                "sast-sql-injection-template",
                "SQL Injection via String Interpolation / Concatenation (CWE-89)",
                FindingSeverity::Critical,
                "Use parameterized queries ($1, ?) instead of concatenating variables into SQL.",
                Regex::new(r#"(?i)(?:\.query|\.execute|executeSql|db\.raw)\s*\(\s*(?:`[^`]*\$\{.*?\}[^`]*`|["'][^"']*\s*(?:SELECT|INSERT|UPDATE|DELETE|DROP|UNION)\b[^"']*["']\s*\+|f["'][^"']*(?:SELECT|INSERT|UPDATE|DELETE)[^"']*["'])"#).unwrap(),
            ),
            (
                "sast-tls-disabled",
                "Disabled TLS Certificate Verification (CWE-295)",
                FindingSeverity::High,
                "Keep certificate verification enabled in production TLS clients.",
                Regex::new(r"(?i)(?:rejectUnauthorized\s*:\s*false|NODE_TLS_REJECT_UNAUTHORIZED\s*=\s*['\x22]?0|danger_accept_invalid_certs\s*\(\s*true\s*\)|verify\s*=\s*False)").unwrap(),
            ),
            (
                "sast-command-injection",
                "Shell Command Execution with Dynamic Input (CWE-78)",
                FindingSeverity::High,
                "Use argument arrays with shell disabled (Command::new / execFile) instead of shell string interpolation.",
                Regex::new(r"(?i)(?:\bexecSync\s*\(|\bexec\s*\(\s*`|\bshell\s*:\s*true\b|\bshell\s*=\s*True\b)").unwrap(),
            ),
            (
                "sast-eval-code-exec",
                "Dynamic Code Evaluation (eval / new Function) (CWE-94)",
                FindingSeverity::High,
                "Eliminate dynamic eval/Function execution on untrusted strings.",
                Regex::new(r"\b(?:eval|new\s+Function)\s*\(").unwrap(),
            ),
            (
                "sast-xss-innerhtml",
                "Direct DOM HTML Injection (innerHTML / dangerouslySetInnerHTML) (CWE-79)",
                FindingSeverity::Medium,
                "Use safe textContent or sanitize HTML with DOMPurify prior to insertion.",
                Regex::new(r"\.(?:innerHTML|outerHTML)\s*=|dangerouslySetInnerHTML").unwrap(),
            ),
        ]
});

static TAINT_SRC_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:req(?:uest)?\.(?:query|body|params|headers)|searchParams\.get|process\.argv|request\.(?:args|form|json|values))\b")
        .unwrap()
});
static VAR_ASSIGN_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(?:const|let|var)?\s*([A-Za-z_][A-Za-z0-9_]*)\s*=\s*(.+)$").unwrap()
});
static SQL_SINK_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\.(?:query|execute|raw)\s*\((.+)\)").unwrap());
static SHELL_SINK_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(?:exec|execSync|system|popen)\s*\((.+)\)").unwrap());
static SANITIZER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:parseInt|Number|DOMPurify\.sanitize|path\.basename|encodeURIComponent)\b")
        .unwrap()
});

pub fn calculate_shannon_entropy(s: &str) -> f64 {
    if s.is_empty() {
        return 0.0;
    }
    let mut freqs: HashMap<char, usize> = HashMap::new();
    let mut len = 0usize;
    for ch in s.chars() {
        *freqs.entry(ch).or_insert(0) += 1;
        len += 1;
    }
    let mut ent = 0.0f64;
    for count in freqs.values() {
        let p = (*count as f64) / (len as f64);
        ent -= p * p.log2();
    }
    (ent * 100.0).round() / 100.0
}

pub fn mask_secret(secret: &str) -> String {
    if secret.len() < 16 || secret.contains("-----BEGIN") || secret.contains('\n') {
        return "****".into();
    }
    let prefix_len = if secret.len() >= 32 { 4 } else { 2 };
    format!("{}****", &secret[..prefix_len])
}

fn stable_id(prefix: &str, parts: &[&str]) -> String {
    let mut h = Sha256::new();
    h.update(parts.join("|").as_bytes());
    let hex_s = hex::encode(h.finalize());
    format!("{prefix}-{}", &hex_s[..12])
}

fn collect_files_confined(root: &Path, filter: fn(&Path) -> bool) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let name = entry.file_name();
            if IGNORED_SCAN_DIRS.contains(&name.to_string_lossy().as_ref()) {
                continue;
            }
            let p = entry.path();
            if let Ok(ft) = entry.file_type() {
                if ft.is_dir() {
                    stack.push(p);
                } else if ft.is_file()
                    && entry
                        .metadata()
                        .is_ok_and(|m| m.len() <= MAX_SCAN_FILE_BYTES)
                    && filter(&p)
                    && ensure_contained_path(root, &p).is_ok()
                {
                    out.push(p);
                }
            }
        }
    }
    out
}

fn is_source_ext(p: &Path) -> bool {
    let ext = p
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" | "py" | "rs" | "go"
    )
}

fn is_container_file(p: &Path) -> bool {
    let name = p
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    name == "dockerfile"
        || name.starts_with("dockerfile.")
        || name.ends_with(".dockerfile")
        || name == "docker-compose.yml"
        || name == "docker-compose.yaml"
        || name == "compose.yml"
        || name == "compose.yaml"
}

pub fn extract_sbom_components(root: &Path) -> Vec<SbomComponent> {
    let mut components = Vec::new();
    let pkg_json = root.join("package.json");
    if let Ok(raw) = std::fs::read_to_string(&pkg_json)
        && let Ok(val) = serde_json::from_str::<Value>(&raw)
    {
        for section in ["dependencies", "devDependencies"] {
            if let Some(obj) = val.get(section).and_then(|v| v.as_object()) {
                for (name, ver) in obj {
                    let v = ver
                        .as_str()
                        .unwrap_or("*")
                        .trim_start_matches(['^', '~'])
                        .to_string();
                    components.push(SbomComponent {
                        purl: format!("pkg:npm/{name}@{v}"),
                        name: name.clone(),
                        version: v,
                        ecosystem: "npm".into(),
                    });
                }
            }
        }
    }

    let req_txt = root.join("requirements.txt");
    if let Ok(raw) = std::fs::read_to_string(&req_txt) {
        for line in raw.lines() {
            let l = line.trim();
            if l.is_empty() || l.starts_with('#') {
                continue;
            }
            if let Some((name, ver)) = l.split_once("==") {
                let n = name.trim().to_string();
                let v = ver.trim().to_string();
                components.push(SbomComponent {
                    purl: format!("pkg:pypi/{n}@{v}"),
                    name: n,
                    version: v,
                    ecosystem: "PyPI".into(),
                });
            }
        }
    }

    let cargo_toml = root.join("Cargo.toml");
    if let Ok(raw) = std::fs::read_to_string(&cargo_toml) {
        let mut in_deps = false;
        for line in raw.lines() {
            let t = line.trim();
            if t.starts_with('[') {
                in_deps = t == "[dependencies]" || t == "[dev-dependencies]";
                continue;
            }
            if in_deps
                && let Some((k, rhs)) = t.split_once('=')
                && let Some(ver) = rhs.split('"').nth(1)
            {
                let n = k.trim().to_string();
                components.push(SbomComponent {
                    purl: format!("pkg:cargo/{n}@{ver}"),
                    name: n,
                    version: ver.to_string(),
                    ecosystem: "crates.io".into(),
                });
            }
        }
    }

    components
}

pub fn build_cyclonedx_sbom(project_name: &str, components: &[SbomComponent]) -> Value {
    let comp_json: Vec<Value> = components
        .iter()
        .map(|c| {
            json!({
                "type": "library",
                "name": c.name,
                "version": c.version,
                "purl": c.purl,
            })
        })
        .collect();
    json!({
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "serialNumber": format!("urn:uuid:{}", uuid::Uuid::new_v4()),
        "version": 1,
        "metadata": {
            "timestamp": Utc::now().to_rfc3339(),
            "component": { "name": project_name, "version": "0.1.0", "type": "application" }
        },
        "components": comp_json,
    })
}

pub async fn run_deterministic_security_scan(
    target_dir: impl AsRef<Path>,
    mode: UnifiedScanMode,
    offline_deps_only: bool,
) -> Result<UnifiedScanResult, String> {
    let resolved = target_dir.as_ref();
    let canonical = std::fs::canonicalize(resolved).map_err(|e| e.to_string())?;
    let now = Utc::now().to_rfc3339();
    let tool_version = env!("CARGO_PKG_VERSION").to_string();

    let mut findings = Vec::new();
    let mut evidence = Vec::new();
    let mut limitations = Vec::new();
    let mut files_scanned = 0usize;

    if matches!(mode, UnifiedScanMode::Secrets | UnifiedScanMode::All) {
        let files = collect_files_confined(&canonical, |_| true);
        files_scanned += files.len();
        for f in files {
            let Ok(content) = std::fs::read_to_string(&f) else {
                continue;
            };
            let rel = f
                .strip_prefix(&canonical)
                .unwrap_or(&f)
                .to_string_lossy()
                .to_string();
            for (idx, line) in content.lines().enumerate() {
                for (rule_id, name, sev, re) in SECRET_RULES.iter() {
                    for m in re.captures_iter(line) {
                        if let Some(tok) = m.get(1) {
                            let val = tok.as_str();
                            let fp = fingerprint_secret(val);
                            let masked = mask_secret(val);
                            let ln = idx + 1;
                            let ev_id = stable_id("ev", &["secret", &rel, &ln.to_string(), &fp]);
                            evidence.push(Evidence {
                                id: ev_id.clone(),
                                observable_ids: Vec::new(),
                                trust: TrustLevel::TrustedToolOutput,
                                origin: format!("{rel}:{ln}"),
                                content_type: None,
                                hash: fp.clone(),
                                retrieved_at: now.clone(),
                                execution: "none".into(),
                                execution_tier: ExecutionTier::Host,
                                summary: format!("{name} ({masked})"),
                                redacted_data: None,
                                raw_artifact_ref: None,
                            });
                            findings.push(Finding {
                                id: stable_id("find", &["secret.scan", rule_id, &rel, &ln.to_string(), &fp]),
                                title: (*name).into(),
                                severity: *sev,
                                confidence: FindingConfidence::High,
                                confidence_score: Some(0.92),
                                scanner: "secret.scan".into(),
                                rule: (*rule_id).into(),
                                target: rel.clone(),
                                file: Some(rel.clone()),
                                line: Some(ln),
                                evidence_ids: vec![ev_id],
                                timestamps: FindingTimestamps {
                                    created_at: now.clone(),
                                    updated_at: now.clone(),
                                    verified_at: None,
                                },
                                tool_version: tool_version.clone(),
                                environment: ExecutionTier::Host,
                                fingerprint: Some(fp),
                                masked_value: Some(masked),
                                interpretation: None,
                                remediation: Some(
                                    "Remove hardcoded secret, inject via environment/secret manager, and rotate exposed credential.".into(),
                                ),
                                status: FindingStatus::Open,
                                linked_task_id: None,
                                raw_artifact_ref: None,
                            });
                        }
                    }
                }
            }
        }
    }

    if matches!(
        mode,
        UnifiedScanMode::Code | UnifiedScanMode::Taint | UnifiedScanMode::All
    ) {
        let files = collect_files_confined(&canonical, is_source_ext);
        files_scanned += files.len();
        for f in files {
            let Ok(content) = std::fs::read_to_string(&f) else {
                continue;
            };
            let rel = f
                .strip_prefix(&canonical)
                .unwrap_or(&f)
                .to_string_lossy()
                .to_string();

            if matches!(mode, UnifiedScanMode::Code | UnifiedScanMode::All) {
                for (idx, line) in content.lines().enumerate() {
                    for (rule_id, title, sev, rec, re) in SAST_RULES.iter() {
                        if re.is_match(line) {
                            let ln = idx + 1;
                            let ev_id = stable_id("ev", &["sast", rule_id, &rel, &ln.to_string()]);
                            evidence.push(Evidence {
                                id: ev_id.clone(),
                                observable_ids: Vec::new(),
                                trust: TrustLevel::TrustedToolOutput,
                                origin: format!("{rel}:{ln}"),
                                content_type: None,
                                hash: stable_id("sha", &[line.trim()]),
                                retrieved_at: now.clone(),
                                execution: "none".into(),
                                execution_tier: ExecutionTier::Host,
                                summary: (*title).into(),
                                redacted_data: None,
                                raw_artifact_ref: None,
                            });
                            findings.push(Finding {
                                id: stable_id("find", &["sast", rule_id, &rel, &ln.to_string()]),
                                title: (*title).into(),
                                severity: *sev,
                                confidence: FindingConfidence::Confirmed,
                                confidence_score: Some(0.9),
                                scanner: "code.static_analysis".into(),
                                rule: (*rule_id).into(),
                                target: rel.clone(),
                                file: Some(rel.clone()),
                                line: Some(ln),
                                evidence_ids: vec![ev_id],
                                timestamps: FindingTimestamps {
                                    created_at: now.clone(),
                                    updated_at: now.clone(),
                                    verified_at: None,
                                },
                                tool_version: tool_version.clone(),
                                environment: ExecutionTier::Host,
                                fingerprint: None,
                                masked_value: None,
                                interpretation: None,
                                remediation: Some((*rec).into()),
                                status: FindingStatus::Open,
                                linked_task_id: None,
                                raw_artifact_ref: None,
                            });
                        }
                    }
                }
            }

            if matches!(mode, UnifiedScanMode::Taint | UnifiedScanMode::All) {
                let mut tainted_vars: HashSet<String> = HashSet::new();
                for (idx, line) in content.lines().enumerate() {
                    let ln = idx + 1;
                    if let Some(caps) = VAR_ASSIGN_RE.captures(line) {
                        let var = caps.get(1).map(|m| m.as_str()).unwrap_or("");
                        let rhs = caps.get(2).map(|m| m.as_str()).unwrap_or("");
                        if SANITIZER_RE.is_match(rhs) {
                            tainted_vars.remove(var);
                        } else if TAINT_SRC_RE.is_match(rhs)
                            || tainted_vars.iter().any(|tv| rhs.contains(tv.as_str()))
                        {
                            tainted_vars.insert(var.to_string());
                        }
                    }
                    let sql_hit = SQL_SINK_RE
                        .captures(line)
                        .and_then(|c| c.get(1).map(|m| m.as_str()))
                        .is_some_and(|arg| tainted_vars.iter().any(|tv| arg.contains(tv.as_str())));
                    let shell_hit = SHELL_SINK_RE
                        .captures(line)
                        .and_then(|c| c.get(1).map(|m| m.as_str()))
                        .is_some_and(|arg| tainted_vars.iter().any(|tv| arg.contains(tv.as_str())));
                    if sql_hit || shell_hit {
                        let rule_id = if sql_hit {
                            "taint-sql-injection"
                        } else {
                            "taint-command-injection"
                        };
                        let title = if sql_hit {
                            "Unsanitized untrusted data flows to SQL sink"
                        } else {
                            "Unsanitized untrusted data flows to OS command sink"
                        };
                        let ev_id = stable_id("ev", &["taint", rule_id, &rel, &ln.to_string()]);
                        evidence.push(Evidence {
                            id: ev_id.clone(),
                            observable_ids: Vec::new(),
                            trust: TrustLevel::TrustedToolOutput,
                            origin: format!("{rel}:{ln}"),
                            content_type: None,
                            hash: stable_id("sha", &[line.trim()]),
                            retrieved_at: now.clone(),
                            execution: "none".into(),
                            execution_tier: ExecutionTier::Host,
                            summary: title.into(),
                            redacted_data: None,
                            raw_artifact_ref: None,
                        });
                        findings.push(Finding {
                            id: stable_id("find", &["taint", rule_id, &rel, &ln.to_string()]),
                            title: title.into(),
                            severity: FindingSeverity::High,
                            confidence: FindingConfidence::Confirmed,
                            confidence_score: Some(0.88),
                            scanner: "code.taint_analysis".into(),
                            rule: rule_id.into(),
                            target: rel.clone(),
                            file: Some(rel.clone()),
                            line: Some(ln),
                            evidence_ids: vec![ev_id],
                            timestamps: FindingTimestamps {
                                created_at: now.clone(),
                                updated_at: now.clone(),
                                verified_at: None,
                            },
                            tool_version: tool_version.clone(),
                            environment: ExecutionTier::Host,
                            fingerprint: None,
                            masked_value: None,
                            interpretation: None,
                            remediation: Some(
                                "Sanitize or parameterize untrusted input before passing to sinks."
                                    .into(),
                            ),
                            status: FindingStatus::Open,
                            linked_task_id: None,
                            raw_artifact_ref: None,
                        });
                    }
                }
            }
        }
    }

    if matches!(mode, UnifiedScanMode::Container | UnifiedScanMode::All) {
        let cfiles = collect_files_confined(&canonical, is_container_file);
        files_scanned += cfiles.len();
        for f in cfiles {
            let Ok(content) = std::fs::read_to_string(&f) else {
                continue;
            };
            let rel = f
                .strip_prefix(&canonical)
                .unwrap_or(&f)
                .to_string_lossy()
                .to_string();
            let lines: Vec<&str> = content.lines().collect();
            let has_from = lines
                .iter()
                .any(|l| l.trim_start().to_ascii_uppercase().starts_with("FROM "));
            let has_non_root_user = lines.iter().any(|l| {
                let u = l.trim_start().to_ascii_uppercase();
                u.starts_with("USER ") && !u.starts_with("USER ROOT")
            });
            if has_from && !has_non_root_user {
                findings.push(Finding {
                    id: stable_id("find", &["container", "dockerfile-user-root", &rel]),
                    title: "Dockerfile lacks a non-root USER setting. The process may run as root."
                        .into(),
                    severity: FindingSeverity::High,
                    confidence: FindingConfidence::Confirmed,
                    confidence_score: Some(0.95),
                    scanner: "container.lint".into(),
                    rule: "dockerfile-user-root".into(),
                    target: rel.clone(),
                    file: Some(rel.clone()),
                    line: Some(1),
                    evidence_ids: Vec::new(),
                    timestamps: FindingTimestamps {
                        created_at: now.clone(),
                        updated_at: now.clone(),
                        verified_at: None,
                    },
                    tool_version: tool_version.clone(),
                    environment: ExecutionTier::Host,
                    fingerprint: None,
                    masked_value: None,
                    interpretation: None,
                    remediation: Some("Add non-privileged `USER` before CMD/ENTRYPOINT.".into()),
                    status: FindingStatus::Open,
                    linked_task_id: None,
                    raw_artifact_ref: None,
                });
            }
            for (idx, l) in lines.iter().enumerate() {
                if l.contains("privileged: true") {
                    findings.push(Finding {
                        id: stable_id(
                            "find",
                            &[
                                "container",
                                "compose-privileged",
                                &rel,
                                &(idx + 1).to_string(),
                            ],
                        ),
                        title: "Compose service requests privileged: true".into(),
                        severity: FindingSeverity::Critical,
                        confidence: FindingConfidence::Confirmed,
                        confidence_score: Some(0.99),
                        scanner: "container.lint".into(),
                        rule: "compose-privileged".into(),
                        target: rel.clone(),
                        file: Some(rel.clone()),
                        line: Some(idx + 1),
                        evidence_ids: Vec::new(),
                        timestamps: FindingTimestamps {
                            created_at: now.clone(),
                            updated_at: now.clone(),
                            verified_at: None,
                        },
                        tool_version: tool_version.clone(),
                        environment: ExecutionTier::Host,
                        fingerprint: None,
                        masked_value: None,
                        interpretation: None,
                        remediation: Some(
                            "Drop `privileged: true` and grant minimal capabilities.".into(),
                        ),
                        status: FindingStatus::Open,
                        linked_task_id: None,
                        raw_artifact_ref: None,
                    });
                }
            }
        }
    }

    let components = if matches!(mode, UnifiedScanMode::Deps | UnifiedScanMode::All) {
        extract_sbom_components(&canonical)
    } else {
        Vec::new()
    };
    let components_tracked = components.len();
    if matches!(mode, UnifiedScanMode::Deps | UnifiedScanMode::All)
        && !components.is_empty()
        && !offline_deps_only
    {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(8))
            .build()
            .ok();
        if let Some(c) = client {
            let queries: Vec<Value> = components
                .iter()
                .take(100)
                .map(|comp| {
                    json!({
                        "package": { "name": comp.name, "ecosystem": comp.ecosystem },
                        "version": comp.version
                    })
                })
                .collect();
            if let Ok(resp) = c
                .post("https://api.osv.dev/v1/querybatch")
                .json(&json!({ "queries": queries }))
                .send()
                .await
            {
                if let Ok(val) = resp.json::<Value>().await
                    && let Some(results) = val.get("results").and_then(|v| v.as_array())
                {
                    for (comp, res) in components.iter().zip(results.iter()) {
                        if let Some(vulns) = res.get("vulns").and_then(|v| v.as_array()) {
                            for v in vulns {
                                let vid = v
                                    .get("id")
                                    .and_then(|s| s.as_str())
                                    .unwrap_or("OSV-UNKNOWN");
                                findings.push(Finding {
                                    id: stable_id("find", &["osv", &comp.name, &comp.version, vid]),
                                    title: format!(
                                        "Vulnerable dependency {}@{} ({vid})",
                                        comp.name, comp.version
                                    ),
                                    severity: FindingSeverity::High,
                                    confidence: FindingConfidence::Confirmed,
                                    confidence_score: Some(0.95),
                                    scanner: "dependency_scan".into(),
                                    rule: vid.into(),
                                    target: comp.purl.clone(),
                                    file: None,
                                    line: None,
                                    evidence_ids: Vec::new(),
                                    timestamps: FindingTimestamps {
                                        created_at: now.clone(),
                                        updated_at: now.clone(),
                                        verified_at: None,
                                    },
                                    tool_version: tool_version.clone(),
                                    environment: ExecutionTier::Host,
                                    fingerprint: None,
                                    masked_value: None,
                                    interpretation: None,
                                    remediation: Some(format!(
                                        "Upgrade {} beyond vulnerable version {}.",
                                        comp.name, comp.version
                                    )),
                                    status: FindingStatus::Open,
                                    linked_task_id: None,
                                    raw_artifact_ref: None,
                                });
                            }
                        }
                    }
                }
            } else {
                limitations.push(
                    "OSV advisory lookup unreachable; recorded CycloneDX inventory offline.".into(),
                );
            }
        }
    } else if matches!(mode, UnifiedScanMode::Deps | UnifiedScanMode::All) && offline_deps_only {
        limitations.push("Dependency audit ran in offline SBOM-only mode (--offline).".into());
    }

    let mut counts_by_severity = BTreeMap::new();
    for s in ["CRITICAL", "HIGH", "MEDIUM", "LOW", "INFO"] {
        counts_by_severity.insert(s.to_string(), 0usize);
    }
    for f in &findings {
        let key = format!("{:?}", f.severity).to_ascii_uppercase();
        *counts_by_severity.entry(key).or_insert(0) += 1;
    }

    Ok(UnifiedScanResult {
        target_dir: canonical.display().to_string(),
        mode,
        files_scanned,
        components_tracked,
        findings,
        evidence,
        limitations,
        counts_by_severity,
    })
}

pub fn build_investigation_from_scan(scan: &UnifiedScanResult) -> Investigation {
    let now = Utc::now().to_rfc3339();
    Investigation {
        id: stable_id("inv", &[&scan.target_dir]),
        session_id: "headless".into(),
        title: format!("Security Scan: {}", scan.target_dir),
        status: InvestigationStatus::Active,
        scope: create_default_inspection_scope(vec![scan.target_dir.clone()]),
        observables: HashMap::new(),
        evidence: scan
            .evidence
            .iter()
            .map(|e| (e.id.clone(), e.clone()))
            .collect(),
        findings: scan
            .findings
            .iter()
            .map(|f| (f.id.clone(), f.clone()))
            .collect(),
        reports: Vec::new(),
        created_at: now.clone(),
        updated_at: now,
    }
}

/// Deterministic remediation verification: re-runs only the matching scanner and confirms remaining count == 0.
pub async fn verify_finding_remediation(
    finding: &Finding,
    target_dir: impl AsRef<Path>,
) -> Result<bool, String> {
    let mode = match finding.scanner.as_str() {
        "secret.scan" => UnifiedScanMode::Secrets,
        "code.static_analysis" => UnifiedScanMode::Code,
        "code.taint_analysis" => UnifiedScanMode::Taint,
        "container.lint" => UnifiedScanMode::Container,
        "dependency_scan" => UnifiedScanMode::Deps,
        _ => UnifiedScanMode::All,
    };
    let rescan = run_deterministic_security_scan(target_dir, mode, true).await?;
    let still_present = rescan.findings.iter().any(|f| {
        if let (Some(fp1), Some(fp2)) = (&finding.fingerprint, &f.fingerprint) {
            fp1 == fp2
        } else {
            f.rule == finding.rule
                && f.file.as_deref().unwrap_or(&f.target)
                    == finding.file.as_deref().unwrap_or(&finding.target)
        }
    });
    Ok(!still_present)
}

#[test]
fn synthetic_token_capture_limits() {
    let pattern = github_token_pattern();
    for (prefix, min, max) in [("ghp_", 36, 36), ("github_pat_", 60, 82)] {
        for size in [min - 1, min, max, max + 1] {
            let value = format!("{prefix}{}", "a_0".repeat(30).get(..size).unwrap());
            let input = format!("[{value}]");
            assert_eq!(
                pattern
                    .captures(&input)
                    .and_then(|c| c.get(1))
                    .map(|m| m.as_str()),
                (min..=max).contains(&size).then_some(value.as_str())
            );
            assert!(!pattern.is_match(&format!("λ{value}")));
        }
    }
}
