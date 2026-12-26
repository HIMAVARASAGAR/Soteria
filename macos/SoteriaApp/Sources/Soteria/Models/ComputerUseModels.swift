import Foundation

public enum ComputerUseCoordinateConvention: String, CaseIterable, Identifiable, Equatable {
    case auto = "auto"
    case normalized1000 = "normalized1000"
    case imagePixels = "image_pixels"
    case logicalPixels = "logical_pixels"
    case unitFloat = "unit_float"

    public var id: String { rawValue }

    public var title: String {
        switch self {
        case .auto: return "Auto-detect"
        case .normalized1000: return "Normalized (0–1000)"
        case .imagePixels: return "Screenshot Pixels"
        case .logicalPixels: return "Logical Screen Points"
        case .unitFloat: return "Normalized Float (0–1)"
        }
    }

    public var subtitle: String {
        switch self {
        case .auto:
            return "Automatically detects 0–1000 grids, screenshot pixels, logical Quartz points, or 0–1 floats."
        case .normalized1000:
            return "1000 × 1000 relative grid used by Gemini, Qwen-VL, and UI-TARS models."
        case .imagePixels:
            return "Raw pixel coordinates matching the captured window/display PNG dimensions."
        case .logicalPixels:
            return "macOS Quartz logical screen points (matches display resolution)."
        case .unitFloat:
            return "Normalized floating-point coordinates in [0.0, 1.0]."
        }
    }

    public var wireValue: String {
        switch self {
        case .auto: return "auto"
        case .normalized1000: return "normalized1000"
        case .imagePixels: return "image_pixels"
        case .logicalPixels: return "logical_pixels"
        case .unitFloat: return "unit_float"
        }
    }

    public static func fromWire(_ raw: String?) -> ComputerUseCoordinateConvention {
        guard let cleaned = raw?.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() else {
            return .auto
        }
        switch cleaned {
        case "normalized1000", "normalized_1000", "normalized-1000":
            return .normalized1000
        case "image_pixels", "imagepixels", "image-pixels":
            return .imagePixels
        case "logical_pixels", "logicalpixels", "logical-pixels":
            return .logicalPixels
        case "unit_float", "unitfloat", "unit-float":
            return .unitFloat
        default:
            return .auto
        }
    }
}

public struct ComputerUseRoleSetting: Equatable {
    public var profileID: String?
    public var providerKind: String?
    public var endpoint: String?
    public var model: String

    public init(
        profileID: String? = nil,
        providerKind: String? = nil,
        endpoint: String? = nil,
        model: String
    ) {
        self.profileID = profileID
        self.providerKind = providerKind
        self.endpoint = endpoint
        self.model = model
    }

    public static func decode(_ raw: [String: Any]?) -> ComputerUseRoleSetting? {
        guard let raw else { return nil }
        let pid = (raw["profileId"] as? String) ?? (raw["profile_id"] as? String)
        let pk = (raw["providerKind"] as? String) ?? (raw["provider_kind"] as? String)
        let ep = raw["endpoint"] as? String
        let model = (raw["model"] as? String) ?? ""
        if (pid?.isEmpty ?? true) && (pk?.isEmpty ?? true) && (ep?.isEmpty ?? true) && model.isEmpty {
            return nil
        }
        return ComputerUseRoleSetting(
            profileID: pid?.isEmpty == true ? nil : pid,
            providerKind: pk?.isEmpty == true ? nil : pk,
            endpoint: ep?.isEmpty == true ? nil : ep,
            model: model
        )
    }

    public func encode() -> [String: Any] {
        var out: [String: Any] = ["model": model.trimmingCharacters(in: .whitespacesAndNewlines)]
        if let profileID, !profileID.isEmpty {
            out["profileId"] = profileID
        }
        if let providerKind, !providerKind.isEmpty {
            out["providerKind"] = providerKind
        }
        if let endpoint, !endpoint.isEmpty {
            out["endpoint"] = endpoint
        }
        return out
    }
}

public struct ComputerUseQualificationModel: Equatable {
    public let configurationKey: String?
    public let status: String
    public let workerLatencyMs: Int?
    public let groundingLatencyMs: Int?
    public let groundingAccuracyPx: Double?
    public let detectedConvention: ComputerUseCoordinateConvention
    public let verifiedAt: String?
    public let notes: [String]

    public static func decode(_ raw: [String: Any]?) -> ComputerUseQualificationModel? {
        guard let raw else { return nil }
        let status = ((raw["status"] as? String) ?? "unconfigured").lowercased()
        let wLat = (raw["workerLatencyMs"] as? Int) ?? (raw["worker_latency_ms"] as? Int)
        let gLat = (raw["groundingLatencyMs"] as? Int) ?? (raw["grounding_latency_ms"] as? Int)
        let acc = (raw["groundingAccuracyPx"] as? Double)
            ?? (raw["grounding_accuracy_px"] as? Double)
            ?? ((raw["groundingAccuracyPx"] as? NSNumber)?.doubleValue)
        let conv = ComputerUseCoordinateConvention.fromWire(
            (raw["detectedConvention"] as? String) ?? (raw["detected_convention"] as? String)
        )
        return ComputerUseQualificationModel(
            configurationKey: (raw["configurationKey"] as? String) ?? (raw["configuration_key"] as? String),
            status: status,
            workerLatencyMs: wLat,
            groundingLatencyMs: gLat,
            groundingAccuracyPx: acc,
            detectedConvention: conv,
            verifiedAt: (raw["verifiedAt"] as? String) ?? (raw["verified_at"] as? String),
            notes: (raw["notes"] as? [String]) ?? []
        )
    }
}

