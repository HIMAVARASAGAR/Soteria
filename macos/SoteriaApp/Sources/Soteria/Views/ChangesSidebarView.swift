import AppKit
import SwiftUI

struct ChangesSidebarView: View {
    @EnvironmentObject var state: AppState
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    var embeddedInInspector: Bool = false
    @Namespace private var diffScopeNamespace
    @State private var expandedFiles: Set<String> = []
    @State private var filterText: String = ""
    @State private var copiedDiff = false

    private var filteredFiles: [DiffFileItem] {
        let all = state.displayedDiffReport?.files ?? []
        let query = filterText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !query.isEmpty else { return all }
        return all.filter { $0.path.lowercased().contains(query) }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if !embeddedInInspector {
                // Flush edge-to-edge top bar aligned with center pane (44pt height)
                HStack(spacing: 8) {
                    Image(systemName: "doc.text.magnifyingglass")
                        .font(.system(size: 12))
                        .foregroundStyle(SoteriaTheme.textSecondary)
                    Text("Code changes")
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(SoteriaTheme.textPrimary)

                    if let branch = state.displayedDiffReport?.branch {
                        Text(branch)
                            .font(.system(size: 10.5, weight: .medium, design: .monospaced))
                            .foregroundStyle(SoteriaTheme.textSecondary)
                            .padding(.horizontal, 7)
                            .padding(.vertical, 2)
                            .background(SoteriaTheme.chipFill, in: Capsule())
                            .lineLimit(1)
                    }

                    Spacer()

                    Button {
                        Task { await state.refreshWorkspaceDiff() }
                    } label: {
                        Image(systemName: "arrow.clockwise")
                            .font(.system(size: 11.5, weight: .medium))
                    }
                    .buttonStyle(SoteriaIconButtonStyle(size: 26, cornerRadius: 7))
                    .help("Refresh project diff")

                    Button {
                        withAnimation(SoteriaMotion.resolve(SoteriaMotion.gentle, reduceMotion: reduceMotion)) {
                            state.showChangesDrawer = false
                        }
                    } label: {
                        Image(systemName: "xmark")
                            .font(.system(size: 10.5, weight: .semibold))
                    }
                    .buttonStyle(SoteriaIconButtonStyle(size: 26, cornerRadius: 7, tint: SoteriaTheme.textTertiary))
                    .help("Hide Changes (⌘⇧D)")
                }
                .padding(.horizontal, 14)
                .frame(height: 44)

                Rectangle()
                    .fill(SoteriaTheme.hairlineBorder)
                    .frame(height: 1)
            }

            // Scope toggle: Agent | Uncommitted | Branch
            HStack(spacing: 4) {
                DiffScopePill(
                    title: "Agent",
                    active: state.diffScope == "agent",
                    namespace: diffScopeNamespace
                ) {
                    guard state.diffScope != "agent" else { return }
                    SoteriaHaptics.alignment()
                    withAnimation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion)) {
                        state.diffScope = "agent"
                    }
                    Task { await state.refreshWorkspaceDiff(scope: "agent") }
                }
                DiffScopePill(
                    title: "Uncommitted",
                    active: state.diffScope == "uncommitted",
                    namespace: diffScopeNamespace
                ) {
                    guard state.diffScope != "uncommitted" else { return }
                    SoteriaHaptics.alignment()
                    withAnimation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion)) {
                        state.diffScope = "uncommitted"
                    }
                    Task { await state.refreshWorkspaceDiff(scope: "uncommitted") }
                }
                DiffScopePill(
                    title: "Branch",
                    active: state.diffScope == "branch",
                    namespace: diffScopeNamespace
                ) {
                    guard state.diffScope != "branch" else { return }
                    SoteriaHaptics.alignment()
                    withAnimation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion)) {
                        state.diffScope = "branch"
                    }
                    Task { await state.refreshWorkspaceDiff(scope: "branch") }
                }
            }
            .padding(4)
            .background(SoteriaTheme.well, in: Capsule())
            .padding(.horizontal, 12)
            .padding(.top, 12)
            .padding(.bottom, 12)

            // Summary card (+lines added / -lines removed / files changed)
            if let diff = state.displayedDiffReport {
                if state.diffScope != "agent" && !diff.isGit {
                    VStack(alignment: .leading, spacing: 6) {
                        Text("Not a Git repository")
                            .font(.system(size: 13, weight: .medium))
                            .foregroundStyle(SoteriaTheme.textPrimary)
                        Text("Initialize git in this folder to see added and removed line summaries.")
                            .font(.system(size: 12))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                    }
                    .padding(12)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(SoteriaTheme.well, in: RoundedRectangle(cornerRadius: SoteriaTheme.radiusWell, style: .continuous))
                    .padding(.horizontal, 14)
                } else {
                    VStack(alignment: .leading, spacing: 10) {
                        HStack(spacing: 8) {
                            Text("\(diff.fileCount) \(diff.fileCount == 1 ? "file" : "files")")
                                .font(.system(size: 12.5, weight: .semibold))
                                .foregroundStyle(SoteriaTheme.textPrimary)

                            Spacer()

                            DiffStatBadge(added: diff.totalAdded, removed: diff.totalRemoved)
                        }

                        if diff.truncated {
                            Text("Diff preview capped for smooth scrolling.")
                                .font(.system(size: 11))
                                .foregroundStyle(SoteriaTheme.textTertiary)
                        }

                        if !diff.files.isEmpty {
                            HStack(spacing: 8) {
                                Button {
                                    SoteriaHaptics.alignment()
                                    copyUnifiedPatch(diff)
                                } label: {
                                    HStack(spacing: 4) {
                                        Image(systemName: copiedDiff ? "checkmark" : "doc.on.doc")
                                            .font(.system(size: 10.5))
                                        Text(copiedDiff ? "Copied" : "Copy diff")
                                            .font(.system(size: 11.5, weight: .medium))
                                    }
                                    .foregroundStyle(SoteriaTheme.textSecondary)
                                    .padding(.horizontal, 10)
                                    .padding(.vertical, 5)
                                    .background(SoteriaTheme.chipFill, in: Capsule())
                                }
                                .buttonStyle(TactileButtonStyle(cornerRadius: 999, hoverFill: SoteriaTheme.hoverWash, pressedScale: 0.97))

                                Button {
                                    SoteriaHaptics.alignment()
                                    state.draftPrompt = "Review the current \(state.diffScope) changes in this project and highlight bugs or missing tests."
                                    Task { await state.sendDraft() }
                                } label: {
                                    HStack(spacing: 4) {
                                        Image(systemName: "sparkles")
                                            .font(.system(size: 10.5))
                                        Text("Review with Soteria")
                                            .font(.system(size: 11.5, weight: .medium))
                                    }
                                    .foregroundStyle(SoteriaTheme.teal)
                                    .padding(.horizontal, 10)
                                    .padding(.vertical, 5)
                                    .background(SoteriaTheme.tealWash, in: Capsule())
                                }
                                .buttonStyle(TactileButtonStyle(cornerRadius: 999, hoverFill: SoteriaTheme.hoverWash, pressedScale: 0.97))
                            }
                        }
                    }
                    .padding(12)
                    .background(SoteriaTheme.well, in: RoundedRectangle(cornerRadius: SoteriaTheme.radiusWell, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: SoteriaTheme.radiusWell, style: .continuous)
                            .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
                    )
                    .padding(.horizontal, 12)
                    .padding(.bottom, 12)

                    if diff.files.count > 4 {
                        HStack(spacing: 6) {
                            Image(systemName: "magnifyingglass")
                                .font(.system(size: 11))
                                .foregroundStyle(SoteriaTheme.textTertiary)
                            TextField("Filter files...", text: $filterText)
                                .textFieldStyle(.plain)
                                .font(.system(size: 12.5))
                        }
                        .padding(.horizontal, 10)
                        .padding(.vertical, 6)
                        .background(SoteriaTheme.well, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                        .padding(.horizontal, 14)
                        .padding(.bottom, 8)
                    }

                    if diff.files.isEmpty {
                        VStack(spacing: 6) {
                            Image(systemName: state.diffScope == "agent" ? "sparkles" : "checkmark.circle")
                                .font(.system(size: 20))
                                .foregroundStyle(state.diffScope == "agent" ? SoteriaTheme.textTertiary : SoteriaTheme.success)
                            Text(state.diffScope == "agent" ? "No agent edits in this thread yet" : "Working tree is clean")
                                .font(.system(size: 13, weight: .medium))
                                .foregroundStyle(SoteriaTheme.textSecondary)
                        }
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                        .padding(.top, 36)
                    } else {
                        ScrollView(.vertical, showsIndicators: false) {
                            VStack(spacing: 8) {
                                ForEach(filteredFiles) { file in
                                    DiffFileCard(
                                        root: diff.root,
                                        file: file,
                                        isExpanded: expandedFiles.contains(file.path)
                                    ) {
                                        withAnimation(SoteriaTheme.motion(SoteriaTheme.motionDisclosure, reduceMotion: reduceMotion)) {
                                            if expandedFiles.contains(file.path) {
                                                expandedFiles.remove(file.path)
                                            } else {
                                                expandedFiles.insert(file.path)
                                            }
                                        }
                                    }
                                }
                            }
                            .padding(.horizontal, 12)
                            .padding(.bottom, 14)
                        }
                        .onChange(of: state.displayedDiffReport?.files.first?.path) { _, firstPath in
                            if expandedFiles.isEmpty, let firstPath {
                                expandedFiles.insert(firstPath)
                            }
                        }
                        .onAppear {
                            if expandedFiles.isEmpty, let first = diff.files.first?.path {
                                expandedFiles.insert(first)
                            }
                        }
                    }
                }
            } else if state.isLoadingDiff {
                HStack(spacing: 8) {
                    ProgressView().controlSize(.small)
                    Text("Checking changes...")
                        .font(.system(size: 12.5))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                }
                .padding(20)
            }

            Spacer(minLength: 0)
        }
        .background(SoteriaTheme.sidebar.opacity(0.65))
    }

    private func copyUnifiedPatch(_ report: WorkspaceDiffReport) {
        var out: [String] = []
        for f in report.files {
            out.append("=== \(f.path) (+\(f.added) -\(f.removed)) ===")
            for h in f.hunks {
                out.append(h.header)
                for l in h.lines {
                    let prefix = l.kind == "add" ? "+" : (l.kind == "del" ? "-" : " ")
                    out.append("\(prefix)\(l.text)")
                }
            }
        }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(out.joined(separator: "\n"), forType: .string)
        copiedDiff = true
        DispatchQueue.main.asyncAfter(deadline: .now() + 1.4) { copiedDiff = false }
    }
}

