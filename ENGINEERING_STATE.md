# Soteria Rust Engineering State

## Current Checkpoint
**CP0 — Reference discovery and isolation (VERIFIED & COMMITTED)** → Advancing to **CP1 — Complete vertical slice**

## Completed Work
- Verified read-only reference worktree commits across all 4 worktrees (`Soteria-integration` at `b9f8120f` contains full union of `codex/security-hardening` `b0996412`, `architecture/performance-v2` `c5184e3c`, Checkpoints 0–6 `faf34c58`, and pre-Rust UI Checkpoints 1–3).
- Left all 4 existing TypeScript worktrees untouched.
- Verified Rust toolchain (`rustc 1.96.0`, `cargo 1.96.0`, `clippy 0.1.96`, `rustfmt 1.9.0-stable`) and crates.io dependencies (`ratatui 0.30.2`, `crossterm 0.29.0`, `tokio 1.54.1`, `clap 4.6.10`, `reqwest 0.13.5`, `rusqlite 0.43.0`, `rustls 0.23.48`).
- Scaffolded 8-crate layered Cargo workspace (`soteria-core`, `soteria-security`, `soteria-storage`, `soteria-providers`, `soteria-workbench`, `soteria-runtime`, `soteria-tui`, `soteria-cli`) and `MIGRATION_LEDGER.md`.
- Passed `cargo fmt --all --check`, `cargo check --workspace --all-targets`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace`.

## Architectural Decisions
1. **Strict layered crate DAG**: `soteria-tui` cannot invoke providers or bypass policy; `soteria-workbench` has zero LLM/provider dependency so deterministic workflows are statically model-free; `soteria-providers` has zero permission-bypass hooks.
2. **SQLite + FTS5 via `rusqlite` (`bundled`)**: Ensures cross-platform SQLite 3 with FTS5 without requiring host SQLite headers.
3. **Pure Ratatui (`0.30.2`) + Crossterm (`0.29.0`)**: Replaces both Ink and OpenTUI natively with full cell canvas control (`Block`/`Paragraph`/custom buffer widgets), fixing canvas/light-theme contrast and terminal restoration natively.

## Verification Results
- CP0: `cargo fmt --all --check` PASS, `cargo check --workspace --all-targets` PASS, `cargo clippy --workspace --all-targets -- -D warnings` PASS, `cargo test --workspace` PASS (8 crates, all starter unit tests pass).

## Known Defects / Notes
- `rustls` latest crates.io hit `0.24.0-dev.3` pre-release; using `reqwest`'s bundled stable `rustls` feature + will pin stable `rustls 0.23` when migrating custom TLS inspector in CP5.

## Next Implementation Steps
1. Scaffold initial workspace crates and verify CP0 (`cargo fmt`, `cargo check`, `cargo clippy`, `cargo test`), then commit CP0.
2. Deep-read core reference sources for CP1 vertical slice (`AgentSessionRuntime`, `ExecutionScheduler`, `SemanticEventStore`, `scopePolicy`, `approvalClassifier`, `OpenAI`/SSE stream normalization, `FileReadTool`/read-only execution, `soteriaThemeSchema`, `Welcome` + `Conversation` SVGs `01`/`02`).
3. Implement and end-to-end verify CP1 vertical slice (including native `Terminal.app` capture of `Lavender` and `Paper` themes against mock provider).
