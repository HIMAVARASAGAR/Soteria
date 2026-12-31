import AppKit
import SwiftUI

// MARK: - Appearance Mode

public enum SoteriaAppearance: String, CaseIterable, Identifiable {
    case auto = "System"
    case light = "Light"
    case dark = "Dark"

    public var id: String { rawValue }

    public init(persistedRaw: String) {
        switch persistedRaw {
        case "System":
            self = .auto
        case "Light", "Daylight Ceramic":
            self = .light
        case "Dark", "Warm Basalt":
            self = .dark
        default:
            self = .auto
        }
    }

    public var colorScheme: ColorScheme? {
        switch self {
        case .auto: return nil
        case .light: return .light
        case .dark: return .dark
        }
    }

    public var nsAppearance: NSAppearance? {
        switch self {
        case .auto: return nil
        case .light: return NSAppearance(named: .aqua)
        case .dark: return NSAppearance(named: .darkAqua)
        }
    }

    public var iconName: String {
        switch self {
        case .auto: return "circle.lefthalf.filled"
        case .light: return "sun.max"
        case .dark: return "moon"
        }
    }

    @MainActor
    public func applyToApplication() {
        // Guard against XCTest / non-launched contexts where NSApp may be nil.
        guard let app = NSApp else { return }
        if app.appearance != nsAppearance {
            app.appearance = nsAppearance
        }
    }
}

// MARK: - Curated Theme Presets

public enum SoteriaThemePreset: String, CaseIterable, Identifiable {
    case obsidianGlass = "Obsidian & Glass"
    case warmPaper = "Warm Paper & Ink"
    case precisionSlate = "Precision Slate"

    public var id: String { rawValue }

    public var subtitle: String {
        switch self {
        case .obsidianGlass: return "Translucent glass & crisp indigo"
        case .warmPaper: return "Calm editorial paper & terracotta"
        case .precisionSlate: return "Focused graphite & cobalt"
        }
    }

    public var usesVibrancySidebar: Bool {
        self == .obsidianGlass
    }

