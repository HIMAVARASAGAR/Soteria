import SwiftUI

/// Clean, low-chrome vertical execution timeline ("response tree") rendered above an assistant
/// reply in Soteria's coding chat UI.
///
/// - Thought blocks: `Thought for Xs ⌄` — expanded/live while streaming, auto-collapsed once finished.
/// - Action rows: compact single-line rows with monochrome SF Symbols (`Analyzed <file> #L...`,
///   `Edited <file>` with subtle `+N` / `-M` badges, `<command summary> <duration> ⌄`), expandable on click.
/// - Turn rollup: when a completed turn has `> 3` intermediate steps, collapses into a single
///   `Worked for Xs ›` summary row above the final answer (expandable on click).
struct ResponseTimelineView: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let entries: [TimelineEntry]
    let statusNotes: [String]
    let durationMs: Int?
    let liveStreaming: Bool

    @State private var rollupExpanded: Bool = false

    private var totalSteps: Int {
        entries.count + statusNotes.count
    }

    private var shouldShowRollup: Bool {
        !liveStreaming && totalSteps > 3
    }

    private var rollupDurationText: String {
        if let durationMs, durationMs >= 1000 {
            return formatCompactDuration(ms: durationMs)
        }
        let summedMs = entries.reduce(0) { acc, entry in
            switch entry {
            case .thought(let t): return acc + (t.durationMs ?? 0)
            case .action(let a): return acc + (a.durationMs ?? 0)
            }
        }
        if summedMs >= 1000 {
            return formatCompactDuration(ms: summedMs)
        }
        return ""
    }

    private var rollupTitle: String {
        let dur = rollupDurationText
        if !dur.isEmpty {
            return "Activity · \(totalSteps) steps · \(dur)"
        }
        return "Activity · \(totalSteps) steps"
    }

    private struct IdentifiableStatusNote: Identifiable {
        let id: String
        let text: String
    }

    private var identifiableStatusNotes: [IdentifiableStatusNote] {
        var seen: [String: Int] = [:]
        return statusNotes.map { note in
            let count = seen[note, default: 0]
            seen[note] = count + 1
            return IdentifiableStatusNote(id: "\(count):\(note)", text: note)
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if shouldShowRollup {
                VStack(alignment: .leading, spacing: 0) {
                    Button {
                        SoteriaHaptics.alignment()
                        withAnimation(SoteriaMotion.resolve(SoteriaMotion.smooth, reduceMotion: reduceMotion)) {
                            rollupExpanded.toggle()
                        }
                    } label: {
                        HStack(spacing: 8) {
                            Image(systemName: "list.bullet.indent")
                                .font(.system(size: 11, weight: .medium))
                                .foregroundStyle(SoteriaTheme.textTertiary)
                            Text(rollupTitle)
                                .font(.system(size: 12, weight: .medium))
                                .foregroundStyle(SoteriaTheme.textSecondary)
                                .contentTransition(.numericText())
                            Spacer(minLength: 4)
                            Image(systemName: "chevron.right")
                                .font(.system(size: 9.5, weight: .semibold))
                                .foregroundStyle(SoteriaTheme.textTertiary)
                                .rotationEffect(.degrees(rollupExpanded ? 90 : 0))
                        }
                        .padding(.horizontal, 12)
                        .padding(.vertical, 8)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(TactileButtonStyle(cornerRadius: 14, hoverFill: SoteriaTheme.hoverWash, pressedScale: 0.99))
                    .accessibilityLabel(rollupTitle)
                    .accessibilityHint("Toggles the structured activity timeline for this turn")

                    if rollupExpanded {
                        VStack(alignment: .leading, spacing: 0) {
                            Rectangle()
                                .fill(SoteriaTheme.hairline)
                                .frame(height: 1)
                                .padding(.horizontal, 12)

                            timelineRows
                                .padding(.horizontal, 12)
                                .padding(.vertical, 8)
                        }
                        .clipped()
                        .transition(.opacity.combined(with: .move(edge: .top)))
                    }
                }
                .background(
                    SoteriaTheme.surface.opacity(0.65),
                    in: RoundedRectangle(cornerRadius: 14, style: .continuous)
                )
                .overlay(
                    RoundedRectangle(cornerRadius: 14, style: .continuous)
                        .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
                )
                .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
            } else {
                timelineRows
            }
        }
        .padding(.vertical, 2)
    }

    @ViewBuilder
    private var timelineRows: some View {
        VStack(alignment: .leading, spacing: 4) {
            ForEach(entries) { entry in
                switch entry {
                case .thought(let thought):
                    ThoughtTimelineRow(thought: thought)
                case .action(let action):
                    ActionTimelineRow(tool: action)
                }
            }

            ForEach(identifiableStatusNotes) { item in
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    Circle()
                        .fill(SoteriaTheme.textTertiary.opacity(0.6))
                        .frame(width: 4, height: 4)
                        .padding(.leading, 4)
                    Text(item.text)
                        .font(.system(size: 12))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                        .lineLimit(2)
                }
            }
        }
    }
}

