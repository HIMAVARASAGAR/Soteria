import AppKit
import ApplicationServices
import CoreGraphics
import Foundation

/// Direct, high-speed macOS desktop executor for Wingman's standalone flow.
/// Animates Wingman's sleek cursor and dispatches hybrid AX + WindowServer HID clicks,
/// Unicode typing, shortcuts, scrolling, and app activation across all macOS apps
/// (including non-AX WebViews like Gemini, Catalyst, Electron, browsers, and canvases).
@MainActor
public enum WingmanDesktopExecutor {

    public struct ResolvedTargetApp: Sendable {
        public let pid: pid_t
        public let name: String
        public let windowBounds: CGRect
    }

    public nonisolated static let maxBatchActions: Int = 10

    /// Pure monotonic millisecond elapsed helper using `ContinuousClock`.
    private nonisolated static func elapsedMs(since start: ContinuousClock.Instant) -> Int {
        let d = start.duration(to: ContinuousClock.now)
        let ms = Double(d.components.seconds) * 1000.0 + Double(d.components.attoseconds) / 1_000_000_000_000_000.0
        return max(0, Int(ms.rounded()))
    }

    /// Executes a batch of action payloads sequentially with zero inter-step delay,
    /// checking cancellation before every step and stopping immediately on cancellation
    /// or `permission_denied` (or any failure when `stopOnError` is true).
    public static func executeBatchSteps(
        steps: [[String: Any]],
        maxSteps: Int = maxBatchActions,
        stopOnError: Bool = true,
        isCancelled: () -> Bool = { false },
        runStep: (_ index: Int, _ step: [String: Any]) async -> [String: Any]
    ) async -> (
        ok: Bool,
        executedCount: Int,
        totalExecMs: Int,
        lastResult: [String: Any],
        errorKind: String?
    ) {
        let capped = Array(steps.prefix(max(0, maxSteps)))
        guard !capped.isEmpty else {
            return (false, 0, 0, ["ok": false, "summary": "Empty batch", "error_kind": "invalid_input"], "invalid_input")
        }

        var executed = 0
        var totalExecMs = 0
        var lastResult: [String: Any] = ["ok": true, "summary": "Batch completed"]
        for (idx, step) in capped.enumerated() {
            if isCancelled() {
                return (
                    false,
                    executed,
                    totalExecMs,
                    ["ok": false, "summary": "Batch cancelled before step \(idx + 1)", "error_kind": "cancelled"],
                    "cancelled"
                )
            }
            var stepParams = step
            stepParams["skip_capture"] = true
            let res = await runStep(idx, stepParams)
            executed += 1
            totalExecMs += (res["exec_ms"] as? Int) ?? 0
            lastResult = res

            let ok = (res["ok"] as? Bool) ?? false
            let kind = res["error_kind"] as? String
            if !ok {
                if kind == "cancelled" || kind == "permission_denied" || stopOnError {
                    return (false, executed, totalExecMs, res, kind ?? "unknown")
                }
            }
        }
        return (true, executed, totalExecMs, lastResult, nil)
    }

    private static func currentSpeedHint(to target: CGPoint) -> CGFloat {
        let cur = CGEvent(source: nil)?.location ?? target
        return ClickPhysics.recommendedSpeedHint(distancePt: hypot(target.x - cur.x, target.y - cur.y))
    }

    private static func errorResponse(
        summary: String,
        errorKind: String,
        execMs: Int = 0,
        targetApp: String? = nil,
        batchedCount: Int = 1
    ) -> [String: Any] {
        var out: [String: Any] = [
            "ok": false,
            "summary": summary,
            "error_kind": errorKind,
            "capture_ms": 0,
            "exec_ms": execMs,
            "settle_ms": 0,
            "frame_reused": false,
            "batched_count": batchedCount,
        ]
        if let targetApp, !targetApp.isEmpty {
            out["app_used"] = targetApp
            out["target_app"] = targetApp
        }
        return out
    }

