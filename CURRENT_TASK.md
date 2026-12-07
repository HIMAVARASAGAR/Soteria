# Phase II handoff

The CP9 baseline is 86f8957. See FUNCTIONAL_PARITY.md for the reference registrations and MIGRATION_LEDGER.md for verified milestones. Registry navigation, persistent workspace decisions, model selection and named profiles have interactive and runtime coverage. The Rust executable has no TypeScript runtime dependency.

Current priority is model-specific reasoning, including request serialization and restart tests. Then connect headless local commands and request-size accounting, and continue the open provider, command and tool registrations. Bedrock, Vertex, Codex and Copilot identity flows are open. Explicit credentials, live Keychain operations and external provider requests have not been exercised. Terminal.app access was denied. Use the reproducible POSIX PTY test for available interactive checks. Seven CP1/CP2 wire tests require loopback listening, denied in this sandbox.

Reasoning for OpenAI o3/o3-mini/o4-mini and Gemini 2.5 is now wired and tested. Next checkpoint is shared headless/local context commands and request-size accounting. Keep Anthropic adaptive controls and additional qualified models open.

Headless /context and /request-size now execute locally. Full qualification evidence for this checkpoint is in ENGINEERING_STATE.md. Next address the legacy direct-shell confinement gap and continue restoring sessions and provider identities.
