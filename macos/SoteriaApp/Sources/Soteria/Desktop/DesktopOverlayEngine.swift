import AppKit
import ApplicationServices
import AVFoundation
import CoreGraphics
import ScreenCaptureKit
import Speech
import SwiftUI

/// Multi-monitor safe Quartz (top-left origin) <-> AppKit (bottom-left origin) math.
public enum CoordinateConverter {
    /// Returns the bounds of the display containing `quartzPoint`, falling back to the primary display.
    public static func displayBounds(
        containing quartzPoint: CGPoint,
        displays: [CGRect]? = nil
    ) -> CGRect {
        let candidates = displays ?? {
            var count: UInt32 = 0
            CGGetActiveDisplayList(0, nil, &count)
            var ids = [CGDirectDisplayID](repeating: 0, count: Int(count))
            CGGetActiveDisplayList(count, &ids, &count)
            return ids.prefix(Int(count)).map { CGDisplayBounds($0) }
        }()
        if let hit = candidates.first(where: { $0.contains(quartzPoint) }) {
            return hit
        }
        return candidates.first ?? CGRect(x: 0, y: 0, width: 1440, height: 900)
    }

    public static func activeDisplayBounds() -> CGRect {
        if let main = NSScreen.main,
           let num = main.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber {
            let b = CGDisplayBounds(CGDirectDisplayID(num.uint32Value))
            if b.width > 0 && b.height > 0 { return b }
        }
        return CGDisplayBounds(CGMainDisplayID())
    }

    public static func primaryDisplayHeight(forDisplayContaining quartzPoint: CGPoint? = nil, displays: [CGRect]? = nil) -> CGFloat {
        if let pt = quartzPoint {
            let b = displayBounds(containing: pt, displays: displays)
            return b.size.height > 0 ? b.size.height : 900.0
        }
        let b = activeDisplayBounds()
        return b.size.height > 0 ? b.size.height : 900.0
    }

    public static func quartzToAppKit(rect: CGRect, primaryHeight: CGFloat) -> NSRect {
        NSRect(
            x: rect.origin.x,
            y: primaryHeight - (rect.origin.y + rect.size.height),
            width: rect.size.width,
            height: rect.size.height
        )
    }

    public static func quartzPointToPanelOrigin(
        quartzPoint: CGPoint,
        panelSize: CGSize,
        hotspotFromTopLeft: CGPoint,
        primaryHeight: CGFloat
    ) -> NSPoint {
        let appKitCursorY = primaryHeight - quartzPoint.y
        let hotspotFromBottomLeftY = panelSize.height - hotspotFromTopLeft.y
        return NSPoint(
            x: quartzPoint.x - hotspotFromTopLeft.x,
            y: appKitCursorY - hotspotFromBottomLeftY
        )
    }

    public static func normalizedToQuartz(
        u: Double,
        v: Double,
        contentRect: CGRect
    ) -> CGPoint {
        let cu = min(max(u, 0.0), 1.0)
        let cv = min(max(v, 0.0), 1.0)
        return CGPoint(
            x: contentRect.origin.x + cu * contentRect.size.width,
            y: contentRect.origin.y + cv * contentRect.size.height
        )
    }

    public static func hasWindowMovedOrResized(
        expected: CGRect,
        current: CGRect,
        tolerance: CGFloat = 2.0
    ) -> Bool {
        abs(expected.origin.x - current.origin.x) > tolerance
            || abs(expected.origin.y - current.origin.y) > tolerance
            || abs(expected.size.width - current.size.width) > tolerance
            || abs(expected.size.height - current.size.height) > tolerance
    }

    /// Evaluates a natural curved quadratic Bezier point at `t` in `[0, 1]`.
    public static func quadraticBezier(from p0: CGPoint, control p1: CGPoint, to p2: CGPoint, t: CGFloat) -> CGPoint {
        let u = 1.0 - t
        let tt = t * t
        let uu = u * u
        let x = uu * p0.x + 2.0 * u * t * p1.x + tt * p2.x
        let y = uu * p0.y + 2.0 * u * t * p1.y + tt * p2.y
        return CGPoint(x: x, y: y)
    }
}

public struct RunningWindowApp: Identifiable, Hashable, Sendable {
    public let id: String
    public let bundleID: String
    public let name: String
    public let pid: pid_t
    public let windowID: CGWindowID
    public let frame: CGRect
}

public enum WingmanAnnotationKind: String, Equatable, Sendable {
    case highlight
    case circle
    case arrow
    case note

    public static func fromWire(_ raw: String?) -> WingmanAnnotationKind {
        switch raw?.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() {
        case "circle", "ring": return .circle
        case "arrow", "pointer": return .arrow
        case "note", "callout", "label": return .note
        default: return .highlight
        }
    }
}

public enum WingmanAnnotationTone: String, Equatable, Sendable {
    case sky
    case teal
    case guideViolet
    case previewAmber
}

public struct WingmanAnnotationItem: Identifiable, Equatable, Sendable {
    public let id: UUID
    public let kind: WingmanAnnotationKind
    public let tone: WingmanAnnotationTone
    public let quartzRect: CGRect
    public let label: String
    public let createdAt: TimeInterval
    public let expiresAt: TimeInterval

    public init(
        id: UUID = UUID(),
        kind: WingmanAnnotationKind,
        tone: WingmanAnnotationTone = .sky,
        quartzRect: CGRect,
        label: String,
        createdAt: TimeInterval,
        expiresAt: TimeInterval
    ) {
        self.id = id
        self.kind = kind
        self.tone = tone
        self.quartzRect = quartzRect
        self.label = label
        self.createdAt = createdAt
        self.expiresAt = expiresAt
    }
}

@MainActor
public final class PrivacyPermissionChecker: ObservableObject {
    @Published public private(set) var screenRecordingGranted: Bool = false
    @Published public private(set) var accessibilityGranted: Bool = false
    @Published public private(set) var microphoneStatus: AVAuthorizationStatus = .notDetermined
    @Published public private(set) var speechRecognitionStatus: SFSpeechRecognizerAuthorizationStatus = .notDetermined

    public var microphoneAndSpeechGranted: Bool {
        microphoneStatus == .authorized && speechRecognitionStatus == .authorized
    }

    private var timer: Timer?

    public init() {
        refresh()
    }

    public func refresh() {
        screenRecordingGranted = CGPreflightScreenCaptureAccess()
        accessibilityGranted = AXIsProcessTrusted()
        microphoneStatus = AVCaptureDevice.authorizationStatus(for: .audio)
        speechRecognitionStatus = SFSpeechRecognizer.authorizationStatus()
    }

    public func startPolling() {
        stopPolling()
        refresh()
        timer = Timer.scheduledTimer(withTimeInterval: 1.5, repeats: true) { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.refresh()
            }
        }
    }

    public func stopPolling() {
        timer?.invalidate()
        timer = nil
    }

    public func requestScreenRecording() {
        _ = CGRequestScreenCaptureAccess()
        openPrivacyPane("Privacy_ScreenCapture")
        refresh()
    }

    public func requestAccessibility() {
        let key = kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String
        let opts = [key: true] as CFDictionary
        _ = AXIsProcessTrustedWithOptions(opts)
        openPrivacyPane("Privacy_Accessibility")
        refresh()
    }

    /// Clears a stale macOS TCC Accessibility entry and re-triggers authorization for the signed bundle.
    public func resetAndRequestAccessibility() {
        let bundleID = Bundle.main.bundleIdentifier ?? "in.himavarasagar.soteria"
        let proc = Process()
        proc.executableURL = URL(fileURLWithPath: "/usr/bin/tccutil")
        proc.arguments = ["reset", "Accessibility", bundleID]
        proc.standardOutput = FileHandle.nullDevice
        proc.standardError = FileHandle.nullDevice
        try? proc.run()
        proc.waitUntilExit()
        requestAccessibility()
    }

    public func requestMicrophone() {
        let status = AVCaptureDevice.authorizationStatus(for: .audio)
        microphoneStatus = status
        switch status {
        case .authorized:
            // Already authorized — never re-prompt or open System Settings.
            return
        case .notDetermined:
            AVCaptureDevice.requestAccess(for: .audio) { [weak self] _ in
                Task { @MainActor [weak self] in
                    self?.refresh()
                }
            }
        case .denied, .restricted:
            openPrivacyPane("Privacy_Microphone")
        @unknown default:
            openPrivacyPane("Privacy_Microphone")
        }
    }

    public func requestSpeechRecognition() {
        let status = SFSpeechRecognizer.authorizationStatus()
        speechRecognitionStatus = status
        switch status {
        case .authorized:
            return
        case .notDetermined:
            SFSpeechRecognizer.requestAuthorization { [weak self] _ in
                Task { @MainActor [weak self] in
                    self?.refresh()
                }
            }
        case .denied, .restricted:
            openPrivacyPane("Privacy_SpeechRecognition")
        @unknown default:
            openPrivacyPane("Privacy_SpeechRecognition")
        }
    }

    /// Requests only whichever of Microphone or Speech Recognition is not yet authorized.
    public func requestMicrophoneAndSpeech() {
        refresh()
        if microphoneStatus != .authorized {
            if microphoneStatus == .notDetermined {
                AVCaptureDevice.requestAccess(for: .audio) { [weak self] granted in
                    Task { @MainActor [weak self] in
                        guard let self else { return }
                        self.refresh()
                        if granted && self.speechRecognitionStatus != .authorized {
                            self.requestSpeechRecognition()
                        }
                    }
                }
            } else {
                openPrivacyPane("Privacy_Microphone")
            }
            return
        }
        if speechRecognitionStatus != .authorized {
            requestSpeechRecognition()
        }
    }

    public func openPrivacyPane(forTarget target: String) {
        switch target {
        case "screen_recording":
            openPrivacyPane("Privacy_ScreenCapture")
        case "accessibility":
            openPrivacyPane("Privacy_Accessibility")
        case "microphone":
            openPrivacyPane("Privacy_Microphone")
        case "speech_recognition":
            openPrivacyPane("Privacy_SpeechRecognition")
        default:
            break
        }
    }

    private func openPrivacyPane(_ pane: String) {
        if let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?\(pane)") {
            NSWorkspace.shared.open(url)
        }
    }
}

/// Thread-safe central registry of `CGWindowID` (`windowNumber`) values for Wingman's own
/// overlay panels (pill/orb, reply bubble, corner controls, keystroke badge, cursor, annotations).
/// Screen capture and window enumeration exclude ONLY these IDs so Soteria's main coding window
/// remains 100% visible, inspectable, and controllable like any other macOS app.
public final class WingmanOverlayWindowRegistry: @unchecked Sendable {
    public static let shared = WingmanOverlayWindowRegistry()

    private let lock = NSLock()
    private var windowIDs = Set<CGWindowID>()
    private var changeListeners: [UUID: @Sendable () -> Void] = [:]

    public init() {}

    @discardableResult
    public func register(windowID: CGWindowID) -> Bool {
        guard windowID != kCGNullWindowID else { return false }
        let inserted: Bool = lock.withLock {
            windowIDs.insert(windowID).inserted
        }
        if inserted {
            notifyListeners()
        }
        return inserted
    }

    @MainActor
    @discardableResult
    public func register(window: NSWindow?) -> Bool {
        guard let window, window.windowNumber > 0 else { return false }
        return register(windowID: CGWindowID(window.windowNumber))
    }

    @discardableResult
    public func unregister(windowID: CGWindowID) -> Bool {
        guard windowID != kCGNullWindowID else { return false }
        let removed: Bool = lock.withLock {
            windowIDs.remove(windowID) != nil
        }
        if removed {
            notifyListeners()
        }
        return removed
    }

