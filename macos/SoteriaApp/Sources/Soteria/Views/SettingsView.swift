import AppKit
import Speech
import SwiftUI

public enum SettingsTab: String, CaseIterable, Identifiable {
    case general = "General"
    case accounts = "Providers"
    case computerUse = "Computer Use"
    case memory = "Memory"
    case usage = "Usage"
    case appsPrivacy = "Apps & Privacy"
    case plugins = "Plugins & MCP"
    case shortcuts = "Shortcuts"

    public var id: String { rawValue }

    var icon: String {
        switch self {
        case .general: return "slider.horizontal.3"
        case .accounts: return "key.horizontal"
        case .computerUse: return "cursorarrow.motionlines"
        case .memory: return "brain.head.profile"
        case .usage: return "chart.bar.xaxis"
        case .appsPrivacy: return "lock.shield"
        case .plugins: return "puzzlepiece.extension"
        case .shortcuts: return "command"
        }
    }

    var subtitle: String {
        switch self {
        case .general:
            return "Theme, composer shortcuts, and floating background pointer preferences."
        case .accounts:
            return "Connect AI providers and manage macOS Keychain API credentials."
        case .computerUse:
            return "Wingman live second-cursor & voice coworker, privacy shield, shortcuts, and optional vision routing."
        case .memory:
            return "Persistent ~/.soteria/memories/ profile, active digest, and background distillation."
        case .usage:
            return "Token consumption, request volume, and model activity across projects."
        case .appsPrivacy:
            return "macOS privacy permissions and open application windows available for control."
        case .plugins:
            return "Connected Model Context Protocol (MCP) tool servers and installed plugins."
        case .shortcuts:
            return "Keyboard shortcuts and unified app bundle version details."
        }
    }
}

struct SettingsView: View {
    @EnvironmentObject var state: AppState
    @Environment(\.dismiss) private var dismiss
    @State private var selectedTab: SettingsTab = .general

    var body: some View {
        HStack(spacing: 0) {
            // Left navigation rail (spacious macOS two-pane layout)
            VStack(alignment: .leading, spacing: 5) {
                Text("Settings")
                    .font(.system(size: 17, weight: .semibold))
                    .foregroundStyle(SoteriaTheme.textPrimary)
                    .padding(.horizontal, 14)
                    .padding(.top, 22)
                    .padding(.bottom, 12)

                ForEach(SettingsTab.allCases) { tab in
                    Button {
                        withAnimation(SoteriaTheme.motionTactile) {
                            selectedTab = tab
                        }
                    } label: {
                        HStack(spacing: 10) {
                            Image(systemName: tab.icon)
                                .font(.system(size: 13, weight: .medium))
                                .foregroundStyle(selectedTab == tab ? SoteriaTheme.teal : SoteriaTheme.textSecondary)
                                .frame(width: 20)
                            Text(tab.rawValue)
                                .font(.system(size: 13.5, weight: selectedTab == tab ? .semibold : .medium))
                                .foregroundStyle(selectedTab == tab ? SoteriaTheme.textPrimary : SoteriaTheme.textSecondary)
                            Spacer()
                        }
                        .padding(.horizontal, 12)
                        .padding(.vertical, 8.5)
                        .background(
                            selectedTab == tab ? SoteriaTheme.selectedWash : Color.clear,
                            in: RoundedRectangle(cornerRadius: 9, style: .continuous)
                        )
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }

                Spacer()

                Rectangle()
                    .fill(SoteriaTheme.hairlineBorder)
                    .frame(height: 1)
                    .padding(.horizontal, 10)

                Button {
                    state.revealConfigDir()
                } label: {
                    HStack(spacing: 8) {
                        Image(systemName: "folder")
                            .font(.system(size: 12))
                        Text("Open config folder")
                            .font(.system(size: 12.5, weight: .medium))
                    }
                    .foregroundStyle(SoteriaTheme.textSecondary)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 8)
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                .buttonStyle(.plain)
                .soteriaInteractiveHover(cornerRadius: 8)
                .padding(.bottom, 14)
            }
            .padding(.horizontal, 12)
            .frame(width: 232)
            .background(SoteriaTheme.sidebar.opacity(0.8))

            Rectangle()
                .fill(SoteriaTheme.hairlineBorder)
                .frame(width: 1)

            // Right content pane
            VStack(alignment: .leading, spacing: 0) {
                HStack(alignment: .center, spacing: 16) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(selectedTab.rawValue)
                            .font(.system(size: 17, weight: .semibold))
                            .foregroundStyle(SoteriaTheme.textPrimary)
                        Text(selectedTab.subtitle)
                            .font(.system(size: 12))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                            .lineLimit(1)
                    }
                    Spacer()
                    Button {
                        dismiss()
                    } label: {
                        Image(systemName: "xmark")
                            .font(.system(size: 11.5, weight: .semibold))
                    }
                    .buttonStyle(SoteriaIconButtonStyle(size: 28, cornerRadius: 8))
                    .keyboardShortcut(.cancelAction)
                    .help("Close Settings (Esc)")
                }
                .padding(.horizontal, 32)
                .frame(height: 64)

                Rectangle()
                    .fill(SoteriaTheme.hairlineBorder)
                    .frame(height: 1)

                ScrollView(.vertical, showsIndicators: true) {
                    VStack(alignment: .leading, spacing: 22) {
                        switch selectedTab {
                        case .general:
                            GeneralSettingsSection()
                        case .accounts:
                            ProvidersSettingsSection()
                        case .computerUse:
                            ComputerUseSettingsSection { nextTab in
                                withAnimation(SoteriaTheme.motionTactile) {
                                    selectedTab = nextTab
                                }
                            }
                        case .memory:
                            MemorySettingsSection()
                        case .usage:
                            UsageSettingsSection()
                        case .appsPrivacy:
                            AppsPrivacySection()
                        case .plugins:
                            PluginsSettingsSection()
                        case .shortcuts:
                            ShortcutsSettingsSection()
                        }
                    }
                    .padding(.horizontal, 32)
                    .padding(.vertical, 26)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(SoteriaTheme.canvas)
        }
        .frame(minWidth: 980, idealWidth: 1040, maxWidth: 1120, minHeight: 680, idealHeight: 730, maxHeight: 820)
        .onAppear {
            selectedTab = state.settingsInitialTab
            state.privacy.startPolling()
            Task {
                await state.refreshSettings()
                await state.refreshComputerUse()
                await state.refreshUserMemory()
                await state.refreshApps()
            }
        }
        .onChange(of: state.settingsInitialTab) { _, next in
            selectedTab = next
        }
        .onDisappear {
            state.privacy.stopPolling()
        }
    }
}

private struct GeneralSettingsSection: View {
    @EnvironmentObject var state: AppState
    @State private var confirmFreshStart: Bool = false

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            SettingsGroupTitle("Appearance")
            SettingsCard {
                HStack {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Theme")
                            .font(.system(size: 13.5, weight: .medium))
                            .foregroundStyle(SoteriaTheme.textPrimary)
                        Text("Matches system appearance or locks Daylight Ceramic / Warm Basalt.")
                            .font(.system(size: 11.5))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                    }
                    Spacer()
                    Picker("", selection: $state.appearance) {
                        ForEach(SoteriaAppearance.allCases) { mode in
                            Text(mode.rawValue).tag(mode)
                        }
                    }
                    .pickerStyle(.segmented)
                    .frame(width: 280)
                }
                .padding(14)
            }

