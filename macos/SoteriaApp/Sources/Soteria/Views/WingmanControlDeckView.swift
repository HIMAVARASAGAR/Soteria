import AppKit
import CoreGraphics
import SwiftUI

/// Screen display entry derived from `NSScreen.screens` for the Wingman display target picker.
struct WingmanDisplayOption: Identifiable, Equatable {
    let id: CGDirectDisplayID
    let name: String
    let isMain: Bool

    static func currentDisplays() -> [WingmanDisplayOption] {
        let mainID = CGMainDisplayID()
        return NSScreen.screens.enumerated().map { idx, screen in
            let num = screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber
            let id = num.map { CGDirectDisplayID($0.uint32Value) } ?? mainID
            let name = screen.localizedName.trimmingCharacters(in: .whitespacesAndNewlines)
            return WingmanDisplayOption(
                id: id,
                name: name.isEmpty ? "Display \(idx + 1)" : name,
                isMain: id == mainID
            )
        }
    }
}

/// Compact 3-bar reactive waveform used in the live partial transcript pill and typing pill.
struct WingmanMiniWaveform: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let audioLevel: CGFloat
    let isActive: Bool
    var tint: Color = SoteriaTheme.wingmanAccent
    var maxHeight: CGFloat = 14

    private static let weights: [CGFloat] = [0.68, 1.0, 0.74]
    private static let phases: [Double] = [0.0, 1.4, 2.7]

    var body: some View {
        TimelineView(.animation(minimumInterval: 1.0 / 30.0, paused: reduceMotion || !isActive)) { context in
            let t = reduceMotion ? 0.0 : context.date.timeIntervalSinceReferenceDate
            let level = isActive ? min(1.0, max(0.0, audioLevel)) : 0.0
            HStack(spacing: 2) {
                ForEach(0..<3, id: \.self) { idx in
                    let breath = (reduceMotion || !isActive) ? 0.25 : (0.5 + 0.5 * sin(t * 4.2 + Self.phases[idx]))
                    let norm = min(1.0, (0.20 + 0.18 * breath + 0.72 * level)) * Self.weights[idx]
                    let h = max(3.0, min(maxHeight, 3.0 + norm * (maxHeight - 3.0)))
                    Capsule(style: .continuous)
                        .fill(tint)
                        .frame(width: 2.2, height: h)
                }
            }
            .frame(height: maxHeight)
            .animation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion), value: level)
        }
    }
}

/// Live partial transcript pill shown directly beneath the orb or typing capsule while speaking.
struct WingmanPartialTranscriptPill: View {
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.colorSchemeContrast) private var contrast
    @EnvironmentObject var state: AppState

    private var displayText: String {
        let trimmed = state.wingmanPartialTranscript.trimmingCharacters(in: .whitespacesAndNewlines)
        if !trimmed.isEmpty { return trimmed }
        if state.voice.isTranscribing { return "Transcribing…" }
        return "Listening…"
    }

    private var engineShortLabel: String {
        let label = state.wingmanSTTEngineLabel.trimmingCharacters(in: .whitespacesAndNewlines)
        return label.isEmpty ? state.wingmanSTTEngine.shortLabel : label
    }

    var body: some View {
        HStack(spacing: 8) {
            if state.voice.isTranscribing && state.wingmanPartialTranscript.isEmpty {
                ProgressView()
                    .controlSize(.mini)
                    .scaleEffect(0.75)
            } else {
                WingmanMiniWaveform(
                    audioLevel: state.dictationAudioLevel,
                    isActive: (state.isDictating || state.voice.isSpeechDetected) && !state.isWingmanMuted,
                    tint: SoteriaTheme.wingmanAccent,
                    maxHeight: 13
                )
            }

            Text(displayText)
                .font(.system(size: 12.5, weight: state.wingmanPartialTranscript.isEmpty ? .regular : .medium))
                .foregroundStyle(state.wingmanPartialTranscript.isEmpty ? SoteriaTheme.textSecondary : SoteriaTheme.textPrimary)
                .lineLimit(2)
                .truncationMode(.head)
                .frame(maxWidth: 300, alignment: .leading)

            Text(engineShortLabel)
                .font(.system(size: 10, weight: .semibold))
                .foregroundStyle(SoteriaTheme.wingmanAccent)
                .padding(.horizontal, 6.5)
                .padding(.vertical, 2)
                .background(SoteriaTheme.wingmanAccent.opacity(0.14), in: Capsule())
                .lineLimit(1)
                .fixedSize()

            Button {
                SoteriaHaptics.alignment()
                state.discardWingmanPartialTranscript()
            } label: {
                Image(systemName: "xmark")
                    .font(.system(size: 9, weight: .bold))
                    .foregroundStyle(SoteriaTheme.textSecondary)
                    .frame(width: 18, height: 18)
                    .background(SoteriaTheme.surfaceHover, in: Circle())
            }
            .buttonStyle(TactileButtonStyle(cornerRadius: 9, hoverFill: SoteriaTheme.selectedWash, pressedScale: 0.90))
            .help("Discard current utterance")
        }
        .padding(.leading, 12)
        .padding(.trailing, 8)
        .padding(.vertical, 7)
        .soteriaMaterialSurface(role: .floating, in: RoundedRectangle(cornerRadius: 16, style: .continuous), showBorder: false)
        .overlay(
            RoundedRectangle(cornerRadius: 16, style: .continuous)
                .strokeBorder(
                    SoteriaTheme.hairlineColor(contrast: contrast, strong: colorScheme == .light),
                    lineWidth: contrast == .increased ? 1.2 : 0.9
                )
        )
        .shadow(color: SoteriaTheme.ambientShadowColor(isDark: colorScheme == .dark), radius: 12, x: 0, y: 4)
    }
}

