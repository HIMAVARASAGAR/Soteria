import AppKit
import CoreGraphics
import Foundation

/// Pure flat soft-edge `</>` Dock tile view that matches `macos/AppIcon.icns` geometry
/// identically and animates smoothly from its current state on open, close, hide, minimize,
/// and reopen transitions. Stops its animation timer immediately on settle (0% idle CPU).
@MainActor
public final class SoteriaDockTileView: NSView {
    public struct RenderState: Equatable {
        /// `0.0` = crisp open `</>`, `1.0` = closed circular arcs around `.`
        public var morph: CGFloat
        /// Rotation in degrees applied to `<` / `>` brackets (center `/` → `.` stays upright).
        public var rotationDegrees: CGFloat
        /// Subtle scale factor for the inner glyph (`1.0` at rest open, `0.86` when closed).
        public var glyphScale: CGFloat

        public static let open = RenderState(morph: 0, rotationDegrees: 0, glyphScale: 1.0)
        public static let closed = RenderState(morph: 1, rotationDegrees: 180, glyphScale: 0.84)

        public init(morph: CGFloat, rotationDegrees: CGFloat, glyphScale: CGFloat) {
            self.morph = morph
            self.rotationDegrees = rotationDegrees
            self.glyphScale = glyphScale
        }
    }

    public private(set) var currentState: RenderState = .open
    private var startState: RenderState = .open
    private var targetState: RenderState = .open
    private var animationStartTime: CFTimeInterval = 0
    private var animationDuration: TimeInterval = 0
    private var animationTimer: Timer?
    private weak var activeDockTile: NSDockTile?
    private var completionHandler: (() -> Void)?

    public var isAnimating: Bool { animationTimer != nil }

