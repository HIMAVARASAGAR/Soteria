import Foundation

public struct DailyUsageItem: Identifiable, Equatable {
    public var id: String { date }
    public let date: String
    public let inputTokens: Int
    public let outputTokens: Int
    public let cacheReadTokens: Int
    public let totalTokens: Int
    public let requests: Int

    public init(
        date: String,
        inputTokens: Int,
        outputTokens: Int,
        cacheReadTokens: Int,
        totalTokens: Int,
        requests: Int
    ) {
        self.date = date
        self.inputTokens = inputTokens
        self.outputTokens = outputTokens
        self.cacheReadTokens = cacheReadTokens
        self.totalTokens = totalTokens
        self.requests = requests
    }
}

public struct ModelUsageItem: Identifiable, Equatable {
    public var id: String { "\(provider)::\(model)" }
    public let model: String
    public let provider: String
    public let inputTokens: Int
    public let outputTokens: Int
    public let cacheReadTokens: Int
    public let totalTokens: Int
    public let requests: Int
    public let sessions: Int
}

public struct ProviderUsageItem: Identifiable, Equatable {
    public var id: String { provider }
    public let provider: String
    public let inputTokens: Int
    public let outputTokens: Int
    public let cacheReadTokens: Int
    public let totalTokens: Int
    public let requests: Int
}

public struct ProjectUsageItem: Identifiable, Equatable {
    public var id: String { root ?? "__standalone__" }
    public let name: String
    public let root: String?
    public let isStandalone: Bool
    public let inputTokens: Int
    public let outputTokens: Int
    public let totalTokens: Int
    public let requests: Int
    public let sessions: Int
}

public struct TurnReliabilityItem: Equatable {
    public let completed: Int
    public let failed: Int
    public let cancelled: Int
    public let avgDurationMs: Int
    public let medianDurationMs: Int
    public let totalDurationMs: Int

    public var totalTurns: Int { completed + failed + cancelled }
    public var successRate: Double {
        guard totalTurns > 0 else { return 0 }
        return Double(completed) / Double(totalTurns)
    }
}

public struct UsageSummaryModel: Equatable {
    public let rangeDays: Int?
    public let lifetimeInputTokens: Int
    public let lifetimeOutputTokens: Int
    public let lifetimeCacheReadTokens: Int
    public let lifetimeCacheCreationTokens: Int
    public let lifetimeTotalTokens: Int
    public let lifetimeRequests: Int
    public let lifetimeSessions: Int
    public let firstActiveDate: String?
    public let rangeInputTokens: Int
    public let rangeOutputTokens: Int
    public let rangeCacheReadTokens: Int
    public let rangeTotalTokens: Int
    public let rangeRequests: Int
    public let activeDays: Int
    public let currentStreakDays: Int
    public let longestStreakDays: Int
    public let peakDay: DailyUsageItem?
    public let daily: [DailyUsageItem]
    public let byModel: [ModelUsageItem]
    public let byProvider: [ProviderUsageItem]
    public let byProject: [ProjectUsageItem]
    public let turns: TurnReliabilityItem

    public var lifetimeCacheHitRate: Double {
        let denom = lifetimeInputTokens + lifetimeCacheReadTokens
        guard denom > 0 else { return 0 }
        return Double(lifetimeCacheReadTokens) / Double(denom)
    }