    public func palette(isDark: Bool) -> SoteriaPalette {
        switch (self, isDark) {
        // 1. Obsidian & Glass (Default — Gemini for Mac vibe)
        case (.obsidianGlass, true):
            return SoteriaPalette(
                canvasHex: 0x0D0F12,
                sidebarHex: 0x0A0C0F,
                sidebarAlpha: 0.72,
                surfaceHex: 0x15181E,
                surfaceHoverHex: 0xFFFFFF,
                surfaceHoverAlpha: 0.06,
                selectedWashHex: 0xFFFFFF,
                selectedWashAlpha: 0.09,
                elevatedHex: 0x1A1E26,
                composerBgHex: 0x1A1E26,
                hairlineHex: 0xFFFFFF,
                hairlineAlpha: 0.075,
                borderStrongHex: 0xFFFFFF,
                borderStrongAlpha: 0.14,
                innerHighlightHex: 0xFFFFFF,
                innerHighlightAlpha: 0.09,
                textPrimaryHex: 0xF1F3F7,
                textSecondaryHex: 0xA2A9B8,
                textTertiaryHex: 0x737B8C,
                invertedInkHex: 0x0D0F12,
                accentHex: 0x5B7CFA,
                onAccentHex: 0x0D0F12,
                wingmanAccentHex: 0x58A6FF,
                accentSoftHex: 0x5B7CFA,
                accentSoftAlpha: 0.16,
                successHex: 0x45C486,
                successSoftHex: 0x45C486,
                warningHex: 0xE7B254,
                warningSoftHex: 0xE7B254,
                dangerHex: 0xEE7164,
                dangerSoftHex: 0xEE7164,
                secondarySeriesHex: 0x7AA2F7,
                syntaxKeywordHex: 0x7AA2F7,
                syntaxStringHex: 0x9ECE6A,
                syntaxCommentHex: 0x6B7280,
                syntaxTypeHex: 0xBB9AF7,
                syntaxNumberHex: 0xF2A663,
                diffAddBgHex: 0x152A21,
                diffDelBgHex: 0x2F1A1B,
                diffAddInkHex: 0x66D99F,
                diffDelInkHex: 0xF49085
            )
        case (.obsidianGlass, false):
            return SoteriaPalette(
                canvasHex: 0xF8F9FC,
                sidebarHex: 0xF0F2F7,
                sidebarAlpha: 0.72,
                surfaceHex: 0xFFFFFF,
                surfaceHoverHex: 0x0D0F12,
                surfaceHoverAlpha: 0.045,
                selectedWashHex: 0x0D0F12,
                selectedWashAlpha: 0.075,
                elevatedHex: 0xFFFFFF,
                composerBgHex: 0xFFFFFF,
                hairlineHex: 0x0D0F12,
                hairlineAlpha: 0.085,
                borderStrongHex: 0x0D0F12,
                borderStrongAlpha: 0.145,
                innerHighlightHex: 0xFFFFFF,
                innerHighlightAlpha: 0.92,
                textPrimaryHex: 0x11151E,
                textSecondaryHex: 0x4A5264,
                textTertiaryHex: 0x6E7688,
                invertedInkHex: 0xFFFFFF,
                accentHex: 0x3B5BDB,
                onAccentHex: 0xFFFFFF,
                wingmanAccentHex: 0x1664D8,
                accentSoftHex: 0x3B5BDB,
                accentSoftAlpha: 0.11,
                successHex: 0x177049,
                successSoftHex: 0x177049,
                warningHex: 0x9B5B08,
                warningSoftHex: 0xC67D1A,
                dangerHex: 0xC23D32,
                dangerSoftHex: 0xC23D32,
                secondarySeriesHex: 0x4F46E5,
                syntaxKeywordHex: 0x364FC7,
                syntaxStringHex: 0x2B6F3E,
                syntaxCommentHex: 0x7A8294,
                syntaxTypeHex: 0x6741D9,
                syntaxNumberHex: 0xB45309,
                diffAddBgHex: 0xE8F5EE,
                diffDelBgHex: 0xFCECEB,
                diffAddInkHex: 0x166341,
                diffDelInkHex: 0xAD2E24
            )

        // 2. Warm Paper & Ink (Claude + Codex vibe)
        case (.warmPaper, true):
            return SoteriaPalette(
                canvasHex: 0x161615,
                sidebarHex: 0x111110,
                sidebarAlpha: 1.0,
                surfaceHex: 0x1F1F1D,
                surfaceHoverHex: 0xF4F2EC,
                surfaceHoverAlpha: 0.055,
                selectedWashHex: 0xF4F2EC,
                selectedWashAlpha: 0.09,
                elevatedHex: 0x262523,
                composerBgHex: 0x262523,
                hairlineHex: 0xF4F2EC,
                hairlineAlpha: 0.075,
                borderStrongHex: 0xF4F2EC,
                borderStrongAlpha: 0.14,
                innerHighlightHex: 0xFFFFFF,
                innerHighlightAlpha: 0.07,
                textPrimaryHex: 0xF0EFEA,
                textSecondaryHex: 0xABA89E,
                textTertiaryHex: 0x7C7970,
                invertedInkHex: 0x161615,
                accentHex: 0xD97757,
                onAccentHex: 0x161615,
                wingmanAccentHex: 0x64A8E0,
                accentSoftHex: 0xD97757,
                accentSoftAlpha: 0.17,
                successHex: 0x52C088,
                successSoftHex: 0x52C088,
                warningHex: 0xE6B056,
                warningSoftHex: 0xE6B056,
                dangerHex: 0xE87668,
                dangerSoftHex: 0xE87668,
                secondarySeriesHex: 0x7A9CC6,
                syntaxKeywordHex: 0xE08A6B,
                syntaxStringHex: 0xC6B26B,
                syntaxCommentHex: 0x7D7A71,
                syntaxTypeHex: 0x89A9D1,
                syntaxNumberHex: 0xE29C71,
                diffAddBgHex: 0x1B2B22,
                diffDelBgHex: 0x311D1A,
                diffAddInkHex: 0x71D49F,
                diffDelInkHex: 0xF09386
            )
        case (.warmPaper, false):
            return SoteriaPalette(
                canvasHex: 0xFAF9F6,
                sidebarHex: 0xF2F0EB,
                sidebarAlpha: 1.0,
                surfaceHex: 0xFFFFFF,
                surfaceHoverHex: 0x1A1917,
                surfaceHoverAlpha: 0.045,
                selectedWashHex: 0x1A1917,
                selectedWashAlpha: 0.08,
                elevatedHex: 0xFFFFFF,
                composerBgHex: 0xFFFFFF,
                hairlineHex: 0x1A1917,
                hairlineAlpha: 0.085,
                borderStrongHex: 0x1A1917,
                borderStrongAlpha: 0.14,
                innerHighlightHex: 0xFFFFFF,
                innerHighlightAlpha: 0.90,
                textPrimaryHex: 0x1C1B18,
                textSecondaryHex: 0x54524B,
                textTertiaryHex: 0x7A776E,
                invertedInkHex: 0xFAF9F6,
                accentHex: 0xC86443,
                onAccentHex: 0x161412,
                wingmanAccentHex: 0x1F65A8,
                accentSoftHex: 0xC86443,
                accentSoftAlpha: 0.12,
                successHex: 0x1F714A,
                successSoftHex: 0x1F714A,
                warningHex: 0x995B0E,
                warningSoftHex: 0xC2781E,
                dangerHex: 0xB83D2D,
                dangerSoftHex: 0xB83D2D,
                secondarySeriesHex: 0x4A6FA5,
                syntaxKeywordHex: 0xB45335,
                syntaxStringHex: 0x6F6523,
                syntaxCommentHex: 0x858279,
                syntaxTypeHex: 0x3D5E8C,
                syntaxNumberHex: 0xA84B2A,
                diffAddBgHex: 0xE8F4EC,
                diffDelBgHex: 0xFAECE9,
                diffAddInkHex: 0x1A623F,
                diffDelInkHex: 0xA63222
            )

        // 3. Precision Slate (Linear vibe)
        case (.precisionSlate, true):
            return SoteriaPalette(
                canvasHex: 0x101114,
                sidebarHex: 0x0B0C0E,
                sidebarAlpha: 1.0,
                surfaceHex: 0x17191E,
                surfaceHoverHex: 0xFFFFFF,
                surfaceHoverAlpha: 0.055,
                selectedWashHex: 0xFFFFFF,
                selectedWashAlpha: 0.085,
                elevatedHex: 0x1E2128,
                composerBgHex: 0x1E2128,
                hairlineHex: 0xFFFFFF,
                hairlineAlpha: 0.07,
                borderStrongHex: 0xFFFFFF,
                borderStrongAlpha: 0.13,
                innerHighlightHex: 0xFFFFFF,
                innerHighlightAlpha: 0.08,
                textPrimaryHex: 0xECEEF2,
                textSecondaryHex: 0x9DA4B2,
                textTertiaryHex: 0x6D7482,
                invertedInkHex: 0x101114,
                accentHex: 0x4C7BF4,
                onAccentHex: 0x101114,
                wingmanAccentHex: 0x529BFF,
                accentSoftHex: 0x4C7BF4,
                accentSoftAlpha: 0.16,
                successHex: 0x48C287,
                successSoftHex: 0x48C287,
                warningHex: 0xE5B052,
                warningSoftHex: 0xE5B052,
                dangerHex: 0xEB6F67,
                dangerSoftHex: 0xEB6F67,
                secondarySeriesHex: 0x7A8FE8,
                syntaxKeywordHex: 0x6D94F8,
                syntaxStringHex: 0x7BC896,
                syntaxCommentHex: 0x6A707E,
                syntaxTypeHex: 0xA78BFA,
                syntaxNumberHex: 0xEFA16A,
                diffAddBgHex: 0x152920,
                diffDelBgHex: 0x2E1A1B,
                diffAddInkHex: 0x6AD49F,
                diffDelInkHex: 0xF28F88
            )
        case (.precisionSlate, false):
            return SoteriaPalette(
                canvasHex: 0xFFFFFF,
                sidebarHex: 0xF6F7F9,
                sidebarAlpha: 1.0,
                surfaceHex: 0xFFFFFF,
                surfaceHoverHex: 0x101114,
                surfaceHoverAlpha: 0.04,
                selectedWashHex: 0x101114,
                selectedWashAlpha: 0.075,
                elevatedHex: 0xFFFFFF,
                composerBgHex: 0xFFFFFF,
                hairlineHex: 0x101114,
                hairlineAlpha: 0.085,
                borderStrongHex: 0x101114,
                borderStrongAlpha: 0.14,
                innerHighlightHex: 0xFFFFFF,
                innerHighlightAlpha: 0.90,
                textPrimaryHex: 0x12141A,
                textSecondaryHex: 0x4C5362,
                textTertiaryHex: 0x727988,
                invertedInkHex: 0xFFFFFF,
                accentHex: 0x2F64E8,
                onAccentHex: 0xFFFFFF,
                wingmanAccentHex: 0x1562D4,
                accentSoftHex: 0x2F64E8,
                accentSoftAlpha: 0.10,
                successHex: 0x176E47,
                successSoftHex: 0x176E47,
                warningHex: 0x975A0A,
                warningSoftHex: 0xC27816,
                dangerHex: 0xBF3A32,
                dangerSoftHex: 0xBF3A32,
                secondarySeriesHex: 0x5B6FD6,
                syntaxKeywordHex: 0x2B57CC,
                syntaxStringHex: 0x1D6A43,
                syntaxCommentHex: 0x7A8190,
                syntaxTypeHex: 0x6D42C7,
                syntaxNumberHex: 0xB24E12,
                diffAddBgHex: 0xE8F5EE,
                diffDelBgHex: 0xFCECEB,
                diffAddInkHex: 0x15623E,
                diffDelInkHex: 0xAA2F26
            )
        }
    }
}

