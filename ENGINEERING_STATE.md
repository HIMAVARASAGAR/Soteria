# Soteria Rust Engineering State

## Current Checkpoint
**CP3 — Context Governor, Memory & Repository Intelligence (VERIFIED)** → Advancing to **CP4 — Policy, Security & Execution Boundaries**

## Completed Work
- **CP0** (`13706f5`), **CP1** (`39bae25`), **CP2** (`719130f`) verified and committed.
- **CP3**:
  - `soteria-workbench::context`: `ContextBudget` (`plan_context_budget`), `build_context_accounting_report` guaranteeing `estimated_total_tokens` == exact sum of non-deferred categories and strict isolation from `provider_measured_input_tokens`, `build_request_size_report`, and `AutoCompactCircuitBreaker` (`MAX_CONSECUTIVE_AUTOCOMPACT_FAILURES = 3`, `AUTOCOMPACT_FAILURE_COOLDOWN_MS = 300_000`).
  - `soteria-workbench::repo_intel`: Incremental `RepositoryIndex` (symlink-contained walking, TS/Rust/Python symbol extraction, mtime/size incremental cache, token-budgeted `build_repo_map`), plus `discover_relevant_capabilities` selective schema budgeting.
  - `soteria-storage::memory`: SQLite FTS5 (`porter unicode61`) `VirtualConversationMemory` with SHA-256 content-addressed `.blob` artifact offloading + bounded eviction, corruption recovery (`integrity_check(1)` + auto-rebuild on corrupt DB), and `<untrusted-retrieved-memory>` escaping.
  - `soteria-runtime::compact` & `session.rs`: Deterministic `compact_conversation_history` + automatic compaction trigger integrated into `RuntimeSession::run_turn_loop`.

## Verification Results
- **CP3 Cargo suite**: `cargo fmt --all --check` PASS, `cargo check --workspace --all-targets` PASS, `cargo clippy --workspace --all-targets -- -D warnings` PASS, `cargo test --workspace` PASS (34/34 tests including FTS5 indexing/offloading/corruption recovery, context accounting category invariance, autocompact circuit breaker, and repo map budgeting).

## Next Implementation Steps (CP4)
1. Deep-read `Soteria-integration` `src/security/ssrfPolicy.ts` (DNS/connect validation lines 190–225), `src/security/untrustedChannel.ts`, `src/execution/{tiers.ts, containerRunner.ts}`, `src/utils/sandbox/*`, and `src/server/{cyberIdeServer.ts, cyberIdeHtml.ts}`.
2. Implement async DNS SSRF enforcement, persistent rule store (`allow`/`ask`/`deny` + authorized workspace directories), untrusted content isolation, OS sandbox adapters (macOS Seatbelt / Linux `bwrap` / Docker-Podman runner), and adversarial security test suite.
3. Verify and commit CP4.
