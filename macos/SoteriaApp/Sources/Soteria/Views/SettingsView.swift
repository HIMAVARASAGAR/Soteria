import AppKit
import Speech
import SwiftUI

public enum SettingsTab: String, CaseIterable, Identifiable {
    case general = "General"
    case models = "Models"
    case computerUse = "Computer Use"
    case memoryTools = "Memory & Tools"
    case usage = "Usage"
    case advanced = "Advanced"

    // Backwards-compatible aliases preserving every existing deep link.
    public static let accounts: SettingsTab = .models
    public static let imageGeneration: SettingsTab = .models
    public static let memory: SettingsTab = .memoryTools
    public static let plugins: SettingsTab = .memoryTools
    public static let appsPrivacy: SettingsTab = .computerUse
    public static let shortcuts: SettingsTab = .general

    public var id: String { rawValue }

    var icon: String {
        switch self {
        case .general: return "slider.horizontal.3"
        case .models: return "cpu"
        case .computerUse: return "cursorarrow.motionlines"
        case .memoryTools: return "brain.head.profile"
        case .usage: return "chart.bar.xaxis"
        case .advanced: return "wrench.and.screwdriver"
        }
    }
}

private enum ModelsSubTab: String, CaseIterable, Identifiable {
    case chatVision = "Chat & Vision"
    case imageGen = "Image Gen"

    var id: String { rawValue }
}

private enum ImageEditorTarget: Identifiable {
    case new(kind: String, name: String, baseURL: String, model: String, size: String, ratio: String, quantize: Int)
    case edit(ImageBackendItem)

    var id: String {
        switch self {
        case .new(let kind, _, _, _, _, _, _): return "new:\(kind)"
        case .edit(let item): return "edit:\(item.id)"
        }
    }
}

struct SettingsView: View {
    @EnvironmentObject var state: AppState
    @Environment(\.dismiss) private var dismiss
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var selectedTab: SettingsTab = .general
    @State private var modelsSubTab: ModelsSubTab = .chatVision
    @State private var activeProviderEditor: ProviderEditorTarget?
    @State private var activeImageEditor: ImageEditorTarget?

    private var headerTelemetry: String {
        switch selectedTab {
        case .general:
            let mode = state.defaultPreferBackground ? "Background" : "Drive"
            return "v0.19.0-beta.4 · \(state.themePreset.rawValue) · \(state.appearance.rawValue) · \(mode)"
        case .models:
            let chatModel = state.activeModelLabel
            let activeImg: String = {
                if let id = state.imageGenConfig.activeBackendID,
                   let match = state.imageGenConfig.backends.first(where: { $0.id == id }) {
                    return match.name
                }
                return state.imageGenConfig.backends.first?.name ?? "none"
            }()
            let localBytes = state.imageGenConfig.localModels.reduce(Int64(0)) { $0 + ($1.sizeBytes ?? 0) }
            let localLabel = localBytes > 0
                ? ByteCountFormatter.string(fromByteCount: localBytes, countStyle: .file)
                : "0 B"
            return "chat: \(chatModel) · img: \(activeImg) · \(localLabel) local"
        case .computerUse:
            let granted = [
                state.privacy.screenRecordingGranted,
                state.privacy.accessibilityGranted,
                state.privacy.microphoneStatus == .authorized,
                state.privacy.speechRecognitionStatus == .authorized,
            ].filter { $0 }.count
            let permsReady = state.privacy.screenRecordingGranted && state.privacy.accessibilityGranted
            let wingmanState = state.isWingmanActive ? "active" : (permsReady ? "ready" : "setup")
            return "\(granted)/4 perms · Wingman \(wingmanState) · \(state.runningApps.count) windows"
        case .memoryTools:
            return "digest \(state.userMemory.summaryBytes)/\(state.userMemory.maxSummaryBytes) B · \(state.mcpServers.count) MCP · \(state.plugins.count) plugins"
        case .usage:
            if let stats = state.usageSummary {
                return "\(UsageSummaryModel.formatCompactTokens(stats.lifetimeTotalTokens)) tokens · \(stats.currentStreakDays)d streak · \(stats.lifetimeSessions) chats"
            }
            return "local metrics · ~/.soteria/soteria.db"
        case .advanced:
            return "diagnostics · \(state.connectedMCPCount)/\(state.mcpServers.count) MCP · ~/.soteria"
        }
    }

    private var hasAnyLocalDownloadActive: Bool {
        state.imageGenConfig.localModels.contains { $0.status == "downloading" }
            || state.imageGenConfig.backends.contains { $0.localStatus == "downloading" }
    }

    var body: some View {
        HStack(spacing: 0) {
            // Slim left rail (188pt)
            VStack(alignment: .leading, spacing: 3) {
                Text("Settings")
                    .font(.system(size: 14.5, weight: .semibold))
                    .foregroundStyle(SoteriaTheme.textPrimary)
                    .padding(.horizontal, 10)
                    .padding(.top, 16)
                    .padding(.bottom, 10)

                ForEach(SettingsTab.allCases) { tab in
                    Button {
                        SoteriaHaptics.alignment()
                        withAnimation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion)) {
                            selectedTab = tab
                            activeProviderEditor = nil
                            activeImageEditor = nil
                        }
                    } label: {
                        HStack(spacing: 8) {
                            Image(systemName: tab.icon)
                                .font(.system(size: 12, weight: .medium))
                                .foregroundStyle(selectedTab == tab ? SoteriaTheme.teal : SoteriaTheme.textSecondary)
                                .frame(width: 16)
                            Text(tab.rawValue)
                                .font(.system(size: 12.5, weight: selectedTab == tab ? .semibold : .medium))
                                .foregroundStyle(selectedTab == tab ? SoteriaTheme.textPrimary : SoteriaTheme.textSecondary)
                            Spacer(minLength: 4)
                        }
                        .padding(.horizontal, 10)
                        .padding(.vertical, 7)
                        .background(
                            selectedTab == tab ? SoteriaTheme.selectedWash : Color.clear,
                            in: RoundedRectangle(cornerRadius: 8, style: .continuous)
                        )
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }

                Spacer()

                Rectangle()
                    .fill(SoteriaTheme.hairlineBorder)
                    .frame(height: 1)
                    .padding(.horizontal, 6)
                    .padding(.bottom, 4)

                Button {
                    state.revealConfigDir()
                } label: {
                    HStack(spacing: 7) {
                        Image(systemName: "folder")
                            .font(.system(size: 11.5))
                        Text("Open config folder")
                            .font(.system(size: 12, weight: .medium))
                    }
                    .foregroundStyle(SoteriaTheme.textSecondary)
                    .padding(.horizontal, 10)
                    .padding(.vertical, 6.5)
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                .buttonStyle(.plain)
                .soteriaInteractiveHover(cornerRadius: 7)
                .help("Reveal ~/.soteria in Finder")
                .padding(.bottom, 10)
            }
            .padding(.horizontal, 10)
            .frame(width: 188)
            .background(SoteriaTheme.sidebar.opacity(0.82))

            Rectangle()
                .fill(SoteriaTheme.hairlineBorder)
                .frame(width: 1)

            // Right content pane
            VStack(alignment: .leading, spacing: 0) {
                HStack(alignment: .center, spacing: 12) {
                    VStack(alignment: .leading, spacing: 1) {
                        Text(selectedTab.rawValue)
                            .font(.system(size: 15.5, weight: .semibold))
                            .foregroundStyle(SoteriaTheme.textPrimary)
                        Text(headerTelemetry)
                            .font(.system(size: 11, design: .monospaced))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                            .lineLimit(1)
                            .truncationMode(.middle)
                    }
                    Spacer()
                    Button {
                        dismiss()
                    } label: {
                        Image(systemName: "xmark")
                            .font(.system(size: 11, weight: .semibold))
                    }
                    .buttonStyle(SoteriaIconButtonStyle(size: 26, cornerRadius: 7))
                    .keyboardShortcut(.cancelAction)
                    .help("Close Settings (Esc)")
                }
                .padding(.horizontal, 22)
                .frame(height: 52)

                Rectangle()
                    .fill(SoteriaTheme.hairlineBorder)
                    .frame(height: 1)

                ScrollView(.vertical, showsIndicators: true) {
                    VStack(alignment: .leading, spacing: 14) {
                        switch selectedTab {
                        case .general:
                            GeneralSettingsSection()
                        case .models:
                            ModelsSettingsSection(
                                subTab: $modelsSubTab,
                                providerEditor: $activeProviderEditor,
                                imageEditor: $activeImageEditor
                            )
                        case .computerUse:
                            ComputerUseSettingsSection { nextTab in
                                withAnimation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion)) {
                                    selectedTab = nextTab
                                    activeProviderEditor = nil
                                    activeImageEditor = nil
                                }
                            }
                        case .memoryTools:
                            MemoryToolsSettingsSection()
                        case .usage:
                            UsageSettingsSection()
                        case .advanced:
                            AdvancedSettingsSection()
                        }
                    }
                    .padding(.horizontal, 22)
                    .padding(.vertical, 18)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(SoteriaTheme.canvas)
        }
        .frame(minWidth: 940, idealWidth: 1000, maxWidth: 1120, minHeight: 640, idealHeight: 700, maxHeight: 820)
        .onAppear {
            selectedTab = state.settingsInitialTab
            state.privacy.startPolling()
            Task {
                await state.refreshSettings()
                await state.refreshImageGenConfig()
                await state.refreshComputerUse()
                await state.refreshUserMemory()
                await state.refreshApps()
            }
        }
        .onChange(of: state.settingsInitialTab) { _, next in
            selectedTab = next
            activeProviderEditor = nil
            activeImageEditor = nil
        }
        .onDisappear {
            state.privacy.stopPolling()
        }
        .task(id: hasAnyLocalDownloadActive) {
            guard hasAnyLocalDownloadActive else { return }
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(1.5))
                await state.refreshImageGenConfig()
                if !hasAnyLocalDownloadActive { break }
            }
        }
    }
}

// MARK: - Tab 1: General

private struct GeneralSettingsSection: View {
    @EnvironmentObject var state: AppState
    @State private var confirmFreshStart: Bool = false

    private let shortcuts: [(label: String, keys: String)] = [
        ("Toggle Wingman HUD", "⌃Space"),
        ("Wingman voice orb", "⌘D"),
        ("New project chat", "⌘N"),
        ("New quick chat", "⌘⇧N"),
        ("Attach files / folders", "⌘U"),
        ("Command palette", "⌘K"),
        ("Toggle sidebar", "⌘\\"),
        ("Toggle Code changes", "⌘⇧D"),
        ("Runtime status", "⌘⇧I"),
        ("Open Settings", "⌘,"),
        ("Stop active turn", "⌘."),
        ("Emergency stop pointer", "Esc × 2"),
    ]

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            VStack(alignment: .leading, spacing: 6) {
                SettingsGroupTitle("Appearance")
                SettingsCard {
                    VStack(spacing: 0) {
                        HStack {
                            Text("Mode")
                                .font(.system(size: 13, weight: .medium))
                                .foregroundStyle(SoteriaTheme.textPrimary)
                            Spacer()
                            Picker("", selection: $state.appearance) {
                                ForEach(SoteriaAppearance.allCases) { mode in
                                    Text(mode.rawValue).tag(mode)
                                }
                            }
                            .pickerStyle(.segmented)
                            .frame(width: 224)
                        }
                        .padding(.horizontal, 14)
                        .frame(height: 42)
                        .help("Matches macOS appearance or locks Light / Dark.")

                        HairlineSeparator()

                        VStack(alignment: .leading, spacing: 10) {
                            Text("Theme Preset")
                                .font(.system(size: 13, weight: .medium))
                                .foregroundStyle(SoteriaTheme.textPrimary)

                            HStack(spacing: 10) {
                                ForEach(SoteriaThemePreset.allCases) { preset in
                                    ThemePresetSwatchCard(
                                        preset: preset,
                                        isSelected: state.themePreset == preset
                                    ) {
                                        withAnimation(SoteriaMotion.snappy) {
                                            state.themePreset = preset
                                        }
                                    }
                                }
                            }
                        }
                        .padding(14)
                    }
                }
            }

