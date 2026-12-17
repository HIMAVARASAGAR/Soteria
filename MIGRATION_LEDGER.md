# Soteria Rust Migration Ledger

This ledger tracks every meaningful subsystem from the TypeScript reference implementation to native Rust in `soteria_rust`.

## Authoritative Read-Only Reference States (Verified at CP0)

| Worktree | Branch | HEAD | Notes |
| --- | --- | --- | --- |
| `Soteria-integration` | `integration/security-performance` | `b9f8120f` | Authoritative integrated baseline (`4dcc1e5f` merge + Checkpoints 0–6 `faf34c58` + CP1 `f75f85e4` + CP2 `f7c6f8d9` + CP3-WIP `b9f8120f`; 7 uncommitted dual-runtime OpenTUI/Bun prep files left untouched). Zero commits ahead on `architecture/performance-v2` or `codex/security-hardening`. |
| `Soteria` | `codex/security-hardening` | `b0996412` | Clean working tree (`dirty=0`), fully merged into `Soteria-integration`. |
| `Soteria-performance` | `architecture/performance-v2` | `c5184e3c` | Clean working tree (`dirty=0`), fully merged into `Soteria-integration`. |
| `Soteria-tui` | `architecture/opentui-modernization` | `b0996412` | Uncommitted `src/tui/` OpenTUI experiment (`dirty=8`); visual design unapproved, discontinued per mandate. |

Additional specifications:
- `soteria-design-faf34c58.zip` (36 `interfaces/*.svg`, 6 `responsive/*.svg`, `components/event-states.svg`, 8 `themes/*.json`, `DESIGN.md`, `HANDOFF.md`, `RESPONSIVE.md`, `COMPONENTS.md`).
- Research specifications (`Soteria: Research and Design Specification for a Next-Generation Agentic Coding TUI`, `Soteria: Cross-Platform Cybersecurity Workbench and Frontier Coding Agent`).

Status taxonomy per subsystem:
`discovered` | `understood` | `implemented` | `tested` | `verified`

---

## Subsystem Migration Matrix

