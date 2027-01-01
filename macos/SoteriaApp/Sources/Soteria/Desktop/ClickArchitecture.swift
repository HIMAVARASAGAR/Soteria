import AppKit
import ApplicationServices
import CoreGraphics
import Foundation

/// Single canonical coordinate mapping layer shared across Wingman and Coding Chat.
/// Always resolves against `CGDisplayBounds(displayID)` for the **actual captured `CGDirectDisplayID`**
/// (never hardcoding `CGMainDisplayID()`), clamping safely inside that display's global Quartz rect.
public enum DisplayCoordinateMapper {
    public enum CoordinateInput: Sendable {
        case normalized(nx: Double, ny: Double, displayID: CGDirectDisplayID)
        case imagePixels(px: Double, py: Double, imageSize: CGSize, displayID: CGDirectDisplayID)
        case windowRelative(wx: Double, wy: Double, windowBounds: CGRect)
    }

    public static func toQuartzPoint(
        _ input: CoordinateInput,
        boundsProvider: (CGDirectDisplayID) -> CGRect = { CGDisplayBounds($0) }
    ) -> CGPoint {
        switch input {
        case .normalized(let nx, let ny, let displayID):
            return normalizedToDisplayPoint(
                nx: nx,
                ny: ny,
                displayBounds: boundsProvider(displayID)
            )
        case .imagePixels(let px, let py, let imageSize, let displayID):
            let bounds = boundsProvider(displayID)
            guard imageSize.width > 0, imageSize.height > 0, bounds.width > 0, bounds.height > 0 else {
                return CGPoint(x: bounds.midX, y: bounds.midY)
            }
            let u = min(1.0, max(0.0, px / Double(imageSize.width)))
            let v = min(1.0, max(0.0, py / Double(imageSize.height)))
            return clampPoint(
                CGPoint(
                    x: bounds.origin.x + u * bounds.size.width,
                    y: bounds.origin.y + v * bounds.size.height
                ),
                to: bounds
            )
        case .windowRelative(let wx, let wy, let windowBounds):
            guard windowBounds.width > 0, windowBounds.height > 0 else {
                return windowBounds.origin
            }
            return clampPoint(
                CGPoint(x: windowBounds.origin.x + wx, y: windowBounds.origin.y + wy),
                to: windowBounds
            )
        }
    }

    public static func normalizedToDisplayPoint(
        nx: Double,
        ny: Double,
        displayBounds: CGRect
    ) -> CGPoint {
        let cu = min(1000.0, max(0.0, nx)) / 1000.0
        let cv = min(1000.0, max(0.0, ny)) / 1000.0
        return clampPoint(
            CGPoint(
                x: displayBounds.origin.x + cu * displayBounds.size.width,
                y: displayBounds.origin.y + cv * displayBounds.size.height
            ),
            to: displayBounds
        )
    }

    public static func displayPointToNormalized(
        _ point: CGPoint,
        displayBounds: CGRect
    ) -> (nx: Int, ny: Int) {
        guard displayBounds.size.width > 0, displayBounds.size.height > 0 else {
            return (0, 0)
        }
        let rawX = ((point.x - displayBounds.origin.x) / displayBounds.size.width) * 1000.0
        let rawY = ((point.y - displayBounds.origin.y) / displayBounds.size.height) * 1000.0
        let nx = Int(min(1000.0, max(0.0, rawX)).rounded())
        let ny = Int(min(1000.0, max(0.0, rawY)).rounded())
        return (nx, ny)
    }

    public static func clampPoint(_ point: CGPoint, to rect: CGRect) -> CGPoint {
        guard rect.size.width > 0, rect.size.height > 0 else { return rect.origin }
        let maxX = rect.origin.x + rect.size.width
        let maxY = rect.origin.y + rect.size.height
        return CGPoint(
            x: min(maxX, max(rect.origin.x, point.x)),
            y: min(maxY, max(rect.origin.y, point.y))
        )
    }

