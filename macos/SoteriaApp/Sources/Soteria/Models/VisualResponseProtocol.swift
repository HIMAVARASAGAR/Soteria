import Foundation

public enum VisualEngineLimits {
    public static let protocolVersion = "1.0"
    public static let maxIDLength = 128
    public static let maxTitleLength = 120
    public static let maxLabelLength = 80
    public static let maxShortTextLength = 240
    public static let maxCellLength = 500
    public static let maxChartPoints = 200
    public static let maxChartSeries = 8
    public static let maxChartMagnitude = 1e12
    public static let maxTableColumns = 20
    public static let maxTableRows = 200
    public static let maxMetricItems = 24
    public static let maxDiagramNodes = 60
    public static let maxDiagramEdges = 120
    public static let maxControlOptions = 50
    public static let maxTextBytes = 64 * 1024
    public static let maxCalloutBytes = 8 * 1024

    public static let allowedActions: Set<String> = [
        "ask_followup",
        "refresh_diff",
        "set_diff_scope",
        "open_diff_drawer",
        "open_system_settings",
        "select_option",
        "update_slider",
    ]

    public static let allowedSettingsTargets: Set<String> = [
        "screen_recording",
        "accessibility",
        "microphone",
    ]
}

public enum VisualComponentKind: Equatable {
    case metric
    case table
    case chart
    case code
    case callout
    case progress
    case control
    case diagram
    case unsupported(String)

    public init(raw: String) {
        switch raw.lowercased() {
        case "metric": self = .metric
        case "table": self = .table
        case "chart": self = .chart
        case "code": self = .code
        case "callout": self = .callout
        case "progress": self = .progress
        case "control": self = .control
        case "diagram": self = .diagram
        default: self = .unsupported(raw)
        }
    }

    public var rawName: String {
        switch self {
        case .metric: return "metric"
        case .table: return "table"
        case .chart: return "chart"
        case .code: return "code"
        case .callout: return "callout"
        case .progress: return "progress"
        case .control: return "control"
        case .diagram: return "diagram"
        case .unsupported(let name): return name
        }
    }
}

public struct VisualBlock: Identifiable, Equatable {
    public let protocolVersion: String
    public let id: String
    public let component: VisualComponentKind
    public let props: [String: Any]
    public let accessibilitySummary: String?
    public let revision: Int

    public init(
        protocolVersion: String = VisualEngineLimits.protocolVersion,
        id: String,
        component: VisualComponentKind,
        props: [String: Any],
        accessibilitySummary: String? = nil,
        revision: Int = 1
    ) {
        self.protocolVersion = protocolVersion
        self.id = id
        self.component = component
        self.props = props
        self.accessibilitySummary = accessibilitySummary
        self.revision = revision
    }

    public static func == (lhs: VisualBlock, rhs: VisualBlock) -> Bool {
        lhs.protocolVersion == rhs.protocolVersion
            && lhs.id == rhs.id
            && lhs.component == rhs.component
            && lhs.revision == rhs.revision
            && lhs.accessibilitySummary == rhs.accessibilitySummary
            && NSDictionary(dictionary: lhs.props).isEqual(to: rhs.props)
    }

    public static func decode(from dict: [String: Any], fallbackID: String = UUID().uuidString) -> VisualBlock {
        let ver = (dict["protocol_version"] as? String) ?? VisualEngineLimits.protocolVersion
        let id = (dict["id"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines)
        let resolvedID = (id?.isEmpty == false) ? id! : fallbackID
        let compRaw = (dict["component"] as? String) ?? "unsupported"
        let props = (dict["props"] as? [String: Any]) ?? [:]
        let a11y = dict["accessibility_summary"] as? String
        return VisualBlock(
            protocolVersion: ver,
            id: resolvedID,
            component: VisualComponentKind(raw: compRaw),
            props: props,
            accessibilitySummary: a11y
        )
    }
}

public struct MetricItemData: Identifiable, Equatable {
    public let id: String
    public let label: String
    public let value: String
    public let delta: String?
    public let tone: String
    public let caption: String?
}

public enum TableColumnAlignment: String, Equatable {
    case left
    case center
    case right
}

public struct TableColumnSpec: Identifiable, Equatable {
    public var id: String { "\(index)-\(label)" }
    public let index: Int
    public let key: String
    public let label: String
    public let align: TableColumnAlignment
}

public struct ChartSeriesSpec: Identifiable, Equatable {
    public var id: String { key }
    public let key: String
    public let label: String
}

public struct ChartPointData: Identifiable, Equatable {
    public let id: Int
    public let xLabel: String
    public let series: String
    public let value: Double
}

public struct DiagramNodeData: Identifiable, Equatable {
    public let id: String
    public let label: String
    public let subtitle: String?
    public let tone: String
}

public struct DiagramEdgeData: Identifiable, Equatable {
    public var id: String { "\(from)->\(to):\(label ?? "")" }
    public let from: String
    public let to: String
    public let label: String?
}

public enum ValidatedVisualComponent: Equatable {
    case metric(title: String?, items: [MetricItemData])
    case table(title: String?, columns: [TableColumnSpec], rows: [[String]])
    case chart(
        title: String?,
        chartType: String,
        series: [ChartSeriesSpec],
        points: [ChartPointData],
        yLabel: String?,
        accessibilitySummary: String
    )
    case code(language: String, filename: String?, code: String, highlightLines: Set<Int>)
    case callout(tone: String, title: String?, body: String)
    case progress(label: String, status: String, value: Double?, detail: String?)
    case control(
        controlType: String,
        label: String,
        action: String,
        payloadValue: String,
        options: [String],
        min: Double,
        max: Double,
        step: Double,
        revision: Int
    )
    case diagram(title: String?, direction: String, nodes: [DiagramNodeData], edges: [DiagramEdgeData])
}

public struct ValidatedVisualBlock: Identifiable, Equatable {
    public let id: String
    public let kind: ValidatedVisualComponent
    public let accessibilitySummary: String?
}

public struct VisualFallbackError: Identifiable, Error, Equatable {
    public let id: String
    public let componentName: String
    public let reason: String
}

public enum VisualBlockValidator {
    private static let allowedMetricKeys: Set<String> = ["title", "items", "label", "value", "delta", "trend", "tone", "caption", "description"]
    private static let allowedTableKeys: Set<String> = ["title", "columns", "rows"]
    private static let allowedChartKeys: Set<String> = ["chart_type", "title", "x_key", "y_key", "y_label", "show_legend", "accessibility_summary", "series", "data"]
    private static let allowedCodeKeys: Set<String> = ["code", "language", "filename", "highlight_lines"]
    private static let allowedCalloutKeys: Set<String> = ["tone", "variant", "title", "body", "message"]
    private static let allowedProgressKeys: Set<String> = ["label", "status", "value", "detail"]
    private static let allowedControlKeys: Set<String> = ["control_type", "label", "action", "value", "prompt", "initial_value", "default_value", "options", "min", "max", "step"]
    private static let allowedDiagramKeys: Set<String> = ["title", "direction", "nodes", "edges"]

