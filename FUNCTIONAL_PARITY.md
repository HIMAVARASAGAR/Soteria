# Phase II functional parity

Reference snapshot: Soteria-integration at b9f8120f. CP9 baseline: 86f8957. The table follows registration bindings in src/commands.ts. Separate bindings can implement the same slash name in different contexts. A source path identifies the metadata and lazy handler entry. Rows marked pending still need handler, permissions, availability, completion and error-path qualification.

## Registered commands

| Registration | Source module under src/commands | Declared name / aliases | Arguments | Registration gate | Rust at CP9 |
|---|---|---|---|---|---|
| addDir | add-dir/index | add-dir | <path> | Built-in | Pending |
| audit | audit/index | audit | — | Built-in | Offline scan only |
| capabilities | capabilities/index | capabilities | — | Built-in | Host probe |
| advisor | advisor | advisor | [<model>\|off] | Built-in | Pending |
| agents | agents/index | agents | — | Built-in | Pending |
| autoFix | auto-fix | auto-fix | — | Built-in | Pending |
| branch | branch/index | branch / fork | [name] | Built-in | Pending |
| btw | btw/index | btw | <question> | Built-in | Pending |
| cacheProbe | cache-probe/index | cache-probe | [model] [--no-key] | Built-in | Pending |
| cacheStats | cacheStats/index | cache-stats | — | Built-in | Pending |
| chrome | chrome/index | chrome | — | Built-in | Pending |
| clear | clear/index | clear / reset, new | — | Built-in | Visual transcript only |
| color | color/index | color | <color\|default> | Built-in | Pending |
| commandsPalette | commands/index | commands | — | Built-in | Separate hardcoded palette |
| compact | compact/index | compact | <optional custom summarization instructions> | Built-in | Local FTS compaction |
| commitMessage | commit-message/index | commit-message | [status\|off\|default\|set "text"\|co-author <name> <email>] | Built-in | Pending |
| config | config/index | config / settings | — | Built-in | Read-only drawer |
| copy | copy/index | copy | — | Built-in | Pending |
| desktop | desktop/index | desktop / app | — | Built-in | Pending |
| context | context/index | context | — | Built-in | Live local accounting |
| contextNonInteractive | context/index | context | — | Built-in | Pending |
| cost | cost/index | cost | — | Built-in | Pending |
| diff | diff/index | diff | — | Built-in | Displays event-derived file changes |
| dream | dream/index | (dynamic or conditional) | — | Built-in | Pending |
| doctor | doctor/index | doctor | — | Built-in | Pending |
| effort | effort/index | effort | [low\|medium\|high\|max\|auto] | Built-in | Pending |
| exit | exit/index | exit / quit | — | Built-in | Exits TUI |
| fast | fast/index | fast | [on\|off] | Built-in | Pending |
| files | files/index | files | — | Built-in | Pending |
| heapDump | heapdump/index | heapdump | — | Built-in | Pending |
| help | help/index | help | — | Built-in | Hardcoded subset |
| ide | ide/index | ide | [open] | Built-in | Pending |
| cyberide | cyberide/index | cyberide | [port] | Built-in | Pending |
| init | init | init | — | Built-in | Pending |
| keybindings | keybindings/index | keybindings | — | Built-in | Pending |
| knowledge | knowledge/index | knowledge | enable <yes\|no> \| clear \| status \| list | Built-in | Pending |
| lsp | lsp/index | lsp | status \| recommend [path] \| install <plugin-id> \| uninstall <plugin-id> \| restart | Built-in | Pending |
| installGitHubApp | install-github-app/index | install-github-app | — | Built-in | Pending |
| installSlackApp | install-slack-app/index | install-slack-app | — | Built-in | Pending |
| mcp | mcp/index | mcp | [enable\|disable [server-name]] | Built-in | Pending |
| memory | memory/index | memory | — | Built-in | Pending |
| mobile | mobile/index | mobile / ios, android | — | Built-in | Pending |
| model | model/index | model | [model] | Built-in | Pending |
| onboardGithub | onboard-github/index | onboard-github / onboarding-github, onboardgithub, onboardinggithub | — | Built-in | Pending |
| outputStyle | output-style/index | output-style | — | Built-in | Pending |
| remoteEnv | remote-env/index | remote-env | — | Built-in | Pending |
| plugin | plugin/index | plugin / plugins, marketplace | — | Built-in | Pending |
| provider | provider/index | provider | — | Built-in | Pending |
| pr_comments | pr_comments/index | pr-comments | — | Built-in | Pending |
| releaseNotes | release-notes/index | release-notes | — | Built-in | Pending |
| reloadPlugins | reload-plugins/index | reload-plugins | — | Built-in | Pending |
| rename | rename/index | rename | [name] | Built-in | Pending |
| requestSize | request-size/index | request-size | — | Built-in | Pending |
| requestSizeNonInteractive | request-size/index | request-size | — | Built-in | Pending |
| resume | resume/index | resume / continue | [conversation id or search term] | Built-in | Lists recent sessions only |
| session | session/index | session / remote | — | Built-in | Pending |
| skills | skills/index | skills | — | Built-in | Pending |
| stats | stats/index | stats | — | Built-in | Pending |
| status | status/index | status | — | Built-in | Pending |
| statusline | statusline | statusline /  | — | Built-in | Pending |
| stickers | stickers/index | stickers | — | Built-in | Pending |
| tag | tag/index | tag | <tag-name> | Built-in | Pending |
| theme | theme/index | theme | — | Built-in | Live preview and persistence |
| logo | logo/index | logo | — | Built-in | Pending |
| feedback | feedback/index | feedback / bug | [report] | Built-in | Pending |
| goal | goal/index | goal | [condition\|status\|pause\|resume\|clear] | Built-in | Pending |
| review | review | review | — | Built-in | Pending |
| ultrareview | review | ultrareview | — | Built-in | Pending |
| rewind | rewind/index | rewind / checkpoint | — | Built-in | Pending |
| securityReview | security-review | security-review | — | Built-in | Pending |
| terminalSetup | terminalSetup/index | terminal-setup | — | Built-in | Pending |
| upgrade | upgrade/index | upgrade | — | Built-in | Pending |
| update | update/index | update | — | Built-in | Pending |
| extraUsage | extra-usage/index | extra-usage | — | Built-in | Pending |
| extraUsageNonInteractive | extra-usage/index | extra-usage | — | Built-in | Pending |
| rateLimitOptions | rate-limit-options/index | rate-limit-options | — | Built-in | Pending |
| usage | usage/index | usage | — | Built-in | Pending |
| usageReport | insights | insights | — | Built-in | Pending |
| vim | vim/index | vim | — | Built-in | Pending |
| wiki | wiki/index | wiki | [init\|status] | Built-in | Pending |
| webCmd | remote-setup/index | web-setup | — | Conditional (see registry) | Pending |
| buddy | buddy/index | buddy | [status\|mute\|unmute\|help] | Conditional (see registry) | Pending |
| proactive | proactive | (dynamic or conditional) | — | Conditional (see registry) | Check source availability/build flag |
| briefCommand | brief | brief | — | Conditional (see registry) | Pending |
| assistantCommand | assistant/index | (dynamic or conditional) | — | Conditional (see registry) | Check source availability/build flag |
| bridge | bridge/index | remote-control / rc | [name] | Conditional (see registry) | Pending |
| remoteControlServerCommand | remoteControlServer/index | (dynamic or conditional) | — | Conditional (see registry) | Check source availability/build flag |
| voiceCommand | voice/index | voice | — | Conditional (see registry) | Pending |
| thinkback | thinkback/index | think-back | — | Built-in | Pending |
| thinkbackPlay | thinkback-play/index | thinkback-play | — | Built-in | Pending |
| thinking | thinking/index | thinking / think | — | Built-in | Pending |
| permissions | permissions/index | permissions / allowed-tools | — | Built-in | Pending |
| plan | plan/index | plan | [open\|<description>] | Built-in | Pending |
| privacySettings | privacy-settings/index | privacy-settings | — | Built-in | Pending |
| hooks | hooks/index | hooks | — | Built-in | Pending |
| exportCommand | export/index | export | [filename] | Built-in | Pending |
| sandboxToggle | sandbox-toggle/index | sandbox | exclude "command pattern" | Built-in | Pending |
| logout | logout/index | logout | — | Conditional (see registry) | Pending |
| login | login/index | login | — | Conditional (see registry) | Pending |
| passes | passes/index | passes | — | Built-in | Pending |
| peersCmd | peers/index | peers | — | UDS_INBOX | Pending |
| tasks | tasks/index | tasks / bashes | — | Built-in | Pending |
| workflowsCmd | workflows/index | workflows | — | WORKFLOW_SCRIPTS | Pending |
| torch | torch | (conditional) | — | TORCH | Check source availability/build flag |
| backfillSessions | backfill-sessions/index | (dynamic or conditional) | — | Internal non-demo | Source stub, filtered by isCommand |
| breakCache | break-cache/index | (dynamic or conditional) | — | Internal non-demo | Source stub, filtered by isCommand |
| bughunter | bughunter/index | (dynamic or conditional) | — | Internal non-demo | Source stub, filtered by isCommand |
| commit | commit | commit | — | Internal non-demo | Pending |
| commitPushPr | commit-push-pr | commit-push-pr | — | Internal non-demo | Pending |
| ctx_viz | ctx_viz/index | (dynamic or conditional) | — | Internal non-demo | Source stub, filtered by isCommand |
| goodClaude | good-claude/index | (dynamic or conditional) | — | Internal non-demo | Source stub, filtered by isCommand |
| issue | issue/index | (dynamic or conditional) | — | Internal non-demo | Source stub, filtered by isCommand |
| initVerifiers | init-verifiers | init-verifiers | — | Internal non-demo | Pending |
| mockLimits | mock-limits/index | (dynamic or conditional) | — | Internal non-demo | Source stub, filtered by isCommand |
| bridgeKick | bridge-kick | bridge-kick | — | Internal non-demo | Pending |
| version | version | version | — | Internal non-demo | Pending |
| ultraplan | ultraplan | ultraplan | <prompt> | Internal non-demo | Pending |
| subscribePr | subscribe-pr | (dynamic or conditional) | — | Internal non-demo | Check source availability/build flag |
| resetLimits | reset-limits/index | (dynamic or conditional) | — | Internal non-demo | Check source availability/build flag |
| resetLimitsNonInteractive | reset-limits/index | (dynamic or conditional) | — | Internal non-demo | Check source availability/build flag |
| onboarding | onboarding/index | (dynamic or conditional) | — | Internal non-demo | Source stub, filtered by isCommand |
| share | share/index | (dynamic or conditional) | — | Internal non-demo | Source stub, filtered by isCommand |
| summary | summary/index | (dynamic or conditional) | — | Internal non-demo | Source stub, filtered by isCommand |
| teleport | teleport/index | (dynamic or conditional) | — | Internal non-demo | Source stub, filtered by isCommand |
| antTrace | ant-trace/index | (dynamic or conditional) | — | Internal non-demo | Source stub, filtered by isCommand |
| perfIssue | perf-issue/index | (dynamic or conditional) | — | Internal non-demo | Source stub, filtered by isCommand |
| env | env/index | (dynamic or conditional) | — | Internal non-demo | Source stub, filtered by isCommand |
| oauthRefresh | oauth-refresh/index | (dynamic or conditional) | — | Internal non-demo | Source stub, filtered by isCommand |
| debugToolCall | debug-tool-call/index | (dynamic or conditional) | — | Internal non-demo | Source stub, filtered by isCommand |
| agentsPlatform | agents-platform/index | (dynamic or conditional) | — | Internal non-demo | Source stub, filtered by isCommand |
| autofixPr | autofix-pr/index | (dynamic or conditional) | — | Internal non-demo | Source stub, filtered by isCommand |