| ID | Subsystem | Ref Files & Symbols (`Soteria-integration` @ `b9f8120f`) | Key Contracts, Algorithms & Security Invariants | Rust Target (`crates/...`) | Discovered | Understood | Implemented | Tested | Verified |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| **SUB-01** | Core Workbench & Event Types | `src/workbench/types.ts`, `src/workbench/semanticEvents.ts` (`SemanticEventStore`, `applySemanticEvent`, `replaySemanticEvents`) | Versioned typed semantic events, deterministic side-effect-free replay, `Investigation`/`Scope`/`Observable`/`Evidence`/`Finding`/`WorkbenchTask`/`WorkbenchReport` | `soteria-core::events`, `soteria-core::workbench` | Yes | Yes | Yes | Yes | Yes |
| **SUB-02** | Theme System & Brand Identity | `src/utils/soteriaThemeSchema.ts` (`SOTERIA_PALETTES`, `validateSoteriaThemeJson`, `contrastRatio`), `src/utils/theme.ts`, `src/constants/brand.ts`, `src/constants/spinnerVerbs.ts` | 8 validated palettes (`lavender`, `obsidian`, `paper`, `midnight`, `ember`, `jade`, `dusk`, `retro`), 8KB JSON cap, strict schema, WCAG fg/bg >= 4.5 & accent/surface >= 2.8, ANSI/NO_COLOR fallbacks, original Soteria turn and completion labels (beta.1 replaces the historical lists) | `soteria-core::theme`, `soteria-core::brand` | Yes | Yes | Yes | Yes | Yes |
| **SUB-03** | Agent Session Runtime & Scheduler | `src/runtime/AgentSessionRuntime.ts`, `src/runtime/ExecutionScheduler.ts`, `src/runtime/interactiveRuntime.ts`, `src/QueryEngine.ts`, `src/query.ts` | Single authoritative turn/session lifecycle, phase machine, physical execution slots, cooperative cancellation distinguishing logical vs physical cleanup, loop guard, SQLite session resume | `soteria-runtime::session`, `scheduler`, `loop_guard` | Yes | Yes | Yes (CP2 core + resume + loop guard) | Yes | Yes |
| **SUB-04** | Subagent Orchestration & Tasks | `src/runtime/SubagentOrchestrator.ts`, `src/tasks/*`, `src/tools/AgentTool/*`, `src/tools/Task*Tool/*` | Monotonic permission inheritance (cannot escalate), depth limit (3) & cycle detection, Task DAG with cycle rejection & auto-unblock | `soteria-runtime::orchestrator`, `soteria-runtime::tasks` | Yes | Yes | Yes | Yes | Yes |
| **SUB-05** | Provider Adapters & Normalization | `src/utils/providerProfile.ts`, `src/utils/providerValidation.ts`, `src/utils/model/providers.ts`, `src/utils/model/model.ts`, `src/services/api/*` | Anthropic, OpenAI/compatible, Gemini, GitHub Models, Mistral, Ollama; zero silent gateway injection (`opengateway.gitlawb.com` eliminated); cross-provider isolation; streaming `<think>` filter; error classification & `Retry-After` backoff; model discovery | `soteria-providers` | Yes | Yes | Yes | Yes | Yes |
| **SUB-06** | Context Governor, Compaction & Accounting | `src/utils/analyzeContext.ts` (`analyzeContextUsage`), `src/utils/requestSizeBreakdown.ts`, `src/services/tokenEstimation.ts`, `src/services/compact/*`, `src/query/tokenBudget.ts` | Header estimate matches sum of non-deferred categories (`estimated_total_tokens`); strict separation of local estimates vs provider-measured input (`provider_measured_input_tokens`); compaction triggers, buffer reservation, circuit breaker | `soteria-workbench::context`, `soteria-runtime::compact` | Yes | Yes | Yes | Yes | Yes |
| **SUB-07** | Repository Intelligence & Memory | `src/runtime/RepositoryIntel.ts`, `src/utils/virtualMemory.ts`, `src/utils/storage/SQLiteProvider.ts`, `src/memdir/*`, `src/tools/ToolSearchTool/*` | Repo manifest/symbol/file indexing, selective tool schema deferral, SQLite FTS5 virtual memory (`porter unicode61`) + SHA-256 artifact blobs, corruption recovery, untrusted boundary escaping | `soteria-storage::memory`, `soteria-workbench::repo_intel` | Yes | Yes | Yes | Yes | Yes |
| **SUB-08** | Security Policy, Trust & SSRF | `src/security/scopePolicy.ts`, `src/security/ssrfPolicy.ts`, `src/security/untrustedChannel.ts`, `src/workbench/approvalClassifier.ts`, `src/utils/permissions/*`, `src/bootstrap/state.ts` | Universal workspace trust across all providers, strict read-only enforcement before `allow` rules, path/symlink containment, async DNS SSRF private/loopback/CGNAT/link-local IP blocking, untrusted channel isolation & secret redaction | `soteria-security` | Yes | Yes | Yes | Yes | Yes |
| **SUB-09** | Capability Registry & Execution Tiers | `src/capabilities/registry.ts`, `src/capabilities/probe.ts`, `src/execution/tiers.ts`, `src/execution/containerRunner.ts`, `src/utils/sandbox/*` | Host binary & privilege probing, macOS Seatbelt / Linux Bubblewrap / Docker-Podman fail-closed hardened args & tier selection, explicit denial vs silent unsafe downgrade | `soteria-workbench::capabilities`, `soteria-security::sandbox` | Yes | Yes | Yes | Yes | Yes |
| **SUB-10** | Built-in Coding & Agent Tools | `src/tools/FileReadTool`, `FileEditTool`, `FileWriteTool`, `GlobTool`, `GrepTool`, `BashTool`, `LSPTool`, `WebFetchTool`, `WebSearchTool`, `NotebookEditTool`, `EnterWorktreeTool`/`ExitWorktreeTool` | Strict scope & read-only gating before execution, structured approval requests, safe subprocess process-group cleanup, symlink boundary checks, validated git worktrees | `soteria-runtime::tools`, `soteria-runtime::worktree` | Yes | Yes | Yes (`Read`/`Glob`/`Grep`/`Edit`/`Write`/`Bash`/Worktree) | Yes | Yes |
| **SUB-11** | Deterministic Cybersecurity Workbench | `src/workbench/scanners.ts`, `inspectors.ts`, `remediation.ts`, `reporting.ts`, `tools/SecurityScanTool`, `SecretScanTool`, `TaintAnalysisTool`, `ContainerSecurityTool`, `SBOMGeneratorTool`, `AuditDependenciesTool` | Zero-LLM code SAST, secret entropy/regex scan & masking, single-file taint trace, Dockerfile/Compose lint, CycloneDX 1.5 SBOM + OSV advisory batch query, safe ZIP-bomb-guarded artifact & ANSI-sanitized log inspector, SSRF-safe URL/HTTP inspector, remediation verification, Markdown/JSON/SARIF 2.1.0 export | `soteria-workbench::{scanners, inspectors, reporting}` | Yes | Yes | Yes | Yes | Yes |
| **SUB-12** | Skills, MCP, Hooks & Config | `src/skills/*`, `src/services/mcp/*`, `src/utils/hooks/*`, `src/utils/config.ts`, `src/utils/settings/*`, `src/keybindings/*` | Skill discovery & strict token budgeting, MCP stdio JSON-RPC client with `${VAR:-default}` env expansion & kill-on-drop without authority escalation, persistent preferences | `soteria-runtime::skills`, `soteria-runtime::mcp`, `soteria-storage` | Yes | Yes | Yes | Yes | Yes |
| **SUB-13** | Ratatui Terminal Interface | Design SVGs `01`–`36`, `responsive/*.svg`, `components/event-states.svg`, `themes/*.json` | Native Ratatui + Crossterm full-canvas themed rendering (8 palettes, zero unstyled gaps), Trust/Welcome/Conv/Approval, Command Palette (`Ctrl+P`), Theme Studio (live preview + revert), Context Inspector, Async Findings Drawer, Capabilities, Diff (`similar`), Session Picker, Config (`/` filter), Help, `!cmd` lane, mouse + 80x24/120x35/160x45 layouts | `soteria-tui` | Yes | Yes | Yes | Yes | Yes |
| **SUB-14** | Headless CLI & Programmatic API | `src/cli/workbenchCli.ts`, `src/entrypoints/cli.tsx`, `src/entrypoints/sdk/*`, `src/main.tsx`, `src/cli/print.ts` | `soteria capabilities`, `scan`, `inspect-url`, `inspect-artifact`, `inspect-log`, `report`, `evidence`, `-p/--print`, `--resume`, JSON/SARIF outputs, exit code 2 on CRITICAL | `soteria-cli` | Yes | Yes | Yes | Yes | Yes |

