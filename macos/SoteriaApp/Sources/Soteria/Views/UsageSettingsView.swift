import SwiftUI

private enum UsageRange: String, CaseIterable, Identifiable {
    case all = "All time"
    case d90 = "90 days"
    case d30 = "30 days"

    var id: String { rawValue }
    var days: Int? {
        switch self {
        case .all: return nil
        case .d90: return 90
        case .d30: return 30
        }
    }
}

enum HeatmapMetric: String, CaseIterable, Identifiable {
    case tokens = "Tokens"
    case requests = "Requests"
    var id: String { rawValue }
}

private enum ModelSortMetric: String, CaseIterable, Identifiable {
    case total = "Total"
    case output = "Generated"
    case requests = "Requests"
    var id: String { rawValue }
}

struct UsageSettingsSection: View {
    @EnvironmentObject var state: AppState
    @State private var range: UsageRange = .all
    @State private var heatmapMetric: HeatmapMetric = .tokens
    @State private var modelSort: ModelSortMetric = .total

    private var stats: UsageSummaryModel? { state.usageSummary }

    private var sortedModels: [ModelUsageItem] {
        guard let models = stats?.byModel else { return [] }
        switch modelSort {
        case .total:
            return models.sorted { ($0.totalTokens, $0.outputTokens) > ($1.totalTokens, $1.outputTokens) }
        case .output:
            return models.sorted { ($0.outputTokens, $0.totalTokens) > ($1.outputTokens, $1.totalTokens) }
        case .requests:
            return models.sorted { ($0.requests, $0.totalTokens) > ($1.requests, $1.totalTokens) }
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            // Controls row
            HStack(spacing: 10) {
                Picker("", selection: $range) {
                    ForEach(UsageRange.allCases) { option in
                        Text(option.rawValue).tag(option)
                    }
                }
                .pickerStyle(.segmented)
                .frame(width: 228)
                .onChange(of: range) { _, next in
                    Task { await state.refreshUsage(days: next.days) }
                }

                Spacer()

                if state.isLoadingUsage {
                    ProgressView().controlSize(.mini)
                }

                Button {
                    Task { await state.refreshUsage(days: range.days) }
                } label: {
                    HStack(spacing: 5) {
                        Image(systemName: "arrow.clockwise")
                            .font(.system(size: 11, weight: .medium))
                        Text("Refresh")
                    }
                }
                .buttonStyle(SoteriaSecondaryButtonStyle())
                .disabled(state.isLoadingUsage)
            }

            if let stats {
                // Hero KPI Bento Strip (lifetime totals always stay visible)
                HStack(spacing: 10) {
                    UsageKpiCard(
                        title: "Lifetime tokens",
                        value: UsageSummaryModel.formatCompactTokens(stats.lifetimeTotalTokens),
                        detail: "\(UsageSummaryModel.formatCompactTokens(stats.lifetimeInputTokens)) in · \(UsageSummaryModel.formatCompactTokens(stats.lifetimeOutputTokens)) out"
                    )
                    UsageKpiCard(
                        title: "Generated",
                        value: UsageSummaryModel.formatCompactTokens(stats.lifetimeOutputTokens),
                        detail: stats.lifetimeTotalTokens > 0
                            ? String(format: "%.0f%% of lifetime tokens", (Double(stats.lifetimeOutputTokens) / Double(stats.lifetimeTotalTokens)) * 100)
                            : "No output yet"
                    )
                    UsageKpiCard(
                        title: "Cache hit rate",
                        value: stats.lifetimeCacheReadTokens > 0
                            ? String(format: "%.0f%%", stats.lifetimeCacheHitRate * 100)
                            : "—",
                        detail: stats.lifetimeCacheReadTokens > 0
                            ? "\(UsageSummaryModel.formatCompactTokens(stats.lifetimeCacheReadTokens)) cached reads"
                            : "No cached reads logged"
                    )
                    UsageKpiCard(
                        title: "Current streak",
                        value: stats.currentStreakDays > 0 ? "\(stats.currentStreakDays)d" : "0d",
                        detail: "Best \(stats.longestStreakDays)d · \(stats.lifetimeSessions) chats"
                    )
                }

                // GitHub-style Daily Usage Heatmap
                VStack(alignment: .leading, spacing: 8) {
                    HStack {
                        SettingsGroupTitle("Daily activity · past year")
                        Spacer()
                        Picker("", selection: $heatmapMetric) {
                            ForEach(HeatmapMetric.allCases) { m in
                                Text(m.rawValue).tag(m)
                            }
                        }
                        .pickerStyle(.segmented)
                        .frame(width: 152)
                    }

                    SettingsCard {
                        UsageHeatmapView(
                            daily: stats.daily,
                            metric: heatmapMetric,
                            activeDays: stats.activeDays,
                            peakDay: stats.peakDay,
                            firstActiveDate: stats.firstActiveDate
                        )
                        .padding(14)
                    }
                }

                // Usage by Model
                VStack(alignment: .leading, spacing: 8) {
                    HStack {
                        SettingsGroupTitle(range == .all ? "Usage by model · all time" : "Usage by model · \(range.rawValue)")
                        Spacer()
                        Picker("", selection: $modelSort) {
                            ForEach(ModelSortMetric.allCases) { s in
                                Text(s.rawValue).tag(s)
                            }
                        }
                        .pickerStyle(.segmented)
                        .frame(width: 210)
                    }

                    SettingsCard {
                        if sortedModels.isEmpty {
                            Text("No token usage recorded for this period yet.")
                                .font(.system(size: 12.5))
                                .foregroundStyle(SoteriaTheme.textSecondary)
                                .padding(14)
                                .frame(maxWidth: .infinity, alignment: .leading)
                        } else {
                            let maxMetric = max(1, sortedModels.map { metricValue(for: $0) }.max() ?? 1)
                            let rangeDenom = max(1, sortedModels.reduce(0) { $0 + metricValue(for: $1) })
                            VStack(spacing: 0) {
                                ForEach(Array(sortedModels.enumerated()), id: \.element.id) { idx, item in
                                    if idx > 0 { HairlineSeparator() }
                                    ModelUsageRowView(
                                        item: item,
                                        rank: idx + 1,
                                        metricRatio: Double(metricValue(for: item)) / Double(maxMetric),
                                        sharePct: (Double(metricValue(for: item)) / Double(rangeDenom)) * 100,
                                        highlightMetric: modelSort
                                    )
                                }
                            }
                        }
                    }
                }

                // Lower two-column insights: Provider share + Turns & Latency
                HStack(alignment: .top, spacing: 12) {
                    VStack(alignment: .leading, spacing: 8) {
                        SettingsGroupTitle("By provider")
                        SettingsCard {
                            if stats.byProvider.isEmpty {
                                Text("No provider data yet.")
                                    .font(.system(size: 12))
                                    .foregroundStyle(SoteriaTheme.textSecondary)
                                    .padding(14)
                            } else {
                                let topTotal = max(1, stats.byProvider.map(\.totalTokens).max() ?? 1)
                                VStack(spacing: 10) {
                                    ForEach(stats.byProvider) { p in
                                        VStack(alignment: .leading, spacing: 4) {
                                            HStack(spacing: 7) {
                                                ProviderLogoView(identifier: p.provider, size: 12, tint: SoteriaTheme.textSecondary)
                                                Text(displayProviderLabel(p.provider))
                                                    .font(.system(size: 12.5, weight: .medium))
                                                    .foregroundStyle(SoteriaTheme.textPrimary)
                                                    .lineLimit(1)
                                                Spacer()
                                                Text(UsageSummaryModel.formatCompactTokens(p.totalTokens))
                                                    .font(.system(size: 11.5, weight: .semibold, design: .monospaced))
                                                    .foregroundStyle(SoteriaTheme.textPrimary)
                                            }
                                            GeometryReader { geo in
                                                ZStack(alignment: .leading) {
                                                    Capsule().fill(SoteriaTheme.well)
                                                    Capsule()
                                                        .fill(SoteriaTheme.teal)
                                                        .frame(width: max(4, geo.size.width * CGFloat(p.totalTokens) / CGFloat(topTotal)))
                                                }
                                            }
                                            .frame(height: 5)
                                            Text("\(p.requests) responses · \(UsageSummaryModel.formatCompactTokens(p.outputTokens)) generated")
                                                .font(.system(size: 10.5))
                                                .foregroundStyle(SoteriaTheme.textTertiary)
                                        }
                                    }
                                }
                                .padding(14)
                            }
                        }
                    }
                    .frame(maxWidth: .infinity)

                    VStack(alignment: .leading, spacing: 8) {
                        SettingsGroupTitle("Turns & latency")
                        SettingsCard {
                            TurnsReliabilityCard(turns: stats.turns)
                                .padding(14)
                        }
                    }
                    .frame(maxWidth: .infinity)
                }

                // Top Projects
                if !stats.byProject.isEmpty {
                    VStack(alignment: .leading, spacing: 8) {
                        SettingsGroupTitle("Top projects")
                        SettingsCard {
                            let maxProj = max(1, stats.byProject.map(\.totalTokens).max() ?? 1)
                            VStack(spacing: 0) {
                                ForEach(Array(stats.byProject.prefix(8).enumerated()), id: \.element.id) { idx, proj in
                                    if idx > 0 { HairlineSeparator() }
                                    HStack(spacing: 10) {
                                        Image(systemName: proj.isStandalone ? "bubble.left.and.bubble.right" : "folder")
                                            .font(.system(size: 11.5))
                                            .foregroundStyle(SoteriaTheme.textSecondary)
                                            .frame(width: 16)
                                        VStack(alignment: .leading, spacing: 2) {
                                            Text(proj.name)
                                                .font(.system(size: 12.5, weight: .medium))
                                                .foregroundStyle(SoteriaTheme.textPrimary)
                                                .lineLimit(1)
                                            Text("\(proj.sessions) chat\(proj.sessions == 1 ? "" : "s") · \(proj.requests) responses")
                                                .font(.system(size: 10.5))
                                                .foregroundStyle(SoteriaTheme.textTertiary)
                                        }
                                        Spacer()
                                        ZStack(alignment: .leading) {
                                            Capsule().fill(SoteriaTheme.well)
                                            Capsule()
                                                .fill(SoteriaTheme.teal.opacity(0.75))
                                                .frame(width: max(4, 96 * CGFloat(proj.totalTokens) / CGFloat(maxProj)))
                                        }
                                        .frame(width: 96, height: 5)
                                        Text(UsageSummaryModel.formatCompactTokens(proj.totalTokens))
                                            .font(.system(size: 11.5, weight: .semibold, design: .monospaced))
                                            .foregroundStyle(SoteriaTheme.textPrimary)
                                            .frame(width: 62, alignment: .trailing)
                                    }
                                    .padding(.horizontal, 14)
                                    .padding(.vertical, 9)
                                }
                            }
                        }
                    }
                }

                Text("Local metrics from ~/.soteria/soteria.db · Lifetime totals sum provider-reported input and output tokens; cached reads are shown separately to avoid double-counting.")
                    .font(.system(size: 11))
                    .foregroundStyle(SoteriaTheme.textTertiary)
            } else if state.isLoadingUsage {
                SettingsCard {
                    HStack(spacing: 10) {
                        ProgressView().controlSize(.small)
                        Text("Loading usage metrics...")
                            .font(.system(size: 12.5))
                            .foregroundStyle(SoteriaTheme.textSecondary)
                    }
                    .padding(16)
                }
            } else {
                SettingsCard {
                    Text("No usage data loaded yet. Click Refresh to read local metrics from SQLite.")
                        .font(.system(size: 12.5))
                        .foregroundStyle(SoteriaTheme.textSecondary)
                        .padding(16)
                }
            }
        }
        .onAppear {
            Task { await state.refreshUsage(days: range.days) }
        }
    }