    @MainActor
    @discardableResult
    public func unregister(window: NSWindow?) -> Bool {
        guard let window, window.windowNumber > 0 else { return false }
        return unregister(windowID: CGWindowID(window.windowNumber))
    }

    public func replaceAll(with ids: Set<CGWindowID>) {
        let filtered = ids.filter { $0 != kCGNullWindowID }
        let changed: Bool = lock.withLock {
            if windowIDs == filtered { return false }
            windowIDs = filtered
            return true
        }
        if changed {
            notifyListeners()
        }
    }

    public func clear() {
        replaceAll(with: [])
    }

    public func contains(_ windowID: CGWindowID) -> Bool {
        guard windowID != kCGNullWindowID else { return false }
        return lock.withLock { windowIDs.contains(windowID) }
    }

    public func excludedWindowIDs() -> Set<CGWindowID> {
        lock.withLock { windowIDs }
    }

    @discardableResult
    public func addChangeListener(_ listener: @escaping @Sendable () -> Void) -> UUID {
        let token = UUID()
        lock.withLock {
            changeListeners[token] = listener
        }
        return token
    }

    public func removeChangeListener(_ token: UUID) {
        _ = lock.withLock {
            changeListeners.removeValue(forKey: token)
        }
    }

    private func notifyListeners() {
        let listeners = lock.withLock { Array(changeListeners.values) }
        for listener in listeners {
            listener()
        }
    }
}

/// Key-capable floating NSPanel so Wingman's top-center HUD accepts keyboard input over any app
/// without activating Soteria or stealing the active app's menu bar.
final class KeyableWingmanPanel: NSPanel {
    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { false }
}

/// Non-activating, non-key floating NSPanel for passive Wingman overlays (reply bubble, pointer,
/// annotations, keystroke badge, corner controls).
final class NonActivatingOverlayPanel: NSPanel {
    override var canBecomeKey: Bool { false }
    override var canBecomeMain: Bool { false }
}

/// Sleek, proportional rounded solid-black pointer (~22pt silhouette inside a 32x32pt panel)
/// with a crisp outer-only pure-white border and smooth concave inner notch.
/// Zero status indicator, zero nameplate pill, zero colored dot, zero attached text bubble.
public final class WingmanCursorView: NSView {
    public static let panelSize = CGSize(width: 32, height: 32)
    public static let hotspotTopLeft = CGPoint(x: 5.6, y: 5.4)

    public var isClicking: Bool = false { didSet { needsDisplay = true } }
    public var isPaused: Bool = false { didSet { needsDisplay = true } }
    public var rippleProgress: CGFloat = 0 { didSet { needsDisplay = true } }

    /// Builds the sleek rounded-arrowhead pointer path (~17.5pt black core + 2.2pt outer white border = ~22pt total).
    public static func makePointerCGPath() -> CGPath {
        // Coordinates in 32x32 AppKit bottom-left space (tip near (5.6, 26.6)):
        let tip = CGPoint(x: 4.5, y: 27.5)
        let rightLobe = CGPoint(x: 26.8, y: 19.2)
        let innerNotch = CGPoint(x: 17.6, y: 14.8)
        let bottomLobe = CGPoint(x: 13.0, y: 4.8)

        let startMid = CGPoint(
            x: (bottomLobe.x + tip.x) * 0.5,
            y: (bottomLobe.y + tip.y) * 0.5
        )

        let path = CGMutablePath()
        path.move(to: startMid)
        path.addArc(tangent1End: tip, tangent2End: rightLobe, radius: 2.3)
        path.addArc(tangent1End: rightLobe, tangent2End: innerNotch, radius: 2.3)
        path.addArc(tangent1End: innerNotch, tangent2End: bottomLobe, radius: 2.6)
        path.addArc(tangent1End: bottomLobe, tangent2End: tip, radius: 2.3)
        path.closeSubpath()
        return path
    }

    public override func draw(_ dirtyRect: NSRect) {
        NSColor.clear.setFill()
        bounds.fill()

        guard let ctx = NSGraphicsContext.current?.cgContext else { return }
        let tipX = Self.hotspotTopLeft.x
        let tipY = Self.panelSize.height - Self.hotspotTopLeft.y
        let baseAlpha: CGFloat = isPaused ? 0.58 : 1.0

        // Transient click ring + tactile squish when clicking
        var clickScale: CGFloat = 1.0
        if isClicking {
            let t = max(0, min(1, rippleProgress))
            if t < 0.36 {
                let down = t / 0.36
                clickScale = 1.0 - 0.12 * sin(down * .pi * 0.5)
            } else {
                let up = (t - 0.36) / 0.64
                clickScale = 0.88 + 0.12 * (1.0 - pow(1.0 - up, 3.0))
            }

            let ease = 1.0 - pow(1.0 - t, 3.0)
            let radius = 4.2 + 8.5 * ease
            let alpha = (1.0 - t) * 0.64
            ctx.saveGState()
            ctx.setStrokeColor(CGColor(red: 1.0, green: 1.0, blue: 1.0, alpha: alpha))
            ctx.setLineWidth(1.8)
            ctx.strokeEllipse(in: CGRect(
                x: tipX - radius,
                y: tipY - radius,
                width: radius * 2.0,
                height: radius * 2.0
            ))
            ctx.restoreGState()
        }

        let pointerPath = Self.makePointerCGPath()

        ctx.saveGState()
        ctx.setAlpha(baseAlpha)
        if abs(clickScale - 1.0) > 0.001 {
            ctx.translateBy(x: tipX, y: tipY)
            ctx.scaleBy(x: clickScale, y: clickScale)
            ctx.translateBy(x: -tipX, y: -tipY)
        }

        // 1. Crisp outer-only pure-white border (4.4pt behind black fill -> 2.2pt visible outer rim) + soft shadow
        ctx.saveGState()
        ctx.setShadow(
            offset: CGSize(width: 0, height: -1.4),
            blur: 3.8,
            color: CGColor(red: 0, green: 0, blue: 0, alpha: 0.36)
        )
        ctx.addPath(pointerPath)
        ctx.setStrokeColor(CGColor(red: 1.0, green: 1.0, blue: 1.0, alpha: 1.0))
        ctx.setLineWidth(4.4)
        ctx.setLineJoin(.round)
        ctx.setLineCap(.round)
        ctx.strokePath()
        ctx.restoreGState()

        ctx.addPath(pointerPath)
        ctx.setStrokeColor(CGColor(red: 1.0, green: 1.0, blue: 1.0, alpha: 1.0))
        ctx.setLineWidth(4.3)
        ctx.setLineJoin(.round)
        ctx.setLineCap(.round)
        ctx.strokePath()

        // 2. Solid deep jet-black pointer fill (#090A0D)
        ctx.addPath(pointerPath)
        ctx.setFillColor(CGColor(red: 0.035, green: 0.039, blue: 0.051, alpha: 1.0))
        ctx.fillPath()

        ctx.restoreGState()
    }
}

/// Full-screen click-through visual canvas for Wingman:
/// - Renders the luminous sky-blue ambient perimeter border glow around the active screen
/// - Draws the bold pure-white rounded vector pointer arrow & target highlight linking on-screen replies to UI controls
/// - Renders `computer_annotate` items (`highlight`, `circle`, `arrow`, `note`)
final class WingmanAnnotationCanvasView: NSView {
    struct ReplyTargetLink: Equatable {
        let bubbleScreenFrame: NSRect
        let targetQuartzRect: CGRect
    }

    var items: [WingmanAnnotationItem] = [] { didSet { needsDisplay = true } }
    var pulsePhase: CGFloat = 0 { didSet { needsDisplay = true } }
    var showActiveAura: Bool = false { didSet { needsDisplay = true } }
    var isAuraWorking: Bool = false { didSet { needsDisplay = true } }
    var isAuraPaused: Bool = false { didSet { needsDisplay = true } }
    var replyTargetLink: ReplyTargetLink? { didSet { needsDisplay = true } }

    private func accentColor(for tone: WingmanAnnotationTone) -> NSColor {
        switch tone {
        case .sky, .teal:
            return NSColor(srgbRed: 0.145, green: 0.535, blue: 1.0, alpha: 1.0) // #2588FF Azure Sky
        case .guideViolet:
            return NSColor(srgbRed: 0.388, green: 0.400, blue: 0.945, alpha: 1.0) // #6366F1
        case .previewAmber:
            return NSColor(srgbRed: 0.918, green: 0.580, blue: 0.075, alpha: 1.0) // #EA9413
        }
    }

    override func draw(_ dirtyRect: NSRect) {
        NSColor.clear.setFill()
        bounds.fill()

        guard let win = window, let ctx = NSGraphicsContext.current?.cgContext else { return }
        let primaryHeight = CoordinateConverter.primaryDisplayHeight()
        let pulse = 0.5 + 0.5 * sin(pulsePhase * .pi * 2.0)

        // Zero blue screen perimeter glow — keep the user's desktop completely untouched!

        // Draw crisp pure-white target highlight + bold white vector arrow linking reply bubble -> target UI control
        if let link = replyTargetLink {
            let targetScreen = CoordinateConverter.quartzToAppKit(
                rect: link.targetQuartzRect,
                primaryHeight: primaryHeight
            )
            let localTarget = NSRect(
                x: targetScreen.origin.x - win.frame.origin.x,
                y: targetScreen.origin.y - win.frame.origin.y,
                width: max(targetScreen.width, 20),
                height: max(targetScreen.height, 20)
            )
            let localBubble = NSRect(
                x: link.bubbleScreenFrame.origin.x - win.frame.origin.x,
                y: link.bubbleScreenFrame.origin.y - win.frame.origin.y,
                width: link.bubbleScreenFrame.width,
                height: link.bubbleScreenFrame.height
            )
            drawReplyTargetHighlightAndWhiteArrow(
                in: ctx,
                bubbleRect: localBubble,
                targetRect: localTarget,
                pulse: pulse
            )
        }

        let now = ProcessInfo.processInfo.systemUptime
        for item in items {
            let remaining = max(0, item.expiresAt - now)
            let fadeAlpha: CGFloat = remaining < 0.35 ? CGFloat(remaining / 0.35) : 1.0
            guard fadeAlpha > 0.01 else { continue }

            let accent = accentColor(for: item.tone)
            let screenRect = CoordinateConverter.quartzToAppKit(rect: item.quartzRect, primaryHeight: primaryHeight)
            let localRect = NSRect(
                x: screenRect.origin.x - win.frame.origin.x,
                y: screenRect.origin.y - win.frame.origin.y,
                width: max(screenRect.width, 4),
                height: max(screenRect.height, 4)
            )

            switch item.kind {
            case .highlight:
                let padded = localRect.insetBy(dx: -5 - 1.2 * pulse, dy: -5 - 1.2 * pulse)
                let box = NSBezierPath(roundedRect: padded, xRadius: 10, yRadius: 10)
                if item.tone == .previewAmber {
                    let pattern: [CGFloat] = [6.0, 4.0]
                    box.setLineDash(pattern, count: 2, phase: pulsePhase * 10.0)
                }

                NSColor.white.withAlphaComponent(0.18 * fadeAlpha).setFill()
                box.fill()

                NSGraphicsContext.saveGraphicsState()
                let shadow = NSShadow()
                shadow.shadowColor = NSColor.black.withAlphaComponent(0.28 * fadeAlpha)
                shadow.shadowOffset = NSSize(width: 0, height: -1.5)
                shadow.shadowBlurRadius = 6
                shadow.set()
                NSColor.white.withAlphaComponent(0.94 * fadeAlpha).setStroke()
                box.lineWidth = 3.2
                box.stroke()
                NSGraphicsContext.restoreGraphicsState()

                if item.tone != .sky {
                    accent.withAlphaComponent(0.92 * fadeAlpha).setStroke()
                    box.lineWidth = 2.0
                    box.stroke()
                }

                if !item.label.isEmpty {
                    drawCalloutLabel(
                        item.label,
                        anchor: NSPoint(x: padded.minX, y: padded.maxY + 7),
                        accent: accent,
                        alpha: fadeAlpha
                    )
                }

            case .circle:
                let center = NSPoint(x: localRect.midX, y: localRect.midY)
                let baseRadius = max(22.0, max(localRect.width, localRect.height) * 0.5 + 8.0)
                let outerRadius = baseRadius + 7.0 * pulse

                let outerOval = NSBezierPath(ovalIn: NSRect(
                    x: center.x - outerRadius,
                    y: center.y - outerRadius,
                    width: outerRadius * 2,
                    height: outerRadius * 2
                ))
                accent.withAlphaComponent((0.44 - 0.22 * pulse) * fadeAlpha).setStroke()
                outerOval.lineWidth = 2.0
                outerOval.stroke()

                let innerOval = NSBezierPath(ovalIn: NSRect(
                    x: center.x - baseRadius,
                    y: center.y - baseRadius,
                    width: baseRadius * 2,
                    height: baseRadius * 2
                ))
                NSColor.white.withAlphaComponent(0.92 * fadeAlpha).setStroke()
                innerOval.lineWidth = 4.0
                innerOval.stroke()

                accent.withAlphaComponent(0.96 * fadeAlpha).setStroke()
                innerOval.lineWidth = 2.4
                innerOval.stroke()

                if !item.label.isEmpty {
                    drawCalloutLabel(
                        item.label,
                        anchor: NSPoint(x: center.x - 36, y: center.y + baseRadius + 9),
                        accent: accent,
                        alpha: fadeAlpha
                    )
                }

            case .arrow:
                let tip = NSPoint(x: localRect.midX + 2.5 * pulse, y: localRect.midY + 2.5 * pulse)
                let tail = NSPoint(x: tip.x + 56, y: tip.y + 46)
                drawCrispWhiteVectorArrow(in: ctx, from: tail, to: tip, alpha: fadeAlpha)

                if !item.label.isEmpty {
                    drawCalloutLabel(
                        item.label,
                        anchor: NSPoint(x: tail.x - 10, y: tail.y + 8),
                        accent: accent,
                        alpha: fadeAlpha
                    )
                }

            case .note:
                let text = item.label.isEmpty ? "Wingman" : item.label
                drawCalloutLabel(
                    text,
                    anchor: NSPoint(x: localRect.minX, y: localRect.maxY + 4),
                    accent: accent,
                    alpha: fadeAlpha
                )
            }
        }
    }

