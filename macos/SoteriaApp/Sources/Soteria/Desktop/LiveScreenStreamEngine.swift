import AppKit
import ApplicationServices
import CoreGraphics
import CoreMedia
import CoreVideo
import Foundation
import ImageIO
import ScreenCaptureKit
import UniformTypeIdentifiers

/// Continuous, change-gated up to ~30 FPS macOS desktop frame buffer using `ScreenCaptureKit` (`SCStream`).
/// Encodes zero-copy 1:1 logical-point JPEG (`0.72` quality) frames + pre-extracted frontmost AX controls
/// with dual-hash frame dedupe (zero wasted re-encoding of identical frames), automatic live
/// sensitive-window redaction (1Password, Bitwarden, Keychain, Passwords, SecurityAgent),
/// and adaptive post-action frame synchronization.
@MainActor
public final class LiveScreenStreamEngine: NSObject, ObservableObject {
    @Published public private(set) var isStreaming: Bool = false
    @Published public private(set) var latestFrameJPEGBase64: String?
    @Published public private(set) var latestCapturedAt: Date?
    @Published public private(set) var latestDesktopSummary: String = ""
    @Published public private(set) var redactedWindowCount: Int = 0
    @Published public private(set) var imageToQuartzScale: Double = 1.0
    @Published public private(set) var activeDisplayID: CGDirectDisplayID = CGMainDisplayID()
    @Published public private(set) var activeDisplayBounds: CGRect = CGDisplayBounds(CGMainDisplayID())
    @Published public private(set) var frameSequence: UInt64 = 0
    @Published public private(set) var contentChangeSequence: UInt64 = 0
    @Published public private(set) var latestFrameFingerprint: UInt64 = 0
    @Published public private(set) var latestFrameReused: Bool = false
    @Published public var shieldSensitiveWindows: Bool = true {
        didSet {
            shieldState.set(shieldSensitiveWindows)
        }
    }
    public private(set) var lastClickNormalized: (nx: Int, ny: Int)?

    /// Age of the latest cached frame in milliseconds, or `nil` if no frame has been captured yet.
    public var latestFrameAgeMs: Int? {
        guard let ts = latestCapturedAt else { return nil }
        return max(0, Int((Date().timeIntervalSince(ts) * 1000.0).rounded()))
    }

    private final class AtomicBoolBox: @unchecked Sendable {
        private let lock = NSLock()
        private var value: Bool
        init(_ initial: Bool) { self.value = initial }
        func get() -> Bool { lock.withLock { value } }
        func set(_ newValue: Bool) { lock.withLock { value = newValue } }
    }

    private let shieldState = AtomicBoolBox(true)
    private var stream: SCStream?
    private var streamOutput: FrameSampleHandler?
    private var overlayRegistryListenerToken: UUID?
    private let captureQueue = DispatchQueue(
        label: "in.himavarasagar.soteria.wingman.screenstream",
        qos: .utility
    )
    private var metadataTimer: Timer?

    public override init() {
        super.init()
    }

    /// Canonical `0..1000` normalized coordinate -> macOS Quartz logical display point conversion.
    /// Delegates to `DisplayCoordinateMapper` anchored strictly to `CGDisplayBounds(displayID)`.
    public nonisolated static func normalizedToDisplayPoint(
        nx: Double,
        ny: Double,
        displayBounds: CGRect
    ) -> CGPoint {
        DisplayCoordinateMapper.normalizedToDisplayPoint(nx: nx, ny: ny, displayBounds: displayBounds)
    }

    /// Canonical macOS Quartz logical display point -> `0..1000` normalized integer coordinates
    /// against `CGDisplayBounds(displayID)`.
    public nonisolated static func displayPointToNormalized(
        _ point: CGPoint,
        displayBounds: CGRect
    ) -> (nx: Int, ny: Int) {
        DisplayCoordinateMapper.displayPointToNormalized(point, displayBounds: displayBounds)
    }

    /// Renders a high-res local crop (~`sizePt`×`sizePt` logical points) centered at `quartzPoint`
    /// from the latest captured JPEG frame, optionally drawing a subtle 1px crosshair ONLY on the
    /// outbound VLM image at `last_click` so the model sees exact sub-pixel miss offset.
    public func localCropJPEGBase64(
        around quartzPoint: CGPoint,
        sizePt: CGFloat = 360.0,
        drawCrosshair: Bool = true
    ) -> String? {
        guard let b64 = latestFrameJPEGBase64,
              let data = Data(base64Encoded: b64) else {
            return nil
        }
        return Self.renderLocalCropJPEGBase64(
            jpegData: data,
            displayBounds: activeDisplayBounds,
            centerQuartz: quartzPoint,
            cropSizePt: sizePt,
            drawCrosshair: drawCrosshair
        )
    }

