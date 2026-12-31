import AppKit
import Charts
import SwiftUI

private enum DisplaySegment: Identifiable {
    case single(TranscriptSegment)
    case controlGroup(id: String, controls: [ValidatedVisualBlock])

    var id: String {
        switch self {
        case .single(let seg): return seg.id
        case .controlGroup(let id, _): return id
        }
    }
}

private func groupDisplaySegments(_ segments: [TranscriptSegment]) -> [DisplaySegment] {
    var out: [DisplaySegment] = []
    var pendingControls: [ValidatedVisualBlock] = []

    func flushControls() {
        guard !pendingControls.isEmpty else { return }
        if pendingControls.count == 1 {
            out.append(.single(.visual(id: pendingControls[0].id, block: pendingControls[0])))
        } else {
            out.append(.controlGroup(id: "ctrlgrp-\(pendingControls[0].id)", controls: pendingControls))
        }
        pendingControls.removeAll(keepingCapacity: true)
    }

    for seg in segments {
        if case .visual(_, let blk) = seg, case .control = blk.kind {
            pendingControls.append(blk)
        } else {
            flushControls()
            out.append(.single(seg))
        }
    }
    flushControls()
    return out
}

struct MarkdownTranscriptView: View {
    let markdown: String
    let visualBlocks: [VisualBlock]
    var cacheKey: String? = nil
    var suppressedLocalImagePaths: Set<String> = []
    var imageBackends: [ImageBackendItem] = []
    var activeImageBackendID: String? = nil
    var onOpenPreview: ((FullscreenImagePreviewItem) -> Void)? = nil
    var onRegenerateWithBackend: ((ImageBackendItem) -> Void)? = nil
    var onControlInteraction: ((String, String, Any, Int) -> Void)? = nil
    var onInsertIntoComposer: ((String) -> Void)? = nil

    var body: some View {
        let parsed = TranscriptParseCache.shared.segments(
            cacheKey: cacheKey,
            markdown: markdown,
            attachedBlocks: visualBlocks
        )
        let grouped = groupDisplaySegments(parsed)
        VStack(alignment: .leading, spacing: 12) {
            ForEach(grouped) { entry in
                switch entry {
                case .controlGroup(_, let controls):
                    GroupedControlsCard(
                        controls: controls,
                        onControlInteraction: onControlInteraction,
                        onInsertIntoComposer: onInsertIntoComposer
                    )

                case .single(let seg):
                    renderSegment(seg)
                }
            }
        }
        .frame(maxWidth: SoteriaTheme.wideVisualWidth, alignment: .leading)
    }

    @ViewBuilder
    private func renderSegment(_ seg: TranscriptSegment) -> some View {
        switch seg {
        case .heading(_, let level, let text):
            inlineMarkdownText(text)
                .font(.system(size: level == 1 ? 17.5 : (level == 2 ? 15.5 : 14), weight: .semibold))
                .foregroundStyle(SoteriaTheme.textPrimary)
                .padding(.top, level <= 2 ? 8 : 4)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: SoteriaTheme.readableProseWidth, alignment: .leading)
                .textSelection(.enabled)

        case .paragraph(_, let text):
            inlineMarkdownText(text)
                .font(.system(size: 14))
                .lineSpacing(5)
                .foregroundStyle(SoteriaTheme.textPrimary)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: SoteriaTheme.readableProseWidth, alignment: .leading)
                .textSelection(.enabled)

        case .mathBlock(_, let latex):
            MathBlockCardView(latex: latex)
                .frame(maxWidth: SoteriaTheme.readableProseWidth, alignment: .leading)

        case .images(_, let items):
            let visible = items.filter { item in
                item.isRemoteHTTPS || !suppressedLocalImagePaths.contains(item.url)
            }
            if !visible.isEmpty {
                MarkdownImageGalleryView(
                    items: visible,
                    imageBackends: imageBackends,
                    activeImageBackendID: activeImageBackendID,
                    onOpenPreview: onOpenPreview,
                    onRegenerateWithBackend: onRegenerateWithBackend
                )
            }

        case .list(_, let ordered, let items):
            NestedMarkdownListView(ordered: ordered, items: items, depth: 0)
                .frame(maxWidth: SoteriaTheme.readableProseWidth, alignment: .leading)

        case .blockquote(_, let text):
            HStack(alignment: .top, spacing: 10) {
                RoundedRectangle(cornerRadius: 1.5, style: .continuous)
                    .fill(SoteriaTheme.teal.opacity(0.65))
                    .frame(width: 3)
                inlineMarkdownText(text)
                    .font(.system(size: 13.5))
                    .lineSpacing(4.5)
                    .foregroundStyle(SoteriaTheme.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
                    .textSelection(.enabled)
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
            .frame(maxWidth: SoteriaTheme.readableProseWidth, alignment: .leading)
            .background(
                SoteriaTheme.well.opacity(0.7),
                in: RoundedRectangle(cornerRadius: SoteriaTheme.radiusRow, style: .continuous)
            )

        case .divider:
            Rectangle()
                .fill(SoteriaTheme.subtleDivider)
                .frame(height: 1)
                .padding(.vertical, 4)

        case .code(_, let language, let code):
            NativeCodeBlockCard(language: language, filename: nil, code: code, highlightLines: [])

        case .table(_, let columns, let rows):
            NativeTableCard(title: nil, columns: columns, rows: rows)

        case .visual(_, let valid):
            ValidatedVisualBlockView(
                block: valid,
                onControlInteraction: onControlInteraction,
                onInsertIntoComposer: onInsertIntoComposer
            )

        case .visualLoading:
            HStack(spacing: 8) {
                ProgressView().controlSize(.small)
                Text("Rendering visual…")
                    .font(.system(size: 12.5))
                    .foregroundStyle(SoteriaTheme.textSecondary)
            }
            .padding(12)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(
                SoteriaTheme.well,
                in: RoundedRectangle(cornerRadius: SoteriaTheme.radiusWell, style: .continuous)
            )
            .overlay(
                RoundedRectangle(cornerRadius: SoteriaTheme.radiusWell, style: .continuous)
                    .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
            )

        case .fallback(_, let err):
            VisualFallbackCard(error: err)
        }
    }
}

