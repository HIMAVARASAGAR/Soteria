import AppKit
import AVFoundation
import Foundation
import Speech
import SwiftUI

public enum WingmanTaskPhase: String, Equatable {
    case idle
    case listening
    case running
    case paused
    case waitingInput = "waiting_input"
}

public enum WingmanTranscriptRole: String, Codable, Sendable {
    case user
    case assistant
    case action
    case error
}

public struct WingmanTranscriptEntry: Identifiable, Codable, Equatable, Sendable {
    public let id: String
    public let role: WingmanTranscriptRole
    public let text: String
    public let targetApp: String?
    public let latencyMs: Int?
    public let engine: String?
    public let errorKind: String?
    public let timestamp: Date
    public let canRetry: Bool

    public var isError: Bool { role == .error }

    public init(
        id: String = UUID().uuidString,
        role: WingmanTranscriptRole,
        text: String,
        targetApp: String? = nil,
        latencyMs: Int? = nil,
        engine: String? = nil,
        errorKind: String? = nil,
        timestamp: Date = Date(),
        canRetry: Bool = false
    ) {
        self.id = id
        self.role = role
        self.text = text
        self.targetApp = targetApp
        self.latencyMs = latencyMs
        self.engine = engine
        self.errorKind = errorKind
        self.timestamp = timestamp
        self.canRetry = canRetry
    }
}

public struct WingmanSTTStatus: Equatable, Sendable {
    public var appleEnhanced: Bool = true
    public var appleOnDevice: Bool = true
    public var cloudWhisperReady: Bool = false
    public var cloudProvider: String? = nil
    public var cloudDefaultModel: String? = nil
    public var localWhisperReady: Bool = false
    public var localWhisperBackend: String? = nil
    public var localWhisperHint: String? = nil

    public init() {}
}

public struct SessionItem: Identifiable, Hashable {
    public let id: String
    public let cwd: String
    public let workspaceRoot: String?
    public let title: String
    public let model: String?
    public let provider: String?
    public let updatedAt: String
    public let agentAdded: Int
    public let agentRemoved: Int
    public let agentFiles: Int

    public init(
        id: String,
        cwd: String,
        workspaceRoot: String?,
        title: String,
        model: String?,
        provider: String?,
        updatedAt: String,
        agentAdded: Int = 0,
        agentRemoved: Int = 0,
        agentFiles: Int = 0
    ) {
        self.id = id
        self.cwd = cwd
        self.workspaceRoot = workspaceRoot
        self.title = title
        self.model = model
        self.provider = provider
        self.updatedAt = updatedAt
        self.agentAdded = agentAdded
        self.agentRemoved = agentRemoved
        self.agentFiles = agentFiles
    }

    public var isStandalone: Bool {
        workspaceRoot == nil || workspaceRoot?.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty == true
    }
}

public struct DiffLineItem: Identifiable, Equatable {
    public let id: String
    public let kind: String
    public let oldLine: Int?
    public let newLine: Int?
    public let text: String
}

public struct DiffHunkItem: Identifiable, Equatable {
    public let id: String
    public let header: String
    public let lines: [DiffLineItem]
}

public struct DiffFileItem: Identifiable, Equatable {
    public var id: String { path }
    public let path: String
    public let status: String
    public let added: Int
    public let removed: Int
    public let hunks: [DiffHunkItem]
}

public struct WorkspaceDiffReport: Equatable {
    public let isGit: Bool
    public let root: String
    public let branch: String?
    public let baseBranch: String?
    public let scope: String
    public let totalAdded: Int
    public let totalRemoved: Int
    public let fileCount: Int
    public let untrackedCount: Int
    public let truncated: Bool
    public let files: [DiffFileItem]
}

public struct ProjectFolder: Identifiable, Hashable {
    public var id: String { root }
    public let root: String
    public let name: String
    public let branch: String?
    public let diffAdded: Int
    public let diffRemoved: Int
    public let diffFiles: Int
    public let agentAdded: Int
    public let agentRemoved: Int
    public let agentFiles: Int
    public let sessions: [SessionItem]

    public init(
        root: String,
        name: String,
        branch: String?,
        diffAdded: Int,
        diffRemoved: Int,
        diffFiles: Int,
        agentAdded: Int = 0,
        agentRemoved: Int = 0,
        agentFiles: Int = 0,
        sessions: [SessionItem]
    ) {
        self.root = root
        self.name = name
        self.branch = branch
        self.diffAdded = diffAdded
        self.diffRemoved = diffRemoved
        self.diffFiles = diffFiles
        self.agentAdded = agentAdded
        self.agentRemoved = agentRemoved
        self.agentFiles = agentFiles
        self.sessions = sessions
    }
}

public struct SlashCommandItem: Identifiable, Hashable {
    public var id: String { slash }
    public let slash: String
    public let arguments: String
    public let label: String
    public let category: String
    public let aliases: [String]
    public let isLocalUI: Bool

    public init(
        slash: String,
        arguments: String = "",
        label: String,
        category: String = "General",
        aliases: [String] = [],
        isLocalUI: Bool = false
    ) {
        self.slash = slash
        self.arguments = arguments
        self.label = label
        self.category = category
        self.aliases = aliases
        self.isLocalUI = isLocalUI
    }
}

public struct ModelCatalogItem: Identifiable, Equatable {
    public let id: String
    public let label: String
    public let vision: Bool
    public let supportsPDF: Bool
    public let reasoning: Bool
    public let tools: Bool
    public let active: Bool
    public let unavailable: Bool
    public let retired: Bool
    public let supportedEfforts: [String]

    public var supportsVision: Bool { vision }

    public init(
        id: String,
        label: String,
        vision: Bool,
        supportsPDF: Bool = false,
        reasoning: Bool,
        tools: Bool,
        active: Bool,
        unavailable: Bool = false,
        retired: Bool = false,
        supportedEfforts: [String] = []
    ) {
        self.id = id
        self.label = label
        self.vision = vision
        self.supportsPDF = supportsPDF
        self.reasoning = reasoning
        self.tools = tools
        self.active = active
        self.unavailable = unavailable
        self.retired = retired
        self.supportedEfforts = supportedEfforts
    }
}

public enum RightInspectorTab: String, CaseIterable, Identifiable {
    case changes = "Changes"
    case browser = "Browser"

    public var id: String { rawValue }
}

public enum ComposerPopoverKind: String, Equatable {
    case addMenu
    case approvalPolicy
    case computerTarget
    case projectPicker
    case modelEffort
}

public enum PermissionModeOption: String, CaseIterable, Identifiable, Equatable {
    case fullAccess = "full_access"
    case readOnly = "read_only"
    case allowBasic = "allow_basic"
    case ask = "ask"

    public var id: String { rawValue }

    public var title: String {
        switch self {
        case .ask: return "Ask for approval"
        case .allowBasic: return "Approve safe actions"
        case .readOnly: return "Read-only"
        case .fullAccess: return "Full access"
        }
    }

    public var shortLabel: String {
        switch self {
        case .fullAccess: return "Full access"
        case .readOnly: return "Read-only"
        case .allowBasic: return "Approve safe"
        case .ask: return "Ask for approval"
        }
    }

    public var subtitle: String {
        switch self {
        case .ask:
            return "Always ask before editing files or running shell commands"
        case .allowBasic:
            return "Auto-approve reads and safe checks; ask for writes and commands"
        case .readOnly:
            return "Inspect files across this computer without modifying anything"
        case .fullAccess:
            return "Auto-approve reads, edits, and commands inside your workspace"
        }
    }

    public var iconName: String {
        switch self {
        case .fullAccess: return "bolt.shield"
        case .readOnly: return "eye"
        case .allowBasic: return "checkmark.shield"
        case .ask: return "hand.raised"
        }
    }

    public static func fromWire(_ raw: String?) -> PermissionModeOption {
        guard let normalized = raw?.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() else {
            return .allowBasic
        }
        switch normalized {
        case "full_access", "full-access", "full":
            return .fullAccess
        case "read_only", "read-only", "readonly":
            return .readOnly
        case "allow_basic", "allow-basic", "basic", "allow_edits_session", "allow-edits":
            return .allowBasic
        case "ask", "ask_every_time":
            return .ask
        default:
            return .allowBasic
        }
    }
}

public struct ModelCatalogGroup: Identifiable, Equatable {
    public var id: String { profileID }
    public let profileID: String
    public let name: String
    public let provider: String
    public let endpoint: String
    public let host: String
    public let isActiveProfile: Bool
    public let activeModel: String
    public let liveLoaded: Bool
    public let error: String?
    public let models: [ModelCatalogItem]
}

public struct ExportAttachment: Equatable {
    public let filename: String
    public let format: String
    public let content: String
}

public enum ToolTimelineKind: String, Equatable, Sendable {
    case read
    case search
    case edit
    case command
    case web
    case other

    public static func fromWire(_ raw: String?, toolName: String) -> ToolTimelineKind {
        if let raw = raw?.trimmingCharacters(in: .whitespacesAndNewlines).lowercased(),
           let parsed = ToolTimelineKind(rawValue: raw) {
            return parsed
        }
        switch toolName {
        case "Read", "ListDir", "LS":
            return .read
        case "Grep", "Glob", "Find", "Search":
            return .search
        case "Edit", "ApplyPatch", "Write", "NotebookEdit":
            return .edit
        case "Bash", "Shell":
            return .command
        case "WebSearch", "WebFetch":
            return .web
        default:
            return .other
        }
    }
}

public struct ToolDiffStats: Equatable, Sendable {
    public let added: Int
    public let removed: Int

    public init(added: Int, removed: Int) {
        self.added = added
        self.removed = removed
    }
}

public struct ThoughtBlock: Identifiable, Equatable {
    public let id: String
    public var text: String
    public var durationMs: Int?
    public var isStreaming: Bool
    public var startedAt: Date?

    public init(
        id: String,
        text: String,
        durationMs: Int? = nil,
        isStreaming: Bool = false,
        startedAt: Date? = nil
    ) {
        self.id = id
        self.text = text
        self.durationMs = durationMs
        self.isStreaming = isStreaming
        self.startedAt = startedAt
    }
}

public enum TimelineEntry: Identifiable, Equatable {
    case thought(ThoughtBlock)
    case action(ToolActivity)

    public var id: String {
        switch self {
        case .thought(let t): return "thought:\(t.id)"
        case .action(let a): return "action:\(a.id)"
        }
    }
}

public struct ChatMessage: Identifiable, Equatable {
    public let id: String
    public let role: String
    public let content: String
    public let attachments: [SentAttachment]
    public let toolSteps: [ToolActivity]
    public let timeline: [TimelineEntry]
    public let statusNotes: [String]
    public let visualBlocks: [VisualBlock]
    public let runtimeInspection: RuntimeInspectionSnapshotModel?
    public let exportAttachment: ExportAttachment?
    public let durationMs: Int?
    public let errorBanner: String?

    public init(
        id: String,
        role: String,
        content: String,
        attachments: [SentAttachment] = [],
        toolSteps: [ToolActivity],
        timeline: [TimelineEntry] = [],
        statusNotes: [String] = [],
        visualBlocks: [VisualBlock] = [],
        runtimeInspection: RuntimeInspectionSnapshotModel? = nil,
        exportAttachment: ExportAttachment? = nil,
        durationMs: Int? = nil,
        errorBanner: String?
    ) {
        self.id = id
        self.role = role
        self.content = content
        self.attachments = attachments
        self.toolSteps = toolSteps
        self.timeline = timeline.isEmpty ? toolSteps.map { .action($0) } : timeline
        self.statusNotes = statusNotes
        self.visualBlocks = visualBlocks
        self.runtimeInspection = runtimeInspection
        self.exportAttachment = exportAttachment
        self.durationMs = durationMs
        self.errorBanner = errorBanner
    }
}

public struct ToolActivity: Identifiable, Equatable {
    public let id: String
    public let name: String
    public let summary: String
    public let completed: Bool
    public let isError: Bool
    public let kind: ToolTimelineKind
    public let diffStats: ToolDiffStats?
    public let durationMs: Int?
    public let detailOutput: String?

    public init(
        id: String,
        name: String,
        summary: String,
        completed: Bool,
        isError: Bool,
        kind: ToolTimelineKind? = nil,
        diffStats: ToolDiffStats? = nil,
        durationMs: Int? = nil,
        detailOutput: String? = nil
    ) {
        self.id = id
        self.name = name
        self.summary = summary
        self.completed = completed
        self.isError = isError
        self.kind = kind ?? ToolTimelineKind.fromWire(nil, toolName: name)
        self.diffStats = diffStats
        self.durationMs = durationMs
        self.detailOutput = detailOutput
    }
}

public struct UserMemoryEntryItem: Identifiable, Equatable, Sendable {
    public var id: String { "\(category)|\(date)|\(fact)" }
    public let category: String
    public let date: String
    public let fact: String

    public var categoryHeading: String {
        switch category {
        case "environment_tools": return "Environment & Tools"
        case "active_projects": return "Active Projects"
        case "working_style": return "Working Style"
        default: return "Identity & Preferences"
        }
    }
}

public struct UserMemorySnapshot: Equatable, Sendable {
    public var dir: String = ""
    public var autoDistill: Bool = true
    public var memoryMarkdown: String = ""
    public var summaryMarkdown: String = ""
    public var rawMemoriesMarkdown: String = ""
    public var summaryBytes: Int = 0
    public var maxSummaryBytes: Int = 2048
    public var entries: [UserMemoryEntryItem] = []

    public init() {}
}

/// Rolling live latency & reliability snapshot for Wingman / Computer Use actions.
public struct WingmanLatencySnapshot: Equatable, Sendable {
    public var lastCaptureMs: Int?
    public var lastModelMs: Int?
    public var lastExecMs: Int?
    public var lastSettleMs: Int?
    public var lastBatchedCount: Int
    public var avgStepMs: Int?
    public var sampleCount: Int
    public var totalFrames: Int
    public var reusedFrames: Int
    public var lastReason: String?
    public var lastTargetApp: String?
    public var updatedAt: Date?

    public var frameReuseRate: Double {
        guard totalFrames > 0 else { return 0 }
        return Double(reusedFrames) / Double(totalFrames)
    }

    public var lastTotalActionMs: Int? {
        let parts = [lastCaptureMs, lastModelMs, lastExecMs, lastSettleMs].compactMap { $0 }
        guard !parts.isEmpty else { return nil }
        return parts.reduce(0, +)
    }

    public init(
        lastCaptureMs: Int? = nil,
        lastModelMs: Int? = nil,
        lastExecMs: Int? = nil,
        lastSettleMs: Int? = nil,
        lastBatchedCount: Int = 0,
        avgStepMs: Int? = nil,
        sampleCount: Int = 0,
        totalFrames: Int = 0,
        reusedFrames: Int = 0,
        lastReason: String? = nil,
        lastTargetApp: String? = nil,
        updatedAt: Date? = nil
    ) {
        self.lastCaptureMs = lastCaptureMs
        self.lastModelMs = lastModelMs
        self.lastExecMs = lastExecMs
        self.lastSettleMs = lastSettleMs
        self.lastBatchedCount = lastBatchedCount
        self.avgStepMs = avgStepMs
        self.sampleCount = sampleCount
        self.totalFrames = totalFrames
        self.reusedFrames = reusedFrames
        self.lastReason = lastReason
        self.lastTargetApp = lastTargetApp
        self.updatedAt = updatedAt
    }
}

/// Deletable standalone work record for Wingman tasks (never persisted as chat sessions).
public struct WingmanWorkRecord: Identifiable, Codable, Equatable, Sendable {
    public let id: String
    public let createdAtISO: String
    public let instruction: String
    public let reply: String
    public let actions: [String]
    public let appsUsed: [String]
    public let durationMs: Int

    public init(
        id: String = UUID().uuidString,
        createdAtISO: String,
        instruction: String,
        reply: String,
        actions: [String] = [],
        appsUsed: [String] = [],
        durationMs: Int = 0
    ) {
        self.id = id
        self.createdAtISO = createdAtISO
        self.instruction = instruction
        self.reply = reply
        self.actions = actions
        self.appsUsed = appsUsed
        self.durationMs = durationMs
    }
}

public struct ApprovalPrompt: Identifiable, Equatable {
    public let id: String
    public let sessionID: String
    public let toolName: String
    public let headline: String
    public let explanation: String
    public let targetPreview: String
    public let commandPrefix: String?
    public let allowSession: Bool

    public init(
        id: String,
        sessionID: String,
        toolName: String,
        headline: String,
        explanation: String,
        targetPreview: String = "",
        commandPrefix: String? = nil,
        allowSession: Bool
    ) {
        self.id = id
        self.sessionID = sessionID
        self.toolName = toolName
        self.headline = headline
        self.explanation = explanation
        self.targetPreview = targetPreview
        self.commandPrefix = commandPrefix
        self.allowSession = allowSession
    }

    public var sessionChoice: String {
        if toolName == "Bash", commandPrefix != nil {
            return "allow_session_prefix"
        }
        return "allow_session"
    }

    public var needsExpandToggle: Bool {
        let lineCount = targetPreview.split(separator: "\n", omittingEmptySubsequences: false).count
        return lineCount > 3 || targetPreview.count > 160
    }
}

public struct FormattedProviderError: Equatable {
    public let title: String
    public let message: String
    public let hint: String?
    public let rawDetails: String?
    public let isCancelled: Bool
    public let suggestedModel: String?

    public init(
        title: String,
        message: String,
        hint: String?,
        rawDetails: String?,
        isCancelled: Bool,
        suggestedModel: String? = nil
    ) {
        self.title = title
        self.message = message
        self.hint = hint
        self.rawDetails = rawDetails
        self.isCancelled = isCancelled
        self.suggestedModel = suggestedModel
    }
}