    /// Pure local-crop + optional 1px crosshair renderer for unit-testable VLM retry/zoom grounding.
    public nonisolated static func renderLocalCropJPEGBase64(
        jpegData: Data,
        displayBounds: CGRect,
        centerQuartz: CGPoint,
        cropSizePt: CGFloat = 360.0,
        drawCrosshair: Bool = true
    ) -> String? {
        guard displayBounds.width > 0, displayBounds.height > 0,
              let nsImg = NSImage(data: jpegData),
              let cgSrc = nsImg.cgImage(forProposedRect: nil, context: nil, hints: nil) else {
            return nil
        }
        let imgW = CGFloat(cgSrc.width)
        let imgH = CGFloat(cgSrc.height)
        let scaleX = imgW / displayBounds.width
        let scaleY = imgH / displayBounds.height

        let halfW = (cropSizePt * 0.5) * scaleX
        let halfH = (cropSizePt * 0.5) * scaleY
        let cx = (centerQuartz.x - displayBounds.origin.x) * scaleX
        let cyTop = (centerQuartz.y - displayBounds.origin.y) * scaleY

        let desired = CGRect(
            x: cx - halfW,
            y: cyTop - halfH,
            width: halfW * 2.0,
            height: halfH * 2.0
        )
        let clamped = desired.intersection(CGRect(x: 0, y: 0, width: imgW, height: imgH))
        guard !clamped.isNull, clamped.width >= 16, clamped.height >= 16,
              let cropped = cgSrc.cropping(to: clamped.integral) else {
            return nil
        }

        let outW = max(128, Int((cropSizePt * 1.5).rounded()))
        let outH = max(128, Int((CGFloat(outW) * (clamped.height / clamped.width)).rounded()))
        let colorSpace = CGColorSpaceCreateDeviceRGB()
        let bitmapInfo = CGImageAlphaInfo.premultipliedLast.rawValue
        guard let ctx = CGContext(
            data: nil,
            width: outW,
            height: outH,
            bitsPerComponent: 8,
            bytesPerRow: outW * 4,
            space: colorSpace,
            bitmapInfo: bitmapInfo
        ) else {
            return nil
        }
        ctx.interpolationQuality = .high
        ctx.draw(cropped, in: CGRect(x: 0, y: 0, width: outW, height: outH))

        if drawCrosshair {
            let relX = ((cx - clamped.minX) / clamped.width) * CGFloat(outW)
            let relYTop = ((cyTop - clamped.minY) / clamped.height) * CGFloat(outH)
            let relY = CGFloat(outH) - relYTop
            let arm: CGFloat = 14.0
            ctx.setStrokeColor(CGColor(red: 1.0, green: 0.23, blue: 0.19, alpha: 0.92))
            ctx.setLineWidth(1.0)
            ctx.move(to: CGPoint(x: relX - arm, y: relY))
            ctx.addLine(to: CGPoint(x: relX + arm, y: relY))
            ctx.move(to: CGPoint(x: relX, y: relY - arm))
            ctx.addLine(to: CGPoint(x: relX, y: relY + arm))
            ctx.strokePath()
        }

        guard let outCG = ctx.makeImage() else { return nil }
        let rep = NSBitmapImageRep(cgImage: outCG)
        return rep.representation(
            using: .jpeg,
            properties: [.compressionFactor: NSNumber(value: 0.78)]
        )?.base64EncodedString()
    }

    /// Records the most recent Wingman click in canonical `0..1000` coordinates for VLM self-correction.
    public func recordLastClick(at quartzPoint: CGPoint) {
        lastClickNormalized = Self.displayPointToNormalized(quartzPoint, displayBounds: activeDisplayBounds)
    }

    /// Current live mouse cursor position in canonical `0..1000` normalized coordinates.
    public func currentCursorNormalized() -> (nx: Int, ny: Int) {
        let pt = CGEvent(source: nil)?.location ?? .zero
        return Self.displayPointToNormalized(pt, displayBounds: activeDisplayBounds)
    }

    /// Pure window-ID-only exclusion helper: excludes ONLY registered Wingman overlay window IDs,
    /// leaving Soteria's main coding window and all other macOS app windows visible and inspectable.
    public nonisolated static func shouldExcludeWindow(
        windowID: CGWindowID,
        excludedOverlayWindowIDs: Set<CGWindowID>
    ) -> Bool {
        windowID != kCGNullWindowID && excludedOverlayWindowIDs.contains(windowID)
    }

    /// Filters a list of candidate `(windowID, ownerPID)` pairs using window-ID-only exclusion.
    /// Same-PID non-overlay windows (such as Soteria's main coding window) are preserved.
    public nonisolated static func filterVisibleWindowIDs(
        candidateWindowIDs: [CGWindowID],
        excludedOverlayWindowIDs: Set<CGWindowID>
    ) -> [CGWindowID] {
        candidateWindowIDs.filter { !shouldExcludeWindow(windowID: $0, excludedOverlayWindowIDs: excludedOverlayWindowIDs) }
    }

    // MARK: - Pure Privacy & Desktop Metadata Inspection

    public struct VisibleWindowSnapshot: Equatable, Sendable {
        public let ownerName: String
        public let ownerPID: pid_t
        public let windowTitle: String
        public let boundsQuartz: CGRect
        public let isSensitive: Bool
    }

    private nonisolated static let sensitiveOwnerTokens: [String] = [
        "1password",
        "bitwarden",
        "keychain access",
        "passwords",
        "lastpass",
        "dashlane",
        "proton pass",
        "keepass",
        "keepassxc",
        "enpass",
        "nordpass",
        "securityagent",
        "coreautha"
    ]

    private nonisolated static let sensitiveTitleTokens: [String] = [
        "master password",
        "1password",
        "bitwarden",
        "passkey",
        "recovery phrase",
        "seed phrase"
    ]

    private nonisolated static let interactiveAXRoles: Set<String> = [
        "AXButton",
        "AXTextField",
        "AXSearchField",
        "AXTextArea",
        "AXComboBox",
        "AXPopUpButton",
        "AXCheckBox",
        "AXRadioButton",
        "AXTab",
        "AXRadioGroup",
        "AXMenuItem",
        "AXMenuButton",
        "AXLink"
    ]

    /// Pure classifier for password managers, macOS auth prompts, and credential vaults.
    public nonisolated static func isSensitiveWindow(
        ownerName: String,
        bundleID: String? = nil,
        windowTitle: String? = nil
    ) -> Bool {
        let ownerLower = ownerName.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let bundleLower = (bundleID ?? "").trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if ownerLower == "soteria" || bundleLower == "in.himavarasagar.soteria" {
            return false
        }
        if sensitiveOwnerTokens.contains(where: { ownerLower.contains($0) || bundleLower.contains($0) }) {
            return true
        }
        let titleLower = (windowTitle ?? "").trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if !titleLower.isEmpty,
           sensitiveTitleTokens.contains(where: { titleLower.contains($0) }) {
            return true
        }
        return false
    }

