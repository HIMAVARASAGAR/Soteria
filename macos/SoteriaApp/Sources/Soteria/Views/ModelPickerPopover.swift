import AppKit
import SwiftUI

// MARK: - SoteriaTheme-Aligned Mineral Teal Ramp & Live 60fps X-High Energy Field

enum EffortColorRamp {
    static func normalizedFraction(for effort: String, in efforts: [String]) -> Double {
        guard !efforts.isEmpty else { return 0.0 }
        if AppState.isOffEffort(effort) {
            return 0.0
        }
        let idx = efforts.firstIndex(where: { $0.caseInsensitiveCompare(effort) == .orderedSame })
            ?? (efforts.count / 2)
        if efforts.count == 1 {
            return 1.0
        }
        return Double(idx) / Double(efforts.count - 1)
    }

    /// Soft Tactile Ceramic / Warm Basalt mineral-teal ramp (zero neon blues or purples).
    /// Progresses from calm mineral sage -> Soteria botanical teal (`#0F6B60` / `#3EC1B2`) -> deep forest jade.
    static func rgbComponents(
        at fraction: Double,
        isOff: Bool,
        isDark: Bool = false
    ) -> (r: Double, g: Double, b: Double) {
        if isOff {
            // Exact SoteriaTheme.textTertiary (#68665E Daylight Ceramic / #8C8980 Warm Basalt)
            return isDark ? (0.549, 0.537, 0.502) : (0.408, 0.400, 0.369)
        }
        let t = min(max(fraction, 0.0), 1.0)
        if isDark {
            // Warm Basalt adaptive stops:
            // 0.0 -> Celadon Sage  (#5AA69B: 0.353, 0.651, 0.608)
            // 0.5 -> Basalt Teal   (#3EC1B2: 0.243, 0.757, 0.698) [SoteriaTheme.teal]
            // 1.0 -> Luminous Jade (#52DEC9: 0.322, 0.871, 0.788)
            if t <= 0.5 {
                let u = t / 0.5
                return (
                    0.353 + (0.243 - 0.353) * u,
                    0.651 + (0.757 - 0.651) * u,
                    0.608 + (0.698 - 0.608) * u
                )
            } else {
                let u = (t - 0.5) / 0.5
                return (
                    0.243 + (0.322 - 0.243) * u,
                    0.757 + (0.871 - 0.757) * u,
                    0.698 + (0.788 - 0.698) * u
                )
            }
        } else {
            // Daylight Ceramic adaptive stops:
            // 0.0 -> Mineral Sage   (#2B7A6E: 0.169, 0.478, 0.431)
            // 0.5 -> Botanical Teal (#0F6B60: 0.059, 0.420, 0.376) [SoteriaTheme.teal]
            // 1.0 -> Deep Jade      (#085248: 0.031, 0.322, 0.282)
            if t <= 0.5 {
                let u = t / 0.5
                return (
                    0.169 + (0.059 - 0.169) * u,
                    0.478 + (0.420 - 0.478) * u,
                    0.431 + (0.376 - 0.431) * u
                )
            } else {
                let u = (t - 0.5) / 0.5
                return (
                    0.059 + (0.031 - 0.059) * u,
                    0.420 + (0.322 - 0.420) * u,
                    0.376 + (0.282 - 0.376) * u
                )
            }
        }
    }

    private static func hexRGB(_ hex: UInt32) -> (r: Double, g: Double, b: Double) {
        (
            r: Double((hex >> 16) & 0xFF) / 255.0,
            g: Double((hex >> 8) & 0xFF) / 255.0,
            b: Double(hex & 0xFF) / 255.0
        )
    }

    private static func mix(
        _ a: (r: Double, g: Double, b: Double),
        _ b: (r: Double, g: Double, b: Double),
        t: Double
    ) -> (r: Double, g: Double, b: Double) {
        let k = min(max(t, 0.0), 1.0)
        return (
            r: a.r + (b.r - a.r) * k,
            g: a.g + (b.g - a.g) * k,
            b: a.b + (b.b - a.b) * k
        )
    }

    static func themeAccentRGB(at fraction: Double, isDark: Bool) -> (r: Double, g: Double, b: Double) {
        let palette = SoteriaTheme.activePreset.palette(isDark: isDark)
        let accent = hexRGB(palette.accentHex)
        let secondary = hexRGB(palette.secondarySeriesHex)
        let muted = mix(hexRGB(palette.textTertiaryHex), accent, t: isDark ? 0.58 : 0.62)
        let peak = isDark
            ? mix(accent, (1.0, 1.0, 1.0), t: 0.22)
            : mix(accent, (0.0, 0.0, 0.0), t: 0.16)
        let harmonizedPeak = (SoteriaTheme.activePreset == .warmPaper)
            ? peak
            : mix(peak, secondary, t: 0.28)
        let t = min(max(fraction, 0.0), 1.0)
        return t <= 0.5
            ? mix(muted, accent, t: t / 0.5)
            : mix(accent, harmonizedPeak, t: (t - 0.5) / 0.5)
    }

    static func labelColor(fraction: Double, isOff: Bool) -> Color {
        if isOff {
            return SoteriaTheme.textTertiary
        }
        return Color(nsColor: NSColor(name: nil) { appearance in
            let isDark = appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
            let c = themeAccentRGB(at: fraction, isDark: isDark)
            return NSColor(srgbRed: c.r, green: c.g, blue: c.b, alpha: 1.0)
        })
    }

    static func solidFillGradient(fraction: Double, isOff: Bool) -> LinearGradient {
        if isOff {
            return LinearGradient(
                colors: [SoteriaTheme.chipFill, SoteriaTheme.chipFill],
                startPoint: .leading,
                endPoint: .trailing
            )
        }
        let clamped = min(max(fraction, 0.08), 1.0)
        let leading = Color(nsColor: NSColor(name: nil) { appearance in
            let isDark = appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
            let c = themeAccentRGB(at: max(0.0, clamped * 0.22), isDark: isDark)
            return NSColor(srgbRed: c.r, green: c.g, blue: c.b, alpha: 1.0)
        })
        let trailing = Color(nsColor: NSColor(name: nil) { appearance in
            let isDark = appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
            let c = themeAccentRGB(at: clamped, isDark: isDark)
            return NSColor(srgbRed: c.r, green: c.g, blue: c.b, alpha: 1.0)
        })
        return LinearGradient(
            colors: [leading, trailing],
            startPoint: .leading,
            endPoint: .trailing
        )
    }
}

