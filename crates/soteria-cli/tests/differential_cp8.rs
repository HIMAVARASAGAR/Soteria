//! CP8 differential & end-to-end CLI verification suite.

use soteria_core::theme::{SoteriaPaletteId, builtin_palette, validate_theme_json};
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn bin_path() -> &'static str {
    env!("CARGO_BIN_EXE_soteria")
}

fn fresh_temp_dir(label: &str) -> PathBuf {
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "soteria-cp8-{}-{}-{}",
        label,
        std::process::id(),
        seq
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn cp8_cli_capabilities_and_fail_closed_print_without_gateway() {
    let root = fresh_temp_dir("caps");
    let cfg = root.join("cfg");
    fs::create_dir_all(&cfg).unwrap();

    let cap_out = Command::new(bin_path())
        .args([
            "--config-dir",
            cfg.to_str().unwrap(),
            "capabilities",
            "--json",
        ])
        .output()
        .expect("run soteria capabilities --json");
    assert!(cap_out.status.success());
    let caps: serde_json::Value =
        serde_json::from_slice(&cap_out.stdout).expect("parse capabilities JSON");
    assert!(caps.get("platform").is_some());
    assert!(caps.get("executionEnvironments").is_some());

    // Fail-closed: empty provider env MUST fail -p without falling back to an external gateway.
    let print_out = Command::new(bin_path())
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .args([
            "--config-dir",
            cfg.to_str().unwrap(),
            "--cwd",
            root.to_str().unwrap(),
            "--trust-read-only",
            "-p",
            "hello",
        ])
        .output()
        .expect("run soteria -p with empty env");
    assert!(!print_out.status.success());
    let stderr = String::from_utf8_lossy(&print_out.stderr);
    assert!(
        stderr.contains("never injects an implicit upstream gateway"),
        "expected explicit gateway-free refusal, got: {stderr}"
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn cp8_cli_scan_sarif_markdown_and_critical_exit_code_2() {
    let root = fresh_temp_dir("scan");
    let cfg = root.join("cfg");
    let ws_dirty = root.join("ws_dirty");
    let ws_clean = root.join("ws_clean");
    fs::create_dir_all(&cfg).unwrap();
    fs::create_dir_all(&ws_dirty).unwrap();
    fs::create_dir_all(&ws_clean).unwrap();

    // Critical AWS secret + SQLi + container root
    fs::write(
        ws_dirty.join(".env.sample"),
        "AWS_ACCESS_KEY_ID=AKIAIOSFODNN7EXAMPLE\n",
    )
    .unwrap();
    fs::write(
        ws_dirty.join("app.ts"),
        "const q = `SELECT * FROM users WHERE id = ${req.params.id}`;\ndb.query(q);\n",
    )
    .unwrap();
    fs::write(ws_clean.join("README.md"), "# Clean workspace\n").unwrap();

    // Dirty workspace -> SARIF 2.1.0 + exit code 2 on CRITICAL finding
    let dirty_out = Command::new(bin_path())
        .args([
            "--config-dir",
            cfg.to_str().unwrap(),
            "scan",
            "all",
            ws_dirty.to_str().unwrap(),
            "--offline",
            "--sarif",
        ])
        .output()
        .expect("run soteria scan on dirty workspace");
    assert_eq!(dirty_out.status.code(), Some(2));
    let sarif: serde_json::Value =
        serde_json::from_slice(&dirty_out.stdout).expect("valid SARIF 2.1.0 JSON");
    assert_eq!(sarif["version"], "2.1.0");
    let results = sarif["runs"][0]["results"]
        .as_array()
        .expect("SARIF results array");
    assert!(!results.is_empty(), "expected findings in dirty workspace");
    // Secret must remain masked cleanly in SARIF text
    let sarif_raw = String::from_utf8_lossy(&dirty_out.stdout);
    assert!(
        !sarif_raw.contains("AKIAIOSFODNN7EXAMPLE"),
        "raw secret leaked in SARIF output"
    );

    // Clean workspace -> exit code 0 + markdown report check
    let clean_out = Command::new(bin_path())
        .args([
            "--config-dir",
            cfg.to_str().unwrap(),
            "report",
            "--format",
            "markdown",
            ws_clean.to_str().unwrap(),
        ])
        .output()
        .expect("run soteria report on clean workspace");
    assert!(clean_out.status.success());
    let md = String::from_utf8_lossy(&clean_out.stdout);
    assert!(md.contains("# Soteria Security Report:"));

    // SSRF refusal via CLI inspect-url on loopback/RFC1918
    let ssrf_out = Command::new(bin_path())
        .args([
            "--config-dir",
            cfg.to_str().unwrap(),
            "inspect-url",
            "http://169.254.169.254/latest/meta-data/",
        ])
        .output()
        .expect("run soteria inspect-url on metadata IP");
    assert!(!ssrf_out.status.success());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn cp8_differential_theme_schema_contrast_and_alias_parity() {
    assert_eq!(SoteriaPaletteId::ALL.len(), 8);
    for id in SoteriaPaletteId::ALL {
        let def = builtin_palette(id);
        let json = serde_json::to_string(&def).expect("serialize builtin palette");
        let parsed = validate_theme_json(&json).expect("validate round-tripped builtin palette");
        assert_eq!(parsed.definition.name, def.name);
        assert!(parsed.warnings.is_empty());
    }
    assert_eq!(
        SoteriaPaletteId::from_name_or_alias("light-daltonized"),
        Some(SoteriaPaletteId::Paper)
    );
    assert_eq!(
        SoteriaPaletteId::from_name_or_alias("dark-daltonized"),
        Some(SoteriaPaletteId::Lavender)
    );
}