public struct SoteriaPalette {
    public let canvasHex: UInt32
    public let sidebarHex: UInt32
    public let sidebarAlpha: Double
    public let surfaceHex: UInt32
    public let surfaceHoverHex: UInt32
    public let surfaceHoverAlpha: Double
    public let selectedWashHex: UInt32
    public let selectedWashAlpha: Double
    public let elevatedHex: UInt32
    public let composerBgHex: UInt32
    public let hairlineHex: UInt32
    public let hairlineAlpha: Double
    public let borderStrongHex: UInt32
    public let borderStrongAlpha: Double
    public let innerHighlightHex: UInt32
    public let innerHighlightAlpha: Double
    public let textPrimaryHex: UInt32
    public let textSecondaryHex: UInt32
    public let textTertiaryHex: UInt32
    public let invertedInkHex: UInt32
    public let accentHex: UInt32
    public let onAccentHex: UInt32
    public let wingmanAccentHex: UInt32
    public let accentSoftHex: UInt32
    public let accentSoftAlpha: Double
    public let successHex: UInt32
    public let successSoftHex: UInt32
    public let warningHex: UInt32
    public let warningSoftHex: UInt32
    public let dangerHex: UInt32
    public let dangerSoftHex: UInt32
    public let secondarySeriesHex: UInt32
    public let syntaxKeywordHex: UInt32
    public let syntaxStringHex: UInt32
    public let syntaxCommentHex: UInt32
    public let syntaxTypeHex: UInt32
    public let syntaxNumberHex: UInt32
    public let diffAddBgHex: UInt32
    public let diffDelBgHex: UInt32
    public let diffAddInkHex: UInt32
    public let diffDelInkHex: UInt32
}