/// Live 60fps Codex dot-matrix halftone + streaming stardust particle field
/// active on High / X-High / Max tiers inside the chunky 26 pt capsule bar.
enum DotMatrixHalftone {
    static let rowCount: Int = 4
    static let columnPitch: CGFloat = 4.6
    static let dotSize: CGFloat = 2.15

    /// Continuous animation intensity (`0.0` on Off/Low/Medium -> `~0.52` on High -> `1.0` on X-High/Max).
    static func intensity(for normalizedFraction: Double, isOff: Bool, isMaxTier: Bool) -> Double {
        guard !isOff else { return 0.0 }
        if isMaxTier {
            return 1.0
        }
        guard normalizedFraction > 0.52 else { return 0.0 }
        return min(1.0, (normalizedFraction - 0.52) / 0.45)
    }

    static func activeColumnCount(fillWidth: CGFloat, intensity: Double) -> Int {
        guard intensity > 0.01, fillWidth > 18 else { return 0 }
        let usableWidth = max(0, fillWidth - 16)
        return max(1, Int(floor(usableWidth / columnPitch)))
    }

    /// Time-animated per-cell luminance (`0...1`): combines a rightward-cascading energy wave
    /// toward the thumb with per-cell harmonic twinkling so X-High visibly flows at 60fps.
    static func cellAlpha(
        columnIndex: Int,
        totalColumns: Int,
        rowIndex: Int,
        now: TimeInterval,
        intensity: Double
    ) -> Double {
        guard totalColumns > 0, intensity > 0.01 else { return 0.0 }
        let xNorm = Double(columnIndex + 1) / Double(max(1, totalColumns))
        guard xNorm > 0.14 else { return 0.0 }
        let progress = (xNorm - 0.14) / 0.86
        let spatialRamp = pow(progress, 1.12)

        // Deterministic per-cell frequency & phase so neighboring pixels twinkle organically
        let seed = (columnIndex &* 97) ^ (rowIndex &* 193) ^ ((columnIndex &+ rowIndex) &* 41)
        let cellPhase = Double(seed & 0xFF) / 255.0 * (.pi * 2.0)
        let cellFreq = 2.8 + Double((seed >> 4) & 0x1F) / 31.0 * 3.4

        // 1. Rightward-cascading wavefront flowing toward the thumb (~1.6 cycles/sec)
        let cascade = 0.5 + 0.5 * sin(Double(columnIndex) * 0.44 - now * 6.4 + Double(rowIndex) * 0.72)
        // 2. Per-cell temporal sparkle oscillator
        let twinkle = 0.5 + 0.5 * sin(now * cellFreq + cellPhase)
        let pulse = 0.56 * cascade + 0.44 * twinkle

        // Dynamic threshold: sparse twinkling pixels on the left, dense cascading waves near the thumb
        let gate = max(0.06, 0.74 - progress * (0.48 + 0.24 * intensity))
        guard pulse > gate * 0.58 else { return 0.0 }

        let normalizedPulse = min(1.0, (pulse - gate * 0.42) / max(0.18, 1.0 - gate * 0.42))
        let centerBoost = (rowIndex == 1 || rowIndex == 2) ? 1.0 : 0.86
        return min(0.96, (0.22 + 0.78 * spatialRamp) * normalizedPulse * intensity * centerBoost)
    }

    /// Computes continuous leftward-streaming stardust particle coordinates inside the capsule fill.
    static func moteState(
        index: Int,
        count: Int,
        fillWidth: CGFloat,
        trackHeight: CGFloat,
        now: TimeInterval,
        intensity: Double
    ) -> (x: CGFloat, y: CGFloat, radius: CGFloat, alpha: Double)? {
        guard count > 0, fillWidth > 32, intensity > 0.05 else { return nil }
        let seed = (index &* 137) &+ 29
        let phase = Double(seed % 97) / 97.0
        let speed = 34.0 + Double((seed >> 2) % 29) + 22.0 * intensity // 34..85 pt/sec leftward drift
        let span = max(16.0, Double(fillWidth) - 24.0)

        let traveled = (now * speed + phase * span).truncatingRemainder(dividingBy: span)
        let rightSpawn = Double(fillWidth) - 13.0
        let x = CGFloat(rightSpawn - traveled)
        let lifeFrac = traveled / span // 0 at thumb spawn -> 1 at left fade-out

        let yBase = 0.24 + 0.52 * (Double((seed * 53) % 101) / 101.0)
        let wobble = sin(now * (2.6 + phase * 2.0) + Double(index) * 1.7) * 2.4
        let y = min(max(4.5, CGFloat(yBase) * trackHeight + CGFloat(wobble)), trackHeight - 4.5)

        let fadeIn = min(1.0, lifeFrac / 0.14)
        let fadeOut = pow(max(0.0, 1.0 - lifeFrac), 0.75)
        let alpha = min(0.92, fadeIn * fadeOut * (0.45 + 0.55 * intensity))
        guard alpha > 0.04 else { return nil }

        let radius = CGFloat(1.05 + Double(seed % 5) * 0.24)
        return (x, y, radius, alpha)
    }
}

// MARK: - Compact Codex Effort Card + Two-Level Searchable Model Popover

struct ModelPickerPopover: View {
    @EnvironmentObject var state: AppState
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var showingModelSelector: Bool = false
    @State private var selectedProfileID: String?
    @State private var navigatingForward: Bool = true
    @State private var modelQuery: String = ""
    @FocusState private var searchFocused: Bool

    private var hasEfforts: Bool {
        !state.activeSupportedEfforts.isEmpty
    }

    private var isShowingEffortCard: Bool {
        !showingModelSelector
    }

    private var orderedGroups: [ModelCatalogGroup] {
        state.modelGroups.sorted { lhs, rhs in
            if lhs.isActiveProfile != rhs.isActiveProfile {
                return lhs.isActiveProfile
            }
            return lhs.name.localizedCaseInsensitiveCompare(rhs.name) == .orderedAscending
        }
    }

    private var selectedGroup: ModelCatalogGroup? {
        guard let id = selectedProfileID else { return nil }
        return state.modelGroups.first(where: { $0.profileID == id })
    }

    private func filteredModels(in group: ModelCatalogGroup) -> [ModelCatalogItem] {
        let q = modelQuery.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !q.isEmpty else { return group.models }
        return group.models.filter {
            $0.id.lowercased().contains(q) || $0.label.lowercased().contains(q)
        }
    }

