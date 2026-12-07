# Phase III Execution Status

Baseline started at `075d263`. Phase III Parts A–F are implemented, integrated, and verified cleanly in `soteria_rust`:

- **Part A (`d70934b`)**: Resolved live streaming, grapheme composer editing, wrapped transcript scroll/resize, mouse hitboxes, turn queuing/steering, turn-grouped presentation, Markdown/syntax highlighting/real diffs, metadata-aware model picker & reasoning controls, request-size drill-down, verified capability probing, error recovery, and deterministic `/export`.
- **Part B (`028b3dc` + final)**: Added provider presets (`nvidia-nim`, `deepseek`, `groq`, `openrouter`, `xai`, `fireworks`, `together`, `moonshot`, `lmstudio`), session rename/tag/branch persistence, and 18 parity commands (`/mcp`, `/plugin`, `/connectors`, `/hooks`, `/skills`, `/permissions`, `/status`, `/cost`, `/copy`, `/rename`, `/tag`, `/branch`, `/memory`, `/doctor`, `/version`, `/tasks`, `/agents`, `/computer-use`).
- **Part C & D (`028b3dc`)**: Native Exa-backed `WebSearch`/`WebFetch` tools (`web_search.rs`), full MCP (`Stdio`, Streamable HTTP, Legacy SSE, resources, prompts, OAuth PKCE/discovery, `.mcp.json`), `.claude-plugin` / `soteria-plugin.json` plugins, trust-gated hooks, and `ConnectorRegistry`.
- **Part E (`b47e50c`)**: Comprehensive source-informed Rust reengineering of Simular AI `Agent-S` (`S2`/`S3`/`S4`, Apache-2.0) into `crates/soteria-agent-s` with multimodal `ProviderMessage::UserMultimodal` support across OpenAI/Anthropic/Gemini, zero-`eval` `AciAction` AST parser, `TrustMode::Trusted` + approval gates, and behavioral verification (`e2e_agent_s.rs`).
- **Part F**: Added empirical `OrchestrationTelemetryCollector`, deduplicated subagent execution (`delegate_with_telemetry`), `TaskStore::ready_tasks()`, and `/agents telemetry`.

Note on test environment: sandbox sets `HTTP_PROXY`/`HTTPS_PROXY` on `127.0.0.1:52949`; local mock TCP/HTTP/SSE tests require `NO_PROXY=127.0.0.1,localhost no_proxy=127.0.0.1,localhost`. `README.md` and `soteria-transcript-*.md` evaluation transcripts remain untouched and preserved verbatim.

# Phase IV Live Evaluation & Qualification Status

Building on `75ced6b`, Phase IV addressed all live evaluation findings from `soteria-transcript-*.md`:

- **Terminal UX & Management (`/mcp`, `/plugin`, `/connectors`, `/hooks`, `/computer-use`, `/agents telemetry`)**: Fixed per-turn spinner verb persistence (selected once per `TurnStarted`, independent spinner/elapsed timer), added interactive Control Center modal (`management.rs`), and improved Exa numbered source citations & Markdown link rendering (`web_search.rs`, `markdown.rs`).
- **Model Discovery, Reasoning & Effort Picker**: Updated `discovery.rs` with first-party NVIDIA NIM and OpenAI catalog fallback classifications (`Chat`, `Vision`, `Reasoning`, `Embedding`, `Rerank`, `Safety`, `Audio`, `Video`) while keeping unknown endpoints truthful `Unknown`; fixed `model_picker.rs` reasoning column width; removed redundant clamped effort options (`Vendor` `choices()`); added route-scoped persistent `route_reasoning_overrides`; enumerated exact supported reasoning choices in both `system_prompt` and `RuntimeStatus("reasoning")`.
- **macOS Keychain & Credential Lifecycle**: Skipped unnecessary Keychain reads on local `-p /command` diagnostics and added explicit macOS ACL CDHash rebuild diagnostics (`-128`, `-25293`, `-25308`) without weakening Keychain storage.
- **Outside-Workspace Read-Only Boundary & Seatbelt Sandbox**: Enforced strict outside-workspace read-only policy and sensitive host credential denials even in `Trusted` mode across `WorkspaceTrustPolicy`, `ReadFileTool`, `BashTool`, `HookManager`, `CodeAgent`, and `!cmd` via macOS `sandbox-exec`.
- **Agent-S Grounding, Payload Size & Recovery Hardening**: Disabled thinking + raised `max_tokens` (`512`/`1024` retry + thinking-tail fallback) on grounding calls in `aci.rs`; added `1440px` PNG Sub-filtered downscaling in `desktop_env.rs` (measured `1440x936px`, `374,087 bytes` live PNG on this Mac) and `<= 4` image / `8 MiB` base64 budget pruning in `worker.rs` to stay well below NVIDIA's `26,214,400` byte cap; added premature `agent.done()` rejection, transient grounding/action error recovery, frontmost app focus detection, and live `RuntimeEvent::ToolProgress` visibility in TUI.

# Phase V Implementation Status

Implemented Parts A–E on top of Phase IV (`1522330`, `905bd84`), currently running final verification (Part F):
- **Part A**: Models.dev catalog cache + unified `ResolvedModelInfo`, Step 5 `1,048,576` / 7-level reasoning parity, `/context` resolved limit & provider-measured token fixes, `/effort` separated from protocol overrides.
- **Part B**: Upstream Agent-S re-audit (`AGENT_S_TRACEABILITY.md`), independent Worker/Grounder/Reflection role config & ranking, guided `/computer-use setup` wizard (`management.rs`), and non-mutating synthetic-PNG qualification ladder.
- **Part C**: `CoordinateConvention` calibration (fixing `[0..1000]` normalized vs pixel misses), clean cancellation propagation, reflection-aligned Done & loop recovery guards, and per-role telemetry.
- **Part D**: Unified multi-step turn flow across live/resume, universal `Ctrl+O` expansion (args/approvals/timing/nested steps/diffs), persisted/live `ToolProgress`, and theme-aware `user_bg` wrapped highlighting across all 8 palettes.
- **Part E**: Per-turn `provider`/`model` SQLite & fork persistence, `export.rs` per-turn attribution + role metadata + `ToolProgress` formatting, and strict workspace/sandbox/Keychain boundary preservation.