private struct MathBlockCardView: View {
    let latex: String

    var body: some View {
        let formatted = MathTextFormatter.format(latex)
        Text(formatted)
            .font(.system(size: 15.5, design: .serif).italic())
            .foregroundStyle(SoteriaTheme.textPrimary)
            .multilineTextAlignment(.center)
            .fixedSize(horizontal: false, vertical: true)
            .textSelection(.enabled)
            .padding(.horizontal, 18)
            .padding(.vertical, 12)
            .frame(maxWidth: .infinity, alignment: .center)
            .background(
                SoteriaTheme.well,
                in: RoundedRectangle(cornerRadius: SoteriaTheme.radiusWell, style: .continuous)
            )
            .help(latex)
    }
}

// MARK: - Inline Markdown Styling (Tinted Inline Code + Clean Links + Inline Math)

func styledInlineMarkdown(_ raw: String) -> AttributedString {
    let mathNormalized = MathTextFormatter.renderInlineMath(in: raw)
    let options = AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
    guard var attr = try? AttributedString(markdown: mathNormalized, options: options) else {
        return AttributedString(mathNormalized)
    }
    for run in attr.runs {
        if let intent = run.inlinePresentationIntent, intent.contains(.code) {
            attr[run.range].font = .system(size: 12.5, design: .monospaced)
            attr[run.range].backgroundColor = SoteriaTheme.inlineCodeBg
        }
        if run.link != nil {
            attr[run.range].foregroundColor = SoteriaTheme.teal
            attr[run.range].underlineStyle = .single
        }
    }
    return attr
}

func inlineMarkdownText(_ raw: String) -> Text {
    Text(styledInlineMarkdown(raw))
}

// MARK: - Recursive Nested List View

private struct NestedMarkdownListView: View {
    let ordered: Bool
    let items: [MarkdownListItem]
    let depth: Int

    var body: some View {
        VStack(alignment: .leading, spacing: depth == 0 ? 6 : 4) {
            ForEach(Array(items.enumerated()), id: \.element.id) { idx, item in
                VStack(alignment: .leading, spacing: 4) {
                    HStack(alignment: .firstTextBaseline, spacing: 9) {
                        if let num = item.orderedIndex {
                            Text("\(num).")
                                .font(.system(size: 12.5, weight: .semibold, design: .monospaced))
                                .foregroundStyle(SoteriaTheme.textTertiary)
                                .frame(minWidth: 18, alignment: .trailing)
                        } else if ordered {
                            Text("\(idx + 1).")
                                .font(.system(size: 12.5, weight: .semibold, design: .monospaced))
                                .foregroundStyle(SoteriaTheme.textTertiary)
                                .frame(minWidth: 18, alignment: .trailing)
                        } else {
                            Circle()
                                .strokeBorder(depth == 0 ? Color.clear : SoteriaTheme.teal.opacity(0.75), lineWidth: 1.2)
                                .background(
                                    Circle().fill(depth == 0 ? SoteriaTheme.teal.opacity(0.8) : Color.clear)
                                )
                                .frame(width: 5, height: 5)
                                .offset(y: -2)
                                .frame(width: 14, alignment: .center)
                        }

                        inlineMarkdownText(item.text)
                            .font(.system(size: 14))
                            .lineSpacing(4.5)
                            .foregroundStyle(SoteriaTheme.textPrimary)
                            .fixedSize(horizontal: false, vertical: true)
                            .textSelection(.enabled)
                    }

                    if !item.children.isEmpty {
                        NestedMarkdownListView(
                            ordered: item.children.first?.orderedIndex != nil,
                            items: item.children,
                            depth: depth + 1
                        )
                        .padding(.leading, 22)
                    }
                }
            }
        }
        .padding(.leading, depth == 0 ? 2 : 0)
    }
}

// MARK: - Syntax Highlighter for Code Blocks

private enum CodeSyntaxHighlighter {
    private static let keywords: Set<String> = [
        "fn", "let", "mut", "pub", "struct", "enum", "impl", "trait", "match", "if", "else",
        "for", "while", "loop", "return", "use", "mod", "crate", "async", "await", "self",
        "func", "var", "class", "protocol", "import", "switch", "case", "guard", "throw",
        "try", "catch", "def", "from", "const", "function", "export", "type", "interface",
        "true", "false", "nil", "null", "None", "Some", "Ok", "Err", "in", "where",
    ]

    static func highlightLine(_ line: String) -> AttributedString {
        var result = AttributedString(line)
        let trimmed = line.trimmingCharacters(in: .whitespaces)
        if trimmed.hasPrefix("//") || trimmed.hasPrefix("#") || trimmed.hasPrefix("--") {
            result.foregroundColor = SoteriaTheme.syntaxComment
            return result
        }

        // Tokenize lightly across quotes, numbers, and identifier words
        var idx = line.startIndex
        while idx < line.endIndex {
            let ch = line[idx]
            if ch == "\"" || ch == "'" {
                let quote = ch
                var end = line.index(after: idx)
                while end < line.endIndex {
                    if line[end] == "\\" {
                        end = line.index(after: end)
                        if end < line.endIndex { end = line.index(after: end) }
                        continue
                    }
                    if line[end] == quote {
                        end = line.index(after: end)
                        break
                    }
                    end = line.index(after: end)
                }
                if let range = Range(idx..<end, in: result) {
                    result[range].foregroundColor = SoteriaTheme.syntaxString
                }
                idx = end
                continue
            }
            if ch.isNumber {
                var end = line.index(after: idx)
                while end < line.endIndex, (line[end].isNumber || line[end] == "." || line[end] == "_") {
                    end = line.index(after: end)
                }
                if let range = Range(idx..<end, in: result) {
                    result[range].foregroundColor = SoteriaTheme.syntaxNumber
                }
                idx = end
                continue
            }
            if ch.isLetter || ch == "_" {
                var end = line.index(after: idx)
                while end < line.endIndex, (line[end].isLetter || line[end].isNumber || line[end] == "_") {
                    end = line.index(after: end)
                }
                let word = String(line[idx..<end])
                if let range = Range(idx..<end, in: result) {
                    if keywords.contains(word) {
                        result[range].foregroundColor = SoteriaTheme.syntaxKeyword
                    } else if word.first?.isUppercase == true {
                        result[range].foregroundColor = SoteriaTheme.syntaxType
                    }
                }
                idx = end
                continue
            }
            idx = line.index(after: idx)
        }
        return result
    }
}