    /// Computes zero-letterbox `SCStreamConfiguration` dimensions strictly proportional to
    /// `CGDisplayBounds(displayID)` (no letterboxing or pillarboxing padding).
    public static func zeroLetterboxStreamSize(
        for displayBounds: CGRect,
        maxWidth: CGFloat = 1280.0
    ) -> (width: Int, height: Int) {
        let logicalW = max(1.0, displayBounds.size.width)
        let logicalH = max(1.0, displayBounds.size.height)
        let scale = min(1.0, maxWidth / logicalW)
        let w = max(2, Int((logicalW * scale).rounded()))
        let h = max(2, Int((logicalH * scale).rounded()))
        return (w, h)
    }
}

/// Shared click timing & event-synthesis profile aligned with Rust `macos_native` / `macos_bridge.m`.
public enum ClickPhysics {
    public static let activationPollStepMs: Int = 10
    public static let activationTimeoutMs: Int = 150
    public static let activationSettleMs: Int = 25
    public static let glideDurationMs: Int = 70
    public static let glideSteps: Int = 6
    public static let glideSkipDistancePt: CGFloat = 8.0
    public static let hoverSettleMs: Int = 35
    public static let pressHoldMs: Int = 30
    public static let interClickGapMs: Int = 25
    public static let postClickSettleMinMs: Int = 150
    public static let postClickSettleMaxMs: Int = 250
    public static let adaptiveSettleMinMs: Int = 160
    public static let adaptiveSettlePollMs: Int = 25
    public static let adaptiveSettleStableMs: Int = 40
    public static let adaptiveSettleMaxMs: Int = 280
    public static let pollSliceMs: Int = 10

    /// Purposeful velocity hint for `DesktopOverlayEngine.moveFloatingCursor`:
    /// snappy/precise (`~0.85–1.0`) on short adjustments, faster (`~1.25–1.65`) on long cross-screen jumps.
    public static func recommendedSpeedHint(distancePt: CGFloat) -> CGFloat {
        guard distancePt.isFinite, distancePt > 0 else { return 1.0 }
        if distancePt <= 60 { return 0.90 }
        if distancePt >= 700 { return 1.65 }
        let t = (distancePt - 60.0) / (700.0 - 60.0)
        return 0.90 + t * (1.65 - 0.90)
    }

    /// Distance-aware glide duration (ms) aligned with Skydive-class purposeful pointer physics.
    public static func recommendedGlideDurationMs(distancePt: CGFloat) -> Int {
        guard distancePt.isFinite, distancePt > glideSkipDistancePt else { return 0 }
        let scaled = 38.0 + Double(distancePt) * 0.085
        return max(40, min(115, Int(scaled.rounded())))
    }

    public enum MouseButton: Equatable, Sendable {
        case left
        case right
        case center

        public var cgButton: CGMouseButton {
            switch self {
            case .left: return .left
            case .right: return .right
            case .center: return .center
            }
        }

        public var downEventType: CGEventType {
            switch self {
            case .left: return .leftMouseDown
            case .right: return .rightMouseDown
            case .center: return .otherMouseDown
            }
        }

        public var upEventType: CGEventType {
            switch self {
            case .left: return .leftMouseUp
            case .right: return .rightMouseUp
            case .center: return .otherMouseUp
            }
        }
    }

    public struct ClickEventSpec: Equatable, Sendable {
        public let eventType: CGEventType
        public let button: MouseButton
        public let position: CGPoint
        public let clickState: Int64
        public let eventNumber: Int64
    }

    /// Generates an explicit multi-click event sequence with `mouseEventClickState` = 1, 2, 3
    /// and matching `mouseEventNumber` per click pair so Finder/Chromium never split double-clicks.
    public static func buildClickSequence(
        at pt: CGPoint,
        button: MouseButton,
        clicks: Int,
        startingEventNumber: Int64 = 1
    ) -> [ClickEventSpec] {
        let count = max(1, min(3, clicks))
        var out: [ClickEventSpec] = []
        out.reserveCapacity(count * 2)
        for i in 1...count {
            let num = startingEventNumber + Int64(i - 1)
            out.append(ClickEventSpec(
                eventType: button.downEventType,
                button: button,
                position: pt,
                clickState: Int64(i),
                eventNumber: num
            ))
            out.append(ClickEventSpec(
                eventType: button.upEventType,
                button: button,
                position: pt,
                clickState: Int64(i),
                eventNumber: num
            ))
        }
        return out
    }

