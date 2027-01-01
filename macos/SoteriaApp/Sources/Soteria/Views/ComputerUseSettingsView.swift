import AVFoundation
import Speech
import SwiftUI

struct ComputerUseSettingsSection: View {
    @EnvironmentObject var state: AppState
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let onNavigateTab: (SettingsTab) -> Void

    @State private var draft: ComputerUseConfigModel = ComputerUseConfigModel()
    @State private var loadedFromSnapshot: Bool = false
    @State private var showAdvancedRouting: Bool = false
    @State private var customResolutionEnabled: Bool = false
    @State private var customWidthText: String = "1440"
    @State private var customHeightText: String = "900"
    @State private var windowFilterText: String = ""
    @State private var workFilterText: String = ""
    @State private var expandedWorkIDs: Set<String> = []
    @State private var showClearWorkConfirm: Bool = false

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
        VStack(alignment: .leading, spacing: 14) {
            wingmanControlStrip

            if state.profiles.isEmpty && state.modelGroups.isEmpty {
                noProvidersRow
            }

            voiceTranscriptionGroup
            preferencesGroup
            openWindowsGroup
            recordedWorkGroup
            advancedRoutingDisclosure
        }
        .onAppear {
            syncDraftFromState()
            state.voice.refreshAvailableMicrophones()
            Task {
                await state.refreshComputerUse()
                await state.refreshWingmanSTTStatus()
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
            return "Follow chat (\(activeGroup.activeModel))"
        }
        if let activeProfile = state.profiles.first(where: { $0.active }) {
            return "Follow chat (\(activeProfile.model))"
        }
        return "Follow active chat model"
    }

    private var workerVisionWarning: String? {
        if let role = draft.worker {
            if let pid = role.profileID,
               let group = state.modelGroups.first(where: { $0.profileID == pid }),
               let item = group.models.first(where: { $0.id == role.model }),
               !ComputerUseModelClassifier.classify(item, for: .worker).isVisionReady {
                return "\"\(item.id)\" appears text-only. Choose a vision-capable model for screenshot observation."
            }
            return nil
        }
        if let eff = state.computerUseSnapshot?.effectiveWorker, eff.vision == false {
            return "Active chat model (\(eff.model)) reports text-only. Pick a dedicated Vision Planner above."
        }
        return nil
    }

    // MARK: - Top Control Strip

    private var wingmanControlStrip: some View {
        let grantedCount = [
            state.privacy.screenRecordingGranted,
            state.privacy.accessibilityGranted,
            state.privacy.microphoneStatus == .authorized,
            state.privacy.speechRecognitionStatus == .authorized,
        ].filter { $0 }.count
        let permsReady = state.privacy.screenRecordingGranted && state.privacy.accessibilityGranted
        return SettingsCard {
            VStack(spacing: 0) {
                HStack(spacing: 12) {
                    Image(systemName: "circle.fill")
                        .font(.system(size: 7))
                        .foregroundStyle(state.isWingmanActive ? SoteriaTheme.accent : (permsReady ? SoteriaTheme.success : SoteriaTheme.amber))
                        .symbolEffect(.pulse, options: .repeating, isActive: state.isWingmanActive && !reduceMotion)
                        .frame(width: 10, height: 10)

                    Text("Wingman")
                        .font(.system(size: 13.5, weight: .semibold))
                        .foregroundStyle(SoteriaTheme.textPrimary)

                    Text(state.computerUseSnapshot?.effectiveWorker?.model ?? state.activeModelLabel)
                        .font(.system(size: 11, design: .monospaced))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                        .lineLimit(1)
                        .truncationMode(.tail)

                    Spacer(minLength: 8)

                    Button {
                        SoteriaHaptics.alignment()
                        state.overlay.runCursorShowcaseOnMainWindow()
                    } label: {
                        HStack(spacing: 4) {
                            Image(systemName: "cursorarrow.rays")
                                .font(.system(size: 11, weight: .medium))
                            Text("Test Cursor")
                        }
                    }
                    .buttonStyle(SoteriaSecondaryButtonStyle())
                    .help("Preview the Wingman floating cursor, glide physics, and click ripple")

                    Button {
                        SoteriaHaptics.alignment()
                        state.enterWingman()
                    } label: {
                        HStack(spacing: 4) {
                            Image(systemName: "cursorarrow")
                                .font(.system(size: 11, weight: .semibold))
                            Text(state.isWingmanActive ? "Focus Wingman" : "Launch Wingman")
                        }
                    }
                    .buttonStyle(SoteriaPrimaryButtonStyle())
                    .help("Summon or focus Wingman (⌃Space)")
                }
                .padding(.horizontal, 16)
                .frame(height: 48)

                HairlineSeparator()

                HStack(spacing: 16) {
                    permBadge(
                        label: "Screen",
                        granted: state.privacy.screenRecordingGranted,
                        help: "Screen Recording — needed to inspect target app windows"
                    ) {
                        state.privacy.requestScreenRecording()
                    }

                    permBadge(
                        label: "AX",
                        granted: state.privacy.accessibilityGranted,
                        help: "Accessibility — needed for background clicks and text input"
                    ) {
                        state.privacy.requestAccessibility()
                    }

                    permBadge(
                        label: "Mic",
                        granted: state.privacy.microphoneStatus == .authorized,
                        help: "Microphone — used only when voice input is active"
                    ) {
                        state.privacy.requestMicrophone()
                    }

                    permBadge(
                        label: "Speech",
                        granted: state.privacy.speechRecognitionStatus == .authorized,
                        help: "Speech Recognition — converts voice dictation locally"
                    ) {
                        state.privacy.requestSpeechRecognition()
                    }

                    Spacer()

                    if !state.privacy.accessibilityGranted {
                        Button("Reset TCC") {
                            SoteriaHaptics.alignment()
                            state.privacy.resetAndRequestAccessibility()
                        }
                        .buttonStyle(TactileButtonStyle(cornerRadius: 6, hoverFill: SoteriaTheme.hoverWash, pressedScale: 0.96))
                        .font(.system(size: 11, weight: .medium))
                        .foregroundStyle(SoteriaTheme.accent)
                        .padding(.horizontal, 6)
                        .padding(.vertical, 2)
                        .help("Clears a stale Accessibility TCC signature and re-prompts")
                    } else {
                        Text("\(grantedCount)/4 ready")
                            .font(.system(size: 11, weight: .medium, design: .monospaced))
                            .foregroundStyle(grantedCount == 4 ? SoteriaTheme.success : SoteriaTheme.textTertiary)
                    }
                }
                .padding(.horizontal, 16)
                .frame(height: 36)

                if state.wingmanLatency.sampleCount > 0
                    || state.wingmanLatency.lastCaptureMs != nil
                    || state.wingmanLatency.lastModelMs != nil
                    || state.wingmanLatency.lastExecMs != nil {
                    HairlineSeparator()
                    wingmanLatencyStrip(state.wingmanLatency)
                }
            }
        }
    }

