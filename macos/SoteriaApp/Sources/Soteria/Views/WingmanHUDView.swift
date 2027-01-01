import AppKit
import SwiftUI

/// Analytic, non-self-intersecting 6-lobed scalloped cloud contour with optional inner
/// negative-space rounded-pointer cutout (used for both the monochrome sidebar launcher icon
/// and the 3D translucent sky-blue floating Cloud Orb).
public struct WingmanScallopedCloudShape: Shape {
    public var includePointerCutout: Bool

    public init(includePointerCutout: Bool = false) {
        self.includePointerCutout = includePointerCutout
    }

    public static func makeCloudCGPath(in rect: CGRect, includePointerCutout: Bool) -> CGPath {
        let s = min(rect.width, rect.height)
        guard s > 2 else {
            return CGPath(ellipseIn: rect, transform: nil)
        }
        let cx = rect.midX
        let cy = rect.midY

        // 6 overlapping circular lobes solved analytically at their exact outer intersections
        // so the outer perimeter is a single simple closed curve with zero internal overlaps.
        let lobeCount = 6
        let ringR = s * 0.205
        let lobeR = s * 0.268
        let baseRotation: CGFloat = -0.24 // subtle organic tilt (~ -13.7 deg)

        var centers: [CGPoint] = []
        centers.reserveCapacity(lobeCount)
        for i in 0..<lobeCount {
            let theta = baseRotation + CGFloat(i) * (.pi * 2.0 / CGFloat(lobeCount))
            centers.append(CGPoint(
                x: cx + ringR * cos(theta),
                y: cy + ringR * sin(theta)
            ))
        }

        // Exact outer intersection valley V[i] between circle i and circle (i + 1) % 6
        var valleys: [CGPoint] = []
        valleys.reserveCapacity(lobeCount)
        for i in 0..<lobeCount {
            let c0 = centers[i]
            let c1 = centers[(i + 1) % lobeCount]
            let mx = (c0.x + c1.x) * 0.5
            let my = (c0.y + c1.y) * 0.5
            let halfChord = hypot(c1.x - c0.x, c1.y - c0.y) * 0.5
            let h = sqrt(max(0, lobeR * lobeR - halfChord * halfChord))
            let dx = mx - cx
            let dy = my - cy
            let dLen = max(0.0001, hypot(dx, dy))
            valleys.append(CGPoint(
                x: mx + (dx / dLen) * h,
                y: my + (dy / dLen) * h
            ))
        }

        let path = CGMutablePath()
        for i in 0..<lobeCount {
            let c = centers[i]
            let vPrev = valleys[(i + lobeCount - 1) % lobeCount]
            let vNext = valleys[i]
            let startAngle = atan2(vPrev.y - c.y, vPrev.x - c.x)
            let endAngle = atan2(vNext.y - c.y, vNext.x - c.x)
            if i == 0 {
                path.move(to: vPrev)
            }
            path.addArc(
                center: c,
                radius: lobeR,
                startAngle: startAngle,
                endAngle: endAngle,
                clockwise: false
            )
        }
        path.closeSubpath()

        if includePointerCutout {
            // Miniature rounded bulbous cursor triangle cut out in negative space at the center
            let tip = CGPoint(x: cx - s * 0.145, y: cy - s * 0.160)
            let rightLobe = CGPoint(x: cx + s * 0.185, y: cy - s * 0.035)
            let innerNotch = CGPoint(x: cx + s * 0.045, y: cy + s * 0.045)
            let bottomLobe = CGPoint(x: cx - s * 0.040, y: cy + s * 0.190)

            let startMid = CGPoint(
                x: (bottomLobe.x + tip.x) * 0.5,
                y: (bottomLobe.y + tip.y) * 0.5
            )
            let rOuter = s * 0.042
            let rInner = s * 0.048

            let cutout = CGMutablePath()
            cutout.move(to: startMid)
            cutout.addArc(tangent1End: tip, tangent2End: rightLobe, radius: rOuter)
            cutout.addArc(tangent1End: rightLobe, tangent2End: innerNotch, radius: rOuter)
            cutout.addArc(tangent1End: innerNotch, tangent2End: bottomLobe, radius: rInner)
            cutout.addArc(tangent1End: bottomLobe, tangent2End: tip, radius: rOuter)
            cutout.closeSubpath()

            path.addPath(cutout)
        }

        return path
    }

    public func path(in rect: CGRect) -> Path {
        Path(Self.makeCloudCGPath(in: rect, includePointerCutout: includePointerCutout))
    }
}

/// Monochrome / tinted 6-lobed scalloped cloud icon with negative-space rounded pointer cutout
/// (used in the bottom-left sidebar launcher and navigation items).
public struct WingmanCloudGlyph: View {
    public var size: CGFloat = 20
    public var color: Color = SoteriaTheme.textTertiary

    public init(size: CGFloat = 20, color: Color = SoteriaTheme.textTertiary) {
        self.size = size
        self.color = color
    }

    public var body: some View {
        WingmanScallopedCloudShape(includePointerCutout: true)
            .fill(color, style: FillStyle(eoFill: true))
            .frame(width: size, height: size)
    }
}

/// Luminous 3D translucent scalloped sky-cloud orb emblem for Wingman — pearlescent periwinkle/sky-blue
/// glass lobes with organic breathing motion and audio-reactive ripples.
public struct WingmanBadgeIcon: View {
    var size: CGFloat = 24
    var isActive: Bool = false
    var isVoiceLive: Bool = false
    var isWorking: Bool = false
    var audioLevel: CGFloat = 0

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var breathe: Bool = false

    public init(
        size: CGFloat = 24,
        isActive: Bool = false,
        isVoiceLive: Bool = false,
        isWorking: Bool = false,
        audioLevel: CGFloat = 0
    ) {
        self.size = size
        self.isActive = isActive
        self.isVoiceLive = isVoiceLive
        self.isWorking = isWorking
        self.audioLevel = audioLevel
    }