    /// Fast (<10ms), timeout-guarded Accessibility control pre-snapshot for the frontmost target app
    /// so any connected LLM can execute 1-step `computer_click` / `computer_type` immediately on Turn 1.
    public nonisolated static func snapshotFrontmostAXControls(
        pid: pid_t,
        maxItems: Int = 18
    ) -> [String] {
        guard pid > 0, AXIsProcessTrusted() else { return [] }
        let appElem = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(appElem, 0.08)
        _ = AXUIElementSetAttributeValue(appElem, "AXEnhancedUserInterface" as CFString, kCFBooleanTrue)

        var winRef: CFTypeRef?
        var err = AXUIElementCopyAttributeValue(appElem, kAXFocusedWindowAttribute as CFString, &winRef)
        if err != .success || winRef == nil {
            err = AXUIElementCopyAttributeValue(appElem, kAXMainWindowAttribute as CFString, &winRef)
        }
        guard err == .success, let rootObj = winRef else { return [] }
        let rootElem = unsafeBitCast(rootObj, to: AXUIElement.self)
        AXUIElementSetMessagingTimeout(rootElem, 0.06)

        var results: [String] = []
        var seenKeys = Set<String>()
        var queue: [(AXUIElement, Int)] = [(rootElem, 0)]
        var visited = 0

        while !queue.isEmpty && results.count < maxItems && visited < 130 {
            let (elem, depth) = queue.removeFirst()
            visited += 1

            var roleRef: CFTypeRef?
            let role: String = {
                if AXUIElementCopyAttributeValue(elem, kAXRoleAttribute as CFString, &roleRef) == .success,
                   let r = roleRef as? String {
                    return r
                }
                return ""
            }()

            if role == "AXSecureTextField" {
                continue
            }

            if interactiveAXRoles.contains(role) {
                var enabledRef: CFTypeRef?
                let isEnabled: Bool = {
                    if AXUIElementCopyAttributeValue(elem, kAXEnabledAttribute as CFString, &enabledRef) == .success,
                       let flag = enabledRef as? Bool {
                        return flag
                    }
                    return true
                }()

                if isEnabled,
                   let label = extractAXLabel(from: elem),
                   let frame = extractAXFrame(from: elem),
                   frame.width >= 8, frame.height >= 8,
                   frame.width <= 1600, frame.height <= 900 {
                    let cx = Int(frame.midX.rounded())
                    let cy = Int(frame.midY.rounded())
                    let shortRole = role.hasPrefix("AX") ? String(role.dropFirst(2)) : role
                    let dedupKey = "\(shortRole)|\(label.lowercased())|\(cx / 12)|\(cy / 12)"
                    if seenKeys.insert(dedupKey).inserted {
                        results.append("  • [\(shortRole)] \"\(label)\" @(\(cx), \(cy))")
                    }
                }
            }

            if depth < 5 {
                var childrenRef: CFTypeRef?
                if AXUIElementCopyAttributeValue(elem, kAXChildrenAttribute as CFString, &childrenRef) == .success,
                   let children = childrenRef as? [AXUIElement] {
                    for child in children.prefix(24) {
                        queue.append((child, depth + 1))
                        if queue.count >= 160 { break }
                    }
                }
            }
        }
        return results
    }

    private nonisolated static func extractAXLabel(from elem: AXUIElement) -> String? {
        let attrs: [String] = [
            kAXTitleAttribute as String,
            kAXDescriptionAttribute as String,
            "AXPlaceholderValue",
            kAXHelpAttribute as String
        ]
        for attr in attrs {
            var valRef: CFTypeRef?
            if AXUIElementCopyAttributeValue(elem, attr as CFString, &valRef) == .success,
               let raw = valRef as? String {
                let cleaned = raw
                    .replacingOccurrences(of: "\n", with: " ")
                    .trimmingCharacters(in: .whitespacesAndNewlines)
                if !cleaned.isEmpty {
                    return String(cleaned.prefix(48))
                }
            }
        }
        return nil
    }

    private nonisolated static func extractAXFrame(from elem: AXUIElement) -> CGRect? {
        var posRef: CFTypeRef?
        var sizeRef: CFTypeRef?
        guard AXUIElementCopyAttributeValue(elem, kAXPositionAttribute as CFString, &posRef) == .success,
              AXUIElementCopyAttributeValue(elem, kAXSizeAttribute as CFString, &sizeRef) == .success,
              let pObj = posRef,
              let sObj = sizeRef,
              CFGetTypeID(pObj) == AXValueGetTypeID(),
              CFGetTypeID(sObj) == AXValueGetTypeID() else {
            return nil
        }
        let axPos = unsafeBitCast(pObj, to: AXValue.self)
        let axSize = unsafeBitCast(sObj, to: AXValue.self)
        var pt = CGPoint.zero
        var sz = CGSize.zero
        guard AXValueGetValue(axPos, .cgPoint, &pt),
              AXValueGetValue(axSize, .cgSize, &sz) else {
            return nil
        }
        return CGRect(origin: pt, size: sz)
    }

    /// Snapshots visible macOS windows in Quartz coordinates, excluding ONLY registered Wingman
    /// overlay window IDs (never the entire `Soteria.app` process/PID) so Soteria's main coding
    /// window stays 100% visible, inspectable, and controllable.
    /// Subtracts opaque windows sitting in front of `target` (in front-to-back Z-order)
    /// so hidden or partially covered sensitive windows NEVER paint dark redaction boxes
    /// over visible foreground apps.
    public nonisolated static func visibleUncoveredRects(
        target: CGRect,
        occluders: [CGRect]
    ) -> [CGRect] {
        var remaining = [target]
        for occ in occluders {
            if remaining.isEmpty { break }
            var next: [CGRect] = []
            for r in remaining {
                let hit = r.intersection(occ)
                if hit.isNull || hit.width <= 0.5 || hit.height <= 0.5 {
                    next.append(r)
                    continue
                }
                // Split `r` around `hit` into up to 4 non-overlapping uncovered strips.
                if hit.minY > r.minY {
                    next.append(CGRect(x: r.minX, y: r.minY, width: r.width, height: hit.minY - r.minY))
                }
                if hit.maxY < r.maxY {
                    next.append(CGRect(x: r.minX, y: hit.maxY, width: r.width, height: r.maxY - hit.maxY))
                }
                if hit.minX > r.minX {
                    next.append(CGRect(x: r.minX, y: hit.minY, width: hit.minX - r.minX, height: hit.height))
                }
                if hit.maxX < r.maxX {
                    next.append(CGRect(x: hit.maxX, y: hit.minY, width: r.maxX - hit.maxX, height: hit.height))
                }
            }
            remaining = next.filter { $0.width > 4 && $0.height > 4 }
        }
        return remaining
    }