    @ViewBuilder
    private func wingmanLatencyStrip(_ latency: WingmanLatencySnapshot) -> some View {
        HStack(spacing: 12) {
            Image(systemName: "waveform.path.ecg")
                .font(.system(size: 10.5, weight: .medium))
                .foregroundStyle(SoteriaTheme.accent)

            if let cap = latency.lastCaptureMs {
                latencyMetric("cap", "\(cap)ms")
            }
            if let model = latency.lastModelMs {
                latencyMetric("model", "\(model)ms")
            }
            if let exec = latency.lastExecMs {
                latencyMetric("exec", "\(exec)ms")
            }
            if let settle = latency.lastSettleMs {
                latencyMetric("settle", "\(settle)ms")
            }
            if let avg = latency.avgStepMs {
                latencyMetric("avg", "\(avg)ms")
            }
            if latency.totalFrames > 0 {
                let pct = Int((latency.frameReuseRate * 100.0).rounded())
                latencyMetric("reuse", "\(pct)%")
            }

            Spacer(minLength: 4)

            if let target = latency.lastTargetApp, !target.isEmpty {
                Text(target)
                    .font(.system(size: 10.5, weight: .medium))
                    .foregroundStyle(SoteriaTheme.textSecondary)
                    .lineLimit(1)
            }
            if let reason = latency.lastReason, !reason.isEmpty {
                Text(reason.replacingOccurrences(of: "_", with: " "))
                    .font(.system(size: 10, weight: .semibold, design: .monospaced))
                    .foregroundStyle(reason == "cancelled" ? SoteriaTheme.textTertiary : SoteriaTheme.amber)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(SoteriaTheme.chipFill, in: Capsule())
            }
        }
        .padding(.horizontal, 16)
        .frame(height: 32)
    }

    private func latencyMetric(_ label: String, _ value: String) -> some View {
        HStack(spacing: 3) {
            Text(label)
                .font(.system(size: 10.5))
                .foregroundStyle(SoteriaTheme.textTertiary)
            Text(value)
                .font(.system(size: 10.5, weight: .semibold, design: .monospaced))
                .foregroundStyle(SoteriaTheme.textSecondary)
                .contentTransition(.numericText())
        }
        .fixedSize(horizontal: true, vertical: false)
    }

    private func permBadge(label: String, granted: Bool, help: String, action: @escaping () -> Void) -> some View {
        Button {
            if !granted {
                SoteriaHaptics.alignment()
                action()
            }
        } label: {
            HStack(spacing: 4) {
                Image(systemName: granted ? "checkmark.circle.fill" : "exclamationmark.circle")
                    .font(.system(size: 11.5, weight: .medium))
                    .foregroundStyle(granted ? SoteriaTheme.success : SoteriaTheme.amber)
                Text(label)
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(SoteriaTheme.textPrimary)
                if !granted {
                    Text("Grant")
                        .font(.system(size: 10.5, weight: .semibold))
                        .foregroundStyle(SoteriaTheme.accent)
                }
            }
            .padding(.horizontal, 4)
            .padding(.vertical, 2)
        }
        .buttonStyle(TactileButtonStyle(cornerRadius: 6, hoverFill: granted ? nil : SoteriaTheme.hoverWash, pressedScale: granted ? 1.0 : 0.96))
        .help(help)
    }

    private var noProvidersRow: some View {
        SettingsCard {
            HStack(spacing: 10) {
                Circle().fill(SoteriaTheme.amber).frame(width: 6, height: 6)
                Text("No AI provider connected yet.")
                    .font(.system(size: 12.5, weight: .medium))
                    .foregroundStyle(SoteriaTheme.textPrimary)
                Spacer()
                Button("Open Models") {
                    onNavigateTab(.models)
                }
                .buttonStyle(SoteriaSecondaryButtonStyle())
            }
            .padding(.horizontal, 14)
            .frame(height: 40)
        }
    }

    // MARK: - Voice & Transcription (Enterprise STT + TTS)

    private var sttAvailabilityBadge: (label: String, color: Color) {
        let st = state.wingmanSTTStatus
        switch state.wingmanSTTEngine {
        case .appleEnhanced:
            return (st.appleEnhanced ? "Ready" : "Unavailable", st.appleEnhanced ? SoteriaTheme.success : SoteriaTheme.amber)
        case .appleOnDevice:
            return (st.appleOnDevice ? "Offline ready" : "Download needed", st.appleOnDevice ? SoteriaTheme.success : SoteriaTheme.amber)
        case .cloudWhisper:
            if st.cloudWhisperReady {
                let prov = st.cloudProvider.map { "Ready · \($0)" } ?? "Ready"
                return (prov, SoteriaTheme.success)
            }
            return ("API key needed", SoteriaTheme.amber)
        case .localWhisper:
            if st.localWhisperReady {
                let backend = st.localWhisperBackend.map { "Ready · \($0)" } ?? "Ready"
                return (backend, SoteriaTheme.success)
            }
            return ("Not detected", SoteriaTheme.amber)
        }
    }

    private var voiceTranscriptionGroup: some View {
        let badge = sttAvailabilityBadge
        let availableVoices = state.speech.availableVoices()
        return VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                SettingsGroupTitle("Voice & Transcription")
                Spacer()
                HStack(spacing: 5) {
                    Circle()
                        .fill(badge.color)
                        .frame(width: 6, height: 6)
                    Text(badge.label)
                        .font(.system(size: 11, weight: .medium, design: .monospaced))
                        .foregroundStyle(SoteriaTheme.textSecondary)
                }
            }

            SettingsCard {
                VStack(spacing: 0) {
                    // Input Microphone + Refresh + Test Dictation
                    HStack(spacing: 10) {
                        Text("Microphone")
                            .font(.system(size: 13, weight: .medium))
                            .foregroundStyle(SoteriaTheme.textPrimary)

                        Spacer(minLength: 8)

                        Picker(
                            "",
                            selection: Binding<String>(
                                get: { state.wingmanSelectedMicID ?? "" },
                                set: { next in state.selectWingmanMicrophone(next.isEmpty ? nil : next) }
                            )
                        ) {
                            Text("System Default").tag("")
                            ForEach(state.voice.availableMicrophones) { dev in
                                Text(dev.isDefault ? "\(dev.name) (Default)" : dev.name).tag(dev.id)
                            }
                        }
                        .labelsHidden()
                        .frame(width: 220)

                        Button {
                            SoteriaHaptics.alignment()
                            state.voice.refreshAvailableMicrophones()
                        } label: {
                            Image(systemName: "arrow.clockwise")
                                .font(.system(size: 11, weight: .medium))
                        }
                        .buttonStyle(SoteriaIconButtonStyle(size: 26, cornerRadius: 6))
                        .help("Refresh available microphones")
                    }
                    .padding(.horizontal, 16)
                    .frame(height: 44)

                    HairlineSeparator()

                    // Live RMS meter + Test Dictation button
                    HStack(spacing: 12) {
                        Text("Input level")
                            .font(.system(size: 12.5, weight: .medium))
                            .foregroundStyle(SoteriaTheme.textSecondary)

                        GeometryReader { geo in
                            let level = min(max(state.dictationAudioLevel, 0), 1)
                            ZStack(alignment: .leading) {
                                Capsule()
                                    .fill(SoteriaTheme.well)
                                    .overlay(Capsule().strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1))
                                Capsule()
                                    .fill(
                                        level > 0.04
                                            ? SoteriaTheme.accent
                                            : SoteriaTheme.textTertiary.opacity(0.35)
                                    )
                                    .frame(width: max(6, geo.size.width * level))
                                    .animation(
                                        SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion),
                                        value: level
                                    )
                            }
                        }
                        .frame(height: 8)

                        Button {
                            SoteriaHaptics.alignment()
                            state.testWingmanMicrophone()
                        } label: {
                            HStack(spacing: 5) {
                                Image(systemName: state.wingmanIsTestingMic ? "stop.fill" : "waveform")
                                    .font(.system(size: 10.5, weight: .semibold))
                                Text(state.wingmanIsTestingMic ? "Stop Test" : "Test Dictation")
                            }
                        }
                        .buttonStyle(SoteriaSecondaryButtonStyle())
                    }
                    .padding(.horizontal, 16)
                    .frame(height: 42)

