# Agent S (`simular-ai/Agent-S`) Traceability & Reengineering Inventory

## 1. Upstream Repository & License Audit

- **Upstream source inspected**: `https://github.com/simular-ai/Agent-S` (checked out locally at depth 1 for audit; version `gui-agents` `0.3.2` + `agent_s4`)
- **Licenses verified**:
  - Root `LICENSE`: **Apache License, Version 2.0** (January 2004)
  - `agent_s4/LICENSE`: **Apache License, Version 2.0** (January 2004)
- **Attribution & derivative compliance**: Apache-2.0 permits native Rust reengineering and redistribution with attribution notices, license preservation, and prominent change notices on adapted prompts/logic. Soteria's `crates/soteria-agent-s/NOTICE` and crate headers retain Apache-2.0 notices and credit Simular AI (`simular-ai/Agent-S`).

---

## 2. Upstream File-by-File Inventory Across Generations

### A. Agent S3 (`gui_agents/s3/`) — Interactive Computer-Use Runtime (Primary Behavioral Target)

| Upstream File | Purpose & Key Algorithms | Target Soteria Module | Migration Disposition |
|---|---|---|---|
| `gui_agents/s3/agents/agent_s.py` | `UIAgent` base interface & `AgentS3` entry point (`reset`, `predict`, `max_trajectory_length=8`, `enable_reflection=True`) | `crates/soteria-agent-s/src/agent_s.rs` | Adapted directly into native `AgentS3` struct with async `step`/`run` & cancellation |
| `gui_agents/s3/agents/worker.py` | Flat multimodal worker loop: reflection generation (`_generate_reflection`), `CODE_AGENT_RESULT` injection, formatted retry (`SINGLE_ACTION_FORMATTER`, `CODE_VALID_FORMATTER`), image/turn `flush_messages` | `crates/soteria-agent-s/src/worker.rs` | Adapted directly; uses Soteria `ProviderAdapter` multimodal messages instead of Python SDKs |
| `gui_agents/s3/agents/grounding.py` | `ACI` & `OSWorldACI`: 13 `@agent_action` primitives (`click`, `switch_applications`, `open`, `type`, `save_to_knowledge`, `drag_and_drop`, `highlight_text_span`, `set_cell_values`, `call_code_agent`, `scroll`, `hotkey`, `hold_and_press`, `wait`, `done`, `fail`), `generate_coords`, `resize_coordinates`, `get_ocr_elements`, `generate_text_coords` | `crates/soteria-agent-s/src/aci.rs` | Reengineered safely: parses `agent.<fn>(...)` into typed `AciAction` AST instead of Python `eval`/`exec`; supports OCR table + dedicated grounding provider + coordinate scaling |
| `gui_agents/s3/agents/code_agent.py` | Budgeted Python/Bash `CodeAgent` sub-loop (`budget=20`, `<thoughts>`/`<answer>` extraction, code block execution, completion/fail detection, `_generate_summary`) | `crates/soteria-agent-s/src/code_agent.rs` | Reengineered natively in Rust, gated by `TrustMode::Trusted` + sanitized `child_environment()` + timeout |
| `gui_agents/s3/memory/procedural_memory.py` | `PROCEDURAL_MEMORY` prompts (`construct_simple_worker_procedural_memory`, `REFLECTION_ON_TRAJECTORY`, `PHRASE_TO_WORD_COORDS_PROMPT`, `CODE_AGENT_PROMPT`, `CODE_SUMMARY_AGENT_PROMPT`, `BEHAVIOR_NARRATOR_SYSTEM_PROMPT`, `VLM_EVALUATOR_PROMPT_COMPARATIVE_BASELINE`) | `crates/soteria-agent-s/src/memory.rs` | Preserved verbatim/adapted with dynamic action signatures matching `AciAction` & OS target |
| `gui_agents/s3/bbon/behavior_narrator.py` | `BehaviorNarrator`: parses mouse actions, marks before-screenshots (`Click` red, `MoveTo` blue, `DragTo` green path), crops & upscales zoomed-after region | `crates/soteria-agent-s/src/bbon.rs` | Reengineered via `BehaviorNarrator` & `ComparativeJudge` (multimodal fact-captioning & pairwise rollout selection) |
| `gui_agents/s3/bbon/comparative_judge.py` | `ComparativeJudge`: gathers initial/final screenshots + fact captions across `N` trajectories, judges better rollout | `crates/soteria-agent-s/src/bbon.rs` | Adapted into `ComparativeJudge::select_best_trajectory` |
| `gui_agents/s3/utils/common_utils.py` | `split_thinking_response`, `parse_code_from_string`, `extract_agent_functions`, `call_llm_formatted` feedback loop | `crates/soteria-agent-s/src/formatters.rs` | Adapted with strict safe Rust parser & unit tests |
| `gui_agents/s3/utils/formatters.py` | `SINGLE_ACTION_FORMATTER`, `CODE_VALID_FORMATTER`, `THOUGHTS_ANSWER_TAG_FORMATTER`, `INTEGER_ANSWER_FORMATTER` | `crates/soteria-agent-s/src/formatters.rs` | Adapted with full error feedback strings |
| `gui_agents/s3/utils/local_env.py` | `LocalController` (`run_bash_script`, `run_python_script`) & `LocalEnv` | `crates/soteria-agent-s/src/desktop_env.rs` | Replaced unsafe arbitrary runner with trait `ComputerEnvironment` (`MockComputerEnvironment` for deterministic tests + `HostDesktopEnvironment` behind Soteria trust & approval policy) |
| `gui_agents/s3/core/{engine.py, mllm.py, module.py}` | Multimodal backend routing (`OpenAI`, `Anthropic`, `Gemini`, `OpenRouter`, `Ollama`, `DeepSeek`, etc.) and `accepts_temperature` gating for `o1`/`o3`/`o4`/`gpt-5`/`gpt-6` | `crates/soteria-providers/src/` (`ProviderMessage::UserMultimodal`, `ImageInput`) + `soteria-agent-s/src/llm.rs` | Reuses Soteria's native streaming SSE `ProviderAdapter`s with genuine vision image payloads |
| `gui_agents/s3/cli_app.py` | Pause/resume signal loop, screenshot capture/scaling (`max_dim_size=2400`), platform permission dialog, CLI flags | `crates/soteria-runtime/src/session.rs`, `crates/soteria-tui/src/app.rs`, `/computer-use` | Integrated into Soteria's async runtime cancellation, `StructuredApprovalRequest`, and TUI streaming |