private struct ThoughtTimelineRow: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let thought: ThoughtBlock
    @State private var userExpanded: Bool?

    private var isExpanded: Bool {
        if let userExpanded {
            return userExpanded
        }
        return thought.isStreaming
    }

    private func headerTitle(at now: Date) -> String {
        if thought.isStreaming {
            if let startedAt = thought.startedAt {
                let secs = max(1, Int(now.timeIntervalSince(startedAt)))
                return "Thinking for \(secs)s"
            }
            return "Thinking…"
        }
        if let ms = thought.durationMs, ms >= 500 {
            return "Thought for \(formatCompactDuration(ms: ms))"
        }
        return "Thought"
    }

    var body: some View {
        let trimmed = thought.text.trimmingCharacters(in: .whitespacesAndNewlines)
        VStack(alignment: .leading, spacing: 4) {
            Button {
                guard !trimmed.isEmpty else { return }
                SoteriaHaptics.alignment()
                withAnimation(SoteriaMotion.resolve(SoteriaMotion.smooth, reduceMotion: reduceMotion)) {
                    userExpanded = !isExpanded
                }
            } label: {
                HStack(spacing: 4) {
                    if thought.isStreaming {
                        ProgressView()
                            .controlSize(.mini)
                            .scaleEffect(0.75)
                            .frame(width: 12, height: 12)
                    }
                    if thought.isStreaming {
                        TimelineView(.periodic(from: .now, by: 1.0)) { ctx in
                            let label = headerTitle(at: ctx.date)
                            Text(label)
                                .font(.system(size: 12.5, weight: .regular))
                                .foregroundStyle(SoteriaTheme.textSecondary)
                                .contentTransition(.numericText())
                                .animation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion), value: label)
                                .soteriaShimmer(active: true, period: 1.55)
                        }
                    } else {
                        Text(headerTitle(at: .now))
                            .font(.system(size: 12.5, weight: .regular))
                            .foregroundStyle(SoteriaTheme.textSecondary)
                            .contentTransition(.numericText())
                    }
                    if !trimmed.isEmpty {
                        Image(systemName: "chevron.right")
                            .font(.system(size: 9, weight: .semibold))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                            .rotationEffect(.degrees(isExpanded ? 90 : 0))
                    }
                    Spacer(minLength: 4)
                }
                .padding(.vertical, 2)
                .contentShape(Rectangle())
            }
            .buttonStyle(TactileButtonStyle(cornerRadius: 6, hoverFill: nil, pressedScale: 0.99))
            .onChange(of: thought.isStreaming) { _, stillStreaming in
                if !stillStreaming {
                    // Auto-collapse once reasoning completes unless the user clicks it open afterwards.
                    withAnimation(SoteriaMotion.resolve(SoteriaMotion.smooth, reduceMotion: reduceMotion)) {
                        userExpanded = false
                    }
                }
            }

            if isExpanded && !trimmed.isEmpty {
                ScrollView(.vertical, showsIndicators: true) {
                    Text(trimmed)
                        .font(.system(size: 12, weight: .regular))
                        .lineSpacing(3)
                        .foregroundStyle(SoteriaTheme.textTertiary)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .textSelection(.enabled)
                }
                .frame(maxHeight: 160)
                .padding(.leading, 12)
                .overlay(alignment: .leading) {
                    Rectangle()
                        .fill(SoteriaTheme.hairlineBorder)
                        .frame(width: 1.5)
                }
                .padding(.top, 2)
                .padding(.bottom, 4)
                .clipped()
                .transition(.opacity.combined(with: .move(edge: .top)))
            }
        }
    }
}