                    if !state.wingmanMicTestResult.isEmpty || state.wingmanIsTestingMic {
                        HStack(spacing: 8) {
                            Text(state.wingmanMicTestResult.isEmpty ? "Listening… speak a short phrase" : state.wingmanMicTestResult)
                                .font(.system(size: 11.5, design: .monospaced))
                                .foregroundStyle(state.wingmanMicTestResult.isEmpty ? SoteriaTheme.textTertiary : SoteriaTheme.textPrimary)
                                .lineLimit(2)
                                .textSelection(.enabled)
                            Spacer(minLength: 6)
                            Text(state.wingmanSTTEngineLabel)
                                .font(.system(size: 10, weight: .medium, design: .monospaced))
                                .foregroundStyle(SoteriaTheme.accent)
                                .padding(.horizontal, 6)
                                .padding(.vertical, 2)
                                .background(SoteriaTheme.accentSoft, in: Capsule())
                            if let ms = state.wingmanMicTestLatencyMs {
                                Text("\(ms)ms")
                                    .font(.system(size: 10, design: .monospaced))
                                    .foregroundStyle(SoteriaTheme.textTertiary)
                            }
                        }
                        .padding(.horizontal, 16)
                        .padding(.bottom, 10)
                    }

                    HairlineSeparator()

                    // Input Mode
                    HStack(spacing: 12) {
                        Text("Input mode")
                            .font(.system(size: 13, weight: .medium))
                            .foregroundStyle(SoteriaTheme.textPrimary)
                        Spacer()
                        Picker(
                            "",
                            selection: Binding<WingmanInputMode>(
                                get: { state.wingmanInputMode },
                                set: { state.setWingmanInputMode($0) }
                            )
                        ) {
                            Text("Hands-Free").tag(WingmanInputMode.handsFree)
                            Text("Push-to-Talk").tag(WingmanInputMode.pushToTalk)
                            Text("Type Only").tag(WingmanInputMode.typeOnly)
                        }
                        .pickerStyle(.segmented)
                        .frame(width: 268)
                    }
                    .padding(.horizontal, 16)
                    .frame(height: 42)

                    HairlineSeparator()

                    // STT Engine Picker
                    HStack(spacing: 12) {
                        Text("Transcription engine")
                            .font(.system(size: 13, weight: .medium))
                            .foregroundStyle(SoteriaTheme.textPrimary)
                        Spacer()
                        Picker(
                            "",
                            selection: Binding<WingmanSTTEngine>(
                                get: { state.wingmanSTTEngine },
                                set: { state.setWingmanSTTEngine($0) }
                            )
                        ) {
                            ForEach(WingmanSTTEngine.allCases) { eng in
                                Text(eng.label).tag(eng)
                            }
                        }
                        .labelsHidden()
                        .frame(width: 220)

                        Button {
                            SoteriaHaptics.alignment()
                            Task { await state.refreshWingmanSTTStatus() }
                        } label: {
                            Image(systemName: "arrow.clockwise")
                                .font(.system(size: 11, weight: .medium))
                        }
                        .buttonStyle(SoteriaIconButtonStyle(size: 26, cornerRadius: 6))
                        .help("Recheck STT engine availability")
                    }
                    .padding(.horizontal, 16)
                    .frame(height: 42)