    public static func execute(
        params: [String: Any],
        overlay: DesktopOverlayEngine,
        screenStream: LiveScreenStreamEngine,
        presentOverlays: Bool,
        isCancelled: () -> Bool = { false }
    ) async -> [String: Any] {
        let actionStart = ContinuousClock.now
        let action = ((params["action"] as? String) ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        let displayID = screenStream.activeDisplayID
        let displayBounds = screenStream.activeDisplayBounds
        let scale = screenStream.imageToQuartzScale
        let isNormalized = (params["normalized"] as? Bool) ?? true
        let skipCapture = (params["skip_capture"] as? Bool) ?? false
        let rawX = (params["x"] as? NSNumber)?.doubleValue
        let rawY = (params["y"] as? NSNumber)?.doubleValue
        let resolvedPoint: CGPoint? = {
            guard let rx = rawX, let ry = rawY else { return nil }
            if isNormalized {
                return DisplayCoordinateMapper.toQuartzPoint(
                    .normalized(nx: rx, ny: ry, displayID: displayID),
                    boundsProvider: { _ in displayBounds }
                )
            }
            return DisplayCoordinateMapper.clampPoint(
                CGPoint(x: displayBounds.origin.x + rx * scale, y: displayBounds.origin.y + ry * scale),
                to: displayBounds
            )
        }()
        let appHint = (params["app"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines)

        switch action {
        case "batch", "batch_actions":
            guard let rawSteps = params["actions"] as? [[String: Any]], !rawSteps.isEmpty else {
                return errorResponse(summary: "Missing or empty batch actions", errorKind: "invalid_input", execMs: elapsedMs(since: actionStart), batchedCount: 0)
            }
            let stopOnError = (params["stop_on_error"] as? Bool) ?? true
            let batchOutcome = await executeBatchSteps(
                steps: rawSteps,
                maxSteps: maxBatchActions,
                stopOnError: stopOnError,
                isCancelled: isCancelled
            ) { _, stepParams in
                await execute(
                    params: stepParams,
                    overlay: overlay,
                    screenStream: screenStream,
                    presentOverlays: presentOverlays,
                    isCancelled: isCancelled
                )
            }
            let targetApp = (batchOutcome.lastResult["target_app"] as? String)
                ?? (batchOutcome.lastResult["app_used"] as? String)
                ?? appHint
            if !batchOutcome.ok {
                if presentOverlays && batchOutcome.errorKind == "cancelled" {
                    overlay.flashInterruptFeedback(kind: .cancel)
                }
                let failSummary = (batchOutcome.lastResult["summary"] as? String) ?? "Batch failed"
                return errorResponse(
                    summary: failSummary,
                    errorKind: batchOutcome.errorKind ?? "unknown",
                    execMs: batchOutcome.totalExecMs,
                    targetApp: targetApp,
                    batchedCount: batchOutcome.executedCount
                )
            }
            let summary = "Executed \(batchOutcome.executedCount) actions"
            if skipCapture {
                return buildResponse(
                    ok: true,
                    summary: summary,
                    appUsed: targetApp,
                    snapshot: nil,
                    execMs: batchOutcome.totalExecMs,
                    settleMs: 0,
                    captureMs: 0,
                    frameReused: false,
                    batchedCount: batchOutcome.executedCount
                )
            }
            let snap = await screenStream.captureAdaptiveTurnContext(
                minSettleMs: ClickPhysics.adaptiveSettleMinMs,
                pollIntervalMs: ClickPhysics.adaptiveSettlePollMs,
                stableAfterChangeMs: ClickPhysics.adaptiveSettleStableMs,
                maxSettleMs: ClickPhysics.adaptiveSettleMaxMs,
                isCancelled: isCancelled
            )
            return buildResponse(
                ok: true,
                summary: summary,
                appUsed: targetApp,
                snapshot: (snap.jpegBase64, snap.summary),
                execMs: batchOutcome.totalExecMs,
                settleMs: snap.settleMs,
                captureMs: snap.captureMs,
                frameReused: snap.frameReused,
                batchedCount: batchOutcome.executedCount
            )

        case "point_at":
            let pt = resolvedPoint ?? CGPoint(x: displayBounds.midX, y: displayBounds.midY)
            let x = Double(pt.x)
            let y = Double(pt.y)
            let w = max(28.0, ((params["width"] as? NSNumber)?.doubleValue ?? 40.0) * scale)
            let h = max(28.0, ((params["height"] as? NSNumber)?.doubleValue ?? 40.0) * scale)
            let rect = CGRect(x: x - w * 0.5, y: y - h * 0.5, width: w, height: h)
            if presentOverlays {
                overlay.moveFloatingCursor(
                    to: pt,
                    click: false,
                    speedHint: currentSpeedHint(to: pt),
                    actionLabel: "Point",
                    targetApp: appHint,
                    targetRect: rect,
                    actionKind: .move
                )
            }
            let execMs = elapsedMs(since: actionStart)
            return [
                "ok": true,
                "summary": "Pointed on screen",
                "anchor_rect": [Double(rect.minX), Double(rect.minY), Double(rect.width), Double(rect.height)],
                "capture_ms": 0,
                "exec_ms": execMs,
                "settle_ms": 0,
                "frame_reused": false,
                "batched_count": 1,
            ]

        case "focus_app":
            let target = ((params["target"] as? String) ?? (params["app"] as? String) ?? "")
                .trimmingCharacters(in: .whitespacesAndNewlines)
            guard !target.isEmpty else {
                return errorResponse(summary: "Missing target app name or bundle ID", errorKind: "invalid_input", execMs: elapsedMs(since: actionStart))
            }
            let targetLower = target.lowercased()
            let running = NSWorkspace.shared.runningApplications.filter { $0.activationPolicy == .regular }
            let matched = running.first {
                ($0.bundleIdentifier?.lowercased() == targetLower)
                    || ($0.localizedName?.lowercased() == targetLower)
            } ?? running.first {
                ($0.bundleIdentifier?.lowercased().contains(targetLower) == true)
                    || ($0.localizedName?.lowercased().contains(targetLower) == true)
            }
            var activatedName = target
            if let app = matched {
                activatedName = app.localizedName ?? target
                app.unhide()
                let ok = ClickPhysics.activateAppAndWait(pid: app.processIdentifier, isCancelled: isCancelled)
                if !ok {
                    return errorResponse(summary: "Cancelled activating \(activatedName)", errorKind: "cancelled", execMs: elapsedMs(since: actionStart), targetApp: activatedName)
                }
            } else if let appURL = NSWorkspace.shared.urlForApplication(withBundleIdentifier: target)
                ?? findApplicationURL(matchingName: target) {
                let config = NSWorkspace.OpenConfiguration()
                config.activates = true
                let opened = try? await NSWorkspace.shared.openApplication(at: appURL, configuration: config)
                activatedName = opened?.localizedName ?? appURL.deletingPathExtension().lastPathComponent
                _ = ClickPhysics.sleepCancellable(ms: 250, isCancelled: isCancelled)
            } else {
                return errorResponse(summary: "App not found: \(target)", errorKind: "target_missing", execMs: elapsedMs(since: actionStart))
            }
            let execMs = elapsedMs(since: actionStart)
            let snap = await screenStream.captureAdaptiveTurnContext(
                minSettleMs: ClickPhysics.adaptiveSettleMinMs,
                pollIntervalMs: ClickPhysics.adaptiveSettlePollMs,
                stableAfterChangeMs: ClickPhysics.adaptiveSettleStableMs,
                maxSettleMs: ClickPhysics.adaptiveSettleMaxMs,
                isCancelled: isCancelled
            )
            return buildResponse(
                ok: true,
                summary: "Focused \(activatedName)",
                appUsed: activatedName,
                snapshot: (snap.jpegBase64, snap.summary),
                execMs: execMs,
                settleMs: snap.settleMs,
                captureMs: snap.captureMs,
                frameReused: snap.frameReused
            )

        case "quit_app":
            let target = ((params["target"] as? String) ?? (params["app"] as? String) ?? "")
                .trimmingCharacters(in: .whitespacesAndNewlines)
            guard !target.isEmpty else {
                return errorResponse(summary: "Missing target app name or bundle ID", errorKind: "invalid_input", execMs: elapsedMs(since: actionStart))
            }
            let targetLower = target.lowercased()
            let myPID = ProcessInfo.processInfo.processIdentifier
            let running = NSWorkspace.shared.runningApplications.filter {
                $0.activationPolicy == .regular && $0.processIdentifier != myPID
            }
            guard let app = running.first(where: {
                ($0.bundleIdentifier?.lowercased() == targetLower)
                    || ($0.localizedName?.lowercased() == targetLower)
            }) ?? running.first(where: {
                ($0.bundleIdentifier?.lowercased().contains(targetLower) == true)
                    || ($0.localizedName?.lowercased().contains(targetLower) == true)
            }) else {
                return errorResponse(summary: "Running app not found: \(target)", errorKind: "target_missing", execMs: elapsedMs(since: actionStart))
            }
            let quitName = app.localizedName ?? target
            let didQuit = app.terminate()
            let execMs = elapsedMs(since: actionStart)
            let snap = screenStream.instantCachedTurnContextWithMeta()
            return buildResponse(
                ok: didQuit,
                summary: didQuit ? "Quit \(quitName)" : "Could not quit \(quitName)",
                appUsed: quitName,
                snapshot: (snap.jpegBase64, snap.summary),
                execMs: execMs,
                captureMs: 0,
                frameReused: snap.frameReused
            )

        case "read_os_context":
            let front = NSWorkspace.shared.frontmostApplication
            let frontName = front?.localizedName ?? "Desktop"
            let frontBundle = front?.bundleIdentifier ?? ""
            let frontPID = front?.processIdentifier ?? 0
            let selectedText = readSelectedTextViaAX(pid: frontPID)
            let activeURL = readActiveBrowserURL(bundleID: frontBundle)
            let axControls = LiveScreenStreamEngine.snapshotFrontmostAXControls(pid: frontPID, maxItems: 22)
            let runningApps = NSWorkspace.shared.runningApplications
                .filter { $0.activationPolicy == .regular }
                .compactMap { app -> String? in
                    guard let name = app.localizedName, !name.isEmpty else { return nil }
                    if let bid = app.bundleIdentifier, !bid.isEmpty {
                        return "\(name) (\(bid))"
                    }
                    return name
                }
            var lines: [String] = []
            lines.append("frontmost_app: \(frontName)\(frontBundle.isEmpty ? "" : " (\(frontBundle))") pid=\(frontPID)")
            if let url = activeURL, !url.isEmpty {
                lines.append("active_browser_url: \(url)")
            }
            if let sel = selectedText, !sel.isEmpty {
                let clipped = sel.count > 1200 ? String(sel.prefix(1200)) + "…" : sel
                lines.append("selected_text: \(clipped)")
            }
            if !axControls.isEmpty {
                lines.append("ax_controls:\n" + axControls.map { "  - \($0)" }.joined(separator: "\n"))
            }
            if !runningApps.isEmpty {
                lines.append("running_apps: " + runningApps.prefix(20).joined(separator: ", "))
            }
            let snap = screenStream.instantCachedTurnContextWithMeta()
            var res = buildResponse(
                ok: true,
                summary: lines.joined(separator: "\n"),
                appUsed: frontName,
                snapshot: (snap.jpegBase64, snap.summary),
                execMs: elapsedMs(since: actionStart),
                captureMs: 0,
                frameReused: snap.frameReused
            )
            res["screen_summary"] = lines.joined(separator: "\n") + "\n" + snap.summary
            return res

        case "zoom_inspect":
            let pt = resolvedPoint ?? CGPoint(x: displayBounds.midX, y: displayBounds.midY)
            let norm = DisplayCoordinateMapper.displayPointToNormalized(pt, displayBounds: displayBounds)
            let captureStart = ContinuousClock.now
            let cropB64 = screenStream.localCropJPEGBase64(around: pt, sizePt: 360.0, drawCrosshair: true)
            let snap = screenStream.instantCachedTurnContextWithMeta()
            let captureMs = elapsedMs(since: captureStart)
            return [
                "ok": cropB64 != nil,
                "summary": "Zoomed around (\(norm.nx), \(norm.ny))",
                "screen_jpeg_base64": cropB64 ?? snap.jpegBase64 ?? "",
                "screen_summary": "local_crop: 360x360pt centered at (\(norm.nx), \(norm.ny)) with 1px crosshair\n\(snap.summary)",
                "capture_ms": captureMs,
                "exec_ms": max(0, elapsedMs(since: actionStart) - captureMs),
                "settle_ms": 0,
                "frame_reused": snap.frameReused,
                "batched_count": 1,
            ]

        case "wait":
            let ms = max(50, min(3000, (params["ms"] as? NSNumber)?.intValue ?? 200))
            if presentOverlays {
                overlay.showCursorActionPill(label: "Wait", targetApp: appHint, kind: .wait, durationMs: min(1400, ms + 250))
            }
            if !ClickPhysics.sleepCancellable(ms: ms, isCancelled: isCancelled) {
                if presentOverlays { overlay.flashInterruptFeedback(kind: .cancel) }
                return errorResponse(summary: "Cancelled during wait", errorKind: "cancelled", execMs: elapsedMs(since: actionStart))
            }
            let execMs = elapsedMs(since: actionStart)
            if skipCapture {
                return buildResponse(
                    ok: true,
                    summary: "Waited \(ms)ms",
                    appUsed: appHint,
                    snapshot: nil,
                    execMs: execMs
                )
            }
            let snap = await screenStream.captureAdaptiveTurnContext(
                minSettleMs: 0,
                pollIntervalMs: ClickPhysics.adaptiveSettlePollMs,
                stableAfterChangeMs: 20,
                maxSettleMs: ClickPhysics.adaptiveSettleMaxMs,
                isCancelled: isCancelled
            )
            return buildResponse(
                ok: true,
                summary: "Waited \(ms)ms",
                appUsed: appHint,
                snapshot: (snap.jpegBase64, snap.summary),
                execMs: execMs,
                settleMs: snap.settleMs,
                captureMs: snap.captureMs,
                frameReused: snap.frameReused
            )

        case "click", "double_click":
            guard let rawPt = resolvedPoint else {
                return errorResponse(summary: "Missing (x, y) coordinates", errorKind: "invalid_input", execMs: elapsedMs(since: actionStart))
            }
            // Snap slightly off-center clicks onto compact interactive AX controls (≤ 240×120pt),
            // leaving oversized containers, canvases, and non-AX WebUI cards untouched.
            let snapped = AXElementSnapper.snapPointAndFrameIfInteractive(rawPt)
            let pt = snapped.point
            let targetRect = snapped.targetRect
            let resolved = resolveTargetApp(at: pt, appHint: appHint, fallbackDisplayBounds: displayBounds)
            let appLabel = resolved?.name ?? appHint ?? "Desktop"
            if let resolved {
                if !AXIsProcessTrusted() {
                    return errorResponse(
                        summary: "Accessibility permission required to safely verify target fields",
                        errorKind: "permission_denied",
                        execMs: elapsedMs(since: actionStart),
                        targetApp: resolved.name
                    )
                }
                if isSecureTextField(pid: resolved.pid, at: pt) {
                    return errorResponse(
                        summary: "Skipped password field for safety",
                        errorKind: "permission_denied",
                        execMs: elapsedMs(since: actionStart),
                        targetApp: resolved.name
                    )
                }
            }

            let buttonStr = ((params["button"] as? String) ?? "left").lowercased()
            let button: ClickPhysics.MouseButton = buttonStr == "right" ? .right : (buttonStr == "center" ? .center : .left)
            let clicks = action == "double_click"
                ? 2
                : max(1, min(3, (params["clicks"] as? NSNumber)?.intValue ?? 1))
            let isRight = (button == .right)

            // Smart unfocused-app activation: poll frontmostApplication in 10ms steps up to 150ms + 25ms settle.
            if let resolved {
                let frontPID = NSWorkspace.shared.frontmostApplication?.processIdentifier ?? 0
                if frontPID != resolved.pid {
                    if !ClickPhysics.activateAppAndWait(pid: resolved.pid, isCancelled: isCancelled) {
                        if presentOverlays { overlay.flashInterruptFeedback(kind: .cancel) }
                        return errorResponse(summary: "Cancelled before click", errorKind: "cancelled", execMs: elapsedMs(since: actionStart), targetApp: appLabel)
                    }
                }
            }

            if isCancelled() {
                if presentOverlays { overlay.flashInterruptFeedback(kind: .cancel) }
                return errorResponse(summary: "Cancelled before click", errorKind: "cancelled", execMs: elapsedMs(since: actionStart), targetApp: appLabel)
            }

            let baselineFingerprint = screenStream.latestFrameFingerprint
            if presentOverlays {
                let actionLabel = isRight ? "Right-click" : (clicks == 2 ? "Double-click" : "Click")
                overlay.moveFloatingCursor(
                    to: pt,
                    click: true,
                    speedHint: currentSpeedHint(to: pt),
                    actionLabel: actionLabel,
                    targetApp: appLabel,
                    targetRect: targetRect,
                    actionKind: clicks == 2 ? .doubleClick : .click
                )
            }
            let overlayWins = OverlayClickGuard.activeRegisteredOverlayWindows()
            let didClick = OverlayClickGuard.withPassThrough(at: pt, overlayWindows: overlayWins) {
                performHIDClick(at: pt, button: button, clicks: clicks, isCancelled: isCancelled)
            }
            if didClick {
                screenStream.recordLastClick(at: pt)
                if presentOverlays {
                    overlay.showClickConfirmation(at: pt, targetRect: targetRect, isDoubleClick: clicks == 2)
                }
            } else {
                if presentOverlays { overlay.flashInterruptFeedback(kind: .cancel) }
                return errorResponse(summary: "Click cancelled safely", errorKind: "cancelled", execMs: elapsedMs(since: actionStart), targetApp: appLabel)
            }

            let execMs = elapsedMs(since: actionStart)
            let label = isRight ? "Right-clicked in \(appLabel)" : (clicks == 2 ? "Double-clicked in \(appLabel)" : "Clicked in \(appLabel)")
            if skipCapture {
                return buildResponse(
                    ok: true,
                    summary: label,
                    appUsed: appLabel,
                    snapshot: nil,
                    execMs: execMs
                )
            }
            // Adaptive post-click settle (~35ms..200ms): snappy native clicks return in ~40-65ms,
            // while Chromium/Electron animations still settle completely before the next screenshot.
            let snap = await screenStream.captureAdaptiveTurnContext(
                minSettleMs: ClickPhysics.adaptiveSettleMinMs,
                pollIntervalMs: ClickPhysics.adaptiveSettlePollMs,
                stableAfterChangeMs: ClickPhysics.adaptiveSettleStableMs,
                maxSettleMs: ClickPhysics.adaptiveSettleMaxMs,
                isCancelled: isCancelled
            )
            // If click produced no frame diff, attach a local ~360×360pt crop with a 1px crosshair
            // at last_click so the VLM can see exact sub-pixel miss offset and correct in 1 step.
            if (snap.frameReused || screenStream.latestFrameFingerprint == baselineFingerprint) && baselineFingerprint != 0,
               let cropB64 = screenStream.localCropJPEGBase64(around: pt, sizePt: 360.0, drawCrosshair: true) {
                let norm = DisplayCoordinateMapper.displayPointToNormalized(pt, displayBounds: displayBounds)
                var res = buildResponse(
                    ok: true,
                    summary: "\(label) (no visual change detected)",
                    appUsed: appLabel,
                    snapshot: (snap.jpegBase64, snap.summary),
                    execMs: execMs,
                    settleMs: snap.settleMs,
                    captureMs: snap.captureMs,
                    frameReused: snap.frameReused
                )
                res["screen_jpeg_base64"] = cropB64
                res["screen_summary"] = "retry_crop: 360x360pt centered at last_click (\(norm.nx), \(norm.ny)) with 1px crosshair (no frame diff)\n\(snap.summary)"
                return res
            }
            return buildResponse(
                ok: true,
                summary: label,
                appUsed: appLabel,
                snapshot: (snap.jpegBase64, snap.summary),
                execMs: execMs,
                settleMs: snap.settleMs,
                captureMs: snap.captureMs,
                frameReused: snap.frameReused
            )

        case "drag":
            guard let startPt = resolvedPoint else {
                return errorResponse(summary: "Missing start (x, y) coordinates", errorKind: "invalid_input", execMs: elapsedMs(since: actionStart))
            }
            let rawToX = (params["to_x"] as? NSNumber)?.doubleValue ?? (params["end_x"] as? NSNumber)?.doubleValue
            let rawToY = (params["to_y"] as? NSNumber)?.doubleValue ?? (params["end_y"] as? NSNumber)?.doubleValue
            guard let tx = rawToX, let ty = rawToY else {
                return errorResponse(summary: "Missing destination (to_x, to_y) coordinates", errorKind: "invalid_input", execMs: elapsedMs(since: actionStart))
            }
            let endPt: CGPoint = isNormalized
                ? DisplayCoordinateMapper.toQuartzPoint(.normalized(nx: tx, ny: ty, displayID: displayID), boundsProvider: { _ in displayBounds })
                : DisplayCoordinateMapper.clampPoint(CGPoint(x: displayBounds.origin.x + tx * scale, y: displayBounds.origin.y + ty * scale), to: displayBounds)
            let resolved = resolveTargetApp(at: startPt, appHint: appHint, fallbackDisplayBounds: displayBounds)
            let appLabel = resolved?.name ?? appHint ?? "Desktop"
            if let resolved {
                let frontPID = NSWorkspace.shared.frontmostApplication?.processIdentifier ?? 0
                if frontPID != resolved.pid && !ClickPhysics.activateAppAndWait(pid: resolved.pid, isCancelled: isCancelled) {
                    if presentOverlays { overlay.flashInterruptFeedback(kind: .cancel) }
                    return errorResponse(summary: "Cancelled before drag", errorKind: "cancelled", execMs: elapsedMs(since: actionStart), targetApp: appLabel)
                }
            }
            if presentOverlays {
                overlay.showDragIndicator(from: startPt, to: endPt, targetApp: appLabel)
                overlay.moveFloatingCursor(
                    to: endPt,
                    click: false,
                    speedHint: currentSpeedHint(to: endPt),
                    actionLabel: "Drag",
                    targetApp: appLabel,
                    targetRect: nil,
                    actionKind: .drag
                )
            }
            let overlayWins = OverlayClickGuard.activeRegisteredOverlayWindows()
            let dragged = OverlayClickGuard.withPassThrough(at: startPt, overlayWindows: overlayWins) {
                performHIDDrag(from: startPt, to: endPt, isCancelled: isCancelled)
            }
            if !dragged {
                if presentOverlays { overlay.flashInterruptFeedback(kind: .cancel) }
                return errorResponse(summary: "Drag cancelled safely", errorKind: "cancelled", execMs: elapsedMs(since: actionStart), targetApp: appLabel)
            }
            let execMs = elapsedMs(since: actionStart)
            let label = "Dragged in \(appLabel)"
            if skipCapture {
                return buildResponse(ok: true, summary: label, appUsed: appLabel, snapshot: nil, execMs: execMs)
            }
            let snap = await screenStream.captureAdaptiveTurnContext(
                minSettleMs: 35,
                pollIntervalMs: ClickPhysics.adaptiveSettlePollMs,
                stableAfterChangeMs: 25,
                maxSettleMs: ClickPhysics.adaptiveSettleMaxMs,
                isCancelled: isCancelled
            )
            return buildResponse(
                ok: true,
                summary: label,
                appUsed: appLabel,
                snapshot: (snap.jpegBase64, snap.summary),
                execMs: execMs,
                settleMs: snap.settleMs,
                captureMs: snap.captureMs,
                frameReused: snap.frameReused
            )

        case "type_text":
            let text = (params["text"] as? String) ?? ""
            guard !text.isEmpty else {
                return errorResponse(summary: "Empty text", errorKind: "invalid_input", execMs: elapsedMs(since: actionStart))
            }
            let submit = (params["submit"] as? Bool) ?? false
            let clearFirst = (params["clear_first"] as? Bool) ?? false
            let snapped = resolvedPoint.map { AXElementSnapper.snapPointAndFrameIfInteractive($0) }
            let pt = snapped?.point
            let targetRect = snapped?.targetRect
            let resolved = resolveTargetApp(at: pt, appHint: appHint, fallbackDisplayBounds: displayBounds)
            let appLabel = resolved?.name ?? appHint ?? "App"

            if let pt {
                if let resolved {
                    if !AXIsProcessTrusted() {
                        return errorResponse(
                            summary: "Accessibility permission required to safely verify target fields",
                            errorKind: "permission_denied",
                            execMs: elapsedMs(since: actionStart),
                            targetApp: appLabel
                        )
                    }
                    if isSecureTextField(pid: resolved.pid, at: pt) {
                        return errorResponse(
                            summary: "Skipped password field for safety",
                            errorKind: "permission_denied",
                            execMs: elapsedMs(since: actionStart),
                            targetApp: appLabel
                        )
                    }
                }
                if let resolved {
                    let frontPID = NSWorkspace.shared.frontmostApplication?.processIdentifier ?? 0
                    if frontPID != resolved.pid {
                        if !ClickPhysics.activateAppAndWait(pid: resolved.pid, isCancelled: isCancelled) {
                            if presentOverlays { overlay.flashInterruptFeedback(kind: .cancel) }
                            return errorResponse(summary: "Cancelled before typing", errorKind: "cancelled", execMs: elapsedMs(since: actionStart), targetApp: appLabel)
                        }
                    }
                }
                if presentOverlays {
                    overlay.moveFloatingCursor(
                        to: pt,
                        click: true,
                        speedHint: currentSpeedHint(to: pt),
                        actionLabel: "Type",
                        targetApp: appLabel,
                        targetRect: targetRect,
                        actionKind: .type
                    )
                }
                let overlayWins = OverlayClickGuard.activeRegisteredOverlayWindows()
                let didClick = OverlayClickGuard.withPassThrough(at: pt, overlayWindows: overlayWins) {
                    performHIDClick(at: pt, button: .left, clicks: 1, isCancelled: isCancelled)
                }
                if didClick {
                    screenStream.recordLastClick(at: pt)
                } else {
                    if presentOverlays { overlay.flashInterruptFeedback(kind: .cancel) }
                    return errorResponse(summary: "Cancelled before typing", errorKind: "cancelled", execMs: elapsedMs(since: actionStart), targetApp: appLabel)
                }
                if !ClickPhysics.sleepCancellable(ms: 45, isCancelled: isCancelled) {
                    if presentOverlays { overlay.flashInterruptFeedback(kind: .cancel) }
                    return errorResponse(summary: "Cancelled before typing", errorKind: "cancelled", execMs: elapsedMs(since: actionStart), targetApp: appLabel)
                }
            } else if presentOverlays {
                overlay.showCursorActionPill(label: "Type", targetApp: appLabel, kind: .type, durationMs: 1200)
            }

            if let resolved, isFocusedElementSecure(pid: resolved.pid) {
                return errorResponse(
                    summary: "Skipped password field for safety",
                    errorKind: "permission_denied",
                    execMs: elapsedMs(since: actionStart),
                    targetApp: appLabel
                )
            }

            if clearFirst {
                postHIDKey(keyCode: 0, flags: .maskCommand) // Cmd+A
                if !ClickPhysics.sleepCancellable(ms: 14, isCancelled: isCancelled) {
                    if presentOverlays { overlay.flashInterruptFeedback(kind: .cancel) }
                    return errorResponse(summary: "Cancelled while clearing field", errorKind: "cancelled", execMs: elapsedMs(since: actionStart), targetApp: appLabel)
                }
                postHIDKey(keyCode: 51, flags: []) // Delete
                if !ClickPhysics.sleepCancellable(ms: 14, isCancelled: isCancelled) {
                    if presentOverlays { overlay.flashInterruptFeedback(kind: .cancel) }
                    return errorResponse(summary: "Cancelled while clearing field", errorKind: "cancelled", execMs: elapsedMs(since: actionStart), targetApp: appLabel)
                }
            }

            let inserted: Bool
            if Self.shouldUseClipboardPaste(for: text) {
                inserted = pasteTextViaClipboardPreservingPasteboard(text, isCancelled: isCancelled)
            } else {
                inserted = postUnicodeTextHID(text, multilineUsesShiftReturn: submit, isCancelled: isCancelled)
            }
            if !inserted {
                if presentOverlays { overlay.flashInterruptFeedback(kind: .cancel) }
                return errorResponse(summary: "Typing cancelled", errorKind: "cancelled", execMs: elapsedMs(since: actionStart), targetApp: appLabel)
            }

            if submit {
                ClickPhysics.sleepCancellable(ms: 26)
                postHIDKey(keyCode: 36, flags: []) // Return
            }

            let execMs = elapsedMs(since: actionStart)
            let label = submit ? "Typed and sent in \(appLabel)" : "Typed in \(appLabel)"
            if skipCapture {
                return buildResponse(
                    ok: true,
                    summary: label,
                    appUsed: appLabel,
                    snapshot: nil,
                    execMs: execMs
                )
            }
            let snap = await screenStream.captureAdaptiveTurnContext(
                minSettleMs: 40,
                pollIntervalMs: ClickPhysics.adaptiveSettlePollMs,
                stableAfterChangeMs: 25,
                maxSettleMs: 180,
                isCancelled: isCancelled
            )
            return buildResponse(
                ok: true,
                summary: label,
                appUsed: appLabel,
                snapshot: (snap.jpegBase64, snap.summary),
                execMs: execMs,
                settleMs: snap.settleMs,
                captureMs: snap.captureMs,
                frameReused: snap.frameReused
            )

        case "hotkey", "press_key":
            let rawKey = ((params["keys"] as? String) ?? (params["key"] as? String) ?? "")
                .trimmingCharacters(in: .whitespacesAndNewlines)
            guard let (keyCode, flags) = parseKeyShortcut(rawKey) else {
                return errorResponse(summary: "Unsupported shortcut \(rawKey)", errorKind: "invalid_input", execMs: elapsedMs(since: actionStart))
            }
            let resolved = resolveTargetApp(at: nil, appHint: appHint)
            let appLabel = resolved?.name ?? appHint ?? "Desktop"
            if let resolved, isFocusedElementSecure(pid: resolved.pid) {
                return errorResponse(summary: "Skipped password field for safety", errorKind: "permission_denied", execMs: elapsedMs(since: actionStart), targetApp: appLabel)
            }
            if presentOverlays {
                overlay.showCursorActionPill(label: rawKey, targetApp: appLabel, kind: .type, durationMs: 1000)
            }
            postHIDKey(keyCode: keyCode, flags: flags)
            let execMs = elapsedMs(since: actionStart)
            let label = "Pressed \(rawKey)"
            if skipCapture {
                return buildResponse(ok: true, summary: label, appUsed: appLabel, snapshot: nil, execMs: execMs)
            }
            let snap = await screenStream.captureAdaptiveTurnContext(
                minSettleMs: 30,
                pollIntervalMs: ClickPhysics.adaptiveSettlePollMs,
                stableAfterChangeMs: 20,
                maxSettleMs: 180,
                isCancelled: isCancelled
            )
            return buildResponse(
                ok: true,
                summary: label,
                appUsed: appLabel,
                snapshot: (snap.jpegBase64, snap.summary),
                execMs: execMs,
                settleMs: snap.settleMs,
                captureMs: snap.captureMs,
                frameReused: snap.frameReused
            )

        case "scroll":
            let ptOpt = resolvedPoint
            let resolved = resolveTargetApp(at: ptOpt, appHint: appHint)
            let appLabel = resolved?.name ?? appHint ?? "App"
            let targetPt: CGPoint = ptOpt ?? {
                if let r = resolved {
                    return CGPoint(x: r.windowBounds.midX, y: r.windowBounds.midY)
                }
                return CGPoint(x: displayBounds.midX, y: displayBounds.midY)
            }()

            let dx: Int32
            let dy: Int32
            if let rawDX = (params["dx"] as? NSNumber)?.int32Value,
               let rawDY = (params["dy"] as? NSNumber)?.int32Value {
                dx = rawDX
                dy = rawDY
            } else {
                let dir = ((params["direction"] as? String) ?? "down").lowercased()
                let amount = max(1, min(15, (params["amount"] as? NSNumber)?.intValue ?? 5))
                switch dir {
                case "up": (dx, dy) = (0, Int32(amount * 3))
                case "left": (dx, dy) = (Int32(amount * 3), 0)
                case "right": (dx, dy) = (Int32(-amount * 3), 0)
                default: (dx, dy) = (0, Int32(-amount * 3))
                }
            }
            if presentOverlays {
                overlay.moveFloatingCursor(
                    to: targetPt,
                    click: false,
                    speedHint: currentSpeedHint(to: targetPt),
                    actionLabel: "Scroll",
                    targetApp: appLabel,
                    targetRect: nil,
                    actionKind: .scroll
                )
                overlay.showScrollIndicator(
                    at: targetPt,
                    deltaX: CGFloat(dx),
                    deltaY: CGFloat(dy),
                    targetApp: appLabel
                )
            }
            performHIDScroll(at: targetPt, dx: dx, dy: dy)
            let execMs = elapsedMs(since: actionStart)
            let label = "Scrolled in \(appLabel)"
            if skipCapture {
                return buildResponse(ok: true, summary: label, appUsed: appLabel, snapshot: nil, execMs: execMs)
            }
            let snap = await screenStream.captureAdaptiveTurnContext(
                minSettleMs: 30,
                pollIntervalMs: ClickPhysics.adaptiveSettlePollMs,
                stableAfterChangeMs: 20,
                maxSettleMs: 160,
                isCancelled: isCancelled
            )
            return buildResponse(
                ok: true,
                summary: label,
                appUsed: appLabel,
                snapshot: (snap.jpegBase64, snap.summary),
                execMs: execMs,
                settleMs: snap.settleMs,
                captureMs: snap.captureMs,
                frameReused: snap.frameReused
            )

        default:
            let execMs = elapsedMs(since: actionStart)
            let snap = await screenStream.captureAdaptiveTurnContext(
                minSettleMs: 25,
                pollIntervalMs: ClickPhysics.adaptiveSettlePollMs,
                stableAfterChangeMs: 20,
                maxSettleMs: 160,
                isCancelled: isCancelled
            )
            return buildResponse(
                ok: true,
                summary: "Captured live screen",
                appUsed: nil,
                snapshot: (snap.jpegBase64, snap.summary),
                execMs: execMs,
                settleMs: snap.settleMs,
                captureMs: snap.captureMs,
                frameReused: snap.frameReused
            )
        }
    }

    // MARK: - Window Hit-Testing & App Activation

    public nonisolated static func resolveTargetApp(
        at quartzPoint: CGPoint?,
        appHint: String?,
        excludedOverlayWindowIDs: Set<CGWindowID> = WingmanOverlayWindowRegistry.shared.excludedWindowIDs(),
        fallbackDisplayBounds: CGRect? = nil
    ) -> ResolvedTargetApp? {
        let rawList = (CGWindowListCopyWindowInfo(
            [.optionOnScreenOnly, .excludeDesktopElements],
            kCGNullWindowID
        ) as? [[String: Any]]) ?? []

        let hintLower = (appHint ?? "").trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let hasSpecificHint = !hintLower.isEmpty && hintLower != "frontmost" && hintLower != "desktop"

        var candidates: [ResolvedTargetApp] = []
        for entry in rawList {
            guard let layer = entry[kCGWindowLayer as String] as? Int, layer == 0 else { continue }
            let rawWinNum = (entry[kCGWindowNumber as String] as? NSNumber)?.uint32Value ?? 0
            let windowID = CGWindowID(rawWinNum)
            if LiveScreenStreamEngine.shouldExcludeWindow(
                windowID: windowID,
                excludedOverlayWindowIDs: excludedOverlayWindowIDs
            ) {
                continue
            }
            let pid = (entry[kCGWindowOwnerPID as String] as? pid_t) ?? 0
            if pid <= 0 { continue }
            let alpha = (entry[kCGWindowAlpha as String] as? Double) ?? 1.0
            if alpha <= 0.05 { continue }
            let owner = ((entry[kCGWindowOwnerName as String] as? String) ?? "")
                .trimmingCharacters(in: .whitespacesAndNewlines)
            if owner.isEmpty || owner == "Window Server" || owner == "Dock" { continue }

            var rect = CGRect.zero
            if let boundsDict = entry[kCGWindowBounds as String] as? NSDictionary,
               let parsed = CGRect(dictionaryRepresentation: boundsDict) {
                rect = parsed
            }
            if rect.width < 48 || rect.height < 36 { continue }
            candidates.append(ResolvedTargetApp(pid: pid, name: owner, windowBounds: rect))
        }

        // 1. If coordinates are given, prefer the topmost visible window containing (x, y)
        //    (also matching appHint if both match).
        if let pt = quartzPoint {
            if hasSpecificHint,
               let exact = candidates.first(where: {
                   $0.windowBounds.contains(pt) && appMatchesHint(pid: $0.pid, ownerName: $0.name, hintLower: hintLower)
               }) {
                return exact
            }
            if let hit = candidates.first(where: { $0.windowBounds.contains(pt) }) {
                return hit
            }
        }

        // 2. Match explicit appHint across visible windows or running apps.
        if hasSpecificHint {
            if let winMatch = candidates.first(where: {
                appMatchesHint(pid: $0.pid, ownerName: $0.name, hintLower: hintLower)
            }) {
                return winMatch
            }
            if let running = NSWorkspace.shared.runningApplications.first(where: { app in
                appMatchesHint(
                    pid: app.processIdentifier,
                    ownerName: app.localizedName ?? "",
                    hintLower: hintLower
                )
            }) {
                let fallbackBounds = fallbackDisplayBounds
                    ?? quartzPoint.map { CoordinateConverter.displayBounds(containing: $0) }
                    ?? CoordinateConverter.activeDisplayBounds()
                return ResolvedTargetApp(
                    pid: running.processIdentifier,
                    name: running.localizedName ?? appHint ?? "App",
                    windowBounds: fallbackBounds
                )
            }
        }

        // 3. Topmost visible application window directly behind Wingman.
        return candidates.first
    }

    private nonisolated static func appMatchesHint(pid: pid_t, ownerName: String, hintLower: String) -> Bool {
        let ownerLower = ownerName.lowercased()
        if ownerLower == hintLower || ownerLower.contains(hintLower) || hintLower.contains(ownerLower) {
            return true
        }
        let normHint = AppTargetResolver.normalize(hintLower)
        let normOwner = AppTargetResolver.normalize(ownerName)
        if !normHint.isEmpty && !normOwner.isEmpty && (normOwner == normHint || normOwner.contains(normHint) || normHint.contains(normOwner)) {
            return true
        }
        if let alias = AppTargetResolver.commonAliases[normHint] {
            let normAlias = AppTargetResolver.normalize(alias)
            if normOwner == normAlias || normOwner.contains(normAlias) {
                return true
            }
        }
        if let bundle = NSRunningApplication(processIdentifier: pid)?.bundleIdentifier?.lowercased() {
            if bundle == hintLower || bundle.contains(hintLower) {
                return true
            }
        }
        return false
    }

    private nonisolated static func activateAppBehindOverlay(pid: pid_t) {
        guard pid > 0, let app = NSRunningApplication(processIdentifier: pid) else { return }
        if !app.isActive {
            _ = app.activate()
            let axApp = AXUIElementCreateApplication(pid)
            _ = AXUIElementSetAttributeValue(axApp, kAXFrontmostAttribute as CFString, kCFBooleanTrue)
        }
    }

    // MARK: - Accessibility Safety & Fast Discrete Press

    /// Pure secure-field ancestor-chain decision helper for deterministic unit testing.
    /// Fails closed (returns `true`) when Accessibility permission is not trusted.
    public nonisolated static func resolveSecureChain(
        axTrusted: Bool,
        rolesAndSubroles: [(role: String, subrole: String)]
    ) -> Bool {
        guard axTrusted else { return true }
        for (role, subrole) in rolesAndSubroles.prefix(4) {
            if role == "AXSecureTextField" || subrole == (kAXSecureTextFieldSubrole as String) {
                return true
            }
        }
        return false
    }

    private nonisolated static func isSecureTextField(pid: pid_t, at pt: CGPoint) -> Bool {
        guard AXIsProcessTrusted() else { return true }
        guard pid > 0 else { return false }
        let appElem = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(appElem, 0.25)
        var hitRef: AXUIElement?
        guard AXUIElementCopyElementAtPosition(appElem, Float(pt.x), Float(pt.y), &hitRef) == .success,
              let hit = hitRef else {
            return false
        }
        return elementChainIsSecure(hit)
    }

    private nonisolated static func isFocusedElementSecure(pid: pid_t) -> Bool {
        guard AXIsProcessTrusted() else { return true }
        guard pid > 0 else { return false }
        let appElem = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(appElem, 0.25)
        var focRef: CFTypeRef?
        guard AXUIElementCopyAttributeValue(appElem, kAXFocusedUIElementAttribute as CFString, &focRef) == .success,
              let focObj = focRef else {
            return false
        }
        let foc = unsafeBitCast(focObj, to: AXUIElement.self)
        return elementChainIsSecure(foc)
    }

    private nonisolated static func elementChainIsSecure(_ start: AXUIElement) -> Bool {
        var cur: AXUIElement? = start
        for _ in 0..<4 {
            guard let elem = cur else { break }
            if elementIsSecure(elem) {
                return true
            }
            var parentRef: CFTypeRef?
            if AXUIElementCopyAttributeValue(elem, kAXParentAttribute as CFString, &parentRef) == .success,
               let pObj = parentRef {
                cur = unsafeBitCast(pObj, to: AXUIElement.self)
            } else {
                break
            }
        }
        return false
    }

    private nonisolated static func elementIsSecure(_ elem: AXUIElement) -> Bool {
        var roleRef: CFTypeRef?
        if AXUIElementCopyAttributeValue(elem, kAXRoleAttribute as CFString, &roleRef) == .success,
           let role = roleRef as? String,
           role == "AXSecureTextField" {
            return true
        }
        var subRef: CFTypeRef?
        if AXUIElementCopyAttributeValue(elem, kAXSubroleAttribute as CFString, &subRef) == .success,
           let sub = subRef as? String,
           sub == (kAXSecureTextFieldSubrole as String) {
            return true
        }
        return false
    }

    private nonisolated static func tryDiscreteAXPress(pid: pid_t, at pt: CGPoint) -> Bool {
        guard AXIsProcessTrusted(), pid > 0 else { return false }
        let appElem = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(appElem, 0.35)
        var hitRef: AXUIElement?
        guard AXUIElementCopyElementAtPosition(appElem, Float(pt.x), Float(pt.y), &hitRef) == .success,
              let hit = hitRef else {
            return false
        }
        let discreteRoles: Set<String> = ["AXButton", "AXCheckBox", "AXRadioButton", "AXMenuItem"]
        var cur: AXUIElement? = hit
        for _ in 0..<4 {
            guard let elem = cur else { break }
            var roleRef: CFTypeRef?
            let role = (AXUIElementCopyAttributeValue(elem, kAXRoleAttribute as CFString, &roleRef) == .success)
                ? (roleRef as? String ?? "")
                : ""
            if discreteRoles.contains(role) {
                if AXUIElementPerformAction(elem, kAXPressAction as CFString) == .success {
                    return true
                }
            }
            var parentRef: CFTypeRef?
            if AXUIElementCopyAttributeValue(elem, kAXParentAttribute as CFString, &parentRef) == .success,
               let pObj = parentRef {
                cur = unsafeBitCast(pObj, to: AXUIElement.self)
            } else {
                break
            }
        }
        return false
    }

    // MARK: - CoreGraphics WindowServer HID Input (Works on ALL Apps & WebViews)

    /// Delegates to the unified `ClickPhysics.performClick` implementation (ease-out glide,
    /// `35ms` hover settle, `30ms` press hold, `25ms` inter-click gap, explicit clickState +
    /// eventNumber, interruptible waits, and guaranteed `mouseUp` on cancellation).
    @discardableResult
    public nonisolated static func performHIDClick(
        at pt: CGPoint,
        button: ClickPhysics.MouseButton = .left,
        clicks: Int,
        isCancelled: () -> Bool = { false }
    ) -> Bool {
        ClickPhysics.performClick(
            at: pt,
            button: button,
            clicks: clicks,
            isCancelled: isCancelled
        )
    }

    private nonisolated static func performHIDDrag(
        from start: CGPoint,
        to end: CGPoint,
        isCancelled: () -> Bool = { false }
    ) -> Bool {
        guard let src = CGEventSource(stateID: .hidSystemState) else { return false }
        let path = ClickPhysics.glidePoints(from: start, to: end, steps: 10)
        var isMouseDown = false
        var lastPos = start

        defer {
            if isMouseDown,
               let up = CGEvent(mouseEventSource: src, mouseType: .leftMouseUp, mouseCursorPosition: lastPos, mouseButton: .left) {
                up.post(tap: .cghidEventTap)
            }
        }

        if isCancelled() { return false }
        if let move = CGEvent(mouseEventSource: src, mouseType: .mouseMoved, mouseCursorPosition: start, mouseButton: .left) {
            move.post(tap: .cghidEventTap)
        }
        if !ClickPhysics.sleepCancellable(ms: 20, isCancelled: isCancelled) { return false }

        if let down = CGEvent(mouseEventSource: src, mouseType: .leftMouseDown, mouseCursorPosition: start, mouseButton: .left) {
            down.setIntegerValueField(.mouseEventClickState, value: 1)
            isMouseDown = true
            down.post(tap: .cghidEventTap)
        }
        if !ClickPhysics.sleepCancellable(ms: 20, isCancelled: isCancelled) { return false }

        for pt in path {
            if isCancelled() { return false }
            lastPos = pt
            if let drag = CGEvent(mouseEventSource: src, mouseType: .leftMouseDragged, mouseCursorPosition: pt, mouseButton: .left) {
                drag.post(tap: .cghidEventTap)
            }
            if !ClickPhysics.sleepCancellable(ms: 12, isCancelled: isCancelled) { return false }
        }

        if let up = CGEvent(mouseEventSource: src, mouseType: .leftMouseUp, mouseCursorPosition: end, mouseButton: .left) {
            up.setIntegerValueField(.mouseEventClickState, value: 1)
            up.post(tap: .cghidEventTap)
            isMouseDown = false
        }
        return true
    }

    private nonisolated static func performHIDScroll(at pt: CGPoint, dx: Int32, dy: Int32) {
        guard let src = CGEventSource(stateID: .hidSystemState) else { return }
        let savedMouse = CGEvent(source: nil)?.location
        let userHoldingMouse = CGEventSource.buttonState(.combinedSessionState, button: .left)

        if let move = CGEvent(mouseEventSource: src, mouseType: .mouseMoved, mouseCursorPosition: pt, mouseButton: .left) {
            move.post(tap: .cghidEventTap)
        }
        usleep(4_000)

        if let scroll = CGEvent(
            scrollWheelEvent2Source: src,
            units: .line,
            wheelCount: 2,
            wheel1: dy,
            wheel2: dx,
            wheel3: 0
        ) {
            scroll.location = pt
            scroll.post(tap: .cghidEventTap)
        }

        if let savedMouse, !userHoldingMouse {
            usleep(5_000)
            CGWarpMouseCursorPosition(savedMouse)
            CGAssociateMouseAndMouseCursorPosition(1)
        }
    }

    private nonisolated static func postHIDKey(keyCode: CGKeyCode, flags: CGEventFlags) {
        guard let src = CGEventSource(stateID: .hidSystemState) else { return }
        if let kd = CGEvent(keyboardEventSource: src, virtualKey: keyCode, keyDown: true) {
            kd.flags = flags
            kd.post(tap: .cghidEventTap)
        }
        usleep(4_000)
        if let ku = CGEvent(keyboardEventSource: src, virtualKey: keyCode, keyDown: false) {
            ku.flags = flags
            ku.post(tap: .cghidEventTap)
        }
    }

    /// Helper for conditional last-click recording (unit-testable).
    @MainActor
    @discardableResult
    public static func performClickAndRecord(
        at pt: CGPoint,
        screenStream: LiveScreenStreamEngine,
        perform: () -> Bool
    ) -> Bool {
        let ok = perform()
        if ok {
            screenStream.recordLastClick(at: pt)
        }
        return ok
    }

    /// Splits Unicode text into safe UTF-16 chunks (<= 16 units, never splitting surrogate pairs).
    /// Cancellable between every chunk so long text typing aborts immediately on `stop` / `Esc`.
    @discardableResult
    /// Returns `true` when pasting via clipboard (`⌘V`) is safer and dramatically faster than
    /// keystroke-by-keystroke synthesis (long text or multiline passages).
    public nonisolated static func shouldUseClipboardPaste(for text: String) -> Bool {
        text.count > 32 || text.contains("\n")
    }

    private static func pasteTextViaClipboardPreservingPasteboard(
        _ text: String,
        isCancelled: () -> Bool
    ) -> Bool {
        if isCancelled() { return false }
        let pb = NSPasteboard.general
        let previousString = pb.string(forType: .string)
        let savedChangeCount = pb.changeCount
        pb.clearContents()
        pb.setString(text, forType: .string)
        let ourChangeCount = pb.changeCount
        if !ClickPhysics.sleepCancellable(ms: 20, isCancelled: isCancelled) {
            if pb.changeCount == ourChangeCount {
                pb.clearContents()
                if let previousString { pb.setString(previousString, forType: .string) }
            }
            return false
        }
        postHIDKey(keyCode: 9, flags: .maskCommand) // Cmd+V
        // Restore previous clipboard shortly after the target app finishes reading the pasteboard.
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) {
            let current = NSPasteboard.general
            if current.changeCount == ourChangeCount && current.changeCount != savedChangeCount {
                current.clearContents()
                if let previousString {
                    current.setString(previousString, forType: .string)
                }
            }
        }
        return true
    }

    private static func findApplicationURL(matchingName name: String) -> URL? {
        let fm = FileManager.default
        let target = name.lowercased()
        let dirs = [
            URL(fileURLWithPath: "/Applications"),
            URL(fileURLWithPath: "/System/Applications"),
            URL(fileURLWithPath: "/System/Applications/Utilities"),
            fm.homeDirectoryForCurrentUser.appendingPathComponent("Applications"),
        ]
        for dir in dirs {
            guard let items = try? fm.contentsOfDirectory(at: dir, includingPropertiesForKeys: nil) else { continue }
            if let hit = items.first(where: {
                $0.pathExtension.lowercased() == "app" &&
                    $0.deletingPathExtension().lastPathComponent.lowercased() == target
            }) {
                return hit
            }
            if let fuzzy = items.first(where: {
                $0.pathExtension.lowercased() == "app" &&
                    $0.deletingPathExtension().lastPathComponent.lowercased().contains(target)
            }) {
                return fuzzy
            }
        }
        return nil
    }

    private static func readSelectedTextViaAX(pid: pid_t) -> String? {
        guard pid > 0, AXIsProcessTrusted() else { return nil }
        let appElem = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(appElem, 0.08)
        var focusedRef: CFTypeRef?
        guard AXUIElementCopyAttributeValue(appElem, kAXFocusedUIElementAttribute as CFString, &focusedRef) == .success,
              let focusedObj = focusedRef else {
            return nil
        }
        let focusedElem = unsafeBitCast(focusedObj, to: AXUIElement.self)
        var roleRef: CFTypeRef?
        if AXUIElementCopyAttributeValue(focusedElem, kAXRoleAttribute as CFString, &roleRef) == .success,
           (roleRef as? String) == "AXSecureTextField" {
            return nil
        }
        var selectedRef: CFTypeRef?
        guard AXUIElementCopyAttributeValue(focusedElem, kAXSelectedTextAttribute as CFString, &selectedRef) == .success,
              let text = selectedRef as? String,
              !text.isEmpty else {
            return nil
        }
        return text
    }

    private static func readActiveBrowserURL(bundleID: String) -> String? {
        let scriptSource: String?
        switch bundleID.lowercased() {
        case "com.google.chrome":
            scriptSource = #"tell application "Google Chrome" to if (count of windows) > 0 then get URL of active tab of front window"#
        case "com.brave.browser":
            scriptSource = #"tell application "Brave Browser" to if (count of windows) > 0 then get URL of active tab of front window"#
        case "com.apple.safari":
            scriptSource = #"tell application "Safari" to if (count of windows) > 0 then get URL of front document"#
        case "company.thebrowser.browser":
            scriptSource = #"tell application "Arc" to if (count of windows) > 0 then get URL of active tab of front window"#
        default:
            scriptSource = nil
        }
        guard let src = scriptSource, let script = NSAppleScript(source: src) else { return nil }
        var errInfo: NSDictionary?
        let out = script.executeAndReturnError(&errInfo)
        guard errInfo == nil else { return nil }
        return out.stringValue
    }

    public nonisolated static func postUnicodeTextHID(
        _ text: String,
        multilineUsesShiftReturn: Bool,
        isCancelled: () -> Bool = { false },
        emitChunk: (([UniChar]) -> Void)? = nil
    ) -> Bool {
        let src = emitChunk == nil ? CGEventSource(stateID: .hidSystemState) : nil
        if emitChunk == nil && src == nil { return false }
        let normalized = text.replacingOccurrences(of: "\r\n", with: "\n").replacingOccurrences(of: "\r", with: "\n")
        let utf16 = Array(normalized.utf16)
        var chunk: [UniChar] = []
        chunk.reserveCapacity(16)

        func flushChunk() -> Bool {
            guard !chunk.isEmpty else { return !isCancelled() }
            if isCancelled() { return false }
            if let emitChunk {
                emitChunk(chunk)
            } else if let src {
                let count = chunk.count
                chunk.withUnsafeBufferPointer { buf in
                    guard let base = buf.baseAddress else { return }
                    if let kd = CGEvent(keyboardEventSource: src, virtualKey: 0, keyDown: true) {
                        kd.keyboardSetUnicodeString(stringLength: count, unicodeString: base)
                        kd.post(tap: .cghidEventTap)
                    }
                    if let ku = CGEvent(keyboardEventSource: src, virtualKey: 0, keyDown: false) {
                        ku.keyboardSetUnicodeString(stringLength: count, unicodeString: base)
                        ku.post(tap: .cghidEventTap)
                    }
                }
            }
            chunk.removeAll(keepingCapacity: true)
            return emitChunk != nil ? !isCancelled() : ClickPhysics.sleepCancellable(ms: 3, isCancelled: isCancelled)
        }

        var idx = 0
        while idx < utf16.count {
            if isCancelled() { return false }
            let unit = utf16[idx]
            if unit == 0x000A { // '\n'
                if !flushChunk() { return false }
                if emitChunk == nil {
                    postHIDKey(
                        keyCode: 36,
                        flags: multilineUsesShiftReturn ? .maskShift : []
                    )
                    if !ClickPhysics.sleepCancellable(ms: 4, isCancelled: isCancelled) { return false }
                }
                idx += 1
                continue
            }
            if unit == 0x0009 { // '\t'
                if !flushChunk() { return false }
                if emitChunk == nil {
                    postHIDKey(keyCode: 48, flags: [])
                    if !ClickPhysics.sleepCancellable(ms: 4, isCancelled: isCancelled) { return false }
                }
                idx += 1
                continue
            }

            let isHighSurrogate = (unit >= 0xD800 && unit <= 0xDBFF)
            if isHighSurrogate && idx + 1 < utf16.count {
                if chunk.count + 2 > 16 {
                    if !flushChunk() { return false }
                }
                chunk.append(unit)
                chunk.append(utf16[idx + 1])
                idx += 2
            } else {
                if chunk.count + 1 > 16 {
                    if !flushChunk() { return false }
                }
                chunk.append(unit)
                idx += 1
            }
        }
        return flushChunk()
    }

    public nonisolated static func parseKeyShortcut(_ raw: String) -> (CGKeyCode, CGEventFlags)? {
        let parts = raw
            .split(separator: "+")
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() }
            .filter { !$0.isEmpty }
        guard let mainKey = parts.last else { return nil }

        var flags: CGEventFlags = []
        for mod in parts.dropLast() {
            switch mod {
            case "cmd", "command", "super", "meta":
                flags.insert(.maskCommand)
            case "shift":
                flags.insert(.maskShift)
            case "alt", "opt", "option":
                flags.insert(.maskAlternate)
            case "ctrl", "control":
                flags.insert(.maskControl)
            default:
                return nil
            }
        }

        let code: CGKeyCode
        switch mainKey {
        case "enter", "return": code = 36
        case "esc", "escape": code = 53
        case "tab": code = 48
        case "space", "spacebar": code = 49
        case "backspace", "delete": code = 51
        case "forwarddelete", "del": code = 117
        case "up", "arrowup": code = 126
        case "down", "arrowdown": code = 125
        case "left", "arrowleft": code = 123
        case "right", "arrowright": code = 124
        case "home": code = 115
        case "end": code = 119
        case "pageup", "pgup": code = 116
        case "pagedown", "pgdn": code = 121
        case "a": code = 0
        case "s": code = 1
        case "d": code = 2
        case "f": code = 3
        case "h": code = 4
        case "g": code = 5
        case "z": code = 6
        case "x": code = 7
        case "c": code = 8
        case "v": code = 9
        case "b": code = 11
        case "q": code = 12
        case "w": code = 13
        case "e": code = 14
        case "r": code = 15
        case "y": code = 16
        case "t": code = 17
        case "1": code = 18
        case "2": code = 19
        case "3": code = 20
        case "4": code = 21
        case "6": code = 22
        case "5": code = 23
        case "=", "+": code = 24
        case "9": code = 25
        case "7": code = 26
        case "-", "_": code = 27
        case "8": code = 28
        case "0": code = 29
        case "]": code = 30
        case "o": code = 31
        case "u": code = 32
        case "[": code = 33
        case "i": code = 34
        case "p": code = 35
        case "l": code = 37
        case "j": code = 38
        case "k": code = 40
        case ";": code = 41
        case ",": code = 43
        case "/": code = 44
        case "n": code = 45
        case "m": code = 46
        case ".": code = 47
        default:
            return nil
        }

        // Never quit apps or trigger global app switcher via shortcuts
        if flags.contains(.maskCommand) && (code == 12 || code == 48) {
            return nil
        }
        return (code, flags)
    }