// MARK: - Native Structured Visual Component Registry

private struct ValidatedVisualBlockView: View {
    let block: ValidatedVisualBlock
    var onControlInteraction: ((String, String, Any, Int) -> Void)? = nil
    var onInsertIntoComposer: ((String) -> Void)? = nil

    var body: some View {
        switch block.kind {
        case .metric(let title, let items):
            MetricCardsView(title: title, items: items)
        case .table(let title, let cols, let rows):
            NativeTableCard(title: title, columns: cols, rows: rows)
        case .chart(let title, let chartType, let series, let points, let yLabel, let summary):
            NativeChartCard(title: title, chartType: chartType, series: series, points: points, yLabel: yLabel, summary: summary)
        case .code(let lang, let filename, let code, let hlLines):
            NativeCodeBlockCard(language: lang, filename: filename, code: code, highlightLines: hlLines)
        case .callout(let tone, let title, let bodyText):
            CalloutCardView(tone: tone, title: title, bodyText: bodyText)
        case .progress(let label, let status, let value, let detail):
            ProgressCardView(label: label, status: status, value: value, detail: detail)
        case .control(let ctrlType, let label, let action, let payloadValue, let options, let minV, let maxV, let stepV, let rev):
            InteractiveControlCard(
                blockID: block.id,
                controlType: ctrlType,
                label: label,
                action: action,
                payloadValue: payloadValue,
                options: options,
                minVal: minV,
                maxVal: maxV,
                stepVal: stepV,
                revision: rev,
                accessibilityHintText: block.accessibilitySummary,
                showInlineSubmitButton: true,
                onControlInteraction: onControlInteraction,
                onInsertIntoComposer: onInsertIntoComposer
            )
        case .diagram(let title, let direction, let nodes, let edges):
            NativeDiagramCard(title: title, direction: direction, nodes: nodes, edges: edges)
        }
    }
}

private struct NativeCodeBlockCard: View {
    let language: String
    let filename: String?
    let code: String
    let highlightLines: Set<Int>
    @State private var copied = false

    var body: some View {
        let lines = code.components(separatedBy: "\n")
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 8) {
                Text(filename ?? (language.isEmpty ? "Code" : language))
                    .font(.system(size: 11.5, weight: .medium, design: .monospaced))
                    .foregroundStyle(SoteriaTheme.textSecondary)
                if filename != nil && !language.isEmpty {
                    Text(language)
                        .font(.system(size: 10.5, design: .monospaced))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                        .padding(.horizontal, 6)
                        .padding(.vertical, 2)
                        .background(SoteriaTheme.chipFill, in: Capsule())
                }
                Spacer()
                Button {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(code, forType: .string)
                    copied = true
                    DispatchQueue.main.asyncAfter(deadline: .now() + 1.4) { copied = false }
                } label: {
                    HStack(spacing: 4) {
                        Image(systemName: copied ? "checkmark" : "doc.on.doc")
                            .font(.system(size: 10.5))
                        Text(copied ? "Copied" : "Copy")
                            .font(.system(size: 11, weight: .medium))
                    }
                    .foregroundStyle(copied ? SoteriaTheme.success : SoteriaTheme.textSecondary)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Copy \(language) code snippet")
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 8)

            Rectangle().fill(SoteriaTheme.subtleDivider).frame(height: 1)

            HorizontalPassThroughScrollView(showsIndicators: false) {
                VStack(alignment: .leading, spacing: 1) {
                    ForEach(Array(lines.enumerated()), id: \.offset) { idx, line in
                        let lineNo = idx + 1
                        HStack(spacing: 10) {
                            Text("\(lineNo)")
                                .font(.system(size: 10.5, design: .monospaced))
                                .foregroundStyle(SoteriaTheme.textTertiary.opacity(0.65))
                                .frame(minWidth: 22, alignment: .trailing)

                            let plainText = language.isEmpty || ["text", "txt", "plain", "plaintext", "output"].contains(language.lowercased())
                            Text(plainText ? AttributedString(line) : CodeSyntaxHighlighter.highlightLine(line))
                                .font(.system(size: 12.5, design: .monospaced))
                                .foregroundStyle(SoteriaTheme.textPrimary)
                                .textSelection(.enabled)
                        }
                        .padding(.horizontal, 10)
                        .padding(.vertical, 1)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(highlightLines.contains(lineNo) ? SoteriaTheme.tealWash.opacity(0.6) : Color.clear)
                    }
                }
                .padding(.vertical, 8)
            }
        }
        .background(
            SoteriaTheme.well,
            in: RoundedRectangle(cornerRadius: SoteriaTheme.radiusWell, style: .continuous)
        )
    }
}

private struct NativeTableCard: View {
    let title: String?
    let columns: [TableColumnSpec]
    let rows: [[String]]

    /// Estimates whether a column holds short labels/identifiers vs longer prose.
    private func isCompactColumn(_ col: TableColumnSpec) -> Bool {
        let maxLen = rows.reduce(col.label.count) { best, row in
            guard col.index < row.count else { return best }
            return max(best, row[col.index].count)
        }
        return maxLen <= 24
    }