                    if state.wingmanSTTEngine.isWhisper {
                        HairlineSeparator()
                        VStack(alignment: .leading, spacing: 8) {
                            HStack(spacing: 10) {
                                Text("Endpoint URL")
                                    .font(.system(size: 12, weight: .medium))
                                    .foregroundStyle(SoteriaTheme.textSecondary)
                                    .frame(width: 96, alignment: .leading)
                                VoiceSettingsTextField(
                                    text: $state.wingmanSTTEndpointURL,
                                    placeholder: state.wingmanSTTEngine == .localWhisper
                                        ? "http://127.0.0.1:8178/inference"
                                        : "Optional (auto: Groq / OpenAI Keychain)",
                                    isMonospaced: true
                                )
                                .frame(height: 24)
                                .padding(.horizontal, 8)
                                .background(SoteriaTheme.well, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
                                .overlay(
                                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                                        .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
                                )
                            }

                            HStack(spacing: 10) {
                                Text("Model")
                                    .font(.system(size: 12, weight: .medium))
                                    .foregroundStyle(SoteriaTheme.textSecondary)
                                    .frame(width: 96, alignment: .leading)
                                VoiceSettingsTextField(
                                    text: $state.wingmanSTTModel,
                                    placeholder: state.wingmanSTTStatus.cloudDefaultModel ?? "whisper-large-v3-turbo",
                                    isMonospaced: true
                                )
                                .frame(height: 24)
                                .padding(.horizontal, 8)
                                .background(SoteriaTheme.well, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
                                .overlay(
                                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                                        .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
                                )
                            }

                            if state.wingmanSTTEngine == .localWhisper,
                               !state.wingmanSTTStatus.localWhisperReady,
                               let hint = state.wingmanSTTStatus.localWhisperHint,
                               !hint.isEmpty {
                                Text(hint)
                                    .font(.system(size: 11))
                                    .foregroundStyle(SoteriaTheme.amber)
                                    .fixedSize(horizontal: false, vertical: true)
                            }
                        }
                        .padding(.horizontal, 16)
                        .padding(.vertical, 10)
                    }

                    HairlineSeparator()

                    // Endpoint Silence & VAD Sensitivity
                    HStack(spacing: 12) {
                        Text("Endpoint silence")
                            .font(.system(size: 12.5, weight: .medium))
                            .foregroundStyle(SoteriaTheme.textPrimary)
                        Spacer()
                        Slider(value: $state.wingmanEndpointSilenceSeconds, in: 0.60...3.50, step: 0.05)
                            .tint(SoteriaTheme.accent)
                            .frame(width: 180)
                        Text(String(format: "%.2fs", state.wingmanEndpointSilenceSeconds))
                            .font(.system(size: 11.5, design: .monospaced))
                            .foregroundStyle(SoteriaTheme.textSecondary)
                            .frame(width: 48, alignment: .trailing)
                    }
                    .padding(.horizontal, 16)
                    .frame(height: 40)
                    .help("How long to wait after speech ends before submitting. Short interrupts like \"stop\" still fire in ~0.30s.")

                    HairlineSeparator()

                    HStack(spacing: 12) {
                        Text("Mic sensitivity")
                            .font(.system(size: 12.5, weight: .medium))
                            .foregroundStyle(SoteriaTheme.textPrimary)
                        Spacer()
                        Slider(
                            value: Binding<Double>(
                                get: { Double(state.wingmanVADSensitivity) },
                                set: { state.wingmanVADSensitivity = Float($0) }
                            ),
                            in: 0.0...1.0,
                            step: 0.05
                        )
                        .tint(SoteriaTheme.accent)
                        .frame(width: 180)
                        Text("\(Int((state.wingmanVADSensitivity * 100).rounded()))%")
                            .font(.system(size: 11.5, design: .monospaced))
                            .foregroundStyle(SoteriaTheme.textSecondary)
                            .frame(width: 48, alignment: .trailing)
                    }
                    .padding(.horizontal, 16)
                    .frame(height: 40)
                    .help("Higher sensitivity catches quieter voices; lower values filter out background room noise.")

                    HairlineSeparator()

                    // Custom Vocabulary
                    HStack(spacing: 12) {
                        Text("Vocabulary")
                            .font(.system(size: 12.5, weight: .medium))
                            .foregroundStyle(SoteriaTheme.textPrimary)
                        Spacer(minLength: 10)
                        VoiceSettingsTextField(
                            text: $state.wingmanCustomVocabulary,
                            placeholder: "Soteria, Wingman, Xcode, Kubernetes…",
                            isMonospaced: false
                        )
                        .frame(maxWidth: 320, minHeight: 24, maxHeight: 24)
                        .padding(.horizontal, 8)
                        .background(SoteriaTheme.well, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
                        .overlay(
                            RoundedRectangle(cornerRadius: 6, style: .continuous)
                                .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
                        )
                    }
                    .padding(.horizontal, 16)
                    .frame(height: 44)
                    .help("Comma-separated app names, acronyms, or jargon to boost recognition accuracy.")

                    HairlineSeparator()

                    // Voice Reply (TTS)
                    HStack(spacing: 12) {
                        Text("Voice replies (TTS)")
                            .font(.system(size: 13, weight: .medium))
                            .foregroundStyle(SoteriaTheme.textPrimary)
                        Spacer()
                        Toggle("Voice replies (TTS)", isOn: $state.wingmanTTSEnabled)
                            .labelsHidden()
                            .toggleStyle(.switch)
                            .tint(SoteriaTheme.accent)
                    }
                    .padding(.horizontal, 16)
                    .frame(height: 42)
                    .help("Reads Wingman replies aloud locally with instant barge-in stop when you speak.")

                    if state.wingmanTTSEnabled {
                        HairlineSeparator()
                        VStack(spacing: 10) {
                            HStack(spacing: 12) {
                                Text("Voice")
                                    .font(.system(size: 12.5, weight: .medium))
                                    .foregroundStyle(SoteriaTheme.textSecondary)
                                Spacer()
                                Picker(
                                    "",
                                    selection: Binding<String>(
                                        get: { state.wingmanTTSVoiceID ?? "" },
                                        set: { state.wingmanTTSVoiceID = $0.isEmpty ? nil : $0 }
                                    )
                                ) {
                                    Text("System Default").tag("")
                                    ForEach(availableVoices, id: \.identifier) { voice in
                                        Text("\(voice.name) (\(voice.language))").tag(voice.identifier)
                                    }
                                }
                                .labelsHidden()
                                .frame(width: 240)

                                Button("Preview") {
                                    SoteriaHaptics.alignment()
                                    state.speech.speak(
                                        text: "Wingman voice replies are ready.",
                                        messageID: "wingman-tts-preview"
                                    )
                                }
                                .buttonStyle(SoteriaSecondaryButtonStyle())
                            }

                            HStack(spacing: 12) {
                                Text("Speech rate")
                                    .font(.system(size: 12.5, weight: .medium))
                                    .foregroundStyle(SoteriaTheme.textSecondary)
                                Spacer()
                                Slider(
                                    value: Binding<Double>(
                                        get: { Double(state.wingmanTTSSpeechRate) },
                                        set: { state.wingmanTTSSpeechRate = Float($0) }
                                    ),
                                    in: Double(AVSpeechUtteranceMinimumSpeechRate)...Double(AVSpeechUtteranceMaximumSpeechRate)
                                )
                                .tint(SoteriaTheme.accent)
                                .frame(width: 180)
                                let ratio = state.wingmanTTSSpeechRate / max(0.01, AVSpeechUtteranceDefaultSpeechRate)
                                Text(String(format: "%.1f×", ratio))
                                    .font(.system(size: 11.5, design: .monospaced))
                                    .foregroundStyle(SoteriaTheme.textSecondary)
                                    .frame(width: 48, alignment: .trailing)
                            }
                        }
                        .padding(.horizontal, 16)
                        .padding(.vertical, 10)
                    }
                }
            }
        }
    }

    // MARK: - Preferences

    private var preferencesGroup: some View {
        VStack(alignment: .leading, spacing: 6) {
            SettingsGroupTitle("Preferences")
            SettingsCard {
                VStack(spacing: 0) {
                    HStack {
                        Text("Sensitive window privacy shield")
                            .font(.system(size: 13, weight: .medium))
                            .foregroundStyle(SoteriaTheme.textPrimary)
                        Spacer()
                        Toggle("Mask sensitive password windows", isOn: $state.wingmanPrivacyShieldEnabled)
                            .labelsHidden()
                            .toggleStyle(.switch)
                            .tint(SoteriaTheme.teal)
                    }
                    .padding(.horizontal, 14)
                    .frame(height: 40)
                    .help("Masks 1Password, Bitwarden, Keychain Access, Passwords, and macOS auth dialogs before vision inference.")

                    HairlineSeparator()

                    HStack {
                        Text("Global ⌃Space shortcut")
                            .font(.system(size: 13, weight: .medium))
                            .foregroundStyle(SoteriaTheme.textPrimary)
                        Spacer()
                        Toggle("Enable Control+Space shortcut", isOn: $state.wingmanShortcutEnabled)
                            .labelsHidden()
                            .toggleStyle(.switch)
                            .tint(SoteriaTheme.teal)
                    }
                    .padding(.horizontal, 14)
                    .frame(height: 40)
                    .help("Summon or dismiss Wingman from any app. Double-tap Esc anytime to stop an active task.")

                    HairlineSeparator()

                    HStack {
                        Text("Default pointer mode")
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
                    .frame(height: 40)
                    .help("Background dispatches scoped window input via Quartz/AX without stealing your cursor.")
                }
            }
        }
    }

    // MARK: - Open Windows Privacy

    private var filteredRunningApps: [RunningWindowApp] {
        let query = windowFilterText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !query.isEmpty else { return state.runningApps }
        return state.runningApps.filter {
            $0.name.lowercased().contains(query) || $0.bundleID.lowercased().contains(query)
        }
    }

    private var openWindowsGroup: some View {
        let filtered = filteredRunningApps
        return VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                SettingsGroupTitle("Target Windows · \(state.runningApps.count)")
                Spacer()
                if state.selectedTargetApp != nil {
                    Button("Clear target") {
                        SoteriaHaptics.alignment()
                        state.selectedTargetApp = nil
                    }
                    .buttonStyle(TactileButtonStyle(cornerRadius: 6, hoverFill: SoteriaTheme.hoverWash, pressedScale: 0.96))
                    .font(.system(size: 11, weight: .medium))
                    .foregroundStyle(SoteriaTheme.accent)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                }
                Button {
                    SoteriaHaptics.alignment()
                    Task { await state.refreshApps() }
                } label: {
                    Image(systemName: "arrow.clockwise")
                        .font(.system(size: 11, weight: .medium))
                }
                .buttonStyle(SoteriaIconButtonStyle(size: 24, cornerRadius: 6))
                .help("Refresh running app windows")
            }

            if state.runningApps.count > 4 || !windowFilterText.isEmpty {
                HStack(spacing: 8) {
                    Image(systemName: "magnifyingglass")
                        .font(.system(size: 11))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                    TextField("Filter windows or bundle ID…", text: $windowFilterText)
                        .textFieldStyle(.plain)
                        .font(.system(size: 12))
                        .foregroundStyle(SoteriaTheme.textPrimary)
                    if !windowFilterText.isEmpty {
                        Button {
                            windowFilterText = ""
                        } label: {
                            Image(systemName: "xmark.circle.fill")
                                .font(.system(size: 11))
                                .foregroundStyle(SoteriaTheme.textTertiary)
                        }
                        .buttonStyle(.plain)
                    }
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 6)
                .background(SoteriaTheme.well, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
                )
            }

            SettingsCard {
                if state.runningApps.isEmpty {
                    Text(
                        state.privacy.screenRecordingGranted
                            ? "No external windows detected right now."
                            : "Grant Screen Recording above to list app windows."
                    )
                    .font(.system(size: 12))
                    .foregroundStyle(SoteriaTheme.textTertiary)
                    .padding(.horizontal, 16)
                    .frame(height: 40, alignment: .leading)
                } else if filtered.isEmpty {
                    Text("No windows match \"\(windowFilterText)\".")
                        .font(.system(size: 12))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                        .padding(.horizontal, 16)
                        .frame(height: 40, alignment: .leading)
                } else {
                    VStack(spacing: 0) {
                        ForEach(Array(filtered.enumerated()), id: \.element.id) { idx, app in
                            if idx > 0 { HairlineSeparator() }
                            let isSelected = state.selectedTargetApp?.bundleID == app.bundleID
                            HStack(spacing: 12) {
                                Circle()
                                    .fill(isSelected ? SoteriaTheme.accent : SoteriaTheme.textTertiary.opacity(0.45))
                                    .frame(width: 6, height: 6)
                                VStack(alignment: .leading, spacing: 1) {
                                    HStack(spacing: 6) {
                                        Text(app.name)
                                            .font(.system(size: 12.5, weight: .medium))
                                            .foregroundStyle(SoteriaTheme.textPrimary)
                                            .lineLimit(1)
                                        if isSelected {
                                            StatusChip("Pinned", color: SoteriaTheme.accent, bg: SoteriaTheme.accentSoft)
                                        }
                                    }
                                    Text(app.bundleID)
                                        .font(.system(size: 10.5, design: .monospaced))
                                        .foregroundStyle(SoteriaTheme.textTertiary)
                                        .lineLimit(1)
                                        .truncationMode(.tail)
                                }
                                Spacer()
                                Toggle("", isOn: Binding(
                                    get: { isSelected },
                                    set: { enabled in
                                        SoteriaHaptics.alignment()
                                        state.selectedTargetApp = enabled ? app : nil
                                    }
                                ))
                                .labelsHidden()
                                .toggleStyle(.switch)
                                .tint(SoteriaTheme.accent)
                            }
                            .padding(.horizontal, 16)
                            .padding(.vertical, 8)
                            .help(app.bundleID)
                        }
                    }
                }
            }
        }
    }

    // MARK: - Recorded Work

    private var filteredWorkRecords: [WingmanWorkRecord] {
        let query = workFilterText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !query.isEmpty else { return state.wingmanWorkRecords }
        return state.wingmanWorkRecords.filter {
            $0.instruction.lowercased().contains(query)
                || $0.reply.lowercased().contains(query)
                || $0.appsUsed.joined(separator: " ").lowercased().contains(query)
        }
    }

    private func formatWorkDuration(ms: Int) -> String? {
        guard ms > 0 else { return nil }
        if ms < 1000 { return "\(ms)ms" }
        let secs = Double(ms) / 1000.0
        return secs < 60 ? String(format: "%.1fs", secs) : "\(ms / 60000)m \((ms % 60000) / 1000)s"
    }

    private var recordedWorkGroup: some View {
        let filtered = filteredWorkRecords
        return VStack(alignment: .leading, spacing: 8) {
            HStack {
                SettingsGroupTitle("Recorded Work · \(state.wingmanWorkRecords.count)")
                Spacer()
                if !state.wingmanWorkRecords.isEmpty {
                    Button {
                        showClearWorkConfirm = true
                    } label: {
                        Image(systemName: "trash")
                            .font(.system(size: 11, weight: .medium))
                    }
                    .buttonStyle(SoteriaIconButtonStyle(size: 24, cornerRadius: 6, tint: SoteriaTheme.vermilion))
                    .help("Clear all recorded Wingman work")
                }
            }

            if state.wingmanWorkRecords.count > 3 || !workFilterText.isEmpty {
                HStack(spacing: 8) {
                    Image(systemName: "magnifyingglass")
                        .font(.system(size: 11))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                    TextField("Search activity history…", text: $workFilterText)
                        .textFieldStyle(.plain)
                        .font(.system(size: 12))
                        .foregroundStyle(SoteriaTheme.textPrimary)
                    if !workFilterText.isEmpty {
                        Button {
                            workFilterText = ""
                        } label: {
                            Image(systemName: "xmark.circle.fill")
                                .font(.system(size: 11))
                                .foregroundStyle(SoteriaTheme.textTertiary)
                        }
                        .buttonStyle(.plain)
                    }
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 6)
                .background(SoteriaTheme.well, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
                )
            }

            SettingsCard {
                if state.wingmanWorkRecords.isEmpty {
                    HStack(spacing: 8) {
                        Image(systemName: "clock")
                            .font(.system(size: 12))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                        Text("No recorded Wingman work yet.")
                            .font(.system(size: 12))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                    }
                    .padding(.horizontal, 16)
                    .frame(height: 40, alignment: .leading)
                } else if filtered.isEmpty {
                    Text("No activity matches \"\(workFilterText)\".")
                        .font(.system(size: 12))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                        .padding(.horizontal, 16)
                        .frame(height: 40, alignment: .leading)
                } else {
                    VStack(spacing: 0) {
                        ForEach(Array(filtered.prefix(25).enumerated()), id: \.element.id) { idx, item in
                            if idx > 0 { HairlineSeparator() }
                            let isExpanded = expandedWorkIDs.contains(item.id)
                            VStack(alignment: .leading, spacing: 0) {
                                HStack(spacing: 8) {
                                    Button {
                                        SoteriaHaptics.alignment()
                                        withAnimation(SoteriaMotion.resolve(SoteriaMotion.smooth, reduceMotion: reduceMotion)) {
                                            if isExpanded {
                                                expandedWorkIDs.remove(item.id)
                                            } else {
                                                expandedWorkIDs.insert(item.id)
                                            }
                                        }
                                    } label: {
                                        HStack(spacing: 8) {
                                            Image(systemName: "chevron.right")
                                                .font(.system(size: 9, weight: .semibold))
                                                .foregroundStyle(SoteriaTheme.textTertiary)
                                                .rotationEffect(.degrees(isExpanded ? 90 : 0))
                                                .frame(width: 10)
                                            Text(item.instruction)
                                                .font(.system(size: 12.5, weight: .medium))
                                                .foregroundStyle(SoteriaTheme.textPrimary)
                                                .lineLimit(1)
                                            Spacer(minLength: 8)
                                            if let dur = formatWorkDuration(ms: item.durationMs) {
                                                Text(dur)
                                                    .font(.system(size: 10.5, design: .monospaced))
                                                    .foregroundStyle(SoteriaTheme.textSecondary)
                                                    .padding(.horizontal, 6)
                                                    .padding(.vertical, 2)
                                                    .background(SoteriaTheme.chipFill, in: Capsule())
                                            }
                                            let appPart = item.appsUsed.isEmpty ? "" : "\(item.appsUsed.joined(separator: ", ")) · "
                                            Text("\(appPart)\(item.actions.count) act · \(AppState.relativeTimestamp(for: item.createdAtISO))")
                                                .font(.system(size: 10.5, design: .monospaced))
                                                .foregroundStyle(SoteriaTheme.textTertiary)
                                                .lineLimit(1)
                                        }
                                        .contentShape(Rectangle())
                                    }
                                    .buttonStyle(.plain)

                                    Button {
                                        state.deleteWingmanWorkRecord(id: item.id)
                                        expandedWorkIDs.remove(item.id)
                                    } label: {
                                        Image(systemName: "trash")
                                            .font(.system(size: 11, weight: .medium))
                                    }
                                    .buttonStyle(SoteriaIconButtonStyle(size: 24, cornerRadius: 6, tint: SoteriaTheme.vermilion))
                                    .help("Delete record")
                                }
                                .padding(.horizontal, 16)
                                .frame(minHeight: 40)

                                if isExpanded {
                                    VStack(alignment: .leading, spacing: 8) {
                                        if !item.reply.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                                            Text(item.reply)
                                                .font(.system(size: 12))
                                                .foregroundStyle(SoteriaTheme.textSecondary)
                                                .textSelection(.enabled)
                                                .fixedSize(horizontal: false, vertical: true)
                                        }
                                        if !item.actions.isEmpty {
                                            VStack(alignment: .leading, spacing: 4) {
                                                ForEach(Array(item.actions.prefix(12).enumerated()), id: \.offset) { stepIdx, action in
                                                    HStack(alignment: .top, spacing: 6) {
                                                        Text("\(stepIdx + 1).")
                                                            .font(.system(size: 10.5, design: .monospaced))
                                                            .foregroundStyle(SoteriaTheme.textTertiary)
                                                            .frame(width: 18, alignment: .trailing)
                                                        Text(action)
                                                            .font(.system(size: 11, design: .monospaced))
                                                            .foregroundStyle(SoteriaTheme.textSecondary)
                                                            .textSelection(.enabled)
                                                    }
                                                }
                                            }
                                            .padding(8)
                                            .frame(maxWidth: .infinity, alignment: .leading)
                                            .background(SoteriaTheme.well.opacity(0.6), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                                        }
                                    }
                                    .padding(.leading, 32)
                                    .padding(.trailing, 16)
                                    .padding(.bottom, 12)
                                    .clipped()
                                    .transition(.opacity.combined(with: .move(edge: .top)))
                                }
                            }
                        }
                    }
                }
            }
        }
        .alert("Clear recorded Wingman work?", isPresented: $showClearWorkConfirm) {
            Button("Cancel", role: .cancel) {}
            Button("Clear All", role: .destructive) {
                SoteriaHaptics.alignment()
                expandedWorkIDs.removeAll()
                state.clearAllWingmanWorkRecords()
            }
        } message: {
            Text("This removes all \(state.wingmanWorkRecords.count) saved activity entries from local history.")
        }
    }

    // MARK: - Collapsed Advanced Routing & Calibration (Flat, No Nested Disclosures or Cards)

    private var advancedRoutingDisclosure: some View {
        let snap = state.computerUseSnapshot
        let qual = snap?.config.qualification
        let qualSummary: String = {
            if let qual {
                let lat = qual.workerLatencyMs.map { " · \($0)ms" } ?? ""
                return "\(qual.status.lowercased())\(lat)"
            }
            return "optional"
        }()

        return VStack(alignment: .leading, spacing: 6) {
            Button {
                SoteriaHaptics.alignment()
                withAnimation(SoteriaMotion.resolve(SoteriaMotion.smooth, reduceMotion: reduceMotion)) {
                    showAdvancedRouting.toggle()
                }
            } label: {
                HStack(spacing: 8) {
                    Image(systemName: showAdvancedRouting ? "chevron.down" : "chevron.right")
                        .font(.system(size: 9.5, weight: .semibold))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                    Text("Advanced Routing & Calibration")
                        .font(.system(size: 12.5, weight: .semibold))
                        .foregroundStyle(SoteriaTheme.textPrimary)
                    Spacer()
                    Text(qualSummary)
                        .font(.system(size: 11, design: .monospaced))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                }
                .padding(.vertical, 4)
                .contentShape(Rectangle())
            }
            .buttonStyle(TactileButtonStyle(cornerRadius: 8, hoverFill: SoteriaTheme.hoverWash, pressedScale: 0.99))

            if showAdvancedRouting {
                SettingsCard {
                    VStack(alignment: .leading, spacing: 0) {
                        // Header calibration bar
                        HStack(spacing: 10) {
                            Text("Planner / Grounder Routing")
                                .font(.system(size: 12.5, weight: .semibold))
                                .foregroundStyle(SoteriaTheme.textPrimary)
                            if let host = snap?.host, host.logicalDisplay != "unknown" {
                                Text(host.logicalDisplay)
                                    .font(.system(size: 10.5, design: .monospaced))
                                    .foregroundStyle(SoteriaTheme.textTertiary)
                            }
                            Spacer()
                            Button {
                                Task { await state.refreshModelCatalog(live: true) }
                            } label: {
                                if state.isRefreshingModels {
                                    ProgressView().controlSize(.mini)
                                } else {
                                    Image(systemName: "arrow.clockwise")
                                        .font(.system(size: 11, weight: .medium))
                                }
                            }
                            .buttonStyle(SoteriaIconButtonStyle(size: 26, cornerRadius: 6))
                            .disabled(state.isRefreshingModels)
                            .help("Refresh model catalog")

                            Button {
                                Task {
                                    if await state.qualifyComputerUseConfig(draft) {
                                        syncDraftFromState()
                                    }
                                }
                            } label: {
                                HStack(spacing: 5) {
                                    if state.isQualifyingComputerUse {
                                        ProgressView().controlSize(.mini)
                                    } else {
                                        Image(systemName: "scope").font(.system(size: 10.5))
                                    }
                                    Text(state.isQualifyingComputerUse ? "Calibrating…" : "Calibrate")
                                }
                            }
                            .buttonStyle(SoteriaSecondaryButtonStyle())
                            .disabled(state.isQualifyingComputerUse || (state.profiles.isEmpty && state.modelGroups.isEmpty))
                        }
                        .padding(.horizontal, 14)
                        .frame(height: 44)

                        if let qual, qual.workerLatencyMs != nil || qual.groundingLatencyMs != nil || qual.groundingAccuracyPx != nil {
                            HairlineSeparator()
                            HStack(spacing: 14) {
                                Text("vision \(qual.workerLatencyMs.map { "\($0)ms" } ?? "—")")
                                Text("grounding \(qual.groundingLatencyMs.map { "\($0)ms" } ?? "—")")
                                Text("error \(qual.groundingAccuracyPx.map { String(format: "%.1fpx", $0) } ?? "—")")
                                Spacer()
                            }
                            .font(.system(size: 11, design: .monospaced))
                            .foregroundStyle(SoteriaTheme.textSecondary)
                            .padding(.horizontal, 14)
                            .frame(height: 32)
                        }

                        HairlineSeparator()

                        ComputerUseRoleConfigurator(
                            title: "Vision Planner",
                            inheritLabel: followChatLabel,
                            roleKind: .worker,
                            role: $draft.worker
                        )
                        .padding(.horizontal, 14)
                        .padding(.vertical, 10)

                        if let warning = workerVisionWarning {
                            Text(warning)
                                .font(.system(size: 11))
                                .foregroundStyle(SoteriaTheme.amber)
                                .padding(.horizontal, 14)
                                .padding(.bottom, 8)
                        }

                        HairlineSeparator()

                        ComputerUseRoleConfigurator(
                            title: "Click Grounder",
                            inheritLabel: "Same as Planner",
                            roleKind: .grounder,
                            role: $draft.grounding
                        )
                        .padding(.horizontal, 14)
                        .padding(.vertical, 10)

                        HairlineSeparator()

                        VStack(alignment: .leading, spacing: 8) {
                            HStack {
                                Text("Trajectory self-reflection")
                                    .font(.system(size: 12.5, weight: .medium))
                                    .foregroundStyle(SoteriaTheme.textPrimary)
                                Spacer()
                                Toggle("", isOn: $draft.enableReflection)
                                    .labelsHidden()
                                    .toggleStyle(.switch)
                                    .tint(SoteriaTheme.teal)
                            }
                            if draft.enableReflection {
                                ComputerUseRoleConfigurator(
                                    title: "Reflection model",
                                    inheritLabel: "Same as Planner",
                                    roleKind: .worker,
                                    role: $draft.reflection,
                                    compact: true
                                )
                            }
                        }
                        .padding(.horizontal, 14)
                        .padding(.vertical, 9)

                        HairlineSeparator()

                        VStack(alignment: .leading, spacing: 8) {
                            HStack {
                                Text("Helper code sub-agent")
                                    .font(.system(size: 12.5, weight: .medium))
                                    .foregroundStyle(SoteriaTheme.textPrimary)
                                Spacer()
                                Toggle("", isOn: $draft.enableCodeAgent)
                                    .labelsHidden()
                                    .toggleStyle(.switch)
                                    .tint(SoteriaTheme.teal)
                            }
                            if draft.enableCodeAgent {
                                ComputerUseRoleConfigurator(
                                    title: "Helper model",
                                    inheritLabel: "Same as Planner",
                                    roleKind: .auxiliary,
                                    role: $draft.codeAgent,
                                    compact: true
                                )
                            }
                        }
                        .padding(.horizontal, 14)
                        .padding(.vertical, 9)

                        HairlineSeparator()

                        HStack {
                            Text("Coordinate space")
                                .font(.system(size: 12.5, weight: .medium))
                                .foregroundStyle(SoteriaTheme.textPrimary)
                            Spacer()
                            Picker("", selection: $draft.coordinateConvention) {
                                ForEach(ComputerUseCoordinateConvention.allCases) { conv in
                                    Text(conv.title).tag(conv)
                                }
                            }
                            .labelsHidden()
                            .frame(width: 210)
                        }
                        .padding(.horizontal, 14)
                        .frame(height: 40)
                        .help(draft.coordinateConvention.subtitle)

                        HairlineSeparator()

                        HStack(spacing: 10) {
                            Text("Grounding canvas")
                                .font(.system(size: 12.5, weight: .medium))
                                .foregroundStyle(SoteriaTheme.textPrimary)
                            Spacer()
                            if customResolutionEnabled {
                                TextField("W", text: $customWidthText)
                                    .textFieldStyle(.roundedBorder)
                                    .font(.system(size: 11.5, design: .monospaced))
                                    .frame(width: 58)
                                    .onChange(of: customWidthText) { _, val in
                                        if let parsed = Int(val), parsed > 0 { draft.groundingWidth = parsed }
                                    }
                                Text("×")
                                    .font(.system(size: 11))
                                    .foregroundStyle(SoteriaTheme.textTertiary)
                                TextField("H", text: $customHeightText)
                                    .textFieldStyle(.roundedBorder)
                                    .font(.system(size: 11.5, design: .monospaced))
                                    .frame(width: 58)
                                    .onChange(of: customHeightText) { _, val in
                                        if let parsed = Int(val), parsed > 0 { draft.groundingHeight = parsed }
                                    }
                            }
                            Picker("", selection: $customResolutionEnabled) {
                                Text("Auto").tag(false)
                                Text("Custom").tag(true)
                            }
                            .pickerStyle(.segmented)
                            .frame(width: 128)
                            .onChange(of: customResolutionEnabled) { _, enabled in
                                if enabled {
                                    draft.groundingWidth = max(320, Int(customWidthText) ?? 1440)
                                    draft.groundingHeight = max(240, Int(customHeightText) ?? 900)
                                    customWidthText = "\(draft.groundingWidth)"
                                    customHeightText = "\(draft.groundingHeight)"
                                } else {
                                    draft.groundingWidth = 0
                                    draft.groundingHeight = 0
                                }
                            }
                        }
                        .padding(.horizontal, 14)
                        .frame(height: 40)

                        HairlineSeparator()

                        HStack {
                            Text("Max actions / task")
                                .font(.system(size: 12.5, weight: .medium))
                                .foregroundStyle(SoteriaTheme.textPrimary)
                            Spacer()
                            HStack(spacing: 4) {
                                ForEach([10, 15, 20, 30, 45], id: \.self) { opt in
                                    let selected = draft.maxSteps == opt
                                    Button("\(opt)") {
                                        SoteriaHaptics.levelChange()
                                        draft.maxSteps = opt
                                    }
                                    .buttonStyle(TactileButtonStyle(cornerRadius: 6, hoverFill: selected ? nil : SoteriaTheme.hoverWash, pressedScale: 0.96))
                                    .font(.system(size: 11.5, weight: selected ? .semibold : .medium, design: .monospaced))
                                    .foregroundStyle(selected ? SoteriaTheme.accent : SoteriaTheme.textSecondary)
                                    .padding(.horizontal, 8)
                                    .padding(.vertical, 4)
                                    .background(selected ? SoteriaTheme.accentSoft : Color.clear, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
                                }
                            }
                        }
                        .padding(.horizontal, 14)
                        .frame(height: 38)

                        HairlineSeparator()

                        HStack {
                            Text("Screenshot history")
                                .font(.system(size: 12.5, weight: .medium))
                                .foregroundStyle(SoteriaTheme.textPrimary)
                            Spacer()
                            Stepper(value: $draft.maxTrajectoryLength, in: 1...8) {
                                Text("\(draft.maxTrajectoryLength) frames")
                                    .font(.system(size: 11.5, weight: .medium, design: .monospaced))
                                    .foregroundStyle(SoteriaTheme.textPrimary)
                                    .frame(width: 68, alignment: .trailing)
                            }
                        }
                        .padding(.horizontal, 14)
                        .frame(height: 38)

                        if let lines = snap?.reportLines, !lines.isEmpty {
                            HairlineSeparator()
                            Text(lines.joined(separator: "\n"))
                                .font(.system(size: 10.5, design: .monospaced))
                                .foregroundStyle(SoteriaTheme.textTertiary)
                                .textSelection(.enabled)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .padding(.horizontal, 14)
                                .padding(.vertical, 9)
                        }

                        HairlineSeparator()

                        HStack(spacing: 8) {
                            Button("Reset Defaults") {
                                Task {
                                    await state.resetComputerUseConfig()
                                    syncDraftFromState()
                                }
                            }
                            .buttonStyle(SoteriaSecondaryButtonStyle())
                            .disabled(state.isQualifyingComputerUse)

                            Spacer()

                            if hasUnsavedChanges {
                                Text("Unsaved")
                                    .font(.system(size: 11, weight: .medium))
                                    .foregroundStyle(SoteriaTheme.amber)
                                Button("Discard") { syncDraftFromState() }
                                    .buttonStyle(SoteriaSecondaryButtonStyle())
                            }

                            Button("Save") {
                                Task {
                                    if await state.saveComputerUseConfig(draft) {
                                        syncDraftFromState()
                                    }
                                }
                            }
                            .buttonStyle(SoteriaPrimaryButtonStyle())
                            .disabled(!hasUnsavedChanges || state.isQualifyingComputerUse)
                        }
                        .padding(.horizontal, 14)
                        .frame(height: 44)
                    }
                }
            }
        }
    }
}