    private nonisolated static func buildResponse(
        ok: Bool,
        summary: String,
        appUsed: String?,
        snapshot: (jpegBase64: String?, summary: String)?,
        execMs: Int = 0,
        settleMs: Int = 0,
        captureMs: Int = 0,
        frameReused: Bool = false,
        batchedCount: Int = 1,
        errorKind: String? = nil
    ) -> [String: Any] {
        var out: [String: Any] = [
            "ok": ok,
            "summary": summary,
            "capture_ms": max(0, captureMs),
            "exec_ms": max(0, execMs),
            "settle_ms": max(0, settleMs),
            "frame_reused": frameReused,
            "batched_count": max(0, batchedCount),
        ]
        if let snapshot {
            out["screen_summary"] = snapshot.summary
            if let b64 = snapshot.jpegBase64, !b64.isEmpty {
                out["screen_jpeg_base64"] = b64
            }
        }
        if let appUsed, !appUsed.isEmpty {
            out["app_used"] = appUsed
            out["target_app"] = appUsed
        }
        if let errorKind, !errorKind.isEmpty {
            out["error_kind"] = errorKind
        }
        return out
    }
}

// MARK: - 3-Tier Fuzzy macOS App Resolver

public struct AppCandidate: Equatable, Sendable {
    public let displayName: String
    public let aliases: [String]
    public let bundleURL: URL?
    public let pid: pid_t?