    public override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        wantsLayer = true
    }

    required init?(coder: NSCoder) {
        super.init(coder: coder)
        wantsLayer = true
    }

    /// Interpolates cleanly between two render states using a smooth ease-out cubic curve.
    public static func interpolate(from: RenderState, to: RenderState, progress: CGFloat) -> RenderState {
        let clamped = min(max(progress, 0), 1)
        let eased = 1.0 - pow(1.0 - clamped, 3.0)
        func lerp(_ a: CGFloat, _ b: CGFloat) -> CGFloat { a + (b - a) * eased }
        return RenderState(
            morph: lerp(from.morph, to.morph),
            rotationDegrees: lerp(from.rotationDegrees, to.rotationDegrees),
            glyphScale: lerp(from.glyphScale, to.glyphScale)
        )
    }

    /// Starts a transition from the **current** rendered state toward `target`.
    /// Interrupting an in-flight transition reverses seamlessly with no snap.
    public func animate(
        to target: RenderState,
        duration: TimeInterval,
        reduceMotion: Bool = NSWorkspace.shared.accessibilityDisplayShouldReduceMotion,
        dockTile: NSDockTile? = nil,
        completion: (() -> Void)? = nil
    ) {
        stopTimer()
        activeDockTile = dockTile
        let prevCompletion = completionHandler
        completionHandler = completion
        prevCompletion?()

        if reduceMotion || duration <= 0 || currentState == target {
            currentState = target
            needsDisplay = true
            activeDockTile?.display()
            let done = completionHandler
            completionHandler = nil
            done?()
            return
        }

        startState = currentState
        targetState = target
        animationDuration = duration
        animationStartTime = CACurrentMediaTime()

        let timer = Timer(timeInterval: 1.0 / 60.0, repeats: true) { [weak self] _ in
            Task { @MainActor [weak self] in
                guard let self else { return }
                self.stepAnimation(now: CACurrentMediaTime(), dockTile: self.activeDockTile)
            }
        }
        RunLoop.main.add(timer, forMode: .common)
        animationTimer = timer
        stepAnimation(now: animationStartTime, dockTile: activeDockTile)
    }

    public func snap(to state: RenderState, dockTile: NSDockTile? = nil) {
        stopTimer()
        currentState = state
        startState = state
        targetState = state
        needsDisplay = true
        dockTile?.display()
    }

    public func stepAnimation(now: CFTimeInterval, dockTile: NSDockTile? = nil) {
        guard animationDuration > 0 else {
            currentState = targetState
            stopTimer()
            needsDisplay = true
            dockTile?.display()
            let done = completionHandler
            completionHandler = nil
            done?()
            return
        }
        let progress = CGFloat((now - animationStartTime) / animationDuration)
        currentState = Self.interpolate(from: startState, to: targetState, progress: progress)
        needsDisplay = true
        dockTile?.display()

        if progress >= 1.0 {
            currentState = targetState
            stopTimer()
            let done = completionHandler
            completionHandler = nil
            done?()
        }
    }

    private func stopTimer() {
        animationTimer?.invalidate()
        animationTimer = nil
    }

    public override func draw(_ dirtyRect: NSRect) {
        guard let ctx = NSGraphicsContext.current?.cgContext else { return }
        ctx.clear(bounds)
        ctx.setAllowsAntialiasing(true)
        ctx.setShouldAntialias(true)
        ctx.interpolationQuality = .high

        let side = min(bounds.width, bounds.height)
        guard side > 0 else { return }
        let originX = bounds.midX - side / 2.0
        let originY = bounds.midY - side / 2.0
        let canvas = CGRect(x: originX, y: originY, width: side, height: side)
        let scale = side / 1024.0

        // Apple HIG 824x824 continuous squircle inside 1024x1024 canvas (matches AppIcon.icns).
        let margin = 100.0 * scale
        let tileRect = canvas.insetBy(dx: margin, dy: margin)
        let tilePath = Self.continuousSquirclePath(in: tileRect)

        ctx.saveGState()
        ctx.addPath(tilePath)
        ctx.setFillColor(Self.srgb(0x111318))
        ctx.fillPath()

        ctx.addPath(tilePath)
        ctx.setLineWidth(max(1.0, 2.0 * scale))
        ctx.setStrokeColor(Self.srgb(0xFFFFFF, alpha: 0.08))
        ctx.strokePath()
        ctx.restoreGState()

        // Pure flat soft-edge `</>` glyph matching `SoteriaBrandMark` and `AppIcon.icns`.
        let glyphSide = 560.0 * scale * currentState.glyphScale
        let glyphRect = CGRect(
            x: canvas.midX - glyphSide / 2.0,
            y: canvas.midY - glyphSide / 2.0,
            width: glyphSide,
            height: glyphSide
        )
        let m = min(max(currentState.morph, 0), 1)
        let bracketWidth = max(1.4, glyphSide * SoteriaBrandMark.baseStrokeRatio)
        let slashWidth = max(1.4, glyphSide * (
            SoteriaBrandMark.baseStrokeRatio +
            (SoteriaBrandMark.dotStrokeRatio - SoteriaBrandMark.baseStrokeRatio) * m
        ))

        ctx.saveGState()
        ctx.setStrokeColor(Self.srgb(0xF1F3F7))
        ctx.setLineCap(.round)
        ctx.setLineJoin(.round)

        // Rotating `<` / `>` → circular arcs around canvas center.
        ctx.saveGState()
        ctx.translateBy(x: canvas.midX, y: canvas.midY)
        ctx.rotate(by: -currentState.rotationDegrees * .pi / 180.0)
        ctx.translateBy(x: -canvas.midX, y: -canvas.midY)
        ctx.setLineWidth(bracketWidth)
        ctx.addPath(SoteriaBrandMark.leftBracketPath(in: glyphRect, morph: m, flipY: true))
        ctx.strokePath()
        ctx.addPath(SoteriaBrandMark.rightBracketPath(in: glyphRect, morph: m, flipY: true))
        ctx.strokePath()
        ctx.restoreGState()

        // Stationary center `/` → `.`
        ctx.setLineWidth(slashWidth)
        ctx.addPath(SoteriaBrandMark.slashPath(in: glyphRect, morph: m, flipY: true))
        ctx.strokePath()

        ctx.restoreGState()
    }

    private static func srgb(_ hex: UInt32, alpha: CGFloat = 1.0) -> CGColor {
        CGColor(
            srgbRed: CGFloat((hex >> 16) & 0xFF) / 255.0,
            green: CGFloat((hex >> 8) & 0xFF) / 255.0,
            blue: CGFloat(hex & 0xFF) / 255.0,
            alpha: alpha
        )
    }

    private static func continuousSquirclePath(in rect: CGRect) -> CGPath {
        let path = CGMutablePath()
        let cx = rect.midX
        let cy = rect.midY
        let a = rect.width / 2.0
        let b = rect.height / 2.0
        let n: CGFloat = 4.65
        let steps = 180
        for i in 0...steps {
            let theta = (CGFloat(i) / CGFloat(steps)) * (.pi * 2.0)
            let cosT = cos(theta)
            let sinT = sin(theta)
            let x = cx + a * (cosT >= 0 ? 1 : -1) * pow(abs(cosT), 2.0 / n)
            let y = cy + b * (sinT >= 0 ? 1 : -1) * pow(abs(sinT), 2.0 / n)
            if i == 0 {
                path.move(to: CGPoint(x: x, y: y))
            } else {
                path.addLine(to: CGPoint(x: x, y: y))
            }
        }
        path.closeSubpath()
        return path
    }
}