extension AppState {
    /// Extracts clean human-readable text from raw provider HTTP/JSON error strings
    /// (Google Gemini `[{"error":{...}}]`, OpenAI/Groq `{"error":{...}}`, or plain errors).
    public nonisolated static func parseProviderError(_ raw: String) -> FormattedProviderError {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.lowercased() == "request cancelled" || trimmed.lowercased() == "request canceled" {
            return FormattedProviderError(
                title: "Stopped",
                message: "Response stopped before completion.",
                hint: nil,
                rawDetails: nil,
                isCancelled: true,
                suggestedModel: nil
            )
        }

        // Extract HTTP status code if present
        var statusCode: Int?
        if let match = trimmed.range(of: #"HTTP\s+(\d{3})"#, options: .regularExpression) {
            let digits = trimmed[match].filter(\.isNumber)
            statusCode = Int(digits)
        }

        // Extract optional trailing parenthetical hint added by error_classify.rs
        // (supports both JSON-wrapped and already-unwrapped plain error strings, while ignoring URLs).
        var hint: String?
        var bodyWithoutHint = trimmed
        if let openParen = trimmed.lastIndex(of: "("), trimmed.hasSuffix(")") {
            let prefixBeforeParen = trimmed[..<openParen].trimmingCharacters(in: .whitespacesAndNewlines)
            let candidate = String(trimmed[trimmed.index(after: openParen)..<trimmed.index(before: trimmed.endIndex)])
                .trimmingCharacters(in: .whitespacesAndNewlines)
            let lastBodyChar = prefixBeforeParen.last
            let looksLikeUrl = candidate.lowercased().hasPrefix("http://") || candidate.lowercased().hasPrefix("https://")
            let precededBySentenceOrJsonEnd = lastBodyChar.map { "}]!?.:".contains($0) } ?? false
            if !candidate.isEmpty && candidate.count < 200 && !looksLikeUrl && precededBySentenceOrJsonEnd {
                hint = candidate
                bodyWithoutHint = prefixBeforeParen
            }
        }

        // Attempt to parse JSON object/array embedded in the error string
        var extractedMessage: String?
        let jsonStart = bodyWithoutHint.firstIndex(where: { $0 == "[" || $0 == "{" })
        let jsonEnd = bodyWithoutHint.lastIndex(where: { $0 == "]" || $0 == "}" })
        var hadJson = false
        if let start = jsonStart, let end = jsonEnd, end >= start {
            let slice = String(bodyWithoutHint[start...end])
            if let data = slice.data(using: .utf8),
               let parsed = try? JSONSerialization.jsonObject(with: data) {
                hadJson = true
                if let arr = parsed as? [[String: Any]], let first = arr.first {
                    let errObj = (first["error"] as? [String: Any]) ?? first
                    extractedMessage = (errObj["message"] as? String) ?? (errObj["status"] as? String)
                    if statusCode == nil, let code = errObj["code"] as? Int {
                        statusCode = code
                    }
                } else if let obj = parsed as? [String: Any] {
                    let errObj = (obj["error"] as? [String: Any]) ?? obj
                    extractedMessage = (errObj["message"] as? String) ?? (errObj["detail"] as? String) ?? (errObj["error"] as? String)
                    if statusCode == nil, let code = errObj["code"] as? Int {
                        statusCode = code
                    }
                }
            } else if slice.contains("\"message\"") {
                hadJson = true
                // Fallback regex for truncated JSON snippets
                if let regex = try? NSRegularExpression(pattern: #""message"\s*:\s*"((?:\\.|[^"\\])*)""#),
                   let m = regex.firstMatch(in: slice, range: NSRange(slice.startIndex..., in: slice)),
                   let range = Range(m.range(at: 1), in: slice) {
                    extractedMessage = slice[range]
                        .replacingOccurrences(of: #"\n"#, with: " ")
                        .replacingOccurrences(of: #"\""#, with: "\"")
                }
            }
        }

        var cleanMessage: String
        if let msg = extractedMessage?.trimmingCharacters(in: .whitespacesAndNewlines), !msg.isEmpty {
            cleanMessage = msg.replacingOccurrences(of: "\n", with: " ")
        } else {
            cleanMessage = bodyWithoutHint
        }

        // Strip redundant leading status prefixes since the card header already displays them.
        let leadingPrefixes = [
            #"^Provider\s+HTTP\s+\d{3}\s+error:\s*"#,
            #"^Rate\s+limit\s+exceeded\s*\(HTTP\s+\d{3}\):\s*"#,
            #"^Authentication\s+failed\s*\(HTTP\s+\d{3}\):\s*"#,
            #"^Context\s+overflow\s*\(HTTP\s+\d{3}\):\s*"#,
            #"^Network/transport\s+error:\s*"#,
            #"^HTTP\s+\d{3}:\s*"#,
        ]
        for pattern in leadingPrefixes {
            if let range = cleanMessage.range(of: pattern, options: [.regularExpression, .caseInsensitive]) {
                let remainder = String(cleanMessage[range.upperBound...]).trimmingCharacters(in: .whitespacesAndNewlines)
                if !remainder.isEmpty {
                    cleanMessage = remainder
                    break
                }
            }
        }

        let lowerMsg = cleanMessage.lowercased()
        let isSpendCap = lowerMsg.contains("spending cap") || lowerMsg.contains("spend cap")
        let isQuotaExhausted = isSpendCap
            || lowerMsg.contains("exceeded your current quota")
            || lowerMsg.contains("insufficient_quota")
            || lowerMsg.contains("credit balance")
            || lowerMsg.contains("billing")
        let isRetired = lowerMsg.contains("no longer available")
            || lowerMsg.contains("no longer supported")
            || lowerMsg.contains("retired")
            || lowerMsg.contains("deprecated")
            || lowerMsg.contains("decommissioned")

        // Normalize CLI-oriented hint copy for the native macOS card and fix stale retry hints on spend caps.
        if let rawHint = hint {
            var normalized = rawHint
                .replacingOccurrences(of: "with /model.", with: "below.")
                .replacingOccurrences(of: "with /model", with: "below")
                .replacingOccurrences(of: "in /provider.", with: "in Edit provider.")
                .replacingOccurrences(of: "in /provider", with: "in Edit provider")
            if statusCode == 429 && isQuotaExhausted && normalized.lowercased().contains("retrying with backoff") {
                normalized = "Account spending cap or quota reached. Update billing limits or switch providers."
            }
            hint = normalized
        }

        // Extract provider-recommended replacement model (e.g. "Please update your code to use models/gemini-4-carbon").
        var suggestedModel: String?
        if let regex = try? NSRegularExpression(
            pattern: #"(?:use|switch to|migrate to)\s+(?:models/)?([A-Za-z0-9][A-Za-z0-9._:/-]{2,80})"#,
            options: [.caseInsensitive]
        ) {
            let matches = regex.matches(in: cleanMessage, range: NSRange(cleanMessage.startIndex..., in: cleanMessage))
            for m in matches {
                guard let r = Range(m.range(at: 1), in: cleanMessage) else { continue }
                let candidate = String(cleanMessage[r]).trimmingCharacters(in: CharacterSet(charactersIn: ".,;:)\"'"))
                let lowerCand = candidate.lowercased()
                let hasModelPunctOrDigit = candidate.contains("-")
                    || candidate.contains("/")
                    || candidate.rangeOfCharacter(from: .decimalDigits) != nil
                if !lowerCand.hasPrefix("http") && hasModelPunctOrDigit {
                    suggestedModel = candidate
                    break
                }
            }
        }

        let isTimedOut = lowerMsg.contains("timed out") || lowerMsg.contains("timeout")
        let isKilled = lowerMsg.contains("sigkill") || lowerMsg.contains("killed by the os") || lowerMsg.contains("out of memory")
        let title: String
        switch statusCode {
        case 401, 403:
            title = "Authentication failed (HTTP \(statusCode!))"
        case 404:
            title = isRetired ? "Model retired (HTTP 404)" : "Model not found (HTTP 404)"
        case 429:
            if isSpendCap {
                title = "Spending cap reached (HTTP 429)"
            } else if isQuotaExhausted {
                title = "Quota exceeded (HTTP 429)"
            } else {
                title = "Rate limit reached (HTTP 429)"
            }
        case 500, 502, 503, 504:
            title = "Model temporarily overloaded (HTTP \(statusCode!))"
        case let code?:
            title = "Request failed (HTTP \(code))"
        case nil:
            if isTimedOut {
                title = "Timed out"
            } else if isKilled {
                title = "Process killed"
            } else {
                title = "Request failed"
            }
        }

        return FormattedProviderError(
            title: title,
            message: cleanMessage,
            hint: hint,
            rawDetails: hadJson ? trimmed : nil,
            isCancelled: false,
            suggestedModel: suggestedModel
        )
    }
}

public struct ProviderAccountItem: Identifiable, Equatable {
    public let id: String
    public let name: String
    public let provider: String
    public let endpoint: String
    public let model: String
    public let credentialMode: String
    public let hasKey: Bool
    public let active: Bool

    public init(
        id: String,
        name: String,
        provider: String,
        endpoint: String,
        model: String,
        credentialMode: String = "none",
        hasKey: Bool = false,
        active: Bool = false
    ) {
        self.id = id
        self.name = name
        self.provider = provider
        self.endpoint = endpoint
        self.model = model
        self.credentialMode = credentialMode
        self.hasKey = hasKey
        self.active = active
    }
}

public struct ProviderRouteOption: Identifiable, Hashable {
    public let id: String
    public let displayName: String
    public let endpoint: String
    public let model: String
}

public struct LocalImageRuntimeStatus: Equatable {
    public var mfluxAvailable: Bool = false
    public var mfluxGeneratePath: String?
    public var mfluxSavePath: String?
    public var uvAvailable: Bool = false
    public var installCommand: String = "uv tool install mflux"

    public init(
        mfluxAvailable: Bool = false,
        mfluxGeneratePath: String? = nil,
        mfluxSavePath: String? = nil,
        uvAvailable: Bool = false,
        installCommand: String = "uv tool install mflux"
    ) {
        self.mfluxAvailable = mfluxAvailable
        self.mfluxGeneratePath = mfluxGeneratePath
        self.mfluxSavePath = mfluxSavePath
        self.uvAvailable = uvAvailable
        self.installCommand = installCommand
    }
}

public struct LocalImageModelStatus: Identifiable, Equatable {
    public var id: String { slug }
    public let slug: String
    public let status: String
    public let path: String
    public let progress: String?
    public let progressFraction: Double?
    public let error: String?
    public let modelID: String?
    public let sizeBytes: Int64?
    public let source: String

    public init(
        slug: String,
        status: String,
        path: String,
        progress: String? = nil,
        progressFraction: Double? = nil,
        error: String? = nil,
        modelID: String? = nil,
        sizeBytes: Int64? = nil,
        source: String = "managed"
    ) {
        self.slug = slug
        self.status = status
        self.path = path
        self.progress = progress
        self.progressFraction = progressFraction
        self.error = error
        self.modelID = modelID
        self.sizeBytes = sizeBytes
        self.source = source
    }

    public var formattedSize: String? {
        guard let sizeBytes, sizeBytes > 0 else { return nil }
        return ByteCountFormatter.string(fromByteCount: sizeBytes, countStyle: .file)
    }

    /// Reconstructs `(modelID, quantize)` preferring `modelID` when present (e.g. HF cache entries).
    public var parsedModelAndQuantize: (model: String, quantize: Int) {
        if let explicit = modelID?.trimmingCharacters(in: .whitespacesAndNewlines), !explicit.isEmpty {
            var q = 4
            for candidate in [3, 4, 5, 6, 8] where slug.hasSuffix("-q\(candidate)") {
                q = candidate
                break
            }
            return (model: explicit, quantize: q)
        }
        var base = slug
        if base.hasPrefix("hf__") {
            base.removeFirst(4)
            return (model: base.replacingOccurrences(of: "__", with: "/"), quantize: 4)
        }
        var q = 4
        for candidate in [3, 4, 5, 6, 8] {
            let suffix = "-q\(candidate)"
            if base.hasSuffix(suffix) {
                base.removeLast(suffix.count)
                q = candidate
                break
            }
        }
        return (model: base.replacingOccurrences(of: "__", with: "/"), quantize: q)
    }
}

public struct ImageBackendItem: Identifiable, Equatable {
    public let id: String
    public let name: String
    public let kind: String
    public let baseURL: String
    public let model: String
    public let defaultSize: String
    public let defaultRatio: String
    public let hasAPIKey: Bool
    public let quantize: Int
    public let steps: Int?
    public let localStatus: String
    public let localPath: String?
    public let localProgress: String?
    public let localProgressFraction: Double?
    public let localError: String?

    public init(
        id: String,
        name: String,
        kind: String,
        baseURL: String,
        model: String,
        defaultSize: String = "1024x1024",
        defaultRatio: String = "1:1",
        hasAPIKey: Bool = false,
        quantize: Int = 4,
        steps: Int? = nil,
        localStatus: String = "not_downloaded",
        localPath: String? = nil,
        localProgress: String? = nil,
        localProgressFraction: Double? = nil,
        localError: String? = nil
    ) {
        self.id = id
        self.name = name
        self.kind = kind
        self.baseURL = baseURL
        self.model = model
        self.defaultSize = defaultSize
        self.defaultRatio = defaultRatio
        self.hasAPIKey = hasAPIKey
        self.quantize = quantize
        self.steps = steps
        self.localStatus = localStatus
        self.localPath = localPath
        self.localProgress = localProgress
        self.localProgressFraction = localProgressFraction
        self.localError = localError
    }
}

public struct ImageGenSnapshot: Equatable {
    public var activeBackendID: String?
    public var backends: [ImageBackendItem] = []
    public var runtime: LocalImageRuntimeStatus = LocalImageRuntimeStatus()
    public var localModels: [LocalImageModelStatus] = []

    public init(
        activeBackendID: String? = nil,
        backends: [ImageBackendItem] = [],
        runtime: LocalImageRuntimeStatus = LocalImageRuntimeStatus(),
        localModels: [LocalImageModelStatus] = []
    ) {
        self.activeBackendID = activeBackendID
        self.backends = backends
        self.runtime = runtime
        self.localModels = localModels
    }

    public func localModelSlug(model: String, quantize: Int) -> String {
        let q = [3, 4, 5, 6, 8].contains(quantize) ? quantize : 4
        let replaced = model.trimmingCharacters(in: .whitespacesAndNewlines)
            .replacingOccurrences(of: "/", with: "__")
        let filtered = replaced.map { ch -> Character in
            if ch.isASCII && (ch.isLetter || ch.isNumber || ch == "-" || ch == "_" || ch == ".") {
                return ch
            }
            return "-"
        }
        let base = String(filtered).trimmingCharacters(in: CharacterSet(charactersIn: "-."))
        return "\(base.isEmpty ? "model" : base)-q\(q)"
    }

    public func localModelStatus(model: String, quantize: Int) -> LocalImageModelStatus? {
        let slug = localModelSlug(model: model, quantize: quantize)
        if let managed = localModels.first(where: { $0.slug == slug }) {
            return managed
        }
        let trimmed = model.trimmingCharacters(in: .whitespacesAndNewlines)
        return localModels.first {
            $0.source == "hf_cache" && $0.modelID == trimmed
        }
    }
}

public struct McpServerEntryItem: Identifiable, Equatable {
    public var id: String { name }
    public let name: String
    public let status: String
    public let toolCount: Int
}

public struct PluginEntryItem: Identifiable, Equatable {
    public var id: String { name }
    public let name: String
    public let version: String
    public let description: String
    public let enabled: Bool
}

@MainActor
public final class AppState: ObservableObject {
    private let defaults: UserDefaults
    private var appActiveObserver: NSObjectProtocol?

    @Published public var appearance: SoteriaAppearance {
        didSet {
            defaults.set(appearance.rawValue, forKey: "soteria.appearance")
            appearance.applyToApplication()
        }
    }
    @Published public var themePreset: SoteriaThemePreset {
        didSet {
            defaults.set(themePreset.rawValue, forKey: "soteria.themePreset")
            SoteriaTheme.activePreset = themePreset
        }
    }
    public static let defaultSidebarWidth: CGFloat = 260
    public static let sidebarWidthRange: ClosedRange<CGFloat> = 216...340
    public static let defaultInspectorWidth: CGFloat = 360
    public static let inspectorWidthRange: ClosedRange<CGFloat> = 320...580

    @Published public var isSidebarVisible: Bool {
        didSet { defaults.set(isSidebarVisible, forKey: "soteria.isSidebarVisible") }
    }
    @Published public var sidebarWidth: CGFloat {
        didSet {
            let clamped = Self.clampWidth(sidebarWidth, range: Self.sidebarWidthRange)
            if clamped != sidebarWidth {
                sidebarWidth = clamped
                return
            }
            defaults.set(Double(clamped), forKey: "soteria.sidebarWidth")
        }
    }
    @Published public var inspectorWidth: CGFloat {
        didSet {
            let clamped = Self.clampWidth(inspectorWidth, range: Self.inspectorWidthRange)
            if clamped != inspectorWidth {
                inspectorWidth = clamped
                return
            }
            defaults.set(Double(clamped), forKey: "soteria.inspectorWidth")
        }
    }

    private static func clampWidth(_ value: CGFloat, range: ClosedRange<CGFloat>) -> CGFloat {
        min(max(value, range.lowerBound), range.upperBound)
    }
    @Published public var projects: [ProjectFolder] = []
    @Published public var standaloneChats: [SessionItem] = []
    @Published public var expandedProjectRoots: Set<String> {
        didSet { defaults.set(Array(expandedProjectRoots).sorted(), forKey: "soteria.expandedProjectRoots") }
    }

    @Published public var activeSession: SessionItem?
    @Published public var activeBranch: String?
    @Published public var messages: [ChatMessage] = []

    public let speech = ResponseSpeechManager()
    @Published public var draftPrompt: String = ""
    @Published public var pendingAttachments: [PendingAttachment] = []
    @Published public var attachmentNotice: String? = nil
    private var attachmentNoticeTask: Task<Void, Never>? = nil
    public struct QueuedPrompt: Identifiable, Equatable {
        public let id: String
        public let text: String
        public let source: String
        public let attachments: [PendingAttachment]
        public let sessionID: String?

        public init(
            id: String = UUID().uuidString,
            text: String,
            source: String = "composer",
            attachments: [PendingAttachment] = [],
            sessionID: String? = nil
        ) {
            self.id = id
            self.text = text
            self.source = source
            self.attachments = attachments
            self.sessionID = sessionID
        }
    }

    @Published public var isStreaming: Bool = false
    @Published public var queuedPrompts: [QueuedPrompt] = []
    private var manuallyCancelledSessionIDs: Set<String> = []
    public var queuedDispatchInterceptorForTesting: ((QueuedPrompt) -> Void)? = nil

    public var visibleQueuedPrompts: [QueuedPrompt] {
        queuedPrompts.filter { $0.sessionID == nil || $0.sessionID == activeSession?.id }
    }

    @discardableResult
    public func enqueuePrompt(
        _ text: String,
        source: String = "composer",
        attachments: [PendingAttachment] = [],
        sessionID: String? = nil
    ) -> QueuedPrompt? {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty || !attachments.isEmpty else { return nil }
        let item = QueuedPrompt(
            text: trimmed,
            source: source,
            attachments: attachments,
            sessionID: sessionID ?? activeSession?.id
        )
        queuedPrompts.append(item)
        return item
    }

    public func removeQueuedPrompt(id: String) {
        queuedPrompts.removeAll { $0.id == id }
    }

    public func moveQueuedPromptToComposer(id: String) {
        guard let idx = queuedPrompts.firstIndex(where: { $0.id == id }) else { return }
        let item = queuedPrompts.remove(at: idx)
        isUpdatingDraftFromVoice = true
        let existing = draftPrompt.trimmingCharacters(in: .whitespacesAndNewlines)
        if existing.isEmpty {
            draftPrompt = item.text
        } else if !item.text.isEmpty {
            draftPrompt = "\(existing)\n\n\(item.text)"
        }
        isUpdatingDraftFromVoice = false
        if !item.attachments.isEmpty {
            pendingAttachments.append(contentsOf: item.attachments)
        }
    }

    public func insertTextIntoComposer(_ text: String) {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        disarmVoiceForTyping()
        let existing = draftPrompt.trimmingCharacters(in: .whitespacesAndNewlines)
        isUpdatingDraftFromVoice = true
        draftPrompt = existing.isEmpty ? trimmed : "\(existing)\n\(trimmed)"
        isUpdatingDraftFromVoice = false
    }
    @Published public var streamingAssistantText: String = ""
    @Published public var liveTools: [ToolActivity] = []
    @Published public var liveTimeline: [TimelineEntry] = []
    @Published public var liveVisualBlocks: [VisualBlock] = []
    @Published public var liveRuntimeInspection: RuntimeInspectionSnapshotModel?
    @Published public var streamingSessionIDs: Set<String> = []
    @Published public var approvalSessionIDs: Set<String> = []
    @Published public var runtimeInspection: RuntimeInspectionSnapshotModel?
    @Published public var connectionError: String?
    @Published public var lastErrorMessage: String? {
        didSet {
            if lastErrorMessage != oldValue {
                dismissedPermissionRecoveryError = nil
            }
        }
    }
    @Published public var dismissedPermissionRecoveryError: String? = nil

    public struct PermissionRecoveryTarget: Equatable, Identifiable {
        public var id: String { paneTarget }
        public let paneTarget: String
        public let title: String
        public let detail: String
        public let iconName: String
    }

    public static func detectMissingPermission(in error: String?) -> PermissionRecoveryTarget? {
        guard let raw = error?.trimmingCharacters(in: .whitespacesAndNewlines), !raw.isEmpty else {
            return nil
        }
        let lower = raw.lowercased()
        let looksDeniedOrMissing = lower.contains("permission")
            || lower.contains("denied")
            || lower.contains("not authorized")
            || lower.contains("not granted")
            || lower.contains("missing")
            || lower.contains("not trusted")
            || lower.contains("enable")
            || lower.contains("grant")
            || lower.contains("allow")
            || lower.contains("authorized")
        guard looksDeniedOrMissing else { return nil }

        if lower.contains("screen recording") || lower.contains("screen capture") || lower.contains("screencapture") {
            return PermissionRecoveryTarget(
                paneTarget: "screen_recording",
                title: "Screen Recording permission needed",
                detail: "Allow Soteria in System Settings to inspect your screen.",
                iconName: "rectangle.dashed.badge.record"
            )
        }
        if lower.contains("accessibility") || lower.contains("assistive") || lower.contains("axistrusted") {
            return PermissionRecoveryTarget(
                paneTarget: "accessibility",
                title: "Accessibility permission needed",
                detail: "Allow Soteria in System Settings to interact with desktop apps.",
                iconName: "figure.walk.circle"
            )
        }
        if lower.contains("microphone") || lower.contains("mic permission") || lower.contains("audio input") {
            return PermissionRecoveryTarget(
                paneTarget: "microphone",
                title: "Microphone permission needed",
                detail: "Allow Soteria in System Settings to use voice input.",
                iconName: "mic.slash"
            )
        }
        return nil
    }

    public var activePermissionRecovery: PermissionRecoveryTarget? {
        guard let err = lastErrorMessage, err != dismissedPermissionRecoveryError else { return nil }
        return Self.detectMissingPermission(in: err)
    }

    public func dismissPermissionRecovery() {
        dismissedPermissionRecoveryError = lastErrorMessage
    }

    @Published public var pendingApproval: ApprovalPrompt?
    @Published public var showSettings: Bool = false
    @Published public var showOnboarding: Bool = false
    @Published public var settingsInitialTab: SettingsTab = .general
    @Published public var hasCompletedOnboarding: Bool {
        didSet {
            defaults.set(hasCompletedOnboarding, forKey: "soteria.hasCompletedOnboarding")
        }
    }
    @Published public var preferredUserName: String {
        didSet {
            defaults.set(preferredUserName, forKey: "soteria.preferredUserName")
        }
    }
    @Published public var showChangesDrawer: Bool = false {
        didSet {
            guard !isSyncingInspectorFlags else { return }
            isSyncingInspectorFlags = true
            if showChangesDrawer {
                inspectorTab = .changes
                isInspectorVisible = true
                showBrowserDrawer = false
            } else if inspectorTab == .changes && !showBrowserDrawer {
                isInspectorVisible = false
            }
            isSyncingInspectorFlags = false
        }
    }
    @Published public var showBrowserDrawer: Bool = false {
        didSet {
            guard !isSyncingInspectorFlags else { return }
            isSyncingInspectorFlags = true
            if showBrowserDrawer {
                inspectorTab = .browser
                isInspectorVisible = true
                showChangesDrawer = false
            } else if inspectorTab == .browser && !showChangesDrawer {
                isInspectorVisible = false
            }
            isSyncingInspectorFlags = false
        }
    }
    @Published public var isInspectorVisible: Bool = false {
        didSet {
            guard !isSyncingInspectorFlags else { return }
            isSyncingInspectorFlags = true
            if isInspectorVisible {
                showChangesDrawer = (inspectorTab == .changes)
                showBrowserDrawer = (inspectorTab == .browser)
            } else {
                showChangesDrawer = false
                showBrowserDrawer = false
            }
            isSyncingInspectorFlags = false
        }
    }
    @Published public var inspectorTab: RightInspectorTab = .changes {
        didSet {
            guard !isSyncingInspectorFlags, isInspectorVisible else { return }
            isSyncingInspectorFlags = true
            showChangesDrawer = (inspectorTab == .changes)
            showBrowserDrawer = (inspectorTab == .browser)
            isSyncingInspectorFlags = false
        }
    }
    private var isSyncingInspectorFlags = false
    @Published public var pinnedSessionIDs: Set<String> {
        didSet { defaults.set(Array(pinnedSessionIDs).sorted(), forKey: "soteria.pinnedSessionIDs") }
    }

    public func togglePinSession(_ sessionID: String) {
        if pinnedSessionIDs.contains(sessionID) {
            pinnedSessionIDs.remove(sessionID)
        } else {
            pinnedSessionIDs.insert(sessionID)
        }
    }

    public var connectedMCPCount: Int {
        mcpServers.filter { $0.status.lowercased().contains("connect") }.count
    }

    public func copyDiagnosticsReport() {
        var lines: [String] = [
            "Soteria v0.19.0-beta.4",
            "Theme: \(themePreset.rawValue) (\(appearance.rawValue))",
            "Permission mode: \(permissionMode.title)",
            "Active model: \(activeModelLabel) (\(activeEffort))",
            "Workspace: \(activeSession?.workspaceRoot ?? "Standalone chat")",
            "Screen Recording: \(privacy.screenRecordingGranted ? "granted" : "missing")",
            "Accessibility: \(privacy.accessibilityGranted ? "granted" : "missing")",
            "Microphone: \(privacy.microphoneStatus.rawValue)",
            "Speech Recognition: \(privacy.speechRecognitionStatus.rawValue)",
            "MCP servers: \(connectedMCPCount)/\(mcpServers.count) connected",
            "Plugins: \(plugins.filter(\.enabled).count)/\(plugins.count) enabled",
        ]
        if let snap = runtimeInspection {
            lines.append("Runtime readiness: \(snap.readiness) — \(snap.summary)")
        }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(lines.joined(separator: "\n"), forType: .string)
        showToast("Diagnostics copied", durationMs: 1600)
    }

    @Published public var showCommandPalette: Bool = false
    @Published public var fullscreenPreviewImage: FullscreenImagePreviewItem? = nil
    @Published public var activeComposerPopover: ComposerPopoverKind?
    @Published public var showModelPicker: Bool = false {
        didSet {
            if showModelPicker {
                if activeComposerPopover != .modelEffort {
                    activeComposerPopover = .modelEffort
                }
            } else if activeComposerPopover == .modelEffort {
                activeComposerPopover = nil
            }
        }
    }
    @Published public var interactionFeedback: String?
    @Published public var sidebarSearchQuery: String = ""

    @Published public var slashCommands: [SlashCommandItem] = AppState.builtInUISlashCommands
    @Published public var modelGroups: [ModelCatalogGroup] = []
    @Published public var isRefreshingModels: Bool = false
    private var lastLiveModelRefreshAt: Date?
    private var streamFlushTask: Task<Void, Never>?
    private var lastCoalescedFlushTime: CFAbsoluteTime = 0
    private static let streamFlushInterval: CFAbsoluteTime = 0.030

    private func scheduleCoalescedStreamSync() {
        let now = CFAbsoluteTimeGetCurrent()
        let elapsed = now - lastCoalescedFlushTime
        if elapsed >= Self.streamFlushInterval && streamFlushTask == nil {
            lastCoalescedFlushTime = now
            var tx = Transaction(animation: nil)
            tx.disablesAnimations = true
            withTransaction(tx) {
                syncActiveSessionLiveState()
            }
            return
        }
        guard streamFlushTask == nil else { return }
        let remainingMs = max(1, Int(((Self.streamFlushInterval - elapsed) * 1000).rounded(.up)))
        streamFlushTask = Task { @MainActor [weak self] in
            try? await Task.sleep(for: .milliseconds(remainingMs))
            guard let self, !Task.isCancelled else { return }
            self.streamFlushTask = nil
            self.lastCoalescedFlushTime = CFAbsoluteTimeGetCurrent()
            var tx = Transaction(animation: nil)
            tx.disablesAnimations = true
            withTransaction(tx) {
                self.syncActiveSessionLiveState()
            }
        }
    }

    private func flushStreamSyncImmediately() {
        streamFlushTask?.cancel()
        streamFlushTask = nil
        lastCoalescedFlushTime = 0
        var tx = Transaction(animation: nil)
        tx.disablesAnimations = true
        withTransaction(tx) {
            syncActiveSessionLiveState()
        }
    }

    private final class SessionLiveTurnState {
        var isStreaming: Bool = true
        var snapshotMessages: [ChatMessage] = []
        var streamingAssistantText: String = ""
        var liveTools: [ToolActivity] = []
        var liveTimeline: [TimelineEntry] = []
        var liveVisualBlocks: [VisualBlock] = []
        var liveRuntimeInspection: RuntimeInspectionSnapshotModel?
        var pendingApproval: ApprovalPrompt?
        var lastErrorMessage: String?
        var activeTurnClockStart: ContinuousClock.Instant?
        var lastTurnDurationMs: Int?
        var uiLifecycle = UiLifecycleManager()

        func beginFreshTurnTimer() {
            activeTurnClockStart = ContinuousClock.now
            lastTurnDurationMs = nil
        }

        @discardableResult
        func endTurnTimerAndCleanup() -> Int? {
            let elapsedMs: Int? = activeTurnClockStart.map { start in
                let d = start.duration(to: ContinuousClock.now)
                let ms = (d.components.seconds * 1000) + (d.components.attoseconds / 1_000_000_000_000_000)
                return max(0, Int(ms))
            }
            activeTurnClockStart = nil
            lastTurnDurationMs = elapsedMs
            for idx in liveTimeline.indices {
                if case .thought(var block) = liveTimeline[idx], block.isStreaming {
                    block.isStreaming = false
                    block.startedAt = nil
                    liveTimeline[idx] = .thought(block)
                }
            }
            return elapsedMs
        }

        func finishAnyStreamingThought() {
            for idx in liveTimeline.indices {
                if case .thought(var block) = liveTimeline[idx], block.isStreaming {
                    block.isStreaming = false
                    if block.durationMs == nil, let startedAt = block.startedAt {
                        block.durationMs = max(1, Int(Date().timeIntervalSince(startedAt) * 1000))
                    }
                    block.startedAt = nil
                    liveTimeline[idx] = .thought(block)
                }
            }
        }
    }

    public static let wingmanSessionID = "__wingman_standalone__"

    private var sessionStreams: [String: SessionLiveTurnState] = [:]

    private func syncActiveSessionLiveState() {
        streamingSessionIDs = Set(
            sessionStreams.compactMap { key, val in
                (key != Self.wingmanSessionID && val.isStreaming) ? key : nil
            }
        )
        approvalSessionIDs = Set(
            sessionStreams.compactMap { key, val in
                (key != Self.wingmanSessionID && val.pendingApproval != nil) ? key : nil
            }
        )

        if let wLive = sessionStreams[Self.wingmanSessionID] {
            isWingmanStreaming = wLive.isStreaming
            wingmanStreamingReply = wLive.streamingAssistantText
            wingmanLiveTools = wLive.liveTools
            wingmanPendingApproval = wLive.pendingApproval
            if let err = wLive.lastErrorMessage {
                wingmanErrorMessage = err
            }
        } else if activeWingmanFlowID.isEmpty {
            isWingmanStreaming = false
            wingmanStreamingReply = ""
            wingmanLiveTools = []
            wingmanPendingApproval = nil
        }

        if let sid = activeSession?.id, sid != Self.wingmanSessionID, let live = sessionStreams[sid] {
            isStreaming = live.isStreaming
            streamingAssistantText = live.streamingAssistantText
            liveTools = live.liveTools
            liveTimeline = live.liveTimeline
            liveVisualBlocks = live.liveVisualBlocks
            liveRuntimeInspection = live.liveRuntimeInspection
            pendingApproval = live.pendingApproval
            if let err = live.lastErrorMessage {
                lastErrorMessage = err
            }
        } else {
            isStreaming = false
            streamingAssistantText = ""
            liveTools = []
            liveTimeline = []
            liveVisualBlocks = []
            liveRuntimeInspection = nil
            pendingApproval = nil
        }
    }

    @Published public var workspaceDiff: WorkspaceDiffReport?
    @Published public var agentDiff: WorkspaceDiffReport?
    @Published public var diffScope: String = "uncommitted"

    public static func shouldShowDiffBadge(added: Int, removed: Int) -> Bool {
        added > 0 || removed > 0
    }

    public static func preferredDiffScope(hasAgentChanges: Bool) -> String {
        hasAgentChanges ? "agent" : "uncommitted"
    }

    public var activeThreadAgentAdded: Int {
        if let agentDiff { return agentDiff.totalAdded }
        return activeSession?.agentAdded ?? 0
    }

    public var activeThreadAgentRemoved: Int {
        if let agentDiff { return agentDiff.totalRemoved }
        return activeSession?.agentRemoved ?? 0
    }

    public var hasActiveThreadAgentChanges: Bool {
        Self.shouldShowDiffBadge(added: activeThreadAgentAdded, removed: activeThreadAgentRemoved)
    }

    public var displayedDiffReport: WorkspaceDiffReport? {
        diffScope == "agent" ? agentDiff : workspaceDiff
    }
    @Published public var isLoadingDiff: Bool = false

    @Published public var runningApps: [RunningWindowApp] = []
    @Published public var selectedTargetApp: RunningWindowApp?
    @Published public var preferBackgroundControl: Bool = true
    @Published public var isOverlayPaused: Bool = false
    @Published public var isDictating: Bool = false

    @Published public var isWingmanActive: Bool = false
    @Published public var wingmanCompactOrbMode: Bool = false
    @Published public var wingmanDraftPrompt: String = ""
    @Published public var isWingmanStreaming: Bool = false
    @Published public var wingmanStreamingReply: String = ""
    @Published public var wingmanLiveTools: [ToolActivity] = []
    @Published public var wingmanPendingApproval: ApprovalPrompt?
    @Published public var wingmanErrorMessage: String?
    @Published public var showWingmanWorkLog: Bool = false
    @Published public var wingmanWorkRecords: [WingmanWorkRecord] = []
    @Published public var wingmanLatency: WingmanLatencySnapshot = .init()
    private var wingmanStepDurationSamples: [Int] = []
    @Published public var wingmanStatusLine: String = "Ready"
    @Published public var wingmanReplyDismissed: Bool = false
    @Published public var dictationAudioLevel: CGFloat = 0
    @Published public var wingmanTaskPhase: WingmanTaskPhase = .idle
    @Published public var wingmanTaskGoal: String = ""
    @Published public var wingmanCurrentStepLabel: String = ""
    @Published public var wingmanCompletedSteps: [String] = []
    @Published public var wingmanTaskStartedAt: Date? = nil
    @Published public var showWingmanStatusCard: Bool = false
    /// Thread-safe cancellation signal polled by `WingmanDesktopExecutor` / `ClickPhysics`
    /// so `stop` / `Esc` / pause aborts mid-glide, mid-press (with `defer` safety `mouseUp`),
    /// or mid-typing instantaneously.
    public final class AtomicFlag: @unchecked Sendable {
        private let lock = NSLock()
        private var _value: Bool = false
        public var value: Bool {
            get { lock.withLock { _value } }
            set { lock.withLock { _value = newValue } }
        }
        public init(_ initial: Bool = false) { _value = initial }
    }
    private let wingmanActionCancelled = AtomicFlag(false)
    private var isUpdatingDraftFromVoice: Bool = false
    @Published public private(set) var lastWingmanTurnWasTyped: Bool = false

    /// Immediately stops/disarms `VoiceDictationManager` when the user types or pastes into a
    /// text input so live dictation cannot race with, overwrite, or auto-submit over typed text.
    public func disarmVoiceForTyping() {
        guard isDictating || voice.isListening || voice.isContinuousSession else {
            return
        }
        voice.stop { [weak self] listening in
            guard let self else { return }
            self.isDictating = listening
            self.dictationAudioLevel = 0
        }
        isDictating = false
        dictationAudioLevel = 0
        wingmanPartialTranscript = ""
        if wingmanTaskPhase == .listening {
            wingmanTaskPhase = .idle
            wingmanStatusLine = "Ready"
        }
    }

    public func notifyUserEditedWingmanDraft() {
        guard !isUpdatingDraftFromVoice else { return }
        if !wingmanDraftPrompt.isEmpty {
            disarmVoiceForTyping()
        }
    }

    public func notifyUserEditedChatDraft() {
        guard !isUpdatingDraftFromVoice else { return }
        if !draftPrompt.isEmpty {
            disarmVoiceForTyping()
        }
    }
    @Published public var wingmanContinuousVoice: Bool {
        didSet {
            defaults.set(wingmanContinuousVoice, forKey: "soteria.wingmanContinuousVoice")
        }
    }
    @Published public var wingmanPrivacyShieldEnabled: Bool {
        didSet {
            defaults.set(wingmanPrivacyShieldEnabled, forKey: "soteria.wingmanPrivacyShieldEnabled")
            screenStream.shieldSensitiveWindows = wingmanPrivacyShieldEnabled
        }
    }
    @Published public var wingmanShortcutEnabled: Bool {
        didSet {
            defaults.set(wingmanShortcutEnabled, forKey: "soteria.wingmanShortcutEnabled")
            overlay.enableControlSpaceShortcut = wingmanShortcutEnabled
        }
    }
    @Published public var wingmanInputMode: WingmanInputMode {
        didSet {
            defaults.set(wingmanInputMode.rawValue, forKey: "soteria.wingmanInputMode")
            voice.inputMode = wingmanInputMode
        }
    }
    @Published public var wingmanSTTEngine: WingmanSTTEngine {
        didSet {
            defaults.set(wingmanSTTEngine.rawValue, forKey: "soteria.wingmanSTTEngine")
            voice.sttEngine = wingmanSTTEngine
            wingmanSTTEngineLabel = wingmanSTTEngine.shortLabel
        }
    }
    @Published public var wingmanSelectedMicID: String? {
        didSet {
            if let id = wingmanSelectedMicID, !id.isEmpty {
                defaults.set(id, forKey: "soteria.wingmanSelectedMicID")
            } else {
                defaults.removeObject(forKey: "soteria.wingmanSelectedMicID")
            }
        }
    }
    @Published public var wingmanEndpointSilenceSeconds: TimeInterval {
        didSet {
            let clamped = VoiceDictationManager.clampEndpointSilence(wingmanEndpointSilenceSeconds)
            if clamped != wingmanEndpointSilenceSeconds {
                wingmanEndpointSilenceSeconds = clamped
                return
            }
            defaults.set(clamped, forKey: "soteria.wingmanEndpointSilenceSeconds")
            voice.setEndpointSilenceSeconds(clamped)
        }
    }
    @Published public var wingmanVADSensitivity: Float {
        didSet {
            let clamped = min(max(wingmanVADSensitivity, 0.0), 1.0)
            if clamped != wingmanVADSensitivity {
                wingmanVADSensitivity = clamped
                return
            }
            defaults.set(clamped, forKey: "soteria.wingmanVADSensitivity")
            voice.vadSensitivity = clamped
        }
    }
    @Published public var wingmanCustomVocabulary: String {
        didSet {
            defaults.set(wingmanCustomVocabulary, forKey: "soteria.wingmanCustomVocabulary")
            syncWingmanVoiceVocabulary()
        }
    }
    @Published public var wingmanTTSEnabled: Bool {
        didSet {
            defaults.set(wingmanTTSEnabled, forKey: "soteria.wingmanTTSEnabled")
            speech.setMuted(!wingmanTTSEnabled)
            if !wingmanTTSEnabled {
                speech.stopSpeaking()
            }
        }
    }
    @Published public var wingmanTTSVoiceID: String? {
        didSet {
            if let id = wingmanTTSVoiceID, !id.isEmpty {
                defaults.set(id, forKey: "soteria.wingmanTTSVoiceID")
            } else {
                defaults.removeObject(forKey: "soteria.wingmanTTSVoiceID")
            }
            speech.selectedVoiceIdentifier = wingmanTTSVoiceID
        }
    }
    @Published public var wingmanTTSSpeechRate: Float {
        didSet {
            let clamped = min(max(wingmanTTSSpeechRate, AVSpeechUtteranceMinimumSpeechRate), AVSpeechUtteranceMaximumSpeechRate)
            if clamped != wingmanTTSSpeechRate {
                wingmanTTSSpeechRate = clamped
                return
            }
            defaults.set(clamped, forKey: "soteria.wingmanTTSSpeechRate")
            speech.speechRate = clamped
        }
    }
    @Published public var wingmanOverlayVisible: Bool {
        didSet {
            defaults.set(wingmanOverlayVisible, forKey: "soteria.wingmanOverlayVisible")
            if !wingmanOverlayVisible {
                overlay.deactivatePersistentSecondCursor()
                overlay.dismissOnScreenReply()
            }
        }
    }
    @Published public var wingmanShowControlDeck: Bool {
        didSet {
            defaults.set(wingmanShowControlDeck, forKey: "soteria.wingmanShowControlDeck")
        }
    }
    @Published public var wingmanShowTranscriptDrawer: Bool {
        didSet {
            defaults.set(wingmanShowTranscriptDrawer, forKey: "soteria.wingmanShowTranscriptDrawer")
        }
    }
    @Published public var wingmanTargetDisplayID: UInt32 {
        didSet {
            defaults.set(Int(wingmanTargetDisplayID), forKey: "soteria.wingmanTargetDisplayID")
        }
    }
    @Published public var wingmanSTTEndpointURL: String {
        didSet {
            defaults.set(wingmanSTTEndpointURL, forKey: "soteria.wingmanSTTEndpointURL")
        }
    }
    @Published public var wingmanSTTModel: String {
        didSet {
            defaults.set(wingmanSTTModel, forKey: "soteria.wingmanSTTModel")
        }
    }
    @Published public var wingmanSTTStatus: WingmanSTTStatus = .init()
    @Published public var wingmanPartialTranscript: String = ""
    @Published public var wingmanTranscriptHistory: [WingmanTranscriptEntry] = []
    @Published public var isWingmanMuted: Bool = false
    @Published public var wingmanSTTEngineLabel: String = "Enhanced"
    @Published public var wingmanIsTestingMic: Bool = false
    @Published public var wingmanMicTestResult: String = ""
    @Published public var wingmanMicTestLatencyMs: Int? = nil

    @Published public private(set) var activeWingmanFlowID: String = ""
    private var activeWingmanInstruction: String = ""
    private var activeWingmanStartedAt: Date?
    private var activeWingmanActions: [String] = []
    private var activeWingmanAppsUsed: [String] = []
    private var activeWingmanTargetRect: CGRect?
    private var presentWingmanOverlaysOnScreen: Bool = true

    @Published public var renameTargetSession: SessionItem?
    @Published public var renameDraft: String = ""
    @Published public var deleteTargetSession: SessionItem?

    @Published public var profiles: [ProviderAccountItem] = []
    @Published public var providerRoutes: [ProviderRouteOption] = []
    @Published public var mcpServers: [McpServerEntryItem] = []
    @Published public var plugins: [PluginEntryItem] = []
    @Published public var userMemory: UserMemorySnapshot = UserMemorySnapshot()
    @Published public var imageGenConfig: ImageGenSnapshot = ImageGenSnapshot()
    @Published public var usageSummary: UsageSummaryModel?
    @Published public var isLoadingUsage: Bool = false
    @Published public var computerUseSnapshot: ComputerUseSnapshotModel?
    @Published public var isLoadingComputerUse: Bool = false
    @Published public var isQualifyingComputerUse: Bool = false
    @Published public var configDir: String = ""
    @Published public var envModelSummary: String = "Configure model"
    @Published public var activeModelLabel: String = "No model"
    @Published public var activeSupportedEfforts: [String] = []
    @Published public var activeEffort: String {
        didSet {
            let normalized = activeEffort.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
            if !normalized.isEmpty {
                defaults.set(normalized, forKey: "soteria.reasoningEffort")
            }
        }
    }
    @Published public var permissionMode: PermissionModeOption {
        didSet {
            defaults.set(permissionMode.rawValue, forKey: "soteria.permissionMode")
        }
    }
    private var hasHydratedPermissionMode: Bool = false
    @Published public var sendOnCommandEnter: Bool {
        didSet { defaults.set(sendOnCommandEnter, forKey: "soteria.sendOnCommandEnter") }
    }
    @Published public var defaultPreferBackground: Bool {
        didSet {
            defaults.set(defaultPreferBackground, forKey: "soteria.defaultPreferBackground")
            preferBackgroundControl = defaultPreferBackground
        }
    }
    private var toastDismissTask: Task<Void, Never>?
    private var didAutoRestartDaemonForTCC: Bool = false
    private var deletedSessionIDs: Set<String> = []

    public let client = UDSClient()
    public let overlay = DesktopOverlayEngine()
    public let privacy = PrivacyPermissionChecker()
    public let voice = VoiceDictationManager()
    public let screenStream = LiveScreenStreamEngine()
    public let browser = EmbeddedBrowserEngine()

    public init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        self.hasCompletedOnboarding = defaults.bool(forKey: "soteria.hasCompletedOnboarding")
        self.preferredUserName = defaults.string(forKey: "soteria.preferredUserName") ?? ""
        let initialAppearance: SoteriaAppearance
        if let rawAppearance = defaults.string(forKey: "soteria.appearance") {
            initialAppearance = SoteriaAppearance(persistedRaw: rawAppearance)
        } else {
            initialAppearance = .auto
        }
        self.appearance = initialAppearance
        let initialPreset: SoteriaThemePreset
        if let rawPreset = defaults.string(forKey: "soteria.themePreset"),
           let savedPreset = SoteriaThemePreset(rawValue: rawPreset) {
            initialPreset = savedPreset
        } else {
            initialPreset = .obsidianGlass
        }
        self.themePreset = initialPreset
        SoteriaTheme.activePreset = initialPreset
        initialAppearance.applyToApplication()
        Self.applyPreviewAppearanceOverrideIfRequested()
        if defaults.object(forKey: "soteria.isSidebarVisible") == nil {
            self.isSidebarVisible = true
        } else {
            self.isSidebarVisible = defaults.bool(forKey: "soteria.isSidebarVisible")
        }
        if defaults.object(forKey: "soteria.sidebarWidth") == nil {
            self.sidebarWidth = Self.defaultSidebarWidth
        } else {
            self.sidebarWidth = Self.clampWidth(CGFloat(defaults.double(forKey: "soteria.sidebarWidth")), range: Self.sidebarWidthRange)
        }
        if defaults.object(forKey: "soteria.inspectorWidth") == nil {
            self.inspectorWidth = Self.defaultInspectorWidth
        } else {
            self.inspectorWidth = Self.clampWidth(CGFloat(defaults.double(forKey: "soteria.inspectorWidth")), range: Self.inspectorWidthRange)
        }
        let savedRoots = (defaults.stringArray(forKey: "soteria.expandedProjectRoots")) ?? []
        self.expandedProjectRoots = Set(savedRoots)
        let savedPins = (defaults.stringArray(forKey: "soteria.pinnedSessionIDs")) ?? []
        self.pinnedSessionIDs = Set(savedPins)
        if let rawEffort = defaults.string(forKey: "soteria.reasoningEffort"),
           !rawEffort.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            self.activeEffort = rawEffort.lowercased()
        } else {
            self.activeEffort = "medium"
        }
        if let rawMode = defaults.string(forKey: "soteria.permissionMode") {
            self.permissionMode = PermissionModeOption.fromWire(rawMode)
            self.hasHydratedPermissionMode = true
        } else {
            self.permissionMode = .allowBasic
            self.hasHydratedPermissionMode = false
        }
        self.sendOnCommandEnter = defaults.bool(forKey: "soteria.sendOnCommandEnter")
        let savedBg: Bool
        if defaults.object(forKey: "soteria.defaultPreferBackground") == nil {
            savedBg = true
        } else {
            savedBg = defaults.bool(forKey: "soteria.defaultPreferBackground")
        }
        self.defaultPreferBackground = savedBg
        self.preferBackgroundControl = savedBg
        if defaults.object(forKey: "soteria.wingmanContinuousVoice") == nil {
            self.wingmanContinuousVoice = false
        } else {
            self.wingmanContinuousVoice = defaults.bool(forKey: "soteria.wingmanContinuousVoice")
        }
        let initialShield: Bool
        if defaults.object(forKey: "soteria.wingmanPrivacyShieldEnabled") == nil {
            initialShield = true
        } else {
            initialShield = defaults.bool(forKey: "soteria.wingmanPrivacyShieldEnabled")
        }
        self.wingmanPrivacyShieldEnabled = initialShield
        if defaults.object(forKey: "soteria.wingmanShortcutEnabled") == nil {
            self.wingmanShortcutEnabled = true
        } else {
            self.wingmanShortcutEnabled = defaults.bool(forKey: "soteria.wingmanShortcutEnabled")
        }
        if let rawMode = defaults.string(forKey: "soteria.wingmanInputMode"),
           let parsedMode = WingmanInputMode(rawValue: rawMode) {
            self.wingmanInputMode = parsedMode
        } else {
            self.wingmanInputMode = .handsFree
        }
        if let rawEngine = defaults.string(forKey: "soteria.wingmanSTTEngine"),
           let parsedEngine = WingmanSTTEngine(rawValue: rawEngine) {
            self.wingmanSTTEngine = parsedEngine
        } else {
            self.wingmanSTTEngine = .appleEnhanced
        }
        self.wingmanSelectedMicID = defaults.string(forKey: "soteria.wingmanSelectedMicID")
        if defaults.object(forKey: "soteria.wingmanEndpointSilenceSeconds") == nil {
            self.wingmanEndpointSilenceSeconds = VoiceDictationManager.defaultEndpointSilenceSeconds
        } else {
            let stored = defaults.double(forKey: "soteria.wingmanEndpointSilenceSeconds")
            if !defaults.bool(forKey: "soteria.wingmanEndpointSilenceMigratedV3") && stored < 1.85 {
                self.wingmanEndpointSilenceSeconds = VoiceDictationManager.defaultEndpointSilenceSeconds
                defaults.set(VoiceDictationManager.defaultEndpointSilenceSeconds, forKey: "soteria.wingmanEndpointSilenceSeconds")
            } else {
                self.wingmanEndpointSilenceSeconds = VoiceDictationManager.clampEndpointSilence(stored)
            }
        }
        defaults.set(true, forKey: "soteria.wingmanEndpointSilenceMigratedV3")
        if defaults.object(forKey: "soteria.wingmanVADSensitivity") == nil {
            self.wingmanVADSensitivity = 0.55
        } else {
            self.wingmanVADSensitivity = min(max(defaults.float(forKey: "soteria.wingmanVADSensitivity"), 0.0), 1.0)
        }
        self.wingmanCustomVocabulary = defaults.string(forKey: "soteria.wingmanCustomVocabulary") ?? ""
        if defaults.object(forKey: "soteria.wingmanTTSEnabled") == nil {
            self.wingmanTTSEnabled = false
        } else {
            self.wingmanTTSEnabled = defaults.bool(forKey: "soteria.wingmanTTSEnabled")
        }
        self.wingmanTTSVoiceID = defaults.string(forKey: "soteria.wingmanTTSVoiceID")
        if defaults.object(forKey: "soteria.wingmanTTSSpeechRate") == nil {
            self.wingmanTTSSpeechRate = AVSpeechUtteranceDefaultSpeechRate
        } else {
            self.wingmanTTSSpeechRate = min(
                max(defaults.float(forKey: "soteria.wingmanTTSSpeechRate"), AVSpeechUtteranceMinimumSpeechRate),
                AVSpeechUtteranceMaximumSpeechRate
            )
        }
        if defaults.object(forKey: "soteria.wingmanOverlayVisible") == nil {
            self.wingmanOverlayVisible = true
        } else {
            self.wingmanOverlayVisible = defaults.bool(forKey: "soteria.wingmanOverlayVisible")
        }
        self.wingmanShowControlDeck = defaults.bool(forKey: "soteria.wingmanShowControlDeck")
        self.wingmanShowTranscriptDrawer = defaults.bool(forKey: "soteria.wingmanShowTranscriptDrawer")
        self.wingmanTargetDisplayID = UInt32(max(0, defaults.integer(forKey: "soteria.wingmanTargetDisplayID")))
        self.wingmanSTTEndpointURL = defaults.string(forKey: "soteria.wingmanSTTEndpointURL") ?? ""
        self.wingmanSTTModel = defaults.string(forKey: "soteria.wingmanSTTModel") ?? ""
        if let rawRecords = defaults.data(forKey: "soteria.wingmanWorkRecords"),
           let decodedRecords = try? JSONDecoder().decode([WingmanWorkRecord].self, from: rawRecords) {
            self.wingmanWorkRecords = decodedRecords
        } else {
            self.wingmanWorkRecords = []
        }
        screenStream.shieldSensitiveWindows = initialShield
        overlay.enableControlSpaceShortcut = self.wingmanShortcutEnabled

        voice.inputMode = self.wingmanInputMode
        voice.sttEngine = self.wingmanSTTEngine
        voice.selectedMicrophoneID = self.wingmanSelectedMicID
        voice.setEndpointSilenceSeconds(self.wingmanEndpointSilenceSeconds)
        voice.vadSensitivity = self.wingmanVADSensitivity
        self.wingmanSTTEngineLabel = self.wingmanSTTEngine.shortLabel
        speech.setMuted(!self.wingmanTTSEnabled)
        speech.selectedVoiceIdentifier = self.wingmanTTSVoiceID
        speech.speechRate = self.wingmanTTSSpeechRate
        syncWingmanVoiceVocabulary()

        voice.onPartialTranscript = { [weak self] partial in
            guard let self else { return }
            let hadText = !self.wingmanPartialTranscript.isEmpty
            self.wingmanPartialTranscript = partial
            self.wingmanSTTEngineLabel = self.voice.activeEngineLabel
            if self.isWingmanActive && (hadText != !partial.isEmpty) {
                self.refreshWingmanPanelLayout(focusInput: false)
            }
        }
        voice.sttTranscribeHandler = { [weak self] wavData, _ in
            guard let self else {
                throw NSError(domain: "SoteriaSTT", code: 1, userInfo: [NSLocalizedDescriptionKey: "App state unavailable."])
            }
            let engineWire = (self.wingmanSTTEngine == .localWhisper) ? "local_whisper" : "cloud_whisper"
            var params: [String: Any] = [
                "audio_base64": wavData.base64EncodedString(),
                "format": "wav",
                "engine": engineWire,
            ]
            let endpoint = self.wingmanSTTEndpointURL.trimmingCharacters(in: .whitespacesAndNewlines)
            if !endpoint.isEmpty {
                params["endpoint"] = endpoint
            }
            let model = self.wingmanSTTModel.trimmingCharacters(in: .whitespacesAndNewlines)
            if !model.isEmpty {
                params["model"] = model
            }
            let runningApps = NSWorkspace.shared.runningApplications
                .filter { $0.activationPolicy == .regular }
                .compactMap(\.localizedName)
            let combinedVocab = VoiceDictationManager.buildContextualVocabulary(
                extra: self.voice.contextualVocabulary,
                runningAppNames: runningApps
            )
            let vocab = combinedVocab.prefix(32).joined(separator: ", ")
            if !vocab.isEmpty {
                params["prompt"] = vocab
            }
            let resp = try await self.client.call("wingman.transcribe", params: params)
            let ok = (resp["ok"] as? Bool) ?? false
            let text = ((resp["text"] as? String) ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            if let used = resp["engine_used"] as? String, !used.isEmpty {
                self.wingmanSTTEngineLabel = used.replacingOccurrences(of: "cloud_whisper:", with: "Whisper · ")
                    .replacingOccurrences(of: "local_whisper:", with: "Local · ")
            }
            if !ok {
                let errMsg = (resp["message"] as? String) ?? "Transcription backend unavailable."
                throw NSError(domain: "SoteriaSTT", code: 2, userInfo: [NSLocalizedDescriptionKey: errMsg])
            }
            return text
        }

        overlay.onEmergencyStop = { [weak self] in
            Task { @MainActor [weak self] in
                guard let self else { return }
                if self.isWingmanStreaming {
                    await self.cancelWingmanTurn()
                }
                if self.isStreaming {
                    await self.cancelActiveTurn()
                }
            }
        }
        overlay.onPauseToggle = { [weak self] in
            Task { @MainActor [weak self] in
                self?.togglePauseOverlay()
            }
        }
        overlay.onToggleWingman = { [weak self] in
            Task { @MainActor [weak self] in
                self?.toggleWingman()
            }
        }
        overlay.onToggleVoiceOrb = { [weak self] in
            Task { @MainActor [weak self] in
                self?.toggleWingmanVoiceOrb()
            }
        }
        overlay.isActiveTaskRunning = { [weak self] in
            guard let self else { return false }
            return self.isWingmanStreaming || self.isStreaming
        }
        overlay.onToggleWorkLog = { [weak self] in
            Task { @MainActor [weak self] in
                guard let self else { return }
                self.showWingmanWorkLog.toggle()
                self.refreshWingmanPanelLayout(focusInput: false)
                self.syncWingmanCornerControls()
            }
        }
        overlay.onCloseWingman = { [weak self] in
            Task { @MainActor [weak self] in
                guard let self else { return }
                if self.isWingmanStreaming {
                    await self.cancelWingmanTurn()
                }
                self.exitWingman(expandMainWindow: false)
            }
        }
        overlay.onDismissReply = { [weak self] in
            Task { @MainActor [weak self] in
                self?.wingmanReplyDismissed = true
            }
        }
    }

    private static func applyPreviewAppearanceOverrideIfRequested() {
        guard let app = NSApp else { return }
        let args = ProcessInfo.processInfo.arguments
        if args.contains("--preview-dark") {
            app.appearance = NSAppearance(named: .darkAqua)
        } else if args.contains("--preview-light") {
            app.appearance = NSAppearance(named: .aqua)
        }
    }

    public func bootstrap() async {
        Self.applyPreviewAppearanceOverrideIfRequested()
        overlay.installEmergencyStopMonitor()
        privacy.refresh()
        if appActiveObserver == nil {
            appActiveObserver = NotificationCenter.default.addObserver(
                forName: NSApplication.didBecomeActiveNotification,
                object: nil,
                queue: .main
            ) { [weak self] _ in
                Task { @MainActor [weak self] in
                    guard let self else { return }
                    let hadAX = self.privacy.accessibilityGranted
                    let hadScreen = self.privacy.screenRecordingGranted
                    self.privacy.refresh()
                    let permJustGranted = (!hadAX && self.privacy.accessibilityGranted)
                        || (!hadScreen && self.privacy.screenRecordingGranted)
                    if permJustGranted {
                        self.didAutoRestartDaemonForTCC = false
                        if self.isWingmanActive && self.privacy.screenRecordingGranted {
                            self.screenStream.startStreaming()
                        }
                    }
                    if permJustGranted
                        || self.isInspectorVisible
                        || self.runtimeInspection != nil
                        || self.messages.contains(where: { $0.runtimeInspection != nil }) {
                        await self.refreshRuntimeInspection()
                    }
                }
            }
        }
        await client.setNotificationHandler { [weak self] params in
            Task { @MainActor [weak self] in
                self?.processNotification(params)
            }
        }
        await client.setHostRequestHandler { [weak self] method, params in
            guard let self else {
                throw UDSFramingError.eof
            }
            return try await self.handleDaemonHostRequest(method: method, params: params)
        }
        do {
            do {
                try await client.ensureConnected()
            } catch {
                // Retry once after a brief delay to handle daemon restart races (e.g. post-pkill launch).
                try? await Task.sleep(for: .milliseconds(250))
                try await client.ensureConnected()
            }
            connectionError = nil
            await refreshSidebar()
            await refreshSettings()
            await refreshUserMemory()
            await refreshSlashCommands()
            await refreshModelCatalog(live: false)
            await refreshImageGenConfig()
            if !activeEffort.isEmpty, activeSupportedEfforts.contains(activeEffort.lowercased()) {
                _ = try? await client.call("models.set_effort", params: [
                    "effort": activeEffort.lowercased(),
                    "session_id": activeSession?.id ?? "",
                ])
            }
            runningApps = await overlay.fetchControllableApps()

            if CommandLine.arguments.contains("--reset-onboarding") {
                await resetHistoryAndOnboarding(presentOnboarding: true)
            } else if activeSession == nil {
                if CommandLine.arguments.contains("--changes"),
                   let gitProj = projects.first(where: { $0.diffFiles > 0 }),
                   let gitSess = gitProj.sessions.first {
                    await selectSession(gitSess.id)
                    await refreshWorkspaceDiff()
                    showChangesDrawer = true
                } else {
                    // Always launch into a clean, fresh New Chat greeting screen while keeping
                    // recent projects & chats one click away in the sidebar.
                    await createStandaloneChat()
                    if expandedProjectRoots.isEmpty, let firstRoot = projects.first?.root {
                        expandedProjectRoots.insert(firstRoot)
                    }
                }
            }
            let isRunningTests = ProcessInfo.processInfo.environment["XCTestConfigurationFilePath"] != nil
            let isWingmanPreview = CommandLine.arguments.contains("--wingman")
                || CommandLine.arguments.contains("--wingman-deck")
            if !hasCompletedOnboarding && !isRunningTests && !isWingmanPreview {
                showOnboarding = true
            }
            if CommandLine.arguments.contains("--inspect-runtime") {
                openSettings(tab: .advanced)
            }
            if CommandLine.arguments.contains("--model-picker") {
                showModelPicker = true
            }
            if CommandLine.arguments.contains("--slash-demo") {
                draftPrompt = "/"
            }
            if CommandLine.arguments.contains("--settings-providers") {
                openSettings(tab: .accounts)
            }
            if CommandLine.arguments.contains("--settings-computer-use") {
                openSettings(tab: .computerUse)
            }
            if CommandLine.arguments.contains("--settings-usage") {
                openSettings(tab: .usage)
            }
            if CommandLine.arguments.contains("--wingman-deck") {
                let prevDeck = defaults.object(forKey: "soteria.wingmanShowControlDeck")
                let prevDrawer = defaults.object(forKey: "soteria.wingmanShowTranscriptDrawer")
                enterWingman()
                disarmVoiceForTyping()
                wingmanCompactOrbMode = false
                wingmanShowControlDeck = true
                wingmanShowTranscriptDrawer = true
                wingmanPartialTranscript = "Open Chrome and check the latest release notes…"
                wingmanSTTEngineLabel = "Enhanced"
                wingmanTranscriptHistory = [
                    WingmanTranscriptEntry(
                        role: .user,
                        text: "Switch to Chrome and check Soteria build status",
                        targetApp: "Google Chrome",
                        latencyMs: 214,
                        engine: "Whisper · groq",
                        canRetry: true
                    ),
                    WingmanTranscriptEntry(
                        role: .action,
                        text: "Focused Google Chrome window",
                        targetApp: "Google Chrome",
                        latencyMs: 42
                    ),
                    WingmanTranscriptEntry(
                        role: .assistant,
                        text: "Build is green on main — all 81 Swift tests and 271 Rust tests pass.",
                        targetApp: "Google Chrome",
                        latencyMs: 1180
                    ),
                ]
                if let prevDeck {
                    defaults.set(prevDeck, forKey: "soteria.wingmanShowControlDeck")
                } else {
                    defaults.removeObject(forKey: "soteria.wingmanShowControlDeck")
                }
                if let prevDrawer {
                    defaults.set(prevDrawer, forKey: "soteria.wingmanShowTranscriptDrawer")
                } else {
                    defaults.removeObject(forKey: "soteria.wingmanShowTranscriptDrawer")
                }
                refreshWingmanPanelLayout(focusInput: false)
            } else if CommandLine.arguments.contains("--wingman") {
                enterWingman()
            }
        } catch {
            connectionError = error.localizedDescription
        }
    }

    public func shutdown() async {
        if let obs = appActiveObserver {
            NotificationCenter.default.removeObserver(obs)
            appActiveObserver = nil
        }
        screenStream.stopStreaming()
        voice.stop { [weak self] listening in self?.isDictating = listening }
        overlay.removeEmergencyStopMonitor()
        overlay.hideAll()
        await client.shutdown()
    }

    public func refreshSidebar() async {
        do {
            let res = try await client.call("workspace.list", params: ["limit": 100])
            let rawProjects = (res["projects"] as? [[String: Any]]) ?? []
            let rawChats = (res["chats"] as? [[String: Any]]) ?? []

            let decodedProjects: [ProjectFolder] = rawProjects.compactMap { p in
                guard let root = p["root"] as? String, let name = p["name"] as? String else { return nil }
                let branch = p["branch"] as? String
                let dAdd = (p["diff_added"] as? Int) ?? 0
                let dRem = (p["diff_removed"] as? Int) ?? 0
                let dFiles = (p["diff_files"] as? Int) ?? 0
                let aAdd = (p["agent_added"] as? Int) ?? 0
                let aRem = (p["agent_removed"] as? Int) ?? 0
                let aFiles = (p["agent_files"] as? Int) ?? 0
                let sessArr = (p["sessions"] as? [[String: Any]]) ?? []
                let items = sessArr.compactMap(decodeSessionItem)
                return ProjectFolder(
                    root: root,
                    name: name,
                    branch: branch,
                    diffAdded: dAdd,
                    diffRemoved: dRem,
                    diffFiles: dFiles,
                    agentAdded: aAdd,
                    agentRemoved: aRem,
                    agentFiles: aFiles,
                    sessions: items
                )
            }
            self.projects = decodedProjects
            self.standaloneChats = rawChats.compactMap(decodeSessionItem)
            self.connectionError = nil
        } catch {
            connectionError = error.localizedDescription
        }
    }

    public func showToast(_ message: String, durationMs: Int = 2600) {
        toastDismissTask?.cancel()
        interactionFeedback = message
        toastDismissTask = Task { @MainActor [weak self] in
            try? await Task.sleep(for: .milliseconds(durationMs))
            guard !Task.isCancelled else { return }
            self?.interactionFeedback = nil
        }
    }

    public func handleDaemonHostRequest(method: String, params: [String: Any]) async throws -> [String: Any] {
        switch method {
        case "browser.search":
            // When the Browser drawer is closed, WKWebView is unparented and throttled by AppKit.
            // Return immediately so Rust falls back straight to direct HTTP search instead of
            // hanging for 30s on an offscreen navigation.
            guard browser.webView.window != nil else {
                throw UDSFramingError.rpcError(
                    code: -32001,
                    message: "Embedded browser panel is closed; use HTTP fallback"
                )
            }
            let query = (params["query"] as? String) ?? ""
            let maxResults = (params["max_results"] as? Int) ?? 5
            let outcome = try await browser.browserSearch(query: query, maxResults: maxResults)
            if outcome.challengeRequired {
                showToast("Site requires verification — open Browser drawer")
            }
            return outcome.toDictionary()
        case "browser.fetch":
            let url = (params["url"] as? String) ?? ""
            let offset = (params["offset"] as? Int) ?? 0
            let maxChars = (params["max_chars"] as? Int) ?? 12_000
            let outcome = try await browser.browserFetch(url: url, offset: offset, maxChars: maxChars)
            if outcome.challengeRequired {
                showToast("Site requires verification — open Browser drawer")
            }
            return outcome.toDictionary()
        case "wingman.execute":
            let cancelFlag = self.wingmanActionCancelled
            let result = await WingmanDesktopExecutor.execute(
                params: params,
                overlay: overlay,
                screenStream: screenStream,
                presentOverlays: presentWingmanOverlaysOnScreen && !isOverlayPaused,
                isCancelled: { cancelFlag.value }
            )
            recordWingmanTelemetry(from: result, recordSample: true)
            return result
        default:
            throw UDSFramingError.rpcError(code: -32601, message: "Unknown host capability: \(method)")
        }
    }

    public func recordWingmanTelemetryForTesting(_ dict: [String: Any], recordSample: Bool = false) {
        recordWingmanTelemetry(from: dict, recordSample: recordSample)
    }

    public nonisolated static func resolveWingmanErrorMessage(
        rawMessage: String,
        errorKind: String,
        stuckLoop: Bool
    ) -> (displayMessage: String, shouldShowOnScreen: Bool, isCancelled: Bool) {
        let trimmed = rawMessage.trimmingCharacters(in: .whitespacesAndNewlines)
        let kind = errorKind.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let isStuckLoop = stuckLoop || kind == "stuck_loop"
        let parsed = AppState.parseProviderError(trimmed)
        let lowerRaw = trimmed.lowercased()
        let isCancelled = parsed.isCancelled
            || kind == "cancelled"
            || lowerRaw == "operation cancelled"
            || lowerRaw == "operation canceled"
        let displayMsg: String = {
            if isStuckLoop {
                return trimmed.isEmpty ? "Paused after repeating the same action without screen change." : trimmed
            }
            if kind == "timeout" && isCancelled {
                return "Action timed out before completing."
            }
            if kind == "permission_denied" {
                return trimmed.isEmpty ? "A macOS permission is required in System Settings." : trimmed
            }
            if kind == "target_drift" {
                return trimmed.isEmpty ? "The target window moved or changed before the action ran." : trimmed
            }
            if kind == "transport" {
                return trimmed.isEmpty ? "Lost connection to the Soteria background service." : trimmed
            }
            return parsed.message.isEmpty ? trimmed : parsed.message
        }()
        let lower = displayMsg.lowercased()
        let shouldShow = isStuckLoop
            || kind == "permission_denied"
            || kind == "timeout"
            || lower.contains("api key")
            || lower.contains("no provider")
            || lower.contains("401")
            || lower.contains("403")
            || lower.contains("404")
            || lower.contains("spending cap")
            || lower.contains("quota")
        return (displayMsg, shouldShow && (!isCancelled || kind == "timeout" || isStuckLoop), isCancelled)
    }

    private func recordWingmanTelemetry(from dict: [String: Any], recordSample: Bool = false) {
        func intValue(_ key: String) -> Int? {
            if let v = dict[key] as? Int { return v }
            if let v = dict[key] as? NSNumber { return v.intValue }
            return nil
        }

        let captureMs = intValue("capture_ms")
        let modelMs = intValue("model_ms")
        let execMs = intValue("exec_ms")
        let settleMs = intValue("settle_ms")
        let batchedCount = intValue("batched_count")
        let frameReused = dict["frame_reused"] as? Bool
        let reason = (dict["reason"] as? String) ?? (dict["error_kind"] as? String)
        let targetApp = (dict["target_app"] as? String) ?? (dict["app_used"] as? String)

        let hadAny = captureMs != nil || modelMs != nil || execMs != nil || settleMs != nil
            || batchedCount != nil || frameReused != nil || reason != nil || targetApp != nil
        guard hadAny else { return }

        var snap = wingmanLatency
        if let captureMs, captureMs >= 0 { snap.lastCaptureMs = captureMs }
        if let modelMs, modelMs >= 0 { snap.lastModelMs = modelMs }
        if let execMs, execMs >= 0 { snap.lastExecMs = execMs }
        if let settleMs, settleMs >= 0 { snap.lastSettleMs = settleMs }
        if let batchedCount, batchedCount > 0 { snap.lastBatchedCount = batchedCount }
        if recordSample, let frameReused {
            snap.totalFrames += 1
            if frameReused { snap.reusedFrames += 1 }
        }
        if let reason, !reason.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            snap.lastReason = reason
        }
        if let targetApp, !targetApp.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            snap.lastTargetApp = targetApp
        }

        if recordSample {
            let stepMs = [captureMs, modelMs, execMs, settleMs].compactMap { $0 }.reduce(0, +)
            if stepMs > 0 {
                wingmanStepDurationSamples.append(stepMs)
                if wingmanStepDurationSamples.count > 20 {
                    wingmanStepDurationSamples.removeFirst(wingmanStepDurationSamples.count - 20)
                }
                snap.sampleCount = wingmanStepDurationSamples.count
                snap.avgStepMs = wingmanStepDurationSamples.reduce(0, +) / max(1, wingmanStepDurationSamples.count)
            }
        }
        if snap != wingmanLatency {
            snap.updatedAt = Date()
            wingmanLatency = snap
        }
    }