// MARK: - Environment Propagation for Zero-Restart Live Preset Switching

private struct SoteriaThemePresetKey: EnvironmentKey {
    static let defaultValue: SoteriaThemePreset = .obsidianGlass
}

public extension EnvironmentValues {
    var soteriaThemePreset: SoteriaThemePreset {
        get { self[SoteriaThemePresetKey.self] }
        set { self[SoteriaThemePresetKey.self] = newValue }
    }
}

// MARK: - Color Helpers

public extension Color {
    init(lightHex: UInt32, darkHex: UInt32, lightAlpha: Double = 1.0, darkAlpha: Double = 1.0) {
        self.init(nsColor: NSColor(name: nil) { appearance in
            let isDark = appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
            let hex = isDark ? darkHex : lightHex
            let alpha = isDark ? darkAlpha : lightAlpha
            return NSColor(hex: hex, alpha: alpha)
        })
    }

    init(hex: UInt32, alpha: Double = 1.0) {
        let r = Double((hex >> 16) & 0xFF) / 255.0
        let g = Double((hex >> 8) & 0xFF) / 255.0
        let b = Double(hex & 0xFF) / 255.0
        self.init(.sRGB, red: r, green: g, blue: b, opacity: alpha)
    }
}

private extension NSColor {
    convenience init(hex: UInt32, alpha: Double = 1.0) {
        let r = CGFloat((hex >> 16) & 0xFF) / 255.0
        let g = CGFloat((hex >> 8) & 0xFF) / 255.0
        let b = CGFloat(hex & 0xFF) / 255.0
        self.init(srgbRed: r, green: g, blue: b, alpha: alpha)
    }
}