            SettingsGroupTitle("Composer & Behavior")
            SettingsCard {
                VStack(spacing: 0) {
                    HStack {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Send message shortcut")
                                .font(.system(size: 13.5, weight: .medium))
                                .foregroundStyle(SoteriaTheme.textPrimary)
                            Text(state.sendOnCommandEnter ? "Return inserts a newline; ⌘Return sends." : "Return sends; Shift+Return inserts a newline.")
                                .font(.system(size: 11.5))
                                .foregroundStyle(SoteriaTheme.textTertiary)
                        }
                        Spacer()
                        Toggle("Use ⌘Return to send", isOn: $state.sendOnCommandEnter)
                            .labelsHidden()
                            .toggleStyle(.switch)
                            .tint(SoteriaTheme.teal)
                    }
                    .padding(14)

                    HairlineSeparator()

                    HStack {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Default app control mode")
                                .font(.system(size: 13.5, weight: .medium))
                                .foregroundStyle(SoteriaTheme.textPrimary)
                            Text("Background keeps your mouse and active window untouched.")
                                .font(.system(size: 11.5))
                                .foregroundStyle(SoteriaTheme.textTertiary)
                        }
                        Spacer()
                        Picker("", selection: $state.defaultPreferBackground) {
                            Text("Background").tag(true)
                            Text("Drive").tag(false)
                        }
                        .pickerStyle(.segmented)
                        .frame(width: 176)
                    }
                    .padding(14)
                }
            }

            SettingsGroupTitle("Background Pointer")
            SettingsCard {
                HStack {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Floating cursor overlay")
                            .font(.system(size: 13.5, weight: .medium))
                            .foregroundStyle(SoteriaTheme.textPrimary)
                        Text("Shows where Soteria points inside a target app. Press Esc twice anytime to stop.")
                            .font(.system(size: 11.5))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                    }
                    Spacer()
                    Button("Preview") {
                        state.overlay.runCursorShowcaseOnMainWindow()
                    }
                    .buttonStyle(SoteriaSecondaryButtonStyle())
                }
                .padding(14)
            }

            SettingsGroupTitle("Fresh Start")
            SettingsCard {
                HStack(spacing: 12) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Reset History & Onboarding")
                            .font(.system(size: 13.5, weight: .medium))
                            .foregroundStyle(SoteriaTheme.textPrimary)
                        Text("Clears old chat sessions and replays onboarding. API keys and connected providers are preserved.")
                            .font(.system(size: 11.5))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                    }
                    Spacer()
                    Button("Reset…") {
                        confirmFreshStart = true
                    }
                    .buttonStyle(SoteriaSecondaryButtonStyle())
                }
                .padding(14)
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
}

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

private struct ProvidersSettingsSection: View {
    @EnvironmentObject var state: AppState
    @State private var editorTarget: ProviderEditorTarget?
    @State private var deleteCandidate: ProviderAccountItem?
    @State private var testingProfileID: String?
    @State private var profileTestStatus: [String: (ok: Bool, text: String)] = [:]