    /// Fast ease-out cursor glide points from `start` to exact `target`.
    /// Skips interpolation (returns `[target]`) when already within `glideSkipDistancePt` (8pt).
    public static func glidePoints(
        from start: CGPoint,
        to target: CGPoint,
        steps: Int = glideSteps
    ) -> [CGPoint] {
        let dist = hypot(target.x - start.x, target.y - start.y)
        guard dist > glideSkipDistancePt, steps > 1 else {
            return [target]
        }
        var points: [CGPoint] = []
        points.reserveCapacity(steps)
        for i in 1...steps {
            let t = CGFloat(i) / CGFloat(steps)
            // Cubic ease-out: fast launch, gentle settle directly on target.
            let eased = 1.0 - pow(1.0 - t, 3.0)
            if i == steps {
                points.append(target)
            } else {
                points.append(CGPoint(
                    x: start.x + (target.x - start.x) * eased,
                    y: start.y + (target.y - start.y) * eased
                ))
            }
        }
        return points
    }

    /// Cancellable wait broken into `pollSliceMs` (10ms) chunks.
    /// Returns `true` if the full duration elapsed, or `false` if interrupted early.
    @discardableResult
    public static func sleepCancellable(
        ms: Int,
        isCancelled: () -> Bool = { false }
    ) -> Bool {
        var remaining = max(0, ms)
        while remaining > 0 {
            if isCancelled() { return false }
            let slice = min(pollSliceMs, remaining)
            usleep(useconds_t(slice * 1000))
            remaining -= slice
        }
        return !isCancelled()
    }

    /// Executes the full unified click sequence with ease-out glide, `35ms` hover settle,
    /// `30ms` press hold, `25ms` inter-click gap, cancellable waits, and guaranteed `mouseUp`
    /// release if cancelled after `mouseDown`.
    @discardableResult
    public static func performClick(
        at target: CGPoint,
        from start: CGPoint? = nil,
        button: MouseButton = .left,
        clicks: Int = 1,
        isCancelled: () -> Bool = { false },
        postEvent: ((ClickEventSpec) -> Void)? = nil,
        sleepFn: ((Int) -> Bool)? = nil
    ) -> Bool {
        let src = postEvent == nil ? CGEventSource(stateID: .hidSystemState) : nil
        let dispatch: (ClickEventSpec) -> Void = postEvent ?? { spec in
            guard let src,
                  let ev = CGEvent(
                      mouseEventSource: src,
                      mouseType: spec.eventType,
                      mouseCursorPosition: spec.position,
                      mouseButton: spec.button.cgButton
                  ) else {
                return
            }
            if spec.clickState > 0 {
                ev.setIntegerValueField(.mouseEventClickState, value: spec.clickState)
                ev.setIntegerValueField(.mouseEventNumber, value: spec.eventNumber)
            }
            ev.post(tap: .cghidEventTap)
        }
        func waitMs(_ ms: Int) -> Bool {
            if let sleepFn {
                return sleepFn(ms) && !isCancelled()
            }
            return sleepCancellable(ms: ms, isCancelled: isCancelled)
        }

        let currentPos = start ?? CGEvent(source: nil)?.location ?? target
        let path = glidePoints(from: currentPos, to: target)
        let stepDelayMs = path.count > 1 ? max(10, glideDurationMs / path.count) : 0

        // 1. Eased cursor glide (or single move if within 8pt).
        for (idx, pt) in path.enumerated() {
            if isCancelled() { return false }
            dispatch(ClickEventSpec(
                eventType: .mouseMoved,
                button: .left,
                position: pt,
                clickState: 0,
                eventNumber: 0
            ))
            if idx + 1 < path.count && stepDelayMs > 0 {
                if !waitMs(stepDelayMs) { return false }
            }
        }

        // 2. Hover settle (35ms).
        if !waitMs(hoverSettleMs) { return false }

        // 3. Multi-click press/release pairs with guaranteed mouseUp safety guard.
        let sequence = buildClickSequence(at: target, button: button, clicks: clicks)
        var isMouseButtonDown = false
        var lastDownSpec: ClickEventSpec?

        defer {
            if isMouseButtonDown, let down = lastDownSpec {
                dispatch(ClickEventSpec(
                    eventType: down.button.upEventType,
                    button: down.button,
                    position: down.position,
                    clickState: down.clickState,
                    eventNumber: down.eventNumber
                ))
            }
        }

        var idx = 0
        while idx < sequence.count {
            if isCancelled() { return false }
            let downSpec = sequence[idx]
            let upSpec = sequence[idx + 1]

            isMouseButtonDown = true
            lastDownSpec = downSpec
            dispatch(downSpec)

            if !waitMs(pressHoldMs) {
                return false
            }

            dispatch(upSpec)
            isMouseButtonDown = false
            lastDownSpec = nil

            idx += 2
            if idx < sequence.count {
                if !waitMs(interClickGapMs) {
                    return false
                }
            }
        }
        return true
    }