            VStack(alignment: .leading, spacing: 6) {
                SettingsGroupTitle("Preferences")
                SettingsCard {
                    VStack(spacing: 0) {

                        HStack {
                            Text("Send with ⌘Return")
                                .font(.system(size: 13, weight: .medium))
                                .foregroundStyle(SoteriaTheme.textPrimary)
                            Spacer()
                            Toggle("Use ⌘Return to send", isOn: $state.sendOnCommandEnter)
                                .labelsHidden()
                                .toggleStyle(.switch)
                                .tint(SoteriaTheme.teal)
                        }
                        .padding(.horizontal, 14)
                        .frame(height: 40)
                        .help(state.sendOnCommandEnter ? "Return inserts a newline; ⌘Return sends." : "Return sends; Shift+Return inserts a newline.")

                        HairlineSeparator()

                        HStack {
                            Text("Default control mode")
                                .font(.system(size: 13, weight: .medium))
                                .foregroundStyle(SoteriaTheme.textPrimary)
                            Spacer()
                            Picker("", selection: $state.defaultPreferBackground) {
                                Text("Background").tag(true)
                                Text("Drive").tag(false)
                            }
                            .pickerStyle(.segmented)
                            .frame(width: 168)
                        }
                        .padding(.horizontal, 14)
                        .frame(height: 42)
                        .help("Background keeps your mouse and active window untouched.")

                        HairlineSeparator()

                        HStack {
                            Text("Floating cursor overlay")
                                .font(.system(size: 13, weight: .medium))
                                .foregroundStyle(SoteriaTheme.textPrimary)
                            Spacer()
                            Button("Preview") {
                                state.overlay.runCursorShowcaseOnMainWindow()
                            }
                            .buttonStyle(SoteriaSecondaryButtonStyle())
                        }
                        .padding(.horizontal, 14)
                        .frame(height: 40)
                        .help("Shows where Soteria points inside a target app. Press Esc twice anytime to stop.")
                    }
                }
            }

            VStack(alignment: .leading, spacing: 6) {
                SettingsGroupTitle("Shortcuts")
                SettingsCard {
                    let half = (shortcuts.count + 1) / 2
                    HStack(alignment: .top, spacing: 0) {
                        VStack(spacing: 0) {
                            ForEach(Array(shortcuts.prefix(half).enumerated()), id: \.offset) { idx, row in
                                if idx > 0 { HairlineSeparator() }
                                shortcutRow(row)
                            }
                        }
                        .frame(maxWidth: .infinity)

                        Rectangle()
                            .fill(SoteriaTheme.subtleDivider)
                            .frame(width: 1)

                        VStack(spacing: 0) {
                            ForEach(Array(shortcuts.dropFirst(half).enumerated()), id: \.offset) { idx, row in
                                if idx > 0 { HairlineSeparator() }
                                shortcutRow(row)
                            }
                        }
                        .frame(maxWidth: .infinity)
                    }
                }
            }

            VStack(alignment: .leading, spacing: 6) {
                SettingsGroupTitle("About & Reset")
                SettingsCard {
                    HStack(spacing: 12) {
                        Text("Soteria")
                            .font(.system(size: 13, weight: .semibold))
                            .foregroundStyle(SoteriaTheme.textPrimary)
                        Text("0.19.0-beta.4 · native macOS host")
                            .font(.system(size: 11.5, design: .monospaced))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                        Spacer()
                        Button("Reset…") {
                            confirmFreshStart = true
                        }
                        .buttonStyle(SoteriaSecondaryButtonStyle())
                        .help("Clears old chat sessions and replays onboarding. API keys and providers are preserved.")
                    }
                    .padding(.horizontal, 14)
                    .frame(height: 42)
                }
            }
        }
        .alert("Reset chat history and onboarding?", isPresented: $confirmFreshStart) {
            Button("Reset History & Onboarding", role: .destructive) {
                Task {
                    await state.resetHistoryAndOnboarding(presentOnboarding: true)
                }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Clears all saved chats, cached session history, Wingman work records, and resets first-run onboarding.\n\nPreserved: all connected AI providers, model settings, and API keys stored in macOS Keychain.")
        }
    }

    private func shortcutRow(_ row: (label: String, keys: String)) -> some View {
        HStack {
            Text(row.label)
                .font(.system(size: 12.5))
                .foregroundStyle(SoteriaTheme.textPrimary)
                .lineLimit(1)
            Spacer(minLength: 8)
            Text(row.keys)
                .font(.system(size: 11, weight: .medium, design: .monospaced))
                .foregroundStyle(SoteriaTheme.textSecondary)
                .padding(.horizontal, 6)
                .padding(.vertical, 2)
                .background(SoteriaTheme.chipFill.opacity(0.85), in: RoundedRectangle(cornerRadius: 5, style: .continuous))
        }
        .padding(.horizontal, 14)
        .frame(height: 36)
    }
}

// MARK: - Tab 2: Models (Unified Chat & Vision + Image Gen)

struct ProviderQuickPreset: Equatable {
    let label: String
    let routeID: String
    let endpoint: String
    let model: String

    func makeEditorTarget() -> ProviderEditorTarget {
        ProviderEditorTarget(
            existing: nil,
            initialName: routeID == "custom" ? "" : label,
            initialRouteID: routeID,
            initialEndpoint: endpoint,
            initialModel: model
        )
    }
}

struct ProviderEditorTarget: Identifiable {
    let id = UUID()
    let existing: ProviderAccountItem?
    let initialName: String
    let initialRouteID: String
    let initialEndpoint: String
    let initialModel: String
}

enum ProviderQuickPresets {
    static let all: [ProviderQuickPreset] = [
        ProviderQuickPreset(label: "OpenAI", routeID: "openai", endpoint: "https://api.openai.com/v1", model: "gpt-4o"),
        ProviderQuickPreset(label: "Anthropic", routeID: "anthropic", endpoint: "https://api.anthropic.com", model: "claude-sonnet-4-6"),
        ProviderQuickPreset(label: "Gemini", routeID: "gemini", endpoint: "https://generativelanguage.googleapis.com", model: "gemini-3.8-flash"),
        ProviderQuickPreset(label: "NVIDIA NIM", routeID: "nvidia-nim", endpoint: "https://integrate.api.nvidia.com/v1", model: "deepseek-ai/deepseek-v4.1-flash"),
        ProviderQuickPreset(label: "Groq", routeID: "groq", endpoint: "https://api.groq.com/openai/v1", model: "openai/gpt-oss-120b"),
        ProviderQuickPreset(label: "OpenRouter", routeID: "openrouter", endpoint: "https://openrouter.ai/api/v1", model: "openai/gpt-4o"),
        ProviderQuickPreset(label: "DeepSeek", routeID: "deepseek", endpoint: "https://api.deepseek.com/v1", model: "deepseek-v4-flash"),
        ProviderQuickPreset(label: "Ollama", routeID: "ollama", endpoint: "http://localhost:11434/v1", model: "llama3.1:8b"),
        ProviderQuickPreset(label: "Custom", routeID: "custom", endpoint: "", model: ""),
    ]
}

private struct ModelsSettingsSection: View {
    @EnvironmentObject var state: AppState
    @Binding var subTab: ModelsSubTab
    @Binding var providerEditor: ProviderEditorTarget?
    @Binding var imageEditor: ImageEditorTarget?

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            if let target = providerEditor {
                ProviderInlineEditor(target: target) {
                    providerEditor = nil
                }
            } else if let imgTarget = imageEditor {
                ImageBackendInlineEditor(target: imgTarget) {
                    imageEditor = nil
                }
            } else {
                Picker("", selection: $subTab) {
                    ForEach(ModelsSubTab.allCases) { tab in
                        Text(tab.rawValue).tag(tab)
                    }
                }
                .pickerStyle(.segmented)
                .frame(width: 240)

                switch subTab {
                case .chatVision:
                    ChatProvidersListSection { target in
                        providerEditor = target
                    }
                case .imageGen:
                    ImageBackendsListSection { target in
                        imageEditor = target
                    }
                }
            }
        }
    }
}

private struct SettingsAddMenuOption: Identifiable {
    let id: String
    let title: String
    let action: () -> Void
}

private struct SettingsAddMenuButton: View {
    let title: String
    let helpText: String?
    let options: [SettingsAddMenuOption]
    @State private var isPresented = false

    init(
        _ title: String,
        help: String? = nil,
        options: [SettingsAddMenuOption]
    ) {
        self.title = title
        self.helpText = help
        self.options = options
    }

    var body: some View {
        Button {
            SoteriaHaptics.alignment()
            isPresented.toggle()
        } label: {
            HStack(spacing: 5) {
                Image(systemName: "plus")
                    .font(.system(size: 10.5, weight: .bold))
                Text(title)
                    .font(.system(size: 12, weight: .semibold))
            }
            .foregroundStyle(SoteriaTheme.onAccent)
            .padding(.horizontal, 12)
            .padding(.vertical, 6)
            .background(SoteriaTheme.accent, in: Capsule())
            .overlay(
                Capsule()
                    .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 0.75)
            )
            .contentShape(Capsule())
        }
        .buttonStyle(TactileButtonStyle(cornerRadius: 999, hoverFill: nil, pressedScale: 0.96))
        .fixedSize()
        .help(helpText ?? title)
        .popover(isPresented: $isPresented, arrowEdge: .bottom) {
            VStack(alignment: .leading, spacing: 2) {
                ForEach(options) { option in
                    Button {
                        SoteriaHaptics.alignment()
                        isPresented = false
                        option.action()
                    } label: {
                        Text(option.title)
                            .font(.system(size: 12.5, weight: .medium))
                            .foregroundStyle(SoteriaTheme.textPrimary)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(.horizontal, 10)
                            .padding(.vertical, 6)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(TactileButtonStyle(cornerRadius: 8, hoverFill: SoteriaTheme.hoverWash, pressedScale: 0.98))
                }
            }
            .padding(6)
            .frame(minWidth: 192)
            .soteriaMaterialSurface(
                role: .popover,
                in: RoundedRectangle(cornerRadius: 14, style: .continuous),
                showBorder: true
            )
        }
    }
}

private struct ChatProvidersListSection: View {
    @EnvironmentObject var state: AppState
    let onOpenEditor: (ProviderEditorTarget) -> Void