    private var levelTransition: AnyTransition {
        if navigatingForward {
            return .asymmetric(
                insertion: .move(edge: .trailing).combined(with: .opacity),
                removal: .move(edge: .leading).combined(with: .opacity)
            )
        } else {
            return .asymmetric(
                insertion: .move(edge: .leading).combined(with: .opacity),
                removal: .move(edge: .trailing).combined(with: .opacity)
            )
        }
    }

    var body: some View {
        ZStack(alignment: .bottomTrailing) {
            if isShowingEffortCard {
                compactEffortCard
                    .frame(width: 292, height: 118)
                    .transition(.opacity.combined(with: .scale(scale: 0.97, anchor: .bottomTrailing)))
            } else {
                modelSelectorCard
                    .frame(width: 332, height: 324)
                    .transition(.opacity.combined(with: .scale(scale: 0.97, anchor: .bottomTrailing)))
            }
        }
        .frame(width: isShowingEffortCard ? 292 : 332, height: isShowingEffortCard ? 118 : 324)
        .soteriaMaterialSurface(
            role: .popover,
            in: RoundedRectangle(cornerRadius: 18, style: .continuous),
            showBorder: true
        )
        .clipShape(RoundedRectangle(cornerRadius: 18, style: .continuous))
        .shadow(color: Color.black.opacity(colorScheme == .dark ? 0.36 : 0.12), radius: 22, x: 0, y: 8)
        .shadow(color: Color.black.opacity(colorScheme == .dark ? 0.20 : 0.05), radius: 3, x: 0, y: 1)
        .animation(SoteriaMotion.resolve(SoteriaMotion.smooth, reduceMotion: reduceMotion), value: isShowingEffortCard)
        .onAppear {
            showingModelSelector = false
            if orderedGroups.count == 1 {
                selectedProfileID = orderedGroups.first?.profileID
            }
            if state.shouldAutoRefreshModels() && !state.isRefreshingModels {
                Task { await state.refreshModelCatalog(live: true) }
            }
        }
    }

    // MARK: Compact Short & Wide Effort Card (Codex Reference Layout)

    private var compactEffortCard: some View {
        CodexEffortSlider(
            efforts: state.activeSupportedEfforts,
            activeEffort: state.activeEffort,
            modelLabel: state.activeModelLabel,
            isRefreshingModels: state.isRefreshingModels,
            onOpenModelSelector: {
                navigatingForward = true
                // Open directly on active provider's models if only 1 provider, else provider list
                selectedProfileID = (orderedGroups.count == 1) ? orderedGroups.first?.profileID : nil
                withAnimation(SoteriaMotion.resolve(SoteriaMotion.smooth, reduceMotion: reduceMotion)) {
                    showingModelSelector = true
                }
            },
            onRefreshModels: {
                Task { await state.refreshModelCatalog(live: true) }
            },
            onCommit: { committedEffort in
                Task { await state.setReasoningEffort(committedEffort) }
            }
        )
        .padding(.horizontal, 14)
        .padding(.top, 11)
        .padding(.bottom, 13)
    }

    // MARK: Compact Two-Level Model Selector Card

    private var modelSelectorCard: some View {
        VStack(alignment: .leading, spacing: 0) {
            ZStack {
                if let group = selectedGroup {
                    levelTwoModelList(for: group)
                        .id("level2-\(group.profileID)")
                        .transition(levelTransition)
                } else {
                    levelOneProviderList
                        .id("level1-providers")
                        .transition(levelTransition)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .clipped()

            Rectangle()
                .fill(SoteriaTheme.hairlineBorder)
                .frame(height: 1)

            HStack(spacing: 8) {
                Button {
                    Task { await state.refreshModelCatalog(live: true) }
                } label: {
                    HStack(spacing: 5) {
                        if state.isRefreshingModels {
                            ProgressView()
                                .controlSize(.mini)
                        } else {
                            Image(systemName: "arrow.clockwise")
                                .font(.system(size: 10.5, weight: .medium))
                        }
                        Text(state.isRefreshingModels ? "Syncing…" : "Refresh")
                            .font(.system(size: 11, weight: .medium))
                    }
                    .foregroundStyle(SoteriaTheme.textSecondary)
                    .padding(.horizontal, 8)
                    .padding(.vertical, 4)
                    .background(SoteriaTheme.chipFill.opacity(0.65), in: RoundedRectangle(cornerRadius: 7, style: .continuous))
                }
                .buttonStyle(.plain)
                .disabled(state.isRefreshingModels)

                Spacer()

                Button {
                    state.dismissComposerPopovers()
                    state.openSettings(tab: .accounts)
                } label: {
                    Text("Manage providers…")
                        .font(.system(size: 11, weight: .medium))
                        .foregroundStyle(SoteriaTheme.teal)
                        .padding(.horizontal, 7)
                        .padding(.vertical, 4)
                }
                .buttonStyle(.plain)
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 6.5)
            .background(SoteriaTheme.canvas)
        }
    }

    // MARK: Level 1 — Provider List

    private var levelOneProviderList: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 7) {
                Button {
                    navigatingForward = false
                    withAnimation(SoteriaMotion.resolve(SoteriaMotion.smooth, reduceMotion: reduceMotion)) {
                        showingModelSelector = false
                    }
                } label: {
                    HStack(spacing: 3) {
                        Image(systemName: "chevron.left")
                            .font(.system(size: 10.5, weight: .semibold))
                        Text("Effort")
                            .font(.system(size: 11.5, weight: .medium))
                    }
                    .foregroundStyle(SoteriaTheme.textSecondary)
                    .padding(.horizontal, 7)
                    .padding(.vertical, 3.5)
                    .background(SoteriaTheme.hoverWash, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
                }
                .buttonStyle(.plain)

                Text("Select model")
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(SoteriaTheme.textSecondary)

                Spacer()

                Text("\(orderedGroups.count) providers")
                    .font(.system(size: 10.5, weight: .medium))
                    .foregroundStyle(SoteriaTheme.textTertiary)
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 9)

            Rectangle()
                .fill(SoteriaTheme.hairlineBorder.opacity(0.8))
                .frame(height: 1)

            ScrollView(.vertical, showsIndicators: true) {
                VStack(alignment: .leading, spacing: 3) {
                    if orderedGroups.isEmpty {
                        VStack(alignment: .leading, spacing: 6) {
                            Text("No saved providers")
                                .font(.system(size: 12.5, weight: .semibold))
                                .foregroundStyle(SoteriaTheme.textPrimary)
                            Text("Add an API provider in Settings to browse and switch models.")
                                .font(.system(size: 11.5))
                                .foregroundStyle(SoteriaTheme.textSecondary)
                        }
                        .padding(14)
                    } else {
                        ForEach(orderedGroups) { group in
                            ProviderLevelRow(group: group, isSyncing: state.isRefreshingModels) {
                                navigatingForward = true
                                modelQuery = ""
                                withAnimation(SoteriaMotion.resolve(SoteriaMotion.smooth, reduceMotion: reduceMotion)) {
                                    selectedProfileID = group.profileID
                                }
                            }
                        }
                    }
                }
                .padding(.horizontal, 8)
                .padding(.vertical, 7)
            }
        }
    }