public struct ComputerUseConfigModel: Equatable {
    public var worker: ComputerUseRoleSetting?
    public var grounding: ComputerUseRoleSetting?
    public var reflection: ComputerUseRoleSetting?
    public var codeAgent: ComputerUseRoleSetting?
    public var groundingWidth: Int
    public var groundingHeight: Int
    public var coordinateConvention: ComputerUseCoordinateConvention
    public var maxSteps: Int
    public var maxTrajectoryLength: Int
    public var enableReflection: Bool
    public var enableCodeAgent: Bool
    public var qualification: ComputerUseQualificationModel?

    public init(
        worker: ComputerUseRoleSetting? = nil,
        grounding: ComputerUseRoleSetting? = nil,
        reflection: ComputerUseRoleSetting? = nil,
        codeAgent: ComputerUseRoleSetting? = nil,
        groundingWidth: Int = 0,
        groundingHeight: Int = 0,
        coordinateConvention: ComputerUseCoordinateConvention = .auto,
        maxSteps: Int = 15,
        maxTrajectoryLength: Int = 4,
        enableReflection: Bool = true,
        enableCodeAgent: Bool = true,
        qualification: ComputerUseQualificationModel? = nil
    ) {
        self.worker = worker
        self.grounding = grounding
        self.reflection = reflection
        self.codeAgent = codeAgent
        self.groundingWidth = groundingWidth
        self.groundingHeight = groundingHeight
        self.coordinateConvention = coordinateConvention
        self.maxSteps = maxSteps
        self.maxTrajectoryLength = maxTrajectoryLength
        self.enableReflection = enableReflection
        self.enableCodeAgent = enableCodeAgent
        self.qualification = qualification
    }

    public static func decode(_ raw: [String: Any]) -> ComputerUseConfigModel {
        ComputerUseConfigModel(
            worker: ComputerUseRoleSetting.decode(raw["worker"] as? [String: Any]),
            grounding: ComputerUseRoleSetting.decode(raw["grounding"] as? [String: Any]),
            reflection: ComputerUseRoleSetting.decode(raw["reflection"] as? [String: Any]),
            codeAgent: ComputerUseRoleSetting.decode((raw["codeAgent"] as? [String: Any]) ?? (raw["code_agent"] as? [String: Any])),
            groundingWidth: (raw["groundingWidth"] as? Int) ?? (raw["grounding_width"] as? Int) ?? 0,
            groundingHeight: (raw["groundingHeight"] as? Int) ?? (raw["grounding_height"] as? Int) ?? 0,
            coordinateConvention: ComputerUseCoordinateConvention.fromWire(
                (raw["coordinateConvention"] as? String) ?? (raw["coordinate_convention"] as? String)
            ),
            maxSteps: max(1, (raw["maxSteps"] as? Int) ?? (raw["max_steps"] as? Int) ?? 15),
            maxTrajectoryLength: max(1, (raw["maxTrajectoryLength"] as? Int) ?? (raw["max_trajectory_length"] as? Int) ?? 4),
            enableReflection: (raw["enableReflection"] as? Bool) ?? (raw["enable_reflection"] as? Bool) ?? true,
            enableCodeAgent: (raw["enableCodeAgent"] as? Bool) ?? (raw["enable_code_agent"] as? Bool) ?? true,
            qualification: ComputerUseQualificationModel.decode(raw["qualification"] as? [String: Any])
        )
    }

    public func encode() -> [String: Any] {
        var out: [String: Any] = [
            "groundingWidth": max(0, groundingWidth),
            "groundingHeight": max(0, groundingHeight),
            "coordinateConvention": coordinateConvention.wireValue,
            "maxSteps": max(1, min(60, maxSteps)),
            "maxTrajectoryLength": max(1, min(12, maxTrajectoryLength)),
            "enableReflection": enableReflection,
            "enableCodeAgent": enableCodeAgent,
        ]
        out["worker"] = worker?.encode() ?? NSNull()
        out["grounding"] = grounding?.encode() ?? NSNull()
        out["reflection"] = reflection?.encode() ?? NSNull()
        out["codeAgent"] = codeAgent?.encode() ?? NSNull()
        return out
    }
}

public struct ComputerUseEffectiveRole: Equatable {
    public let provider: String
    public let providerKind: String
    public let model: String
    public let inherited: Bool
    public let vision: Bool?
    public let tools: Bool?