    public var body: some View {
        let boost = isVoiceLive ? min(1.0, max(0.08, audioLevel)) : 0
        let cloudShape = WingmanScallopedCloudShape(includePointerCutout: false)

        ZStack {
            // Audio-reactive or active outer sky halo
            if isVoiceLive || isWorking || isActive {
                Circle()
                    .fill(
                        RadialGradient(
                            colors: [
                                Color(hex: 0x5CC0FF).opacity(isVoiceLive ? (0.46 + 0.28 * boost) : 0.30),
                                Color(hex: 0x1D74FF).opacity(0.0),
                            ],
                            center: .center,
                            startRadius: size * 0.18,
                            endRadius: size * (0.74 + 0.22 * boost)
                        )
                    )
                    .frame(width: size * 1.44, height: size * 1.44)
                    .scaleEffect(breathe ? 1.07 : 0.94)
            }

            // Main 3D translucent 6-lobed scalloped sky-cloud body
            cloudShape
                .fill(
                    RadialGradient(
                        colors: [
                            Color(hex: 0xE2F6FF), // Pearlescent ice highlight
                            Color(hex: 0x8ED1FF), // Luminous sky blue
                            Color(hex: 0x4599FF), // Periwinkle azure
                            Color(hex: 0x226BE8), // Deep sky rim
                        ],
                        center: UnitPoint(x: 0.34, y: 0.28),
                        startRadius: size * 0.03,
                        endRadius: size * 0.62
                    )
                )
                .frame(width: size, height: size)
                // Inner volumetric cloud lobe sheen
                .overlay {
                    cloudShape
                        .fill(
                            LinearGradient(
                                colors: [
                                    Color.white.opacity(0.58),
                                    Color(hex: 0xA8E2FF).opacity(0.14),
                                    Color.clear,
                                ],
                                startPoint: .topLeading,
                                endPoint: .bottomTrailing
                            )
                        )
                        .scaleEffect(0.76)
                        .rotationEffect(.degrees(28))
                        .blur(radius: max(0.5, size * 0.035))
                }
                // Pearlescent scalloped rim highlight
                .overlay(
                    cloudShape
                        .stroke(
                            LinearGradient(
                                colors: [
                                    Color.white.opacity(0.90),
                                    Color(hex: 0xA6E3FF).opacity(0.55),
                                    Color(hex: 0x1659D6).opacity(0.42),
                                ],
                                startPoint: .topLeading,
                                endPoint: .bottomTrailing
                            ),
                            lineWidth: max(0.9, size * 0.045)
                        )
                )
                .shadow(
                    color: Color(hex: 0x1E78FF).opacity(isActive || isVoiceLive || isWorking ? 0.42 : 0.22),
                    radius: isActive || isVoiceLive || isWorking ? 7 : 3,
                    x: 0,
                    y: 2.5
                )
                .scaleEffect(isVoiceLive ? (1.0 + 0.10 * boost) : ((isWorking || isActive) && breathe ? 1.04 : 1.0))
        }
        .frame(width: size, height: size)
        .onAppear {
            guard !reduceMotion else {
                breathe = false
                return
            }
            withAnimation(SoteriaMotion.gentle.speed(0.38).repeatForever(autoreverses: true)) {
                breathe = true
            }
        }
        .onChange(of: reduceMotion) { _, reduced in
            if reduced {
                breathe = false
            } else {
                withAnimation(SoteriaMotion.gentle.speed(0.38).repeatForever(autoreverses: true)) {
                    breathe = true
                }
            }
        }
    }
}

/// True masked behind-window AppKit `NSVisualEffectView` for soft Liquid Frosted Glass capsules & circles.
/// Uses a pixel-exact alpha `maskImage` matching `bounds.height / 2` so macOS WindowServer clips the
/// backdrop blur strictly to the stadium/circle contour with ZERO rectangular `NSPanel` corner boxes.
public final class MaskedLiquidGlassEffectView: NSVisualEffectView {
    private var lastMaskSize: CGSize = .zero

    public override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        configureGlass()
    }

    public required init?(coder: NSCoder) {
        super.init(coder: coder)
        configureGlass()
    }

    private func configureGlass() {
        blendingMode = .behindWindow
        material = .hudWindow
        state = .active
        isEmphasized = false
        wantsLayer = true
        layer?.backgroundColor = CGColor.clear
    }

    public override func layout() {
        super.layout()
        updateCapsuleMaskIfNeeded()
    }

    public override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        updateCapsuleMaskIfNeeded()
    }

    private func updateCapsuleMaskIfNeeded() {
        let size = bounds.size
        guard size.width >= 2, size.height >= 2 else { return }
        guard abs(size.width - lastMaskSize.width) > 0.5 || abs(size.height - lastMaskSize.height) > 0.5 else {
            return
        }
        lastMaskSize = size
        let radius = min(size.width, size.height) * 0.5
        let img = NSImage(size: size, flipped: false) { rect in
            NSColor.clear.setFill()
            rect.fill()
            NSColor.black.setFill()
            NSBezierPath(roundedRect: rect, xRadius: radius, yRadius: radius).fill()
            return true
        }
        img.capInsets = NSEdgeInsets(top: 0, left: radius, bottom: 0, right: radius)
        img.resizingMode = .stretch
        maskImage = img
    }
}

/// SwiftUI wrapper around `MaskedLiquidGlassEffectView` producing true soft translucent Liquid Frosted Glass.
public struct LiquidFrostedGlassSurface: NSViewRepresentable {
    @Environment(\.colorScheme) private var colorScheme

    public init() {}

    public func makeNSView(context: Context) -> MaskedLiquidGlassEffectView {
        let view = MaskedLiquidGlassEffectView(frame: .zero)
        view.appearance = NSAppearance(named: colorScheme == .dark ? .darkAqua : .aqua)
        return view
    }

    public func updateNSView(_ nsView: MaskedLiquidGlassEffectView, context: Context) {
        nsView.state = .active
        let desired = NSAppearance(named: colorScheme == .dark ? .darkAqua : .aqua)
        if nsView.appearance?.name != desired?.name {
            nsView.appearance = desired
        }
    }
}

/// Top-center morphing Wingman HUD (`KeyableWingmanPanel` content):
/// - **Soft Liquid Frosted Glass Stadium Capsule**: `|Control computer   🎙️  [■]` (auto-expands horizontally as you type!)
/// - **Compact Floating 3D Cloud Orb + Dark `Listening ⦿` Pill**: unobtrusive hands-free voice/working mode below the menu bar.
/// - Standalone non-chat system: never creates chat sessions; records deletable work history items only.
public struct WingmanHUDView: View {
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @Environment(\.colorSchemeContrast) private var contrast
    @EnvironmentObject var state: AppState
    @ObservedObject var privacy: PrivacyPermissionChecker
    @ObservedObject var overlay: DesktopOverlayEngine
    @ObservedObject var screenStream: LiveScreenStreamEngine
    @FocusState private var promptFocused: Bool
    @State private var hoveringOrb: Bool = false