    public nonisolated static func snapshotVisibleWindows(
        includeAXControls: Bool = false,
        excludedOverlayWindowIDs: Set<CGWindowID> = WingmanOverlayWindowRegistry.shared.excludedWindowIDs(),
        displayBounds: CGRect? = nil
    ) -> (
        windows: [VisibleWindowSnapshot],
        summary: String,
        sensitiveRects: [CGRect]
    ) {
        let rawList = (CGWindowListCopyWindowInfo(
            [.optionOnScreenOnly, .excludeDesktopElements],
            kCGNullWindowID
        ) as? [[String: Any]]) ?? []

        var snapshots: [VisibleWindowSnapshot] = []
        var sensitiveRects: [CGRect] = []
        var frontOpaqueRects: [CGRect] = []
        var seenApps: [String] = []

        for entry in rawList {
            guard let layer = entry[kCGWindowLayer as String] as? Int, layer >= 0, layer <= 25 else {
                continue
            }
            let rawWinNum = (entry[kCGWindowNumber as String] as? NSNumber)?.uint32Value ?? 0
            let windowID = CGWindowID(rawWinNum)
            if shouldExcludeWindow(windowID: windowID, excludedOverlayWindowIDs: excludedOverlayWindowIDs) {
                continue
            }
            let pid = (entry[kCGWindowOwnerPID as String] as? pid_t) ?? 0
            let alpha = (entry[kCGWindowAlpha as String] as? Double) ?? 1.0
            if alpha <= 0.05 { continue }

            let owner = (entry[kCGWindowOwnerName as String] as? String)?
                .trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
            if owner.isEmpty || owner == "Window Server" || owner == "Dock" || owner == "Control Center" || owner == "Notification Center" {
                continue
            }

            var rect = CGRect.zero
            if let boundsDict = entry[kCGWindowBounds as String] as? NSDictionary,
               let parsed = CGRect(dictionaryRepresentation: boundsDict) {
                rect = parsed
            }
            if rect.width < 48 || rect.height < 36 { continue }

            let rawTitle = (entry[kCGWindowName as String] as? String)?
                .trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
            let bundleID = NSRunningApplication(processIdentifier: pid)?.bundleIdentifier
            let sensitive = isSensitiveWindow(ownerName: owner, bundleID: bundleID, windowTitle: rawTitle)
            if sensitive {
                // Only mask portions of sensitive windows that are actually visible (not occluded
                // behind opaque foreground windows earlier in CGWindowList's front-to-back order).
                let visibleParts = visibleUncoveredRects(target: rect, occluders: frontOpaqueRects)
                sensitiveRects.append(contentsOf: visibleParts)
            }
            if layer == 0 && alpha >= 0.95 {
                frontOpaqueRects.append(rect)
            }
            if !seenApps.contains(owner) {
                seenApps.append(owner)
            }
            if snapshots.count < 8 {
                snapshots.append(
                    VisibleWindowSnapshot(
                        ownerName: owner,
                        ownerPID: pid,
                        windowTitle: sensitive ? "[REDACTED SENSITIVE WINDOW]" : rawTitle,
                        boundsQuartz: rect,
                        isSensitive: sensitive
                    )
                )
            }
        }

        let frontApp = NSWorkspace.shared.frontmostApplication
        var targetPIDForAX: pid_t = 0
        var targetAppIsSensitive = false
        let effectiveFrontName: String = {
            if let front = frontApp,
               let name = front.localizedName,
               !name.isEmpty,
               snapshots.contains(where: { $0.ownerPID == front.processIdentifier }) {
                targetPIDForAX = front.processIdentifier
                targetAppIsSensitive = isSensitiveWindow(
                    ownerName: name,
                    bundleID: front.bundleIdentifier,
                    windowTitle: snapshots.first(where: { $0.ownerPID == front.processIdentifier })?.windowTitle
                )
                return "\(name) (\(front.bundleIdentifier ?? "app"))"
            }
            if let first = snapshots.first {
                targetPIDForAX = first.ownerPID
                targetAppIsSensitive = first.isSensitive
                return first.ownerName
            }
            return "Desktop"
        }()

        let resolvedDisplayBounds: CGRect = {
            if let displayBounds, displayBounds.width > 0, displayBounds.height > 0 {
                return displayBounds
            }
            if let first = snapshots.first {
                return CoordinateConverter.displayBounds(containing: CGPoint(x: first.boundsQuartz.midX, y: first.boundsQuartz.midY))
            }
            return CoordinateConverter.activeDisplayBounds()
        }()
        var lines: [String] = []
        lines.append("Display logical size: \(Int(resolvedDisplayBounds.width))x\(Int(resolvedDisplayBounds.height)) (1:1 image pixels = logical Quartz coordinates)")
        lines.append("Active target app: \(effectiveFrontName)")
        if !seenApps.isEmpty {
            lines.append("Visible apps: \(seenApps.prefix(8).joined(separator: ", "))")
        }
        if !snapshots.isEmpty {
            let winLines = snapshots.prefix(5).map { snap -> String in
                let b = snap.boundsQuartz
                let rectText = "[\(Int(b.origin.x)), \(Int(b.origin.y)), \(Int(b.width))x\(Int(b.height))]"
                if snap.isSensitive {
                    return "  • \(snap.ownerName): [REDACTED] \(rectText)"
                } else if snap.windowTitle.isEmpty {
                    return "  • \(snap.ownerName) \(rectText)"
                } else {
                    let clipped = String(snap.windowTitle.prefix(64))
                    return "  • \(snap.ownerName) — \"\(clipped)\" \(rectText)"
                }
            }
            lines.append("Windows (Quartz coords):\n" + winLines.joined(separator: "\n"))
        }

        if includeAXControls && targetPIDForAX > 0 && !targetAppIsSensitive {
            let controls = snapshotFrontmostAXControls(pid: targetPIDForAX, maxItems: 18)
            if !controls.isEmpty {
                lines.append("Frontmost UI controls (1-step label / screen_coords):\n" + controls.joined(separator: "\n"))
            }
        }

        return (snapshots, lines.joined(separator: "\n"), sensitiveRects)
    }

    public func refreshDesktopMetadataNow(includeAXControls: Bool = false) {
        let snap = Self.snapshotVisibleWindows(
            includeAXControls: includeAXControls,
            displayBounds: activeDisplayBounds
        )
        if latestDesktopSummary != snap.summary {
            latestDesktopSummary = snap.summary
        }
        if redactedWindowCount != snap.sensitiveRects.count {
            redactedWindowCount = snap.sensitiveRects.count
        }
    }

    // MARK: - Pure Frame Dedupe Helpers (Unit-Testable)