### B. Agent S1 / S2 / S2.5 (`gui_agents/s1/`, `s2/`, `s2_5/`) — Hierarchical DAG & Experience Memory

| Upstream Component | Purpose & Key Algorithms | Target Soteria Module | Migration Disposition |
|---|---|---|---|
| `gui_agents/s2/agents/manager.py`, `s2/utils/common_utils.py` | `Node`, `Dag`, `parse_dag` (`<json>...</json>` & fenced ` ```json ` fallback), hierarchical subtask topological replanning on failure | `crates/soteria-agent-s/src/knowledge.rs` & `soteria-runtime/src/tasks.rs` | Ported `SubtaskNode` / `SubtaskDag` parser + validation (`parse_dag`) and integrated optional hierarchical planning mode alongside S3 flat worker |
| `gui_agents/s2/core/knowledge.py` | Dual `EpisodicMemory` (subtask trajectory lookup) + `NarrativeMemory` (task experience lookup) + keyword/embedding similarity & fusion | `crates/soteria-agent-s/src/knowledge.rs` | Reengineered cleanly in SQLite/JSON (`ExperienceMemoryStore`) with BM25/FTS5/token-overlap similarity (without pulling Python `pickle`/`sklearn`) |
| `gui_agents/s1/aci/MacOSACI.py` | macOS Accessibility (`AXUIElement`) & installed app enumeration (`/Applications`, `/System/Applications`) | `crates/soteria-agent-s/src/desktop_env.rs` | Native macOS app discovery & `osascript`/`screencapture`/`CGEvent` inspection behind `TrustMode::Trusted` + approval |

### C. Agent S4 (`agent_s4/`) — Evolving Agent Interfaces

| Upstream Component | Purpose & Key Algorithms | Target Soteria Module | Migration Disposition |
|---|---|---|---|
| `agent_s4/orchestrator.py`, `driver.py`, `operators/{mutation,crossover,migration,reevaluation}.py`, `tournament.py` | Shadow interface library evolution: split pinning (preventing train/held-out leakage), population tournament selection, builder mutation on trajectories without test labels, validation scoring | `crates/soteria-agent-s/src/shadow_interface.rs` | Core interface-variant registry + split leakage guard + validation scoring/tournament logic ported cleanly; AWS/OSWorld VM fleet provisioning excluded as external benchmark infra |

---

## 3. Architectural Safety Upgrades in Soteria

1. **Zero `eval()`/`exec()` Code Injection**: Upstream `create_pyautogui_code` executes arbitrary Python via `eval(code)` and runs `exec(code[0])`. Soteria parses `agent.<action>(...)` using a strict AST parser into typed `AciAction` variants and validates every parameter before execution.
2. **Soteria Policy & Structured Approval Integration**: Every state-changing GUI action (`Click`, `Type`, `DragAndDrop`, `Hotkey`, `Open`, `SwitchApplications`) and every `CodeAgent` execution evaluates `WorkspaceTrustPolicy` + `StructuredApprovalRequest` before touching the host desktop.
3. **Truthful Vision & Capability Gating**: Multimodal grounding and screen-observation loops explicitly inspect whether a screenshot + vision-capable provider or dedicated grounding endpoint is configured; no blind coordinate guessing or fake screenshots.
4. **Payload Budget, Grounding Thinking Control & Outcome Verification (Phase IV)**: Grounding calls (`ground_element_coords`, `ground_text_span_coords`) disable thinking when supported and raise `max_tokens` (`512`/`1024` retry + thinking-tail coordinate extraction) so VL models do not truncate inside `<think>`. `HostDesktopEnvironment::capture_observation` downscales Retina screenshots to `max_dim = 1440` with PNG Sub filtering (`1440x936px`, `374,087 bytes` measured live on macOS) and `Worker::flush_messages` caps trajectory retention to `<= 4` images / `8 MiB` base64 (preserving the latest screenshot) to stay below `26,214,400`-byte API payload limits. `AgentS3::run_task_with_progress` rejects premature `agent.done()` before any executed action, recovers across up to 2 transient grounding/execution failures without losing state, emits `AgentSProgress` live to `RuntimeEvent::ToolProgress`, and verifies final screen OCR + frontmost application.
5. **Phase V Agent-S Re-Audit, Coordinate Calibration & Independent Role Decoupling**:
   - **Independent Worker / Grounder / Reflection Roles (`worker.py`, `grounding.py`, `cli_app.py`)**: Upstream Agent-S3 separates the planner/reflection engine (`engine_params` on `Worker`) from the GUI coordinate grounder (`engine_params_for_grounding` on `OSWorldACI`) and grounding target dimensions (`grounding_width x grounding_height` / `resize_coordinates`). Soteria now persists `ComputerUseConfig` (`worker`, `grounding`, optional `reflection`, `code_agent`, `coordinate_convention`, `qualification` ladder) in SQLite and routes `Worker`, `Grounder`, and `Reflection` via independent `ProviderAdapter`s (`resolve_role_adapter`, `Worker::new_with_reflection_model`, `AgentS3::run_task_with_roles`), guided by `/computer-use setup` with non-hardcoded dynamic ranking and a non-mutating Read-Only Synthetic PNG Qualification gate.
   - **Grounding Coordinate Convention Calibration (`soteria-agent-s/src/aci.rs`, `formatters.rs`)**: Live trace `soteria-transcript-f4785991-20261207-152441.md` proved VL grounders (e.g. `nemotron-3.5-super-vl-120b-a12b`) emit `[0..1000]` normalized `<point>` coordinates such as `(464, 368)` and `(479, 55)`, whereas treating those raw integers as `1440x936` pixels missed Google Chrome's center Search box (`(668, 344)`) and omnibox (`(690, 51)`). Soteria now models explicit `CoordinateConvention::{Auto, Normalized1000, ImagePixels, LogicalPixels, UnitFloat}`, scales `[0..1000]` values to exact captured image pixels (`grounding.py` `resize_coordinates` parity), rejects vague multi-element prose queries, and exposes raw/converted coordinates + qualification pixel error (`px`) in `GroundingTrace` and `AgentSTelemetry`.
   - **Outcome Integrity, Loop Recovery & Cancellation (`soteria-agent-s/src/agent_s.rs`)**: Enforces screen-hash loop detection (`sha2`), reflection-completion alignment (`reflection_indicates_incomplete`) plus dedicated VLM verification when `agent.done()` appears without executed mutations or conflicting with reflection, rejects objective redefinition, and propagates `ProviderError::Cancelled` cleanly without spurious grounding retries.

---

## 4. Phase VI Multi-Project Architectural Integration (`Agent-S`, `Cua`, `Hybrid-CU`, `OpenComputer`)

| Upstream Source (License) | Mechanism | Target Soteria Implementation | Notes & Honesty Guarantees |
|---|---|---|---|
| `00cyre/opencomputer` (MIT): `AgentBrowser.swift`, `FocusGuard.swift`, `GhostMotion.swift`, `ActivityOverlay.swift` | Isolated `--user-data-dir` Chrome launched non-activating (`open -na "Google Chrome" -g`), quintic smoothstep cursor overlay, non-activating `NSPanel`, focus restoration | `crates/soteria-agent-s/native/macos_bridge.m`, `src/macos_native.rs`, `src/desktop_env.rs`, `crates/soteria-cli/src/main.rs` (`--cu-hud`) | AppKit `NSWindow`/`NSPanel` compiled directly into Obj-C ARC bridge via `build.rs` with zero new Cargo crates. Child HUD helper updates ghost cursor, step label, and live thumbnail preview without stealing Terminal focus. |
| `trycua/cua` (MIT): `capture.rs`, `focus_guard.rs`, `ax_page_reader.rs`, `ax_actions.rs` | `screencapture -l <wid>` window-scoped capture, `AXPress`/`AXSetValue` direct AX mutation, `CGEventPostToPid` fallback, `AXWebArea` tree text extraction (`read_page`), `AXManualAccessibility` enablement | `native/macos_bridge.m` (`soteria_macos_click`, `type_text`, `read_ax_text`, `find_window`), `desktop_env.rs` (`ax_read_page`, window-relative coords), `aci.rs` (`AciAction::ReadPage`) | Avoids spawning `python3`/`osascript` per click/key; `1280px` capture ceiling (~20% fewer image bytes vs `1440px`) + `max_trajectory_length = 2`. |
| `microsoft/Hybrid-Computer-Use` (MIT): `instructions/{base.md, hybrid.md}` | Deterministic 1–6 action batching per observation, `ExecutionDelta` state-delta prompt injection, conditional reflection, stricter unsubmitted-search Done verification | `aci.rs` (`parse_action_sequence`), `formatters.rs` (`bounded_action_sequence_check`), `agent_s.rs`, `worker.rs`, `memory.rs` | Eliminates round-trip reflection on read-only actions (`Wait`/`Scroll`/`ReadPage`) and enforces 1-image cap on reflection calls. |

### Documented macOS Platform Limitations (Explicitly Preserved)
1. **No Synthetic Offscreen Compositor**: Without a virtual display driver, macOS routes physical HID keyboard/mouse events through WindowServer to the active key window. While `AgentBrowser` (`--user-data-dir`), `screencapture -l <wid>`, `AXPress`, `AXSetValue`, `CGEventPostToPid`, and `FocusGuard` minimize focus disruption, minimized windows cannot be captured (`screencapture -l` requires a mapped window) and certain Chromium/Electron surfaces still ignore `CGEventPostToPid` unless briefly activated and restored (`ForegroundHID` fallback reported honestly in channel metadata).
2. **TCC & Protected Elements**: Host GUI automation requires user-granted Screen Recording & Accessibility permissions; `AXSecureTextField` / Keychain prompts remain strictly excluded (`Sandbox`/`TrustMode::Trusted` + per-action approvals unchanged).
3. **Code-Signing CDHash ACL**: Rebuilding unsigned local Rust binaries updates the Mach-O CDHash so macOS Keychain prompts once per new binary unless signed consistently or supplied via environment variables.

## 5. Direct chat controls in this source build

The earlier milestones above describe the Agent-S lineage. The direct chat path enters through `crates/soteria-runtime/src/computer/`. The controller uses the current model, structured observations, a one-turn preview and typed actions. The existing Agent-S worker remains available for read-only observation. Its single-snapshot path bypasses planning when one verified observation is requested.

The macOS bridge in the Apache-2.0 Agent-S crate now includes `native/window_controls.inc`, `native/browser_window.inc` and `native/dom.js`. These additions use the existing window discovery and HUD code, public Apple frameworks and a fixed WebKit script in an isolated content world. The direct path does not launch or debug Chrome, send global input events or accept arbitrary scripts. No third-party source or new Cargo dependency was imported for this work. All upstream attributions and terms above continue to apply.
