import SwiftUI

public enum LogoState: Equatable {
    case idle
    case thinking
    case acting
    case error
}

private struct BracketArcMorphShape: Shape {
    var morph: CGFloat
    let isRight: Bool

    var animatableData: CGFloat {
        get { morph }
        set { morph = newValue }
    }

    func path(in rect: CGRect) -> Path {
        let side = min(rect.width, rect.height)
        let square = CGRect(
            x: rect.midX - side / 2,
            y: rect.midY - side / 2,
            width: side,
            height: side
        )
        let cg = isRight
            ? SoteriaBrandMark.rightBracketPath(in: square, morph: morph)
            : SoteriaBrandMark.leftBracketPath(in: square, morph: morph)
        return Path(cg)
    }
}

private struct SlashDotMorphShape: Shape {
    var morph: CGFloat

    var animatableData: CGFloat {
        get { morph }
        set { morph = newValue }
    }

    func path(in rect: CGRect) -> Path {
        let side = min(rect.width, rect.height)
        let square = CGRect(
            x: rect.midX - side / 2,
            y: rect.midY - side / 2,
            width: side,
            height: side
        )
        return Path(SoteriaBrandMark.slashPath(in: square, morph: morph))
    }
}

/// Stateful flat 2D soft-edge `</>` Soteria brand mark.
///
/// - `.idle`: crisp static `</>`
/// - `.thinking`: `<` and `>` morph seamlessly into two circular arcs rotating smoothly around `/` → `.`
/// - `.acting`: brisker circular orbit in flat accent ink with subtle center-dot cadence
/// - `.error`: returns cleanly to `</>` with a brief damped horizontal shake in muted danger ink
public struct SoteriaLogoView: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.appearsActive) private var appearsActive
    public let state: LogoState

    @State private var morph: CGFloat = 0
    @State private var spinStartDate: Date?
    @State private var accumulatedAngle: Double = 0
    @State private var settledAngle: Double = 0
    @State private var errorPulse: Int = 0

    public init(state: LogoState) {
        self.state = state
    }

    private var isOrbiting: Bool {
        state == .thinking || state == .acting
    }

    private var shouldOrbit: Bool {
        isOrbiting && !reduceMotion && appearsActive
    }

    private var angularSpeedDegPerSec: Double {
        switch state {
        case .thinking: return 170
        case .acting: return 260
        case .idle, .error: return 0
        }
    }

    private var inkColor: Color {
        switch state {
        case .idle, .thinking:
            return SoteriaTheme.textPrimary
        case .acting:
            return SoteriaTheme.accent
        case .error:
            return SoteriaTheme.danger
        }
    }

    public var body: some View {
        GeometryReader { geo in
            let side = min(geo.size.width, geo.size.height)
            let bracketWidth = max(1.2, side * SoteriaBrandMark.baseStrokeRatio)
            let dotWidth = max(1.2, side * (
                SoteriaBrandMark.baseStrokeRatio +
                (SoteriaBrandMark.dotStrokeRatio - SoteriaBrandMark.baseStrokeRatio) * morph
            ))
            let bracketStyle = StrokeStyle(lineWidth: bracketWidth, lineCap: .round, lineJoin: .round)
            let slashStyle = StrokeStyle(lineWidth: dotWidth, lineCap: .round, lineJoin: .round)

            TimelineView(.animation(paused: !shouldOrbit)) { context in
                let activeAngle: Double = {
                    if shouldOrbit, let start = spinStartDate {
                        return accumulatedAngle + context.date.timeIntervalSince(start) * angularSpeedDegPerSec
                    }
                    return settledAngle
                }()
                let dotScale: CGFloat = {
                    if state == .acting && !reduceMotion && appearsActive {
                        let wave = sin(context.date.timeIntervalSinceReferenceDate * 5.2)
                        return 1.0 + CGFloat(wave) * 0.12
                    }
                    return 1.0
                }()

                ZStack {
                    // Rotating outer `<` / `>` → circular arcs
                    ZStack {
                        BracketArcMorphShape(morph: morph, isRight: false)
                            .stroke(inkColor, style: bracketStyle)
                        BracketArcMorphShape(morph: morph, isRight: true)
                            .stroke(inkColor, style: bracketStyle)
                    }
                    .rotationEffect(.degrees(activeAngle))

                    // Stationary center `/` → `.`
                    SlashDotMorphShape(morph: morph)
                        .stroke(inkColor, style: slashStyle)
                        .scaleEffect(dotScale)
                }
                .frame(width: geo.size.width, height: geo.size.height)
                .phaseAnimator([0.0, -3.5, 3.0, -1.5, 0.0], trigger: errorPulse) { content, xOffset in
                    content.offset(x: reduceMotion ? 0 : xOffset)
                } animation: { _ in
                    .spring(response: 0.09, dampingFraction: 0.65)
                }
            }
        }
        .animation(
            SoteriaMotion.resolve(state == .error ? SoteriaMotion.bouncy : SoteriaMotion.snappy, reduceMotion: reduceMotion),
            value: state
        )
        .onAppear {
            morph = isOrbiting ? 1 : 0
            if shouldOrbit {
                spinStartDate = .now
            } else if state == .error {
                errorPulse += 1
            }
        }
        .onChange(of: appearsActive) { _, isActive in
            guard isOrbiting, !reduceMotion else { return }
            if isActive {
                spinStartDate = .now
            } else if let start = spinStartDate {
                accumulatedAngle += Date.now.timeIntervalSince(start) * angularSpeedDegPerSec
                settledAngle = accumulatedAngle
                spinStartDate = nil
            }
        }
        .onChange(of: state) { oldValue, newValue in
            let wasOrbiting = (oldValue == .thinking || oldValue == .acting)
            let nowOrbiting = (newValue == .thinking || newValue == .acting)

            // Snapshot accumulated rotation cleanly on state change so speed transitions never jump
            if wasOrbiting, let start = spinStartDate {
                let prevSpeed = (oldValue == .acting) ? 260.0 : 170.0
                accumulatedAngle += Date.now.timeIntervalSince(start) * prevSpeed
                settledAngle = accumulatedAngle
            }

            if nowOrbiting {
                spinStartDate = (appearsActive && !reduceMotion) ? .now : nil
                withAnimation(SoteriaMotion.resolve(SoteriaMotion.smooth, reduceMotion: reduceMotion)) {
                    morph = 1
                }
            } else {
                spinStartDate = nil
                // Unwind to nearest 180° (left & right arcs are symmetric) so `<` and `>` never appear upside-down
                let nearestHalfTurn = (accumulatedAngle / 180.0).rounded() * 180.0
                settledAngle = accumulatedAngle
                withAnimation(SoteriaMotion.resolve(SoteriaMotion.smooth, reduceMotion: reduceMotion)) {
                    settledAngle = nearestHalfTurn
                    morph = 0
                }
                accumulatedAngle = nearestHalfTurn
                if newValue == .error && !reduceMotion {
                    errorPulse += 1
                }
            }
        }
        .accessibilityLabel("Soteria")
    }
}