// MARK: - Dynamic Token-Driven Theme Engine

public enum SoteriaTheme {
    public static var activePreset: SoteriaThemePreset = .obsidianGlass

    private static func dynamicColor(_ picker: @escaping (SoteriaPalette, Bool, Bool) -> (UInt32, Double)) -> Color {
        Color(nsColor: NSColor(name: nil) { appearance in
            let match = appearance.bestMatch(from: [
                .accessibilityHighContrastDarkAqua,
                .accessibilityHighContrastAqua,
                .darkAqua,
                .aqua,
            ])
            let isDark = (match == .darkAqua || match == .accessibilityHighContrastDarkAqua)
            let isHighContrast = (match == .accessibilityHighContrastDarkAqua || match == .accessibilityHighContrastAqua)
            let palette = activePreset.palette(isDark: isDark)
            let (hex, alpha) = picker(palette, isDark, isHighContrast)
            return NSColor(hex: hex, alpha: alpha)
        })
    }

    // Canonical Surfaces
    public static var canvas: Color { dynamicColor { p, _, _ in (p.canvasHex, 1.0) } }
    public static var sidebar: Color { dynamicColor { p, _, _ in (p.sidebarHex, p.sidebarAlpha) } }
    public static var sidebarSolid: Color { dynamicColor { p, _, _ in (p.sidebarHex, 1.0) } }
    public static var surface: Color { dynamicColor { p, _, _ in (p.surfaceHex, 1.0) } }
    public static var surfaceHover: Color { dynamicColor { p, _, _ in (p.surfaceHoverHex, p.surfaceHoverAlpha) } }
    public static var elevated: Color { dynamicColor { p, _, _ in (p.elevatedHex, 1.0) } }
    public static var composerBg: Color { dynamicColor { p, _, _ in (p.composerBgHex, 1.0) } }

    // Borders & Specular Sheen
    public static var hairline: Color {
        dynamicColor { p, _, hc in
            (p.hairlineHex, hc ? min(0.32, p.hairlineAlpha * 2.4) : p.hairlineAlpha)
        }
    }
    public static var borderStrong: Color {
        dynamicColor { p, _, hc in
            (p.borderStrongHex, hc ? min(0.48, p.borderStrongAlpha * 2.2) : p.borderStrongAlpha)
        }
    }
    public static var innerHighlight: Color { dynamicColor { p, _, _ in (p.innerHighlightHex, p.innerHighlightAlpha) } }

    // Text Hierarchy
    public static var textPrimary: Color { dynamicColor { p, _, _ in (p.textPrimaryHex, 1.0) } }
    public static var textSecondary: Color { dynamicColor { p, _, _ in (p.textSecondaryHex, 1.0) } }
    public static var textTertiary: Color { dynamicColor { p, _, _ in (p.textTertiaryHex, 1.0) } }
    public static var invertedInk: Color { dynamicColor { p, _, _ in (p.invertedInkHex, 1.0) } }