    private func drawAmbientSkyPerimeterGlow(in ctx: CGContext, windowFrame: NSRect, pulse: CGFloat) {
        let activeScreenFrame = (NSScreen.main ?? NSScreen.screens.first)?.frame ?? windowFrame
        let screenRect = NSRect(
            x: activeScreenFrame.origin.x - windowFrame.origin.x,
            y: activeScreenFrame.origin.y - windowFrame.origin.y,
            width: activeScreenFrame.width,
            height: activeScreenFrame.height
        )

        let intensity: CGFloat
        if isAuraPaused {
            intensity = 0.34
        } else if isAuraWorking {
            intensity = 0.78 + 0.22 * pulse
        } else {
            intensity = 0.64 + 0.10 * pulse
        }

        let colorSpace = CGColorSpace(name: CGColorSpace.sRGB) ?? CGColorSpaceCreateDeviceRGB()
        let edgeColors: [CGColor] = [
            CGColor(colorSpace: colorSpace, components: [0.13, 0.56, 1.00, 0.44 * intensity])!,
            CGColor(colorSpace: colorSpace, components: [0.33, 0.73, 1.00, 0.18 * intensity])!,
            CGColor(colorSpace: colorSpace, components: [0.46, 0.82, 1.00, 0.0])!,
        ]
        guard let gradient = CGGradient(
            colorsSpace: colorSpace,
            colors: edgeColors as CFArray,
            locations: [0.0, 0.42, 1.0]
        ) else { return }

        ctx.saveGState()
        ctx.clip(to: screenRect)

        // Top luminous sky band (deepest & richest, framing the top-center capsule)
        let topDepth: CGFloat = 68.0
        ctx.saveGState()
        ctx.clip(to: CGRect(x: screenRect.minX, y: screenRect.maxY - topDepth, width: screenRect.width, height: topDepth))
        ctx.drawLinearGradient(
            gradient,
            start: CGPoint(x: screenRect.midX, y: screenRect.maxY),
            end: CGPoint(x: screenRect.midX, y: screenRect.maxY - topDepth),
            options: []
        )
        ctx.restoreGState()

        // Bottom band
        let bottomDepth: CGFloat = 38.0
        ctx.saveGState()
        ctx.clip(to: CGRect(x: screenRect.minX, y: screenRect.minY, width: screenRect.width, height: bottomDepth))
        ctx.drawLinearGradient(
            gradient,
            start: CGPoint(x: screenRect.midX, y: screenRect.minY),
            end: CGPoint(x: screenRect.midX, y: screenRect.minY + bottomDepth),
            options: []
        )
        ctx.restoreGState()

        // Left band
        let sideDepth: CGFloat = 44.0
        ctx.saveGState()
        ctx.clip(to: CGRect(x: screenRect.minX, y: screenRect.minY, width: sideDepth, height: screenRect.height))
        ctx.drawLinearGradient(
            gradient,
            start: CGPoint(x: screenRect.minX, y: screenRect.midY),
            end: CGPoint(x: screenRect.minX + sideDepth, y: screenRect.midY),
            options: []
        )
        ctx.restoreGState()

        // Right band
        ctx.saveGState()
        ctx.clip(to: CGRect(x: screenRect.maxX - sideDepth, y: screenRect.minY, width: sideDepth, height: screenRect.height))
        ctx.drawLinearGradient(
            gradient,
            start: CGPoint(x: screenRect.maxX, y: screenRect.midY),
            end: CGPoint(x: screenRect.maxX - sideDepth, y: screenRect.midY),
            options: []
        )
        ctx.restoreGState()

        // Crisp luminous sky-blue outer display rim
        let rimRect = screenRect.insetBy(dx: 1.25, dy: 1.25)
        let rimPath = CGPath(
            roundedRect: rimRect,
            cornerWidth: 12,
            cornerHeight: 12,
            transform: nil
        )
        ctx.addPath(rimPath)
        ctx.setStrokeColor(
            CGColor(colorSpace: colorSpace, components: [0.22, 0.63, 1.00, 0.72 * intensity])!
        )
        ctx.setLineWidth(2.5)
        ctx.strokePath()

        ctx.restoreGState()
    }

    private func drawReplyTargetHighlightAndWhiteArrow(
        in ctx: CGContext,
        bubbleRect: NSRect,
        targetRect: NSRect,
        pulse: CGFloat
    ) {
        let paddedTarget = targetRect.insetBy(dx: -5, dy: -5)
        let highlightPath = NSBezierPath(roundedRect: paddedTarget, xRadius: 9, yRadius: 9)
        NSColor.white.withAlphaComponent(0.20).setFill()
        highlightPath.fill()

        NSGraphicsContext.saveGraphicsState()
        let boxShadow = NSShadow()
        boxShadow.shadowColor = NSColor.black.withAlphaComponent(0.26)
        boxShadow.shadowOffset = NSSize(width: 0, height: -1)
        boxShadow.shadowBlurRadius = 5
        boxShadow.set()
        NSColor.white.withAlphaComponent(0.92).setStroke()
        highlightPath.lineWidth = 2.2
        highlightPath.stroke()
        NSGraphicsContext.restoreGraphicsState()

        // Compute clean anchor points from reply bubble near-edge -> target highlight near-corner/edge
        let targetCenter = CGPoint(x: paddedTarget.midX, y: paddedTarget.midY)
        let clampedBubbleX = min(max(bubbleRect.minX + 14, targetCenter.x), bubbleRect.maxX - 14)
        let clampedBubbleY = min(max(bubbleRect.minY + 14, targetCenter.y), bubbleRect.maxY - 14)

        var tail: CGPoint
        if bubbleRect.minX >= paddedTarget.maxX + 16 {
            tail = CGPoint(x: bubbleRect.minX - 10, y: clampedBubbleY)
        } else if bubbleRect.maxX <= paddedTarget.minX - 16 {
            tail = CGPoint(x: bubbleRect.maxX + 10, y: clampedBubbleY)
        } else if bubbleRect.minY >= paddedTarget.maxY + 16 {
            tail = CGPoint(x: clampedBubbleX, y: bubbleRect.minY - 10)
        } else {
            tail = CGPoint(x: clampedBubbleX, y: bubbleRect.maxY + 10)
        }

        let rawTargetEdge = CGPoint(
            x: min(max(paddedTarget.minX, tail.x), paddedTarget.maxX),
            y: min(max(paddedTarget.minY, tail.y), paddedTarget.maxY)
        )
        let dx = rawTargetEdge.x - tail.x
        let dy = rawTargetEdge.y - tail.y
        let dist = hypot(dx, dy)
        guard dist >= 18 else { return }

        let ux = dx / dist
        let uy = dy / dist
        let nudge = 2.0 * pulse
        let tip = CGPoint(
            x: rawTargetEdge.x - ux * (5.0 - nudge),
            y: rawTargetEdge.y - uy * (5.0 - nudge)
        )
        tail = CGPoint(x: tail.x + ux * 2.0, y: tail.y + uy * 2.0)

        drawCrispWhiteVectorArrow(in: ctx, from: tail, to: tip, alpha: 1.0)
    }

    private func drawCrispWhiteVectorArrow(in ctx: CGContext, from tail: CGPoint, to tip: CGPoint, alpha: CGFloat) {
        let dx = tip.x - tail.x
        let dy = tip.y - tail.y
        let len = hypot(dx, dy)
        guard len > 8 else { return }

        let angle = atan2(dy, dx)
        let wingLength: CGFloat = min(16.0, max(11.0, len * 0.28))
        let wingAngle: CGFloat = 0.64 // ~36.7 degrees open V-chevron

        let wing1 = CGPoint(
            x: tip.x - wingLength * cos(angle - wingAngle),
            y: tip.y - wingLength * sin(angle - wingAngle)
        )
        let wing2 = CGPoint(
            x: tip.x - wingLength * cos(angle + wingAngle),
            y: tip.y - wingLength * sin(angle + wingAngle)
        )

        let arrowPath = CGMutablePath()
        arrowPath.move(to: tail)
        arrowPath.addLine(to: tip)
        arrowPath.move(to: wing1)
        arrowPath.addLine(to: tip)
        arrowPath.addLine(to: wing2)

        ctx.saveGState()
        ctx.setShadow(
            offset: CGSize(width: 0, height: -1.6),
            blur: 6.5,
            color: CGColor(red: 0, green: 0, blue: 0, alpha: 0.40 * alpha)
        )
        ctx.addPath(arrowPath)
        ctx.setStrokeColor(CGColor(red: 1.0, green: 1.0, blue: 1.0, alpha: 0.98 * alpha))
        ctx.setLineWidth(4.6)
        ctx.setLineCap(.round)
        ctx.setLineJoin(.round)
        ctx.strokePath()
        ctx.restoreGState()
    }