    private func tableRows(horizontalScroll: Bool) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            // Header row
            HStack(alignment: .top, spacing: 14) {
                ForEach(columns) { col in
                    let compact = isCompactColumn(col)
                    Text(col.label)
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(SoteriaTheme.textSecondary)
                        .multilineTextAlignment(textAlignment(col.align))
                        .fixedSize(horizontal: false, vertical: true)
                        .frame(
                            minWidth: horizontalScroll ? (compact ? 96 : 190) : (compact ? 56 : 0),
                            maxWidth: horizontalScroll ? (compact ? 160 : 280) : .infinity,
                            alignment: swiftAlignment(col.align)
                        )
                }
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 10)
            .background(SoteriaTheme.hoverWash)

            Rectangle()
                .fill(SoteriaTheme.hairlineBorder)
                .frame(height: 1)

            // Data rows — HStack(alignment: .top) inside VStack always measures wrapped multi-line height accurately.
            ForEach(Array(rows.enumerated()), id: \.offset) { rIdx, row in
                HStack(alignment: .top, spacing: 14) {
                    ForEach(columns) { col in
                        let compact = isCompactColumn(col)
                        let cell = col.index < row.count ? row[col.index] : ""
                        inlineMarkdownText(cell)
                            .font(.system(size: 12.5))
                            .lineSpacing(2.5)
                            .foregroundStyle(SoteriaTheme.textPrimary)
                            .multilineTextAlignment(textAlignment(col.align))
                            .fixedSize(horizontal: false, vertical: true)
                            .frame(
                                minWidth: horizontalScroll ? (compact ? 96 : 190) : (compact ? 56 : 0),
                                maxWidth: horizontalScroll ? (compact ? 160 : 280) : .infinity,
                                alignment: swiftAlignment(col.align)
                            )
                            .textSelection(.enabled)
                    }
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 9)

                if rIdx < rows.count - 1 {
                    Rectangle()
                        .fill(SoteriaTheme.subtleDivider)
                        .frame(height: 1)
                        .padding(.horizontal, 14)
                }
            }
        }
        .frame(maxWidth: horizontalScroll ? nil : .infinity, alignment: .leading)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if let title, !title.isEmpty {
                Text(title)
                    .font(.system(size: 13.5, weight: .semibold))
                    .foregroundStyle(SoteriaTheme.textPrimary)
            }

            Group {
                if columns.count > 4 {
                    HorizontalPassThroughScrollView(showsIndicators: true) {
                        tableRows(horizontalScroll: true)
                    }
                } else {
                    tableRows(horizontalScroll: false)
                }
            }
            .background(
                SoteriaTheme.well,
                in: RoundedRectangle(cornerRadius: SoteriaTheme.radiusWell, style: .continuous)
            )
            .clipShape(RoundedRectangle(cornerRadius: SoteriaTheme.radiusWell, style: .continuous))
        }
    }

    private func swiftAlignment(_ a: TableColumnAlignment) -> Alignment {
        switch a {
        case .center: return .center
        case .right: return .trailing
        case .left: return .leading
        }
    }

    private func textAlignment(_ a: TableColumnAlignment) -> TextAlignment {
        switch a {
        case .center: return .center
        case .right: return .trailing
        case .left: return .leading
        }
    }
}

private struct MetricCardsView: View {
    let title: String?
    let items: [MetricItemData]

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if let title, !title.isEmpty {
                Text(title)
                    .font(.system(size: 13.5, weight: .semibold))
                    .foregroundStyle(SoteriaTheme.textPrimary)
            }
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 185, maximum: 260), spacing: 12)], spacing: 12) {
                ForEach(items) { item in
                    VStack(alignment: .leading, spacing: 5) {
                        Text(item.label.uppercased())
                            .font(.system(size: 10.5, weight: .semibold))
                            .tracking(0.3)
                            .foregroundStyle(SoteriaTheme.textTertiary)
                            .lineLimit(1)
                        Text(item.value)
                            .font(.system(size: 21, weight: .semibold, design: .rounded))
                            .monospacedDigit()
                            .foregroundStyle(SoteriaTheme.textPrimary)
                            .lineLimit(1)
                            .minimumScaleFactor(0.75)
                        if let delta = item.delta, !delta.isEmpty {
                            Text(delta)
                                .font(.system(size: 11, weight: .semibold))
                                .foregroundStyle(toneInk(item.tone))
                                .padding(.horizontal, 7)
                                .padding(.vertical, 2)
                                .background(toneBg(item.tone), in: Capsule())
                                .lineLimit(1)
                        }
                        if let cap = item.caption, !cap.isEmpty {
                            Text(cap)
                                .font(.system(size: 11.5))
                                .foregroundStyle(SoteriaTheme.textSecondary)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                    .padding(12)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(
                        SoteriaTheme.cardSurface,
                        in: RoundedRectangle(cornerRadius: SoteriaTheme.radiusWell, style: .continuous)
                    )
                    .accessibilityElement(children: .combine)
                    .accessibilityLabel("\(item.label): \(item.value)")
                }
            }
        }
    }

    private func toneInk(_ tone: String) -> Color {
        switch tone.lowercased() {
        case "positive", "success", "add": return SoteriaTheme.success
        case "negative", "danger", "error", "remove": return SoteriaTheme.vermilion
        case "warning": return SoteriaTheme.amber
        default: return SoteriaTheme.teal
        }
    }

    private func toneBg(_ tone: String) -> Color {
        switch tone.lowercased() {
        case "positive", "success", "add": return SoteriaTheme.successWash
        case "negative", "danger", "error", "remove": return SoteriaTheme.vermilionWash
        case "warning": return SoteriaTheme.amberWash
        default: return SoteriaTheme.tealWash
        }
    }
}

private struct NativeChartCard: View {
    let title: String?
    let chartType: String
    let series: [ChartSeriesSpec]
    let points: [ChartPointData]
    let yLabel: String?
    let summary: String

    @State private var hoveredLabel: String?

    private var palette: [Color] {
        [
            SoteriaTheme.accent,
            SoteriaTheme.secondarySeries,
            SoteriaTheme.warning,
            SoteriaTheme.danger,
            SoteriaTheme.success,
            SoteriaTheme.syntaxType,
            SoteriaTheme.textTertiary,
        ]
    }

    private var hoveredPoints: [ChartPointData] {
        guard let hoveredLabel else { return [] }
        return points.filter { $0.xLabel == hoveredLabel }
    }

