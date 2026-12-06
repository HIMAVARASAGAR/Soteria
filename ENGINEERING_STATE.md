# Soteria Rust Engineering State

## Current Checkpoint
**CP4 — Policy, Security & Execution Boundaries (VERIFIED)** → Advancing to **CP5 — Deterministic Cybersecurity Workbench**

## Completed Work
- **CP0** (`13706f5`), **CP1** (`39bae25`), **CP2** (`719130f`), **CP3** (`2463e01`) verified and committed.
- **CP4** (`soteria-security`):
  - `ssrf.rs`: Added `validate_public_http_url_with_dns` enforcing `is_strict_blocked_ip` across resolved DNS socket addresses (`tokio::net::lookup_host`), blocking localhost, 169.254.169.254, RFC1918, CGNAT, ULA, link-local, and IPv6-mapped IPv4 literals.
  - `untrusted.rs`: Exact port of `untrustedChannel.ts` (`wrap_untrusted_external_content`, `format_untrusted_data_channel_for_model`, prompt-injection detection indicators, spoofed boundary tag escaping, `execution = "none"`).
  - `rules.rs`: Exact port of `permissionRuleParser.ts` (`PermissionRuleSet`, escaped parentheses rules, legacy tool normalization, `deny` > `ask` > `allow` strictly subordinate to universal read-only enforcement).
  - `sandbox.rs`: Port of `tiers.ts` & `containerRunner.ts` + OS sandboxing (`build_hardened_container_args`, `build_macos_seatbelt_profile`, `build_linux_bwrap_args`, fail-closed `resolve_execution_tier`).
  - `tests/adversarial_cp4.rs`: Adversarial suite covering DNS SSRF, untrusted tag spoofing, read-only override of `allow` rules, shell-injection container args, and fail-closed tier resolution.

## Verification Results
- **CP4 Cargo suite**: `cargo fmt --all --check` PASS, `cargo check --workspace --all-targets` PASS, `cargo clippy --workspace --all-targets -- -D warnings` PASS, `cargo test --workspace` PASS (38/38 tests).

## Next Implementation Steps (CP5)
1. Deep-read `Soteria-integration` `src/workbench/{scanners.ts, inspectors.ts, remediation.ts, reporting.ts}`, `src/capabilities/{registry.ts, probe.ts}`, `src/cli/workbenchCli.ts`, `SecretScanTool`, `SecurityScanTool`, `TaintAnalysisTool`, `ContainerSecurityTool`, and `SBOMGeneratorTool`.
2. Implement zero-LLM scanners (SAST, secrets + Shannon entropy, AST/dataflow taint, Dockerfile/Compose lint), CycloneDX 1.5 SBOM + dependency audit, safe ZIP/log/URL-TLS-HTTP inspectors, remediation->re-scan verification, capability probe registry, and Markdown/JSON/SARIF 2.1.0 exporters + `soteria` subcommands.
3. Add deterministic differential & regression tests and commit CP5.