/// Skydive + Codex inspired quick-control deck expandable on hover/chevron/`⌘.`.
struct WingmanQuickControlDeck: View {
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.colorSchemeContrast) private var contrast
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @EnvironmentObject var state: AppState
    @ObservedObject var voice: VoiceDictationManager

    @State private var displays: [WingmanDisplayOption] = WingmanDisplayOption.currentDisplays()
    @State private var pttPressed = false
    @Namespace private var inputModeNS

    private var isTaskActive: Bool {
        state.wingmanTaskPhase == .running || state.wingmanTaskPhase == .paused || state.isWingmanStreaming
    }

    private func engineReady(_ engine: WingmanSTTEngine) -> Bool {
        let st = state.wingmanSTTStatus
        switch engine {
        case .appleEnhanced: return st.appleEnhanced
        case .appleOnDevice: return st.appleOnDevice
        case .cloudWhisper: return st.cloudWhisperReady
        case .localWhisper: return st.localWhisperReady
        }
    }

    private var activeMicLabel: String {
        if let id = state.wingmanSelectedMicID,
           let match = voice.availableMicrophones.first(where: { $0.id == id }) {
            return match.name
        }
        if let def = voice.availableMicrophones.first(where: { $0.isDefault }) {
            return def.name
        }
        return "Default Mic"
    }

    private var activeDisplayLabel: String {
        if state.wingmanTargetDisplayID == 0 {
            return "Auto"
        }
        return displays.first(where: { $0.id == state.wingmanTargetDisplayID })?.name ?? "Display"
    }

    var body: some View {
        VStack(spacing: 8) {
            // Row 1: Primary transport (Mute, Pause/Resume, Stop) + Input Mode switcher
            HStack(spacing: 6) {
                // Mute / Unmute Mic (⌘M)
                Button {
                    SoteriaHaptics.alignment()
                    state.toggleWingmanMute()
                } label: {
                    HStack(spacing: 5) {
                        Image(systemName: state.isWingmanMuted ? "mic.slash.fill" : "mic.fill")
                            .font(.system(size: 10.5, weight: .semibold))
                        Text(state.isWingmanMuted ? "Muted" : "Live")
                            .font(.system(size: 11, weight: .semibold))
                            .lineLimit(1)
                    }
                    .foregroundStyle(state.isWingmanMuted ? SoteriaTheme.danger : SoteriaTheme.textPrimary)
                    .padding(.horizontal, 9)
                    .padding(.vertical, 5)
                    .background(
                        state.isWingmanMuted ? SoteriaTheme.dangerSoft : SoteriaTheme.surfaceHover,
                        in: Capsule()
                    )
                    .overlay(
                        Capsule()
                            .strokeBorder(
                                state.isWingmanMuted ? SoteriaTheme.danger.opacity(0.45) : SoteriaTheme.hairline,
                                lineWidth: 0.8
                            )
                    )
                }
                .buttonStyle(TactileButtonStyle(cornerRadius: 12, hoverFill: nil, pressedScale: 0.95))
                .help(state.isWingmanMuted ? "Unmute microphone (⌘M)" : "Mute microphone (⌘M)")

                // Pause / Resume Task (live whenever running or paused)
                if isTaskActive {
                    Button {
                        SoteriaHaptics.alignment()
                        state.toggleWingmanPauseResume()
                    } label: {
                        HStack(spacing: 4) {
                            Image(systemName: state.wingmanTaskPhase == .paused ? "play.fill" : "pause.fill")
                                .font(.system(size: 9.5, weight: .bold))
                            Text(state.wingmanTaskPhase == .paused ? "Resume" : "Pause")
                                .font(.system(size: 11, weight: .semibold))
                                .lineLimit(1)
                        }
                        .foregroundStyle(state.wingmanTaskPhase == .paused ? SoteriaTheme.wingmanAccent : SoteriaTheme.textPrimary)
                        .padding(.horizontal, 9)
                        .padding(.vertical, 5)
                        .background(
                            state.wingmanTaskPhase == .paused ? SoteriaTheme.wingmanAccent.opacity(0.16) : SoteriaTheme.surfaceHover,
                            in: Capsule()
                        )
                    }
                    .buttonStyle(TactileButtonStyle(cornerRadius: 12, hoverFill: nil, pressedScale: 0.95))
                    .help(state.wingmanTaskPhase == .paused ? "Resume task" : "Pause task")
                }

                // High-contrast Stop (Esc)
                Button {
                    SoteriaHaptics.alignment()
                    if state.isWingmanStreaming || state.wingmanTaskPhase == .running || state.wingmanTaskPhase == .paused {
                        Task { await state.cancelWingmanTurn() }
                    } else {
                        state.exitWingman(expandMainWindow: false)
                    }
                } label: {
                    HStack(spacing: 4) {
                        Image(systemName: "stop.fill")
                            .font(.system(size: 8.5, weight: .bold))
                        Text("Stop")
                            .font(.system(size: 11, weight: .semibold))
                    }
                    .foregroundStyle(SoteriaTheme.invertedInk)
                    .padding(.horizontal, 9)
                    .padding(.vertical, 5)
                    .background(SoteriaTheme.textPrimary, in: Capsule())
                }
                .buttonStyle(TactileButtonStyle(cornerRadius: 12, hoverFill: nil, pressedScale: 0.95))
                .help("Stop active task (Esc × 2) or close Wingman")

                Spacer(minLength: 6)

                // Segmented Input Mode Switcher: Hands-Free | PTT | Type
                HStack(spacing: 2) {
                    ForEach(WingmanInputMode.allCases) { mode in
                        let selected = (state.wingmanInputMode == mode)
                        Button {
                            SoteriaHaptics.levelChange()
                            withAnimation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion)) {
                                state.setWingmanInputMode(mode)
                            }
                        } label: {
                            Text(mode.label)
                                .font(.system(size: 10.5, weight: selected ? .semibold : .medium))
                                .foregroundStyle(selected ? SoteriaTheme.textPrimary : SoteriaTheme.textSecondary)
                                .padding(.horizontal, 8)
                                .padding(.vertical, 4)
                                .background {
                                    if selected {
                                        Capsule()
                                            .fill(SoteriaTheme.elevated)
                                            .overlay(Capsule().strokeBorder(SoteriaTheme.hairline, lineWidth: 0.7))
                                            .matchedGeometryEffect(id: "wingman-input-mode", in: inputModeNS)
                                    }
                                }
                                .lineLimit(1)
                                .fixedSize()
                        }
                        .buttonStyle(.plain)
                    }
                }
                .padding(2)
                .background(SoteriaTheme.surfaceHover, in: Capsule())
            }

            // Hold-to-Talk affordance strip when PTT mode is active
            if state.wingmanInputMode == .pushToTalk {
                let speaking = pttPressed || voice.isPushToTalkActive
                HStack(spacing: 7) {
                    if speaking {
                        WingmanMiniWaveform(
                            audioLevel: state.dictationAudioLevel,
                            isActive: true,
                            tint: SoteriaTheme.wingmanAccent,
                            maxHeight: 12
                        )
                    } else {
                        Image(systemName: "mic.fill")
                            .font(.system(size: 10.5, weight: .semibold))
                            .foregroundStyle(SoteriaTheme.wingmanAccent)
                    }
                    Text(speaking ? "Release to send…" : "Hold to speak")
                        .font(.system(size: 11.5, weight: .semibold))
                        .foregroundStyle(speaking ? SoteriaTheme.wingmanAccent : SoteriaTheme.textPrimary)
                }
                .frame(maxWidth: .infinity)
                .padding(.vertical, 6)
                .background(
                    speaking ? SoteriaTheme.wingmanAccent.opacity(0.18) : SoteriaTheme.surfaceHover,
                    in: RoundedRectangle(cornerRadius: 10, style: .continuous)
                )
                .overlay(
                    RoundedRectangle(cornerRadius: 10, style: .continuous)
                        .strokeBorder(
                            speaking ? SoteriaTheme.wingmanAccent.opacity(0.55) : SoteriaTheme.hairline,
                            lineWidth: 0.9
                        )
                )
                .contentShape(Rectangle())
                .gesture(
                    DragGesture(minimumDistance: 0)
                        .onChanged { _ in
                            if !pttPressed {
                                pttPressed = true
                                SoteriaHaptics.alignment()
                                state.pushToTalkBegan()
                            }
                        }
                        .onEnded { _ in
                            if pttPressed {
                                pttPressed = false
                                state.pushToTalkEnded()
                            }
                        }
                )
                .transition(.opacity.combined(with: .move(edge: .top)))
            }

            Rectangle()
                .fill(SoteriaTheme.hairline)
                .frame(height: 0.8)

            // Row 2: Mic, STT Engine, TTS, Overlays, Display Target, Activity Drawer, New Session, Voice Settings
            HStack(spacing: 4) {
                // Microphone Picker Menu
                Menu {
                    Button {
                        state.selectWingmanMicrophone(nil)
                    } label: {
                        HStack {
                            Text("System Default")
                            if state.wingmanSelectedMicID == nil { Image(systemName: "checkmark") }
                        }
                    }
                    if !voice.availableMicrophones.isEmpty {
                        Divider()
                        ForEach(voice.availableMicrophones) { mic in
                            Button {
                                state.selectWingmanMicrophone(mic.id)
                            } label: {
                                let label = mic.isDefault ? "\(mic.name) (Default)" : mic.name
                                if state.wingmanSelectedMicID == mic.id {
                                    Label(label, systemImage: "checkmark")
                                } else {
                                    Text(label)
                                }
                            }
                        }
                    }
                    Divider()
                    Button("Refresh Microphones") {
                        voice.refreshAvailableMicrophones()
                    }
                } label: {
                    deckChipLabel(icon: "mic", text: activeMicLabel, maxTextWidth: 88)
                }
                .menuStyle(.borderlessButton)
                .menuIndicator(.hidden)
                .fixedSize()
                .help("Choose input microphone")

                // STT Engine Picker Menu with readiness status dot
                Menu {
                    ForEach(WingmanSTTEngine.allCases) { engine in
                        let ready = engineReady(engine)
                        Button {
                            SoteriaHaptics.levelChange()
                            state.setWingmanSTTEngine(engine)
                        } label: {
                            let suffix = ready ? "" : " (Setup needed)"
                            let title = "\(engine.label)\(suffix)"
                            if state.wingmanSTTEngine == engine {
                                Label(title, systemImage: "checkmark")
                            } else {
                                Text(title)
                            }
                        }
                    }
                    Divider()
                    Button("Refresh Engine Status") {
                        Task { await state.refreshWingmanSTTStatus() }
                    }
                } label: {
                    HStack(spacing: 4.5) {
                        Circle()
                            .fill(engineReady(state.wingmanSTTEngine) ? SoteriaTheme.success : SoteriaTheme.warning)
                            .frame(width: 5.5, height: 5.5)
                        Text(state.wingmanSTTEngine.shortLabel)
                            .font(.system(size: 10.5, weight: .medium))
                            .foregroundStyle(SoteriaTheme.textPrimary)
                            .lineLimit(1)
                            .truncationMode(.tail)
                            .frame(maxWidth: 74, alignment: .leading)
                    }
                    .padding(.horizontal, 7)
                    .padding(.vertical, 4)
                    .background(SoteriaTheme.surfaceHover, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                }
                .menuStyle(.borderlessButton)
                .menuIndicator(.hidden)
                .fixedSize()
                .help("Choose speech-to-text engine")

                // Display Target Picker (multi-display via NSScreen.screens)
                Menu {
                    Button {
                        state.selectWingmanTargetDisplay(0)
                    } label: {
                        if state.wingmanTargetDisplayID == 0 {
                            Label("Automatic", systemImage: "checkmark")
                        } else {
                            Text("Automatic")
                        }
                    }
                    Divider()
                    ForEach(displays) { display in
                        Button {
                            state.selectWingmanTargetDisplay(display.id)
                        } label: {
                            let title = display.isMain ? "\(display.name) (Main)" : display.name
                            if state.wingmanTargetDisplayID == display.id {
                                Label(title, systemImage: "checkmark")
                            } else {
                                Text(title)
                            }
                        }
                    }
                } label: {
                    deckChipLabel(icon: "display", text: activeDisplayLabel, maxTextWidth: 60)
                }
                .menuStyle(.borderlessButton)
                .menuIndicator(.hidden)
                .fixedSize()
                .onAppear { displays = WingmanDisplayOption.currentDisplays() }
                .help("Target display for Wingman")

                Spacer(minLength: 4)

                // TTS Voice Reply toggle
                deckIconButton(
                    icon: state.wingmanTTSEnabled ? "speaker.wave.2" : "speaker.slash",
                    isActive: state.wingmanTTSEnabled,
                    help: state.wingmanTTSEnabled ? "Mute spoken replies" : "Enable spoken replies"
                ) {
                    SoteriaHaptics.alignment()
                    state.toggleWingmanTTS()
                }

                // Screen Overlay / Annotations toggle
                deckIconButton(
                    icon: state.wingmanOverlayVisible ? "cursorarrow.motionlines" : "eye.slash",
                    isActive: state.wingmanOverlayVisible,
                    help: state.wingmanOverlayVisible ? "Hide pointer & highlights" : "Show pointer & highlights"
                ) {
                    SoteriaHaptics.alignment()
                    state.toggleWingmanOverlayVisibility()
                }

                // Activity & Transcript Drawer toggle
                deckIconButton(
                    icon: "list.bullet.rectangle",
                    isActive: state.wingmanShowTranscriptDrawer,
                    help: "Toggle activity & transcript drawer"
                ) {
                    SoteriaHaptics.alignment()
                    state.toggleWingmanTranscriptDrawer()
                }

                // New Session
                deckIconButton(
                    icon: "square.and.pencil",
                    isActive: false,
                    help: "Start a new Wingman session"
                ) {
                    SoteriaHaptics.alignment()
                    state.startNewWingmanSession()
                }

                // Voice Settings deep-link
                deckIconButton(
                    icon: "gearshape",
                    isActive: false,
                    help: "Open Voice & Transcription settings"
                ) {
                    SoteriaHaptics.alignment()
                    state.openVoiceSettings()
                }
            }
        }
        .padding(.horizontal, 11)
        .padding(.vertical, 9)
        .soteriaMaterialSurface(role: .popover, in: RoundedRectangle(cornerRadius: 18, style: .continuous), showBorder: false)
        .overlay(
            RoundedRectangle(cornerRadius: 18, style: .continuous)
                .strokeBorder(
                    SoteriaTheme.hairlineColor(contrast: contrast, strong: colorScheme == .light),
                    lineWidth: contrast == .increased ? 1.2 : 0.9
                )
        )
        .shadow(color: SoteriaTheme.ambientShadowColor(isDark: colorScheme == .dark), radius: 16, x: 0, y: 6)
        .animation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion), value: state.wingmanInputMode)
        .animation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion), value: isTaskActive)
        .onAppear {
            voice.refreshAvailableMicrophones()
            displays = WingmanDisplayOption.currentDisplays()
        }
    }

    private func deckChipLabel(icon: String, text: String, maxTextWidth: CGFloat) -> some View {
        HStack(spacing: 4) {
            Image(systemName: icon)
                .font(.system(size: 10, weight: .medium))
                .foregroundStyle(SoteriaTheme.textSecondary)
            Text(text)
                .font(.system(size: 10.5, weight: .medium))
                .foregroundStyle(SoteriaTheme.textPrimary)
                .lineLimit(1)
                .truncationMode(.tail)
                .frame(maxWidth: maxTextWidth, alignment: .leading)
        }
        .padding(.horizontal, 7)
        .padding(.vertical, 4)
        .background(SoteriaTheme.surfaceHover, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
    }

    private func deckIconButton(
        icon: String,
        isActive: Bool,
        help: String,
        action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            Image(systemName: icon)
                .font(.system(size: 11, weight: .medium))
                .foregroundStyle(isActive ? SoteriaTheme.wingmanAccent : SoteriaTheme.textSecondary)
                .frame(width: 24, height: 24)
                .contentShape(Rectangle())
        }
        .buttonStyle(
            TactileButtonStyle(
                cornerRadius: 7,
                isActive: isActive,
                activeFill: SoteriaTheme.wingmanAccent.opacity(0.14)
            )
        )
        .help(help)
    }
}

