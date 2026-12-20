<div align="center">

<br>

# S O T E R I A

**Agentic coding and deterministic security work, in one native terminal.**

A provider-independent Rust workspace for building software, inspecting systems, and orchestrating AI-assisted tasks with explicit execution boundaries.

<br>

[![Rust](https://img.shields.io/badge/Rust-2024-CEC5E5?style=flat-square&logo=rust&logoColor=white&labelColor=191921)](https://www.rust-lang.org/)
[![Workspace](https://img.shields.io/badge/workspace-9_crates-CEC5E5?style=flat-square&labelColor=191921)](#architecture)
[![Status](https://img.shields.io/badge/status-active_development-E3BD83?style=flat-square&labelColor=191921)](#development-status)
[![Version](https://img.shields.io/badge/workspace-v0.19.0--beta.3-CEC5E5?style=flat-square&labelColor=191921)](Cargo.toml)

[![Stars](https://img.shields.io/github/stars/HIMAVARASAGAR/Soteria?style=flat-square&color=CEC5E5&labelColor=191921&logo=github)](https://github.com/HIMAVARASAGAR/Soteria/stargazers)
[![Forks](https://img.shields.io/github/forks/HIMAVARASAGAR/Soteria?style=flat-square&color=CEC5E5&labelColor=191921&logo=github)](https://github.com/HIMAVARASAGAR/Soteria/forks)
[![Issues](https://img.shields.io/github/issues/HIMAVARASAGAR/Soteria?style=flat-square&color=CEC5E5&labelColor=191921)](https://github.com/HIMAVARASAGAR/Soteria/issues)
[![Last commit](https://img.shields.io/github/last-commit/HIMAVARASAGAR/Soteria/main?style=flat-square&color=CEC5E5&labelColor=191921)](https://github.com/HIMAVARASAGAR/Soteria/commits/main)

[Overview](#overview) · [Architecture](#architecture) · [Quick start](#quick-start) · [Capabilities](#capabilities) · [Development](#development-status)

<br>

</div>

> [!IMPORTANT]
> **Native Rust beta for Apple Silicon.** Check the exact version and availability before installation. This is a development release. ComputerUse is experimental, with read-only window observation and live host input disabled. Review every permission request.

## Overview

Soteria brings a conversational coding assistant, model routing, local tooling and a deterministic cybersecurity workbench together in a native Rust terminal application. It is designed around a common runtime rather than a fixed model or a single AI provider.

<table>
<tr>
<td width="50%" valign="top">
<h3>01 — Agentic engineering</h3>
Inspect repositories, edit workspace files, review diffs, run tools and coordinate multi-step tasks through a conversational interface.
</td>
<td width="50%" valign="top">
<h3>02 — Model independence</h3>
Use configured cloud or local model endpoints. Provider profiles, model discovery and capability-aware controls are part of the runtime.
</td>
</tr>
<tr>
<td valign="top">
<h3>03 — Deterministic workbench</h3>
Run security inspection, scanning and evidence/reporting workflows without requiring a model to perform the underlying analysis.
</td>
<td valign="top">
<h3>04 — Visual observation</h3>
An experimental native Agent-S subsystem combines vision-model reasoning, accessibility observations, grounding and scoped window capture.
</td>
</tr>
</table>

## Architecture

<div align="center">

[![Architecture diagram](https://gitdiagram.com/diagram-badge.svg)](https://gitdiagram.com/himavarasagar/soteria?utm_source=readme&utm_medium=badge)

[![Architecture diagram of himavarasagar/soteria](https://gitdiagram.com/himavarasagar/soteria/diagram.png)](https://gitdiagram.com/himavarasagar/soteria?utm_source=readme&utm_medium=picture)

<sub>Interactive repository map powered by GitDiagram. Select the diagram to explore its source-level relationships.</sub>

</div>

The Rust workspace is divided into nine crates. The runtime coordinates model requests, tool execution and session state, while the terminal UI presents events from those operations.

| Crate | Responsibility |
| :--- | :--- |
| [`soteria-cli`](crates/soteria-cli) | Native binary, startup configuration and workbench command dispatch |
| [`soteria-tui`](crates/soteria-tui) | Ratatui conversation interface, composer, themes, management views and overlays |
| [`soteria-runtime`](crates/soteria-runtime) | Agent sessions, tool dispatch, scheduling, task DAGs, MCP and orchestration |
| [`soteria-providers`](crates/soteria-providers) | Provider adapters, model discovery, streaming and capability resolution |
| [`soteria-core`](crates/soteria-core) | Shared runtime events, types, redaction and interface contracts |
| [`soteria-security`](crates/soteria-security) | Workspace trust, approval policy, scope checks and sandbox configuration |
| [`soteria-storage`](crates/soteria-storage) | SQLite-backed sessions, preferences and local persistence |
| [`soteria-workbench`](crates/soteria-workbench) | Deterministic security inspection, findings, evidence and reporting |
| [`soteria-agent-s`](crates/soteria-agent-s) | ComputerUse worker, grounding, reflection, memory and native desktop observation |

<details>
<summary><b>Expand the conceptual runtime flow</b></summary>

```mermaid
flowchart TD
    U[User] --> CLI[Native CLI]
    CLI --> TUI[Terminal UI]
    CLI --> WB[Deterministic workbench]
    TUI --> RT[Session runtime]
    RT --> P[Provider adapters]
    P --> M[Cloud / local models]
    RT --> A[Authorization and execution policy]
    A --> T[Built-in tools / MCP]
    A --> C[Scoped ComputerUse observation]
    RT --> O[Task orchestration]
    RT --> S[(Session storage)]
    RT --> E[Runtime events]
    E --> TUI
```

This is a conceptual view of the intended execution boundaries, not a certification that every execution path is fully isolated.

</details>

## Quick start

### Install the native beta

Use arm64 npm on an Apple Silicon Mac. The package contains the compiled executable and has no install scripts or runtime dependencies on Rust, Cargo, Node.js or Bun.

```sh
npm install -g @himavarasagar/soteria@0.19.0-beta.3
soteria --version
soteria --trust-read-only
```

For a standalone installation, download the [macOS arm64 archive and SHA256SUMS](https://github.com/HIMAVARASAGAR/Soteria/releases/tag/v0.19.0-beta.3) into the same directory, then run the following commands.

```sh
grep 'darwin-arm64.tar.gz$' SHA256SUMS | shasum -a 256 -c -
tar -xzf soteria-v0.19.0-beta.3-darwin-arm64.tar.gz
cd soteria-v0.19.0-beta.3-darwin-arm64
shasum -a 256 -c SHA256SUMS
./bin/soteria --version
```

Verified on **macOS 27.2.1 arm64**. Earlier macOS versions, Intel Macs, Linux and Windows are unverified. The binary has an ad hoc signature and no Apple notarization. Gatekeeper may block a download and Keychain may ask for access again after updates. ComputerUse may require Screen Recording and Accessibility permissions. The live desktop test and live provider accounts are outside automated verification.

### Build from source

Contributors need a recent Rust toolchain supporting Edition 2024 and the Apple command-line development tools on macOS.

```sh
git clone https://github.com/HIMAVARASAGAR/Soteria.git
cd Soteria
cargo build --locked --release -p soteria-cli
./target/release/soteria
```

Open `/provider` in the terminal interface to configure a model provider. Use the model picker to select an available model. Credentials should be kept in the appropriate local provider configuration or environment, never committed to the repository.

Start with the explicit read-only inspection mode if you are exploring an unfamiliar workspace:

```sh
./target/release/soteria --trust-read-only
```

Inspect the available command-line features:

```sh
./target/release/soteria --help
./target/release/soteria capabilities
./target/release/soteria scan --help
```

The native core does not require Node.js, Bun or Ink. Individual external integrations, plugins and model servers may have their own dependencies.

## Capabilities

| Area | Current scope |
| :--- | :--- |
| **Terminal interface** | Streaming conversation, Markdown and diffs, command palette, session navigation, themes and provider management |
| **Coding tools** | Workspace inspection, search, file edits and command execution under runtime policy |
| **Models** | Configurable OpenAI-compatible, Anthropic and Gemini adapters; model capability discovery and provider profiles |
| **Web and MCP** | Exa-backed search/fetch, MCP connections, plugin and hook infrastructure |
| **Task execution** | Subagent orchestration foundations, scheduling, task dependencies and execution telemetry |
| **Security workbench** | Deterministic inspection, scanning and evidence/reporting workflows |
| **ComputerUse** | Experimental macOS window capture and accessibility-based observation; live host input disabled |
| **Persistence** | Local SQLite sessions, resume, configuration and redacted transcript export |

Provider features, authentication, model compatibility, operating-system support and individual workflows vary. The engineering records describe implementation milestones; they do not guarantee complete parity or security qualification.

### In the terminal

| Control | Purpose |
| :--- | :--- |
| `/help` | Explore available commands |
| `/provider` | Manage provider profiles |
| `/model` | Select a model |
| `/context` | Inspect context usage |
| `/computer-use` | Inspect ComputerUse configuration and available controls |
| `/export` | Export the session transcript |
| `Ctrl+P` | Open the command palette |
| `Ctrl+O` | Inspect expanded conversation details |
| `Esc` | Interrupt an active turn |

## Development status

The project has moved from the earlier TypeScript/Bun implementation to an independent native Rust workspace. The migration retains the original repository history while replacing the active source tree.

| Branch | Purpose |
| :--- | :--- |
| [`main`](https://github.com/HIMAVARASAGAR/Soteria/tree/main) | Current Rust development |
| [`legacy`](https://github.com/HIMAVARASAGAR/Soteria/tree/legacy) | Historical TypeScript/Bun implementation |

Current priorities:

- Harden authorization scope and enforce consistent execution boundaries across tools and subprocesses.
- Improve agent termination, verified task completion, model efficiency and recovery behavior.
- Refine scoped ComputerUse observation and native previews before enabling interactive host control.
- Improve conversation grouping, readable tool details and inline visual artifacts.
- Verify additional platforms and continue functional parity testing.

Future image-generation integrations and richer visual workflows are planned, not implemented features.

### Build and test

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --release -- -D warnings
cargo test --workspace --release
cargo build --workspace --release
```

See [the release guide](RELEASING.md) for locked builds, archive checks and beta publication. Platform permissions, network availability and external services can affect some tests. These commands are verification instructions, not a live CI status claim.

### Engineering documentation

| Document | Contents |
| :--- | :--- |
| [Engineering state](ENGINEERING_STATE.md) | Implementation milestones and prior verification |
| [Current task](CURRENT_TASK.md) | Engineering checkpoint and active work |
| [Functional parity](FUNCTIONAL_PARITY.md) | Legacy capability comparison |
| [Migration ledger](MIGRATION_LEDGER.md) | Migration decisions and progress |
| [Agent-S traceability](AGENT_S_TRACEABILITY.md) | ComputerUse implementation provenance |

## Security and responsible use

Use Soteria only on systems and repositories that you own or are explicitly authorized to inspect. Treat model-generated commands and untrusted web or UI content as data requiring validation. Keep live host input disabled at this checkpoint, review tool permissions, and avoid running experiments in environments containing sensitive data.

Do not publish API keys, provider configuration secrets, personal session exports or raw screenshots. The repository's ignore rules reduce accidental inclusion of local artifacts; they do not replace secret scanning or manual review.

Report security-sensitive issues privately to the maintainer through the [contact page](https://himavarasagar.link/contact). Do not include credentials or private transcripts in public issues.

## Star history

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

## Acknowledgments and licensing

The native ComputerUse subsystem derives from [Simular AI's Agent-S](https://github.com/simular-ai/Agent-S) and includes documented design influences from [Cua Driver](https://github.com/trycua/cua), [Hybrid-Computer-Use](https://github.com/microsoft/Hybrid-Computer-Use) and [OpenComputer](https://github.com/00cyre/opencomputer). See the [subsystem NOTICE](crates/soteria-agent-s/NOTICE) and [traceability document](AGENT_S_TRACEABILITY.md) for attribution.

See the [scoped MIT license](LICENSE) for first-party Rust and [historical PolyForm terms](licenses/PolyForm-Noncommercial-1.0.0.txt) for prior versions. The [Agent-S crate](crates/soteria-agent-s/LICENSE) remains Apache-2.0. Third-party materials retain their original terms. See [third-party notices](THIRD_PARTY_NOTICES.txt) and the [provenance review](RELEASING.md#provenance-review). This license change does not apply to prior versions, previously granted rights or the [legacy branch](https://github.com/HIMAVARASAGAR/Soteria/blob/legacy/LICENSE).

---

<div align="center">

**Soteria** · Built by [Himavara Sagar](https://github.com/HIMAVARASAGAR)

[Website](https://himavarasagar.link) · [Report an issue](https://github.com/HIMAVARASAGAR/Soteria/issues) · [Star the project](https://github.com/HIMAVARASAGAR/Soteria)

</div>