    /// Fast sparse FNV-1a BGRA frame fingerprint.
    /// Use `gridSize: 16, shiftBits: 4` for coarse idle change-gating, or
    /// `gridSize: 32, shiftBits: 0` for sharp post-action frame-reuse verification.
    public nonisolated static func computeFrameFingerprint(
        base: UnsafeRawPointer,
        width: Int,
        height: Int,
        bytesPerRow: Int,
        gridSize: Int = 16,
        shiftBits: Int = 4
    ) -> UInt64 {
        guard width > 0, height > 0, bytesPerRow >= width * 4 else { return 0 }
        let ptr = base.assumingMemoryBound(to: UInt8.self)
        let samples = max(4, min(64, gridSize))
        let shift = max(0, min(7, shiftBits))
        var hash: UInt64 = 1469598103934665603
        let stepX = max(1, width / samples)
        let stepY = max(1, height / samples)
        var y = stepY / 2
        while y < height {
            let row = y * bytesPerRow
            var x = stepX / 2
            while x < width {
                let offset = row + x * 4
                let b = UInt64(ptr[offset] >> shift)
                let g = UInt64(ptr[offset + 1] >> shift)
                let r = UInt64(ptr[offset + 2] >> shift)
                let packed = (r << 16) | (g << 8) | b
                hash ^= packed
                hash &*= 1099511628211
                x += stepX
            }
            y += stepY
        }
        return hash
    }

    /// Returns `true` when an identical encoded JPEG frame can be safely reused without
    /// allocating a `CGImage`/`CGContext` or re-running JPEG compression.
    public nonisolated static func shouldReuseEncodedFrame(
        exactFingerprint: UInt64,
        lastEncodedExactFingerprint: UInt64,
        hasCachedFrame: Bool,
        redactionRects: [CGRect],
        lastEncodedRedactionRects: [CGRect],
        timeSinceLastEncodeSec: TimeInterval,
        maxCacheAgeSec: TimeInterval = 4.0
    ) -> Bool {
        guard hasCachedFrame,
              exactFingerprint != 0,
              exactFingerprint == lastEncodedExactFingerprint,
              redactionRects == lastEncodedRedactionRects,
              timeSinceLastEncodeSec >= 0,
              timeSinceLastEncodeSec < maxCacheAgeSec else {
            return false
        }
        return true
    }

    // MARK: - Lifecycle

    public func startStreaming() {
        refreshDesktopMetadataNow(includeAXControls: false)
        startMetadataTimer()
        guard !isStreaming else { return }
        guard CGPreflightScreenCaptureAccess() else { return }

        shieldState.set(shieldSensitiveWindows)
        let liveShieldBox = shieldState
        Task { [weak self] in
            guard let self else { return }
            do {
                let content = try await SCShareableContent.excludingDesktopWindows(
                    false,
                    onScreenWindowsOnly: true
                )
                guard let display = Self.pickActiveDisplay(from: content.displays) else {
                    return
                }
                let excludedIDs = WingmanOverlayWindowRegistry.shared.excludedWindowIDs()
                let excludedWindows = content.windows.filter {
                    Self.shouldExcludeWindow(windowID: $0.windowID, excludedOverlayWindowIDs: excludedIDs)
                }
                let filter = SCContentFilter(
                    display: display,
                    excludingWindows: excludedWindows
                )

                let config = SCStreamConfiguration()
                let canonicalBounds = CGDisplayBounds(display.displayID)
                // Zero-letterbox aspect-ratio lock strictly proportional to CGDisplayBounds(displayID).
                let streamSize = DisplayCoordinateMapper.zeroLetterboxStreamSize(
                    for: canonicalBounds,
                    maxWidth: 1280.0
                )
                let coordScale = Double(canonicalBounds.width) / Double(streamSize.width)
                config.width = streamSize.width
                config.height = streamSize.height
                // 30 FPS change-gated capture: near-zero idle CPU (unchanged frames are skipped before JPEG encode),
                // while post-action adaptive settle detects visual updates in ~33ms instead of ~83ms!
                config.minimumFrameInterval = CMTime(value: 1, timescale: 30)
                config.queueDepth = 2
                config.pixelFormat = kCVPixelFormatType_32BGRA
                // Always show the real macOS cursor so the VLM literally sees where the cursor sits.
                config.showsCursor = true

                await MainActor.run {
                    self.imageToQuartzScale = coordScale
                    self.activeDisplayID = display.displayID
                    self.activeDisplayBounds = canonicalBounds
                }

                let displayFrame = canonicalBounds
                let handler = FrameSampleHandler(
                    displayFrameQuartz: displayFrame,
                    shieldProvider: { liveShieldBox.get() },
                    onFrameEncoded: { [weak self] base64, summary, redactedCount, fp, contentChanged, reused in
                        Task { @MainActor [weak self] in
                            guard let self else { return }
                            if let base64 {
                                self.latestFrameJPEGBase64 = base64
                            }
                            self.latestCapturedAt = Date()
                            if self.latestDesktopSummary != summary {
                                self.latestDesktopSummary = summary
                            }
                            if self.redactedWindowCount != redactedCount {
                                self.redactedWindowCount = redactedCount
                            }
                            self.latestFrameFingerprint = fp
                            self.latestFrameReused = reused
                            if contentChanged {
                                self.contentChangeSequence &+= 1
                            }
                            self.frameSequence &+= 1
                        }
                    }
                )

                let scStream = SCStream(filter: filter, configuration: config, delegate: handler)
                try scStream.addStreamOutput(
                    handler,
                    type: .screen,
                    sampleHandlerQueue: self.captureQueue
                )
                try await scStream.startCapture()
                await MainActor.run {
                    self.streamOutput = handler
                    self.stream = scStream
                    self.activeDisplayID = display.displayID
                    self.isStreaming = true
                    self.installOverlayRegistryListener()
                }
            } catch {
                await MainActor.run {
                    self.isStreaming = false
                }
            }
        }
    }

    private func installOverlayRegistryListener() {
        if let existing = overlayRegistryListenerToken {
            WingmanOverlayWindowRegistry.shared.removeChangeListener(existing)
        }
        overlayRegistryListenerToken = WingmanOverlayWindowRegistry.shared.addChangeListener { [weak self] in
            Task { @MainActor [weak self] in
                self?.refreshContentFilterForOverlayChanges()
            }
        }
    }

    private func refreshContentFilterForOverlayChanges() {
        guard isStreaming, let scStream = stream else { return }
        let targetDisplayID = activeDisplayID
        let excludedIDs = WingmanOverlayWindowRegistry.shared.excludedWindowIDs()
        Task {
            guard let content = try? await SCShareableContent.excludingDesktopWindows(
                false,
                onScreenWindowsOnly: true
            ),
            let display = content.displays.first(where: { $0.displayID == targetDisplayID }) ?? content.displays.first else {
                return
            }
            let excludedWindows = content.windows.filter {
                Self.shouldExcludeWindow(windowID: $0.windowID, excludedOverlayWindowIDs: excludedIDs)
            }
            let filter = SCContentFilter(display: display, excludingWindows: excludedWindows)
            try? await scStream.updateContentFilter(filter)
        }
    }