---

## Measured Benchmarks — CP8 (Native Rust Release vs Read-Only TS Baseline)

Measured on macOS ARM64 against the unmodified read-only `Soteria-integration` baseline:

| Metric | Rust (`target/release/soteria`) | TS Baseline (`node bin/soteria`) | Delta |
|---|---|---|---|
| **Binary / Footprint** | **14.38 MiB** (`15,076,224` B standalone, bundled SQLite+FTS5 & Rustls) | `24 MiB` `dist/cli.mjs` + `309 MiB` `node_modules` + Node | Single zero-dep binary |
| **`--help` median startup** | **6.49 ms** (steady min `6.22 ms`, mean `54.21 ms` w/ first-run macOS sig) | **840.56 ms** (mean `851.41 ms`) | **~129.5× faster** |
| **`capabilities --json` median** | **7.36 ms** (mean `7.93 ms`) | **622.28 ms** (mean `622.06 ms`) | **~84.5× faster** |
| **Peak RSS (`--help`)** | **7.80 MiB** | **272.61 MiB** | **~35× lower RSS** |
| **Peak RSS (`capabilities`)** | **9.55 MiB** | **227.14 MiB** | **~23.8× lower RSS** |
| **`scan all <fixture> --offline --sarif`** | **10.10 ms** median (`12.33 MiB` RSS) | — | Deterministic zero-LLM |
| **`scan all crates/ --offline --json`** | **29.84 ms** median (`12.89 MiB` RSS) | — | Multi-crate repo scan |

---

## Honest Scope Notes & Deferred Secondary Surfaces

