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

    public static func execute(
        params: [String: Any],
        overlay: DesktopOverlayEngine,
        screenStream: LiveScreenStreamEngine,
        presentOverlays: Bool
    ) async -> [String: Any] {
        let action = ((params["action"] as? String) ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        let displayBounds = screenStream.activeDisplayBounds
        let scale = screenStream.imageToQuartzScale
        let isNormalized = (params["normalized"] as? Bool) ?? true
        let skipCapture = (params["skip_capture"] as? Bool) ?? false
        let rawX = (params["x"] as? NSNumber)?.doubleValue
        let rawY = (params["y"] as? NSNumber)?.doubleValue
        let resolvedPoint: CGPoint? = {
            guard let rx = rawX, let ry = rawY else { return nil }
            if isNormalized {
                return LiveScreenStreamEngine.normalizedToDisplayPoint(
                    nx: rx,
                    ny: ry,
                    displayBounds: displayBounds
                )
            }
            return CGPoint(x: rx * scale, y: ry * scale)
        }()
        let appHint = (params["app"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines)

        switch action {
        case "point_at":
            let pt = resolvedPoint ?? CGPoint(x: displayBounds.midX, y: displayBounds.midY)
            let x = Double(pt.x)
            let y = Double(pt.y)
            let w = max(28.0, ((params["width"] as? NSNumber)?.doubleValue ?? 40.0) * scale)
            let h = max(28.0, ((params["height"] as? NSNumber)?.doubleValue ?? 40.0) * scale)
            if presentOverlays {
                overlay.moveFloatingCursor(to: pt, click: false)
            }
            let rect = [x - w * 0.5, y - h * 0.5, w, h]
            return [
                "ok": true,
                "summary": "Pointed on screen",
                "anchor_rect": rect,
            ]

        case "wait":
            let ms = max(50, min(3000, (params["ms"] as? NSNumber)?.intValue ?? 200))
            try? await Task.sleep(for: .milliseconds(ms))
            if skipCapture {
                return ["ok": true, "summary": "Waited \(ms)ms"]
            }
            let snap = await screenStream.captureFreshTurnContext(settleMs: 0, requireNewFrame: true, maxWaitMs: 220)
            return buildResponse(ok: true, summary: "Waited \(ms)ms", appUsed: nil, snapshot: snap)

        case "click", "double_click":
            guard let pt = resolvedPoint else {
                return ["ok": false, "summary": "Missing (x, y) coordinates"]
            }
            let resolved = resolveTargetApp(at: pt, appHint: appHint)
            if let resolved, isSecureTextField(pid: resolved.pid, at: pt) {
                return ["ok": false, "summary": "Skipped password field for safety"]
            }

            let buttonStr = ((params["button"] as? String) ?? "left").lowercased()
            let clicks = action == "double_click"
                ? 2
                : max(1, min(2, (params["clicks"] as? NSNumber)?.intValue ?? 1))
            let isRight = (buttonStr == "right")

            // If the target window under (x, y) belongs to an inactive app (e.g. unfocused Chrome
            // Profile Picker), activate it first so macOS doesn't swallow the click on focus-activation.
            if let resolved {
                let frontPID = NSWorkspace.shared.frontmostApplication?.processIdentifier ?? 0
                if frontPID != resolved.pid {
                    activateAppBehindOverlay(pid: resolved.pid)
                    try? await Task.sleep(for: .milliseconds(45))
                }
            }

            if presentOverlays {
                overlay.moveFloatingCursor(to: pt, click: true)
            }
            performHIDClick(at: pt, rightButton: isRight, clicks: clicks)
            screenStream.recordLastClick(at: pt)

            let appLabel = resolved?.name ?? appHint ?? "Desktop"
            let label = isRight ? "Right-clicked in \(appLabel)" : (clicks == 2 ? "Double-clicked in \(appLabel)" : "Clicked in \(appLabel)")
            if skipCapture {
                return ["ok": true, "summary": label, "app_used": appLabel]
            }
            let snap = await screenStream.captureFreshTurnContext(settleMs: 55, requireNewFrame: true, maxWaitMs: 240)
            return buildResponse(
                ok: true,
                summary: label,
                appUsed: appLabel,
                snapshot: snap
            )

        case "type_text":
            let text = (params["text"] as? String) ?? ""
            guard !text.isEmpty else {
                return ["ok": false, "summary": "Empty text"]
            }
            let submit = (params["submit"] as? Bool) ?? false
            let clearFirst = (params["clear_first"] as? Bool) ?? false
            let pt = resolvedPoint
            let resolved = resolveTargetApp(at: pt, appHint: appHint)

            if let pt {
                if let resolved, isSecureTextField(pid: resolved.pid, at: pt) {
                    return ["ok": false, "summary": "Skipped password field for safety"]
                }
                if let resolved {
                    let frontPID = NSWorkspace.shared.frontmostApplication?.processIdentifier ?? 0
                    if frontPID != resolved.pid {
                        activateAppBehindOverlay(pid: resolved.pid)
                        try? await Task.sleep(for: .milliseconds(40))
                    }
                }
                if presentOverlays {
                    overlay.moveFloatingCursor(to: pt, click: true)
                }
                performHIDClick(at: pt, rightButton: false, clicks: 1)
                screenStream.recordLastClick(at: pt)
                try? await Task.sleep(for: .milliseconds(45))
            }

            if let resolved, isFocusedElementSecure(pid: resolved.pid) {
                return ["ok": false, "summary": "Skipped password field for safety"]
            }

            if clearFirst {
                postHIDKey(keyCode: 0, flags: .maskCommand) // Cmd+A
                try? await Task.sleep(for: .milliseconds(14))
                postHIDKey(keyCode: 51, flags: []) // Delete
                try? await Task.sleep(for: .milliseconds(14))
            }

            postUnicodeTextHID(text, multilineUsesShiftReturn: submit)

            if submit {
                try? await Task.sleep(for: .milliseconds(26))
                postHIDKey(keyCode: 36, flags: []) // Return
            }

            let appLabel = resolved?.name ?? appHint ?? "App"
            let label = submit ? "Typed and sent in \(appLabel)" : "Typed in \(appLabel)"
            if skipCapture {
                return ["ok": true, "summary": label, "app_used": appLabel]
            }
            let snap = await screenStream.captureFreshTurnContext(settleMs: 60, requireNewFrame: true, maxWaitMs: 240)
            return buildResponse(
                ok: true,
                summary: label,
                appUsed: appLabel,
                snapshot: snap
            )

        case "hotkey", "press_key":
            let rawKey = ((params["keys"] as? String) ?? (params["key"] as? String) ?? "")
                .trimmingCharacters(in: .whitespacesAndNewlines)
            guard let (keyCode, flags) = parseKeyShortcut(rawKey) else {
                return ["ok": false, "summary": "Unsupported shortcut \(rawKey)"]
            }
            let resolved = resolveTargetApp(at: nil, appHint: appHint)
            if let resolved, isFocusedElementSecure(pid: resolved.pid) {
                return ["ok": false, "summary": "Skipped password field for safety"]
            }
            postHIDKey(keyCode: keyCode, flags: flags)
            let appLabel = resolved?.name ?? appHint ?? "Desktop"
            let label = "Pressed \(rawKey)"
            if skipCapture {
                return ["ok": true, "summary": label, "app_used": appLabel]
            }
            let snap = await screenStream.captureFreshTurnContext(settleMs: 55, requireNewFrame: true, maxWaitMs: 240)
            return buildResponse(
                ok: true,
                summary: label,
                appUsed: appLabel,
                snapshot: snap
            )

        case "scroll":
            let ptOpt = resolvedPoint
            let resolved = resolveTargetApp(at: ptOpt, appHint: appHint)
            let targetPt: CGPoint = ptOpt ?? {
                if let r = resolved {
                    return CGPoint(x: r.windowBounds.midX, y: r.windowBounds.midY)
                }
                return CGPoint(x: displayBounds.midX, y: displayBounds.midY)
            }()

            if presentOverlays {
                overlay.moveFloatingCursor(to: targetPt, click: false)
            }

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
            performHIDScroll(at: targetPt, dx: dx, dy: dy)
            let appLabel = resolved?.name ?? appHint ?? "App"
            let label = "Scrolled in \(appLabel)"
            if skipCapture {
                return ["ok": true, "summary": label, "app_used": appLabel]
            }
            let snap = await screenStream.captureFreshTurnContext(settleMs: 50, requireNewFrame: true, maxWaitMs: 240)
            return buildResponse(
                ok: true,
                summary: label,
                appUsed: appLabel,
                snapshot: snap
            )

        default:
            let snap = await screenStream.captureFreshTurnContext(settleMs: 40, requireNewFrame: true, maxWaitMs: 240)
            return buildResponse(
                ok: true,
                summary: "Captured live screen",
                appUsed: nil,
                snapshot: snap
            )
        }
    }

    // MARK: - Window Hit-Testing & App Activation

    public nonisolated static func resolveTargetApp(
        at quartzPoint: CGPoint?,
        appHint: String?,
        excludedOverlayWindowIDs: Set<CGWindowID> = WingmanOverlayWindowRegistry.shared.excludedWindowIDs()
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
                return ResolvedTargetApp(
                    pid: running.processIdentifier,
                    name: running.localizedName ?? appHint ?? "App",
                    windowBounds: CGDisplayBounds(CGMainDisplayID())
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

    private nonisolated static func isSecureTextField(pid: pid_t, at pt: CGPoint) -> Bool {
        guard AXIsProcessTrusted(), pid > 0 else { return false }
        let appElem = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(appElem, 0.25)
        var hitRef: AXUIElement?
        guard AXUIElementCopyElementAtPosition(appElem, Float(pt.x), Float(pt.y), &hitRef) == .success,
              let hit = hitRef else {
            return false
        }
        return elementIsSecure(hit)
    }

    private nonisolated static func isFocusedElementSecure(pid: pid_t) -> Bool {
        guard AXIsProcessTrusted(), pid > 0 else { return false }
        let appElem = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(appElem, 0.25)
        var focRef: CFTypeRef?
        guard AXUIElementCopyAttributeValue(appElem, kAXFocusedUIElementAttribute as CFString, &focRef) == .success,
              let focObj = focRef else {
            return false
        }
        let foc = unsafeBitCast(focObj, to: AXUIElement.self)
        return elementIsSecure(foc)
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

    /// Reliable macOS / Chromium click physics:
    /// `CGEvent(mouseMoved)` to `(x, y)` -> sleep 40ms -> `mouseDown` -> sleep 30ms -> `mouseUp`.
    /// Leaves the real cursor at `(x, y)` so `SCStreamConfiguration.showsCursor = true` gives
    /// the VLM direct visual feedback on the next frame.
    private nonisolated static func performHIDClick(at pt: CGPoint, rightButton: Bool, clicks: Int) {
        guard let src = CGEventSource(stateID: .hidSystemState) else { return }

        let btn: CGMouseButton = rightButton ? .right : .left
        let downType: CGEventType = rightButton ? .rightMouseDown : .leftMouseDown
        let upType: CGEventType = rightButton ? .rightMouseUp : .leftMouseUp

        if let move = CGEvent(mouseEventSource: src, mouseType: .mouseMoved, mouseCursorPosition: pt, mouseButton: .left) {
            move.post(tap: .cghidEventTap)
        }
        usleep(40_000)

        for clickNum in 1...max(1, clicks) {
            if let down = CGEvent(mouseEventSource: src, mouseType: downType, mouseCursorPosition: pt, mouseButton: btn) {
                down.setIntegerValueField(.mouseEventClickState, value: Int64(clickNum))
                down.post(tap: .cghidEventTap)
            }
            usleep(30_000)
            if let up = CGEvent(mouseEventSource: src, mouseType: upType, mouseCursorPosition: pt, mouseButton: btn) {
                up.setIntegerValueField(.mouseEventClickState, value: Int64(clickNum))
                up.post(tap: .cghidEventTap)
            }
            if clickNum < clicks {
                usleep(25_000)
            }
        }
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

    private nonisolated static func postUnicodeTextHID(_ text: String, multilineUsesShiftReturn: Bool) {
        guard let src = CGEventSource(stateID: .hidSystemState) else { return }
        let normalized = text.replacingOccurrences(of: "\r\n", with: "\n").replacingOccurrences(of: "\r", with: "\n")
        let utf16 = Array(normalized.utf16)
        var chunk: [UniChar] = []
        chunk.reserveCapacity(16)

        let flushChunk: () -> Void = {
            guard !chunk.isEmpty else { return }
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
            chunk.removeAll(keepingCapacity: true)
            usleep(2_500)
        }

        var idx = 0
        while idx < utf16.count {
            let unit = utf16[idx]
            if unit == 0x000A { // '\n'
                flushChunk()
                postHIDKey(
                    keyCode: 36,
                    flags: multilineUsesShiftReturn ? .maskShift : []
                )
                usleep(4_000)
                idx += 1
                continue
            }
            if unit == 0x0009 { // '\t'
                flushChunk()
                postHIDKey(keyCode: 48, flags: [])
                usleep(4_000)
                idx += 1
                continue
            }

            let isHighSurrogate = (unit >= 0xD800 && unit <= 0xDBFF)
            if isHighSurrogate && idx + 1 < utf16.count {
                if chunk.count + 2 > 16 {
                    flushChunk()
                }
                chunk.append(unit)
                chunk.append(utf16[idx + 1])
                idx += 2
            } else {
                if chunk.count + 1 > 16 {
                    flushChunk()
                }
                chunk.append(unit)
                idx += 1
            }
        }
        flushChunk()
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
        snapshot: (jpegBase64: String?, summary: String)
    ) -> [String: Any] {
        var out: [String: Any] = [
            "ok": ok,
            "summary": summary,
            "screen_summary": snapshot.summary,
        ]
        if let appUsed, !appUsed.isEmpty {
            out["app_used"] = appUsed
        }
        if let b64 = snapshot.jpegBase64, !b64.isEmpty {
            out["screen_jpeg_base64"] = b64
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