    @State private var deleteCandidate: ProviderAccountItem?
    @State private var testingProfileID: String?
    @State private var profileTestStatus: [String: (ok: Bool, text: String)] = [:]

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                SettingsGroupTitle("Saved Providers")
                Spacer()
                SettingsAddMenuButton(
                    "Add Provider",
                    help: "Add a provider from a preset or custom endpoint",
                    options: ProviderQuickPresets.all.map { preset in
                        SettingsAddMenuOption(id: preset.label, title: preset.label) {
                            onOpenEditor(preset.makeEditorTarget())
                        }
                    }
                )
            }

            SettingsCard {
                if state.profiles.isEmpty {
                    Text("No providers configured. Click + Add Provider above to connect an endpoint.")
                        .font(.system(size: 12))
                        .foregroundStyle(SoteriaTheme.textSecondary)
                        .padding(.horizontal, 14)
                        .frame(height: 44)
                } else {
                    VStack(spacing: 0) {
                        ForEach(Array(state.profiles.enumerated()), id: \.element.id) { idx, p in
                            if idx > 0 { HairlineSeparator() }
                            let keySource = p.hasKey ? "Keychain" : (p.credentialMode == "environment" ? "Env" : "No key")
                            let host = URL(string: p.endpoint)?.host ?? p.endpoint
                            VStack(alignment: .leading, spacing: 4) {
                                HStack(alignment: .center, spacing: 10) {
                                    ProviderLogoView(
                                        identifier: "\(p.provider) \(p.name) \(p.endpoint)",
                                        size: 14,
                                        tint: SoteriaTheme.textPrimary
                                    )
                                    .frame(width: 18, height: 18)

                                    VStack(alignment: .leading, spacing: 2) {
                                        HStack(spacing: 8) {
                                            Text(p.name)
                                                .font(.system(size: 13, weight: .semibold))
                                                .foregroundStyle(SoteriaTheme.textPrimary)
                                                .lineLimit(1)

                                            if p.active {
                                                StatusChip("Active", color: SoteriaTheme.teal, bg: SoteriaTheme.tealWash)
                                            }
                                        }

                                        HStack(spacing: 6) {
                                            Text(p.model)
                                                .font(.system(size: 11, design: .monospaced))
                                                .foregroundStyle(SoteriaTheme.textSecondary)
                                                .lineLimit(1)
                                                .truncationMode(.tail)
                                            Text("·")
                                                .font(.system(size: 11))
                                                .foregroundStyle(SoteriaTheme.textTertiary)
                                            Text(host)
                                                .font(.system(size: 11, design: .monospaced))
                                                .foregroundStyle(SoteriaTheme.textTertiary)
                                                .lineLimit(1)
                                                .fixedSize(horizontal: true, vertical: false)
                                            Text("·")
                                                .font(.system(size: 11))
                                                .foregroundStyle(SoteriaTheme.textTertiary)
                                            Text(keySource)
                                                .font(.system(size: 11, design: .monospaced))
                                                .foregroundStyle(SoteriaTheme.textTertiary)
                                                .lineLimit(1)
                                                .fixedSize(horizontal: true, vertical: false)
                                        }
                                        .help("\(p.model)\n\(p.endpoint)")
                                    }

                                    Spacer(minLength: 8)

                                    if !p.active {
                                        Button {
                                            Task {
                                                await state.selectProfile(p.id)
                                                state.showToast("Switched to \(p.name)")
                                            }
                                        } label: {
                                            Image(systemName: "checkmark.circle")
                                                .font(.system(size: 12, weight: .medium))
                                        }
                                        .buttonStyle(SoteriaIconButtonStyle(size: 26, cornerRadius: 6))
                                        .help("Set as active provider")
                                    }

                                    Button {
                                        Task { await testExistingProfile(p) }
                                    } label: {
                                        if testingProfileID == p.id {
                                            ProgressView().controlSize(.mini)
                                        } else {
                                            Image(systemName: "bolt")
                                                .font(.system(size: 11.5, weight: .medium))
                                        }
                                    }
                                    .buttonStyle(SoteriaIconButtonStyle(size: 26, cornerRadius: 6))
                                    .help("Test connection & list models")
                                    .disabled(testingProfileID != nil)

                                    Button {
                                        onOpenEditor(
                                            ProviderEditorTarget(
                                                existing: p,
                                                initialName: p.name,
                                                initialRouteID: p.provider,
                                                initialEndpoint: p.endpoint,
                                                initialModel: p.model
                                            )
                                        )
                                    } label: {
                                        Image(systemName: "pencil")
                                            .font(.system(size: 11.5, weight: .medium))
                                    }
                                    .buttonStyle(SoteriaIconButtonStyle(size: 26, cornerRadius: 6))
                                    .help("Edit provider")

                                    Button {
                                        deleteCandidate = p
                                    } label: {
                                        Image(systemName: "trash")
                                            .font(.system(size: 11.5, weight: .medium))
                                    }
                                    .buttonStyle(SoteriaIconButtonStyle(size: 26, cornerRadius: 6, tint: SoteriaTheme.vermilion))
                                    .help("Delete provider")
                                }
                                .frame(minHeight: 30)

                                if let status = profileTestStatus[p.id] {
                                    Text(status.text)
                                        .font(.system(size: 11, design: .monospaced))
                                        .foregroundStyle(status.ok ? SoteriaTheme.success : SoteriaTheme.vermilion)
                                        .lineLimit(1)
                                        .truncationMode(.tail)
                                        .padding(.leading, 28)
                                }
                            }
                            .padding(.horizontal, 14)
                            .padding(.vertical, 8)
                        }
                    }
                }
            }
        }
        .alert(
            "Delete provider?",
            isPresented: Binding(
                get: { deleteCandidate != nil },
                set: { if !$0 { deleteCandidate = nil } }
            ),
            presenting: deleteCandidate
        ) { target in
            Button("Delete", role: .destructive) {
                Task { await state.deleteProvider(target) }
            }
            Button("Cancel", role: .cancel) {
                deleteCandidate = nil
            }
        } message: { target in
            Text("Removes \"\(target.name)\" and clears its stored Keychain credential.")
        }
    }

    private func testExistingProfile(_ profile: ProviderAccountItem) async {
        testingProfileID = profile.id
        defer { testingProfileID = nil }
        let res = await state.testProviderDraft(
            routeID: profile.provider,
            endpoint: profile.endpoint,
            model: profile.model,
            apiKey: "",
            profileID: profile.id
        )
        switch res {
        case .success(let models):
            profileTestStatus[profile.id] = (true, "Connected · \(models.count) models")
        case .failure(let err):
            profileTestStatus[profile.id] = (false, err.message)
        }
    }
}

private struct ProviderInlineEditor: View {
    @EnvironmentObject var state: AppState
    let existing: ProviderAccountItem?
    let onDone: () -> Void

    @State private var name: String
    @State private var routeID: String
    @State private var endpoint: String
    @State private var model: String
    @State private var apiKey: String = ""
    @State private var useEnv: Bool
    @State private var nameEditedManually: Bool
    @State private var isTesting: Bool = false
    @State private var isSaving: Bool = false
    @State private var discoveredModels: [String] = []
    @State private var testResult: (ok: Bool, text: String)?
    @State private var saveError: String?

    init(target: ProviderEditorTarget, onDone: @escaping () -> Void) {
        self.existing = target.existing
        self.onDone = onDone
        if let p = target.existing {
            _name = State(initialValue: p.name)
            _routeID = State(initialValue: p.provider)
            _endpoint = State(initialValue: p.endpoint)
            _model = State(initialValue: p.model)
            _useEnv = State(initialValue: p.credentialMode == "environment")
            _nameEditedManually = State(initialValue: true)
        } else {
            _name = State(initialValue: target.initialName)
            _routeID = State(initialValue: target.initialRouteID)
            _endpoint = State(initialValue: target.initialEndpoint)
            _model = State(initialValue: target.initialModel)
            _useEnv = State(initialValue: false)
            _nameEditedManually = State(initialValue: !target.initialName.isEmpty)
        }
    }

