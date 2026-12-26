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
        let scale = screenStream.imageToQuartzScale
        let rawX = (params["x"] as? NSNumber)?.doubleValue
        let rawY = (params["y"] as? NSNumber)?.doubleValue
        let qx = rawX.map { $0 * scale }
        let qy = rawY.map { $0 * scale }
        let appHint = (params["app"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines)

        switch action {
        case "point_at":
            let x = qx ?? 320.0
            let y = qy ?? 240.0
            let w = max(28.0, ((params["width"] as? NSNumber)?.doubleValue ?? 40.0) * scale)
            let h = max(28.0, ((params["height"] as? NSNumber)?.doubleValue ?? 40.0) * scale)
            if presentOverlays {
                overlay.moveFloatingCursor(to: CGPoint(x: x, y: y), click: false)
            }
            let rect = [x - w * 0.5, y - h * 0.5, w, h]
            return [
                "ok": true,
                "summary": "Pointed on screen",
                "anchor_rect": rect,
            ]

        case "open_app":
            let target = ((params["target"] as? String) ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            guard !target.isEmpty else {
                return ["ok": false, "summary": "Missing app name or URL"]
            }
            openAppOrURL(target)
            let snap = await screenStream.captureFreshTurnContext(settleMs: 320, requireNewFrame: true, maxWaitMs: 260)
            return buildResponse(
                ok: true,
                summary: "Opened \(target)",
                appUsed: target,
                snapshot: snap
            )

        case "click":
            guard let x = qx, let y = qy else {
                return ["ok": false, "summary": "Missing (x, y) coordinates"]
            }
            let pt = CGPoint(x: x, y: y)
            let resolved = resolveTargetApp(at: pt, appHint: appHint)
            if let resolved, isSecureTextField(pid: resolved.pid, at: pt) {
                return ["ok": false, "summary": "Skipped password field for safety"]
            }

            if presentOverlays {
                overlay.moveFloatingCursor(to: pt, click: true)
                try? await Task.sleep(for: .milliseconds(115))
            }

            let buttonStr = ((params["button"] as? String) ?? "left").lowercased()
            let clicks = max(1, min(2, (params["clicks"] as? NSNumber)?.intValue ?? 1))
            let isRight = (buttonStr == "right")

            var didAXPress = false
            if !isRight && clicks == 1, let resolved {
                didAXPress = tryDiscreteAXPress(pid: resolved.pid, at: pt)
            }
            if !didAXPress {
                if let resolved {
                    activateAppBehindOverlay(pid: resolved.pid)
                    try? await Task.sleep(for: .milliseconds(24))
                }
                performHIDClick(at: pt, rightButton: isRight, clicks: clicks)
            }

            let appLabel = resolved?.name ?? appHint ?? "Desktop"
            let snap = await screenStream.captureFreshTurnContext(settleMs: 55, requireNewFrame: true, maxWaitMs: 260)
            return buildResponse(
                ok: true,
                summary: isRight ? "Right-clicked in \(appLabel)" : (clicks == 2 ? "Double-clicked in \(appLabel)" : "Clicked in \(appLabel)"),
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
            let pt: CGPoint? = (qx != nil && qy != nil) ? CGPoint(x: qx!, y: qy!) : nil
            let resolved = resolveTargetApp(at: pt, appHint: appHint)

            if let pt {
                if let resolved, isSecureTextField(pid: resolved.pid, at: pt) {
                    return ["ok": false, "summary": "Skipped password field for safety"]
                }
                if presentOverlays {
                    overlay.moveFloatingCursor(to: pt, click: true)
                    try? await Task.sleep(for: .milliseconds(110))
                }
                if let resolved {
                    activateAppBehindOverlay(pid: resolved.pid)
                    try? await Task.sleep(for: .milliseconds(24))
                }
                performHIDClick(at: pt, rightButton: false, clicks: 1)
                try? await Task.sleep(for: .milliseconds(55))
            } else if let resolved {
                activateAppBehindOverlay(pid: resolved.pid)
                try? await Task.sleep(for: .milliseconds(30))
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
            let snap = await screenStream.captureFreshTurnContext(settleMs: 65, requireNewFrame: true, maxWaitMs: 260)
            return buildResponse(
                ok: true,
                summary: submit ? "Typed and sent in \(appLabel)" : "Typed in \(appLabel)",
                appUsed: appLabel,
                snapshot: snap
            )

        case "press_key":
            let rawKey = ((params["key"] as? String) ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            guard let (keyCode, flags) = parseKeyShortcut(rawKey) else {
                return ["ok": false, "summary": "Unsupported shortcut \(rawKey)"]
            }
            let resolved = resolveTargetApp(at: nil, appHint: appHint)
            if let resolved {
                if isFocusedElementSecure(pid: resolved.pid) {
                    return ["ok": false, "summary": "Skipped password field for safety"]
                }
                activateAppBehindOverlay(pid: resolved.pid)
                try? await Task.sleep(for: .milliseconds(24))
            }
            postHIDKey(keyCode: keyCode, flags: flags)
            let appLabel = resolved?.name ?? appHint ?? "App"
            let snap = await screenStream.captureFreshTurnContext(settleMs: 55, requireNewFrame: true, maxWaitMs: 260)
            return buildResponse(
                ok: true,
                summary: "Pressed \(rawKey) in \(appLabel)",
                appUsed: appLabel,
                snapshot: snap
            )

        case "scroll":
            let dir = ((params["direction"] as? String) ?? "down").lowercased()
            let amount = max(1, min(15, (params["amount"] as? NSNumber)?.intValue ?? 5))
            let ptOpt: CGPoint? = (qx != nil && qy != nil) ? CGPoint(x: qx!, y: qy!) : nil
            let resolved = resolveTargetApp(at: ptOpt, appHint: appHint)
            let targetPt: CGPoint = ptOpt ?? {
                if let r = resolved {
                    return CGPoint(x: r.windowBounds.midX, y: r.windowBounds.midY)
                }
                let main = CGDisplayBounds(CGMainDisplayID())
                return CGPoint(x: main.midX, y: main.midY)
            }()

            if presentOverlays {
                overlay.moveFloatingCursor(to: targetPt, click: false)
                try? await Task.sleep(for: .milliseconds(80))
            }

            let (dx, dy): (Int32, Int32) = {
                switch dir {
                case "up": return (0, Int32(amount * 3))
                case "left": return (Int32(amount * 3), 0)
                case "right": return (Int32(-amount * 3), 0)
                default: return (0, Int32(-amount * 3))
                }
            }()
            performHIDScroll(at: targetPt, dx: dx, dy: dy)
            let appLabel = resolved?.name ?? appHint ?? "App"
            let snap = await screenStream.captureFreshTurnContext(settleMs: 50, requireNewFrame: true, maxWaitMs: 260)
            return buildResponse(
                ok: true,
                summary: "Scrolled \(dir) in \(appLabel)",
                appUsed: appLabel,
                snapshot: snap
            )

        default:
            let snap = await screenStream.captureFreshTurnContext(settleMs: 40, requireNewFrame: true, maxWaitMs: 260)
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
        appHint: String?
    ) -> ResolvedTargetApp? {
        let selfPID = ProcessInfo.processInfo.processIdentifier
        let rawList = (CGWindowListCopyWindowInfo(
            [.optionOnScreenOnly, .excludeDesktopElements],
            kCGNullWindowID
        ) as? [[String: Any]]) ?? []

        let hintLower = (appHint ?? "").trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let hasSpecificHint = !hintLower.isEmpty && hintLower != "frontmost" && hintLower != "desktop"

        var candidates: [ResolvedTargetApp] = []
        for entry in rawList {
            guard let layer = entry[kCGWindowLayer as String] as? Int, layer == 0 else { continue }
            let pid = (entry[kCGWindowOwnerPID as String] as? pid_t) ?? 0
            if pid <= 0 || pid == selfPID { continue }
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
                app.processIdentifier != selfPID && appMatchesHint(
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

    private nonisolated static func openAppOrURL(_ target: String) {
        if let url = URL(string: target),
           let scheme = url.scheme?.lowercased(),
           scheme == "http" || scheme == "https" {
            NSWorkspace.shared.open(url)
            return
        }
        let lower = target.lowercased()
        if let running = NSWorkspace.shared.runningApplications.first(where: {
            ($0.localizedName?.lowercased() == lower) || ($0.bundleIdentifier?.lowercased() == lower)
        }) {
            _ = running.activate()
            let axApp = AXUIElementCreateApplication(running.processIdentifier)
            _ = AXUIElementSetAttributeValue(axApp, kAXFrontmostAttribute as CFString, kCFBooleanTrue)
            return
        }
        let proc = Process()
        proc.executableURL = URL(fileURLWithPath: "/usr/bin/open")
        proc.arguments = ["-a", target]
        proc.standardOutput = FileHandle.nullDevice
        proc.standardError = FileHandle.nullDevice
        try? proc.run()
        proc.waitUntilExit()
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

    private nonisolated static func performHIDClick(at pt: CGPoint, rightButton: Bool, clicks: Int) {
        guard let src = CGEventSource(stateID: .hidSystemState) else { return }
        let savedMouse = CGEvent(source: nil)?.location
        let userHoldingMouse = CGEventSource.buttonState(.combinedSessionState, button: .left)

        let btn: CGMouseButton = rightButton ? .right : .left
        let downType: CGEventType = rightButton ? .rightMouseDown : .leftMouseDown
        let upType: CGEventType = rightButton ? .rightMouseUp : .leftMouseUp

        if let move = CGEvent(mouseEventSource: src, mouseType: .mouseMoved, mouseCursorPosition: pt, mouseButton: .left) {
            move.post(tap: .cghidEventTap)
        }
        usleep(4_000)

        for clickNum in 1...max(1, clicks) {
            if let down = CGEvent(mouseEventSource: src, mouseType: downType, mouseCursorPosition: pt, mouseButton: btn) {
                down.setIntegerValueField(.mouseEventClickState, value: Int64(clickNum))
                down.post(tap: .cghidEventTap)
            }
            usleep(10_000)
            if let up = CGEvent(mouseEventSource: src, mouseType: upType, mouseCursorPosition: pt, mouseButton: btn) {
                up.setIntegerValueField(.mouseEventClickState, value: Int64(clickNum))
                up.post(tap: .cghidEventTap)
            }
            if clickNum < clicks {
                usleep(22_000)
            }
        }

        if let savedMouse, !userHoldingMouse {
            usleep(6_000)
            CGWarpMouseCursorPosition(savedMouse)
            CGAssociateMouseAndMouseCursorPosition(1)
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
