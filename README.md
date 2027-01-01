<div align="center">

<br>

# S O T E R I A

**Agentic coding, native desktop control, and deterministic security — in one unified Rust + SwiftUI + Tauri workspace.**

A provider-independent Rust core paired with a native macOS SwiftUI desktop app (`Soteria.app`), an in-progress Windows Tauri v2 desktop app (`windows/`), a floating desktop coworker (**Wingman**), and a fast Ratatui terminal interface — built with explicit execution boundaries.

<br>

[![Rust](https://img.shields.io/badge/Rust-2024-CEC5E5?style=flat-square&logo=rust&logoColor=white&labelColor=191921)](https://www.rust-lang.org/)
[![macOS SwiftUI](https://img.shields.io/badge/macOS-SwiftUI_App-CEC5E5?style=flat-square&logo=apple&logoColor=white&labelColor=191921)](macos/SoteriaApp)
[![Workspace](https://img.shields.io/badge/workspace-9_crates-CEC5E5?style=flat-square&labelColor=191921)](#architecture)
[![Version](https://img.shields.io/badge/release-v0.19.0--beta.4-E3BD83?style=flat-square&labelColor=191921)](Cargo.toml)

[![Stars](https://img.shields.io/github/stars/HIMAVARASAGAR/Soteria?style=flat-square&color=CEC5E5&labelColor=191921&logo=github)](https://github.com/HIMAVARASAGAR/Soteria/stargazers)
[![Forks](https://img.shields.io/github/forks/HIMAVARASAGAR/Soteria?style=flat-square&color=CEC5E5&labelColor=191921&logo=github)](https://github.com/HIMAVARASAGAR/Soteria/forks)
[![Issues](https://img.shields.io/github/issues/HIMAVARASAGAR/Soteria?style=flat-square&color=CEC5E5&labelColor=191921)](https://github.com/HIMAVARASAGAR/Soteria/issues)
[![Last commit](https://img.shields.io/github/last-commit/HIMAVARASAGAR/Soteria/main?style=flat-square&color=CEC5E5&labelColor=191921)](https://github.com/HIMAVARASAGAR/Soteria/commits/main)

[Screenshots](#screenshots) · [Wingman](#wingman--native-desktop-coworker) · [Coding Harness](#coding-chat--collapsible-response-tree) · [Architecture](#architecture) · [Quick Start](#quick-start) · [Capabilities](#capabilities)

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/soteria-desktop-coding.png">
  <source media="(prefers-color-scheme: light)" srcset="docs/images/soteria-desktop-light.png">
  <img alt="Soteria native macOS desktop workspace" src="docs/images/soteria-desktop-coding.png" width="100%">
</picture>

<sub>Soteria native macOS desktop app (`Soteria.app`) — automatically adapts to your GitHub theme.</sub>

</div>

> [!IMPORTANT]
> **Native Rust + macOS beta for Apple Silicon.** Check the exact version and availability before installation. This is an active development release. Desktop automation (**Wingman** and ComputerUse) requires explicit macOS Screen Recording and Accessibility permissions. Always review permission requests and avoid sensitive credentials during desktop control.

---

## Overview

Soteria brings a conversational coding workspace, a standalone floating macOS desktop coworker (**Wingman**), multi-provider model routing, local tooling, and a deterministic cybersecurity workbench together on a single Rust runtime. Every surface — the native SwiftUI desktop app (`Soteria.app`), the floating Wingman HUD, and the Ratatui terminal UI — connects to the same provider-independent engine rather than locking you into one model or vendor.

<table>
<tr>
<td width="50%" valign="top">
<h3>01 — Native macOS App &amp; Coding Harness</h3>
Work across multiple repositories in a native SwiftUI workspace backed by a local Rust daemon over Unix Domain Sockets. Inspect collapsible thought &amp; tool timelines, expandable inline diffs, an embedded private WebKit browser, and live git changes.
</td>
<td width="50%" valign="top">
<h3>02 — Wingman Desktop Coworker</h3>
Summon a frosted liquid-glass floating pill anywhere on macOS (<code>^Space</code>) to see your screen at 12 FPS, point to UI elements on screen, open apps with fuzzy matching, and execute hybrid Accessibility + HID desktop actions without cluttering your coding chats.
</td>
</tr>
<tr>
<td valign="top">
<h3>03 — Model Independence</h3>
Connect Anthropic, OpenAI-compatible, Gemini, NVIDIA NIM, or local endpoints. Provider profiles, live model catalog discovery, reasoning effort controls, and structured thought streaming are built into the runtime.
</td>
<td valign="top">
<h3>04 — Deterministic Security Workbench</h3>
Run security inspection, scanning, and evidence/reporting workflows deterministically in Rust — without relying on an LLM to perform the underlying security analysis.
</td>
</tr>
</table>

---

## Screenshots

### Dark Mode — Coding Workspace & Collapsible Response Tree

<div align="center">
<img alt="Soteria dark mode coding workspace with collapsible response tree" src="docs/images/soteria-desktop-coding.png" width="100%">
</div>

Each assistant turn renders a low-chrome, collapsible execution trace directly above the final Markdown answer:
- **Thought blocks** (`Thought for 3s ›`) stream live while thinking and collapse cleanly once finished.
- **File reads & searches** (`Analyzed tools.rs #L140-230 ›`) expand on click to inspect previews.
- **File edits** (`Edited tools.rs +34 -9 ›`) show inline diff badges and expand to full unified diffs.
- **Turn rollups** (`Worked for Xs ›`) automatically fold long multi-step traces (>3 actions) into a single expandable summary row.

### Light Mode — Editorial Workspace Home

<div align="center">
<img alt="Soteria light mode workspace home" src="docs/images/soteria-desktop-light.png" width="100%">
</div>

Multi-project sidebar with live `+added / -removed` git diff counters, quick workspace switching, permission mode selector (`Approve safe`, `Ask`, `Allow edits`, `Full access`), model & reasoning effort picker, voice dictation, and one-click Wingman launcher.

---

## Wingman — Native Desktop Coworker

<div align="center">
<img alt="Wingman floating frosted liquid-glass HUD, on-screen reply bubble, and bare pointer cursor" src="docs/images/soteria-wingman-hud.png" width="100%">
</div>

**Wingman** is Soteria's standalone macOS desktop coworker. Press `^Space` (or click the cloud icon in the sidebar) to switch into a lightweight desktop overlay that stays completely separate from your coding chat history:

- **Smooth In-Place Streaming & Persistent Replies** — Streams token deltas directly into a reused `NSHostingController` on macOS (zero teardown flicker) and keeps replies persistently visible until you send/speak the next prompt, click dismiss (`×`), or close Wingman.
- **Sky-Style Adaptive Placement** — Compact non-activating floating pill defaults to top-center (or anchors near the targeted control), supports drag-and-snap without stealing focus, and stays out of your active workspace.
- **Hardened Always-On Voice & Side-Conversation Gating** — Continuous hands-free listening with adaptive noise-floor VAD, pre-roll buffering, Whisper ambient-hallucination filtering, and addressed-to-Wingman gating (`is_likely_addressed_to_wingman`) so casual room chatter does not interrupt an active task.
- **OS-Native Intelligence & Diagnostics** — Includes `inspect_system_health` (CPU/RAM/pressure/disk/battery/crash reports), `list_installed_apps`, `focus_app`, `quit_app`, `read_os_context`, and guarded macOS-only `run_os_script` (`osascript`/Shortcuts) alongside direct visual-motor control and dynamic macOS/Windows prompt parity.
- **12 FPS Native Perception & Unified Click Physics** — Streams via `ScreenCaptureKit` with window-ID-only exclusion and occlusion-aware redaction, paired with shared `ClickPhysics` timing and `DisplayCoordinateMapper` coordinates.
- **Zero Ghost Panels & Animated Dock Tile** — Deterministic teardown cancels timers and overlay `NSPanel` windows synchronously; the macOS Dock tile smoothly animates the flat `</>` mark across lifecycle transitions.

---

## Coding Chat & Hardened Coding Harness

Soteria's coding runtime (`crates/soteria-runtime`) is engineered for reliability across both frontier and mid-tier models:

- **Balanced `Bash` Output Truncation & Exit Codes** — Retains **1/3 head + 2/3 tail** per stream (preserving bottom compiler diagnostics and test failures), always appends `Exit code: <code>`, and adds a concise macOS Seatbelt sandbox hint on `EPERM` / `EROFS` failures so models don't loop blindly.
- **`Edit` Uniqueness Guard & Nearest-Line Hints** — Refuses ambiguous edits when `replace_all: false` matches multiple locations (reporting exact matching line numbers) and provides compact nearest-line file snippets when a target block isn't found.
- **Shared Agent Foundation & Unified Prompt Architecture** — Centralizes instruction hierarchy, untrusted-data boundaries, execution discipline, completion semantics, and safety rules in `crates/soteria-core/src/agent_foundation.rs` (`compose_prompt` deduplication + compact lean-turn budget). All four Wingman operating modes (`Guide`, `DryRun`, `Drive`, `SecondCursor`) are reachable and memory/skill-aware.
- **Strict Output Validation** — `ComparativeJudge` validates `<evidence>`/`<answer>` tags and integer bounds (`1..=trajectory_count`), `parse_ocr_word_id` rejects `"NONE"`/out-of-range OCR IDs instead of falling back to element `0`, and `AgentS3` parses structured reflection `Status:` fields (`PROGRESSING`/`STALLED`/`FAILED`/`BLOCKED`/`CONTRADICTED`/`COMPLETE`).
- **Per-Thread Agent Edit Tracking** — Tracks agent-authored `+added / -removed` line diffs per thread in SQLite (`thread_agent_changes`) separately from raw repository `git diff` totals.
- **Tool-Pair-Safe, Error-Preserving Compaction** — Compaction never splits an `Assistant` message containing `tool_calls` from its corresponding `Tool` results, carries forward prior `[Compacted ...]` summary anchors across re-compactions, and preserves first-line tool error snippets.
- **Failure-#2 Loop Guard & Recoverable Policy Denials** — Steers models away from repeating failing tool calls on the second failure and returns structured, recoverable error payloads when policy denies an action.
- **Structured Thought Normalization** — Unifies native Gemini thought parts, OpenAI/NIM `reasoning_content` deltas, and inline `<think>...</think>` blocks into timed `thought_start` / `thought_delta` / `thought_end` events.

---

## Architecture

<div align="center">

[![Architecture diagram](https://gitdiagram.com/diagram-badge.svg)](https://gitdiagram.com/himavarasagar/soteria?utm_source=readme&utm_medium=badge)

[![Architecture diagram of himavarasagar/soteria](https://gitdiagram.com/himavarasagar/soteria/diagram.png)](https://gitdiagram.com/himavarasagar/soteria?utm_source=readme&utm_medium=picture)

<sub>Interactive repository map powered by GitDiagram. Select the diagram to explore source-level relationships.</sub>

</div>

The repository combines a **nine-crate Rust workspace** with a **native macOS SwiftUI application** (`macos/SoteriaApp`) that communicates with `soteria daemon` over a local Unix Domain Socket.

| Component | Responsibility |
| :--- | :--- |
| [`macos/SoteriaApp`](macos/SoteriaApp) | Native SwiftUI desktop workspace, collapsible response tree, Wingman HUD/Control Deck, animated Dock tile, `ScreenCaptureKit` stream, hybrid AX/HID executor, and embedded WebKit browser |
| [`windows/`](windows) | Tauri v2 + React/TypeScript Windows desktop client (Named Pipes IPC, Wingman HUD, WASAPI/Whisper voice pipeline); `.msi`/`.exe` installers built via [`.github/workflows/windows-build.yml`](.github/workflows/windows-build.yml) |
| [`soteria-cli`](crates/soteria-cli) | Native binary, local UDS daemon (`soteria daemon`), startup configuration, and workbench command dispatch |
| [`soteria-tui`](crates/soteria-tui) | Ratatui terminal conversation interface, composer, themes, management views, and overlays |
| [`soteria-runtime`](crates/soteria-runtime) | Coding sessions, standalone `WingmanFlowEngine`, hardened tool dispatch, compaction, loop guard, task DAGs, and MCP |
| [`soteria-providers`](crates/soteria-providers) | Provider adapters (Anthropic, OpenAI-compatible, Gemini, local), model discovery, thought streaming, and capability resolution |
| [`soteria-core`](crates/soteria-core) | Shared agent prompt foundation (`agent_foundation`), runtime events (`TimelineEntry`, thought/tool notifications), types, redaction, and interface contracts |
| [`soteria-security`](crates/soteria-security) | Workspace trust, approval policy, Seatbelt sandbox configuration, and scope checks |
| [`soteria-storage`](crates/soteria-storage) | SQLite-backed sessions, preferences, and local persistence |
| [`soteria-workbench`](crates/soteria-workbench) | Deterministic security inspection, scanning, findings, evidence, and reporting |
| [`soteria-agent-s`](crates/soteria-agent-s) | ComputerUse worker, grounding, reflection, memory, and native desktop observation |

<details>
<summary><b>Expand the conceptual runtime flow</b></summary>

```mermaid
flowchart TD
    U[User] --> APP[Soteria.app · Native SwiftUI]
    U --> TUI[Terminal UI · Ratatui]
    U --> WB[Deterministic Workbench]

    APP <-- Unix Domain Socket --> D[soteria daemon]
    TUI --> RT[Session Runtime]
    D --> RT
    D --> WM[WingmanFlowEngine]

    RT --> P[Provider Adapters]
    WM --> P
    P --> M[Cloud / Local Models]

    RT --> A[Authorization & Seatbelt Policy]
    A --> T[Hardened Tools / MCP]
    A --> B[Private WebKit Browser]

    WM --> NX[Native macOS Executor]
    NX --> SCK[ScreenCaptureKit 12 FPS]
    NX --> AX[Hybrid AX + Quartz HID]
    NX --> HUD[Liquid-Glass HUD & Cursor]

    RT --> S[(SQLite Session Storage)]
    RT --> E[Structured Timeline Events]
    E --> APP
    E --> TUI
```

This is a conceptual view of the execution boundaries, not a formal certification that every execution path is fully isolated.

</details>

---

## Quick Start

### 1. Build & Run the Native macOS App (`Soteria.app`)

Requires **Apple Silicon macOS**, a Rust toolchain supporting **Edition 2024**, and **Xcode / Swift Command Line Tools**.

```sh
git clone https://github.com/HIMAVARASAGAR/Soteria.git
cd Soteria
./scripts/build-macos-app.sh
open /Applications/Soteria.app
```

`build-macos-app.sh` compiles the release `soteria` Rust binary, builds the SwiftUI `SoteriaApp` bundle, embeds `soteria` inside `Soteria.app`, signs the bundle (using your Apple Development identity if available so macOS Screen Recording & Accessibility permissions persist across rebuilds), and installs it to `/Applications/Soteria.app`.

### 2. Install the Native CLI Beta (macOS arm64)

Use arm64 `npm` on Apple Silicon — the package ships the compiled Rust executable with no install scripts or Node.js/Bun runtime dependency:

```sh
npm install -g @himavarasagar/soteria@0.19.0-beta.4
soteria --version
soteria --trust-read-only
```

For a standalone archive install, download the [macOS arm64 archive and `SHA256SUMS`](https://github.com/HIMAVARASAGAR/Soteria/releases/tag/v0.19.0-beta.4) into the same directory:

```sh
grep 'darwin-arm64.tar.gz$' SHA256SUMS | shasum -a 256 -c -
tar -xzf soteria-v0.19.0-beta.4-darwin-arm64.tar.gz
cd soteria-v0.19.0-beta.4-darwin-arm64
shasum -a 256 -c SHA256SUMS
./bin/soteria --version
```

> Verified on **macOS 27.2.1 arm64**. Earlier macOS versions, Intel Macs, and Linux are unverified. Release archives carry an ad hoc signature without Apple notarization, so Gatekeeper may prompt on first launch.

### 4. Windows Desktop App (`.exe` / `.msi` Preview)

Windows installers are built automatically via GitHub Actions ([`windows-build.yml`](.github/workflows/windows-build.yml)) on `windows-latest`:

- **Pre-built preview installers:** Open **GitHub → Actions → Windows Desktop Build**, select the latest green run on `main`, and download the **`soteria-windows-installers`** artifact (contains the NSIS `.exe` and WiX `.msi` installers).
- **Build locally on Windows:**

```powershell
cargo build --release --bin soteria --target x86_64-pc-windows-msvc
New-Item -ItemType Directory -Force -Path windows/src-tauri/binaries | Out-Null
Copy-Item target/x86_64-pc-windows-msvc/release/soteria.exe windows/src-tauri/binaries/soteria-x86_64-pc-windows-msvc.exe
cd windows
npm install
npm run build
npx tauri build --target x86_64-pc-windows-msvc
```

> Windows builds (`windows/` Tauri v2 + `windows_native.rs` + Named Pipes) are not yet published on the GitHub Releases page, and live Windows desktop execution remains pending hardware/CI verification.

### 3. Build the CLI / TUI from Source

```sh
git clone https://github.com/HIMAVARASAGAR/Soteria.git
cd Soteria
cargo build --locked --release -p soteria-cli
./target/release/soteria
```

Open `/provider` in the TUI (or **Settings → Providers** in `Soteria.app`) to configure a model provider. Keep API keys in local provider configuration or environment variables — never commit credentials.

Start in explicit read-only mode when inspecting an unfamiliar repository:

```sh
./target/release/soteria --trust-read-only
./target/release/soteria capabilities
./target/release/soteria scan --help
```

---

## Capabilities

| Area | Current scope |
| :--- | :--- |
| **Desktop App (`Soteria.app`)** | Native SwiftUI workspace, dark/light editorial themes, collapsible response tree, inline unified diffs, git changes drawer, private WebKit browser, voice dictation |
| **Wingman** | Standalone floating desktop coworker (`^Space`), liquid-glass HUD, 12 FPS `ScreenCaptureKit` perception, instant `point_at`, 3-tier fuzzy app launcher, hybrid AX/HID control |
| **Terminal UI (`soteria-tui`)** | Streaming Ratatui interface, Markdown and diffs, command palette (`Ctrl+P`), session navigation, themes, and provider management |
| **Hardened Coding Tools** | Workspace read/search/edit/patch and Seatbelt-sandboxed Bash with head+tail truncation, exit codes, edit uniqueness checks, safe compaction, and loop guard |
| **Models & Reasoning** | Anthropic, OpenAI-compatible, Gemini, NVIDIA NIM, and local endpoints; live model discovery, effort controls, and normalized thought streaming |
| **Web & MCP** | Private WebKit browsing, Exa-backed search/fetch, MCP server connections, plugin and hook infrastructure |
| **Security Workbench** | Deterministic inspection, scanning, findings, and evidence/reporting workflows |
| **Persistence** | Local SQLite sessions, resume, configuration, and redacted transcript export |

### Terminal Controls

| Control | Purpose |
| :--- | :--- |
| `/help` | Explore available commands |
| `/provider` | Manage provider profiles |
| `/model` | Select a model |
| `/context` | Inspect context usage |
| `/permissions` | Choose the session mode and review tool grants |
| `/permissions status` | Show the active workspace, mode, and grants |
| `/computer-use` | Inspect settings, or read a named window locally |
| `/computer-use inspect Safari` | Read window text locally via macOS Accessibility with scoped OCR fallback |
| `/export` | Export the session transcript |
| `Ctrl+P` / `⌘K` | Open the command palette |
| `^Space` | Toggle Wingman desktop coworker (in `Soteria.app`) |
| `Esc` | Interrupt an active turn |

### Workspace Permissions

Select a mode in `Soteria.app`'s composer bar or via `/permissions` in the terminal. Selecting any mode clears prior per-tool session grants; `--trust-read-only` locks the session.

| Mode | Workspace behavior |
| :--- | :--- |
| `read-only` | Block edits, writes, shell commands, and ComputerUse. |
| `ask` | Prompt for each workspace mutation unless you grant a tool for the session. |
| `allow-edits` | Allow workspace `Write` and `Edit`; ask for `Bash`. |
| `full-access` | Allow workspace `Write`, `Edit`, routine sandboxed `Bash`, and opted-in ComputerUse. |

Workspace containment, credential checks, and macOS Seatbelt sandbox rules continue to apply. Higher-risk commands still require explicit confirmation or are blocked.

---

## Development & Verification

The project has migrated from its earlier TypeScript/Bun prototype ([`legacy`](https://github.com/HIMAVARASAGAR/Soteria/tree/legacy)) to the native Rust + SwiftUI workspace on [`main`](https://github.com/HIMAVARASAGAR/Soteria/tree/main).

### Build & Test

```sh
# Rust workspace
cargo fmt --all --check
cargo clippy --workspace --all-targets --release -- -D warnings
cargo test --workspace --release
cargo build --workspace --release

# Native macOS SwiftUI app
cd macos/SoteriaApp && swift test
```

See [the release guide](RELEASING.md) for locked builds, archive verification, and beta publication.

### Engineering Documentation

| Document | Contents |
| :--- | :--- |
| [Engineering state](ENGINEERING_STATE.md) | Implementation milestones and verification records |
| [Current task](CURRENT_TASK.md) | Engineering checkpoint and active work |
| [Functional parity](FUNCTIONAL_PARITY.md) | Legacy capability comparison |
| [Migration ledger](MIGRATION_LEDGER.md) | Migration decisions and progress |
| [Agent-S traceability](AGENT_S_TRACEABILITY.md) | ComputerUse implementation provenance |

---

## Security & Responsible Use

Use Soteria only on systems and repositories that you own or are explicitly authorized to inspect. Treat model-generated commands and untrusted web or UI content as data requiring validation. Enable desktop control only for intended workflows, review each permission request, and avoid exposing sensitive credentials.

Do not publish API keys, provider configuration secrets, personal session exports, or raw desktop screenshots. Report security-sensitive issues privately to the maintainer through the [contact page](https://himavarasagar.link/contact).

---

## Star History

<div align="center">

<a href="https://www.star-history.com/#HIMAVARASAGAR/Soteria&Date">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/svg?repos=HIMAVARASAGAR/Soteria&type=Date&theme=dark">
  <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/svg?repos=HIMAVARASAGAR/Soteria&type=Date">
  <img alt="Soteria GitHub star history" src="https://api.star-history.com/svg?repos=HIMAVARASAGAR/Soteria&type=Date" width="780">
</picture>
</a>

<sub>Repository growth over time, powered by Star History.</sub>

</div>

---

## Acknowledgments & Licensing

The native ComputerUse subsystem derives from [Simular AI's Agent-S](https://github.com/simular-ai/Agent-S) and includes documented design influences from [Cua Driver](https://github.com/trycua/cua), [Hybrid-Computer-Use](https://github.com/microsoft/Hybrid-Computer-Use), and [OpenComputer](https://github.com/00cyre/opencomputer). See the [subsystem NOTICE](crates/soteria-agent-s/NOTICE) and [traceability document](AGENT_S_TRACEABILITY.md) for attribution.

See the [scoped MIT license](LICENSE) for first-party Rust and [historical PolyForm terms](licenses/PolyForm-Noncommercial-1.0.0.txt) for prior versions. The [Agent-S crate](crates/soteria-agent-s/LICENSE) remains Apache-2.0. Third-party materials retain their original terms. See [third-party notices](THIRD_PARTY_NOTICES.txt) and the [provenance review](RELEASING.md#provenance-review). This license change does not apply to prior versions, previously granted rights, or the [legacy branch](https://github.com/HIMAVARASAGAR/Soteria/blob/legacy/LICENSE).

---

<div align="center">

**Soteria** · Built by [Himavara Sagar](https://github.com/HIMAVARASAGAR)

[Website](https://himavarasagar.link) · [Report an issue](https://github.com/HIMAVARASAGAR/Soteria/issues) · [Star the project](https://github.com/HIMAVARASAGAR/Soteria)

</div>