    private var isRadial: Bool { chartType == "donut" || chartType == "pie" }

    @ViewBuilder
    private var chartHeader: some View {
        HStack(spacing: 8) {
            if let title, !title.isEmpty {
                Text(title)
                    .font(.system(size: 13.5, weight: .semibold))
                    .foregroundStyle(SoteriaTheme.textPrimary)
            }
            Spacer()
            if !hoveredPoints.isEmpty {
                HStack(spacing: 6) {
                    Text(hoveredLabel ?? "")
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(SoteriaTheme.textPrimary)
                    ForEach(hoveredPoints.prefix(3)) { pt in
                        Text(series.count > 1 ? "\(pt.series): \(formatChartVal(pt.value))" : formatChartVal(pt.value))
                            .font(.system(size: 11, design: .monospaced))
                            .foregroundStyle(SoteriaTheme.teal)
                    }
                }
                .padding(.horizontal, 8)
                .padding(.vertical, 3)
                .background(SoteriaTheme.floating, in: Capsule())
                .overlay(Capsule().strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 0.8))
                .lineLimit(1)
            } else if let yLabel, !yLabel.isEmpty {
                Text(yLabel)
                    .font(.system(size: 11))
                    .foregroundStyle(SoteriaTheme.textTertiary)
            }
        }
    }

    private var legendLabels: [String] {
        isRadial ? Array(Set(points.map(\.xLabel))).sorted() : series.map(\.label)
    }

    @ViewBuilder
    private var chartLegendView: some View {
        let labels = legendLabels
        HStack(spacing: 12) {
            ForEach(Array(labels.enumerated()), id: \.offset) { idx, lbl in
                HStack(spacing: 5) {
                    Circle()
                        .fill(palette[idx % palette.count])
                        .frame(width: 7, height: 7)
                    Text(lbl)
                        .font(.system(size: 11))
                        .foregroundStyle(SoteriaTheme.textSecondary)
                        .lineLimit(1)
                }
            }
        }
    }

    private var numericData: [NumericChartPoint]? {
        isRadial ? nil : VisualChartHelpers.numericPoints(from: points)
    }

    private var isDenseSeries: Bool {
        if let nd = numericData {
            return Set(nd.map(\.xValue)).count > 15
        }
        return Set(points.map(\.xLabel)).count > 15
    }

    @ViewBuilder
    private func chartHoverOverlay(proxy: ChartProxy) -> some View {
        if !isRadial {
            GeometryReader { geo in
                Rectangle()
                    .fill(Color.clear)
                    .contentShape(Rectangle())
                    .onContinuousHover { phase in
                        switch phase {
                        case .active(let loc):
                            if let plotAnchor = proxy.plotFrame {
                                let origin = geo[plotAnchor].origin
                                let xPos = loc.x - origin.x
                                if xPos >= 0 {
                                    if let nd = numericData, let xVal: Double = proxy.value(atX: xPos) {
                                        let nearest = nd.min(by: { abs($0.xValue - xVal) < abs($1.xValue - xVal) })
                                        hoveredLabel = nearest?.xLabel
                                        return
                                    } else if let label: String = proxy.value(atX: xPos) {
                                        hoveredLabel = label
                                        return
                                    }
                                }
                            }
                            hoveredLabel = nil
                        case .ended:
                            hoveredLabel = nil
                        }
                    }
            }
        }
    }

    @ViewBuilder
    private var chartPlotView: some View {
        if let nd = numericData {
            Chart(nd) { pt in
                switch chartType {
                case "line":
                    LineMark(
                        x: .value("X", pt.xValue),
                        y: .value(pt.series, pt.value)
                    )
                    .foregroundStyle(by: .value("Series", pt.series))
                    .lineStyle(StrokeStyle(lineWidth: 2, lineCap: .round, lineJoin: .round))
                    .interpolationMethod(.catmullRom)
                    if !isDenseSeries || hoveredLabel == pt.xLabel {
                        PointMark(
                            x: .value("X", pt.xValue),
                            y: .value(pt.series, pt.value)
                        )
                        .foregroundStyle(by: .value("Series", pt.series))
                        .symbolSize(hoveredLabel == pt.xLabel ? 46 : 26)
                    }
                case "area":
                    AreaMark(
                        x: .value("X", pt.xValue),
                        y: .value(pt.series, pt.value)
                    )
                    .foregroundStyle(by: .value("Series", pt.series))
                    .opacity(0.20)
                    LineMark(
                        x: .value("X", pt.xValue),
                        y: .value(pt.series, pt.value)
                    )
                    .foregroundStyle(by: .value("Series", pt.series))
                    .lineStyle(StrokeStyle(lineWidth: 2, lineCap: .round, lineJoin: .round))
                default:
                    BarMark(
                        x: .value("X", pt.xValue),
                        y: .value(pt.series, pt.value)
                    )
                    .cornerRadius(4)
                    .foregroundStyle(by: .value("Series", pt.series))
                }
            }
            .chartForegroundStyleScale(range: palette)
            .chartXAxis {
                AxisMarks(values: .automatic(desiredCount: 6)) { _ in
                    AxisValueLabel()
                        .font(.system(size: 10.5, design: .monospaced))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                }
            }
            .chartYAxis {
                AxisMarks(values: .automatic(desiredCount: 5)) { _ in
                    AxisGridLine(stroke: StrokeStyle(lineWidth: 0.5))
                        .foregroundStyle(SoteriaTheme.subtleDivider)
                    AxisValueLabel()
                        .font(.system(size: 10.5, design: .monospaced))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                }
            }
            .chartLegend(.hidden)
            .chartOverlay { proxy in
                chartHoverOverlay(proxy: proxy)
            }
        } else {
            Chart(points) { pt in
                switch chartType {
                case "line":
                    LineMark(
                        x: .value("Category", pt.xLabel),
                        y: .value(pt.series, pt.value)
                    )
                    .foregroundStyle(by: .value("Series", pt.series))
                    .lineStyle(StrokeStyle(lineWidth: 2, lineCap: .round, lineJoin: .round))
                    .interpolationMethod(.catmullRom)
                    if !isDenseSeries || hoveredLabel == pt.xLabel {
                        PointMark(
                            x: .value("Category", pt.xLabel),
                            y: .value(pt.series, pt.value)
                        )
                        .foregroundStyle(by: .value("Series", pt.series))
                        .symbolSize(hoveredLabel == pt.xLabel ? 46 : 26)
                    }
                case "area":
                    AreaMark(
                        x: .value("Category", pt.xLabel),
                        y: .value(pt.series, pt.value)
                    )
                    .foregroundStyle(by: .value("Series", pt.series))
                    .opacity(0.20)
                    LineMark(
                        x: .value("Category", pt.xLabel),
                        y: .value(pt.series, pt.value)
                    )
                    .foregroundStyle(by: .value("Series", pt.series))
                case "donut", "pie":
                    SectorMark(
                        angle: .value(pt.series, pt.value),
                        innerRadius: .ratio(chartType == "donut" ? 0.56 : 0.0),
                        angularInset: 1.5
                    )
                    .cornerRadius(4)
                    .foregroundStyle(by: .value("Category", pt.xLabel))
                default:
                    BarMark(
                        x: .value("Category", pt.xLabel),
                        y: .value(pt.series, pt.value)
                    )
                    .cornerRadius(5)
                    .foregroundStyle(by: .value("Series", pt.series))
                }
            }
            .chartForegroundStyleScale(range: palette)
            .chartXAxis {
                AxisMarks(values: .automatic(desiredCount: 6)) { _ in
                    AxisValueLabel()
                        .font(.system(size: 10.5))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                }
            }
            .chartYAxis {
                AxisMarks(values: .automatic(desiredCount: 5)) { _ in
                    AxisGridLine(stroke: StrokeStyle(lineWidth: 0.5))
                        .foregroundStyle(SoteriaTheme.subtleDivider)
                    AxisValueLabel()
                        .font(.system(size: 10.5, design: .monospaced))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                }
            }
            .chartLegend(.hidden)
            .chartOverlay { proxy in
                chartHoverOverlay(proxy: proxy)
            }
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            chartHeader

            chartPlotView
                .frame(height: 214)
                .accessibilityLabel(summary)

            if series.count > 1 || isRadial {
                chartLegendView
                    .padding(.top, 2)
            }
        }
        .padding(14)
        .background(
            SoteriaTheme.cardSurface,
            in: RoundedRectangle(cornerRadius: SoteriaTheme.radiusWell, style: .continuous)
        )
    }

    private func formatChartVal(_ val: Double) -> String {
        if val.rounded() == val && abs(val) < 1_000_000 {
            return String(format: "%.0f", val)
        }
        return String(format: "%.1f", val)
    }
}