    // MARK: Level 2 — Model List + Search

    private func levelTwoModelList(for group: ModelCatalogGroup) -> some View {
        let models = filteredModels(in: group)
        return VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 7) {
                if orderedGroups.count > 1 {
                    Button {
                        navigatingForward = false
                        searchFocused = false
                        withAnimation(SoteriaMotion.resolve(SoteriaMotion.smooth, reduceMotion: reduceMotion)) {
                            selectedProfileID = nil
                        }
                    } label: {
                        HStack(spacing: 3) {
                            Image(systemName: "chevron.left")
                                .font(.system(size: 10.5, weight: .semibold))
                            Text("Providers")
                                .font(.system(size: 11.5, weight: .medium))
                        }
                        .foregroundStyle(SoteriaTheme.textSecondary)
                        .padding(.horizontal, 7)
                        .padding(.vertical, 3.5)
                        .background(SoteriaTheme.hoverWash, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
                    }
                    .buttonStyle(.plain)
                } else {
                    Button {
                        navigatingForward = false
                        searchFocused = false
                        withAnimation(SoteriaMotion.resolve(SoteriaMotion.smooth, reduceMotion: reduceMotion)) {
                            showingModelSelector = false
                        }
                    } label: {
                        HStack(spacing: 3) {
                            Image(systemName: "chevron.left")
                                .font(.system(size: 10.5, weight: .semibold))
                            Text("Back")
                                .font(.system(size: 11.5, weight: .medium))
                        }
                        .foregroundStyle(SoteriaTheme.textSecondary)
                        .padding(.horizontal, 7)
                        .padding(.vertical, 3.5)
                        .background(SoteriaTheme.hoverWash, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
                    }
                    .buttonStyle(.plain)
                }

                Spacer(minLength: 4)

                HStack(spacing: 5) {
                    ProviderLogoView(
                        identifier: "\(group.provider) \(group.name) \(group.endpoint)",
                        size: 11.5,
                        tint: SoteriaTheme.textSecondary
                    )
                    Text(group.name)
                        .font(.system(size: 11.5, weight: .semibold))
                        .foregroundStyle(SoteriaTheme.textPrimary)
                        .lineLimit(1)
                    if group.liveLoaded {
                        Text("· \(group.models.count)")
                            .font(.system(size: 10, weight: .medium, design: .monospaced))
                            .foregroundStyle(SoteriaTheme.teal)
                    }
                }
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 7.5)

            if group.models.count > 5 || !modelQuery.isEmpty {
                HStack(spacing: 6) {
                    Image(systemName: "magnifyingglass")
                        .font(.system(size: 11.5))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                    TextField("Search \(group.name) models…", text: $modelQuery)
                        .textFieldStyle(.plain)
                        .font(.system(size: 12))
                        .foregroundStyle(SoteriaTheme.textPrimary)
                        .focused($searchFocused)
                    if !modelQuery.isEmpty {
                        Button {
                            modelQuery = ""
                        } label: {
                            Image(systemName: "xmark.circle.fill")
                                .font(.system(size: 11))
                                .foregroundStyle(SoteriaTheme.textTertiary)
                        }
                        .buttonStyle(.plain)
                    }
                }
                .padding(.horizontal, 9)
                .padding(.vertical, 6)
                .background(SoteriaTheme.well, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
                )
                .padding(.horizontal, 10)
                .padding(.bottom, 7)
            }

            Rectangle()
                .fill(SoteriaTheme.hairlineBorder.opacity(0.8))
                .frame(height: 1)

            if let err = group.error, !err.isEmpty {
                Text(err)
                    .font(.system(size: 10.5))
                    .foregroundStyle(SoteriaTheme.vermilion)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, 12)
                    .padding(.top, 5)
            }

            ScrollView(.vertical, showsIndicators: true) {
                VStack(alignment: .leading, spacing: 2) {
                    if models.isEmpty {
                        Text(modelQuery.isEmpty ? "No models available" : "No models match \"\(modelQuery)\"")
                            .font(.system(size: 11.5))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                            .padding(12)
                    } else {
                        ForEach(models) { model in
                            ModelOptionRow(
                                model: model,
                                isSelected: group.isActiveProfile && model.active
                            ) {
                                // Switch model without closing popover, update effort state,
                                // and glide back to the compact Effort Card (active or greyed-out Default).
                                SoteriaHaptics.levelChange()
                                Task {
                                    await state.selectModelFromPicker(profileID: group.profileID, model: model)
                                    withAnimation(SoteriaMotion.resolve(SoteriaMotion.smooth, reduceMotion: reduceMotion)) {
                                        showingModelSelector = false
                                    }
                                }
                            }
                        }
                    }
                }
                .padding(.horizontal, 7)
                .padding(.vertical, 6)
            }
            .onAppear {
                if group.models.count > 5 {
                    searchFocused = true
                }
            }
        }
    }
}

// MARK: - Codex Compact Effort Slider (Short & Wide Card + Live 60fps X-High Animation)

struct CodexEffortSlider: View {
    let efforts: [String]
    let activeEffort: String
    var modelLabel: String = ""
    var isRefreshingModels: Bool = false
    var onOpenModelSelector: (() -> Void)? = nil
    var onRefreshModels: (() -> Void)? = nil
    let onCommit: (String) -> Void

    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var dragFraction: Double?
    @State private var previewIndex: Int
    @State private var showMaxTierWarning: Bool = false
    @State private var shimmerPhase: CGFloat = 1.35
    @State private var dwellTask: Task<Void, Never>?
    @State private var hoveringModelPill: Bool = false

    private let trackHeight: CGFloat = 26
    private let thumbDiameter: CGFloat = 22