    private func metricValue(for item: ModelUsageItem) -> Int {
        switch modelSort {
        case .total: return item.totalTokens
        case .output: return item.outputTokens
        case .requests: return item.requests
        }
    }
}

private func displayProviderLabel(_ raw: String) -> String {
    if raw.isEmpty || raw.lowercased() == "unknown" { return "Legacy / unknown" }
    return raw
}

private struct UsageKpiCard: View {
    let title: String
    let value: String
    let detail: String

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(title)
                .font(.system(size: 11, weight: .medium))
                .foregroundStyle(SoteriaTheme.textTertiary)
                .lineLimit(1)
            Text(value)
                .font(.system(size: 20, weight: .semibold, design: .monospaced))
                .foregroundStyle(SoteriaTheme.textPrimary)
                .lineLimit(1)
                .minimumScaleFactor(0.8)
            Text(detail)
                .font(.system(size: 10.5))
                .foregroundStyle(SoteriaTheme.textSecondary)
                .lineLimit(1)
                .truncationMode(.tail)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 11)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(SoteriaTheme.floating, in: RoundedRectangle(cornerRadius: 11, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 11, style: .continuous)
                .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
        )
    }
}

struct UsageHeatmapView: View {
    let daily: [DailyUsageItem]
    let metric: HeatmapMetric
    let activeDays: Int
    let peakDay: DailyUsageItem?
    let firstActiveDate: String?