    private var canSave: Bool {
        !name.trimmingCharacters(in: .whitespaces).isEmpty
            && !endpoint.trimmingCharacters(in: .whitespaces).isEmpty
            && !model.trimmingCharacters(in: .whitespaces).isEmpty
            && !isSaving
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack(spacing: 8) {
                Button {
                    onDone()
                } label: {
                    HStack(spacing: 4) {
                        Image(systemName: "chevron.left")
                            .font(.system(size: 11, weight: .semibold))
                        Text("Models")
                            .font(.system(size: 12.5, weight: .medium))
                    }
                    .foregroundStyle(SoteriaTheme.textSecondary)
                }
                .buttonStyle(.plain)
                .soteriaInteractiveHover(cornerRadius: 6)

                Text("/")
                    .foregroundStyle(SoteriaTheme.textTertiary)
                Text(existing == nil ? "Add Provider" : "Edit \(existing!.name)")
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(SoteriaTheme.textPrimary)
                Spacer()
            }

            SettingsCard {
                VStack(alignment: .leading, spacing: 12) {
                    EditorField(label: "API Endpoint", hint: "Auto-detects name & protocol when pasting.") {
                        NativeSingleLineTextField(
                            text: $endpoint,
                            placeholder: "https://api.openai.com/v1",
                            isMonospaced: true,
                            onEdit: { newValue in
                                guard existing == nil,
                                      let inferred = AppState.inferProviderFromEndpoint(newValue) else { return }
                                routeID = inferred.routeID
                                if !nameEditedManually {
                                    name = inferred.name
                                }
                                if model.trimmingCharacters(in: .whitespaces).isEmpty && !inferred.defaultModel.isEmpty {
                                    model = inferred.defaultModel
                                }
                            }
                        )
                        .frame(height: 24)
                    }

                    HStack(spacing: 12) {
                        EditorField(label: "Provider Name") {
                            NativeSingleLineTextField(
                                text: $name,
                                placeholder: "e.g. NVIDIA NIM",
                                onEdit: { _ in
                                    if existing == nil && !name.isEmpty {
                                        let inferred = AppState.inferProviderFromEndpoint(endpoint)?.name
                                        if name != inferred { nameEditedManually = true }
                                    }
                                }
                            )
                            .frame(height: 24)
                        }

                        EditorField(label: "Route") {
                            Picker("", selection: $routeID) {
                                let routes = state.providerRoutes.isEmpty
                                    ? [
                                        ProviderRouteOption(id: "openai", displayName: "openai-compatible", endpoint: "https://api.openai.com/v1", model: "gpt-4o"),
                                        ProviderRouteOption(id: "anthropic", displayName: "anthropic", endpoint: "https://api.anthropic.com", model: "claude-sonnet-4-6"),
                                        ProviderRouteOption(id: "gemini", displayName: "gemini", endpoint: "https://generativelanguage.googleapis.com", model: "gemini-3.8-flash"),
                                        ProviderRouteOption(id: "nvidia-nim", displayName: "openai-compatible", endpoint: "https://integrate.api.nvidia.com/v1", model: "deepseek-ai/deepseek-v4.1-flash"),
                                        ProviderRouteOption(id: "groq", displayName: "openai-compatible", endpoint: "https://api.groq.com/openai/v1", model: "openai/gpt-oss-120b"),
                                        ProviderRouteOption(id: "ollama", displayName: "ollama", endpoint: "http://localhost:11434/v1", model: "llama3.1:8b"),
                                        ProviderRouteOption(id: "custom", displayName: "openai-compatible", endpoint: "", model: ""),
                                    ]
                                    : state.providerRoutes
                                ForEach(routes) { r in
                                    Text(r.id).tag(r.id)
                                }
                            }
                            .labelsHidden()
                            .frame(maxWidth: .infinity)
                            .onChange(of: routeID) { oldRoute, newRoute in
                                guard existing == nil else { return }
                                let oldPreset = ProviderQuickPresets.all.first(where: { $0.routeID == oldRoute })
                                let newPreset = ProviderQuickPresets.all.first(where: { $0.routeID == newRoute })
                                let newDaemonRoute = state.providerRoutes.first(where: { $0.id == newRoute })
                                let targetEndpoint = newPreset?.endpoint ?? newDaemonRoute?.endpoint ?? ""
                                let targetModel = newPreset?.model ?? newDaemonRoute?.model ?? ""
                                let targetName = newPreset.map { $0.routeID == "custom" ? "" : $0.label } ?? newRoute
                                let endpointMatchesOld = endpoint.trimmingCharacters(in: .whitespaces).isEmpty || endpoint == oldPreset?.endpoint
                                if endpointMatchesOld && !targetEndpoint.isEmpty { endpoint = targetEndpoint }
                                let modelMatchesOld = model.trimmingCharacters(in: .whitespaces).isEmpty || model == oldPreset?.model
                                if modelMatchesOld && !targetModel.isEmpty { model = targetModel }
                                if !nameEditedManually || name.trimmingCharacters(in: .whitespaces).isEmpty || name == oldPreset?.label {
                                    if !targetName.isEmpty { name = targetName }
                                }
                            }
                        }
                        .frame(width: 156)
                    }

                    EditorField(label: "Default Model ID") {
                        HStack(spacing: 8) {
                            NativeSingleLineTextField(
                                text: $model,
                                placeholder: "e.g. gpt-4o",
                                isMonospaced: true
                            )
                            .frame(height: 24)

                            if !discoveredModels.isEmpty {
                                Menu("Pick") {
                                    ForEach(discoveredModels, id: \.self) { m in
                                        Button(m) { model = m }
                                    }
                                }
                                .fixedSize()
                            }
                        }
                    }

                    HStack(spacing: 12) {
                        if !useEnv {
                            EditorField(label: "API Key") {
                                SecureField(existing?.hasKey == true ? "•••••••• (unchanged)" : "sk-... (Keychain, optional if local)", text: $apiKey)
                                    .textFieldStyle(.roundedBorder)
                                    .font(.system(size: 12, design: .monospaced))
                            }
                        }
                        Toggle("Use env var", isOn: $useEnv)
                            .font(.system(size: 12))
                            .foregroundStyle(SoteriaTheme.textSecondary)
                            .tint(SoteriaTheme.teal)
                            .padding(.top, useEnv ? 0 : 18)
                    }

                    if let testResult {
                        Text(testResult.text)
                            .font(.system(size: 11.5, design: .monospaced))
                            .foregroundStyle(testResult.ok ? SoteriaTheme.success : SoteriaTheme.vermilion)
                            .textSelection(.enabled)
                    }

                    if let saveError {
                        Text(saveError)
                            .font(.system(size: 11.5))
                            .foregroundStyle(SoteriaTheme.vermilion)
                            .textSelection(.enabled)
                    }

                    HairlineSeparator().padding(.horizontal, -14)

                    HStack(spacing: 8) {
                        Button {
                            Task { await runTest() }
                        } label: {
                            HStack(spacing: 5) {
                                if isTesting {
                                    ProgressView().controlSize(.mini)
                                } else {
                                    Image(systemName: "bolt").font(.system(size: 11))
                                }
                                Text(isTesting ? "Testing…" : "Test & Fetch Models")
                            }
                        }
                        .buttonStyle(SoteriaSecondaryButtonStyle())
                        .disabled(endpoint.trimmingCharacters(in: .whitespaces).isEmpty || isTesting)

                        Spacer()

                        Button("Cancel") { onDone() }
                            .buttonStyle(SoteriaSecondaryButtonStyle())

                        Button(isSaving ? "Saving…" : (existing == nil ? "Save Provider" : "Save Changes")) {
                            Task { await runSave() }
                        }
                        .buttonStyle(SoteriaPrimaryButtonStyle())
                        .disabled(!canSave)
                    }
                }
                .padding(14)
            }
        }
    }

    private func runTest() async {
        isTesting = true
        testResult = nil
        defer { isTesting = false }
        let res = await state.testProviderDraft(
            routeID: routeID,
            endpoint: endpoint,
            model: model,
            apiKey: apiKey,
            profileID: existing?.id
        )
        switch res {
        case .success(let models):
            discoveredModels = models
            if model.trimmingCharacters(in: .whitespaces).isEmpty, let first = models.first {
                model = first
            }
            testResult = (true, "Connected · \(models.count) model\(models.count == 1 ? "" : "s")")
        case .failure(let err):
            testResult = (false, err.message)
        }
    }

    private func runSave() async {
        isSaving = true
        saveError = nil
        defer { isSaving = false }
        let res = await state.saveProvider(
            id: existing?.id,
            name: name,
            routeID: routeID,
            endpoint: endpoint,
            model: model,
            apiKey: apiKey,
            useEnv: useEnv
        )
        switch res {
        case .success:
            onDone()
        case .failure(let err):
            saveError = err.message
        }
    }
}

private struct ImageBackendsListSection: View {
    @EnvironmentObject var state: AppState
    let onOpenEditor: (ImageEditorTarget) -> Void

    private func dotColor(for status: String) -> Color {
        switch status {
        case "ready": return SoteriaTheme.success
        case "downloading": return SoteriaTheme.amber
        case "error": return SoteriaTheme.vermilion
        default: return SoteriaTheme.textTertiary.opacity(0.6)
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            VStack(alignment: .leading, spacing: 6) {
                HStack {
                    SettingsGroupTitle("Configured Backends")
                    Spacer()
                    SettingsAddMenuButton(
                        "Add Backend",
                        help: "Add an image generation backend",
                        options: [
                            SettingsAddMenuOption(id: "local_mlx", title: "Local (Managed)") {
                                onOpenEditor(.new(kind: "local_mlx", name: "Local Schnell", baseURL: "", model: "schnell", size: "1024x1024", ratio: "1:1", quantize: 4))
                            },
                            SettingsAddMenuOption(id: "agnes", title: "Agnes AI") {
                                onOpenEditor(.new(kind: "agnes", name: "Agnes Image", baseURL: "https://apihub.agnes-ai.com/v1", model: "agnes-image-2.1-flash", size: "1K", ratio: "1:1", quantize: 4))
                            },
                            SettingsAddMenuOption(id: "local_http", title: "Local HTTP") {
                                onOpenEditor(.new(kind: "local_http", name: "External Local Server", baseURL: "http://127.0.0.1:8000/v1", model: "flux-schnell", size: "1024x1024", ratio: "1:1", quantize: 4))
                            },
                            SettingsAddMenuOption(id: "openai_compatible", title: "OpenAI-Compatible") {
                                onOpenEditor(.new(kind: "openai_compatible", name: "OpenAI Images", baseURL: "https://api.openai.com/v1", model: "gpt-image-1", size: "1024x1024", ratio: "1:1", quantize: 4))
                            },
                        ]
                    )
                }

                SettingsCard {
                    if state.imageGenConfig.backends.isEmpty {
                        Text("No image backends configured. Click + Add Backend above.")
                            .font(.system(size: 12))
                            .foregroundStyle(SoteriaTheme.textSecondary)
                            .padding(.horizontal, 14)
                            .frame(height: 44)
                    } else {
                        VStack(spacing: 0) {
                            ForEach(Array(state.imageGenConfig.backends.enumerated()), id: \.element.id) { idx, item in
                                if idx > 0 { HairlineSeparator() }
                                let isActive = state.imageGenConfig.activeBackendID == item.id
                                HStack(spacing: 10) {
                                    Circle()
                                        .fill(item.kind == "local_mlx" ? dotColor(for: item.localStatus) : SoteriaTheme.success)
                                        .frame(width: 6, height: 6)

                                    Text(item.name)
                                        .font(.system(size: 13, weight: .semibold))
                                        .foregroundStyle(SoteriaTheme.textPrimary)
                                        .lineLimit(1)

                                    if isActive {
                                        StatusChip("Active", color: SoteriaTheme.teal, bg: SoteriaTheme.tealWash)
                                    }

                                    let localStateTag = item.localStatus == "downloading"
                                        ? " · downloading"
                                        : (item.localStatus == "error" ? " · error" : "")
                                    let meta = item.kind == "local_mlx"
                                        ? "\(item.model) · \(item.defaultRatio) · Q\(item.quantize)\(localStateTag)"
                                        : "\(item.model) · \(item.defaultRatio) · \(item.hasAPIKey ? "Keychain" : "No key")"
                                    Text(meta)
                                        .font(.system(size: 11, design: .monospaced))
                                        .foregroundStyle(SoteriaTheme.textTertiary)
                                        .lineLimit(1)
                                        .truncationMode(.middle)
                                        .help(item.kind == "local_mlx" ? (item.localPath ?? item.model) : item.baseURL)

                                    Spacer(minLength: 8)

                                    if !isActive {
                                        Button {
                                            Task { await state.setActiveImageBackend(id: item.id) }
                                        } label: {
                                            Image(systemName: "checkmark.circle")
                                                .font(.system(size: 12, weight: .medium))
                                        }
                                        .buttonStyle(SoteriaIconButtonStyle(size: 26, cornerRadius: 6))
                                        .help("Set as active image backend")
                                    }

                                    Button {
                                        onOpenEditor(.edit(item))
                                    } label: {
                                        Image(systemName: "pencil")
                                            .font(.system(size: 11.5, weight: .medium))
                                    }
                                    .buttonStyle(SoteriaIconButtonStyle(size: 26, cornerRadius: 6))
                                    .help("Edit backend")

                                    Button {
                                        Task { await state.deleteImageBackend(id: item.id) }
                                    } label: {
                                        Image(systemName: "trash")
                                            .font(.system(size: 11.5, weight: .medium))
                                    }
                                    .buttonStyle(SoteriaIconButtonStyle(size: 26, cornerRadius: 6, tint: SoteriaTheme.vermilion))
                                    .help("Remove backend configuration")
                                }
                                .frame(minHeight: 36)
                                .padding(.horizontal, 14)
                                .padding(.vertical, 3)
                            }
                        }
                    }
                }
            }

            // Local Weights is the single canonical home for weight lifecycle actions
            // (Use, Pull, Cancel, Delete) across on-disk models and unpulled local backends.
            VStack(alignment: .leading, spacing: 6) {
                let onDiskEntries = state.imageGenConfig.localModels
                let missingConfiguredLocals = state.imageGenConfig.backends.filter { backend in
                    guard backend.kind == "local_mlx", backend.localStatus == "not_downloaded" else { return false }
                    let needle = backend.model.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
                    return !onDiskEntries.contains { entry in
                        let parsed = entry.parsedModelAndQuantize.model.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
                        return parsed == needle
                    }
                }
                let title = onDiskEntries.contains(where: { $0.status == "downloading" })
                    ? "Local Weights · Downloading"
                    : "Local Weights"
                SettingsGroupTitle(title)
                SettingsCard {
                    if onDiskEntries.isEmpty && missingConfiguredLocals.isEmpty {
                        Text("No local weights cached on disk.")
                            .font(.system(size: 12))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                            .padding(.horizontal, 14)
                            .frame(height: 40)
                    } else {
                        VStack(spacing: 0) {
                            ForEach(Array(onDiskEntries.enumerated()), id: \.element.id) { idx, entry in
                                if idx > 0 { HairlineSeparator() }
                                let parsed = entry.parsedModelAndQuantize
                                let shortName = parsed.model.split(separator: "/").last.map(String.init) ?? parsed.model
                                let matchingBackend = state.imageGenConfig.backends.first {
                                    $0.kind == "local_mlx"
                                        && $0.model.trimmingCharacters(in: .whitespacesAndNewlines)
                                            .caseInsensitiveCompare(parsed.model.trimmingCharacters(in: .whitespacesAndNewlines)) == .orderedSame
                                }
                                let isActiveBackend = matchingBackend.map { $0.id == state.imageGenConfig.activeBackendID } ?? false
                                VStack(alignment: .leading, spacing: 4) {
                                    HStack(spacing: 10) {
                                        Circle()
                                            .fill(dotColor(for: entry.status))
                                            .frame(width: 6, height: 6)

                                        Text(shortName)
                                            .font(.system(size: 12.5, weight: .medium))
                                            .foregroundStyle(SoteriaTheme.textPrimary)
                                            .lineLimit(1)

                                        let sourceText = entry.source == "hf_cache" ? "HF Cache" : "Q\(parsed.quantize) · Managed"
                                        let meta = entry.formattedSize.map { "\($0) · \(sourceText)" } ?? sourceText
                                        Text(meta)
                                            .font(.system(size: 11, design: .monospaced))
                                            .foregroundStyle(SoteriaTheme.textTertiary)
                                            .lineLimit(1)
                                            .help(entry.path)

                                        Spacer(minLength: 8)

                                        if entry.status == "downloading" {
                                            Button {
                                                Task { await state.cancelLocalImageModelPull(model: parsed.model, quantize: parsed.quantize) }
                                            } label: {
                                                Image(systemName: "xmark")
                                                    .font(.system(size: 11, weight: .semibold))
                                            }
                                            .buttonStyle(SoteriaIconButtonStyle(size: 26, cornerRadius: 6, tint: SoteriaTheme.vermilion))
                                            .help("Cancel download")
                                        } else {
                                            if entry.status == "ready" && !isActiveBackend {
                                                Button {
                                                    if let existing = matchingBackend {
                                                        Task { await state.setActiveImageBackend(id: existing.id) }
                                                    } else {
                                                        onOpenEditor(.new(kind: "local_mlx", name: shortName, baseURL: "", model: parsed.model, size: "1024x1024", ratio: "1:1", quantize: parsed.quantize))
                                                    }
                                                } label: {
                                                    Image(systemName: matchingBackend != nil ? "checkmark.circle" : "plus.circle")
                                                        .font(.system(size: 12, weight: .medium))
                                                }
                                                .buttonStyle(SoteriaIconButtonStyle(size: 26, cornerRadius: 6))
                                                .help(matchingBackend != nil ? "Use \(parsed.model) as active backend" : "Use \(parsed.model) in a backend")
                                            }
                                            Button {
                                                Task { await state.deleteLocalImageModel(model: parsed.model, quantize: parsed.quantize) }
                                            } label: {
                                                Image(systemName: "trash")
                                                    .font(.system(size: 11.5, weight: .medium))
                                            }
                                            .buttonStyle(SoteriaIconButtonStyle(size: 26, cornerRadius: 6, tint: SoteriaTheme.vermilion))
                                            .help("Delete cached weights")
                                        }
                                    }
                                    .frame(minHeight: 28)

                                    if entry.status == "downloading" {
                                        LocalPullProgressView(
                                            fraction: entry.progressFraction,
                                            label: entry.progress,
                                            barWidth: 168
                                        )
                                        .padding(.leading, 16)
                                    } else if entry.status == "error", let err = entry.error, !err.isEmpty {
                                        Text(err)
                                            .font(.system(size: 11))
                                            .foregroundStyle(SoteriaTheme.vermilion)
                                            .lineLimit(1)
                                            .help(err)
                                            .padding(.leading, 16)
                                    }
                                }
                                .padding(.horizontal, 14)
                                .padding(.vertical, 6)
                            }

                            ForEach(Array(missingConfiguredLocals.enumerated()), id: \.element.id) { idx, backend in
                                if !onDiskEntries.isEmpty || idx > 0 { HairlineSeparator() }
                                let shortName = backend.model.split(separator: "/").last.map(String.init) ?? backend.model
                                HStack(spacing: 10) {
                                    Circle()
                                        .fill(dotColor(for: "not_downloaded"))
                                        .frame(width: 6, height: 6)

                                    Text(shortName)
                                        .font(.system(size: 12.5, weight: .medium))
                                        .foregroundStyle(SoteriaTheme.textPrimary)
                                        .lineLimit(1)

                                    Text("Q\(backend.quantize) · Not downloaded")
                                        .font(.system(size: 11, design: .monospaced))
                                        .foregroundStyle(SoteriaTheme.textTertiary)
                                        .lineLimit(1)
                                        .help(backend.model)

                                    Spacer(minLength: 8)

                                    Button {
                                        Task { await state.pullLocalImageModel(model: backend.model, quantize: backend.quantize) }
                                    } label: {
                                        Image(systemName: "arrow.down.circle")
                                            .font(.system(size: 12, weight: .medium))
                                    }
                                    .buttonStyle(SoteriaIconButtonStyle(size: 26, cornerRadius: 6))
                                    .help("Pull local weights")
                                    .disabled(!state.imageGenConfig.runtime.mfluxAvailable && !state.imageGenConfig.runtime.uvAvailable)
                                }
                                .frame(minHeight: 28)
                                .padding(.horizontal, 14)
                                .padding(.vertical, 6)
                            }
                        }
                    }
                }
            }
        }
        .onAppear {
            Task {
                await state.refreshImageGenConfig()
                await state.checkLocalImageRuntime()
            }
        }
    }
}

