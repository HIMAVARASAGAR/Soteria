import AppKit
import AVFoundation
import CoreGraphics
import Foundation
import Speech
import SwiftUI
import XCTest
@testable import Soteria

final class SoteriaTests: XCTestCase {
    func testNegativeMultiMonitorQuartzToAppKitConversion() {
        let primaryHeight: CGFloat = 900
        let quartzRect = CGRect(x: -1000, y: -120, width: 400, height: 300)
        let converted = CoordinateConverter.quartzToAppKit(rect: quartzRect, primaryHeight: primaryHeight)

        XCTAssertEqual(converted.origin.x, -1000, accuracy: 0.001)
        XCTAssertEqual(converted.origin.y, 720, accuracy: 0.001)
        XCTAssertEqual(converted.size.width, 400, accuracy: 0.001)
        XCTAssertEqual(converted.size.height, 300, accuracy: 0.001)
    }

    func testFloatingCursorPanelOriginPinsHotspotToQuartzPoint() {
        let origin = CoordinateConverter.quartzPointToPanelOrigin(
            quartzPoint: CGPoint(x: 500, y: 200),
            panelSize: CGSize(width: 148, height: 60),
            hotspotFromTopLeft: CGPoint(x: 14, y: 14),
            primaryHeight: 900
        )
        XCTAssertEqual(origin.x, 486, accuracy: 0.001)
        XCTAssertEqual(origin.y, 654, accuracy: 0.001)
    }

    func testWindowDriftDetectsMoveOrResize() {
        let expected = CGRect(x: 100, y: 120, width: 800, height: 600)
        XCTAssertFalse(CoordinateConverter.hasWindowMovedOrResized(expected: expected, current: expected))
        XCTAssertTrue(
            CoordinateConverter.hasWindowMovedOrResized(
                expected: expected,
                current: CGRect(x: 105, y: 120, width: 800, height: 600)
            )
        )
        XCTAssertTrue(
            CoordinateConverter.hasWindowMovedOrResized(
                expected: expected,
                current: CGRect(x: 100, y: 120, width: 820, height: 600)
            )
        )
    }

    func testUDSCodecRoundTripsMultipleChunkedFrames() throws {
        let p1 = #"{"jsonrpc":"2.0","id":1}"#.data(using: .utf8)!
        let p2 = #"{"jsonrpc":"2.0","id":2,"ok":true}"#.data(using: .utf8)!
        let combined = try UDSCodec.encodeJSONFrame(p1) + UDSCodec.encodeJSONFrame(p2)

        var buffer = Data(combined.prefix(9))
        let partial = try UDSCodec.decodeFrames(from: &buffer)
        XCTAssertTrue(partial.isEmpty)

        buffer.append(combined.dropFirst(9))
        let decoded = try UDSCodec.decodeFrames(from: &buffer)
        XCTAssertEqual(decoded.count, 2)
        XCTAssertEqual(decoded[0], p1)
        XCTAssertEqual(decoded[1], p2)
        XCTAssertTrue(buffer.isEmpty)
    }

