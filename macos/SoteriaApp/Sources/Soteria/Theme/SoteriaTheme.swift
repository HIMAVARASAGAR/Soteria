import AppKit
import SwiftUI

public enum SoteriaAppearance: String, CaseIterable, Identifiable {
    case auto = "System"
    case light = "Daylight Ceramic"
    case dark = "Warm Basalt"

    public var id: String { rawValue }

    public var colorScheme: ColorScheme? {
        switch self {
        case .auto: return nil
        case .light: return .light
        case .dark: return .dark
        }
    }
}

public extension Color {
    init(lightHex: UInt32, darkHex: UInt32, lightAlpha: Double = 1.0, darkAlpha: Double = 1.0) {
        self.init(nsColor: NSColor(name: nil) { appearance in
            let isDark = appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
            let hex = isDark ? darkHex : lightHex
            let alpha = isDark ? darkAlpha : lightAlpha
            let r = CGFloat((hex >> 16) & 0xFF) / 255.0
            let g = CGFloat((hex >> 8) & 0xFF) / 255.0
            let b = CGFloat(hex & 0xFF) / 255.0
            return NSColor(srgbRed: r, green: g, blue: b, alpha: alpha)
        })
    }

    init(hex: UInt32, alpha: Double = 1.0) {
        let r = Double((hex >> 16) & 0xFF) / 255.0
        let g = Double((hex >> 8) & 0xFF) / 255.0
        let b = Double(hex & 0xFF) / 255.0
        self.init(.sRGB, red: r, green: g, blue: b, opacity: alpha)
    }
}

/// Soft Tactile Ceramic palette (Light Primary + matched Warm Basalt Dark Adaptive).
public enum SoteriaTheme {
    // Surfaces
    public static let sidebar = Color(lightHex: 0xEFECE5, darkHex: 0x141413)
    public static let canvas = Color(lightHex: 0xFAF9F6, darkHex: 0x1A1A18)
    public static let well = Color(lightHex: 0xF2EFE9, darkHex: 0x21211E)
    public static let floating = Color(lightHex: 0xFFFFFF, darkHex: 0x262623)
    public static let chipFill = Color(lightHex: 0xEAE6DC, darkHex: 0x2B2A26)
    public static let hoverWash = Color(lightHex: 0x181816, darkHex: 0xE6E4DD, lightAlpha: 0.045, darkAlpha: 0.055)
    public static let selectedWash = Color(lightHex: 0x181816, darkHex: 0xE6E4DD, lightAlpha: 0.085, darkAlpha: 0.11)
    public static let subtleDivider = Color(lightHex: 0x181816, darkHex: 0xE6E4DD, lightAlpha: 0.06, darkAlpha: 0.08)
    public static let hairlineBorder = Color(lightHex: 0x181816, darkHex: 0xE6E4DD, lightAlpha: 0.085, darkAlpha: 0.12)
    public static let inlineCodeBg = Color(lightHex: 0xEAE6DC, darkHex: 0x2B2A26)
    public static let cardSurface = Color(lightHex: 0xFFFFFF, darkHex: 0x1F1F1C)

    // Syntax Highlighting (Ceramic Daylight + Basalt Dark)
    public static let syntaxKeyword = Color(lightHex: 0x0F6B60, darkHex: 0x52D1C2)
    public static let syntaxString = Color(lightHex: 0x925706, darkHex: 0xE6B45E)
    public static let syntaxComment = Color(lightHex: 0x7A776F, darkHex: 0x7E7B73)
    public static let syntaxType = Color(lightHex: 0x1D5BBF, darkHex: 0x7BB4FF)
    public static let syntaxNumber = Color(lightHex: 0xA83B24, darkHex: 0xF08B73)

    // Typographic Measure
    public static let readableProseWidth: CGFloat = 656