    public init(
        displayName: String,
        aliases: [String] = [],
        bundleURL: URL? = nil,
        pid: pid_t? = nil
    ) {
        self.displayName = displayName
        self.aliases = aliases
        self.bundleURL = bundleURL
        self.pid = pid
    }
}

public enum OpenAppResult: Equatable, Sendable {
    case opened(String)
    case failed(String)
}

public enum AppTargetResolver {
    public static let commonAliases: [String: String] = [
        "brave": "Brave Browser",
        "chrome": "Google Chrome",
        "googlechrome": "Google Chrome",
        "code": "Visual Studio Code",
        "vscode": "Visual Studio Code",
        "edge": "Microsoft Edge",
        "arc": "Arc",
        "firefox": "Firefox",
        "iterm": "iTerm",
        "iterm2": "iTerm",
        "word": "Microsoft Word",
        "excel": "Microsoft Excel",
        "powerpoint": "Microsoft PowerPoint",
        "outlook": "Microsoft Outlook",
        "teams": "Microsoft Teams",
        "whatsapp": "WhatsApp",
        "chatgpt": "ChatGPT",
        "claude": "Claude",
        "cursor": "Cursor",
        "slack": "Slack",
        "discord": "Discord",
        "spotify": "Spotify",
        "zoom": "zoom.us",
        "settings": "System Settings",
        "systemsettings": "System Settings",
        "systempreferences": "System Settings",
    ]

