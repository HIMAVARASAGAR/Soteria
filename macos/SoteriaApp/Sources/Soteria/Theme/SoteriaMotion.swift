import AppKit
import SwiftUI

/// Centralized motion system respecting `accessibilityReduceMotion` across the entire host app.
public enum SoteriaMotion {
    /// Crisp micro-interactions (response 0.22 / damping 0.82): hover pills, presses, toggles, composer buttons, selection pill.
    public static let snappy = Animation.spring(response: 0.22, dampingFraction: 0.82)
    /// Playful confirmation/emphasis spring (response 0.32 / damping 0.68): logo confirmations, subtle pop badges, tactile rebounds.
    public static let bouncy = Animation.spring(response: 0.32, dampingFraction: 0.68)
    /// Fluid disclosures (response 0.34 / damping 0.86): composer chip insert/remove, popovers, message action reveals, tool timeline.
    public static let smooth = Animation.spring(response: 0.34, dampingFraction: 0.86)
    /// Structural layout transitions (response 0.48 / damping 0.90): sidebar split pane, right inspector drawer, sheet transitions.
    public static let gentle = Animation.spring(response: 0.48, dampingFraction: 0.90)
    /// Calm non-bouncy fallback when Reduce Motion is enabled.
    public static let reduced = Animation.easeInOut(duration: 0.14)

    public static func resolve(_ animation: Animation, reduceMotion: Bool) -> Animation {
        reduceMotion ? reduced : animation
    }
}

/// Pure, testable physics helpers for velocity-aware Wingman cursor glides and settling.
public enum WingmanMotionPhysics {
    /// Maximum velocity-aligned banking angle in degrees (~7°).
    public static let maxTiltDegrees: CGFloat = 7.0

    /// Velocity-aware glide duration: snappy for short hops, purposeful for long cross-screen jumps.
    public static func glideDuration(distance: CGFloat, speedHint: CGFloat = 1.0) -> TimeInterval {
        let clampedSpeed = max(0.35, min(2.5, Double(speedHint)))
        let base = min(0.38, max(0.11, Double(distance) / 1950.0 + 0.095))
        return base / clampedSpeed
    }

    /// Confident launch with silky, non-robotic deceleration settle on `[0, 1]`.
    public static func easeGlide(_ t: Double) -> Double {
        let p = max(0.0, min(1.0, t))
        let quintic = p * p * p * (p * (p * 6.0 - 15.0) + 10.0)
        let inv = 1.0 - p
        let easeOutCubic = 1.0 - inv * inv * inv
        return 0.55 * quintic + 0.45 * easeOutCubic
    }

    /// Subtle velocity-aligned banking tilt (degrees) leaning into horizontal motion, returning to `0°` on arrival.
    public static func bankingTiltDegrees(vx: CGFloat, vy: CGFloat, progress: Double) -> CGFloat {
        guard progress > 0.0 && progress < 1.0 else { return 0 }
        let speed = hypot(vx, vy)
        guard speed > 1.0 else { return 0 }
        let speedFactor = min(1.0, speed / 1400.0)
        let envelope = CGFloat(sin(progress * .pi))
        let horizontalBias = max(-1.0, min(1.0, vx / speed))
        return horizontalBias * maxTiltDegrees * speedFactor * envelope
    }

    /// Normalized lift factor (`0...1`) used to modulate cursor contact shadow during fast glides.
    public static func flightLift(vx: CGFloat, vy: CGFloat, progress: Double) -> CGFloat {
        guard progress > 0.0 && progress < 1.0 else { return 0 }
        let speedFactor = min(1.0, hypot(vx, vy) / 1600.0)
        return speedFactor * CGFloat(sin(progress * .pi))
    }
}

/// Lightweight macOS trackpad/Force Touch haptic wrapper.
@MainActor
public enum SoteriaHaptics {
    /// Crisp alignment tap for toggles, selections, tab switches, and copy confirmations.
    public static func alignment() {
        guard NSApp != nil else { return }
        NSHapticFeedbackManager.defaultPerformer.perform(.alignment, performanceTime: .now)
    }

    /// Subtle detent tick for sliders, permission mode changes, and model/effort switches.
    public static func levelChange() {
        guard NSApp != nil else { return }
        NSHapticFeedbackManager.defaultPerformer.perform(.levelChange, performanceTime: .now)
    }
}