    @State private var hoveredCell: UsageSummaryModel.HeatmapCell?
    @State private var pinnedCell: UsageSummaryModel.HeatmapCell?

    private static let ramp: [Color] = [
        SoteriaTheme.well,
        Color(lightHex: 0xCCE8E3, darkHex: 0x163834),
        Color(lightHex: 0x84CFC3, darkHex: 0x1D5952),
        Color(lightHex: 0x35A495, darkHex: 0x26867A),
        Color(lightHex: 0x0F6B60, darkHex: 0x3EC1B2),
    ]

    private var activeCell: UsageSummaryModel.HeatmapCell? {
        hoveredCell ?? pinnedCell
    }

    init(
        daily: [DailyUsageItem],
        metric: HeatmapMetric = .tokens,
        activeDays: Int,
        peakDay: DailyUsageItem?,
        firstActiveDate: String?
    ) {
        self.daily = daily
        self.metric = metric
        self.activeDays = activeDays
        self.peakDay = peakDay
        self.firstActiveDate = firstActiveDate
    }

    var body: some View {
        let weeks = UsageSummaryModel.buildHeatmapWeeks(daily: daily)
        let values = daily.map { metric == .tokens ? $0.totalTokens : $0.requests }
        let thresholds = UsageSummaryModel.heatmapThresholds(for: values)
        let cellSize: CGFloat = 8
        let gap: CGFloat = 2

        VStack(alignment: .leading, spacing: 10) {
            // Grid with month labels and Mon/Wed/Fri rows
            HStack(alignment: .top, spacing: 4) {
                VStack(alignment: .trailing, spacing: gap) {
                    Text("").frame(height: 12)
                    ForEach(0..<7, id: \.self) { row in
                        Text(row == 1 ? "Mon" : (row == 3 ? "Wed" : (row == 5 ? "Fri" : "")))
                            .font(.system(size: 8.5))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                            .frame(width: 22, height: cellSize, alignment: .trailing)
                    }
                }

                HStack(alignment: .top, spacing: gap) {
                    ForEach(weeks) { week in
                        VStack(alignment: .leading, spacing: gap) {
                            Text(week.monthLabel ?? "")
                                .font(.system(size: 8.5))
                                .foregroundStyle(SoteriaTheme.textTertiary)
                                .lineLimit(1)
                                .fixedSize(horizontal: true, vertical: false)
                                .frame(width: cellSize, height: 12, alignment: .leading)

                            ForEach(week.days) { cell in
                                let raw = cell.usage.map { metric == .tokens ? $0.totalTokens : $0.requests } ?? 0
                                let level = UsageSummaryModel.heatmapIntensityLevel(value: raw, thresholds: thresholds)
                                let isSelected = activeCell?.dateKey == cell.dateKey

                                RoundedRectangle(cornerRadius: 2, style: .continuous)
                                    .fill(cell.isFuture ? Color.clear : Self.ramp[level])
                                    .frame(width: cellSize, height: cellSize)
                                    .overlay(
                                        RoundedRectangle(cornerRadius: 2, style: .continuous)
                                            .strokeBorder(
                                                isSelected ? SoteriaTheme.textPrimary : (cell.isFuture ? Color.clear : SoteriaTheme.hairlineBorder.opacity(0.65)),
                                                lineWidth: isSelected ? 1.1 : 0.5
                                            )
                                    )
                                    .onHover { inside in
                                        if inside && !cell.isFuture {
                                            hoveredCell = cell
                                        } else if !inside && hoveredCell?.dateKey == cell.dateKey {
                                            hoveredCell = nil
                                        }
                                    }
                                    .onTapGesture {
                                        guard !cell.isFuture else { return }
                                        pinnedCell = (pinnedCell?.dateKey == cell.dateKey) ? nil : cell
                                    }
                                    .accessibilityLabel(cellLabel(cell))
                            }
                        }
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)

            // Inspection & Legend strip
            HStack(spacing: 10) {
                if let cell = activeCell {
                    if let u = cell.usage {
                        Text("\(cell.displayDate) · \(UsageSummaryModel.formatExactInteger(u.totalTokens)) tokens (\(UsageSummaryModel.formatExactInteger(u.inputTokens)) in · \(UsageSummaryModel.formatExactInteger(u.outputTokens)) out · \(u.requests) resp)")
                            .font(.system(size: 11, design: .monospaced))
                            .foregroundStyle(SoteriaTheme.textPrimary)
                            .lineLimit(1)
                    } else {
                        Text("\(cell.displayDate) · No recorded activity")
                            .font(.system(size: 11))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                    }
                } else {
                    HStack(spacing: 10) {
                        Text("\(activeDays) active day\(activeDays == 1 ? "" : "s")")
                            .font(.system(size: 11, weight: .medium))
                            .foregroundStyle(SoteriaTheme.textSecondary)
                        if let peak = peakDay {
                            Text("Peak \(peak.date) · \(UsageSummaryModel.formatCompactTokens(peak.totalTokens))")
                                .font(.system(size: 11))
                                .foregroundStyle(SoteriaTheme.textTertiary)
                        }
                        if let first = firstActiveDate {
                            Text("Since \(first)")
                                .font(.system(size: 11))
                                .foregroundStyle(SoteriaTheme.textTertiary)
                        }
                    }
                }

                Spacer()

                HStack(spacing: 3) {
                    Text("Less")
                        .font(.system(size: 9.5))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                    ForEach(0..<5, id: \.self) { lvl in
                        RoundedRectangle(cornerRadius: 2, style: .continuous)
                            .fill(Self.ramp[lvl])
                            .frame(width: 8, height: 8)
                            .overlay(
                                RoundedRectangle(cornerRadius: 2, style: .continuous)
                                    .strokeBorder(SoteriaTheme.hairlineBorder.opacity(0.65), lineWidth: 0.5)
                            )
                    }
                    Text("More")
                        .font(.system(size: 9.5))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                }
            }
        }
    }

    private func cellLabel(_ cell: UsageSummaryModel.HeatmapCell) -> String {
        guard let u = cell.usage else { return "\(cell.displayDate): no activity" }
        return "\(cell.displayDate): \(u.totalTokens) tokens, \(u.requests) responses"
    }
}

private struct ModelUsageRowView: View {
    let item: ModelUsageItem
    let rank: Int
    let metricRatio: Double
    let sharePct: Double
    let highlightMetric: ModelSortMetric

    private var shortName: String {
        if item.model == "unknown" { return "Legacy / unknown" }
        return item.model.rsplitLastSlash
    }

    private var outputFraction: Double {
        guard item.totalTokens > 0 else { return 0 }
        return Double(item.outputTokens) / Double(item.totalTokens)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 8) {
                ProviderLogoView(
                    identifier: "\(item.provider) \(item.model)",
                    size: 14,
                    tint: SoteriaTheme.textPrimary
                )
                .frame(width: 22, height: 22)
                .background(SoteriaTheme.well, in: RoundedRectangle(cornerRadius: 6, style: .continuous))

                VStack(alignment: .leading, spacing: 1) {
                    HStack(spacing: 6) {
                        Text(shortName)
                            .font(.system(size: 12.5, weight: .semibold))
                            .foregroundStyle(SoteriaTheme.textPrimary)
                            .lineLimit(1)
                        if rank == 1 {
                            StatusChip("Top", color: SoteriaTheme.teal, bg: SoteriaTheme.tealWash)
                        }
                        if item.provider != "unknown" {
                            Text(item.provider)
                                .font(.system(size: 10.5))
                                .foregroundStyle(SoteriaTheme.textTertiary)
                                .lineLimit(1)
                        }
                    }
                    Text("\(UsageSummaryModel.formatExactInteger(item.inputTokens)) in · \(UsageSummaryModel.formatExactInteger(item.outputTokens)) out\(item.cacheReadTokens > 0 ? " · \(UsageSummaryModel.formatCompactTokens(item.cacheReadTokens)) cached" : "") · \(item.requests) resp · \(item.sessions) chat\(item.sessions == 1 ? "" : "s")")
                        .font(.system(size: 10.5))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                        .lineLimit(1)
                        .truncationMode(.tail)
                }

                Spacer(minLength: 8)

                VStack(alignment: .trailing, spacing: 1) {
                    Text(primaryText)
                        .font(.system(size: 12.5, weight: .semibold, design: .monospaced))
                        .foregroundStyle(SoteriaTheme.textPrimary)
                    Text(String(format: "%.0f%%", sharePct))
                        .font(.system(size: 10, design: .monospaced))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                }
            }

            // Stacked bar: generated output (solid teal) + prompt input (soft teal)
            GeometryReader { geo in
                let barW = max(6, geo.size.width * CGFloat(metricRatio))
                ZStack(alignment: .leading) {
                    Capsule().fill(SoteriaTheme.well)
                    if highlightMetric == .total {
                        HStack(spacing: 0) {
                            Rectangle()
                                .fill(SoteriaTheme.teal)
                                .frame(width: barW * CGFloat(outputFraction))
                            Rectangle()
                                .fill(SoteriaTheme.teal.opacity(0.32))
                                .frame(width: max(0, barW * CGFloat(1 - outputFraction)))
                        }
                        .clipShape(Capsule())
                    } else {
                        Capsule()
                            .fill(SoteriaTheme.teal)
                            .frame(width: barW)
                    }
                }
            }
            .frame(height: 6)
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
    }

    private var primaryText: String {
        switch highlightMetric {
        case .total: return UsageSummaryModel.formatCompactTokens(item.totalTokens)
        case .output: return UsageSummaryModel.formatCompactTokens(item.outputTokens)
        case .requests: return "\(item.requests)"
        }
    }
}

private struct TurnsReliabilityCard: View {
    let turns: TurnReliabilityItem

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .firstTextBaseline) {
                Text(turns.totalTurns > 0 ? String(format: "%.0f%%", turns.successRate * 100) : "—")
                    .font(.system(size: 22, weight: .semibold, design: .monospaced))
                    .foregroundStyle(SoteriaTheme.textPrimary)
                Text("completed")
                    .font(.system(size: 12))
                    .foregroundStyle(SoteriaTheme.textTertiary)
                Spacer()
                Text("\(turns.totalTurns) turns")
                    .font(.system(size: 11, design: .monospaced))
                    .foregroundStyle(SoteriaTheme.textTertiary)
            }

