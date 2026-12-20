//! Markdown, JSON, and SARIF 2.1.0 security workbench exporters (`src/workbench/reporting.ts`).

use chrono::Utc;
use serde_json::{Value, json};
use soteria_core::workbench::{FindingSeverity, Investigation};
use std::collections::{BTreeMap, HashSet};

const DEFAULT_LIMITATIONS: &[&str] = &[
    "The scan does not automatically test suspected exploits against live production services.",
    "Code and credential checks cover local workspace files. Credentials are never tested against remote services.",
];

pub fn render_markdown_report(inv: &Investigation, extra_limitations: &[String]) -> String {
    let findings: Vec<_> = inv.findings.values().collect();
    let mut crit = 0usize;
    let mut high = 0usize;
    let mut med = 0usize;
    let mut low = 0usize;
    let mut info = 0usize;
    for f in &findings {
        match f.severity {
            FindingSeverity::Critical => crit += 1,
            FindingSeverity::High => high += 1,
            FindingSeverity::Medium => med += 1,
            FindingSeverity::Low => low += 1,
            FindingSeverity::Info => info += 1,
        }
    }

    let mut lines = vec![
        format!("# Soteria Security Report: {}", inv.title),
        String::new(),
        format!("- **Investigation ID:** `{}`", inv.id),
        format!("- **Status:** `{:?}`", inv.status),
        format!(
            "- **Execution Profile:** `{:?}` (network: `{:?}`)",
            inv.scope.execution_profile, inv.scope.network_egress
        ),
        format!("- **Generated At:** {}", Utc::now().to_rfc3339()),
        String::new(),
        "## Summary".into(),
        String::new(),
        format!(
            "- **Findings:** {} (CRITICAL: {}, HIGH: {}, MEDIUM: {}, LOW: {}, INFO: {})",
            findings.len(),
            crit,
            high,
            med,
            low,
            info
        ),
        format!("- **Evidence Items:** {}", inv.evidence.len()),
        format!("- **Observables:** {}", inv.observables.len()),
        String::new(),
        "## Findings".into(),
        String::new(),
    ];

    if findings.is_empty() {
        lines.push("No findings recorded in this scope.".into());
        lines.push(String::new());
    } else {
        for f in findings {
            lines.push(format!("### [{:?}] {}", f.severity, f.title));
            lines.push(format!(
                "- **ID:** `{}` · **Status:** `{:?}`",
                f.id, f.status
            ));
            lines.push(format!(
                "- **Scanner / Rule:** `{}` / `{}` (tier: `{:?}`)",
                f.scanner, f.rule, f.environment
            ));
            let loc = match (&f.file, f.line) {
                (Some(file), Some(line)) => format!("{file}:{line}"),
                (Some(file), None) => file.clone(),
                _ => f.target.clone(),
            };
            lines.push(format!("- **Target:** `{loc}`"));
            if let Some(ref fp) = f.fingerprint {
                lines.push(format!(
                    "- **Fingerprint:** `{fp}` ({})",
                    f.masked_value.as_deref().unwrap_or("****")
                ));
            }
            if let Some(ref rem) = f.remediation {
                lines.push(format!("- **Remediation:** {rem}"));
            }
            lines.push(String::new());
        }
    }

    if !inv.evidence.is_empty() {
        lines.push("## Evidence Provenance".into());
        lines.push(String::new());
        for ev in inv.evidence.values().take(50) {
            lines.push(format!(
                "- `{}` [{:?} | {:?}] `{}` — {} (`{}`)",
                ev.id, ev.trust, ev.execution_tier, ev.origin, ev.summary, ev.hash
            ));
        }
        lines.push(String::new());
    }

    lines.push("## Limitations & Unchecked Areas".into());
    lines.push(String::new());
    let mut seen = HashSet::new();
    for l in extra_limitations
        .iter()
        .map(String::as_str)
        .chain(DEFAULT_LIMITATIONS.iter().copied())
    {
        if seen.insert(l) {
            lines.push(format!("- {l}"));
        }
    }

    lines.join("\n")
}

pub fn render_sarif_report(inv: &Investigation) -> Value {
    let findings: Vec<_> = inv.findings.values().collect();
    let mut rules_map: BTreeMap<String, Value> = BTreeMap::new();
    for f in &findings {
        rules_map.entry(f.rule.clone()).or_insert_with(|| {
            json!({
                "id": f.rule,
                "shortDescription": { "text": f.title },
            })
        });
    }

    let results: Vec<Value> = findings
        .iter()
        .map(|f| {
            let level = match f.severity {
                FindingSeverity::Critical | FindingSeverity::High => "error",
                FindingSeverity::Medium => "warning",
                FindingSeverity::Low | FindingSeverity::Info => "note",
            };
            let mut phys = json!({
                "artifactLocation": { "uri": f.file.as_deref().unwrap_or(&f.target) }
            });
            if let Some(line) = f.line {
                phys["region"] = json!({ "startLine": line });
            }
            let msg = match &f.remediation {
                Some(r) => format!("{} — {r}", f.title),
                None => f.title.clone(),
            };
            json!({
                "ruleId": f.rule,
                "level": level,
                "message": { "text": msg },
                "locations": [{ "physicalLocation": phys }],
                "properties": {
                    "findingId": f.id,
                    "severity": f.severity,
                    "confidence": f.confidence,
                    "scanner": f.scanner,
                    "environment": f.environment,
                    "status": f.status,
                }
            })
        })
        .collect();

    json!({
        "$schema": "https://raw.githubusercontent.com/oasis-tcs/sarif-spec/master/Schemata/sarif-schema-2.1.0.json",
        "version": "2.1.0",
        "runs": [{
            "tool": {
                "driver": {
                    "name": "Soteria Workbench",
                    "version": env!("CARGO_PKG_VERSION"),
                    "rules": rules_map.into_values().collect::<Vec<_>>(),
                }
            },
            "results": results,
        }]
    })
}