    /// Smart unfocused-app activation: calls `NSRunningApplication.activate()` and polls
    /// `frontmostApplication` in 10ms cancellable steps up to 150ms, then settles 25ms once active.
    @discardableResult
    public static func activateAppAndWait(
        pid: pid_t,
        isCancelled: () -> Bool = { false }
    ) -> Bool {
        guard pid > 0, let app = NSRunningApplication(processIdentifier: pid) else { return false }
        if NSWorkspace.shared.frontmostApplication?.processIdentifier == pid {
            return true
        }
        _ = app.activate()
        let axApp = AXUIElementCreateApplication(pid)
        _ = AXUIElementSetAttributeValue(axApp, kAXFrontmostAttribute as CFString, kCFBooleanTrue)

        var elapsed = 0
        while elapsed < activationTimeoutMs {
            if isCancelled() { return false }
            if NSWorkspace.shared.frontmostApplication?.processIdentifier == pid {
                return sleepCancellable(ms: activationSettleMs, isCancelled: isCancelled)
            }
            if !sleepCancellable(ms: activationPollStepMs, isCancelled: isCancelled) {
                return false
            }
            elapsed += activationPollStepMs
        }
        return sleepCancellable(ms: activationSettleMs, isCancelled: isCancelled)
    }
}

/// AX interactive-element snapping: pulls slightly off-center clicks onto the geometric center
/// of compact interactive macOS controls (≤ 240×120pt), while leaving oversized containers,
/// canvases, and non-AX WebUI cards (e.g. Chrome Profile Picker) completely untouched.
public enum AXElementSnapper {
    public static let maxSnapWidth: CGFloat = 240.0
    public static let maxSnapHeight: CGFloat = 120.0
    public static let probeOffsetPt: CGFloat = 12.0

    public static let interactiveRoles: Set<String> = [
        "AXButton",
        "AXLink",
        "AXTextField",
        "AXCheckBox",
        "AXRadioButton",
        "AXPopUpButton",
        "AXTab",
        "AXMenuItem",
        "AXMenuBarItem",
    ]

    /// Pure snapping decision helper for deterministic unit testing.
    public static func resolveSnapTarget(
        rawPoint: CGPoint,
        role: String,
        frame: CGRect
    ) -> CGPoint {
        guard interactiveRoles.contains(role),
              frame.width > 0,
              frame.height > 0,
              frame.width <= maxSnapWidth,
              frame.height <= maxSnapHeight else {
            return rawPoint
        }
        let expanded = frame.insetBy(dx: -probeOffsetPt, dy: -probeOffsetPt)
        guard expanded.contains(rawPoint) else {
            return rawPoint
        }
        return CGPoint(x: frame.midX, y: frame.midY)
    }

