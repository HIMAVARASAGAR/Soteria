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

## Phase III Verified Deliverables

- **Part A (`d70934b`) — Live Evaluation Defects Fixed**:
  - Byte-safe SSE buffer + 120s chunk timeout + `ToolInputDelta` + extended OpenAI/Anthropic/Gemini reasoning & discovery metadata (`soteria-providers`).
  - Grapheme & display-width `ComposerState` (arrows, Home/End, word nav/delete, multiline `Shift+Enter`/`Ctrl+J`, history, mouse click placement, bracketed paste).
  - Exact wrapped `VisualRow` transcript layout, synchronized bottom-following & scroll bounds across resize (`80x24`, `120x30`, `160x45`, `241x63`), 1-to-1 mouse hitboxes, turn-grouped tool blocks, `pulldown-cmark` + `syntect` Markdown & real `similar::TextDiff` diffs.
  - Non-overlapping turn lifecycle + queued/steering follow-ups, rich failure diagnostics + recovery suggestions, verified `capabilities` checks, and zero-LLM redacted deterministic `/export`.
- **Parts B, C, D (`028b3dc`) — Web, MCP, Plugins, Hooks, Connectors & Parity**:
  - Native Exa hosted Streamable HTTP MCP `WebSearch` & `WebFetch` (`web_search.rs`) with SSRF validation, domain filtering, secret scrubbing, and 12 KiB output caps (tested against mock HTTP MCP + live Exa MCP endpoint probe).
  - Full `McpManager` (`stdio`, Streamable HTTP + `Mcp-Session-Id`, Legacy SSE `event: endpoint`, resources, prompts, PKCE/OAuth discovery, `.mcp.json`), trust-gated `PluginManager` & `HookRegistry`, `ConnectorRegistry` (available vs connected, auth state, read/write capabilities), SQLite session rename/tag/branch, 9 additional provider presets, and 17 parity slash commands.
- **Part E (`b47e50c`) — Native Rust Agent-S Computer-Use Subsystem**:
  - New workspace crate `crates/soteria-agent-s` (`Apache-2.0`, attributed to Simular AI `Agent-S` in `NOTICE` and documented in `AGENT_S_TRACEABILITY.md`) + native multimodal `ProviderImageInput`/`UserMultimodal` across OpenAI, Anthropic, and Gemini adapters.
  - Safe AST `AciAction` parser replacing Python `eval`/`exec`, `AgentS3` Worker + reflection + image/turn flushing + `CodeAgent` sub-loop, `bBoN` `BehaviorNarrator` + `ComparativeJudge`, S2 `SubtaskDag` + `ExperienceMemoryStore`, S4 `ShadowInterfaceVariant` split guard, runtime `ComputerUse` tool & `/computer-use` command gated by `TrustMode::Trusted`.
- **Part F — Dynamic Orchestration Telemetry & DAG Readiness Foundation**:
  - `OrchestrationTelemetryCollector` + `SubagentExecutionTelemetry` (`wall_time_ms`, tokens, `tool_calls`, `redundant_reads`, `failed_tools`, `retries`, `completion_verified`), deduplicated subagent cache hits, `TaskStore::ready_tasks()`, and `/agents telemetry`.

## Phase IV Live Evaluation Fixes & Boundary Enforcement