    public func refreshSettings() async {
        do {
            let res = try await client.call("settings.get", params: [:])
            if let dir = res["config_dir"] as? String {
                self.configDir = dir
            }
            let rawProfiles = (res["profiles"] as? [[String: Any]]) ?? []
            self.profiles = rawProfiles.compactMap { d in
                guard let id = d["id"] as? String,
                      let name = d["name"] as? String,
                      let provider = d["provider"] as? String,
                      let endpoint = d["endpoint"] as? String,
                      let model = d["model"] as? String else { return nil }
                return ProviderAccountItem(
                    id: id,
                    name: name,
                    provider: provider,
                    endpoint: endpoint,
                    model: model,
                    credentialMode: (d["credential_mode"] as? String) ?? "none",
                    hasKey: (d["has_key"] as? Bool) ?? false,
                    active: (d["active"] as? Bool) ?? false
                )
            }
            let rawMcp = (res["mcp_servers"] as? [[String: Any]]) ?? []
            self.mcpServers = rawMcp.compactMap { d in
                guard let name = d["name"] as? String else { return nil }
                return McpServerEntryItem(
                    name: name,
                    status: (d["status"] as? String) ?? "Disconnected",
                    toolCount: (d["tool_count"] as? Int) ?? 0
                )
            }
            let rawPlugins = (res["plugins"] as? [[String: Any]]) ?? []
            self.plugins = rawPlugins.compactMap { d in
                guard let name = d["name"] as? String else { return nil }
                return PluginEntryItem(
                    name: name,
                    version: (d["version"] as? String) ?? "",
                    description: (d["description"] as? String) ?? "",
                    enabled: (d["enabled"] as? Bool) ?? true
                )
            }
            if let active = profiles.first(where: { $0.active }) {
                activeModelLabel = shortModelLabel(active.model)
                envModelSummary = "\(active.name) · \(active.model)"
            } else if let env = res["env_provider"] as? [String: Any],
                      let model = env["model"] as? String {
                activeModelLabel = shortModelLabel(model)
                envModelSummary = model
            }
        } catch {
            // Non-fatal during startup
        }
        await refreshProviderRoutes()
    }

    public func refreshProviderRoutes() async {
        do {
            let res = try await client.call("settings.provider_routes", params: [:])
            let raw = (res["routes"] as? [[String: Any]]) ?? []
            self.providerRoutes = raw.compactMap { r in
                guard let id = r["id"] as? String else { return nil }
                return ProviderRouteOption(
                    id: id,
                    displayName: (r["display_name"] as? String) ?? id,
                    endpoint: (r["endpoint"] as? String) ?? "",
                    model: (r["model"] as? String) ?? ""
                )
            }
            if let dir = res["config_dir"] as? String, !dir.isEmpty {
                self.configDir = dir
            }
        } catch {
            // Non-fatal during startup
        }
    }

    public static func inferProviderFromEndpoint(_ rawURL: String) -> (routeID: String, name: String, defaultModel: String)? {
        let trimmed = rawURL.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let url = URL(string: trimmed), let host = url.host?.lowercased(), !host.isEmpty else {
            return nil
        }
        let known: [(match: String, routeID: String, name: String, model: String)] = [
            ("integrate.api.nvidia.com", "nvidia-nim", "NVIDIA NIM", "deepseek-ai/deepseek-v4.1-flash"),
            ("api.openai.com", "openai", "OpenAI", "gpt-4o"),
            ("api.anthropic.com", "anthropic", "Anthropic", "claude-sonnet-4-6"),
            ("generativelanguage.googleapis.com", "gemini", "Google Gemini", "gemini-3.8-flash"),
            ("api.groq.com", "groq", "Groq", "openai/gpt-oss-120b"),
            ("openrouter.ai", "openrouter", "OpenRouter", "openai/gpt-4o"),
            ("api.deepseek.com", "deepseek", "DeepSeek", "deepseek-chat"),
            ("api.mistral.ai", "mistral", "Mistral", "mistral-large-latest"),
            ("api.x.ai", "xai", "xAI", "grok-3-mini"),
            ("api.fireworks.ai", "fireworks", "Fireworks", "accounts/fireworks/models/llama-v3p3-70b-instruct"),
            ("api.together.xyz", "together", "Together", "meta-llama/Llama-3.3-70B-Instruct-Turbo"),
            ("api.moonshot.cn", "moonshot", "Moonshot", "moonshot-v1-8k"),
            ("models.inference.ai.azure.com", "github-models", "GitHub Models", "gpt-4o"),
        ]
        if let hit = known.first(where: { host.contains($0.match) }) {
            return (hit.routeID, hit.name, hit.model)
        }
        if host == "localhost" || host == "127.0.0.1" {
            if url.port == 11434 { return ("ollama", "Ollama", "llama3.1:8b") }
            if url.port == 1234 { return ("lmstudio", "LM Studio", "local-model") }
            return ("custom", "Local Server", "")
        }
        let cleaned = host
            .replacingOccurrences(of: "api.", with: "")
            .split(separator: ".")
            .first
            .map(String.init) ?? host
        let titled = cleaned.prefix(1).uppercased() + cleaned.dropFirst()
        return ("custom", titled, "")
    }

    public struct ProviderActionError: LocalizedError {
        public let message: String
        public var errorDescription: String? { message }
    }

