//! Safe zero-execution artifact, security log, and URL/DNS/HTTP pipeline inspectors
//! (`src/workbench/inspectors.ts`). Never executes payloads, enforces ZIP-bomb bounds,
//! sanitizes ANSI escapes, and validates public URLs + DNS against SSRF policy.

use chrono::Utc;
use regex::Regex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use soteria_core::redaction::{redact_secrets, sanitize_terminal_text};
use soteria_core::workbench::{
    Evidence, ExecutionTier, Finding, FindingConfidence, FindingSeverity, FindingStatus,
    FindingTimestamps, Investigation, InvestigationStatus, Observable, ObservableKind, Scope,
    TrustLevel,
};
use soteria_security::scope::create_default_inspection_scope;
use soteria_security::ssrf::{SsrfValidationOptions, validate_public_http_url_with_dns};
use soteria_security::untrusted::{
    format_untrusted_data_channel_for_model, wrap_untrusted_external_content,
};
use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::path::Path;
use std::sync::LazyLock;

const MAX_ARTIFACT_HASH_BYTES: u64 = 100 * 1024 * 1024;
const MAX_ARCHIVE_INSPECT_BYTES: u64 = 20 * 1024 * 1024;
const MAX_ARCHIVE_EXPAND_BYTES: u64 = 64 * 1024 * 1024;
const MAX_ARCHIVE_RATIO: u64 = 100;
const MAX_HTTP_INSPECT_BYTES: usize = 512 * 1024;

static IPV4_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(?:\d{1,3}\.){3}\d{1,3}\b").unwrap());
static LOG_ERR_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(?:error|fail(?:ed)?|unauthorized|forbidden|denied|exception|fatal|timeout)\b",
    )
    .unwrap()
});