    private let quickPresets: [ProviderQuickPreset] = ProviderQuickPresets.all

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Connected APIs & Endpoints")
                        .font(.system(size: 13.5, weight: .semibold))
                        .foregroundStyle(SoteriaTheme.textPrimary)
                    Text("API keys are stored directly in macOS Keychain — never plaintext in SQLite.")
                        .font(.system(size: 11.5))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                }
                Spacer()
                Button {
                    openNewEditor(name: "", routeID: "custom", endpoint: "", model: "")
                } label: {
                    HStack(spacing: 5) {
                        Image(systemName: "plus")
                            .font(.system(size: 11, weight: .semibold))
                        Text("Add Provider")
                    }
                }
                .buttonStyle(SoteriaPrimaryButtonStyle())
            }

            // Quick add preset strip
            VStack(alignment: .leading, spacing: 8) {
                SettingsGroupTitle("Quick add")
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 150), spacing: 8)], spacing: 8) {
                    ForEach(quickPresets, id: \.label) { preset in
                        Button {
                            editorTarget = preset.makeEditorTarget()
                        } label: {
                            HStack(spacing: 8) {
                                ProviderLogoView(identifier: preset.routeID, size: 14, tint: SoteriaTheme.textPrimary)
                                Text(preset.label)
                                    .font(.system(size: 12, weight: .medium))
                                    .foregroundStyle(SoteriaTheme.textPrimary)
                                    .lineLimit(1)
                                Spacer(minLength: 4)
                                Image(systemName: "plus")
                                    .font(.system(size: 10.5, weight: .semibold))
                                    .foregroundStyle(SoteriaTheme.textTertiary)
                            }
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, 8)
                            .padding(.horizontal, 10)
                            .background(SoteriaTheme.floating, in: RoundedRectangle(cornerRadius: 9, style: .continuous))
                            .overlay(
                                RoundedRectangle(cornerRadius: 9, style: .continuous)
                                    .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
                            )
                        }
                        .buttonStyle(.plain)
                        .soteriaInteractiveHover(cornerRadius: 9)
                    }
                }
            }

            // Saved profiles
            SettingsGroupTitle("Saved providers")
            SettingsCard {
                if state.profiles.isEmpty {
                    VStack(alignment: .leading, spacing: 6) {
                        Text("No providers configured")
                            .font(.system(size: 13.5, weight: .medium))
                            .foregroundStyle(SoteriaTheme.textPrimary)
                        Text("Pick a preset above or paste any OpenAI-compatible API endpoint to connect.")
                            .font(.system(size: 12))
                            .foregroundStyle(SoteriaTheme.textSecondary)
                    }
                    .padding(16)
                    .frame(maxWidth: .infinity, alignment: .leading)
                } else {
                    VStack(spacing: 0) {
                        ForEach(Array(state.profiles.enumerated()), id: \.element.id) { idx, p in
                            if idx > 0 { HairlineSeparator() }
                            VStack(alignment: .leading, spacing: 8) {
                                HStack(alignment: .center, spacing: 10) {
                                    ProviderLogoView(
                                        identifier: "\(p.provider) \(p.name) \(p.endpoint)",
                                        size: 16,
                                        tint: SoteriaTheme.textPrimary
                                    )
                                    .frame(width: 28, height: 28)
                                    .background(SoteriaTheme.well, in: RoundedRectangle(cornerRadius: 7, style: .continuous))

                                    VStack(alignment: .leading, spacing: 2) {
                                        HStack(spacing: 7) {
                                            Text(p.name)
                                                .font(.system(size: 13.5, weight: .semibold))
                                                .foregroundStyle(SoteriaTheme.textPrimary)
                                            if p.active {
                                                StatusChip("Active", color: SoteriaTheme.teal, bg: SoteriaTheme.tealWash)
                                            }
                                            StatusChip(
                                                p.hasKey ? "Keychain" : (p.credentialMode == "environment" ? "Env" : "No key"),
                                                color: SoteriaTheme.textSecondary,
                                                bg: SoteriaTheme.chipFill
                                            )
                                        }
                                        Text("\(p.model) · \(URL(string: p.endpoint)?.host ?? p.endpoint)")
                                            .font(.system(size: 11.5, design: .monospaced))
                                            .foregroundStyle(SoteriaTheme.textTertiary)
                                            .lineLimit(1)
                                            .truncationMode(.middle)
                                    }

                                    Spacer()

                                    if !p.active {
                                        Button("Use") {
                                            Task {
                                                await state.selectProfile(p.id)
                                                state.showToast("Switched to \(p.name)")
                                            }
                                        }
                                        .buttonStyle(SoteriaSecondaryButtonStyle())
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
                                    .buttonStyle(SoteriaIconButtonStyle(size: 28, cornerRadius: 7, filled: true))
                                    .help("Test connection & list models")
                                    .disabled(testingProfileID != nil)

                                    Button {
                                        editorTarget = ProviderEditorTarget(
                                            existing: p,
                                            initialName: p.name,
                                            initialRouteID: p.provider,
                                            initialEndpoint: p.endpoint,
                                            initialModel: p.model
                                        )
                                    } label: {
                                        Image(systemName: "pencil")
                                            .font(.system(size: 11.5, weight: .medium))
                                    }
                                    .buttonStyle(SoteriaIconButtonStyle(size: 28, cornerRadius: 7, filled: true))
                                    .help("Edit provider")

                                    Button {
                                        deleteCandidate = p
                                    } label: {
                                        Image(systemName: "trash")
                                            .font(.system(size: 11.5, weight: .medium))
                                    }
                                    .buttonStyle(SoteriaIconButtonStyle(size: 28, cornerRadius: 7, tint: SoteriaTheme.vermilion, filled: true))
                                    .help("Delete provider")
                                }

                                if let status = profileTestStatus[p.id] {
                                    HStack(spacing: 5) {
                                        Image(systemName: status.ok ? "checkmark.circle.fill" : "exclamationmark.triangle.fill")
                                            .font(.system(size: 11))
                                        Text(status.text)
                                            .font(.system(size: 11.5))
                                            .lineLimit(2)
                                    }
                                    .foregroundStyle(status.ok ? SoteriaTheme.success : SoteriaTheme.vermilion)
                                }
                            }
                            .padding(.horizontal, 14)
                            .padding(.vertical, 11)
                        }
                    }
                }
            }
        }
        .sheet(item: $editorTarget) { target in
            ProviderEditorSheet(target: target)
                .environmentObject(state)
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

    private func openNewEditor(name: String, routeID: String, endpoint: String, model: String) {
        editorTarget = ProviderEditorTarget(
            existing: nil,
            initialName: name,
            initialRouteID: routeID,
            initialEndpoint: endpoint,
            initialModel: model
        )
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
            profileTestStatus[profile.id] = (true, "Connected · \(models.count) models returned")
        case .failure(let err):
            profileTestStatus[profile.id] = (false, err.message)
        }
    }
}