    public func testProviderDraft(
        routeID: String,
        endpoint: String,
        model: String,
        apiKey: String,
        profileID: String?
    ) async -> Result<[String], ProviderActionError> {
        do {
            var params: [String: Any] = [
                "route_id": routeID,
                "endpoint": endpoint.trimmingCharacters(in: .whitespacesAndNewlines),
                "model": model.trimmingCharacters(in: .whitespacesAndNewlines),
            ]
            let key = apiKey.trimmingCharacters(in: .whitespacesAndNewlines)
            if !key.isEmpty {
                params["api_key"] = key
            }
            if let profileID, !profileID.isEmpty {
                params["profile_id"] = profileID
            }
            let res = try await client.call("settings.test_provider", params: params)
            let models = (res["models"] as? [String]) ?? []
            return .success(models)
        } catch {
            return .failure(ProviderActionError(message: error.localizedDescription))
        }
    }

    public func saveProvider(
        id: String?,
        name: String,
        routeID: String,
        endpoint: String,
        model: String,
        apiKey: String,
        useEnv: Bool
    ) async -> Result<Void, ProviderActionError> {
        do {
            var params: [String: Any] = [
                "name": name.trimmingCharacters(in: .whitespacesAndNewlines),
                "route_id": routeID,
                "endpoint": endpoint.trimmingCharacters(in: .whitespacesAndNewlines),
                "model": model.trimmingCharacters(in: .whitespacesAndNewlines),
                "use_env": useEnv,
                "session_id": activeSession?.id ?? "",
            ]
            if let id, !id.isEmpty {
                params["id"] = id
            }
            let key = apiKey.trimmingCharacters(in: .whitespacesAndNewlines)
            if !key.isEmpty {
                params["api_key"] = key
            }
            let res = try await client.call("settings.save_provider", params: params)
            await refreshSettings()
            await refreshModelCatalog(live: false)
            await refreshComputerUse()
            if let liveCount = res["live_count"] as? Int {
                showToast("Saved \(name) · \(liveCount) live model\(liveCount == 1 ? "" : "s")")
            } else if let liveError = res["live_error"] as? String, !liveError.isEmpty {
                showToast("Saved \(name) — couldn't refresh models")
            } else {
                showToast("Saved \(name)")
            }
            return .success(())
        } catch {
            return .failure(ProviderActionError(message: error.localizedDescription))
        }
    }

    public func deleteProvider(_ profile: ProviderAccountItem) async {
        do {
            _ = try await client.call("settings.delete_provider", params: [
                "profile_id": profile.id,
                "session_id": activeSession?.id ?? "",
            ])
            await refreshSettings()
            await refreshModelCatalog(live: false)
            await refreshComputerUse()
            showToast("Removed \(profile.name)")
        } catch {
            lastErrorMessage = error.localizedDescription
        }
    }

    public func revealConfigDir() {
        let dir = configDir.isEmpty ? (NSHomeDirectory() + "/.soteria") : configDir
        NSWorkspace.shared.open(URL(fileURLWithPath: dir))
    }

    // MARK: - Persistent User Memory (~/.soteria/memories/)

    public func revealMemoriesDir() {
        let dir = userMemory.dir.isEmpty ? (NSHomeDirectory() + "/.soteria/memories") : userMemory.dir
        try? FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
        NSWorkspace.shared.open(URL(fileURLWithPath: dir))
    }

    private func applyUserMemoryResponse(_ raw: Any?) {
        guard let dict = raw as? [String: Any] else { return }
        var snap = UserMemorySnapshot()
        snap.dir = (dict["dir"] as? String) ?? ""
        snap.autoDistill = (dict["auto_distill"] as? Bool) ?? true
        snap.memoryMarkdown = (dict["memory_md"] as? String) ?? ""
        snap.summaryMarkdown = (dict["memory_summary_md"] as? String) ?? ""
        snap.rawMemoriesMarkdown = (dict["raw_memories_md"] as? String) ?? ""
        snap.summaryBytes = (dict["summary_bytes"] as? NSNumber)?.intValue ?? snap.summaryMarkdown.utf8.count
        snap.maxSummaryBytes = (dict["max_summary_bytes"] as? NSNumber)?.intValue ?? 2048
        if let rawEntries = dict["entries"] as? [[String: Any]] {
            snap.entries = rawEntries.compactMap { item in
                guard let fact = item["fact"] as? String, !fact.isEmpty else { return nil }
                return UserMemoryEntryItem(
                    category: (item["category"] as? String) ?? "identity_preferences",
                    date: (item["date"] as? String) ?? "",
                    fact: fact
                )
            }
        }
        userMemory = snap
    }

    private func parseLocalRuntime(_ d: [String: Any]?) -> LocalImageRuntimeStatus {
        guard let d else { return imageGenConfig.runtime }
        return LocalImageRuntimeStatus(
            mfluxAvailable: (d["mflux_available"] as? Bool) ?? false,
            mfluxGeneratePath: d["mflux_generate_path"] as? String,
            mfluxSavePath: d["mflux_save_path"] as? String,
            uvAvailable: (d["uv_available"] as? Bool) ?? false,
            installCommand: (d["install_command"] as? String) ?? "uv tool install mflux"
        )
    }

    private func applyImageGenResponse(_ res: [String: Any]) {
        let activeID = res["active_backend_id"] as? String
        let rawList = (res["backends"] as? [[String: Any]]) ?? []
        let items: [ImageBackendItem] = rawList.compactMap { d in
            guard let id = d["id"] as? String,
                  let name = d["name"] as? String,
                  let kind = d["kind"] as? String,
                  let model = d["model"] as? String else { return nil }
            let baseURL = (d["base_url"] as? String) ?? ""
            return ImageBackendItem(
                id: id,
                name: name,
                kind: kind,
                baseURL: baseURL,
                model: model,
                defaultSize: (d["default_size"] as? String) ?? "1024x1024",
                defaultRatio: (d["default_ratio"] as? String) ?? "1:1",
                hasAPIKey: (d["has_api_key"] as? Bool) ?? false,
                quantize: (d["quantize"] as? Int) ?? 4,
                steps: d["steps"] as? Int,
                localStatus: (d["local_status"] as? String) ?? "not_downloaded",
                localPath: d["local_path"] as? String,
                localProgress: d["local_progress"] as? String,
                localProgressFraction: (d["local_progress_fraction"] as? NSNumber)?.doubleValue,
                localError: d["local_error"] as? String
            )
        }
        let rawLocal = (res["local_models"] as? [[String: Any]]) ?? []
        let localModels: [LocalImageModelStatus] = rawLocal.compactMap { d in
            guard let slug = d["slug"] as? String,
                  let status = d["status"] as? String,
                  let path = d["path"] as? String else { return nil }
            return LocalImageModelStatus(
                slug: slug,
                status: status,
                path: path,
                progress: d["progress"] as? String,
                progressFraction: (d["progress_fraction"] as? NSNumber)?.doubleValue,
                error: d["error"] as? String,
                modelID: d["model_id"] as? String,
                sizeBytes: (d["size_bytes"] as? NSNumber)?.int64Value,
                source: (d["source"] as? String) ?? "managed"
            )
        }
        let runtime = parseLocalRuntime(res["runtime"] as? [String: Any])
        imageGenConfig = ImageGenSnapshot(
            activeBackendID: activeID,
            backends: items,
            runtime: runtime,
            localModels: localModels
        )
    }

    public func refreshImageGenConfig() async {
        guard let res = try? await client.call("image_gen.get") else { return }
        applyImageGenResponse(res)
    }

    public func checkLocalImageRuntime() async {
        guard let res = try? await client.call("image_gen.check_local_runtime") else { return }
        imageGenConfig.runtime = parseLocalRuntime(res)
    }

    @discardableResult
    public func pullLocalImageModel(model: String, quantize: Int) async -> Bool {
        do {
            let res = try await client.call("image_gen.pull_local_model", params: [
                "model": model,
                "quantize": quantize,
            ])
            applyImageGenResponse(res)
            showToast("Downloading \(model) (\(quantize)-bit)…")
            return true
        } catch {
            showToast(error.localizedDescription)
            return false
        }
    }

    @discardableResult
    public func cancelLocalImageModelPull(model: String, quantize: Int) async -> Bool {
        do {
            let res = try await client.call("image_gen.cancel_local_model_pull", params: [
                "model": model,
                "quantize": quantize,
            ])
            applyImageGenResponse(res)
            showToast("Cancelled download for \(model)")
            return true
        } catch {
            showToast(error.localizedDescription)
            return false
        }
    }

    @discardableResult
    public func deleteLocalImageModel(model: String, quantize: Int) async -> Bool {
        do {
            let res = try await client.call("image_gen.delete_local_model", params: [
                "model": model,
                "quantize": quantize,
            ])
            applyImageGenResponse(res)
            showToast("Removed cached weights for \(model)")
            return true
        } catch {
            showToast(error.localizedDescription)
            return false
        }
    }

    @discardableResult
    public func saveImageBackend(
        id: String = "",
        name: String,
        kind: String,
        baseURL: String,
        model: String,
        apiKey: String?,
        defaultSize: String,
        defaultRatio: String,
        quantize: Int? = nil,
        steps: Int? = nil,
        setActive: Bool = true
    ) async -> Bool {
        var params: [String: Any] = [
            "id": id,
            "name": name,
            "kind": kind,
            "base_url": baseURL,
            "model": model,
            "default_size": defaultSize,
            "default_ratio": defaultRatio,
            "set_active": setActive,
        ]
        if let quantize {
            params["quantize"] = quantize
        }
        if let steps {
            params["steps"] = steps
        }
        if let apiKey {
            params["api_key"] = apiKey
        }
        do {
            let res = try await client.call("image_gen.upsert", params: params)
            applyImageGenResponse(res)
            showToast("Saved image backend")
            return true
        } catch {
            showToast(error.localizedDescription)
            return false
        }
    }

    public func setActiveImageBackend(id: String) async {
        guard let res = try? await client.call("image_gen.set_active", params: ["id": id]) else { return }
        applyImageGenResponse(res)
    }

    public func deleteImageBackend(id: String) async {
        guard let res = try? await client.call("image_gen.delete", params: ["id": id]) else { return }
        applyImageGenResponse(res)
    }

    public func refreshUserMemory() async {
        guard let res = try? await client.call("memory.get") else { return }
        applyUserMemoryResponse(res)
    }

    @discardableResult
    public func addUserMemory(fact: String, category: String) async -> Bool {
        do {
            let res = try await client.call("memory.add_entry", params: [
                "fact": fact,
                "category": category,
            ])
            applyUserMemoryResponse(res)
            return true
        } catch {
            showToast(error.localizedDescription)
            return false
        }
    }

    public func deleteUserMemory(query: String) async {
        guard let res = try? await client.call("memory.delete_entry", params: [
            "query": query,
        ]) else { return }
        applyUserMemoryResponse(res)
    }

    public func saveUserMemoryMarkdown(_ markdown: String) async {
        guard let res = try? await client.call("memory.save_markdown", params: [
            "markdown": markdown,
        ]) else { return }
        applyUserMemoryResponse(res)
        showToast("Updated memory")
    }

    public func setMemoryAutoDistill(_ enabled: Bool) async {
        guard let res = try? await client.call("memory.set_auto_distill", params: [
            "enabled": enabled,
        ]) else { return }
        applyUserMemoryResponse(res)
    }

    public func clearUserMemory() async {
        guard let res = try? await client.call("memory.clear") else { return }
        applyUserMemoryResponse(res)
    }

    // MARK: - Native First-Run Onboarding & Fresh-Start Reset (Preserves API Keys)

    /// Preferred display name for the calm empty-canvas greeting.
    public var effectiveUserFirstName: String {
        let preferred = preferredUserName.trimmingCharacters(in: .whitespacesAndNewlines)
        if !preferred.isEmpty {
            return preferred
        }
        return NSFullUserName()
    }

    /// Completes onboarding and seeds `~/.soteria/memories/MEMORY.md` + `memory_summary.md`
    /// with the user's profile choices so Coding Chat and Wingman know the user from Turn 1.
    public func completeOnboarding(profile: OnboardingProfileInput?) async {
        if let profile {
            let trimmedName = profile.preferredName.trimmingCharacters(in: .whitespacesAndNewlines)
            if !trimmedName.isEmpty {
                preferredUserName = trimmedName
            }
            for item in profile.memorySeedEntries() {
                _ = await addUserMemory(fact: item.fact, category: item.category)
            }
        }
        hasCompletedOnboarding = true
        showOnboarding = false
    }

    /// Safely clears old chat history, cached sessions, Wingman work records, and resets onboarding
    /// while strictly preserving all connected AI providers and API keys in macOS Keychain.
    public func resetHistoryAndOnboarding(presentOnboarding: Bool = true) async {
        if isWingmanActive {
            exitWingman(expandMainWindow: false)
        }
        let allSessionIDs: [String] = {
            var ids = Set<String>()
            for proj in projects {
                for sess in proj.sessions {
                    ids.insert(sess.id)
                }
            }
            for sess in standaloneChats {
                ids.insert(sess.id)
            }
            if let cur = activeSession?.id {
                ids.insert(cur)
            }
            return Array(ids)
        }()

        for sid in allSessionIDs {
            _ = try? await client.call("session.delete", params: ["session_id": sid])
        }

        clearAllWingmanWorkRecords()
        sessionStreams.removeAll()
        messages.removeAll()
        activeSession = nil
        projects.removeAll()
        standaloneChats.removeAll()
        expandedProjectRoots.removeAll()
        draftPrompt = ""
        lastErrorMessage = nil
        hasCompletedOnboarding = false

        await refreshSidebar()
        await createStandaloneChat()

        if presentOnboarding {
            showSettings = false
            showOnboarding = true
        }
    }

    public func refreshUsage(days: Int? = nil) async {
        isLoadingUsage = true
        defer { isLoadingUsage = false }
        do {
            var params: [String: Any] = [:]
            if let days {
                params["days"] = days
            }
            let res = try await client.call("settings.usage", params: params)
            self.usageSummary = UsageSummaryModel.decode(res)
        } catch {
            lastErrorMessage = error.localizedDescription
        }
    }

    public func refreshComputerUse() async {
        isLoadingComputerUse = true
        defer { isLoadingComputerUse = false }
        do {
            let res = try await client.call("computer_use.get", params: [
                "session_id": activeSession?.id ?? "",
            ])
            self.computerUseSnapshot = ComputerUseSnapshotModel.decode(res)
        } catch {
            // Non-fatal during startup
        }
    }

    @discardableResult
    public func saveComputerUseConfig(_ config: ComputerUseConfigModel) async -> Bool {
        do {
            let res = try await client.call("computer_use.save", params: [
                "session_id": activeSession?.id ?? "",
                "config": config.encode(),
            ])
            self.computerUseSnapshot = ComputerUseSnapshotModel.decode(res)
            showToast("Saved Computer Use setup")
            return true
        } catch {
            lastErrorMessage = error.localizedDescription
            showToast("Couldn't save Computer Use setup")
            return false
        }
    }

    @discardableResult
    public func qualifyComputerUseConfig(_ config: ComputerUseConfigModel) async -> Bool {
        isQualifyingComputerUse = true
        defer { isQualifyingComputerUse = false }
        do {
            let res = try await client.call("computer_use.qualify", params: [
                "session_id": activeSession?.id ?? "",
                "config": config.encode(),
            ])
            let decoded = ComputerUseSnapshotModel.decode(res)
            self.computerUseSnapshot = decoded
            let statusLabel = decoded.config.qualification?.status.uppercased() ?? "CHECKED"
            showToast("Calibration complete · \(statusLabel)")
            return true
        } catch {
            lastErrorMessage = error.localizedDescription
            showToast("Calibration failed")
            return false
        }
    }

    public func resetComputerUseConfig() async {
        do {
            let res = try await client.call("computer_use.reset", params: [
                "session_id": activeSession?.id ?? "",
            ])
            self.computerUseSnapshot = ComputerUseSnapshotModel.decode(res)
            showToast("Reset Computer Use to follow active chat model")
        } catch {
            lastErrorMessage = error.localizedDescription
        }
    }

    public func refreshApps() async {
        runningApps = await overlay.fetchControllableApps()
    }

    public func selectSession(
        _ id: String,
        preserveError: Bool = false,
        syncPermissionMode: Bool = true
    ) async {
        let previousSessionID = activeSession?.id
        do {
            let res = try await client.call("session.messages", params: ["session_id": id])
            guard let sessDict = res["session"] as? [String: Any],
                  let item = decodeSessionItem(sessDict) else { return }
            deletedSessionIDs.remove(id)
            self.activeSession = item
            self.activeBranch = res["branch"] as? String
            if syncPermissionMode, let rawMode = res["permission_mode"] as? String {
                let hydrated = PermissionModeOption.fromWire(rawMode)
                self.hasHydratedPermissionMode = true
                if self.permissionMode != hydrated {
                    self.permissionMode = hydrated
                }
            }
            if let ws = item.workspaceRoot {
                expandedProjectRoots.insert(ws)
            }
            let rawMsgs = (res["messages"] as? [[String: Any]]) ?? []
            if let live = sessionStreams[id], live.isStreaming {
                let decoded = Self.decodeMessageHistory(rawMsgs)
                self.messages = live.snapshotMessages.count >= decoded.count ? live.snapshotMessages : decoded
                self.lastErrorMessage = live.lastErrorMessage
            } else {
                self.messages = Self.decodeMessageHistory(rawMsgs)
                if !preserveError || self.messages.last?.errorBanner != nil {
                    self.lastErrorMessage = nil
                }
            }
            syncActiveSessionLiveState()
            if previousSessionID != id {
                Task { await self.refreshModelCatalog(live: false) }
            }
            if item.workspaceRoot != nil {
                self.agentDiff = nil
                Task { await self.refreshWorkspaceDiff(preferAgentIfPresent: true) }
            } else {
                self.workspaceDiff = nil
                self.agentDiff = nil
                self.showChangesDrawer = false
            }
        } catch {
            lastErrorMessage = error.localizedDescription
        }
    }

    public func createProjectChatViaFolderPicker() async {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.allowsMultipleSelection = false
        panel.prompt = "Open Project"
        panel.message = "Choose a project folder for Soteria"
        guard panel.runModal() == .OK, let url = panel.url else { return }
        await createSession(workspaceRoot: url.path)
    }

    public func createStandaloneChat() async {
        // Always allow opening a clean New Chat view even while another chat streams in the background.
        // The session is saved in SQLite and named from the prompt when the first message is sent.
        let hadActive = activeSession != nil
        activeSession = nil
        activeBranch = nil
        messages = []
        lastErrorMessage = nil
        workspaceDiff = nil
        agentDiff = nil
        showChangesDrawer = false
        syncActiveSessionLiveState()
        if hadActive {
            Task { await self.refreshModelCatalog(live: false) }
        }
    }

    public func createSession(workspaceRoot: String?) async {
        guard let workspaceRoot else {
            await createStandaloneChat()
            return
        }
        if activeSession?.workspaceRoot == workspaceRoot && messages.isEmpty && !isStreaming {
            lastErrorMessage = nil
            return
        }
        do {
            var params: [String: Any] = [
                "workspace_root": workspaceRoot,
                "trust_accept": true,
            ]
            if hasHydratedPermissionMode {
                params["permission_mode"] = permissionMode.rawValue
            }
            let res = try await client.call("session.create", params: params)
            await refreshSidebar()
            if let sid = res["session_id"] as? String {
                await selectSession(sid)
            }
        } catch {
            lastErrorMessage = error.localizedDescription
        }
    }

    private func persistStandaloneSessionForSend() async -> String? {
        do {
            var params: [String: Any] = [:]
            if hasHydratedPermissionMode {
                params["permission_mode"] = permissionMode.rawValue
            }
            let res = try await client.call("session.create", params: params)
            if let sid = res["session_id"] as? String {
                await selectSession(sid)
                return sid
            }
            return nil
        } catch {
            lastErrorMessage = error.localizedDescription
            return nil
        }
    }

    public static func provisionalTitle(for prompt: String) -> String {
        let firstLine = prompt.split(whereSeparator: { $0.isNewline }).first.map(String.init) ?? prompt
        let trimmed = firstLine.trimmingCharacters(in: .whitespacesAndNewlines)
        return String(trimmed.prefix(48))
    }

    public func toggleComposerPopover(_ kind: ComposerPopoverKind) {
        if activeComposerPopover == kind {
            activeComposerPopover = nil
            if showModelPicker { showModelPicker = false }
        } else {
            activeComposerPopover = kind
            let wantsModel = (kind == .modelEffort)
            if showModelPicker != wantsModel {
                showModelPicker = wantsModel
            }
        }
    }

    public func dismissComposerPopovers() {
        activeComposerPopover = nil
        if showModelPicker {
            showModelPicker = false
        }
    }

    public var activeModelSupportsVision: Bool {
        if let activeGroup = modelGroups.first(where: { $0.isActiveProfile }) {
            if let activeItem = activeGroup.models.first(where: { $0.active || $0.id == activeGroup.activeModel }) {
                return activeItem.supportsVision
            }
        }
        for group in modelGroups {
            if let activeItem = group.models.first(where: { $0.active }) {
                return activeItem.supportsVision
            }
        }
        // Fallback when catalog is not yet populated: infer conservatively from activeModelLabel.
        let lower = activeModelLabel.lowercased()
        if lower == "no model" || lower.isEmpty {
            return true
        }
        return lower.contains("gpt-4o")
            || lower.contains("gpt-4.1")
            || lower.contains("gpt-5")
            || lower.contains("gemini")
            || lower.contains("claude")
            || lower.contains("vision")
            || lower.contains("-vl")
            || lower.contains("llava")
            || lower.contains("pixtral")
            || lower.contains("gemma3")
            || lower.contains("gemma-3")
    }

    public var composerSendGuard: ComposerSendGuardResult {
        AttachmentPipeline.composerSendGuard(
            draftText: draftPrompt,
            attachments: pendingAttachments,
            activeModelSupportsVision: activeModelSupportsVision,
            activeModelName: activeModelLabel
        )
    }

    public func showAttachmentNotice(_ message: String) {
        attachmentNoticeTask?.cancel()
        attachmentNotice = message
        attachmentNoticeTask = Task { @MainActor [weak self] in
            try? await Task.sleep(nanoseconds: 4_000_000_000)
            guard !Task.isCancelled else { return }
            self?.attachmentNotice = nil
        }
    }

    public func removePendingAttachment(id: String) {
        pendingAttachments.removeAll { $0.id == id }
    }

    public func removeAllImageAttachments() {
        pendingAttachments.removeAll { $0.kind == .image }
    }

    public func ingestAttachmentOutcomes(_ outcomes: [AttachmentIngestionOutcome]) {
        var notice: String? = nil
        for outcome in outcomes {
            switch outcome {
            case .attached(let item):
                pendingAttachments.append(item)
            case .unsupported(let msg), .failed(let msg):
                notice = msg
            }
        }
        if let notice {
            showAttachmentNotice(notice)
        }
    }

    public func ingestAttachmentURLs(_ urls: [URL]) {
        var fileURLs: [URL] = []
        var dirURLs: [URL] = []
        for url in urls {
            var isDir: ObjCBool = false
            if FileManager.default.fileExists(atPath: url.path, isDirectory: &isDir),
               isDir.boolValue,
               url.pathExtension.lowercased() != "app"
            {
                dirURLs.append(url)
            } else {
                fileURLs.append(url)
            }
        }
        if !fileURLs.isEmpty {
            let outcomes = fileURLs.map { AttachmentPipeline.ingestFile(url: $0) }
            ingestAttachmentOutcomes(outcomes)
        }
        if !dirURLs.isEmpty {
            let wsRoot = activeSession?.workspaceRoot
            let tokens: [String] = dirURLs.map { url in
                var display = url.path
                if let ws = wsRoot, !ws.isEmpty {
                    let prefix = ws.hasSuffix("/") ? ws : (ws + "/")
                    if display.hasPrefix(prefix) {
                        display = String(display.dropFirst(prefix.count))
                    }
                }
                return display.contains(" ") ? "@\"\(display)\"" : "@\(display)"
            }
            let joined = tokens.joined(separator: " ")
            if draftPrompt.isEmpty || draftPrompt.hasSuffix(" ") || draftPrompt.hasSuffix("\n") {
                draftPrompt += joined + " "
            } else {
                draftPrompt += " " + joined + " "
            }
        }
    }

    public func ingestClipboardPaste(_ pasteboard: NSPasteboard = .general) -> Bool {
        let result = AttachmentPipeline.ingestPasteboard(pasteboard)
        if result.handled {
            ingestAttachmentOutcomes(result.outcomes)
        }
        return result.handled
    }

    public func attachFilesOrFoldersToDraft() {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.canChooseDirectories = true
        panel.allowsMultipleSelection = true
        panel.prompt = "Attach"
        panel.message = "Select images, code, PDFs, or folders to attach"
        guard panel.runModal() == .OK, !panel.urls.isEmpty else { return }
        ingestAttachmentURLs(panel.urls)
    }

    public func selectProjectForCurrentContext(_ root: String?) async {
        dismissComposerPopovers()
        if let root, !root.isEmpty {
            if let cur = activeSession {
                if cur.workspaceRoot == root { return }
                await moveSession(cur, toFolder: root)
            } else {
                await createSession(workspaceRoot: root)
            }
        } else {
            if let cur = activeSession, !cur.isStandalone {
                await detachSessionFromProject(cur)
            }
        }
    }

    public func chooseNewProjectFolderForCurrentContext() async {
        dismissComposerPopovers()
        if let cur = activeSession, !messages.isEmpty {
            await attachSessionToProject(cur)
        } else {
            await createProjectChatViaFolderPicker()
        }
    }

    public func attachFolderToCurrentChat() async {
        guard let sid = activeSession?.id else { return }
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.prompt = "Add to Project"
        guard panel.runModal() == .OK, let url = panel.url else { return }
        do {
            _ = try await client.call("session.attach_workspace", params: [
                "session_id": sid,
                "workspace_root": url.path,
            ])
            await refreshSidebar()
            await selectSession(sid)
        } catch {
            lastErrorMessage = error.localizedDescription
        }
    }

    public func openSettings(tab: SettingsTab = .general) {
        settingsInitialTab = tab
        showSettings = true
    }

    public static let builtInUISlashCommands: [SlashCommandItem] = [
        SlashCommandItem(slash: "/wingman", arguments: "", label: "Launch Wingman — live second cursor & voice coworker (⌃Space)", category: "System", aliases: ["/copilot", "/float"], isLocalUI: true),
        SlashCommandItem(slash: "/model", arguments: "", label: "Open the searchable grouped model picker", category: "Providers", isLocalUI: true),
        SlashCommandItem(slash: "/computer-use", arguments: "", label: "Configure Wingman & optional vision/grounding models", category: "System", isLocalUI: true),
        SlashCommandItem(slash: "/export", arguments: "[md|json|jsonl]", label: "Export this conversation as Markdown or JSON", category: "Sessions", isLocalUI: false),
        SlashCommandItem(slash: "/diff", arguments: "", label: "Toggle the Code changes sidebar", category: "Workspace", aliases: ["/changes"], isLocalUI: true),
        SlashCommandItem(slash: "/runtime", arguments: "", label: "Inspect permissions, capabilities, and readiness", category: "System", isLocalUI: true),
        SlashCommandItem(slash: "/status", arguments: "", label: "Show session status summary", category: "Sessions", isLocalUI: false),
        SlashCommandItem(slash: "/doctor", arguments: "", label: "Run workspace and runtime diagnostics", category: "System", isLocalUI: false),
        SlashCommandItem(slash: "/new", arguments: "", label: "Start a new chat", category: "Sessions", isLocalUI: true),
        SlashCommandItem(slash: "/clear", arguments: "", label: "Clear messages from the current view", category: "Sessions", isLocalUI: true),
        SlashCommandItem(slash: "/plugins", arguments: "", label: "Open connected plugins and tools", category: "Extensions", isLocalUI: true),
        SlashCommandItem(slash: "/mcp", arguments: "[list]", label: "List configured MCP servers", category: "Extensions", isLocalUI: false),
        SlashCommandItem(slash: "/settings", arguments: "", label: "Open Settings", category: "System", aliases: ["/config"], isLocalUI: true),
    ]

    public func refreshSlashCommands() async {
        do {
            let res = try await client.call("command.list", params: [:])
            let raw = (res["commands"] as? [[String: Any]]) ?? []
            var seen = Set<String>()
            var merged: [SlashCommandItem] = []

            for item in Self.builtInUISlashCommands where item.isLocalUI {
                if seen.insert(item.slash).inserted {
                    merged.append(item)
                }
            }
            for c in raw {
                // Only surface chat-level commands in the desktop app slash menu;
                // setup/admin/CLI commands live in Settings, composer controls, or context menus.
                guard (c["gui_visible"] as? Bool) == true else { continue }
                guard let slash = c["slash"] as? String, !slash.isEmpty else { continue }
                guard seen.insert(slash).inserted else { continue }
                let args = (c["arguments"] as? String) ?? ""
                let label = (c["label"] as? String) ?? ""
                let category = (c["category"] as? String) ?? "Commands"
                let aliases = (c["aliases"] as? [String]) ?? []
                merged.append(SlashCommandItem(
                    slash: slash,
                    arguments: args,
                    label: label,
                    category: category,
                    aliases: aliases,
                    isLocalUI: false
                ))
            }
            self.slashCommands = merged
        } catch {
            // Keep built-in UI slash commands available
        }
    }

    public static func filterSlashCommands(_ commands: [SlashCommandItem], for input: String) -> [SlashCommandItem] {
        guard input.hasPrefix("/") else { return [] }
        let afterSlash = input.dropFirst()
        // Hide autocomplete once user starts typing arguments after whitespace
        if afterSlash.contains(where: { $0.isWhitespace }) {
            return []
        }
        let q = input.lowercased()
        let qBare = String(afterSlash).lowercased()
        if qBare.isEmpty {
            let priority = ["/model", "/wingman", "/export", "/diff", "/runtime", "/status", "/doctor", "/new", "/plugins", "/mcp", "/settings"]
            let prioritized = priority.compactMap { target in commands.first(where: { $0.slash == target }) }
            let rest = commands.filter { !priority.contains($0.slash) }
            return Array((prioritized + rest).prefix(10))
        }
        let exactOrPrefix = commands.filter { cmd in
            cmd.slash.lowercased().hasPrefix(q)
                || cmd.aliases.contains { $0.lowercased().hasPrefix(q) }
        }
        let containsMatch = commands.filter { cmd in
            !exactOrPrefix.contains(cmd)
                && (cmd.slash.lowercased().contains(qBare)
                    || cmd.label.lowercased().contains(qBare)
                    || cmd.aliases.contains { $0.lowercased().contains(qBare) })
        }
        return Array((exactOrPrefix + containsMatch).prefix(8))
    }

    public func shouldAutoRefreshModels(now: Date = Date()) -> Bool {
        if modelGroups.isEmpty { return true }
        if modelGroups.contains(where: { !$0.liveLoaded && ($0.error?.isEmpty ?? true) }) {
            return true
        }
        guard let last = lastLiveModelRefreshAt else { return true }
        return now.timeIntervalSince(last) > 300
    }