fn make_id(prefix: &str, parts: &[&str]) -> String {
    let mut h = Sha256::new();
    h.update(parts.join("|").as_bytes());
    let hex_s = hex::encode(h.finalize());
    format!("{prefix}-{}", &hex_s[..12])
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveEntryMeta {
    pub name: String,
    pub compressed_size: u64,
    pub uncompressed_size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactInspectionResult {
    pub file_path: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub magic_type: String,
    pub archive_entries: Vec<ArchiveEntryMeta>,
    pub total_uncompressed_bytes: u64,
    pub zip_bomb_flagged: bool,
    pub findings: Vec<Finding>,
}

fn detect_magic_type(buf: &[u8], ext: &str) -> &'static str {
    if buf.len() >= 4 {
        if &buf[..4] == b"\x7fELF" {
            return "application/x-elf";
        }
        if &buf[..2] == b"MZ" {
            return "application/x-dosexec (PE/MZ)";
        }
        if buf[0] == 0x50 && buf[1] == 0x4b && (buf[2] == 0x03 || buf[2] == 0x05) {
            return "application/zip";
        }
        if buf[0] == 0x1f && buf[1] == 0x8b {
            return "application/gzip";
        }
        if buf.starts_with(b"%PDF-") {
            return "application/pdf";
        }
        if buf[..4] == [0xcf, 0xfa, 0xed, 0xfe] {
            return "application/x-mach-binary";
        }
    }
    if buf.starts_with(b"#!") {
        return "text/x-script (shebang)";
    }
    match ext {
        "json" => "application/json",
        "js" | "ts" | "py" | "rs" | "sh" => "text/plain (source)",
        _ => "application/octet-stream",
    }
}

pub fn inspect_artifact(path: impl AsRef<Path>) -> Result<ArtifactInspectionResult, String> {
    let p = path.as_ref();
    let meta = std::fs::metadata(p).map_err(|e| e.to_string())?;
    let size_bytes = meta.len();
    if size_bytes > MAX_ARTIFACT_HASH_BYTES {
        return Err(format!(
            "Artifact size ({size_bytes}B) exceeds 100 MiB safe inspection cap"
        ));
    }

    let mut file = std::fs::File::open(p).map_err(|e| e.to_string())?;
    let mut header = [0u8; 64];
    let head_len = file.read(&mut header).unwrap_or(0);
    let ext = p
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let magic_type = detect_magic_type(&header[..head_len], &ext).to_string();

    let all_bytes = std::fs::read(p).map_err(|e| e.to_string())?;
    let mut h = Sha256::new();
    h.update(&all_bytes);
    let sha256 = hex::encode(h.finalize());

    let mut archive_entries = Vec::new();
    let mut total_uncompressed_bytes = 0u64;
    let mut zip_bomb_flagged = false;
    let mut findings = Vec::new();
    let now = Utc::now().to_rfc3339();

    if magic_type == "application/zip" && size_bytes <= MAX_ARCHIVE_INSPECT_BYTES {
        let cursor = std::io::Cursor::new(&all_bytes);
        if let Ok(mut zip) = zip::ZipArchive::new(cursor) {
            for i in 0..zip.len().min(500) {
                if let Ok(entry) = zip.by_index(i) {
                    let comp = entry.compressed_size();
                    let uncomp = entry.size();
                    total_uncompressed_bytes = total_uncompressed_bytes.saturating_add(uncomp);
                    let entry_name = entry
                        .name()
                        .map(|c| c.into_owned())
                        .unwrap_or_else(|_| "<invalid-utf8>".into());
                    archive_entries.push(ArchiveEntryMeta {
                        name: sanitize_terminal_text(&entry_name),
                        compressed_size: comp,
                        uncompressed_size: uncomp,
                    });
                    if total_uncompressed_bytes > MAX_ARCHIVE_EXPAND_BYTES
                        || (comp > 0 && uncomp / comp > MAX_ARCHIVE_RATIO)
                    {
                        zip_bomb_flagged = true;
                        break;
                    }
                }
            }
        }
        if zip_bomb_flagged {
            findings.push(Finding {
                id: make_id("find", &["zip_bomb", &sha256]),
                title: "Archive flagged for excessive expansion ratio or size (potential zip bomb)"
                    .into(),
                severity: FindingSeverity::High,
                confidence: FindingConfidence::Confirmed,
                confidence_score: Some(0.95),
                scanner: "artifact.inspect".into(),
                rule: "archive-zip-bomb-guard".into(),
                target: p.display().to_string(),
                file: Some(p.display().to_string()),
                line: None,
                evidence_ids: Vec::new(),
                timestamps: FindingTimestamps {
                    created_at: now.clone(),
                    updated_at: now,
                    verified_at: None,
                },
                tool_version: env!("CARGO_PKG_VERSION").into(),
                environment: ExecutionTier::Host,
                fingerprint: Some(sha256[..16].to_string()),
                masked_value: None,
                interpretation: None,
                remediation: Some(
                    "Do not extract archive directly; inspect entries safely.".into(),
                ),
                status: FindingStatus::Open,
                linked_task_id: None,
                raw_artifact_ref: None,
            });
        }
    }

    Ok(ArtifactInspectionResult {
        file_path: p.display().to_string(),
        size_bytes,
        sha256,
        magic_type,
        archive_entries,
        total_uncompressed_bytes,
        zip_bomb_flagged,
        findings,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogInspectionResult {
    pub file_path: String,
    pub total_lines: usize,
    pub error_lines: usize,
    pub top_ips: Vec<(String, usize)>,
    pub sanitized_excerpt: Vec<String>,
}

pub fn inspect_security_log(path: impl AsRef<Path>) -> Result<LogInspectionResult, String> {
    let p = path.as_ref();
    let raw = std::fs::read_to_string(p).map_err(|e| e.to_string())?;
    let mut ip_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut error_lines = 0usize;
    let mut excerpt = Vec::new();
    let mut total_lines = 0usize;

    for line in raw.lines() {
        total_lines += 1;
        let clean = sanitize_terminal_text(&redact_secrets(line));
        for m in IPV4_RE.find_iter(&clean) {
            *ip_counts.entry(m.as_str().to_string()).or_insert(0) += 1;
        }
        if LOG_ERR_RE.is_match(&clean) {
            error_lines += 1;
            if excerpt.len() < 40 {
                excerpt.push(clean);
            }
        }
    }

    let mut top_ips: Vec<(String, usize)> = ip_counts.into_iter().collect();
    top_ips.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    top_ips.truncate(15);

    Ok(LogInspectionResult {
        file_path: p.display().to_string(),
        total_lines,
        error_lines,
        top_ips,
        sanitized_excerpt: excerpt,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UrlInspectionResult {
    pub normalized_url: String,
    pub status_code: Option<u16>,
    pub resolved_ips: Vec<String>,
    pub missing_security_headers: Vec<String>,
    pub untrusted_preview: Option<String>,
    pub investigation: Investigation,
    pub errors: Vec<String>,
}

pub async fn inspect_url_pipeline(
    raw_url: &str,
    allow_private: bool,
    use_get: bool,
) -> Result<UrlInspectionResult, String> {
    let mut scope: Scope = create_default_inspection_scope(Vec::new());
    scope.allow_private_networks = allow_private;
    let ssrf_opts = SsrfValidationOptions {
        allow_private_or_loopback: allow_private,
        allowed_hosts: scope.allowed_domains.clone(),
        allowed_cidrs: scope.allowed_cidrs.clone(),
    };

    let (parsed, addrs) = validate_public_http_url_with_dns(raw_url, &ssrf_opts).await?;
    let normalized_url = parsed.to_string();
    let resolved_ips: Vec<String> = addrs.iter().map(|a| a.ip().to_string()).collect();
    let now = Utc::now().to_rfc3339();

    let mut inv = Investigation {
        id: make_id("inv", &["url", &normalized_url]),
        session_id: "headless".into(),
        title: format!(
            "URL Investigation: {}",
            parsed.host_str().unwrap_or("target")
        ),
        status: InvestigationStatus::Active,
        scope,
        observables: HashMap::new(),
        evidence: HashMap::new(),
        findings: HashMap::new(),
        reports: Vec::new(),
        created_at: now.clone(),
        updated_at: now.clone(),
    };

    let obs_id = make_id("obs", &["url", &normalized_url]);
    inv.observables.insert(
        obs_id.clone(),
        Observable {
            id: obs_id.clone(),
            kind: ObservableKind::Url,
            value: normalized_url.clone(),
            normalized_value: normalized_url.clone(),
            source_tool_use_id: None,
            first_seen_at: now.clone(),
            metadata: None,
        },
    );

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(12))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| e.to_string())?;

    let req = if use_get {
        client.get(&normalized_url)
    } else {
        client.head(&normalized_url)
    };

    let mut errors = Vec::new();
    let mut status_code = None;
    let mut missing_headers = Vec::new();
    let mut untrusted_preview = None;

    match req.send().await {
        Ok(resp) => {
            let code = resp.status().as_u16();
            status_code = Some(code);
            let hdrs = resp.headers().clone();
            for req_hdr in [
                "strict-transport-security",
                "content-security-policy",
                "x-content-type-options",
                "x-frame-options",
            ] {
                if !hdrs.contains_key(req_hdr) {
                    missing_headers.push(req_hdr.to_string());
                }
            }
            let ctype = hdrs
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("application/octet-stream")
                .to_string();

            let bytes = resp.bytes().await.unwrap_or_default();
            let capped = &bytes[..bytes.len().min(MAX_HTTP_INSPECT_BYTES)];
            let body_text = String::from_utf8_lossy(capped);
            let mut h = Sha256::new();
            h.update(capped);
            let body_hash = format!("sha256:{}", hex::encode(h.finalize()));

            let ev_id = make_id("ev", &["http", &normalized_url, &body_hash]);
            inv.evidence.insert(
                ev_id.clone(),
                Evidence {
                    id: ev_id.clone(),
                    observable_ids: vec![obs_id],
                    trust: TrustLevel::UntrustedExternal,
                    origin: normalized_url.clone(),
                    content_type: Some(ctype.clone()),
                    hash: body_hash,
                    retrieved_at: now.clone(),
                    execution: "none".into(),
                    execution_tier: ExecutionTier::Host,
                    summary: format!("HTTP {code} ({}B fetched)", capped.len()),
                    redacted_data: None,
                    raw_artifact_ref: None,
                },
            );

            if !capped.is_empty() {
                let env = wrap_untrusted_external_content(
                    &normalized_url,
                    Some(&ctype),
                    &body_text.chars().take(8192).collect::<String>(),
                    TrustLevel::UntrustedExternal,
                );
                untrusted_preview = Some(format_untrusted_data_channel_for_model(&env));
            }

            if !missing_headers.is_empty() {
                let f_id = make_id("find", &["http.headers", &normalized_url]);
                inv.findings.insert(
                    f_id.clone(),
                    Finding {
                        id: f_id,
                        title: format!(
                            "Missing HTTP security headers: {}",
                            missing_headers.join(", ")
                        ),
                        severity: FindingSeverity::Low,
                        confidence: FindingConfidence::Confirmed,
                        confidence_score: Some(0.95),
                        scanner: "http.safe_fetch".into(),
                        rule: "http-missing-security-headers".into(),
                        target: normalized_url.clone(),
                        file: None,
                        line: None,
                        evidence_ids: vec![ev_id],
                        timestamps: FindingTimestamps {
                            created_at: now.clone(),
                            updated_at: now,
                            verified_at: None,
                        },
                        tool_version: env!("CARGO_PKG_VERSION").into(),
                        environment: ExecutionTier::Host,
                        fingerprint: None,
                        masked_value: None,
                        interpretation: None,
                        remediation: Some(format!(
                            "Configure {} headers on responses.",
                            missing_headers.join(", ")
                        )),
                        status: FindingStatus::Open,
                        linked_task_id: None,
                        raw_artifact_ref: None,
                    },
                );
            }
        }
        Err(e) => errors.push(format!("HTTP: {e}")),
    }

    Ok(UrlInspectionResult {
        normalized_url,
        status_code,
        resolved_ips,
        missing_security_headers: missing_headers,
        untrusted_preview,
        investigation: inv,
        errors,
    })
}