/// Reusable tactile button style: subtle 0.96 press scale + gentle hover highlight,
/// automatically respecting `accessibilityReduceMotion`.
public struct TactileButtonStyle: ButtonStyle {
    public var cornerRadius: CGFloat
    public var hoverFill: Color?
    public var pressedScale: CGFloat
    public var isActive: Bool
    public var activeFill: Color?

    public init(
        cornerRadius: CGFloat = 8,
        hoverFill: Color? = SoteriaTheme.hoverWash,
        pressedScale: CGFloat = 0.96,
        isActive: Bool = false,
        activeFill: Color? = nil
    ) {
        self.cornerRadius = cornerRadius
        self.hoverFill = hoverFill
        self.pressedScale = pressedScale
        self.isActive = isActive
        self.activeFill = activeFill
    }

    public func makeBody(configuration: Configuration) -> some View {
        TactileButtonBody(
            configuration: configuration,
            cornerRadius: cornerRadius,
            hoverFill: hoverFill,
            pressedScale: pressedScale,
            isActive: isActive,
            activeFill: activeFill
        )
    }

    private struct TactileButtonBody: View {
        @Environment(\.accessibilityReduceMotion) private var reduceMotion
        @Environment(\.isEnabled) private var isEnabled
        let configuration: Configuration
        let cornerRadius: CGFloat
        let hoverFill: Color?
        let pressedScale: CGFloat
        let isActive: Bool
        let activeFill: Color?
        @State private var isHovering = false

        var body: some View {
            let showHover = isHovering && isEnabled && !isActive
            let bgColor: Color = {
                if isActive {
                    return activeFill ?? SoteriaTheme.selectedWash
                }
                if configuration.isPressed && isEnabled, let hoverFill {
                    return hoverFill.opacity(1.35)
                }
                if showHover, let hoverFill {
                    return hoverFill
                }
                return .clear
            }()

            configuration.label
                .background(
                    bgColor,
                    in: RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                )
                .scaleEffect((configuration.isPressed && isEnabled && !reduceMotion) ? pressedScale : 1.0)
                .opacity(isEnabled ? (configuration.isPressed ? 0.90 : 1.0) : 0.45)
                .contentShape(RoundedRectangle(cornerRadius: cornerRadius, style: .continuous))
                .onHover { isHovering = $0 }
                .animation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion), value: configuration.isPressed)
                .animation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion), value: isHovering)
                .animation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion), value: isActive)
        }
    }
}

/// Smooth diagonal luminance shimmer sweep masked across text or vector shapes.
/// Automatically pauses when `isActive == false`, `accessibilityReduceMotion` is enabled,
/// or the hosting window is inactive (`appearsActive == false`).
public struct SoteriaShimmerModifier: ViewModifier {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.appearsActive) private var appearsActive
    @Environment(\.colorScheme) private var colorScheme
    let isActive: Bool
    let highlightColor: Color?
    let period: TimeInterval

    public func body(content: Content) -> some View {
        let resolvedHighlight = highlightColor ?? (
            colorScheme == .dark
                ? Color.white.opacity(0.78)
                : SoteriaTheme.accent.opacity(0.75)
        )
        if isActive && !reduceMotion && appearsActive {
            TimelineView(.animation(minimumInterval: 1.0 / 30.0)) { context in
                let t = context.date.timeIntervalSinceReferenceDate
                let raw = (t / max(0.6, period)).truncatingRemainder(dividingBy: 1.0)
                let progress = raw < 0 ? raw + 1.0 : raw
                let startX = -0.6 + progress * 1.9
                let endX = startX + 0.55

                content
                    .overlay {
                        LinearGradient(
                            stops: [
                                .init(color: .clear, location: 0.0),
                                .init(color: resolvedHighlight, location: 0.5),
                                .init(color: .clear, location: 1.0),
                            ],
                            startPoint: UnitPoint(x: startX, y: 0.15),
                            endPoint: UnitPoint(x: endX, y: 0.85)
                        )
                        .mask(content)
                        .allowsHitTesting(false)
                    }
            }
        } else {
            content
        }
    }
}

public extension View {
    func soteriaShimmer(
        active: Bool,
        highlight: Color? = nil,
        period: TimeInterval = 1.65
    ) -> some View {
        modifier(SoteriaShimmerModifier(isActive: active, highlightColor: highlight, period: period))
    }
}