    public func stopStreaming() {
        if let token = overlayRegistryListenerToken {
            WingmanOverlayWindowRegistry.shared.removeChangeListener(token)
            overlayRegistryListenerToken = nil
        }
        metadataTimer?.invalidate()
        metadataTimer = nil
        let existing = stream
        stream = nil
        streamOutput = nil
        activeDisplayID = CGMainDisplayID()
        activeDisplayBounds = CGDisplayBounds(CGMainDisplayID())
        isStreaming = false
        latestFrameJPEGBase64 = nil
        latestCapturedAt = nil
        latestDesktopSummary = ""
        redactedWindowCount = 0
        frameSequence = 0
        contentChangeSequence = 0
        latestFrameFingerprint = 0
        latestFrameReused = false
        if let existing {
            Task {
                try? await existing.stopCapture()
            }
        }
    }

    private func appendCursorFeedbackHeader(to baseSummary: String) -> String {
        let cur = currentCursorNormalized()
        var header = "coords: normalized 0..1000 | current_cursor: (\(cur.nx), \(cur.ny))"
        if let last = lastClickNormalized {
            header += " | last_click: (\(last.nx), \(last.ny))"
        }
        if baseSummary.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return header
        }
        return "\(header)\n\(baseSummary)"
    }

    /// Instant, zero-blocking grab of the latest already-captured frame from the live stream
    /// plus compact cursor/last-click feedback in canonical `0..1000` coordinates.
    public func instantCachedTurnContext(maxAgeSeconds: TimeInterval = 5.0) -> (jpegBase64: String?, summary: String) {
        let meta = instantCachedTurnContextWithMeta(maxAgeSeconds: maxAgeSeconds)
        return (meta.jpegBase64, meta.summary)
    }

    /// Zero-wait cached frame grab with age and frame-reuse metadata for telemetry.
    public func instantCachedTurnContextWithMeta(
        maxAgeSeconds: TimeInterval = 5.0
    ) -> (jpegBase64: String?, summary: String, ageMs: Int?, frameReused: Bool) {
        let ageMs = latestFrameAgeMs
        let freshFrame: String? = {
            guard let b64 = latestFrameJPEGBase64,
                  let ts = latestCapturedAt,
                  Date().timeIntervalSince(ts) <= maxAgeSeconds else {
                return nil
            }
            return b64
        }()
        return (freshFrame, appendCursorFeedbackHeader(to: latestDesktopSummary), ageMs, latestFrameReused)
    }

    /// Returns a fresh Turn-0 JPEG snapshot + compact cursor feedback for instant 1-step execution.
    public func currentTurnContext(maxAgeSeconds: TimeInterval = 15.0) -> (jpegBase64: String?, summary: String) {
        refreshDesktopMetadataNow(includeAXControls: false)
        let freshFrame: String? = {
            guard let b64 = latestFrameJPEGBase64,
                  let ts = latestCapturedAt,
                  Date().timeIntervalSince(ts) <= maxAgeSeconds else {
                return nil
            }
            return b64
        }()
        return (freshFrame, appendCursorFeedbackHeader(to: latestDesktopSummary))
    }

    /// Adaptive post-action settle & capture: polls `contentChangeSequence` every ~20ms from
    /// `minSettleMs` (35ms) up to `maxSettleMs` (200ms). Snappy native clicks return in ~40–65ms
    /// while Chromium/Electron transitions settle cleanly before the next frame is returned.
    /// Reuses the cached encoded JPEG (zero re-encode overhead) if the screen is byte-sampled identical.
    public func captureAdaptiveTurnContext(
        minSettleMs: Int = ClickPhysics.adaptiveSettleMinMs,
        pollIntervalMs: Int = ClickPhysics.adaptiveSettlePollMs,
        stableAfterChangeMs: Int = ClickPhysics.adaptiveSettleStableMs,
        maxSettleMs: Int = ClickPhysics.adaptiveSettleMaxMs,
        isCancelled: () -> Bool = { false }
    ) async -> (jpegBase64: String?, summary: String, settleMs: Int, captureMs: Int, frameReused: Bool) {
        let settleStart = ContinuousClock.now
        let baselineContentSeq = contentChangeSequence
        let baselineFrameSeq = frameSequence
        var lastSeenContentSeq = baselineContentSeq

        var policy = AdaptiveSettlePolicy.State(
            minSettleMs: minSettleMs,
            pollIntervalMs: pollIntervalMs,
            stableAfterChangeMs: stableAfterChangeMs,
            maxSettleMs: maxSettleMs
        )

        var observedChange = false
        var settledAtMs = 0

        if isStreaming, let output = streamOutput {
            while true {
                let elapsedMs = Self.elapsedMs(since: settleStart)
                let currentContentSeq = contentChangeSequence
                let changedNow = currentContentSeq != lastSeenContentSeq
                lastSeenContentSeq = currentContentSeq
                if changedNow { observedChange = true }

                let decision = policy.step(
                    elapsedMs: elapsedMs,
                    contentChangedSinceLastPoll: changedNow,
                    isCancelled: isCancelled()
                )
                switch decision {
                case .waitMore(let nextPollMs):
                    // Ask the handler to inspect/publish the very next frame once past minSettleMs
                    // so unchanged screens confirm promptly without waiting for the 4s heartbeat.
                    if elapsedMs >= minSettleMs && frameSequence == baselineFrameSeq {
                        output.requestImmediateEncode()
                    }
                    try? await Task.sleep(for: .milliseconds(max(1, nextPollMs)))
                    continue
                case .settled(let didChange):
                    observedChange = didChange
                    settledAtMs = Self.elapsedMs(since: settleStart)
                case .ceilingReached(let didChange):
                    observedChange = didChange
                    settledAtMs = Self.elapsedMs(since: settleStart)
                case .cancelled:
                    let ctx = instantCachedTurnContextWithMeta(maxAgeSeconds: 30.0)
                    let totalMs = Self.elapsedMs(since: settleStart)
                    return (ctx.jpegBase64, ctx.summary, totalMs, 0, true)
                }
                break
            }

            // If ceiling reached and no new sample was even inspected yet, trigger one quick check.
            if !observedChange && frameSequence == baselineFrameSeq && !isCancelled() {
                output.requestImmediateEncode()
                let graceDeadline = ContinuousClock.now + .milliseconds(45)
                while frameSequence == baselineFrameSeq && ContinuousClock.now < graceDeadline && !isCancelled() {
                    try? await Task.sleep(for: .milliseconds(12))
                }
                if contentChangeSequence != baselineContentSeq {
                    observedChange = true
                }
            }
        } else if minSettleMs > 0 {
            try? await Task.sleep(for: .milliseconds(min(60, minSettleMs)))
            settledAtMs = Self.elapsedMs(since: settleStart)
        }

        let captureStart = ContinuousClock.now
        let ctx = currentTurnContext(maxAgeSeconds: 30.0)
        let captureMs = Self.elapsedMs(since: captureStart)
        let reused = !observedChange && (latestFrameReused || frameSequence == baselineFrameSeq) && ctx.jpegBase64 != nil
        return (ctx.jpegBase64, ctx.summary, settledAtMs, captureMs, reused)
    }

    private nonisolated static func elapsedMs(since start: ContinuousClock.Instant) -> Int {
        let d = start.duration(to: ContinuousClock.now)
        let ms = Double(d.components.seconds) * 1000.0 + Double(d.components.attoseconds) / 1_000_000_000_000_000.0
        return max(0, Int(ms.rounded()))
    }

    /// Waits briefly for target UI changes to settle, forces at least one fresh `SCStream` frame encode
    /// (bypassing coarse fingerprint skipping so subtle caret/text updates are never missed, up to `maxWaitMs`),
    /// refreshes metadata, and returns the post-action frame.
    public func captureFreshTurnContext(
        settleMs: Int = 60,
        requireNewFrame: Bool = true,
        maxWaitMs: Int = 260
    ) async -> (jpegBase64: String?, summary: String) {
        let baselineSeq = frameSequence
        if settleMs > 0 {
            try? await Task.sleep(for: .milliseconds(min(600, settleMs)))
        }

        if isStreaming, requireNewFrame, let output = streamOutput {
            output.requestImmediateEncode()
            let deadline = ContinuousClock.now + .milliseconds(max(40, min(600, maxWaitMs)))
            while frameSequence == baselineSeq && ContinuousClock.now < deadline {
                try? await Task.sleep(for: .milliseconds(16))
            }
        }
        return currentTurnContext(maxAgeSeconds: 30.0)
    }

    public func seedFrameForTesting(jpegBase64: String, summary: String = "Test Desktop") {
        latestFrameJPEGBase64 = jpegBase64
        latestCapturedAt = Date()
        latestDesktopSummary = summary
        latestFrameReused = false
        contentChangeSequence &+= 1
        frameSequence &+= 1
    }

    private func startMetadataTimer() {
        metadataTimer?.invalidate()
        metadataTimer = Timer.scheduledTimer(withTimeInterval: 2.0, repeats: true) { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.refreshDesktopMetadataNow(includeAXControls: false)
            }
        }
    }

    private nonisolated static func pickActiveDisplay(from displays: [SCDisplay]) -> SCDisplay? {
        guard !displays.isEmpty else { return nil }
        let mouseAppKit = NSEvent.mouseLocation
        if let screen = NSScreen.screens.first(where: { NSMouseInRect(mouseAppKit, $0.frame, false) }) ?? NSScreen.main,
           let num = screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")] as? NSNumber {
            let did = CGDirectDisplayID(num.uint32Value)
            if let match = displays.first(where: { $0.displayID == did }) {
                return match
            }
        }
        return displays.first
    }
}

