import SwiftUI

// MARK: - Runtime Inspection Models (from Rust `runtime_inspection_snapshot`)

public struct RuntimePermissionItem: Identifiable, Equatable {
    public let id: String
    public let name: String
    public let status: String // "granted" | "missing" | "unknown"
    public let explanation: String
    public let settingsTarget: String?
}

public struct RuntimeCapabilityItem: Identifiable, Equatable {
    public var id: String { name }
    public let name: String
    public let available: Bool
    public let detail: String
}

public struct RuntimeTechnicalItem: Identifiable, Equatable {
    public var id: String { label }
    public let label: String
    public let value: String
}

public struct RuntimeInspectionSnapshotModel: Equatable {
    public let readiness: String // "READY" | "DEGRADED" | "BLOCKED"
    public let summary: String
    public let permissions: [RuntimePermissionItem]
    public let capabilities: [RuntimeCapabilityItem]
    public let recommendations: [String]
    public let technicalDetails: [RuntimeTechnicalItem]

    public static func decode(from dict: [String: Any]) -> RuntimeInspectionSnapshotModel? {
        guard let readiness = dict["readiness"] as? String,
              let summary = dict["summary"] as? String else { return nil }

        let rawPerms = (dict["permissions"] as? [[String: Any]]) ?? []
        let perms: [RuntimePermissionItem] = rawPerms.compactMap { p in
            guard let id = p["id"] as? String,
                  let name = p["name"] as? String,
                  let status = p["status"] as? String,
                  let explanation = p["explanation"] as? String else { return nil }
            return RuntimePermissionItem(
                id: id,
                name: name,
                status: status,
                explanation: explanation,
                settingsTarget: p["settingsTarget"] as? String
            )
        }

        let rawCaps = (dict["capabilities"] as? [[String: Any]]) ?? []
        let caps: [RuntimeCapabilityItem] = rawCaps.compactMap { c in
            guard let name = c["name"] as? String,
                  let available = c["available"] as? Bool,
                  let detail = c["detail"] as? String else { return nil }
            return RuntimeCapabilityItem(name: name, available: available, detail: detail)
        }

        let recs = (dict["recommendations"] as? [String]) ?? []

        let rawTech = (dict["technicalDetails"] as? [[String: Any]]) ?? []
        let tech: [RuntimeTechnicalItem] = rawTech.compactMap { t in
            guard let label = t["label"] as? String,
                  let value = t["value"] as? String else { return nil }
            return RuntimeTechnicalItem(label: label, value: value)
        }

        return RuntimeInspectionSnapshotModel(
            readiness: readiness,
            summary: summary,
            permissions: perms,
            capabilities: caps,
            recommendations: recs,
            technicalDetails: tech
        )
    }
}

// MARK: - Native Runtime Status Interface

struct RuntimeStatusView: View {
    @EnvironmentObject var state: AppState
    let snapshot: RuntimeInspectionSnapshotModel
    let onRefresh: (() -> Void)?
    @State private var showTechnicalDetails: Bool = false

    private var readinessColor: Color {
        switch snapshot.readiness.uppercased() {
        case "READY": return SoteriaTheme.success
        case "DEGRADED": return SoteriaTheme.amber
        default: return SoteriaTheme.vermilion
        }
    }

    private var readinessWash: Color {
        switch snapshot.readiness.uppercased() {
        case "READY": return SoteriaTheme.successWash
        case "DEGRADED": return SoteriaTheme.amberWash
        default: return SoteriaTheme.vermilionWash
        }
    }

