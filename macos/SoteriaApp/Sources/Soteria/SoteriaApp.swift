import AppKit
import Darwin
import SwiftUI

final class AppDelegate: NSObject, NSApplicationDelegate {
    weak var state: AppState?

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.setActivationPolicy(.regular)
        Self.applyBundledOrFallbackAppIcon()
        NSApp.activate(ignoringOtherApps: true)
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
        "--changes",
        "--inspect-runtime",
        "--model-picker",
        "--slash-demo",
        "--settings-providers",
        "--settings-computer-use",
        "--settings-usage",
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
    @StateObject private var state = AppState()

    var body: some Scene {
        WindowGroup("Soteria") {
            ContentView()
                .environmentObject(state)
                .preferredColorScheme(state.appearance.colorScheme)
                .task {
                    delegate.state = state
                    await state.bootstrap()
                }
        }
        .windowStyle(.hiddenTitleBar)
        .defaultSize(width: 1180, height: 760)
        .commands {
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

                Button("Inspect Runtime Status") {
                    state.showRuntimeStatusSheet = true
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
                state.showMainWindow()
            }
            Button("New Quick Chat") {
                NSApp.activate(ignoringOtherApps: true)
                Task { await state.createStandaloneChat() }
            }
            Button("Runtime Status...") {
                NSApp.activate(ignoringOtherApps: true)
                state.showRuntimeStatusSheet = true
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
            Image(nsImage: SoteriaBrandMark.menuBarTemplateImage())
                .accessibilityLabel("Soteria")
        }
    }
}