    private static let cacheLock = NSLock()
    private static var cachedInstalledApps: [AppCandidate]?

    /// Normalizes an app name by lowercasing, stripping `.app` suffix, and removing whitespace,
    /// hyphens, and underscores.
    public static func normalize(_ raw: String) -> String {
        var s = raw.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if s.hasSuffix(".app") {
            s = String(s.dropLast(4))
        }
        let filtered = s.unicodeScalars.filter { scalar in
            !CharacterSet.whitespacesAndNewlines.contains(scalar)
                && scalar != "-"
                && scalar != "_"
        }
        return String(String.UnicodeScalarView(filtered))
    }

    private static func tokenize(_ raw: String) -> [String] {
        var s = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if s.lowercased().hasSuffix(".app") {
            s = String(s.dropLast(4))
        }
        let separators = CharacterSet.whitespacesAndNewlines.union(CharacterSet(charactersIn: "-_."))
        return s.components(separatedBy: separators)
            .map { $0.lowercased() }
            .filter { !$0.isEmpty }
    }

    private static func scoreName(queryNorm: String, queryTokens: [String], candidateRaw: String, isPrimary: Bool) -> Int {
        let candNorm = normalize(candidateRaw)
        guard !queryNorm.isEmpty, !candNorm.isEmpty else { return 0 }
        let primaryBonus = isPrimary ? 10 : 0

        if queryNorm == candNorm {
            return 1000 + primaryBonus
        }
        if queryNorm.count >= 2 && candNorm.hasPrefix(queryNorm) {
            let penalty = min(80, max(0, candNorm.count - queryNorm.count))
            return 850 - penalty + primaryBonus
        }

        let candTokens = tokenize(candidateRaw)
        if !queryTokens.isEmpty && !candTokens.isEmpty {
            let allQueryTokensMatched = queryTokens.allSatisfy { qt in
                candTokens.contains { ct in ct == qt || (qt.count >= 2 && ct.hasPrefix(qt)) }
            }
            if allQueryTokensMatched {
                let extraTokens = max(0, candTokens.count - queryTokens.count)
                return 720 - min(60, extraTokens * 15) + primaryBonus
            }
        }

        if queryNorm.count >= 3 && candNorm.contains(queryNorm) {
            let penalty = min(100, max(0, candNorm.count - queryNorm.count))
            return 560 - penalty + primaryBonus
        }
        if candNorm.count >= 4 && queryNorm.contains(candNorm) {
            let penalty = min(100, max(0, queryNorm.count - candNorm.count))
            return 520 - penalty + primaryBonus
        }

        // Acronym / initials match (e.g. "vsc" -> "Visual Studio Code")
        if candTokens.count >= 2 {
            let initials = candTokens.compactMap { $0.first }.map(String.init).joined()
            if !initials.isEmpty && (initials == queryNorm || (queryNorm.count >= 3 && initials.hasPrefix(queryNorm))) {
                return 480 + primaryBonus
            }
        }

        return 0
    }

