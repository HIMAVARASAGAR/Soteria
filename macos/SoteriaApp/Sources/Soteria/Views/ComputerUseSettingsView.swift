import SwiftUI

struct ComputerUseSettingsSection: View {
    @EnvironmentObject var state: AppState
    let onNavigateTab: (SettingsTab) -> Void

    @State private var draft: ComputerUseConfigModel = ComputerUseConfigModel()
    @State private var loadedFromSnapshot: Bool = false
    @State private var showCalibrationLog: Bool = false
    @State private var showAdvancedRouting: Bool = false
    @State private var customResolutionEnabled: Bool = false
    @State private var customWidthText: String = "1440"
    @State private var customHeightText: String = "900"

    private var savedConfig: ComputerUseConfigModel {
        state.computerUseSnapshot?.config ?? ComputerUseConfigModel()
    }

    private var hasUnsavedChanges: Bool {
        loadedFromSnapshot && draftExcludingQualification(draft) != draftExcludingQualification(savedConfig)
    }

    private func draftExcludingQualification(_ cfg: ComputerUseConfigModel) -> ComputerUseConfigModel {
        var copy = cfg
        copy.qualification = nil
        return copy
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 22) {
            wingmanHeroCard

            if state.profiles.isEmpty && state.modelGroups.isEmpty {
                noProvidersCallout
            }

            wingmanControlsCard

            // Optional Power-User Disclosure: Agent-S3 Multi-Model Routing & Coordinate Calibration
            DisclosureGroup(isExpanded: $showAdvancedRouting) {
                VStack(alignment: .leading, spacing: 22) {
                    readinessOverviewCard
                        .padding(.top, 10)

                    // 1. Primary Vision & Click Grounding Roles
            VStack(alignment: .leading, spacing: 10) {
                HStack {
                    SettingsGroupTitle("Vision & Click Grounding Models")
                    Spacer()
                    Button {
                        Task { await state.refreshModelCatalog(live: true) }
                    } label: {
                        HStack(spacing: 5) {
                            if state.isRefreshingModels {
                                ProgressView().controlSize(.mini)
                            } else {
                                Image(systemName: "arrow.clockwise")
                                    .font(.system(size: 11, weight: .medium))
                            }
                            Text(state.isRefreshingModels ? "Refreshing Catalog…" : "Refresh Models")
                        }
                    }
                    .buttonStyle(SoteriaSecondaryButtonStyle())
                    .disabled(state.isRefreshingModels)
                }

                SettingsCard {
                    VStack(alignment: .leading, spacing: 0) {
                        ComputerUseRoleConfigurator(
                            title: "Vision Planner (Worker)",
                            subtitle: "Observes window screenshots & macOS Accessibility trees to plan each desktop action. Must support image/vision input.",
                            inheritLabel: followChatLabel,
                            roleKind: .worker,
                            role: $draft.worker
                        )
                        .padding(18)

                        if let warning = workerVisionWarning {
                            HStack(spacing: 8) {
                                Image(systemName: "exclamationmark.triangle.fill")
                                    .font(.system(size: 12))
                                Text(warning)
                                    .font(.system(size: 12))
                                    .fixedSize(horizontal: false, vertical: true)
                            }
                            .foregroundStyle(SoteriaTheme.amber)
                            .padding(.horizontal, 14)
                            .padding(.vertical, 10)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .background(SoteriaTheme.amberWash, in: RoundedRectangle(cornerRadius: 9, style: .continuous))
                            .padding(.horizontal, 18)
                            .padding(.bottom, 16)
                        }

                        HairlineSeparator()

                        ComputerUseRoleConfigurator(
                            title: "GUI Click Grounder",
                            subtitle: "Resolves visual targets into exact screen coordinates when native Accessibility elements aren't exposed (e.g. canvas apps, games, custom web widgets).",
                            inheritLabel: "Same as Vision Planner (recommended)",
                            roleKind: .grounder,
                            role: $draft.grounding
                        )
                        .padding(18)
                    }
                }
            }

            // 2. Reflection & Helper Script Sub-Agents
            VStack(alignment: .leading, spacing: 10) {
                SettingsGroupTitle("Self-Reflection & Helper Sub-Agents")
                SettingsCard {
                    VStack(alignment: .leading, spacing: 0) {
                        VStack(alignment: .leading, spacing: 12) {
                            HStack(alignment: .center, spacing: 16) {
                                VStack(alignment: .leading, spacing: 3) {
                                    Text("Trajectory Self-Reflection")
                                        .font(.system(size: 13.5, weight: .semibold))
                                        .foregroundStyle(SoteriaTheme.textPrimary)
                                    Text("Compares before/after screenshots to detect missed clicks, unexpected dialogs, or loops.")
                                        .font(.system(size: 12))
                                        .foregroundStyle(SoteriaTheme.textTertiary)
                                }
                                Spacer()
                                Toggle("Enable trajectory self-reflection", isOn: $draft.enableReflection)
                                    .labelsHidden()
                                    .toggleStyle(.switch)
                                    .tint(SoteriaTheme.teal)
                            }

                            if draft.enableReflection {
                                ComputerUseRoleConfigurator(
                                    title: "Reflection Model",
                                    subtitle: nil,
                                    inheritLabel: "Same as Vision Planner",
                                    roleKind: .worker,
                                    role: $draft.reflection,
                                    compact: true
                                )
                            }
                        }
                        .padding(18)

                        HairlineSeparator()

                        VStack(alignment: .leading, spacing: 12) {
                            HStack(alignment: .center, spacing: 16) {
                                VStack(alignment: .leading, spacing: 3) {
                                    Text("Helper Code & Data Sub-Agent")
                                        .font(.system(size: 13.5, weight: .semibold))
                                        .foregroundStyle(SoteriaTheme.textPrimary)
                                    Text("Handles structured text, CSV/JSON transforms, or batch calculations directly instead of repetitive GUI clicks.")
                                        .font(.system(size: 12))
                                        .foregroundStyle(SoteriaTheme.textTertiary)
                                }
                                Spacer()
                                Toggle("Enable helper code sub-agent", isOn: $draft.enableCodeAgent)
                                    .labelsHidden()
                                    .toggleStyle(.switch)
                                    .tint(SoteriaTheme.teal)
                            }

                            if draft.enableCodeAgent {
                                ComputerUseRoleConfigurator(
                                    title: "Helper Sub-Agent Model",
                                    subtitle: nil,
                                    inheritLabel: "Same as Vision Planner",
                                    roleKind: .auxiliary,
                                    role: $draft.codeAgent,
                                    compact: true
                                )
                            }
                        }
                        .padding(18)
                    }
                }
            }

            // 3. Coordinate Calibration & Execution Limits
            VStack(alignment: .leading, spacing: 10) {
                SettingsGroupTitle("Coordinate Calibration & Execution Limits")
                SettingsCard {
                    VStack(alignment: .leading, spacing: 0) {
                        // Coordinate space
                        HStack(alignment: .top, spacing: 16) {
                            VStack(alignment: .leading, spacing: 3) {
                                Text("Coordinate Convention")
                                    .font(.system(size: 13.5, weight: .medium))
                                    .foregroundStyle(SoteriaTheme.textPrimary)
                                Text(draft.coordinateConvention.subtitle)
                                    .font(.system(size: 12))
                                    .foregroundStyle(SoteriaTheme.textTertiary)
                                    .fixedSize(horizontal: false, vertical: true)
                            }
                            Spacer(minLength: 16)
                            Picker("", selection: $draft.coordinateConvention) {
                                ForEach(ComputerUseCoordinateConvention.allCases) { conv in
                                    Text(conv.title).tag(conv)
                                }
                            }
                            .labelsHidden()
                            .frame(width: 220)
                        }
                        .padding(18)

                        HairlineSeparator()

                        // Grounding reference canvas resolution
                        VStack(alignment: .leading, spacing: 12) {
                            HStack(alignment: .center, spacing: 16) {
                                VStack(alignment: .leading, spacing: 3) {
                                    Text("Grounding Reference Resolution")
                                        .font(.system(size: 13.5, weight: .medium))
                                        .foregroundStyle(SoteriaTheme.textPrimary)
                                    Text(
                                        customResolutionEnabled
                                            ? "Rescales coordinates from a fixed reference canvas (\(draft.groundingWidth) × \(draft.groundingHeight)) for dedicated VLM grounders."
                                            : "Uses native window/display capture dimensions automatically (recommended for Gemini, Claude, GPT-4o, and Qwen)."
                                    )
                                    .font(.system(size: 12))
                                    .foregroundStyle(SoteriaTheme.textTertiary)
                                    .fixedSize(horizontal: false, vertical: true)
                                }
                                Spacer(minLength: 16)
                                Picker("", selection: $customResolutionEnabled) {
                                    Text("Auto (Native)").tag(false)
                                    Text("Custom").tag(true)
                                }
                                .pickerStyle(.segmented)
                                .frame(width: 196)
                                .onChange(of: customResolutionEnabled) { _, enabled in
                                    if enabled {
                                        let w = Int(customWidthText) ?? 1440
                                        let h = Int(customHeightText) ?? 900
                                        draft.groundingWidth = max(320, w)
                                        draft.groundingHeight = max(240, h)
                                        customWidthText = "\(draft.groundingWidth)"
                                        customHeightText = "\(draft.groundingHeight)"
                                    } else {
                                        draft.groundingWidth = 0
                                        draft.groundingHeight = 0
                                    }
                                }
                            }

                            if customResolutionEnabled {
                                HStack(spacing: 8) {
                                    ForEach(
                                        [
                                            ("1000×1000", 1000, 1000),
                                            ("1280×800", 1280, 800),
                                            ("1440×900", 1440, 900),
                                            ("1920×1080", 1920, 1080),
                                        ],
                                        id: \.0
                                    ) { label, pw, ph in
                                        let active = draft.groundingWidth == pw && draft.groundingHeight == ph
                                        Button(label) {
                                            draft.groundingWidth = pw
                                            draft.groundingHeight = ph
                                            customWidthText = "\(pw)"
                                            customHeightText = "\(ph)"
                                        }
                                        .buttonStyle(.plain)
                                        .font(.system(size: 11.5, weight: .medium, design: .monospaced))
                                        .foregroundStyle(active ? SoteriaTheme.teal : SoteriaTheme.textSecondary)
                                        .padding(.horizontal, 9)
                                        .padding(.vertical, 5)
                                        .background(
                                            active ? SoteriaTheme.tealWash : SoteriaTheme.well,
                                            in: RoundedRectangle(cornerRadius: 7, style: .continuous)
                                        )
                                    }

                                    Spacer()

                                    HStack(spacing: 6) {
                                        TextField("W", text: $customWidthText)
                                            .textFieldStyle(.plain)
                                            .font(.system(size: 12, design: .monospaced))
                                            .multilineTextAlignment(.center)
                                            .frame(width: 62)
                                            .padding(.vertical, 5)
                                            .background(SoteriaTheme.well, in: RoundedRectangle(cornerRadius: 7, style: .continuous))
                                            .onChange(of: customWidthText) { _, val in
                                                if let parsed = Int(val), parsed > 0 {
                                                    draft.groundingWidth = parsed
                                                }
                                            }
                                        Text("×")
                                            .font(.system(size: 12, weight: .medium))
                                            .foregroundStyle(SoteriaTheme.textTertiary)
                                        TextField("H", text: $customHeightText)
                                            .textFieldStyle(.plain)
                                            .font(.system(size: 12, design: .monospaced))
                                            .multilineTextAlignment(.center)
                                            .frame(width: 62)
                                            .padding(.vertical, 5)
                                            .background(SoteriaTheme.well, in: RoundedRectangle(cornerRadius: 7, style: .continuous))
                                            .onChange(of: customHeightText) { _, val in
                                                if let parsed = Int(val), parsed > 0 {
                                                    draft.groundingHeight = parsed
                                                }
                                            }
                                    }
                                }
                            }
                        }
                        .padding(18)

                        HairlineSeparator()

                        // Step & trajectory memory limits
                        HStack(alignment: .center, spacing: 16) {
                            VStack(alignment: .leading, spacing: 3) {
                                Text("Max Actions per Task")
                                    .font(.system(size: 13.5, weight: .medium))
                                    .foregroundStyle(SoteriaTheme.textPrimary)
                                Text("Upper bound on GUI observe-plan-act iterations before pausing for confirmation.")
                                    .font(.system(size: 12))
                                    .foregroundStyle(SoteriaTheme.textTertiary)
                            }
                            Spacer()
                            HStack(spacing: 6) {
                                ForEach([10, 15, 20, 30, 45], id: \.self) { stepOption in
                                    let selected = draft.maxSteps == stepOption
                                    Button("\(stepOption)") {
                                        draft.maxSteps = stepOption
                                    }
                                    .buttonStyle(.plain)
                                    .font(.system(size: 12, weight: selected ? .semibold : .medium, design: .monospaced))
                                    .foregroundStyle(selected ? SoteriaTheme.teal : SoteriaTheme.textSecondary)
                                    .padding(.horizontal, 10)
                                    .padding(.vertical, 5.5)
                                    .background(
                                        selected ? SoteriaTheme.tealWash : SoteriaTheme.well,
                                        in: RoundedRectangle(cornerRadius: 7, style: .continuous)
                                    )
                                }
                            }
                        }
                        .padding(18)

                        HairlineSeparator()

                        HStack(alignment: .center, spacing: 16) {
                            VStack(alignment: .leading, spacing: 3) {
                                Text("Visual Screenshot History")
                                    .font(.system(size: 13.5, weight: .medium))
                                    .foregroundStyle(SoteriaTheme.textPrimary)
                                Text("Recent screenshots kept in multimodal memory (\(draft.maxTrajectoryLength) frame\(draft.maxTrajectoryLength == 1 ? "" : "s")). Lower values reduce latency and token cost.")
                                    .font(.system(size: 12))
                                    .foregroundStyle(SoteriaTheme.textTertiary)
                            }
                            Spacer()
                            Stepper(value: $draft.maxTrajectoryLength, in: 1...8) {
                                Text("\(draft.maxTrajectoryLength) frames")
                                    .font(.system(size: 12.5, weight: .semibold, design: .monospaced))
                                    .foregroundStyle(SoteriaTheme.textPrimary)
                                    .frame(width: 72, alignment: .trailing)
                            }
                        }
                        .padding(18)

                        HairlineSeparator()

                        HStack(alignment: .center, spacing: 16) {
                            VStack(alignment: .leading, spacing: 3) {
                                Text("Default Pointer Control Mode")
                                    .font(.system(size: 13.5, weight: .medium))
                                    .foregroundStyle(SoteriaTheme.textPrimary)
                                Text("Background dispatches scoped window input via Quartz/AX without stealing your cursor.")
                                    .font(.system(size: 12))
                                    .foregroundStyle(SoteriaTheme.textTertiary)
                            }
                            Spacer()
                            Picker("", selection: $state.defaultPreferBackground) {
                                Text("Background").tag(true)
                                Text("Drive").tag(false)
                            }
                            .pickerStyle(.segmented)
                            .frame(width: 196)
                        }
                        .padding(18)
                    }
                }
            }

            // Save / Reset action bar
            HStack(spacing: 10) {
                Button("Reset to Chat Defaults") {
                    Task {
                        await state.resetComputerUseConfig()
                        syncDraftFromState()
                    }
                }
                .buttonStyle(SoteriaSecondaryButtonStyle())
                .disabled(state.isQualifyingComputerUse)

                Spacer()

                if hasUnsavedChanges {
                    Text("Unsaved changes")
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(SoteriaTheme.amber)

                    Button("Discard") {
                        syncDraftFromState()
                    }
                    .buttonStyle(SoteriaSecondaryButtonStyle())
                }

                Button("Save Configuration") {
                    Task {
                        if await state.saveComputerUseConfig(draft) {
                            syncDraftFromState()
                        }
                    }
                }
                .buttonStyle(SoteriaPrimaryButtonStyle())
                .disabled(!hasUnsavedChanges || state.isQualifyingComputerUse)
            }
            .padding(.top, 2)
                }
            } label: {
                HStack(spacing: 8) {
                    Text("Advanced Model Routing & Calibration")
                        .font(.system(size: 13.5, weight: .semibold))
                        .foregroundStyle(SoteriaTheme.textPrimary)
                    Text("Optional — Wingman automatically uses your active chat model")
                        .font(.system(size: 12))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                }
            }
        }
        .onAppear {
            syncDraftFromState()
            Task {
                await state.refreshComputerUse()
                syncDraftFromState()
                if state.shouldAutoRefreshModels() {
                    await state.refreshModelCatalog(live: true)
                }
            }
        }
        .onChange(of: state.computerUseSnapshot) { _, _ in
            if !hasUnsavedChanges {
                syncDraftFromState()
            }
        }
    }

    private func syncDraftFromState() {
        let cfg = savedConfig
        draft = cfg
        customResolutionEnabled = (cfg.groundingWidth > 0 && cfg.groundingHeight > 0)
        if customResolutionEnabled {
            customWidthText = "\(cfg.groundingWidth)"
            customHeightText = "\(cfg.groundingHeight)"
        }
        loadedFromSnapshot = true
    }

    private var followChatLabel: String {
        if let activeGroup = state.modelGroups.first(where: { $0.isActiveProfile }), !activeGroup.activeModel.isEmpty {
            return "Follow active chat model (\(activeGroup.name) · \(activeGroup.activeModel))"
        }
        if let activeProfile = state.profiles.first(where: { $0.active }) {
            return "Follow active chat model (\(activeProfile.name) · \(activeProfile.model))"
        }
        return "Follow active chat model (automatic)"
    }

    private var workerVisionWarning: String? {
        if let role = draft.worker {
            if let pid = role.profileID,
               let group = state.modelGroups.first(where: { $0.profileID == pid }),
               let item = group.models.first(where: { $0.id == role.model }),
               !ComputerUseModelClassifier.classify(item, for: .worker).isVisionReady {
                return "\"\(item.id)\" appears to be a text-only model without image input support. Pick a Vision-badged model so screenshot observation succeeds."
            }
            return nil
        }
        if let eff = state.computerUseSnapshot?.effectiveWorker, eff.vision == false {
            return "Your active chat model (\(eff.model)) reports text-only capabilities. Select a dedicated Vision Planner model above so Computer Use can inspect screenshots."
        }
        return nil
    }

    // MARK: - Wingman Hero, Preferences & Standalone Recorded Work

    private var wingmanHeroCard: some View {
        let permsReady = state.privacy.screenRecordingGranted && state.privacy.accessibilityGranted
        return SettingsCard {
            VStack(alignment: .leading, spacing: 16) {
                HStack(alignment: .center, spacing: 14) {
                    WingmanBadgeIcon(size: 36, isActive: state.isWingmanActive)

                    VStack(alignment: .leading, spacing: 3) {
                        HStack(spacing: 8) {
                            Text("Wingman — Standalone On-Screen Desktop Coworker")
                                .font(.system(size: 15, weight: .semibold))
                                .foregroundStyle(SoteriaTheme.textPrimary)
                            StatusChip(
                                permsReady ? "READY" : "PERMISSIONS NEEDED",
                                color: permsReady ? SoteriaTheme.success : SoteriaTheme.vermilion,
                                bg: permsReady ? SoteriaTheme.successWash : SoteriaTheme.vermilionWash
                            )
                        }
                        Text("Listens to what you say, replies directly on your screen, and acts in the background with its own independent cursor while keeping your mouse free. Standalone — never saved as chat sessions.")
                            .font(.system(size: 12))
                            .foregroundStyle(SoteriaTheme.textSecondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }

                    Spacer(minLength: 12)

                    Button {
                        state.enterWingman()
                    } label: {
                        HStack(spacing: 6) {
                            Image(systemName: "cursorarrow")
                                .font(.system(size: 12, weight: .semibold))
                            Text(state.isWingmanActive ? "Focus Wingman" : "Launch Wingman (⌃Space)")
                        }
                    }
                    .buttonStyle(SoteriaPrimaryButtonStyle())
                }

                Rectangle()
                    .fill(SoteriaTheme.subtleDivider)
                    .frame(height: 1)

                HStack(spacing: 8) {
                    permissionQuickPill(
                        title: "Screen Recording",
                        granted: state.privacy.screenRecordingGranted
                    ) {
                        state.privacy.requestScreenRecording()
                    }

                    permissionQuickPill(
                        title: "Accessibility",
                        granted: state.privacy.accessibilityGranted
                    ) {
                        state.privacy.requestAccessibility()
                    }

                    if !state.privacy.accessibilityGranted {
                        Button("Reset Stale TCC") {
                            state.privacy.resetAndRequestAccessibility()
                        }
                        .buttonStyle(SoteriaSecondaryButtonStyle())
                    }

                    Spacer()

                    HStack(spacing: 5) {
                        Image(systemName: "sparkles")
                            .font(.system(size: 11))
                            .foregroundStyle(Color(hex: 0x248BFF))
                        Text("Model: \(state.computerUseSnapshot?.effectiveWorker?.model ?? state.activeModelLabel)")
                            .font(.system(size: 11.5, weight: .medium, design: .monospaced))
                            .foregroundStyle(SoteriaTheme.textSecondary)
                            .lineLimit(1)
                    }
                }
            }
            .padding(18)
        }
    }

    private var wingmanControlsCard: some View {
        VStack(alignment: .leading, spacing: 20) {
            VStack(alignment: .leading, spacing: 10) {
                SettingsGroupTitle("Wingman Preferences & Privacy")
                SettingsCard {
                    VStack(alignment: .leading, spacing: 0) {
                        HStack(alignment: .center, spacing: 16) {
                            VStack(alignment: .leading, spacing: 3) {
                                Text("Hands-Free Continuous Voice")
                                    .font(.system(size: 13.5, weight: .medium))
                                    .foregroundStyle(SoteriaTheme.textPrimary)
                                Text("Automatically reopens the microphone after Wingman finishes a task so you can keep talking naturally.")
                                    .font(.system(size: 12))
                                    .foregroundStyle(SoteriaTheme.textTertiary)
                            }
                            Spacer()
                            Toggle("Hands-free continuous voice", isOn: $state.wingmanContinuousVoice)
                                .labelsHidden()
                                .toggleStyle(.switch)
                                .tint(Color(hex: 0x248BFF))
                        }
                        .padding(18)

                        HairlineSeparator()

                        HStack(alignment: .center, spacing: 16) {
                            VStack(alignment: .leading, spacing: 3) {
                                Text("Sensitive Window Privacy Shield")
                                    .font(.system(size: 13.5, weight: .medium))
                                    .foregroundStyle(SoteriaTheme.textPrimary)
                                Text("Automatically masks 1Password, Bitwarden, Keychain Access, Passwords, and macOS auth dialogs on live screen frames before vision inference.")
                                    .font(.system(size: 12))
                                    .foregroundStyle(SoteriaTheme.textTertiary)
                            }
                            Spacer()
                            Toggle("Mask sensitive password windows", isOn: $state.wingmanPrivacyShieldEnabled)
                                .labelsHidden()
                                .toggleStyle(.switch)
                                .tint(Color(hex: 0x248BFF))
                        }
                        .padding(18)

                        HairlineSeparator()

                        HStack(alignment: .center, spacing: 16) {
                            VStack(alignment: .leading, spacing: 3) {
                                Text("Global ⌃Space Shortcut")
                                    .font(.system(size: 13.5, weight: .medium))
                                    .foregroundStyle(SoteriaTheme.textPrimary)
                                Text("Press Control + Space from any app to summon or dismiss Wingman. Double-tap Esc anytime to stop an active task.")
                                    .font(.system(size: 12))
                                    .foregroundStyle(SoteriaTheme.textTertiary)
                            }
                            Spacer()
                            Toggle("Enable Control+Space shortcut", isOn: $state.wingmanShortcutEnabled)
                                .labelsHidden()
                                .toggleStyle(.switch)
                                .tint(Color(hex: 0x248BFF))
                        }
                        .padding(18)
                    }
                }
            }

            VStack(alignment: .leading, spacing: 10) {
                HStack {
                    SettingsGroupTitle("Recorded Work (\(state.wingmanWorkRecords.count))")
                    Spacer()
                    if !state.wingmanWorkRecords.isEmpty {
                        Button {
                            state.clearAllWingmanWorkRecords()
                        } label: {
                            HStack(spacing: 5) {
                                Image(systemName: "trash")
                                    .font(.system(size: 11, weight: .medium))
                                Text("Clear All Records")
                            }
                        }
                        .buttonStyle(SoteriaSecondaryButtonStyle())
                    }
                }

                SettingsCard {
                    if state.wingmanWorkRecords.isEmpty {
                        VStack(alignment: .leading, spacing: 4) {
                            Text("No recorded Wingman work")
                                .font(.system(size: 13, weight: .semibold))
                                .foregroundStyle(SoteriaTheme.textPrimary)
                            Text("Wingman never saves conversations as chat sessions. Completed work is recorded separately here and can be deleted anytime.")
                                .font(.system(size: 12))
                                .foregroundStyle(SoteriaTheme.textTertiary)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(18)
                    } else {
                        VStack(alignment: .leading, spacing: 0) {
                            ForEach(Array(state.wingmanWorkRecords.prefix(20).enumerated()), id: \.element.id) { idx, item in
                                if idx > 0 {
                                    HairlineSeparator()
                                }
                                HStack(alignment: .top, spacing: 12) {
                                    VStack(alignment: .leading, spacing: 3) {
                                        HStack(spacing: 8) {
                                            Text(item.instruction)
                                                .font(.system(size: 13, weight: .semibold))
                                                .foregroundStyle(SoteriaTheme.textPrimary)
                                                .lineLimit(1)
                                            if !item.appsUsed.isEmpty || !item.actions.isEmpty {
                                                Text(
                                                    item.appsUsed.isEmpty
                                                        ? "\(item.actions.count) action\(item.actions.count == 1 ? "" : "s")"
                                                        : "\(item.appsUsed.joined(separator: ", ")) · \(item.actions.count) action\(item.actions.count == 1 ? "" : "s")"
                                                )
                                                .font(.system(size: 11, weight: .medium))
                                                .foregroundStyle(Color(hex: 0x248BFF))
                                            }
                                            Spacer()
                                            Text(AppState.relativeTimestamp(for: item.createdAtISO))
                                                .font(.system(size: 11, design: .monospaced))
                                                .foregroundStyle(SoteriaTheme.textTertiary)
                                        }
                                        if !item.reply.isEmpty {
                                            Text(item.reply)
                                                .font(.system(size: 12))
                                                .foregroundStyle(SoteriaTheme.textSecondary)
                                                .lineLimit(2)
                                        }
                                    }

                                    Button {
                                        state.deleteWingmanWorkRecord(id: item.id)
                                    } label: {
                                        Image(systemName: "trash")
                                            .font(.system(size: 11.5))
                                            .foregroundStyle(SoteriaTheme.textTertiary)
                                            .frame(width: 26, height: 26)
                                    }
                                    .buttonStyle(.plain)
                                    .help("Delete record")
                                }
                                .padding(.horizontal, 18)
                                .padding(.vertical, 12)
                            }
                        }
                    }
                }
            }
        }
    }

    // MARK: - Top Readiness & Live Calibration Overview Card

    private var readinessOverviewCard: some View {
        let snap = state.computerUseSnapshot
        let qual = snap?.config.qualification
        let permsReady = state.privacy.screenRecordingGranted && state.privacy.accessibilityGranted

        let badge: (label: String, color: Color, bg: Color) = {
            if !permsReady {
                return ("PERMISSIONS NEEDED", SoteriaTheme.vermilion, SoteriaTheme.vermilionWash)
            }
            switch qual?.status.lowercased() {
            case "qualified", "operational":
                return ("QUALIFIED", SoteriaTheme.success, SoteriaTheme.successWash)
            case "compatible":
                return ("VISION VERIFIED", SoteriaTheme.teal, SoteriaTheme.tealWash)
            case "configured":
                return ("CONFIGURED", SoteriaTheme.cobalt, SoteriaTheme.cobaltWash)
            default:
                if snap?.effectiveWorker != nil {
                    return ("READY (FOLLOWS CHAT)", SoteriaTheme.teal, SoteriaTheme.tealWash)
                }
                return ("NEEDS PROVIDER", SoteriaTheme.amber, SoteriaTheme.amberWash)
            }
        }()

        return SettingsCard {
            VStack(alignment: .leading, spacing: 14) {
                HStack(alignment: .center, spacing: 10) {
                    StatusChip(badge.label, color: badge.color, bg: badge.bg)

                    Text("Agent-S3 Desktop Control Engine")
                        .font(.system(size: 14, weight: .semibold))
                        .foregroundStyle(SoteriaTheme.textPrimary)

                    Spacer()

                    Button {
                        Task {
                            showCalibrationLog = true
                            if await state.qualifyComputerUseConfig(draft) {
                                syncDraftFromState()
                            }
                        }
                    } label: {
                        HStack(spacing: 6) {
                            if state.isQualifyingComputerUse {
                                ProgressView().controlSize(.mini)
                            } else {
                                Image(systemName: "scope")
                                    .font(.system(size: 11.5, weight: .semibold))
                            }
                            Text(state.isQualifyingComputerUse ? "Calibrating…" : "Verify & Calibrate")
                        }
                    }
                    .buttonStyle(SoteriaPrimaryButtonStyle())
                    .disabled(state.isQualifyingComputerUse || (state.profiles.isEmpty && state.modelGroups.isEmpty))
                }

                // Effective model resolution summary + macOS permissions strip
                HStack(spacing: 10) {
                    effectiveSummaryTile(
                        label: "Effective Planner",
                        role: snap?.effectiveWorker,
                        fallback: draft.worker?.model ?? state.activeModelLabel
                    )
                    effectiveSummaryTile(
                        label: "Effective Grounder",
                        role: snap?.effectiveGrounding,
                        fallback: draft.grounding?.model ?? draft.worker?.model ?? state.activeModelLabel
                    )
                }

                // Host permission & capability pills
                HStack(spacing: 8) {
                    permissionQuickPill(
                        title: "Screen Recording",
                        granted: state.privacy.screenRecordingGranted
                    ) {
                        state.privacy.requestScreenRecording()
                    }

                    permissionQuickPill(
                        title: "Accessibility",
                        granted: state.privacy.accessibilityGranted
                    ) {
                        state.privacy.requestAccessibility()
                    }

                    if !permsReady {
                        Button("Open Apps & Privacy →") {
                            onNavigateTab(.appsPrivacy)
                        }
                        .buttonStyle(.plain)
                        .font(.system(size: 11.5, weight: .medium))
                        .foregroundStyle(SoteriaTheme.teal)
                        .padding(.leading, 4)
                    }

                    Spacer()

                    if let host = snap?.host, host.logicalDisplay != "unknown" {
                        Text("Display \(host.logicalDisplay)")
                            .font(.system(size: 11, weight: .medium, design: .monospaced))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                    }
                }

                // Live calibration benchmark metrics (when qualified / tested)
                if let qual,
                   qual.workerLatencyMs != nil || qual.groundingLatencyMs != nil || !qual.notes.isEmpty {
                    Rectangle()
                        .fill(SoteriaTheme.subtleDivider)
                        .frame(height: 1)

                    HStack(spacing: 10) {
                        calibrationMetricTile(
                            title: "Vision Check",
                            value: qual.workerLatencyMs.map { "\($0) ms" } ?? "—"
                        )
                        calibrationMetricTile(
                            title: "Click Grounding",
                            value: qual.groundingLatencyMs.map { "\($0) ms" } ?? "—"
                        )
                        calibrationMetricTile(
                            title: "Synthetic Click Error",
                            value: qual.groundingAccuracyPx.map { String(format: "%.1f px", $0) } ?? "—"
                        )
                    }

                    if !qual.notes.isEmpty {
                        VStack(alignment: .leading, spacing: 4) {
                            ForEach(qual.notes, id: \.self) { note in
                                HStack(alignment: .firstTextBaseline, spacing: 6) {
                                    Image(systemName: "info.circle")
                                        .font(.system(size: 11))
                                        .foregroundStyle(SoteriaTheme.amber)
                                    Text(note)
                                        .font(.system(size: 11.5))
                                        .foregroundStyle(SoteriaTheme.textSecondary)
                                        .fixedSize(horizontal: false, vertical: true)
                                }
                            }
                        }
                    }
                }

                if let lines = snap?.reportLines, !lines.isEmpty {
                    DisclosureGroup(isExpanded: $showCalibrationLog) {
                        VStack(alignment: .leading, spacing: 4) {
                            ForEach(Array(lines.enumerated()), id: \.offset) { _, line in
                                Text(line)
                                    .font(.system(size: 11.5, design: .monospaced))
                                    .foregroundStyle(SoteriaTheme.textSecondary)
                                    .textSelection(.enabled)
                            }
                        }
                        .padding(.top, 6)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    } label: {
                        Text("Calibration report details")
                            .font(.system(size: 12, weight: .medium))
                            .foregroundStyle(SoteriaTheme.textSecondary)
                    }
                }
            }
            .padding(18)
        }
    }

    private var noProvidersCallout: some View {
        SettingsCard {
            HStack(spacing: 12) {
                Image(systemName: "key.horizontal.fill")
                    .font(.system(size: 15))
                    .foregroundStyle(SoteriaTheme.teal)
                VStack(alignment: .leading, spacing: 2) {
                    Text("Connect an AI provider first")
                        .font(.system(size: 13.5, weight: .semibold))
                        .foregroundStyle(SoteriaTheme.textPrimary)
                    Text("Add Gemini, OpenAI, Anthropic, NVIDIA NIM, or Ollama in Providers to browse vision and grounding models.")
                        .font(.system(size: 12))
                        .foregroundStyle(SoteriaTheme.textSecondary)
                }
                Spacer()
                Button("Open Providers") {
                    onNavigateTab(.accounts)
                }
                .buttonStyle(SoteriaPrimaryButtonStyle())
            }
            .padding(16)
        }
    }

    private func effectiveSummaryTile(
        label: String,
        role: ComputerUseEffectiveRole?,
        fallback: String
    ) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack(spacing: 6) {
                Text(label)
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundStyle(SoteriaTheme.textTertiary)
                if let role {
                    Text(role.inherited ? "Inherited" : "Pinned")
                        .font(.system(size: 10, weight: .medium))
                        .foregroundStyle(role.inherited ? SoteriaTheme.textTertiary : SoteriaTheme.teal)
                        .padding(.horizontal, 6)
                        .padding(.vertical, 1.5)
                        .background(
                            role.inherited ? SoteriaTheme.chipFill : SoteriaTheme.tealWash,
                            in: Capsule()
                        )
                }
            }
            if let role {
                Text("\(role.provider) · \(role.model)")
                    .font(.system(size: 12.5, weight: .medium, design: .monospaced))
                    .foregroundStyle(SoteriaTheme.textPrimary)
                    .lineLimit(1)
                    .truncationMode(.middle)
            } else {
                Text(fallback)
                    .font(.system(size: 12.5, weight: .medium, design: .monospaced))
                    .foregroundStyle(SoteriaTheme.textSecondary)
                    .lineLimit(1)
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(SoteriaTheme.well, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
    }

    private func permissionQuickPill(title: String, granted: Bool, action: @escaping () -> Void) -> some View {
        Button {
            if !granted { action() }
        } label: {
            HStack(spacing: 5) {
                Circle()
                    .fill(granted ? SoteriaTheme.success : SoteriaTheme.vermilion)
                    .frame(width: 6.5, height: 6.5)
                Text(title)
                    .font(.system(size: 11.5, weight: .medium))
                    .foregroundStyle(SoteriaTheme.textPrimary)
                Text(granted ? "Granted" : "Turn on")
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundStyle(granted ? SoteriaTheme.success : SoteriaTheme.vermilion)
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 5)
            .background(
                granted ? SoteriaTheme.successWash.opacity(0.65) : SoteriaTheme.vermilionWash,
                in: Capsule()
            )
        }
        .buttonStyle(.plain)
    }

    private func calibrationMetricTile(title: String, value: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title)
                .font(.system(size: 11, weight: .medium))
                .foregroundStyle(SoteriaTheme.textTertiary)
            Text(value)
                .font(.system(size: 13.5, weight: .semibold, design: .monospaced))
                .foregroundStyle(SoteriaTheme.textPrimary)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(SoteriaTheme.well, in: RoundedRectangle(cornerRadius: 9, style: .continuous))
    }
}

// MARK: - Reusable Provider + Ranked Model Role Selector

private struct ComputerUseRoleConfigurator: View {
    @EnvironmentObject var state: AppState

    let title: String
    let subtitle: String?
    let inheritLabel: String
    let roleKind: ComputerUseRoleKind
    @Binding var role: ComputerUseRoleSetting?
    var compact: Bool = false

    @State private var modelFilter: String = ""

    private enum SourceTag: Hashable {
        case inherit
        case profile(String)
        case localOllama
        case localVLLM
    }

    private var selectedSource: SourceTag {
        guard let role else { return .inherit }
        if let pid = role.profileID, !pid.isEmpty {
            return .profile(pid)
        }
        if let ep = role.endpoint?.lowercased() {
            if ep.contains("11434") || role.providerKind == "ollama" {
                return .localOllama
            }
            return .localVLLM
        }
        return .inherit
    }

    private var selectedGroup: ModelCatalogGroup? {
        guard case .profile(let pid) = selectedSource else { return nil }
        return state.modelGroups.first(where: { $0.profileID == pid })
    }

    private var rankedModels: [ModelCatalogItem] {
        guard let group = selectedGroup else { return [] }
        return ComputerUseModelClassifier.rankedModels(in: group, for: roleKind)
    }

    private var filteredModels: [ModelCatalogItem] {
        let q = modelFilter.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !q.isEmpty else { return rankedModels }
        return rankedModels.filter {
            $0.id.lowercased().contains(q) || $0.label.lowercased().contains(q)
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 11) {
            HStack(alignment: .top, spacing: 16) {
                VStack(alignment: .leading, spacing: 3) {
                    Text(title)
                        .font(.system(size: compact ? 12.5 : 13.5, weight: .semibold))
                        .foregroundStyle(SoteriaTheme.textPrimary)
                    if let subtitle, !subtitle.isEmpty {
                        Text(subtitle)
                            .font(.system(size: 12))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }

                Spacer(minLength: 16)

                // Provider source dropdown
                Picker(
                    "",
                    selection: Binding<SourceTag>(
                        get: { selectedSource },
                        set: { applySourceSelection($0) }
                    )
                ) {
                    Text(inheritLabel).tag(SourceTag.inherit)
                    if !availableProviders.isEmpty {
                        Divider()
                        ForEach(availableProviders, id: \.id) { provider in
                            Text("\(provider.name) (\(provider.modelCountLabel))")
                                .tag(SourceTag.profile(provider.id))
                        }
                    }
                    Divider()
                    Text("Local Ollama (localhost:11434)").tag(SourceTag.localOllama)
                    Text("Local OpenAI / vLLM (127.0.0.1:8000)").tag(SourceTag.localVLLM)
                }
                .labelsHidden()
                .frame(width: 300)
            }

            // Dedicated model picker row when a specific provider or local server is chosen
            if role != nil {
                VStack(alignment: .leading, spacing: 8) {
                    if let group = selectedGroup, !rankedModels.isEmpty {
                        HStack(spacing: 10) {
                            ProviderLogoView(
                                identifier: "\(group.provider) \(group.name) \(group.endpoint)",
                                size: 14,
                                tint: SoteriaTheme.textSecondary
                            )

                            // Searchable catalog menu showing vision/grounding badges
                            Menu {
                                let visionReady = rankedModels.filter {
                                    ComputerUseModelClassifier.classify($0, for: roleKind).isVisionReady
                                }
                                let others = rankedModels.filter {
                                    !ComputerUseModelClassifier.classify($0, for: roleKind).isVisionReady
                                }
                                if !visionReady.isEmpty {
                                    Section(roleKind == .grounder ? "Recommended Grounding & Vision Models" : "Recommended Vision Models") {
                                        ForEach(visionReady) { item in
                                            let suit = ComputerUseModelClassifier.classify(item, for: roleKind)
                                            Button {
                                                role?.model = item.id
                                            } label: {
                                                Text("\(item.id)  ·  \(suit.badgeLabel)")
                                            }
                                        }
                                    }
                                }
                                if !others.isEmpty {
                                    Section(roleKind == .auxiliary ? "Other Available Models" : "Text-Only Models (Not Recommended for Screenshots)") {
                                        ForEach(others) { item in
                                            let suit = ComputerUseModelClassifier.classify(item, for: roleKind)
                                            Button {
                                                role?.model = item.id
                                            } label: {
                                                Text("\(item.id)  ·  \(suit.badgeLabel)")
                                            }
                                        }
                                    }
                                }
                            } label: {
                                HStack(spacing: 8) {
                                    Text(role?.model.isEmpty == false ? (role?.model ?? "") : "Choose model…")
                                        .font(.system(size: 12.5, weight: .medium, design: .monospaced))
                                        .foregroundStyle(SoteriaTheme.textPrimary)
                                        .lineLimit(1)
                                        .truncationMode(.middle)
                                    Spacer()
                                    if let currentItem = rankedModels.first(where: { $0.id == role?.model }) {
                                        suitabilityChip(ComputerUseModelClassifier.classify(currentItem, for: roleKind))
                                    }
                                    Image(systemName: "chevron.up.chevron.down")
                                        .font(.system(size: 10, weight: .semibold))
                                        .foregroundStyle(SoteriaTheme.textTertiary)
                                }
                                .padding(.horizontal, 11)
                                .padding(.vertical, 7)
                                .frame(maxWidth: .infinity)
                                .background(SoteriaTheme.well, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                                .overlay(
                                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                                        .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
                                )
                            }
                            .menuStyle(.borderlessButton)

                            // Quick filter / custom model ID input
                            TextField("Or type custom model ID…", text: Binding(
                                get: { role?.model ?? "" },
                                set: { role?.model = $0 }
                            ))
                            .textFieldStyle(.plain)
                            .font(.system(size: 12, design: .monospaced))
                            .padding(.horizontal, 10)
                            .padding(.vertical, 7)
                            .frame(width: 220)
                            .background(SoteriaTheme.well, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                            .overlay(
                                RoundedRectangle(cornerRadius: 8, style: .continuous)
                                    .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
                            )
                        }
                    } else {
                        // Local endpoint or provider with custom model entry
                        HStack(spacing: 10) {
                            if role?.profileID == nil {
                                TextField("Endpoint URL", text: Binding(
                                    get: { role?.endpoint ?? "" },
                                    set: { role?.endpoint = $0 }
                                ))
                                .textFieldStyle(.plain)
                                .font(.system(size: 12, design: .monospaced))
                                .padding(.horizontal, 10)
                                .padding(.vertical, 7)
                                .frame(width: 250)
                                .background(SoteriaTheme.well, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                                .overlay(
                                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                                        .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
                                )
                            }

                            TextField("Model ID (e.g. ByteDance-Seed/UI-TARS-1.5-7B or qwen2.5-vl:7b)", text: Binding(
                                get: { role?.model ?? "" },
                                set: { role?.model = $0 }
                            ))
                            .textFieldStyle(.plain)
                            .font(.system(size: 12, design: .monospaced))
                            .padding(.horizontal, 10)
                            .padding(.vertical, 7)
                            .frame(maxWidth: .infinity)
                            .background(SoteriaTheme.well, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                            .overlay(
                                RoundedRectangle(cornerRadius: 8, style: .continuous)
                                    .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
                            )
                        }
                    }
                }
            }
        }
    }

    private struct ProviderOption {
        let id: String
        let name: String
        let providerKind: String
        let endpoint: String
        let defaultModel: String
        let modelCountLabel: String
    }

    private var availableProviders: [ProviderOption] {
        if !state.modelGroups.isEmpty {
            return state.modelGroups.map { g in
                let visionCount = g.models.filter { !$0.retired && !$0.unavailable && $0.vision }.count
                let totalCount = g.models.filter { !$0.retired && !$0.unavailable }.count
                let countLabel = visionCount > 0 ? "\(visionCount) vision / \(totalCount)" : "\(totalCount) models"
                return ProviderOption(
                    id: g.profileID,
                    name: g.name,
                    providerKind: g.provider,
                    endpoint: g.endpoint,
                    defaultModel: ComputerUseModelClassifier.recommendedModelID(in: g, for: roleKind),
                    modelCountLabel: countLabel
                )
            }
        }
        return state.profiles.map { p in
            ProviderOption(
                id: p.id,
                name: p.name,
                providerKind: p.provider,
                endpoint: p.endpoint,
                defaultModel: p.model,
                modelCountLabel: p.provider
            )
        }
    }

    private func applySourceSelection(_ tag: SourceTag) {
        switch tag {
        case .inherit:
            role = nil
        case .profile(let pid):
            if let opt = availableProviders.first(where: { $0.id == pid }) {
                role = ComputerUseRoleSetting(
                    profileID: opt.id,
                    providerKind: opt.providerKind,
                    endpoint: opt.endpoint,
                    model: opt.defaultModel
                )
            }
        case .localOllama:
            role = ComputerUseRoleSetting(
                profileID: nil,
                providerKind: "ollama",
                endpoint: "http://localhost:11434/v1",
                model: "qwen2.5-vl:7b"
            )
        case .localVLLM:
            role = ComputerUseRoleSetting(
                profileID: nil,
                providerKind: "openai",
                endpoint: "http://127.0.0.1:8000/v1",
                model: roleKind == .grounder ? "ByteDance-Seed/UI-TARS-1.5-7B" : "Qwen/Qwen2.5-VL-7B-Instruct"
            )
        }
    }

    private func suitabilityChip(_ suit: ComputerUseModelSuitability) -> some View {
        let style: (Color, Color) = {
            switch suit {
            case .guiGrounder, .visionAndTools:
                return (SoteriaTheme.teal, SoteriaTheme.tealWash)
            case .visionOnly:
                return (SoteriaTheme.cobalt, SoteriaTheme.cobaltWash)
            case .textTools:
                return (SoteriaTheme.textSecondary, SoteriaTheme.chipFill)
            case .textOnly:
                return (SoteriaTheme.amber, SoteriaTheme.amberWash)
            }
        }()
        return StatusChip(suit.badgeLabel, color: style.0, bg: style.1)
    }
}