    public init(
        privacy: PrivacyPermissionChecker,
        overlay: DesktopOverlayEngine,
        screenStream: LiveScreenStreamEngine
    ) {
        self.privacy = privacy
        self.overlay = overlay
        self.screenStream = screenStream
    }

    private var wingmanAccent: Color { SoteriaTheme.wingmanAccent }
    private var capsuleInk: Color { SoteriaTheme.textPrimary }
    private var capsulePlaceholderInk: Color {
        SoteriaTheme.textSecondary.opacity(colorScheme == .dark ? 0.86 : 0.82)
    }

    private var permissionsReady: Bool {
        privacy.screenRecordingGranted && privacy.accessibilityGranted
    }

    private var hasDraft: Bool {
        !state.wingmanDraftPrompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    /// Computes the dynamic auto-expanding stadium width:
    /// starts compact at `376pt` to fit inline Mute/Deck/Orb/Stop controls cleanly and glides smoothly up to `600pt`.
    public static func preferredCapsuleWidth(for draftText: String) -> CGFloat {
        let trimmed = draftText
        guard !trimmed.isEmpty else { return 376 }
        let measured = (trimmed as NSString).size(
            withAttributes: [.font: NSFont.systemFont(ofSize: 15, weight: .regular)]
        ).width
        return min(600, max(376, ceil(measured) + 252))
    }

    private var capsuleWidth: CGFloat {
        Self.preferredCapsuleWidth(for: state.wingmanDraftPrompt)
    }

    public static let voiceOrbDiameter: CGFloat = 52

    private var isCollapsedVoiceCircle: Bool {
        state.wingmanCompactOrbMode
    }

    private var showPartialTranscriptPill: Bool {
        !state.wingmanPartialTranscript.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            || (state.voice.isSpeechDetected && !state.isWingmanMuted)
            || state.voice.isTranscribing
    }

    private var hasAttachedDrawer: Bool {
        !permissionsReady || state.wingmanPendingApproval != nil || state.showWingmanWorkLog
    }

    public var body: some View {
        VStack(alignment: .center, spacing: 9) {
            // Hidden global panel keyboard shortcuts inside the keyable HUD
            ZStack {
                Button("") {
                    SoteriaHaptics.alignment()
                    state.toggleWingmanMute()
                }
                .keyboardShortcut("m", modifiers: [.command])

                Button("") {
                    SoteriaHaptics.alignment()
                    state.toggleWingmanControlDeck()
                }
                .keyboardShortcut(".", modifiers: [.command])
            }
            .frame(width: 0, height: 0)
            .opacity(0)
            .accessibilityHidden(true)

            morphingLiquidGlassHUD

            if showPartialTranscriptPill {
                WingmanPartialTranscriptPill()
                    .environmentObject(state)
                    .transition(.opacity.combined(with: .move(edge: .top)).combined(with: .scale(scale: 0.96, anchor: .top)))
            }

            if state.wingmanShowControlDeck {
                WingmanQuickControlDeck(voice: state.voice)
                    .environmentObject(state)
                    .frame(width: 472)
                    .transition(.opacity.combined(with: .move(edge: .top)).combined(with: .scale(scale: 0.97, anchor: .top)))
            }

            if state.showWingmanStatusCard && !state.wingmanShowTranscriptDrawer {
                liveStatusCard
                    .frame(width: 376)
                    .transition(.opacity.combined(with: .move(edge: .top)))
            }

            if let err = state.wingmanErrorMessage, !err.isEmpty, !state.wingmanShowTranscriptDrawer {
                HStack(spacing: 6) {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .font(.system(size: 10.5))
                        .foregroundStyle(SoteriaTheme.warning)
                    Text(err)
                        .font(.system(size: 11.5, weight: .medium))
                        .foregroundStyle(SoteriaTheme.textPrimary)
                        .lineLimit(2)
                    Spacer(minLength: 4)
                    if let lastUser = state.wingmanTranscriptHistory.last(where: { $0.role == .user }) {
                        Button("Retry") {
                            SoteriaHaptics.alignment()
                            state.retryWingmanUtterance(lastUser)
                        }
                        .font(.system(size: 10.5, weight: .semibold))
                        .foregroundStyle(SoteriaTheme.wingmanAccent)
                        .buttonStyle(.plain)
                    }
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 6)
                .soteriaMaterialSurface(role: .popover, in: RoundedRectangle(cornerRadius: 10, style: .continuous), showBorder: false)
                .overlay(
                    RoundedRectangle(cornerRadius: 10, style: .continuous)
                        .strokeBorder(SoteriaTheme.warning.opacity(contrast == .increased ? 0.65 : 0.40), lineWidth: contrast == .increased ? 1.0 : 0.8)
                )
                .frame(maxWidth: 472)
                .transition(.opacity.combined(with: .move(edge: .top)))
            }

            if state.wingmanShowTranscriptDrawer {
                WingmanActivityDrawerView()
                    .environmentObject(state)
                    .frame(width: 472)
                    .transition(.opacity.combined(with: .move(edge: .top)))
            }

            if hasAttachedDrawer && !state.wingmanShowTranscriptDrawer {
                attachedCardsStack
                    .frame(width: 472)
                    .transition(.opacity.combined(with: .move(edge: .top)))
            }
        }
        .padding(.horizontal, 18)
        .padding(.vertical, 14)
        .animation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion), value: showPartialTranscriptPill)
        .animation(SoteriaMotion.resolve(SoteriaMotion.smooth, reduceMotion: reduceMotion), value: state.wingmanShowControlDeck)
        .animation(SoteriaMotion.resolve(SoteriaMotion.smooth, reduceMotion: reduceMotion), value: state.wingmanShowTranscriptDrawer)
        .onChange(of: state.wingmanDraftPrompt) { _, _ in
            state.notifyUserEditedWingmanDraft()
            DispatchQueue.main.async {
                state.refreshWingmanPanelLayout(focusInput: false)
            }
        }
        .onChange(of: state.wingmanCompactOrbMode) { _, isCompact in
            DispatchQueue.main.async {
                state.refreshWingmanPanelLayout(focusInput: !isCompact)
                if !isCompact {
                    promptFocused = true
                }
            }
        }
        .onChange(of: state.showWingmanStatusCard) { _, _ in
            DispatchQueue.main.async {
                state.refreshWingmanPanelLayout(focusInput: false)
            }
        }
        .onChange(of: showPartialTranscriptPill) { _, _ in
            DispatchQueue.main.async {
                state.refreshWingmanPanelLayout(focusInput: false)
            }
        }
        .onChange(of: state.wingmanShowControlDeck) { _, _ in
            DispatchQueue.main.async {
                state.refreshWingmanPanelLayout(focusInput: false)
            }
        }
        .onChange(of: state.wingmanShowTranscriptDrawer) { _, _ in
            DispatchQueue.main.async {
                state.refreshWingmanPanelLayout(focusInput: false)
            }
        }
        .onChange(of: state.wingmanTranscriptHistory.count) { _, _ in
            DispatchQueue.main.async {
                state.refreshWingmanPanelLayout(focusInput: false)
            }
        }
        .onAppear {
            if !state.wingmanCompactOrbMode {
                promptFocused = true
            }
        }
    }

    // MARK: - Morphing Liquid Frosted Glass HUD (52x52 Round Voice Orb <-> Full Control Pill)

    private var showStopCircleInCapsule: Bool {
        !hasDraft || state.isWingmanStreaming || state.isDictating
    }

    private var morphingLiquidGlassHUD: some View {
        let collapsed = isCollapsedVoiceCircle
        let orbSize = Self.voiceOrbDiameter
        let targetW: CGFloat = collapsed ? orbSize : capsuleWidth
        let targetH: CGFloat = collapsed ? orbSize : 48
        let isDark = colorScheme == .dark
        let cornerRadius: CGFloat = collapsed ? (orbSize * 0.5) : 24
        let shellShape = RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
        let amp = (collapsed && state.isDictating)
            ? min(1.0, max(0.0, state.dictationAudioLevel))
            : 0.0

        return ZStack {
            if collapsed {
                ZStack {
                    // Calm concentric voice-amplitude ring strictly while actively listening
                    if state.isDictating && !reduceMotion {
                        Circle()
                            .stroke(
                                wingmanAccent.opacity(0.18 + 0.36 * amp),
                                lineWidth: 1.2 + 1.4 * amp
                            )
                            .frame(width: orbSize + 4 + 10 * amp, height: orbSize + 4 + 10 * amp)
                            .animation(SoteriaMotion.resolve(SoteriaMotion.smooth, reduceMotion: reduceMotion), value: amp)
                    }

                    Button {
                        state.toggleWingmanVoiceOrb()
                    } label: {
                        ZStack {
                            if hoveringOrb {
                                VStack(spacing: 1) {
                                    Image(systemName: "keyboard")
                                        .font(.system(size: 13.5, weight: .semibold))
                                        .foregroundStyle(capsuleInk.opacity(0.88))
                                    Text("Type")
                                        .font(.system(size: 8.5, weight: .semibold))
                                        .foregroundStyle(capsuleInk.opacity(0.68))
                                }
                                .transition(.opacity.combined(with: .scale(scale: 0.88)))
                            } else if state.isWingmanMuted && !state.isWingmanStreaming {
                                Image(systemName: "mic.slash.fill")
                                    .font(.system(size: 16, weight: .semibold))
                                    .foregroundStyle(SoteriaTheme.danger)
                                    .transition(.opacity.combined(with: .scale(scale: 0.86)))
                            } else if state.isWingmanStreaming && !state.isDictating {
                                WingmanCircularWorkingGlyph()
                                    .transition(.opacity.combined(with: .scale(scale: 0.84)))
                            } else {
                                WingmanCircularWaveformGlyph(
                                    audioLevel: state.dictationAudioLevel,
                                    isListening: state.isDictating && !state.isWingmanMuted
                                )
                                .transition(.opacity.combined(with: .scale(scale: 0.84)))
                            }
                        }
                        .frame(width: orbSize, height: orbSize)
                        .contentShape(Circle())
                    }
                    .buttonStyle(.plain)
                    .help("Click or press ⌘D to switch to typing (keeps live session active)")
                    .onHover { inside in
                        withAnimation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion)) {
                            hoveringOrb = inside
                        }
                    }

                    // Subtle hover deck trigger affordance on the orb edge (zero clutter at rest)
                    if hoveringOrb {
                        Button {
                            SoteriaHaptics.alignment()
                            state.toggleWingmanControlDeck()
                        } label: {
                            Image(systemName: state.wingmanShowControlDeck ? "chevron.up" : "slider.horizontal.3")
                                .font(.system(size: 8.5, weight: .bold))
                                .foregroundStyle(state.wingmanShowControlDeck ? SoteriaTheme.wingmanAccent : SoteriaTheme.textPrimary)
                                .frame(width: 20, height: 20)
                                .soteriaMaterialSurface(role: .floating, in: Circle())
                        }
                        .buttonStyle(.plain)
                        .offset(x: orbSize * 0.36, y: orbSize * 0.34)
                        .help("Toggle Quick-Control Deck (⌘.)")
                        .transition(.scale(scale: 0.78).combined(with: .opacity))
                    }

                    // Tiny hover stop affordance badge when actively streaming
                    if hoveringOrb && state.isWingmanStreaming {
                        Button {
                            Task { await state.cancelWingmanTurn() }
                        } label: {
                            Image(systemName: "stop.fill")
                                .font(.system(size: 7.5, weight: .bold))
                                .foregroundStyle(SoteriaTheme.invertedInk)
                                .frame(width: 18, height: 18)
                                .background(SoteriaTheme.textPrimary, in: Circle())
                                .overlay(Circle().stroke(SoteriaTheme.elevated, lineWidth: 1.0))
                        }
                        .buttonStyle(.plain)
                        .offset(x: orbSize * 0.34, y: -orbSize * 0.34)
                        .help("Stop active task (Esc × 2)")
                        .transition(.scale(scale: 0.75).combined(with: .opacity))
                    }
                }
                .scaleEffect((state.isDictating && !reduceMotion) ? (1.0 + 0.04 * amp) : 1.0)
                .animation(SoteriaMotion.resolve(SoteriaMotion.smooth, reduceMotion: reduceMotion), value: amp)
                .transition(.opacity.combined(with: .scale(scale: 0.88)))
            } else {
                HStack(spacing: 6) {
                    // Compact live waveform / engine indicator chip on left
                    Button {
                        SoteriaHaptics.alignment()
                        state.toggleWingmanControlDeck()
                    } label: {
                        HStack(spacing: 4.5) {
                            if state.isWingmanMuted {
                                Image(systemName: "mic.slash.fill")
                                    .font(.system(size: 9.5, weight: .semibold))
                                    .foregroundStyle(SoteriaTheme.danger)
                            } else {
                                WingmanMiniWaveform(
                                    audioLevel: state.dictationAudioLevel,
                                    isActive: state.isDictating || state.voice.isSpeechDetected,
                                    tint: (state.isDictating || state.voice.isSpeechDetected) ? wingmanAccent : SoteriaTheme.textSecondary,
                                    maxHeight: 11
                                )
                            }
                            Text(state.isWingmanMuted ? "Muted" : state.wingmanSTTEngine.shortLabel)
                                .font(.system(size: 9.5, weight: .semibold))
                                .foregroundStyle(state.isWingmanMuted ? SoteriaTheme.danger : SoteriaTheme.textPrimary.opacity(0.88))
                                .lineLimit(1)
                                .fixedSize()
                        }
                        .padding(.horizontal, 7)
                        .padding(.vertical, 4)
                        .background(
                            state.isWingmanMuted ? SoteriaTheme.dangerSoft : SoteriaTheme.surfaceHover,
                            in: Capsule()
                        )
                    }
                    .buttonStyle(TactileButtonStyle(cornerRadius: 10, hoverFill: SoteriaTheme.selectedWash, pressedScale: 0.95))
                    .help("Speech engine & controls (⌘.)")

                    ZStack(alignment: .leading) {
                        if state.wingmanDraftPrompt.isEmpty {
                            HStack(spacing: 6) {
                                if state.isWingmanStreaming || state.wingmanTaskPhase == .running {
                                    ProgressView()
                                        .controlSize(.mini)
                                        .scaleEffect(0.75)
                                    Text(state.wingmanTaskGoal.isEmpty ? "Thinking…" : state.wingmanTaskGoal)
                                        .font(.system(size: 14, weight: .medium))
                                        .foregroundStyle(capsuleInk.opacity(0.78))
                                        .lineLimit(1)
                                        .truncationMode(.tail)
                                } else {
                                    Text(capsulePlaceholder)
                                        .font(.system(size: 14.5, weight: .regular))
                                        .foregroundStyle(capsulePlaceholderInk)
                                        .lineLimit(1)
                                }
                            }
                            .allowsHitTesting(false)
                        }

                        TextField("", text: $state.wingmanDraftPrompt)
                            .textFieldStyle(.plain)
                            .font(.system(size: 14.5, weight: .regular))
                            .foregroundStyle(capsuleInk)
                            .tint(wingmanAccent)
                            .focused($promptFocused)
                            .onSubmit {
                                state.submitWingmanDraftFromUI()
                            }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)

                    if screenStream.redactedWindowCount > 0 {
                        Image(systemName: "lock.shield.fill")
                            .font(.system(size: 11.5, weight: .semibold))
                            .foregroundStyle(SoteriaTheme.textSecondary)
                            .help("\(screenStream.redactedWindowCount) sensitive window(s) masked from live screen feed")
                    }

                    // Mute / Unmute Mic (⌘M)
                    Button {
                        SoteriaHaptics.alignment()
                        state.toggleWingmanMute()
                    } label: {
                        Image(systemName: state.isWingmanMuted ? "mic.slash.fill" : "mic")
                            .font(.system(size: 13.5, weight: .medium))
                            .foregroundStyle(state.isWingmanMuted ? SoteriaTheme.danger : capsuleInk.opacity(0.76))
                            .frame(width: 26, height: 28)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(TactileButtonStyle(cornerRadius: 10, isActive: state.isWingmanMuted, activeFill: SoteriaTheme.dangerSoft))
                    .help(state.isWingmanMuted ? "Unmute mic (⌘M)" : "Mute mic (⌘M)")

                    // Pause / Resume live whenever running or paused
                    if state.wingmanTaskPhase == .running || state.wingmanTaskPhase == .paused {
                        Button {
                            SoteriaHaptics.alignment()
                            state.toggleWingmanPauseResume()
                        } label: {
                            Image(systemName: state.wingmanTaskPhase == .paused ? "play.fill" : "pause.fill")
                                .font(.system(size: 11, weight: .bold))
                                .foregroundStyle(state.wingmanTaskPhase == .paused ? wingmanAccent : capsuleInk.opacity(0.84))
                                .frame(width: 26, height: 28)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(
                            TactileButtonStyle(
                                cornerRadius: 10,
                                isActive: state.wingmanTaskPhase == .paused,
                                activeFill: wingmanAccent.opacity(0.16)
                            )
                        )
                        .help(state.wingmanTaskPhase == .paused ? "Resume task" : "Pause task")
                    }

                    // Quick-Control Deck toggle (⌘.)
                    Button {
                        SoteriaHaptics.alignment()
                        state.toggleWingmanControlDeck()
                    } label: {
                        Image(systemName: "slider.horizontal.3")
                            .font(.system(size: 13, weight: .medium))
                            .foregroundStyle(state.wingmanShowControlDeck ? wingmanAccent : capsuleInk.opacity(0.76))
                            .frame(width: 26, height: 28)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(
                        TactileButtonStyle(
                            cornerRadius: 10,
                            isActive: state.wingmanShowControlDeck,
                            activeFill: wingmanAccent.opacity(0.14)
                        )
                    )
                    .help("Toggle Quick-Control Deck (⌘.)")

                    // Orb toggle (⌘D)
                    Button {
                        state.toggleWingmanVoiceOrb()
                    } label: {
                        Image(systemName: "waveform")
                            .font(.system(size: 13.5, weight: .medium))
                            .foregroundStyle(state.isDictating ? wingmanAccent : capsuleInk.opacity(0.76))
                            .frame(width: 26, height: 28)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(TactileButtonStyle(cornerRadius: 10))
                    .help("Switch to compact voice orb (⌘D)")

                    // High-contrast circular Send / Stop morph button
                    Button {
                        if hasDraft && !state.isWingmanStreaming {
                            SoteriaHaptics.alignment()
                            state.submitWingmanDraftFromUI()
                        } else if state.isWingmanStreaming {
                            Task { await state.cancelWingmanTurn() }
                        } else if state.isDictating {
                            state.muteAndExpandWingmanBar()
                        } else {
                            state.exitWingman(expandMainWindow: false)
                        }
                    } label: {
                        ZStack {
                            Circle()
                                .fill(hasDraft && !state.isWingmanStreaming ? wingmanAccent : SoteriaTheme.textPrimary)
                                .frame(width: 32, height: 32)
                            if hasDraft && !state.isWingmanStreaming {
                                Image(systemName: "arrow.up")
                                    .font(.system(size: 13, weight: .bold))
                                    .foregroundStyle(SoteriaTheme.onAccent)
                            } else {
                                RoundedRectangle(cornerRadius: 2.3, style: .continuous)
                                    .fill(SoteriaTheme.invertedInk)
                                    .frame(width: 10.5, height: 10.5)
                            }
                        }
                        .contentTransition(.symbolEffect(.replace))
                    }
                    .buttonStyle(TactileButtonStyle(cornerRadius: 16, hoverFill: nil, pressedScale: 0.92))
                    .help(hasDraft && !state.isWingmanStreaming ? "Send (↩)" : (state.isWingmanStreaming ? "Stop Wingman (Esc × 2)" : "Close Wingman (Esc)"))
                }
                .padding(.leading, 9)
                .padding(.trailing, 8)
                .transition(.opacity)
            }
        }
        .frame(width: targetW, height: targetH)
        .background {
            Group {
                if reduceTransparency {
                    shellShape.fill(SoteriaTheme.elevated)
                } else {
                    ZStack {
                        LiquidFrostedGlassSurface()
                        shellShape
                            .fill(
                                LinearGradient(
                                    colors: [
                                        SoteriaTheme.elevated.opacity(isDark ? 0.78 : 0.72),
                                        SoteriaTheme.elevated.opacity(isDark ? 0.68 : 0.56),
                                        SoteriaTheme.elevated.opacity(isDark ? 0.74 : 0.66),
                                    ],
                                    startPoint: .top,
                                    endPoint: .bottom
                                )
                            )
                        // Subtle hypnotic inner sky breath only while live-listening in orb mode
                        if collapsed && state.isDictating && !reduceMotion {
                            RadialGradient(
                                colors: [
                                    wingmanAccent.opacity(0.08 + 0.22 * amp),
                                    Color.clear,
                                ],
                                center: .center,
                                startRadius: 2,
                                endRadius: orbSize * 0.56
                            )
                            .animation(SoteriaMotion.resolve(SoteriaMotion.smooth, reduceMotion: reduceMotion), value: amp)
                        }
                    }
                }
            }
            .clipShape(shellShape)
        }
        .overlay(
            shellShape
                .inset(by: 0.9)
                .strokeBorder(SoteriaTheme.innerHighlight.opacity(isDark ? 0.45 : 0.55), lineWidth: 0.8)
        )
        .overlay(
            shellShape
                .strokeBorder(
                    reduceTransparency || contrast == .increased
                        ? SoteriaTheme.borderStrong
                        : SoteriaTheme.borderStrong.opacity(0.82),
                    lineWidth: contrast == .increased ? 1.15 : 1.0
                )
        )
        .shadow(color: SoteriaTheme.ambientShadowColor(isDark: isDark), radius: collapsed ? 16 : 13, x: 0, y: 5)
        .animation(SoteriaMotion.resolve(SoteriaMotion.smooth, reduceMotion: reduceMotion), value: collapsed)
        .animation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion), value: capsuleWidth)
        .animation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion), value: showStopCircleInCapsule)
        .animation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion), value: state.isWingmanStreaming)
    }

    // MARK: - Expandable Live Status Card (shown only when user explicitly asks for an update)

    private var liveStatusCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Text(state.wingmanTaskGoal.isEmpty ? "Wingman Status" : state.wingmanTaskGoal)
                    .font(.system(size: 12.5, weight: .semibold))
                    .foregroundStyle(Color.primary)
                    .lineLimit(2)
                Spacer(minLength: 6)
                if let startedAt = state.wingmanTaskStartedAt,
                   state.wingmanTaskPhase == .running || state.wingmanTaskPhase == .paused {
                    TimelineView(.periodic(from: .now, by: 1.0)) { context in
                        Text(Self.formatElapsed(from: startedAt, to: context.date))
                            .font(.system(size: 11, weight: .medium, design: .monospaced))
                            .foregroundStyle(Color.secondary)
                    }
                }
                Button {
                    state.showWingmanStatusCard = false
                } label: {
                    Image(systemName: "xmark")
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(Color.secondary)
                        .frame(width: 18, height: 18)
                }
                .buttonStyle(.plain)
                .help("Hide status card")
            }

            let recentSteps = Array(state.wingmanCompletedSteps.suffix(4))
            if !recentSteps.isEmpty {
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(Array(recentSteps.enumerated()), id: \.offset) { _, step in
                        HStack(alignment: .top, spacing: 6) {
                            Image(systemName: "checkmark.circle.fill")
                                .font(.system(size: 10.5))
                                .foregroundStyle(Color.secondary)
                                .padding(.top, 1.5)
                            Text(step)
                                .font(.system(size: 11.5))
                                .foregroundStyle(Color.secondary)
                                .lineLimit(1)
                                .truncationMode(.tail)
                        }
                    }
                }
            }

            if !state.wingmanCurrentStepLabel.isEmpty {
                HStack(spacing: 6) {
                    if state.wingmanTaskPhase == .paused {
                        Image(systemName: "pause.circle")
                            .font(.system(size: 11, weight: .semibold))
                            .foregroundStyle(Color.primary.opacity(0.8))
                    } else if state.wingmanTaskPhase == .running {
                        ProgressView()
                            .controlSize(.mini)
                            .scaleEffect(0.78)
                    } else {
                        Image(systemName: "waveform")
                            .font(.system(size: 10.5, weight: .medium))
                            .foregroundStyle(Color.secondary)
                    }
                    Text(state.wingmanCurrentStepLabel)
                        .font(.system(size: 11.5, weight: .medium))
                        .foregroundStyle(Color.primary)
                        .lineLimit(1)
                }
            }

            if state.wingmanTaskPhase == .running || state.wingmanTaskPhase == .paused {
                Divider().opacity(0.45)
                HStack(spacing: 8) {
                    Button {
                        Task {
                            if state.wingmanTaskPhase == .paused {
                                await state.resumeWingmanTask()
                            } else {
                                await state.pauseWingmanTask()
                            }
                        }
                    } label: {
                        Label(
                            state.wingmanTaskPhase == .paused ? "Resume" : "Pause",
                            systemImage: state.wingmanTaskPhase == .paused ? "play.fill" : "pause.fill"
                        )
                        .font(.system(size: 11.5, weight: .medium))
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)

                    Button {
                        Task { await state.cancelWingmanTurn() }
                    } label: {
                        Label("Stop", systemImage: "stop.fill")
                            .font(.system(size: 11.5, weight: .medium))
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)

                    Spacer()
                }
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 12)
        .soteriaMaterialSurface(role: .popover, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        .shadow(color: SoteriaTheme.ambientShadowColor(isDark: colorScheme == .dark), radius: 12, x: 0, y: 4)
    }

    private static func formatElapsed(from start: Date, to now: Date) -> String {
        let secs = max(0, Int(now.timeIntervalSince(start)))
        if secs < 60 {
            return "\(secs)s"
        }
        return String(format: "%dm %02ds", secs / 60, secs % 60)
    }

    private var capsulePlaceholder: String {
        if !permissionsReady {
            return "Enable permissions below…"
        }
        if state.isOverlayPaused {
            return "Paused — type to resume…"
        }
        if state.isWingmanMuted {
            return "Mic muted — type command…"
        }
        if state.wingmanInputMode == .pushToTalk {
            return "Hold to talk or type…"
        }
        return "Control computer"
    }

    // MARK: - Attached Contextual Cards (Permissions, Approval, Deletable Recorded Work)

    @ViewBuilder
    private var attachedCardsStack: some View {
        VStack(alignment: .leading, spacing: 8) {
            if !permissionsReady {
                VStack(alignment: .leading, spacing: 7) {
                    wingmanPermissionRow(
                        icon: "rectangle.dashed.badge.record",
                        title: "Screen Recording",
                        subtitle: "Lets Wingman see your screen smoothly",
                        granted: privacy.screenRecordingGranted,
                        primaryTitle: "Enable",
                        onPrimary: { privacy.requestScreenRecording() }
                    )

                    wingmanPermissionRow(
                        icon: "hand.point.up.left",
                        title: "Accessibility",
                        subtitle: "Lets Wingman's cursor click & type in the background",
                        granted: privacy.accessibilityGranted,
                        primaryTitle: "Enable",
                        onPrimary: { privacy.requestAccessibility() },
                        secondaryTitle: "Reset TCC",
                        onSecondary: { privacy.resetAndRequestAccessibility() }
                    )
                }
                .padding(12)
                .soteriaMaterialSurface(role: .popover, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                .shadow(color: SoteriaTheme.ambientShadowColor(isDark: colorScheme == .dark), radius: 16, x: 0, y: 6)
            }

            if let approval = state.wingmanPendingApproval {
                VStack(alignment: .leading, spacing: 8) {
                    HStack(spacing: 6) {
                        Image(systemName: "hand.raised.fill")
                            .font(.system(size: 11.5))
                            .foregroundStyle(SoteriaTheme.amber)
                        Text(approval.headline)
                            .font(.system(size: 12.5, weight: .semibold))
                            .foregroundStyle(SoteriaTheme.textPrimary)
                            .lineLimit(1)
                    }
                    if !approval.targetPreview.isEmpty {
                        Text(approval.targetPreview)
                            .font(.system(size: 11, design: .monospaced))
                            .foregroundStyle(SoteriaTheme.textSecondary)
                            .lineLimit(2)
                    }
                    HStack(spacing: 7) {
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
                .padding(12)
                .soteriaMaterialSurface(role: .popover, in: RoundedRectangle(cornerRadius: 16, style: .continuous), showBorder: false)
                .overlay(
                    RoundedRectangle(cornerRadius: 16, style: .continuous)
                        .strokeBorder(SoteriaTheme.amber.opacity(contrast == .increased ? 0.72 : 0.45), lineWidth: contrast == .increased ? 1.4 : 1.2)
                )
                .shadow(color: SoteriaTheme.ambientShadowColor(isDark: colorScheme == .dark), radius: 16, x: 0, y: 6)
            }

            if state.showWingmanWorkLog {
                VStack(alignment: .leading, spacing: 8) {
                    HStack(spacing: 6) {
                        Text("Recorded Work")
                            .font(.system(size: 12, weight: .semibold))
                            .foregroundStyle(SoteriaTheme.textPrimary)

                        Text("Standalone · Not saved in chats")
                            .font(.system(size: 10.5))
                            .foregroundStyle(SoteriaTheme.textSecondary)

                        Spacer()

                        if !state.wingmanWorkRecords.isEmpty {
                            Button {
                                state.clearAllWingmanWorkRecords()
                                DispatchQueue.main.async {
                                    state.refreshWingmanPanelLayout(focusInput: false)
                                }
                            } label: {
                                HStack(spacing: 3.5) {
                                    Image(systemName: "trash")
                                        .font(.system(size: 10, weight: .semibold))
                                    Text("Clear All")
                                        .font(.system(size: 10.5, weight: .semibold))
                                }
                                .foregroundStyle(SoteriaTheme.danger)
                                .padding(.horizontal, 8)
                                .padding(.vertical, 3.5)
                                .background(SoteriaTheme.dangerSoft, in: Capsule())
                            }
                            .buttonStyle(.plain)
                        }

                        Button {
                            state.showWingmanWorkLog = false
                            DispatchQueue.main.async {
                                state.refreshWingmanPanelLayout(focusInput: false)
                            }
                        } label: {
                            Image(systemName: "xmark")
                                .font(.system(size: 10, weight: .bold))
                                .foregroundStyle(SoteriaTheme.textSecondary)
                                .frame(width: 20, height: 20)
                                .background(SoteriaTheme.surfaceHover, in: Circle())
                        }
                        .buttonStyle(.plain)
                    }

                    if state.wingmanWorkRecords.isEmpty {
                        Text("No recorded work yet. Tasks Wingman performs for you are listed here and can be deleted anytime.")
                            .font(.system(size: 11.5))
                            .foregroundStyle(SoteriaTheme.textSecondary)
                            .padding(.vertical, 6)
                    } else {
                        ScrollView(.vertical, showsIndicators: true) {
                            VStack(alignment: .leading, spacing: 6) {
                                ForEach(state.wingmanWorkRecords) { item in
                                    wingmanWorkRow(item)
                                }
                            }
                        }
                        .frame(maxHeight: 196)
                    }
                }
                .padding(12)
                .soteriaMaterialSurface(role: .popover, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                .shadow(color: SoteriaTheme.ambientShadowColor(isDark: colorScheme == .dark), radius: 18, x: 0, y: 7)
            }
        }
    }

    private func wingmanWorkRow(_ item: WingmanWorkRecord) -> some View {
        HStack(alignment: .top, spacing: 8) {
            VStack(alignment: .leading, spacing: 2.5) {
                HStack(spacing: 6) {
                    Text(item.instruction)
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(SoteriaTheme.textPrimary)
                        .lineLimit(1)

                    Spacer(minLength: 4)

                    Text(AppState.relativeTimestamp(for: item.createdAtISO))
                        .font(.system(size: 10, design: .monospaced))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                }

                if !item.actions.isEmpty || !item.appsUsed.isEmpty {
                    let badgeText: String = {
                        let apps = item.appsUsed.joined(separator: ", ")
                        let count = item.actions.count
                        if !apps.isEmpty && count > 0 {
                            return "\(apps) · \(count) action\(count == 1 ? "" : "s")"
                        } else if !apps.isEmpty {
                            return apps
                        } else {
                            return "\(count) action\(count == 1 ? "" : "s")"
                        }
                    }()
                    Text(badgeText)
                        .font(.system(size: 10.5, weight: .medium))
                        .foregroundStyle(wingmanAccent)
                        .lineLimit(1)
                }

                if !item.reply.isEmpty {
                    Text(item.reply)
                        .font(.system(size: 11))
                        .foregroundStyle(SoteriaTheme.textSecondary)
                        .lineLimit(2)
                }
            }

            Button {
                state.deleteWingmanWorkRecord(id: item.id)
                DispatchQueue.main.async {
                    state.refreshWingmanPanelLayout(focusInput: false)
                }
            } label: {
                Image(systemName: "trash")
                    .font(.system(size: 10.5, weight: .medium))
                    .foregroundStyle(SoteriaTheme.textSecondary)
                    .frame(width: 22, height: 22)
                    .background(SoteriaTheme.elevated, in: Circle())
                    .overlay(Circle().strokeBorder(SoteriaTheme.hairline, lineWidth: 0.7))
            }
            .buttonStyle(.plain)
            .help("Delete this work record")
        }
        .padding(.horizontal, 9)
        .padding(.vertical, 7)
        .background(SoteriaTheme.surfaceHover, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
    }

    private func wingmanPermissionRow(
        icon: String,
        title: String,
        subtitle: String,
        granted: Bool,
        primaryTitle: String,
        onPrimary: @escaping () -> Void,
        secondaryTitle: String? = nil,
        onSecondary: (() -> Void)? = nil
    ) -> some View {
        HStack(spacing: 9) {
            Image(systemName: granted ? "checkmark.circle.fill" : icon)
                .font(.system(size: 13, weight: .semibold))
                .foregroundStyle(granted ? SoteriaTheme.success : SoteriaTheme.vermilion)
                .frame(width: 18)

            VStack(alignment: .leading, spacing: 1) {
                Text(title)
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(SoteriaTheme.textPrimary)
                Text(subtitle)
                    .font(.system(size: 10.5))
                    .foregroundStyle(SoteriaTheme.textSecondary)
                    .lineLimit(1)
            }

            Spacer(minLength: 6)

            if granted {
                Text("Ready")
                    .font(.system(size: 10.5, weight: .semibold))
                    .foregroundStyle(SoteriaTheme.success)
                    .padding(.horizontal, 8)
                    .padding(.vertical, 3)
                    .background(SoteriaTheme.successWash, in: Capsule())
            } else {
                if let secondaryTitle, let onSecondary {
                    Button(secondaryTitle, action: onSecondary)
                        .buttonStyle(SoteriaSecondaryButtonStyle())
                }
                Button(primaryTitle, action: onPrimary)
                    .buttonStyle(SoteriaPrimaryButtonStyle())
            }
        }
    }
}

/// 4 clean monochrome rounded vertical waveform bars driven live by `audioLevel`
/// with gentle idle breathing when quiet and reactive bounce when speaking.
private struct WingmanCircularWaveformGlyph: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let audioLevel: CGFloat
    let isListening: Bool

    private static let weights: [CGFloat] = [0.60, 1.0, 0.86, 0.56]
    private static let phaseOffsets: [Double] = [0.0, 1.15, 2.35, 3.55]

    var body: some View {
        TimelineView(.animation(minimumInterval: 1.0 / 60.0, paused: reduceMotion)) { context in
            let t = reduceMotion ? 0.0 : context.date.timeIntervalSinceReferenceDate
            let level = isListening ? min(1.0, max(0.0, audioLevel)) : 0.0
            let barTint = isListening ? SoteriaTheme.wingmanAccent : SoteriaTheme.textPrimary.opacity(0.84)
            HStack(spacing: 3.0) {
                ForEach(0..<4, id: \.self) { idx in
                    let breath = reduceMotion ? 0.42 : (0.5 + 0.5 * sin(t * 2.6 + Self.phaseOffsets[idx]))
                    let harmonic = 0.72 + 0.28 * sin(t * 6.4 + Self.phaseOffsets[idx] * 1.25)
                    let reactive = level * (reduceMotion ? 0.75 : harmonic)
                    let normalized = min(1.0, 0.16 + 0.14 * breath + 0.80 * reactive) * Self.weights[idx]
                    let height = max(5.0, min(20.0, 4.5 + normalized * 15.5))
                    Capsule(style: .continuous)
                        .fill(barTint)
                        .frame(width: 2.7, height: height)
                }
            }
            .animation(SoteriaMotion.resolve(SoteriaMotion.smooth, reduceMotion: reduceMotion), value: audioLevel)
            .animation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion), value: isListening)
        }
    }
}

/// Subtle monochrome frosted-glass activity indicator for the circular HUD while Wingman is executing:
/// rotating translucent monochrome arc + 3 minimal rhythmic dots (zero blue/neon accents, zero status text).
private struct WingmanCircularWorkingGlyph: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        TimelineView(.animation(minimumInterval: 1.0 / 30.0, paused: reduceMotion)) { context in
            let t = reduceMotion ? 0.0 : context.date.timeIntervalSinceReferenceDate
            let angle = reduceMotion ? 45.0 : (t * 210.0).truncatingRemainder(dividingBy: 360.0)
            ZStack {
                Circle()
                    .trim(from: 0.08, to: 0.62)
                    .stroke(
                        AngularGradient(
                            colors: [
                                SoteriaTheme.textPrimary.opacity(0.04),
                                SoteriaTheme.textPrimary.opacity(0.55),
                            ],
                            center: .center
                        ),
                        style: StrokeStyle(lineWidth: 1.8, lineCap: .round)
                    )
                    .frame(width: 28, height: 28)
                    .rotationEffect(.degrees(angle))

                HStack(spacing: 3.0) {
                    ForEach(0..<3, id: \.self) { idx in
                        let wave = reduceMotion ? 0.5 : (0.5 + 0.5 * sin(t * 5.4 - Double(idx) * 0.85))
                        Circle()
                            .fill(SoteriaTheme.textPrimary.opacity(0.32 + 0.52 * wave))
                            .frame(width: 3.6, height: 3.6)
                            .scaleEffect(0.82 + 0.28 * wave)
                    }
                }
            }
        }
    }
}