    private var readinessIcon: String {
        switch snapshot.readiness.uppercased() {
        case "READY": return "checkmark.circle.fill"
        case "DEGRADED": return "exclamationmark.triangle.fill"
        default: return "xmark.circle.fill"
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            // 1. Runtime readiness header
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 8) {
                    HStack(spacing: 6) {
                        Image(systemName: readinessIcon)
                            .font(.system(size: 12, weight: .semibold))
                        Text(snapshot.readiness.uppercased())
                            .font(.system(size: 11.5, weight: .bold, design: .monospaced))
                    }
                    .foregroundStyle(readinessColor)
                    .padding(.horizontal, 9)
                    .padding(.vertical, 4)
                    .background(readinessWash, in: Capsule())

                    Text("Runtime Readiness")
                        .font(.system(size: 13.5, weight: .semibold))
                        .foregroundStyle(SoteriaTheme.textPrimary)

                    Spacer()

                    if let onRefresh {
                        Button(action: onRefresh) {
                            Label("Re-check", systemImage: "arrow.clockwise")
                                .font(.system(size: 11.5, weight: .medium))
                                .foregroundStyle(SoteriaTheme.textSecondary)
                                .padding(.horizontal, 9)
                                .padding(.vertical, 4)
                                .background(SoteriaTheme.chipFill, in: Capsule())
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel("Re-check runtime status")
                    }
                }

                Text(snapshot.summary)
                    .font(.system(size: 13.5))
                    .lineSpacing(4)
                    .foregroundStyle(SoteriaTheme.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .padding(14)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(
                SoteriaTheme.cardSurface,
                in: RoundedRectangle(cornerRadius: SoteriaTheme.radiusWell, style: .continuous)
            )
            .overlay(
                RoundedRectangle(cornerRadius: SoteriaTheme.radiusWell, style: .continuous)
                    .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
            )
            .accessibilityElement(children: .combine)
            .accessibilityLabel("Runtime readiness: \(snapshot.readiness). \(snapshot.summary)")

            // 2. Permissions section
            if !snapshot.permissions.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    Text("Permissions")
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                        .padding(.horizontal, 2)

                    VStack(spacing: 0) {
                        ForEach(Array(snapshot.permissions.enumerated()), id: \.element.id) { idx, perm in
                            PermissionRowView(permission: perm) { target in
                                Task {
                                    await state.handleVisualInteraction(
                                        blockID: "rt-open-\(perm.id)",
                                        action: "open_system_settings",
                                        value: target
                                    )
                                }
                            }
                            if idx < snapshot.permissions.count - 1 {
                                Rectangle()
                                    .fill(SoteriaTheme.subtleDivider)
                                    .frame(height: 1)
                                    .padding(.horizontal, 12)
                            }
                        }
                    }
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

            // 3. Detected capabilities compact grid
            if !snapshot.capabilities.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    Text("Detected Capabilities")
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                        .padding(.horizontal, 2)

                    LazyVGrid(
                        columns: [GridItem(.adaptive(minimum: 185, maximum: 320), spacing: 8)],
                        spacing: 8
                    ) {
                        ForEach(snapshot.capabilities) { cap in
                            HStack(spacing: 8) {
                                Circle()
                                    .fill(cap.available ? SoteriaTheme.success : SoteriaTheme.textTertiary.opacity(0.45))
                                    .frame(width: 7, height: 7)
                                VStack(alignment: .leading, spacing: 1) {
                                    Text(cap.name)
                                        .font(.system(size: 12.5, weight: .medium))
                                        .foregroundStyle(cap.available ? SoteriaTheme.textPrimary : SoteriaTheme.textSecondary)
                                        .lineLimit(1)
                                    Text(cap.detail)
                                        .font(.system(size: 11))
                                        .foregroundStyle(SoteriaTheme.textTertiary)
                                        .lineLimit(1)
                                        .truncationMode(.tail)
                                }
                                Spacer(minLength: 0)
                            }
                            .padding(.horizontal, 10)
                            .padding(.vertical, 8)
                            .background(
                                SoteriaTheme.well,
                                in: RoundedRectangle(cornerRadius: SoteriaTheme.radiusRow, style: .continuous)
                            )
                            .accessibilityElement(children: .combine)
                            .accessibilityLabel("\(cap.name): \(cap.available ? "Available" : "Unavailable")")
                            .accessibilityValue(cap.detail)
                        }
                    }
                }
            }

            // 4. Recommended actions (only when present)
            if !snapshot.recommendations.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    Text("Recommended Actions")
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                        .padding(.horizontal, 2)

                    VStack(alignment: .leading, spacing: 6) {
                        ForEach(Array(snapshot.recommendations.enumerated()), id: \.offset) { idx, rec in
                            HStack(alignment: .firstTextBaseline, spacing: 8) {
                                Text("\(idx + 1).")
                                    .font(.system(size: 12, weight: .semibold, design: .monospaced))
                                    .foregroundStyle(SoteriaTheme.teal)
                                Text(rec)
                                    .font(.system(size: 13))
                                    .foregroundStyle(SoteriaTheme.textPrimary)
                                    .fixedSize(horizontal: false, vertical: true)
                            }
                        }
                    }
                    .padding(12)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(
                        SoteriaTheme.tealWash.opacity(0.65),
                        in: RoundedRectangle(cornerRadius: SoteriaTheme.radiusWell, style: .continuous)
                    )
                }
            }

            // 5. Collapsible technical details
            if !snapshot.technicalDetails.isEmpty {
                DisclosureGroup(isExpanded: $showTechnicalDetails) {
                    VStack(spacing: 6) {
                        ForEach(snapshot.technicalDetails) { item in
                            HStack(alignment: .firstTextBaseline, spacing: 10) {
                                Text(item.label)
                                    .font(.system(size: 12, weight: .medium))
                                    .foregroundStyle(SoteriaTheme.textTertiary)
                                    .frame(width: 124, alignment: .leading)
                                Text(item.value)
                                    .font(.system(size: 12, design: .monospaced))
                                    .foregroundStyle(SoteriaTheme.textSecondary)
                                    .textSelection(.enabled)
                                    .fixedSize(horizontal: false, vertical: true)
                                Spacer(minLength: 0)
                            }
                        }
                    }
                    .padding(.top, 8)
                } label: {
                    Text("Technical details")
                        .font(.system(size: 12.5, weight: .medium))
                        .foregroundStyle(SoteriaTheme.textSecondary)
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 10)
                .background(
                    SoteriaTheme.well,
                    in: RoundedRectangle(cornerRadius: SoteriaTheme.radiusWell, style: .continuous)
                )
            }
        }
        .frame(maxWidth: SoteriaTheme.readableProseWidth, alignment: .leading)
    }
}