/// Codex-style scrollable Activity & Transcript Drawer with Retry, Edit & Resend,
/// inline Approval / Error recovery cards, Clear Session, and shortcut legend footer.
struct WingmanActivityDrawerView: View {
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.colorSchemeContrast) private var contrast
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @EnvironmentObject var state: AppState

    private var lastRetryableUserEntry: WingmanTranscriptEntry? {
        state.wingmanTranscriptHistory.last(where: { $0.role == .user && $0.canRetry })
            ?? state.wingmanTranscriptHistory.last(where: { $0.role == .user })
    }

    private var statusBadgeColor: Color {
        if state.isWingmanMuted { return SoteriaTheme.danger }
        switch state.wingmanTaskPhase {
        case .running: return SoteriaTheme.wingmanAccent
        case .paused: return SoteriaTheme.warning
        case .waitingInput: return SoteriaTheme.warning
        case .listening: return SoteriaTheme.success
        case .idle: return SoteriaTheme.textTertiary
        }
    }

    private var statusBadgeLabel: String {
        if state.isWingmanMuted && state.wingmanTaskPhase != .running { return "Muted" }
        switch state.wingmanTaskPhase {
        case .running: return "Working"
        case .paused: return "Paused"
        case .waitingInput: return "Approval"
        case .listening: return "Listening"
        case .idle: return "Ready"
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            // Header
            HStack(spacing: 8) {
                Text("Activity & Transcript")
                    .font(.system(size: 12.5, weight: .semibold))
                    .foregroundStyle(SoteriaTheme.textPrimary)

                HStack(spacing: 4) {
                    Circle()
                        .fill(statusBadgeColor)
                        .frame(width: 5.5, height: 5.5)
                    Text(statusBadgeLabel)
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(SoteriaTheme.textSecondary)
                }
                .padding(.horizontal, 7)
                .padding(.vertical, 2)
                .background(SoteriaTheme.surfaceHover, in: Capsule())

                Spacer()

                if !state.wingmanTranscriptHistory.isEmpty {
                    Button {
                        SoteriaHaptics.alignment()
                        state.clearWingmanTranscriptHistory()
                    } label: {
                        Text("Clear Session")
                            .font(.system(size: 10.5, weight: .medium))
                            .foregroundStyle(SoteriaTheme.textSecondary)
                            .padding(.horizontal, 8)
                            .padding(.vertical, 3.5)
                            .background(SoteriaTheme.surfaceHover, in: Capsule())
                    }
                    .buttonStyle(TactileButtonStyle(cornerRadius: 10, hoverFill: SoteriaTheme.selectedWash, pressedScale: 0.96))
                }

                Button {
                    SoteriaHaptics.alignment()
                    state.toggleWingmanTranscriptDrawer()
                } label: {
                    Image(systemName: "xmark")
                        .font(.system(size: 9.5, weight: .bold))
                        .foregroundStyle(SoteriaTheme.textSecondary)
                        .frame(width: 20, height: 20)
                        .background(SoteriaTheme.surfaceHover, in: Circle())
                }
                .buttonStyle(TactileButtonStyle(cornerRadius: 10, hoverFill: SoteriaTheme.selectedWash, pressedScale: 0.92))
                .help("Close Activity & Transcript drawer")
            }

            // Inline Approval Card
            if let approval = state.wingmanPendingApproval {
                VStack(alignment: .leading, spacing: 7) {
                    HStack(spacing: 6) {
                        Image(systemName: "hand.raised.fill")
                            .font(.system(size: 11))
                            .foregroundStyle(SoteriaTheme.warning)
                        Text(approval.headline)
                            .font(.system(size: 12, weight: .semibold))
                            .foregroundStyle(SoteriaTheme.textPrimary)
                            .lineLimit(1)
                    }
                    if !approval.targetPreview.isEmpty {
                        Text(approval.targetPreview)
                            .font(.system(size: 10.5, design: .monospaced))
                            .foregroundStyle(SoteriaTheme.textSecondary)
                            .lineLimit(2)
                    }
                    HStack(spacing: 6) {
                        Button("Allow") {
                            Task { await state.respondToWingmanApproval(choice: "allow_once") }
                        }
                        .buttonStyle(SoteriaPrimaryButtonStyle())

                        if approval.allowSession {
                            Button("Always Allow") {
                                Task { await state.respondToWingmanApproval(choice: approval.sessionChoice) }
                            }
                            .buttonStyle(SoteriaSecondaryButtonStyle())
                        }

                        Button("Deny") {
                            Task { await state.respondToWingmanApproval(choice: "deny") }
                        }
                        .buttonStyle(SoteriaSecondaryButtonStyle())
                        Spacer()
                    }
                }
                .padding(10)
                .background(SoteriaTheme.warningSoft, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 12, style: .continuous)
                        .strokeBorder(SoteriaTheme.warning.opacity(0.45), lineWidth: 1)
                )
            }

            // Scrollable Timeline
            if state.wingmanTranscriptHistory.isEmpty && state.wingmanErrorMessage == nil {
                VStack(spacing: 6) {
                    Image(systemName: "waveform.and.magnifyingglass")
                        .font(.system(size: 20, weight: .light))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                    Text("No activity in this session yet")
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(SoteriaTheme.textSecondary)
                    Text("Speak or type a command to see transcripts, actions, and timings here.")
                        .font(.system(size: 11))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                        .multilineTextAlignment(.center)
                }
                .frame(maxWidth: .infinity)
                .padding(.vertical, 20)
            } else {
                ScrollViewReader { proxy in
                    ScrollView(.vertical, showsIndicators: true) {
                        LazyVStack(alignment: .leading, spacing: 6) {
                            ForEach(state.wingmanTranscriptHistory) { entry in
                                WingmanTranscriptRow(
                                    entry: entry,
                                    onRetry: { state.retryWingmanUtterance(entry) },
                                    onEditResend: { state.editAndResendWingmanUtterance(entry) },
                                    fallbackRetryEntry: lastRetryableUserEntry
                                )
                                .id(entry.id)
                            }
                        }
                        .padding(.vertical, 2)
                    }
                    .frame(maxHeight: 270)
                    .onChange(of: state.wingmanTranscriptHistory.count) { _, _ in
                        if let last = state.wingmanTranscriptHistory.last {
                            withAnimation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion)) {
                                proxy.scrollTo(last.id, anchor: .bottom)
                            }
                        }
                    }
                }
            }

            Rectangle()
                .fill(SoteriaTheme.hairline)
                .frame(height: 0.8)

            // Keyboard shortcut legend footer
            HStack(spacing: 10) {
                shortcutLegendItem("⌃Space", "Toggle")
                shortcutLegendItem("⌘D", "Orb")
                shortcutLegendItem("⌘M", "Mute")
                shortcutLegendItem("⌘.", "Deck")
                shortcutLegendItem("Esc×2", "Stop")
                Spacer(minLength: 0)
            }
        }
        .padding(12)
        .soteriaMaterialSurface(role: .popover, in: RoundedRectangle(cornerRadius: 18, style: .continuous), showBorder: false)
        .overlay(
            RoundedRectangle(cornerRadius: 18, style: .continuous)
                .strokeBorder(
                    SoteriaTheme.hairlineColor(contrast: contrast, strong: colorScheme == .light),
                    lineWidth: contrast == .increased ? 1.2 : 0.9
                )
        )
        .shadow(color: SoteriaTheme.ambientShadowColor(isDark: colorScheme == .dark), radius: 18, x: 0, y: 7)
    }

    private func shortcutLegendItem(_ keys: String, _ label: String) -> some View {
        HStack(spacing: 3.5) {
            Text(keys)
                .font(.system(size: 9.5, weight: .semibold, design: .monospaced))
                .foregroundStyle(SoteriaTheme.textSecondary)
                .padding(.horizontal, 4.5)
                .padding(.vertical, 1.5)
                .background(SoteriaTheme.surfaceHover, in: RoundedRectangle(cornerRadius: 4, style: .continuous))
            Text(label)
                .font(.system(size: 9.5))
                .foregroundStyle(SoteriaTheme.textTertiary)
        }
    }
}