    public static func validate(_ block: VisualBlock) -> Result<ValidatedVisualBlock, VisualFallbackError> {
        guard block.protocolVersion == VisualEngineLimits.protocolVersion else {
            return .failure(VisualFallbackError(
                id: block.id,
                componentName: block.component.rawName,
                reason: "Unsupported protocol version \(block.protocolVersion)"
            ))
        }
        guard isValidIdentifier(block.id, maxLen: VisualEngineLimits.maxIDLength) else {
            return .failure(VisualFallbackError(
                id: UUID().uuidString,
                componentName: block.component.rawName,
                reason: "Invalid component identifier"
            ))
        }

        let props = block.props
        switch block.component {
        case .unsupported(let name):
            return .failure(VisualFallbackError(
                id: block.id,
                componentName: name,
                reason: "Component type '\(name)' is not supported"
            ))

        case .metric:
            guard Set(props.keys).isSubset(of: allowedMetricKeys) else {
                return fail(block.id, "metric", "Unexpected property on metric block")
            }
            let title = cleanOptionalString(props["title"], maxLen: VisualEngineLimits.maxTitleLength)
            var items: [MetricItemData] = []
            if let rawItems = props["items"] as? [[String: Any]] {
                guard !rawItems.isEmpty, rawItems.count <= VisualEngineLimits.maxMetricItems else {
                    return fail(block.id, "metric", "Metric items count out of bounds")
                }
                for (i, item) in rawItems.enumerated() {
                    let lbl = stringify(item["label"] ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
                    let val = stringify(item["value"] ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
                    guard !lbl.isEmpty, lbl.count <= VisualEngineLimits.maxLabelLength,
                          !val.isEmpty, val.count <= VisualEngineLimits.maxLabelLength else {
                        return fail(block.id, "metric", "Metric item \(i) missing valid label or value")
                    }
                    let delta = cleanOptionalString(item["delta"] ?? item["trend"], maxLen: 48)
                    let tone = ((item["tone"] as? String) ?? "neutral").lowercased()
                    guard ["neutral", "positive", "negative", "success", "warning", "error", "info"].contains(tone) else {
                        return fail(block.id, "metric", "Unsupported metric tone '\(tone)'")
                    }
                    items.append(MetricItemData(
                        id: "\(block.id)-\(i)",
                        label: lbl,
                        value: val,
                        delta: delta,
                        tone: tone,
                        caption: cleanOptionalString(item["caption"] ?? item["description"], maxLen: VisualEngineLimits.maxShortTextLength)
                    ))
                }
            } else {
                let lbl = stringify(props["label"] ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
                let val = stringify(props["value"] ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
                guard !lbl.isEmpty, lbl.count <= VisualEngineLimits.maxLabelLength,
                      !val.isEmpty, val.count <= VisualEngineLimits.maxLabelLength else {
                    return fail(block.id, "metric", "Metric missing valid label or value")
                }
                let tone = ((props["tone"] as? String) ?? "neutral").lowercased()
                items.append(MetricItemData(
                    id: "\(block.id)-0",
                    label: lbl,
                    value: val,
                    delta: cleanOptionalString(props["delta"] ?? props["trend"], maxLen: 48),
                    tone: tone,
                    caption: cleanOptionalString(props["caption"] ?? props["description"], maxLen: VisualEngineLimits.maxShortTextLength)
                ))
            }
            return .success(ValidatedVisualBlock(id: block.id, kind: .metric(title: title, items: items), accessibilitySummary: block.accessibilitySummary))

        case .table:
            guard Set(props.keys).isSubset(of: allowedTableKeys) else {
                return fail(block.id, "table", "Unexpected property on table block")
            }
            guard let rawCols = props["columns"] as? [Any], !rawCols.isEmpty, rawCols.count <= VisualEngineLimits.maxTableColumns else {
                return fail(block.id, "table", "Table columns missing or exceed limit")
            }
            var cols: [TableColumnSpec] = []
            for (idx, rawCol) in rawCols.enumerated() {
                if let label = rawCol as? String {
                    let clean = label.trimmingCharacters(in: .whitespacesAndNewlines)
                    guard !clean.isEmpty, clean.count <= VisualEngineLimits.maxLabelLength else {
                        return fail(block.id, "table", "Invalid table column \(idx)")
                    }
                    cols.append(TableColumnSpec(index: idx, key: clean, label: clean, align: .left))
                } else if let obj = rawCol as? [String: Any], let label = obj["label"] as? String {
                    let clean = label.trimmingCharacters(in: .whitespacesAndNewlines)
                    let key = (obj["key"] as? String) ?? clean
                    let alignRaw = (obj["align"] as? String)?.lowercased() ?? "left"
                    let align = TableColumnAlignment(rawValue: alignRaw) ?? .left
                    cols.append(TableColumnSpec(index: idx, key: key, label: clean, align: align))
                } else {
                    return fail(block.id, "table", "Malformed table column definition")
                }
            }
            guard let rawRows = props["rows"] as? [Any], rawRows.count <= VisualEngineLimits.maxTableRows else {
                return fail(block.id, "table", "Table rows missing or exceed limit")
            }
            var parsedRows: [[String]] = []
            for (rIdx, r) in rawRows.enumerated() {
                if let arr = r as? [Any] {
                    guard arr.count == cols.count else {
                        return fail(block.id, "table", "Row \(rIdx) has \(arr.count) cells, expected \(cols.count)")
                    }
                    parsedRows.append(arr.map { String(stringify($0).prefix(VisualEngineLimits.maxCellLength)) })
                } else if let obj = r as? [String: Any] {
                    let rowVals = cols.map { String(stringify(obj[$0.key] ?? "").prefix(VisualEngineLimits.maxCellLength)) }
                    parsedRows.append(rowVals)
                } else {
                    return fail(block.id, "table", "Malformed table row \(rIdx)")
                }
            }
            return .success(ValidatedVisualBlock(
                id: block.id,
                kind: .table(title: cleanOptionalString(props["title"], maxLen: VisualEngineLimits.maxTitleLength), columns: cols, rows: parsedRows),
                accessibilitySummary: block.accessibilitySummary
            ))

        case .chart:
            guard Set(props.keys).isSubset(of: allowedChartKeys) else {
                return fail(block.id, "chart", "Unexpected property on chart block")
            }
            let chartType = ((props["chart_type"] as? String) ?? "").lowercased()
            guard ["line", "bar", "area", "donut", "pie"].contains(chartType) else {
                return fail(block.id, "chart", "Unsupported chart_type '\(chartType)'")
            }
            guard let rawData = props["data"] as? [[String: Any]], !rawData.isEmpty, rawData.count <= VisualEngineLimits.maxChartPoints else {
                return fail(block.id, "chart", "Chart data missing or exceeds limit")
            }
            let xKey = (props["x_key"] as? String) ?? "x"
            var seriesSpecs: [ChartSeriesSpec] = []
            var seenSeries = Set<String>()
            if let rawSeries = props["series"] as? [[String: Any]] {
                guard !rawSeries.isEmpty, rawSeries.count <= VisualEngineLimits.maxChartSeries else {
                    return fail(block.id, "chart", "Chart series count out of bounds")
                }
                for s in rawSeries {
                    guard let key = s["key"] as? String, !key.isEmpty, seenSeries.insert(key).inserted else {
                        return fail(block.id, "chart", "Invalid or duplicate chart series key")
                    }
                    seriesSpecs.append(ChartSeriesSpec(key: key, label: (s["label"] as? String) ?? key))
                }
            } else {
                let yKey = (props["y_key"] as? String) ?? "value"
                seriesSpecs = [ChartSeriesSpec(key: yKey, label: (props["y_label"] as? String) ?? yKey.capitalized)]
            }

            var points: [ChartPointData] = []
            var idx = 0
            for row in rawData {
                let xLabel = String(stringify(row[xKey] ?? row["label"] ?? row["name"] ?? "").prefix(64))
                guard !xLabel.isEmpty else {
                    return fail(block.id, "chart", "Chart row missing x label")
                }
                for s in seriesSpecs {
                    guard let val = finiteDouble(row[s.key]), abs(val) <= VisualEngineLimits.maxChartMagnitude else {
                        return fail(block.id, "chart", "Invalid or out-of-bounds chart numeric value")
                    }
                    points.append(ChartPointData(id: idx, xLabel: xLabel, series: s.label, value: val))
                    idx += 1
                }
            }
            let title = cleanOptionalString(props["title"], maxLen: VisualEngineLimits.maxTitleLength)
            let yLabel = cleanOptionalString(props["y_label"], maxLen: VisualEngineLimits.maxLabelLength)
            let summary = block.accessibilitySummary ?? (props["accessibility_summary"] as? String) ?? (title ?? "Chart with \(rawData.count) data points")
            return .success(ValidatedVisualBlock(
                id: block.id,
                kind: .chart(title: title, chartType: chartType, series: seriesSpecs, points: points, yLabel: yLabel, accessibilitySummary: summary),
                accessibilitySummary: summary
            ))

        case .code:
            guard Set(props.keys).isSubset(of: allowedCodeKeys) else {
                return fail(block.id, "code", "Unexpected property on code block")
            }
            guard let code = props["code"] as? String, !code.contains("\0"), !code.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
                  code.utf8.count <= VisualEngineLimits.maxTextBytes else {
                return fail(block.id, "code", "Invalid or oversized code payload")
            }
            let lang = ((props["language"] as? String) ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            if !lang.isEmpty {
                let ok = lang.count <= 32 && lang.unicodeScalars.allSatisfy { CharacterSet.alphanumerics.contains($0) || "_-+#".unicodeScalars.contains($0) }
                guard ok else { return fail(block.id, "code", "Invalid code language identifier '\(lang)'") }
            }
            let filename = cleanOptionalString(props["filename"], maxLen: 260)
            let hlArr = (props["highlight_lines"] as? [Int]) ?? []
            return .success(ValidatedVisualBlock(
                id: block.id,
                kind: .code(language: lang, filename: filename, code: code, highlightLines: Set(hlArr.filter { $0 > 0 })),
                accessibilitySummary: block.accessibilitySummary
            ))

        case .callout:
            guard Set(props.keys).isSubset(of: allowedCalloutKeys) else {
                return fail(block.id, "callout", "Unexpected property on callout block")
            }
            let body = (props["body"] as? String) ?? (props["message"] as? String) ?? ""
            guard !body.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
                  !body.contains("\0"),
                  body.utf8.count <= VisualEngineLimits.maxCalloutBytes else {
                return fail(block.id, "callout", "Callout message empty or exceeds limit")
            }
            let tone = ((props["tone"] as? String) ?? (props["variant"] as? String) ?? "info").lowercased()
            guard ["info", "note", "tip", "success", "warning", "error", "danger"].contains(tone) else {
                return fail(block.id, "callout", "Unsupported callout variant '\(tone)'")
            }
            return .success(ValidatedVisualBlock(
                id: block.id,
                kind: .callout(tone: tone, title: cleanOptionalString(props["title"], maxLen: VisualEngineLimits.maxTitleLength), body: body),
                accessibilitySummary: block.accessibilitySummary
            ))

        case .progress:
            guard Set(props.keys).isSubset(of: allowedProgressKeys) else {
                return fail(block.id, "progress", "Unexpected property on progress block")
            }
            let label = ((props["label"] as? String) ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            guard !label.isEmpty, label.count <= VisualEngineLimits.maxTitleLength else {
                return fail(block.id, "progress", "Progress label required")
            }
            let rawVal = finiteDouble(props["value"])
            if props["value"] != nil && rawVal == nil {
                return fail(block.id, "progress", "Progress value must be finite")
            }
            if let v = rawVal, !(0.0...1.0).contains(v) {
                return fail(block.id, "progress", "Progress value must be between 0.0 and 1.0")
            }
            let status = ((props["status"] as? String) ?? (rawVal == nil ? "indeterminate" : "running")).lowercased()
            guard ["running", "completed", "failed", "indeterminate", "queued"].contains(status) else {
                return fail(block.id, "progress", "Unsupported progress status '\(status)'")
            }
            if status == "indeterminate" && rawVal != nil {
                return fail(block.id, "progress", "Indeterminate progress cannot specify numeric value")
            }
            return .success(ValidatedVisualBlock(
                id: block.id,
                kind: .progress(label: label, status: status, value: rawVal, detail: cleanOptionalString(props["detail"], maxLen: 512)),
                accessibilitySummary: block.accessibilitySummary
            ))

        case .control:
            guard Set(props.keys).isSubset(of: allowedControlKeys) else {
                return fail(block.id, "control", "Unexpected property on control block")
            }
            let ctrlType = ((props["control_type"] as? String) ?? "button").lowercased()
            guard ["button", "select", "toggle", "slider"].contains(ctrlType) else {
                return fail(block.id, "control", "Unsupported control_type '\(ctrlType)'")
            }
            let label = ((props["label"] as? String) ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            guard !label.isEmpty, label.count <= VisualEngineLimits.maxLabelLength else {
                return fail(block.id, "control", "Control label required")
            }
            let action = (props["action"] as? String) ?? ""
            guard VisualEngineLimits.allowedActions.contains(action),
                  isControlActionCompatible(controlType: ctrlType, action: action) else {
                return fail(block.id, "control", "Action '\(action)' is not permitted for '\(ctrlType)'")
            }
            let payloadVal = stringify(props["value"] ?? props["prompt"] ?? props["default_value"] ?? props["initial_value"] ?? "")
            if ctrlType == "button" && action == "open_system_settings" && !VisualEngineLimits.allowedSettingsTargets.contains(payloadVal) {
                return fail(block.id, "control", "Unsupported system settings target '\(payloadVal)'")
            }
            let options = ((props["options"] as? [Any]) ?? []).map { stringify($0) }
            if ctrlType == "select" {
                guard !options.isEmpty, options.count <= VisualEngineLimits.maxControlOptions else {
                    return fail(block.id, "control", "Select control options out of bounds")
                }
                if !payloadVal.isEmpty && !options.contains(payloadVal) {
                    return fail(block.id, "control", "Select default '\(payloadVal)' not in options")
                }
            }
            let minVal = finiteDouble(props["min"]) ?? 0.0
            let maxVal = finiteDouble(props["max"]) ?? 100.0
            let stepVal = finiteDouble(props["step"]) ?? 1.0
            if ctrlType == "slider" {
                guard minVal < maxVal, stepVal > 0 else {
                    return fail(block.id, "control", "Invalid slider bounds")
                }
            }
            return .success(ValidatedVisualBlock(
                id: block.id,
                kind: .control(
                    controlType: ctrlType,
                    label: label,
                    action: action,
                    payloadValue: payloadVal,
                    options: options,
                    min: minVal,
                    max: maxVal,
                    step: stepVal,
                    revision: block.revision
                ),
                accessibilitySummary: block.accessibilitySummary
            ))

        case .diagram:
            guard Set(props.keys).isSubset(of: allowedDiagramKeys) else {
                return fail(block.id, "diagram", "Unexpected property on diagram block")
            }
            let dir = ((props["direction"] as? String) ?? "horizontal").lowercased()
            guard ["horizontal", "vertical"].contains(dir) else {
                return fail(block.id, "diagram", "Unsupported diagram direction '\(dir)'")
            }
            guard let rawNodes = props["nodes"] as? [[String: Any]], !rawNodes.isEmpty, rawNodes.count <= VisualEngineLimits.maxDiagramNodes else {
                return fail(block.id, "diagram", "Diagram nodes missing or out of bounds")
            }
            var nodeIDs = Set<String>()
            var nodes: [DiagramNodeData] = []
            for n in rawNodes {
                guard let nid = n["id"] as? String, isValidIdentifier(nid, maxLen: 64),
                      nodeIDs.insert(nid).inserted,
                      let label = n["label"] as? String, !label.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
                    return fail(block.id, "diagram", "Duplicate or malformed diagram node")
                }
                let tone = ((n["tone"] as? String) ?? "neutral").lowercased()
                nodes.append(DiagramNodeData(id: nid, label: label, subtitle: cleanOptionalString(n["subtitle"], maxLen: 120), tone: tone))
            }
            let rawEdges = (props["edges"] as? [[String: Any]]) ?? []
            guard rawEdges.count <= VisualEngineLimits.maxDiagramEdges else {
                return fail(block.id, "diagram", "Diagram edges exceed limit")
            }
            var edges: [DiagramEdgeData] = []
            for e in rawEdges {
                guard let from = e["from"] as? String, let to = e["to"] as? String,
                      nodeIDs.contains(from), nodeIDs.contains(to) else {
                    return fail(block.id, "diagram", "Diagram edge references unknown node")
                }
                edges.append(DiagramEdgeData(from: from, to: to, label: cleanOptionalString(e["label"], maxLen: 64)))
            }
            return .success(ValidatedVisualBlock(
                id: block.id,
                kind: .diagram(title: cleanOptionalString(props["title"], maxLen: VisualEngineLimits.maxTitleLength), direction: dir, nodes: nodes, edges: edges),
                accessibilitySummary: block.accessibilitySummary
            ))
        }
    }

    private static func fail(_ id: String, _ component: String, _ reason: String) -> Result<ValidatedVisualBlock, VisualFallbackError> {
        .failure(VisualFallbackError(id: id, componentName: component, reason: reason))
    }

    private static func isValidIdentifier(_ id: String, maxLen: Int) -> Bool {
        let t = id.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !t.isEmpty, t.count <= maxLen else { return false }
        return t.unicodeScalars.allSatisfy { CharacterSet.alphanumerics.contains($0) || "_-.:".unicodeScalars.contains($0) }
    }

    private static func isControlActionCompatible(controlType: String, action: String) -> Bool {
        switch controlType {
        case "button":
            return ["ask_followup", "refresh_diff", "set_diff_scope", "open_diff_drawer", "open_system_settings"].contains(action)
        case "select":
            return ["set_diff_scope", "select_option", "ask_followup"].contains(action)
        case "toggle":
            return ["select_option", "set_diff_scope"].contains(action)
        case "slider":
            return action == "update_slider"
        default:
            return false
        }
    }

    private static func cleanOptionalString(_ raw: Any?, maxLen: Int) -> String? {
        guard let s = raw as? String else { return nil }
        let t = s.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !t.isEmpty, !t.contains("\0") else { return nil }
        return String(t.prefix(maxLen))
    }

    private static func finiteDouble(_ raw: Any?) -> Double? {
        guard let raw else { return nil }
        if let d = raw as? Double, d.isFinite { return d }
        if let i = raw as? Int { return Double(i) }
        if let n = raw as? NSNumber {
            if CFGetTypeID(n) == CFBooleanGetTypeID() { return nil }
            let d = n.doubleValue
            return d.isFinite ? d : nil
        }
        return nil
    }

    private static func stringify(_ raw: Any) -> String {
        if let s = raw as? String { return s }
        if let b = raw as? Bool { return b ? "true" : "false" }
        if let n = raw as? NSNumber { return n.stringValue }
        return "\(raw)"
    }
}

// MARK: - Transactional Client-Side UI Lifecycle Helper

public final class UiLifecycleManager {
    private var blocksByID: [String: VisualBlock] = [:]
    private(set) public var orderedIDs: [String] = []
    private var removedIDs: Set<String> = []
    private(set) public var isClosed: Bool = false

    public init() {}

    public var activeBlocks: [VisualBlock] {
        orderedIDs.compactMap { blocksByID[$0] }
    }

    public func beginTurn() {
        isClosed = false
    }

    public func closeTurn() {
        isClosed = true
    }

    @discardableResult
    public func applyStreamEvent(_ event: [String: Any]) -> Bool {
        guard !isClosed else { return false }
        let type = (event["type"] as? String) ?? ""
        switch type {
        case "ui":
            guard let rawBlock = event["block"] as? [String: Any] else { return false }
            let block = VisualBlock.decode(from: rawBlock)
            guard !removedIDs.contains(block.id), blocksByID[block.id] == nil else { return false }
            guard case .success = VisualBlockValidator.validate(block) else { return false }
            blocksByID[block.id] = block
            orderedIDs.append(block.id)
            return true

        case "ui_update":
            guard let blockID = event["block_id"] as? String,
                  !removedIDs.contains(blockID),
                  let current = blocksByID[blockID],
                  let patch = event["patch"] as? [String: Any] else {
                return false
            }
            if patch["id"] != nil || patch["component"] != nil { return false }
            if let ver = patch["protocol_version"] as? String, ver != VisualEngineLimits.protocolVersion {
                return false
            }
            var updatedProps = current.props
            if let patchProps = patch["props"] as? [String: Any] {
                for (k, v) in patchProps {
                    if v is NSNull {
                        updatedProps.removeValue(forKey: k)
                    } else {
                        updatedProps[k] = v
                    }
                }
            }
            let nextA11y: String?
            if let rawA11y = patch["accessibility_summary"] {
                nextA11y = rawA11y is NSNull ? nil : (rawA11y as? String ?? current.accessibilitySummary)
            } else {
                nextA11y = current.accessibilitySummary
            }
            let candidate = VisualBlock(
                protocolVersion: current.protocolVersion,
                id: current.id,
                component: current.component,
                props: updatedProps,
                accessibilitySummary: nextA11y,
                revision: current.revision + 1
            )
            // Transactional commit: reject bad patch while preserving existing block
            guard case .success = VisualBlockValidator.validate(candidate) else { return false }
            blocksByID[blockID] = candidate
            return true

        case "ui_remove":
            guard let blockID = event["block_id"] as? String, blocksByID.removeValue(forKey: blockID) != nil else {
                return false
            }
            orderedIDs.removeAll { $0 == blockID }
            removedIDs.insert(blockID)
            return true

        default:
            return false
        }
    }
}

// MARK: - Recursive Markdown AST & Native Segment Parser

public struct MarkdownListItem: Identifiable, Equatable {
    public let id: String
    public let orderedIndex: Int?
    public let text: String
    public let children: [MarkdownListItem]
}

public enum TranscriptSegment: Identifiable, Equatable {
    case heading(id: String, level: Int, text: String)
    case paragraph(id: String, text: String)
    case list(id: String, ordered: Bool, items: [MarkdownListItem])
    case blockquote(id: String, text: String)
    case divider(id: String)
    case code(id: String, language: String, code: String)
    case table(id: String, columns: [TableColumnSpec], rows: [[String]])
    case visual(id: String, block: ValidatedVisualBlock)
    case fallback(id: String, error: VisualFallbackError)

    public var id: String {
        switch self {
        case .heading(let id, _, _),
             .paragraph(let id, _),
             .list(let id, _, _),
             .blockquote(let id, _),
             .divider(let id),
             .code(let id, _, _),
             .table(let id, _, _),
             .visual(let id, _),
             .fallback(let id, _):
            return id
        }
    }
}

public enum TranscriptParser {
    /// Parses Markdown into structured nested blocks (headings, paragraphs,
    /// nested ordered/unordered lists, GFM tables with alignment, fenced code,
    /// blockquotes, dividers, and validated semantic UI blocks).
    public static func parse(markdown: String, attachedBlocks: [VisualBlock] = []) -> [TranscriptSegment] {
        var segments: [TranscriptSegment] = []
        let lines = markdown.components(separatedBy: "\n")
        var idx = 0
        var seq = 0

        func nextID(_ prefix: String) -> String {
            seq += 1
            return "\(prefix)-\(seq)"
        }

        while idx < lines.count {
            let rawLine = lines[idx]
            let trimmed = rawLine.trimmingCharacters(in: .whitespaces)

            if trimmed.isEmpty {
                idx += 1
                continue
            }

            // 1. Fenced code block or soteria-ui block
            if trimmed.hasPrefix("```") {
                let lang = String(trimmed.dropFirst(3)).trimmingCharacters(in: .whitespaces).lowercased()
                idx += 1
                var codeLines: [String] = []
                while idx < lines.count {
                    if lines[idx].trimmingCharacters(in: .whitespaces).hasPrefix("```") {
                        idx += 1
                        break
                    }
                    codeLines.append(lines[idx])
                    idx += 1
                }
                let body = codeLines.joined(separator: "\n")
                if lang == "soteria-ui" || lang == "soteria_ui" {
                    if let data = body.data(using: .utf8),
                       let rawObj = try? JSONSerialization.jsonObject(with: data) as? [String: Any] {
                        let block = VisualBlock.decode(from: rawObj, fallbackID: nextID("ui"))
                        switch VisualBlockValidator.validate(block) {
                        case .success(let valid):
                            segments.append(.visual(id: valid.id, block: valid))
                        case .failure(let err):
                            segments.append(.fallback(id: nextID("fb"), error: err))
                        }
                    } else {
                        segments.append(.code(id: nextID("code"), language: lang, code: body))
                    }
                } else {
                    segments.append(.code(id: nextID("code"), language: lang, code: body))
                }
                continue
            }

            // 2. Horizontal rule
            if trimmed == "---" || trimmed == "***" || trimmed == "___" {
                segments.append(.divider(id: nextID("div")))
                idx += 1
                continue
            }

            // 3. ATX Heading (#, ##, ###, ####)
            if let (lvl, headingText) = parseHeading(trimmed) {
                segments.append(.heading(id: nextID("hdr"), level: lvl, text: headingText))
                idx += 1
                continue
            }

            // 4. Blockquote block (contiguous > lines)
            if trimmed.hasPrefix(">") {
                var quoteLines: [String] = []
                while idx < lines.count {
                    let qt = lines[idx].trimmingCharacters(in: .whitespaces)
                    guard qt.hasPrefix(">") else { break }
                    let stripped = qt.dropFirst().trimmingCharacters(in: .whitespaces)
                    quoteLines.append(stripped)
                    idx += 1
                }
                let joined = quoteLines.joined(separator: "\n").trimmingCharacters(in: .whitespacesAndNewlines)
                if !joined.isEmpty {
                    segments.append(.blockquote(id: nextID("qt"), text: joined))
                }
                continue
            }

            // 5. GFM Markdown table
            if trimmed.hasPrefix("|"), idx + 1 < lines.count, isTableSeparator(lines[idx + 1]) {
                let headers = splitTableRow(rawLine)
                let alignments = parseTableAlignments(lines[idx + 1], count: headers.count)
                if !headers.isEmpty {
                    let colSpecs = headers.enumerated().map { cIdx, label in
                        TableColumnSpec(index: cIdx, key: label, label: label, align: alignments[cIdx])
                    }
                    idx += 2
                    var rows: [[String]] = []
                    while idx < lines.count, lines[idx].trimmingCharacters(in: .whitespaces).hasPrefix("|") {
                        var row = splitTableRow(lines[idx])
                        if row.count < colSpecs.count {
                            row.append(contentsOf: Array(repeating: "", count: colSpecs.count - row.count))
                        } else if row.count > colSpecs.count {
                            row = Array(row.prefix(colSpecs.count))
                        }
                        if rows.count < VisualEngineLimits.maxTableRows {
                            rows.append(row)
                        }
                        idx += 1
                    }
                    segments.append(.table(id: nextID("tbl"), columns: colSpecs, rows: rows))
                    continue
                }
            }

            // 6. Nested Unordered / Ordered List
            if parseListMarker(rawLine) != nil {
                var flatEntries: [(indent: Int, ordered: Int?, text: String)] = []
                let firstOrdered = parseListMarker(rawLine)?.ordered != nil
                while idx < lines.count {
                    let l = lines[idx]
                    let lt = l.trimmingCharacters(in: .whitespaces)
                    if lt.isEmpty {
                        // Look ahead: stay inside list only if next non-empty line is also a list item
                        if idx + 1 < lines.count, parseListMarker(lines[idx + 1]) != nil {
                            idx += 1
                            continue
                        }
                        break
                    }
                    if lt.hasPrefix("```") || parseHeading(lt) != nil || (lt.hasPrefix("|") && idx + 1 < lines.count && isTableSeparator(lines[idx + 1])) {
                        break
                    }
                    if let parsed = parseListMarker(l) {
                        flatEntries.append((parsed.indent, parsed.ordered, parsed.text))
                    } else if !flatEntries.isEmpty {
                        // Wrapped continuation line joins cleanly onto previous list item
                        flatEntries[flatEntries.count - 1].text += " " + lt
                    } else {
                        break
                    }
                    idx += 1
                }
                let nested = buildNestedList(from: flatEntries, idGen: { nextID("li") })
                segments.append(.list(id: nextID("lst"), ordered: firstOrdered, items: nested))
                continue
            }

            // 7. Paragraph block (merges wrapped paragraph lines cleanly until blank line or block opener)
            var paraLines: [String] = []
            while idx < lines.count {
                let l = lines[idx]
                let lt = l.trimmingCharacters(in: .whitespaces)
                if lt.isEmpty || lt.hasPrefix("```") || lt.hasPrefix(">") || lt == "---" || lt == "***" || lt == "___" {
                    break
                }
                if parseHeading(lt) != nil || parseListMarker(l) != nil {
                    break
                }
                if lt.hasPrefix("|"), idx + 1 < lines.count, isTableSeparator(lines[idx + 1]) {
                    break
                }
                paraLines.append(lt)
                idx += 1
            }
            let paraText = paraLines.joined(separator: " ").trimmingCharacters(in: .whitespacesAndNewlines)
            if !paraText.isEmpty {
                segments.append(.paragraph(id: nextID("p"), text: paraText))
            } else {
                idx += 1
            }
        }

        for blk in attachedBlocks {
            switch VisualBlockValidator.validate(blk) {
            case .success(let valid):
                segments.append(.visual(id: valid.id, block: valid))
            case .failure(let err):
                segments.append(.fallback(id: "fb-\(blk.id)", error: err))
            }
        }

        return segments
    }

    private static func parseHeading(_ trimmed: String) -> (Int, String)? {
        var count = 0
        for ch in trimmed {
            if ch == "#" { count += 1 } else { break }
        }
        guard (1...4).contains(count) else { return nil }
        let idx = trimmed.index(trimmed.startIndex, offsetBy: count)
        guard idx < trimmed.endIndex, trimmed[idx] == " " else { return nil }
        let text = String(trimmed[trimmed.index(after: idx)...]).trimmingCharacters(in: .whitespaces)
        guard !text.isEmpty else { return nil }
        return (count, text)
    }

    private static func parseListMarker(_ line: String) -> (indent: Int, ordered: Int?, text: String)? {
        let indent = line.prefix { $0 == " " || $0 == "\t" }.reduce(0) { acc, c in acc + (c == "\t" ? 2 : 1) }
        let body = line.trimmingCharacters(in: .whitespaces)
        if body.hasPrefix("- ") || body.hasPrefix("* ") || body.hasPrefix("• ") {
            return (indent, nil, String(body.dropFirst(2)).trimmingCharacters(in: .whitespaces))
        }
        if let dotIdx = body.firstIndex(of: ".") {
            let prefix = body[..<dotIdx]
            if !prefix.isEmpty, prefix.count <= 3, let num = Int(prefix) {
                let afterDot = body.index(after: dotIdx)
                if afterDot < body.endIndex, body[afterDot] == " " {
                    let rest = String(body[body.index(after: afterDot)...]).trimmingCharacters(in: .whitespaces)
                    return (indent, num, rest)
                }
            }
        }
        return nil
    }

    private static func buildNestedList(
        from entries: [(indent: Int, ordered: Int?, text: String)],
        idGen: () -> String
    ) -> [MarkdownListItem] {
        guard !entries.isEmpty else { return [] }
        let minIndent = entries[0].indent
        var result: [MarkdownListItem] = []
        var i = 0
        while i < entries.count {
            let cur = entries[i]
            var subEntries: [(indent: Int, ordered: Int?, text: String)] = []
            var j = i + 1
            while j < entries.count, entries[j].indent > cur.indent && entries[j].indent > minIndent {
                subEntries.append(entries[j])
                j += 1
            }
            let children = buildNestedList(from: subEntries, idGen: idGen)
            result.append(MarkdownListItem(id: idGen(), orderedIndex: cur.ordered, text: cur.text, children: children))
            i = j
        }
        return result
    }

    private static func isTableSeparator(_ line: String) -> Bool {
        let trimmed = line.trimmingCharacters(in: .whitespaces)
        guard trimmed.contains("|"), trimmed.contains("-") else { return false }
        let allowed = CharacterSet(charactersIn: "|-: \t")
        return trimmed.unicodeScalars.allSatisfy { allowed.contains($0) }
    }

    private static func parseTableAlignments(_ line: String, count: Int) -> [TableColumnAlignment] {
        let cells = splitTableRow(line)
        return (0..<count).map { idx in
            guard idx < cells.count else { return .left }
            let c = cells[idx]
            let leftColon = c.hasPrefix(":")
            let rightColon = c.hasSuffix(":")
            if leftColon && rightColon { return .center }
            if rightColon { return .right }
            return .left
        }
    }

    private static func splitTableRow(_ line: String) -> [String] {
        var s = line.trimmingCharacters(in: .whitespaces)
        if s.hasPrefix("|") { s.removeFirst() }
        if s.hasSuffix("|") { s.removeLast() }
        return s.split(separator: "|", omittingEmptySubsequences: false)
            .map { $0.trimmingCharacters(in: .whitespaces) }
    }
}
