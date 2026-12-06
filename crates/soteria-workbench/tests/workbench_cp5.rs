//! Zero-LLM deterministic workbench integration tests:
//! SAST, secrets + masking, taint trace, container lint, remediation verification,
//! SARIF 2.1.0 / Markdown reporting, safe artifact & log inspection, and host capability probe.

use soteria_workbench::{
    UnifiedScanMode, build_cyclonedx_sbom, build_investigation_from_scan, extract_sbom_components,
    inspect_artifact, inspect_security_log, probe_host_capabilities, render_markdown_report,
    render_sarif_report, run_deterministic_security_scan, verify_finding_remediation,
};
use std::io::Write;
use std::path::PathBuf;
use uuid::Uuid;

struct TempDirGuard(PathBuf);
impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let p = std::env::temp_dir().join(format!("{prefix}-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}
impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[tokio::test]
async fn cp5_deterministic_scan_sarif_and_remediation_verification_loop() {
    let ws = TempDirGuard::new("soteria-cp5-scan");
    let vuln_path = ws.0.join("app.ts");
    let aws_fixture = ["AKIA", "IOSFODNN7EXAMPLE"].join("");
    std::fs::write(
        &vuln_path,
        format!(
            "const awsKey = '{aws_fixture}';\n\
             const u = req.query.id;\n\
             db.query(`SELECT * FROM users WHERE id = ${{u}}`);\n\
             const tls = {{ rejectUnauthorized: false }};\n"
        ),
    )
    .unwrap();
    std::fs::write(
        ws.0.join("Dockerfile"),
        "FROM node:latest\nCMD [\"node\", \"app.js\"]\n",
    )
    .unwrap();
    std::fs::write(
        ws.0.join("package.json"),
        r#"{"dependencies":{"express":"^4.18.2"}}"#,
    )
    .unwrap();

    let res = run_deterministic_security_scan(&ws.0, UnifiedScanMode::All, true)
        .await
        .unwrap();
    assert!(res.findings.iter().any(|f| f.scanner == "secret.scan"));
    assert!(
        res.findings
            .iter()
            .any(|f| f.rule == "sast-sql-injection-template")
    );
    assert!(res.findings.iter().any(|f| f.rule == "sast-tls-disabled"));
    assert!(
        res.findings
            .iter()
            .any(|f| f.rule == "dockerfile-user-root")
    );
    assert_eq!(res.components_tracked, 1);

    // Ensure exposed secret raw value is never echoed in finding title/masked_value/markdown!
    let inv = build_investigation_from_scan(&res);
    let md = render_markdown_report(&inv, &res.limitations);
    assert!(
        !md.contains(&aws_fixture),
        "raw secret must never appear in report"
    );

    let sarif = render_sarif_report(&inv);
    assert_eq!(sarif["version"], "2.1.0");
    assert!(
        !sarif["runs"][0]["results"].as_array().unwrap().is_empty(),
        "SARIF results populated"
    );

    let sbom = build_cyclonedx_sbom("demo", &extract_sbom_components(&ws.0));
    assert_eq!(sbom["bomFormat"], "CycloneDX");
    assert_eq!(sbom["specVersion"], "1.5");

    // Remediate app.ts and confirm verify_finding_remediation returns true!
    let secret_finding = res
        .findings
        .iter()
        .find(|f| f.scanner == "secret.scan")
        .unwrap()
        .clone();
    std::fs::write(&vuln_path, "export const clean = true;\n").unwrap();
    assert!(
        verify_finding_remediation(&secret_finding, &ws.0)
            .await
            .unwrap()
    );
}

#[test]
fn cp5_safe_artifact_zip_and_log_sanitizer_never_execute_or_leak_ansi() {
    let ws = TempDirGuard::new("soteria-cp5-insp");
    let zip_path = ws.0.join("sample.zip");
    {
        let f = std::fs::File::create(&zip_path).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        let opts = zip::write::SimpleFileOptions::default();
        zw.start_file("hello.txt", opts).unwrap();
        zw.write_all(b"safe payload").unwrap();
        zw.finish().unwrap();
    }
    let art = inspect_artifact(&zip_path).unwrap();
    assert_eq!(art.magic_type, "application/zip");
    assert_eq!(art.archive_entries.len(), 1);
    assert!(!art.zip_bomb_flagged);

    let log_path = ws.0.join("auth.log");
    std::fs::write(
        &log_path,
        "\x1b[31mERROR\x1b[0m failed login from 203.0.113.42 Authorization: Bearer supersecret123456\n",
    )
    .unwrap();
    let log_res = inspect_security_log(&log_path).unwrap();
    assert_eq!(log_res.error_lines, 1);
    assert_eq!(log_res.top_ips[0].0, "203.0.113.42");
    assert!(!log_res.sanitized_excerpt[0].contains('\x1b'));
    assert!(!log_res.sanitized_excerpt[0].contains("supersecret123456"));

    let cap = probe_host_capabilities();
    assert!(!cap.execution_environments.is_empty());
}