private struct CalloutCardView: View {
    let tone: String
    let title: String?
    let bodyText: String

    private var iconName: String {
        switch tone {
        case "warning": return "exclamationmark.triangle.fill"
        case "error", "danger": return "xmark.circle.fill"
        case "success": return "checkmark.circle.fill"
        case "tip": return "lightbulb.fill"
        default: return "info.circle.fill"
        }
    }

    private var ink: Color {
        switch tone {
        case "warning": return SoteriaTheme.amber
        case "error", "danger": return SoteriaTheme.vermilion
        case "success": return SoteriaTheme.success
        default: return SoteriaTheme.teal
        }
    }

    private var bg: Color {
        switch tone {
        case "warning": return SoteriaTheme.amberWash
        case "error", "danger": return SoteriaTheme.vermilionWash
        case "success": return SoteriaTheme.successWash
        default: return SoteriaTheme.tealWash
        }
    }

    var body: some View {
        HStack(alignment: .top, spacing: 10) {
            RoundedRectangle(cornerRadius: 2, style: .continuous)
                .fill(ink)
                .frame(width: 3)

            Image(systemName: iconName)
                .font(.system(size: 13))
                .foregroundStyle(ink)
                .padding(.top, 2)

            VStack(alignment: .leading, spacing: 4) {
                if let title, !title.isEmpty {
                    Text(title)
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(ink)
                }
                inlineMarkdownText(bodyText)
                    .font(.system(size: 13.5))
                    .lineSpacing(4)
                    .foregroundStyle(SoteriaTheme.textPrimary)
                    .fixedSize(horizontal: false, vertical: true)
                    .textSelection(.enabled)
            }
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(bg, in: RoundedRectangle(cornerRadius: SoteriaTheme.radiusWell, style: .continuous))
        .accessibilityElement(children: .combine)
    }
}

private struct ProgressCardView: View {
    let label: String
    let status: String
    let value: Double?
    let detail: String?

    private var statusColor: Color {
        switch status {
        case "completed": return SoteriaTheme.success
        case "failed": return SoteriaTheme.vermilion
        case "queued": return SoteriaTheme.textTertiary
        default: return SoteriaTheme.teal
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                Text(label)
                    .font(.system(size: 13, weight: .medium))
                    .foregroundStyle(SoteriaTheme.textPrimary)
                Spacer()
                Text(status.capitalized)
                    .font(.system(size: 10.5, weight: .semibold))
                    .foregroundStyle(statusColor)
                    .padding(.horizontal, 7)
                    .padding(.vertical, 2)
                    .background(SoteriaTheme.chipFill, in: Capsule())
                if let value {
                    Text("\(Int((value * 100).rounded()))%")
                        .font(.system(size: 12, weight: .medium, design: .monospaced))
                        .foregroundStyle(SoteriaTheme.textSecondary)
                }
            }
            if let value {
                ProgressView(value: value)
                    .tint(statusColor)
            } else if status != "completed" && status != "failed" {
                ProgressView()
                    .controlSize(.small)
            }
            if let detail, !detail.isEmpty {
                Text(detail)
                    .font(.system(size: 12))
                    .foregroundStyle(SoteriaTheme.textTertiary)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .padding(12)
        .background(
            SoteriaTheme.cardSurface,
            in: RoundedRectangle(cornerRadius: SoteriaTheme.radiusWell, style: .continuous)
        )
        .accessibilityElement(children: .combine)
        .accessibilityLabel("\(label), \(status)")
        .accessibilityValue(value.map { "\(Int(($0 * 100).rounded())) percent" } ?? "")
    }
}

private struct GroupedControlsCard: View {
    let controls: [ValidatedVisualBlock]
    var onControlInteraction: ((String, String, Any, Int) -> Void)? = nil
    var onInsertIntoComposer: ((String) -> Void)? = nil