    /// Fuzzy-matches `query` against `candidates` using exact -> prefix -> token -> substring/acronym
    /// scoring plus `commonAliases`. Returns `nil` when no candidate clears the confidence threshold.
    public static func matchBest(query: String, candidates: [AppCandidate]) -> AppCandidate? {
        let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines)
        let normQ = normalize(trimmed)
        guard !normQ.isEmpty else { return nil }

        var queryVariants: [(norm: String, tokens: [String])] = [(normQ, tokenize(trimmed))]
        if let aliased = commonAliases[normQ] {
            queryVariants.append((normalize(aliased), tokenize(aliased)))
        }

        var bestCandidate: AppCandidate?
        var bestScore = 0

        for candidate in candidates {
            var candidateScore = 0
            for variant in queryVariants {
                let primaryScore = scoreName(
                    queryNorm: variant.norm,
                    queryTokens: variant.tokens,
                    candidateRaw: candidate.displayName,
                    isPrimary: true
                )
                if primaryScore > candidateScore {
                    candidateScore = primaryScore
                }
                for alias in candidate.aliases {
                    let s = scoreName(
                        queryNorm: variant.norm,
                        queryTokens: variant.tokens,
                        candidateRaw: alias,
                        isPrimary: false
                    )
                    if s > candidateScore {
                        candidateScore = s
                    }
                }
            }
            if candidateScore > bestScore {
                bestScore = candidateScore
                bestCandidate = candidate
            }
        }