    /// Probes `(x, y)` (and a 4-point ±12pt ring if the direct hit is non-interactive) via the
    /// system-wide AX tree and returns the snapped element center plus its bounding rect (for
    /// subtle target-box overlay confirmation), or the untouched raw point with `nil` rect.
    public static func snapPointAndFrameIfInteractive(_ pt: CGPoint) -> (point: CGPoint, targetRect: CGRect?) {
        guard AXIsProcessTrusted() else { return (pt, nil) }
        let systemWide = AXUIElementCreateSystemWide()
        AXUIElementSetMessagingTimeout(systemWide, 0.2)

        let probes: [CGPoint] = [
            pt,
            CGPoint(x: pt.x - probeOffsetPt, y: pt.y),
            CGPoint(x: pt.x + probeOffsetPt, y: pt.y),
            CGPoint(x: pt.x, y: pt.y - probeOffsetPt),
            CGPoint(x: pt.x, y: pt.y + probeOffsetPt),
        ]

        for probe in probes {
            var hitRef: AXUIElement?
            guard AXUIElementCopyElementAtPosition(systemWide, Float(probe.x), Float(probe.y), &hitRef) == .success,
                  let hit = hitRef else {
                continue
            }
            var cur: AXUIElement? = hit
            for _ in 0..<3 {
                guard let elem = cur else { break }
                var roleRef: CFTypeRef?
                let role = (AXUIElementCopyAttributeValue(elem, kAXRoleAttribute as CFString, &roleRef) == .success)
                    ? (roleRef as? String ?? "")
                    : ""
                if interactiveRoles.contains(role), let frame = extractFrame(from: elem) {
                    let snapped = resolveSnapTarget(rawPoint: pt, role: role, frame: frame)
                    if snapped != pt {
                        return (snapped, frame)
                    }
                    // Already matched a compact interactive element at this center or within bounds
                    if frame.width <= maxSnapWidth && frame.height <= maxSnapHeight {
                        return (snapped, frame)
                    }
                }
                var parentRef: CFTypeRef?
                if AXUIElementCopyAttributeValue(elem, kAXParentAttribute as CFString, &parentRef) == .success,
                   let pObj = parentRef {
                    cur = unsafeBitCast(pObj, to: AXUIElement.self)
                } else {
                    break
                }
            }
        }
        return (pt, nil)
    }

    /// Probes `(x, y)` (and a 4-point ±12pt ring if the direct hit is non-interactive) via the
    /// system-wide AX tree and returns the snapped element center or the untouched raw point.
    public static func snapPointIfInteractive(_ pt: CGPoint) -> CGPoint {
        snapPointAndFrameIfInteractive(pt).point
    }

    private static func extractFrame(from elem: AXUIElement) -> CGRect? {
        var posRef: CFTypeRef?
        var sizeRef: CFTypeRef?
        guard AXUIElementCopyAttributeValue(elem, kAXPositionAttribute as CFString, &posRef) == .success,
              AXUIElementCopyAttributeValue(elem, kAXSizeAttribute as CFString, &sizeRef) == .success,
              let pObj = posRef,
              let sObj = sizeRef,
              CFGetTypeID(pObj) == AXValueGetTypeID(),
              CFGetTypeID(sObj) == AXValueGetTypeID() else {
            return nil
        }
        let axPos = unsafeBitCast(pObj, to: AXValue.self)
        let axSize = unsafeBitCast(sObj, to: AXValue.self)
        var pt = CGPoint.zero
        var sz = CGSize.zero
        guard AXValueGetValue(axPos, .cgPoint, &pt),
              AXValueGetValue(axSize, .cgSize, &sz) else {
            return nil
        }
        return CGRect(origin: pt, size: sz)
    }
}