// MARK: - Background Change-Gated Sample Handler & Privacy Redactor

private final class FrameSampleHandler: NSObject, SCStreamOutput, SCStreamDelegate {
    private let displayFrameQuartz: CGRect
    private let shieldProvider: @Sendable () -> Bool
    /// Parameters: `(jpegBase64OrNilIfReused, summary, redactedCount, coarseFingerprint, contentChanged, frameReused)`
    private let onFrameEncoded: @Sendable (String?, String, Int, UInt64, Bool, Bool) -> Void

    private var lastCoarseFingerprint: UInt64 = 0
    private var lastEncodedExactFingerprint: UInt64 = 0
    private var lastEncodedRedactRects: [CGRect] = []
    private var hasEncodedFrame: Bool = false
    private var lastEncodeTime: TimeInterval = 0
    private let forceLock = NSLock()
    private var forceNextEncode: Bool = false

    func requestImmediateEncode() {
        forceLock.lock()
        forceNextEncode = true
        forceLock.unlock()
    }

    private func consumeImmediateEncodeRequest() -> Bool {
        forceLock.lock()
        let shouldForce = forceNextEncode
        forceNextEncode = false
        forceLock.unlock()
        return shouldForce
    }

    init(
        displayFrameQuartz: CGRect,
        shieldProvider: @escaping @Sendable () -> Bool,
        onFrameEncoded: @escaping @Sendable (String?, String, Int, UInt64, Bool, Bool) -> Void
    ) {
        self.displayFrameQuartz = displayFrameQuartz
        self.shieldProvider = shieldProvider
        self.onFrameEncoded = onFrameEncoded
        super.init()
    }