    public static func decode(_ raw: [String: Any]?) -> ComputerUseEffectiveRole? {
        guard let raw,
              let provider = raw["provider"] as? String,
              let model = raw["model"] as? String,
              !model.isEmpty else { return nil }
        return ComputerUseEffectiveRole(
            provider: provider,
            providerKind: (raw["provider_kind"] as? String) ?? provider,
            model: model,
            inherited: (raw["inherited"] as? Bool) ?? true,
            vision: raw["vision"] as? Bool,
            tools: raw["tools"] as? Bool
        )
    }
}

public struct ComputerUseHostStatus: Equatable {
    public let screenRecording: String
    public let accessibility: String
    public let logicalDisplay: String
    public let tesseractOCR: Bool
    public let nativeHID: Bool

    public static func decode(_ raw: [String: Any]?) -> ComputerUseHostStatus? {
        guard let raw else { return nil }
        return ComputerUseHostStatus(
            screenRecording: (raw["screen_recording"] as? String) ?? "unknown",
            accessibility: (raw["accessibility"] as? String) ?? "unknown",
            logicalDisplay: (raw["logical_display"] as? String) ?? "unknown",
            tesseractOCR: (raw["tesseract_ocr"] as? Bool) ?? false,
            nativeHID: (raw["native_hid"] as? Bool) ?? true
        )
    }
}

public struct ComputerUseSnapshotModel: Equatable {
    public var config: ComputerUseConfigModel
    public var effectiveWorker: ComputerUseEffectiveRole?
    public var effectiveGrounding: ComputerUseEffectiveRole?
    public var host: ComputerUseHostStatus?
    public var reportLines: [String]

    public static func decode(_ raw: [String: Any]) -> ComputerUseSnapshotModel {
        let cfgDict = (raw["config"] as? [String: Any]) ?? [:]
        return ComputerUseSnapshotModel(
            config: ComputerUseConfigModel.decode(cfgDict),
            effectiveWorker: ComputerUseEffectiveRole.decode(raw["effective_worker"] as? [String: Any]),
            effectiveGrounding: ComputerUseEffectiveRole.decode(raw["effective_grounding"] as? [String: Any]),
            host: ComputerUseHostStatus.decode(raw["host"] as? [String: Any]),
            reportLines: (raw["report_lines"] as? [String]) ?? []
        )
    }
}

public enum ComputerUseRoleKind: Equatable {
    case worker
    case grounder
    case auxiliary
}

public enum ComputerUseModelSuitability: Int, Comparable, Equatable {
    case guiGrounder = 0
    case visionAndTools = 1
    case visionOnly = 2
    case textTools = 3
    case textOnly = 4

    public static func < (lhs: ComputerUseModelSuitability, rhs: ComputerUseModelSuitability) -> Bool {
        lhs.rawValue < rhs.rawValue
    }

    public var badgeLabel: String {
        switch self {
        case .guiGrounder: return "GUI Grounder"
        case .visionAndTools: return "Vision + Tools"
        case .visionOnly: return "Vision"
        case .textTools: return "Tools (Text)"
        case .textOnly: return "Text-only"
        }
    }

    public var isVisionReady: Bool {
        switch self {
        case .guiGrounder, .visionAndTools, .visionOnly:
            return true
        case .textTools, .textOnly:
            return false
        }
    }
}

public enum ComputerUseModelClassifier {
    public static func classify(_ item: ModelCatalogItem, for role: ComputerUseRoleKind) -> ComputerUseModelSuitability {
        let lower = item.id.lowercased()
        let isKnownGrounder = lower.contains("ui-tars")
            || lower.contains("os-atlas")
            || lower.contains("seeclick")
            || lower.contains("aguvis")
            || lower.contains("aria-ui")
            || lower.contains("ground")
            || lower.contains("nemotron-3-nano-omni")

        if role == .grounder && isKnownGrounder {
            return .guiGrounder
        }
        if item.vision && item.tools {
            return .visionAndTools
        }
        if item.vision || isKnownGrounder {
            return .visionOnly
        }
        if role == .auxiliary && item.tools {
            return .textTools
        }
        return .textOnly
    }

    public static func rankedModels(in group: ModelCatalogGroup, for role: ComputerUseRoleKind) -> [ModelCatalogItem] {
        group.models
            .filter { !$0.retired && !$0.unavailable }
            .sorted { lhs, rhs in
                let tierL = classify(lhs, for: role)
                let tierR = classify(rhs, for: role)
                if tierL != tierR { return tierL < tierR }
                if lhs.active != rhs.active { return lhs.active }
                return lhs.id.localizedCaseInsensitiveCompare(rhs.id) == .orderedAscending
            }
    }

    public static func recommendedModelID(in group: ModelCatalogGroup, for role: ComputerUseRoleKind) -> String {
        let ranked = rankedModels(in: group, for: role)
        if role != .auxiliary,
           let active = ranked.first(where: { $0.id == group.activeModel && classify($0, for: role).isVisionReady }) {
            return active.id
        }
        if let top = ranked.first {
            return top.id
        }
        return group.activeModel
    }
}