    public static func decode(_ dict: [String: Any]) -> UsageSummaryModel {
        func intVal(_ obj: [String: Any], _ key: String) -> Int {
            if let n = obj[key] as? Int { return n }
            if let n = obj[key] as? NSNumber { return n.intValue }
            return 0
        }

        func decodeDaily(_ d: [String: Any]) -> DailyUsageItem? {
            guard let date = d["date"] as? String else { return nil }
            return DailyUsageItem(
                date: date,
                inputTokens: intVal(d, "input_tokens"),
                outputTokens: intVal(d, "output_tokens"),
                cacheReadTokens: intVal(d, "cache_read_tokens"),
                totalTokens: intVal(d, "total_tokens"),
                requests: intVal(d, "requests")
            )
        }

        let dailyArr = ((dict["daily"] as? [[String: Any]]) ?? []).compactMap(decodeDaily)
        let models = ((dict["by_model"] as? [[String: Any]]) ?? []).compactMap { m -> ModelUsageItem? in
            guard let model = m["model"] as? String else { return nil }
            return ModelUsageItem(
                model: model,
                provider: (m["provider"] as? String) ?? "unknown",
                inputTokens: intVal(m, "input_tokens"),
                outputTokens: intVal(m, "output_tokens"),
                cacheReadTokens: intVal(m, "cache_read_tokens"),
                totalTokens: intVal(m, "total_tokens"),
                requests: intVal(m, "requests"),
                sessions: intVal(m, "sessions")
            )
        }
        let providers = ((dict["by_provider"] as? [[String: Any]]) ?? []).compactMap { p -> ProviderUsageItem? in
            guard let provider = p["provider"] as? String else { return nil }
            return ProviderUsageItem(
                provider: provider,
                inputTokens: intVal(p, "input_tokens"),
                outputTokens: intVal(p, "output_tokens"),
                cacheReadTokens: intVal(p, "cache_read_tokens"),
                totalTokens: intVal(p, "total_tokens"),
                requests: intVal(p, "requests")
            )
        }
        let projects = ((dict["by_project"] as? [[String: Any]]) ?? []).compactMap { p -> ProjectUsageItem? in
            guard let name = p["name"] as? String else { return nil }
            return ProjectUsageItem(
                name: name,
                root: p["root"] as? String,
                isStandalone: (p["is_standalone"] as? Bool) ?? false,
                inputTokens: intVal(p, "input_tokens"),
                outputTokens: intVal(p, "output_tokens"),
                totalTokens: intVal(p, "total_tokens"),
                requests: intVal(p, "requests"),
                sessions: intVal(p, "sessions")
            )
        }
        let t = (dict["turns"] as? [String: Any]) ?? [:]
        let turns = TurnReliabilityItem(
            completed: intVal(t, "completed"),
            failed: intVal(t, "failed"),
            cancelled: intVal(t, "cancelled"),
            avgDurationMs: intVal(t, "avg_duration_ms"),
            medianDurationMs: intVal(t, "median_duration_ms"),
            totalDurationMs: intVal(t, "total_duration_ms")
        )
        let peak = (dict["peak_day"] as? [String: Any]).flatMap(decodeDaily)
        let rangeDays = (dict["range_days"] as? NSNumber)?.intValue

        return UsageSummaryModel(
            rangeDays: rangeDays,
            lifetimeInputTokens: intVal(dict, "lifetime_input_tokens"),
            lifetimeOutputTokens: intVal(dict, "lifetime_output_tokens"),
            lifetimeCacheReadTokens: intVal(dict, "lifetime_cache_read_tokens"),
            lifetimeCacheCreationTokens: intVal(dict, "lifetime_cache_creation_tokens"),
            lifetimeTotalTokens: intVal(dict, "lifetime_total_tokens"),
            lifetimeRequests: intVal(dict, "lifetime_requests"),
            lifetimeSessions: intVal(dict, "lifetime_sessions"),
            firstActiveDate: dict["first_active_date"] as? String,
            rangeInputTokens: intVal(dict, "range_input_tokens"),
            rangeOutputTokens: intVal(dict, "range_output_tokens"),
            rangeCacheReadTokens: intVal(dict, "range_cache_read_tokens"),
            rangeTotalTokens: intVal(dict, "range_total_tokens"),
            rangeRequests: intVal(dict, "range_requests"),
            activeDays: intVal(dict, "active_days"),
            currentStreakDays: intVal(dict, "current_streak_days"),
            longestStreakDays: intVal(dict, "longest_streak_days"),
            peakDay: peak,
            daily: dailyArr,
            byModel: models,
            byProvider: providers,
            byProject: projects,
            turns: turns
        )
    }

    public static func formatCompactTokens(_ value: Int) -> String {
        let absVal = abs(value)
        if absVal >= 1_000_000_000 {
            return String(format: "%.2fB", Double(value) / 1_000_000_000.0)
        }
        if absVal >= 1_000_000 {
            return String(format: "%.2fM", Double(value) / 1_000_000.0)
        }
        if absVal >= 10_000 {
            return String(format: "%.1fK", Double(value) / 1_000.0)
        }
        if absVal >= 1_000 {
            return String(format: "%.2fK", Double(value) / 1_000.0)
        }
        return formatExactInteger(value)
    }

    public static func formatExactInteger(_ value: Int) -> String {
        let fmt = NumberFormatter()
        fmt.numberStyle = .decimal
        return fmt.string(from: NSNumber(value: value)) ?? "\(value)"
    }

    public static func formatDurationMs(_ ms: Int) -> String {
        guard ms > 0 else { return "—" }
        if ms < 1_000 { return "\(ms)ms" }
        let secs = Double(ms) / 1_000.0
        if secs < 60 { return String(format: "%.1fs", secs) }
        let mins = Int(secs) / 60
        let remSecs = Int(secs) % 60
        if mins < 60 { return "\(mins)m \(remSecs)s" }
        let hours = mins / 60
        let remMins = mins % 60
        return "\(hours)h \(remMins)m"
    }