    private func drawCalloutLabel(_ text: String, anchor: NSPoint, accent: NSColor, alpha: CGFloat) {
        let attrs: [NSAttributedString.Key: Any] = [
            .font: NSFont.systemFont(ofSize: 12, weight: .semibold),
            .foregroundColor: NSColor.white.withAlphaComponent(alpha)
        ]
        let str = text as NSString
        let textSize = str.size(withAttributes: attrs)
        let w = min(332, textSize.width + 26)
        let h: CGFloat = max(25, textSize.height + 9)
        let clampedX = min(max(10, anchor.x), max(10, bounds.width - w - 10))
        let clampedY = min(max(10, anchor.y), max(10, bounds.height - h - 10))
        let pillRect = NSRect(x: clampedX, y: clampedY, width: w, height: h)
        let pill = NSBezierPath(roundedRect: pillRect, xRadius: h / 2, yRadius: h / 2)

        NSGraphicsContext.saveGraphicsState()
        let shadow = NSShadow()
        shadow.shadowColor = NSColor.black.withAlphaComponent(0.32 * alpha)
        shadow.shadowOffset = NSSize(width: 0, height: -2)
        shadow.shadowBlurRadius = 8
        shadow.set()

        NSColor(srgbRed: 0.065, green: 0.075, blue: 0.095, alpha: 0.94 * alpha).setFill()
        pill.fill()
        NSGraphicsContext.restoreGraphicsState()

        NSColor.white.withAlphaComponent(0.22 * alpha).setStroke()
        pill.lineWidth = 1.0
        pill.stroke()

        let dotRect = NSRect(x: pillRect.minX + 8.5, y: pillRect.midY - 3, width: 6, height: 6)
        accent.withAlphaComponent(alpha).setFill()
        NSBezierPath(ovalIn: dotRect).fill()

        let drawRect = NSRect(
            x: pillRect.minX + 18.5,
            y: pillRect.minY + (h - textSize.height) / 2,
            width: w - 25,
            height: textSize.height
        )
        str.draw(with: drawRect, options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine], attributes: attrs)
    }
}

private struct TargetPillContent: View {
    let appName: String
    let isPaused: Bool
    let onPauseToggle: () -> Void
    let onStop: () -> Void

    var body: some View {
        HStack(spacing: 10) {
            Circle()
                .fill(isPaused ? Color(hex: 0xE8B04B) : Color(hex: 0x2A8BFF))
                .frame(width: 7, height: 7)
            Text(isPaused ? "Paused in \(appName)" : "Wingman in \(appName)")
                .font(.system(size: 12, weight: .semibold))
                .foregroundColor(Color(hex: 0xFAF9F6))

            Divider()
                .frame(height: 12)
                .background(Color.white.opacity(0.2))

            Button(isPaused ? "Resume" : "Pause", action: onPauseToggle)
                .buttonStyle(.plain)
                .font(.system(size: 11.5, weight: .medium))
                .foregroundColor(Color(hex: 0xE6E4DD))
                .padding(.horizontal, 8)
                .padding(.vertical, 3)
                .background(Color.white.opacity(0.12), in: Capsule())

            Button("Stop", action: onStop)
                .buttonStyle(.plain)
                .font(.system(size: 11.5, weight: .semibold))
                .foregroundColor(Color(hex: 0xF58B76))
                .padding(.horizontal, 8)
                .padding(.vertical, 3)
                .background(Color.white.opacity(0.10), in: Capsule())
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 7)
        .background(
            Color(hex: 0x101318).opacity(0.90),
            in: Capsule()
        )
        .overlay(
            Capsule().stroke(Color.white.opacity(0.18), lineWidth: 0.75)
        )
        .shadow(color: .black.opacity(0.24), radius: 14, y: 4)
    }
}

/// Detached top-right frosted circular Pause/Resume control (`||` / `▶`) with hover-revealed
/// Recorded Work (`clock.arrow.circlepath`) and Exit (`xmark`) circles — keeping the center HUD 100% pure.
private struct WingmanCornerControlsView: View {
    let isPaused: Bool
    let showWorkLog: Bool
    let workRecordCount: Int
    let onPauseToggle: () -> Void
    let onToggleWorkLog: () -> Void
    let onCloseWingman: () -> Void

    @State private var hoveringCluster: Bool = false

    private static let darkInk = Color(hex: 0x0C1320)
    private static let skyBlue = Color(hex: 0x1D74FF)

    var body: some View {
        HStack(spacing: 8) {
            if hoveringCluster || showWorkLog {
                Button(action: onToggleWorkLog) {
                    ZStack(alignment: .topTrailing) {
                        Image(systemName: "clock.arrow.circlepath")
                            .font(.system(size: 12.5, weight: .semibold))
                            .foregroundStyle(showWorkLog ? Self.skyBlue : Self.darkInk.opacity(0.84))
                            .frame(width: 32, height: 32)
                            .background(frostedCircleFill(highlighted: showWorkLog))

                        if workRecordCount > 0 {
                            Circle()
                                .fill(Self.skyBlue)
                                .frame(width: 7, height: 7)
                                .overlay(Circle().stroke(Color.white, lineWidth: 1.2))
                                .offset(x: 1, y: -1)
                        }
                    }
                }
                .buttonStyle(.plain)
                .help("Recorded Wingman work (\(workRecordCount)) — standalone & deletable")
                .transition(.opacity.combined(with: .scale(scale: 0.88)))

                Button(action: onCloseWingman) {
                    Image(systemName: "xmark")
                        .font(.system(size: 11.5, weight: .bold))
                        .foregroundStyle(Self.darkInk.opacity(0.82))
                        .frame(width: 32, height: 32)
                        .background(frostedCircleFill(highlighted: false))
                }
                .buttonStyle(.plain)
                .help("Close Wingman (⌃Space)")
                .transition(.opacity.combined(with: .scale(scale: 0.88)))
            }

            Button(action: onPauseToggle) {
                Image(systemName: isPaused ? "play.fill" : "pause.fill")
                    .font(.system(size: 12.5, weight: .bold))
                    .foregroundStyle(isPaused ? Self.skyBlue : Self.darkInk)
                    .frame(width: 34, height: 34)
                    .background(frostedCircleFill(highlighted: isPaused))
            }
            .buttonStyle(.plain)
            .help(isPaused ? "Resume Wingman" : "Pause Wingman")
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 14)
        .contentShape(Rectangle())
        .onHover { inside in
            withAnimation(.spring(response: 0.22, dampingFraction: 0.82)) {
                hoveringCluster = inside
            }
        }
    }

    @ViewBuilder
    private func frostedCircleFill(highlighted: Bool) -> some View {
        ZStack {
            LiquidFrostedGlassSurface()
            Circle()
                .fill(
                    LinearGradient(
                        colors: highlighted
                            ? [Color.white.opacity(0.62), Color.white.opacity(0.40)]
                            : [Color.white.opacity(0.50), Color.white.opacity(0.28)],
                        startPoint: .top,
                        endPoint: .bottom
                    )
                )
        }
        .clipShape(Circle())
        .overlay(
            Circle()
                .strokeBorder(
                    highlighted ? Self.skyBlue.opacity(0.45) : Color.white.opacity(0.78),
                    lineWidth: 1.0
                )
        )
        .shadow(color: Color.black.opacity(0.16), radius: 8, x: 0, y: 3)
    }
}

/// Compact floating dark translucent keyboard/shortcut badge shown briefly when Wingman types or presses shortcuts.
private struct WingmanKeystrokeBadgeView: View {
    let label: String

    var body: some View {
        HStack(spacing: 6) {
            Image(systemName: "keyboard")
                .font(.system(size: 11, weight: .semibold))
                .foregroundStyle(Color(hex: 0x7AD0FF))
            Text(label)
                .font(.system(size: 11.5, weight: .semibold, design: .rounded))
                .foregroundStyle(Color.white.opacity(0.95))
                .lineLimit(1)
        }
        .padding(.horizontal, 11)
        .padding(.vertical, 6)
        .background(Color(hex: 0x13161C).opacity(0.92), in: Capsule())
        .overlay(
            Capsule()
                .strokeBorder(Color.white.opacity(0.22), lineWidth: 0.85)
        )
        .shadow(color: Color.black.opacity(0.28), radius: 10, x: 0, y: 4)
    }
}

/// Pure-white headerless floating on-screen speech bubble posted directly onto the desktop
/// (anchored beside the target UI element with a bold pure-white pointer arrow when acting on a control).
public struct WingmanOnScreenReplyCard: View {
    public let text: String
    public let activeAction: String?
    public let isStreaming: Bool
    public let isError: Bool
    public let onCopy: () -> Void
    public let onDismiss: () -> Void

    @State private var appeared: Bool = false
    @State private var copiedFeedback: Bool = false
    @State private var pulseGlow: Bool = false
    @State private var hoveringCard: Bool = false

    public init(
        text: String,
        activeAction: String?,
        isStreaming: Bool,
        isError: Bool = false,
        onCopy: @escaping () -> Void,
        onDismiss: @escaping () -> Void
    ) {
        self.text = text
        self.activeAction = activeAction
        self.isStreaming = isStreaming
        self.isError = isError
        self.onCopy = onCopy
        self.onDismiss = onDismiss
    }

    private static let skyPrimary = Color(hex: 0x1D74FF)
    private static let crispInk = Color(hex: 0x111318)
    private static let errorCrimson = Color(hex: 0xC83228)

    public static func cleanDisplayMarkdown(_ raw: String) -> String {
        var out = raw
        if let regex = try? NSRegularExpression(
            pattern: #"```soteria-ui[\s\S]*?```"#,
            options: [.caseInsensitive]
        ) {
            out = regex.stringByReplacingMatches(
                in: out,
                range: NSRange(out.startIndex..., in: out),
                withTemplate: ""
            )
        }
        return out.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    public static func preferredBubbleWidth(for cleanedText: String, activeAction: String?) -> CGFloat {
        if cleanedText.isEmpty {
            let act = (activeAction ?? "Working…") as NSString
            let w = act.size(withAttributes: [.font: NSFont.systemFont(ofSize: 14.5, weight: .medium)]).width
            return min(340, max(176, ceil(w) + 66))
        }
        let sample = cleanedText.replacingOccurrences(of: "\n", with: " ") as NSString
        let singleLine = sample.size(withAttributes: [.font: NSFont.systemFont(ofSize: 16, weight: .regular)]).width
        return min(492, max(96, ceil(min(singleLine + 48, 492))))
    }

    public var body: some View {
        let displayBody = Self.cleanDisplayMarkdown(text)
        let targetWidth = Self.preferredBubbleWidth(for: displayBody, activeAction: activeAction)

        ZStack(alignment: .topTrailing) {
            Group {
                if !displayBody.isEmpty {
                    ScrollView(.vertical, showsIndicators: false) {
                        Text(Self.attributedDisplay(displayBody))
                            .font(.system(size: 16, weight: .regular))
                            .foregroundStyle(isError ? Self.errorCrimson : Self.crispInk)
                            .lineSpacing(4.2)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .fixedSize(horizontal: false, vertical: true)
                            .textSelection(.enabled)
                    }
                    .frame(maxHeight: 210)
                    .fixedSize(horizontal: false, vertical: true)
                } else if let action = activeAction, !action.isEmpty {
                    HStack(spacing: 9) {
                        Circle()
                            .fill(isError ? Self.errorCrimson : Self.skyPrimary)
                            .frame(width: 8, height: 8)
                            .scaleEffect(pulseGlow ? 1.18 : 0.86)
                        Text(action)
                            .font(.system(size: 14.5, weight: .medium))
                            .foregroundStyle(Self.crispInk.opacity(0.82))
                            .lineLimit(1)
                    }
                }
            }
            .padding(.horizontal, 22)
            .padding(.vertical, displayBody.isEmpty ? 12 : 15)
            .frame(width: targetWidth, alignment: .leading)
            .background(
                (isError ? Color(hex: 0xFFF7F6) : Color.white).opacity(0.97),
                in: RoundedRectangle(cornerRadius: 21, style: .continuous)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 21, style: .continuous)
                    .strokeBorder(
                        isError
                            ? Self.errorCrimson.opacity(0.32)
                            : Color.black.opacity(0.07),
                        lineWidth: 1.0
                    )
            )
            .shadow(color: Color.black.opacity(0.14), radius: 11, x: 0, y: 4)

            // Hover-only subtle floating Copy / Dismiss controls (zero permanent header clutter!)
            if hoveringCard {
                HStack(spacing: 4) {
                    if !displayBody.isEmpty {
                        Button {
                            onCopy()
                            withAnimation(.easeOut(duration: 0.16)) {
                                copiedFeedback = true
                            }
                            DispatchQueue.main.asyncAfter(deadline: .now() + 1.2) {
                                withAnimation(.easeOut(duration: 0.18)) {
                                    copiedFeedback = false
                                }
                            }
                        } label: {
                            Image(systemName: copiedFeedback ? "checkmark" : "doc.on.doc")
                                .font(.system(size: 10, weight: .semibold))
                                .foregroundStyle(copiedFeedback ? Color(hex: 0x16803C) : Self.crispInk.opacity(0.68))
                                .frame(width: 22, height: 22)
                                .background(Color(hex: 0xF1F3F6), in: Circle())
                        }
                        .buttonStyle(.plain)
                        .help("Copy reply")
                    }

                    Button(action: onDismiss) {
                        Image(systemName: "xmark")
                            .font(.system(size: 9.5, weight: .bold))
                            .foregroundStyle(Self.crispInk.opacity(0.68))
                            .frame(width: 22, height: 22)
                            .background(Color(hex: 0xF1F3F6), in: Circle())
                    }
                    .buttonStyle(.plain)
                    .help("Dismiss")
                }
                .padding(6)
                .transition(.opacity)
            }
        }
        .onHover { inside in
            withAnimation(.easeOut(duration: 0.14)) {
                hoveringCard = inside
            }
        }
        .scaleEffect(appeared ? 1.0 : 0.96)
        .opacity(appeared ? 1.0 : 0.0)
        .onAppear {
            withAnimation(.spring(response: 0.26, dampingFraction: 0.84)) {
                appeared = true
            }
            withAnimation(.easeInOut(duration: 0.85).repeatForever(autoreverses: true)) {
                pulseGlow = true
            }
        }
    }