    init(
        efforts: [String],
        activeEffort: String,
        modelLabel: String = "",
        isRefreshingModels: Bool = false,
        onOpenModelSelector: (() -> Void)? = nil,
        onRefreshModels: (() -> Void)? = nil,
        onCommit: @escaping (String) -> Void
    ) {
        self.efforts = efforts
        self.activeEffort = activeEffort
        self.modelLabel = modelLabel
        self.isRefreshingModels = isRefreshingModels
        self.onOpenModelSelector = onOpenModelSelector
        self.onRefreshModels = onRefreshModels
        self.onCommit = onCommit
        let initialIndex: Int
        if efforts.isEmpty {
            initialIndex = 0
        } else {
            initialIndex = efforts.firstIndex(where: { $0.caseInsensitiveCompare(activeEffort) == .orderedSame })
                ?? (efforts.count / 2)
        }
        self._previewIndex = State(initialValue: initialIndex)
    }

    private var isReasoningSupported: Bool {
        !efforts.isEmpty
    }

    private var resolvedActiveIndex: Int {
        guard !efforts.isEmpty else { return 0 }
        return efforts.firstIndex(where: { $0.caseInsensitiveCompare(activeEffort) == .orderedSame })
            ?? (efforts.count / 2)
    }

    private var currentEffort: String {
        guard !efforts.isEmpty else { return "default" }
        let clamped = min(max(0, previewIndex), efforts.count - 1)
        return efforts[clamped]
    }

    private var currentIsOff: Bool {
        !isReasoningSupported || AppState.isOffEffort(currentEffort)
    }

    private var isHighestActiveTier: Bool {
        isReasoningSupported
            && efforts.count > 1
            && previewIndex == efforts.count - 1
            && !currentIsOff
    }

    private var restingStopFraction: Double {
        guard isReasoningSupported else { return 0.0 }
        guard efforts.count > 1 else { return currentIsOff ? 0.0 : 1.0 }
        let clamped = min(max(0, previewIndex), efforts.count - 1)
        return Double(clamped) / Double(efforts.count - 1)
    }

    private var displayStopFraction: Double {
        if let dragFraction {
            return min(max(dragFraction, 0.0), 1.0)
        }
        return restingStopFraction
    }

    private var colorFraction: Double {
        currentIsOff ? 0.0 : displayStopFraction
    }

    private var animationIntensity: Double {
        DotMatrixHalftone.intensity(
            for: colorFraction,
            isOff: currentIsOff,
            isMaxTier: isHighestActiveTier && (dragFraction == nil || displayStopFraction > 0.80)
        )
    }

    static func tierIndex(for fraction: Double, count: Int) -> Int {
        guard count > 1 else { return 0 }
        let clamped = min(max(fraction, 0.0), 1.0)
        return min(count - 1, max(0, Int((clamped * Double(count - 1)).rounded())))
    }

    static func thumbCenterX(stopFraction: Double, trackWidth: CGFloat, thumbWidth: CGFloat = 22) -> CGFloat {
        let inset = thumbWidth * 0.5 + 2.0 // 2 pt concentric cushion inside the 26 pt capsule track
        let span = max(0.0, trackWidth - inset * 2.0)
        return inset + span * CGFloat(min(max(stopFraction, 0.0), 1.0))
    }