- **Activity Indicator & Interactive Control Center (`soteria-core`, `soteria-tui`)**: Fixed spinner verb persistence across an entire turn (`TurnStarted`), wired `RuntimeEvent::ToolProgress` live step visibility, fixed `model_picker.rs` reasoning column clipping, and added the interactive Control Center modal (`management.rs`) for `/mcp`, `/plugin`, `/connectors`, `/hooks`, `/computer-use`, and `/agents telemetry`.
- **Provider Catalog, Reasoning & Keychain Diagnostics (`soteria-providers`, `soteria-runtime`, `soteria-storage`, `soteria-cli`)**: Added first-party NVIDIA NIM (`integrate.api.nvidia.com`) & OpenAI catalog fallback classifications (`Chat`, `Vision`, `Reasoning`, `Embedding`, `Rerank`, `Safety`, `Audio`, `Video`), route-scoped `route_reasoning_overrides` SQLite persistence, exact `ReasoningCapability::choices()` enumeration in `system_prompt` and `RuntimeStatus("reasoning")`, non-clamped `Vendor` effort choices, Keychain read skip for local `-p /command`, and explicit macOS ACL CDHash rebuild diagnostics.
- **Strict Outside-Workspace Read-Only Enforcement (`soteria-security`, `soteria-runtime`)**: Verified `WorkspaceTrustPolicy` + `ReadFileTool` + macOS `sandbox-exec` (`BashTool`, `HookManager`, `CodeAgent`, `!cmd`) deny outside-workspace writes and host credential/keychain reads even under `TrustMode::Trusted` (`trust::tests` + `tools::tests` + `adversarial_cp4.rs`).
- **Agent-S Computer-Use Reliability (`soteria-agent-s`)**: Fixed truncated grounding responses (`aci.rs` + `formatters.rs`), reduced live macOS screenshot payloads via `1440px` bilinear downscaling + PNG Sub filtering (`374,087 bytes` at `1440x936px` verified live on host) + `8 MiB` / 4-image `flush_messages` budget pruning (`worker.rs`), enforced upstream `agent.done()` verification + premature zero-action rejection + transient error recovery (`memory.rs`, `agent_s.rs`, `e2e_agent_s.rs`), and improved macOS `open -a` + `activate` focus handling (`desktop_env.rs`).

## Phase V Unified Discovery, Agent-S Decoupling, Turn Flow & Provenance

- **Part A — Unified Model Capability Resolution (`soteria-providers`, `soteria-workbench`, `soteria-runtime`, `soteria-tui`)**: Integrated persistent `ModelsDevCatalog` cache (`<config_dir>/models-dev-cache.json`, 6h TTL, offline fallback) alongside native provider discovery in unified `ResolvedModelInfo` (reasoning efforts/budgets, interleaved field, modalities, `context`/`input`/`output` limits, tool/structured output, pricing, provenance & conflict surfacing). Fixed `/context` defaulting to `32,768` and fixed provider-measured token usage capture (`input_tokens`/`output_tokens`/`x_groq.usage`, resume rehydration, tool-only turns). Separated user `/effort` selector from diagnostic `/effort protocol <mode>`. Verified `stepfun-ai/step-5-preview` (`nvidia`) -> `1,048,576` context & 7-level effort matrix `[none, minimal, low, medium, high, xhigh, max]`.
- **Part B — Independent Agent-S3 Roles & Guided Setup (`soteria-storage`, `soteria-runtime`, `soteria-tui`)**: Decoupled `Worker`, `Grounder`, and `Reflection` roles with SQLite persistence (`computer_use_config`), dynamic ranked role discovery (`rank_candidates_for_role` incl. contextual NVIDIA experimental candidates without hardcoding), guided 6-step `/computer-use setup` wizard (`management.rs`), and non-mutating Read-Only Qualification (`Configured -> Compatible -> Qualified -> Operational`) via synthetic `1440x936` target probing.
- **Part C — Coordinate Calibration & Verification Guards (`soteria-agent-s`)**: Added `CoordinateConvention` calibration (`[0..1000]` normalized -> captured image pixels), clean cancellation propagation, reflection/verification anti-premature-Done guards, nonproductive screen-hash loop recovery, and per-role `AgentSTelemetry`.
- **Part D — Unified Turn Flow, Universal `Ctrl+O`, Nested ToolProgress & Theme Highlighting (`soteria-tui`)**: Rehydrated multi-turn/thinking/tool/progress history across resume & branch, preserved nested `ToolProgress` steps across completion, expanded arguments/approvals/timing/nested steps/diffs via `Ctrl+O` (plus footer indicator), and added palette-blended `user_bg` edge-to-edge wrapped user message highlighting across all 8 palettes.
- **Part E — Per-Turn Provenance, Exports & Boundaries (`soteria-storage`, `soteria-runtime`)**: Persisted per-message `provider`/`model` across turns and session forks, updated `export.rs` with initial vs latest model headers, per-turn `[provider / model]` attribution, ComputerUse role summary, and clean `ToolProgress` Markdown formatting without weakening security/Keychain boundaries.