private struct ActionTimelineRow: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let tool: ToolActivity
    @State private var expanded: Bool = false

    private var hasDetail: Bool {
        if let detail = tool.detailOutput?.trimmingCharacters(in: .whitespacesAndNewlines) {
            return !detail.isEmpty
        }
        return false
    }

    private var iconName: String {
        switch tool.kind {
        case .read: return "doc.text"
        case .search: return "magnifyingglass"
        case .edit: return "pencil"
        case .command: return "terminal"
        case .web: return "globe"
        case .other: return "wrench"
        }
    }

    private var durationLabel: String? {
        guard let ms = tool.durationMs, ms >= 100 else { return nil }
        return formatCompactDuration(ms: ms)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Button {
                guard hasDetail else { return }
                SoteriaHaptics.alignment()
                withAnimation(SoteriaMotion.resolve(SoteriaMotion.smooth, reduceMotion: reduceMotion)) {
                    expanded.toggle()
                }
            } label: {
                HStack(spacing: 8) {
                    if !tool.completed {
                        Image(systemName: "circle.fill")
                            .font(.system(size: 6.5))
                            .foregroundStyle(SoteriaTheme.accent)
                            .symbolEffect(.pulse, options: .repeating, isActive: !reduceMotion)
                            .frame(width: 14, height: 14)
                    } else {
                        Image(systemName: tool.isError ? "exclamationmark.triangle" : iconName)
                            .font(.system(size: 11, weight: .regular))
                            .foregroundStyle(tool.isError ? SoteriaTheme.vermilion : SoteriaTheme.textTertiary)
                            .frame(width: 14, alignment: .center)
                    }

                    Text(tool.name)
                        .font(.system(size: 11, weight: .medium, design: .monospaced))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                        .lineLimit(1)

                    Text(tool.summary)
                        .font(.system(size: 12.5, weight: .regular))
                        .foregroundStyle(
                            tool.isError
                                ? SoteriaTheme.vermilion
                                : (tool.completed ? SoteriaTheme.textSecondary : SoteriaTheme.textPrimary)
                        )
                        .lineLimit(1)
                        .truncationMode(.middle)
                        .soteriaShimmer(active: !tool.completed, period: 1.45)

                    if let stats = tool.diffStats, (stats.added > 0 || stats.removed > 0) {
                        HStack(spacing: 4) {
                            if stats.added > 0 {
                                Text("+\(stats.added)")
                                    .font(.system(size: 11, weight: .medium, design: .monospaced))
                                    .foregroundStyle(SoteriaTheme.success.opacity(0.9))
                                    .contentTransition(.numericText())
                                    .lineLimit(1)
                            }
                            if stats.removed > 0 {
                                Text("-\(stats.removed)")
                                    .font(.system(size: 11, weight: .medium, design: .monospaced))
                                    .foregroundStyle(SoteriaTheme.vermilion.opacity(0.9))
                                    .contentTransition(.numericText())
                                    .lineLimit(1)
                            }
                        }
                        .fixedSize(horizontal: true, vertical: false)
                    }

                    if let dur = durationLabel, tool.kind == .command || tool.durationMs ?? 0 >= 1000 {
                        Text(dur)
                            .font(.system(size: 10.5, design: .monospaced))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                            .contentTransition(.numericText())
                            .lineLimit(1)
                            .padding(.horizontal, 8)
                            .padding(.vertical, 2)
                            .background(SoteriaTheme.surfaceHover, in: Capsule())
                    }

                    if hasDetail {
                        Image(systemName: "chevron.right")
                            .font(.system(size: 9, weight: .semibold))
                            .foregroundStyle(SoteriaTheme.textTertiary.opacity(0.85))
                            .rotationEffect(.degrees(expanded ? 90 : 0))
                    }

                    Spacer(minLength: 4)
                }
                .padding(.vertical, 2)
                .contentShape(Rectangle())
            }
            .buttonStyle(TactileButtonStyle(cornerRadius: 8, hoverFill: hasDetail ? SoteriaTheme.hoverWash : nil, pressedScale: hasDetail ? 0.99 : 1.0))

            if expanded, let detail = tool.detailOutput?.trimmingCharacters(in: .whitespacesAndNewlines), !detail.isEmpty {
                ToolDetailPreview(text: detail, isDiff: tool.kind == .edit)
                    .padding(.leading, 20)
                    .padding(.top, 4)
                    .padding(.bottom, 4)
                    .clipped()
                    .transition(.opacity.combined(with: .move(edge: .top)))
            }
        }
    }
}