struct ProviderEditorSheet: View {
    @EnvironmentObject var state: AppState
    @Environment(\.dismiss) private var dismiss

    let existing: ProviderAccountItem?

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

    init(target: ProviderEditorTarget) {
        self.existing = target.existing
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
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text(existing == nil ? "Add Provider" : "Edit \(existing!.name)")
                    .font(.system(size: 16, weight: .semibold))
                    .foregroundStyle(SoteriaTheme.textPrimary)
                Spacer()
                Button {
                    dismiss()
                } label: {
                    Image(systemName: "xmark")
                        .font(.system(size: 11, weight: .semibold))
                }
                .buttonStyle(SoteriaIconButtonStyle(size: 26, cornerRadius: 7))
            }
            .padding(.horizontal, 20)
            .frame(height: 50)

            Rectangle()
                .fill(SoteriaTheme.hairlineBorder)
                .frame(height: 1)

            ScrollView(.vertical, showsIndicators: false) {
                VStack(alignment: .leading, spacing: 14) {
                    // API Endpoint (auto-detects provider type & name!)
                    EditorField(label: "API Endpoint", hint: "Paste any OpenAI-compatible, Anthropic, Gemini, or local URL — auto-fills name & type.") {
                        TextField("https://api.openai.com/v1", text: $endpoint)
                            .textFieldStyle(.plain)
                            .font(.system(size: 12.5, design: .monospaced))
                            .padding(.horizontal, 10)
                            .padding(.vertical, 8)
                            .background(SoteriaTheme.floating, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                            .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1))
                            .onChange(of: endpoint) { _, newValue in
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
                    }

                    HStack(spacing: 12) {
                        EditorField(label: "Provider Name") {
                            TextField("e.g. NVIDIA NIM", text: $name)
                                .textFieldStyle(.plain)
                                .font(.system(size: 13))
                                .padding(.horizontal, 10)
                                .padding(.vertical, 8)
                                .background(SoteriaTheme.floating, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                                .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1))
                                .onChange(of: name) { _, _ in
                                    if existing == nil && !name.isEmpty {
                                        // Only flip manual flag if user differs from inferred name
                                        let inferred = AppState.inferProviderFromEndpoint(endpoint)?.name
                                        if name != inferred { nameEditedManually = true }
                                    }
                                }
                        }

                        EditorField(label: "Protocol / Route") {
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
                                let endpointMatchesOld = endpoint.trimmingCharacters(in: .whitespaces).isEmpty
                                    || endpoint == oldPreset?.endpoint
                                if endpointMatchesOld && !targetEndpoint.isEmpty {
                                    endpoint = targetEndpoint
                                }
                                let modelMatchesOld = model.trimmingCharacters(in: .whitespaces).isEmpty
                                    || model == oldPreset?.model
                                if modelMatchesOld && !targetModel.isEmpty {
                                    model = targetModel
                                }
                                if !nameEditedManually || name.trimmingCharacters(in: .whitespaces).isEmpty || name == oldPreset?.label {
                                    if !targetName.isEmpty {
                                        name = targetName
                                    }
                                }
                            }
                        }
                        .frame(width: 170)
                    }