struct DiffStatBadge: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let added: Int
    let removed: Int
    var compact: Bool = false

    private func formattedCount(_ count: Int) -> String {
        guard compact, count >= 1000 else {
            return String(count)
        }
        let thousands = Double(count) / 1000.0
        let formatted = String(format: "%.1f", thousands)
        let trimmed = formatted.hasSuffix(".0") ? String(formatted.dropLast(2)) : formatted
        return "\(trimmed)k"
    }

    var body: some View {
        HStack(spacing: compact ? 4 : 6) {
            if added > 0 || removed == 0 {
                Text("+\(formattedCount(added))")
                    .font(.system(size: compact ? 11 : 11.5, weight: .semibold, design: .monospaced))
                    .foregroundStyle(SoteriaTheme.diffAddInk)
                    .contentTransition(.numericText())
                    .lineLimit(1)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(SoteriaTheme.diffAddBg, in: Capsule())
            }
            if removed > 0 || added == 0 {
                Text("-\(formattedCount(removed))")
                    .font(.system(size: compact ? 11 : 11.5, weight: .semibold, design: .monospaced))
                    .foregroundStyle(SoteriaTheme.diffDelInk)
                    .contentTransition(.numericText())
                    .lineLimit(1)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(SoteriaTheme.diffDelBg, in: Capsule())
            }
        }
        .fixedSize(horizontal: true, vertical: false)
        .animation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion), value: added)
        .animation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion), value: removed)
    }
}