    func stream(
        _ stream: SCStream,
        didOutputSampleBuffer sampleBuffer: CMSampleBuffer,
        of type: SCStreamOutputType
    ) {
        guard type == .screen,
              CMSampleBufferIsValid(sampleBuffer),
              let pixelBuffer = CMSampleBufferGetImageBuffer(sampleBuffer) else {
            return
        }

        CVPixelBufferLockBaseAddress(pixelBuffer, .readOnly)
        defer { CVPixelBufferUnlockBaseAddress(pixelBuffer, .readOnly) }

        let width = CVPixelBufferGetWidth(pixelBuffer)
        let height = CVPixelBufferGetHeight(pixelBuffer)
        let bytesPerRow = CVPixelBufferGetBytesPerRow(pixelBuffer)
        guard width >= 64, height >= 64,
              let baseAddress = CVPixelBufferGetBaseAddress(pixelBuffer) else {
            return
        }

        // Fast dual-hash change gate:
        // 1. 16x16 coarse 4-bit fingerprint skips static idle frames at near-zero CPU cost.
        // 2. 32x32 full 8-bit exact fingerprint avoids redundant JPEG re-encodes even on forced checks.
        let forceEncode = consumeImmediateEncodeRequest()
        let coarseFP = LiveScreenStreamEngine.computeFrameFingerprint(
            base: baseAddress,
            width: width,
            height: height,
            bytesPerRow: bytesPerRow,
            gridSize: 16,
            shiftBits: 4
        )
        let now = ProcessInfo.processInfo.systemUptime
        let elapsedSinceEncode = now - lastEncodeTime
        if !forceEncode && hasEncodedFrame && coarseFP == lastCoarseFingerprint && elapsedSinceEncode < 4.0 {
            return
        }

        let exactFP = LiveScreenStreamEngine.computeFrameFingerprint(
            base: baseAddress,
            width: width,
            height: height,
            bytesPerRow: bytesPerRow,
            gridSize: 32,
            shiftBits: 0
        )

        let winSnap = LiveScreenStreamEngine.snapshotVisibleWindows(
            includeAXControls: false,
            displayBounds: displayFrameQuartz
        )
        let shouldShield = shieldProvider()
        let redactRects = shouldShield ? winSnap.sensitiveRects : []

        if LiveScreenStreamEngine.shouldReuseEncodedFrame(
            exactFingerprint: exactFP,
            lastEncodedExactFingerprint: lastEncodedExactFingerprint,
            hasCachedFrame: hasEncodedFrame,
            redactionRects: redactRects,
            lastEncodedRedactionRects: lastEncodedRedactRects,
            timeSinceLastEncodeSec: elapsedSinceEncode,
            maxCacheAgeSec: 4.0
        ) {
            lastCoarseFingerprint = coarseFP
            onFrameEncoded(nil, winSnap.summary, redactRects.count, coarseFP, false, true)
            return
        }

        let contentChanged = !hasEncodedFrame || exactFP != lastEncodedExactFingerprint || redactRects != lastEncodedRedactRects
        guard let jpegBase64 = Self.encodeBGRAFrameToJPEGBase64(
            baseAddress: baseAddress,
            width: width,
            height: height,
            bytesPerRow: bytesPerRow,
            displayFrameQuartz: displayFrameQuartz,
            redactionRectsQuartz: redactRects
        ) else {
            return
        }

        lastCoarseFingerprint = coarseFP
        lastEncodedExactFingerprint = exactFP
        lastEncodedRedactRects = redactRects
        hasEncodedFrame = true
        lastEncodeTime = now
        onFrameEncoded(jpegBase64, winSnap.summary, redactRects.count, coarseFP, contentChanged, false)
    }

    private static func encodeBGRAFrameToJPEGBase64(
        baseAddress: UnsafeMutableRawPointer,
        width: Int,
        height: Int,
        bytesPerRow: Int,
        displayFrameQuartz: CGRect,
        redactionRectsQuartz: [CGRect]
    ) -> String? {
        let colorSpace = CGColorSpaceCreateDeviceRGB()
        let bitmapInfo = CGBitmapInfo.byteOrder32Little.rawValue
            | CGImageAlphaInfo.premultipliedFirst.rawValue

        guard let provider = CGDataProvider(
            dataInfo: nil,
            data: baseAddress,
            size: height * bytesPerRow,
            releaseData: { _, _, _ in }
        ),
        let srcImage = CGImage(
            width: width,
            height: height,
            bitsPerComponent: 8,
            bitsPerPixel: 32,
            bytesPerRow: bytesPerRow,
            space: colorSpace,
            bitmapInfo: CGBitmapInfo(rawValue: bitmapInfo),
            provider: provider,
            decode: nil,
            shouldInterpolate: true,
            intent: .defaultIntent
        ) else {
            return nil
        }

        let outCG: CGImage
        if redactionRectsQuartz.isEmpty || displayFrameQuartz.width <= 0 || displayFrameQuartz.height <= 0 {
            // Zero-copy fast path: skip the ~4MB BGRA CGContext allocation & memcpy when no windows need masking.
            outCG = srcImage
        } else {
            guard let ctx = CGContext(
                data: nil,
                width: width,
                height: height,
                bitsPerComponent: 8,
                bytesPerRow: width * 4,
                space: colorSpace,
                bitmapInfo: bitmapInfo
            ) else {
                return nil
            }

            let canvasRect = CGRect(x: 0, y: 0, width: width, height: height)
            ctx.draw(srcImage, in: canvasRect)

            // Mask out sensitive password manager / credential windows in CGContext bottom-left coordinates.
            let scaleX = CGFloat(width) / displayFrameQuartz.width
            let scaleY = CGFloat(height) / displayFrameQuartz.height
            ctx.setFillColor(CGColor(red: 0.07, green: 0.08, blue: 0.11, alpha: 1.0))
            ctx.setStrokeColor(CGColor(red: 0.22, green: 0.62, blue: 0.98, alpha: 0.85))
            ctx.setLineWidth(2.0)

            for qRect in redactionRectsQuartz {
                let localX = (qRect.origin.x - displayFrameQuartz.origin.x) * scaleX
                let localTopY = (qRect.origin.y - displayFrameQuartz.origin.y) * scaleY
                let rw = qRect.width * scaleX
                let rh = qRect.height * scaleY
                let cgY = CGFloat(height) - localTopY - rh
                let maskRect = CGRect(x: localX, y: cgY, width: rw, height: rh)
                    .insetBy(dx: -2, dy: -2)
                    .intersection(canvasRect)
                if !maskRect.isNull && maskRect.width > 4 && maskRect.height > 4 {
                    ctx.fill(maskRect)
                    ctx.stroke(maskRect)
                }
            }

            guard let masked = ctx.makeImage() else { return nil }
            outCG = masked
        }

        // Direct ImageIO JPEG encode (faster and lower allocation overhead than NSBitmapImageRep).
        let mutableData = NSMutableData()
        guard let dest = CGImageDestinationCreateWithData(
            mutableData,
            UTType.jpeg.identifier as CFString,
            1,
            nil
        ) else {
            return nil
        }
        let options: [CFString: Any] = [
            kCGImageDestinationLossyCompressionQuality: 0.72
        ]
        CGImageDestinationAddImage(dest, outCG, options as CFDictionary)
        guard CGImageDestinationFinalize(dest) else {
            return nil
        }
        return (mutableData as Data).base64EncodedString()
    }
}