    public func refreshModelCatalog(live: Bool) async {
        if live {
            isRefreshingModels = true
        }
        defer {
            if live {
                isRefreshingModels = false
                lastLiveModelRefreshAt = Date()
            }
        }
        do {
            let res = try await client.call("models.catalog", params: [
                "session_id": activeSession?.id ?? "",
                "refresh_live": live,
            ])
            let rawGroups = (res["groups"] as? [[String: Any]]) ?? []
            let decoded = Self.decodeModelCatalogGroups(rawGroups)
            self.modelGroups = decoded
            let activeGroup = decoded.first(where: { $0.isActiveProfile })
            if let activeGroup {
                if let activeItem = activeGroup.models.first(where: { $0.active || $0.id == activeGroup.activeModel }),
                   !activeItem.label.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    activeModelLabel = shortModelLabel(activeItem.label)
                } else {
                    activeModelLabel = shortModelLabel(activeGroup.activeModel)
                }
                envModelSummary = "\(activeGroup.name) · \(activeGroup.activeModel)"
            }
            let activeItemEfforts = activeGroup?.models.first(where: { $0.active })?.supportedEfforts
            let topEfforts = (res["active_supported_efforts"] as? [String]) ?? activeItemEfforts ?? []
            syncEffortState(efforts: topEfforts, preferredEffort: res["active_effort"] as? String)
        } catch {
            // Non-fatal during startup
        }
    }

    nonisolated public static func isOffEffort(_ effort: String) -> Bool {
        let lower = effort.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        return lower == "off" || lower == "none" || lower == "disabled"
    }

    nonisolated public static func defaultMiddleEffort(for efforts: [String]) -> String? {
        let normalized = efforts
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() }
            .filter { !$0.isEmpty }
        guard !normalized.isEmpty else { return nil }
        return normalized[normalized.count / 2]
    }

    nonisolated public static func formatEffortLabel(_ effort: String) -> String {
        let lower = effort.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        switch lower {
        case "off", "none", "disabled": return "Off"
        case "minimal": return "Minimal"
        case "low": return "Low"
        case "medium": return "Medium"
        case "high": return "High"
        case "xhigh", "extra_high", "extra-high": return "X-High"
        case "max": return "Max"
        case "ultra": return "Ultra"
        default: return lower.isEmpty ? "Medium" : lower.capitalized
        }
    }

    public func syncEffortState(efforts: [String], preferredEffort: String?) {
        let normalized = efforts.map { $0.lowercased() }
        activeSupportedEfforts = normalized
        guard !normalized.isEmpty else { return }
        let savedEffort = defaults.string(forKey: "soteria.reasoningEffort")?.lowercased()
        if let pref = preferredEffort?.lowercased(),
           pref != "default",
           normalized.contains(pref) {
            activeEffort = pref
        } else if normalized.contains(activeEffort.lowercased()) {
            activeEffort = activeEffort.lowercased()
        } else if let saved = savedEffort, normalized.contains(saved) {
            activeEffort = saved
        } else if let middle = Self.defaultMiddleEffort(for: normalized) {
            activeEffort = middle
        }
    }

    public func setReasoningEffort(_ effort: String) async {
        let target = effort.lowercased()
        guard activeSupportedEfforts.contains(target) else { return }
        activeEffort = target
        do {
            _ = try await client.call("models.set_effort", params: [
                "effort": target,
                "session_id": activeSession?.id ?? "",
            ])
        } catch {
            // Non-fatal; next turn submit also transmits reasoning_effort
        }
    }

    public func setPermissionMode(_ mode: PermissionModeOption) async {
        hasHydratedPermissionMode = true
        permissionMode = mode
        do {
            _ = try await client.call("session.set_permission_mode", params: [
                "session_id": activeSession?.id ?? "",
                "mode": mode.rawValue,
            ])
        } catch {
            lastErrorMessage = error.localizedDescription
        }
    }

    public static func decodeModelCatalogGroups(_ rawGroups: [[String: Any]]) -> [ModelCatalogGroup] {
        rawGroups.compactMap { g in
            guard let profileID = g["profile_id"] as? String,
                  let name = g["name"] as? String,
                  let provider = g["provider"] as? String,
                  let endpoint = g["endpoint"] as? String else { return nil }
            let host = (g["host"] as? String) ?? (URL(string: endpoint)?.host ?? endpoint)
            let activeModel = (g["active_model"] as? String) ?? ""
            let rawModels = (g["models"] as? [[String: Any]]) ?? []
            let models: [ModelCatalogItem] = rawModels.compactMap { m in
                guard let id = m["id"] as? String else { return nil }
                return ModelCatalogItem(
                    id: id,
                    label: (m["label"] as? String) ?? id,
                    vision: (m["supports_vision"] as? Bool) ?? (m["vision"] as? Bool) ?? false,
                    supportsPDF: (m["supports_pdf"] as? Bool) ?? false,
                    reasoning: (m["reasoning"] as? Bool) ?? false,
                    tools: (m["tools"] as? Bool) ?? true,
                    active: (m["active"] as? Bool) ?? (id == activeModel),
                    unavailable: (m["unavailable"] as? Bool) ?? false,
                    retired: (m["retired"] as? Bool) ?? false,
                    supportedEfforts: (m["supported_efforts"] as? [String]) ?? []
                )
            }
            return ModelCatalogGroup(
                profileID: profileID,
                name: name,
                provider: provider,
                endpoint: endpoint,
                host: host,
                isActiveProfile: (g["is_active_profile"] as? Bool) ?? false,
                activeModel: activeModel,
                liveLoaded: (g["live_loaded"] as? Bool) ?? false,
                error: g["error"] as? String,
                models: models
            )
        }
    }

    public func selectModel(profileID: String, model: String) async {
        do {
            let res = try await client.call("models.select", params: [
                "profile_id": profileID,
                "model": model,
                "session_id": activeSession?.id ?? "",
            ])
            if let chosen = res["model"] as? String {
                activeModelLabel = shortModelLabel(chosen)
            }
            if let efforts = res["supported_efforts"] as? [String] {
                syncEffortState(efforts: efforts, preferredEffort: res["effort"] as? String)
            }
            lastErrorMessage = nil
            await refreshSettings()
            await refreshModelCatalog(live: false)
            await refreshComputerUse()
        } catch {
            lastErrorMessage = error.localizedDescription
        }
    }

    /// Switches model from the two-level popover without closing it, immediately defaulting
    /// reasoning effort to the middle tier (upper-middle for even tier counts).
    public func selectModelFromPicker(profileID: String, model: ModelCatalogItem) async {
        let optimisticEfforts = model.supportedEfforts.map { $0.lowercased() }
        let optimisticDefault = Self.defaultMiddleEffort(for: optimisticEfforts)

        // Update UI and slider immediately without waiting on IPC round-trip
        activeModelLabel = shortModelLabel(model.id)
        activeSupportedEfforts = optimisticEfforts
        if let optimisticDefault {
            activeEffort = optimisticDefault
        }
        modelGroups = modelGroups.map { group in
            let isTargetGroup = group.profileID == profileID
            let updatedModels = group.models.map { item in
                ModelCatalogItem(
                    id: item.id,
                    label: item.label,
                    vision: item.vision,
                    supportsPDF: item.supportsPDF,
                    reasoning: item.reasoning,
                    tools: item.tools,
                    active: isTargetGroup && item.id == model.id,
                    unavailable: item.unavailable,
                    retired: item.retired,
                    supportedEfforts: item.supportedEfforts
                )
            }
            return ModelCatalogGroup(
                profileID: group.profileID,
                name: group.name,
                provider: group.provider,
                endpoint: group.endpoint,
                host: group.host,
                isActiveProfile: isTargetGroup,
                activeModel: isTargetGroup ? model.id : group.activeModel,
                liveLoaded: group.liveLoaded,
                error: group.error,
                models: updatedModels
            )
        }

        do {
            let res = try await client.call("models.select", params: [
                "profile_id": profileID,
                "model": model.id,
                "session_id": activeSession?.id ?? "",
            ])
            if let chosen = res["model"] as? String {
                activeModelLabel = shortModelLabel(chosen)
            }
            let serverEfforts = ((res["supported_efforts"] as? [String]) ?? optimisticEfforts)
                .map { $0.lowercased() }
            let defaultMiddle = Self.defaultMiddleEffort(for: serverEfforts)
            activeSupportedEfforts = serverEfforts
            if let defaultMiddle {
                activeEffort = defaultMiddle
                _ = try? await client.call("models.set_effort", params: [
                    "effort": defaultMiddle,
                    "session_id": activeSession?.id ?? "",
                ])
            }
            lastErrorMessage = nil
            await refreshSettings()
            await refreshModelCatalog(live: false)
            await refreshComputerUse()
            if let defaultMiddle, activeSupportedEfforts.contains(defaultMiddle) {
                activeEffort = defaultMiddle
            }
        } catch {
            lastErrorMessage = error.localizedDescription
        }
    }

    public func switchToSuggestedModel(_ modelID: String) async {
        let lower = modelID.lowercased()
        let targetProfileID =
            modelGroups.first(where: { group in
                group.isActiveProfile && group.models.contains(where: { $0.id.lowercased() == lower })
            })?.profileID
            ?? modelGroups.first(where: { group in
                group.models.contains(where: { $0.id.lowercased() == lower })
            })?.profileID
            ?? modelGroups.first(where: { $0.isActiveProfile })?.profileID
            ?? profiles.first(where: { $0.active })?.id
            ?? profiles.first?.id
        guard let targetProfileID else {
            showModelPicker = true
            return
        }
        await selectModel(profileID: targetProfileID, model: modelID)
    }

    public func executeSlashCommand(_ rawInput: String) async {
        let trimmed = rawInput.trimmingCharacters(in: .whitespacesAndNewlines)
        guard trimmed.hasPrefix("/") else { return }
        draftPrompt = ""
        lastErrorMessage = nil

        let parts = trimmed.split(maxSplits: 1, whereSeparator: { $0.isWhitespace })
        let name = String(parts.first ?? "").lowercased()
        let args = parts.count > 1 ? String(parts[1]).trimmingCharacters(in: .whitespaces) : ""

        // App-native UI commands handled immediately without touching the LLM
        switch name {
        case "/wingman", "/copilot", "/float":
            enterWingman()
            return
        case "/model":
            if args.isEmpty {
                showModelPicker = true
                return
            }
        case "/diff", "/changes":
            if activeSession?.workspaceRoot != nil {
                showChangesDrawer.toggle()
                if showChangesDrawer { await refreshWorkspaceDiff() }
            } else {
                messages.append(ChatMessage(
                    id: UUID().uuidString,
                    role: "assistant",
                    content: "Open or attach a project folder to inspect git changes.",
                    toolSteps: [],
                    errorBanner: nil
                ))
            }
            return
        case "/runtime":
            openSettings(tab: .advanced)
            return
        case "/settings", "/config":
            openSettings(tab: .general)
            return
        case "/computer-use":
            if args.isEmpty || args.lowercased() == "setup" {
                openSettings(tab: .computerUse)
                return
            }
        case "/plugins":
            openSettings(tab: .plugins)
            return
        case "/memory":
            let trimmedArgs = args.trimmingCharacters(in: .whitespacesAndNewlines)
            if trimmedArgs.isEmpty {
                openSettings(tab: .memory)
                return
            }
            let lowerArgs = trimmedArgs.lowercased()
            if lowerArgs == "clear" {
                await clearUserMemory()
                showToast("Cleared memory")
                return
            }
            if lowerArgs.hasPrefix("add ") {
                let fact = String(trimmedArgs.dropFirst(4)).trimmingCharacters(in: .whitespacesAndNewlines)
                if !fact.isEmpty {
                    let ok = await addUserMemory(fact: fact, category: "identity_preferences")
                    if ok { showToast("Updated memory") }
                }
                return
            }
            if lowerArgs.hasPrefix("forget ") {
                let q = String(trimmedArgs.dropFirst(7)).trimmingCharacters(in: .whitespacesAndNewlines)
                if !q.isEmpty {
                    await deleteUserMemory(query: q)
                    showToast("Updated memory")
                }
                return
            }
            openSettings(tab: .memory)
            return
        case "/new":
            await createStandaloneChat()
            return
        case "/clear":
            if let sid = activeSession?.id {
                sessionStreams.removeValue(forKey: sid)
            }
            messages.removeAll()
            syncActiveSessionLiveState()
            return
        case "/commands", "/help":
            let lines = slashCommands.map { cmd in
                let argPart = cmd.arguments.isEmpty ? "" : " \(cmd.arguments)"
                return "- `\(cmd.slash)\(argPart)` — \(cmd.label)"
            }.joined(separator: "\n")
            messages.append(ChatMessage(
                id: UUID().uuidString,
                role: "assistant",
                content: "### Slash commands\n\n\(lines)",
                toolSteps: [],
                errorBanner: nil
            ))
            return
        default:
            break
        }

        // Daemon-backed metadata-only commands (/export, /status, /doctor, /context, /cost, /version, /rename, ...)
        messages.append(ChatMessage(
            id: UUID().uuidString,
            role: "user",
            content: trimmed,
            toolSteps: [],
            errorBanner: nil
        ))
        do {
            let res = try await client.call("command.execute", params: [
                "session_id": activeSession?.id ?? "",
                "input": trimmed,
            ])
            let output = (res["output"] as? String) ?? "Done."
            var exportAtt: ExportAttachment?
            if let expContent = res["export_content"] as? String {
                exportAtt = ExportAttachment(
                    filename: (res["export_filename"] as? String) ?? "soteria-export.md",
                    format: (res["export_format"] as? String) ?? "md",
                    content: expContent
                )
            }
            messages.append(ChatMessage(
                id: UUID().uuidString,
                role: "assistant",
                content: exportAtt == nil ? output : "**Export ready**\n\n\(output)",
                toolSteps: [],
                exportAttachment: exportAtt,
                errorBanner: nil
            ))
            if (res["refresh_sidebar"] as? Bool) == true {
                await refreshSidebar()
                if let sid = activeSession?.id {
                    await selectSession(sid)
                }
            }
        } catch {
            lastErrorMessage = error.localizedDescription
        }
    }

    public func saveExportToFile(_ attachment: ExportAttachment) {
        let panel = NSSavePanel()
        panel.nameFieldStringValue = attachment.filename
        panel.canCreateDirectories = true
        guard panel.runModal() == .OK, let url = panel.url else { return }
        do {
            try attachment.content.write(to: url, atomically: true, encoding: .utf8)
            interactionFeedback = "Saved \(url.lastPathComponent)"
        } catch {
            lastErrorMessage = error.localizedDescription
        }
    }

    public static func displayFolderName(root: String, fallback: String) -> String {
        let home = NSHomeDirectory()
        if root == home || root == home + "/" {
            return "~"
        }
        return fallback
    }

    public static func relativeTimestamp(for iso: String, now: Date = Date()) -> String {
        let trimmed = iso.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return "" }
        let formatter = ISO8601DateFormatter()
        formatter.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        var date = formatter.date(from: trimmed)
        if date == nil {
            formatter.formatOptions = [.withInternetDateTime]
            date = formatter.date(from: trimmed)
        }
        if date == nil {
            let sqlFmt = DateFormatter()
            sqlFmt.locale = Locale(identifier: "en_US_POSIX")
            sqlFmt.timeZone = TimeZone(secondsFromGMT: 0)
            sqlFmt.dateFormat = "yyyy-MM-dd HH:mm:ss"
            date = sqlFmt.date(from: trimmed)
        }
        guard let parsed = date else { return "" }
        let secs = max(0, Int(now.timeIntervalSince(parsed)))
        if secs < 60 { return "now" }
        let mins = secs / 60
        if mins < 60 { return "\(mins)m" }
        let hours = mins / 60
        if hours < 24 { return "\(hours)h" }
        let days = hours / 24
        if days < 30 { return "\(days)d" }
        let months = days / 30
        return "\(months)mo"
    }

    public func beginRename(_ session: SessionItem) {
        renameDraft = session.title
        renameTargetSession = session
    }

    public func commitRename() async {
        guard let target = renameTargetSession else { return }
        let clean = renameDraft.trimmingCharacters(in: .whitespacesAndNewlines)
        renameTargetSession = nil
        guard !clean.isEmpty else { return }
        do {
            _ = try await client.call("session.rename", params: [
                "session_id": target.id,
                "title": clean,
            ])
            applyTitleLocally(sessionID: target.id, title: clean)
            await refreshSidebar()
        } catch {
            lastErrorMessage = error.localizedDescription
        }
    }

    public func attachSessionToProject(_ session: SessionItem) async {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.prompt = "Add to Project"
        guard panel.runModal() == .OK, let url = panel.url else { return }
        await moveSession(session, toFolder: url.path)
    }

    public func moveSession(_ session: SessionItem, toFolder root: String) async {
        do {
            _ = try await client.call("session.attach_workspace", params: [
                "session_id": session.id,
                "workspace_root": root,
            ])
            expandedProjectRoots.insert(root)
            await refreshSidebar()
            if activeSession?.id == session.id {
                await selectSession(session.id)
            }
        } catch {
            lastErrorMessage = error.localizedDescription
        }
    }

    public func detachSessionFromProject(_ session: SessionItem) async {
        do {
            _ = try await client.call("session.detach_workspace", params: [
                "session_id": session.id,
            ])
            await refreshSidebar()
            if activeSession?.id == session.id {
                await selectSession(session.id)
            }
        } catch {
            lastErrorMessage = error.localizedDescription
        }
    }

    public func deleteSession(_ session: SessionItem) async {
        deleteTargetSession = nil
        deletedSessionIDs.insert(session.id)
        sessionStreams.removeValue(forKey: session.id)
        queuedPrompts.removeAll { $0.sessionID == session.id }
        manuallyCancelledSessionIDs.remove(session.id)
        if sessionStreams.isEmpty {
            overlay.hideTransientOverlays(clearScreenAnnotations: true)
        }
        do {
            _ = try await client.call("session.delete", params: [
                "session_id": session.id,
            ])
            let wasActive = (activeSession?.id == session.id)
            await refreshSidebar()
            if wasActive {
                activeSession = nil
                messages = []
                workspaceDiff = nil
                showChangesDrawer = false
                syncActiveSessionLiveState()
                if let next = standaloneChats.first ?? projects.first?.sessions.first {
                    await selectSession(next.id)
                }
            } else {
                syncActiveSessionLiveState()
            }
        } catch {
            deletedSessionIDs.remove(session.id)
            lastErrorMessage = error.localizedDescription
        }
    }

    public func exportSession(_ session: SessionItem) async {
        do {
            let res = try await client.call("command.execute", params: [
                "session_id": session.id,
                "input": "/export",
            ])
            if let content = res["export_content"] as? String {
                let attachment = ExportAttachment(
                    filename: (res["export_filename"] as? String) ?? "soteria-export.md",
                    format: (res["export_format"] as? String) ?? "md",
                    content: content
                )
                saveExportToFile(attachment)
            }
        } catch {
            lastErrorMessage = error.localizedDescription
        }
    }

    public func revealInFinder(_ path: String) {
        NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: path)])
    }

    // MARK: - Standalone Wingman On-Screen Coworker (Zero Chat Sessions, Deletable Work Records)

    private var hiddenMainWindowsForWingman: [NSWindow] = []

    /// True ONLY for primary titled application windows — never for NSPanel, MenuBarExtra status windows,
    /// SwiftUI popovers, tooltips, or internal compositor proxy windows.
    private func isPrimaryAppWindow(_ win: NSWindow) -> Bool {
        !overlay.isOverlayWindow(win)
            && !(win is NSPanel)
            && win.canBecomeMain
            && win.styleMask.contains(.titled)
            && win.level == .normal
    }

    /// Optional SwiftUI `openWindow(id:)` callback registered by `SoteriaApp` so closing the main
    /// window never strands the app headless when reopened from the Dock or MenuBarExtra.
    public var onReopenMainWindow: (() -> Void)?

    /// Brings the main Soteria coding window to the front explicitly (e.g. from MenuBarExtra)
    /// without affecting Wingman's active overlay state.
    public func showMainWindow() {
        NSApp.activate(ignoringOtherApps: true)
        let targets = NSApp.windows.filter { isPrimaryAppWindow($0) }
        if targets.isEmpty {
            onReopenMainWindow?()
            return
        }
        for win in targets {
            if win.isMiniaturized {
                win.deminiaturize(nil)
            }
            win.makeKeyAndOrderFront(nil)
        }
    }

    public func toggleWingman() {
        if isWingmanActive {
            exitWingman(expandMainWindow: false)
        } else {
            enterWingman(hideMainWindow: false)
        }
    }

    /// Returns `true` when both Microphone and Speech Recognition permissions are already granted,
    /// so summoning Wingman (`^Space`) immediately enters the listening-first frosted-glass orb
    /// without prompting or nagging.
    public nonisolated static func shouldOpenWingmanInListeningOrb(
        micStatus: AVAuthorizationStatus,
        speechStatus: SFSpeechRecognizerAuthorizationStatus
    ) -> Bool {
        micStatus == .authorized && speechStatus == .authorized
    }

    /// Toggles between the compact round audio-reactive voice orb and the horizontal typing pill (`⌘D`).
    /// Keeps the exact same live Wingman session and active background task intact without
    /// activating `NSApp` or raising the main Soteria coding window.
    public func toggleWingmanVoiceOrb(startVoiceCapture: Bool = true) {
        guard isWingmanActive else { return }
        if wingmanCompactOrbMode {
            // Switching to typing mode disarms mic so typing never races with live dictation.
            disarmVoiceForTyping()
            wingmanCompactOrbMode = false
            refreshWingmanPanelLayout(focusInput: true)
        } else {
            wingmanCompactOrbMode = true
            refreshWingmanPanelLayout(focusInput: false)
            if startVoiceCapture && !isDictating && presentWingmanOverlaysOnScreen {
                startWingmanVoice(collapseToCompactOrb: true, continuous: true)
            }
        }
    }

    /// Single continuous live Wingman session ID reused across summons (`^Space`), spoken
    /// utterances, `⌘D` typed messages, mid-task steers, and follow-up questions until the user
    /// explicitly resets or starts a new session.
    public var wingmanSessionId: String { activeWingmanFlowID }

    /// Returns `true` for pure conversational greetings or follow-up questions about what just
    /// happened, allowing Wingman to skip screen capture/encoding and reply from warm history.
    public nonisolated static func isConversationalWingmanPrompt(_ prompt: String) -> Bool {
        let lower = prompt
            .trimmingCharacters(in: .whitespacesAndNewlines)
            .lowercased()
            .trimmingCharacters(in: CharacterSet(charactersIn: ".!?,"))
            .trimmingCharacters(in: .whitespacesAndNewlines)
        if lower.isEmpty { return true }
        let visualOrActionTokens = [
            "click", "tap", "press", "type", "write", "open", "launch", "close",
            "switch", "scroll", "drag", "move", "search", "go to", "navigate",
            "tab", "window", "screen", "button", "menu", "icon", "dock", "cursor",
            "where", "show me", "point", "look", "see", "read", "chrome", "safari",
            "brave", "finder", "terminal", "notes", "slack", "code", "app", "page",
            "site", "url", "http", ".com", ".in", ".org", "error", "this", "that button",
        ]
        for token in visualOrActionTokens where lower.contains(token) {
            return false
        }
        let exactMatches: Set<String> = [
            "hi", "hello", "hey", "hey wingman", "hi wingman", "thanks", "thank you",
            "good morning", "good afternoon", "good evening", "how are you", "who are you",
            "what can you do", "what did you just do", "what did you do",
            "why did you do that", "did that work", "are you done", "tell me what you did",
        ]
        if exactMatches.contains(lower) { return true }
        return lower.hasPrefix("what did you ")
            || lower.hasPrefix("why did you ")
            || lower.hasPrefix("can you explain what you ")
            || lower.hasPrefix("thanks ")
            || lower.hasPrefix("thank you ")
    }

    /// Explicitly starts a fresh Wingman live session, rotating `wingmanSessionId` and clearing
    /// prior in-memory exchanges.
    public func resetWingmanSession() {
        let freshID = UUID().uuidString
        activeWingmanFlowID = freshID
        Task {
            _ = try? await client.call("wingman.start", params: [
                "flow_id": freshID,
                "wingman_session_id": freshID,
                "reset": true,
            ])
        }
    }

    public func enterWingman(
        hideMainWindow: Bool = false,
        presentPanel: Bool = true,
        micStatusOverride: AVAuthorizationStatus? = nil,
        speechStatusOverride: SFSpeechRecognizerAuthorizationStatus? = nil,
        forceNewSession: Bool = false
    ) {
        showSettings = false
        showCommandPalette = false
        dismissComposerPopovers()

        // Reuse ONE continuous wingmanSessionId across summons, voice turns, and ⌘D text turns
        // unless the user explicitly requested a fresh session.
        let sessionFlowID: String
        if forceNewSession || activeWingmanFlowID.isEmpty {
            sessionFlowID = UUID().uuidString
            activeWingmanFlowID = sessionFlowID
        } else {
            sessionFlowID = activeWingmanFlowID
        }
        sessionStreams.removeValue(forKey: Self.wingmanSessionID)

        let micStatus = micStatusOverride ?? AVCaptureDevice.authorizationStatus(for: .audio)
        let speechStatus = speechStatusOverride ?? SFSpeechRecognizer.authorizationStatus()
        let openHotInOrb = Self.shouldOpenWingmanInListeningOrb(
            micStatus: micStatus,
            speechStatus: speechStatus
        )

        isWingmanActive = true
        isWingmanStreaming = false
        wingmanStreamingReply = ""
        wingmanDraftPrompt = ""
        wingmanLiveTools = []
        wingmanPendingApproval = nil
        wingmanErrorMessage = nil
        activeWingmanInstruction = ""
        activeWingmanStartedAt = nil
        activeWingmanActions = []
        activeWingmanAppsUsed = []
        activeWingmanTargetRect = nil
        // Listening-first: open directly in the frosted-glass orb when mic+speech are authorized;
        // otherwise fall back silently to the `Control computer` typing pill without nagging.
        wingmanCompactOrbMode = openHotInOrb
        wingmanTaskPhase = openHotInOrb ? .listening : .idle
        wingmanTaskGoal = ""
        wingmanCurrentStepLabel = ""
        wingmanCompletedSteps = []
        wingmanTaskStartedAt = nil
        showWingmanStatusCard = false
        presentWingmanOverlaysOnScreen = presentPanel
        isOverlayPaused = false
        wingmanReplyDismissed = true
        wingmanStatusLine = openHotInOrb ? "Listening" : "Ready"
        preferBackgroundControl = true
        privacy.refresh()
        if !privacy.screenRecordingGranted || !privacy.accessibilityGranted {
            privacy.startPolling()
        }

        // Upgrade out of Read-only automatically so Wingman actions are never blocked by default ReadOnly mode.
        if permissionMode == .readOnly {
            permissionMode = .allowBasic
            Task { await setPermissionMode(.allowBasic) }
        }

        // Resume or initialize the single continuous Wingman session in the daemon
        // (keeps system prompt + <user_memory> byte-stable for prompt/KV caching).
        Task {
            _ = try? await client.call("wingman.start", params: [
                "flow_id": sessionFlowID,
                "wingman_session_id": sessionFlowID,
                "reset": forceNewSession,
            ])
        }

        // Zero screen perimeter border glow and zero parked idle cursor on entry.
        overlay.beginWingmanSession(flowID: sessionFlowID)
        overlay.isScreenAuraPaused = false
        overlay.isScreenAuraWorking = false
        overlay.showActiveScreenAura = false
        overlay.deactivatePersistentSecondCursor()
        overlay.dismissOnScreenReply()

        if presentPanel {
            screenStream.shieldSensitiveWindows = wingmanPrivacyShieldEnabled
            screenStream.startStreaming()
            let hud = WingmanHUDView(
                privacy: privacy,
                overlay: overlay,
                screenStream: screenStream
            )
            .environmentObject(self)
            .preferredColorScheme(appearance.colorScheme)
            overlay.showWingmanPanel(rootView: hud, focusInput: !openHotInOrb)
            syncWingmanCornerControls()
            if openHotInOrb {
                startWingmanVoice(collapseToCompactOrb: true, continuous: true)
            }
        }

        if hideMainWindow {
            hiddenMainWindowsForWingman = NSApp.windows.filter { isPrimaryAppWindow($0) && $0.isVisible }
            for win in hiddenMainWindowsForWingman {
                win.orderOut(nil)
            }
        }
    }

    public func exitWingman(expandMainWindow: Bool = false, resetSession: Bool = false) {
        wingmanActionCancelled.value = true
        let closingFlowID = activeWingmanFlowID
        if resetSession {
            activeWingmanFlowID = ""
        }
        sessionStreams.removeValue(forKey: Self.wingmanSessionID)
        isWingmanActive = false
        isWingmanStreaming = false
        wingmanStreamingReply = ""
        wingmanDraftPrompt = ""
        wingmanLiveTools = []
        wingmanPendingApproval = nil
        wingmanErrorMessage = nil
        activeWingmanInstruction = ""
        activeWingmanStartedAt = nil
        activeWingmanActions = []
        activeWingmanAppsUsed = []
        wingmanCompactOrbMode = false
        wingmanTaskPhase = .idle
        wingmanTaskGoal = ""
        wingmanCurrentStepLabel = ""
        wingmanCompletedSteps = []
        wingmanTaskStartedAt = nil
        showWingmanStatusCard = false
        activeWingmanTargetRect = nil
        isOverlayPaused = false
        showWingmanWorkLog = false
        if isDictating || voice.isListening {
            voice.stop { [weak self] listening in
                self?.isDictating = listening
                self?.dictationAudioLevel = 0
            }
        }
        Task {
            if resetSession {
                _ = try? await client.call("wingman.stop", params: ["flow_id": closingFlowID])
            } else {
                _ = try? await client.call("wingman.cancel", params: ["flow_id": closingFlowID])
            }
        }
        screenStream.stopStreaming()
        overlay.teardownAllWingmanPanels()
        if !showSettings {
            privacy.stopPolling()
        }
        if expandMainWindow {
            let targets = hiddenMainWindowsForWingman.isEmpty
                ? NSApp.windows.filter { isPrimaryAppWindow($0) }
                : hiddenMainWindowsForWingman
            hiddenMainWindowsForWingman.removeAll()
            for win in targets {
                win.orderFrontRegardless()
            }
        } else {
            hiddenMainWindowsForWingman.removeAll()
        }
    }

    public func expandWingmanBarForTyping() {
        wingmanCompactOrbMode = false
        refreshWingmanPanelLayout(focusInput: true)
    }

    /// Immediately mutes the microphone and smoothly re-expands the circular voice icon back into the full `Control computer` pill.
    public func muteAndExpandWingmanBar() {
        if isDictating {
            voice.stop { [weak self] listening in
                guard let self else { return }
                self.isDictating = listening
                self.dictationAudioLevel = 0
            }
        }
        wingmanCompactOrbMode = false
        refreshWingmanPanelLayout(focusInput: true)
    }

    public func syncWingmanCornerControls() {
        guard isWingmanActive else {
            overlay.hideCornerControls()
            return
        }
        overlay.updateCornerControls(
            isPaused: isOverlayPaused,
            showWorkLog: showWingmanWorkLog,
            workRecordCount: wingmanWorkRecords.count,
            presentWindow: presentWingmanOverlaysOnScreen
        )
    }

    public func refreshWingmanPanelLayout(focusInput: Bool = false) {
        guard isWingmanActive else { return }
        overlay.resizeWingmanPanelToFit(focusInput: focusInput)
        syncWingmanCornerControls()
    }

    // MARK: - Enterprise Voice / STT & Control Deck Actions

    public func syncWingmanVoiceVocabulary() {
        let extra = wingmanCustomVocabulary
            .split(whereSeparator: { $0 == "," || $0 == "\n" || $0 == ";" })
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }
        voice.contextualVocabulary = VoiceDictationManager.buildContextualVocabulary(
            extra: extra,
            runningAppNames: runningApps.map(\.name)
        )
    }

    public func appendWingmanTranscript(_ entry: WingmanTranscriptEntry) {
        wingmanTranscriptHistory.append(entry)
        if wingmanTranscriptHistory.count > 160 {
            wingmanTranscriptHistory.removeFirst(wingmanTranscriptHistory.count - 160)
        }
    }

    public func toggleWingmanMute() {
        isWingmanMuted.toggle()
        voice.setMuted(isWingmanMuted)
        if isWingmanMuted {
            wingmanPartialTranscript = ""
            dictationAudioLevel = 0
            if wingmanTaskPhase == .listening {
                wingmanStatusLine = "Muted"
            }
        } else if isDictating || voice.isListening {
            wingmanStatusLine = "Listening"
        }
        refreshWingmanPanelLayout(focusInput: false)
    }

    public func toggleWingmanPauseResume() {
        Task { @MainActor [weak self] in
            guard let self else { return }
            if self.wingmanTaskPhase == .paused || self.isOverlayPaused {
                await self.resumeWingmanTask()
            } else if self.isWingmanStreaming || self.wingmanTaskPhase == .running {
                await self.pauseWingmanTask()
            } else {
                self.togglePauseOverlay()
            }
        }
    }

    public func setWingmanInputMode(_ mode: WingmanInputMode) {
        wingmanInputMode = mode
        switch mode {
        case .typeOnly:
            disarmVoiceForTyping()
            wingmanCompactOrbMode = false
            refreshWingmanPanelLayout(focusInput: true)
        case .pushToTalk:
            wingmanContinuousVoice = false
            if isDictating || voice.isListening {
                voice.stop { [weak self] listening in
                    self?.isDictating = listening
                    self?.dictationAudioLevel = 0
                }
            }
            wingmanStatusLine = "Hold to talk"
            refreshWingmanPanelLayout(focusInput: false)
        case .handsFree:
            wingmanContinuousVoice = true
            if isWingmanActive && !isOverlayPaused && !isWingmanMuted && !isDictating {
                startWingmanVoice(collapseToCompactOrb: wingmanCompactOrbMode, continuous: true)
            }
            refreshWingmanPanelLayout(focusInput: false)
        }
    }

    public func setWingmanSTTEngine(_ engine: WingmanSTTEngine) {
        wingmanSTTEngine = engine
        wingmanSTTEngineLabel = engine.shortLabel
        if engine.isWhisper {
            Task { await refreshWingmanSTTStatus() }
        }
    }

    public func selectWingmanMicrophone(_ id: String?) {
        let normalized = (id?.isEmpty == true) ? nil : id
        wingmanSelectedMicID = normalized
        voice.selectMicrophone(id: normalized)
    }

    public func toggleWingmanTTS() {
        wingmanTTSEnabled.toggle()
        speech.setMuted(!wingmanTTSEnabled)
        if !wingmanTTSEnabled {
            speech.stopSpeaking()
        }
    }

    public func toggleWingmanOverlayVisibility() {
        wingmanOverlayVisible.toggle()
        if !wingmanOverlayVisible {
            overlay.deactivatePersistentSecondCursor()
            overlay.dismissOnScreenReply()
        }
    }

    public func startNewWingmanSession() {
        wingmanTranscriptHistory.removeAll()
        wingmanPartialTranscript = ""
        wingmanErrorMessage = nil
        wingmanStreamingReply = ""
        enterWingman(
            hideMainWindow: false,
            presentPanel: presentWingmanOverlaysOnScreen,
            forceNewSession: true
        )
    }

    public func toggleWingmanControlDeck() {
        wingmanShowControlDeck.toggle()
        refreshWingmanPanelLayout(focusInput: false)
    }

    public func toggleWingmanTranscriptDrawer() {
        wingmanShowTranscriptDrawer.toggle()
        refreshWingmanPanelLayout(focusInput: false)
    }

    public func clearWingmanTranscriptHistory() {
        wingmanTranscriptHistory.removeAll()
        refreshWingmanPanelLayout(focusInput: false)
    }

    public func discardWingmanPartialTranscript() {
        wingmanPartialTranscript = ""
        voice.discardCurrentUtterance()
        refreshWingmanPanelLayout(focusInput: false)
    }

    public func retryWingmanUtterance(_ entry: WingmanTranscriptEntry) {
        let trimmed = entry.text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        Task { await sendWingmanPrompt(trimmed, isVoiceSubmission: false) }
    }

    public func editAndResendWingmanUtterance(_ entry: WingmanTranscriptEntry) {
        disarmVoiceForTyping()
        isUpdatingDraftFromVoice = true
        wingmanDraftPrompt = entry.text
        isUpdatingDraftFromVoice = false
        wingmanCompactOrbMode = false
        refreshWingmanPanelLayout(focusInput: true)
    }

    public func selectWingmanTargetDisplay(_ displayID: CGDirectDisplayID) {
        wingmanTargetDisplayID = UInt32(displayID)
    }

    public func pushToTalkBegan() {
        guard wingmanInputMode == .pushToTalk else { return }
        if isWingmanMuted {
            isWingmanMuted = false
            voice.setMuted(false)
        }
        speech.bargeInStop()
        if !voice.isListening {
            startWingmanVoice(collapseToCompactOrb: wingmanCompactOrbMode, continuous: false)
        }
        voice.pushToTalkBegan()
    }

    public func pushToTalkEnded() {
        guard wingmanInputMode == .pushToTalk else { return }
        voice.pushToTalkEnded()
    }

    public func openVoiceSettings() {
        showMainWindow()
        openSettings(tab: .computerUse)
    }

    public func refreshWingmanSTTStatus() async {
        var params: [String: Any] = [:]
        let ep = wingmanSTTEndpointURL.trimmingCharacters(in: .whitespacesAndNewlines)
        if !ep.isEmpty {
            params["local_endpoint"] = ep
        }
        guard let resp = try? await client.call("wingman.stt_status", params: params) else {
            return
        }
        var status = WingmanSTTStatus()
        status.appleEnhanced = (resp["apple_enhanced"] as? Bool) ?? true
        status.appleOnDevice = (resp["apple_on_device"] as? Bool) ?? true
        status.cloudWhisperReady = (resp["cloud_whisper_ready"] as? Bool) ?? false
        status.cloudProvider = resp["cloud_provider"] as? String
        status.cloudDefaultModel = resp["cloud_default_model"] as? String
        status.localWhisperReady = (resp["local_whisper_ready"] as? Bool) ?? false
        status.localWhisperBackend = resp["local_whisper_backend"] as? String
        status.localWhisperHint = resp["local_whisper_hint"] as? String
        wingmanSTTStatus = status
    }

    public func testWingmanMicrophone() {
        if wingmanIsTestingMic {
            wingmanIsTestingMic = false
            voice.stop { [weak self] listening in
                self?.isDictating = listening
                self?.dictationAudioLevel = 0
            }
            return
        }
        wingmanIsTestingMic = true
        wingmanMicTestResult = ""
        wingmanMicTestLatencyMs = nil
        syncWingmanVoiceVocabulary()
        voice.setMuted(false)
        voice.start(
            currentDraft: "",
            silenceAutoSubmitSeconds: wingmanEndpointSilenceSeconds,
            continuous: false,
            onUpdate: { [weak self] updated in
                guard let self else { return }
                self.wingmanMicTestResult = updated
                self.wingmanSTTEngineLabel = self.voice.activeEngineLabel
                self.dictationAudioLevel = self.voice.audioLevel
            },
            onAutoSubmit: { [weak self] finalSpoken in
                guard let self else { return }
                self.wingmanMicTestResult = finalSpoken
                self.wingmanMicTestLatencyMs = self.voice.lastLatencyMs
                self.wingmanSTTEngineLabel = self.voice.activeEngineLabel
                self.wingmanIsTestingMic = false
            },
            onStateChange: { [weak self] listening in
                guard let self else { return }
                self.isDictating = listening
                if !listening {
                    self.dictationAudioLevel = 0
                    self.wingmanIsTestingMic = false
                    if let err = self.voice.errorMessage, !err.isEmpty, self.wingmanMicTestResult.isEmpty {
                        self.wingmanMicTestResult = err
                    }
                }
            }
        )
    }

    private func persistWingmanWorkRecords() {
        if let encoded = try? JSONEncoder().encode(Array(wingmanWorkRecords.prefix(100))) {
            defaults.set(encoded, forKey: "soteria.wingmanWorkRecords")
        }
    }

    public func deleteWingmanWorkRecord(id: String) {
        wingmanWorkRecords.removeAll { $0.id == id }
        persistWingmanWorkRecords()
        syncWingmanCornerControls()
    }

    public func clearAllWingmanWorkRecords() {
        wingmanWorkRecords.removeAll()
        defaults.removeObject(forKey: "soteria.wingmanWorkRecords")
        overlay.dismissOnScreenReply()
        syncWingmanCornerControls()
        Task {
            _ = try? await client.call("wingman.clear_context", params: [:])
        }
    }

    public func toggleWingmanVoice() {
        if isDictating {
            voice.stop { [weak self] listening in
                guard let self else { return }
                self.isDictating = listening
                self.dictationAudioLevel = 0
                self.overlay.isScreenAuraWorking = self.isWingmanStreaming || listening
                self.refreshWingmanPanelLayout(focusInput: false)
            }
            return
        }
        startWingmanVoice(collapseToCompactOrb: wingmanDraftPrompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
    }

    public func startWingmanVoice(collapseToCompactOrb: Bool = false, continuous: Bool = true) {
        guard wingmanInputMode != .typeOnly else { return }
        if isOverlayPaused {
            isOverlayPaused = false
            overlay.isScreenAuraPaused = false
            syncWingmanCornerControls()
        }
        if collapseToCompactOrb {
            wingmanCompactOrbMode = true
        }
        syncWingmanVoiceVocabulary()
        let effectiveContinuous = (wingmanInputMode == .pushToTalk) ? false : continuous
        let sessionFlowID = activeWingmanFlowID
        voice.setMuted(isWingmanMuted)
        voice.setLocalTTSSpeaking(speech.isSpeaking || speech.speakingMessageID != nil)
        voice.start(
            currentDraft: wingmanDraftPrompt,
            silenceAutoSubmitSeconds: wingmanEndpointSilenceSeconds,
            continuous: effectiveContinuous,
            onUpdate: { [weak self] updated in
                guard let self, self.isWingmanActive, self.activeWingmanFlowID == sessionFlowID else { return }
                let speaking = self.speech.isSpeaking || self.speech.speakingMessageID != nil
                self.voice.setLocalTTSSpeaking(speaking)
                if speaking && !updated.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    self.speech.bargeInStop()
                }
                self.wingmanPartialTranscript = updated
                self.wingmanSTTEngineLabel = self.voice.activeEngineLabel
                if !self.wingmanCompactOrbMode {
                    self.isUpdatingDraftFromVoice = true
                    self.wingmanDraftPrompt = updated
                    self.isUpdatingDraftFromVoice = false
                }
                self.dictationAudioLevel = self.voice.audioLevel
            },
            onAutoSubmit: { [weak self] spoken in
                Task { @MainActor [weak self] in
                    guard let self, self.isWingmanActive, self.activeWingmanFlowID == sessionFlowID else { return }
                    // Strict typed-over-voice precedence: never flush mic transcript over a user-typed draft.
                    if !self.wingmanDraftPrompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && !self.wingmanCompactOrbMode {
                        return
                    }
                    let cleaned = spoken.trimmingCharacters(in: .whitespacesAndNewlines)
                    guard !cleaned.isEmpty else { return }
                    self.wingmanPartialTranscript = ""
                    self.isUpdatingDraftFromVoice = true
                    self.wingmanDraftPrompt = ""
                    self.isUpdatingDraftFromVoice = false
                    await self.sendWingmanPrompt(cleaned, isVoiceSubmission: true)
                }
            },
            onStateChange: { [weak self] listening in
                guard let self else { return }
                self.isDictating = listening
                if !listening {
                    self.dictationAudioLevel = 0
                } else if self.wingmanTaskPhase == .idle {
                    self.wingmanTaskPhase = .listening
                }
                guard self.isWingmanActive, self.activeWingmanFlowID == sessionFlowID else {
                    return
                }
                self.overlay.isScreenAuraWorking = self.isWingmanStreaming || listening
                if !listening, let err = self.voice.errorMessage, !err.isEmpty {
                    self.wingmanErrorMessage = err
                    self.wingmanCompactOrbMode = false
                    self.overlay.presentOnScreenReply(
                        text: err,
                        activeAction: nil,
                        isStreaming: false,
                        isError: false,
                        anchorTargetQuartzRect: nil,
                        colorScheme: self.appearance.colorScheme,
                        presentWindow: self.presentWingmanOverlaysOnScreen,
                        flowID: sessionFlowID
                    )
                }
                self.refreshWingmanPanelLayout(focusInput: false)
            }
        )
    }

    public func toggleWingmanStatusCard() {
        showWingmanStatusCard.toggle()
        refreshWingmanPanelLayout(focusInput: false)
    }

    public func pauseWingmanTask() async {
        wingmanActionCancelled.value = true
        let flowID = activeWingmanFlowID
        guard !flowID.isEmpty else { return }
        _ = try? await client.call("wingman.pause", params: ["flow_id": flowID])
        wingmanTaskPhase = .paused
        isOverlayPaused = true
        wingmanStatusLine = "Paused"
        refreshWingmanPanelLayout(focusInput: false)
    }

    public func resumeWingmanTask() async {
        wingmanActionCancelled.value = false
        let flowID = activeWingmanFlowID
        guard !flowID.isEmpty else { return }
        _ = try? await client.call("wingman.resume", params: ["flow_id": flowID])
        wingmanTaskPhase = .running
        isOverlayPaused = false
        wingmanStatusLine = "Resuming…"
        refreshWingmanPanelLayout(focusInput: false)
    }

    /// Synchronous `@MainActor` entry point for pressing Enter / clicking Send in the Wingman
    /// typing pill: strictly disarms voice, captures the typed text, flips visible running/thinking
    /// state immediately before any `await`, and then dispatches the UDS call asynchronously.
    @discardableResult
    public func submitWingmanDraftFromUI() -> Task<Void, Never>? {
        let typed = wingmanDraftPrompt.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !typed.isEmpty else { return nil }
        disarmVoiceForTyping()
        let dispatched = beginWingmanSubmissionSync(text: typed, isVoiceSubmission: false)
        return Task { @MainActor [weak self] in
            guard let self else { return }
            await self.dispatchWingmanSubmissionIPC(dispatched)
        }
    }

    private struct PendingWingmanDispatch {
        let flowID: String
        let text: String
        let isLiveSideChannel: Bool
        let isVoiceSubmission: Bool
    }

    private func beginWingmanSubmissionSync(text: String, isVoiceSubmission: Bool) -> PendingWingmanDispatch {
        if !isVoiceSubmission {
            // Strict typed-over-voice precedence: stop any continuous or one-shot mic session immediately.
            disarmVoiceForTyping()
            lastWingmanTurnWasTyped = true
        } else {
            lastWingmanTurnWasTyped = false
        }

        if activeWingmanFlowID.isEmpty {
            activeWingmanFlowID = UUID().uuidString
        }
        let flowID = activeWingmanFlowID
        let isLiveSideChannel = isWingmanStreaming || wingmanTaskPhase == .paused

        // Capture into visible state BEFORE clearing the draft box so the user never sees a blank stall.
        speech.bargeInStop()
        wingmanErrorMessage = nil
        wingmanReplyDismissed = false
        wingmanPartialTranscript = ""
        wingmanTaskGoal = text
        activeWingmanInstruction = text
        isUpdatingDraftFromVoice = true
        wingmanDraftPrompt = ""
        isUpdatingDraftFromVoice = false
        appendWingmanTranscript(
            WingmanTranscriptEntry(
                role: .user,
                text: text,
                targetApp: selectedTargetApp?.name,
                latencyMs: isVoiceSubmission ? voice.lastLatencyMs : nil,
                engine: isVoiceSubmission ? voice.activeEngineLabel : "Typed",
                canRetry: true
            )
        )

        if isLiveSideChannel {
            wingmanStatusLine = "Adjusting…"
            refreshWingmanPanelLayout(focusInput: false)
            return PendingWingmanDispatch(
                flowID: flowID,
                text: text,
                isLiveSideChannel: true,
                isVoiceSubmission: isVoiceSubmission
            )
        }

        if isOverlayPaused {
            isOverlayPaused = false
            overlay.isScreenAuraPaused = false
            syncWingmanCornerControls()
        }

        wingmanStreamingReply = ""
        activeWingmanStartedAt = Date()
        activeWingmanActions = []
        activeWingmanAppsUsed = []
        activeWingmanTargetRect = nil
        wingmanTaskPhase = .running
        wingmanCurrentStepLabel = "Thinking…"
        wingmanCompletedSteps = []
        wingmanTaskStartedAt = Date()
        wingmanStatusLine = "Working"
        wingmanActionCancelled.value = false
        isWingmanStreaming = true

        overlay.showActiveScreenAura = false
        overlay.isScreenAuraWorking = true
        overlay.dismissOnScreenReply()
        refreshWingmanPanelLayout(focusInput: false)

        return PendingWingmanDispatch(
            flowID: flowID,
            text: text,
            isLiveSideChannel: false,
            isVoiceSubmission: isVoiceSubmission
        )
    }

    private func dispatchWingmanSubmissionIPC(_ d: PendingWingmanDispatch) async {
        if d.isLiveSideChannel {
            var params: [String: Any] = [
                "flow_id": d.flowID,
                "wingman_session_id": d.flowID,
                "text": d.text,
                "active_session_id": activeSession?.id ?? "",
            ]
            if !VoiceDictationManager.isShortInterruptPhrase(d.text) && !Self.isConversationalWingmanPrompt(d.text) {
                let liveCtx = screenStream.instantCachedTurnContext()
                if let b64 = liveCtx.jpegBase64, !b64.isEmpty {
                    params["live_screen_jpeg_base64"] = b64
                    params["live_screen_media_type"] = "image/jpeg"
                }
                if !liveCtx.summary.isEmpty {
                    params["live_screen_summary"] = liveCtx.summary
                }
            }
            do {
                _ = try await client.call("wingman.live_input", params: params)
            } catch {
                guard isWingmanActive, activeWingmanFlowID == d.flowID else { return }
                wingmanErrorMessage = error.localizedDescription
                refreshWingmanPanelLayout(focusInput: false)
            }
            return
        }

        do {
            var params: [String: Any] = [
                "flow_id": d.flowID,
                "wingman_session_id": d.flowID,
                "prompt": d.text,
                "active_session_id": activeSession?.id ?? "",
            ]
            if !Self.isConversationalWingmanPrompt(d.text) {
                let liveCtx = screenStream.instantCachedTurnContext()
                guard isWingmanActive, activeWingmanFlowID == d.flowID else { return }
                if let b64 = liveCtx.jpegBase64, !b64.isEmpty {
                    params["live_screen_jpeg_base64"] = b64
                    params["live_screen_media_type"] = "image/jpeg"
                }
                if !liveCtx.summary.isEmpty {
                    params["live_screen_summary"] = liveCtx.summary
                }
            }
            _ = try await client.call("wingman.submit", params: params)
        } catch {
            guard isWingmanActive, activeWingmanFlowID == d.flowID else { return }
            isWingmanStreaming = false
            overlay.isScreenAuraWorking = false
            wingmanTaskPhase = isDictating ? .listening : .idle
            wingmanStatusLine = "Ready"
            wingmanErrorMessage = error.localizedDescription
            if !d.isVoiceSubmission && wingmanDraftPrompt.isEmpty {
                isUpdatingDraftFromVoice = true
                wingmanDraftPrompt = d.text
                isUpdatingDraftFromVoice = false
            }
            refreshWingmanPanelLayout(focusInput: false)
        }
    }

    /// Submits a Wingman utterance or typed instruction.
    /// When `overrideText` is nil or `isVoiceSubmission` is false, strictly disarms voice first
    /// so typed input never races with or flushes the mic buffer.
    public func sendWingmanPrompt(_ overrideText: String? = nil, isVoiceSubmission: Bool = false) async {
        let typedDraft = wingmanDraftPrompt.trimmingCharacters(in: .whitespacesAndNewlines)
        let text: String
        let effectiveVoice: Bool
        if !typedDraft.isEmpty {
            // Typed text always wins over any voice buffer!
            text = typedDraft
            effectiveVoice = false
        } else {
            text = (overrideText ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            effectiveVoice = isVoiceSubmission
        }
        guard !text.isEmpty else { return }
        let dispatched = beginWingmanSubmissionSync(text: text, isVoiceSubmission: effectiveVoice)
        await dispatchWingmanSubmissionIPC(dispatched)
    }

    public func respondToWingmanApproval(choice: String) async {
        guard let approval = wingmanPendingApproval else { return }
        sessionStreams[Self.wingmanSessionID]?.pendingApproval = nil
        syncActiveSessionLiveState()
        refreshWingmanPanelLayout(focusInput: false)
        _ = try? await client.call("run.approve_action", params: [
            "session_id": Self.wingmanSessionID,
            "request_id": approval.id,
            "choice": choice,
        ])
    }

    public func cancelWingmanTurn() async {
        wingmanActionCancelled.value = true
        let flowID = activeWingmanFlowID
        sessionStreams.removeValue(forKey: Self.wingmanSessionID)
        isWingmanStreaming = false
        wingmanTaskPhase = isOverlayPaused ? .paused : ((isDictating || voice.isContinuousSession) ? .listening : .idle)
        wingmanCurrentStepLabel = ""
        clearWingmanActiveTurnTimer()
        wingmanStatusLine = isOverlayPaused ? "Paused" : ((isDictating || voice.isContinuousSession) ? "Listening" : "Ready")
        overlay.isScreenAuraWorking = false
        overlay.showActiveScreenAura = false
        if overlay.currentOnScreenReplyText.isEmpty {
            overlay.dismissOnScreenReply()
        }
        refreshWingmanPanelLayout(focusInput: false)
        _ = try? await client.call("wingman.cancel", params: [
            "flow_id": flowID,
            "wingman_session_id": flowID,
        ])
    }

    public func beginWingmanTurnLocallyForTesting(instruction: String, flowID: String? = nil) {
        if let flowID, !flowID.isEmpty {
            activeWingmanFlowID = flowID
        } else if activeWingmanFlowID.isEmpty {
            activeWingmanFlowID = UUID().uuidString
        }
        activeWingmanInstruction = instruction
        activeWingmanStartedAt = Date()
        activeWingmanActions = []
        activeWingmanAppsUsed = []
        activeWingmanTargetRect = nil
        wingmanStreamingReply = ""
        wingmanErrorMessage = nil
        wingmanReplyDismissed = false
        isWingmanStreaming = true
    }

    public func toggleVoiceDictation() {
        voice.toggle(
            currentDraft: draftPrompt,
            onUpdate: { [weak self] updated in
                guard let self else { return }
                self.isUpdatingDraftFromVoice = true
                self.draftPrompt = updated
                self.isUpdatingDraftFromVoice = false
            },
            onStateChange: { [weak self] listening in
                guard let self else { return }
                self.isDictating = listening
                if !listening, let err = self.voice.errorMessage, !err.isEmpty {
                    self.lastErrorMessage = err
                }
            }
        )
    }

    public func applyTitleLocally(sessionID: String, title: String) {
        if let active = activeSession, active.id == sessionID {
            activeSession = SessionItem(
                id: active.id,
                cwd: active.cwd,
                workspaceRoot: active.workspaceRoot,
                title: title,
                model: active.model,
                provider: active.provider,
                updatedAt: active.updatedAt
            )
        }
    }

    /// Synchronous `@MainActor` submit entry point for pressing Enter / clicking Send in Chat.
    /// Disarms mic, appends optimistic user message, flips `isStreaming = true`, and clears input
    /// strictly BEFORE awaiting UDS session creation or turn IPC.
    @discardableResult
    public func submitChatDraftFromUI() -> Task<Void, Never>? {
        disarmVoiceForTyping()
        let text = draftPrompt.trimmingCharacters(in: .whitespacesAndNewlines)
        let stagedAttachments = pendingAttachments
        let guardResult = composerSendGuard
        guard guardResult.canSend else {
            if let banner = guardResult.visionBlockedBanner {
                lastErrorMessage = banner
            }
            return nil
        }
        guard !text.isEmpty || !stagedAttachments.isEmpty else { return nil }
        let activeStreaming = activeSession.flatMap { sessionStreams[$0.id]?.isStreaming } ?? false
        if activeStreaming {
            if text.hasPrefix("/") && stagedAttachments.isEmpty {
                showAttachmentNotice("Wait for the current turn to finish before running \(text).")
                return nil
            }
            enqueuePrompt(
                text,
                source: "composer",
                attachments: stagedAttachments,
                sessionID: activeSession?.id
            )
            isUpdatingDraftFromVoice = true
            draftPrompt = ""
            isUpdatingDraftFromVoice = false
            pendingAttachments = []
            return nil
        }

        // Slash commands execute locally/via RPC without appending an optimistic LLM bubble.
        if text.hasPrefix("/") && stagedAttachments.isEmpty {
            return Task { @MainActor [weak self] in
                await self?.executeSlashCommand(text)
            }
        }

        isUpdatingDraftFromVoice = true
        draftPrompt = ""
        isUpdatingDraftFromVoice = false
        pendingAttachments = []
        return submitPreparedChatTurn(text: text, stagedAttachments: stagedAttachments)
    }

    @discardableResult
    private func submitPreparedChatTurn(
        text: String,
        stagedAttachments: [PendingAttachment],
        requeueOnFailure: QueuedPrompt? = nil
    ) -> Task<Void, Never> {
        let optimisticMessage = ChatMessage(
            id: UUID().uuidString,
            role: "user",
            content: text,
            attachments: stagedAttachments.map { $0.toSentAttachment() },
            toolSteps: [],
            errorBanner: nil
        )
        let targetKey = activeSession?.id ?? "__pending_new_chat__"
        if let sid = activeSession?.id {
            manuallyCancelledSessionIDs.remove(sid)
        }
        speech.stop()
        lastErrorMessage = nil
        isOverlayPaused = false
        messages.append(optimisticMessage)
        let live = SessionLiveTurnState()
        live.isStreaming = true
        live.snapshotMessages = messages
        live.beginFreshTurnTimer()
        live.uiLifecycle.beginTurn()
        sessionStreams[targetKey] = live
        if activeSession != nil {
            syncActiveSessionLiveState()
        } else {
            isStreaming = true
        }

        return Task { @MainActor [weak self] in
            await self?.dispatchChatDraftIPC(
                text: text,
                stagedAttachments: stagedAttachments,
                optimisticMessageID: optimisticMessage.id,
                pendingKey: targetKey,
                requeueOnFailure: requeueOnFailure
            )
        }
    }

    private func dispatchChatDraftIPC(
        text: String,
        stagedAttachments: [PendingAttachment],
        optimisticMessageID: String,
        pendingKey: String,
        requeueOnFailure: QueuedPrompt? = nil
    ) async {
        let titleSeed = !text.isEmpty ? text : (stagedAttachments.first?.name ?? "Attachment")
        if activeSession == nil {
            guard let createdID = await persistStandaloneSessionForSend() else {
                sessionStreams.removeValue(forKey: pendingKey)
                messages.removeAll { $0.id == optimisticMessageID }
                isUpdatingDraftFromVoice = true
                draftPrompt = text
                isUpdatingDraftFromVoice = false
                pendingAttachments = stagedAttachments
                syncActiveSessionLiveState()
                if lastErrorMessage == nil {
                    lastErrorMessage = "Failed to start chat session. Please try again."
                }
                return
            }
            let initialTitle = Self.provisionalTitle(for: titleSeed)
            if !initialTitle.isEmpty {
                applyTitleLocally(sessionID: createdID, title: initialTitle)
            }
            if let pendingLive = sessionStreams.removeValue(forKey: pendingKey) {
                sessionStreams[createdID] = pendingLive
            }
            syncActiveSessionLiveState()
        } else if let cur = activeSession,
                  cur.title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                    || cur.title.trimmingCharacters(in: .whitespacesAndNewlines).caseInsensitiveCompare("New chat") == .orderedSame {
            let initialTitle = Self.provisionalTitle(for: titleSeed)
            if !initialTitle.isEmpty {
                applyTitleLocally(sessionID: cur.id, title: initialTitle)
            }
        }
        guard let sid = activeSession?.id else { return }

        if let app = selectedTargetApp {
            overlay.showTargetPill(appName: app.name, windowFrame: app.frame, isPaused: isOverlayPaused)
            overlay.moveFloatingCursor(
                to: CGPoint(x: app.frame.midX, y: app.frame.midY),
                click: false
            )
        }

        do {
            var params: [String: Any] = [
                "session_id": sid,
                "prompt": text,
                "prefer_background": preferBackgroundControl,
                "wingman_mode": false,
            ]
            if hasHydratedPermissionMode {
                params["permission_mode"] = permissionMode.rawValue
            }
            if !stagedAttachments.isEmpty {
                params["attachments"] = stagedAttachments.map { $0.toRPCParam() }
            }
            if !activeSupportedEfforts.isEmpty {
                params["reasoning_effort"] = activeEffort
            }
            if let app = selectedTargetApp {
                params["control_apps"] = [app.bundleID]
            } else if permissionMode != .readOnly {
                params["control_apps"] = ["*"]
            }
            _ = try await client.call("run.submit_turn", params: params)
            await refreshSidebar()
        } catch {
            sessionStreams.removeValue(forKey: sid)
            messages.removeAll { $0.id == optimisticMessageID }
            if let requeueOnFailure {
                queuedPrompts.insert(requeueOnFailure, at: 0)
            } else {
                isUpdatingDraftFromVoice = true
                draftPrompt = text
                isUpdatingDraftFromVoice = false
                pendingAttachments = stagedAttachments
            }
            syncActiveSessionLiveState()
            lastErrorMessage = error.localizedDescription
            overlay.hideTransientOverlays(clearScreenAnnotations: false)
        }
    }

    public func sendDraft() async {
        if let task = submitChatDraftFromUI() {
            await task.value
        }
    }

    public func regenerateResponse(forMessageID messageID: String) async {
        let activeStreaming = activeSession.flatMap { sessionStreams[$0.id]?.isStreaming } ?? false
        guard !activeStreaming, let sid = activeSession?.id else { return }
        guard let msgIdx = messages.firstIndex(where: { $0.id == messageID }) else { return }

        // Find the preceding user message for this assistant reply.
        var userIdx: Int? = nil
        var cursor = msgIdx - 1
        while cursor >= 0 {
            if messages[cursor].role == "user" {
                userIdx = cursor
                break
            }
            cursor -= 1
        }
        guard let targetUserIdx = userIdx else { return }
        let userPrompt = messages[targetUserIdx].content.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !userPrompt.isEmpty else { return }

        speech.stop()
        lastErrorMessage = nil
        isOverlayPaused = false
        messages = Array(messages.prefix(targetUserIdx + 1))

        let live = SessionLiveTurnState()
        live.isStreaming = true
        live.snapshotMessages = messages
        live.beginFreshTurnTimer()
        live.uiLifecycle.beginTurn()
        sessionStreams[sid] = live
        syncActiveSessionLiveState()

        do {
            var params: [String: Any] = [
                "session_id": sid,
                "prompt": userPrompt,
                "prefer_background": preferBackgroundControl,
                "wingman_mode": false,
            ]
            if hasHydratedPermissionMode {
                params["permission_mode"] = permissionMode.rawValue
            }
            if !activeSupportedEfforts.isEmpty {
                params["reasoning_effort"] = activeEffort
            }
            if let app = selectedTargetApp {
                params["control_apps"] = [app.bundleID]
            } else if permissionMode != .readOnly {
                params["control_apps"] = ["*"]
            }
            _ = try await client.call("run.submit_turn", params: params)
            await refreshSidebar()
        } catch {
            sessionStreams.removeValue(forKey: sid)
            syncActiveSessionLiveState()
            lastErrorMessage = error.localizedDescription
            overlay.hideTransientOverlays(clearScreenAnnotations: false)
        }
    }

    public func respondToApproval(choice: String) async {
        guard let approval = pendingApproval else { return }
        sessionStreams[approval.sessionID]?.pendingApproval = nil
        syncActiveSessionLiveState()
        _ = try? await client.call("run.approve_action", params: [
            "session_id": approval.sessionID,
            "request_id": approval.id,
            "choice": choice,
        ])
    }

    public func cancelActiveTurn(preservePauseState: Bool = false) async {
        guard let sid = activeSession?.id else { return }
        manuallyCancelledSessionIDs.insert(sid)
        _ = try? await client.call("run.cancel", params: ["session_id": sid])
        if let finished = sessionStreams.removeValue(forKey: sid) {
            finished.endTurnTimerAndCleanup()
            finished.uiLifecycle.closeTurn()
        }
        syncActiveSessionLiveState()
        if !preservePauseState {
            isOverlayPaused = false
        }
        if sessionStreams.isEmpty {
            overlay.hideTransientOverlays(clearScreenAnnotations: false)
        }
    }

    private func dispatchNextQueuedPromptIfIdle(for sid: String) {
        guard activeSession?.id == sid else { return }
        guard !(sessionStreams[sid]?.isStreaming ?? false) else { return }
        guard !manuallyCancelledSessionIDs.contains(sid) else { return }
        guard let idx = queuedPrompts.firstIndex(where: { $0.sessionID == sid || $0.sessionID == nil }) else {
            return
        }
        let next = queuedPrompts.remove(at: idx)
        if let interceptor = queuedDispatchInterceptorForTesting {
            interceptor(next)
            return
        }
        _ = submitPreparedChatTurn(
            text: next.text,
            stagedAttachments: next.attachments,
            requeueOnFailure: next
        )
    }

    public func togglePauseOverlay() {
        isOverlayPaused.toggle()
        overlay.isScreenAuraPaused = isOverlayPaused
        if isWingmanActive {
            if isOverlayPaused {
                if isDictating {
                    voice.stop { [weak self] listening in
                        self?.isDictating = listening
                        self?.dictationAudioLevel = 0
                    }
                }
                if isWingmanStreaming {
                    Task { await cancelWingmanTurn() }
                }
                wingmanTaskPhase = .paused
                wingmanStatusLine = "Paused"
            } else {
                wingmanTaskPhase = (isDictating || voice.isContinuousSession) ? .listening : .idle
                wingmanStatusLine = "Ready"
                if wingmanContinuousVoice && !isDictating && presentWingmanOverlaysOnScreen {
                    startWingmanVoice(collapseToCompactOrb: wingmanCompactOrbMode)
                }
            }
            refreshWingmanPanelLayout(focusInput: false)
        }
        if let app = selectedTargetApp {
            overlay.showTargetPill(appName: app.name, windowFrame: app.frame, isPaused: isOverlayPaused)
        }
    }

    public func selectProfile(_ profileID: String) async {
        do {
            let res = try await client.call("settings.select_profile", params: [
                "profile_id": profileID,
                "session_id": activeSession?.id ?? "",
            ])
            if let model = res["model"] as? String {
                activeModelLabel = shortModelLabel(model)
            }
            await refreshSettings()
            await refreshModelCatalog(live: false)
            await refreshComputerUse()
        } catch {
            lastErrorMessage = error.localizedDescription
        }
    }

    public func markSessionDeletedLocallyForTesting(_ sessionID: String) {
        deletedSessionIDs.insert(sessionID)
        sessionStreams.removeValue(forKey: sessionID)
        syncActiveSessionLiveState()
    }

    private func clearWingmanActiveTurnTimer() {
        activeWingmanStartedAt = nil
        wingmanTaskStartedAt = nil
    }

    public func beginTurnLocallyForTesting(sessionID: String, snapshotMessages: [ChatMessage] = []) {
        let live = SessionLiveTurnState()
        live.isStreaming = true
        live.snapshotMessages = snapshotMessages
        live.beginFreshTurnTimer()
        live.uiLifecycle.beginTurn()
        sessionStreams[sessionID] = live
        syncActiveSessionLiveState()
    }

    public func switchActiveSessionLocallyForTesting(_ session: SessionItem?, messages: [ChatMessage] = []) {
        activeSession = session
        if let sid = session?.id, let live = sessionStreams[sid], live.isStreaming {
            self.messages = live.snapshotMessages
            self.lastErrorMessage = live.lastErrorMessage
        } else {
            self.messages = messages
            self.lastErrorMessage = nil
        }
        syncActiveSessionLiveState()
    }

    public func processNotification(_ params: [String: Any]) {
        let type = (params["type"] as? String) ?? (params["kind"] as? String) ?? ""

        // Standalone WingmanFlowEngine streaming & full-duplex live status events
        if type == "wingman_delta"
            || type == "wingman.reply_delta"
            || type == "wingman_action"
            || type == "wingman_done"
            || type == "wingman_error"
            || type == "wingman_status_tick"
            || type == "wingman_status_report"
            || type == "wingman_steer_ack"
        {
            let flowID = (params["flow_id"] as? String) ?? ""
            guard isWingmanActive,
                  !activeWingmanFlowID.isEmpty,
                  (flowID.isEmpty || flowID == activeWingmanFlowID)
            else {
                return
            }

            func applyWingmanTaskStateDict(_ st: [String: Any]) {
                if let phaseRaw = st["phase"] as? String,
                   let parsedPhase = WingmanTaskPhase(rawValue: phaseRaw) {
                    wingmanTaskPhase = parsedPhase
                    isWingmanStreaming = (parsedPhase == .running)
                    isOverlayPaused = (parsedPhase == .paused)
                }
                if let goal = st["goal"] as? String, !goal.isEmpty {
                    wingmanTaskGoal = goal
                }
                if let label = st["current_step_label"] as? String {
                    wingmanCurrentStepLabel = label
                    if !label.isEmpty {
                        wingmanStatusLine = label
                    }
                }
                if let completed = st["completed_steps"] as? [String] {
                    wingmanCompletedSteps = completed
                }
                if let startedMs = st["started_at_ms"] as? NSNumber, startedMs.doubleValue > 0 {
                    wingmanTaskStartedAt = Date(timeIntervalSince1970: startedMs.doubleValue / 1000.0)
                }
                recordWingmanTelemetry(from: st)
            }

            switch type {
            case "wingman_status_tick":
                if let st = params["state"] as? [String: Any] {
                    applyWingmanTaskStateDict(st)
                }
                refreshWingmanPanelLayout(focusInput: false)

            case "wingman_status_report":
                if let st = params["state"] as? [String: Any] {
                    applyWingmanTaskStateDict(st)
                }
                let isSideQuestion = (params["is_side_question"] as? Bool) ?? false
                let summary = ((params["summary"] as? String) ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
                if !isSideQuestion {
                    showWingmanStatusCard = true
                }
                if isSideQuestion && !summary.isEmpty {
                    wingmanReplyDismissed = false
                    overlay.presentOnScreenReply(
                        text: WingmanOnScreenReplyCard.cleanDisplayMarkdown(summary),
                        activeAction: nil,
                        isStreaming: false,
                        isError: false,
                        anchorTargetQuartzRect: activeWingmanTargetRect,
                        colorScheme: appearance.colorScheme,
                        presentWindow: presentWingmanOverlaysOnScreen,
                        flowID: activeWingmanFlowID
                    )
                }
                refreshWingmanPanelLayout(focusInput: false)

            case "wingman_steer_ack":
                // Steering is applied silently without floating toast pills under the orb.
                break

            case "wingman_delta", "wingman.reply_delta":
                if let delta = params["delta"] as? String, !delta.isEmpty {
                    wingmanReplyDismissed = false
                    wingmanStreamingReply.append(delta)
                    let cleaned = WingmanOnScreenReplyCard.cleanDisplayMarkdown(wingmanStreamingReply)
                    if !cleaned.isEmpty {
                        overlay.presentOnScreenReply(
                            text: cleaned,
                            activeAction: nil,
                            isStreaming: true,
                            isError: false,
                            anchorTargetQuartzRect: activeWingmanTargetRect,
                            colorScheme: appearance.colorScheme,
                            presentWindow: presentWingmanOverlaysOnScreen,
                            flowID: activeWingmanFlowID
                        )
                    }
                }

            case "wingman_action":
                recordWingmanTelemetry(from: params)
                if let summary = params["summary"] as? String, !summary.isEmpty {
                    activeWingmanActions.append(summary)
                    wingmanStatusLine = summary
                    let appUsed = params["app_used"] as? String
                    let durMs = (params["exec_ms"] as? Int) ?? (params["duration_ms"] as? Int)
                    appendWingmanTranscript(
                        WingmanTranscriptEntry(
                            role: .action,
                            text: summary,
                            targetApp: (appUsed?.isEmpty == false) ? appUsed : nil,
                            latencyMs: durMs
                        )
                    )
                    if summary.hasPrefix("Updated memory") {
                        showToast("Updated memory")
                        Task { await refreshUserMemory() }
                    }
                }
                if let appUsed = params["app_used"] as? String,
                   !appUsed.isEmpty,
                   !activeWingmanAppsUsed.contains(appUsed) {
                    activeWingmanAppsUsed.append(appUsed)
                }
                if let rectArr = params["anchor_rect"] as? [NSNumber], rectArr.count >= 4 {
                    activeWingmanTargetRect = CGRect(
                        x: rectArr[0].doubleValue,
                        y: rectArr[1].doubleValue,
                        width: rectArr[2].doubleValue,
                        height: rectArr[3].doubleValue
                    )
                } else if let rectDoubles = params["anchor_rect"] as? [Double], rectDoubles.count >= 4 {
                    activeWingmanTargetRect = CGRect(
                        x: rectDoubles[0],
                        y: rectDoubles[1],
                        width: rectDoubles[2],
                        height: rectDoubles[3]
                    )
                }
                let cleaned = WingmanOnScreenReplyCard.cleanDisplayMarkdown(wingmanStreamingReply)
                if !cleaned.isEmpty && !wingmanReplyDismissed && overlay.isOnScreenReplyVisible {
                    overlay.presentOnScreenReply(
                        text: cleaned,
                        activeAction: nil,
                        isStreaming: true,
                        isError: false,
                        anchorTargetQuartzRect: activeWingmanTargetRect,
                        colorScheme: appearance.colorScheme,
                        presentWindow: presentWingmanOverlaysOnScreen,
                        flowID: activeWingmanFlowID
                    )
                }

            case "wingman_done":
                recordWingmanTelemetry(from: params)
                let wasCancelled = (params["cancelled"] as? Bool) ?? false
                isWingmanStreaming = false
                wingmanTaskPhase = (isDictating || voice.isContinuousSession) ? .listening : .idle
                wingmanStatusLine = (isDictating || voice.isContinuousSession) ? "Listening" : "Ready"
                if !wasCancelled {
                    wingmanCurrentStepLabel = ""
                }
                overlay.showActiveScreenAura = false
                overlay.isScreenAuraWorking = false

                if let serverActions = params["actions"] as? [String], activeWingmanActions.isEmpty {
                    activeWingmanActions = serverActions
                }
                if let serverApps = params["apps_used"] as? [String] {
                    for app in serverApps where !app.isEmpty && !activeWingmanAppsUsed.contains(app) {
                        activeWingmanAppsUsed.append(app)
                    }
                }

                let rawReply = (params["reply"] as? String) ?? wingmanStreamingReply
                let finalReply = WingmanOnScreenReplyCard.cleanDisplayMarkdown(rawReply)
                wingmanStreamingReply = finalReply

                if !wasCancelled {
                    if !finalReply.isEmpty {
                        appendWingmanTranscript(
                            WingmanTranscriptEntry(
                                role: .assistant,
                                text: finalReply,
                                targetApp: activeWingmanAppsUsed.last,
                                latencyMs: params["duration_ms"] as? Int
                            )
                        )
                        if wingmanTTSEnabled && !speech.isMuted && presentWingmanOverlaysOnScreen {
                            speech.speak(text: finalReply)
                        }
                    }
                    if !finalReply.isEmpty && !wingmanReplyDismissed && wingmanOverlayVisible {
                        overlay.presentOnScreenReply(
                            text: finalReply,
                            activeAction: nil,
                            isStreaming: false,
                            isError: false,
                            anchorTargetQuartzRect: activeWingmanTargetRect,
                            colorScheme: appearance.colorScheme,
                            presentWindow: presentWingmanOverlaysOnScreen,
                            flowID: activeWingmanFlowID
                        )
                    } else {
                        overlay.dismissOnScreenReply()
                    }

                    let instruction = activeWingmanInstruction.trimmingCharacters(in: .whitespacesAndNewlines)
                    if !instruction.isEmpty && (!finalReply.isEmpty || !activeWingmanActions.isEmpty) {
                        let elapsedMs: Int = {
                            if let ms = params["duration_ms"] as? Int, ms > 0 { return ms }
                            return activeWingmanStartedAt.map {
                                max(1, Int(Date().timeIntervalSince($0) * 1000.0))
                            } ?? 0
                        }()
                        let iso = ISO8601DateFormatter().string(from: Date())
                        let record = WingmanWorkRecord(
                            createdAtISO: iso,
                            instruction: instruction,
                            reply: finalReply,
                            actions: activeWingmanActions,
                            appsUsed: activeWingmanAppsUsed,
                            durationMs: elapsedMs
                        )
                        wingmanWorkRecords.insert(record, at: 0)
                        if wingmanWorkRecords.count > 100 {
                            wingmanWorkRecords = Array(wingmanWorkRecords.prefix(100))
                        }
                        persistWingmanWorkRecords()
                    }

                    if wingmanContinuousVoice && !lastWingmanTurnWasTyped && isWingmanActive && !isDictating && !isOverlayPaused && presentWingmanOverlaysOnScreen {
                        startWingmanVoice(collapseToCompactOrb: true)
                    } else if wingmanCompactOrbMode && !isDictating {
                        wingmanCompactOrbMode = false
                    }
                }
                clearWingmanActiveTurnTimer()
                refreshWingmanPanelLayout(focusInput: false)

            case "wingman_error":
                recordWingmanTelemetry(from: params)
                isWingmanStreaming = false
                wingmanTaskPhase = (isDictating || voice.isContinuousSession) ? .listening : .idle
                wingmanCurrentStepLabel = ""
                clearWingmanActiveTurnTimer()
                wingmanStatusLine = (isDictating || voice.isContinuousSession) ? "Listening" : "Ready"
                overlay.showActiveScreenAura = false
                overlay.isScreenAuraWorking = false
                let rawMsg = ((params["message"] as? String) ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
                let errorKind = ((params["error_kind"] as? String) ?? (params["reason"] as? String) ?? "").lowercased()
                let isStuckLoop = (params["stuck_loop"] as? Bool) == true || errorKind == "stuck_loop"
                if !rawMsg.isEmpty || isStuckLoop {
                    let resolved = AppState.resolveWingmanErrorMessage(
                        rawMessage: rawMsg,
                        errorKind: errorKind,
                        stuckLoop: isStuckLoop
                    )
                    wingmanErrorMessage = resolved.displayMessage
                    appendWingmanTranscript(
                        WingmanTranscriptEntry(
                            role: .error,
                            text: resolved.displayMessage,
                            errorKind: errorKind.isEmpty ? (isStuckLoop ? "stuck_loop" : nil) : errorKind,
                            canRetry: !activeWingmanInstruction.isEmpty
                        )
                    )
                    if resolved.shouldShowOnScreen && wingmanOverlayVisible {
                        overlay.presentOnScreenReply(
                            text: resolved.displayMessage,
                            activeAction: nil,
                            isStreaming: false,
                            isError: true,
                            anchorTargetQuartzRect: nil,
                            colorScheme: appearance.colorScheme,
                            presentWindow: presentWingmanOverlaysOnScreen,
                            flowID: activeWingmanFlowID
                        )
                    } else {
                        overlay.dismissOnScreenReply()
                    }
                }
                refreshWingmanPanelLayout(focusInput: false)

            default:
                break
            }
            return
        }

        if type == "session_titled",
           let sid = params["session_id"] as? String,
           sid != Self.wingmanSessionID,
           let title = params["title"] as? String,
           !title.isEmpty {
            applyTitleLocally(sessionID: sid, title: title)
            Task { await refreshSidebar() }
            return
        }
        guard let sid = params["session_id"] as? String, !sid.isEmpty else { return }
        if deletedSessionIDs.contains(sid) {
            if type == "turn_completed" {
                deletedSessionIDs.remove(sid)
            }
            return
        }

        let isWingmanSession = (sid == Self.wingmanSessionID)
        let isForegroundSession = (sid == activeSession?.id)

        if type == "turn_completed" {
            let wasCancelled = (params["cancelled"] as? Bool) ?? false
            let wasManuallyCancelled = manuallyCancelledSessionIDs.remove(sid) != nil
            let finished = sessionStreams.removeValue(forKey: sid)
            finished?.endTurnTimerAndCleanup()
            finished?.uiLifecycle.closeTurn()
            let finalStreamedReply = WingmanOnScreenReplyCard.cleanDisplayMarkdown(
                finished?.streamingAssistantText ?? ""
            )
            let savedError = finished?.lastErrorMessage
            let hadError = (savedError != nil) || (!isWingmanSession && isForegroundSession && lastErrorMessage != nil)
            let suppressQueuedAutoDispatch = wasCancelled || wasManuallyCancelled || hadError
            syncActiveSessionLiveState()

            if isWingmanSession {
                guard isWingmanActive else { return }
                overlay.isScreenAuraWorking = false
                overlay.showActiveScreenAura = false
                clearWingmanActiveTurnTimer()
                wingmanStatusLine = "Ready"
                if let savedError {
                    let parsed = AppState.parseProviderError(savedError)
                    if !parsed.isCancelled {
                        wingmanErrorMessage = savedError
                        overlay.presentOnScreenReply(
                            text: parsed.message,
                            activeAction: nil,
                            isStreaming: false,
                            isError: true,
                            anchorTargetQuartzRect: nil,
                            colorScheme: appearance.colorScheme,
                            presentWindow: presentWingmanOverlaysOnScreen,
                            flowID: activeWingmanFlowID
                        )
                    }
                } else if !wasCancelled {
                    if !finalStreamedReply.isEmpty {
                        overlay.presentOnScreenReply(
                            text: finalStreamedReply,
                            activeAction: nil,
                            isStreaming: false,
                            isError: false,
                            anchorTargetQuartzRect: activeWingmanTargetRect,
                            colorScheme: appearance.colorScheme,
                            presentWindow: presentWingmanOverlaysOnScreen,
                            flowID: activeWingmanFlowID
                        )
                    } else {
                        overlay.dismissOnScreenReply()
                    }

                    let actionSummaries = (finished?.liveTools ?? []).map(\.summary)
                    let instruction = activeWingmanInstruction.trimmingCharacters(in: .whitespacesAndNewlines)
                    if !instruction.isEmpty && (!finalStreamedReply.isEmpty || !actionSummaries.isEmpty) {
                        let elapsedMs = activeWingmanStartedAt.map {
                            max(1, Int(Date().timeIntervalSince($0) * 1000.0))
                        } ?? 0
                        let iso = ISO8601DateFormatter().string(from: Date())
                        let record = WingmanWorkRecord(
                            createdAtISO: iso,
                            instruction: instruction,
                            reply: finalStreamedReply,
                            actions: actionSummaries,
                            appsUsed: activeWingmanAppsUsed,
                            durationMs: elapsedMs
                        )
                        wingmanWorkRecords.insert(record, at: 0)
                        if wingmanWorkRecords.count > 100 {
                            wingmanWorkRecords = Array(wingmanWorkRecords.prefix(100))
                        }
                        persistWingmanWorkRecords()
                    }

                    if wingmanContinuousVoice && !lastWingmanTurnWasTyped && isWingmanActive && !isDictating && !isOverlayPaused && presentWingmanOverlaysOnScreen {
                        startWingmanVoice(collapseToCompactOrb: true)
                    } else if wingmanCompactOrbMode && !isDictating {
                        wingmanCompactOrbMode = false
                    }
                }
                clearWingmanActiveTurnTimer()
                refreshWingmanPanelLayout(focusInput: false)
                return
            }

            if sessionStreams.isEmpty {
                overlay.hideTransientOverlays(clearScreenAnnotations: false)
            }
            if isForegroundSession {
                if let savedError {
                    lastErrorMessage = savedError
                } else if finished != nil && !wasCancelled && !wasManuallyCancelled && !hadError && NSApp != nil {
                    SoteriaHaptics.alignment()
                }
                if !suppressQueuedAutoDispatch && queuedDispatchInterceptorForTesting != nil {
                    dispatchNextQueuedPromptIfIdle(for: sid)
                    return
                }
                Task {
                    await selectSession(sid, preserveError: hadError)
                    await refreshSidebar()
                    if !suppressQueuedAutoDispatch {
                        self.dispatchNextQueuedPromptIfIdle(for: sid)
                    }
                }
            } else {
                Task {
                    await refreshSidebar()
                }
            }
            return
        }

        let live: SessionLiveTurnState = {
            if let existing = sessionStreams[sid] {
                return existing
            }
            let created = SessionLiveTurnState()
            created.isStreaming = true
            if isForegroundSession && !isWingmanSession {
                created.snapshotMessages = messages
            }
            created.uiLifecycle.beginTurn()
            sessionStreams[sid] = created
            return created
        }()

        switch type {
        case "turn_started":
            // Always stamp a fresh monotonic timer and clear any stale entries from prior turns.
            live.liveTimeline.removeAll()
            live.liveTools.removeAll()
            live.streamingAssistantText = ""
            live.lastErrorMessage = nil
            if isForegroundSession && !isWingmanSession {
                lastErrorMessage = nil
            }
            live.beginFreshTurnTimer()
            live.isStreaming = true
        case "thought_start":
            if !isWingmanSession {
                let thoughtID = (params["thought_id"] as? String) ?? UUID().uuidString
                if !live.liveTimeline.contains(where: {
                    if case .thought(let t) = $0 { return t.id == thoughtID }
                    return false
                }) {
                    live.finishAnyStreamingThought()
                    live.liveTimeline.append(.thought(ThoughtBlock(
                        id: thoughtID,
                        text: "",
                        durationMs: nil,
                        isStreaming: true,
                        startedAt: Date()
                    )))
                }
            }
        case "thought_delta":
            if !isWingmanSession, let delta = params["delta"] as? String, !delta.isEmpty {
                let thoughtID = (params["thought_id"] as? String) ?? "thought-active"
                if let idx = live.liveTimeline.lastIndex(where: {
                    if case .thought(let t) = $0 { return t.id == thoughtID }
                    return false
                }), case .thought(var block) = live.liveTimeline[idx] {
                    block.text.append(delta)
                    live.liveTimeline[idx] = .thought(block)
                } else {
                    live.liveTimeline.append(.thought(ThoughtBlock(
                        id: thoughtID,
                        text: delta,
                        durationMs: nil,
                        isStreaming: true,
                        startedAt: Date()
                    )))
                }
            }
        case "thought_end":
            if !isWingmanSession {
                let thoughtID = (params["thought_id"] as? String) ?? ""
                let durMs = (params["duration_ms"] as? NSNumber)?.intValue
                if let idx = live.liveTimeline.lastIndex(where: {
                    if case .thought(let t) = $0 { return thoughtID.isEmpty ? t.isStreaming : t.id == thoughtID }
                    return false
                }), case .thought(var block) = live.liveTimeline[idx] {
                    block.isStreaming = false
                    if let durMs {
                        block.durationMs = durMs
                    } else if let startedAt = block.startedAt {
                        block.durationMs = max(1, Int(Date().timeIntervalSince(startedAt) * 1000))
                    }
                    live.liveTimeline[idx] = .thought(block)
                }
            }
        case "text_delta":
            if let delta = params["delta"] as? String {
                if !delta.isEmpty {
                    live.finishAnyStreamingThought()
                    // Separate interleaved narration emitted after a tool call with a blank line
                    // so distinct assistant segments never merge into one run-on paragraph.
                    if let lastEntry = live.liveTimeline.last,
                       case .action = lastEntry,
                       !live.streamingAssistantText.isEmpty,
                       !live.streamingAssistantText.hasSuffix("\n\n"),
                       !delta.hasPrefix("\n") {
                        live.streamingAssistantText.append(live.streamingAssistantText.hasSuffix("\n") ? "\n" : "\n\n")
                    }
                }
                live.streamingAssistantText.append(delta)
            }
        case "ui_stream":
            if let ev = params["event"] as? [String: Any] {
                let evType = (ev["type"] as? String) ?? ""
                if evType == "text_delta", let delta = ev["delta"] as? String {
                    live.streamingAssistantText.append(delta)
                } else if !isWingmanSession && live.uiLifecycle.applyStreamEvent(ev) {
                    live.liveVisualBlocks = live.uiLifecycle.activeBlocks
                }
            }
        case "ui":
            if !isWingmanSession && live.uiLifecycle.applyStreamEvent(["type": "ui", "block": params["block"] ?? [:]]) {
                live.liveVisualBlocks = live.uiLifecycle.activeBlocks
            }
        case "ui_update":
            if !isWingmanSession && live.uiLifecycle.applyStreamEvent(params.merging(["type": "ui_update"]) { a, _ in a }) {
                live.liveVisualBlocks = live.uiLifecycle.activeBlocks
            }
        case "ui_remove":
            if !isWingmanSession && live.uiLifecycle.applyStreamEvent(["type": "ui_remove", "block_id": params["block_id"] ?? ""]) {
                live.liveVisualBlocks = live.uiLifecycle.activeBlocks
            }
        case "tool_requested":
            live.finishAnyStreamingThought()
            let toolID = (params["tool_use_id"] as? String) ?? UUID().uuidString
            let name = (params["tool_name"] as? String) ?? "Action"
            let args = (params["arguments"] as? String) ?? ""
            let rawKind = params["kind"] as? String
            let kind = ToolTimelineKind.fromWire(rawKind, toolName: name)
            let serverSummary = (params["summary"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines)
            let summary = (serverSummary?.isEmpty == false) ? serverSummary! : friendlyToolLabel(name: name, args: args)
            let activity = ToolActivity(
                id: toolID,
                name: name,
                summary: summary,
                completed: false,
                isError: false,
                kind: kind,
                detailOutput: (name == "generate_image" && !args.isEmpty) ? args : nil
            )
            live.liveTools.append(activity)
            live.liveTimeline.append(.action(activity))
            if isWingmanSession {
                wingmanStatusLine = summary
                overlay.presentOnScreenReply(
                    text: live.streamingAssistantText,
                    activeAction: summary,
                    isStreaming: true,
                    isError: false,
                    anchorTargetQuartzRect: activeWingmanTargetRect,
                    colorScheme: appearance.colorScheme,
                    presentWindow: presentWingmanOverlaysOnScreen
                )
                refreshWingmanPanelLayout(focusInput: false)
            } else if isForegroundSession, let app = selectedTargetApp, name.lowercased().contains("computer") {
                overlay.moveFloatingCursor(
                    to: CGPoint(x: app.frame.midX, y: app.frame.minY + 120),
                    click: true
                )
            }
        case "tool_progress":
            if let sum = params["summary"] as? String, !sum.isEmpty, (isWingmanSession || isForegroundSession) {
                wingmanStatusLine = sum
            }
            if let detailLine = params["detail_line"] as? String, !detailLine.isEmpty {
                applyComputerOverlayDetail(detailLine, isActiveLane: isWingmanSession || isForegroundSession)
            }
        case "tool_completed":
            if let toolID = params["tool_use_id"] as? String,
               let idx = live.liveTools.firstIndex(where: { $0.id == toolID }) {
                let prev = live.liveTools[idx]
                let err = (params["is_error"] as? Bool) ?? ((params["status"] as? String) == "failed")
                let sum = (params["summary"] as? String) ?? prev.summary
                let kind = ToolTimelineKind.fromWire(params["kind"] as? String, toolName: prev.name)
                let durationMs = (params["duration_ms"] as? NSNumber)?.intValue
                var diffStats: ToolDiffStats?
                if let statsObj = params["diff_stats"] as? [String: Any] {
                    let added = (statsObj["added"] as? NSNumber)?.intValue ?? 0
                    let removed = (statsObj["removed"] as? NSNumber)?.intValue ?? 0
                    diffStats = ToolDiffStats(added: added, removed: removed)
                }
                let detail = (params["detail_output"] as? String) ?? (params["output"] as? String)
                let updated = ToolActivity(
                    id: prev.id,
                    name: prev.name,
                    summary: sum,
                    completed: true,
                    isError: err,
                    kind: kind,
                    diffStats: diffStats,
                    durationMs: durationMs,
                    detailOutput: detail
                )
                live.liveTools[idx] = updated
                if let tIdx = live.liveTimeline.lastIndex(where: {
                    if case .action(let a) = $0 { return a.id == toolID }
                    return false
                }) {
                    live.liveTimeline[tIdx] = .action(updated)
                } else {
                    live.liveTimeline.append(.action(updated))
                }
                if !err && (sum == "Updated memory" || prev.name == "memory_save" || prev.name == "memory_forget") {
                    showToast("Updated memory")
                    Task { await refreshUserMemory() }
                }
            }
            if isWingmanSession {
                refreshWingmanPanelLayout(focusInput: false)
            }
        case "permission_requested":
            if let reqID = params["request_id"] as? String,
               let approval = params["approval"] as? [String: Any] {
                live.pendingApproval = Self.decodeApprovalPrompt(
                    requestID: reqID,
                    sessionID: sid,
                    approval: approval,
                    targetAppName: selectedTargetApp?.name
                )
                if isWingmanSession {
                    wingmanStatusLine = "Needs approval"
                    refreshWingmanPanelLayout(focusInput: false)
                }
            }
        case "error", "provider_failure":
            let msg = (params["message"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
            let hint = (params["hint"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
            let category = (params["category"] as? String) ?? ""
            let statusCode = params["status"] as? Int
            if !msg.isEmpty {
                var formatted = statusCode.map { "HTTP \($0): \(msg)" } ?? msg
                if !hint.isEmpty && !msg.contains(hint) {
                    formatted += " (\(hint))"
                }
                live.lastErrorMessage = formatted
                if formatted.lowercased().contains("aborted")
                    || formatted.lowercased().contains("cancelled") {
                    live.endTurnTimerAndCleanup()
                }
                if isWingmanSession {
                    clearWingmanActiveTurnTimer()
                    wingmanErrorMessage = formatted
                } else if isForegroundSession {
                    lastErrorMessage = formatted
                }
            }
            if category == "model_retired" || category == "model_not_found" {
                Task { await refreshModelCatalog(live: false) }
            }
        default:
            break
        }

        let isCoalescableDelta = (type == "text_delta" || type == "thought_delta")
            || (type == "ui_stream" && ((params["event"] as? [String: Any])?["type"] as? String) == "text_delta")
        if isCoalescableDelta {
            scheduleCoalescedStreamSync()
        } else {
            flushStreamSyncImmediately()
        }
        if isWingmanSession && (type == "text_delta" || type == "ui_stream") {
            let activeTool = live.liveTools.last(where: { !$0.completed })?.summary
            overlay.presentOnScreenReply(
                text: live.streamingAssistantText,
                activeAction: activeTool,
                isStreaming: true,
                isError: false,
                anchorTargetQuartzRect: activeWingmanTargetRect,
                colorScheme: appearance.colorScheme,
                presentWindow: presentWingmanOverlaysOnScreen
            )
        }
    }

    /// Parses structured `"overlay"` JSON emitted by `computer_*` tools via `RuntimeEvent::ToolProgress`
    /// and drives Wingman's pure cursor, target-anchored reply arrow, keystroke HUD, and on-screen annotations.
    public func applyComputerOverlayDetail(_ rawJSON: String, isActiveLane: Bool = true) {
        guard isActiveLane,
              let data = rawJSON.data(using: .utf8),
              let root = try? JSONSerialization.jsonObject(with: data) as? [String: Any]
        else { return }
        let overlayDict = (root["overlay"] as? [String: Any]) ?? root
        guard let eventKind = (overlayDict["event"] as? String) ?? (overlayDict["kind"] as? String) else {
            return
        }

        let parseOverlayRect: () -> CGRect? = {
            if let arr = overlayDict["rect"] as? [NSNumber], arr.count == 4 {
                return CGRect(
                    x: arr[0].doubleValue,
                    y: arr[1].doubleValue,
                    width: arr[2].doubleValue,
                    height: arr[3].doubleValue
                )
            }
            if let x = (overlayDict["x"] as? NSNumber)?.doubleValue,
               let y = (overlayDict["y"] as? NSNumber)?.doubleValue {
                let w = (overlayDict["width"] as? NSNumber)?.doubleValue ?? 44
                let h = (overlayDict["height"] as? NSNumber)?.doubleValue ?? 44
                return CGRect(x: x, y: y, width: w, height: h)
            }
            return nil
        }

        let refreshReplyTargetLinkIfVisible: () -> Void = { [weak self] in
            guard let self, self.overlay.isOnScreenReplyVisible else { return }
            let live = self.sessionStreams[Self.wingmanSessionID]
            let activeTool = live?.liveTools.last(where: { !$0.completed })?.summary
            let currentText = live?.streamingAssistantText ?? self.overlay.currentOnScreenReplyText
            self.overlay.presentOnScreenReply(
                text: currentText,
                activeAction: activeTool,
                isStreaming: live?.isStreaming ?? false,
                isError: false,
                anchorTargetQuartzRect: self.activeWingmanTargetRect,
                colorScheme: self.appearance.colorScheme,
                presentWindow: self.presentWingmanOverlaysOnScreen
            )
        }

        switch eventKind {
        case "clear_annotations":
            activeWingmanTargetRect = nil
            overlay.clearAnnotations()
            refreshReplyTargetLinkIfVisible()
            wingmanStatusLine = "Cleared screen highlights"
            refreshWingmanPanelLayout(focusInput: false)

        case "annotate", "guide_point", "dry_run_preview":
            let styleRaw = (overlayDict["annotation_kind"] as? String) ?? (overlayDict["style"] as? String)
            let label = (overlayDict["label"] as? String) ?? ""
            let durationMs = (overlayDict["duration_ms"] as? NSNumber)?.intValue ?? 5500
            let rect = parseOverlayRect() ?? CGRect(x: 200, y: 200, width: 48, height: 48)
            activeWingmanTargetRect = rect
            let tone: WingmanAnnotationTone = {
                switch eventKind {
                case "guide_point": return .guideViolet
                case "dry_run_preview": return .previewAmber
                default: return .sky
                }
            }()

            overlay.showAnnotation(
                kind: WingmanAnnotationKind.fromWire(styleRaw),
                tone: tone,
                quartzRect: rect,
                label: label,
                durationMs: durationMs
            )
            overlay.moveFloatingCursor(
                to: CGPoint(x: rect.midX, y: rect.midY),
                click: false
            )
            refreshReplyTargetLinkIfVisible()
            if eventKind == "guide_point" || eventKind == "dry_run_preview" {
                wingmanStatusLine = label.isEmpty ? "Highlighted on screen" : label
            } else {
                wingmanStatusLine = label.isEmpty ? "Highlighted on screen" : "Pointing at \(label)"
            }
            refreshWingmanPanelLayout(focusInput: false)

        case "action":
            let action = (overlayDict["action"] as? String) ?? "act"
            let app = (overlayDict["app"] as? String) ?? ""
            let label = (overlayDict["label"] as? String) ?? ""
            let appShort = app.split(separator: ".").last.map(String.init) ?? app
            if !appShort.isEmpty && !activeWingmanAppsUsed.contains(appShort) {
                activeWingmanAppsUsed.append(appShort)
            }

            let parsedRect = (overlayDict["rect"] as? [NSNumber]).flatMap { arr -> CGRect? in
                guard arr.count == 4 else { return nil }
                return CGRect(
                    x: arr[0].doubleValue,
                    y: arr[1].doubleValue,
                    width: arr[2].doubleValue,
                    height: arr[3].doubleValue
                )
            }

            if let x = (overlayDict["x"] as? NSNumber)?.doubleValue,
               let y = (overlayDict["y"] as? NSNumber)?.doubleValue {
                let isClick = action.contains("click")
                overlay.moveFloatingCursor(
                    to: CGPoint(x: x, y: y),
                    click: isClick
                )
                if let r = parsedRect, r.width > 4, r.height > 4 {
                    activeWingmanTargetRect = r
                    overlay.showAnnotation(
                        kind: .highlight,
                        quartzRect: r,
                        label: "",
                        durationMs: 1400
                    )
                } else {
                    let rawW = (overlayDict["width"] as? NSNumber)?.doubleValue ?? 0
                    let rawH = (overlayDict["height"] as? NSNumber)?.doubleValue ?? 0
                    let anchorW = max(rawW, 34)
                    let anchorH = max(rawH, 34)
                    let targetRect = CGRect(x: x - anchorW / 2.0, y: y - anchorH / 2.0, width: anchorW, height: anchorH)
                    activeWingmanTargetRect = targetRect
                    if rawW > 4 && rawH > 4 {
                        overlay.showAnnotation(
                            kind: .highlight,
                            quartzRect: CGRect(x: x - rawW / 2.0, y: y - rawH / 2.0, width: rawW, height: rawH),
                            label: "",
                            durationMs: 1400
                        )
                    }
                }
                refreshReplyTargetLinkIfVisible()
            } else if let r = parsedRect, r.width > 4, r.height > 4 {
                activeWingmanTargetRect = r
                refreshReplyTargetLinkIfVisible()
            }

            let lowerAction = action.lowercased()
            if lowerAction.contains("type") || lowerAction.contains("press") || lowerAction.contains("key") {
                let keyText: String
                if !label.isEmpty {
                    let clipped = label.count > 26 ? String(label.prefix(25)) + "…" : label
                    keyText = lowerAction.contains("press") || lowerAction.contains("key")
                        ? clipped
                        : "Typing \"\(clipped)\""
                } else {
                    keyText = lowerAction.contains("press") ? "Key Shortcut" : "Keyboard"
                }
                overlay.showKeystrokeBadge(keyText, presentWindow: presentWingmanOverlaysOnScreen)
            }

            if !label.isEmpty && !appShort.isEmpty {
                wingmanStatusLine = "\(action.capitalized) \(label) in \(appShort)"
            } else if !appShort.isEmpty {
                wingmanStatusLine = "Working in \(appShort)"
            }
            refreshWingmanPanelLayout(focusInput: false)

        case "observe_desktop":
            let frontmost = (overlayDict["frontmost_app"] as? String)
                ?? (overlayDict["app"] as? String)
                ?? ""
            if !frontmost.isEmpty && !activeWingmanAppsUsed.contains(frontmost) {
                activeWingmanAppsUsed.append(frontmost)
            }
            wingmanStatusLine = frontmost.isEmpty ? "Observing screen" : "Watching \(frontmost)"
            refreshWingmanPanelLayout(focusInput: false)

        default:
            break
        }
    }

    public func applyRuntimeInspectionSnapshot(_ decoded: RuntimeInspectionSnapshotModel) {
        self.runtimeInspection = decoded
        for idx in messages.indices where messages[idx].runtimeInspection != nil {
            let prev = messages[idx]
            messages[idx] = ChatMessage(
                id: prev.id,
                role: prev.role,
                content: prev.content,
                toolSteps: prev.toolSteps,
                timeline: prev.timeline,
                statusNotes: prev.statusNotes,
                visualBlocks: prev.visualBlocks,
                runtimeInspection: decoded,
                exportAttachment: prev.exportAttachment,
                durationMs: prev.durationMs,
                errorBanner: prev.errorBanner
            )
        }
    }

    public func refreshRuntimeInspection() async {
        privacy.refresh()
        do {
            let res = try await client.call("runtime.inspect", params: [
                "session_id": activeSession?.id ?? "",
            ])
            if let rawSnap = res["snapshot"] as? [String: Any],
               let decoded = RuntimeInspectionSnapshotModel.decode(from: rawSnap) {
                let daemonAXMissing = decoded.permissions.contains {
                    $0.id == "accessibility" && $0.status.lowercased() == "missing"
                }
                // On macOS, a child daemon process launched before Accessibility was granted
                // caches AXIsProcessTrusted() == false until restarted. If Soteria.app itself
                // now has Accessibility, recycle the background daemon once so both stay in sync.
                if privacy.accessibilityGranted && daemonAXMissing && !didAutoRestartDaemonForTCC && !isStreaming {
                    didAutoRestartDaemonForTCC = true
                    try await client.restartDaemon()
                    if hasHydratedPermissionMode {
                        _ = try? await client.call("session.set_permission_mode", params: [
                            "session_id": activeSession?.id ?? "",
                            "mode": permissionMode.rawValue,
                        ])
                    }
                    let retryRes = try await client.call("runtime.inspect", params: [
                        "session_id": activeSession?.id ?? "",
                    ])
                    if let retrySnap = retryRes["snapshot"] as? [String: Any],
                       let retryDecoded = RuntimeInspectionSnapshotModel.decode(from: retrySnap) {
                        applyRuntimeInspectionSnapshot(retryDecoded)
                        return
                    }
                }
                applyRuntimeInspectionSnapshot(decoded)
            }
        } catch {
            // Non-fatal if background service not ready
        }
    }

    private static func decodeDiffReport(_ res: [String: Any], fallbackRoot: String, fallbackScope: String) -> WorkspaceDiffReport {
        let rawFiles = (res["files"] as? [[String: Any]]) ?? []
        let files: [DiffFileItem] = rawFiles.compactMap { f in
            guard let path = f["path"] as? String else { return nil }
            let rawHunks = (f["hunks"] as? [[String: Any]]) ?? []
            let hunks: [DiffHunkItem] = rawHunks.enumerated().map { hIdx, h in
                let header = (h["header"] as? String) ?? "@@"
                let rawLines = (h["lines"] as? [[String: Any]]) ?? []
                let lines: [DiffLineItem] = rawLines.enumerated().map { lIdx, l in
                    DiffLineItem(
                        id: "\(path)-h\(hIdx)-l\(lIdx)",
                        kind: (l["kind"] as? String) ?? "ctx",
                        oldLine: l["old_line"] as? Int,
                        newLine: l["new_line"] as? Int,
                        text: (l["text"] as? String) ?? ""
                    )
                }
                return DiffHunkItem(id: "\(path)-h\(hIdx)", header: header, lines: lines)
            }
            return DiffFileItem(
                path: path,
                status: (f["status"] as? String) ?? "M",
                added: (f["added"] as? Int) ?? 0,
                removed: (f["removed"] as? Int) ?? 0,
                hunks: hunks
            )
        }
        return WorkspaceDiffReport(
            isGit: (res["is_git"] as? Bool) ?? false,
            root: (res["root"] as? String) ?? fallbackRoot,
            branch: res["branch"] as? String,
            baseBranch: res["base_branch"] as? String,
            scope: (res["scope"] as? String) ?? fallbackScope,
            totalAdded: (res["total_added"] as? Int) ?? 0,
            totalRemoved: (res["total_removed"] as? Int) ?? 0,
            fileCount: (res["file_count"] as? Int) ?? files.count,
            untrackedCount: (res["untracked_count"] as? Int) ?? 0,
            truncated: (res["truncated"] as? Bool) ?? false,
            files: files
        )
    }

    public func refreshAgentDiff(selectAgentScopeIfNonEmpty: Bool = false) async {
        guard let session = activeSession else {
            agentDiff = nil
            return
        }
        do {
            let res = try await client.call("thread.agent_diff", params: [
                "session_id": session.id,
            ])
            let report = Self.decodeDiffReport(
                res,
                fallbackRoot: session.workspaceRoot ?? session.cwd,
                fallbackScope: "agent"
            )
            // Guard against stale async completion after switching threads.
            guard activeSession?.id == session.id else { return }
            self.agentDiff = report
            if selectAgentScopeIfNonEmpty {
                self.diffScope = Self.preferredDiffScope(
                    hasAgentChanges: Self.shouldShowDiffBadge(added: report.totalAdded, removed: report.totalRemoved)
                        || report.fileCount > 0
                )
            }
            // Keep sidebar thread & project agent totals live.
            let sid = session.id
            self.projects = self.projects.map { proj in
                guard proj.sessions.contains(where: { $0.id == sid }) else { return proj }
                let updatedSessions = proj.sessions.map { s -> SessionItem in
                    guard s.id == sid else { return s }
                    return SessionItem(
                        id: s.id,
                        cwd: s.cwd,
                        workspaceRoot: s.workspaceRoot,
                        title: s.title,
                        model: s.model,
                        provider: s.provider,
                        updatedAt: s.updatedAt,
                        agentAdded: report.totalAdded,
                        agentRemoved: report.totalRemoved,
                        agentFiles: report.fileCount
                    )
                }
                let pAdd = updatedSessions.reduce(0) { $0 + $1.agentAdded }
                let pRem = updatedSessions.reduce(0) { $0 + $1.agentRemoved }
                let pFiles = updatedSessions.reduce(0) { $0 + $1.agentFiles }
                return ProjectFolder(
                    root: proj.root,
                    name: proj.name,
                    branch: report.branch ?? proj.branch,
                    diffAdded: proj.diffAdded,
                    diffRemoved: proj.diffRemoved,
                    diffFiles: proj.diffFiles,
                    agentAdded: pAdd,
                    agentRemoved: pRem,
                    agentFiles: pFiles,
                    sessions: updatedSessions
                )
            }
        } catch {
            // Non-fatal
        }
    }

    public func refreshWorkspaceDiff(scope: String? = nil, preferAgentIfPresent: Bool = false) async {
        guard let ws = activeSession?.workspaceRoot else {
            workspaceDiff = nil
            agentDiff = nil
            return
        }
        if let scope {
            diffScope = scope
        }
        isLoadingDiff = true
        defer { isLoadingDiff = false }

        await refreshAgentDiff(selectAgentScopeIfNonEmpty: scope == nil && preferAgentIfPresent)

        let effectiveScope = diffScope == "agent" ? "uncommitted" : diffScope
        do {
            let res = try await client.call("workspace.diff", params: [
                "workspace_root": ws,
                "scope": effectiveScope,
            ])
            let report = Self.decodeDiffReport(res, fallbackRoot: ws, fallbackScope: effectiveScope)
            self.workspaceDiff = report
            if report.isGit && report.scope == "uncommitted" {
                let normalizedReportRoot = URL(fileURLWithPath: report.root).standardizedFileURL.path
                let normalizedWs = URL(fileURLWithPath: ws).standardizedFileURL.path
                self.projects = self.projects.map { proj in
                    let projPath = URL(fileURLWithPath: proj.root).standardizedFileURL.path
                    guard projPath == normalizedReportRoot || projPath == normalizedWs else { return proj }
                    return ProjectFolder(
                        root: proj.root,
                        name: proj.name,
                        branch: report.branch ?? proj.branch,
                        diffAdded: report.totalAdded,
                        diffRemoved: report.totalRemoved,
                        diffFiles: report.fileCount,
                        agentAdded: proj.agentAdded,
                        agentRemoved: proj.agentRemoved,
                        agentFiles: proj.agentFiles,
                        sessions: proj.sessions
                    )
                }
            }
        } catch {
            // Non-fatal if repo is plain directory without git
        }
    }

    public func handleVisualInteraction(blockID: String, action: String, value: Any, blockRevision: Int? = nil) async {
        guard VisualEngineLimits.allowedActions.contains(action) else { return }
        var params: [String: Any] = [
            "session_id": activeSession?.id ?? "",
            "block_id": blockID,
            "request_id": UUID().uuidString,
            "action": action,
            "value": value,
        ]
        if let blockRevision {
            params["block_revision"] = blockRevision
        }
        _ = try? await client.call("interaction.submit", params: params)
        switch action {
        case "refresh_diff":
            await refreshWorkspaceDiff()
        case "set_diff_scope":
            if let s = value as? String {
                await refreshWorkspaceDiff(scope: s)
            }
        case "open_diff_drawer":
            showChangesDrawer = true
            await refreshWorkspaceDiff()
        case "open_system_settings":
            if let target = value as? String, VisualEngineLimits.allowedSettingsTargets.contains(target) {
                switch target {
                case "accessibility":
                    privacy.requestAccessibility()
                case "screen_recording":
                    privacy.requestScreenRecording()
                default:
                    privacy.openPrivacyPane(forTarget: target)
                }
                showToast("Opened macOS System Settings", durationMs: 2000)
            }
        case "ask_followup":
            if let prompt = value as? String {
                let trimmed = prompt.trimmingCharacters(in: .whitespacesAndNewlines)
                guard !trimmed.isEmpty else { return }
                let activeStreaming = activeSession.flatMap { sessionStreams[$0.id]?.isStreaming } ?? false
                if activeStreaming {
                    enqueuePrompt(trimmed, source: "control", sessionID: activeSession?.id)
                    showToast("Added to queue", durationMs: 1500)
                } else {
                    await submitPreparedChatTurn(text: trimmed, stagedAttachments: []).value
                }
            }
        case "select_option", "update_slider":
            showToast("Updated control", durationMs: 1500)
        default:
            break
        }
    }

    private func decodeSessionItem(_ raw: [String: Any]) -> SessionItem? {
        guard let id = raw["id"] as? String,
              let cwd = raw["cwd"] as? String else { return nil }
        let ws = raw["workspaceRoot"] as? String
        let titleRaw = (raw["title"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines)
        let title = (titleRaw?.isEmpty == false) ? titleRaw! : (ws == nil ? "New chat" : "New thread")
        return SessionItem(
            id: id,
            cwd: cwd,
            workspaceRoot: ws,
            title: title,
            model: raw["model"] as? String,
            provider: raw["provider"] as? String,
            updatedAt: (raw["updatedAt"] as? String) ?? "",
            agentAdded: (raw["agentAdded"] as? Int) ?? 0,
            agentRemoved: (raw["agentRemoved"] as? Int) ?? 0,
            agentFiles: (raw["agentFiles"] as? Int) ?? 0
        )
    }

    public static func decodeApprovalPrompt(
        requestID: String,
        sessionID: String,
        approval: [String: Any],
        targetAppName: String? = nil
    ) -> ApprovalPrompt {
        let toolName = (approval["toolName"] as? String) ?? "Action"
        let rawReason = ((approval["reason"] as? String) ?? (approval["summary"] as? String) ?? "")
            .trimmingCharacters(in: .whitespacesAndNewlines)
        let effects = approval["effects"] as? [String: Any]
        let pathsWritten = (effects?["pathsWritten"] as? [String]) ?? []
        let pathsRead = (effects?["pathsRead"] as? [String]) ?? []
        let choices = (approval["choices"] as? [String]) ?? []
        let allowSession = choices.isEmpty ? (toolName != "Bash") : choices.contains("allow_session")

        var targetPreview = ""
        var explanation = rawReason
        var commandPrefix: String?

        if rawReason.hasPrefix("Execute Bash:") {
            let cmd = String(rawReason.dropFirst("Execute Bash:".count))
                .trimmingCharacters(in: .whitespacesAndNewlines)
            targetPreview = cmd
            explanation = "Shell command requires approval in current permission mode."
            commandPrefix = extractCommandPrefix(from: cmd)
        } else if let path = pathsWritten.first ?? pathsRead.first, !path.isEmpty {
            targetPreview = path
            explanation = !pathsWritten.isEmpty
                ? "Modify workspace file."
                : "Read path outside active workspace."
        } else if let colonRange = rawReason.range(of: ": ") {
            explanation = String(rawReason[..<colonRange.lowerBound])
            targetPreview = String(rawReason[colonRange.upperBound...])
                .trimmingCharacters(in: .whitespacesAndNewlines)
        } else if !rawReason.isEmpty {
            targetPreview = rawReason
            explanation = "Tool call requires approval."
        } else {
            targetPreview = toolName
            explanation = "Soteria needs permission to run \(toolName)."
        }

        let appSuffix = targetAppName.map { " in \($0)" } ?? ""
        return ApprovalPrompt(
            id: requestID,
            sessionID: sessionID,
            toolName: toolName,
            headline: "\(toolName)\(appSuffix)",
            explanation: explanation,
            targetPreview: targetPreview,
            commandPrefix: commandPrefix,
            allowSession: allowSession
        )
    }

    private static func extractCommandPrefix(from command: String) -> String? {
        let firstSegment = command
            .split(whereSeparator: { "|;&\n".contains($0) })
            .first
            .map(String.init) ?? command
        let tokens = firstSegment
            .split(whereSeparator: \.isWhitespace)
            .map(String.init)
            .filter { tok in
                guard let eq = tok.firstIndex(of: "=") else { return true }
                return eq == tok.startIndex
            }
        guard let progRaw = tokens.first else { return nil }
        let prog = URL(fileURLWithPath: progRaw).lastPathComponent.lowercased()
        guard !prog.isEmpty else { return nil }
        let multiWord: Set<String> = ["git", "cargo", "npm", "pnpm", "yarn", "bun", "swift", "python", "python3", "uv", "go"]
        if multiWord.contains(prog), tokens.count >= 2, !tokens[1].hasPrefix("-") {
            return "\(prog) \(tokens[1].lowercased())"
        }
        return prog
    }

    private func friendlyToolLabel(name: String, args: String) -> String {
        switch name {
        case "Read": return "Reading file"
        case "Edit": return "Updating file"
        case "ApplyPatch": return "Patching file"
        case "Write": return "Writing file"
        case "Bash": return "Running command"
        case "Glob", "Grep": return "Searching project"
        case "WebSearch", "WebFetch": return "Checking web"
        case "computer_annotate": return "Highlighting on screen"
        case "computer_observe": return "Observing screen"
        case "computer_click": return "Clicking on screen"
        case "computer_type", "computer_press": return "Typing in app"
        case "computer_scroll": return "Scrolling window"
        case "ComputerUse":
            return selectedTargetApp.map { "Using \($0.name)" } ?? "Controlling screen"
        default:
            return args.isEmpty ? name : name
        }
    }

    private func shortModelLabel(_ full: String) -> String {
        var name = full.split(separator: "/").last.map(String.init) ?? full
        if name.lowercased().hasSuffix(":free") {
            name = String(name.dropLast(5))
        }
        let noisePattern = #"(-a\d+b|-instruct|-it|-vl)$"#
        let sizePattern = #"-\d+b$"#
        let tierWords = ["-super", "-ultra", "-pro", "-flash", "-mini", "-nano", "-turbo", "-plus", "-max"]
        var changed = true
        while changed {
            changed = false
            if let r = name.range(of: noisePattern, options: [.regularExpression, .caseInsensitive]) {
                let candidate = String(name[..<r.lowerBound])
                if !candidate.isEmpty {
                    name = candidate
                    changed = true
                    continue
                }
            }
            if tierWords.contains(where: { name.lowercased().contains($0) }),
               let r = name.range(of: sizePattern, options: [.regularExpression, .caseInsensitive]) {
                let candidate = String(name[..<r.lowerBound])
                if !candidate.isEmpty {
                    name = candidate
                    changed = true
                }
            }
        }
        return name
    }

    /// Filters raw SQLite runtime records into clean human chat messages.
    /// Internal chain-of-thought (`thinking`) and raw JSON (`turn_end`) are never shown as chat bubbles,
    /// and intermediate exploration/status steps within a single turn are grouped into one collapsible activity card.
    public static func decodeMessageHistory(_ rawMsgs: [[String: Any]]) -> [ChatMessage] {
        var result: [ChatMessage] = []
        var pendingTools: [ToolActivity] = []
        var pendingTimeline: [TimelineEntry] = []
        var pendingStatusNotes: [String] = []
        var pendingBlocks: [VisualBlock] = []
        var pendingInspection: RuntimeInspectionSnapshotModel?

        func hasMoreToolsInCurrentTurn(after index: Int) -> Bool {
            var cursor = index + 1
            while cursor < rawMsgs.count {
                let nextRole = (rawMsgs[cursor]["role"] as? String) ?? ""
                if nextRole == "user" || nextRole == "turn_end" {
                    return false
                }
                if nextRole == "tool" {
                    return true
                }
                cursor += 1
            }
            return false
        }

        func flushPending(asID id: String, error: String? = nil) {
            guard !pendingTools.isEmpty
                || !pendingTimeline.isEmpty
                || !pendingStatusNotes.isEmpty
                || !pendingBlocks.isEmpty
                || pendingInspection != nil
                || error != nil else { return }
            result.append(ChatMessage(
                id: id,
                role: "assistant",
                content: "",
                toolSteps: pendingTools,
                timeline: pendingTimeline,
                statusNotes: pendingStatusNotes,
                visualBlocks: pendingBlocks,
                runtimeInspection: pendingInspection,
                errorBanner: error
            ))
            pendingTools.removeAll()
            pendingTimeline.removeAll()
            pendingStatusNotes.removeAll()
            pendingBlocks.removeAll()
            pendingInspection = nil
        }

        for (idx, m) in rawMsgs.enumerated() {
            guard let mid = m["id"] as? String,
                  let role = m["role"] as? String,
                  let content = m["content"] as? String else { continue }

            switch role {
            case "user":
                flushPending(asID: "\(mid)-tools")
                var displayText = content
                var decodedAttachments: [SentAttachment] = []
                if content.hasPrefix("{"),
                   let data = content.data(using: .utf8),
                   let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                   (obj["__soteria_user_message_v1__"] as? Bool) == true
                {
                    displayText = (obj["text"] as? String) ?? ""
                    if let rawAtts = obj["attachments"] as? [[String: Any]] {
                        decodedAttachments = rawAtts.compactMap { SentAttachment.decode(from: $0) }
                    }
                }
                result.append(ChatMessage(
                    id: mid,
                    role: "user",
                    content: displayText,
                    attachments: decodedAttachments,
                    toolSteps: [],
                    errorBanner: nil
                ))
            case "thinking":
                if let thought = thoughtBlock(fromStoredContent: content, id: mid) {
                    pendingTimeline.append(.thought(thought))
                }
            case "tool":
                let step = toolStep(fromStoredJSON: content, fallbackID: mid)
                pendingTools.append(step)
                pendingTimeline.append(.action(step))
            case "ui_block":
                if let data = content.data(using: .utf8),
                   let rawObj = try? JSONSerialization.jsonObject(with: data) as? [String: Any] {
                    pendingBlocks.append(VisualBlock.decode(from: rawObj, fallbackID: mid))
                }
            case "runtime_inspection":
                if let data = content.data(using: .utf8),
                   let rawObj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                   let snap = RuntimeInspectionSnapshotModel.decode(from: rawObj) {
                    pendingInspection = snap
                }
            case "assistant":
                let trimmed = content.trimmingCharacters(in: .whitespacesAndNewlines)
                guard !trimmed.isEmpty else { continue }

                // If more tool steps follow in this same turn and this message is a brief intermediate
                // status update (no fenced code/diff block), fold it into the turn's single activity card.
                let isIntermediateStatus = hasMoreToolsInCurrentTurn(after: idx)
                    && !trimmed.contains("```")
                    && trimmed.count <= 280
                if isIntermediateStatus {
                    pendingStatusNotes.append(trimmed)
                } else {
                    result.append(ChatMessage(
                        id: mid,
                        role: "assistant",
                        content: content,
                        toolSteps: pendingTools,
                        timeline: pendingTimeline,
                        statusNotes: pendingStatusNotes,
                        visualBlocks: pendingBlocks,
                        runtimeInspection: pendingInspection,
                        errorBanner: nil
                    ))
                    pendingTools.removeAll()
                    pendingTimeline.removeAll()
                    pendingStatusNotes.removeAll()
                    pendingBlocks.removeAll()
                    pendingInspection = nil
                }
            case "turn_end":
                if let data = content.data(using: .utf8),
                   let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any] {
                    let durMs = obj["duration_ms"] as? Int
                    let errRaw = (obj["error"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines)
                    let errStr = (errRaw?.isEmpty == false) ? errRaw : nil
                    if !pendingTools.isEmpty || !pendingTimeline.isEmpty || !pendingStatusNotes.isEmpty || !pendingBlocks.isEmpty || pendingInspection != nil {
                        flushPending(asID: "\(mid)-tools", error: errStr)
                    } else if let errStr {
                        if let lastIdx = result.indices.last, result[lastIdx].role == "assistant" {
                            let prev = result[lastIdx]
                            result[lastIdx] = ChatMessage(
                                id: prev.id,
                                role: prev.role,
                                content: prev.content,
                                toolSteps: prev.toolSteps,
                                timeline: prev.timeline,
                                statusNotes: prev.statusNotes,
                                visualBlocks: prev.visualBlocks,
                                runtimeInspection: prev.runtimeInspection,
                                durationMs: durMs ?? prev.durationMs,
                                errorBanner: errStr
                            )
                        } else {
                            result.append(ChatMessage(
                                id: "\(mid)-error",
                                role: "assistant",
                                content: "",
                                toolSteps: [],
                                durationMs: durMs,
                                errorBanner: errStr
                            ))
                        }
                    }
                    if let durMs, let lastIdx = result.indices.last, result[lastIdx].role == "assistant", result[lastIdx].durationMs == nil {
                        let prev = result[lastIdx]
                        result[lastIdx] = ChatMessage(
                            id: prev.id,
                            role: prev.role,
                            content: prev.content,
                            toolSteps: prev.toolSteps,
                            timeline: prev.timeline,
                            statusNotes: prev.statusNotes,
                            visualBlocks: prev.visualBlocks,
                            runtimeInspection: prev.runtimeInspection,
                            durationMs: durMs,
                            errorBanner: prev.errorBanner
                        )
                    }
                } else if !pendingTools.isEmpty || !pendingTimeline.isEmpty || !pendingStatusNotes.isEmpty || !pendingBlocks.isEmpty || pendingInspection != nil {
                    flushPending(asID: "\(mid)-tools")
                }
            default:
                continue
            }
        }
        flushPending(asID: "tail-tools")
        return result
    }

    private static func thoughtBlock(fromStoredContent raw: String, id: String) -> ThoughtBlock? {
        if let data = raw.data(using: .utf8),
           let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
           let text = obj["text"] as? String {
            let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !trimmed.isEmpty else { return nil }
            let durMs = (obj["duration_ms"] as? NSNumber)?.intValue
            return ThoughtBlock(id: id, text: trimmed, durationMs: durMs, isStreaming: false)
        }
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return nil }
        return ThoughtBlock(id: id, text: trimmed, durationMs: nil, isStreaming: false)
    }

    private static func toolStep(fromStoredJSON raw: String, fallbackID: String) -> ToolActivity {
        guard let data = raw.data(using: .utf8),
              let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            return ToolActivity(id: fallbackID, name: "tool", summary: "Completed step", completed: true, isError: false)
        }
        let isErr = (obj["is_error"] as? Bool) ?? ((obj["status"] as? String) == "failed")
        let toolName = (obj["tool_name"] as? String) ?? ""
        let args = (obj["arguments"] as? [String: Any]) ?? [:]
        var resolvedName = toolName.isEmpty ? "tool" : toolName
        let storedSummary = (obj["summary"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines)
        let summary: String
        if let storedSummary, !storedSummary.isEmpty {
            summary = storedSummary
        } else if let cmd = args["command"] as? String ?? args["cmd"] as? String, !cmd.isEmpty {
            resolvedName = "Bash"
            let snippet = String(cmd.trimmingCharacters(in: .whitespacesAndNewlines).prefix(42))
            summary = "Ran \(snippet)"
        } else if let q = args["query"] as? String, !q.isEmpty {
            resolvedName = "WebSearch"
            summary = "Searched \"\(String(q.prefix(36)))\""
        } else if let urlStr = args["url"] as? String, !urlStr.isEmpty {
            resolvedName = "WebFetch"
            let host = URL(string: urlStr)?.host ?? urlStr
            summary = "Opened \(host)"
        } else if let pat = args["pattern"] as? String, !pat.isEmpty {
            if toolName == "Grep" {
                resolvedName = "Grep"
                summary = "Searched \(pat)"
            } else {
                resolvedName = "Glob"
                summary = "Explored \(pat)"
            }
        } else if let path = args["file_path"] as? String ?? args["path"] as? String, !path.isEmpty {
            let fileName = URL(fileURLWithPath: path).lastPathComponent
            if toolName == "ApplyPatch" || args["patch"] != nil {
                resolvedName = "ApplyPatch"
                summary = "Patched \(fileName)"
            } else if toolName == "Edit" || args["old_string"] != nil || args["new_string"] != nil || args["edits"] != nil {
                resolvedName = "Edit"
                summary = "Edited \(fileName)"
            } else if toolName == "Write" {
                resolvedName = "Write"
                summary = "Created \(fileName)"
            } else {
                resolvedName = "Read"
                summary = "Read \(fileName)"
            }
        } else if let sec = args["section"] as? String {
            resolvedName = "RuntimeStatus"
            summary = "Checked runtime (\(sec))"
        } else if args["action"] != nil || args["target"] != nil {
            resolvedName = "ComputerUse"
            summary = "Looked at App"
        } else {
            summary = isErr ? "Step failed" : "Completed step"
        }

        let kind = ToolTimelineKind.fromWire(obj["kind"] as? String, toolName: resolvedName)
        let durationMs = (obj["duration_ms"] as? NSNumber)?.intValue
        var diffStats: ToolDiffStats?
        if let statsObj = obj["diff_stats"] as? [String: Any] {
            let added = (statsObj["added"] as? NSNumber)?.intValue ?? 0
            let removed = (statsObj["removed"] as? NSNumber)?.intValue ?? 0
            diffStats = ToolDiffStats(added: added, removed: removed)
        }
        let detail = (obj["detail_output"] as? String) ?? (obj["output"] as? String)

        return ToolActivity(
            id: (obj["tool_use_id"] as? String) ?? fallbackID,
            name: resolvedName,
            summary: summary,
            completed: true,
            isError: isErr,
            kind: kind,
            diffStats: diffStats,
            durationMs: durationMs,
            detailOutput: detail
        )
    }
}