private struct ImageBackendInlineEditor: View {
    @EnvironmentObject var state: AppState
    let editingID: String
    let onDone: () -> Void

    @State private var name: String
    @State private var kind: String
    @State private var baseURL: String
    @State private var model: String
    @State private var apiKey: String = ""
    @State private var updateAPIKey: Bool
    @State private var defaultSize: String
    @State private var defaultRatio: String
    @State private var quantize: Int
    @State private var isSaving: Bool = false
    @State private var copiedInstall: Bool = false
    @State private var modelReplaceGeneration: Int = 0
    @State private var nameReplaceGeneration: Int = 0
    @State private var hideDraftLocalError: Bool = false

    private let kindOptions: [(slug: String, label: String)] = [
        ("local_mlx", "Local"),
        ("agnes", "Agnes"),
        ("local_http", "Local HTTP"),
        ("openai_compatible", "OpenAI"),
    ]

    private let fastCatalog: [(label: String, modelID: String)] = [
        ("Z-Image Turbo Q4", "mflux-community/z-image-turbo-mflux-q4"),
        ("FLUX.2 klein 4B Q4", "mflux-community/flux2-klein-4b-mflux-q4"),
        ("FLUX.1 Schnell", "schnell"),
        ("Z-Image Turbo", "z-image-turbo"),
        ("FLUX.2 klein 4B", "flux2-klein-4b"),
    ]

    private let detailCatalog: [(label: String, modelID: String)] = [
        ("FLUX.1 Dev", "dev"),
        ("Krea Dev", "krea-dev"),
        ("FLUX.2 klein 9B", "flux2-klein-9b"),
        ("Qwen Image", "qwen-image"),
        ("Qwen Image 2.1 Turbo", "qwen-image-2.1-turbo"),
        ("Z-Image", "z-image"),
        ("Fibo Lite", "fibo-lite"),
        ("ERNIE Image Turbo", "ernie-image-turbo"),
        ("Anima Turbo", "anima-turbo"),
    ]

    init(target: ImageEditorTarget, onDone: @escaping () -> Void) {
        self.onDone = onDone
        switch target {
        case .new(let kind, let name, let baseURL, let model, let size, let ratio, let quantize):
            self.editingID = ""
            _name = State(initialValue: name)
            _kind = State(initialValue: kind)
            _baseURL = State(initialValue: baseURL)
            _model = State(initialValue: model)
            _updateAPIKey = State(initialValue: kind != "local_mlx")
            _defaultSize = State(initialValue: size)
            _defaultRatio = State(initialValue: ratio)
            _quantize = State(initialValue: [3, 4, 5, 6, 8].contains(quantize) ? quantize : 4)
        case .edit(let item):
            self.editingID = item.id
            _name = State(initialValue: item.name)
            _kind = State(initialValue: item.kind)
            _baseURL = State(initialValue: item.baseURL)
            _model = State(initialValue: item.model)
            _updateAPIKey = State(initialValue: false)
            _defaultSize = State(initialValue: item.defaultSize)
            _defaultRatio = State(initialValue: item.defaultRatio)
            _quantize = State(initialValue: [3, 4, 5, 6, 8].contains(item.quantize) ? item.quantize : 4)
        }
    }

    private var isManagedLocal: Bool { kind == "local_mlx" }