    private var hasButtonSibling: Bool {
        controls.contains { block in
            if case .control(let ctrlType, _, _, _, _, _, _, _, _) = block.kind {
                return ctrlType == "button"
            }
            return false
        }
    }

    var body: some View {
        VStack(spacing: 0) {
            ForEach(Array(controls.enumerated()), id: \.element.id) { idx, block in
                if idx > 0 {
                    Rectangle()
                        .fill(SoteriaTheme.subtleDivider)
                        .frame(height: 1)
                        .padding(.horizontal, 12)
                }
                if case .control(let ctrlType, let label, let action, let payloadValue, let options, let minV, let maxV, let stepV, let rev) = block.kind {
                    InteractiveControlCard(
                        blockID: block.id,
                        controlType: ctrlType,
                        label: label,
                        action: action,
                        payloadValue: payloadValue,
                        options: options,
                        minVal: minV,
                        maxVal: maxV,
                        stepVal: stepV,
                        revision: rev,
                        accessibilityHintText: block.accessibilitySummary,
                        embeddedInGroup: true,
                        showInlineSubmitButton: !hasButtonSibling,
                        onControlInteraction: onControlInteraction,
                        onInsertIntoComposer: onInsertIntoComposer
                    )
                }
            }
        }
        .background(
            SoteriaTheme.cardSurface,
            in: RoundedRectangle(cornerRadius: SoteriaTheme.radiusWell, style: .continuous)
        )
    }
}

private struct InteractiveControlCard: View {
    let blockID: String
    let controlType: String
    let label: String
    let action: String
    let payloadValue: String
    let options: [String]
    let minVal: Double
    let maxVal: Double
    let stepVal: Double
    let revision: Int
    let accessibilityHintText: String?
    var embeddedInGroup: Bool = false
    var showInlineSubmitButton: Bool = true
    var onControlInteraction: ((String, String, Any, Int) -> Void)? = nil
    var onInsertIntoComposer: ((String) -> Void)? = nil

    @State private var selectState: SelectControlState? = nil
    @State private var toggleValue: Bool = false
    @State private var sliderValue: Double = 0
    @State private var didTrigger: Bool = false

    var body: some View {
        HStack(spacing: 12) {
            if controlType == "select", !options.isEmpty {
                let currentSelection = selectState?.selectedOption
                    ?? VisualBlockValidator.resolveSelectDefault(payloadValue, in: options)
                Text(label)
                    .font(.system(size: 13, weight: .medium))
                    .foregroundStyle(SoteriaTheme.textPrimary)
                Spacer()
                HStack(spacing: 8) {
                    Menu {
                        ForEach(options, id: \.self) { opt in
                            Button {
                                var current = selectState ?? SelectControlState(options: options, initialValue: payloadValue, action: action)
                                current.select(opt)
                                selectState = current
                                didTrigger = false
                            } label: {
                                if opt == currentSelection {
                                    Label(opt, systemImage: "checkmark")
                                } else {
                                    Text(opt)
                                }
                            }
                        }
                    } label: {
                        HStack(spacing: 6) {
                            Text(currentSelection)
                                .font(.system(size: 12.5))
                                .foregroundStyle(SoteriaTheme.textPrimary)
                                .lineLimit(1)
                            Image(systemName: "chevron.up.chevron.down")
                                .font(.system(size: 9.5, weight: .semibold))
                                .foregroundStyle(SoteriaTheme.textSecondary)
                        }
                        .padding(.horizontal, 10)
                        .padding(.vertical, 5)
                        .frame(maxWidth: 210, alignment: .leading)
                        .background(
                            SoteriaTheme.well,
                            in: RoundedRectangle(cornerRadius: 7, style: .continuous)
                        )
                        .overlay(
                            RoundedRectangle(cornerRadius: 7, style: .continuous)
                                .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
                        )
                    }
                    .menuStyle(.borderlessButton)
                    .accessibilityLabel(label)
                    .accessibilityValue(currentSelection)

                    if showInlineSubmitButton {
                        let isAskAction = (action == "ask_followup")
                        Button {
                            var current = selectState ?? SelectControlState(options: options, initialValue: payloadValue, action: action)
                            if NSEvent.modifierFlags.contains(.option), let onInsertIntoComposer {
                                if !current.selectedOption.isEmpty {
                                    onInsertIntoComposer(current.selectedOption)
                                }
                            } else if let submission = current.submit() {
                                selectState = current
                                didTrigger = true
                                onControlInteraction?(blockID, submission.action, submission.value, revision)
                            }
                        } label: {
                            Text(didTrigger ? "Sent" : (isAskAction ? "Ask" : "Run"))
                                .font(.system(size: 12, weight: .medium))
                                .foregroundStyle(SoteriaTheme.invertedInk)
                                .padding(.horizontal, 11)
                                .padding(.vertical, 5)
                                .background(SoteriaTheme.sendButton, in: Capsule())
                        }
                        .buttonStyle(.plain)
                        .help(isAskAction ? "Ask with selected option (⌥-click to insert into composer)" : "Run with selected option (⌥-click to insert into composer)")
                        .accessibilityHint(accessibilityHintText ?? "Submits selected option for \(label)")
                    }
                }
            } else if controlType == "toggle" {
                Toggle(label, isOn: $toggleValue)
                    .toggleStyle(.switch)
                    .tint(SoteriaTheme.teal)
                    .foregroundStyle(SoteriaTheme.textPrimary)
                    .font(.system(size: 13, weight: .medium))
                    .onAppear { toggleValue = (payloadValue == "true") }
                    .onChange(of: toggleValue) { _, newVal in
                        onControlInteraction?(blockID, action, newVal, revision)
                    }
            } else if controlType == "slider" {
                VStack(alignment: .leading, spacing: 4) {
                    HStack {
                        Text(label)
                            .font(.system(size: 13, weight: .medium))
                            .foregroundStyle(SoteriaTheme.textPrimary)
                        Spacer()
                        Text(String(format: stepVal < 1 ? "%.1f" : "%.0f", sliderValue))
                            .font(.system(size: 12, design: .monospaced))
                            .monospacedDigit()
                            .foregroundStyle(SoteriaTheme.textSecondary)
                    }
                    Slider(value: $sliderValue, in: minVal...maxVal, step: stepVal) { editing in
                        if !editing {
                            onControlInteraction?(blockID, action, sliderValue, revision)
                        }
                    }
                    .tint(SoteriaTheme.teal)
                }
                .onAppear {
                    sliderValue = Double(payloadValue) ?? minVal
                }
            } else {
                Text(label)
                    .font(.system(size: 13, weight: .medium))
                    .foregroundStyle(SoteriaTheme.textPrimary)
                Spacer()
                Button {
                    didTrigger = true
                    onControlInteraction?(blockID, action, payloadValue, revision)
                } label: {
                    HStack(spacing: 5) {
                        Image(systemName: didTrigger ? "checkmark.circle.fill" : "arrow.up.right.circle.fill")
                            .font(.system(size: 12.5))
                        Text(didTrigger ? "Done" : label)
                            .font(.system(size: 12.5, weight: .medium))
                    }
                    .foregroundStyle(SoteriaTheme.invertedInk)
                    .padding(.horizontal, 13)
                    .padding(.vertical, 6)
                    .background(SoteriaTheme.sendButton, in: Capsule())
                }
                .buttonStyle(.plain)
                .accessibilityHint(accessibilityHintText ?? "Runs \(action)")
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, embeddedInGroup ? 10 : 12)
        .background {
            if !embeddedInGroup {
                RoundedRectangle(cornerRadius: SoteriaTheme.radiusWell, style: .continuous)
                    .fill(SoteriaTheme.cardSurface)
            }
        }
    }
}

private struct NativeDiagramCard: View {
    let title: String?
    let direction: String
    let nodes: [DiagramNodeData]
    let edges: [DiagramEdgeData]

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if let title, !title.isEmpty {
                Text(title)
                    .font(.system(size: 13.5, weight: .semibold))
                    .foregroundStyle(SoteriaTheme.textPrimary)
            }