    private func evaluateMaxTierDwell(for index: Int) {
        dwellTask?.cancel()
        dwellTask = nil

        let isHighestTier = efforts.count > 1
            && index == efforts.count - 1
            && !AppState.isOffEffort(efforts[index])

        guard isHighestTier else {
            if showMaxTierWarning {
                withAnimation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion)) {
                    showMaxTierWarning = false
                }
            }
            return
        }

        // 120 ms dwell on highest tier -> temporarily show "Uses credits faster"
        // with a soft ceramic highlight sweeping right-to-left twice, then settle back.
        dwellTask = Task { @MainActor in
            try? await Task.sleep(nanoseconds: 120_000_000)
            guard !Task.isCancelled, previewIndex == efforts.count - 1 else { return }

            shimmerPhase = 1.35
            withAnimation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion)) {
                showMaxTierWarning = true
            }

            if !reduceMotion {
                for sweep in 0..<2 {
                    guard !Task.isCancelled else { return }
                    shimmerPhase = 1.35
                    withAnimation(SoteriaMotion.resolve(SoteriaMotion.smooth, reduceMotion: reduceMotion)) {
                        shimmerPhase = -0.35
                    }
                    try? await Task.sleep(nanoseconds: sweep == 0 ? 660_000_000 : 700_000_000)
                }
            } else {
                try? await Task.sleep(nanoseconds: 1_200_000_000)
            }

            guard !Task.isCancelled else { return }
            withAnimation(SoteriaMotion.resolve(SoteriaMotion.smooth, reduceMotion: reduceMotion)) {
                showMaxTierWarning = false
            }
        }
    }

    var body: some View {
        VStack(spacing: 11) {
            // Top Centered Header: Active Effort Tier + Clickable `<Model> ›` Pill (+ discreet refresh icon)
            ZStack(alignment: .topTrailing) {
                VStack(spacing: 2) {
                    ZStack {
                        if !isReasoningSupported {
                            HStack(spacing: 5) {
                                Text("Default")
                                    .font(.system(size: 14.5, weight: .semibold))
                                    .foregroundStyle(SoteriaTheme.textTertiary)
                                Text("· No reasoning")
                                    .font(.system(size: 11.5, weight: .medium))
                                    .foregroundStyle(SoteriaTheme.textTertiary.opacity(0.85))
                            }
                            .transition(.opacity)
                        } else if showMaxTierWarning {
                            maxTierShimmerWarningLabel
                                .transition(.opacity)
                        } else {
                            Text(AppState.formatEffortLabel(currentEffort))
                                .font(.system(size: 14.5, weight: .semibold))
                                .foregroundStyle(EffortColorRamp.labelColor(fraction: colorFraction, isOff: currentIsOff))
                                .contentTransition(.interpolate)
                                .transition(.opacity)
                        }
                    }
                    .frame(height: 19)

                    if let onOpenModelSelector {
                        Button(action: onOpenModelSelector) {
                            HStack(spacing: 3.5) {
                                Text(modelLabel.isEmpty ? "Select model" : modelLabel)
                                    .font(.system(size: 12.5, weight: .medium))
                                    .foregroundStyle(SoteriaTheme.textSecondary)
                                    .lineLimit(1)
                                    .truncationMode(.middle)
                                Image(systemName: "chevron.right")
                                    .font(.system(size: 9.5, weight: .semibold))
                                    .foregroundStyle(SoteriaTheme.textTertiary)
                            }
                            .padding(.horizontal, 9)
                            .padding(.vertical, 3)
                            .background(
                                hoveringModelPill ? SoteriaTheme.hoverWash : Color.clear,
                                in: RoundedRectangle(cornerRadius: 7, style: .continuous)
                            )
                        }
                        .buttonStyle(.plain)
                        .onHover { hoveringModelPill = $0 }
                    }
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 3)
                .background(
                    SoteriaTheme.well.opacity(hoveringModelPill ? 0.85 : 0.45),
                    in: RoundedRectangle(cornerRadius: 10, style: .continuous)
                )
                .frame(maxWidth: .infinity)

                if let onRefreshModels {
                    Button(action: onRefreshModels) {
                        Group {
                            if isRefreshingModels {
                                ProgressView()
                                    .controlSize(.mini)
                            } else {
                                Image(systemName: "arrow.clockwise")
                                    .font(.system(size: 11, weight: .medium))
                                    .foregroundStyle(SoteriaTheme.textTertiary)
                            }
                        }
                        .frame(width: 24, height: 24)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .disabled(isRefreshingModels)
                    .help("Refresh live models")
                }
            }

            // Bottom Short & Wide 26 pt Capsule Effort Bar
            GeometryReader { geo in
                let trackWidth = max(geo.size.width, 1)
                let centerX = Self.thumbCenterX(
                    stopFraction: displayStopFraction,
                    trackWidth: trackWidth,
                    thumbWidth: thumbDiameter
                )
                let showActiveFill = isReasoningSupported && !currentIsOff && (displayStopFraction > 0.01 || efforts.count == 1)
                let fillWidth = showActiveFill
                    ? min(trackWidth, max(trackHeight, centerX + thumbDiameter * 0.5 + 2.0))
                    : 0.0
                let animMix = animationIntensity
                let springAnim: Animation? = (dragFraction == nil)
                    ? SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion)
                    : nil

                ZStack(alignment: .leading) {
                    // 1. Recessed warm ceramic / basalt 26 pt capsule track (greyed out when non-reasoning)
                    Capsule(style: .continuous)
                        .fill(isReasoningSupported ? SoteriaTheme.well : SoteriaTheme.chipFill.opacity(0.55))
                        .overlay(
                            Capsule(style: .continuous)
                                .strokeBorder(
                                    SoteriaTheme.hairlineBorder.opacity(isReasoningSupported ? 1.0 : 0.65),
                                    lineWidth: 1
                                )
                        )
                        .frame(width: trackWidth, height: trackHeight)

                    // 2. Active mineral-teal capsule fill + Live 60fps cascading dot-matrix & stardust energy in High / X-High
                    if showActiveFill && fillWidth > 1 {
                        ZStack(alignment: .leading) {
                            EffortColorRamp.solidFillGradient(fraction: colorFraction, isOff: false)

                            if animMix > 0.02 {
                                TimelineView(.animation(paused: reduceMotion)) { timeline in
                                    let now = reduceMotion ? 0.0 : timeline.date.timeIntervalSinceReferenceDate
                                    animatedEnergyCanvas(now: now, intensity: animMix)
                                }
                                .allowsHitTesting(false)
                            }
                        }
                        .frame(width: fillWidth, height: trackHeight)
                        .clipShape(Capsule(style: .continuous))
                        .animation(springAnim, value: fillWidth)
                    }

                    // 3. Discrete tier detent dots along the capsule track
                    if isReasoningSupported && efforts.count > 1 {
                        ForEach(0..<efforts.count, id: \.self) { idx in
                            let stopFrac = Double(idx) / Double(efforts.count - 1)
                            let stopX = Self.thumbCenterX(
                                stopFraction: stopFrac,
                                trackWidth: trackWidth,
                                thumbWidth: thumbDiameter
                            )
                            let coveredByThumb = abs(stopX - centerX) < (thumbDiameter * 0.62)
                            if !coveredByThumb {
                                let isInsideFill = showActiveFill && stopX < fillWidth
                                Circle()
                                    .fill(
                                        isInsideFill
                                            ? Color.white.opacity(colorScheme == .dark ? 0.55 : 0.62)
                                            : SoteriaTheme.textTertiary.opacity(0.42)
                                    )
                                    .frame(width: 3.6, height: 3.6)
                                    .position(x: stopX, y: trackHeight * 0.5)
                                    .allowsHitTesting(false)
                            }
                        }
                    }

                    // 4. Concentric 22 pt tactile ceramic circular thumb (greyed out when non-reasoning; breathing teal halo on X-High / Max)
                    TimelineView(.animation(paused: reduceMotion || !isHighestActiveTier)) { timeline in
                        let pulse = (isHighestActiveTier && !reduceMotion)
                            ? (0.5 + 0.5 * sin(timeline.date.timeIntervalSinceReferenceDate * 3.2))
                            : 0.5
                        Circle()
                            .fill(
                                isReasoningSupported
                                    ? SoteriaTheme.elevated
                                    : SoteriaTheme.surfaceHover
                            )
                            .frame(width: thumbDiameter, height: thumbDiameter)
                            .overlay(
                                Circle()
                                    .strokeBorder(
                                        isHighestActiveTier
                                            ? SoteriaTheme.teal.opacity(0.75 + 0.25 * pulse)
                                            : Color.black.opacity(colorScheme == .dark ? 0.22 : 0.10),
                                        lineWidth: isHighestActiveTier ? 1.75 : 0.75
                                    )
                            )
                            .shadow(
                                color: isHighestActiveTier
                                    ? SoteriaTheme.teal.opacity((colorScheme == .dark ? 0.36 : 0.26) + 0.18 * pulse)
                                    : Color.black.opacity(isReasoningSupported ? 0.16 : 0.06),
                                radius: isHighestActiveTier ? (4.5 + 2.5 * pulse) : 2.2,
                                x: 0,
                                y: isHighestActiveTier ? 0 : 1
                            )
                    }
                    .opacity(isReasoningSupported ? 1.0 : 0.55)
                    .position(x: centerX, y: trackHeight * 0.5)
                    .animation(springAnim, value: centerX)
                    .allowsHitTesting(false)
                }
                .frame(width: trackWidth, height: trackHeight)
                .contentShape(Rectangle())
                .allowsHitTesting(isReasoningSupported)
                .gesture(
                    DragGesture(minimumDistance: 0)
                        .onChanged { value in
                            guard !efforts.isEmpty else { return }
                            let inset = thumbDiameter * 0.5 + 2.0
                            let usable = max(1.0, trackWidth - inset * 2.0)
                            let raw = min(max(Double((value.location.x - inset) / usable), 0.0), 1.0)
                            let wasIdle = (dragFraction == nil)
                            dragFraction = raw
                            let idx = Self.tierIndex(for: raw, count: efforts.count)
                            if idx != previewIndex {
                                SoteriaHaptics.levelChange()
                                previewIndex = idx
                                evaluateMaxTierDwell(for: idx)
                            } else if wasIdle && idx == efforts.count - 1 {
                                evaluateMaxTierDwell(for: idx)
                            }
                        }
                        .onEnded { value in
                            guard !efforts.isEmpty else { return }
                            let inset = thumbDiameter * 0.5 + 2.0
                            let usable = max(1.0, trackWidth - inset * 2.0)
                            let raw = min(max(Double((value.location.x - inset) / usable), 0.0), 1.0)
                            let idx = Self.tierIndex(for: raw, count: efforts.count)
                            if idx != previewIndex {
                                SoteriaHaptics.levelChange()
                                previewIndex = idx
                                evaluateMaxTierDwell(for: idx)
                            }
                            let committed = efforts[idx]
                            withAnimation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion)) {
                                dragFraction = nil
                            }
                            // Commit to Rust daemon ONLY on drag release
                            onCommit(committed)
                        }
                )
            }
            .frame(height: trackHeight)
        }
        .onChange(of: activeEffort) { _, _ in
            guard dragFraction == nil else { return }
            let nextIdx = resolvedActiveIndex
            if nextIdx != previewIndex {
                dwellTask?.cancel()
                showMaxTierWarning = false
                previewIndex = nextIdx
            }
        }
        .onChange(of: efforts) { _, _ in
            dragFraction = nil
            dwellTask?.cancel()
            showMaxTierWarning = false
            previewIndex = resolvedActiveIndex
        }
        .onDisappear {
            dwellTask?.cancel()
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel("Reasoning effort")
        .accessibilityValue(AppState.formatEffortLabel(currentEffort))
    }

    /// Multi-layered 60fps Canvas rendered inside the active 26 pt mineral-teal capsule:
    /// 1) Sweeping specular jade aurora sheen
    /// 2) 4-row cascading & twinkling Codex dot-matrix pixel wave
    /// 3) Continuous leftward-drifting warm ceramic & seafoam stardust motes
    @ViewBuilder
    private func animatedEnergyCanvas(now: TimeInterval, intensity: Double) -> some View {
        Canvas { context, size in
            let isDark = (colorScheme == .dark)
            let accentTint = EffortColorRamp.themeAccentRGB(at: 0.85, isDark: isDark)
            let sheenR = accentTint.r + (1.0 - accentTint.r) * (isDark ? 0.68 : 0.62)
            let sheenG = accentTint.g + (1.0 - accentTint.g) * (isDark ? 0.68 : 0.62)
            let sheenB = accentTint.b + (1.0 - accentTint.b) * (isDark ? 0.68 : 0.62)

            // Layer 1: Sweeping soft specular highlight band gliding rightward toward the thumb
            let sweepCycle = (now * 0.48).truncatingRemainder(dividingBy: 1.45) - 0.22
            let bandCenter = size.width * CGFloat(sweepCycle)
            let bandHalfWidth = max(36.0, size.width * 0.26)
            let bandRect = CGRect(
                x: bandCenter - bandHalfWidth,
                y: 0,
                width: bandHalfWidth * 2.0,
                height: size.height
            )
            let sheenPeak = Color(
                .sRGB,
                red: sheenR,
                green: sheenG,
                blue: sheenB,
                opacity: (isDark ? 0.22 : 0.24) * intensity
            )
            context.fill(
                Path(bandRect),
                with: .linearGradient(
                    Gradient(colors: [.clear, sheenPeak, .clear]),
                    startPoint: CGPoint(x: bandRect.minX, y: size.height * 0.5),
                    endPoint: CGPoint(x: bandRect.maxX, y: size.height * 0.5)
                )
            )

            // Layer 2: 4-row live cascading dot-matrix cellular wave
            let cols = DotMatrixHalftone.activeColumnCount(fillWidth: size.width, intensity: intensity)
            if cols > 0 {
                let dot = DotMatrixHalftone.dotSize
                let rowSpacing: CGFloat = 4.3
                let totalGridH = CGFloat(DotMatrixHalftone.rowCount - 1) * rowSpacing
                let topRowCenterY = (size.height - totalGridH) * 0.5
                let rightAnchor = max(0, size.width - (thumbDiameter + 4.5))

                // Luminous accent-tinted micro-pixel highlight harmonized with active theme preset
                let pixelR = accentTint.r + (1.0 - accentTint.r) * (isDark ? 0.78 : 0.72)
                let pixelG = accentTint.g + (1.0 - accentTint.g) * (isDark ? 0.78 : 0.72)
                let pixelB = accentTint.b + (1.0 - accentTint.b) * (isDark ? 0.78 : 0.72)

                for col in 0..<cols {
                    let revIdx = cols - 1 - col
                    let x = rightAnchor - CGFloat(revIdx) * DotMatrixHalftone.columnPitch
                    if x < 7.0 { continue }

                    for row in 0..<DotMatrixHalftone.rowCount {
                        let alpha = DotMatrixHalftone.cellAlpha(
                            columnIndex: col,
                            totalColumns: cols,
                            rowIndex: row,
                            now: now,
                            intensity: intensity
                        )
                        guard alpha > 0.05 else { continue }
                        let cy = topRowCenterY + CGFloat(row) * rowSpacing
                        let rect = CGRect(x: x - dot * 0.5, y: cy - dot * 0.5, width: dot, height: dot)
                        let color = Color(.sRGB, red: pixelR, green: pixelG, blue: pixelB, opacity: alpha * 0.68)
                        context.fill(Path(roundedRect: rect, cornerRadius: 0.6), with: .color(color))
                    }
                }
            }

            // Layer 3: Continuous leftward-streaming luminous stardust motes
            let moteCount = max(6, Int((18.0 * intensity).rounded()))
            for i in 0..<moteCount {
                guard let mote = DotMatrixHalftone.moteState(
                    index: i,
                    count: moteCount,
                    fillWidth: size.width,
                    trackHeight: size.height,
                    now: now,
                    intensity: intensity
                ) else { continue }

                // Soft outer accent-tinted halo
                let glowRect = CGRect(
                    x: mote.x - mote.radius * 2.2,
                    y: mote.y - mote.radius * 2.2,
                    width: mote.radius * 4.4,
                    height: mote.radius * 4.4
                )
                context.fill(
                    Path(ellipseIn: glowRect),
                    with: .color(Color(.sRGB, red: sheenR, green: sheenG, blue: sheenB, opacity: mote.alpha * 0.28))
                )

                // Crisp warm-ceramic ivory core
                let coreRect = CGRect(
                    x: mote.x - mote.radius,
                    y: mote.y - mote.radius,
                    width: mote.radius * 2.0,
                    height: mote.radius * 2.0
                )
                context.fill(
                    Path(ellipseIn: coreRect),
                    with: .color(Color(.sRGB, red: 0.98, green: 0.98, blue: 0.96, opacity: mote.alpha))
                )
            }
        }
    }

    private var maxTierShimmerWarningLabel: some View {
        let warningText = Text("Uses credits faster")
            .font(.system(size: 12.5, weight: .semibold))

        return warningText
            .foregroundStyle(
                LinearGradient(
                    colors: [
                        SoteriaTheme.amber,
                        SoteriaTheme.teal,
                    ],
                    startPoint: .leading,
                    endPoint: .trailing
                )
            )
            .overlay {
                GeometryReader { geo in
                    let width = max(geo.size.width, 1)
                    let bandWidth = width * 0.56
                    LinearGradient(
                        stops: [
                            .init(color: .white.opacity(0.0), location: 0.0),
                            .init(color: .white.opacity(0.88), location: 0.5),
                            .init(color: .white.opacity(0.0), location: 1.0),
                        ],
                        startPoint: .leading,
                        endPoint: .trailing
                    )
                    .frame(width: bandWidth, height: geo.size.height)
                    .offset(x: shimmerPhase * width - bandWidth * 0.5)
                }
                .mask(warningText)
                .allowsHitTesting(false)
            }
    }
}