    private var draftLocalModelState: LocalImageModelStatus? {
        let trimmed = model.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return nil }
        return state.imageGenConfig.localModelStatus(model: trimmed, quantize: quantize)
    }

    private var canSave: Bool {
        let hasName = !name.trimmingCharacters(in: .whitespaces).isEmpty
        let hasModel = !model.trimmingCharacters(in: .whitespaces).isEmpty
        if isManagedLocal { return hasName && hasModel }
        return hasName && hasModel && !baseURL.trimmingCharacters(in: .whitespaces).isEmpty
    }

    private func selectCatalogModel(label: String, modelID: String) {
        NSApp.keyWindow?.makeFirstResponder(nil)
        model = modelID
        modelReplaceGeneration &+= 1
        hideDraftLocalError = true
        if name.trimmingCharacters(in: .whitespaces).isEmpty {
            name = label
            nameReplaceGeneration &+= 1
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack(spacing: 8) {
                Button {
                    NSApp.keyWindow?.makeFirstResponder(nil)
                    onDone()
                } label: {
                    HStack(spacing: 4) {
                        Image(systemName: "chevron.left")
                            .font(.system(size: 11, weight: .semibold))
                        Text("Models")
                            .font(.system(size: 12.5, weight: .medium))
                    }
                    .foregroundStyle(SoteriaTheme.textSecondary)
                }
                .buttonStyle(.plain)
                .soteriaInteractiveHover(cornerRadius: 6)

                Text("/")
                    .foregroundStyle(SoteriaTheme.textTertiary)
                Text(editingID.isEmpty ? "Add Image Backend" : "Edit Backend")
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(SoteriaTheme.textPrimary)
                Spacer()
            }

            SettingsCard {
                VStack(alignment: .leading, spacing: 12) {
                    HStack(spacing: 12) {
                        EditorField(label: "Backend Kind") {
                            Picker("", selection: $kind) {
                                ForEach(kindOptions, id: \.slug) { opt in
                                    Text(opt.label).tag(opt.slug)
                                }
                            }
                            .pickerStyle(.segmented)
                            .labelsHidden()
                        }
                        .frame(maxWidth: 340)

                        EditorField(label: "Display Name") {
                            NativeSingleLineTextField(
                                text: $name,
                                placeholder: isManagedLocal ? "e.g. Local Schnell" : "e.g. Cloud Images",
                                replaceGeneration: nameReplaceGeneration
                            )
                            .frame(height: 24)
                        }
                    }

                    if isManagedLocal {
                        let rt = state.imageGenConfig.runtime
                        VStack(alignment: .leading, spacing: 8) {
                            HStack(spacing: 8) {
                                Text("Model")
                                    .font(.system(size: 12, weight: .semibold))
                                    .foregroundStyle(SoteriaTheme.textPrimary)
                                Spacer()
                                Menu {
                                    Section("Fast & 16GB-Friendly (Q4)") {
                                        ForEach(fastCatalog, id: \.modelID) { item in
                                            let onDisk = state.imageGenConfig.localModels.first {
                                                $0.status == "ready" && ($0.modelID == item.modelID || $0.parsedModelAndQuantize.model == item.modelID)
                                            }
                                            Button {
                                                selectCatalogModel(label: item.label, modelID: item.modelID)
                                            } label: {
                                                Text(onDisk.flatMap(\.formattedSize).map { "\(item.label) · On disk (\($0))" } ?? item.label)
                                            }
                                        }
                                    }
                                    Section("Higher Detail") {
                                        ForEach(detailCatalog, id: \.modelID) { item in
                                            let onDisk = state.imageGenConfig.localModels.first {
                                                $0.status == "ready" && ($0.modelID == item.modelID || $0.parsedModelAndQuantize.model == item.modelID)
                                            }
                                            Button {
                                                selectCatalogModel(label: item.label, modelID: item.modelID)
                                            } label: {
                                                Text(onDisk.flatMap(\.formattedSize).map { "\(item.label) · On disk (\($0))" } ?? item.label)
                                            }
                                        }
                                    }
                                } label: {
                                    HStack(spacing: 4) {
                                        Text("Browse catalog")
                                            .font(.system(size: 11.5, weight: .medium))
                                        Image(systemName: "chevron.down")
                                            .font(.system(size: 9, weight: .semibold))
                                    }
                                    .foregroundStyle(SoteriaTheme.teal)
                                }
                                .menuStyle(.borderlessButton)
                                .fixedSize()
                            }

                            NativeSingleLineTextField(
                                text: $model,
                                placeholder: "schnell, dev, or org/repo",
                                isMonospaced: true,
                                replaceGeneration: modelReplaceGeneration,
                                onEdit: { _ in hideDraftLocalError = true }
                            )
                            .frame(height: 24)
                        }

                        // Tight single horizontal row: Quantization + Size + Ratio
                        HStack(spacing: 12) {
                            EditorField(label: "Quantization") {
                                Picker("", selection: $quantize) {
                                    Text("4-bit (16GB rec.)").tag(4)
                                    Text("8-bit").tag(8)
                                }
                                .labelsHidden()
                                .onChange(of: quantize) { _, _ in hideDraftLocalError = true }
                            }
                            .frame(width: 175)

                            EditorField(label: "Default Size") {
                                TextField("1024x1024", text: $defaultSize)
                                    .textFieldStyle(.roundedBorder)
                                    .font(.system(size: 12, design: .monospaced))
                            }
                            .frame(width: 116)

                            EditorField(label: "Ratio") {
                                TextField("1:1", text: $defaultRatio)
                                    .textFieldStyle(.roundedBorder)
                                    .font(.system(size: 12, design: .monospaced))
                            }
                            .frame(width: 78)

                            Spacer()

                            let draftStatus = draftLocalModelState?.status ?? "not_downloaded"
                            HStack(spacing: 6) {
                                Circle()
                                    .fill(
                                        draftStatus == "ready"
                                            ? SoteriaTheme.success
                                            : (draftStatus == "downloading"
                                                ? SoteriaTheme.amber
                                                : (draftStatus == "error" ? SoteriaTheme.vermilion : SoteriaTheme.textTertiary.opacity(0.6)))
                                    )
                                    .frame(width: 6, height: 6)
                                let statusNote: String = {
                                    switch draftStatus {
                                    case "ready": return "Weights ready on disk"
                                    case "downloading": return "Downloading in Local Weights…"
                                    case "error": return "Download error — see Local Weights"
                                    default: return "Save, then pull under Local Weights"
                                    }
                                }()
                                Text(statusNote)
                                    .font(.system(size: 11.5))
                                    .foregroundStyle(SoteriaTheme.textSecondary)
                                    .lineLimit(1)
                            }
                            .padding(.top, 18)
                        }

                        if !hideDraftLocalError, let err = draftLocalModelState?.error, draftLocalModelState?.status == "error", !err.isEmpty {
                            Text(err)
                                .font(.system(size: 11))
                                .foregroundStyle(SoteriaTheme.vermilion)
                                .lineLimit(2)
                        }

                        // Quiet 1-line runtime footer; banner only when missing
                        if rt.mfluxAvailable {
                            HStack(spacing: 6) {
                                Circle().fill(SoteriaTheme.success).frame(width: 5.5, height: 5.5)
                                Text("Local MLX runtime (mflux) detected")
                                    .font(.system(size: 11, design: .monospaced))
                                    .foregroundStyle(SoteriaTheme.textTertiary)
                                    .help(rt.mfluxGeneratePath ?? "mflux-generate on PATH")
                                Button {
                                    Task {
                                        await state.checkLocalImageRuntime()
                                        await state.refreshImageGenConfig()
                                    }
                                } label: {
                                    Image(systemName: "arrow.clockwise")
                                        .font(.system(size: 10, weight: .medium))
                                }
                                .buttonStyle(SoteriaIconButtonStyle(size: 20, cornerRadius: 5))
                                .help("Re-check mflux runtime")
                                Spacer()
                            }
                        } else {
                            HStack(spacing: 8) {
                                Image(systemName: "exclamationmark.triangle.fill")
                                    .font(.system(size: 11.5))
                                    .foregroundStyle(SoteriaTheme.amber)
                                Text("mflux not found · run: \(rt.installCommand)")
                                    .font(.system(size: 11, design: .monospaced))
                                    .foregroundStyle(SoteriaTheme.textPrimary)
                                Spacer()
                                Button(copiedInstall ? "Copied" : "Copy Cmd") {
                                    NSPasteboard.general.clearContents()
                                    NSPasteboard.general.setString(rt.installCommand, forType: .string)
                                    copiedInstall = true
                                    Task { @MainActor in
                                        try? await Task.sleep(for: .seconds(1.5))
                                        copiedInstall = false
                                    }
                                }
                                .buttonStyle(SoteriaSecondaryButtonStyle())
                                Button {
                                    Task {
                                        await state.checkLocalImageRuntime()
                                        await state.refreshImageGenConfig()
                                    }
                                } label: {
                                    Image(systemName: "arrow.clockwise")
                                        .font(.system(size: 11, weight: .medium))
                                }
                                .buttonStyle(SoteriaIconButtonStyle(size: 24, cornerRadius: 6))
                                .help("Re-check mflux runtime")
                            }
                            .padding(.horizontal, 10)
                            .padding(.vertical, 8)
                            .background(SoteriaTheme.amberWash, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                        }
                    } else {
                        HStack(spacing: 12) {
                            EditorField(label: "Base URL") {
                                NativeSingleLineTextField(
                                    text: $baseURL,
                                    placeholder: "http://127.0.0.1:8000/v1",
                                    isMonospaced: true
                                )
                                .frame(height: 24)
                            }
                            EditorField(label: "Model") {
                                NativeSingleLineTextField(
                                    text: $model,
                                    placeholder: "model-id",
                                    isMonospaced: true,
                                    replaceGeneration: modelReplaceGeneration,
                                    onEdit: { _ in hideDraftLocalError = true }
                                )
                                .frame(height: 24)
                            }
                        }

                        HStack(spacing: 12) {
                            EditorField(label: kind == "local_http" ? "API Key (optional)" : "API Key (Keychain)") {
                                SecureField(editingID.isEmpty ? "Leave blank if local" : "Leave unchanged or enter new key", text: $apiKey)
                                    .textFieldStyle(.roundedBorder)
                                    .onChange(of: apiKey) { _, next in
                                        if !next.isEmpty { updateAPIKey = true }
                                    }
                            }
                            EditorField(label: "Default Size") {
                                TextField("1024x1024", text: $defaultSize)
                                    .textFieldStyle(.roundedBorder)
                                    .font(.system(size: 12, design: .monospaced))
                            }
                            .frame(width: 116)
                            EditorField(label: "Ratio") {
                                TextField("1:1", text: $defaultRatio)
                                    .textFieldStyle(.roundedBorder)
                                    .font(.system(size: 12, design: .monospaced))
                            }
                            .frame(width: 78)
                        }
                    }

                    HairlineSeparator().padding(.horizontal, -14)

                    HStack(spacing: 8) {
                        Spacer()
                        Button("Cancel") {
                            NSApp.keyWindow?.makeFirstResponder(nil)
                            onDone()
                        }
                        .buttonStyle(SoteriaSecondaryButtonStyle())

                        Button(isSaving ? "Saving…" : (editingID.isEmpty ? "Save & Activate" : "Update Backend")) {
                            isSaving = true
                            let sendKey: String? = isManagedLocal ? nil : ((editingID.isEmpty || updateAPIKey) ? apiKey : nil)
                            let sendURL = isManagedLocal ? "" : baseURL
                            let sendQuant: Int? = isManagedLocal ? quantize : nil
                            Task {
                                let ok = await state.saveImageBackend(
                                    id: editingID,
                                    name: name,
                                    kind: kind,
                                    baseURL: sendURL,
                                    model: model,
                                    apiKey: sendKey,
                                    defaultSize: defaultSize,
                                    defaultRatio: defaultRatio,
                                    quantize: sendQuant,
                                    setActive: true
                                )
                                isSaving = false
                                if ok {
                                    NSApp.keyWindow?.makeFirstResponder(nil)
                                    onDone()
                                }
                            }
                        }
                        .buttonStyle(SoteriaPrimaryButtonStyle())
                        .disabled(isSaving || !canSave)
                    }
                }
                .padding(14)
            }
        }
        .onAppear {
            Task { await state.checkLocalImageRuntime() }
        }
    }
}

// MARK: - Tab 4: Memory & Tools (Unified Memory + MCP Servers + Plugins)

private struct MemoryToolsSettingsSection: View {
    @EnvironmentObject var state: AppState
    @State private var newFact: String = ""
    @State private var newCategory: String = "identity_preferences"
    @State private var showRawEditor: Bool = false
    @State private var showDigestPreview: Bool = false
    @State private var rawMarkdownDraft: String = ""
    @State private var confirmClear: Bool = false