                    EditorField(label: "Default Model ID", hint: "Test connection below to browse and pick models returned by the endpoint.") {
                        HStack(spacing: 8) {
                            TextField("e.g. gpt-4o or deepseek-ai/deepseek-v4.1-flash", text: $model)
                                .textFieldStyle(.plain)
                                .font(.system(size: 12.5, design: .monospaced))
                                .padding(.horizontal, 10)
                                .padding(.vertical, 8)
                                .background(SoteriaTheme.floating, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                                .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1))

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

                    Toggle("Read API key from shell environment variable instead of Keychain", isOn: $useEnv)
                        .font(.system(size: 12))
                        .foregroundStyle(SoteriaTheme.textSecondary)
                        .tint(SoteriaTheme.teal)

                    if !useEnv {
                        EditorField(
                            label: "API Key",
                            hint: existing?.hasKey == true
                                ? "Stored in macOS Keychain. Leave blank to keep existing key."
                                : "Stored securely in macOS Keychain. Leave blank for keyless local servers (Ollama, LM Studio)."
                        ) {
                            SecureField(existing?.hasKey == true ? "•••••••• (unchanged)" : "sk-...", text: $apiKey)
                                .textFieldStyle(.plain)
                                .font(.system(size: 12.5, design: .monospaced))
                                .padding(.horizontal, 10)
                                .padding(.vertical, 8)
                                .background(SoteriaTheme.floating, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                                .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1))
                        }
                    }

                    if let testResult {
                        HStack(spacing: 6) {
                            Image(systemName: testResult.ok ? "checkmark.circle.fill" : "exclamationmark.triangle.fill")
                                .font(.system(size: 12))
                            Text(testResult.text)
                                .font(.system(size: 12))
                                .textSelection(.enabled)
                        }
                        .foregroundStyle(testResult.ok ? SoteriaTheme.success : SoteriaTheme.vermilion)
                        .padding(10)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(
                            (testResult.ok ? SoteriaTheme.successWash : SoteriaTheme.vermilionWash),
                            in: RoundedRectangle(cornerRadius: 8, style: .continuous)
                        )
                    }

                    if let saveError {
                        Text(saveError)
                            .font(.system(size: 12))
                            .foregroundStyle(SoteriaTheme.vermilion)
                            .textSelection(.enabled)
                    }
                }
                .padding(20)
            }

            Rectangle()
                .fill(SoteriaTheme.hairlineBorder)
                .frame(height: 1)

            HStack(spacing: 10) {
                Button {
                    Task { await runTest() }
                } label: {
                    HStack(spacing: 6) {
                        if isTesting {
                            ProgressView().controlSize(.mini)
                        } else {
                            Image(systemName: "bolt")
                                .font(.system(size: 11))
                        }
                        Text(isTesting ? "Testing..." : "Test & Fetch Models")
                    }
                }
                .buttonStyle(SoteriaSecondaryButtonStyle())
                .disabled(endpoint.trimmingCharacters(in: .whitespaces).isEmpty || isTesting)

                Spacer()

                Button("Cancel") { dismiss() }
                    .buttonStyle(SoteriaSecondaryButtonStyle())

                Button(isSaving ? "Saving..." : (existing == nil ? "Save Provider" : "Save Changes")) {
                    Task { await runSave() }
                }
                .buttonStyle(SoteriaPrimaryButtonStyle())
                .disabled(!canSave)
            }
            .padding(.horizontal, 24)
            .padding(.vertical, 14)
            .background(SoteriaTheme.sidebar.opacity(0.6))
        }
        .frame(width: 580, height: 540)
        .background(SoteriaTheme.canvas)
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
            testResult = (true, "Connected — fetched \(models.count) model\(models.count == 1 ? "" : "s").")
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
            dismiss()
        case .failure(let err):
            saveError = err.message
        }
    }
}