    @MainActor
    func testDecodeMessageHistoryOmitsThinkingAndRawTurnEndAndFoldsToolsAndRuntimeInspection() {
        let inspectionJSON = #"{"readiness":"BLOCKED","summary":"Needs Screen Recording.","permissions":[{"id":"screen_recording","name":"Screen Recording","status":"missing","explanation":"Capture windows.","settingsTarget":"screen_recording"}],"capabilities":[{"name":"Web Research","available":true,"detail":"Active"}],"recommendations":["Grant Screen Recording"],"technicalDetails":[{"label":"OS","value":"macos"}]}"#
        let raw: [[String: Any]] = [
            ["id": "m1", "role": "user", "content": "check status"],
            ["id": "m2", "role": "thinking", "content": "Internal reasoning should stay hidden"],
            ["id": "m3", "role": "tool", "content": #"{"arguments":{"section":"all"},"is_error":false,"output":"ok"}"#],
            ["id": "m3b", "role": "runtime_inspection", "content": inspectionJSON],
            ["id": "m4", "role": "assistant", "content": "Screen Recording needs permission before window control."],
            ["id": "m5", "role": "turn_end", "content": #"{"duration_ms":4615,"error":null,"outcome":"completed"}"#],
        ]
        let decoded = AppState.decodeMessageHistory(raw)
        XCTAssertEqual(decoded.count, 2)
        XCTAssertEqual(decoded[0].role, "user")
        XCTAssertEqual(decoded[0].content, "check status")
        XCTAssertEqual(decoded[1].role, "assistant")
        XCTAssertEqual(decoded[1].content, "Screen Recording needs permission before window control.")
        XCTAssertEqual(decoded[1].toolSteps.count, 1)
        XCTAssertEqual(decoded[1].runtimeInspection?.readiness, "BLOCKED")
        XCTAssertEqual(decoded[1].runtimeInspection?.permissions.first?.settingsTarget, "screen_recording")
        XCTAssertNil(decoded[1].errorBanner)
    }

    @MainActor
    func testDecodeMessageHistoryMergesMultiStepEmptyAssistantToolCallsIntoSingleTurn() {
        let raw: [[String: Any]] = [
            ["id": "m1", "role": "user", "content": "What UI files exist?"],
            ["id": "m2", "role": "thinking", "content": "Step 1"],
            ["id": "m3", "role": "assistant", "content": ""],
            ["id": "m4", "role": "tool", "content": #"{"arguments":{"pattern":"**/*"},"is_error":false,"output":"index.html"}"#],
            ["id": "m5", "role": "thinking", "content": "Step 2"],
            ["id": "m6", "role": "assistant", "content": "   "],
            ["id": "m7", "role": "tool", "content": #"{"arguments":{"file_path":"soteria-agentic-eval/index.html"},"is_error":false,"output":"html"}"#],
            ["id": "m8", "role": "assistant", "content": "Here is what I found in `index.html`."],
            ["id": "m9", "role": "turn_end", "content": #"{"duration_ms":8400,"error":null,"outcome":"completed"}"#],
        ]
        let decoded = AppState.decodeMessageHistory(raw)
        XCTAssertEqual(decoded.count, 2, "Empty intermediate assistant turns must merge into one cohesive assistant response")
        XCTAssertEqual(decoded[1].toolSteps.count, 2)
        XCTAssertEqual(decoded[1].toolSteps[0].summary, "Explored **/*")
        XCTAssertEqual(decoded[1].toolSteps[1].summary, "Read index.html")
        XCTAssertEqual(decoded[1].durationMs, 8400)
    }

    func testVisualBlockValidatorAcceptsValidAndRejectsMalformedOrDisallowed() {
        let validChart = VisualBlock(
            id: "chart-1",
            component: .chart,
            props: [
                "chart_type": "line",
                "title": "Coverage",
                "x_key": "day",
                "series": [["key": "pct", "label": "Coverage %"]],
                "data": [
                    ["day": "Mon", "pct": 72.5],
                    ["day": "Tue", "pct": 88.0],
                ],
            ]
        )
        switch VisualBlockValidator.validate(validChart) {
        case .success(let valid):
            if case .chart(_, let chartType, _, let points, _, _) = valid.kind {
                XCTAssertEqual(chartType, "line")
                XCTAssertEqual(points.count, 2)
            } else {
                XCTFail("Expected chart component")
            }
        case .failure(let err):
            XCTFail("Unexpected failure: \(err.reason)")
        }

        // Unexpected property rejected
        let unexpectedProp = VisualBlock(
            id: "bad-prop",
            component: .callout,
            props: ["body": "hi", "script": "bad()"]
        )
        if case .success = VisualBlockValidator.validate(unexpectedProp) {
            XCTFail("Unexpected property must fail validation")
        }

        // Ragged table row width rejected
        let raggedTable = VisualBlock(
            id: "bad-tbl",
            component: .table,
            props: ["columns": ["A", "B"], "rows": [["only_one"]]]
        )
        if case .success = VisualBlockValidator.validate(raggedTable) {
            XCTFail("Ragged table row must fail validation")
        }

        // Dangling diagram edge rejected
        let danglingDiagram = VisualBlock(
            id: "bad-dg",
            component: .diagram,
            props: [
                "nodes": [["id": "n1", "label": "Start"]],
                "edges": [["from": "n1", "to": "missing"]],
            ]
        )
        if case .success = VisualBlockValidator.validate(danglingDiagram) {
            XCTFail("Dangling diagram edge must fail validation")
        }

        // Unsupported component and disallowed control rejected
        let unsupported = VisualBlock(id: "u1", component: .unsupported("raw_script"), props: [:])
        if case .success = VisualBlockValidator.validate(unsupported) {
            XCTFail("Unsupported component must fail validation")
        }

        let disallowedControl = VisualBlock(
            id: "c1",
            component: .control,
            props: ["control_type": "button", "label": "Run", "action": "exec_arbitrary_bash"]
        )
        if case .success = VisualBlockValidator.validate(disallowedControl) {
            XCTFail("Non-allowlisted control action must be rejected")
        }
    }

    func testUiLifecycleManagerTransactionalUpdatesRollbackAndPostCloseProtection() {
        let manager = UiLifecycleManager()
        manager.beginTurn()

        let inserted = manager.applyStreamEvent([
            "type": "ui",
            "block": [
                "protocol_version": "1.0",
                "id": "prog-1",
                "component": "progress",
                "props": ["label": "Indexing", "status": "running", "value": 0.25],
            ],
        ])
        XCTAssertTrue(inserted)
        XCTAssertEqual(manager.activeBlocks.count, 1)

        // Invalid update (value > 1.0) must roll back cleanly leaving 0.25 intact
        let badPatch = manager.applyStreamEvent([
            "type": "ui_update",
            "block_id": "prog-1",
            "patch": ["props": ["value": 1.8]],
        ])
        XCTAssertFalse(badPatch)
        XCTAssertEqual(manager.activeBlocks.first?.props["value"] as? Double, 0.25)

        // Valid update commits and increments revision
        let goodPatch = manager.applyStreamEvent([
            "type": "ui_update",
            "block_id": "prog-1",
            "patch": ["props": ["status": "completed", "value": 1.0]],
        ])
        XCTAssertTrue(goodPatch)
        XCTAssertEqual(manager.activeBlocks.first?.props["value"] as? Double, 1.0)
        XCTAssertEqual(manager.activeBlocks.first?.revision, 2)

        // Removal prevents later updates or duplicate re-insertion
        XCTAssertTrue(manager.applyStreamEvent(["type": "ui_remove", "block_id": "prog-1"]))
        XCTAssertTrue(manager.activeBlocks.isEmpty)
        XCTAssertFalse(manager.applyStreamEvent([
            "type": "ui_update",
            "block_id": "prog-1",
            "patch": ["props": ["value": 0.5]],
        ]))

        // Closing turn rejects late streaming mutations
        manager.closeTurn()
        XCTAssertFalse(manager.applyStreamEvent([
            "type": "ui",
            "block": [
                "protocol_version": "1.0",
                "id": "late-1",
                "component": "metric",
                "props": ["label": "Late", "value": "1"],
            ],
        ]))
    }

    func testTranscriptParserHandlesNestedListsTablesLongPathsCodeAndMultipleSemanticBlocks() {
        let sample = """
        # Architecture Overview

        Long path test: /Users/kakihimavarasagar/Projects/Soteria/Soteria-computer-use/crates/soteria-core/src/ui_protocol.rs and https://example.com/very/long/url/path/without/spaces?param=1234567890

        - Top level item with `inline code`
          - Nested child item
            1. Ordered nested step
        - Second top item

        | Component | Status | Count |
        | :--- | :---: | ---: |
        | Rust Core | Ready | 18 |

        ```rust
        pub fn validate_ui_block(id: &str) -> bool {
            !id.is_empty()
        }
        ```

        ```soteria-ui
        {
          "protocol_version": "1.0",
          "id": "kpi-1",
          "component": "metric",
          "props": { "label": "Lines Added", "value": "+48", "tone": "positive" }
        }
        ```

        ```soteria-ui
        {
          "protocol_version": "1.0",
          "id": "unknown-1",
          "component": "unknown_widget",
          "props": {}
        }
        ```
        """
        let segments = TranscriptParser.parse(markdown: sample)
        XCTAssertEqual(segments.count, 7)

        guard case .heading(_, let level, let hText) = segments[0] else {
            return XCTFail("Expected heading segment")
        }
        XCTAssertEqual(level, 1)
        XCTAssertEqual(hText, "Architecture Overview")

        guard case .paragraph(_, let pText) = segments[1] else {
            return XCTFail("Expected paragraph segment")
        }
        XCTAssertTrue(pText.contains("/Users/kakihimavarasagar"))

        guard case .list(_, _, let listItems) = segments[2] else {
            return XCTFail("Expected nested list segment")
        }
        XCTAssertEqual(listItems.count, 2)
        XCTAssertEqual(listItems[0].children.count, 1)
        XCTAssertEqual(listItems[0].children[0].children.count, 1)

        guard case .table(_, let cols, let rows) = segments[3] else {
            return XCTFail("Expected table segment")
        }
        XCTAssertEqual(cols.map(\.align), [.left, .center, .right])
        XCTAssertEqual(rows.count, 1)

        guard case .code(_, let lang, _) = segments[4] else {
            return XCTFail("Expected rust code segment")
        }
        XCTAssertEqual(lang, "rust")

        guard case .visual(_, let validMetric) = segments[5], case .metric = validMetric.kind else {
            return XCTFail("Expected validated metric block")
        }

        guard case .fallback(_, let fb) = segments[6] else {
            return XCTFail("Expected fallback card for unsupported widget")
        }
        XCTAssertEqual(fb.componentName, "unknown_widget")
    }

    @MainActor
    func testNativeViewsLayOutCleanlyInLightAndDarkAppearancesAtNarrowAndWideWidths() {
        let state = AppState()
        let inspection = RuntimeInspectionSnapshotModel(
            readiness: "BLOCKED",
            summary: "Screen Recording permission is missing.",
            permissions: [
                RuntimePermissionItem(
                    id: "screen_recording",
                    name: "Screen Recording",
                    status: "missing",
                    explanation: "Captures window contents safely.",
                    settingsTarget: "screen_recording"
                ),
                RuntimePermissionItem(
                    id: "accessibility",
                    name: "Accessibility",
                    status: "granted",
                    explanation: "Reads focused window controls.",
                    settingsTarget: nil
                ),
            ],
            capabilities: [
                RuntimeCapabilityItem(name: "Workspace Tools", available: true, detail: "Read, Edit, Bash"),
                RuntimeCapabilityItem(name: "PyAutoGUI", available: false, detail: "Not installed"),
            ],
            recommendations: ["Grant Screen Recording in System Settings."],
            technicalDetails: [RuntimeTechnicalItem(label: "OS", value: "macos (arm64)")]
        )
        state.messages = [
            ChatMessage(id: "u1", role: "user", content: "Inspect runtime and explain architecture", toolSteps: [], errorBanner: nil),
            ChatMessage(
                id: "a1",
                role: "assistant",
                content: "## Summary\n\nAll core subsystems loaded cleanly.\n\n- Streaming events active\n  - Transactional updates verified",
                toolSteps: [ToolActivity(id: "t1", name: "RuntimeStatus", summary: "Checked runtime", completed: true, isError: false)],
                visualBlocks: [],
                runtimeInspection: inspection,
                errorBanner: nil
            ),
        ]

        for appearance in [SoteriaAppearance.light, SoteriaAppearance.dark] {
            state.appearance = appearance
            for width in [CGFloat(920), CGFloat(1380)] {
                let host = NSHostingView(
                    rootView: ContentView()
                        .environmentObject(state)
                        .preferredColorScheme(appearance.colorScheme)
                        .frame(width: width, height: 680)
                )
                host.layoutSubtreeIfNeeded()
                XCTAssertEqual(host.fittingSize.width, width, accuracy: 2.0)
                XCTAssertGreaterThan(host.fittingSize.height, 400)
            }
        }
    }

    @MainActor
    func testSlashCommandFilteringAndLocalInterception() async {
        let cmds = AppState.builtInUISlashCommands
        let all = AppState.filterSlashCommands(cmds, for: "/")
        XCTAssertFalse(all.isEmpty)
        XCTAssertEqual(all.first?.slash, "/model")

        let exp = AppState.filterSlashCommands(cmds, for: "/ex")
        XCTAssertEqual(exp.map(\.slash), ["/export"])

        // Once arguments begin after whitespace, autocomplete hides.
        XCTAssertTrue(AppState.filterSlashCommands(cmds, for: "/export json").isEmpty)
        // Non-slash prompts never trigger autocomplete.
        XCTAssertTrue(AppState.filterSlashCommands(cmds, for: "hello").isEmpty)

        // /model must open popover locally without touching daemon/LLM.
        let state = AppState()
        state.draftPrompt = "/model"
        await state.sendDraft()
        XCTAssertTrue(state.showModelPicker)
        XCTAssertTrue(state.draftPrompt.isEmpty)
    }

    @MainActor
    func testModelCatalogDecodingAndHomeDisplayAndRelativeTimestamps() {
        let raw: [[String: Any]] = [
            [
                "profile_id": "p1",
                "name": "NVIDIA",
                "provider": "custom",
                "endpoint": "https://integrate.api.nvidia.com/v1",
                "host": "integrate.api.nvidia.com",
                "is_active_profile": true,
                "active_model": "deepseek-ai/deepseek-v4.1-flash",
                "live_loaded": false,
                "models": [
                    [
                        "id": "deepseek-ai/deepseek-v4.1-flash",
                        "label": "deepseek-v4.1-flash",
                        "vision": false,
                        "reasoning": false,
                        "tools": true,
                        "active": true,
                    ],
                    [
                        "id": "nvidia/nemotron-3.5-super-vl-120b-a12b",
                        "label": "nemotron-3.5-super-vl-120b-a12b",
                        "vision": true,
                        "reasoning": true,
                        "tools": true,
                        "active": false,
                    ],
                ],
            ],
        ]
        let groups = AppState.decodeModelCatalogGroups(raw)
        XCTAssertEqual(groups.count, 1)
        XCTAssertEqual(groups[0].models.count, 2)
        XCTAssertTrue(groups[0].models[1].vision)
        XCTAssertTrue(groups[0].models[1].reasoning)
        XCTAssertEqual(AppState.displayFolderName(root: NSHomeDirectory(), fallback: "user"), "~")

        let now = Date(timeIntervalSince1970: 1_700_000_000)
        let twoHoursAgo = ISO8601DateFormatter().string(from: now.addingTimeInterval(-7200))
        XCTAssertEqual(AppState.relativeTimestamp(for: twoHoursAgo, now: now), "2h")
    }

    @MainActor
    func testApplyTitleLocallyAndPreferBackgroundDefault() {
        let state = AppState()
        XCTAssertTrue(state.preferBackgroundControl)
        state.activeSession = SessionItem(
            id: "s1",
            cwd: "/tmp",
            workspaceRoot: nil,
            title: "Original prompt snippet",
            model: "test-model",
            provider: "custom",
            updatedAt: ""
        )
        state.applyTitleLocally(sessionID: "s1", title: "Rust IPC Debugging")
        XCTAssertEqual(state.activeSession?.title, "Rust IPC Debugging")
    }

    @MainActor
    func testMultiLineMarkdownTableExpandsVerticallyWithoutRowCollapse() {
        let md = """
        ### Missing Tests

        | Area | Gap |
        | :--- | :--- |
        | soteria-runtime | No integration tests for the full turn loop (provider -> tool -> approval -> persistence). e2e_cp1.rs covers SSE streaming and cancellation, not full tool execution, approval flows, or session fork/resume. |
        | soteria-security | No test for `ensure_contained_path` with symlink escape attacks (symlink inside workspace pointing outside). No test for `is_sensitive_credential_path` with nested paths like `~/.ssh/id_rsa`. |
        | soteria-providers | No test for `ThinkTagFilter` stream state machine splitting tags across chunks, malformed tags, or nested tags. |
        | soteria-storage | No visible test files at all for storage crate (workspaces, profiles, virtual conversation memory, FTS5, corruption recovery). |
        """
        let state = AppState()
        let host = NSHostingView(
            rootView: MarkdownTranscriptView(markdown: md, visualBlocks: [])
                .environmentObject(state)
                .frame(width: 656)
        )
        host.layoutSubtreeIfNeeded()
        // 4 wrapped multi-line rows + header must easily exceed 240pt (previously collapsed ~140pt with overlapping text).
        XCTAssertGreaterThan(host.fittingSize.height, 260)
    }

    @MainActor
    func testInferProviderFromEndpointDetectsMajorAndCustomHosts() {
        let nv = AppState.inferProviderFromEndpoint("https://integrate.api.nvidia.com/v1")
        XCTAssertEqual(nv?.routeID, "nvidia-nim")
        XCTAssertEqual(nv?.name, "NVIDIA NIM")

        let oa = AppState.inferProviderFromEndpoint("https://api.openai.com/v1")
        XCTAssertEqual(oa?.routeID, "openai")
        XCTAssertEqual(oa?.name, "OpenAI")

        let ol = AppState.inferProviderFromEndpoint("http://localhost:11434/v1")
        XCTAssertEqual(ol?.routeID, "ollama")
        XCTAssertEqual(ol?.name, "Ollama")

        let custom = AppState.inferProviderFromEndpoint("https://api.acmecorp.ai/v1")
        XCTAssertEqual(custom?.routeID, "custom")
        XCTAssertEqual(custom?.name, "Acmecorp")

        // Groq endpoint contains `/openai/` in path — must still resolve to Groq logo.
        XCTAssertEqual(ProviderLogoView.resolveKey(for: "groq groq https://api.groq.com/openai/v1"), "groq")
        XCTAssertEqual(ProviderLogoView.resolveKey(for: "custom NVIDIA https://integrate.api.nvidia.com/v1"), "nvidia")
        XCTAssertEqual(ProviderLogoView.resolveKey(for: "openai OpenAI https://api.openai.com/v1"), "openai")
    }

    @MainActor
    func testDecodeMessageHistoryPreservesFirstCallProviderErrorAfterUserMessage() {
        let raw: [[String: Any]] = [
            ["id": "u1", "role": "user", "content": "hey"],
            ["id": "e1", "role": "turn_end", "content": #"{"duration_ms":420,"error":"Provider HTTP 404 error: model llama-3.3-70b-versatile not available","outcome":"failed"}"#],
        ]
        let decoded = AppState.decodeMessageHistory(raw)
        XCTAssertEqual(decoded.count, 2, "First-call provider error must stay visible below the user prompt")
        XCTAssertEqual(decoded[0].role, "user")
        XCTAssertEqual(decoded[1].role, "assistant")
        XCTAssertTrue(decoded[1].errorBanner?.contains("llama-3.3-70b-versatile") == true)
    }

    @MainActor
    func testQuickAddPresetsPrefillEditorTargetAndAvoidRetiredDefaults() {
        let nonCustom = ProviderQuickPresets.all.filter { $0.routeID != "custom" }
        XCTAssertGreaterThanOrEqual(nonCustom.count, 8)
        for preset in nonCustom {
            let target = preset.makeEditorTarget()
            XCTAssertNil(target.existing)
            XCTAssertFalse(target.initialName.isEmpty, "Missing name for \(preset.label)")
            XCTAssertFalse(target.initialRouteID.isEmpty, "Missing route for \(preset.label)")
            XCTAssertFalse(target.initialEndpoint.isEmpty, "Missing endpoint for \(preset.label)")
            XCTAssertFalse(target.initialModel.isEmpty, "Missing model for \(preset.label)")
            XCTAssertNotEqual(target.initialModel, "gemini-2.5-pro")
            XCTAssertNotEqual(target.initialModel, "llama-3.3-70b-versatile")
        }

        let gemini = ProviderQuickPresets.all.first(where: { $0.routeID == "gemini" })!
        XCTAssertEqual(gemini.makeEditorTarget().initialModel, "gemini-3.8-flash")
        XCTAssertEqual(AppState.inferProviderFromEndpoint("https://generativelanguage.googleapis.com/v1beta/openai")?.routeID, "gemini")

        let custom = ProviderQuickPresets.all.first(where: { $0.routeID == "custom" })!.makeEditorTarget()
        XCTAssertEqual(custom.initialName, "")
        XCTAssertEqual(custom.initialEndpoint, "")
    }

    @MainActor
    func testModelCatalogUnavailableFlagAndAutoRefreshDecision() {
        let raw: [[String: Any]] = [[
            "profile_id": "p1",
            "name": "Google",
            "provider": "gemini",
            "endpoint": "https://generativelanguage.googleapis.com",
            "host": "generativelanguage.googleapis.com",
            "is_active_profile": true,
            "active_model": "gemini-2.5-pro",
            "live_loaded": true,
            "models": [
                ["id": "gemini-2.5-pro", "label": "gemini-2.5-pro", "vision": false, "reasoning": false, "tools": true, "active": true, "unavailable": true],
                ["id": "gemini-3.8-flash", "label": "gemini-3.8-flash", "vision": true, "reasoning": true, "tools": true, "active": false, "unavailable": false],
            ],
        ]]
        let groups = AppState.decodeModelCatalogGroups(raw)
        XCTAssertEqual(groups.count, 1)
        XCTAssertTrue(groups[0].models[0].unavailable)
        XCTAssertFalse(groups[0].models[1].unavailable)

        let state = AppState()
        XCTAssertTrue(state.shouldAutoRefreshModels())
        state.modelGroups = [
            ModelCatalogGroup(
                profileID: "p1",
                name: "Google",
                provider: "gemini",
                endpoint: "https://generativelanguage.googleapis.com",
                host: "generativelanguage.googleapis.com",
                isActiveProfile: true,
                activeModel: "gemini-3.8-flash",
                liveLoaded: false,
                error: nil,
                models: []
            )
        ]
        XCTAssertTrue(state.shouldAutoRefreshModels(), "Must auto-fetch when profile has no live data and no error")
    }

    @MainActor
    func testRepeatedNewChatClicksStayOnSingleDraftAndPreserveTyping() async {
        let state = AppState()
        state.activeSession = SessionItem(
            id: "existing-1",
            cwd: "/tmp",
            workspaceRoot: nil,
            title: "Previous chat",
            model: "gemini-3.8-flash",
            provider: "gemini",
            updatedAt: ""
        )
        state.messages = [
            ChatMessage(id: "m1", role: "user", content: "hi", toolSteps: [], errorBanner: nil)
        ]

        // Click New chat 4 times in a row
        await state.createStandaloneChat()
        state.draftPrompt = "Explain ownership in Rust"
        await state.createStandaloneChat()
        await state.createStandaloneChat()
        await state.createStandaloneChat()

        XCTAssertNil(state.activeSession, "New chat draft must not persist an empty session until first send")
        XCTAssertTrue(state.messages.isEmpty)
        XCTAssertEqual(state.draftPrompt, "Explain ownership in Rust")
        XCTAssertTrue(state.standaloneChats.isEmpty)
        XCTAssertEqual(AppState.provisionalTitle(for: "Explain ownership in Rust\nwith examples"), "Explain ownership in Rust")
    }

    @MainActor
    func testUsageSummaryDecodingFormattingAndHeatmapGrid() {
        let raw: [String: Any] = [
            "lifetime_input_tokens": 1_200_000,
            "lifetime_output_tokens": 250_000,
            "lifetime_cache_read_tokens": 400_000,
            "lifetime_total_tokens": 1_450_000,
            "lifetime_requests": 42,
            "lifetime_sessions": 9,
            "first_active_date": "2026-12-07",
            "active_days": 4,
            "current_streak_days": 3,
            "longest_streak_days": 3,
            "daily": [
                ["date": "2026-12-23", "input_tokens": 1000, "output_tokens": 200, "cache_read_tokens": 0, "total_tokens": 1200, "requests": 2],
                ["date": "2026-12-24", "input_tokens": 5000, "output_tokens": 1000, "cache_read_tokens": 500, "total_tokens": 6000, "requests": 5],
            ],
            "by_model": [
                ["model": "gemini-3.8-flash", "provider": "gemini", "input_tokens": 900_000, "output_tokens": 200_000, "cache_read_tokens": 300_000, "total_tokens": 1_100_000, "requests": 30, "sessions": 6],
            ],
            "by_provider": [
                ["provider": "gemini", "input_tokens": 900_000, "output_tokens": 200_000, "cache_read_tokens": 300_000, "total_tokens": 1_100_000, "requests": 30],
            ],
            "by_project": [
                ["name": "Soteria", "root": "/tmp/Soteria", "is_standalone": false, "input_tokens": 800_000, "output_tokens": 150_000, "total_tokens": 950_000, "requests": 24, "sessions": 5],
            ],
            "turns": [
                "completed": 18,
                "failed": 2,
                "cancelled": 1,
                "avg_duration_ms": 4200,
                "median_duration_ms": 3100,
                "total_duration_ms": 88200,
            ],
        ]

        let model = UsageSummaryModel.decode(raw)
        XCTAssertEqual(model.lifetimeTotalTokens, 1_450_000)
        XCTAssertEqual(model.lifetimeCacheHitRate, 0.25, accuracy: 0.001)
        XCTAssertEqual(model.byModel.first?.model, "gemini-3.8-flash")
        XCTAssertEqual(model.turns.totalTurns, 21)
        XCTAssertEqual(UsageSummaryModel.formatCompactTokens(1_450_000), "1.45M")
        XCTAssertEqual(UsageSummaryModel.formatCompactTokens(12_340), "12.3K")
        XCTAssertEqual(UsageSummaryModel.formatDurationMs(88_200), "1m 28s")

        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = TimeZone(secondsFromGMT: 0)!
        let today = cal.date(from: DateComponents(year: 2026, month: 12, day: 24))!
        let weeks = UsageSummaryModel.buildHeatmapWeeks(daily: model.daily, today: today, calendar: cal)
        XCTAssertEqual(weeks.count, 53)
        XCTAssertTrue(weeks.allSatisfy { $0.days.count == 7 })
        XCTAssertEqual(weeks.flatMap(\.days).first(where: { $0.dateKey == "2026-12-24" })?.usage?.totalTokens, 6000)
        XCTAssertTrue(weeks.flatMap(\.days).first(where: { $0.dateKey == "2026-12-25" })?.isFuture == true)

        // Render UsageSettingsSection cleanly in both light and dark modes
        let state = AppState()
        state.usageSummary = model
        for appearance in [NSAppearance.Name.aqua, .darkAqua] {
            let host = NSHostingView(
                rootView: UsageSettingsSection()
                    .environmentObject(state)
                    .padding(22)
                    .frame(width: 635)
            )
            host.appearance = NSAppearance(named: appearance)
            host.layoutSubtreeIfNeeded()
            XCTAssertGreaterThan(host.fittingSize.height, 420)
        }
    }

    @MainActor
    func testParseProviderErrorExtractsCleanMessageFromRawJsonAndHandlesCancel() {
        let gemini503 = """
        Provider HTTP 503 error: [{
          "error": {
            "code": 503,
            "message": "This model is currently experiencing high demand. Spikes in demand are usually temporary. Please try again later.",
            "status": "UNAVAILABLE"
          }
        }] (Provider temporarily unavailable; transient retry applies.)
        """
        let parsed = AppState.parseProviderError(gemini503)
        XCTAssertEqual(parsed.title, "Model temporarily overloaded (HTTP 503)")
        XCTAssertFalse(parsed.message.contains("{"))
        XCTAssertTrue(parsed.message.contains("high demand"))
        XCTAssertEqual(parsed.hint, "Provider temporarily unavailable; transient retry applies.")
        XCTAssertNotNil(parsed.rawDetails)
        XCTAssertFalse(parsed.isCancelled)

        let oai429 = #"HTTP 429: {"error":{"message":"Quota exceeded for model","type":"rate_limit"}}"#
        let p429 = AppState.parseProviderError(oai429)
        XCTAssertEqual(p429.title, "Rate limit reached (HTTP 429)")
        XCTAssertEqual(p429.message, "Quota exceeded for model")

        // Exact retired-model 404 from Google Gemini: strips prefix, splits hint, and extracts replacement model
        let gemini404 = "Provider HTTP 404 error: This model models/gemini-4-argon is no longer available to new users. Please update your code to use models/gemini-4-carbon for the latest features and improvements. We recommend you to use the Interactions API (https://aistudio.google.com/docs/get-started). (This model has been retired or deprecated by the provider. Select an active replacement model with /model.)"
        let p404 = AppState.parseProviderError(gemini404)
        XCTAssertEqual(p404.title, "Model retired (HTTP 404)")
        XCTAssertTrue(p404.message.hasPrefix("This model models/gemini-4-argon"))
        XCTAssertFalse(p404.message.contains("Provider HTTP 404"))
        XCTAssertFalse(p404.message.contains("with /model"))
        XCTAssertEqual(p404.hint, "This model has been retired or deprecated by the provider. Select an active replacement model below.")
        XCTAssertEqual(p404.suggestedModel, "gemini-4-carbon")

        // Exact monthly spend-cap 429 from Google Gemini: strips prefix, uses spending-cap title, fixes misleading retry hint
        let spendCap429 = "Rate limit exceeded (HTTP 429): Your project has exceeded its monthly spending cap. Please go to AI Studio at https://aistudio.google.com/spend to manage your project spend cap. Learn more at https://aistudio.google.com/docs/billing#project-spend-caps. (Provider rate-limited the request. Retrying with backoff.)"
        let pCap = AppState.parseProviderError(spendCap429)
        XCTAssertEqual(pCap.title, "Spending cap reached (HTTP 429)")
        XCTAssertTrue(pCap.message.hasPrefix("Your project has exceeded its monthly spending cap."))
        XCTAssertFalse(pCap.message.contains("Rate limit exceeded"))
        XCTAssertFalse(pCap.message.contains("Retrying with backoff"))
        XCTAssertEqual(pCap.hint, "Account spending cap or quota reached. Update billing limits or switch providers.")
        XCTAssertNil(pCap.suggestedModel)

        let cancelled = AppState.parseProviderError("Request cancelled")
        XCTAssertTrue(cancelled.isCancelled)
        XCTAssertEqual(cancelled.title, "Stopped")
    }

    @MainActor
    func testEffortMetadataPermissionModesApprovalDockAndGroupedTurnActivity() {
        // 1. Model catalog decodes supported_efforts for Gemini 4, Helium, and non-reasoning models
        let rawCatalog: [[String: Any]] = [[
            "profile_id": "g1",
            "name": "Google Gemini",
            "provider": "gemini",
            "endpoint": "https://generativelanguage.googleapis.com",
            "host": "generativelanguage.googleapis.com",
            "is_active_profile": true,
            "active_model": "gemini-helium",
            "live_loaded": true,
            "models": [
                [
                    "id": "gemini-helium",
                    "label": "gemini-helium",
                    "vision": true,
                    "reasoning": true,
                    "tools": true,
                    "active": true,
                    "supported_efforts": ["minimal", "low", "medium", "high"],
                ],
                [
                    "id": "gemini-4-carbon",
                    "label": "gemini-4-carbon",
                    "vision": true,
                    "reasoning": true,
                    "tools": true,
                    "active": false,
                    "supported_efforts": ["low", "medium", "high"],
                ],
                [
                    "id": "gpt-4o",
                    "label": "gpt-4o",
                    "vision": true,
                    "reasoning": false,
                    "tools": true,
                    "active": false,
                    "supported_efforts": [String](),
                ],
            ],
        ]]
        let groups = AppState.decodeModelCatalogGroups(rawCatalog)
        XCTAssertEqual(groups[0].models[0].supportedEfforts, ["minimal", "low", "medium", "high"])
        XCTAssertEqual(groups[0].models[1].supportedEfforts, ["low", "medium", "high"])
        XCTAssertTrue(groups[0].models[2].supportedEfforts.isEmpty)

        let state = AppState()
        state.syncEffortState(efforts: ["minimal", "low", "medium", "high"], preferredEffort: "minimal")
        XCTAssertEqual(state.activeEffort, "minimal")
        // Switching to a 3-tier model clamps unsupported "minimal" to "medium"
        state.syncEffortState(efforts: ["low", "medium", "high"], preferredEffort: nil)
        XCTAssertEqual(state.activeEffort, "medium")

        // 2. Structured approval request decoding extracts command prefix and session grant mode
        let bashApproval = AppState.decodeApprovalPrompt(
            requestID: "req-1",
            sessionID: "s-1",
            approval: [
                "toolName": "Bash",
                "reason": "Execute Bash: cargo test -p soteria-runtime",
                "choices": ["deny", "allow_once", "allow_session"],
            ]
        )
        XCTAssertEqual(bashApproval.targetPreview, "cargo test -p soteria-runtime")
        XCTAssertEqual(bashApproval.commandPrefix, "cargo test")
        XCTAssertTrue(bashApproval.allowSession)
        XCTAssertEqual(bashApproval.sessionChoice, "allow_session_prefix")

        let editApproval = AppState.decodeApprovalPrompt(
            requestID: "req-2",
            sessionID: "s-1",
            approval: [
                "toolName": "Edit",
                "reason": "Modify file: src/main.rs",
                "effects": ["pathsWritten": ["src/main.rs"]],
                "choices": ["deny", "allow_once", "allow_session"],
            ]
        )
        XCTAssertEqual(editApproval.targetPreview, "src/main.rs")
        XCTAssertEqual(editApproval.sessionChoice, "allow_session")

        // 3. Multi-batch exploration & brief status updates within one turn collapse into a single assistant card
        let groupedRaw: [[String: Any]] = [
            ["id": "u1", "role": "user", "content": "Audit permissions and tools"],
            ["id": "a1", "role": "assistant", "content": "Inspecting security policy files."],
            ["id": "t1", "role": "tool", "content": #"{"tool_name":"Read","arguments":{"file_path":"crates/soteria-security/src/approval.rs"},"is_error":false,"output":"ok"}"#],
            ["id": "t2", "role": "tool", "content": #"{"tool_name":"Grep","arguments":{"pattern":"PermissionMode"},"is_error":false,"output":"ok"}"#],
            ["id": "a2", "role": "assistant", "content": "Checking session prompt builder."],
            ["id": "t3", "role": "tool", "content": #"{"tool_name":"ApplyPatch","arguments":{"file_path":"crates/soteria-runtime/src/session.rs","patch":"@@"},"is_error":false,"output":"ok"}"#],
            ["id": "a3", "role": "assistant", "content": "Updated the permission policy and session prompt."],
            ["id": "e1", "role": "turn_end", "content": #"{"duration_ms":3200,"error":null,"outcome":"completed"}"#],
        ]
        let decoded = AppState.decodeMessageHistory(groupedRaw)
        XCTAssertEqual(decoded.count, 2, "Intermediate status updates and tool batches must fold into one turn block")
        XCTAssertEqual(decoded[1].statusNotes, ["Inspecting security policy files.", "Checking session prompt builder."])
        XCTAssertEqual(decoded[1].toolSteps.count, 3)
        XCTAssertEqual(decoded[1].toolSteps[2].summary, "Patched session.rs")
        XCTAssertEqual(decoded[1].content, "Updated the permission policy and session prompt.")

        // 4. Layout verification with inline approval dock + compact effort trigger active
        state.pendingApproval = bashApproval
        state.permissionMode = .allowBasic
        let host = NSHostingView(
            rootView: ContentView()
                .environmentObject(state)
                .frame(width: 1120, height: 720)
        )
        host.layoutSubtreeIfNeeded()
        XCTAssertEqual(host.fittingSize.width, 1120, accuracy: 2.0)
    }

    @MainActor
    func testMiddleEffortDefaultColorRampStardustAndFrostedTwoLevelPopover() {
        // 1. Middle / upper-middle effort selection across odd, even, and empty tier counts
        XCTAssertNil(AppState.defaultMiddleEffort(for: []))
        XCTAssertEqual(AppState.defaultMiddleEffort(for: ["low", "medium", "high"]), "medium")
        XCTAssertEqual(AppState.defaultMiddleEffort(for: ["minimal", "low", "medium", "high"]), "medium")
        XCTAssertEqual(AppState.defaultMiddleEffort(for: ["minimal", "low", "medium", "high", "xhigh"]), "medium")
        XCTAssertEqual(AppState.defaultMiddleEffort(for: ["low", "high"]), "high")
        XCTAssertEqual(AppState.defaultMiddleEffort(for: ["off", "minimal", "low", "medium", "high"]), "low")
        XCTAssertEqual(AppState.formatEffortLabel("none"), "Off")
        XCTAssertEqual(AppState.formatEffortLabel("xhigh"), "X-High")
        XCTAssertEqual(AppState.formatEffortLabel("max"), "Max")
        XCTAssertEqual(AppState.formatEffortLabel("ultra"), "Ultra")

        // 2. SoteriaTheme-aligned Mineral Teal ramp (Daylight Ceramic + Warm Basalt adaptive; no neon purples)
        let offLight = EffortColorRamp.rgbComponents(at: 0.0, isOff: true, isDark: false)
        XCTAssertEqual(offLight.r, 0.408, accuracy: 0.01)
        let lowLight = EffortColorRamp.rgbComponents(at: 0.0, isOff: false, isDark: false)
        let midLight = EffortColorRamp.rgbComponents(at: 0.5, isOff: false, isDark: false)
        let maxLight = EffortColorRamp.rgbComponents(at: 1.0, isOff: false, isDark: false)
        // Green/teal channel dominates red and blue across all active tiers in both Light & Dark themes
        XCTAssertGreaterThan(midLight.g, midLight.r)
        XCTAssertGreaterThan(midLight.g, midLight.b)
        XCTAssertGreaterThan(lowLight.g, maxLight.g) // deepens into rich forest jade at max tier in Daylight Ceramic

        let midDark = EffortColorRamp.rgbComponents(at: 0.5, isOff: false, isDark: true)
        let maxDark = EffortColorRamp.rgbComponents(at: 1.0, isOff: false, isDark: true)
        XCTAssertGreaterThan(midDark.g, midDark.r)
        XCTAssertGreaterThan(maxDark.g, midDark.g) // brightens into luminous seafoam jade in Warm Basalt

        // 3. Codex structured Dot-Matrix Halftone intensity & spatial left-to-right density ramp
        XCTAssertEqual(DotMatrixHalftone.intensity(for: 0.0, isOff: true, isMaxTier: false), 0.0)
        XCTAssertEqual(DotMatrixHalftone.intensity(for: 0.35, isOff: false, isMaxTier: false), 0.0)
        let highMatrix = DotMatrixHalftone.intensity(for: 0.75, isOff: false, isMaxTier: false)
        let maxMatrix = DotMatrixHalftone.intensity(for: 1.0, isOff: false, isMaxTier: true)
        XCTAssertGreaterThan(highMatrix, 0.3)
        XCTAssertEqual(maxMatrix, 1.0, accuracy: 0.001)

        let cols = DotMatrixHalftone.activeColumnCount(fillWidth: 260, intensity: 1.0)
        XCTAssertGreaterThan(cols, 40)
        XCTAssertEqual(
            DotMatrixHalftone.cellAlpha(columnIndex: 0, totalColumns: cols, rowIndex: 1, now: 1.0, intensity: 1.0),
            0.0,
            accuracy: 0.0001
        )

        // Verify X-High dot-matrix & stardust particles genuinely animate over time (never static)
        var maxCellDeltaOverTime = 0.0
        for col in (cols / 3)..<cols {
            let a0 = DotMatrixHalftone.cellAlpha(columnIndex: col, totalColumns: cols, rowIndex: 1, now: 0.0, intensity: 1.0)
            let a1 = DotMatrixHalftone.cellAlpha(columnIndex: col, totalColumns: cols, rowIndex: 1, now: 0.35, intensity: 1.0)
            let a2 = DotMatrixHalftone.cellAlpha(columnIndex: col, totalColumns: cols, rowIndex: 1, now: 0.70, intensity: 1.0)
            maxCellDeltaOverTime = max(maxCellDeltaOverTime, abs(a1 - a0), abs(a2 - a1))
        }
        XCTAssertGreaterThan(maxCellDeltaOverTime, 0.30, "X-High dot-matrix cells must actively ripple and twinkle across frames")

        let moteT0 = DotMatrixHalftone.moteState(index: 2, count: 16, fillWidth: 260, trackHeight: 26, now: 0.1, intensity: 1.0)
        let moteT1 = DotMatrixHalftone.moteState(index: 2, count: 16, fillWidth: 260, trackHeight: 26, now: 0.4, intensity: 1.0)
        XCTAssertNotNil(moteT0)
        XCTAssertNotNil(moteT1)
        XCTAssertNotEqual(Double(moteT0?.x ?? 0), Double(moteT1?.x ?? 0), accuracy: 1.5, "Stardust motes must continuously stream across the X-High bar")

        // Discrete stop snapping across 5 tiers
        XCTAssertEqual(CodexEffortSlider.tierIndex(for: 0.0, count: 5), 0)
        XCTAssertEqual(CodexEffortSlider.tierIndex(for: 0.51, count: 5), 2)
        XCTAssertEqual(CodexEffortSlider.tierIndex(for: 0.98, count: 5), 4)

        // 4. Compact short-and-wide Codex Effort Card + Model Selector & Composer popover verification
        let state = AppState()
        state.activeModelLabel = "gemini-helium"
        state.modelGroups = AppState.decodeModelCatalogGroups([[
            "profile_id": "g1",
            "name": "Google Gemini",
            "provider": "gemini",
            "endpoint": "https://generativelanguage.googleapis.com",
            "host": "generativelanguage.googleapis.com",
            "is_active_profile": true,
            "active_model": "gemini-helium",
            "live_loaded": true,
            "models": [
                [
                    "id": "gemini-helium",
                    "label": "gemini-helium",
                    "vision": true,
                    "reasoning": true,
                    "tools": true,
                    "active": true,
                    "supported_efforts": ["minimal", "low", "medium", "high", "xhigh"],
                ],
            ],
        ]])
        state.syncEffortState(efforts: ["minimal", "low", "medium", "high", "xhigh"], preferredEffort: nil)
        XCTAssertEqual(state.activeEffort, "medium")

        state.toggleComposerPopover(.modelEffort)
        XCTAssertTrue(state.showModelPicker)
        XCTAssertEqual(state.activeComposerPopover, .modelEffort)
        state.toggleComposerPopover(.approvalPolicy)
        XCTAssertFalse(state.showModelPicker)
        XCTAssertEqual(state.activeComposerPopover, .approvalPolicy)
        state.dismissComposerPopovers()
        XCTAssertNil(state.activeComposerPopover)

        let popoverHost = NSHostingView(
            rootView: ModelPickerPopover()
                .environmentObject(state)
        )
        popoverHost.layoutSubtreeIfNeeded()
        XCTAssertEqual(popoverHost.fittingSize.width, 292, accuracy: 2.0)
        XCTAssertEqual(popoverHost.fittingSize.height, 118, accuracy: 2.0)

        // Still renders compact Effort Card (greyed-out Default · No reasoning) when supported_efforts is []
        state.syncEffortState(efforts: [], preferredEffort: nil)
        let nonReasoningHost = NSHostingView(
            rootView: ModelPickerPopover()
                .environmentObject(state)
        )
        nonReasoningHost.layoutSubtreeIfNeeded()
        XCTAssertEqual(nonReasoningHost.fittingSize.width, 292, accuracy: 2.0)
        XCTAssertEqual(nonReasoningHost.fittingSize.height, 118, accuracy: 2.0)
    }

    @MainActor
    func testPopoverHitTrackerRetainsExpandedViewWhenTransitioningBranches() {
        let win = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 600, height: 500),
            styleMask: [.titled],
            backing: .buffered,
            defer: false
        )
        let root = NSView(frame: NSRect(x: 0, y: 0, width: 600, height: 500))
        win.contentView = root

        let tracker = ComposerPopoverHitTracker()
        let compactView = NSView(frame: NSRect(x: 200, y: 40, width: 292, height: 118))
        let expandedView = NSView(frame: NSRect(x: 160, y: 40, width: 332, height: 324))
        root.addSubview(compactView)
        tracker.register(compactView, for: "popover")

        // Simulate transitioning from compact Effort Card -> expanded Select Model card:
        // expandedView mounts, compactView fires one last updateNSView before detaching from window.
        root.addSubview(expandedView)
        tracker.register(expandedView, for: "popover")
        tracker.register(compactView, for: "popover")
        compactView.removeFromSuperview()

        // Clicking a provider row near the top of the 332x324 card (y = 260) MUST remain inside "popover"!
        XCTAssertTrue(tracker.contains(windowPoint: NSPoint(x: 260, y: 260), for: "popover"))
        // Clicking outside in the composer TextField (y = 20) MUST register as outside so it dismisses cleanly.
        XCTAssertFalse(tracker.contains(windowPoint: NSPoint(x: 260, y: 20), for: "popover"))
    }

    @MainActor
    func testSettingsDefaultsToGeneralAndFreshStartupChatState() async {
        let state = AppState()
        // Default Settings state & openSettings() must land on General, never Apps & Privacy
        XCTAssertEqual(state.settingsInitialTab, .general)
        state.openSettings(tab: .accounts)
        XCTAssertEqual(state.settingsInitialTab, .accounts)
        state.showSettings = false
        state.openSettings()
        XCTAssertEqual(state.settingsInitialTab, .general)
        XCTAssertTrue(state.showSettings)

        state.showSettings = false
        await state.executeSlashCommand("/settings")
        XCTAssertEqual(state.settingsInitialTab, .general)
        XCTAssertTrue(state.showSettings)

        // Fresh launch state starts in an empty New Chat greeting (nil activeSession, zero messages)
        XCTAssertNil(state.activeSession)
        XCTAssertTrue(state.messages.isEmpty)
    }

    @MainActor
    func testStreamingIsolationAcrossChatsAndBackgroundTurnCompletion() async {
        let state = AppState()
        let chatA = SessionItem(
            id: "chat-a",
            cwd: "/tmp",
            workspaceRoot: nil,
            title: "Refactor auth",
            model: "gemini-helium",
            provider: "gemini",
            updatedAt: "2026-12-25T00:00:00Z"
        )
        let chatB = SessionItem(
            id: "chat-b",
            cwd: "/tmp",
            workspaceRoot: nil,
            title: "Quick question",
            model: "gemini-helium",
            provider: "gemini",
            updatedAt: "2026-12-25T00:01:00Z"
        )

        // 1. Start streaming in Chat A
        let promptA = [ChatMessage(id: "m1", role: "user", content: "Audit login", toolSteps: [], errorBanner: nil)]
        state.switchActiveSessionLocallyForTesting(chatA, messages: promptA)
        state.beginTurnLocallyForTesting(sessionID: chatA.id, snapshotMessages: promptA)
        XCTAssertTrue(state.isStreaming)
        XCTAssertTrue(state.streamingSessionIDs.contains("chat-a"))

        // 2. Switch to Chat B while Chat A is still running -> Chat B MUST NOT show loading/thinking!
        let historyB = [ChatMessage(id: "b1", role: "user", content: "Hello", toolSteps: [], errorBanner: nil)]
        state.switchActiveSessionLocallyForTesting(chatB, messages: historyB)
        XCTAssertFalse(state.isStreaming, "Chat B must not inherit Chat A's loading/streaming state")
        XCTAssertEqual(state.streamingAssistantText, "")
        XCTAssertTrue(state.liveTools.isEmpty)
        XCTAssertNil(state.pendingApproval)
        XCTAssertTrue(state.streamingSessionIDs.contains("chat-a"), "Chat A should remain marked active in sidebar")

        // 3. Background stream deltas, tool activity, and approval arrive for Chat A while viewing Chat B
        state.processNotification([
            "kind": "tool_requested",
            "session_id": "chat-a",
            "tool_use_id": "t1",
            "tool_name": "Read",
            "arguments": "{}",
        ])
        state.processNotification([
            "kind": "text_delta",
            "session_id": "chat-a",
            "delta": "Inspecting auth flow...",
        ])
        state.processNotification([
            "kind": "permission_requested",
            "session_id": "chat-a",
            "request_id": "req-1",
            "approval": ["toolName": "Bash", "reason": "Execute Bash: cargo test"],
        ])
        XCTAssertFalse(state.isStreaming, "Background deltas for Chat A must never flip Chat B into streaming")
        XCTAssertEqual(state.streamingAssistantText, "")
        XCTAssertNil(state.pendingApproval, "Chat A's approval dock must not pop up inside Chat B")
        XCTAssertTrue(state.approvalSessionIDs.contains("chat-a"))

        // 4. Opening a fresh New Chat also stays completely idle while Chat A works in background
        await state.createStandaloneChat()
        XCTAssertNil(state.activeSession)
        XCTAssertFalse(state.isStreaming)

        // 5. Switching back to Chat A mid-stream restores all accumulated live progress & approval!
        state.switchActiveSessionLocallyForTesting(chatA)
        XCTAssertTrue(state.isStreaming)
        XCTAssertEqual(state.streamingAssistantText, "Inspecting auth flow...")
        XCTAssertEqual(state.liveTools.count, 1)
        XCTAssertEqual(state.pendingApproval?.id, "req-1")

        // 6. Switch back to Chat B and let Chat A finish in background -> clears sidebar spinner cleanly
        state.switchActiveSessionLocallyForTesting(chatB, messages: historyB)
        XCTAssertFalse(state.isStreaming)
        state.processNotification([
            "kind": "turn_completed",
            "session_id": "chat-a",
        ])
        XCTAssertFalse(state.streamingSessionIDs.contains("chat-a"))
        XCTAssertFalse(state.approvalSessionIDs.contains("chat-a"))
        XCTAssertEqual(state.activeSession?.id, "chat-b", "Background completion must not yank focus away from Chat B")
    }

    @MainActor
    func testSettingsPersistenceAcrossAppRestartsAndLiveRuntimeInspectionRefresh() {
        let suiteName = "in.himavarasagar.soteria.tests.\(UUID().uuidString)"
        guard let suite = UserDefaults(suiteName: suiteName) else {
            XCTFail("Could not create isolated UserDefaults suite")
            return
        }
        defer { suite.removePersistentDomain(forName: suiteName) }

        // 1. Configure every persisted setting on first launch
        let firstLaunch = AppState(defaults: suite)
        XCTAssertEqual(firstLaunch.appearance, .auto)
        XCTAssertEqual(firstLaunch.themePreset, .obsidianGlass)
        XCTAssertTrue(firstLaunch.isSidebarVisible)
        XCTAssertEqual(firstLaunch.permissionMode, .allowBasic)
        XCTAssertFalse(firstLaunch.sendOnCommandEnter)
        XCTAssertTrue(firstLaunch.defaultPreferBackground)
        XCTAssertTrue(firstLaunch.preferBackgroundControl)

        firstLaunch.appearance = .dark
        firstLaunch.themePreset = .warmPaper
        firstLaunch.isSidebarVisible = false
        firstLaunch.permissionMode = .fullAccess
        firstLaunch.sendOnCommandEnter = true
        firstLaunch.defaultPreferBackground = false
        firstLaunch.expandedProjectRoots = ["/Users/test/ProjectA", "/Users/test/ProjectB"]
        XCTAssertFalse(firstLaunch.preferBackgroundControl)

        // 2. Simulate quitting & restarting Soteria -> ALL settings must restore identically!
        let secondLaunch = AppState(defaults: suite)
        XCTAssertEqual(secondLaunch.appearance, .dark, "App theme must persist across restarts")
        XCTAssertEqual(secondLaunch.themePreset, .warmPaper, "Theme preset must persist across restarts")
        XCTAssertFalse(secondLaunch.isSidebarVisible, "Sidebar visibility must persist across restarts")
        XCTAssertEqual(secondLaunch.permissionMode, .fullAccess, "Permission mode must persist across restarts")
        XCTAssertTrue(secondLaunch.sendOnCommandEnter, "Send shortcut must persist across restarts")
        XCTAssertFalse(secondLaunch.defaultPreferBackground, "Default control mode must persist across restarts")
        XCTAssertFalse(secondLaunch.preferBackgroundControl, "Active control mode must initialize from persisted defaultPreferBackground")
        XCTAssertEqual(secondLaunch.expandedProjectRoots, ["/Users/test/ProjectA", "/Users/test/ProjectB"])

        // 3. Inline Runtime Readiness chat card updates live when runtime inspection refreshes
        let blockedSnap = RuntimeInspectionSnapshotModel.decode(from: [
            "readiness": "BLOCKED",
            "summary": "Blocked until Accessibility is granted.",
            "permissions": [
                ["id": "accessibility", "name": "Accessibility", "status": "missing", "explanation": "Needed for AX", "settingsTarget": "accessibility"],
            ],
            "capabilities": [],
            "recommendations": [],
            "technicalDetails": [],
        ])!
        secondLaunch.messages = [
            ChatMessage(
                id: "rt-1",
                role: "assistant",
                content: "",
                toolSteps: [],
                runtimeInspection: blockedSnap,
                errorBanner: nil
            ),
        ]
        let readySnap = RuntimeInspectionSnapshotModel.decode(from: [
            "readiness": "READY",
            "summary": "Ready for use.",
            "permissions": [
                ["id": "accessibility", "name": "Accessibility", "status": "granted", "explanation": "Needed for AX"],
            ],
            "capabilities": [],
            "recommendations": [],
            "technicalDetails": [],
        ])!
        secondLaunch.applyRuntimeInspectionSnapshot(readySnap)
        XCTAssertEqual(secondLaunch.runtimeInspection?.readiness, "READY")
        XCTAssertEqual(secondLaunch.messages.first?.runtimeInspection?.readiness, "READY")
        XCTAssertEqual(secondLaunch.messages.first?.runtimeInspection?.permissions.first?.status, "granted")
    }

    @MainActor
    func testComputerUseModelsDecodeEncodeRoleRankingAndSettingsTab() async {
        // 1. Decode & round-trip encode ComputerUseSnapshotModel
        let rawPayload: [String: Any] = [
            "config": [
                "worker": [
                    "profileId": "gem-1",
                    "providerKind": "gemini",
                    "endpoint": "https://generativelanguage.googleapis.com",
                    "model": "gemini-4-hydrogen",
                ],
                "grounding": [
                    "profileId": "nv-1",
                    "providerKind": "nvidia-nim",
                    "endpoint": "https://integrate.api.nvidia.com/v1",
                    "model": "ByteDance-Seed/UI-TARS-1.5-7B",
                ],
                "groundingWidth": 1440,
                "groundingHeight": 900,
                "coordinateConvention": "normalized1000",
                "maxSteps": 20,
                "maxTrajectoryLength": 3,
                "enableReflection": true,
                "enableCodeAgent": false,
                "qualification": [
                    "status": "qualified",
                    "workerLatencyMs": 420,
                    "groundingLatencyMs": 610,
                    "groundingAccuracyPx": 8.4,
                    "detectedConvention": "normalized1000",
                    "notes": ["All checks passed"],
                ],
            ],
            "effective_worker": [
                "provider": "Gemini",
                "provider_kind": "gemini",
                "model": "gemini-4-hydrogen",
                "inherited": false,
                "vision": true,
                "tools": true,
            ],
            "effective_grounding": [
                "provider": "NVIDIA",
                "provider_kind": "nvidia-nim",
                "model": "ByteDance-Seed/UI-TARS-1.5-7B",
                "inherited": false,
                "vision": true,
                "tools": false,
            ],
            "host": [
                "screen_recording": "granted",
                "accessibility": "granted",
                "logical_display": "1710x1112",
                "tesseract_ocr": true,
                "native_hid": true,
            ],
            "report_lines": ["Worker PASSED in 420 ms", "Grounding PASSED in 610 ms"],
        ]

        let snap = ComputerUseSnapshotModel.decode(rawPayload)
        XCTAssertEqual(snap.config.worker?.profileID, "gem-1")
        XCTAssertEqual(snap.config.worker?.model, "gemini-4-hydrogen")
        XCTAssertEqual(snap.config.grounding?.model, "ByteDance-Seed/UI-TARS-1.5-7B")
        XCTAssertEqual(snap.config.coordinateConvention, .normalized1000)
        XCTAssertEqual(snap.config.groundingWidth, 1440)
        XCTAssertEqual(snap.config.groundingHeight, 900)
        XCTAssertEqual(snap.config.maxSteps, 20)
        XCTAssertEqual(snap.config.maxTrajectoryLength, 3)
        XCTAssertTrue(snap.config.enableReflection)
        XCTAssertFalse(snap.config.enableCodeAgent)
        XCTAssertEqual(snap.config.qualification?.status, "qualified")
        XCTAssertEqual(snap.config.qualification?.workerLatencyMs, 420)
        XCTAssertEqual(snap.config.qualification?.groundingAccuracyPx, 8.4)
        XCTAssertEqual(snap.effectiveWorker?.vision, true)
        XCTAssertEqual(snap.host?.logicalDisplay, "1710x1112")
        XCTAssertEqual(snap.reportLines.count, 2)

        let encoded = snap.config.encode()
        let redecoded = ComputerUseConfigModel.decode(encoded)
        XCTAssertEqual(redecoded.worker, snap.config.worker)
        XCTAssertEqual(redecoded.grounding, snap.config.grounding)
        XCTAssertEqual(redecoded.coordinateConvention, .normalized1000)
        XCTAssertEqual(redecoded.maxSteps, 20)
        XCTAssertEqual(redecoded.maxTrajectoryLength, 3)
        XCTAssertFalse(redecoded.enableCodeAgent)

        // 2. Role suitability ranking prioritizes GUI grounders & vision+tools models over text-only
        let group = ModelCatalogGroup(
            profileID: "nv-1",
            name: "NVIDIA",
            provider: "nvidia-nim",
            endpoint: "https://integrate.api.nvidia.com/v1",
            host: "integrate.api.nvidia.com",
            isActiveProfile: true,
            activeModel: "deepseek-ai/deepseek-v4.1-flash",
            liveLoaded: true,
            error: nil,
            models: [
                ModelCatalogItem(id: "deepseek-ai/deepseek-v4.1-flash", label: "deepseek-v4.1-flash", vision: false, reasoning: true, tools: true, active: true),
                ModelCatalogItem(id: "nvidia/nemotron-3.5-super-vl-120b-a12b", label: "nemotron-3.5-super-vl", vision: true, reasoning: true, tools: true, active: false),
                ModelCatalogItem(id: "ByteDance-Seed/UI-TARS-1.5-7B", label: "UI-TARS-1.5-7B", vision: true, reasoning: false, tools: false, active: false),
            ]
        )
        let workerRanked = ComputerUseModelClassifier.rankedModels(in: group, for: .worker)
        XCTAssertEqual(workerRanked.first?.id, "nvidia/nemotron-3.5-super-vl-120b-a12b")
        XCTAssertEqual(workerRanked.last?.id, "deepseek-ai/deepseek-v4.1-flash")

        let grounderRanked = ComputerUseModelClassifier.rankedModels(in: group, for: .grounder)
        XCTAssertEqual(grounderRanked.first?.id, "ByteDance-Seed/UI-TARS-1.5-7B")
        XCTAssertEqual(ComputerUseModelClassifier.classify(grounderRanked[0], for: .grounder), .guiGrounder)

        // 3. /computer-use opens the new Computer Use settings tab directly
        let state = AppState()
        await state.executeSlashCommand("/computer-use")
        XCTAssertTrue(state.showSettings)
        XCTAssertEqual(state.settingsInitialTab, .computerUse)
    }

    @MainActor
    func testEmbeddedBrowserDDGUnwrapSSRFMarkdownExtractionPaginationAndChallengeDetection() async throws {
        // 1. DDG uddg= URL unwrapping
        XCTAssertEqual(
            EmbeddedBrowserEngine.unwrapDuckDuckGoURL("//duckduckgo.com/l/?uddg=https%3A%2F%2Fdeveloper.apple.com%2Fdocumentation%2Fwebkit&rut=abc"),
            "https://developer.apple.com/documentation/webkit"
        )
        XCTAssertEqual(
            EmbeddedBrowserEngine.unwrapDuckDuckGoURL("/l/?uddg=https%3A%2F%2Fdocs.rs%2Ftokio%2Flatest"),
            "https://docs.rs/tokio/latest"
        )
        XCTAssertEqual(
            EmbeddedBrowserEngine.unwrapDuckDuckGoURL("https://example.com/direct"),
            "https://example.com/direct"
        )

        // 2. SSRF URL validation matches ssrf.rs
        for blocked in [
            "http://127.0.0.1:8080/admin",
            "http://localhost/secret",
            "http://169.254.169.254/latest/meta-data/",
            "http://10.0.0.5/",
            "http://100.64.1.2/",
            "http://192.168.1.1/",
            "http://[::1]/",
            "http://[::ffff:127.0.0.1]/",
            "http://user:pass@example.com/",
            "file:///etc/passwd",
        ] {
            let url = try XCTUnwrap(URL(string: blocked))
            if case .success = EmbeddedBrowserEngine.validatePublicHTTPURL(url) {
                XCTFail("Expected SSRF block for \(blocked)")
            }
        }
        let okURL = try XCTUnwrap(URL(string: "https://developer.apple.com/documentation/webkit"))
        if case .failure(let err) = EmbeddedBrowserEngine.validatePublicHTTPURL(okURL) {
            XCTFail("Expected public URL to pass, got \(err)")
        }

        // 3. Challenge detection
        XCTAssertTrue(EmbeddedBrowserEngine.detectChallenge(statusCode: 202, title: "DuckDuckGo", bodyText: "", url: "https://html.duckduckgo.com"))
        XCTAssertTrue(EmbeddedBrowserEngine.detectChallenge(statusCode: 429, title: "Rate limit", bodyText: "", url: "https://search.brave.com"))
        XCTAssertTrue(EmbeddedBrowserEngine.detectChallenge(statusCode: 200, title: "Just a moment...", bodyText: "Verify you are human with cf-turnstile", url: "https://example.com"))
        XCTAssertFalse(EmbeddedBrowserEngine.detectChallenge(statusCode: 200, title: "Swift Documentation", bodyText: "Welcome to Swift concurrency guide.", url: "https://swift.org"))

        // 4. Local HTML fixture with JS-mutated DOM content, <pre><code> preservation, and pagination
        let engine = EmbeddedBrowserEngine(dataStore: .nonPersistent())
        let fixtureHTML = """
        <!doctype html>
        <html>
          <head><title>Hydrated API Docs</title></head>
          <body>
            <nav>Global Nav Should Be Stripped</nav>
            <main>
              <h1>WebKit Guide</h1>
              <p>Initial static documentation paragraph with enough text to qualify main as primary content root for extraction.</p>
              <div id="spa-root">Loading...</div>
              <pre><code class="language-swift">struct Example {
            let value = 42
        }</code></pre>
              <a href="https://developer.apple.com/documentation/webkit">Apple WebKit</a>
            </main>
            <footer>Footer Boilerplate</footer>
            <script>
              setTimeout(() => {
                const el = document.getElementById('spa-root');
                if (el) {
                  el.innerHTML = '<h2>Hydrated Section</h2><p>Dynamic SPA content rendered after mount.</p>';
                }
              }, 80);
            </script>
          </body>
        </html>
        """
        try await engine.loadLocalHTMLForTesting(fixtureHTML)
        let full = try await engine.extractFromLoadedPage(offset: 0, maxChars: 12_000)
        XCTAssertEqual(full.title, "Hydrated API Docs")
        XCTAssertFalse(full.challengeRequired)
        XCTAssertFalse(full.truncated)
        XCTAssertTrue(full.markdown.contains("# WebKit Guide"))
        XCTAssertTrue(full.markdown.contains("Hydrated Section"))
        XCTAssertTrue(full.markdown.contains("Dynamic SPA content rendered after mount."))
        XCTAssertTrue(full.markdown.contains("```swift\nstruct Example {\n    let value = 42\n}\n```"))
        XCTAssertFalse(full.markdown.contains("Global Nav Should Be Stripped"))
        XCTAssertFalse(full.markdown.contains("Footer Boilerplate"))
        XCTAssertTrue(full.links.contains(where: { $0.url == "https://developer.apple.com/documentation/webkit" }))

        // 5. Pagination truncation & offset slicing
        let page1 = try await engine.extractFromLoadedPage(offset: 0, maxChars: 80)
        XCTAssertTrue(page1.truncated)
        XCTAssertEqual(page1.markdown.count, 80)
        XCTAssertEqual(page1.totalChars, full.totalChars)

        let page2 = try await engine.extractFromLoadedPage(offset: 80, maxChars: 12_000)
        XCTAssertFalse(page2.truncated)
        XCTAssertEqual(page1.markdown + page2.markdown, full.markdown)
    }

    @MainActor
    func testPermissionModeAndReasoningEffortPersistAcrossRestartsAndCatalogSync() {
        let suiteName = "in.himavarasagar.soteria.tests.mode-effort.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suiteName)!
        defer { defaults.removePersistentDomain(forName: suiteName) }

        let first = AppState(defaults: defaults)
        first.permissionMode = .fullAccess
        first.activeEffort = "high"

        let restarted = AppState(defaults: defaults)
        XCTAssertEqual(restarted.permissionMode, .fullAccess)
        XCTAssertEqual(restarted.activeEffort, "high")

        // Server returning "default" effort during catalog refresh must NOT overwrite persisted "high".
        restarted.syncEffortState(efforts: ["low", "medium", "high"], preferredEffort: "default")
        XCTAssertEqual(restarted.activeEffort, "high")

        // Explicit non-default effort from server still takes effect.
        restarted.syncEffortState(efforts: ["low", "medium", "high"], preferredEffort: "low")
        XCTAssertEqual(restarted.activeEffort, "low")
    }

    @MainActor
    func testEmbeddedBrowserSubframeAboutBlankDoesNotTriggerSSRFError() async throws {
        let engine = EmbeddedBrowserEngine(dataStore: .nonPersistent())
        let html = """
        <!doctype html>
        <html>
          <head><title>Page With Iframes</title></head>
          <body>
            <main>
              <h1>Main Article</h1>
              <p>Primary documentation text that should extract cleanly even with embedded blank and srcdoc iframes.</p>
              <iframe src="about:blank"></iframe>
              <iframe srcdoc="<p>Nested subframe content</p>"></iframe>
            </main>
          </body>
        </html>
        """
        try await engine.loadLocalHTMLForTesting(html)
        let outcome = try await engine.extractFromLoadedPage(offset: 0, maxChars: 12_000)
        XCTAssertNil(engine.lastError, "Benign about:blank / about:srcdoc subframes must not trigger SSRF error banner")
        XCTAssertEqual(outcome.title, "Page With Iframes")
        XCTAssertTrue(outcome.markdown.contains("# Main Article"))
    }

    @MainActor
    func testDeletedStreamingSessionIgnoresLateEvents() {
        let state = AppState()
        let sessionA = SessionItem(
            id: "sess-del-a",
            cwd: "/tmp",
            workspaceRoot: nil,
            title: "Streaming Chat",
            model: "gemini-4-hydrogen",
            provider: "gemini",
            updatedAt: "2026-12-25T00:00:00Z"
        )
        state.switchActiveSessionLocallyForTesting(sessionA, messages: [])
        state.beginTurnLocallyForTesting(sessionID: sessionA.id)
        XCTAssertTrue(state.isStreaming)

        state.markSessionDeletedLocallyForTesting(sessionA.id)
        XCTAssertFalse(state.isStreaming)

        // Late daemon events for the deleted session must NOT resurrect a ghost stream
        state.processNotification([
            "kind": "text_delta",
            "session_id": sessionA.id,
            "delta": "orphan trailing token",
        ])
        XCTAssertFalse(state.isStreaming)
        XCTAssertTrue(state.streamingAssistantText.isEmpty)

        state.processNotification([
            "kind": "turn_completed",
            "session_id": sessionA.id,
        ])
        XCTAssertFalse(state.isStreaming)
    }

    @MainActor
    func testWingmanStandaloneNonChatOnScreenRepliesPureCursorAndDeletableWorkRecords() async {
        let suiteName = "in.himavarasagar.soteria.tests.wingman.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suiteName)!
        defer { defaults.removePersistentDomain(forName: suiteName) }

        let state = AppState(defaults: defaults)
        defer { state.overlay.hideAll() }

        // 1. Persisted Wingman preferences default cleanly and survive app restarts (zero TTS, single unified mode)
        XCTAssertTrue(state.wingmanShortcutEnabled)
        XCTAssertTrue(state.wingmanPrivacyShieldEnabled)
        XCTAssertFalse(state.wingmanContinuousVoice)
        XCTAssertTrue(state.overlay.enableControlSpaceShortcut)
        XCTAssertTrue(state.wingmanWorkRecords.isEmpty)

        state.wingmanShortcutEnabled = false
        state.wingmanPrivacyShieldEnabled = false
        state.wingmanContinuousVoice = true
        XCTAssertFalse(state.overlay.enableControlSpaceShortcut)
        XCTAssertFalse(state.screenStream.shieldSensitiveWindows)

        let restarted = AppState(defaults: defaults)
        defer { restarted.overlay.hideAll() }
        XCTAssertFalse(restarted.wingmanShortcutEnabled)
        XCTAssertFalse(restarted.wingmanPrivacyShieldEnabled)
        XCTAssertTrue(restarted.wingmanContinuousVoice)
        XCTAssertFalse(restarted.overlay.enableControlSpaceShortcut)

        // 2. Sleek proportional rounded black/white cursor geometry (32x32 pointer-only window, ~20pt core + outer white border)
        XCTAssertEqual(WingmanCursorView.panelSize, CGSize(width: 32, height: 32))
        let pointerPath = WingmanCursorView.makePointerCGPath()
        let bbox = pointerPath.boundingBoxOfPath
        XCTAssertGreaterThan(bbox.width, 15)
        XCTAssertLessThan(bbox.width, 26)
        XCTAssertGreaterThan(bbox.height, 15)
        XCTAssertLessThan(bbox.height, 26)
        let cursorView = WingmanCursorView(frame: NSRect(origin: .zero, size: WingmanCursorView.panelSize))
        XCTAssertTrue(cursorView.subviews.isEmpty, "Cursor must have zero status pills or child subviews")

        // 2b. Analytic 6-lobed scalloped cloud emblem with negative-space rounded pointer cutout
        let cloudRect = CGRect(x: 0, y: 0, width: 48, height: 48)
        let cloudWithCutout = WingmanScallopedCloudShape.makeCloudCGPath(in: cloudRect, includePointerCutout: true)
        let cloudBBox = cloudWithCutout.boundingBoxOfPath
        XCTAssertGreaterThan(cloudBBox.width, 40)
        XCTAssertLessThanOrEqual(cloudBBox.width, 48)
        XCTAssertGreaterThan(cloudBBox.height, 40)
        XCTAssertLessThanOrEqual(cloudBBox.height, 48)
        // Outer contour center is inside solid cloud, while cutout center is flipped by even-odd winding
        XCTAssertFalse(
            cloudWithCutout.contains(CGPoint(x: 24, y: 24), using: .evenOdd, transform: .identity),
            "Center of scalloped cloud glyph must be cut out in negative space for the rounded pointer"
        )
        XCTAssertTrue(
            cloudWithCutout.contains(CGPoint(x: 24, y: 6), using: .evenOdd, transform: .identity),
            "Outer scalloped cloud lobe must be filled under even-odd winding"
        )

        // 3. Entering Wingman activates persistent cursor, upgrades Read-only -> Approve safe, & registers /wingman
        let topSlash = AppState.filterSlashCommands(state.slashCommands, for: "/")
        XCTAssertTrue(topSlash.contains(where: { $0.slash == "/wingman" }))
        XCTAssertEqual(AppState.filterSlashCommands(state.slashCommands, for: "/wi").first?.slash, "/wingman")
        XCTAssertEqual(AppState.filterSlashCommands(state.slashCommands, for: "/copilot").first?.slash, "/wingman")

        state.permissionMode = .readOnly
        state.enterWingman(hideMainWindow: false, presentPanel: false)
        let firstFlowID = state.activeWingmanFlowID
        XCTAssertFalse(firstFlowID.isEmpty, "Entering Wingman must create an isolated standalone flow_id")
        XCTAssertTrue(state.isWingmanActive)
        XCTAssertFalse(state.overlay.showActiveScreenAura, "Wingman must never paint a blue screen border highlight")
        XCTAssertFalse(state.overlay.persistentPresenceEnabled, "Idle cursor must not sit parked next to the top bar")
        XCTAssertEqual(state.permissionMode, .allowBasic, "Wingman must upgrade out of Read-only automatically")

        // Empty text with activeAction must NEVER display a "Thinking…" or "Looking at screen…" bubble
        state.overlay.presentOnScreenReply(
            text: "",
            activeAction: "Looking at screen…",
            isStreaming: true,
            presentWindow: false
        )
        XCTAssertFalse(state.overlay.isOnScreenReplyVisible, "Thinking/status popups must never appear when reply text is empty")

        // 4. Standalone Flow Isolation: Wingman NEVER modifies activeSession, messages, or standaloneChats!
        let existingChat = SessionItem(
            id: "regular-chat-1",
            cwd: "/tmp",
            workspaceRoot: nil,
            title: "My Separate Coding Chat",
            model: "gemini-4-hydrogen",
            provider: "gemini",
            updatedAt: "2026-12-25T12:00:00Z"
        )
        let existingMsg = ChatMessage(
            id: "m-1",
            role: "user",
            content: "Keep this chat untouched",
            toolSteps: [],
            errorBanner: nil
        )
        state.standaloneChats = [existingChat]
        state.switchActiveSessionLocallyForTesting(existingChat, messages: [existingMsg])

        state.beginWingmanTurnLocallyForTesting(instruction: "Open Notes and create a checklist", flowID: firstFlowID)
        XCTAssertTrue(state.isWingmanStreaming)
        XCTAssertFalse(state.isStreaming, "Regular chat streaming state must stay completely separate")
        XCTAssertFalse(state.streamingSessionIDs.contains(AppState.wingmanSessionID))

        // Stale events from an older flow_id are ignored completely
        state.processNotification([
            "kind": "wingman_delta",
            "flow_id": "stale-old-flow-id",
            "delta": "Stale instruction from previous session",
        ])
        XCTAssertEqual(state.wingmanStreamingReply, "")
        XCTAssertFalse(state.overlay.isOnScreenReplyVisible)

        // Streaming text deltas post directly onto the floating on-screen reply overlay
        state.processNotification([
            "kind": "wingman_delta",
            "flow_id": firstFlowID,
            "delta": "Opening **Notes** and creating your checklist…",
        ])
        XCTAssertTrue(state.overlay.isOnScreenReplyVisible)
        XCTAssertEqual(state.overlay.currentOnScreenReplyText, "Opening **Notes** and creating your checklist…")

        state.applyComputerOverlayDetail(
            #"{"event":"annotate","annotation_kind":"circle","x":240,"y":180,"width":88,"height":36,"label":"New Note","duration_ms":6000}"#,
            isActiveLane: true
        )
        XCTAssertEqual(state.overlay.activeAnnotations.count, 1)
        XCTAssertEqual(state.overlay.activeAnnotations.first?.kind, .circle)
        XCTAssertEqual(state.overlay.activeAnnotations.first?.tone, .sky)

        state.processNotification([
            "kind": "wingman_action",
            "flow_id": firstFlowID,
            "tool": "click",
            "summary": "Clicked New Note in Notes",
            "app_used": "Notes",
            "anchor_rect": [268.0, 206.0, 64.0, 28.0],
        ])
        XCTAssertEqual(state.wingmanStatusLine, "Clicked New Note in Notes")

        state.processNotification([
            "kind": "wingman_delta",
            "flow_id": firstFlowID,
            "delta": "\n```soteria-ui\n{\"id\":\"x\"}\n```\nAll set!",
        ])
        state.processNotification([
            "kind": "wingman_done",
            "flow_id": firstFlowID,
            "cancelled": false,
        ])

        // Verify regular chat state was 100% untouched!
        XCTAssertFalse(state.isWingmanStreaming)
        XCTAssertEqual(state.activeSession?.id, existingChat.id)
        XCTAssertEqual(state.messages, [existingMsg], "Wingman must never append messages to chat sessions")
        XCTAssertEqual(state.standaloneChats, [existingChat], "Wingman must never add sessions to standaloneChats")

        // Verify on-screen reply stays posted cleanly (with soteria-ui blocks stripped), anchored to target rect!
        XCTAssertTrue(state.overlay.isOnScreenReplyVisible)
        XCTAssertTrue(state.overlay.currentOnScreenReplyText.contains("All set!"))
        XCTAssertFalse(state.overlay.currentOnScreenReplyText.contains("soteria-ui"))
        XCTAssertEqual(state.overlay.currentReplyAnchorTargetRect, CGRect(x: 268, y: 206, width: 64, height: 28))
        let anchoredOrigin = state.overlay.computeReplyOrigin(
            for: NSSize(width: 420, height: 84),
            anchorTargetQuartzRect: CGRect(x: 90, y: 320, width: 40, height: 40)
        )
        XCTAssertGreaterThan(anchoredOrigin.x, 160, "Left-toolbar target must place pure-white reply bubble to its right with arrow gap")
        XCTAssertEqual(state.overlay.activeAnnotations.count, 1)
        XCTAssertTrue(state.overlay.isSecondCursorAlive)

        // 5. Verify Deletable Standalone Work Record persistence, per-item delete, Clear All, and clean new-session reset
        XCTAssertEqual(state.wingmanWorkRecords.count, 1)
        let rec1 = state.wingmanWorkRecords[0]
        XCTAssertEqual(rec1.instruction, "Open Notes and create a checklist")
        XCTAssertEqual(rec1.appsUsed, ["Notes"])
        XCTAssertEqual(rec1.actions.count, 1)
        XCTAssertTrue(rec1.reply.contains("All set!"))

        // Explicitly resetting on exit rotates wingmanSessionId and clears any previous streaming reply
        state.exitWingman(expandMainWindow: false, resetSession: true)
        XCTAssertEqual(state.activeWingmanFlowID, "")
        state.enterWingman(hideMainWindow: false, presentPanel: false)
        let secondFlowID = state.activeWingmanFlowID
        XCTAssertNotEqual(firstFlowID, secondFlowID)
        XCTAssertEqual(state.wingmanStreamingReply, "")
        XCTAssertFalse(state.overlay.isOnScreenReplyVisible)

        // Second Wingman task in the fresh session
        state.beginWingmanTurnLocallyForTesting(instruction: "Summarize Safari tab", flowID: secondFlowID)
        state.processNotification([
            "kind": "wingman_delta",
            "flow_id": secondFlowID,
            "delta": "This page documents WebKit WKWebView.",
        ])
        state.processNotification([
            "kind": "wingman_done",
            "flow_id": secondFlowID,
            "cancelled": false,
        ])
        XCTAssertEqual(state.wingmanWorkRecords.count, 2)

        // Survives restart
        let afterWorkRestart = AppState(defaults: defaults)
        defer { afterWorkRestart.overlay.hideAll() }
        XCTAssertEqual(afterWorkRestart.wingmanWorkRecords.count, 2)

        // Individual record deletion
        state.deleteWingmanWorkRecord(id: rec1.id)
        XCTAssertEqual(state.wingmanWorkRecords.count, 1)
        XCTAssertEqual(state.wingmanWorkRecords.first?.instruction, "Summarize Safari tab")

        // Clear All deletes every record and dismisses on-screen reply
        state.clearAllWingmanWorkRecords()
        XCTAssertTrue(state.wingmanWorkRecords.isEmpty)
        XCTAssertFalse(state.overlay.isOnScreenReplyVisible)
        let afterClearRestart = AppState(defaults: defaults)
        defer { afterClearRestart.overlay.hideAll() }
        XCTAssertTrue(afterClearRestart.wingmanWorkRecords.isEmpty)

        state.applyComputerOverlayDetail(#"{"event":"clear_annotations"}"#)
        XCTAssertTrue(state.overlay.activeAnnotations.isEmpty)

        // 6. Privacy Redaction Shield classifier & curved Bezier trajectory
        XCTAssertTrue(LiveScreenStreamEngine.isSensitiveWindow(ownerName: "1Password", bundleID: "com.1password.1password", windowTitle: "All Items"))
        XCTAssertTrue(LiveScreenStreamEngine.isSensitiveWindow(ownerName: "Bitwarden", bundleID: nil, windowTitle: "Vault"))
        XCTAssertTrue(LiveScreenStreamEngine.isSensitiveWindow(ownerName: "Keychain Access", bundleID: "com.apple.keychainaccess", windowTitle: "login"))
        XCTAssertTrue(LiveScreenStreamEngine.isSensitiveWindow(ownerName: "SecurityAgent", bundleID: nil, windowTitle: ""))
        XCTAssertTrue(LiveScreenStreamEngine.isSensitiveWindow(ownerName: "Safari", bundleID: "com.apple.Safari", windowTitle: "Enter Master Password"))
        XCTAssertFalse(LiveScreenStreamEngine.isSensitiveWindow(ownerName: "Safari", bundleID: "com.apple.Safari", windowTitle: "Apple Developer Documentation"))
        XCTAssertFalse(LiveScreenStreamEngine.isSensitiveWindow(ownerName: "Soteria", bundleID: "in.himavarasagar.soteria", windowTitle: "API Key Settings"))

        let midArc = CoordinateConverter.quadraticBezier(
            from: CGPoint(x: 0, y: 0),
            control: CGPoint(x: 50, y: 40),
            to: CGPoint(x: 100, y: 0),
            t: 0.5
        )
        XCTAssertEqual(midArc.x, 50, accuracy: 0.01)
        XCTAssertEqual(midArc.y, 20, accuracy: 0.01)

        // 7. Morphing WingmanHUDView (compact 376pt capsule -> auto-expanded capsule -> compact 3D Cloud Orb)
        //    and pure-white headerless WingmanOnScreenReplyCard lay out cleanly in both light and dark modes
        XCTAssertEqual(WingmanHUDView.preferredCapsuleWidth(for: ""), 376, accuracy: 0.5)
        let expandedCapsuleWidth = WingmanHUDView.preferredCapsuleWidth(for: "change the background of the text t")
        XCTAssertGreaterThan(expandedCapsuleWidth, 420)
        XCTAssertLessThanOrEqual(expandedCapsuleWidth, 600)

        state.wingmanCompactOrbMode = false
        state.wingmanDraftPrompt = ""
        for scheme in [ColorScheme.light, ColorScheme.dark] {
            let hudHost = NSHostingView(
                rootView: WingmanHUDView(
                    privacy: state.privacy,
                    overlay: state.overlay,
                    screenStream: state.screenStream
                )
                .environmentObject(state)
                .environment(\.colorScheme, scheme)
            )
            hudHost.layoutSubtreeIfNeeded()
            XCTAssertGreaterThanOrEqual(hudHost.fittingSize.width, 376)
            XCTAssertGreaterThanOrEqual(hudHost.fittingSize.height, 48)

            let replyText = "1. Quick Selection (W) is highlighted in the left toolbar. I'll use it to select the sharp blossoms."
            let expectedBubbleW = WingmanOnScreenReplyCard.preferredBubbleWidth(for: replyText, activeAction: nil)
            let replyHost = NSHostingView(
                rootView: WingmanOnScreenReplyCard(
                    text: replyText,
                    activeAction: nil,
                    isStreaming: false,
                    onCopy: {},
                    onDismiss: {}
                )
                .environment(\.colorScheme, scheme)
            )
            replyHost.layoutSubtreeIfNeeded()
            XCTAssertEqual(replyHost.fittingSize.width, expectedBubbleW, accuracy: 2.0)
            XCTAssertGreaterThan(replyHost.fittingSize.height, 48)
        }

        // Single-icon collapsed circular voice HUD (44x44 circle + tight shadow padding)
        let expandedController = NSHostingController(
            rootView: WingmanHUDView(
                privacy: state.privacy,
                overlay: state.overlay,
                screenStream: state.screenStream
            )
            .environmentObject(state)
        )
        expandedController.sizingOptions = []
        let expandedSize = expandedController.sizeThatFits(in: CGSize(width: 680, height: 640))
        XCTAssertGreaterThanOrEqual(expandedSize.width, 330, "Full Control computer pill must measure >= 330pt even with sizingOptions = []")

        state.wingmanCompactOrbMode = true
        let orbController = NSHostingController(
            rootView: WingmanHUDView(
                privacy: state.privacy,
                overlay: state.overlay,
                screenStream: state.screenStream
            )
            .environmentObject(state)
        )
        orbController.sizingOptions = []
        let orbSize = orbController.sizeThatFits(in: CGSize(width: 680, height: 640))
        XCTAssertLessThanOrEqual(orbSize.width, 90)
        XCTAssertLessThanOrEqual(orbSize.height, 90)
        state.muteAndExpandWingmanBar()
        XCTAssertFalse(state.wingmanCompactOrbMode)

        // LiveScreenStreamEngine RAM cleanup & monotonic frameSequence verification
        state.screenStream.seedFrameForTesting(jpegBase64: "dGVzdA==", summary: "Test display")
        XCTAssertEqual(state.screenStream.latestFrameJPEGBase64, "dGVzdA==")
        XCTAssertGreaterThan(state.screenStream.frameSequence, 0)
        state.screenStream.stopStreaming()
        XCTAssertNil(state.screenStream.latestFrameJPEGBase64)
        XCTAssertNil(state.screenStream.latestCapturedAt)
        XCTAssertEqual(state.screenStream.latestDesktopSummary, "")
        XCTAssertEqual(state.screenStream.frameSequence, 0)

        state.togglePauseOverlay()
        XCTAssertTrue(state.isOverlayPaused)
        XCTAssertTrue(state.overlay.isScreenAuraPaused)
        state.togglePauseOverlay()
        XCTAssertFalse(state.isOverlayPaused)
        XCTAssertFalse(state.overlay.isScreenAuraPaused)

        state.exitWingman(expandMainWindow: false)
        XCTAssertFalse(state.isWingmanActive)
        XCTAssertFalse(state.overlay.wingmanSessionActive)
        XCTAssertFalse(state.overlay.isWingmanPanelVisible)
        XCTAssertFalse(state.overlay.isOnScreenReplyVisible)
        XCTAssertFalse(state.overlay.isSecondCursorAlive)
        XCTAssertFalse(state.overlay.hasAnyLiveWingmanPanel)
        XCTAssertTrue(state.overlay.activeAnnotations.isEmpty)

        // Late in-flight Wingman events or direct reply calls after exitWingman() MUST NOT resurrect any overlay panel.
        state.processNotification([
            "kind": "wingman_delta",
            "flow_id": "stale-flow-id",
            "delta": "Late ghost reply",
        ])
        state.processNotification([
            "kind": "wingman_done",
            "flow_id": "stale-flow-id",
            "reply": "Late ghost reply",
        ])
        state.overlay.presentOnScreenReply(
            text: "Direct late ghost reply",
            isStreaming: false,
            presentWindow: false,
            flowID: "stale-flow-id"
        )
        XCTAssertFalse(state.overlay.isOnScreenReplyVisible)
        XCTAssertEqual(state.overlay.currentOnScreenReplyText, "")
        XCTAssertFalse(state.overlay.hasAnyLiveWingmanPanel)
    }

    @MainActor
    func testResponseTimelineLiveNotificationsAndPersistedReload() {
        let state = AppState()
        let sid = "timeline-test-session"
        state.activeSession = SessionItem(
            id: sid,
            cwd: "/tmp",
            workspaceRoot: "/tmp",
            title: "Timeline Test",
            model: nil,
            provider: nil,
            updatedAt: "2026-12-26T00:00:00Z"
        )

        // 1. Live thought_start -> thought_delta -> thought_end
        state.processNotification([
            "kind": "thought_start",
            "session_id": sid,
            "turn_id": "t1",
            "thought_id": "th-1",
        ])
        state.processNotification([
            "kind": "thought_delta",
            "session_id": sid,
            "turn_id": "t1",
            "thought_id": "th-1",
            "delta": "Inspecting AppState.swift",
        ])
        XCTAssertEqual(state.liveTimeline.count, 1)
        if case .thought(let liveThought) = state.liveTimeline[0] {
            XCTAssertTrue(liveThought.isStreaming)
            XCTAssertEqual(liveThought.text, "Inspecting AppState.swift")
        } else {
            XCTFail("Expected live streaming thought entry")
        }

        state.processNotification([
            "kind": "thought_end",
            "session_id": sid,
            "turn_id": "t1",
            "thought_id": "th-1",
            "duration_ms": 2400,
        ])
        if case .thought(let doneThought) = state.liveTimeline[0] {
            XCTAssertFalse(doneThought.isStreaming)
            XCTAssertEqual(doneThought.durationMs, 2400)
        } else {
            XCTFail("Expected completed thought entry")
        }

        // 2. Enriched tool_requested + tool_completed with kind, summary, diff_stats, duration_ms, detail_output
        state.processNotification([
            "type": "tool_requested",
            "session_id": sid,
            "tool_use_id": "tu-edit-1",
            "tool_name": "Edit",
            "kind": "edit",
            "summary": "Edited AppState.swift",
            "status": "running",
        ])
        state.processNotification([
            "type": "tool_completed",
            "session_id": sid,
            "tool_use_id": "tu-edit-1",
            "is_error": false,
            "kind": "edit",
            "summary": "Edited AppState.swift",
            "status": "done",
            "duration_ms": 145,
            "diff_stats": ["added": 12, "removed": 3],
            "detail_output": "@@ -1,3 +1,12 @@\n+new line",
        ])
        XCTAssertEqual(state.liveTimeline.count, 2)
        if case .action(let editAction) = state.liveTimeline[1] {
            XCTAssertEqual(editAction.kind, .edit)
            XCTAssertEqual(editAction.summary, "Edited AppState.swift")
            XCTAssertEqual(editAction.diffStats, ToolDiffStats(added: 12, removed: 3))
            XCTAssertEqual(editAction.durationMs, 145)
            XCTAssertEqual(editAction.detailOutput, "@@ -1,3 +1,12 @@\n+new line")
            XCTAssertTrue(editAction.completed)
            XCTAssertFalse(editAction.isError)
        } else {
            XCTFail("Expected completed edit action entry")
        }

        // 3. Persisted history reload reconstructs thought + enriched actions cleanly
        let raw: [[String: Any]] = [
            ["id": "u1", "role": "user", "content": "Update AppState"],
            ["id": "th1", "role": "thinking", "content": #"{"text":"Checking timeline models","duration_ms":3100}"#],
            ["id": "tl1", "role": "tool", "content": #"{"tool_use_id":"tu1","tool_name":"Read","kind":"read","summary":"Analyzed AppState.swift #L120-260","duration_ms":42,"is_error":false,"detail_output":"line 120..."}"#],
            ["id": "tl2", "role": "tool", "content": #"{"tool_use_id":"tu2","tool_name":"Edit","kind":"edit","summary":"Edited AppState.swift","duration_ms":110,"diff_stats":{"added":8,"removed":2},"is_error":false,"detail_output":"@@ -10 +10 @@\n+added"}"#],
            ["id": "tl3", "role": "tool", "content": #"{"tool_use_id":"tu3","tool_name":"Bash","kind":"command","summary":"Ran swift test","duration_ms":4200,"is_error":false,"detail_output":"Exit code: 0\nAll tests passed"}"#],
            ["id": "a1", "role": "assistant", "content": "Done!"],
            ["id": "te1", "role": "turn_end", "content": #"{"duration_ms":7500,"error":null,"outcome":"completed"}"#],
        ]
        let decoded = AppState.decodeMessageHistory(raw)
        XCTAssertEqual(decoded.count, 2)
        let assistant = decoded[1]
        XCTAssertEqual(assistant.timeline.count, 4) // 1 thought + 3 actions (> 3 triggers rollup in UI)
        XCTAssertEqual(assistant.durationMs, 7500)
        if case .thought(let t) = assistant.timeline[0] {
            XCTAssertEqual(t.text, "Checking timeline models")
            XCTAssertEqual(t.durationMs, 3100)
            XCTAssertFalse(t.isStreaming)
        } else {
            XCTFail("Expected thought at timeline[0]")
        }
        if case .action(let readAct) = assistant.timeline[1] {
            XCTAssertEqual(readAct.kind, .read)
            XCTAssertEqual(readAct.summary, "Analyzed AppState.swift #L120-260")
        } else {
            XCTFail("Expected read action at timeline[1]")
        }
        if case .action(let editAct) = assistant.timeline[2] {
            XCTAssertEqual(editAct.kind, .edit)
            XCTAssertEqual(editAct.diffStats, ToolDiffStats(added: 8, removed: 2))
        } else {
            XCTFail("Expected edit action at timeline[2]")
        }
        if case .action(let cmdAct) = assistant.timeline[3] {
            XCTAssertEqual(cmdAct.kind, .command)
            XCTAssertEqual(cmdAct.summary, "Ran swift test")
            XCTAssertEqual(cmdAct.durationMs, 4200)
        } else {
            XCTFail("Expected command action at timeline[3]")
        }
    }

    @MainActor
    func testWingmanPointAtReturnsImmediatelyWithoutScreenshotWait() async {
        let overlay = DesktopOverlayEngine()
        let screenStream = LiveScreenStreamEngine()
        let started = Date()
        let result = await WingmanDesktopExecutor.execute(
            params: ["action": "point_at", "x": 420.0, "y": 180.0],
            overlay: overlay,
            screenStream: screenStream,
            presentOverlays: false
        )
        let elapsedMs = Date().timeIntervalSince(started) * 1000.0
        XCTAssertEqual(result["ok"] as? Bool, true)
        XCTAssertNotNil(result["anchor_rect"])
        XCTAssertNil(result["screen_jpeg_base64"], "point_at must skip post-action screenshot capture")
        XCTAssertLessThan(elapsedMs, 150.0, "point_at must return near-instantly")
    }

    func testAppTargetResolverFuzzyMatchingAndUnknownApp() {
        let candidates: [AppCandidate] = [
            AppCandidate(displayName: "Brave Browser", aliases: ["Brave Browser", "brave"]),
            AppCandidate(displayName: "Google Chrome", aliases: ["Google Chrome", "Chrome"]),
            AppCandidate(displayName: "Antigravity", aliases: ["Antigravity", "antigravity"]),
            AppCandidate(displayName: "Visual Studio Code", aliases: ["Visual Studio Code", "VSCode", "Code"]),
            AppCandidate(displayName: "Microsoft Edge", aliases: ["Microsoft Edge", "edgemac"]),
            AppCandidate(displayName: "Arc", aliases: ["Arc", "browser"]),
        ]

        XCTAssertEqual(
            AppTargetResolver.matchBest(query: "Brave", candidates: candidates)?.displayName,
            "Brave Browser"
        )
        XCTAssertEqual(
            AppTargetResolver.matchBest(query: "AntiGravity", candidates: candidates)?.displayName,
            "Antigravity"
        )
        XCTAssertEqual(
            AppTargetResolver.matchBest(query: "Anti Gravity", candidates: candidates)?.displayName,
            "Antigravity"
        )
        XCTAssertEqual(
            AppTargetResolver.matchBest(query: "VS Code", candidates: candidates)?.displayName,
            "Visual Studio Code"
        )
        XCTAssertEqual(
            AppTargetResolver.matchBest(query: "code.app", candidates: candidates)?.displayName,
            "Visual Studio Code"
        )
        XCTAssertNil(
            AppTargetResolver.matchBest(query: "TotallyNonexistentAppXYZ999", candidates: candidates),
            "Genuine unknown app must return nil"
        )
    }

    func testWindowIDOnlyExclusionLeavesMainSoteriaWindowVisible() {
        let registry = WingmanOverlayWindowRegistry()
        let mainSoteriaWindowID: CGWindowID = 1001
        let wingmanPillWindowID: CGWindowID = 2001
        let wingmanReplyWindowID: CGWindowID = 2002
        let wingmanCursorWindowID: CGWindowID = 2003
        let safariWindowID: CGWindowID = 3001

        registry.register(windowID: wingmanPillWindowID)
        registry.register(windowID: wingmanReplyWindowID)
        registry.register(windowID: wingmanCursorWindowID)

        let excluded = registry.excludedWindowIDs()
        XCTAssertTrue(LiveScreenStreamEngine.shouldExcludeWindow(windowID: wingmanPillWindowID, excludedOverlayWindowIDs: excluded))
        XCTAssertTrue(LiveScreenStreamEngine.shouldExcludeWindow(windowID: wingmanReplyWindowID, excludedOverlayWindowIDs: excluded))
        XCTAssertTrue(LiveScreenStreamEngine.shouldExcludeWindow(windowID: wingmanCursorWindowID, excludedOverlayWindowIDs: excluded))
        XCTAssertFalse(
            LiveScreenStreamEngine.shouldExcludeWindow(windowID: mainSoteriaWindowID, excludedOverlayWindowIDs: excluded),
            "Main Soteria coding window must NEVER be excluded"
        )
        XCTAssertFalse(LiveScreenStreamEngine.shouldExcludeWindow(windowID: safariWindowID, excludedOverlayWindowIDs: excluded))

        let visible = LiveScreenStreamEngine.filterVisibleWindowIDs(
            candidateWindowIDs: [mainSoteriaWindowID, wingmanPillWindowID, wingmanReplyWindowID, wingmanCursorWindowID, safariWindowID],
            excludedOverlayWindowIDs: excluded
        )
        XCTAssertEqual(visible, [mainSoteriaWindowID, safariWindowID])

        registry.clear()
        XCTAssertTrue(registry.excludedWindowIDs().isEmpty)
    }

    @MainActor
    func testWingmanPillToOrbVoiceMorphAndEscapeTransitions() {
        let state = AppState()
        // Summoning Wingman always opens as the typing pill (never an always-on resting dot).
        state.enterWingman(hideMainWindow: false, presentPanel: false)
        XCTAssertTrue(state.isWingmanActive)
        XCTAssertFalse(state.wingmanCompactOrbMode, "Wingman should open as typing pill, not orb/dot")
        XCTAssertGreaterThanOrEqual(WingmanHUDView.voiceOrbDiameter, 48)
        XCTAssertLessThanOrEqual(WingmanHUDView.voiceOrbDiameter, 56)

        // Pressing ⌘D / clicking mic morphs the horizontal pill -> compact round voice orb.
        state.toggleWingmanVoiceOrb(startVoiceCapture: false)
        XCTAssertTrue(state.wingmanCompactOrbMode, "⌘D / mic toggle should morph pill into round orb")

        // Pressing ⌘D again (or clicking orb to type) morphs cleanly back into the typing pill.
        state.toggleWingmanVoiceOrb(startVoiceCapture: false)
        XCTAssertFalse(state.wingmanCompactOrbMode, "Second ⌘D should morph orb back into typing pill")

        // Double-Esc within 1.0s while streaming aborts active task WITHOUT closing the overlay.
        var emergencyStops = 0
        var closeCalls = 0
        state.overlay.onEmergencyStop = { emergencyStops += 1 }
        state.overlay.onCloseWingman = { closeCalls += 1 }

        XCTAssertEqual(state.overlay.handleEscapePress(at: 10.0, isTaskStreaming: true), .armedDoubleEscape)
        XCTAssertEqual(emergencyStops, 0)
        XCTAssertEqual(closeCalls, 0)

        XCTAssertEqual(state.overlay.handleEscapePress(at: 10.75, isTaskStreaming: true), .abortActiveTask)
        XCTAssertEqual(emergencyStops, 1)
        XCTAssertEqual(closeCalls, 0, "Double-Esc while streaming must abort task without closing overlay")
        XCTAssertTrue(state.isWingmanActive)

        // Single-Esc when idle dismisses Wingman cleanly leaving nothing on screen.
        XCTAssertEqual(state.overlay.handleEscapePress(at: 12.0, isTaskStreaming: false), .dismissOverlay)
        XCTAssertEqual(closeCalls, 1)

        state.exitWingman(expandMainWindow: false)
        XCTAssertFalse(state.isWingmanActive)
        XCTAssertFalse(state.overlay.hasAnyLiveWingmanPanel)
    }

    func testVoicePermissionEvaluationSeparatesMicrophoneAndSpeechRecognition() {
        // Both authorized -> ready immediately (never re-prompts).
        XCTAssertEqual(
            VoiceDictationManager.evaluatePermissions(micStatus: .authorized, speechStatus: .authorized),
            .ready
        )
        // Mic authorized, Speech missing -> requests Speech only, NEVER blames Microphone.
        XCTAssertEqual(
            VoiceDictationManager.evaluatePermissions(micStatus: .authorized, speechStatus: .notDetermined),
            .requestSpeechRecognition
        )
        if case .blocked(let msg) = VoiceDictationManager.evaluatePermissions(micStatus: .authorized, speechStatus: .denied) {
            XCTAssertTrue(msg.contains("Speech Recognition"))
            XCTAssertFalse(msg.contains("Microphone"), "Missing Speech Recognition must never falsely blame Microphone")
        } else {
            XCTFail("Expected blocked speech recognition outcome")
        }
        // Mic denied -> explicitly blames Microphone.
        if case .blocked(let msg) = VoiceDictationManager.evaluatePermissions(micStatus: .denied, speechStatus: .authorized) {
            XCTAssertTrue(msg.contains("Microphone"))
        } else {
            XCTFail("Expected blocked microphone outcome")
        }
    }

    @MainActor
    func testOnboardingSeedEntriesAndFreshStartResetPreservesProviderCredentials() async {
        let profile = OnboardingProfileInput(
            preferredName: "Sagar",
            role: "Developer",
            workspaceFocuses: ["Code & Repositories", "Terminal & Systems"],
            stackNote: "Rust, Swift, Python"
        )
        let seeded = profile.memorySeedEntries()
        XCTAssertEqual(seeded.count, 4)
        XCTAssertEqual(seeded[0].category, "identity_preferences")
        XCTAssertEqual(seeded[0].fact, "Name: Sagar")
        XCTAssertEqual(seeded[1].fact, "Role: Developer")
        XCTAssertEqual(seeded[2].category, "working_style")
        XCTAssertTrue(seeded[2].fact.contains("Code & Repositories"))
        XCTAssertEqual(seeded[3].category, "environment_tools")
        XCTAssertEqual(seeded[3].fact, "Primary stack & tools: Rust, Swift, Python")

        let suiteName = "soteria.test.freshstart.\(UUID().uuidString)"
        let testDefaults = UserDefaults(suiteName: suiteName)!
        defer { testDefaults.removePersistentDomain(forName: suiteName) }

        let state = AppState(defaults: testDefaults)
        state.hasCompletedOnboarding = true
        state.messages = [
            ChatMessage(id: "m1", role: "user", content: "Old chat", toolSteps: [], errorBanner: nil)
        ]
        state.profiles = [
            ProviderAccountItem(
                id: "p-openai",
                name: "OpenAI",
                provider: "openai",
                endpoint: "https://api.openai.com/v1",
                model: "gpt-4o",
                credentialMode: "keychain",
                hasKey: true,
                active: true
            )
        ]

        await state.resetHistoryAndOnboarding(presentOnboarding: true)

        XCTAssertFalse(state.hasCompletedOnboarding, "Fresh-start reset must clear onboarding flag")
        XCTAssertTrue(state.showOnboarding, "Fresh-start reset should present onboarding")
        XCTAssertTrue(state.messages.isEmpty, "Fresh-start reset must clear chat history")
        XCTAssertEqual(state.profiles.count, 1, "Fresh-start reset must strictly preserve provider credentials")
        XCTAssertEqual(state.profiles.first?.hasKey, true)
    }

    func testAttachmentPipelineClassificationNormalizationPDFAndBinaryRejection() throws {
        let tmpDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("soteria-att-test-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: tmpDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tmpDir) }

        // 1. PNG & TIFF image normalization (TIFF simulates macOS ⌘⌃⇧4 clipboard screenshots)
        let imgSize = NSSize(width: 64, height: 48)
        let sampleImage = NSImage(size: imgSize)
        sampleImage.lockFocus()
        NSColor.systemTeal.setFill()
        NSRect(origin: .zero, size: imgSize).fill()
        sampleImage.unlockFocus()

        let tiffURL = tmpDir.appendingPathComponent("screenshot.tiff")
        try XCTUnwrap(sampleImage.tiffRepresentation).write(to: tiffURL)
        let tiffOutcome = AttachmentPipeline.ingestFile(url: tiffURL)
        guard case .attached(let tiffAtt) = tiffOutcome else {
            return XCTFail("Expected TIFF image to attach, got: \(tiffOutcome)")
        }
        XCTAssertEqual(tiffAtt.kind, .image)
        XCTAssertTrue(tiffAtt.mimeType == "image/png" || tiffAtt.mimeType == "image/jpeg")
        XCTAssertNotNil(tiffAtt.base64Data)
        XCTAssertNotNil(tiffAtt.thumbnailData)

        let clipOutcome = AttachmentPipeline.ingestClipboardImage(sampleImage)
        guard case .attached(let clipAtt) = clipOutcome else {
            return XCTFail("Expected clipboard image to attach, got: \(clipOutcome)")
        }
        XCTAssertTrue(clipAtt.name.hasPrefix("clipboard-image-"))

        // 2. UTF-8 text/code file ingestion
        let swiftURL = tmpDir.appendingPathComponent("Sample.swift")
        try "struct Sample { let x = 42 }\n".write(to: swiftURL, atomically: true, encoding: .utf8)
        let textOutcome = AttachmentPipeline.ingestFile(url: swiftURL)
        guard case .attached(let textAtt) = textOutcome else {
            return XCTFail("Expected Swift source file to attach, got: \(textOutcome)")
        }
        XCTAssertEqual(textAtt.kind, .text)
        XCTAssertEqual(textAtt.mimeType, "text/x-swift")
        XCTAssertTrue(textAtt.textContent?.contains("let x = 42") == true)

        // 3. PDF ingestion via PDFKit
        let pdfURL = tmpDir.appendingPathComponent("report.pdf")
        let pdfData = NSMutableData()
        var mediaBox = CGRect(x: 0, y: 0, width: 300, height: 200)
        if let consumer = CGDataConsumer(data: pdfData as CFMutableData),
           let ctx = CGContext(consumer: consumer, mediaBox: &mediaBox, nil)
        {
            ctx.beginPDFPage(nil)
            let attrStr = NSAttributedString(
                string: "Soteria PDF Verification Text",
                attributes: [.font: NSFont.systemFont(ofSize: 14)]
            )
            let line = CTLineCreateWithAttributedString(attrStr)
            ctx.textPosition = CGPoint(x: 24, y: 120)
            CTLineDraw(line, ctx)
            ctx.endPDFPage()
            ctx.closePDF()
        }
        try (pdfData as Data).write(to: pdfURL)
        let pdfOutcome = AttachmentPipeline.ingestFile(url: pdfURL)
        guard case .attached(let pdfAtt) = pdfOutcome else {
            return XCTFail("Expected PDF to attach, got: \(pdfOutcome)")
        }
        XCTAssertEqual(pdfAtt.kind, .pdf)
        XCTAssertEqual(pdfAtt.mimeType, "application/pdf")
        XCTAssertNotNil(pdfAtt.base64Data)
        XCTAssertTrue(pdfAtt.textContent?.contains("Soteria PDF Verification Text") == true)

        // 4. Unsupported binary rejection
        let dmgURL = tmpDir.appendingPathComponent("Installer.dmg")
        try Data([0x00, 0x01, 0x02, 0x03]).write(to: dmgURL)
        let dmgOutcome = AttachmentPipeline.ingestFile(url: dmgURL)
        XCTAssertEqual(dmgOutcome, .unsupported(message: "Unsupported file type: .dmg"))
    }

    func testComposerSendGuardBlocksImagesOnNonVisionModelAndUnblocksOnSwitchOrRemoval() {
        let imageAtt = PendingAttachment(
            kind: .image,
            name: "diagram.png",
            mimeType: "image/png",
            sizeBytes: 1024,
            base64Data: "iVBORw0KGgo="
        )
        let textAtt = PendingAttachment(
            kind: .text,
            name: "notes.md",
            mimeType: "text/markdown",
            sizeBytes: 256,
            textContent: "# Notes"
        )

        // Non-vision model with image staged -> Send blocked + calm inline banner
        let blocked = AttachmentPipeline.composerSendGuard(
            draftText: "Explain this",
            attachments: [imageAtt],
            activeModelSupportsVision: false,
            activeModelName: "llama3.2"
        )
        XCTAssertFalse(blocked.canSend)
        XCTAssertEqual(blocked.visionBlockedBanner, "llama3.2 doesn't support image input")

        // Switching to a vision-capable model immediately unblocks Send
        let unblockedVision = AttachmentPipeline.composerSendGuard(
            draftText: "Explain this",
            attachments: [imageAtt],
            activeModelSupportsVision: true,
            activeModelName: "gemini-2.5-flash"
        )
        XCTAssertTrue(unblockedVision.canSend)
        XCTAssertNil(unblockedVision.visionBlockedBanner)

        // Removing images (leaving only text attachment) allows Send on non-vision model
        let textOnlyAllowed = AttachmentPipeline.composerSendGuard(
            draftText: "",
            attachments: [textAtt],
            activeModelSupportsVision: false,
            activeModelName: "llama3.2"
        )
        XCTAssertTrue(textOnlyAllowed.canSend)
        XCTAssertNil(textOnlyAllowed.visionBlockedBanner)
    }

    func testResponseSpeechManagerStripsMarkdownForNaturalSpokenOutput() {
        let md = """
        ## Summary
        Here is **bold** text and [a link](https://example.com) with `inlineCode`.

        ```swift
        let hidden = 123
        ```
        - First item
        """
        let spoken = ResponseSpeechManager.plainSpokenText(from: md)
        XCTAssertTrue(spoken.contains("Summary"))
        XCTAssertTrue(spoken.contains("Here is bold text and a link with inlineCode."))
        XCTAssertTrue(spoken.contains("First item"))
        XCTAssertFalse(spoken.contains("https://example.com"))
        XCTAssertFalse(spoken.contains("let hidden = 123"))
        XCTAssertFalse(spoken.contains("**"))
    }

    @MainActor
    func testWingmanListeningFirstOrbWhenAuthorizedVsTypingPillFallback() {
        let state = AppState()

        // Both Microphone & Speech authorized -> opens immediately in listening-first orb.
        state.enterWingman(
            hideMainWindow: false,
            presentPanel: false,
            micStatusOverride: .authorized,
            speechStatusOverride: .authorized
        )
        XCTAssertTrue(state.isWingmanActive)
        XCTAssertTrue(state.wingmanCompactOrbMode)
        XCTAssertEqual(state.wingmanTaskPhase, .listening)
        XCTAssertNil(state.wingmanErrorMessage)
        state.exitWingman(expandMainWindow: false)

        // Mic not determined -> silently falls back to typing pill with zero error/nagging.
        state.enterWingman(
            hideMainWindow: false,
            presentPanel: false,
            micStatusOverride: .notDetermined,
            speechStatusOverride: .authorized
        )
        XCTAssertTrue(state.isWingmanActive)
        XCTAssertFalse(state.wingmanCompactOrbMode)
        XCTAssertEqual(state.wingmanTaskPhase, .idle)
        XCTAssertNil(state.wingmanErrorMessage)
        state.exitWingman(expandMainWindow: false)

        // Speech denied -> silently falls back to typing pill with zero false mic error.
        state.enterWingman(
            hideMainWindow: false,
            presentPanel: false,
            micStatusOverride: .authorized,
            speechStatusOverride: .denied
        )
        XCTAssertTrue(state.isWingmanActive)
        XCTAssertFalse(state.wingmanCompactOrbMode)
        XCTAssertNil(state.wingmanErrorMessage)
        state.exitWingman(expandMainWindow: false)
    }

    @MainActor
    func testWingmanCommandDTogglesOrbAndTypingPillWithoutTerminatingSession() {
        let state = AppState()
        state.enterWingman(
            hideMainWindow: false,
            presentPanel: false,
            micStatusOverride: .authorized,
            speechStatusOverride: .authorized
        )
        let originalFlowID = state.activeWingmanFlowID
        XCTAssertFalse(originalFlowID.isEmpty)
        XCTAssertTrue(state.wingmanCompactOrbMode)

        // Simulate an active running task via status tick
        state.processNotification([
            "kind": "wingman_status_tick",
            "flow_id": originalFlowID,
            "state": [
                "goal": "Open Brave and check docs",
                "phase": "running",
                "current_step_label": "Opening Brave…",
                "completed_steps": ["Focused desktop"],
            ],
        ])
        XCTAssertTrue(state.isWingmanStreaming)
        XCTAssertEqual(state.wingmanTaskPhase, .running)

        // Pressing ⌘D morphs orb -> typing pill WITHOUT terminating session or task
        state.toggleWingmanVoiceOrb(startVoiceCapture: false)
        XCTAssertFalse(state.wingmanCompactOrbMode)
        XCTAssertTrue(state.isWingmanActive)
        XCTAssertEqual(state.activeWingmanFlowID, originalFlowID)
        XCTAssertTrue(state.isWingmanStreaming)
        XCTAssertEqual(state.wingmanTaskPhase, .running)

        // Pressing ⌘D again morphs typing pill -> orb within the exact same session
        state.toggleWingmanVoiceOrb(startVoiceCapture: false)
        XCTAssertTrue(state.wingmanCompactOrbMode)
        XCTAssertEqual(state.activeWingmanFlowID, originalFlowID)
        XCTAssertTrue(state.isWingmanStreaming)

        state.exitWingman(expandMainWindow: false)
    }

    @MainActor
    func testWingmanContinuousVADEndpointingEchoGatingAndFullDuplexLifecycle() {
        // 1. Short deterministic interrupt phrases endpoint faster (~300ms) than normal utterances (~600ms),
        // and standalone backchannel fillers are filtered out.
        XCTAssertTrue(VoiceDictationManager.isShortInterruptPhrase("stop"))
        XCTAssertTrue(VoiceDictationManager.isShortInterruptPhrase("Hold on."))
        XCTAssertTrue(VoiceDictationManager.isShortInterruptPhrase("resume"))
        XCTAssertFalse(VoiceDictationManager.isShortInterruptPhrase("open Brave and search"))
        for filler in ["yeah", "yes", "ok", "okay", "uh", "um", "hmm", "nice", "cool", "alright", "right", "Okay."] {
            XCTAssertTrue(VoiceDictationManager.isBackchannelFiller(filler), "\(filler) should be filtered as backchannel")
        }
        XCTAssertFalse(VoiceDictationManager.isBackchannelFiller("use Brave instead"))
        XCTAssertEqual(
            VoiceDictationManager.silenceEndpointDuration(for: "stop", defaultSeconds: 0.42),
            0.28,
            accuracy: 0.001
        )
        XCTAssertEqual(
            VoiceDictationManager.silenceEndpointDuration(for: "open Brave instead", defaultSeconds: 0.42),
            0.42,
            accuracy: 0.001
        )

        // 2. Echo suppression gates low-energy audio during local TTS, but allows loud user barge-in
        XCTAssertTrue(VoiceDictationManager.shouldGateVoiceEnergy(rms: 0.03, isSpeakingTTS: true))
        XCTAssertFalse(VoiceDictationManager.shouldGateVoiceEnergy(rms: 0.14, isSpeakingTTS: true))
        XCTAssertFalse(VoiceDictationManager.shouldGateVoiceEnergy(rms: 0.03, isSpeakingTTS: false))

        // 3. Full-duplex lifecycle transitions: idle -> running -> paused -> running -> dismiss cleanup
        let state = AppState()
        state.enterWingman(
            hideMainWindow: false,
            presentPanel: false,
            micStatusOverride: .authorized,
            speechStatusOverride: .authorized
        )
        let fid = state.activeWingmanFlowID
        XCTAssertEqual(state.wingmanTaskPhase, .listening)

        state.processNotification([
            "kind": "wingman_status_tick",
            "flow_id": fid,
            "state": ["goal": "Export PDF", "phase": "running", "current_step_label": "Opening menu…"],
        ])
        XCTAssertEqual(state.wingmanTaskPhase, .running)
        XCTAssertEqual(state.wingmanCurrentStepLabel, "Opening menu…")
        XCTAssertFalse(state.showWingmanStatusCard, "status card must stay hidden until user explicitly asks")

        state.processNotification([
            "kind": "wingman_status_tick",
            "flow_id": fid,
            "state": ["goal": "Export PDF", "phase": "paused", "current_step_label": "Paused"],
        ])
        XCTAssertEqual(state.wingmanTaskPhase, .paused)
        XCTAssertTrue(state.isOverlayPaused)

        state.processNotification([
            "kind": "wingman_status_report",
            "flow_id": fid,
            "summary": "Paused on Export PDF",
            "state": ["goal": "Export PDF", "phase": "paused", "current_step_label": "Paused"],
        ])
        XCTAssertTrue(state.showWingmanStatusCard)

        state.processNotification([
            "kind": "wingman_steer_ack",
            "flow_id": fid,
            "text": "use Brave instead",
            "ack": "Got it — adjusting…",
        ])

        state.processNotification([
            "kind": "wingman_status_tick",
            "flow_id": fid,
            "state": ["goal": "Export PDF", "phase": "running", "current_step_label": "Resuming…"],
        ])
        XCTAssertEqual(state.wingmanTaskPhase, .running)
        XCTAssertFalse(state.isOverlayPaused)

        // Clean teardown on dismiss leaves nothing active on screen
        state.exitWingman(expandMainWindow: false)
        XCTAssertFalse(state.isWingmanActive)
        XCTAssertEqual(state.wingmanTaskPhase, .idle)
        XCTAssertFalse(state.showWingmanStatusCard)
        XCTAssertFalse(state.isDictating)
    }

    func testNormalizedDisplayCoordinateConversionHandlesNotchRetinaAndOffsets() {
        // MacBook Pro 14" logical CGDisplayBounds (1512x982, includes notch/menu bar at y=0..38;
        // 2x Retina pixels are 3024x1964, and VLM receives 1280px downscaled JPEG — canonical
        // normalized 0..1000 coordinates map strictly to logical CGDisplayBounds with zero drift).
        let mbpBounds = CGRect(x: 0, y: 0, width: 1512, height: 982)
        let topLeft = LiveScreenStreamEngine.normalizedToDisplayPoint(nx: 0, ny: 0, displayBounds: mbpBounds)
        XCTAssertEqual(topLeft.x, 0, accuracy: 0.01)
        XCTAssertEqual(topLeft.y, 0, accuracy: 0.01)

        let center = LiveScreenStreamEngine.normalizedToDisplayPoint(nx: 500, ny: 500, displayBounds: mbpBounds)
        XCTAssertEqual(center.x, 756, accuracy: 0.01)
        XCTAssertEqual(center.y, 491, accuracy: 0.01)

        // Menu bar / notch region (ny = 20 -> y ~ 19.64pt, strictly anchored to CGDisplayBounds top)
        let menuBar = LiveScreenStreamEngine.normalizedToDisplayPoint(nx: 250, ny: 20, displayBounds: mbpBounds)
        XCTAssertEqual(menuBar.x, 378, accuracy: 0.01)
        XCTAssertEqual(menuBar.y, 19.64, accuracy: 0.01)

        // Secondary display with non-zero CGDisplayBounds origin
        let externalBounds = CGRect(x: 1512, y: -120, width: 2560, height: 1440)
        let extPt = LiveScreenStreamEngine.normalizedToDisplayPoint(nx: 500, ny: 250, displayBounds: externalBounds)
        XCTAssertEqual(extPt.x, 2792, accuracy: 0.01)
        XCTAssertEqual(extPt.y, 240, accuracy: 0.01)

        // Exact round-trip displayPointToNormalized
        let rt = LiveScreenStreamEngine.displayPointToNormalized(extPt, displayBounds: externalBounds)
        XCTAssertEqual(rt.nx, 500)
        XCTAssertEqual(rt.ny, 250)
    }

    @MainActor
    func testWingmanKeepsSingleContinuousSessionAcrossSummonsAndStreamsReplyDelta() {
        let state = AppState()
        state.enterWingman(
            hideMainWindow: false,
            presentPanel: false,
            micStatusOverride: .authorized,
            speechStatusOverride: .authorized
        )
        let sessionID = state.wingmanSessionId
        XCTAssertFalse(sessionID.isEmpty)

        // Toggle ⌘D to typing pill and back to orb — session ID stays identical
        state.toggleWingmanVoiceOrb(startVoiceCapture: false)
        XCTAssertEqual(state.wingmanSessionId, sessionID)
        state.toggleWingmanVoiceOrb(startVoiceCapture: false)
        XCTAssertEqual(state.wingmanSessionId, sessionID)

        // Dismiss and re-summon Wingman — continuous live session ID is preserved
        state.exitWingman(expandMainWindow: false)
        state.enterWingman(
            hideMainWindow: false,
            presentPanel: false,
            micStatusOverride: .authorized,
            speechStatusOverride: .authorized
        )
        XCTAssertEqual(state.wingmanSessionId, sessionID)

        // Stream incremental wingman.reply_delta tokens into the HUD reply bubble
        state.processNotification([
            "kind": "wingman.reply_delta",
            "flow_id": sessionID,
            "delta": "Opened ",
        ])
        XCTAssertEqual(state.wingmanStreamingReply, "Opened ")
        XCTAssertEqual(state.overlay.currentOnScreenReplyText, "Opened")

        state.processNotification([
            "kind": "wingman.reply_delta",
            "flow_id": sessionID,
            "delta": "Chrome.",
        ])
        XCTAssertEqual(state.wingmanStreamingReply, "Opened Chrome.")
        XCTAssertEqual(state.overlay.currentOnScreenReplyText, "Opened Chrome.")

        // Conversational fast-path classification
        XCTAssertTrue(AppState.isConversationalWingmanPrompt("what did you just do?"))
        XCTAssertTrue(AppState.isConversationalWingmanPrompt("Thanks!"))
        XCTAssertFalse(AppState.isConversationalWingmanPrompt("click the Chrome icon in the Dock"))

        // Explicit reset rotates wingmanSessionId
        state.resetWingmanSession()
        XCTAssertNotEqual(state.wingmanSessionId, sessionID)

        state.exitWingman(expandMainWindow: false, resetSession: true)
    }

    func testDisplayCoordinateMapperAllModesAndNegativeOriginSecondaryDisplay() {
        let primary = CGRect(x: 0, y: 0, width: 1512, height: 982)
        let secondaryNeg = CGRect(x: -1920, y: -120, width: 1920, height: 1080)
        let provider: (CGDirectDisplayID) -> CGRect = { id in
            id == 2 ? secondaryNeg : primary
        }

        // 1. Primary normalized 0..1000
        let pNorm = DisplayCoordinateMapper.toQuartzPoint(
            .normalized(nx: 500, ny: 500, displayID: 1),
            boundsProvider: provider
        )
        XCTAssertEqual(pNorm.x, 756, accuracy: 0.01)
        XCTAssertEqual(pNorm.y, 491, accuracy: 0.01)

        // 2. Negative-origin secondary display normalized 0..1000 + out-of-range clamp
        let sNorm = DisplayCoordinateMapper.toQuartzPoint(
            .normalized(nx: 500, ny: 250, displayID: 2),
            boundsProvider: provider
        )
        XCTAssertEqual(sNorm.x, -960, accuracy: 0.01)
        XCTAssertEqual(sNorm.y, 150, accuracy: 0.01)

        let sClamped = DisplayCoordinateMapper.toQuartzPoint(
            .normalized(nx: -50, ny: 1200, displayID: 2),
            boundsProvider: provider
        )
        XCTAssertEqual(sClamped.x, -1920, accuracy: 0.01)
        XCTAssertEqual(sClamped.y, 960, accuracy: 0.01)

        // 3. Retina 2x imagePixels -> logical display points
        let rPx = DisplayCoordinateMapper.toQuartzPoint(
            .imagePixels(px: 1512, py: 982, imageSize: CGSize(width: 3024, height: 1964), displayID: 1),
            boundsProvider: provider
        )
        XCTAssertEqual(rPx.x, 756, accuracy: 0.01)
        XCTAssertEqual(rPx.y, 491, accuracy: 0.01)

        // 4. Window-relative clamping
        let winBounds = CGRect(x: 200, y: 150, width: 800, height: 600)
        let wPt = DisplayCoordinateMapper.toQuartzPoint(
            .windowRelative(wx: 120, wy: 40, windowBounds: winBounds),
            boundsProvider: provider
        )
        XCTAssertEqual(wPt.x, 320, accuracy: 0.01)
        XCTAssertEqual(wPt.y, 190, accuracy: 0.01)
        let wClamped = DisplayCoordinateMapper.toQuartzPoint(
            .windowRelative(wx: 9999, wy: -20, windowBounds: winBounds),
            boundsProvider: provider
        )
        XCTAssertEqual(wClamped.x, 1000, accuracy: 0.01)
        XCTAssertEqual(wClamped.y, 150, accuracy: 0.01)
    }

    func testClickPhysicsDoubleClickStateAndMidClickCancelEmitsSafetyMouseUp() {
        // 1. Multi-click sequence sets clickState 1, 2 and matching eventNumber per pair
        let seq = ClickPhysics.buildClickSequence(at: CGPoint(x: 100, y: 200), button: .left, clicks: 2, startingEventNumber: 10)
        XCTAssertEqual(seq.count, 4)
        XCTAssertEqual(seq[0].eventType, .leftMouseDown)
        XCTAssertEqual(seq[0].clickState, 1)
        XCTAssertEqual(seq[0].eventNumber, 10)
        XCTAssertEqual(seq[1].eventType, .leftMouseUp)
        XCTAssertEqual(seq[1].clickState, 1)
        XCTAssertEqual(seq[1].eventNumber, 10)
        XCTAssertEqual(seq[2].eventType, .leftMouseDown)
        XCTAssertEqual(seq[2].clickState, 2)
        XCTAssertEqual(seq[2].eventNumber, 11)
        XCTAssertEqual(seq[3].eventType, .leftMouseUp)
        XCTAssertEqual(seq[3].clickState, 2)
        XCTAssertEqual(seq[3].eventNumber, 11)

        // 2. Mid-click cancellation after mouseDown MUST guarantee a safety mouseUp
        var emitted: [ClickPhysics.ClickEventSpec] = []
        var cancelled = false
        let completed = ClickPhysics.performClick(
            at: CGPoint(x: 300, y: 400),
            from: CGPoint(x: 300, y: 400),
            button: .left,
            clicks: 1,
            isCancelled: { cancelled },
            postEvent: { spec in
                emitted.append(spec)
                if spec.eventType == .leftMouseDown {
                    // Simulate user hitting stop/Esc while button is held down!
                    cancelled = true
                }
            },
            sleepFn: { _ in !cancelled }
        )
        XCTAssertFalse(completed)
        XCTAssertEqual(emitted.filter { $0.eventType == .leftMouseDown }.count, 1)
        XCTAssertEqual(emitted.filter { $0.eventType == .leftMouseUp }.count, 1, "safety mouseUp must fire on mid-click cancel")
        XCTAssertEqual(emitted.last?.eventType, .leftMouseUp)
    }

    @MainActor
    func testOverlayClickGuardTogglesIgnoresMouseEventsAndRestoresOnThrow() {
        let primaryHeight: CGFloat = 1000
        let win = NSWindow(
            contentRect: NSRect(x: 100, y: 400, width: 200, height: 100), // Quartz y = 500..600
            styleMask: .borderless,
            backing: .buffered,
            defer: false
        )
        win.ignoresMouseEvents = false
        win.orderFrontRegardless()
        defer { win.orderOut(nil) }

        enum TestAbort: Error { case cancelled }
        var observedDuringClick: Bool?
        do {
            try OverlayClickGuard.withPassThrough(
                at: CGPoint(x: 150, y: 550),
                overlayWindows: [win],
                primaryHeight: primaryHeight
            ) {
                observedDuringClick = win.ignoresMouseEvents
                throw TestAbort.cancelled
            }
        } catch {}

        XCTAssertEqual(observedDuringClick, true, "overlapping overlay must pass clicks through")
        XCTAssertFalse(win.ignoresMouseEvents, "ignoresMouseEvents must be restored in defer even on throw")
    }

    func testZeroLetterboxStreamSizeAXSnappingAndEasedCursorGlide() {
        // 1. Zero-letterbox stream dimensions match display aspect ratio within 1px
        for bounds in [
            CGRect(x: 0, y: 0, width: 1512, height: 982),
            CGRect(x: 0, y: 0, width: 2560, height: 1440),
            CGRect(x: 0, y: 0, width: 3440, height: 1440),
        ] {
            let size = DisplayCoordinateMapper.zeroLetterboxStreamSize(for: bounds, maxWidth: 1280)
            let expectedRatio = bounds.width / bounds.height
            let actualHeight = CGFloat(size.width) / expectedRatio
            XCTAssertEqual(CGFloat(size.height), actualHeight, accuracy: 1.0)
            XCTAssertLessThanOrEqual(size.width, 1280)
        }

        // 2. AX snapping pulls slightly off-center click to small interactive element center
        let smallBtn = CGRect(x: 100, y: 200, width: 120, height: 40)
        let snapped = AXElementSnapper.resolveSnapTarget(
            rawPoint: CGPoint(x: 108, y: 204),
            role: "AXButton",
            frame: smallBtn
        )
        XCTAssertEqual(snapped.x, 160, accuracy: 0.01)
        XCTAssertEqual(snapped.y, 220, accuracy: 0.01)

        // Refuses to snap to oversized containers (> 240×120pt)
        let hugeContainer = CGRect(x: 0, y: 0, width: 800, height: 600)
        let rawInHuge = CGPoint(x: 112, y: 245)
        let unsnapped = AXElementSnapper.resolveSnapTarget(
            rawPoint: rawInHuge,
            role: "AXButton",
            frame: hugeContainer
        )
        XCTAssertEqual(unsnapped, rawInHuge)

        // Refuses to snap to non-interactive roles
        let unsnappedGroup = AXElementSnapper.resolveSnapTarget(
            rawPoint: CGPoint(x: 108, y: 204),
            role: "AXGroup",
            frame: smallBtn
        )
        XCTAssertEqual(unsnappedGroup.x, 108, accuracy: 0.01)

        // 3. Eased cursor glide interpolates smoothly from start -> exact target and aborts cleanly
        let start = CGPoint(x: 100, y: 100)
        let target = CGPoint(x: 400, y: 250)
        let path = ClickPhysics.glidePoints(from: start, to: target, steps: 6)
        XCTAssertEqual(path.count, 6)
        XCTAssertEqual(path.last?.x ?? -1, target.x, accuracy: 0.001)
        XCTAssertEqual(path.last?.y ?? -1, target.y, accuracy: 0.001)
        XCTAssertGreaterThan(path[0].x, start.x)
        XCTAssertLessThan(path[0].x, target.x)

        // Skip interpolation when already within 8pt
        XCTAssertEqual(ClickPhysics.glidePoints(from: CGPoint(x: 100, y: 100), to: CGPoint(x: 104, y: 103)).count, 1)

        // Abort mid-glide prevents mouseDown from ever firing
        var glideEvents: [ClickPhysics.ClickEventSpec] = []
        var moves = 0
        let finished = ClickPhysics.performClick(
            at: target,
            from: start,
            isCancelled: { moves >= 2 },
            postEvent: { spec in
                glideEvents.append(spec)
                if spec.eventType == .mouseMoved { moves += 1 }
            },
            sleepFn: { _ in moves < 2 }
        )
        XCTAssertFalse(finished)
        XCTAssertEqual(glideEvents.filter { $0.eventType == .leftMouseDown }.count, 0)
    }

    @MainActor
    func testSecureChainWalksAncestorsFailsClosedConditionalLastClickCancelUnicodeAndMultiDisplay() {
        // 1. Secure field check fails closed when AX is untrusted
        XCTAssertTrue(
            WingmanDesktopExecutor.resolveSecureChain(
                axTrusted: false,
                rolesAndSubroles: [("AXButton", "")]
            )
        )
        // Walks parent chain to detect secure ancestor container
        XCTAssertTrue(
            WingmanDesktopExecutor.resolveSecureChain(
                axTrusted: true,
                rolesAndSubroles: [
                    ("AXImage", ""),
                    ("AXGroup", ""),
                    ("AXTextField", kAXSecureTextFieldSubrole as String),
                ]
            )
        )
        XCTAssertFalse(
            WingmanDesktopExecutor.resolveSecureChain(
                axTrusted: true,
                rolesAndSubroles: [("AXButton", ""), ("AXGroup", "")]
            )
        )

        // 2. recordLastClick is skipped when performClick fails/cancels
        let stream = LiveScreenStreamEngine()
        XCTAssertNil(stream.lastClickNormalized)
        let failed = WingmanDesktopExecutor.performClickAndRecord(
            at: CGPoint(x: 400, y: 300),
            screenStream: stream,
            perform: { false }
        )
        XCTAssertFalse(failed)
        XCTAssertNil(stream.lastClickNormalized, "failed/cancelled click must NOT update lastClickNormalized")
        let succeeded = WingmanDesktopExecutor.performClickAndRecord(
            at: CGPoint(x: 400, y: 300),
            screenStream: stream,
            perform: { true }
        )
        XCTAssertTrue(succeeded)
        XCTAssertNotNil(stream.lastClickNormalized)

        // 3. postUnicodeTextHID aborts cleanly mid-string on cancellation
        var chunksEmitted = 0
        let longText = String(repeating: "hello world ", count: 20)
        let typedAll = WingmanDesktopExecutor.postUnicodeTextHID(
            longText,
            multilineUsesShiftReturn: false,
            isCancelled: { chunksEmitted >= 2 },
            emitChunk: { _ in chunksEmitted += 1 }
        )
        XCTAssertFalse(typedAll)
        XCTAssertEqual(chunksEmitted, 2, "must abort immediately after cancel without emitting remaining chunks")

        // 4. Multi-display CoordinateConverter uses target display height rather than hardcoded primary
        let displays = [
            CGRect(x: 0, y: 0, width: 1512, height: 982),
            CGRect(x: 1512, y: 0, width: 2560, height: 1440),
        ]
        XCTAssertEqual(
            CoordinateConverter.primaryDisplayHeight(forDisplayContaining: CGPoint(x: 2000, y: 500), displays: displays),
            1440,
            accuracy: 0.01
        )
        XCTAssertEqual(
            CoordinateConverter.primaryDisplayHeight(forDisplayContaining: CGPoint(x: 200, y: 500), displays: displays),
            982,
            accuracy: 0.01
        )
    }

    @MainActor
    func testTypingDisarmsDictationAndEnforcesTypedOverVoicePrecedence() {
        let state = AppState()
        state.enterWingman(
            hideMainWindow: false,
            presentPanel: false,
            micStatusOverride: .authorized,
            speechStatusOverride: .authorized
        )

        // Simulate active dictation inside Wingman orb
        state.isDictating = true
        state.wingmanTaskPhase = .listening

        // Toggling ⌘D from orb -> typing pill MUST disarm mic immediately
        state.toggleWingmanVoiceOrb(startVoiceCapture: false)
        XCTAssertFalse(state.wingmanCompactOrbMode)
        XCTAssertFalse(state.isDictating)
        XCTAssertNotEqual(state.wingmanTaskPhase, .listening)

        // Editing draft text while dictation flag is set MUST disarm dictation
        state.isDictating = true
        state.wingmanDraftPrompt = "open Notes"
        state.notifyUserEditedWingmanDraft()
        XCTAssertFalse(state.isDictating)

        // Chat composer editing MUST also disarm dictation
        state.isDictating = true
        state.draftPrompt = "explain this function"
        state.notifyUserEditedChatDraft()
        XCTAssertFalse(state.isDictating)

        // Pressing Enter in Wingman with typed text MUST synchronously:
        // 1) capture submitted prompt into wingmanTaskGoal / active instruction
        // 2) flip running/thinking state immediately BEFORE awaiting IPC
        // 3) mark lastWingmanTurnWasTyped = true (so wingman_done never hijacks back to mic)
        // 4) clear the draft box only after capturing
        state.isDictating = true
        state.wingmanDraftPrompt = "check my calendar"
        let wTask = state.submitWingmanDraftFromUI()
        XCTAssertNotNil(wTask)
        XCTAssertFalse(state.isDictating)
        XCTAssertTrue(state.isWingmanStreaming)
        XCTAssertEqual(state.wingmanTaskPhase, .running)
        XCTAssertEqual(state.wingmanTaskGoal, "check my calendar")
        XCTAssertEqual(state.wingmanCurrentStepLabel, "Thinking…")
        XCTAssertEqual(state.wingmanDraftPrompt, "")
        XCTAssertTrue(state.lastWingmanTurnWasTyped)
        wTask?.cancel()

        // Pressing Enter in Chat composer MUST synchronously append optimistic user bubble,
        // flip isStreaming = true, and clear draftPrompt BEFORE awaiting session creation / IPC
        state.draftPrompt = "refactor click handler"
        state.isDictating = true
        let cTask = state.submitChatDraftFromUI()
        XCTAssertNotNil(cTask)
        XCTAssertFalse(state.isDictating)
        XCTAssertTrue(state.isStreaming)
        XCTAssertEqual(state.draftPrompt, "")
        XCTAssertEqual(state.messages.last?.role, "user")
        XCTAssertEqual(state.messages.last?.content, "refactor click handler")
        cTask?.cancel()

        state.exitWingman(expandMainWindow: false, resetSession: true)
    }

    func testGeneratedImageExtractorFindsMarkdownToolResultAndDeduplicatesPaths() {
        let home = FileManager.default.homeDirectoryForCurrentUser.path
        let absPath = "\(home)/.soteria/generated/11111111-2222-3333-4444-555555555555.png"
        let toolPath = "\(home)/.soteria/generated/aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee.png"
        let text = """
        Here is your image:
        ![Generated image](file://\(absPath))
        Also saved at ~/.soteria/generated/11111111-2222-3333-4444-555555555555.png
        And ignore /tmp/not-generated/foo.png
        """
        let toolStep = ToolActivity(
            id: "t1",
            name: "generate_image",
            summary: "Generated image",
            completed: true,
            isError: false,
            detailOutput: "{\"ok\":true,\"path\":\"\(toolPath)\"}"
        )
        let extracted = GeneratedImageExtractor.extractPaths(
            from: text,
            toolSteps: [toolStep],
            timeline: [.action(toolStep)]
        )
        XCTAssertEqual(extracted, [absPath, toolPath])
        XCTAssertTrue(GeneratedImageExtractor.extractPaths(from: "No images here /tmp/a.png").isEmpty)

        // Active image generation detection drives the Gemini-style loading placeholder card
        let inFlight = ToolActivity(
            id: "t2",
            name: "generate_image",
            summary: "Generating image",
            completed: false,
            isError: false
        )
        XCTAssertTrue(GeneratedImageExtractor.hasActiveImageGeneration(in: [.action(inFlight)]))
        XCTAssertFalse(GeneratedImageExtractor.hasActiveImageGeneration(in: [.action(toolStep)]))
        XCTAssertFalse(GeneratedImageExtractor.hasActiveImageGeneration(in: []))

        // Dynamic aspect ratio extraction from active generate_image tool call arguments
        let wide = ToolActivity(
            id: "w1",
            name: "generate_image",
            summary: "Generating image",
            completed: false,
            isError: false,
            detailOutput: "{\"prompt\":\"mountains\",\"ratio\":\"16:9\"}"
        )
        XCTAssertEqual(GeneratedImageExtractor.activeImageAspectRatio(in: [.action(wide)]), 16.0 / 9.0, accuracy: 0.001)

        let tall = ToolActivity(
            id: "t3",
            name: "generate_image",
            summary: "Generating image",
            completed: false,
            isError: false,
            detailOutput: "{\"prompt\":\"phone wallpaper\",\"ratio\":\"9:16\"}"
        )
        XCTAssertEqual(GeneratedImageExtractor.activeImageAspectRatio(in: [.action(tall)]), 9.0 / 16.0, accuracy: 0.001)

        let sized = ToolActivity(
            id: "s1",
            name: "generate_image",
            summary: "Generating image",
            completed: false,
            isError: false,
            detailOutput: "{\"prompt\":\"banner\",\"size\":\"1024x576\"}"
        )
        XCTAssertEqual(GeneratedImageExtractor.activeImageAspectRatio(in: [.action(sized)]), 1024.0 / 576.0, accuracy: 0.001)

        // Clamping extreme ratios and default fallback when unspecified
        let ultraWide = ToolActivity(
            id: "u1",
            name: "generate_image",
            summary: "Generating image",
            completed: false,
            isError: false,
            detailOutput: "{\"ratio\":\"5:1\"}"
        )
        XCTAssertEqual(GeneratedImageExtractor.activeImageAspectRatio(in: [.action(ultraWide)]), 21.0 / 9.0, accuracy: 0.001)
        XCTAssertEqual(GeneratedImageExtractor.activeImageAspectRatio(in: [.action(inFlight)]), 4.0 / 3.0, accuracy: 0.001)
    }

    @MainActor
    func testEnsureStandardEditMenuInstallsCopyPasteCutSelectAllWithoutDuplicates() {
        let menuBar = NSMenu()
        let appItem = NSMenuItem()
        appItem.submenu = NSMenu(title: "Soteria")
        menuBar.addItem(appItem)

        AppDelegate.ensureStandardEditMenu(in: menuBar)
        // Calling twice must be idempotent
        AppDelegate.ensureStandardEditMenu(in: menuBar)

        let editMenu = menuBar.items.first { $0.title == "Edit" }?.submenu
        XCTAssertNotNil(editMenu)
        let actions = editMenu?.items.compactMap(\.action) ?? []
        XCTAssertTrue(actions.contains(#selector(NSText.cut(_:))))
        XCTAssertTrue(actions.contains(#selector(NSText.copy(_:))))
        XCTAssertTrue(actions.contains(#selector(NSText.paste(_:))))
        XCTAssertTrue(actions.contains(#selector(NSText.selectAll(_:))))
        XCTAssertEqual(actions.filter { $0 == #selector(NSText.paste(_:)) }.count, 1)
    }

    func testLocalImageModelSlugRoundTripsModelAndQuantize() {
        let snap = ImageGenSnapshot()
        let slug = snap.localModelSlug(model: "mflux-community/z-image-turbo-mflux-q4", quantize: 4)
        let entry = LocalImageModelStatus(slug: slug, status: "downloading", path: "/tmp/\(slug)")
        let parsed = entry.parsedModelAndQuantize
        XCTAssertEqual(parsed.model, "mflux-community/z-image-turbo-mflux-q4")
        XCTAssertEqual(parsed.quantize, 4)

        let simple = LocalImageModelStatus(slug: "schnell-q8", status: "ready", path: "/tmp/schnell-q8")
        XCTAssertEqual(simple.parsedModelAndQuantize.model, "schnell")
        XCTAssertEqual(simple.parsedModelAndQuantize.quantize, 8)

        let hf = LocalImageModelStatus(
            slug: "hf__mflux-community__z-image-turbo-mflux-q4",
            status: "ready",
            path: "/Users/test/.cache/huggingface/hub/models--mflux-community--z-image-turbo-mflux-q4/snapshots/rev",
            modelID: "mflux-community/z-image-turbo-mflux-q4",
            sizeBytes: 5_900_000_000,
            source: "hf_cache"
        )
        XCTAssertEqual(hf.parsedModelAndQuantize.model, "mflux-community/z-image-turbo-mflux-q4")
        XCTAssertNotNil(hf.formattedSize)
        let snapWithHF = ImageGenSnapshot(localModels: [hf])
        XCTAssertEqual(
            snapWithHF.localModelStatus(model: "mflux-community/z-image-turbo-mflux-q4", quantize: 4)?.source,
            "hf_cache"
        )
    }

    func testTranscriptParserExtractsLocalAndRemoteMarkdownImages() {
        let md = """
        Here are the photos:

        ![Royal Enfield Hunter 350 Side View](https://upload.wikimedia.org/wikipedia/commons/a/ab/Royal_Enfield_(Hunter_350).jpg)
        ![Rear Angle](https://upload.wikimedia.org/wikipedia/commons/b/bc/Hunter_350_rear.jpg "Rear view")

        ![Local Render](/Users/test/.soteria/generated/abc.png)

        Check this inline ![Badge](https://example.org/badge.png) right here.
        """
        let segments = TranscriptParser.parse(markdown: md)
        let imageSegments = segments.compactMap { seg -> [MarkdownImageItem]? in
            if case .images(_, let items) = seg { return items }
            return nil
        }
        XCTAssertEqual(imageSegments.count, 3)

        // Consecutive remote Wikimedia images grouped into a single strip (balanced parens preserved)
        XCTAssertEqual(imageSegments[0].count, 2)
        XCTAssertEqual(imageSegments[0][0].alt, "Royal Enfield Hunter 350 Side View")
        XCTAssertEqual(
            imageSegments[0][0].url,
            "https://upload.wikimedia.org/wikipedia/commons/a/ab/Royal_Enfield_(Hunter_350).jpg"
        )
        XCTAssertTrue(imageSegments[0][0].isRemoteHTTPS)
        XCTAssertEqual(imageSegments[0][1].alt, "Rear Angle")
        XCTAssertEqual(imageSegments[0][1].url, "https://upload.wikimedia.org/wikipedia/commons/b/bc/Hunter_350_rear.jpg")

        // Local file Markdown image parsed into .images (not stripped to bare alt text)
        XCTAssertEqual(imageSegments[1].count, 1)
        XCTAssertEqual(imageSegments[1][0].alt, "Local Render")
        XCTAssertEqual(imageSegments[1][0].url, "/Users/test/.soteria/generated/abc.png")
        XCTAssertTrue(imageSegments[1][0].isLocalFile)

        // Inline remote image split out cleanly between surrounding prose paragraphs
        XCTAssertEqual(imageSegments[2].count, 1)
        XCTAssertEqual(imageSegments[2][0].url, "https://example.org/badge.png")
        XCTAssertTrue(imageSegments[2][0].isRemoteHTTPS)

        let paragraphTexts = segments.compactMap { seg -> String? in
            if case .paragraph(_, let text) = seg { return text }
            return nil
        }
        XCTAssertTrue(paragraphTexts.contains("Here are the photos:"))
        XCTAssertTrue(paragraphTexts.contains("Check this inline"))
        XCTAssertTrue(paragraphTexts.contains("right here."))
        XCTAssertFalse(paragraphTexts.contains(where: { $0.contains("Hunter 350 Side View") }))
    }

    func testTranscriptParserHandlesInteractiveChartStreamingAndClosedValidation() {
        // 1. Valid closed soteria-ui chart block parses cleanly into .visual(.chart)
        let validChart = """
        ```soteria-ui
        {"protocol_version":"1.0","id":"ch1","component":"chart","props":{"title":"Quarterly Latency","chart_type":"line","x_key":"q","y_label":"ms","series":[{"key":"p50","label":"P50"},{"key":"p95","label":"P95"}],"data":[{"q":"Q1","p50":120,"p95":280},{"q":"Q2","p50":95,"p95":210}]}}
        ```
        """
        let closedSegs = TranscriptParser.parse(markdown: validChart)
        XCTAssertEqual(closedSegs.count, 1)
        guard case .visual(_, let block) = closedSegs[0],
              case .chart(let title, let chartType, let series, let points, let yLabel, _) = block.kind else {
            return XCTFail("Expected validated chart visual block, got \(closedSegs)")
        }
        XCTAssertEqual(title, "Quarterly Latency")
        XCTAssertEqual(chartType, "line")
        XCTAssertEqual(series.count, 2)
        XCTAssertEqual(points.count, 4)
        XCTAssertEqual(yLabel, "ms")

        // 2. Unclosed streaming soteria-ui fence emits .visualLoading (never leaks raw JSON as .code)
        let streamingChart = """
        ```soteria-ui
        {"protocol_version":"1.0","id":"ch1","component":"chart","props":{"title":"Partial
        """
        let streamSegs = TranscriptParser.parse(markdown: streamingChart)
        XCTAssertEqual(streamSegs.count, 1)
        guard case .visualLoading = streamSegs[0] else {
            return XCTFail("Expected .visualLoading during streaming, got \(streamSegs)")
        }

        // 3. Closed malformed soteria-ui fence emits .fallback (never leaks raw JSON as .code)
        let brokenChart = """
        ```soteria-ui
        {not valid json}
        ```
        """
        let brokenSegs = TranscriptParser.parse(markdown: brokenChart)
        XCTAssertEqual(brokenSegs.count, 1)
        guard case .fallback = brokenSegs[0] else {
            return XCTFail("Expected .fallback for invalid closed payload, got \(brokenSegs)")
        }
    }

    func testSelectControlDefaultFallbackResolvesResiliently() {
        let options = ["Underdamped", "Critically Damped", "Overdamped"]
        let block = VisualBlock.decode(from: [
            "protocol_version": "1.0",
            "id": "ctrl_damping",
            "component": "control",
            "props": [
                "control_type": "select",
                "label": "Damping Mode",
                "action": "select_option",
                "value": "unknown_preset",
                "options": options,
            ],
        ])
        switch VisualBlockValidator.validate(block) {
        case .success(let valid):
            guard case .control(_, _, _, let payload, let opts, _, _, _, _) = valid.kind else {
                return XCTFail("Expected .control component")
            }
            XCTAssertEqual(opts, options)
            XCTAssertEqual(payload, "Underdamped")
        case .failure(let err):
            XCTFail("Expected resilient fallback instead of unsupported error: \(err.reason)")
        }

        // Case-insensitive & separator-normalized matches resolve to the canonical option string
        XCTAssertEqual(
            VisualBlockValidator.resolveSelectDefault("critically_damped", in: options),
            "Critically Damped"
        )
        XCTAssertEqual(
            VisualBlockValidator.resolveSelectDefault("overdamped", in: options),
            "Overdamped"
        )
    }

    func testNumericXAxisDetectionForLineCharts() {
        let numericPts = [
            ChartPointData(id: 0, xLabel: "0", series: "x(t)", value: 1.0),
            ChartPointData(id: 1, xLabel: "0.25", series: "x(t)", value: 0.72),
            ChartPointData(id: 2, xLabel: "0.5", series: "x(t)", value: 0.41),
        ]
        let parsed = VisualChartHelpers.numericPoints(from: numericPts)
        XCTAssertNotNil(parsed)
        XCTAssertEqual(parsed?.map(\.xValue), [0.0, 0.25, 0.5])

        let categoricalPts = [
            ChartPointData(id: 0, xLabel: "Q1", series: "Latency", value: 120),
            ChartPointData(id: 1, xLabel: "Q2", series: "Latency", value: 95),
        ]
        XCTAssertNil(VisualChartHelpers.numericPoints(from: categoricalPts))
    }

    func testMathFormattingPreservesCurrencyAndParsesInlineAndBlockMath() {
        // Currency amounts remain completely untouched
        let currency = "This costs $50 today and $100 next month ($1,200/yr)."
        XCTAssertEqual(MathTextFormatter.renderInlineMath(in: currency), currency)

        // Inline LaTeX math converts cleanly to Unicode symbols/subscripts/superscripts
        let inline = MathTextFormatter.renderInlineMath(in: "Natural frequency $\\omega_n = \\sqrt{k/m}$ with damping $\\zeta \\pm 0.1$ and $x^2$.")
        XCTAssertTrue(inline.contains("ωₙ = √(k/m)"), "got: \(inline)")
        XCTAssertTrue(inline.contains("ζ ± 0.1"), "got: \(inline)")
        XCTAssertTrue(inline.contains("x²"), "got: \(inline)")

        // Display math block parses into .mathBlock segment
        let md = """
        Consider:

        $$
        \\omega_d = \\omega_n \\sqrt{1 - \\zeta^2}
        $$

        Price stays $100.
        """
        let segs = TranscriptParser.parse(markdown: md)
        let mathBlocks = segs.compactMap { seg -> String? in
            if case .mathBlock(_, let latex) = seg { return latex }
            return nil
        }
        XCTAssertEqual(mathBlocks.count, 1)
        XCTAssertTrue(MathTextFormatter.format(mathBlocks[0]).contains("ω_d = ωₙ √(1 - ζ²)") || MathTextFormatter.format(mathBlocks[0]).contains("ωd = ωₙ √(1 - ζ²)"))
    }

    func testTranscriptParseCacheReusesBlocksAndInvalidatesOnChange() {
        let cache = TranscriptParseCache(countLimit: 32)
        let md1 = "# Hello\n\nSome paragraph with `code`."
        let first = cache.segments(cacheKey: "msg-1", markdown: md1)
        XCTAssertEqual(cache.misses, 1)
        XCTAssertEqual(cache.hits, 0)

        let second = cache.segments(cacheKey: "msg-1", markdown: md1)
        XCTAssertEqual(cache.misses, 1)
        XCTAssertEqual(cache.hits, 1)
        XCTAssertEqual(first, second)

        // Changing content invalidates the cache key via FNV-1a fingerprint
        let md2 = "# Hello\n\nUpdated paragraph."
        let third = cache.segments(cacheKey: "msg-1", markdown: md2)
        XCTAssertEqual(cache.misses, 2)
        XCTAssertEqual(cache.hits, 1)
        XCTAssertNotEqual(first, third)
    }

    func testAutoScrollTrackerDisengagesOnScrollUpStaysPinnedOnStreamGrowthAndReengages() {
        var tracker = AutoScrollTracker()
        XCTAssertTrue(tracker.isPinnedToBottom)

        // Starting near the bottom stays pinned
        tracker.update(distanceFromBottom: 12, contentHeight: 1000, viewportOriginY: 488)
        XCTAssertTrue(tracker.isPinnedToBottom)
        XCTAssertTrue(tracker.didReceiveNewContent())

        // Content grows during streaming before scrollTo executes -> must stay pinned
        tracker.update(distanceFromBottom: 90, contentHeight: 1120, viewportOriginY: 488)
        XCTAssertTrue(tracker.isPinnedToBottom)

        // User scrolls upward (viewportOriginY decreases) -> immediately disengage
        tracker.update(distanceFromBottom: 180, contentHeight: 1120, viewportOriginY: 398)
        XCTAssertFalse(tracker.isPinnedToBottom)
        XCTAssertFalse(tracker.didReceiveNewContent())
        XCTAssertTrue(tracker.hasUnreadWhileUnpinned)

        // Returning within 48pt of the bottom re-engages and clears unread indicator
        tracker.update(distanceFromBottom: 32, contentHeight: 1120, viewportOriginY: 546)
        XCTAssertTrue(tracker.isPinnedToBottom)
        XCTAssertFalse(tracker.hasUnreadWhileUnpinned)
        XCTAssertTrue(tracker.didReceiveNewContent())

        // Explicit jumpToBottom also re-engages
        tracker.update(distanceFromBottom: 240, contentHeight: 1120, viewportOriginY: 338)
        XCTAssertFalse(tracker.isPinnedToBottom)
        _ = tracker.didReceiveNewContent()
        tracker.jumpToBottom()
        XCTAssertTrue(tracker.isPinnedToBottom)
        XCTAssertFalse(tracker.hasUnreadWhileUnpinned)
    }

    func testSelectControlUpdatesSelectionWithoutAutoSubmittingUntilActionTriggered() {
        let options = ["24×1024", "60×768", "1024×1024"]
        var state = SelectControlState(options: options, initialValue: "24×1024", action: "ask_followup")

        XCTAssertEqual(state.selectedOption, "24×1024")
        XCTAssertTrue(state.submittedValues.isEmpty)

        // Changing selection only updates local state; never auto-submits.
        state.select("60×768")
        XCTAssertEqual(state.selectedOption, "60×768")
        XCTAssertTrue(state.submittedValues.isEmpty)

        state.select("1024×1024")
        XCTAssertEqual(state.selectedOption, "1024×1024")
        XCTAssertTrue(state.submittedValues.isEmpty)

        // Explicit action trigger submits the currently selected option once.
        let submission = state.submit()
        XCTAssertEqual(submission?.action, "ask_followup")
        XCTAssertEqual(submission?.value, "1024×1024")
        XCTAssertEqual(state.submittedValues, ["1024×1024"])
    }

    @MainActor
    func testQueuedPromptsLifecycleAndNoAutoDispatchAfterCancel() async {
        let state = AppState()
        let sid = "queue-test-session"
        state.activeSession = SessionItem(
            id: sid,
            cwd: "/tmp",
            workspaceRoot: "/tmp",
            title: "Queue Test",
            model: nil,
            provider: nil,
            updatedAt: "2026-12-30T00:00:00Z"
        )
        var dispatched: [String] = []
        state.queuedDispatchInterceptorForTesting = { item in
            dispatched.append(item.text)
        }

        // Start active streaming turn.
        state.beginTurnLocallyForTesting(sessionID: sid)
        XCTAssertTrue(state.isStreaming)

        // Typing & submitting while streaming visibly enqueues instead of dropping.
        state.draftPrompt = "First queued follow-up"
        state.submitChatDraftFromUI()
        XCTAssertEqual(state.draftPrompt, "")
        XCTAssertEqual(state.queuedPrompts.count, 1)
        XCTAssertEqual(state.visibleQueuedPrompts.first?.text, "First queued follow-up")

        // Visual ask_followup control also queues cleanly while streaming.
        await state.handleVisualInteraction(blockID: "ctrl-1", action: "ask_followup", value: "Control follow-up", blockRevision: 1)
        XCTAssertEqual(state.queuedPrompts.count, 2)
        XCTAssertEqual(state.queuedPrompts[1].source, "control")

        // Removing an item updates the visible queue.
        let firstID = state.queuedPrompts[0].id
        state.removeQueuedPrompt(id: firstID)
        XCTAssertEqual(state.queuedPrompts.map(\.text), ["Control follow-up"])

        // Move to composer restores text and removes from queue, then re-enqueue.
        let controlID = state.queuedPrompts[0].id
        state.moveQueuedPromptToComposer(id: controlID)
        XCTAssertTrue(state.queuedPrompts.isEmpty)
        XCTAssertEqual(state.draftPrompt, "Control follow-up")
        state.submitChatDraftFromUI()
        XCTAssertEqual(state.queuedPrompts.count, 1)

        // Normal completion pops and auto-dispatches the next queued prompt.
        state.processNotification([
            "type": "turn_completed",
            "session_id": sid,
            "cancelled": false,
        ])
        XCTAssertTrue(state.queuedPrompts.isEmpty)
        XCTAssertEqual(dispatched, ["Control follow-up"])

        // Queue again, then cancel manually -> must NOT auto-dispatch.
        state.beginTurnLocallyForTesting(sessionID: sid)
        state.draftPrompt = "Do not auto-fire"
        state.submitChatDraftFromUI()
        XCTAssertEqual(state.queuedPrompts.count, 1)

        await state.cancelActiveTurn()
        XCTAssertEqual(state.queuedPrompts.map(\.text), ["Do not auto-fire"])
        XCTAssertEqual(dispatched, ["Control follow-up"])

        // Even if delayed turn_completed arrives (cancelled: false or true), suppressed after manual cancel.
        state.processNotification([
            "type": "turn_completed",
            "session_id": sid,
            "cancelled": true,
        ])
        XCTAssertEqual(state.queuedPrompts.map(\.text), ["Do not auto-fire"])
        XCTAssertEqual(dispatched, ["Control follow-up"])
    }

    @MainActor
    func testHorizontalPassThroughScrollViewPinsLeadingEdgeAtZeroForWideContent() {
        let wideContent = HStack(spacing: 12) {
            ForEach(0..<8, id: \.self) { idx in
                Text("Column \(idx): 24×1024")
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(minWidth: 140, maxWidth: 180, alignment: .leading)
            }
        }
        .padding(.horizontal, 14)

        let sv = PassThroughNSScrollView(rootView: wideContent)
        sv.frame = NSRect(x: 0, y: 0, width: 420, height: 80)
        sv.layoutSubtreeIfNeeded()

        XCTAssertGreaterThan(sv.hostedDocumentFrame.width, 900, "Expected natural width of all 8 columns without clipping")
        XCTAssertEqual(sv.hostedDocumentFrame.origin.x, 0, accuracy: 0.5)
        XCTAssertEqual(sv.hostedDocumentFrame.origin.y, 0, accuracy: 0.5)
        XCTAssertEqual(sv.containerDocumentFrame.origin.x, 0, accuracy: 0.5)
        XCTAssertEqual(sv.contentView.bounds.origin.x, 0, accuracy: 0.5)
    }

    func testSelectControlClampsMismatchedInitialValueWithoutAutoFiring() {
        let block = VisualBlock.decode(from: [
            "protocol_version": "1.0",
            "id": "ctrl_mismatch",
            "component": "control",
            "props": [
                "control_type": "select",
                "label": "Explore Next",
                "action": "ask_followup",
                "value": "not-in-options-list",
                "options": ["Option A", "Option B", "Option C"],
            ],
        ])
        guard case .success(let valid) = VisualBlockValidator.validate(block),
              case .control(let ctrlType, _, let action, let payload, let opts, _, _, _, _) = valid.kind else {
            return XCTFail("Expected valid select control")
        }
        XCTAssertEqual(ctrlType, "select")
        XCTAssertEqual(action, "ask_followup")
        XCTAssertEqual(payload, "Option A")

        // Initializing with mismatched value clamps cleanly and records zero submissions.
        var state = SelectControlState(options: opts, initialValue: "not-in-options-list", action: action)
        XCTAssertEqual(state.selectedOption, "Option A")
        XCTAssertTrue(state.submittedValues.isEmpty)
        state.select("Option C")
        XCTAssertEqual(state.selectedOption, "Option C")
        XCTAssertTrue(state.submittedValues.isEmpty)
    }

    @MainActor
    func testTurnStartedClearsStaleAbortedThoughtAndTimerState() {
        let state = AppState()
        let sid = "timer-reset-session"
        state.activeSession = SessionItem(
            id: sid,
            cwd: "/tmp",
            workspaceRoot: "/tmp",
            title: "Timer Test",
            model: nil,
            provider: nil,
            updatedAt: "2026-12-30T00:00:00Z"
        )
        state.beginTurnLocallyForTesting(sessionID: sid)
        state.processNotification([
            "kind": "thought_start",
            "session_id": sid,
            "turn_id": "t1",
            "thought_id": "stale-thought",
        ])
        state.processNotification([
            "kind": "error",
            "session_id": sid,
            "message": "Operation \"12345678-1234-1234-1234-1234567890ab\" aborted",
        ])
        XCTAssertEqual(state.liveTimeline.count, 1)
        if case .thought(let th) = state.liveTimeline[0] {
            XCTAssertFalse(th.isStreaming)
            XCTAssertNil(th.startedAt)
        } else {
            XCTFail("Expected finalized thought entry after abort")
        }

        // Next turn starts cleanly with empty timeline and zero carryover timer.
        state.processNotification([
            "kind": "turn_started",
            "session_id": sid,
            "turn_id": "t2",
        ])
        XCTAssertTrue(state.liveTimeline.isEmpty)
        XCTAssertNil(state.lastErrorMessage)
    }

    // MARK: - Computer Use / Wingman Hardening Verification Suite

    func testLiveScreenStreamDualHashFrameDedupeAndRedactionInvalidation() {
        let width = 64
        let height = 64
        let bytesPerRow = width * 4
        let bufferA = [UInt8](repeating: 40, count: height * bytesPerRow)
        var bufferB = bufferA

        let fpA1 = bufferA.withUnsafeBytes { raw in
            LiveScreenStreamEngine.computeFrameFingerprint(
                base: raw.baseAddress!,
                width: width,
                height: height,
                bytesPerRow: bytesPerRow,
                gridSize: 32,
                shiftBits: 0
            )
        }
        let fpA2 = bufferA.withUnsafeBytes { raw in
            LiveScreenStreamEngine.computeFrameFingerprint(
                base: raw.baseAddress!,
                width: width,
                height: height,
                bytesPerRow: bytesPerRow,
                gridSize: 32,
                shiftBits: 0
            )
        }
        XCTAssertNotEqual(fpA1, 0)
        XCTAssertEqual(fpA1, fpA2)

        // Mutate a sampled 2x2 block (center) so it hits the sparse grid and confirm fingerprint changes.
        for dy in 0..<2 {
            for dx in 0..<2 {
                let offset = (height / 2 + dy) * bytesPerRow + (width / 2 + dx) * 4
                bufferB[offset] = 220
                bufferB[offset + 1] = 180
                bufferB[offset + 2] = 90
            }
        }
        let fpB = bufferB.withUnsafeBytes { raw in
            LiveScreenStreamEngine.computeFrameFingerprint(
                base: raw.baseAddress!,
                width: width,
                height: height,
                bytesPerRow: bytesPerRow,
                gridSize: 32,
                shiftBits: 0
            )
        }
        XCTAssertNotEqual(fpA1, fpB)

        let rects = [CGRect(x: 10, y: 10, width: 40, height: 20)]
        XCTAssertTrue(
            LiveScreenStreamEngine.shouldReuseEncodedFrame(
                exactFingerprint: fpA2,
                lastEncodedExactFingerprint: fpA1,
                hasCachedFrame: true,
                redactionRects: rects,
                lastEncodedRedactionRects: rects,
                timeSinceLastEncodeSec: 0.5
            )
        )
        // Changed content must re-encode.
        XCTAssertFalse(
            LiveScreenStreamEngine.shouldReuseEncodedFrame(
                exactFingerprint: fpB,
                lastEncodedExactFingerprint: fpA1,
                hasCachedFrame: true,
                redactionRects: rects,
                lastEncodedRedactionRects: rects,
                timeSinceLastEncodeSec: 0.5
            )
        )
        // Changed redaction rects must re-encode even with identical frame bytes.
        XCTAssertFalse(
            LiveScreenStreamEngine.shouldReuseEncodedFrame(
                exactFingerprint: fpA2,
                lastEncodedExactFingerprint: fpA1,
                hasCachedFrame: true,
                redactionRects: [],
                lastEncodedRedactionRects: rects,
                timeSinceLastEncodeSec: 0.5
            )
        )
        // Expired cache must re-encode.
        XCTAssertFalse(
            LiveScreenStreamEngine.shouldReuseEncodedFrame(
                exactFingerprint: fpA2,
                lastEncodedExactFingerprint: fpA1,
                hasCachedFrame: true,
                redactionRects: rects,
                lastEncodedRedactionRects: rects,
                timeSinceLastEncodeSec: 5.0
            )
        )
    }

    func testAdaptiveSettlePolicyEarlyReturnAndMaxCapAndCancellation() {
        var policy = AdaptiveSettlePolicy.State(
            minSettleMs: 35,
            pollIntervalMs: 20,
            stableAfterChangeMs: 25,
            maxSettleMs: 200
        )

        // Before minSettleMs, always wait.
        XCTAssertEqual(policy.step(elapsedMs: 15, contentChangedSinceLastPoll: true), .waitMore(nextPollMs: 20))
        // Immediately after change (< stableAfterChangeMs), keep waiting.
        XCTAssertEqual(policy.step(elapsedMs: 35, contentChangedSinceLastPoll: false), .waitMore(nextPollMs: 20))
        // Early return once stable for >= 25ms well before 200ms cap.
        XCTAssertEqual(policy.step(elapsedMs: 42, contentChangedSinceLastPoll: false), .settled(didObserveChange: true))

        // No change hits maxSettleMs cap cleanly.
        var capPolicy = AdaptiveSettlePolicy.State(minSettleMs: 35, pollIntervalMs: 20, stableAfterChangeMs: 25, maxSettleMs: 200)
        XCTAssertEqual(capPolicy.step(elapsedMs: 190, contentChangedSinceLastPoll: false), .waitMore(nextPollMs: 10))
        XCTAssertEqual(capPolicy.step(elapsedMs: 200, contentChangedSinceLastPoll: false), .ceilingReached(didObserveChange: false))

        // Cancellation interrupts immediately at any elapsed time.
        XCTAssertEqual(capPolicy.step(elapsedMs: 10, contentChangedSinceLastPoll: false, isCancelled: true), .cancelled)
    }

    func testWingmanBatchExecutionMidBatchCancelAndDeferSafety() async {
        var cancelled = false
        var executedIndices: [Int] = []
        var releasedMouseCount = 0

        let steps: [[String: Any]] = [
            ["action": "click", "x": 100, "y": 100],
            ["action": "click", "x": 200, "y": 200],
            ["action": "click", "x": 300, "y": 300],
        ]

        let result = await WingmanDesktopExecutor.executeBatchSteps(
            steps: steps,
            stopOnError: true,
            isCancelled: { cancelled },
            runStep: { idx, _ in
                defer { releasedMouseCount += 1 }
                executedIndices.append(idx)
                if idx == 0 {
                    cancelled = true
                }
                return ["ok": true, "exec_ms": 12]
            }
        )

        XCTAssertFalse(result.ok)
        XCTAssertEqual(result.errorKind, "cancelled")
        XCTAssertEqual(result.executedCount, 1)
        XCTAssertEqual(result.totalExecMs, 12)
        XCTAssertEqual(executedIndices, [0])
        XCTAssertEqual(releasedMouseCount, 1)

        // permission_denied fast-fails even when stopOnError is false.
        let permResult = await WingmanDesktopExecutor.executeBatchSteps(
            steps: steps,
            stopOnError: false,
            runStep: { idx, _ in
                if idx == 0 {
                    return ["ok": false, "error_kind": "permission_denied", "exec_ms": 5]
                }
                XCTFail("Should have fast-failed after permission_denied")
                return ["ok": true, "exec_ms": 1]
            }
        )
        XCTAssertFalse(permResult.ok)
        XCTAssertEqual(permResult.errorKind, "permission_denied")
        XCTAssertEqual(permResult.executedCount, 1)
    }

    @MainActor
    func testWingmanMotionPhysicsAndOverlayDisplayLinkStopsOnSettle() {
        let shortDur = WingmanMotionPhysics.glideDuration(distance: 24, speedHint: 1.0)
        let longDur = WingmanMotionPhysics.glideDuration(distance: 900, speedHint: 1.0)
        XCTAssertGreaterThan(longDur, shortDur)
        XCTAssertEqual(WingmanMotionPhysics.easeGlide(0), 0, accuracy: 0.0001)
        XCTAssertEqual(WingmanMotionPhysics.easeGlide(1), 1, accuracy: 0.0001)
        XCTAssertLessThanOrEqual(
            abs(WingmanMotionPhysics.bankingTiltDegrees(vx: 5000, vy: 0, progress: 0.5)),
            WingmanMotionPhysics.maxTiltDegrees + 0.001
        )
        XCTAssertEqual(WingmanMotionPhysics.bankingTiltDegrees(vx: 5000, vy: 0, progress: 1.0), 0, accuracy: 0.001)

        let engine = DesktopOverlayEngine()
        engine.startCursorMotionDriverForTesting(duration: 0.05)
        XCTAssertTrue(engine.isCursorMotionDriverActiveForTesting)

        // Calling tickCursor when panel isn't visible (or after settle) must invalidate and nil out drivers.
        engine.tickCursorForTesting()
        XCTAssertFalse(engine.isCursorMotionDriverActiveForTesting)

        // Explicit stop path also leaves driver inactive.
        engine.startCursorMotionDriverForTesting(duration: 0.5)
        XCTAssertTrue(engine.isCursorMotionDriverActiveForTesting)
        engine.stopCursorMotionDriverForTesting()
        XCTAssertFalse(engine.isCursorMotionDriverActiveForTesting)
    }

    @MainActor
    func testWingmanLatencySnapshotAndCanonicalErrorKindMapping() {
        let suiteName = "in.himavarasagar.soteria.tests.wingman.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suiteName)!
        defer { defaults.removePersistentDomain(forName: suiteName) }
        let state = AppState(defaults: defaults)
        state.recordWingmanTelemetryForTesting([
            "capture_ms": 18,
            "model_ms": 220,
            "exec_ms": 14,
            "settle_ms": 42,
            "batched_count": 2,
            "frame_reused": false,
            "target_app": "Chrome",
        ], recordSample: true)
        state.recordWingmanTelemetryForTesting([
            "capture_ms": 4,
            "model_ms": 180,
            "exec_ms": 10,
            "settle_ms": 36,
            "frame_reused": true,
            "target_app": "Chrome",
        ], recordSample: true)

        XCTAssertEqual(state.wingmanLatency.sampleCount, 2)
        XCTAssertEqual(state.wingmanLatency.totalFrames, 2)
        XCTAssertEqual(state.wingmanLatency.reusedFrames, 1)
        XCTAssertEqual(state.wingmanLatency.frameReuseRate, 0.5, accuracy: 0.001)
        XCTAssertEqual(state.wingmanLatency.lastCaptureMs, 4)
        XCTAssertEqual(state.wingmanLatency.lastBatchedCount, 2)
        XCTAssertEqual(state.wingmanLatency.lastTargetApp, "Chrome")
        XCTAssertEqual(state.wingmanLatency.avgStepMs, (294 + 230) / 2)

        // Canonical error_kind mappings.
        let cancelled = AppState.resolveWingmanErrorMessage(rawMessage: "Operation cancelled", errorKind: "cancelled", stuckLoop: false)
        XCTAssertTrue(cancelled.isCancelled)
        XCTAssertFalse(cancelled.shouldShowOnScreen)

        let timeout = AppState.resolveWingmanErrorMessage(rawMessage: "Operation cancelled", errorKind: "timeout", stuckLoop: false)
        XCTAssertEqual(timeout.displayMessage, "Action timed out before completing.")
        XCTAssertTrue(timeout.shouldShowOnScreen)

        let stuck = AppState.resolveWingmanErrorMessage(rawMessage: "", errorKind: "stuck_loop", stuckLoop: true)
        XCTAssertTrue(stuck.displayMessage.lowercased().contains("repeating"))
        XCTAssertTrue(stuck.shouldShowOnScreen)

        let perm = AppState.resolveWingmanErrorMessage(rawMessage: "", errorKind: "permission_denied", stuckLoop: false)
        XCTAssertTrue(perm.displayMessage.lowercased().contains("permission"))
        XCTAssertTrue(perm.shouldShowOnScreen)
    }

    @MainActor
    func testVoiceDictationSingleFlushGuardAndAudioLevelThrottle() {
        let voice = VoiceDictationManager()
        // Blank and filler utterances never claim a flush.
        XCTAssertFalse(voice.claimSingleUtteranceFlushForTesting(transcript: "um", isFinal: true))
        XCTAssertFalse(voice.claimSingleUtteranceFlushForTesting(transcript: "open chrome", isFinal: false))

        // First finalized real utterance claims flush; second attempt is blocked.
        XCTAssertTrue(voice.claimSingleUtteranceFlushForTesting(transcript: "open chrome", isFinal: true))
        XCTAssertFalse(voice.claimSingleUtteranceFlushForTesting(transcript: "open chrome", isFinal: true))

        // Reset allows the next utterance.
        voice.resetUtteranceFlushForTesting()
        XCTAssertTrue(voice.claimSingleUtteranceFlushForTesting(transcript: "scroll down", isFinal: true))

        // Audio-level deadzone & ~30Hz throttle.
        XCTAssertFalse(VoiceDictationManager.shouldDispatchAudioLevel(lastLevel: 0.2, newLevel: 0.205, elapsed: 1.0))
        XCTAssertFalse(VoiceDictationManager.shouldDispatchAudioLevel(lastLevel: 0.2, newLevel: 0.5, elapsed: 0.01))
        XCTAssertTrue(VoiceDictationManager.shouldDispatchAudioLevel(lastLevel: 0.2, newLevel: 0.5, elapsed: 0.04))
        // Clean decay back to zero always publishes immediately.
        XCTAssertTrue(VoiceDictationManager.shouldDispatchAudioLevel(lastLevel: 0.05, newLevel: 0.0, elapsed: 0.0))
    }

    @MainActor
    func testAgentDiffBadgeVisibilityAndPreferredInspectorScope() {
        XCTAssertFalse(AppState.shouldShowDiffBadge(added: 0, removed: 0))
        XCTAssertTrue(AppState.shouldShowDiffBadge(added: 3, removed: 0))
        XCTAssertTrue(AppState.shouldShowDiffBadge(added: 0, removed: 2))
        XCTAssertTrue(AppState.shouldShowDiffBadge(added: 4, removed: 1))

        XCTAssertEqual(AppState.preferredDiffScope(hasAgentChanges: true), "agent")
        XCTAssertEqual(AppState.preferredDiffScope(hasAgentChanges: false), "uncommitted")

        let suiteName = "in.himavarasagar.soteria.tests.agentdiff.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suiteName)!
        defer { defaults.removePersistentDomain(forName: suiteName) }
        let state = AppState(defaults: defaults)

        // With no active session and no agent diff, badge totals are zero and hidden.
        XCTAssertEqual(state.activeThreadAgentAdded, 0)
        XCTAssertEqual(state.activeThreadAgentRemoved, 0)
        XCTAssertFalse(state.hasActiveThreadAgentChanges)

        let repoDiff = WorkspaceDiffReport(
            isGit: true,
            root: "/tmp/repo",
            branch: "main",
            baseBranch: nil,
            scope: "uncommitted",
            totalAdded: 999,
            totalRemoved: 500,
            fileCount: 5,
            untrackedCount: 1,
            truncated: false,
            files: []
        )
        let threadAgentDiff = WorkspaceDiffReport(
            isGit: true,
            root: "/tmp/repo",
            branch: "main",
            baseBranch: nil,
            scope: "agent",
            totalAdded: 12,
            totalRemoved: 4,
            fileCount: 1,
            untrackedCount: 0,
            truncated: false,
            files: [
                DiffFileItem(path: "src/main.rs", status: "M", added: 12, removed: 4, hunks: [])
            ]
        )

        // Raw repo diff alone must NOT show the agent-authored diff pill.
        state.workspaceDiff = repoDiff
        XCTAssertFalse(state.hasActiveThreadAgentChanges)

        // Once thread agent diff is present, badge tracks ONLY agent totals and Agent scope displays it.
        state.agentDiff = threadAgentDiff
        XCTAssertTrue(state.hasActiveThreadAgentChanges)
        XCTAssertEqual(state.activeThreadAgentAdded, 12)
        XCTAssertEqual(state.activeThreadAgentRemoved, 4)

        state.diffScope = "agent"
        XCTAssertEqual(state.displayedDiffReport?.scope, "agent")
        XCTAssertEqual(state.displayedDiffReport?.totalAdded, 12)
        XCTAssertEqual(state.displayedDiffReport?.totalRemoved, 4)

        state.diffScope = "uncommitted"
        XCTAssertEqual(state.displayedDiffReport?.scope, "uncommitted")
        XCTAssertEqual(state.displayedDiffReport?.totalAdded, 999)
    }

    @MainActor
    func testDockTileAnimatesFromCurrentStateAndStopsOnSettle() {
        let mid = SoteriaDockTileView.interpolate(from: .open, to: .closed, progress: 0.5)
        XCTAssertGreaterThan(mid.morph, 0.5) // ease-out cubic passes halfway > 0.5
        XCTAssertLessThan(mid.morph, 1.0)
        XCTAssertGreaterThan(mid.rotationDegrees, 90.0)
        XCTAssertLessThan(mid.glyphScale, 1.0)

        let tile = SoteriaDockTileView(frame: NSRect(x: 0, y: 0, width: 128, height: 128))
        tile.snap(to: .closed)
        XCTAssertEqual(tile.currentState, .closed)
        XCTAssertFalse(tile.isAnimating)

        // Start opening, then interrupt mid-flight to close from the current state (no snap).
        tile.animate(to: .open, duration: 0.5, reduceMotion: false, dockTile: nil)
        XCTAssertTrue(tile.isAnimating)
        tile.stepAnimation(now: CACurrentMediaTime() + 0.2, dockTile: nil)
        let interruptedMorph = tile.currentState.morph
        XCTAssertGreaterThan(interruptedMorph, 0.0)
        XCTAssertLessThan(interruptedMorph, 1.0)

        var completed = false
        tile.animate(to: .closed, duration: 0.2, reduceMotion: false, dockTile: nil) {
            completed = true
        }
        // First tick starts exactly at the interrupted state.
        XCTAssertEqual(tile.currentState.morph, interruptedMorph, accuracy: 0.02)
        // Advancing past duration settles to exact target and stops timer (0% idle CPU).
        tile.stepAnimation(now: CACurrentMediaTime() + 1.0, dockTile: nil)
        XCTAssertEqual(tile.currentState, .closed)
        XCTAssertFalse(tile.isAnimating)
        XCTAssertTrue(completed)
    }

    func testVoiceDictationEncodeWAVHeaderAndPCM16Conversion() {
        let pcm16 = VoiceDictationManager.float32ToPCM16([-1.5, -1.0, 0.0, 0.5, 1.0, 2.0])
        XCTAssertEqual(pcm16[0], -32767)
        XCTAssertEqual(pcm16[1], -32767)
        XCTAssertEqual(pcm16[2], 0)
        XCTAssertEqual(pcm16[3], 16384)
        XCTAssertEqual(pcm16[4], 32767)
        XCTAssertEqual(pcm16[5], 32767)

        let wav = VoiceDictationManager.encodeWAV(pcm16: pcm16, sampleRate: 16_000)
        XCTAssertEqual(wav.count, 44 + pcm16.count * 2)

        func readASCII(_ offset: Int, _ length: Int) -> String {
            String(data: wav.subdata(in: offset..<(offset + length)), encoding: .ascii) ?? ""
        }
        func readU32LE(_ offset: Int) -> UInt32 {
            let b = [UInt8](wav.subdata(in: offset..<(offset + 4)))
            return UInt32(b[0]) | (UInt32(b[1]) << 8) | (UInt32(b[2]) << 16) | (UInt32(b[3]) << 24)
        }
        func readU16LE(_ offset: Int) -> UInt16 {
            let b = [UInt8](wav.subdata(in: offset..<(offset + 2)))
            return UInt16(b[0]) | (UInt16(b[1]) << 8)
        }

        XCTAssertEqual(readASCII(0, 4), "RIFF")
        XCTAssertEqual(readU32LE(4), UInt32(36 + pcm16.count * 2))
        XCTAssertEqual(readASCII(8, 4), "WAVE")
        XCTAssertEqual(readASCII(12, 4), "fmt ")
        XCTAssertEqual(readU32LE(16), 16)
        XCTAssertEqual(readU16LE(20), 1)
        XCTAssertEqual(readU16LE(22), 1)
        XCTAssertEqual(readU32LE(24), 16_000)
        XCTAssertEqual(readU32LE(28), 32_000)
        XCTAssertEqual(readU16LE(32), 2)
        XCTAssertEqual(readU16LE(34), 16)
        XCTAssertEqual(readASCII(36, 4), "data")
        XCTAssertEqual(readU32LE(40), UInt32(pcm16.count * 2))

        // Verify exact little-endian payload sample round-trip.
        let sample4 = Int16(bitPattern: readU16LE(44 + 4 * 2))
        XCTAssertEqual(sample4, 32767)
        let sample0 = Int16(bitPattern: readU16LE(44))
        XCTAssertEqual(sample0, -32767)
    }

    func testVoiceDictationAdaptiveVADThresholdAndEndpointing() {
        XCTAssertEqual(VoiceDictationManager.defaultEndpointSilenceSeconds, 1.90, accuracy: 0.001)
        XCTAssertEqual(VoiceDictationManager.clampEndpointSilence(0.10), 0.60, accuracy: 0.001)
        XCTAssertEqual(VoiceDictationManager.clampEndpointSilence(5.00), 3.50, accuracy: 0.001)
        XCTAssertEqual(VoiceDictationManager.clampEndpointSilence(1.25), 1.25, accuracy: 0.001)
        XCTAssertEqual(VoiceDictationManager.clampEndpointSilence(.nan), 1.90, accuracy: 0.001)

        // Default natural endpointing is 1.90s; short interrupts stay fast (<= 0.30s).
        XCTAssertEqual(
            VoiceDictationManager.silenceEndpointDuration(
                for: "open Xcode and run the unit tests",
                defaultSeconds: VoiceDictationManager.defaultEndpointSilenceSeconds
            ),
            1.90,
            accuracy: 0.001
        )
        for interrupt in ["stop", "wait", "pause", "cancel", "resume"] {
            XCTAssertLessThanOrEqual(
                VoiceDictationManager.silenceEndpointDuration(
                    for: interrupt,
                    defaultSeconds: VoiceDictationManager.defaultEndpointSilenceSeconds
                ),
                0.30
            )
        }

        // Higher sensitivity lowers VAD threshold; louder noise floor raises it within bounds.
        let quietStrict = VoiceDictationManager.computeAdaptiveVADThreshold(noiseFloorRMS: 0.002, sensitivity: 0.1)
        let quietSensitive = VoiceDictationManager.computeAdaptiveVADThreshold(noiseFloorRMS: 0.002, sensitivity: 0.9)
        XCTAssertLessThan(quietSensitive, quietStrict)

        let loudRoom = VoiceDictationManager.computeAdaptiveVADThreshold(noiseFloorRMS: 0.04, sensitivity: 0.55)
        XCTAssertGreaterThan(loudRoom, quietStrict)
        XCTAssertGreaterThanOrEqual(VoiceDictationManager.computeAdaptiveVADThreshold(noiseFloorRMS: 0.0, sensitivity: 1.0), 0.007)
        XCTAssertLessThanOrEqual(VoiceDictationManager.computeAdaptiveVADThreshold(noiseFloorRMS: 1.0, sensitivity: 0.0), 0.085)
    }

    func testVoiceDictationContextualVocabularyAndFlushRules() {
        let tooLong = String(repeating: "x", count: 80)
        let manyExtras = (0..<120).map { "Term\($0)" }
        let vocab = VoiceDictationManager.buildContextualVocabulary(
            extra: ["  soteria ", "CustomTool", "", tooLong, "customtool"],
            runningAppNames: ["Brave Browser", "Xcode"]
        )
        XCTAssertEqual(vocab.first, "soteria")
        XCTAssertTrue(vocab.contains("CustomTool"))
        XCTAssertEqual(vocab.filter { $0.lowercased() == "customtool" }.count, 1)
        XCTAssertEqual(vocab.filter { $0.lowercased() == "soteria" }.count, 1)
        XCTAssertTrue(vocab.contains("Brave Browser"))
        XCTAssertTrue(vocab.contains("Wingman"))
        XCTAssertFalse(vocab.contains(tooLong))

        let capped = VoiceDictationManager.buildContextualVocabulary(extra: manyExtras, runningAppNames: [])
        XCTAssertEqual(capped.count, 100)

        XCTAssertTrue(VoiceDictationManager.shouldFlushFinalizedUtterance(isFinal: true, alreadySubmitted: false, transcript: "Open Brave"))
        XCTAssertFalse(VoiceDictationManager.shouldFlushFinalizedUtterance(isFinal: true, alreadySubmitted: true, transcript: "Open Brave"))
        XCTAssertFalse(VoiceDictationManager.shouldFlushFinalizedUtterance(isFinal: false, alreadySubmitted: false, transcript: "Open Brave"))
        XCTAssertFalse(VoiceDictationManager.shouldFlushFinalizedUtterance(isFinal: true, alreadySubmitted: false, transcript: "okay"))
    }

    @MainActor
    func testWingmanInputModeSTTEngineMuteAndControlDeckStateWiring() throws {
        // Enum raw-value round-trips & metadata.
        for mode in WingmanInputMode.allCases {
            XCTAssertEqual(WingmanInputMode(rawValue: mode.rawValue), mode)
            XCTAssertFalse(mode.label.isEmpty)
        }
        for engine in WingmanSTTEngine.allCases {
            XCTAssertEqual(WingmanSTTEngine(rawValue: engine.rawValue), engine)
            XCTAssertFalse(engine.label.isEmpty)
            XCTAssertFalse(engine.shortLabel.isEmpty)
        }
        XCTAssertTrue(WingmanSTTEngine.cloudWhisper.isWhisper)
        XCTAssertTrue(WingmanSTTEngine.localWhisper.isWhisper)
        XCTAssertFalse(WingmanSTTEngine.appleEnhanced.isWhisper)
        XCTAssertFalse(WingmanSTTEngine.appleOnDevice.isWhisper)

        // AppState persisted defaults isolation + control wiring.
        let suiteName = "soteria.test.wingman.controls.\(UUID().uuidString)"
        let testDefaults = UserDefaults(suiteName: suiteName)!
        defer { testDefaults.removePersistentDomain(forName: suiteName) }

        let state = AppState(defaults: testDefaults)
        XCTAssertEqual(state.wingmanInputMode, .handsFree)
        XCTAssertEqual(state.wingmanSTTEngine, .appleEnhanced)
        XCTAssertEqual(state.wingmanEndpointSilenceSeconds, 1.90, accuracy: 0.001)
        XCTAssertFalse(state.isWingmanMuted)

        state.setWingmanSTTEngine(.cloudWhisper)
        XCTAssertEqual(state.wingmanSTTEngine, .cloudWhisper)
        XCTAssertEqual(state.wingmanSTTEngineLabel, WingmanSTTEngine.cloudWhisper.shortLabel)
        XCTAssertEqual(state.voice.activeEngineLabel, WingmanSTTEngine.cloudWhisper.shortLabel)

        state.setWingmanSTTEngine(.appleOnDevice)
        XCTAssertEqual(state.voice.activeEngineLabel, WingmanSTTEngine.appleOnDevice.shortLabel)

        state.wingmanPartialTranscript = "open Safari"
        state.toggleWingmanMute()
        XCTAssertTrue(state.isWingmanMuted)
        XCTAssertTrue(state.voice.isMuted)
        XCTAssertEqual(state.wingmanPartialTranscript, "")
        XCTAssertFalse(state.voice.isSpeechDetected)

        state.toggleWingmanMute()
        XCTAssertFalse(state.isWingmanMuted)
        XCTAssertFalse(state.voice.isMuted)

        state.setWingmanInputMode(.pushToTalk)
        XCTAssertEqual(state.wingmanInputMode, .pushToTalk)
        XCTAssertFalse(state.wingmanContinuousVoice)
        state.setWingmanInputMode(.typeOnly)
        XCTAssertEqual(state.wingmanInputMode, .typeOnly)
        XCTAssertFalse(state.wingmanCompactOrbMode)

        state.toggleWingmanControlDeck()
        XCTAssertTrue(state.wingmanShowControlDeck)
        state.toggleWingmanTranscriptDrawer()
        XCTAssertTrue(state.wingmanShowTranscriptDrawer)

        state.wingmanPartialTranscript = "testing partial"
        state.discardWingmanPartialTranscript()
        XCTAssertEqual(state.wingmanPartialTranscript, "")

        // WingmanTranscriptEntry Codable round-trip.
        let entry = WingmanTranscriptEntry(
            role: .user,
            text: "Open Xcode",
            targetApp: "Xcode",
            latencyMs: 214,
            engine: "Whisper",
            errorKind: nil,
            canRetry: true
        )
        let encoded = try JSONEncoder().encode(entry)
        let decoded = try JSONDecoder().decode(WingmanTranscriptEntry.self, from: encoded)
        XCTAssertEqual(decoded.text, "Open Xcode")
        XCTAssertEqual(decoded.targetApp, "Xcode")
        XCTAssertEqual(decoded.latencyMs, 214)
        XCTAssertEqual(decoded.engine, "Whisper")
        XCTAssertTrue(decoded.canRetry)

        state.wingmanTranscriptHistory = [decoded]
        state.clearWingmanTranscriptHistory()
        XCTAssertTrue(state.wingmanTranscriptHistory.isEmpty)
    }

    func testSafeCGWindowIDRejectsStatusBarOverflowValues() {
        XCTAssertNil(OverlayClickGuard.safeCGWindowID(from: -1))
        XCTAssertNil(OverlayClickGuard.safeCGWindowID(from: 0))
        XCTAssertNil(OverlayClickGuard.safeCGWindowID(from: 0x1_0000_0000)) // NSStatusBarWindow crash value
        XCTAssertNil(OverlayClickGuard.safeCGWindowID(from: Int.max))
        XCTAssertEqual(OverlayClickGuard.safeCGWindowID(from: 1), 1)
        XCTAssertEqual(OverlayClickGuard.safeCGWindowID(from: Int(UInt32.max)), UInt32.max)
    }

    func testSensitiveRedactionSkipsOccludedWindowsAndDevChatTitles() {
        // Innocent dev/AI chat titles mentioning "API key" must NOT black out the window.
        XCTAssertFalse(
            LiveScreenStreamEngine.isSensitiveWindow(
                ownerName: "Claude",
                bundleID: "com.anthropic.claudefordesktop",
                windowTitle: "API key manager in Rust — Claude"
            )
        )
        XCTAssertTrue(
            LiveScreenStreamEngine.isSensitiveWindow(
                ownerName: "1Password",
                bundleID: "com.1password.1password",
                windowTitle: "Vault"
            )
        )
        XCTAssertTrue(
            LiveScreenStreamEngine.isSensitiveWindow(
                ownerName: "Safari",
                bundleID: "com.apple.Safari",
                windowTitle: "Enter Master Password"
            )
        )

        // Fully occluded sensitive window -> zero redaction boxes.
        let behind = CGRect(x: 310, y: 254, width: 1119, height: 664)
        let frontFull = CGRect(x: 0, y: 38, width: 1710, height: 996)
        XCTAssertTrue(
            LiveScreenStreamEngine.visibleUncoveredRects(target: behind, occluders: [frontFull]).isEmpty
        )

        // Partially occluded sensitive window -> redacts only the exposed strip(s).
        let target = CGRect(x: 100, y: 100, width: 200, height: 100)
        let frontLeft = CGRect(x: 0, y: 0, width: 200, height: 300)
        let uncovered = LiveScreenStreamEngine.visibleUncoveredRects(target: target, occluders: [frontLeft])
        XCTAssertEqual(uncovered.count, 1)
        XCTAssertEqual(uncovered[0], CGRect(x: 200, y: 100, width: 100, height: 100))
    }

    func testWingmanSelfAuditClipboardPasteAndContextualApps() {
        XCTAssertFalse(WingmanDesktopExecutor.shouldUseClipboardPaste(for: "hello world"))
        XCTAssertTrue(WingmanDesktopExecutor.shouldUseClipboardPaste(for: String(repeating: "a", count: 40)))
        XCTAssertTrue(WingmanDesktopExecutor.shouldUseClipboardPaste(for: "line 1\nline 2"))

        let vocab = VoiceDictationManager.buildContextualVocabulary(extra: [], runningAppNames: ["Google Chrome"])
        XCTAssertTrue(vocab.contains("Antigravity"))
        XCTAssertTrue(vocab.contains("icon"))
        XCTAssertTrue(vocab.contains("Google Chrome"))
    }
}