/// Manages installing `SoteriaDockTileView` on `NSApp.dockTile` and driving open/close
/// transitions automatically from the current state as Soteria opens, hides, minimizes,
/// reopens, or quits.
@MainActor
public final class SoteriaDockTileController {
    public static let shared = SoteriaDockTileController()

    private let tileView = SoteriaDockTileView(frame: NSRect(x: 0, y: 0, width: 128, height: 128))
    private var installed = false
    private var observers: [NSObjectProtocol] = []

    public init() {}

    public func installIfNeeded(isMainWindow: @escaping @MainActor (NSWindow) -> Bool) {
        guard !installed else { return }
        installed = true

        tileView.snap(to: .closed)
        NSApp.dockTile.contentView = tileView
        NSApp.dockTile.display()

        let nc = NotificationCenter.default
        observers.append(nc.addObserver(forName: NSWindow.didBecomeMainNotification, object: nil, queue: .main) { [weak self] note in
            guard let win = note.object as? NSWindow else { return }
            Task { @MainActor [weak self] in
                guard isMainWindow(win) else { return }
                self?.playOpen()
            }
        })
        observers.append(nc.addObserver(forName: NSWindow.didDeminiaturizeNotification, object: nil, queue: .main) { [weak self] note in
            guard let win = note.object as? NSWindow else { return }
            Task { @MainActor [weak self] in
                guard isMainWindow(win) else { return }
                self?.playOpen()
            }
        })
        observers.append(nc.addObserver(forName: NSWindow.willMiniaturizeNotification, object: nil, queue: .main) { [weak self] note in
            guard let win = note.object as? NSWindow else { return }
            Task { @MainActor [weak self] in
                guard isMainWindow(win) else { return }
                self?.playClose()
            }
        })
        observers.append(nc.addObserver(forName: NSWindow.willCloseNotification, object: nil, queue: .main) { [weak self] note in
            guard let win = note.object as? NSWindow else { return }
            Task { @MainActor [weak self] in
                guard isMainWindow(win) else { return }
                self?.playClose()
            }
        })
        observers.append(nc.addObserver(forName: NSApplication.didUnhideNotification, object: nil, queue: .main) { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.playOpen()
            }
        })
        observers.append(nc.addObserver(forName: NSApplication.willHideNotification, object: nil, queue: .main) { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.playClose()
            }
        })
    }

    public func playOpen() {
        if tileView.currentState.morph <= 0.001 && !tileView.isAnimating {
            return
        }
        // Unwind from the current state to crisp open `</>` (shortest symmetric 180° step).
        let cur = tileView.currentState.rotationDegrees
        let targetRot = (cur / 180.0).rounded() * 180.0
        let target = SoteriaDockTileView.RenderState(morph: 0, rotationDegrees: targetRot, glyphScale: 1.0)
        tileView.animate(to: target, duration: 0.44, dockTile: NSApp?.dockTile)
    }

    public func playClose(completion: (() -> Void)? = nil) {
        if tileView.currentState.morph >= 0.999 && !tileView.isAnimating {
            completion?()
            return
        }
        let cur = tileView.currentState.rotationDegrees
        let targetRot = (cur / 180.0).rounded(.down) * 180.0 + 180.0
        let target = SoteriaDockTileView.RenderState(morph: 1, rotationDegrees: targetRot, glyphScale: 0.84)
        tileView.animate(to: target, duration: 0.28, dockTile: NSApp?.dockTile, completion: completion)
    }
}
