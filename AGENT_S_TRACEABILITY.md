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