    public static func heatmapIntensityLevel(value: Int, thresholds: (Int, Int, Int)) -> Int {
        guard value > 0 else { return 0 }
        if value <= thresholds.0 { return 1 }
        if value <= thresholds.1 { return 2 }
        if value <= thresholds.2 { return 3 }
        return 4
    }

    public static func heatmapThresholds(for values: [Int]) -> (Int, Int, Int) {
        let positive = values.filter { $0 > 0 }.sorted()
        guard !positive.isEmpty else { return (1, 2, 3) }
        let p25 = positive[max(0, (positive.count - 1) / 4)]
        let p50 = positive[max(0, (positive.count - 1) / 2)]
        let p75 = positive[max(0, ((positive.count - 1) * 3) / 4)]
        return (p25, max(p25, p50), max(p50, p75))
    }

    public struct HeatmapCell: Identifiable, Equatable {
        public var id: String { dateKey }
        public let dateKey: String
        public let displayDate: String
        public let isFuture: Bool
        public let usage: DailyUsageItem?
    }

    public struct HeatmapWeek: Identifiable, Equatable {
        public let id: Int
        public let monthLabel: String?
        public let days: [HeatmapCell]
    }

    /// Generates a GitHub-style Sunday-to-Saturday 53-week calendar grid ending on the current week.
    public static func buildHeatmapWeeks(
        daily: [DailyUsageItem],
        today: Date = Date(),
        calendar: Calendar = {
            var c = Calendar(identifier: .gregorian)
            c.firstWeekday = 1 // Sunday
            return c
        }()
    ) -> [HeatmapWeek] {
        let lookup = Dictionary(uniqueKeysWithValues: daily.map { ($0.date, $0) })
        let todayStart = calendar.startOfDay(for: today)
        let weekday = calendar.component(.weekday, from: todayStart) // 1 = Sun ... 7 = Sat
        let daysUntilSat = 7 - weekday
        let endSat = calendar.date(byAdding: .day, value: daysUntilSat, to: todayStart) ?? todayStart
        let weekCount = 53
        let startSun = calendar.date(byAdding: .day, value: -(weekCount * 7 - 1), to: endSat) ?? todayStart

        let keyFmt = DateFormatter()
        keyFmt.locale = Locale(identifier: "en_US_POSIX")
        keyFmt.timeZone = calendar.timeZone
        keyFmt.dateFormat = "yyyy-MM-dd"

        let displayFmt = DateFormatter()
        displayFmt.locale = Locale(identifier: "en_US_POSIX")
        displayFmt.timeZone = calendar.timeZone
        displayFmt.dateFormat = "MMM d, yyyy"

        let monthFmt = DateFormatter()
        monthFmt.locale = Locale(identifier: "en_US_POSIX")
        monthFmt.timeZone = calendar.timeZone
        monthFmt.dateFormat = "MMM"

        var weeks: [HeatmapWeek] = []
        var lastMonth = -1
        var lastLabelWeek = -10

        for w in 0..<weekCount {
            var cells: [HeatmapCell] = []
            var monthLabel: String?
            for d in 0..<7 {
                let offset = w * 7 + d
                let date = calendar.date(byAdding: .day, value: offset, to: startSun) ?? todayStart
                let key = keyFmt.string(from: date)
                let m = calendar.component(.month, from: date)
                let dayOfMonth = calendar.component(.day, from: date)
                if d == 0 || dayOfMonth == 1 {
                    if m != lastMonth {
                        if w == 0 {
                            // Label week 0 only if it covers most of its month; otherwise let the upcoming full month take the slot.
                            if dayOfMonth <= 10 {
                                monthLabel = monthFmt.string(from: date)
                                lastLabelWeek = w
                            }
                        } else if w - lastLabelWeek >= 3 {
                            monthLabel = monthFmt.string(from: date)
                            lastLabelWeek = w
                        }
                        lastMonth = m
                    }
                }
                let isFuture = date > todayStart
                cells.append(HeatmapCell(
                    dateKey: key,
                    displayDate: displayFmt.string(from: date),
                    isFuture: isFuture,
                    usage: isFuture ? nil : lookup[key]
                ))
            }
            weeks.append(HeatmapWeek(id: w, monthLabel: monthLabel, days: cells))
        }
        return weeks
    }
}