1. **Cloud IAM Provider Signing (`SUB-05`)**: Anthropic, OpenAI/compatible, Gemini API, GitHub Models, Mistral, and Ollama adapters are natively implemented with isolated config and zero implicit gateways. Cloud SigV4/ADC credential exchanges (AWS Bedrock, GCP Vertex OAuth) and OpenAI Codex OAuth are not embedded; users point compatible gateways via `OPENAI_BASE_URL` / `ANTHROPIC_BASE_URL` + explicit credentials.
2. **Secondary Built-in Tools (`SUB-10`) & Remote MCP/Hooks (`SUB-12`)**: Core workspace coding/shell/git-worktree tools and deterministic cybersecurity workbench commands (`capabilities`, `scan`, `inspect-url`, `inspect-artifact`, `inspect-log`, `report`, `evidence`) are implemented and verified. Secondary TS helpers (`LSPTool`, interactive `NotebookEditTool`, `WebSearchTool`, remote HTTP/SSE MCP transport, and user shell hook runners) are deferred.
3. **Separate Browser/IDE Bridge (`SUB-13`)**: `soteria_rust` delivers the native Ratatui terminal application; the auxiliary `src/server/cyberIdeServer.ts` HTTP web-IDE companion server from TS is intentionally outside native TUI scope.

## Phase II takeover

CP0–CP9 above are the historical migration record. Their verification columns do not establish end-to-end parity. The Phase II inventory in FUNCTIONAL_PARITY.md traces built-in and dynamic command registration, provider presets, model controls and unresolved workflows. The command picker truncates results, session selection prints instructions, and provider resolution only runs at startup in 86f8957. The approved archive includes interface 03 for the palette and 22 for composer completion. Source at b9f8120f takes precedence over the GitNexus index at 4dcc1e5.

Phase II command integration follows src/commands.ts, commands/{commands,help,exit,theme,config,clear,resume} and components/CommandPaletteModal.tsx. Rust commands.rs owns names, aliases, descriptions, argument acceptance and typed dispatch identities. Unknown slash input stays local. The fresh conversation and workspace resume paths bind the event receiver and transcript to the replacement RuntimeSession. Related-worktree lookup, title lookup, hooks, retained background tasks and full restored tool history remain open.

Workspace trust follows the intent of utils/config.ts with exact-directory matching. An ancestor's grant cannot authorize a new checkout. Unix decisions bind canonical path, device, inode, ownership and mode in SQLite. Config stored inside the workspace, the home workspace and non-Unix platforms use session-only decisions. Ordinary status and config views omit trust. Child processes inherit an explicit basic environment with per-MCP configuration layered on top, extending utils/subprocessEnv.ts to every launch. Tool results pass through the existing redaction and untrusted-content channel before entering request history.

Model management now connects the existing native adapters to a searchable Ratatui picker and runtime selection. Sources include commands/model/model.tsx, components/ProviderModelPicker.tsx, utils/providerProfiles.ts and integrations/discoveryService.ts. Requests snapshot the chosen model at turn entry. Global preferences are scoped by provider kind and endpoint hash, with a separate choice per session. The selector reports catalog errors and supports direct custom identifiers. Ollama discovery uses /api/tags, Gemini discovery filters non-generative models and follows page tokens, and Anthropic discovery follows cursors. Credentials stay out of discovery URLs. Wire-format and recording-adapter tests are offline; account entitlements remain unverified.

### Phase II provider profiles
Connected the provider management overlay, CLI startup and runtime to named profile records. SQLite stores credential references. Native macOS Keychain operations are compiled, and secret entry is masked. Profile and model tests passed offline, including two profiles sharing an endpoint, explicit detach after deletion, and session-specific restoration. POSIX PTY interaction passed against a rebuilt debug executable. No live credential or paid service was used.

### Phase II reasoning controls
Traced effort/thinking handlers, settings, shim and SDK budget paths. Implemented contextual controls for qualified OpenAI and Gemini models. Offline provider contracts, runtime tests, workspace check, strict Clippy and the PTY effort selector passed. Other model families remain open.

### Phase II local diagnostics

The /request-size registration now opens a transient report or emits text in print mode. /context also works in print mode. Both use the runtime's current system prompt and accounting. Headless unknown and interactive-only commands return local errors before a model turn. Tests verify restored history contributes to estimates, sensitive content stays out of reports and no transcript entries are created. Workspace qualification at this checkpoint passed fmt, all-target check, strict Clippy, release build and release PTY interactions. Cargo reported 50 passed and seven listener-bind failures in the two existing mock-server suites.