        return bestScore >= 480 ? bestCandidate : nil
    }

    public static func closestCandidates(query: String, candidates: [AppCandidate], limit: Int = 3) -> [String] {
        let normQ = normalize(query)
        guard !normQ.isEmpty else { return [] }
        let qBigrams = bigrams(normQ)
        guard !qBigrams.isEmpty else { return [] }

        var seen: Set<String> = []
        var scored: [(String, Double)] = []
        for cand in candidates {
            let name = cand.displayName
            guard seen.insert(name.lowercased()).inserted else { continue }
            let cNorm = normalize(name)
            let cBigrams = bigrams(cNorm)
            guard !cBigrams.isEmpty else { continue }
            let inter = Double(qBigrams.intersection(cBigrams).count)
            let dice = (2.0 * inter) / Double(qBigrams.count + cBigrams.count)
            if dice >= 0.25 {
                scored.append((name, dice))
            }
        }
        return scored
            .sorted { $0.1 > $1.1 }
            .prefix(limit)
            .map(\.0)
    }

    private static func bigrams(_ s: String) -> Set<String> {
        let chars = Array(s)
        guard chars.count >= 2 else { return chars.isEmpty ? [] : [s] }
        var out: Set<String> = []
        for i in 0..<(chars.count - 1) {
            out.insert(String([chars[i], chars[i + 1]]))
        }
        return out
    }

    /// 3-tier macOS app resolver & launcher:
    /// Tier 1: Running `.regular` applications (unminimize + activate + reopen on Space).
    /// Tier 2: Shallow-scanned installed `.app` bundles (cached, refreshed once on miss).
    /// Tier 3: Spotlight `mdfind` fallback (~1.5s timeout).
    @MainActor
    public static func openOrFocus(_ target: String) async -> OpenAppResult {
        let trimmed = target.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else {
            return .failed("Missing app name or URL")
        }

        if let url = URL(string: trimmed),
           let scheme = url.scheme?.lowercased(),
           scheme == "http" || scheme == "https" {
            let ok = NSWorkspace.shared.open(url)
            return ok
                ? .opened(url.host ?? trimmed)
                : .failed("Could not open URL '\(trimmed)'")
        }

        // Tier 1: Running regular applications
        let runningApps = NSWorkspace.shared.runningApplications.filter { $0.activationPolicy == .regular }
        let runningCandidates: [AppCandidate] = runningApps.compactMap { app in
            guard let name = app.localizedName, !name.isEmpty else { return nil }
            var aliases: [String] = []
            if let bundleURL = app.bundleURL {
                aliases.append(bundleURL.deletingPathExtension().lastPathComponent)
            }
            if let bid = app.bundleIdentifier, let suffix = bid.split(separator: ".").last {
                aliases.append(String(suffix))
            }
            return AppCandidate(
                displayName: name,
                aliases: aliases,
                bundleURL: app.bundleURL,
                pid: app.processIdentifier
            )
        }

        if let matched = matchBest(query: trimmed, candidates: runningCandidates),
           let pid = matched.pid,
           let running = runningApps.first(where: { $0.processIdentifier == pid }) {
            unminimizeAndFocus(running: running)
            if let bundleURL = matched.bundleURL {
                let config = NSWorkspace.OpenConfiguration()
                config.activates = true
                config.createsNewApplicationInstance = false
                _ = try? await NSWorkspace.shared.openApplication(at: bundleURL, configuration: config)
            }
            return .opened(matched.displayName)
        }

        // Tier 2: Installed .app bundles (cached; refreshed once on miss)
        var installed = loadInstalledApps(forceRefresh: false)
        var tier2Match = matchBest(query: trimmed, candidates: installed)
        if tier2Match == nil {
            installed = loadInstalledApps(forceRefresh: true)
            tier2Match = matchBest(query: trimmed, candidates: installed)
        }
        if let matched = tier2Match, let bundleURL = matched.bundleURL {
            do {
                let config = NSWorkspace.OpenConfiguration()
                config.activates = true
                _ = try await NSWorkspace.shared.openApplication(at: bundleURL, configuration: config)
                return .opened(matched.displayName)
            } catch {
                return .failed("Failed to launch '\(matched.displayName)': \(error.localizedDescription)")
            }
        }

        // Tier 3: Spotlight mdfind fallback (~1.5s timeout)
        let spotlightCandidates = await spotlightAppCandidates(timeoutSeconds: 1.5)
        if let matched = matchBest(query: trimmed, candidates: spotlightCandidates),
           let bundleURL = matched.bundleURL {
            do {
                let config = NSWorkspace.OpenConfiguration()
                config.activates = true
                _ = try await NSWorkspace.shared.openApplication(at: bundleURL, configuration: config)
                return .opened(matched.displayName)
            } catch {
                return .failed("Failed to launch '\(matched.displayName)': \(error.localizedDescription)")
            }
        }

        // Honest failure with up to 3 closest candidates
        let allCandidates = runningCandidates + installed + spotlightCandidates
        let suggestions = closestCandidates(query: trimmed, candidates: allCandidates, limit: 3)
        if suggestions.isEmpty {
            return .failed("Could not find an installed macOS app matching '\(trimmed)'")
        }
        return .failed("Could not find an installed macOS app matching '\(trimmed)'. Closest matches: \(suggestions.joined(separator: ", "))")
    }

    private static func unminimizeAndFocus(running: NSRunningApplication) {
        let pid = running.processIdentifier
        if AXIsProcessTrusted(), pid > 0 {
            let axApp = AXUIElementCreateApplication(pid)
            AXUIElementSetMessagingTimeout(axApp, 0.3)
            var windowsRef: CFTypeRef?
            if AXUIElementCopyAttributeValue(axApp, kAXWindowsAttribute as CFString, &windowsRef) == .success,
               let windows = windowsRef as? [AXUIElement] {
                for win in windows {
                    var minRef: CFTypeRef?
                    if AXUIElementCopyAttributeValue(win, kAXMinimizedAttribute as CFString, &minRef) == .success,
                       let isMin = minRef as? Bool, isMin {
                        _ = AXUIElementSetAttributeValue(win, kAXMinimizedAttribute as CFString, kCFBooleanFalse)
                    }
                }
            }
            _ = AXUIElementSetAttributeValue(axApp, kAXFrontmostAttribute as CFString, kCFBooleanTrue)
        }
        _ = running.unhide()
        _ = running.activate()
    }

    private static func loadInstalledApps(forceRefresh: Bool) -> [AppCandidate] {
        cacheLock.lock()
        if !forceRefresh, let cached = cachedInstalledApps {
            cacheLock.unlock()
            return cached
        }
        cacheLock.unlock()

        let roots: [URL] = [
            URL(fileURLWithPath: "/Applications", isDirectory: true),
            URL(fileURLWithPath: "/System/Applications", isDirectory: true),
            URL(fileURLWithPath: "/System/Applications/Utilities", isDirectory: true),
            FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Applications", isDirectory: true),
        ]

        var found: [AppCandidate] = []
        var seenPaths: Set<String> = []
        let fm = FileManager.default

        func scan(dir: URL, depth: Int) {
            guard depth <= 2 else { return }
            guard let items = try? fm.contentsOfDirectory(
                at: dir,
                includingPropertiesForKeys: [.isDirectoryKey],
                options: [.skipsHiddenFiles]
            ) else { return }

            for item in items {
                if item.pathExtension.lowercased() == "app" {
                    let path = item.standardizedFileURL.path
                    if seenPaths.insert(path).inserted {
                        found.append(candidateFromBundleURL(item))
                    }
                } else if depth < 2 {
                    let isDir = (try? item.resourceValues(forKeys: [.isDirectoryKey]).isDirectory) ?? false
                    if isDir {
                        scan(dir: item, depth: depth + 1)
                    }
                }
            }
        }

        for root in roots {
            scan(dir: root, depth: 0)
        }

        cacheLock.lock()
        cachedInstalledApps = found
        cacheLock.unlock()
        return found
    }

    private static func candidateFromBundleURL(_ url: URL) -> AppCandidate {
        let filename = url.deletingPathExtension().lastPathComponent
        var aliases: [String] = [filename]
        var displayName = filename

        if let bundle = Bundle(url: url) {
            if let disp = bundle.object(forInfoDictionaryKey: "CFBundleDisplayName") as? String,
               !disp.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                displayName = disp
                aliases.append(disp)
            }
            if let name = bundle.object(forInfoDictionaryKey: "CFBundleName") as? String,
               !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                if displayName == filename {
                    displayName = name
                }
                aliases.append(name)
            }
            if let bid = bundle.bundleIdentifier, let suffix = bid.split(separator: ".").last {
                aliases.append(String(suffix))
            }
        }

        return AppCandidate(displayName: displayName, aliases: aliases, bundleURL: url, pid: nil)
    }

    private static func spotlightAppCandidates(timeoutSeconds: Double) async -> [AppCandidate] {
        await withCheckedContinuation { continuation in
            DispatchQueue.global(qos: .userInitiated).async {
                let proc = Process()
                proc.executableURL = URL(fileURLWithPath: "/usr/bin/mdfind")
                proc.arguments = ["kMDItemContentType == 'com.apple.application-bundle'"]
                let outPipe = Pipe()
                proc.standardOutput = outPipe
                proc.standardError = FileHandle.nullDevice

                do {
                    try proc.run()
                } catch {
                    continuation.resume(returning: [])
                    return
                }

                let deadline = DispatchTime.now() + timeoutSeconds
                let doneSem = DispatchSemaphore(value: 0)
                proc.terminationHandler = { _ in doneSem.signal() }
                if doneSem.wait(timeout: deadline) == .timedOut {
                    proc.terminate()
                }

                let data = outPipe.fileHandleForReading.readDataToEndOfFile()
                guard let text = String(data: data, encoding: .utf8) else {
                    continuation.resume(returning: [])
                    return
                }

                var results: [AppCandidate] = []
                for line in text.split(separator: "\n") {
                    let path = String(line).trimmingCharacters(in: .whitespacesAndNewlines)
                    guard path.hasSuffix(".app"),
                          !path.contains("/.Trash/"),
                          !path.contains("/Library/Developer/"),
                          !path.contains("/node_modules/") else { continue }
                    let url = URL(fileURLWithPath: path, isDirectory: true)
                    results.append(candidateFromBundleURL(url))
                }
                continuation.resume(returning: results)
            }
        }
    }
}