    // Text hierarchy
    public static let textPrimary = Color(lightHex: 0x181816, darkHex: 0xE6E4DD)
    public static let textSecondary = Color(lightHex: 0x4B4A45, darkHex: 0xA8A59C)
    public static let textTertiary = Color(lightHex: 0x68665E, darkHex: 0x8C8980)
    public static let invertedInk = Color(lightHex: 0xFAF9F6, darkHex: 0x141413)
    public static let sendButton = Color(lightHex: 0x181816, darkHex: 0xE6E4DD)

    // Semantic / Safety tones (no neon glows)
    public static let teal = Color(lightHex: 0x0F6B60, darkHex: 0x3EC1B2)
    public static let tealWash = Color(lightHex: 0xDDF0EC, darkHex: 0x192D2A)
    public static let cobalt = Color(lightHex: 0x1D5BBF, darkHex: 0x68A8F8)
    public static let cobaltWash = Color(lightHex: 0xE4EEFC, darkHex: 0x1D2A3A)
    public static let vermilion = Color(lightHex: 0xC93B20, darkHex: 0xF06E53)
    public static let vermilionWash = Color(lightHex: 0xFCE8E3, darkHex: 0x351E19)
    public static let amber = Color(lightHex: 0x925706, darkHex: 0xE8B04B)
    public static let amberWash = Color(lightHex: 0xFBF1DD, darkHex: 0x2F2514)
    public static let success = Color(lightHex: 0x176B45, darkHex: 0x4BC289)
    public static let successWash = Color(lightHex: 0xE3F3EA, darkHex: 0x172C22)

    // Daylight Diff & Terminal Surfaces
    public static let diffAddBg = Color(lightHex: 0xE6F4EC, darkHex: 0x172C22)
    public static let diffDelBg = Color(lightHex: 0xFBEAE7, darkHex: 0x301B18)
    public static let diffAddInk = Color(lightHex: 0x15623E, darkHex: 0x6AD49F)
    public static let diffDelInk = Color(lightHex: 0xAD2E1B, darkHex: 0xF58B76)

    // Unified Motion Grammar (120Hz ProMotion — critically damped springs)
    public static let motionTactile = Animation.spring(duration: 0.16, bounce: 0.0)
    public static let motionPill = Animation.spring(duration: 0.24, bounce: 0.08)
    public static let motionDisclosure = Animation.spring(duration: 0.26, bounce: 0.0)
    public static let motionStructural = Animation.spring(duration: 0.32, bounce: 0.0)
    public static let motionReduce = Animation.easeInOut(duration: 0.14)

    public static func motion(_ normal: Animation, reduceMotion: Bool) -> Animation {
        reduceMotion ? motionReduce : normal
    }

    // Radii (concentric continuous squircles)
    public static let radiusSheet: CGFloat = 22
    public static let radiusComposer: CGFloat = 20
    public static let radiusPanel: CGFloat = 18
    public static let radiusWell: CGFloat = 14
    public static let radiusRow: CGFloat = 10
}

public struct SoftElevationModifier: ViewModifier {
    let radius: CGFloat
    let shadowRadius: CGFloat
    let yOffset: CGFloat

    public func body(content: Content) -> some View {
        content
            .clipShape(RoundedRectangle(cornerRadius: radius, style: .continuous))
            .shadow(color: Color.black.opacity(0.065), radius: shadowRadius, x: 0, y: yOffset)
            .shadow(color: Color.black.opacity(0.03), radius: 2, x: 0, y: 1)
    }
}

public extension View {
    func softSquircleElevation(
        radius: CGFloat = SoteriaTheme.radiusComposer,
        shadowRadius: CGFloat = 22,
        yOffset: CGFloat = 8
    ) -> some View {
        modifier(SoftElevationModifier(radius: radius, shadowRadius: shadowRadius, yOffset: yOffset))
    }

    func soteriaInteractiveHover(cornerRadius: CGFloat = 7, active: Bool = false) -> some View {
        modifier(HoverPillModifier(cornerRadius: cornerRadius, active: active))
    }
}

/// Consistent subtle hover wash & tactile press feedback across small icon/toolbar buttons.
public struct HoverPillModifier: ViewModifier {
    let cornerRadius: CGFloat
    let active: Bool
    @State private var hovering = false