// MARK: - Provider & Model Rows

private struct ProviderLevelRow: View {
    let group: ModelCatalogGroup
    let isSyncing: Bool
    let action: () -> Void
    @State private var hovering = false

    var body: some View {
        Button(action: action) {
            HStack(spacing: 10) {
                ZStack {
                    RoundedRectangle(cornerRadius: 7, style: .continuous)
                        .fill(group.isActiveProfile ? SoteriaTheme.tealWash : SoteriaTheme.well)
                        .frame(width: 26, height: 26)
                    ProviderLogoView(
                        identifier: "\(group.provider) \(group.name) \(group.endpoint)",
                        size: 13.5,
                        tint: group.isActiveProfile ? SoteriaTheme.teal : SoteriaTheme.textPrimary
                    )
                }

                VStack(alignment: .leading, spacing: 1.5) {
                    HStack(spacing: 5) {
                        Text(group.name)
                            .font(.system(size: 12.5, weight: group.isActiveProfile ? .semibold : .medium))
                            .foregroundStyle(SoteriaTheme.textPrimary)
                            .lineLimit(1)
                        if group.isActiveProfile {
                            Circle()
                                .fill(SoteriaTheme.teal)
                                .frame(width: 5, height: 5)
                        }
                    }

                    Text(group.activeModel.isEmpty ? group.host : "\(group.activeModel) · \(group.host)")
                        .font(.system(size: 10.5))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                        .lineLimit(1)
                        .truncationMode(.middle)
                }

                Spacer(minLength: 6)

                Text(group.liveLoaded ? "\(group.models.count)" : (isSyncing ? "…" : "\(group.models.count)"))
                    .font(.system(size: 10, weight: .medium, design: .monospaced))
                    .foregroundStyle(group.liveLoaded ? SoteriaTheme.teal : SoteriaTheme.textTertiary)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(group.isActiveProfile ? SoteriaTheme.tealWash : SoteriaTheme.chipFill, in: Capsule())

                Image(systemName: "chevron.right")
                    .font(.system(size: 10, weight: .semibold))
                    .foregroundStyle(SoteriaTheme.textTertiary)
            }
            .padding(.horizontal, 9)
            .padding(.vertical, 7)
            .background(
                hovering
                    ? SoteriaTheme.hoverWash
                    : (group.isActiveProfile ? SoteriaTheme.tealWash.opacity(0.42) : Color.clear),
                in: RoundedRectangle(cornerRadius: 8, style: .continuous)
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hovering = $0 }
    }
}

private struct ModelOptionRow: View {
    let model: ModelCatalogItem
    let isSelected: Bool
    let action: () -> Void
    @State private var hovering = false