private struct EditorField<Content: View>: View {
    let label: String
    var hint: String?
    @ViewBuilder let content: () -> Content

    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            Text(label)
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(SoteriaTheme.textPrimary)
            content()
            if let hint, !hint.isEmpty {
                Text(hint)
                    .font(.system(size: 11))
                    .foregroundStyle(SoteriaTheme.textTertiary)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

private struct AppsPrivacySection: View {
    @EnvironmentObject var state: AppState

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            SettingsGroupTitle("macOS Permissions")
            SettingsCard {
                VStack(spacing: 0) {
                    PermissionRow(
                        title: "Screen Recording",
                        detail: "Needed to inspect or capture target app windows.",
                        allowed: state.privacy.screenRecordingGranted,
                        onEnable: { state.privacy.requestScreenRecording() }
                    )
                    HairlineSeparator()
                    PermissionRow(
                        title: "Accessibility",
                        detail: "Needed for background AX clicks and text input. If toggled on in System Settings but still showing off, click Reset & Re-ask to clear a stale build signature.",
                        allowed: state.privacy.accessibilityGranted,
                        onEnable: { state.privacy.requestAccessibility() },
                        secondaryLabel: "Reset & Re-ask",
                        onSecondary: { state.privacy.resetAndRequestAccessibility() }
                    )
                    HairlineSeparator()
                    PermissionRow(
                        title: "Microphone",
                        detail: "Used only when you click the mic button for voice input.",
                        allowed: state.privacy.microphoneStatus == .authorized,
                        onEnable: { state.privacy.requestMicrophone() }
                    )
                    HairlineSeparator()
                    PermissionRow(
                        title: "Speech Recognition",
                        detail: "Converts voice dictation locally into composer text.",
                        allowed: state.privacy.speechRecognitionStatus == .authorized,
                        onEnable: {
                            state.privacy.requestSpeechRecognition()
                        }
                    )
                }
            }

            HStack {
                SettingsGroupTitle("Open Windows")
                Spacer()
                Button("Refresh") {
                    Task { await state.refreshApps() }
                }
                .buttonStyle(SoteriaSecondaryButtonStyle())
            }

            SettingsCard {
                if state.runningApps.isEmpty {
                    Text(
                        state.privacy.screenRecordingGranted
                            ? "No external windows detected right now. Open an app like Safari or Brave, then click Refresh."
                            : "Turn on Screen Recording above to list and select app windows."
                    )
                    .font(.system(size: 12.5))
                    .foregroundStyle(SoteriaTheme.textSecondary)
                    .padding(14)
                    .frame(maxWidth: .infinity, alignment: .leading)
                } else {
                    VStack(spacing: 0) {
                        ForEach(Array(state.runningApps.enumerated()), id: \.element.id) { idx, app in
                            if idx > 0 { HairlineSeparator() }
                            HStack {
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(app.name)
                                        .font(.system(size: 13.5, weight: .medium))
                                        .foregroundStyle(SoteriaTheme.textPrimary)
                                    Text(app.bundleID)
                                        .font(.system(size: 11, design: .monospaced))
                                        .foregroundStyle(SoteriaTheme.textTertiary)
                                }
                                Spacer()
                                Toggle("", isOn: Binding(
                                    get: { state.selectedTargetApp?.bundleID == app.bundleID },
                                    set: { enabled in
                                        state.selectedTargetApp = enabled ? app : nil
                                    }
                                ))
                                .labelsHidden()
                                .tint(SoteriaTheme.teal)
                            }
                            .padding(.horizontal, 14)
                            .padding(.vertical, 10)
                        }
                    }
                }
            }
        }
    }
}

private struct PluginsSettingsSection: View {
    @EnvironmentObject var state: AppState

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack {
                SettingsGroupTitle("MCP Servers")
                Spacer()
                Button("Open config folder") {
                    state.revealConfigDir()
                }
                .buttonStyle(SoteriaSecondaryButtonStyle())
            }

            SettingsCard {
                if state.mcpServers.isEmpty {
                    Text("No MCP servers configured. Add entries to mcp.json inside your config folder.")
                        .font(.system(size: 12.5))
                        .foregroundStyle(SoteriaTheme.textSecondary)
                        .padding(14)
                        .frame(maxWidth: .infinity, alignment: .leading)
                } else {
                    VStack(spacing: 0) {
                        ForEach(Array(state.mcpServers.enumerated()), id: \.element.id) { idx, server in
                            if idx > 0 { HairlineSeparator() }
                            HStack {
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(server.name)
                                        .font(.system(size: 13.5, weight: .medium))
                                        .foregroundStyle(SoteriaTheme.textPrimary)
                                    Text("\(server.toolCount) tool\(server.toolCount == 1 ? "" : "s")")
                                        .font(.system(size: 11.5))
                                        .foregroundStyle(SoteriaTheme.textTertiary)
                                }
                                Spacer()
                                let connected = server.status.lowercased().contains("connect")
                                StatusChip(
                                    server.status,
                                    color: connected ? SoteriaTheme.success : SoteriaTheme.textSecondary,
                                    bg: connected ? SoteriaTheme.successWash : SoteriaTheme.chipFill
                                )
                            }
                            .padding(.horizontal, 14)
                            .padding(.vertical, 11)
                        }
                    }
                }
            }

            SettingsGroupTitle("Plugins")
            SettingsCard {
                if state.plugins.isEmpty {
                    Text("No plugins installed. Plugins installed through soteria CLI appear here automatically.")
                        .font(.system(size: 12.5))
                        .foregroundStyle(SoteriaTheme.textSecondary)
                        .padding(14)
                        .frame(maxWidth: .infinity, alignment: .leading)
                } else {
                    VStack(spacing: 0) {
                        ForEach(Array(state.plugins.enumerated()), id: \.element.id) { idx, plugin in
                            if idx > 0 { HairlineSeparator() }
                            HStack {
                                VStack(alignment: .leading, spacing: 2) {
                                    HStack(spacing: 6) {
                                        Text(plugin.name)
                                            .font(.system(size: 13.5, weight: .medium))
                                            .foregroundStyle(SoteriaTheme.textPrimary)
                                        if !plugin.version.isEmpty {
                                            Text("v\(plugin.version)")
                                                .font(.system(size: 10.5, design: .monospaced))
                                                .foregroundStyle(SoteriaTheme.textTertiary)
                                        }
                                    }
                                    if !plugin.description.isEmpty {
                                        Text(plugin.description)
                                            .font(.system(size: 12))
                                            .foregroundStyle(SoteriaTheme.textSecondary)
                                            .lineLimit(2)
                                    }
                                }
                                Spacer()
                                StatusChip(
                                    plugin.enabled ? "On" : "Off",
                                    color: plugin.enabled ? SoteriaTheme.success : SoteriaTheme.textTertiary,
                                    bg: plugin.enabled ? SoteriaTheme.successWash : SoteriaTheme.chipFill
                                )
                            }
                            .padding(.horizontal, 14)
                            .padding(.vertical, 11)
                        }
                    }
                }
            }
        }
    }
}