private struct DiffScopePill: View {
    let title: String
    let active: Bool
    let namespace: Namespace.ID
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Text(title)
                .font(.system(size: 12, weight: active ? .semibold : .medium))
                .foregroundStyle(active ? SoteriaTheme.textPrimary : SoteriaTheme.textSecondary)
                .frame(maxWidth: .infinity)
                .padding(.vertical, 5)
                .background {
                    if active {
                        Capsule()
                            .fill(SoteriaTheme.floating)
                            .overlay(
                                Capsule()
                                    .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
                            )
                            .matchedGeometryEffect(id: "diffScopeActiveCapsule", in: namespace)
                    }
                }
        }
        .buttonStyle(
            TactileButtonStyle(
                cornerRadius: 999,
                hoverFill: active ? nil : SoteriaTheme.hoverWash,
                pressedScale: 0.97
            )
        )
    }
}

private struct DiffFileCard: View {
    let root: String
    let file: DiffFileItem
    let isExpanded: Bool
    let onToggle: () -> Void
    @State private var hoveringHeader = false

    private var fileName: String {
        URL(fileURLWithPath: file.path).lastPathComponent
    }

    private var dirName: String {
        let dir = (file.path as NSString).deletingLastPathComponent
        return dir == "." ? "" : dir
    }