    private var showsSubtitle: Bool {
        model.id != model.label
    }

    var body: some View {
        Button(action: action) {
            HStack(spacing: 8) {
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 5) {
                        Text(model.label)
                            .font(.system(size: 12.5, weight: isSelected ? .semibold : .medium))
                            .foregroundStyle(SoteriaTheme.textPrimary)
                            .lineLimit(1)
                            .truncationMode(.tail)

                        if model.retired || model.unavailable {
                            Text(model.retired ? "Retired" : "Not in API")
                                .font(.system(size: 9.5, weight: .semibold))
                                .foregroundStyle(SoteriaTheme.vermilion)
                                .padding(.horizontal, 5)
                                .padding(.vertical, 1.5)
                                .background(SoteriaTheme.vermilionWash, in: Capsule())
                        }
                        if model.vision {
                            CapabilityChip("Vision")
                        }
                        if model.reasoning {
                            CapabilityChip("Reasoning")
                        }
                    }

                    if showsSubtitle {
                        Text(model.id)
                            .font(.system(size: 10.5, design: .monospaced))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                            .lineLimit(1)
                            .truncationMode(.middle)
                    }
                }

                Spacer(minLength: 6)

                if isSelected {
                    Image(systemName: "checkmark")
                        .font(.system(size: 11.5, weight: .semibold))
                        .foregroundStyle(SoteriaTheme.teal)
                }
            }
            .padding(.horizontal, 9)
            .padding(.vertical, 6.5)
            .background(
                isSelected ? SoteriaTheme.tealWash.opacity(0.75) : (hovering ? SoteriaTheme.hoverWash : Color.clear),
                in: RoundedRectangle(cornerRadius: 8, style: .continuous)
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hovering = $0 }
    }
}

private struct CapabilityChip: View {
    let label: String
    init(_ label: String) { self.label = label }

    var body: some View {
        Text(label)
            .font(.system(size: 9.5, weight: .medium))
            .foregroundStyle(SoteriaTheme.textSecondary)
            .padding(.horizontal, 5)
            .padding(.vertical, 1.5)
            .background(SoteriaTheme.chipFill, in: Capsule())
    }
}