    public func body(content: Content) -> some View {
        content
            .background(
                active
                    ? SoteriaTheme.tealWash
                    : (hovering ? SoteriaTheme.hoverWash : Color.clear),
                in: RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
            )
            .contentShape(RoundedRectangle(cornerRadius: cornerRadius, style: .continuous))
            .onHover { hovering = $0 }
            .animation(SoteriaTheme.motionTactile, value: hovering)
    }
}

public struct SoteriaIconButtonStyle: ButtonStyle {
    var size: CGFloat = 26
    var cornerRadius: CGFloat = 7
    var tint: Color = SoteriaTheme.textSecondary
    var filled: Bool = false

    public init(size: CGFloat = 26, cornerRadius: CGFloat = 7, tint: Color = SoteriaTheme.textSecondary, filled: Bool = false) {
        self.size = size
        self.cornerRadius = cornerRadius
        self.tint = tint
        self.filled = filled
    }

    public func makeBody(configuration: Configuration) -> some View {
        SoteriaIconButtonBody(configuration: configuration, size: size, cornerRadius: cornerRadius, tint: tint, filled: filled)
    }

    private struct SoteriaIconButtonBody: View {
        let configuration: Configuration
        let size: CGFloat
        let cornerRadius: CGFloat
        let tint: Color
        let filled: Bool
        @State private var hovering = false

        var body: some View {
            configuration.label
                .foregroundStyle(hovering ? SoteriaTheme.textPrimary : tint)
                .frame(width: size, height: size)
                .background(
                    configuration.isPressed
                        ? SoteriaTheme.selectedWash
                        : (hovering
                            ? (filled ? SoteriaTheme.selectedWash : SoteriaTheme.hoverWash)
                            : (filled ? SoteriaTheme.well : Color.clear)),
                    in: RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                )
                .scaleEffect(configuration.isPressed ? 0.94 : 1.0)
                .contentShape(RoundedRectangle(cornerRadius: cornerRadius, style: .continuous))
                .onHover { hovering = $0 }
                .animation(SoteriaTheme.motionTactile, value: hovering)
                .animation(SoteriaTheme.motionTactile, value: configuration.isPressed)
        }
    }
}

public struct SoteriaSecondaryButtonStyle: ButtonStyle {
    public init() {}
    public func makeBody(configuration: Configuration) -> some View {
        SoteriaSecondaryButtonBody(configuration: configuration)
    }

    private struct SoteriaSecondaryButtonBody: View {
        let configuration: Configuration
        @State private var hovering = false

        var body: some View {
            configuration.label
                .font(.system(size: 12, weight: .medium))
                .foregroundStyle(SoteriaTheme.textPrimary)
                .padding(.horizontal, 11)
                .padding(.vertical, 5.5)
                .background(
                    configuration.isPressed ? SoteriaTheme.selectedWash : (hovering ? SoteriaTheme.chipFill : SoteriaTheme.well),
                    in: RoundedRectangle(cornerRadius: 8, style: .continuous)
                )
                .overlay(
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
                )
                .scaleEffect(configuration.isPressed ? 0.97 : 1.0)
                .onHover { hovering = $0 }
                .animation(SoteriaTheme.motionTactile, value: hovering)
        }
    }
}

public struct SoteriaPrimaryButtonStyle: ButtonStyle {
    @Environment(\.isEnabled) private var isEnabled
    public init() {}
    public func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.system(size: 12, weight: .semibold))
            .foregroundStyle(isEnabled ? SoteriaTheme.invertedInk : SoteriaTheme.textTertiary)
            .padding(.horizontal, 12)
            .padding(.vertical, 5.5)
            .background(
                isEnabled ? SoteriaTheme.sendButton.opacity(configuration.isPressed ? 0.85 : 1.0) : SoteriaTheme.chipFill,
                in: RoundedRectangle(cornerRadius: 8, style: .continuous)
            )
            .scaleEffect(configuration.isPressed ? 0.97 : 1.0)
            .animation(SoteriaTheme.motionTactile, value: configuration.isPressed)
    }
}