    private var statusColor: Color {
        switch file.status {
        case "A", "?": return SoteriaTheme.diffAddInk
        case "D": return SoteriaTheme.diffDelInk
        default: return SoteriaTheme.amber
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Button(action: onToggle) {
                HStack(spacing: 8) {
                    Image(systemName: isExpanded ? "chevron.down" : "chevron.right")
                        .font(.system(size: 9, weight: .semibold))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                        .frame(width: 10)

                    Text(file.status)
                        .font(.system(size: 10.5, weight: .bold, design: .monospaced))
                        .foregroundStyle(statusColor)
                        .frame(width: 14)

                    VStack(alignment: .leading, spacing: 1) {
                        Text(fileName)
                            .font(.system(size: 12.5, weight: .medium))
                            .foregroundStyle(SoteriaTheme.textPrimary)
                            .lineLimit(1)
                        if !dirName.isEmpty {
                            Text(dirName)
                                .font(.system(size: 10.5))
                                .foregroundStyle(SoteriaTheme.textTertiary)
                                .lineLimit(1)
                                .truncationMode(.head)
                        }
                    }

                    Spacer(minLength: 4)

                    if hoveringHeader && !root.isEmpty {
                        Button {
                            let full = URL(fileURLWithPath: root).appendingPathComponent(file.path).path
                            NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: full)])
                        } label: {
                            Image(systemName: "arrow.up.forward.square")
                                .font(.system(size: 11))
                        }
                        .buttonStyle(SoteriaIconButtonStyle(size: 20, cornerRadius: 5))
                        .help("Reveal in Finder")
                    }

                    HStack(spacing: 4) {
                        if file.added > 0 {
                            Text("+\(file.added)")
                                .font(.system(size: 11, weight: .semibold, design: .monospaced))
                                .foregroundStyle(SoteriaTheme.diffAddInk)
                                .contentTransition(.numericText())
                                .lineLimit(1)
                        }
                        if file.removed > 0 {
                            Text("-\(file.removed)")
                                .font(.system(size: 11, weight: .semibold, design: .monospaced))
                                .foregroundStyle(SoteriaTheme.diffDelInk)
                                .contentTransition(.numericText())
                                .lineLimit(1)
                        }
                    }
                    .fixedSize(horizontal: true, vertical: false)
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 8)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .onHover { hoveringHeader = $0 }

            if isExpanded, !file.hunks.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    VStack(alignment: .leading, spacing: 0) {
                        ForEach(file.hunks) { hunk in
                            Text(hunk.header)
                                .font(.system(size: 10.5, design: .monospaced))
                                .foregroundStyle(SoteriaTheme.textTertiary)
                                .padding(.horizontal, 10)
                                .padding(.vertical, 4)

                            ForEach(hunk.lines) { l in
                                HStack(spacing: 6) {
                                    Text(lineLabel(l))
                                        .font(.system(size: 10, design: .monospaced))
                                        .foregroundStyle(SoteriaTheme.textTertiary)
                                        .frame(width: 30, alignment: .trailing)

                                    Text(prefixChar(l.kind))
                                        .font(.system(size: 11, weight: .semibold, design: .monospaced))
                                        .foregroundStyle(textColor(l.kind))

                                    Text(l.text.isEmpty ? " " : l.text)
                                        .font(.system(size: 11, design: .monospaced))
                                        .foregroundStyle(textColor(l.kind))
                                        .textSelection(.enabled)
                                }
                                .padding(.horizontal, 8)
                                .padding(.vertical, 1.5)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .background(bgColor(l.kind))
                            }
                        }
                    }
                    .padding(.bottom, 6)
                }
                .background(SoteriaTheme.canvas.opacity(0.65))
            }
        }
        .background(
            SoteriaTheme.well,
            in: RoundedRectangle(cornerRadius: SoteriaTheme.radiusWell, style: .continuous)
        )
        .clipShape(RoundedRectangle(cornerRadius: SoteriaTheme.radiusWell, style: .continuous))
    }

    private func lineLabel(_ l: DiffLineItem) -> String {
        if let n = l.newLine { return "\(n)" }
        if let o = l.oldLine { return "\(o)" }
        return ""
    }

    private func prefixChar(_ kind: String) -> String {
        switch kind {
        case "add": return "+"
        case "del": return "-"
        default: return " "
        }
    }

    private func textColor(_ kind: String) -> Color {
        switch kind {
        case "add": return SoteriaTheme.diffAddInk
        case "del": return SoteriaTheme.diffDelInk
        default: return SoteriaTheme.textSecondary
        }
    }

    private func bgColor(_ kind: String) -> Color {
        switch kind {
        case "add": return SoteriaTheme.diffAddBg
        case "del": return SoteriaTheme.diffDelBg
        default: return Color.clear
        }
    }
}