Runtime additions from loadAllCommands/getCommands: bundled skills, built-in plugin skills, directory skills, workflows, plugin commands, plugin skills and subsequently discovered dynamic skills. Availability is re-evaluated after authentication changes. isEnabled, isHidden, command kind, bridge allowlists and remote mode affect presentation or dispatch. No dynamic command registration exists in the Rust TUI.

## Provider routes

Source: src/integrations/generated/integrationArtifacts.generated.ts, PROVIDER_PRESET_MANIFEST. Each route needs its own profile, auth, discovery and request contract verification.

| Preset | Route kind | Route ID | Rust at CP9 |
|---|---|---|---|
| gitlawb-opengateway | gateway | gitlawb-opengateway | Route-specific implementation unqualified |
| anthropic | vendor | anthropic | Native adapter, API key |
| dashscope-cn | gateway | dashscope-cn | Route-specific implementation unqualified |
| dashscope-intl | gateway | dashscope-intl | Route-specific implementation unqualified |
| atlas-cloud | vendor | atlas-cloud | Route-specific implementation unqualified |
| azure-openai | gateway | azure-openai | Route-specific implementation unqualified |
| bankr | vendor | bankr | Route-specific implementation unqualified |
| deepseek | vendor | deepseek | Route-specific implementation unqualified |
| fireworks | vendor | fireworks | Route-specific implementation unqualified |
| gemini | vendor | gemini | Native adapter, API key |
| groq | gateway | groq | Route-specific implementation unqualified |
| hicap | gateway | hicap | Route-specific implementation unqualified |
| lmstudio | gateway | lmstudio | Route-specific implementation unqualified |
| atomic-chat | gateway | atomic-chat | Route-specific implementation unqualified |
| ollama | gateway | ollama | Compatible adapter and tags discovery |
| minimax | vendor | minimax | Route-specific implementation unqualified |
| mistral | gateway | mistral | Compatible adapter |
| moonshotai | vendor | moonshot | Route-specific implementation unqualified |
| kimi-code | gateway | kimi-code | Route-specific implementation unqualified |
| nearai | vendor | nearai | Route-specific implementation unqualified |
| nvidia-nim | gateway | nvidia-nim | Route-specific implementation unqualified |
| openai | vendor | openai | Chat Completions adapter |
| opencode-go | gateway | opencode-go | Route-specific implementation unqualified |
| opencode | gateway | opencode | Route-specific implementation unqualified |
| openrouter | gateway | openrouter | Route-specific implementation unqualified |
| together | gateway | together | Route-specific implementation unqualified |
| venice | vendor | venice | Route-specific implementation unqualified |
| xai | vendor | xai | Route-specific implementation unqualified |
| xiaomi-mimo | vendor | xiaomi-mimo | Route-specific implementation unqualified |
| zai | vendor | zai | Route-specific implementation unqualified |
| custom | gateway | custom | Route-specific implementation unqualified |