    // Semantic Pills & Accents
    public static var accent: Color { dynamicColor { p, _, _ in (p.accentHex, 1.0) } }
    /// WCAG AA-readable foreground color placed on top of `accent` across every preset & appearance.
    public static var onAccent: Color { dynamicColor { p, _, _ in (p.onAccentHex, 1.0) } }
    /// Calm sky/azure accent aligned with Wingman's translucent cloud orb across every preset & appearance.
    public static var wingmanAccent: Color { dynamicColor { p, _, _ in (p.wingmanAccentHex, 1.0) } }
    public static var accentSoft: Color { dynamicColor { p, _, _ in (p.accentSoftHex, p.accentSoftAlpha) } }
    public static var success: Color { dynamicColor { p, _, _ in (p.successHex, 1.0) } }
    public static var successSoft: Color { dynamicColor { p, isDark, _ in (p.successSoftHex, isDark ? 0.16 : 0.11) } }
    public static var warning: Color { dynamicColor { p, _, _ in (p.warningHex, 1.0) } }
    public static var warningSoft: Color { dynamicColor { p, isDark, _ in (p.warningSoftHex, isDark ? 0.16 : 0.12) } }
    public static var danger: Color { dynamicColor { p, _, _ in (p.dangerHex, 1.0) } }
    public static var dangerSoft: Color { dynamicColor { p, isDark, _ in (p.dangerSoftHex, isDark ? 0.15 : 0.10) } }
    public static var secondarySeries: Color { dynamicColor { p, _, _ in (p.secondarySeriesHex, 1.0) } }

    // Syntax Highlighting
    public static var syntaxKeyword: Color { dynamicColor { p, _, _ in (p.syntaxKeywordHex, 1.0) } }
    public static var syntaxString: Color { dynamicColor { p, _, _ in (p.syntaxStringHex, 1.0) } }
    public static var syntaxComment: Color { dynamicColor { p, _, _ in (p.syntaxCommentHex, 1.0) } }
    public static var syntaxType: Color { dynamicColor { p, _, _ in (p.syntaxTypeHex, 1.0) } }
    public static var syntaxNumber: Color { dynamicColor { p, _, _ in (p.syntaxNumberHex, 1.0) } }

    // Diff Surfaces
    public static var diffAddBg: Color { dynamicColor { p, _, _ in (p.diffAddBgHex, 1.0) } }
    public static var diffDelBg: Color { dynamicColor { p, _, _ in (p.diffDelBgHex, 1.0) } }
    public static var diffAddInk: Color { dynamicColor { p, _, _ in (p.diffAddInkHex, 1.0) } }
    public static var diffDelInk: Color { dynamicColor { p, _, _ in (p.diffDelInkHex, 1.0) } }

    // Clean Semantic Aliases (legacy token names routed straight into active preset)
    public static var well: Color { surface }
    public static var cardSurface: Color { surface }
    public static var floating: Color { elevated }
    public static var chipFill: Color { surfaceHover }
    public static var hoverWash: Color { surfaceHover }
    public static var selectedWash: Color { dynamicColor { p, _, _ in (p.selectedWashHex, p.selectedWashAlpha) } }
    public static var subtleDivider: Color { hairline }
    public static var hairlineBorder: Color { hairline }
    public static var inlineCodeBg: Color { surfaceHover }
    public static var sendButton: Color { accent }

    public static var teal: Color { accent }
    public static var tealWash: Color { accentSoft }
    public static var cobalt: Color { secondarySeries }
    public static var cobaltWash: Color { accentSoft }
    public static var vermilion: Color { danger }
    public static var vermilionWash: Color { dangerSoft }
    public static var amber: Color { warning }
    public static var amberWash: Color { warningSoft }
    public static var successWash: Color { successSoft }

    // Typographic Measure & Rich Visual Breakout
    public static let readableProseWidth: CGFloat = 824
    public static let wideVisualWidth: CGFloat = 880

    // Elevation Shadow Helpers
    public static func ambientShadowColor(isDark: Bool) -> Color {
        Color.black.opacity(isDark ? 0.42 : 0.085)
    }

    public static func crispShadowColor(isDark: Bool) -> Color {
        Color.black.opacity(isDark ? 0.28 : 0.04)
    }