    private let categoryOptions: [(slug: String, label: String)] = [
        ("identity_preferences", "Identity"),
        ("environment_tools", "Environment"),
        ("active_projects", "Projects"),
        ("working_style", "Working Style"),
    ]

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            VStack(alignment: .leading, spacing: 6) {
                SettingsGroupTitle("Memory")
                SettingsCard {
                    VStack(spacing: 0) {
                        HStack(spacing: 12) {
                            Text("Automatic distillation")
                                .font(.system(size: 13, weight: .medium))
                                .foregroundStyle(SoteriaTheme.textPrimary)
                            Spacer()
                            Toggle(
                                "",
                                isOn: Binding(
                                    get: { state.userMemory.autoDistill },
                                    set: { next in Task { await state.setMemoryAutoDistill(next) } }
                                )
                            )
                            .labelsHidden()
                            .toggleStyle(.switch)
                            .tint(SoteriaTheme.teal)
                        }
                        .padding(.horizontal, 14)
                        .frame(height: 40)
                        .help("Asynchronously extracts durable preferences, tools, and active projects into ~/.soteria/memories/ with zero live-turn latency. Secrets are never saved.")

                        HairlineSeparator()

                        VStack(alignment: .leading, spacing: 8) {
                            Button {
                                withAnimation(SoteriaTheme.motionDisclosure) {
                                    showDigestPreview.toggle()
                                }
                            } label: {
                                HStack(spacing: 8) {
                                    Image(systemName: showDigestPreview ? "chevron.down" : "chevron.right")
                                        .font(.system(size: 9.5, weight: .semibold))
                                        .foregroundStyle(SoteriaTheme.textTertiary)
                                    Text("Active prompt digest")
                                        .font(.system(size: 12.5, weight: .medium))
                                        .foregroundStyle(SoteriaTheme.textPrimary)
                                    Spacer()
                                    Text("\(state.userMemory.summaryBytes) / \(state.userMemory.maxSummaryBytes) B")
                                        .font(.system(size: 11, design: .monospaced))
                                        .foregroundStyle(
                                            state.userMemory.summaryBytes > state.userMemory.maxSummaryBytes - 128
                                                ? SoteriaTheme.amber
                                                : SoteriaTheme.textTertiary
                                        )
                                }
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .help("Injected once at session start from memory_summary.md so provider KV-caches stay warm.")

                            if showDigestPreview {
                                let digestText = state.userMemory.summaryMarkdown.trimmingCharacters(in: .whitespacesAndNewlines)
                                if digestText.isEmpty {
                                    Text("No summary digest yet.")
                                        .font(.system(size: 11.5))
                                        .foregroundStyle(SoteriaTheme.textTertiary)
                                        .padding(.bottom, 4)
                                } else {
                                    Text(digestText)
                                        .font(.system(size: 11, design: .monospaced))
                                        .foregroundStyle(SoteriaTheme.textSecondary)
                                        .textSelection(.enabled)
                                        .frame(maxWidth: .infinity, alignment: .leading)
                                        .frame(maxHeight: 150, alignment: .topLeading)
                                        .clipped()
                                        .padding(.bottom, 4)
                                }
                            }
                        }
                        .padding(.horizontal, 14)
                        .padding(.vertical, 10)
                    }
                }
            }

            VStack(alignment: .leading, spacing: 6) {
                HStack(spacing: 8) {
                    SettingsGroupTitle("Saved Profile · MEMORY.md")
                    Spacer()
                    Picker("", selection: $showRawEditor) {
                        Text("List").tag(false)
                        Text("Raw").tag(true)
                    }
                    .pickerStyle(.segmented)
                    .frame(width: 112)
                    .onChange(of: showRawEditor) { _, isRaw in
                        if isRaw { rawMarkdownDraft = state.userMemory.memoryMarkdown }
                    }

                    Button {
                        state.revealMemoriesDir()
                    } label: {
                        Image(systemName: "folder")
                            .font(.system(size: 11.5, weight: .medium))
                    }
                    .buttonStyle(SoteriaIconButtonStyle(size: 26, cornerRadius: 6))
                    .help("Open ~/.soteria/memories/ in Finder")

                    if !state.userMemory.entries.isEmpty {
                        Button {
                            confirmClear = true
                        } label: {
                            Image(systemName: "trash")
                                .font(.system(size: 11.5, weight: .medium))
                        }
                        .buttonStyle(SoteriaIconButtonStyle(size: 26, cornerRadius: 6, tint: SoteriaTheme.vermilion))
                        .help("Clear all memory entries")
                    }
                }

                SettingsCard {
                    if showRawEditor {
                        VStack(alignment: .leading, spacing: 10) {
                            TextEditor(text: $rawMarkdownDraft)
                                .font(.system(size: 11.5, design: .monospaced))
                                .frame(minHeight: 180, maxHeight: 280)
                                .scrollContentBackground(.hidden)

                            HairlineSeparator().padding(.horizontal, -14)

                            HStack {
                                Text("Deduplicates entries & rebuilds digest (≤ 2 KiB).")
                                    .font(.system(size: 11))
                                    .foregroundStyle(SoteriaTheme.textTertiary)
                                Spacer()
                                Button("Save MEMORY.md") {
                                    Task {
                                        await state.saveUserMemoryMarkdown(rawMarkdownDraft)
                                        rawMarkdownDraft = state.userMemory.memoryMarkdown
                                    }
                                }
                                .buttonStyle(SoteriaPrimaryButtonStyle())
                            }
                        }
                        .padding(14)
                    } else {
                        VStack(spacing: 0) {
                            HStack(spacing: 8) {
                                TextField("Add durable fact (e.g. Prefers Rust for CLI tools)", text: $newFact)
                                    .textFieldStyle(.roundedBorder)
                                    .font(.system(size: 12))
                                    .onSubmit { submitNewFact() }

                                Picker("", selection: $newCategory) {
                                    ForEach(categoryOptions, id: \.slug) { item in
                                        Text(item.label).tag(item.slug)
                                    }
                                }
                                .labelsHidden()
                                .frame(width: 122)

                                Button("Add") {
                                    submitNewFact()
                                }
                                .buttonStyle(SoteriaPrimaryButtonStyle())
                                .disabled(newFact.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                            }
                            .padding(.horizontal, 14)
                            .padding(.vertical, 10)

                            if state.userMemory.entries.isEmpty {
                                HairlineSeparator()
                                Text("No saved memory entries yet.")
                                    .font(.system(size: 12))
                                    .foregroundStyle(SoteriaTheme.textTertiary)
                                    .padding(.horizontal, 14)
                                    .frame(height: 38, alignment: .leading)
                            } else {
                                ForEach(state.userMemory.entries) { entry in
                                    HairlineSeparator()
                                    HStack(spacing: 10) {
                                        Circle()
                                            .fill(SoteriaTheme.teal.opacity(0.65))
                                            .frame(width: 5.5, height: 5.5)
                                        Text(entry.fact)
                                            .font(.system(size: 12.5))
                                            .foregroundStyle(SoteriaTheme.textPrimary)
                                            .lineLimit(2)
                                            .textSelection(.enabled)
                                        Spacer(minLength: 8)
                                        Text(entry.date.isEmpty ? entry.categoryHeading : "\(entry.categoryHeading) · \(entry.date)")
                                            .font(.system(size: 10.5, design: .monospaced))
                                            .foregroundStyle(SoteriaTheme.textTertiary)
                                            .lineLimit(1)
                                        Button {
                                            Task {
                                                await state.deleteUserMemory(query: entry.fact)
                                                state.showToast("Updated memory")
                                            }
                                        } label: {
                                            Image(systemName: "trash")
                                                .font(.system(size: 11, weight: .medium))
                                        }
                                        .buttonStyle(SoteriaIconButtonStyle(size: 24, cornerRadius: 6, tint: SoteriaTheme.vermilion))
                                        .help("Delete entry")
                                    }
                                    .padding(.horizontal, 14)
                                    .padding(.vertical, 7)
                                }
                            }
                        }
                    }
                }
            }

            VStack(alignment: .leading, spacing: 6) {
                SettingsGroupTitle("MCP Servers & Plugins")
                SettingsCard {
                    if state.mcpServers.isEmpty && state.plugins.isEmpty {
                        Text("No MCP servers or plugins installed. Configure mcp.json in your config folder or install plugins via CLI.")
                            .font(.system(size: 12))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                            .padding(.horizontal, 14)
                            .frame(height: 42)
                    } else {
                        VStack(spacing: 0) {
                            ForEach(Array(state.mcpServers.enumerated()), id: \.element.id) { idx, server in
                                if idx > 0 { HairlineSeparator() }
                                let connected = server.status.lowercased().contains("connect")
                                HStack(spacing: 10) {
                                    Circle()
                                        .fill(connected ? SoteriaTheme.success : SoteriaTheme.textTertiary.opacity(0.6))
                                        .frame(width: 6, height: 6)
                                    Text(server.name)
                                        .font(.system(size: 12.5, weight: .medium))
                                        .foregroundStyle(SoteriaTheme.textPrimary)
                                    Spacer()
                                    Text("MCP · \(server.toolCount) tool\(server.toolCount == 1 ? "" : "s") · \(server.status)")
                                        .font(.system(size: 11, design: .monospaced))
                                        .foregroundStyle(SoteriaTheme.textTertiary)
                                }
                                .padding(.horizontal, 14)
                                .frame(height: 38)
                            }

                            ForEach(Array(state.plugins.enumerated()), id: \.element.id) { idx, plugin in
                                if !state.mcpServers.isEmpty || idx > 0 { HairlineSeparator() }
                                HStack(spacing: 10) {
                                    Circle()
                                        .fill(plugin.enabled ? SoteriaTheme.success : SoteriaTheme.textTertiary.opacity(0.6))
                                        .frame(width: 6, height: 6)
                                    Text(plugin.name)
                                        .font(.system(size: 12.5, weight: .medium))
                                        .foregroundStyle(SoteriaTheme.textPrimary)
                                        .help(plugin.description)
                                    Spacer()
                                    let ver = plugin.version.isEmpty ? "" : "v\(plugin.version) · "
                                    Text("Plugin · \(ver)\(plugin.enabled ? "On" : "Off")")
                                        .font(.system(size: 11, design: .monospaced))
                                        .foregroundStyle(SoteriaTheme.textTertiary)
                                }
                                .padding(.horizontal, 14)
                                .frame(height: 38)
                            }
                        }
                    }
                }
            }
        }
        .onAppear {
            Task {
                await state.refreshUserMemory()
                rawMarkdownDraft = state.userMemory.memoryMarkdown
            }
        }
        .alert("Clear all persistent user memory?", isPresented: $confirmClear) {
            Button("Clear Memory", role: .destructive) {
                Task {
                    await state.clearUserMemory()
                    rawMarkdownDraft = ""
                    state.showToast("Cleared memory")
                }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("This clears raw_memories.md, MEMORY.md, and memory_summary.md in ~/.soteria/memories/.")
        }
    }

    private func submitNewFact() {
        let trimmed = newFact.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        newFact = ""
        Task {
            let ok = await state.addUserMemory(fact: trimmed, category: newCategory)
            if ok {
                state.showToast("Updated memory")
            }
        }
    }
}

// MARK: - Shared Helpers & Preserved Wrappers

private struct EditorField<Content: View>: View {
    let label: String
    var hint: String?
    @ViewBuilder let content: () -> Content

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(label)
                .font(.system(size: 11.5, weight: .semibold))
                .foregroundStyle(SoteriaTheme.textSecondary)
            content()
            if let hint, !hint.isEmpty {
                Text(hint)
                    .font(.system(size: 10.5))
                    .foregroundStyle(SoteriaTheme.textTertiary)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

struct SettingsCard<Content: View>: View {
    @ViewBuilder let content: () -> Content
    var body: some View {
        content()
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(SoteriaTheme.floating, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: 10, style: .continuous)
                    .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
            )
    }
}

struct SettingsGroupTitle: View {
    let title: String
    init(_ title: String) { self.title = title }
    var body: some View {
        Text(title)
            .font(.system(size: 11, weight: .semibold))
            .foregroundStyle(SoteriaTheme.textTertiary)
            .padding(.horizontal, 2)
    }
}

struct StatusChip: View {
    let text: String
    let color: Color
    let bg: Color
    init(_ text: String, color: Color, bg: Color) {
        self.text = text
        self.color = color
        self.bg = bg
    }
    var body: some View {
        Text(text)
            .font(.system(size: 10, weight: .semibold))
            .foregroundStyle(color)
            .padding(.horizontal, 6.5)
            .padding(.vertical, 2)
            .background(bg, in: Capsule())
    }
}

struct HairlineSeparator: View {
    var body: some View {
        Rectangle()
            .fill(SoteriaTheme.subtleDivider)
            .frame(height: 1)
            .padding(.horizontal, 14)
    }
}

/// Minimal AppKit single-line `NSTextField` wrapper that immediately syncs paste/typing edits
/// on the same frame via `controlTextDidChange` and cleanly replaces any active field editor
/// buffer when `replaceGeneration` increments (preventing stale concatenated text on macOS).
private struct NativeSingleLineTextField: NSViewRepresentable {
    @Binding var text: String
    var placeholder: String
    var isMonospaced: Bool = false
    var replaceGeneration: Int = 0
    var onEdit: ((String) -> Void)? = nil