// MARK: - Compact Provider + Ranked Model Role Selector

private struct ComputerUseRoleConfigurator: View {
    @EnvironmentObject var state: AppState

    let title: String
    let inheritLabel: String
    let roleKind: ComputerUseRoleKind
    @Binding var role: ComputerUseRoleSetting?
    var compact: Bool = false

    private enum SourceTag: Hashable {
        case inherit
        case profile(String)
        case localOllama
        case localVLLM
    }

    private var selectedSource: SourceTag {
        guard let role else { return .inherit }
        if let pid = role.profileID, !pid.isEmpty { return .profile(pid) }
        if let ep = role.endpoint?.lowercased() {
            return (ep.contains("11434") || role.providerKind == "ollama") ? .localOllama : .localVLLM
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

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 12) {
                Text(title)
                    .font(.system(size: compact ? 12 : 12.5, weight: .medium))
                    .foregroundStyle(SoteriaTheme.textPrimary)
                Spacer()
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
                    Text("Ollama (localhost:11434)").tag(SourceTag.localOllama)
                    Text("Local OpenAI / vLLM").tag(SourceTag.localVLLM)
                }
                .labelsHidden()
                .frame(width: 260)
            }

            if role != nil {
                HStack(spacing: 8) {
                    if selectedGroup != nil, !rankedModels.isEmpty {
                        Menu {
                            let visionReady = rankedModels.filter {
                                ComputerUseModelClassifier.classify($0, for: roleKind).isVisionReady
                            }
                            let others = rankedModels.filter {
                                !ComputerUseModelClassifier.classify($0, for: roleKind).isVisionReady
                            }
                            if !visionReady.isEmpty {
                                Section(roleKind == .grounder ? "Grounding & Vision" : "Vision") {
                                    ForEach(visionReady) { item in
                                        let suit = ComputerUseModelClassifier.classify(item, for: roleKind)
                                        Button("\(item.id) · \(suit.badgeLabel)") { role?.model = item.id }
                                    }
                                }
                            }
                            if !others.isEmpty {
                                Section("Other Models") {
                                    ForEach(others) { item in
                                        let suit = ComputerUseModelClassifier.classify(item, for: roleKind)
                                        Button("\(item.id) · \(suit.badgeLabel)") { role?.model = item.id }
                                    }
                                }
                            }
                        } label: {
                            HStack(spacing: 6) {
                                Text(role?.model.isEmpty == false ? (role?.model ?? "") : "Choose model…")
                                    .font(.system(size: 11.5, design: .monospaced))
                                    .foregroundStyle(SoteriaTheme.textPrimary)
                                    .lineLimit(1)
                                    .truncationMode(.middle)
                                Spacer()
                                Image(systemName: "chevron.up.chevron.down")
                                    .font(.system(size: 9, weight: .semibold))
                                    .foregroundStyle(SoteriaTheme.textTertiary)
                            }
                            .padding(.horizontal, 9)
                            .padding(.vertical, 5)
                            .overlay(
                                RoundedRectangle(cornerRadius: 6, style: .continuous)
                                    .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
                            )
                        }
                        .menuStyle(.borderlessButton)
                    } else if role?.profileID == nil {
                        TextField("Endpoint URL", text: Binding(
                            get: { role?.endpoint ?? "" },
                            set: { role?.endpoint = $0 }
                        ))
                        .textFieldStyle(.roundedBorder)
                        .font(.system(size: 11.5, design: .monospaced))
                        .frame(width: 220)
                    }

                    TextField("Model ID…", text: Binding(
                        get: { role?.model ?? "" },
                        set: { role?.model = $0 }
                    ))
                    .textFieldStyle(.roundedBorder)
                    .font(.system(size: 11.5, design: .monospaced))
                    .frame(maxWidth: selectedGroup == nil ? .infinity : 200)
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
                let countLabel = visionCount > 0 ? "\(visionCount)v/\(totalCount)" : "\(totalCount)"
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
}

private struct VoiceSettingsTextField: NSViewRepresentable {
    @Binding var text: String
    var placeholder: String = ""
    var isMonospaced: Bool = false

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeNSView(context: Context) -> NSTextField {
        let field = NSTextField()
        field.placeholderString = placeholder
        field.isBordered = false
        field.drawsBackground = false
        field.focusRingType = .none
        field.lineBreakMode = .byTruncatingTail
        field.usesSingleLineMode = true
        field.font = isMonospaced
            ? .monospacedSystemFont(ofSize: 11.5, weight: .regular)
            : .systemFont(ofSize: 12, weight: .regular)
        field.textColor = .labelColor
        field.stringValue = text
        field.delegate = context.coordinator
        return field
    }

    func updateNSView(_ nsView: NSTextField, context: Context) {
        context.coordinator.parent = self
        if nsView.placeholderString != placeholder {
            nsView.placeholderString = placeholder
        }
        if nsView.stringValue != text {
            nsView.stringValue = text
            if let editor = nsView.currentEditor() as? NSTextView, editor.string != text {
                editor.string = text
            }
        }
    }

    final class Coordinator: NSObject, NSTextFieldDelegate {
        var parent: VoiceSettingsTextField
        init(_ parent: VoiceSettingsTextField) { self.parent = parent }
        func controlTextDidChange(_ obj: Notification) {
            guard let field = obj.object as? NSTextField else { return }
            let next = (field.currentEditor() as? NSTextView)?.string ?? field.stringValue
            if parent.text != next {
                parent.text = next
            }
        }
    }
}