private struct ShortcutsSettingsSection: View {
    private let rows: [(label: String, keys: String)] = [
        ("Toggle Wingman coworker HUD", "⌃Space"),
        ("New project chat", "⌘N"),
        ("New quick chat", "⌘⇧N"),
        ("Toggle sidebar", "⌘\\"),
        ("Toggle Code changes", "⌘⇧D"),
        ("Runtime status", "⌘⇧I"),
        ("Command palette", "⌘K"),
        ("Open Settings", "⌘,"),
        ("Stop active turn", "⌘."),
        ("Emergency stop pointer", "Esc × 2"),
    ]

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            SettingsGroupTitle("Keyboard Shortcuts")
            SettingsCard {
                VStack(spacing: 0) {
                    ForEach(Array(rows.enumerated()), id: \.offset) { idx, row in
                        if idx > 0 { HairlineSeparator() }
                        HStack {
                            Text(row.label)
                                .font(.system(size: 13))
                                .foregroundStyle(SoteriaTheme.textPrimary)
                            Spacer()
                            Text(row.keys)
                                .font(.system(size: 11.5, weight: .medium, design: .monospaced))
                                .foregroundStyle(SoteriaTheme.textSecondary)
                                .padding(.horizontal, 8)
                                .padding(.vertical, 3)
                                .background(SoteriaTheme.chipFill, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
                        }
                        .padding(.horizontal, 14)
                        .padding(.vertical, 9)
                    }
                }
            }

            SettingsGroupTitle("About")
            SettingsCard {
                HStack {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Soteria")
                            .font(.system(size: 13.5, weight: .semibold))
                            .foregroundStyle(SoteriaTheme.textPrimary)
                        Text("Native macOS host · bundled CLI & UDS daemon")
                            .font(.system(size: 11.5))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                    }
                    Spacer()
                    Text("0.19.0-beta.4")
                        .font(.system(size: 12, weight: .medium, design: .monospaced))
                        .foregroundStyle(SoteriaTheme.textSecondary)
                }
                .padding(14)
            }
        }
    }
}

struct SettingsCard<Content: View>: View {
    @ViewBuilder let content: () -> Content
    var body: some View {
        content()
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(SoteriaTheme.floating, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: 12, style: .continuous)
                    .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
            )
    }
}

struct SettingsGroupTitle: View {
    let title: String
    init(_ title: String) { self.title = title }
    var body: some View {
        Text(title)
            .font(.system(size: 11.5, weight: .semibold))
            .foregroundStyle(SoteriaTheme.textTertiary)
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
            .font(.system(size: 10.5, weight: .semibold))
            .foregroundStyle(color)
            .padding(.horizontal, 7)
            .padding(.vertical, 2.5)
            .background(bg, in: Capsule())
    }
}

private struct PermissionRow: View {
    let title: String
    let detail: String
    let allowed: Bool
    let onEnable: () -> Void
    var secondaryLabel: String? = nil
    var onSecondary: (() -> Void)? = nil