private struct WingmanTranscriptRow: View {
    let entry: WingmanTranscriptEntry
    let onRetry: () -> Void
    let onEditResend: () -> Void
    let fallbackRetryEntry: WingmanTranscriptEntry?
    @EnvironmentObject var state: AppState
    @State private var isHovering = false

    private static let timeFormatter: DateFormatter = {
        let f = DateFormatter()
        f.dateFormat = "HH:mm:ss"
        return f
    }()

    var body: some View {
        switch entry.role {
        case .user:
            VStack(alignment: .leading, spacing: 4) {
                HStack(alignment: .top, spacing: 6) {
                    Image(systemName: entry.engine != nil ? "mic.fill" : "text.cursor")
                        .font(.system(size: 10, weight: .medium))
                        .foregroundStyle(SoteriaTheme.wingmanAccent)
                        .padding(.top, 2)
                    Text(entry.text)
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(SoteriaTheme.textPrimary)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .textSelection(.enabled)
                }
                HStack(spacing: 6) {
                    if let engine = entry.engine, !engine.isEmpty {
                        Text(engine)
                            .font(.system(size: 9.5, weight: .semibold))
                            .foregroundStyle(SoteriaTheme.wingmanAccent)
                            .padding(.horizontal, 5.5)
                            .padding(.vertical, 1.5)
                            .background(SoteriaTheme.wingmanAccent.opacity(0.12), in: Capsule())
                    }
                    if let ms = entry.latencyMs, ms > 0 {
                        Text("\(ms)ms")
                            .font(.system(size: 9.5, weight: .medium, design: .monospaced))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                    }
                    Text(Self.timeFormatter.string(from: entry.timestamp))
                        .font(.system(size: 9.5, design: .monospaced))
                        .foregroundStyle(SoteriaTheme.textTertiary)

                    Spacer(minLength: 4)

                    if isHovering || entry.canRetry {
                        HStack(spacing: 4) {
                            Button(action: onRetry) {
                                Label("Retry", systemImage: "arrow.clockwise")
                                    .font(.system(size: 10, weight: .medium))
                                    .foregroundStyle(SoteriaTheme.textSecondary)
                                    .padding(.horizontal, 6)
                                    .padding(.vertical, 2)
                                    .background(SoteriaTheme.elevated, in: Capsule())
                            }
                            .buttonStyle(.plain)

                            Button(action: onEditResend) {
                                Label("Edit", systemImage: "square.and.pencil")
                                    .font(.system(size: 10, weight: .medium))
                                    .foregroundStyle(SoteriaTheme.textSecondary)
                                    .padding(.horizontal, 6)
                                    .padding(.vertical, 2)
                                    .background(SoteriaTheme.elevated, in: Capsule())
                            }
                            .buttonStyle(.plain)
                        }
                        .opacity(isHovering ? 1.0 : 0.72)
                    }
                }
            }
            .padding(.horizontal, 9)
            .padding(.vertical, 7)
            .background(SoteriaTheme.surfaceHover, in: RoundedRectangle(cornerRadius: 11, style: .continuous))
            .onHover { isHovering = $0 }

        case .assistant:
            VStack(alignment: .leading, spacing: 3) {
                Text(entry.text)
                    .font(.system(size: 11.5))
                    .foregroundStyle(SoteriaTheme.textPrimary.opacity(0.92))
                    .textSelection(.enabled)
                HStack(spacing: 6) {
                    Text("Wingman")
                        .font(.system(size: 9.5, weight: .semibold))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                    if let ms = entry.latencyMs, ms > 0 {
                        Text("\(ms)ms")
                            .font(.system(size: 9.5, design: .monospaced))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                    }
                    Text(Self.timeFormatter.string(from: entry.timestamp))
                        .font(.system(size: 9.5, design: .monospaced))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                }
            }
            .padding(.horizontal, 9)
            .padding(.vertical, 6)

        case .action:
            HStack(spacing: 6) {
                Image(systemName: "cursorarrow.click.2")
                    .font(.system(size: 9.5, weight: .medium))
                    .foregroundStyle(SoteriaTheme.textTertiary)
                Text(entry.text)
                    .font(.system(size: 11, design: .monospaced))
                    .foregroundStyle(SoteriaTheme.textSecondary)
                    .lineLimit(1)
                    .truncationMode(.tail)
                Spacer(minLength: 4)
                if let app = entry.targetApp, !app.isEmpty {
                    Text(app)
                        .font(.system(size: 9.5, weight: .medium))
                        .foregroundStyle(SoteriaTheme.textSecondary)
                        .padding(.horizontal, 5.5)
                        .padding(.vertical, 1.5)
                        .background(SoteriaTheme.surfaceHover, in: Capsule())
                        .lineLimit(1)
                }
                if let ms = entry.latencyMs, ms > 0 {
                    Text("\(ms)ms")
                        .font(.system(size: 9.5, weight: .medium, design: .monospaced))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                }
            }
            .padding(.horizontal, 9)
            .padding(.vertical, 3.5)

        case .error:
            VStack(alignment: .leading, spacing: 5) {
                HStack(spacing: 6) {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .font(.system(size: 10.5))
                        .foregroundStyle(SoteriaTheme.danger)
                    if let kind = entry.errorKind, !kind.isEmpty {
                        Text(kind.replacingOccurrences(of: "_", with: " ").capitalized)
                            .font(.system(size: 9.5, weight: .semibold))
                            .foregroundStyle(SoteriaTheme.danger)
                            .padding(.horizontal, 5.5)
                            .padding(.vertical, 1.5)
                            .background(SoteriaTheme.danger.opacity(0.14), in: Capsule())
                    }
                    Spacer()
                    if let retryTarget = entry.canRetry ? entry : fallbackRetryEntry {
                        Button {
                            SoteriaHaptics.alignment()
                            state.retryWingmanUtterance(retryTarget)
                        } label: {
                            Label("Retry", systemImage: "arrow.clockwise")
                                .font(.system(size: 10, weight: .semibold))
                                .foregroundStyle(SoteriaTheme.danger)
                        }
                        .buttonStyle(.plain)
                    }
                }
                Text(entry.text)
                    .font(.system(size: 11.5))
                    .foregroundStyle(SoteriaTheme.textPrimary)
                    .textSelection(.enabled)
            }
            .padding(.horizontal, 9)
            .padding(.vertical, 7)
            .background(SoteriaTheme.dangerSoft, in: RoundedRectangle(cornerRadius: 11, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: 11, style: .continuous)
                    .strokeBorder(SoteriaTheme.danger.opacity(0.35), lineWidth: 0.9)
            )
        }
    }
}