            if turns.totalTurns > 0 {
                GeometryReader { geo in
                    let total = CGFloat(max(1, turns.totalTurns))
                    HStack(spacing: 1) {
                        if turns.completed > 0 {
                            Rectangle()
                                .fill(SoteriaTheme.success)
                                .frame(width: geo.size.width * CGFloat(turns.completed) / total)
                        }
                        if turns.failed > 0 {
                            Rectangle()
                                .fill(SoteriaTheme.vermilion)
                                .frame(width: geo.size.width * CGFloat(turns.failed) / total)
                        }
                        if turns.cancelled > 0 {
                            Rectangle()
                                .fill(SoteriaTheme.amber)
                                .frame(width: geo.size.width * CGFloat(turns.cancelled) / total)
                        }
                    }
                    .clipShape(Capsule())
                }
                .frame(height: 6)
            } else {
                Capsule().fill(SoteriaTheme.well).frame(height: 6)
            }

            HStack(spacing: 12) {
                LegendCount(label: "Done", value: turns.completed, color: SoteriaTheme.success)
                LegendCount(label: "Failed", value: turns.failed, color: SoteriaTheme.vermilion)
                LegendCount(label: "Stopped", value: turns.cancelled, color: SoteriaTheme.amber)
            }

            HairlineSeparator().padding(.horizontal, -14)