## Runtime integration backlog

| Workflow | Reference | Rust evidence and next verification |
|---|---|---|
| Profile lifecycle | components/ProviderManager.tsx, utils/providerProfiles.ts | Only environment resolution at startup. Implement isolated profile storage, edit/remove, validate and activate. |
| Model selection | components/ProviderModelPicker.tsx, integrations/discoveryService.ts | discover_models and set_provider exist separately. Verify selection, discovery failures, restart and restored sessions. |
| Reasoning | commands/{thinking,effort}, services/api | No user controls. Verify capability restrictions and actual wire payloads per route. |
| Session lifecycle | commands/{resume,clear,branch}, utils/sessionStorage.ts | SQLite history exists. Picker never attaches. Restore authority from current workspace decision. |
| Context and memory | commands/{context,request-size,memory}, services/compact | Runtime has context_usage, compact_now, recall_memory and repo_map. Inspect provider-measured versus estimated usage and compaction replay. |
| Coding tools | tools.ts, tools/* | Read, Glob, Grep, Edit, Write and Bash registered. Trace LSP, notebooks and web integrations separately. |
| Tasks and delegation | runtime/SubagentOrchestrator.ts, tasks | Rust orchestration and DAG modules lack user-facing lifecycle coverage. |
| MCP, skills and extensions | services/mcp, skills, utils/hooks, plugins | Stdio client and skill parsing exist. Remote transports, auth, lifecycle, invocation and budgeting need application tests. |
| Programmatic use | entrypoints/sdk, cli/print.ts | Print mode and workbench commands exist. Verify structured outputs, cancellation, noninteractive approvals and exit codes. |
| Workbench and CyberIDE | workbench, server/cyberIdeServer.ts | Verify investigation state and exports. Assess separate companion process independently. |
| Trust and isolation | utils/config.ts, security, runtime | CLI resume trusts historical session metadata. Shell and other subprocesses inherit environment. Address before qualifying account-backed workflows. |

## Verified changes since CP9

| Source workflow | Current Rust behavior | Remaining scope |
|---|---|---|
| commands, help, slash completion | One typed registry, filtered scrolling lists, keyboard selection, command row mouse hit regions, argument validation and local errors | Dynamic command sources and most original handlers |
| clear, reset, new | Fresh session ID and runtime context, previous conversation preserved in SQLite | Hook and background task handling |
| resume, continue | Same-workspace selection, UUID lookup and attachment, visible user and assistant history. Direct lookup also removes the 200-recent-session cutoff from CLI restore. | Named sessions, related worktrees, tool history and per-session model restoration |
| theme, themes | Picker and command argument share dispatch, theme persists | Full original settings and custom theme editing |
| model | Search and select a discovered ID, select a custom ID, reset to configured default, refresh or inspect. Runtime request and restart/restore tests cover endpoint isolation. | Profile-aware catalogs, extended metadata, organization policies and broader provider support |
| workspace trust | First-use decisions, persistence, revalidation at startup, inspection and revocation, hidden ordinary indicators | Native Terminal.app qualification, non-Unix persistent identity |

## Provider profile milestone

| Reference behavior | Native path | Evidence and remaining scope |
|---|---|---|
| Provider picker and setup, credential source and custom base URL | `/provider`, runtime profiles and SQLite assignments | Add, edit, select, test catalog, remove. Seven route choices. Manual API key entry uses macOS Keychain. Environment credentials are bound to their configured endpoint. Keychain operations and external connectivity await platform qualification. |
| Effective model on session switch | Runtime profile activation, route-scoped model preferences | Recording provider and reopened SQLite tests cover switching and a new conversation inheriting a resumed profile. |
| Persistence and interactive recovery | CLI startup, manager dialog, storage deletion trigger | A removed profile leaves an explicit disconnected binding. Retired Keychain references are retained for cleanup retries. PTY checks exercised adding a custom profile, setting a model, restarting and removing it. |

The original GitHub preset uses Copilot. The native GitHub Models adapter addresses a different service. Copilot authorization and transport remain open alongside the other unported provider registrations.

## Reasoning controls

| Source and scope | Native implementation | Qualification |
|---|---|---|
| `commands/effort/{index,effort}`, `utils/effort`, `services/api/openaiShim.ts` chat_completions | Contextual /effort picker, direct level, auto/unset, current/status. Qualified OpenAI o3, o3-mini and o4-mini send reasoning_effort and max_completion_tokens. | Offline body tests, recording provider across process-level storage reopen and native PTY. Unknown models and other OpenAI-compatible routes are excluded from this capability table. |
| `commands/thinking/{index,thinking}`, provider-specific budget controls | /thinking and /think toggle supported Gemini 2.5 Flash models. Token budgets and automatic mode for 2.5 Flash, Flash-Lite and Pro. Pro forbids disabling, Flash-Lite enforces its minimum. | Native generateContent body tests cover limits, disabled, dynamic and default omission. Scope is route/profile/model, with explicit session overrides. |

Source behavior used broad effort categories. The qualified native controls follow the [Chat Completions contract](https://developers.openai.com/api/reference/resources/chat/subresources/completions/methods/create) and [Gemini model-specific budget ranges](https://docs.cloud.google.com/gemini-enterprise-agent-platform/models/thinking). Anthropic adaptive thinking, signed reasoning replay, Gemini 3 levels, Codex, alias defaults, environment precedence and broader model metadata are open.

| Diagnostic command | Source registrations and effects | Native evidence and open detail |
|---|---|---|
| /request-size | commands/request-size/index, request-size, request-size-noninteractive, utils/requestSizeBreakdown. Dismissible local report, no new transcript messages. | Native overlay and print/restore tests use real runtime accounting, top ten contributors and rough byte equivalents. Per-server, per-skill and last-wire diagnostics depend on further runtime instrumentation. |
| /context | commands/context/index, context-noninteractive. Both interactive and print variants. | Native context report and print-mode breakdown. Additional category-level detail depends on loading the corresponding tools and skills. |

## Phase III Additions — Parts A–D (Verified)

| Capability / Area | Native Implementation | Verification Evidence |
|---|---|---|
| Part A live runtime & TUI (`d70934b`) | Byte-safe SSE (`sse.rs`), classified error recovery (`error_classify.rs`), metadata-aware model discovery & picker, OpenAI/Anthropic/Gemini reasoning, grapheme `ComposerState`, `pulldown-cmark` + `syntect` Markdown, real `similar::TextDiff` diffs, turn-grouped transcript + synchronized scroll/hitboxes, queued/steering prompt lifecycle, deterministic `/export` | `cargo test --workspace`, `clippy -D warnings`, `terminal_interactions.py`, `pty_phase3_a.py` (`80x24`, `120x30`, `160x45`, `241x63`) |
| Part C `WebSearch` & `WebFetch` | Model-independent Exa hosted Streamable HTTP MCP (`https://mcp.exa.ai/mcp`) in `web_search.rs`, domain allow/block filters, SSRF checks (`validate_public_http_url` / DNS), secret scrubbing, 12 KiB output bounding | Mock Streamable HTTP MCP integration tests (`e2e_mcp_web.rs`) + live probe of Exa hosted MCP |
| Part D1 MCP Client & Manager | Stdio, Streamable HTTP (`Mcp-Session-Id`, JSON & SSE), Legacy SSE (`event: endpoint`), tools/resources/prompts, OAuth PKCE & `.well-known/oauth-protected-resource` discovery, `.mcp.json` lifecycle, `mcp__<server>__<tool>` execution under `WorkspaceTrustPolicy` + approvals | `mcp.rs` unit tests + `e2e_mcp_web.rs` + `e2e_extensions.rs` |
| Part D2 Plugins & Hooks | `.claude-plugin/plugin.json` & `soteria-plugin.json` loader, local/git install, enable/disable/remove, commands/skills/agents/hooks/MCP components, `PreToolUse`/`PostToolUse`/`UserPromptSubmit` trust-gated hooks (`child_environment()`) | `plugins.rs`, `hooks.rs` unit tests + `e2e_extensions.rs` |
| Part D3 Connectors & Part B Parity | `ConnectorRegistry` (available vs connected, auth state, read/write capabilities), expanded routes (`nvidia-nim`, `deepseek`, `groq`, `openrouter`, `xai`, `fireworks`, `together`, `moonshot`, `lmstudio`), session rename/tag/branch (`soteria-storage`), 17 new commands (`/mcp`, `/plugin`, `/connectors`, `/hooks`, `/skills`, `/permissions`, `/status`, `/cost`, `/copy`, `/rename`, `/tag`, `/branch`, `/memory`, `/doctor`, `/version`, `/tasks`, `/agents`) | `print_commands.rs` + `soteria-storage` unit tests + `soteria-tui` command dispatch |
| Part E Agent-S Computer Use (`b47e50c`) | Native Rust crate `soteria-agent-s` (S2 DAG/experience memory, S3 Worker/Reflection/OSWorldACI/CodeAgent/bBoN, S4 ShadowInterface splits), multimodal image inputs in OpenAI/Anthropic/Gemini, typed `AciAction` AST parser, `ComputerUse` tool & `/computer-use` | `soteria-agent-s` unit tests + `e2e_agent_s.rs` (`AgentS3`, `CodeAgent`, `BehaviorNarrator`, `ComparativeJudge`, ReadOnly fail-closed gate) + `print_commands.rs` (`/computer-use status`) |
| Part F Dynamic Orchestration Foundation | `OrchestrationTelemetryCollector`, `SubagentRunOutput` telemetry (`wall_time_ms`, tokens, redundant reads, verified flags), deduplicated subagent reuse, `TaskStore::ready_tasks()`, `/agents telemetry` | `e2e_cp6.rs` (`cp6_orchestration_telemetry_dedup_and_ready_dag_tasks`) + `RuntimeSession` |
| Phase IV Live Evaluation Hardening | Turn-persistent spinner verbs, interactive Control Center modal (`management.rs`), NVIDIA NIM / OpenAI catalog fallback & clean effort choices, `RuntimeStatus("reasoning")` exact choices, strict outside-workspace read-only + Seatbelt + credential bans in `Trusted` mode, Agent-S `1440px` Sub-filtered PNG + `8 MiB` trajectory cap + non-thinking grounding + premature `Done` rejection + live `ToolProgress`, macOS Keychain CDHash diagnostics | `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `terminal_interactions.py`, `pty_phase3_a.py`, `live_macos_capture_downscale_and_frontmost_probe` (`1440x936px`, `374087 bytes`) |