    var body: some View {
        HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                    .font(.system(size: 13.5, weight: .medium))
                    .foregroundStyle(SoteriaTheme.textPrimary)
                Text(detail)
                    .font(.system(size: 11.5))
                    .foregroundStyle(SoteriaTheme.textTertiary)
            }
            Spacer()
            if allowed {
                StatusChip("Allowed", color: SoteriaTheme.success, bg: SoteriaTheme.successWash)
            } else {
                HStack(spacing: 8) {
                    if let secondaryLabel, let onSecondary {
                        Button(secondaryLabel, action: onSecondary)
                            .buttonStyle(SoteriaSecondaryButtonStyle())
                    }
                    Button("Turn on", action: onEnable)
                        .buttonStyle(SoteriaSecondaryButtonStyle())
                }
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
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

private struct MemorySettingsSection: View {
    @EnvironmentObject var state: AppState
    @State private var newFact: String = ""
    @State private var newCategory: String = "identity_preferences"
    @State private var showRawEditor: Bool = false
    @State private var rawMarkdownDraft: String = ""
    @State private var confirmClear: Bool = false

    private let categoryOptions: [(slug: String, label: String)] = [
        ("identity_preferences", "Identity & Preferences"),
        ("environment_tools", "Environment & Tools"),
        ("active_projects", "Active Projects"),
        ("working_style", "Working Style"),
    ]

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            SettingsGroupTitle("Automatic Distillation")
            SettingsCard {
                HStack(spacing: 12) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Distill durable facts after turns")
                            .font(.system(size: 13.5, weight: .medium))
                            .foregroundStyle(SoteriaTheme.textPrimary)
                        Text("Asynchronously extracts preferences, tools, and active projects into ~/.soteria/memories/ with zero live-turn latency. Secrets are never saved.")
                            .font(.system(size: 11.5))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                    }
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
                .padding(14)
            }

            HStack {
                SettingsGroupTitle("Active Prompt Digest (memory_summary.md)")
                Spacer()
                StatusChip(
                    "\(state.userMemory.summaryBytes) / \(state.userMemory.maxSummaryBytes) B",
                    color: state.userMemory.summaryBytes > state.userMemory.maxSummaryBytes - 128
                        ? SoteriaTheme.amber
                        : SoteriaTheme.teal,
                    bg: SoteriaTheme.chipFill
                )
            }
            SettingsCard {
                VStack(alignment: .leading, spacing: 8) {
                    if state.userMemory.summaryMarkdown.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                        Text("No memory summary yet. Facts saved here or via `/memory add …` are injected once at session start so provider KV-caches stay warm.")
                            .font(.system(size: 12))
                            .foregroundStyle(SoteriaTheme.textSecondary)
                    } else {
                        Text(state.userMemory.summaryMarkdown)
                            .font(.system(size: 11.5, design: .monospaced))
                            .foregroundStyle(SoteriaTheme.textPrimary)
                            .textSelection(.enabled)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                }
                .padding(14)
            }

            HStack {
                SettingsGroupTitle("Saved Profile (MEMORY.md)")
                Spacer()
                Button(showRawEditor ? "List View" : "Edit Raw Markdown") {
                    if !showRawEditor {
                        rawMarkdownDraft = state.userMemory.memoryMarkdown
                    }
                    showRawEditor.toggle()
                }
                .buttonStyle(SoteriaSecondaryButtonStyle())

                Button("Open Folder") {
                    state.revealMemoriesDir()
                }
                .buttonStyle(SoteriaSecondaryButtonStyle())

                if !state.userMemory.entries.isEmpty {
                    Button("Clear All") {
                        confirmClear = true
                    }
                    .buttonStyle(SoteriaSecondaryButtonStyle())
                }
            }

            if showRawEditor {
                SettingsCard {
                    VStack(alignment: .leading, spacing: 10) {
                        TextEditor(text: $rawMarkdownDraft)
                            .font(.system(size: 12, design: .monospaced))
                            .frame(minHeight: 220)
                            .scrollContentBackground(.hidden)
                            .padding(8)
                            .background(SoteriaTheme.well, in: RoundedRectangle(cornerRadius: 8, style: .continuous))

                        HStack {
                            Text("Saving deduplicates entries and rebuilds memory_summary.md (≤ 2 KiB).")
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
                }
            } else {
                SettingsCard {
                    VStack(alignment: .leading, spacing: 0) {
                        HStack(spacing: 8) {
                            TextField("Add a durable fact (e.g. Prefers Rust for CLI tools)", text: $newFact)
                                .textFieldStyle(.plain)
                                .font(.system(size: 12.5))
                                .padding(.horizontal, 10)
                                .padding(.vertical, 7)
                                .background(SoteriaTheme.well, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                                .onSubmit {
                                    submitNewFact()
                                }

                            Picker("", selection: $newCategory) {
                                ForEach(categoryOptions, id: \.slug) { item in
                                    Text(item.label).tag(item.slug)
                                }
                            }
                            .labelsHidden()
                            .frame(width: 175)

                            Button("Add") {
                                submitNewFact()
                            }
                            .buttonStyle(SoteriaPrimaryButtonStyle())
                            .disabled(newFact.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                        }
                        .padding(12)

                        if state.userMemory.entries.isEmpty {
                            HairlineSeparator()
                            Text("No saved memory entries yet.")
                                .font(.system(size: 12))
                                .foregroundStyle(SoteriaTheme.textSecondary)
                                .padding(14)
                        } else {
                            ForEach(state.userMemory.entries) { entry in
                                HairlineSeparator()
                                HStack(alignment: .top, spacing: 10) {
                                    VStack(alignment: .leading, spacing: 3) {
                                        Text(entry.fact)
                                            .font(.system(size: 12.5, weight: .medium))
                                            .foregroundStyle(SoteriaTheme.textPrimary)
                                            .textSelection(.enabled)
                                        HStack(spacing: 8) {
                                            StatusChip(
                                                entry.categoryHeading,
                                                color: SoteriaTheme.textSecondary,
                                                bg: SoteriaTheme.chipFill
                                            )
                                            if !entry.date.isEmpty {
                                                Text(entry.date)
                                                    .font(.system(size: 10.5, design: .monospaced))
                                                    .foregroundStyle(SoteriaTheme.textTertiary)
                                            }
                                        }
                                    }
                                    Spacer()
                                    Button {
                                        Task {
                                            await state.deleteUserMemory(query: entry.fact)
                                            state.showToast("Updated memory")
                                        }
                                    } label: {
                                        Image(systemName: "trash")
                                            .font(.system(size: 11, weight: .medium))
                                    }
                                    .buttonStyle(SoteriaIconButtonStyle(size: 26, cornerRadius: 7, tint: SoteriaTheme.vermilion, filled: true))
                                    .help("Delete memory entry")
                                }
                                .padding(.horizontal, 14)
                                .padding(.vertical, 10)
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