    // Unified Motion Grammar (kept in sync with SoteriaMotion)
    public static var motionTactile: Animation { SoteriaMotion.snappy }
    public static var motionPill: Animation { SoteriaMotion.snappy }
    public static var motionDisclosure: Animation { SoteriaMotion.smooth }
    public static var motionStructural: Animation { SoteriaMotion.gentle }
    public static var motionReduce: Animation { Animation.easeInOut(duration: 0.14) }

    public static func motion(_ normal: Animation, reduceMotion: Bool) -> Animation {
        SoteriaMotion.resolve(normal, reduceMotion: reduceMotion)
    }

    /// Resolves a hairline/border color sharpened automatically under macOS Increase Contrast.
    public static func hairlineColor(contrast: ColorSchemeContrast, strong: Bool = false) -> Color {
        if contrast == .increased {
            return borderStrong.opacity(strong ? 1.0 : 0.85)
        }
        return strong ? borderStrong : hairline
    }

    // Concentric Continuous Radii
    public static let radiusSheet: CGFloat = 22
    public static let radiusComposer: CGFloat = 22
    public static let radiusPanel: CGFloat = 16
    public static let radiusWell: CGFloat = 13
    public static let radiusRow: CGFloat = 9
}

// MARK: - Material Surfaces (Navigation / Control Layer Only)

public enum SoteriaMaterialRole {
    case sidebar
    case floating
    case popover
}

/// Adaptive material surface strictly for Navigation/Control chrome.
/// Automatically degrades to opaque `sidebarSolid` / `elevated` when Reduce Transparency is enabled.
public struct SoteriaMaterialSurface: View {
    @Environment(\.soteriaThemePreset) private var preset
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency

    public let role: SoteriaMaterialRole

    public init(role: SoteriaMaterialRole) {
        self.role = role
    }

    public var body: some View {
        let isDark = colorScheme == .dark
        if reduceTransparency {
            switch role {
            case .sidebar:
                SoteriaTheme.sidebarSolid
            case .floating, .popover:
                SoteriaTheme.elevated
            }
        } else {
            switch role {
            case .sidebar:
                if preset.usesVibrancySidebar {
                    ZStack {
                        Rectangle().fill(.ultraThinMaterial)
                        SoteriaTheme.sidebar
                    }
                } else {
                    SoteriaTheme.sidebarSolid
                }
            case .floating:
                ZStack {
                    Rectangle().fill(.ultraThinMaterial)
                    SoteriaTheme.elevated.opacity(isDark ? 0.60 : 0.78)
                }
            case .popover:
                ZStack {
                    Rectangle().fill(.regularMaterial)
                    SoteriaTheme.elevated.opacity(isDark ? 0.72 : 0.86)
                }
            }
        }
    }
}

/// Sidebar Vibrancy Surface (delegates to `SoteriaMaterialSurface(role: .sidebar)`).
public struct SoteriaSidebarSurface: View {
    public init() {}

    public var body: some View {
        SoteriaMaterialSurface(role: .sidebar)
    }
}

/// Contrast-aware border overlay that visibly sharpens hairlines when macOS Increase Contrast is active.
public struct SoteriaContrastHairline<S: InsettableShape>: ViewModifier {
    @Environment(\.colorSchemeContrast) private var contrast
    let shape: S
    let strong: Bool
    let lineWidth: CGFloat?

    public func body(content: Content) -> some View {
        let isHigh = contrast == .increased
        let resolvedWidth = lineWidth ?? (isHigh ? 1.0 : 0.8)
        let resolvedColor = isHigh
            ? (strong ? SoteriaTheme.textSecondary.opacity(0.60) : SoteriaTheme.borderStrong)
            : (strong ? SoteriaTheme.borderStrong : SoteriaTheme.hairline)

        content.overlay(
            shape.strokeBorder(resolvedColor, lineWidth: resolvedWidth)
                .allowsHitTesting(false)
        )
    }
}

/// Material background + automatic Reduce Transparency degradation + High Contrast border sharpening.
public struct SoteriaMaterialBackgroundModifier<S: InsettableShape>: ViewModifier {
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @Environment(\.colorSchemeContrast) private var contrast
    let role: SoteriaMaterialRole
    let shape: S
    let showBorder: Bool