            VStack(spacing: 6) {
                LatencyRow(label: "Avg turn", value: UsageSummaryModel.formatDurationMs(turns.avgDurationMs))
                LatencyRow(label: "Median turn", value: UsageSummaryModel.formatDurationMs(turns.medianDurationMs))
                LatencyRow(label: "Total wait", value: UsageSummaryModel.formatDurationMs(turns.totalDurationMs))
            }
        }
    }
}

private struct LegendCount: View {
    let label: String
    let value: Int
    let color: Color

    var body: some View {
        HStack(spacing: 4) {
            Circle().fill(color).frame(width: 6, height: 6)
            Text("\(value) \(label)")
                .font(.system(size: 10.5))
                .foregroundStyle(SoteriaTheme.textSecondary)
        }
    }
}

private struct LatencyRow: View {
    let label: String
    let value: String

    var body: some View {
        HStack {
            Text(label)
                .font(.system(size: 11.5))
                .foregroundStyle(SoteriaTheme.textSecondary)
            Spacer()
            Text(value)
                .font(.system(size: 11.5, weight: .medium, design: .monospaced))
                .foregroundStyle(SoteriaTheme.textPrimary)
        }
    }
}

private extension String {
    var rsplitLastSlash: String {
        split(separator: "/").last.map(String.init) ?? self
    }
}
