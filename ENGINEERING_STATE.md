# Soteria Rust Engineering State

## Current Checkpoint
**Phase II in progress.** CP9 qualified the original build. Functional acceptance remains open. See [the parity matrix](FUNCTIONAL_PARITY.md) and [current task](CURRENT_TASK.md).

## Completed Work
- **CP0** (`13706f5`): Independent 8-crate Cargo workspace & migration ledger.
- **CP1** (`39bae25`): Vertical slice (Authoritative `RuntimeSession`, `ExecutionScheduler`, SQLite replay, OpenAI-compatible SSE, Trust/Approval Ratatui views, `Terminal.app` visual verification).
- **CP2** (`719130f`): Multi-provider isolation (Anthropic, Gemini, GitHub Models, Mistral, Ollama), chunked `<think>` filter, error classification + `Retry-After` backoff, `ToolFailureLoopGuard`, SQLite `--resume`.
- **CP3** (`2463e01`): Context governor + strict accounting invariants, FTS5 virtual conversation memory + SHA-256 blobs + corruption recovery, incremental repo intelligence & capability selection.
- **CP4** (`b1aae74`): Async DNS SSRF protection, strict `ReadOnly` precedence over `allow` rules, fail-closed container/Seatbelt/bwrap builders, `UntrustedContentEnvelope` + secret redaction.
- **CP5** (`db151b1`): Deterministic zero-LLM cybersecurity workbench (`capabilities`, `scan`, `inspect-url`, `inspect-artifact`, `inspect-log`, `report`, `evidence`), SARIF 2.1.0 + Markdown, remediation verification.
- **CP6** (`b15eb80`): `SubagentOrchestrator` monotonic bounds, `TaskStore` DAG, `git worktree` manager, skill token budgets, stdio MCP JSON-RPC client, `Write` & `Grep` tools.
- **CP7** (`da67798`): Full interactive Ratatui overlays (`CommandPalette`, `ThemeStudio` w/ live full-canvas preview & revert, `ContextInspector`, async `FindingsDrawer` w/ Rule/Match/Fix inspector, `CapabilitiesView`, `SessionPicker`, `DiffReview`, `ConfigDrawer`, `Help`, `!cmd` lane, `/` autocomplete).
- **CP8** (`5b99d34`): CLI differential verification suite (`differential_cp8.rs`), honest ledger parity audit, and apples-to-apples Rust release vs read-only TS benchmarks.
- **CP9**: Clean release packaging (`target/release/soteria`), full workspace verification, clean `Terminal.app` release launch check, and read-only TS worktree integrity audit.

## Qualification Criteria
- Zero dependencies on Node.js, Bun, Ink, OpenTUI, JavaScript runtimes, or upstream `Soteria-*` worktrees at build or runtime.
- Strict `cargo fmt --all --check`, `cargo check --workspace --all-targets`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, and `cargo build --release --workspace` passing with zero warnings and zero failures.

## Phase II verified workflows

Command navigation, workspace-specific session switching, trust decisions and revocation, model request selection, and named provider profile management are integrated. Run `python3 tests/terminal_interactions.py target/debug/soteria` after building the CLI to reproduce the disposable terminal scenario. Cloud identity, provider-specific reasoning and the remaining inventory are open in the parity matrix.

The registry now gates effort and thinking controls by active model and transport in autocomplete, palette, help and dispatch. OpenAI o-series effort and Gemini 2.5 budgets have offline serialization coverage. Runtime coverage includes conversation-only and persistent preferences.

Local diagnostics milestone verified cargo fmt, all-target check, strict Clippy, release build and native release PTY interaction. Full workspace tests had 50 passes and seven failures at TCP mock setup (sandbox denied bind). Print-mode tests cover no-provider success, restored history, content privacy and errors.