    func makeCoordinator() -> Coordinator {
        Coordinator(self)
    }

    func makeNSView(context: Context) -> NSTextField {
        let field = NSTextField()
        field.delegate = context.coordinator
        field.isBezeled = true
        field.bezelStyle = .roundedBezel
        field.isBordered = true
        field.isEditable = true
        field.isSelectable = true
        field.usesSingleLineMode = true
        field.lineBreakMode = .byTruncatingTail
        field.focusRingType = .default
        field.placeholderString = placeholder
        field.font = isMonospaced
            ? NSFont.monospacedSystemFont(ofSize: 12.5, weight: .regular)
            : NSFont.systemFont(ofSize: 13, weight: .regular)
        field.cell?.isScrollable = true
        field.cell?.sendsActionOnEndEditing = true
        field.setContentHuggingPriority(.defaultLow, for: .horizontal)
        field.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        field.stringValue = text
        return field
    }

    func updateNSView(_ nsView: NSTextField, context: Context) {
        context.coordinator.parent = self
        if nsView.placeholderString != placeholder {
            nsView.placeholderString = placeholder
        }
        let targetFont = isMonospaced
            ? NSFont.monospacedSystemFont(ofSize: 12.5, weight: .regular)
            : NSFont.systemFont(ofSize: 13, weight: .regular)
        if nsView.font != targetFont {
            nsView.font = targetFont
        }

        let didForceReplace = context.coordinator.lastReplaceGeneration != replaceGeneration
        if didForceReplace {
            context.coordinator.lastReplaceGeneration = replaceGeneration
            if let editor = nsView.currentEditor() as? NSTextView {
                editor.string = text
                let end = (text as NSString).length
                editor.setSelectedRange(NSRange(location: end, length: 0))
            }
            nsView.stringValue = text
            nsView.needsDisplay = true
            return
        }

        if nsView.stringValue != text {
            nsView.stringValue = text
            if let editor = nsView.currentEditor() as? NSTextView, editor.string != text {
                editor.string = text
                let end = (text as NSString).length
                editor.setSelectedRange(NSRange(location: end, length: 0))
            }
            nsView.needsDisplay = true
        }
    }

    final class Coordinator: NSObject, NSTextFieldDelegate {
        var parent: NativeSingleLineTextField
        var lastReplaceGeneration: Int = 0

        init(_ parent: NativeSingleLineTextField) {
            self.parent = parent
            self.lastReplaceGeneration = parent.replaceGeneration
        }

        func controlTextDidChange(_ obj: Notification) {
            guard let field = obj.object as? NSTextField else { return }
            let next = (field.currentEditor() as? NSTextView)?.string ?? field.stringValue
            if field.stringValue != next {
                field.stringValue = next
            }
            if parent.text != next {
                parent.text = next
            }
            parent.onEdit?(next)
            field.needsDisplay = true
        }
    }
}

/// Clean horizontal download progress bar styled with `SoteriaTheme.teal`, falling back
/// to an indeterminate spinner when no percentage has been reported yet.
private struct LocalPullProgressView: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let fraction: Double?
    let label: String?
    var barWidth: CGFloat = 150

    private var cleanLabel: String {
        guard let raw = label?.trimmingCharacters(in: .whitespacesAndNewlines), !raw.isEmpty else {
            return "Downloading weights…"
        }
        let lower = raw.lowercased()
        if lower.hasPrefix("warning:") || lower.contains("unauthenticated requests") {
            return "Downloading weights…"
        }
        return raw
    }

    var body: some View {
        HStack(spacing: 8) {
            if let fraction {
                let clamped = min(max(fraction, 0.0), 1.0)
                ProgressView(value: clamped, total: 1.0)
                    .progressViewStyle(.linear)
                    .tint(SoteriaTheme.teal)
                    .frame(width: barWidth)
                    .animation(SoteriaMotion.resolve(SoteriaMotion.smooth, reduceMotion: reduceMotion), value: clamped)
            } else {
                ProgressView()
                    .controlSize(.small)
            }
            Text(cleanLabel)
                .font(.system(size: 11, design: .monospaced))
                .foregroundStyle(SoteriaTheme.textSecondary)
                .lineLimit(1)
        }
    }
}

private struct AdvancedSettingsSection: View {
    @EnvironmentObject var state: AppState

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            VStack(alignment: .leading, spacing: 6) {
                SettingsGroupTitle("Diagnostics")
                SettingsCard {
                    VStack(spacing: 0) {
                        HStack(spacing: 12) {
                            VStack(alignment: .leading, spacing: 2) {
                                Text("System Diagnostics")
                                    .font(.system(size: 13, weight: .medium))
                                    .foregroundStyle(SoteriaTheme.textPrimary)
                                Text("Copies version, permissions, active model, workspace, and MCP status.")
                                    .font(.system(size: 11.5))
                                    .foregroundStyle(SoteriaTheme.textSecondary)
                            }
                            Spacer()
                            Button {
                                Task {
                                    await state.refreshRuntimeInspection()
                                    state.copyDiagnosticsReport()
                                }
                            } label: {
                                Label("Copy Diagnostics", systemImage: "doc.on.doc")
                            }
                            .buttonStyle(SoteriaSecondaryButtonStyle())
                        }
                        .padding(14)

                        HairlineSeparator()

                        HStack(spacing: 12) {
                            VStack(alignment: .leading, spacing: 2) {
                                Text("Configuration Directory")
                                    .font(.system(size: 13, weight: .medium))
                                    .foregroundStyle(SoteriaTheme.textPrimary)
                                Text("~/.soteria")
                                    .font(.system(size: 11.5, design: .monospaced))
                                    .foregroundStyle(SoteriaTheme.textTertiary)
                            }
                            Spacer()
                            Button("Reveal in Finder") {
                                let url = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent(".soteria")
                                NSWorkspace.shared.activateFileViewerSelecting([url])
                            }
                            .buttonStyle(SoteriaSecondaryButtonStyle())
                        }
                        .padding(14)
                    }
                }
            }

            if let snap = state.runtimeInspection {
                VStack(alignment: .leading, spacing: 6) {
                    SettingsGroupTitle("Runtime Snapshot")
                    SettingsCard {
                        VStack(alignment: .leading, spacing: 0) {
                            ForEach(Array(snap.technicalDetails.enumerated()), id: \.element.id) { idx, row in
                                if idx > 0 { HairlineSeparator() }
                                HStack {
                                    Text(row.label)
                                        .font(.system(size: 12.5))
                                        .foregroundStyle(SoteriaTheme.textSecondary)
                                    Spacer()
                                    Text(row.value)
                                        .font(.system(size: 12, design: .monospaced))
                                        .foregroundStyle(SoteriaTheme.textPrimary)
                                        .lineLimit(1)
                                        .truncationMode(.middle)
                                }
                                .padding(.horizontal, 14)
                                .frame(height: 36)
                            }
                        }
                    }
                }
            }
        }
        .task {
            await state.refreshRuntimeInspection()
        }
    }
}

private struct ThemePresetSwatchCard: View {
    @Environment(\.colorScheme) private var colorScheme
    let preset: SoteriaThemePreset
    let isSelected: Bool
    let action: () -> Void
    @State private var hovering = false

    var body: some View {
        let p = preset.palette(isDark: colorScheme == .dark)
        Button(action: action) {
            VStack(alignment: .leading, spacing: 8) {
                // Live mini-window swatch preview
                HStack(spacing: 0) {
                    Rectangle()
                        .fill(Color(hex: p.sidebarHex))
                        .frame(width: 24)
                    ZStack(alignment: .bottomTrailing) {
                        Color(hex: p.canvasHex)
                        VStack(alignment: .leading, spacing: 4) {
                            RoundedRectangle(cornerRadius: 2)
                                .fill(Color(hex: p.textPrimaryHex).opacity(0.65))
                                .frame(width: 44, height: 3)
                            RoundedRectangle(cornerRadius: 2)
                                .fill(Color(hex: p.textSecondaryHex).opacity(0.45))
                                .frame(width: 62, height: 2.5)
                            Spacer()
                            RoundedRectangle(cornerRadius: 4)
                                .fill(Color(hex: p.composerBgHex))
                                .frame(height: 11)
                                .overlay(
                                    RoundedRectangle(cornerRadius: 4)
                                        .strokeBorder(Color(hex: p.hairlineHex, alpha: p.hairlineAlpha), lineWidth: 0.5)
                                )
                        }
                        .padding(6)
                        Circle()
                            .fill(Color(hex: p.accentHex))
                            .frame(width: 7, height: 7)
                            .padding(.trailing, 8.5)
                            .padding(.bottom, 8)
                    }
                }
                .frame(height: 48)
                .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 7, style: .continuous)
                        .strokeBorder(Color(hex: p.hairlineHex, alpha: max(p.hairlineAlpha, 0.12)), lineWidth: 1)
                )

                HStack(spacing: 5) {
                    Circle()
                        .fill(Color(hex: p.accentHex))
                        .frame(width: 7, height: 7)
                    Text(preset.rawValue)
                        .font(.system(size: 11.5, weight: isSelected ? .semibold : .medium))
                        .foregroundStyle(SoteriaTheme.textPrimary)
                        .lineLimit(1)
                    Spacer(minLength: 0)
                    if isSelected {
                        Image(systemName: "checkmark.circle.fill")
                            .font(.system(size: 11))
                            .foregroundStyle(SoteriaTheme.accent)
                    }
                }

                Text(preset.subtitle)
                    .font(.system(size: 10))
                    .foregroundStyle(SoteriaTheme.textTertiary)
                    .lineLimit(1)
            }
            .padding(9)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(
                isSelected ? SoteriaTheme.accentSoft.opacity(0.65) : (hovering ? SoteriaTheme.surfaceHover : SoteriaTheme.canvas),
                in: RoundedRectangle(cornerRadius: 10, style: .continuous)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 10, style: .continuous)
                    .strokeBorder(
                        isSelected ? SoteriaTheme.accent.opacity(0.65) : SoteriaTheme.hairline,
                        lineWidth: isSelected ? 1.5 : 1
                    )
            )
        }
        .buttonStyle(.plain)
        .onHover { hovering = $0 }
        .animation(SoteriaMotion.snappy, value: hovering)
        .animation(SoteriaMotion.snappy, value: isSelected)
    }
}