private struct PermissionRowView: View {
    let permission: RuntimePermissionItem
    let onOpenSettings: (String) -> Void

    private var isGranted: Bool { permission.status == "granted" }
    private var isMissing: Bool { permission.status == "missing" }

    var body: some View {
        HStack(spacing: 12) {
            Image(systemName: permission.id == "screen_recording" ? "rectangle.dashed.badge.record" : "hand.raised.app")
                .font(.system(size: 14))
                .foregroundStyle(isGranted ? SoteriaTheme.success : (isMissing ? SoteriaTheme.vermilion : SoteriaTheme.textSecondary))
                .frame(width: 24)

            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 6) {
                    Text(permission.name)
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(SoteriaTheme.textPrimary)

                    Text(permission.status.capitalized)
                        .font(.system(size: 10.5, weight: .semibold))
                        .foregroundStyle(isGranted ? SoteriaTheme.success : (isMissing ? SoteriaTheme.vermilion : SoteriaTheme.textSecondary))
                        .padding(.horizontal, 6)
                        .padding(.vertical, 2)
                        .background(
                            isGranted ? SoteriaTheme.successWash : (isMissing ? SoteriaTheme.vermilionWash : SoteriaTheme.chipFill),
                            in: Capsule()
                        )
                }
                Text(permission.explanation)
                    .font(.system(size: 12))
                    .foregroundStyle(SoteriaTheme.textSecondary)
                    .fixedSize(horizontal: false, vertical: true)
            }

            Spacer(minLength: 8)

            if let target = permission.settingsTarget {
                Button("Open Settings") {
                    onOpenSettings(target)
                }
                .buttonStyle(.plain)
                .font(.system(size: 12, weight: .medium))
                .foregroundStyle(SoteriaTheme.invertedInk)
                .padding(.horizontal, 11)
                .padding(.vertical, 5)
                .background(SoteriaTheme.sendButton, in: Capsule())
                .accessibilityHint("Opens macOS System Settings for \(permission.name)")
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
        .accessibilityElement(children: .combine)
    }
}

struct RuntimeStatusSheet: View {
    @EnvironmentObject var state: AppState
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                HStack(spacing: 8) {
                    SoteriaBrandMark()
                        .frame(width: 22, height: 22)
                    Text("Runtime Status")
                        .font(.system(size: 16, weight: .semibold))
                        .foregroundStyle(SoteriaTheme.textPrimary)
                }
                Spacer()
                Button("Done") { dismiss() }
                    .keyboardShortcut(.cancelAction)
                    .buttonStyle(.plain)
                    .font(.system(size: 13, weight: .medium))
                    .foregroundStyle(SoteriaTheme.textSecondary)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 5)
                    .background(SoteriaTheme.well, in: Capsule())
            }

            ScrollView(.vertical, showsIndicators: false) {
                if let snap = state.runtimeInspection {
                    RuntimeStatusView(snapshot: snap) {
                        Task { await state.refreshRuntimeInspection() }
                    }
                    .environmentObject(state)
                } else {
                    HStack(spacing: 8) {
                        ProgressView().controlSize(.small)
                        Text("Checking runtime capabilities...")
                            .font(.system(size: 13))
                            .foregroundStyle(SoteriaTheme.textSecondary)
                    }
                    .padding(.vertical, 24)
                }
            }
        }
        .padding(20)
        .frame(width: 680, height: 670)
        .background(SoteriaTheme.canvas)
        .task {
            await state.refreshRuntimeInspection()
        }
    }
}