    private static func attributedDisplay(_ text: String) -> AttributedString {
        if let parsed = try? AttributedString(
            markdown: text,
            options: AttributedString.MarkdownParsingOptions(
                interpretedSyntax: .inlineOnlyPreservingWhitespace
            )
        ) {
            return parsed
        }
        return AttributedString(text)
    }
}

/// Manages Wingman's top-center orb bar, pure black-and-white rounded cursor,
/// floating on-screen reply overlay, live desktop annotations, `⌃Space` toggle, and `Esc × 2` stop.
@MainActor
public final class DesktopOverlayEngine: ObservableObject {
    @Published public private(set) var activeAnnotations: [WingmanAnnotationItem] = []
    @Published public private(set) var isWingmanPanelVisible: Bool = false
    @Published public private(set) var isSecondCursorAlive: Bool = false
    @Published public private(set) var isOnScreenReplyVisible: Bool = false
    @Published public private(set) var currentOnScreenReplyText: String = ""
    @Published public private(set) var currentReplyAnchorTargetRect: CGRect?
    @Published public private(set) var wingmanSessionActive: Bool = false
    public private(set) var activeWingmanFlowID: String = ""

    /// True if any Wingman overlay NSPanel instance is still allocated or visible.
    public var hasAnyLiveWingmanPanel: Bool {
        let panels: [NSPanel?] = [
            wingmanPanel,
            replyPanel,
            cornerPanel,
            keystrokePanel,
            cursorPanel,
            pillPanel,
            annotationPanel,
        ]
        return panels.contains { $0 != nil }
    }

    private var cursorPanel: NSPanel?
    private var cursorView: WingmanCursorView?
    private var pillPanel: NSPanel?
    private var annotationPanel: NSPanel?
    private var annotationView: WingmanAnnotationCanvasView?
    private var wingmanPanel: KeyableWingmanPanel?
    private var cornerPanel: NSPanel?
    private var keystrokePanel: NSPanel?
    private var keystrokeHideTask: Task<Void, Never>?
    private var replyPanel: NSPanel?
    private var replyAutoDismissTask: Task<Void, Never>?
    private static let replyPanelShadowInset: CGFloat = 26.0
    private var savedWingmanOrigin: NSPoint?
    private var userDraggedWingmanPanel: Bool = false
    private var pendingWingmanResize: Bool = false
    private var pendingWingmanFocusInput: Bool = false
    private var wingmanMeasureSize: (() -> NSSize)?

    private var motionTimer: Timer?
    private var annotationTimer: Timer?
    private var startPt: CGPoint = .zero
    private var controlPt: CGPoint = .zero
    private var targetPt: CGPoint = .zero
    private var currentCursorPt: CGPoint = .zero
    private var motionStart: TimeInterval = 0
    private var motionDuration: TimeInterval = 0.24
    private var arcFlipSign: CGFloat = 1.0

    private var lastEscTime: TimeInterval = 0
    private var globalKeyMonitor: Any?
    private var localKeyMonitor: Any?

    public var enableControlSpaceShortcut: Bool = true
    public var persistentPresenceEnabled: Bool = false
    public var showActiveScreenAura: Bool = false {
        didSet {
            updateAnnotationCanvasVisibility()
        }
    }
    public var isScreenAuraWorking: Bool = false {
        didSet {
            annotationView?.isAuraWorking = isScreenAuraWorking
            annotationView?.needsDisplay = true
        }
    }
    public var isScreenAuraPaused: Bool = false {
        didSet {
            annotationView?.isAuraPaused = isScreenAuraPaused
            cursorView?.isPaused = isScreenAuraPaused
            annotationView?.needsDisplay = true
        }
    }

    public var onEmergencyStop: (() -> Void)?
    public var onPauseToggle: (() -> Void)?
    public var onToggleWingman: (() -> Void)?
    public var onToggleVoiceOrb: (() -> Void)?
    public var onToggleWorkLog: (() -> Void)?
    public var onCloseWingman: (() -> Void)?
    public var onDismissReply: (() -> Void)?
    public var isActiveTaskRunning: (() -> Bool)?

    public init() {}