/// Overlay collision guard: temporarily sets `ignoresMouseEvents = true` on any overlapping
/// Wingman overlay window while a synthetic `cghidEventTap` click executes, restoring the exact
/// prior state in `defer` even on early cancellation.
public enum OverlayClickGuard {
    @MainActor
    public static func withPassThrough<T>(
        at quartzPoint: CGPoint,
        overlayWindows: [NSWindow],
        primaryHeight: CGFloat = CoordinateConverter.primaryDisplayHeight(),
        perform: () throws -> T
    ) rethrows -> T {
        var restored: [(NSWindow, Bool)] = []
        for win in overlayWindows where win.isVisible {
            let qRect = CGRect(
                x: win.frame.origin.x,
                y: primaryHeight - (win.frame.origin.y + win.frame.size.height),
                width: win.frame.size.width,
                height: win.frame.size.height
            )
            if qRect.contains(quartzPoint) && !win.ignoresMouseEvents {
                restored.append((win, win.ignoresMouseEvents))
                win.ignoresMouseEvents = true
            }
        }
        defer {
            for (win, prev) in restored {
                win.ignoresMouseEvents = prev
            }
        }
        return try perform()
    }

    /// Safely converts an `NSWindow.windowNumber` (`Int`) to `CGWindowID` (`UInt32`).
    /// Special AppKit windows such as `NSStatusBarWindow` can report `windowNumber` values
    /// like `0x1_0000_0000` (outside `UInt32`), which trap on unchecked `CGWindowID(_:)`.
    public static func safeCGWindowID(from windowNumber: Int) -> CGWindowID? {
        guard windowNumber > 0, let id = CGWindowID(exactly: windowNumber), id != kCGNullWindowID else {
            return nil
        }
        return id
    }

    @MainActor
    public static func activeRegisteredOverlayWindows() -> [NSWindow] {
        let excludedIDs = WingmanOverlayWindowRegistry.shared.excludedWindowIDs()
        guard !excludedIDs.isEmpty else { return [] }
        return NSApp.windows.filter { win in
            guard let id = safeCGWindowID(from: win.windowNumber) else { return false }
            return excludedIDs.contains(id)
        }
    }
}

/// Pure adaptive post-action settle policy: returns fast (`~40–65ms`) for snappy native UI
/// updates while letting Chromium/Electron animations finish cleanly up to `maxSettleMs`.
public enum AdaptiveSettlePolicy {
    public enum Decision: Equatable, Sendable {
        case waitMore(nextPollMs: Int)
        case settled(didObserveChange: Bool)
        case ceilingReached(didObserveChange: Bool)
        case cancelled
    }

    public struct State: Equatable, Sendable {
        public let minSettleMs: Int
        public let pollIntervalMs: Int
        public let stableAfterChangeMs: Int
        public let maxSettleMs: Int
        public var sawChange: Bool
        public var lastChangeElapsedMs: Int

        public init(
            minSettleMs: Int = ClickPhysics.adaptiveSettleMinMs,
            pollIntervalMs: Int = ClickPhysics.adaptiveSettlePollMs,
            stableAfterChangeMs: Int = ClickPhysics.adaptiveSettleStableMs,
            maxSettleMs: Int = ClickPhysics.adaptiveSettleMaxMs
        ) {
            self.minSettleMs = max(0, minSettleMs)
            self.pollIntervalMs = max(10, min(50, pollIntervalMs))
            self.stableAfterChangeMs = max(0, stableAfterChangeMs)
            self.maxSettleMs = max(self.minSettleMs, min(600, maxSettleMs))
            self.sawChange = false
            self.lastChangeElapsedMs = 0
        }

        public mutating func step(
            elapsedMs: Int,
            contentChangedSinceLastPoll: Bool,
            isCancelled: Bool = false
        ) -> Decision {
            if isCancelled {
                return .cancelled
            }
            if contentChangedSinceLastPoll {
                sawChange = true
                lastChangeElapsedMs = elapsedMs
            }
            if elapsedMs >= maxSettleMs {
                return .ceilingReached(didObserveChange: sawChange)
            }
            if elapsedMs < minSettleMs {
                return .waitMore(nextPollMs: min(pollIntervalMs, minSettleMs - elapsedMs))
            }
            if sawChange && (elapsedMs - lastChangeElapsedMs) >= stableAfterChangeMs {
                return .settled(didObserveChange: true)
            }
            let remaining = maxSettleMs - elapsedMs
            return .waitMore(nextPollMs: min(pollIntervalMs, remaining))
        }
    }
}
