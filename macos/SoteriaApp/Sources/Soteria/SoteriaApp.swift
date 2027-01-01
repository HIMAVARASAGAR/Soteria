import AppKit
import Darwin
import SwiftUI

final class AppDelegate: NSObject, NSApplicationDelegate {
    weak var state: AppState?
    var reopenMainWindow: (() -> Void)?

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.setActivationPolicy(.regular)
        Self.applyBundledOrFallbackAppIcon()
        SoteriaDockTileController.shared.installIfNeeded { [weak self] win in
            self?.isMainAppWindow(win) == true
        }
        SoteriaDockTileController.shared.playOpen()
        Self.ensureStandardEditMenu()
        DispatchQueue.main.async {
            Self.ensureStandardEditMenu()
        }
        NSApp.activate(ignoringOtherApps: true)
    }

    @MainActor
    private func isMainAppWindow(_ win: NSWindow) -> Bool {
        !(win is NSPanel)
            && win.canBecomeMain
            && win.styleMask.contains(.titled)
            && win.level == .normal
            && (state?.overlay.isOverlayWindow(win) != true)
    }

    /// Ensures the standard macOS Edit menu (`Undo`, `Redo`, `Cut`, `Copy`, `Paste`, `Delete`,
    /// `Select All`) exists and routes to the active first responder (`target: nil`) so
    /// `⌘C`, `⌘V`, `⌘X`, and `⌘A` always work inside `TextField` / `SecureField` inputs in
    /// Settings, sheets, and modals even when launched via a custom SwiftPM `@main` launcher.
    @MainActor
    static func ensureStandardEditMenu(in menuBar: NSMenu? = nil) {
        guard let mainMenu = menuBar ?? NSApp.mainMenu else {
            let newMenu = NSMenu()
            let appItem = NSMenuItem()
            appItem.submenu = NSMenu(title: "Soteria")
            newMenu.addItem(appItem)
            if menuBar == nil {
                NSApp.mainMenu = newMenu
            }
            ensureStandardEditMenu(in: newMenu)
            return
        }

        let editMenu: NSMenu
        if let existingItem = mainMenu.items.first(where: { $0.title == "Edit" }),
           let existingSub = existingItem.submenu {
            editMenu = existingSub
        } else {
            let editItem = NSMenuItem(title: "Edit", action: nil, keyEquivalent: "")
            let sub = NSMenu(title: "Edit")
            editItem.submenu = sub
            let insertIndex = min(1, mainMenu.items.count)
            mainMenu.insertItem(editItem, at: insertIndex)
            editMenu = sub
        }

        let requiredItems: [(title: String, action: Selector, key: String, mods: NSEvent.ModifierFlags)] = [
            ("Undo", Selector(("undo:")), "z", .command),
            ("Redo", Selector(("redo:")), "Z", [.command, .shift]),
            ("Cut", #selector(NSText.cut(_:)), "x", .command),
            ("Copy", #selector(NSText.copy(_:)), "c", .command),
            ("Paste", #selector(NSText.paste(_:)), "v", .command),
            ("Delete", #selector(NSText.delete(_:)), "", []),
            ("Select All", #selector(NSText.selectAll(_:)), "a", .command),
        ]

        var addedSeparator = false
        for req in requiredItems {
            let alreadyPresent = editMenu.items.contains { $0.action == req.action }
            if alreadyPresent { continue }
            if req.action == #selector(NSText.cut(_:)) && !addedSeparator && !editMenu.items.isEmpty {
                editMenu.addItem(.separator())
                addedSeparator = true
            }
            let item = NSMenuItem(title: req.title, action: req.action, keyEquivalent: req.key)
            item.target = nil
            if !req.mods.isEmpty {
                item.keyEquivalentModifierMask = req.mods
            }
            editMenu.addItem(item)
        }
    }

    static func applyBundledOrFallbackAppIcon() {
        if let icnsURL = Bundle.main.url(forResource: "AppIcon", withExtension: "icns"),
           let icon = NSImage(contentsOf: icnsURL) {
            NSApp.applicationIconImage = icon
            return
        }
        let cwd = URL(fileURLWithPath: FileManager.default.currentDirectoryPath)
        for rel in ["macos/AppIcon.icns", "../../macos/AppIcon.icns"] {
            let candidate = cwd.appendingPathComponent(rel)
            if let icon = NSImage(contentsOf: candidate) {
                NSApp.applicationIconImage = icon
                return
            }
        }
    }

    private var isCompletingTerminate = false

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        if isCompletingTerminate || NSWorkspace.shared.accessibilityDisplayShouldReduceMotion {
            return .terminateNow
        }
        isCompletingTerminate = true
        SoteriaDockTileController.shared.playClose {
            sender.reply(toApplicationShouldTerminate: true)
        }
        return .terminateLater
    }

    func applicationWillTerminate(_ notification: Notification) {
        guard let state else { return }
        let sem = DispatchSemaphore(value: 0)
        Task {
            await state.shutdown()
            sem.signal()
        }
        _ = sem.wait(timeout: .now() + 1.5)
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        false
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        SoteriaDockTileController.shared.playOpen()
        let existingMain = sender.windows.filter { isMainAppWindow($0) }
        if let first = existingMain.first, flag {
            if first.isMiniaturized {
                first.deminiaturize(nil)
            }
            first.makeKeyAndOrderFront(nil)
            sender.activate(ignoringOtherApps: true)
            return false
        }
        reopenMainWindow?()
        sender.activate(ignoringOtherApps: true)
        return true
    }

    @MainActor
    static func installCLICommandWithAlert() {
        let alert = NSAlert()
        do {
            let link = try UDSClient.installCLISymlink()
            alert.alertStyle = .informational
            alert.messageText = "Installed 'soteria' Command"
            alert.informativeText = "Linked \(link.path) to this Soteria.app bundle.\n\nMake sure ~/.local/bin is in your shell PATH, then run `soteria` in Terminal for the TUI/CLI or `soteria app` to open the desktop app."
        } catch {
            alert.alertStyle = .warning
            alert.messageText = "Could Not Install 'soteria' Command"
            alert.informativeText = error.localizedDescription
        }
        alert.addButton(withTitle: "OK")
        alert.runModal()
    }
}

/// Dual-mode launcher so a single `Soteria.app` bundle works both as the native macOS desktop app
/// AND as the terminal `soteria` CLI/TUI when invoked with CLI flags or via a `soteria` symlink.
@main
enum SoteriaLauncher {
    static func main() {
        if shouldDispatchToBundledCLI(), let cliURL = UDSClient.locateCLIBinary() {
            execBundledCLI(at: cliURL)
        }
        SoteriaApp.main()
    }

    private static let guiLaunchFlags: Set<String> = [
        "--reset-onboarding",
        "--wingman",
        "--wingman-deck",
        "--changes",
        "--inspect-runtime",
        "--model-picker",
        "--slash-demo",
        "--settings-providers",
        "--settings-computer-use",
        "--settings-usage",
        "--preview-dark",
        "--preview-light",
    ]

    private static func isSystemLaunchArgument(_ arg: String) -> Bool {
        arg.hasPrefix("-psn_")
            || arg.hasPrefix("-NS")
            || arg.hasPrefix("-Apple")
            || arg.hasPrefix("-XCTest")
            || arg == "YES"
            || arg == "NO"
            || guiLaunchFlags.contains(arg)
    }

    private static func shouldDispatchToBundledCLI() -> Bool {
        let rawArgs = Array(CommandLine.arguments.dropFirst())
        // Never hijack `swift test` / XCTest runner invocations.
        if rawArgs.contains(where: { $0.contains("XCTest") || $0.hasSuffix(".xctest") }) {
            return false
        }
        let userArgs = rawArgs.filter { !isSystemLaunchArgument($0) }
        if !userArgs.isEmpty {
            return true
        }
        // If invoked from an interactive TTY specifically under lowercase `soteria` symlink name,
        // launch the interactive Ratatui TUI directly.
        let invokedName = URL(fileURLWithPath: CommandLine.arguments.first ?? "").lastPathComponent
        if invokedName == "soteria" && Darwin.isatty(STDIN_FILENO) != 0 && Darwin.isatty(STDOUT_FILENO) != 0 {
            return true
        }
        return false
    }

    private static func execBundledCLI(at cliURL: URL) -> Never {
        var forwarded = Array(CommandLine.arguments.dropFirst()).filter { !isSystemLaunchArgument($0) }
        if let first = forwarded.first, ["cli", "--cli", "tui", "--tui"].contains(first) {
            forwarded.removeFirst()
        }
        let allArgs = ["soteria"] + forwarded
        var cStrings: [UnsafeMutablePointer<CChar>?] = allArgs.map { strdup($0) }
        cStrings.append(nil)
        _ = cliURL.path.withCString { pathPtr in
            cStrings.withUnsafeMutableBufferPointer { buf in
                Darwin.execv(pathPtr, buf.baseAddress)
            }
        }
        let err = String(cString: strerror(errno))
        fputs("Failed to exec bundled soteria CLI at \(cliURL.path): \(err)\n", stderr)
        Darwin.exit(127)
    }
}

struct SoteriaApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var delegate
    @Environment(\.openWindow) private var openWindow
    @StateObject private var state = AppState()

    @MainActor
    private func registerMainWindowReopener() {
        let open = openWindow
        let reopen: () -> Void = {
            open(id: "main")
            NSApp.activate(ignoringOtherApps: true)
        }
        delegate.reopenMainWindow = reopen
        state.onReopenMainWindow = reopen
    }

    private var effectiveColorScheme: ColorScheme? {
        if CommandLine.arguments.contains("--preview-dark") {
            return .dark
        }
        if CommandLine.arguments.contains("--preview-light") {
            return .light
        }
        return state.appearance.colorScheme
    }

    var body: some Scene {
        WindowGroup("Soteria", id: "main") {
            ContentView()
                .environmentObject(state)
                .environment(\.soteriaThemePreset, state.themePreset)
                .preferredColorScheme(effectiveColorScheme)
                .onAppear {
                    delegate.state = state
                    registerMainWindowReopener()
                    if let scheme = effectiveColorScheme {
                        NSApp.appearance = NSAppearance(named: scheme == .dark ? .darkAqua : .aqua)
                    } else {
                        state.appearance.applyToApplication()
                    }
                }
                .task {
                    delegate.state = state
                    registerMainWindowReopener()
                    await state.bootstrap()
                }
        }
        .windowStyle(.hiddenTitleBar)
        .defaultSize(width: 1180, height: 760)
        .commands {
            TextEditingCommands()
            CommandGroup(replacing: .newItem) {
                Button("New Project Folder Chat...") {
                    Task { await state.createProjectChatViaFolderPicker() }
                }
                .keyboardShortcut("n", modifiers: .command)

                Button("New Quick Chat") {
                    Task { await state.createStandaloneChat() }
                }
                .keyboardShortcut("n", modifiers: [.command, .shift])

                Button(state.isWingmanActive ? "Exit Wingman Coworker HUD" : "Launch Wingman Coworker HUD") {
                    state.toggleWingman()
                }

                Divider()

                Button("Toggle Sidebar") {
                    NotificationCenter.default.post(name: Notification.Name("SoteriaToggleSidebar"), object: nil)
                }
                .keyboardShortcut("\\", modifiers: .command)

                Button("Toggle Project Changes") {
                    state.showChangesDrawer.toggle()
                    if state.showChangesDrawer {
                        Task { await state.refreshWorkspaceDiff() }
                    }
                }
                .keyboardShortcut("d", modifiers: [.command, .shift])

                Button("Stop Active Turn") {
                    Task { await state.cancelActiveTurn() }
                }
                .keyboardShortcut(".", modifiers: .command)
                .disabled(!state.isStreaming)

                Button("Copy Diagnostics") {
                    state.copyDiagnosticsReport()
                }
                .keyboardShortcut("i", modifiers: [.command, .shift])

                Button("Quick Actions...") {
                    state.showCommandPalette = true
                }
                .keyboardShortcut("k", modifiers: .command)
            }
            CommandGroup(replacing: .appSettings) {
                Button("Settings...") {
                    state.openSettings(tab: .general)
                }
                .keyboardShortcut(",", modifiers: .command)

                Button("Install 'soteria' Command in PATH...") {
                    AppDelegate.installCLICommandWithAlert()
                }
            }
        }

        MenuBarExtra {
            Button(state.isWingmanActive ? "Exit Wingman (⌃Space)" : "Open Wingman (⌃Space)") {
                state.toggleWingman()
            }
            Divider()
            Button("Show Soteria") {
                registerMainWindowReopener()
                state.showMainWindow()
            }
            Button("New Quick Chat") {
                registerMainWindowReopener()
                state.showMainWindow()
                Task { await state.createStandaloneChat() }
            }
            Button("Computer Use Settings...") {
                registerMainWindowReopener()
                state.showMainWindow()
                state.openSettings(tab: .computerUse)
            }
            Button("Install 'soteria' Command in PATH...") {
                NSApp.activate(ignoringOtherApps: true)
                AppDelegate.installCLICommandWithAlert()
            }
            Button("Test Floating Cursor") {
                state.overlay.runCursorShowcaseOnMainWindow()
            }
            if state.isStreaming {
                Divider()
                Button("Stop Current Action (Esc × 2)") {
                    Task { await state.cancelActiveTurn() }
                }
            }
            Divider()
            Button("Quit Soteria") {
                NSApp.terminate(nil)
            }
        } label: {
            SoteriaMenuBarLabel(state: state, delegate: delegate)
        }
    }
}

private struct SoteriaMenuBarLabel: View {
    @Environment(\.openWindow) private var openWindow
    let state: AppState
    let delegate: AppDelegate

    var body: some View {
        Image(nsImage: SoteriaBrandMark.menuBarTemplateImage())
            .accessibilityLabel("Soteria")
            .onAppear {
                delegate.state = state
                let open = openWindow
                let reopen: () -> Void = {
                    open(id: "main")
                    NSApp.activate(ignoringOtherApps: true)
                }
                delegate.reopenMainWindow = reopen
                state.onReopenMainWindow = reopen
            }
    }
}