private struct ToolDetailPreview: View {
    let text: String
    let isDiff: Bool

    var body: some View {
        ScrollView([.vertical, .horizontal], showsIndicators: true) {
            if isDiff {
                VStack(alignment: .leading, spacing: 1) {
                    ForEach(Array(text.split(separator: "\n", omittingEmptySubsequences: false).prefix(220).enumerated()), id: \.offset) { _, rawLine in
                        let line = String(rawLine)
                        Text(line.isEmpty ? " " : line)
                            .font(.system(size: 11, design: .monospaced))
                            .foregroundStyle(diffLineColor(line))
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(.horizontal, 4)
                            .background(diffLineBackground(line))
                    }
                }
                .textSelection(.enabled)
            } else {
                Text(text)
                    .font(.system(size: 11, design: .monospaced))
                    .foregroundStyle(SoteriaTheme.textSecondary)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .textSelection(.enabled)
            }
        }
        .frame(maxHeight: 200)
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(
            SoteriaTheme.well.opacity(0.45),
            in: RoundedRectangle(cornerRadius: 10, style: .continuous)
        )
        .overlay(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
        )
    }

    private func diffLineColor(_ line: String) -> Color {
        if line.hasPrefix("+") && !line.hasPrefix("+++") {
            return SoteriaTheme.success
        }
        if line.hasPrefix("-") && !line.hasPrefix("---") {
            return SoteriaTheme.vermilion
        }
        if line.hasPrefix("@@") {
            return SoteriaTheme.textTertiary
        }
        return SoteriaTheme.textSecondary
    }

    private func diffLineBackground(_ line: String) -> Color {
        if line.hasPrefix("+") && !line.hasPrefix("+++") {
            return SoteriaTheme.success.opacity(0.08)
        }
        if line.hasPrefix("-") && !line.hasPrefix("---") {
            return SoteriaTheme.vermilion.opacity(0.08)
        }
        return .clear
    }
}

private func formatCompactDuration(ms: Int) -> String {
    if ms < 1000 {
        return "\(ms)ms"
    }
    let totalSecs = ms / 1000
    if totalSecs < 60 {
        return "\(totalSecs)s"
    }
    let mins = totalSecs / 60
    let rem = totalSecs % 60
    return rem > 0 ? "\(mins)m \(rem)s" : "\(mins)m"
}