    public func installEmergencyStopMonitor() {
        removeEmergencyStopMonitor()
        globalKeyMonitor = NSEvent.addGlobalMonitorForEvents(matching: .keyDown) { [weak self] ev in
            let code = ev.keyCode
            let flags = ev.modifierFlags.intersection(.deviceIndependentFlagsMask)
            if code == 53 {
                Task { @MainActor [weak self] in
                    self?.recordEscapeTap()
                }
            } else if code == 49 && flags == [.control] {
                Task { @MainActor [weak self] in
                    guard let self, self.enableControlSpaceShortcut else { return }
                    self.onToggleWingman?()
                }
            } else if code == 2 && flags == [.command] {
                Task { @MainActor [weak self] in
                    guard let self, self.wingmanSessionActive else { return }
                    self.onToggleVoiceOrb?()
                }
            }
        }
        localKeyMonitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] ev in
            let code = ev.keyCode
            let flags = ev.modifierFlags.intersection(.deviceIndependentFlagsMask)
            if code == 53 {
                let consumed = self?.recordEscapeTap() ?? false
                return consumed ? nil : ev
            }
            if code == 49 && flags == [.control], self?.enableControlSpaceShortcut == true {
                Task { @MainActor [weak self] in
                    self?.onToggleWingman?()
                }
                return nil
            }
            if code == 2 && flags == [.command], self?.wingmanSessionActive == true {
                Task { @MainActor [weak self] in
                    self?.onToggleVoiceOrb?()
                }
                return nil
            }
            return ev
        }
    }

    public func removeEmergencyStopMonitor() {
        if let g = globalKeyMonitor { NSEvent.removeMonitor(g) }
        if let l = localKeyMonitor { NSEvent.removeMonitor(l) }
        globalKeyMonitor = nil
        localKeyMonitor = nil
    }

    public enum EscapeAction: Equatable {
        case ignored
        case armedDoubleEscape
        case abortActiveTask
        case dismissOverlay
    }

    /// Pure state transition for `Esc` presses:
    /// - When a Wingman task is actively streaming: double-pressing `Esc` within 1.0s immediately
    ///   aborts the active task without closing the overlay.
    /// - When Wingman is active and idle: single `Esc` dismisses Wingman cleanly (leaving nothing on screen).
    @discardableResult
    public func handleEscapePress(at now: TimeInterval, isTaskStreaming: Bool) -> EscapeAction {
        guard wingmanSessionActive else {
            if isTaskStreaming {
                if now - lastEscTime <= 1.0 {
                    lastEscTime = 0
                    hideTransientOverlays(keepSecondCursorIfWingmanActive: true)
                    onEmergencyStop?()
                    return .abortActiveTask
                }
                lastEscTime = now
                return .armedDoubleEscape
            }
            return .ignored
        }

        if isTaskStreaming {
            if now - lastEscTime <= 1.0 {
                lastEscTime = 0
                hideTransientOverlays(keepSecondCursorIfWingmanActive: true)
                onEmergencyStop?()
                return .abortActiveTask
            }
            lastEscTime = now
            return .armedDoubleEscape
        }

        lastEscTime = 0
        onCloseWingman?()
        return .dismissOverlay
    }

    @discardableResult
    private func recordEscapeTap() -> Bool {
        let now = ProcessInfo.processInfo.systemUptime
        let streaming = isActiveTaskRunning?() ?? false
        let action = handleEscapePress(at: now, isTaskStreaming: streaming)
        return action == .abortActiveTask || action == .dismissOverlay
    }

    /// Synchronizes all live Wingman overlay panel `windowNumber`s into `WingmanOverlayWindowRegistry.shared`.
    public func syncOverlayWindowRegistry() {
        let panels: [NSPanel?] = [
            wingmanPanel,
            replyPanel,
            cornerPanel,
            keystrokePanel,
            cursorPanel,
            pillPanel,
            annotationPanel,
        ]
        var ids = Set<CGWindowID>()
        for panel in panels {
            if let num = panel?.windowNumber, num > 0 {
                ids.insert(CGWindowID(num))
            }
        }
        WingmanOverlayWindowRegistry.shared.replaceAll(with: ids)
    }

    // MARK: - Top-Center Floating Wingman Bar + Top-Right Corner Controls

    /// Marks a new Wingman session active so overlay panels and replies for `flowID` may present.
    public func beginWingmanSession(flowID: String) {
        wingmanSessionActive = true
        activeWingmanFlowID = flowID
    }

    /// Deterministically cancels all Wingman timers/animations, orders out every Wingman NSPanel,
    /// clears their contentViews (including NSVisualEffectView backdrops), and releases panel instances
    /// so zero ghost windows or shadows can ever linger after `exitWingman()`.
    public func teardownAllWingmanPanels() {
        wingmanSessionActive = false
        activeWingmanFlowID = ""
        persistentPresenceEnabled = false
        isScreenAuraWorking = false
        isScreenAuraPaused = false
        showActiveScreenAura = false

        // 1. Cancel all pending timers & async hide/auto-dismiss tasks immediately.
        replyAutoDismissTask?.cancel()
        replyAutoDismissTask = nil
        keystrokeHideTask?.cancel()
        keystrokeHideTask = nil
        motionTimer?.invalidate()
        motionTimer = nil
        annotationTimer?.invalidate()
        annotationTimer = nil

        // 2. Synchronously hide every Wingman overlay NSPanel without implicit fade animations,
        // and defer contentView/close teardown to the next main-queue turn so clicking a SwiftUI
        // button inside one of these panels never destroys its NSHostingView mid-event/layout.
        NSAnimationContext.beginGrouping()
        NSAnimationContext.current.duration = 0
        NSAnimationContext.current.allowsImplicitAnimation = false

        var panelsToClose: [NSPanel] = []
        let hidePanel: (NSPanel?) -> Void = { panel in
            guard let panel else { return }
            panel.alphaValue = 0
            panel.ignoresMouseEvents = true
            panel.orderOut(nil)
            panelsToClose.append(panel)
        }

        annotationView?.items = []
        annotationView?.showActiveAura = false
        annotationView?.replyTargetLink = nil
        hidePanel(annotationPanel)
        annotationPanel = nil
        annotationView = nil

        hidePanel(replyPanel)
        replyPanel = nil

        hidePanel(wingmanPanel)
        wingmanPanel = nil

        hidePanel(cornerPanel)
        cornerPanel = nil

        hidePanel(keystrokePanel)
        keystrokePanel = nil

        hidePanel(cursorPanel)
        cursorPanel = nil
        cursorView = nil

        hidePanel(pillPanel)
        pillPanel = nil

        NSAnimationContext.endGrouping()

        if !panelsToClose.isEmpty {
            DispatchQueue.main.async {
                for panel in panelsToClose {
                    panel.orderOut(nil)
                    panel.contentView = nil
                    panel.close()
                }
            }
        }

        // 3. Reset all published & geometric tracking state and clear overlay window ID registry.
        WingmanOverlayWindowRegistry.shared.clear()
        activeAnnotations.removeAll()
        isWingmanPanelVisible = false
        isSecondCursorAlive = false
        isOnScreenReplyVisible = false
        currentOnScreenReplyText = ""
        currentReplyAnchorTargetRect = nil
        savedWingmanOrigin = nil
        userDraggedWingmanPanel = false
        wingmanMeasureSize = nil
        currentCursorPt = .zero
        targetPt = .zero
    }

    public func showWingmanPanel<Content: View>(rootView: Content, focusInput: Bool = true) {
        wingmanSessionActive = true
        if let existing = wingmanPanel, existing.contentView != nil {
            resizeWingmanPanelToFit(focusInput: focusInput)
            return
        }

        let controller = NSHostingController(rootView: rootView)
        controller.sizingOptions = []
        let hosting = controller.view
        hosting.wantsLayer = true
        hosting.layer?.backgroundColor = CGColor.clear
        wingmanMeasureSize = {
            controller.sizeThatFits(in: CGSize(width: 680, height: 640))
        }
        let measured = controller.sizeThatFits(in: CGSize(width: 680, height: 640))
        let size = NSSize(width: max(76, ceil(measured.width)), height: max(72, ceil(measured.height)))
        hosting.frame = NSRect(origin: .zero, size: size)
        hosting.autoresizingMask = [.width, .height]

        let p = KeyableWingmanPanel(
            contentRect: NSRect(origin: .zero, size: size),
            styleMask: [.borderless, .nonactivatingPanel],
            backing: .buffered,
            defer: false
        )
        p.isOpaque = false
        p.backgroundColor = .clear
        p.hasShadow = false
        p.isMovableByWindowBackground = true
        p.hidesOnDeactivate = false
        p.becomesKeyOnlyIfNeeded = false
        p.level = .floating
        p.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
        p.contentView = hosting
        wingmanPanel = p
        syncOverlayWindowRegistry()
        userDraggedWingmanPanel = false
        savedWingmanOrigin = nil

        positionAndPresentWingmanPanel(p, size: size, focusInput: focusInput)
        syncOverlayWindowRegistry()
    }

    public func resizeWingmanPanelToFit(focusInput: Bool = false) {
        guard wingmanSessionActive, wingmanPanel != nil else { return }
        if focusInput {
            pendingWingmanFocusInput = true
        }
        guard !pendingWingmanResize else { return }
        pendingWingmanResize = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.pendingWingmanResize = false
            let shouldFocus = self.pendingWingmanFocusInput
            self.pendingWingmanFocusInput = false
            self.performResizeWingmanPanelToFit(focusInput: shouldFocus)
        }
    }

    private func performResizeWingmanPanelToFit(focusInput: Bool) {
        guard wingmanSessionActive, let panel = wingmanPanel, panel.contentView != nil else { return }
        let oldFrame = panel.frame
        let measured = wingmanMeasureSize?() ?? panel.contentView?.fittingSize ?? .zero
        let size = NSSize(width: max(76, ceil(measured.width)), height: max(72, ceil(measured.height)))
        if panel.isVisible {
            let screen = NSScreen.main ?? NSScreen.screens.first
            let visibleFrame = screen?.visibleFrame ?? NSRect(x: 0, y: 60, width: 1440, height: 840)
            if abs(oldFrame.midX - visibleFrame.midX) > 28 || abs(oldFrame.maxY - (visibleFrame.maxY - 2)) > 28 {
                userDraggedWingmanPanel = true
            }
            if userDraggedWingmanPanel {
                savedWingmanOrigin = NSPoint(
                    x: oldFrame.midX - size.width / 2.0,
                    y: oldFrame.maxY - size.height
                )
            } else {
                savedWingmanOrigin = nil
            }
        }
        positionAndPresentWingmanPanel(panel, size: size, focusInput: focusInput)
        repositionReplyPanel()
    }

    private func positionAndPresentWingmanPanel(_ panel: KeyableWingmanPanel, size: NSSize, focusInput: Bool) {
        let screen = NSScreen.main ?? NSScreen.screens.first
        let visibleFrame = screen?.visibleFrame ?? NSRect(x: 0, y: 60, width: 1440, height: 840)
        let origin: NSPoint
        if let saved = savedWingmanOrigin {
            let clampedX = min(max(visibleFrame.minX + 12, saved.x), visibleFrame.maxX - size.width - 12)
            let clampedY = min(max(visibleFrame.minY + 14, saved.y), visibleFrame.maxY - size.height - 10)
            origin = NSPoint(x: clampedX, y: clampedY)
        } else {
            origin = NSPoint(
                x: visibleFrame.midX - size.width / 2.0,
                y: visibleFrame.maxY - size.height - 2.0
            )
        }

        panel.setFrame(NSRect(origin: origin, size: size), display: true)
        if focusInput {
            panel.makeKeyAndOrderFront(nil)
        } else if !panel.isVisible {
            panel.orderFrontRegardless()
        }
        isWingmanPanelVisible = true
    }

    public func updateCornerControls(
        isPaused: Bool,
        showWorkLog: Bool,
        workRecordCount: Int,
        presentWindow: Bool = true
    ) {
        guard wingmanSessionActive, presentWindow else {
            hideCornerControls()
            return
        }
        let slotWidth: CGFloat = 148
        let view = WingmanCornerControlsView(
            isPaused: isPaused,
            showWorkLog: showWorkLog,
            workRecordCount: workRecordCount,
            onPauseToggle: { [weak self] in self?.onPauseToggle?() },
            onToggleWorkLog: { [weak self] in self?.onToggleWorkLog?() },
            onCloseWingman: { [weak self] in self?.onCloseWingman?() }
        )
        .frame(width: slotWidth, alignment: .trailing)

        let controller = NSHostingController(rootView: view)
        controller.sizingOptions = []
        let hosting = controller.view
        hosting.wantsLayer = true
        hosting.layer?.backgroundColor = CGColor.clear
        let measured = controller.sizeThatFits(in: CGSize(width: slotWidth, height: 120))
        let slotSize = NSSize(width: max(slotWidth, ceil(measured.width)), height: max(62, ceil(measured.height)))
        hosting.frame = NSRect(origin: .zero, size: slotSize)
        hosting.autoresizingMask = [.width, .height]

        let panel = cornerPanel ?? {
            let p = NonActivatingOverlayPanel(
                contentRect: NSRect(origin: .zero, size: slotSize),
                styleMask: [.borderless, .nonactivatingPanel],
                backing: .buffered,
                defer: false
            )
            p.isOpaque = false
            p.backgroundColor = .clear
            p.hasShadow = false
            p.hidesOnDeactivate = false
            p.level = .floating
            p.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
            cornerPanel = p
            return p
        }()

        let screen = NSScreen.main ?? NSScreen.screens.first
        let visibleFrame = screen?.visibleFrame ?? NSRect(x: 0, y: 60, width: 1440, height: 840)
        panel.contentView = hosting

        let origin = NSPoint(
            x: visibleFrame.maxX - slotSize.width - 6.0,
            y: visibleFrame.maxY - slotSize.height - 3.0
        )
        panel.setFrame(NSRect(origin: origin, size: slotSize), display: true)
        if !panel.isVisible {
            panel.orderFrontRegardless()
        }
        syncOverlayWindowRegistry()
    }

    public func hideCornerControls() {
        cornerPanel?.orderOut(nil)
    }

    public func showKeystrokeBadge(_ text: String, presentWindow: Bool = true) {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard wingmanSessionActive, !trimmed.isEmpty, presentWindow else { return }

        keystrokeHideTask?.cancel()
        let badge = WingmanKeystrokeBadgeView(label: trimmed)
        let controller = NSHostingController(rootView: badge)
        controller.sizingOptions = []
        let hosting = controller.view
        let measured = controller.sizeThatFits(in: CGSize(width: 240, height: 60))
        let size = NSSize(width: max(76, ceil(measured.width)), height: max(30, ceil(measured.height)))
        hosting.frame = NSRect(origin: .zero, size: size)
        hosting.autoresizingMask = [.width, .height]

        let panel = keystrokePanel ?? {
            let p = NonActivatingOverlayPanel(
                contentRect: NSRect(origin: .zero, size: size),
                styleMask: [.borderless, .nonactivatingPanel],
                backing: .buffered,
                defer: false
            )
            p.isOpaque = false
            p.backgroundColor = .clear
            p.ignoresMouseEvents = true
            p.hasShadow = false
            p.hidesOnDeactivate = false
            p.level = .floating
            p.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
            keystrokePanel = p
            return p
        }()

        panel.contentView = hosting
        let screen = NSScreen.main ?? NSScreen.screens.first
        let visibleFrame = screen?.visibleFrame ?? NSRect(x: 0, y: 60, width: 1440, height: 840)
        let baseX: CGFloat
        if let hud = wingmanPanel, hud.isVisible {
            baseX = min(visibleFrame.maxX - size.width - 140, hud.frame.maxX + 14)
        } else {
            baseX = visibleFrame.midX + 190
        }
        let origin = NSPoint(
            x: max(visibleFrame.minX + 16, baseX),
            y: visibleFrame.maxY - size.height - 20.0
        )
        panel.alphaValue = 1.0
        panel.setFrame(NSRect(origin: origin, size: size), display: true)
        panel.orderFrontRegardless()
        syncOverlayWindowRegistry()

        keystrokeHideTask = Task { @MainActor [weak self] in
            try? await Task.sleep(for: .milliseconds(1650))
            guard !Task.isCancelled else { return }
            self?.keystrokePanel?.orderOut(nil)
        }
    }

    public func hideWingmanPanel() {
        teardownAllWingmanPanels()
    }

    // MARK: - Floating On-Screen Agent Reply Overlay + Target-Anchored White Pointer Arrow

    public func presentOnScreenReply(
        text: String,
        activeAction: String? = nil,
        isStreaming: Bool = false,
        isError: Bool = false,
        anchorTargetQuartzRect: CGRect? = nil,
        colorScheme: ColorScheme? = nil,
        presentWindow: Bool = true,
        flowID: String? = nil
    ) {
        guard wingmanSessionActive else {
            dismissOnScreenReply()
            return
        }
        if let flowID, !flowID.isEmpty, !activeWingmanFlowID.isEmpty, flowID != activeWingmanFlowID {
            return
        }

        let cleaned = WingmanOnScreenReplyCard.cleanDisplayMarkdown(text)
        // Never show a "Thinking…" or "Looking at screen…" bubble when reply text is empty!
        guard !cleaned.isEmpty else {
            if !isStreaming {
                dismissOnScreenReply()
            }
            return
        }

        replyAutoDismissTask?.cancel()
        replyAutoDismissTask = nil

        currentOnScreenReplyText = cleaned
        currentReplyAnchorTargetRect = anchorTargetQuartzRect
        isOnScreenReplyVisible = true
        guard presentWindow else {
            updateReplyTargetArrowLink(bubbleFrame: nil, targetQuartzRect: anchorTargetQuartzRect)
            return
        }

        let inset = Self.replyPanelShadowInset
        let card = WingmanOnScreenReplyCard(
            text: cleaned,
            activeAction: nil,
            isStreaming: isStreaming,
            isError: isError,
            onCopy: {
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(cleaned, forType: .string)
            },
            onDismiss: { [weak self] in
                self?.dismissOnScreenReply()
                self?.onDismissReply?()
            }
        )
        .padding(inset)
        .preferredColorScheme(.light)

        let controller = NSHostingController(rootView: card)
        controller.sizingOptions = []
        let hosting = controller.view
        hosting.wantsLayer = true
        hosting.layer?.backgroundColor = CGColor.clear
        let preferredWidth = WingmanOnScreenReplyCard.preferredBubbleWidth(
            for: cleaned,
            activeAction: nil
        ) + inset * 2.0
        let measured = controller.sizeThatFits(in: CGSize(width: preferredWidth, height: 420))
        let size = NSSize(
            width: max(preferredWidth, ceil(measured.width)),
            height: max(44 + inset * 2.0, ceil(measured.height))
        )
        hosting.frame = NSRect(origin: .zero, size: size)
        hosting.autoresizingMask = [.width, .height]

        let panel = replyPanel ?? {
            let p = NonActivatingOverlayPanel(
                contentRect: NSRect(origin: .zero, size: size),
                styleMask: [.borderless, .nonactivatingPanel],
                backing: .buffered,
                defer: false
            )
            p.isOpaque = false
            p.backgroundColor = .clear
            p.hasShadow = false
            p.isMovableByWindowBackground = true
            p.hidesOnDeactivate = false
            p.level = .floating
            p.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
            replyPanel = p
            return p
        }()

        panel.alphaValue = 1.0
        panel.contentView = hosting
        let origin = computeReplyOrigin(for: size, anchorTargetQuartzRect: anchorTargetQuartzRect)
        let panelFrame = NSRect(origin: origin, size: size)
        panel.setFrame(panelFrame, display: true)
        if !panel.isVisible {
            panel.orderFrontRegardless()
        }
        syncOverlayWindowRegistry()
        updateReplyTargetArrowLink(
            bubbleFrame: panelFrame.insetBy(dx: inset, dy: inset),
            targetQuartzRect: anchorTargetQuartzRect
        )

        if !isStreaming && !isError {
            let expectedFlow = activeWingmanFlowID
            replyAutoDismissTask = Task { @MainActor [weak self] in
                try? await Task.sleep(for: .seconds(8.5))
                guard !Task.isCancelled, let self else { return }
                guard self.wingmanSessionActive, self.activeWingmanFlowID == expectedFlow else { return }
                self.dismissOnScreenReply()
            }
        }
    }

    public func dismissOnScreenReply() {
        replyAutoDismissTask?.cancel()
        replyAutoDismissTask = nil
        if let panel = replyPanel {
            panel.alphaValue = 0
            panel.orderOut(nil)
            panel.contentView = nil
        }
        isOnScreenReplyVisible = false
        currentOnScreenReplyText = ""
        currentReplyAnchorTargetRect = nil
        updateReplyTargetArrowLink(bubbleFrame: nil, targetQuartzRect: nil)
    }

    private func repositionReplyPanel() {
        guard wingmanSessionActive, let panel = replyPanel, panel.isVisible else { return }
        let inset = Self.replyPanelShadowInset
        let origin = computeReplyOrigin(
            for: panel.frame.size,
            anchorTargetQuartzRect: currentReplyAnchorTargetRect
        )
        let frame = NSRect(origin: origin, size: panel.frame.size)
        panel.setFrameOrigin(origin)
        updateReplyTargetArrowLink(
            bubbleFrame: currentOnScreenReplyText.isEmpty ? nil : frame.insetBy(dx: inset, dy: inset),
            targetQuartzRect: currentOnScreenReplyText.isEmpty ? nil : currentReplyAnchorTargetRect
        )
    }

    private func updateReplyTargetArrowLink(bubbleFrame: NSRect?, targetQuartzRect: CGRect?) {
        if let bubbleFrame, let targetQuartzRect, targetQuartzRect.width >= 4, targetQuartzRect.height >= 4 {
            annotationView?.replyTargetLink = WingmanAnnotationCanvasView.ReplyTargetLink(
                bubbleScreenFrame: bubbleFrame,
                targetQuartzRect: targetQuartzRect
            )
        } else {
            annotationView?.replyTargetLink = nil
        }
        updateAnnotationCanvasVisibility()
    }

    public func computeReplyOrigin(for size: NSSize, anchorTargetQuartzRect: CGRect? = nil) -> NSPoint {
        let screen = NSScreen.main ?? NSScreen.screens.first
        let visibleFrame = screen?.visibleFrame ?? NSRect(x: 0, y: 60, width: 1440, height: 840)
        let topCeiling: CGFloat = {
            if let hud = wingmanPanel, hud.isVisible {
                return min(visibleFrame.maxY - 14, hud.frame.minY - 12)
            }
            return visibleFrame.maxY - 76
        }()

        // Anchor directly beside the target UI control (leaving ~54pt gap for the crisp white pointer arrow!)
        if let targetQuartz = anchorTargetQuartzRect, targetQuartz.width >= 4, targetQuartz.height >= 4 {
            let primaryHeight = CoordinateConverter.primaryDisplayHeight()
            let targetScreen = CoordinateConverter.quartzToAppKit(
                rect: targetQuartz,
                primaryHeight: primaryHeight
            )
            let arrowGap: CGFloat = 56.0
            var candidateX: CGFloat
            var candidateY: CGFloat = targetScreen.midY - size.height * 0.25

            if targetScreen.midX <= visibleFrame.midX && (targetScreen.maxX + arrowGap + size.width <= visibleFrame.maxX - 14) {
                // Target is on left side -> place white speech bubble to the right + slightly above (Image 3 layout)
                candidateX = targetScreen.maxX + arrowGap
                candidateY = targetScreen.maxY - size.height * 0.22
            } else if targetScreen.minX - arrowGap - size.width >= visibleFrame.minX + 14 {
                // Target is on right side -> place white speech bubble to the left + slightly above
                candidateX = targetScreen.minX - arrowGap - size.width
                candidateY = targetScreen.maxY - size.height * 0.22
            } else if targetScreen.maxY + arrowGap + size.height <= topCeiling {
                // Wide centered target -> place above
                candidateX = targetScreen.midX - size.width / 2.0
                candidateY = targetScreen.maxY + arrowGap
            } else {
                // Place below target
                candidateX = targetScreen.midX - size.width / 2.0
                candidateY = targetScreen.minY - arrowGap - size.height
            }

            let clampedX = min(max(visibleFrame.minX + 16, candidateX), visibleFrame.maxX - size.width - 16)
            let clampedY = min(max(visibleFrame.minY + 18, candidateY), max(visibleFrame.minY + 18, topCeiling - size.height))
            return NSPoint(x: clampedX, y: clampedY)
        }

        if let hud = wingmanPanel, hud.isVisible {
            let x = min(
                max(visibleFrame.minX + 12, hud.frame.midX - size.width / 2.0),
                visibleFrame.maxX - size.width - 12
            )
            let y = max(visibleFrame.minY + 16, hud.frame.minY - size.height - 12.0)
            return NSPoint(x: x, y: y)
        }
        return NSPoint(
            x: visibleFrame.midX - size.width / 2.0,
            y: visibleFrame.maxY - size.height - 78.0
        )
    }

    public func isOverlayWindow(_ window: NSWindow) -> Bool {
        window === wingmanPanel
            || window === cornerPanel
            || window === keystrokePanel
            || window === replyPanel
            || window === cursorPanel
            || window === pillPanel
            || window === annotationPanel
    }

    // MARK: - On-Screen Visual Annotations (`computer_annotate`)

    @discardableResult
    public func showAnnotation(
        kind: WingmanAnnotationKind,
        tone: WingmanAnnotationTone = .sky,
        quartzRect: CGRect,
        label: String = "",
        durationMs: Int = 4500
    ) -> WingmanAnnotationItem {
        let now = ProcessInfo.processInfo.systemUptime
        let clampedSeconds = min(max(Double(durationMs) / 1000.0, 0.8), 20.0)
        let normalizedRect = CGRect(
            x: quartzRect.origin.x,
            y: quartzRect.origin.y,
            width: max(quartzRect.size.width, 24),
            height: max(quartzRect.size.height, 24)
        )
        let item = WingmanAnnotationItem(
            kind: kind,
            tone: tone,
            quartzRect: normalizedRect,
            label: label,
            createdAt: now,
            expiresAt: now + clampedSeconds
        )
        var next = activeAnnotations.filter { $0.expiresAt > now }
        if next.count >= 8 {
            next.removeFirst(next.count - 7)
        }
        next.append(item)
        activeAnnotations = next
        updateAnnotationCanvasVisibility()
        return item
    }

    public func clearAnnotations() {
        activeAnnotations.removeAll()
        updateAnnotationCanvasVisibility()
    }

    private func ensureAnnotationPanel() {
        guard annotationPanel == nil else { return }
        let unionFrame = NSScreen.screens.reduce(NSRect.zero) { partial, screen in
            partial == .zero ? screen.frame : partial.union(screen.frame)
        }
        let frame = unionFrame == .zero ? NSRect(x: 0, y: 0, width: 1440, height: 900) : unionFrame
        let p = NonActivatingOverlayPanel(
            contentRect: frame,
            styleMask: [.borderless, .nonactivatingPanel],
            backing: .buffered,
            defer: false
        )
        p.isOpaque = false
        p.backgroundColor = .clear
        p.ignoresMouseEvents = true
        p.hasShadow = false
        p.hidesOnDeactivate = false
        p.level = .floating
        p.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
        let canvas = WingmanAnnotationCanvasView(frame: NSRect(origin: .zero, size: frame.size))
        p.contentView = canvas
        annotationPanel = p
        annotationView = canvas
        syncOverlayWindowRegistry()
    }

    private func updateAnnotationCanvasVisibility() {
        let hasReplyLink = (annotationView?.replyTargetLink != nil)
            || (isOnScreenReplyVisible && !currentOnScreenReplyText.isEmpty && currentReplyAnchorTargetRect != nil)
        let shouldShow = !activeAnnotations.isEmpty || showActiveScreenAura || hasReplyLink
        guard shouldShow else {
            annotationTimer?.invalidate()
            annotationTimer = nil
            annotationView?.items = []
            annotationView?.showActiveAura = false
            annotationView?.replyTargetLink = nil
            annotationPanel?.orderOut(nil)
            return
        }
        ensureAnnotationPanel()
        guard let annotationPanel, let annotationView else { return }
        let unionFrame = NSScreen.screens.reduce(NSRect.zero) { partial, screen in
            partial == .zero ? screen.frame : partial.union(screen.frame)
        }
        if unionFrame != .zero && annotationPanel.frame != unionFrame {
            annotationPanel.setFrame(unionFrame, display: false)
            annotationView.frame = NSRect(origin: .zero, size: unionFrame.size)
        }
        if let replyFrame = replyPanel?.frame,
           replyPanel?.isVisible == true,
           !currentOnScreenReplyText.isEmpty,
           let targetRect = currentReplyAnchorTargetRect,
           targetRect.width >= 4, targetRect.height >= 4 {
            let inset = Self.replyPanelShadowInset
            annotationView.replyTargetLink = WingmanAnnotationCanvasView.ReplyTargetLink(
                bubbleScreenFrame: replyFrame.insetBy(dx: inset, dy: inset),
                targetQuartzRect: targetRect
            )
        }
        annotationView.items = activeAnnotations
        annotationView.showActiveAura = showActiveScreenAura
        annotationView.isAuraWorking = isScreenAuraWorking
        annotationView.isAuraPaused = isScreenAuraPaused
        annotationPanel.orderFrontRegardless()

        if annotationTimer == nil {
            annotationTimer = Timer.scheduledTimer(withTimeInterval: 1.0 / 30.0, repeats: true) { [weak self] _ in
                Task { @MainActor [weak self] in
                    self?.tickAnnotations()
                }
            }
        }
    }

    private func tickAnnotations() {
        let now = ProcessInfo.processInfo.systemUptime
        let filtered = activeAnnotations.filter { $0.expiresAt > now }
        if filtered.count != activeAnnotations.count {
            activeAnnotations = filtered
        }
        let hasReplyLink = (annotationView?.replyTargetLink != nil)
        if activeAnnotations.isEmpty && !showActiveScreenAura && !hasReplyLink {
            updateAnnotationCanvasVisibility()
            return
        }
        annotationView?.items = activeAnnotations
        annotationView?.pulsePhase = CGFloat(now.truncatingRemainder(dividingBy: 1.6) / 1.6)
    }

    // MARK: - Persistent Independent Cursor

    public func activatePersistentSecondCursor(presentWindow: Bool = true) {
        persistentPresenceEnabled = true
        isSecondCursorAlive = true
        guard presentWindow else { return }

        let defaultPoint = defaultRestingCursorQuartzPoint()
        let destination = (cursorPanel?.isVisible == true && targetPt != .zero) ? targetPt : defaultPoint
        moveFloatingCursor(to: destination, click: false)
    }

    public func deactivatePersistentSecondCursor() {
        persistentPresenceEnabled = false
        isSecondCursorAlive = false
        motionTimer?.invalidate()
        motionTimer = nil
        cursorPanel?.orderOut(nil)
    }

    private func defaultRestingCursorQuartzPoint() -> CGPoint {
        let screen = NSScreen.main ?? NSScreen.screens.first
        let frame = screen?.frame ?? NSRect(x: 0, y: 0, width: 1440, height: 900)
        let primaryHeight = CoordinateConverter.primaryDisplayHeight()
        if let panel = wingmanPanel, panel.isVisible {
            let qx = min(frame.maxX - 96, panel.frame.maxX + 26)
            let qy = primaryHeight - panel.frame.midY + 6
            return CGPoint(x: max(64, qx), y: max(64, qy))
        }
        return CGPoint(x: frame.midX + 245, y: 84)
    }

    public func moveFloatingCursor(
        to quartzPoint: CGPoint,
        click: Bool = true
    ) {
        ensureCursorPanel()
        guard let cursorPanel, let cursorView else { return }

        let now = ProcessInfo.processInfo.systemUptime
        startPt = (cursorPanel.isVisible && currentCursorPt != .zero)
            ? currentCursorPt
            : CGPoint(x: quartzPoint.x - 96, y: max(42, quartzPoint.y - 42))
        targetPt = quartzPoint

        // Natural curved quadratic Bezier glide
        let dx = targetPt.x - startPt.x
        let dy = targetPt.y - startPt.y
        let dist = hypot(dx, dy)
        let midX = (startPt.x + targetPt.x) * 0.5
        let midY = (startPt.y + targetPt.y) * 0.5
        if dist > 18.0 {
            arcFlipSign = -arcFlipSign
            let nx = -dy / dist
            let ny = dx / dist
            let deflection = min(38.0, dist * 0.12) * arcFlipSign
            controlPt = CGPoint(x: midX + nx * deflection, y: midY + ny * deflection)
        } else {
            controlPt = CGPoint(x: midX, y: midY)
        }

        motionStart = now
        motionDuration = min(0.32, max(0.13, dist / 1850.0 + 0.11))

        cursorView.isClicking = click
        cursorView.rippleProgress = 0
        cursorPanel.alphaValue = 1.0
        cursorPanel.orderFrontRegardless()
        isSecondCursorAlive = true

        if motionTimer == nil {
            motionTimer = Timer.scheduledTimer(withTimeInterval: 1.0 / 60.0, repeats: true) { [weak self] _ in
                Task { @MainActor [weak self] in
                    self?.tickCursor()
                }
            }
        }
    }

    public func showTargetPill(appName: String, windowFrame: CGRect, isPaused: Bool) {
        guard !isWingmanPanelVisible else {
            pillPanel?.orderOut(nil)
            return
        }
        let hPrimary = CoordinateConverter.primaryDisplayHeight()
        let content = TargetPillContent(
            appName: appName,
            isPaused: isPaused,
            onPauseToggle: { [weak self] in self?.onPauseToggle?() },
            onStop: { [weak self] in
                self?.hideTransientOverlays(keepSecondCursorIfWingmanActive: true)
                self?.onEmergencyStop?()
            }
        )
        let hosting = NSHostingView(rootView: content)
        let size = hosting.fittingSize

        let panel = pillPanel ?? {
            let p = NonActivatingOverlayPanel(
                contentRect: NSRect(origin: .zero, size: size),
                styleMask: [.borderless, .nonactivatingPanel],
                backing: .buffered,
                defer: false
            )
            p.isOpaque = false
            p.backgroundColor = .clear
            p.hasShadow = false
            p.hidesOnDeactivate = false
            p.level = .floating
            p.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
            pillPanel = p
            return p
        }()

        panel.contentView = hosting
        let centerX = windowFrame.midX - size.width / 2.0
        let topY = max(windowFrame.minY + 10.0, 28.0)
        let appKitRect = CoordinateConverter.quartzToAppKit(
            rect: CGRect(x: centerX, y: topY, width: size.width, height: size.height),
            primaryHeight: hPrimary
        )
        panel.setFrame(appKitRect, display: true)
        panel.orderFrontRegardless()
        syncOverlayWindowRegistry()
    }

    public func hideTransientOverlays(
        clearScreenAnnotations: Bool = false,
        keepSecondCursorIfWingmanActive: Bool = true
    ) {
        pillPanel?.orderOut(nil)
        isScreenAuraWorking = false
        if !persistentPresenceEnabled {
            showActiveScreenAura = false
        }
        if clearScreenAnnotations {
            clearAnnotations()
        }
        if !(keepSecondCursorIfWingmanActive && persistentPresenceEnabled) {
            motionTimer?.invalidate()
            motionTimer = nil
            cursorPanel?.orderOut(nil)
            isSecondCursorAlive = false
        }
    }

    public func hideAll() {
        teardownAllWingmanPanels()
    }

    public func runCursorShowcaseOnMainWindow() {
        let winFrame = NSApp.keyWindow?.frame ?? NSRect(x: 200, y: 200, width: 900, height: 600)
        let hPrimary = CoordinateConverter.primaryDisplayHeight()
        let quartzX = winFrame.midX - 60
        let quartzY = hPrimary - winFrame.midY
        moveFloatingCursor(to: CGPoint(x: quartzX, y: quartzY), click: true)
    }

    public func fetchControllableApps() async -> [RunningWindowApp] {
        guard CGPreflightScreenCaptureAccess() else { return [] }
        do {
            let content = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)
            let excludedOverlayIDs = WingmanOverlayWindowRegistry.shared.excludedWindowIDs()
            var seenPIDs = Set<pid_t>()
            var result: [RunningWindowApp] = []
            for win in content.windows {
                if excludedOverlayIDs.contains(win.windowID) { continue }
                guard let app = win.owningApplication else { continue }
                let pid = app.processID
                if seenPIDs.contains(pid) { continue }
                let bundle = app.bundleIdentifier
                if bundle.isEmpty { continue }
                guard win.frame.width >= 200 && win.frame.height >= 160 else { continue }
                let name = app.applicationName.isEmpty ? bundle : app.applicationName
                seenPIDs.insert(pid)
                result.append(RunningWindowApp(
                    id: "\(bundle)#\(win.windowID)",
                    bundleID: bundle,
                    name: name,
                    pid: pid,
                    windowID: win.windowID,
                    frame: win.frame
                ))
            }
            return result.sorted { $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending }
        } catch {
            return []
        }
    }

    private func ensureCursorPanel() {
        guard cursorPanel == nil else { return }
        let p = NonActivatingOverlayPanel(
            contentRect: NSRect(origin: .zero, size: WingmanCursorView.panelSize),
            styleMask: [.borderless, .nonactivatingPanel],
            backing: .buffered,
            defer: false
        )
        p.isOpaque = false
        p.backgroundColor = .clear
        p.ignoresMouseEvents = true
        p.hasShadow = false
        p.hidesOnDeactivate = false
        p.level = .floating
        p.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
        let view = WingmanCursorView(frame: NSRect(origin: .zero, size: WingmanCursorView.panelSize))
        p.contentView = view
        cursorPanel = p
        cursorView = view
        syncOverlayWindowRegistry()
    }

    private func tickCursor() {
        guard let cursorPanel, let cursorView, cursorPanel.isVisible else {
            motionTimer?.invalidate()
            motionTimer = nil
            return
        }
        let now = ProcessInfo.processInfo.systemUptime
        let elapsed = max(0, now - motionStart)
        let p = motionDuration > 0 ? min(1.0, elapsed / motionDuration) : 1.0
        let eased = p * p * p * (p * (p * 6.0 - 15.0) + 10.0)

        let pt = CoordinateConverter.quadraticBezier(
            from: startPt,
            control: controlPt,
            to: targetPt,
            t: CGFloat(eased)
        )
        currentCursorPt = pt

        let origin = CoordinateConverter.quartzPointToPanelOrigin(
            quartzPoint: pt,
            panelSize: WingmanCursorView.panelSize,
            hotspotFromTopLeft: WingmanCursorView.hotspotTopLeft,
            primaryHeight: CoordinateConverter.primaryDisplayHeight()
        )
        cursorPanel.setFrameOrigin(origin)

        if cursorView.isClicking {
            let rippleElapsed = max(0, elapsed - motionDuration * 0.60)
            let rp = min(1.0, rippleElapsed / 0.34)
            cursorView.rippleProgress = CGFloat(rp)
            if rp >= 1.0 {
                cursorView.isClicking = false
                cursorView.rippleProgress = 0
            }
        }

        if p >= 1.0 && !cursorView.isClicking {
            if persistentPresenceEnabled {
                // Settled cleanly at target — stop 60Hz timer to consume 0% idle CPU!
                motionTimer?.invalidate()
                motionTimer = nil
            } else if elapsed > motionDuration + 2.0 {
                let fade = max(0.0, 1.0 - (elapsed - (motionDuration + 2.0)) / 0.35)
                cursorPanel.alphaValue = fade
                if fade <= 0 {
                    cursorPanel.orderOut(nil)
                    cursorPanel.alphaValue = 1.0
                    isSecondCursorAlive = false
                    motionTimer?.invalidate()
                    motionTimer = nil
                }
            }
        }
    }
}