            Group {
                if direction == "vertical" {
                    VStack(alignment: .leading, spacing: 8) {
                        ForEach(Array(nodes.enumerated()), id: \.element.id) { idx, node in
                            DiagramNodeTile(node: node)
                            if idx < nodes.count - 1 {
                                let edgeLabel = edges.first(where: { $0.from == node.id })?.label
                                HStack(spacing: 6) {
                                    Image(systemName: "arrow.down")
                                        .font(.system(size: 11, weight: .semibold))
                                        .foregroundStyle(SoteriaTheme.teal)
                                    if let edgeLabel, !edgeLabel.isEmpty {
                                        Text(edgeLabel)
                                            .font(.system(size: 11))
                                            .foregroundStyle(SoteriaTheme.textTertiary)
                                    }
                                }
                                .padding(.leading, 14)
                            }
                        }
                    }
                    .padding(12)
                } else {
                    HorizontalPassThroughScrollView(showsIndicators: true) {
                        HStack(spacing: 10) {
                            ForEach(Array(nodes.enumerated()), id: \.element.id) { idx, node in
                                DiagramNodeTile(node: node)
                                if idx < nodes.count - 1 {
                                    let edgeLabel = edges.first(where: { $0.from == node.id })?.label
                                    VStack(spacing: 2) {
                                        if let edgeLabel, !edgeLabel.isEmpty {
                                            Text(edgeLabel)
                                                .font(.system(size: 10))
                                                .foregroundStyle(SoteriaTheme.textTertiary)
                                        }
                                        Image(systemName: "arrow.right")
                                            .font(.system(size: 11, weight: .semibold))
                                            .foregroundStyle(SoteriaTheme.teal)
                                    }
                                }
                            }
                        }
                        .padding(12)
                    }
                }
            }
            .background(
                SoteriaTheme.well,
                in: RoundedRectangle(cornerRadius: SoteriaTheme.radiusWell, style: .continuous)
            )
        }
    }
}

private struct DiagramNodeTile: View {
    let node: DiagramNodeData

    var body: some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(node.label)
                .font(.system(size: 12.5, weight: .semibold))
                .foregroundStyle(SoteriaTheme.textPrimary)
            if let sub = node.subtitle, !sub.isEmpty {
                Text(sub)
                    .font(.system(size: 11))
                    .foregroundStyle(SoteriaTheme.textSecondary)
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 9)
        .background(
            SoteriaTheme.cardSurface,
            in: RoundedRectangle(cornerRadius: SoteriaTheme.radiusRow, style: .continuous)
        )
        .overlay(
            RoundedRectangle(cornerRadius: SoteriaTheme.radiusRow, style: .continuous)
                .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
        )
    }
}

private struct VisualFallbackCard: View {
    let error: VisualFallbackError

    var body: some View {
        HStack(spacing: 8) {
            Image(systemName: "square.dashed")
                .font(.system(size: 12.5))
                .foregroundStyle(SoteriaTheme.textTertiary)
            Text("Unsupported visual block (\(error.componentName)): \(error.reason)")
                .font(.system(size: 12.5))
                .foregroundStyle(SoteriaTheme.textSecondary)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(10)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            SoteriaTheme.well,
            in: RoundedRectangle(cornerRadius: SoteriaTheme.radiusWell, style: .continuous)
        )
        .overlay(
            RoundedRectangle(cornerRadius: SoteriaTheme.radiusWell, style: .continuous)
                .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
        )
    }
}