    public func body(content: Content) -> some View {
        let strongBorder = reduceTransparency || contrast == .increased
        content
            .background {
                SoteriaMaterialSurface(role: role)
                    .clipShape(shape)
            }
            .overlay {
                if showBorder {
                    shape.strokeBorder(
                        strongBorder ? SoteriaTheme.borderStrong : SoteriaTheme.hairline,
                        lineWidth: contrast == .increased ? 1.0 : (reduceTransparency ? 0.9 : 0.8)
                    )
                    .allowsHitTesting(false)
                }
            }
    }
}

// MARK: - Elevation & Hover Modifiers

public struct SoftElevationModifier: ViewModifier {
    @Environment(\.colorScheme) private var colorScheme
    let radius: CGFloat
    let shadowRadius: CGFloat
    let yOffset: CGFloat

    public func body(content: Content) -> some View {
        let isDark = colorScheme == .dark
        content
            .clipShape(RoundedRectangle(cornerRadius: radius, style: .continuous))
            .overlay(alignment: .top) {
                RoundedRectangle(cornerRadius: radius, style: .continuous)
                    .strokeBorder(
                        LinearGradient(
                            colors: [SoteriaTheme.innerHighlight, Color.clear],
                            startPoint: .top,
                            endPoint: .center
                        ),
                        lineWidth: 0.75
                    )
                    .allowsHitTesting(false)
            }
            .shadow(color: SoteriaTheme.ambientShadowColor(isDark: isDark), radius: shadowRadius, x: 0, y: yOffset)
            .shadow(color: SoteriaTheme.crispShadowColor(isDark: isDark), radius: 2.5, x: 0, y: 1)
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

    func soteriaContrastHairline<S: InsettableShape>(
        in shape: S,
        strong: Bool = false,
        lineWidth: CGFloat? = nil
    ) -> some View {
        modifier(SoteriaContrastHairline(shape: shape, strong: strong, lineWidth: lineWidth))
    }

    func soteriaMaterialSurface<S: InsettableShape>(
        role: SoteriaMaterialRole,
        in shape: S,
        showBorder: Bool = true
    ) -> some View {
        modifier(SoteriaMaterialBackgroundModifier(role: role, shape: shape, showBorder: showBorder))
    }
}

public struct HoverPillModifier: ViewModifier {
    let cornerRadius: CGFloat
    let active: Bool
    @State private var hovering = false

    public func body(content: Content) -> some View {
        content
            .background(
                active
                    ? SoteriaTheme.accentSoft
                    : (hovering ? SoteriaTheme.surfaceHover : Color.clear),
                in: RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
            )
            .contentShape(RoundedRectangle(cornerRadius: cornerRadius, style: .continuous))
            .onHover { hovering = $0 }
            .animation(SoteriaTheme.motionTactile, value: hovering)
    }
}

// MARK: - Button Styles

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
                            ? (filled ? SoteriaTheme.selectedWash : SoteriaTheme.surfaceHover)
                            : (filled ? SoteriaTheme.surface : Color.clear)),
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
                    configuration.isPressed ? SoteriaTheme.selectedWash : (hovering ? SoteriaTheme.surfaceHover : SoteriaTheme.surface),
                    in: RoundedRectangle(cornerRadius: 8, style: .continuous)
                )
                .overlay(
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .strokeBorder(SoteriaTheme.hairline, lineWidth: 1)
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
            .foregroundStyle(isEnabled ? SoteriaTheme.onAccent : SoteriaTheme.textTertiary)
            .padding(.horizontal, 12)
            .padding(.vertical, 5.5)
            .background(
                isEnabled ? SoteriaTheme.accent.opacity(configuration.isPressed ? 0.85 : 1.0) : SoteriaTheme.surfaceHover,
                in: RoundedRectangle(cornerRadius: 8, style: .continuous)
            )
            .scaleEffect(configuration.isPressed ? 0.97 : 1.0)
            .animation(SoteriaTheme.motionTactile, value: configuration.isPressed)
    }
}
