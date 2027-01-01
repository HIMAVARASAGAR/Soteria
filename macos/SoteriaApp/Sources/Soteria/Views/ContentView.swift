import AppKit
import SwiftUI

struct ContentView: View {
    @EnvironmentObject var state: AppState
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @FocusState private var composerFocused: Bool

    var body: some View {
        ZStack {
            SoteriaTheme.canvas.ignoresSafeArea()

            HStack(spacing: 0) {
                if state.isSidebarVisible {
                    SidebarRail()
                        .frame(width: state.sidebarWidth)
                        .transition(.move(edge: .leading).combined(with: .opacity))

                    PaneResizeDivider(
                        width: $state.sidebarWidth,
                        defaultWidth: AppState.defaultSidebarWidth,
                        range: AppState.sidebarWidthRange,
                        edge: .leading
                    )
                }

                MainConversationPane(composerFocused: $composerFocused)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .background(SoteriaTheme.canvas)

                if state.isInspectorVisible {
                    PaneResizeDivider(
                        width: $state.inspectorWidth,
                        defaultWidth: AppState.defaultInspectorWidth,
                        range: AppState.inspectorWidthRange,
                        edge: .trailing
                    )

                    RightInspectorPane()
                        .frame(width: state.inspectorWidth)
                        .transition(.move(edge: .trailing).combined(with: .opacity))
                }
            }
            .ignoresSafeArea(.container, edges: .top)

            if let feedback = state.interactionFeedback, !feedback.isEmpty {
                VStack {
                    Spacer()
                    HStack(spacing: 7) {
                        Image(systemName: "checkmark.circle.fill")
                            .font(.system(size: 12))
                            .foregroundStyle(SoteriaTheme.teal)
                        Text(feedback)
                            .font(.system(size: 12.5, weight: .medium))
                            .foregroundStyle(SoteriaTheme.textPrimary)
                    }
                    .padding(.horizontal, 14)
                    .padding(.vertical, 8)
                    .soteriaMaterialSurface(role: .floating, in: Capsule())
                    .shadow(color: Color.black.opacity(0.10), radius: 14, x: 0, y: 5)
                    .padding(.bottom, 110)
                }
                .allowsHitTesting(false)
                .transition(.move(edge: .bottom).combined(with: .opacity))
            }

            if let previewItem = state.fullscreenPreviewImage {
                FullscreenImagePreviewOverlay(item: previewItem) {
                    withAnimation(SoteriaTheme.motion(SoteriaTheme.motionStructural, reduceMotion: reduceMotion)) {
                        state.fullscreenPreviewImage = nil
                    }
                }
            }
        }
        .animation(SoteriaTheme.motion(SoteriaTheme.motionStructural, reduceMotion: reduceMotion), value: state.fullscreenPreviewImage != nil)
        .sheet(isPresented: $state.showSettings) {
            SettingsView()
                .environmentObject(state)
        }
        .sheet(isPresented: $state.showOnboarding) {
            OnboardingView()
                .environmentObject(state)
        }
        .sheet(isPresented: $state.showCommandPalette) {
            CommandPaletteSheet()
                .environmentObject(state)
        }
        .sheet(item: $state.renameTargetSession) { _ in
            RenameSessionSheet()
                .environmentObject(state)
        }
        .alert(
            "Delete chat?",
            isPresented: Binding(
                get: { state.deleteTargetSession != nil },
                set: { if !$0 { state.deleteTargetSession = nil } }
            ),
            presenting: state.deleteTargetSession
        ) { target in
            Button("Delete", role: .destructive) {
                Task { await state.deleteSession(target) }
            }
            Button("Cancel", role: .cancel) {
                state.deleteTargetSession = nil
            }
        } message: { target in
            Text("Permanently remove \"\(target.title)\" and its messages.")
        }
        .animation(SoteriaTheme.motion(SoteriaTheme.motionPill, reduceMotion: reduceMotion), value: state.pendingApproval != nil)
        .animation(SoteriaTheme.motion(SoteriaTheme.motionTactile, reduceMotion: reduceMotion), value: state.interactionFeedback)
        .onReceive(NotificationCenter.default.publisher(for: Notification.Name("SoteriaToggleSidebar"))) { _ in
            withAnimation(SoteriaMotion.resolve(SoteriaMotion.gentle, reduceMotion: reduceMotion)) {
                state.isSidebarVisible.toggle()
            }
        }
        .frame(minWidth: 920, minHeight: 620)
    }
}

private struct PaneResizeDivider: View {
    enum EdgeSide {
        case leading
        case trailing
    }

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Binding var width: CGFloat
    let defaultWidth: CGFloat
    let range: ClosedRange<CGFloat>
    let edge: EdgeSide

    @State private var isHovering = false
    @State private var isDragging = false
    @State private var dragStartWidth: CGFloat? = nil

    var body: some View {
        Rectangle()
            .fill((isHovering || isDragging) ? SoteriaTheme.borderStrong : SoteriaTheme.hairline)
            .frame(width: 1)
            .overlay {
                Color.clear
                    .frame(width: 6)
                    .background(ResizeCursorView())
                    .contentShape(Rectangle())
                    .onHover { isHovering = $0 }
                    .onTapGesture(count: 2) {
                        SoteriaHaptics.alignment()
                        withAnimation(SoteriaMotion.resolve(SoteriaMotion.smooth, reduceMotion: reduceMotion)) {
                            width = defaultWidth
                        }
                    }
                    .gesture(
                        DragGesture(minimumDistance: 1, coordinateSpace: .global)
                            .onChanged { value in
                                if dragStartWidth == nil {
                                    dragStartWidth = width
                                    isDragging = true
                                }
                                let base = dragStartWidth ?? width
                                let delta = edge == .leading ? value.translation.width : -value.translation.width
                                width = min(max(base + delta, range.lowerBound), range.upperBound)
                            }
                            .onEnded { _ in
                                dragStartWidth = nil
                                isDragging = false
                            }
                    )
                    .accessibilityLabel(edge == .leading ? "Resize sidebar" : "Resize inspector")
                    .accessibilityHint("Drag to resize or double-click to reset width")
            }
            .zIndex(35)
            .animation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion), value: isHovering)
            .animation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion), value: isDragging)
    }
}

private struct ResizeCursorView: NSViewRepresentable {
    final class CursorNSView: NSView {
        override func resetCursorRects() {
            discardCursorRects()
            addCursorRect(bounds, cursor: .resizeLeftRight)
        }
    }

    func makeNSView(context: Context) -> CursorNSView {
        let v = CursorNSView()
        v.wantsLayer = false
        return v
    }

    func updateNSView(_ nsView: CursorNSView, context: Context) {
        nsView.window?.invalidateCursorRects(for: nsView)
    }
}

/// Invisible native top-edge drag region supporting macOS window move & double-click zoom/minimize.
private struct WindowDragRegion: NSViewRepresentable {
    final class DragNSView: NSView {
        override var mouseDownCanMoveWindow: Bool { true }

        override func mouseUp(with event: NSEvent) {
            guard event.clickCount == 2, let window else {
                super.mouseUp(with: event)
                return
            }
            let action = UserDefaults.standard.string(forKey: "AppleActionOnDoubleClick") ?? "Maximize"
            if action == "Minimize" {
                window.performMiniaturize(nil)
            } else if action != "None" {
                window.performZoom(nil)
            }
        }
    }

    func makeNSView(context: Context) -> DragNSView {
        DragNSView()
    }

    func updateNSView(_ nsView: DragNSView, context: Context) {}
}

private struct RightInspectorPane: View {
    @EnvironmentObject var state: AppState
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Namespace private var inspectorTabNS

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                HStack(spacing: 2) {
                    ForEach(RightInspectorTab.allCases) { tab in
                        let isSelected = (state.inspectorTab == tab)
                        Button {
                            guard !isSelected else { return }
                            SoteriaHaptics.alignment()
                            withAnimation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion)) {
                                state.inspectorTab = tab
                            }
                        } label: {
                            Group {
                                if tab == .changes {
                                    Text(changesTabTitle)
                                        .contentTransition(.numericText())
                                } else {
                                    Text(tab.rawValue)
                                }
                            }
                            .font(.system(size: 11.5, weight: isSelected ? .semibold : .medium))
                            .foregroundStyle(isSelected ? SoteriaTheme.textPrimary : SoteriaTheme.textSecondary)
                            .lineLimit(1)
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, 4.5)
                            .padding(.horizontal, 8)
                            .background {
                                if isSelected {
                                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                                        .fill(SoteriaTheme.floating)
                                        .overlay(
                                            RoundedRectangle(cornerRadius: 6, style: .continuous)
                                                .strokeBorder(SoteriaTheme.hairline, lineWidth: 0.75)
                                        )
                                        .matchedGeometryEffect(id: "inspector-tab-pill", in: inspectorTabNS)
                                }
                            }
                        }
                        .buttonStyle(TactileButtonStyle(cornerRadius: 6, hoverFill: isSelected ? nil : SoteriaTheme.hoverWash, pressedScale: 0.97))
                    }
                }
                .padding(2)
                .background(SoteriaTheme.surfaceHover, in: RoundedRectangle(cornerRadius: 8, style: .continuous))

                Spacer(minLength: 4)

                Button {
                    SoteriaHaptics.alignment()
                    withAnimation(SoteriaMotion.resolve(SoteriaMotion.gentle, reduceMotion: reduceMotion)) {
                        state.isInspectorVisible = false
                    }
                } label: {
                    Image(systemName: "xmark")
                        .font(.system(size: 10.5, weight: .semibold))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                        .frame(width: 24, height: 24)
                        .contentShape(Rectangle())
                }
                .buttonStyle(TactileButtonStyle(cornerRadius: 6))
                .help("Close Inspector")
            }
            .padding(.horizontal, 12)
            .frame(height: 44)

            Rectangle()
                .fill(SoteriaTheme.hairline)
                .frame(height: 1)

            Group {
                switch state.inspectorTab {
                case .changes:
                    if state.activeSession?.workspaceRoot != nil {
                        ChangesSidebarView(embeddedInInspector: true)
                    } else {
                        VStack(spacing: 10) {
                            Image(systemName: "folder.badge.questionmark")
                                .font(.system(size: 24))
                                .foregroundStyle(SoteriaTheme.textTertiary)
                            Text("No project folder attached")
                                .font(.system(size: 13, weight: .medium))
                                .foregroundStyle(SoteriaTheme.textSecondary)
                            Button("Attach Folder…") {
                                Task { await state.attachFolderToCurrentChat() }
                            }
                            .buttonStyle(SoteriaSecondaryButtonStyle())
                        }
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                    }
                case .browser:
                    BrowserDrawerView(engine: state.browser, embeddedInInspector: true)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .background(SoteriaTheme.canvas)
        .onChange(of: state.inspectorTab) { _, next in
            if next == .changes, state.activeSession?.workspaceRoot != nil {
                Task { await state.refreshWorkspaceDiff() }
            }
        }
    }

    private var changesTabTitle: String {
        "Changes"
    }
}

private struct SidebarRail: View {
    @EnvironmentObject var state: AppState
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Namespace private var activeThreadNS

    private var filteredProjects: [ProjectFolder] {
        let q = state.sidebarSearchQuery.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !q.isEmpty else { return state.projects }
        return state.projects.compactMap { project in
            let matchingSessions = project.sessions.filter { $0.title.lowercased().contains(q) }
            let nameMatch = AppState.displayFolderName(root: project.root, fallback: project.name).lowercased().contains(q)
            if nameMatch { return project }
            guard !matchingSessions.isEmpty else { return nil }
            return ProjectFolder(
                root: project.root,
                name: project.name,
                branch: project.branch,
                diffAdded: project.diffAdded,
                diffRemoved: project.diffRemoved,
                diffFiles: project.diffFiles,
                agentAdded: project.agentAdded,
                agentRemoved: project.agentRemoved,
                agentFiles: project.agentFiles,
                sessions: matchingSessions
            )
        }
    }

    private var filteredChats: [SessionItem] {
        let q = state.sidebarSearchQuery.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let base = q.isEmpty
            ? state.standaloneChats
            : state.standaloneChats.filter { $0.title.lowercased().contains(q) }
        return base.sorted { lhs, rhs in
            let lPinned = state.pinnedSessionIDs.contains(lhs.id)
            let rPinned = state.pinnedSessionIDs.contains(rhs.id)
            if lPinned != rPinned { return lPinned }
            return lhs.updatedAt > rhs.updatedAt
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            // Top bar: traffic lights on the left, compact search (⌘K) and sidebar toggle right-aligned on the exact same row
            HStack(spacing: 2) {
                Spacer(minLength: 0)

                Button {
                    SoteriaHaptics.alignment()
                    state.showCommandPalette = true
                } label: {
                    Image(systemName: "magnifyingglass")
                        .font(.system(size: 12.5, weight: .medium))
                        .foregroundStyle(SoteriaTheme.textSecondary)
                        .frame(width: 28, height: 28)
                        .contentShape(Rectangle())
                }
                .buttonStyle(TactileButtonStyle(cornerRadius: 7))
                .help("Search & quick actions (⌘K)")

                Button {
                    SoteriaHaptics.alignment()
                    withAnimation(SoteriaMotion.resolve(SoteriaMotion.gentle, reduceMotion: reduceMotion)) {
                        state.isSidebarVisible = false
                    }
                } label: {
                    Image(systemName: "sidebar.left")
                        .font(.system(size: 12.5, weight: .medium))
                        .foregroundStyle(SoteriaTheme.textSecondary)
                        .frame(width: 28, height: 28)
                        .contentShape(Rectangle())
                }
                .buttonStyle(TactileButtonStyle(cornerRadius: 7))
                .help("Hide Sidebar (⌘\\)")
            }
            .padding(.leading, 76)
            .padding(.trailing, 10)
            .padding(.top, 7)
            .padding(.bottom, 2)

            // Brand lockup: geometric Soteria "S" logo + wordmark cleanly below top row
            HStack(spacing: 8) {
                SoteriaBrandMark()
                    .frame(width: 19, height: 19)
                Text("Soteria")
                    .font(.system(size: 14, weight: .semibold))
                    .foregroundStyle(SoteriaTheme.textPrimary)
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 14)
            .padding(.top, 6)
            .padding(.bottom, 10)

            // Flat, borderless primary actions (Gemini-Mac style)
            VStack(alignment: .leading, spacing: 1) {
                SidebarNavRow(icon: "square.and.pencil", title: "New thread") {
                    Task { await state.createStandaloneChat() }
                }
                .help("New Thread (⌘⇧N)")

                SidebarNavRow(icon: "folder.badge.plus", title: "Open project") {
                    Task { await state.createProjectChatViaFolderPicker() }
                }
                .help("Open Project (⌘N)")
            }
            .padding(.horizontal, 8)
            .padding(.bottom, 12)

            ScrollView(.vertical, showsIndicators: false) {
                VStack(alignment: .leading, spacing: 14) {
                    // ── PROJECTS ──
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Projects")
                            .font(.system(size: 11, weight: .medium))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                            .padding(.horizontal, 14)
                            .padding(.bottom, 1)

                        if filteredProjects.isEmpty {
                            Text("No projects open yet")
                                .font(.system(size: 12))
                                .foregroundStyle(SoteriaTheme.textTertiary)
                                .padding(.horizontal, 14)
                                .padding(.vertical, 3)
                        } else {
                            ForEach(filteredProjects) { project in
                                ProjectFolderRow(project: project, selectionNS: activeThreadNS)
                            }
                        }
                    }

                    // ── THREADS ──
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Threads")
                            .font(.system(size: 11, weight: .medium))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                            .padding(.horizontal, 14)
                            .padding(.bottom, 1)

                        if filteredChats.isEmpty {
                            Text("No threads yet")
                                .font(.system(size: 12))
                                .foregroundStyle(SoteriaTheme.textTertiary)
                                .padding(.horizontal, 14)
                                .padding(.vertical, 3)
                        } else {
                            ForEach(filteredChats) { chat in
                                SidebarChatRow(
                                    session: chat,
                                    timestamp: AppState.relativeTimestamp(for: chat.updatedAt),
                                    isSelected: state.activeSession?.id == chat.id,
                                    indented: false,
                                    selectionNS: activeThreadNS
                                ) {
                                    Task { await state.selectSession(chat.id) }
                                }
                            }
                        }
                    }
                }
                .padding(.bottom, 12)
            }

            Spacer(minLength: 0)

            Rectangle()
                .fill(SoteriaTheme.hairline)
                .frame(height: 1)

            // Single compact horizontal utility footer: MCP (with connected count badge) + Settings + Wingman
            HStack(spacing: 6) {
                Button {
                    SoteriaHaptics.alignment()
                    state.openSettings(tab: .plugins)
                } label: {
                    HStack(spacing: 5) {
                        Image(systemName: "puzzlepiece.extension")
                            .font(.system(size: 13, weight: .regular))
                        if state.connectedMCPCount > 0 {
                            Text("\(state.connectedMCPCount)")
                                .font(.system(size: 10, weight: .semibold, design: .monospaced))
                                .contentTransition(.numericText())
                                .padding(.horizontal, 5)
                                .padding(.vertical, 1)
                                .background(SoteriaTheme.accentSoft, in: Capsule())
                                .foregroundStyle(SoteriaTheme.accent)
                        }
                    }
                    .foregroundStyle(SoteriaTheme.textSecondary)
                    .padding(.horizontal, 8)
                    .padding(.vertical, 6)
                    .contentShape(Rectangle())
                }
                .buttonStyle(TactileButtonStyle(cornerRadius: 7))
                .help("MCP servers (\(state.connectedMCPCount) connected)")

                Button {
                    SoteriaHaptics.alignment()
                    state.openSettings(tab: .general)
                } label: {
                    Image(systemName: "gearshape")
                        .font(.system(size: 13))
                        .foregroundStyle(SoteriaTheme.textSecondary)
                        .frame(width: 28, height: 28)
                        .contentShape(Rectangle())
                }
                .buttonStyle(TactileButtonStyle(cornerRadius: 7))
                .help("Settings (⌘,)")

                Spacer()

                SidebarFooterWingmanButton(isActive: state.isWingmanActive) {
                    SoteriaHaptics.alignment()
                    state.toggleWingman()
                }
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 7)
            .zIndex(25)
        }
        .background(SoteriaSidebarSurface())
    }
}

/// Single bottom-left 6-lobed scalloped cloud-pointer launcher button with floating dark `"Open Wingman"` stadium pill tooltip.
private struct SidebarFooterWingmanButton: View {
    let isActive: Bool
    let action: () -> Void
    @State private var hovering = false

    var body: some View {
        Button(action: action) {
            WingmanCloudGlyph(
                size: 21,
                color: isActive
                    ? SoteriaTheme.accent
                    : (hovering ? SoteriaTheme.textPrimary : SoteriaTheme.textTertiary)
            )
            .frame(width: 30, height: 28)
            .contentShape(Rectangle())
        }
        .buttonStyle(TactileButtonStyle(cornerRadius: 7))
        .onHover { inside in
            withAnimation(SoteriaMotion.snappy) {
                hovering = inside
            }
        }
        .overlay(alignment: .topTrailing) {
            if hovering {
                Text(isActive ? "Close Wingman" : "Open Wingman")
                    .font(.system(size: 12.5, weight: .medium))
                    .foregroundStyle(SoteriaTheme.invertedInk)
                    .fixedSize()
                    .padding(.horizontal, 14)
                    .padding(.vertical, 7)
                    .background(SoteriaTheme.textPrimary, in: Capsule())
                    .shadow(color: Color.black.opacity(0.28), radius: 10, x: 0, y: 4)
                    .offset(x: 10, y: -38)
                    .allowsHitTesting(false)
                    .transition(.opacity.combined(with: .scale(scale: 0.94, anchor: .bottom)))
            }
        }
    }
}

private struct SidebarNavRow: View {
    let icon: String
    let title: String
    var isActive: Bool = false
    let action: () -> Void

    var body: some View {
        Button {
            SoteriaHaptics.alignment()
            action()
        } label: {
            HStack(spacing: 9) {
                Image(systemName: icon)
                    .font(.system(size: 12.5, weight: isActive ? .semibold : .medium))
                    .foregroundStyle(isActive ? SoteriaTheme.textPrimary : SoteriaTheme.textSecondary)
                    .frame(width: 16)
                Text(title)
                    .font(.system(size: 13, weight: isActive ? .semibold : .medium))
                    .foregroundStyle(SoteriaTheme.textPrimary)
                Spacer()
            }
            .padding(.horizontal, 9)
            .padding(.vertical, 5)
            .contentShape(Rectangle())
        }
        .buttonStyle(TactileButtonStyle(cornerRadius: 12, isActive: isActive, activeFill: SoteriaTheme.selectedWash))
    }
}

private struct ProjectFolderRow: View {
    @EnvironmentObject var state: AppState
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let project: ProjectFolder
    let selectionNS: Namespace.ID
    @State private var showAllSessions = false
    @State private var hoveringHeader = false

    private var isExpanded: Bool {
        state.expandedProjectRoots.contains(project.root)
    }

    private var displayName: String {
        AppState.displayFolderName(root: project.root, fallback: project.name)
    }

    private static func compactDiffCount(_ count: Int) -> String {
        guard count >= 1000 else { return "\(count)" }
        let formatted = String(format: "%.1fk", Double(count) / 1000.0)
        return formatted.replacingOccurrences(of: ".0k", with: "k")
    }

    private var visibleSessions: [SessionItem] {
        let cap = 5
        guard !showAllSessions, project.sessions.count > cap else {
            return project.sessions
        }
        var slice = Array(project.sessions.prefix(cap))
        if let activeID = state.activeSession?.id,
           !slice.contains(where: { $0.id == activeID }),
           let active = project.sessions.first(where: { $0.id == activeID }) {
            slice.append(active)
        }
        return slice
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 1) {
            HStack(spacing: 7) {
                Image(systemName: "chevron.right")
                    .font(.system(size: 9, weight: .semibold))
                    .foregroundStyle(SoteriaTheme.textTertiary)
                    .frame(width: 10)
                    .rotationEffect(.degrees(isExpanded ? 90 : 0))

                Image(systemName: isExpanded ? "folder" : "folder")
                    .font(.system(size: 12.5))
                    .foregroundStyle(SoteriaTheme.textSecondary)

                Text(displayName)
                    .font(.system(size: 13, weight: .medium))
                    .foregroundStyle(SoteriaTheme.textPrimary)
                    .lineLimit(1)
                    .truncationMode(.tail)

                Spacer(minLength: 4)

                if hoveringHeader {
                    Button {
                        SoteriaHaptics.alignment()
                        Task { await state.createSession(workspaceRoot: project.root) }
                    } label: {
                        Image(systemName: "square.and.pencil")
                            .font(.system(size: 11.5, weight: .medium))
                            .foregroundStyle(SoteriaTheme.textSecondary)
                            .frame(width: 22, height: 22)
                    }
                    .buttonStyle(TactileButtonStyle(cornerRadius: 6, hoverFill: SoteriaTheme.selectedWash))
                    .help("New chat in \(displayName)")
                } else if AppState.shouldShowDiffBadge(added: project.agentAdded, removed: project.agentRemoved) {
                    HStack(spacing: 2.5) {
                        if project.agentAdded > 0 {
                            Text("+\(Self.compactDiffCount(project.agentAdded))")
                                .foregroundStyle(SoteriaTheme.diffAddInk)
                                .contentTransition(.numericText())
                                .lineLimit(1)
                        }
                        if project.agentRemoved > 0 {
                            Text("-\(Self.compactDiffCount(project.agentRemoved))")
                                .foregroundStyle(SoteriaTheme.diffDelInk)
                                .contentTransition(.numericText())
                                .lineLimit(1)
                        }
                    }
                    .font(.system(size: 10, weight: .semibold, design: .monospaced))
                    .lineLimit(1)
                    .fixedSize(horizontal: true, vertical: false)
                    .layoutPriority(1)
                    .animation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion), value: project.agentAdded)
                    .animation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion), value: project.agentRemoved)
                }
            }
            .padding(.horizontal, 9)
            .padding(.vertical, 5)
            .background(
                hoveringHeader ? SoteriaTheme.hoverWash : Color.clear,
                in: RoundedRectangle(cornerRadius: 12, style: .continuous)
            )
            .contentShape(Rectangle())
            .onHover { hoveringHeader = $0 }
            .onTapGesture {
                withAnimation(SoteriaTheme.motion(SoteriaTheme.motionDisclosure, reduceMotion: reduceMotion)) {
                    if isExpanded {
                        state.expandedProjectRoots.remove(project.root)
                    } else {
                        state.expandedProjectRoots.insert(project.root)
                    }
                }
            }
            .padding(.horizontal, 6)
            .contextMenu {
                Button("New Chat in \(displayName)") {
                    Task { await state.createSession(workspaceRoot: project.root) }
                }
                Button("Open in Finder") {
                    state.revealInFinder(project.root)
                }
                Button("Show Changes") {
                    if let first = project.sessions.first {
                        Task {
                            await state.selectSession(first.id)
                            state.showChangesDrawer = true
                            await state.refreshWorkspaceDiff()
                        }
                    }
                }
                Divider()
                Button("Copy Folder Path") {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(project.root, forType: .string)
                }
            }

            if isExpanded {
                ForEach(visibleSessions) { chat in
                    SidebarChatRow(
                        session: chat,
                        timestamp: AppState.relativeTimestamp(for: chat.updatedAt),
                        isSelected: state.activeSession?.id == chat.id,
                        indented: true,
                        selectionNS: selectionNS
                    ) {
                        Task { await state.selectSession(chat.id) }
                    }
                }
                if project.sessions.count > visibleSessions.count || (showAllSessions && project.sessions.count > 5) {
                    Button {
                        withAnimation(SoteriaTheme.motion(SoteriaTheme.motionDisclosure, reduceMotion: reduceMotion)) {
                            showAllSessions.toggle()
                        }
                    } label: {
                        Text(showAllSessions ? "Show fewer" : "Show \(project.sessions.count - visibleSessions.count) older...")
                            .font(.system(size: 11.5))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                            .padding(.leading, 32)
                            .padding(.vertical, 4)
                    }
                    .buttonStyle(.plain)
                }
            }
        }
    }
}

private struct SidebarChatRow: View {
    @EnvironmentObject var state: AppState
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let session: SessionItem
    let timestamp: String
    let isSelected: Bool
    let indented: Bool
    let selectionNS: Namespace.ID
    let action: () -> Void
    @State private var hovering = false

    private var otherProjects: [ProjectFolder] {
        state.projects.filter { $0.root != session.workspaceRoot }
    }

    var body: some View {
        let isPinned = state.pinnedSessionIDs.contains(session.id)
        Button {
            SoteriaHaptics.alignment()
            action()
        } label: {
            HStack(spacing: 6) {
                if isPinned {
                    Image(systemName: "pin.fill")
                        .font(.system(size: 9))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                }
                Text(session.title)
                    .font(.system(size: 12.5, weight: isSelected ? .medium : .regular))
                    .foregroundStyle(isSelected ? SoteriaTheme.textPrimary : SoteriaTheme.textSecondary)
                    .lineLimit(1)
                    .truncationMode(.tail)
                Spacer(minLength: 4)
                if hovering {
                    HStack(spacing: 2) {
                        Button {
                            SoteriaHaptics.alignment()
                            withAnimation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion)) {
                                state.togglePinSession(session.id)
                            }
                        } label: {
                            Image(systemName: isPinned ? "pin.slash" : "pin")
                                .font(.system(size: 10))
                                .foregroundStyle(SoteriaTheme.textSecondary)
                                .frame(width: 20, height: 20)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(TactileButtonStyle(cornerRadius: 5))
                        .help(isPinned ? "Unpin thread" : "Pin thread")

                        Button {
                            SoteriaHaptics.alignment()
                            state.deleteTargetSession = session
                        } label: {
                            Image(systemName: "trash")
                                .font(.system(size: 10))
                                .foregroundStyle(SoteriaTheme.textSecondary)
                                .frame(width: 20, height: 20)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(TactileButtonStyle(cornerRadius: 5))
                        .help("Delete thread")
                    }
                    .transition(.opacity)
                } else if state.approvalSessionIDs.contains(session.id) {
                    Image(systemName: "circle.fill")
                        .font(.system(size: 6.5))
                        .foregroundStyle(SoteriaTheme.warning)
                        .symbolEffect(.pulse, options: .repeating, isActive: !reduceMotion)
                        .help("Waiting for approval")
                } else if state.streamingSessionIDs.contains(session.id) {
                    Image(systemName: "circle.fill")
                        .font(.system(size: 6.5))
                        .foregroundStyle(SoteriaTheme.accent)
                        .symbolEffect(.pulse, options: .repeating, isActive: !reduceMotion)
                        .help("Soteria is working in this thread")
                } else if AppState.shouldShowDiffBadge(added: session.agentAdded, removed: session.agentRemoved) {
                    HStack(spacing: 2.5) {
                        if session.agentAdded > 0 {
                            Text("+\(session.agentAdded)")
                                .foregroundStyle(SoteriaTheme.diffAddInk)
                                .contentTransition(.numericText())
                                .lineLimit(1)
                        }
                        if session.agentRemoved > 0 {
                            Text("-\(session.agentRemoved)")
                                .foregroundStyle(SoteriaTheme.diffDelInk)
                                .contentTransition(.numericText())
                                .lineLimit(1)
                        }
                    }
                    .font(.system(size: 9.5, weight: .semibold, design: .monospaced))
                    .fixedSize(horizontal: true, vertical: false)
                } else if !timestamp.isEmpty {
                    Text(timestamp)
                        .font(.system(size: 10.5))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                }
            }
            .padding(.leading, indented ? 28 : 12)
            .padding(.trailing, 10)
            .padding(.vertical, 5)
            .background {
                if isSelected {
                    RoundedRectangle(cornerRadius: 12, style: .continuous)
                        .fill(SoteriaTheme.selectedWash)
                        .overlay(
                            RoundedRectangle(cornerRadius: 12, style: .continuous)
                                .strokeBorder(SoteriaTheme.hairline, lineWidth: 0.75)
                        )
                        .matchedGeometryEffect(id: "active-thread-pill", in: selectionNS)
                } else if hovering {
                    RoundedRectangle(cornerRadius: 12, style: .continuous)
                        .fill(SoteriaTheme.surfaceHover)
                }
            }
            .contentShape(Rectangle())
        }
        .buttonStyle(TactileButtonStyle(cornerRadius: 12, hoverFill: nil, pressedScale: 0.99))
        .onHover { hovering = $0 }
        .animation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion), value: isSelected)
        .animation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion), value: hovering)
        .contextMenu {
            Button("Rename…") {
                state.beginRename(session)
            }

            if session.isStandalone {
                // Quick chat menu: add to a folder or move into an existing project
                Button("Add to Project…") {
                    Task { await state.attachSessionToProject(session) }
                }
                if !state.projects.isEmpty {
                    Menu("Move to Project") {
                        ForEach(state.projects) { project in
                            Button(AppState.displayFolderName(root: project.root, fallback: project.name)) {
                                Task { await state.moveSession(session, toFolder: project.root) }
                            }
                        }
                    }
                }
            } else {
                // Project chat menu: folder actions + move/detach
                Button("Show Changes") {
                    Task {
                        await state.selectSession(session.id)
                        state.showChangesDrawer = true
                        await state.refreshWorkspaceDiff()
                    }
                }
                if let ws = session.workspaceRoot {
                    Button("Open in Finder") {
                        state.revealInFinder(ws)
                    }
                }
                if !otherProjects.isEmpty {
                    Menu("Move to Project") {
                        ForEach(otherProjects) { project in
                            Button(AppState.displayFolderName(root: project.root, fallback: project.name)) {
                                Task { await state.moveSession(session, toFolder: project.root) }
                            }
                        }
                    }
                }
                Button("Detach from Project") {
                    Task { await state.detachSessionFromProject(session) }
                }
            }

            Button("Export…") {
                Task { await state.exportSession(session) }
            }

            Divider()

            Button("Delete", role: .destructive) {
                state.deleteTargetSession = session
            }
        }
        .padding(.horizontal, 8)
    }
}

private struct RenameSessionSheet: View {
    @EnvironmentObject var state: AppState
    @FocusState private var fieldFocused: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Rename chat")
                .font(.system(size: 15, weight: .semibold))
                .foregroundStyle(SoteriaTheme.textPrimary)

            TextField("Chat title", text: $state.renameDraft)
                .textFieldStyle(.roundedBorder)
                .focused($fieldFocused)
                .onSubmit {
                    Task { await state.commitRename() }
                }

            HStack {
                Spacer()
                Button("Cancel") {
                    state.renameTargetSession = nil
                }
                .keyboardShortcut(.cancelAction)
                Button("Save") {
                    Task { await state.commitRename() }
                }
                .keyboardShortcut(.defaultAction)
                .disabled(state.renameDraft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
        }
        .padding(20)
        .frame(width: 340)
        .background(SoteriaTheme.canvas)
        .onAppear { fieldFocused = true }
    }
}

private struct MainConversationPane: View {
    @EnvironmentObject var state: AppState
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    var composerFocused: FocusState<Bool>.Binding
    @State private var isCanvasDropTargeted: Bool = false
    @State private var autoScroll = AutoScrollTracker()

    var body: some View {
        VStack(spacing: 0) {
            // Conversation stream (centered editorial reading column ~760pt)
            GeometryReader { paneGeo in
                ScrollViewReader { proxy in
                    ScrollView(.vertical, showsIndicators: false) {
                        VStack(alignment: .leading, spacing: 0) {
                            if let connErr = state.connectionError {
                                PlainErrorBanner(
                                    title: "Could not reach Soteria background service",
                                    detail: connErr,
                                    actionTitle: "Retry",
                                    onDismiss: { state.connectionError = nil }
                                ) {
                                    Task { await state.bootstrap() }
                                }
                                .padding(.bottom, 14)
                            }

                            BrowserChallengePromptBanner(engine: state.browser)

                            if state.messages.isEmpty && !state.isStreaming {
                                Spacer(minLength: 28)
                                EmptyWorkspacePrompt(onSelectPrompt: { promptText in
                                    state.insertTextIntoComposer(promptText)
                                    composerFocused.wrappedValue = true
                                })
                                .padding(.bottom, min(72, paneGeo.size.height * 0.10))
                                Spacer(minLength: 36)
                            } else {
                                ForEach(Array(state.messages.enumerated()), id: \.element.id) { idx, msg in
                                    let prevRole = idx > 0 ? state.messages[idx - 1].role : nil
                                    let nextRole = idx + 1 < state.messages.count ? state.messages[idx + 1].role : nil
                                    let consecutiveAssistant = prevRole == "assistant" && msg.role == "assistant"
                                    let isEndOfAssistantTurn = msg.role == "assistant"
                                        && nextRole != "assistant"
                                        && !(idx == state.messages.count - 1 && state.isStreaming)
                                    MessageRow(
                                        msg: msg,
                                        showHeader: !consecutiveAssistant,
                                        showFooterActions: isEndOfAssistantTurn,
                                        canRegenerate: !state.isStreaming,
                                        isSpeakingThis: state.speech.speakingMessageID == msg.id,
                                        imageBackends: state.imageGenConfig.backends,
                                        activeImageBackendID: state.imageGenConfig.activeBackendID,
                                        onRefreshRuntime: { Task { await state.refreshRuntimeInspection() } },
                                        onSwitchToSuggestedModel: { suggested in
                                            Task { await state.switchToSuggestedModel(suggested) }
                                        },
                                        onOpenModelPicker: { state.showModelPicker = true },
                                        onEditProvider: { state.openSettings(tab: .accounts) },
                                        onRegenerate: {
                                            Task { await state.regenerateResponse(forMessageID: msg.id) }
                                        },
                                        onToggleSpeak: {
                                            state.speech.toggleSpeak(messageID: msg.id, markdown: msg.content)
                                        },
                                        onOpenPreview: { item in
                                            withAnimation(SoteriaTheme.motion(SoteriaTheme.motionStructural, reduceMotion: reduceMotion)) {
                                                state.fullscreenPreviewImage = item
                                            }
                                        },
                                        onRegenerateWithBackend: { backend in
                                            Task {
                                                await state.setActiveImageBackend(id: backend.id)
                                                state.draftPrompt = "Regenerate that last image using the \"\(backend.name)\" image backend."
                                                state.submitChatDraftFromUI()
                                            }
                                        },
                                        onControlInteraction: { blockID, action, value, rev in
                                            Task {
                                                await state.handleVisualInteraction(blockID: blockID, action: action, value: value, blockRevision: rev)
                                            }
                                        },
                                        onInsertIntoComposer: { text in
                                            state.insertTextIntoComposer(text)
                                            composerFocused.wrappedValue = true
                                        }
                                    )
                                    .equatable()
                                    .padding(.top, idx == 0 ? 0 : (consecutiveAssistant ? 5 : 18))
                                }

                                if state.isStreaming {
                                    let prevWasAssistant = state.messages.last?.role == "assistant"
                                    StreamingTurnView(
                                        text: state.streamingAssistantText,
                                        timeline: state.liveTimeline,
                                        visualBlocks: state.liveVisualBlocks,
                                        runtimeInspection: state.liveRuntimeInspection,
                                        onInsertIntoComposer: { text in
                                            state.insertTextIntoComposer(text)
                                            composerFocused.wrappedValue = true
                                        }
                                    )
                                    .padding(.top, state.messages.isEmpty ? 0 : (prevWasAssistant ? 6 : 18))
                                }
                            }

                            if let err = state.lastErrorMessage {
                                PlainErrorBanner(
                                    title: "Something didn't complete",
                                    detail: err,
                                    actionTitle: state.profiles.isEmpty ? "Add Provider" : nil,
                                    onDismiss: { state.lastErrorMessage = nil }
                                ) {
                                    state.openSettings(tab: .accounts)
                                }
                                .padding(.top, 12)
                            }

                            Color.clear.frame(height: 16).id("bottom-anchor")
                            VerticalScrollObserver { dist, contentH, originY in
                                autoScroll.update(
                                    distanceFromBottom: dist,
                                    contentHeight: contentH,
                                    viewportOriginY: originY
                                )
                            }
                            .frame(width: 0, height: 0)
                        }
                        .frame(maxWidth: 760, minHeight: state.messages.isEmpty && !state.isStreaming ? max(0, paneGeo.size.height - 66) : nil, alignment: .leading)
                        .padding(.horizontal, 28)
                        .padding(.top, 50)
                        .padding(.bottom, 16)
                        .frame(maxWidth: .infinity)
                    }
                    .clipped()
                    .overlay(alignment: .bottom) {
                        if !autoScroll.isPinnedToBottom {
                            Button {
                                SoteriaHaptics.alignment()
                                autoScroll.jumpToBottom()
                                withAnimation(SoteriaMotion.resolve(SoteriaMotion.smooth, reduceMotion: reduceMotion)) {
                                    proxy.scrollTo("bottom-anchor", anchor: .bottom)
                                }
                            } label: {
                                HStack(spacing: 6) {
                                    if autoScroll.hasUnreadWhileUnpinned {
                                        Circle()
                                            .fill(SoteriaTheme.accent)
                                            .frame(width: 6, height: 6)
                                            .symbolEffect(.pulse, options: .repeating, isActive: !reduceMotion)
                                    }
                                    Image(systemName: "arrow.down")
                                        .font(.system(size: 10.5, weight: .semibold))
                                    Text("Jump to latest")
                                        .font(.system(size: 11.5, weight: .medium))
                                }
                                .foregroundStyle(SoteriaTheme.textPrimary)
                                .padding(.horizontal, 12)
                                .padding(.vertical, 6)
                                .soteriaMaterialSurface(role: .floating, in: Capsule())
                                .shadow(color: Color.black.opacity(0.10), radius: 10, x: 0, y: 3)
                            }
                            .buttonStyle(TactileButtonStyle(cornerRadius: 16, hoverFill: nil, pressedScale: 0.96))
                            .padding(.bottom, 10)
                            .transition(.scale(scale: 0.92, anchor: .bottom).combined(with: .opacity).combined(with: .move(edge: .bottom)))
                        }
                    }
                    .animation(SoteriaMotion.resolve(SoteriaMotion.smooth, reduceMotion: reduceMotion), value: autoScroll.isPinnedToBottom)
                    .onChange(of: state.messages.count) { _, _ in
                        guard autoScroll.didReceiveNewContent() else { return }
                        var tx = Transaction(animation: nil)
                        tx.disablesAnimations = true
                        withTransaction(tx) {
                            proxy.scrollTo("bottom-anchor", anchor: .bottom)
                        }
                    }
                    .onChange(of: state.streamingAssistantText) { _, _ in
                        guard autoScroll.didReceiveNewContent() else { return }
                        var tx = Transaction(animation: nil)
                        tx.disablesAnimations = true
                        withTransaction(tx) {
                            proxy.scrollTo("bottom-anchor", anchor: .bottom)
                        }
                    }
                }
            }

            // Short & wide Codex-proportioned floating composer + inline approval dock & floating cards
            ComposerDock(composerFocused: composerFocused)
                .frame(maxWidth: SoteriaTheme.readableProseWidth)
                .padding(.horizontal, 28)
                .padding(.top, 4)
                .padding(.bottom, 14)
                .zIndex(25)
        }
        .overlay(alignment: .top) {
            ZStack(alignment: .top) {
                // Subtle top-edge canvas scrim so scrolled transcript lines dissolve cleanly beneath the floating pills
                LinearGradient(
                    colors: [SoteriaTheme.canvas, SoteriaTheme.canvas.opacity(0)],
                    startPoint: .top,
                    endPoint: .bottom
                )
                .frame(height: 44)
                .allowsHitTesting(false)

                // Invisible native top-edge drag + double-click zoom region behind empty header space
                WindowDragRegion()
                    .frame(maxWidth: .infinity)
                    .frame(height: 40)

                // Frameless floating glass pills replacing the clunky full-width toolbar chrome
                HStack(spacing: 8) {
                if !state.isSidebarVisible {
                    HStack(spacing: 2) {
                        Button {
                            SoteriaHaptics.alignment()
                            withAnimation(SoteriaMotion.resolve(SoteriaMotion.gentle, reduceMotion: reduceMotion)) {
                                state.isSidebarVisible = true
                            }
                        } label: {
                            Image(systemName: "sidebar.left")
                                .font(.system(size: 12.5, weight: .medium))
                                .foregroundStyle(SoteriaTheme.textSecondary)
                                .frame(width: 28, height: 26)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(TactileButtonStyle(cornerRadius: 13))
                        .help("Show Sidebar (⌘\\)")

                        Button {
                            SoteriaHaptics.alignment()
                            state.showCommandPalette = true
                        } label: {
                            Image(systemName: "magnifyingglass")
                                .font(.system(size: 12, weight: .medium))
                                .foregroundStyle(SoteriaTheme.textSecondary)
                                .frame(width: 28, height: 26)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(TactileButtonStyle(cornerRadius: 13))
                        .help("Search & quick actions (⌘K)")
                    }
                    .padding(.horizontal, 3)
                    .frame(height: 30)
                    .soteriaMaterialSurface(role: .floating, in: Capsule())
                    .padding(.leading, 78)
                    .transition(.opacity.combined(with: .scale(scale: 0.94, anchor: .leading)))
                }

                Spacer(minLength: 8)

                // Top-right grouped glass capsule + circular inspector toggle
                HStack(spacing: 7) {
                    HStack(spacing: 1) {
                        if state.hasActiveThreadAgentChanges {
                            Button {
                                SoteriaHaptics.alignment()
                                withAnimation(SoteriaMotion.resolve(SoteriaMotion.gentle, reduceMotion: reduceMotion)) {
                                    state.diffScope = "agent"
                                    state.inspectorTab = .changes
                                    state.isInspectorVisible = true
                                }
                                Task { await state.refreshWorkspaceDiff(scope: "agent") }
                            } label: {
                                DiffStatBadge(
                                    added: state.activeThreadAgentAdded,
                                    removed: state.activeThreadAgentRemoved,
                                    compact: true
                                )
                                .padding(.horizontal, 8)
                                .frame(height: 26)
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(TactileButtonStyle(cornerRadius: 13))
                            .help("Open Agent Changes (⌘⇧D)")

                            Rectangle()
                                .fill(SoteriaTheme.hairline)
                                .frame(width: 1, height: 14)
                        }

                        Button {
                            SoteriaHaptics.alignment()
                            withAnimation(SoteriaMotion.resolve(SoteriaMotion.gentle, reduceMotion: reduceMotion)) {
                                if state.isInspectorVisible && state.inspectorTab == .browser {
                                    state.isInspectorVisible = false
                                } else {
                                    state.inspectorTab = .browser
                                    state.isInspectorVisible = true
                                }
                            }
                        } label: {
                            Image(systemName: "globe")
                                .font(.system(size: 12.5, weight: .medium))
                                .foregroundStyle(
                                    state.isInspectorVisible && state.inspectorTab == .browser
                                        ? SoteriaTheme.accent
                                        : SoteriaTheme.textSecondary
                                )
                                .frame(width: 28, height: 26)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(TactileButtonStyle(cornerRadius: 13))
                        .help("Toggle Browser Inspector")

                        Rectangle()
                            .fill(SoteriaTheme.hairline)
                            .frame(width: 1, height: 14)

                        Menu {
                            Button("New thread") {
                                Task { await state.createStandaloneChat() }
                            }
                            if let active = state.activeSession {
                                Divider()
                                Button("Rename thread…") {
                                    state.beginRename(active)
                                }
                                if active.workspaceRoot != nil {
                                    Button("Show Changes") {
                                        withAnimation(SoteriaMotion.resolve(SoteriaMotion.gentle, reduceMotion: reduceMotion)) {
                                            state.inspectorTab = .changes
                                            state.isInspectorVisible = true
                                        }
                                        Task { await state.refreshWorkspaceDiff() }
                                    }
                                } else {
                                    Button("Attach project folder…") {
                                        Task { await state.attachFolderToCurrentChat() }
                                    }
                                }
                                Button("Export…") {
                                    Task { await state.exportSession(active) }
                                }
                                Divider()
                                Button("Delete thread", role: .destructive) {
                                    state.deleteTargetSession = active
                                }
                            }
                        } label: {
                            Image(systemName: "ellipsis")
                                .font(.system(size: 12.5, weight: .medium))
                                .foregroundStyle(SoteriaTheme.textSecondary)
                                .frame(width: 28, height: 26)
                                .contentShape(Rectangle())
                        }
                        .menuStyle(.borderlessButton)
                        .menuIndicator(.hidden)
                        .fixedSize()
                        .soteriaInteractiveHover(cornerRadius: 13)
                        .help("Thread actions")
                    }
                    .padding(.horizontal, 3)
                    .frame(height: 30)
                    .fixedSize(horizontal: true, vertical: true)
                    .soteriaMaterialSurface(role: .floating, in: Capsule())
                    .transaction { $0.animation = nil }

                    Button {
                        SoteriaHaptics.alignment()
                        withAnimation(SoteriaMotion.resolve(SoteriaMotion.gentle, reduceMotion: reduceMotion)) {
                            if state.isInspectorVisible && state.inspectorTab == .changes {
                                state.isInspectorVisible = false
                            } else {
                                state.inspectorTab = .changes
                                state.isInspectorVisible = true
                            }
                        }
                        if state.isInspectorVisible && state.inspectorTab == .changes {
                            Task { await state.refreshWorkspaceDiff() }
                        }
                    } label: {
                        Image(systemName: "sidebar.right")
                            .font(.system(size: 12.5, weight: .medium))
                            .foregroundStyle(
                                state.isInspectorVisible && state.inspectorTab == .changes
                                    ? SoteriaTheme.accent
                                    : SoteriaTheme.textSecondary
                            )
                            .frame(width: 30, height: 30)
                            .soteriaMaterialSurface(role: .floating, in: Circle())
                    }
                    .buttonStyle(TactileButtonStyle(cornerRadius: 15, hoverFill: nil))
                    .help("Toggle Inspector (⌘⇧D)")
                }
                .padding(.trailing, 14)
                }
                .padding(.top, 7)
            }
            .zIndex(40)
        }
        .overlay {
            if isCanvasDropTargeted {
                RoundedRectangle(cornerRadius: 12, style: .continuous)
                    .strokeBorder(Color(nsColor: .controlAccentColor).opacity(0.6), lineWidth: 1.5)
                    .background(
                        RoundedRectangle(cornerRadius: 12, style: .continuous)
                            .fill(Color(nsColor: .controlAccentColor).opacity(0.04))
                    )
                    .padding(10)
                    .allowsHitTesting(false)
            }
        }
        .onDrop(of: AttachmentDropHandler.supportedTypes, isTargeted: $isCanvasDropTargeted) { providers in
            AttachmentDropHandler.handleDrop(providers: providers, into: state)
        }
    }
}

private struct EmptyWorkspacePrompt: View {
    @EnvironmentObject var state: AppState
    var onSelectPrompt: ((String) -> Void)? = nil

    private struct CapabilityPrompt: Identifiable {
        let id: String
        let icon: String
        let title: String
        let prompt: String
    }

    private var capabilityPrompts: [CapabilityPrompt] {
        [
            CapabilityPrompt(
                id: "desktop",
                icon: "cursorarrow.motionlines",
                title: "Desktop action",
                prompt: "Open my browser and summarize the current tab"
            ),
            CapabilityPrompt(
                id: "research",
                icon: "globe",
                title: "Web research",
                prompt: "Research the latest Swift concurrency best practices"
            ),
            CapabilityPrompt(
                id: "codebase",
                icon: "chevron.left.forwardslash.chevron.right",
                title: "Codebase task",
                prompt: "Inspect this project and summarize its architecture"
            ),
            CapabilityPrompt(
                id: "workflow",
                icon: "sparkles",
                title: "Local workflow",
                prompt: "Draft a concise checklist for today's engineering tasks"
            ),
        ]
    }

    private var logoState: LogoState {
        if state.lastErrorMessage != nil { return .error }
        if state.isWingmanStreaming { return .acting }
        if state.isStreaming { return .thinking }
        return .idle
    }

    static func greetingHeadline(date: Date = Date(), fullName: String = NSFullUserName()) -> String {
        let hour = Calendar.current.component(.hour, from: date)
        let salutation: String
        switch hour {
        case 5..<12:
            salutation = "Good morning"
        case 12..<17:
            salutation = "Good afternoon"
        case 17..<23:
            salutation = "Good evening"
        default:
            salutation = "Welcome back"
        }
        let firstToken = fullName
            .trimmingCharacters(in: .whitespacesAndNewlines)
            .split(separator: " ")
            .first
            .map(String.init) ?? ""
        if !firstToken.isEmpty && firstToken.count <= 20 && firstToken.allSatisfy({ $0.isLetter || $0 == "-" }) {
            return "\(salutation), \(firstToken)"
        }
        return salutation
    }

    var body: some View {
        VStack(spacing: 8) {
            SoteriaLogoView(state: logoState)
                .frame(width: 36, height: 36)
                .padding(.bottom, 2)

            Text(Self.greetingHeadline(fullName: state.effectiveUserFirstName))
                .font(.system(size: 22, weight: .semibold))
                .foregroundStyle(SoteriaTheme.textPrimary)

            if let ws = state.activeSession?.workspaceRoot {
                Text(AppState.displayFolderName(root: ws, fallback: URL(fileURLWithPath: ws).lastPathComponent))
                    .font(.system(size: 12.5))
                    .foregroundStyle(SoteriaTheme.textTertiary)
            }

            if let onSelectPrompt {
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 8) {
                        ForEach(capabilityPrompts) { item in
                            CapabilityPromptPill(
                                icon: item.icon,
                                title: item.title,
                                tooltip: item.prompt
                            ) {
                                SoteriaHaptics.alignment()
                                onSelectPrompt(item.prompt)
                            }
                        }
                    }

                    Grid(horizontalSpacing: 8, verticalSpacing: 8) {
                        GridRow {
                            ForEach(capabilityPrompts.prefix(2)) { item in
                                CapabilityPromptPill(
                                    icon: item.icon,
                                    title: item.title,
                                    tooltip: item.prompt
                                ) {
                                    SoteriaHaptics.alignment()
                                    onSelectPrompt(item.prompt)
                                }
                            }
                        }
                        GridRow {
                            ForEach(capabilityPrompts.dropFirst(2)) { item in
                                CapabilityPromptPill(
                                    icon: item.icon,
                                    title: item.title,
                                    tooltip: item.prompt
                                ) {
                                    SoteriaHaptics.alignment()
                                    onSelectPrompt(item.prompt)
                                }
                            }
                        }
                    }
                }
                .padding(.top, 14)
            }
        }
        .frame(maxWidth: .infinity, alignment: .center)
    }
}

private struct CapabilityPromptPill: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let icon: String
    let title: String
    let tooltip: String
    let action: () -> Void
    @State private var isHovering = false

    var body: some View {
        Button(action: action) {
            HStack(spacing: 6) {
                Image(systemName: icon)
                    .font(.system(size: 11, weight: .medium))
                    .foregroundStyle(isHovering ? SoteriaTheme.accent : SoteriaTheme.textSecondary)
                Text(title)
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(isHovering ? SoteriaTheme.textPrimary : SoteriaTheme.textSecondary)
                    .lineLimit(1)
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 6.5)
            .background(
                isHovering ? SoteriaTheme.surfaceHover : SoteriaTheme.surface.opacity(0.75),
                in: Capsule()
            )
            .overlay(
                Capsule()
                    .strokeBorder(isHovering ? SoteriaTheme.borderStrong : SoteriaTheme.hairline, lineWidth: 1)
            )
            .shadow(
                color: Color.black.opacity(isHovering ? 0.12 : 0.0),
                radius: 8,
                x: 0,
                y: 3
            )
        }
        .buttonStyle(TactileButtonStyle(cornerRadius: 16, hoverFill: nil, pressedScale: 0.96))
        .offset(y: (isHovering && !reduceMotion) ? -1.5 : 0)
        .onHover { isHovering = $0 }
        .animation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion), value: isHovering)
        .help(tooltip)
    }
}

/// Grouped single-turn collapsible activity card combining consecutive exploration/tool steps
/// and brief intermediate status updates with tight 4–5 pt vertical spacing.
private struct TurnActivityCard: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let tools: [ToolActivity]
    let statusNotes: [String]
    let durationMs: Int?
    let liveStreaming: Bool
    @State private var expanded: Bool = false

    private var hasErrors: Bool {
        tools.contains { $0.isError }
    }

    private var runningStep: ToolActivity? {
        tools.last(where: { !$0.completed })
    }

    private var summaryTitle: String {
        if liveStreaming, let active = runningStep {
            let doneCount = tools.filter(\.completed).count
            return doneCount > 0 ? "\(active.summary) · \(doneCount) done" : active.summary
        }
        let exploreCount = tools.filter { ["Read", "Glob", "Grep", "WebSearch", "WebFetch"].contains($0.name) }.count
        let editCount = tools.filter { ["Edit", "ApplyPatch", "Write"].contains($0.name) }.count
        var parts: [String] = []
        if exploreCount > 0 {
            parts.append(exploreCount == 1 ? "Explored 1 source" : "Explored \(exploreCount) sources")
        }
        if editCount > 0 {
            parts.append(editCount == 1 ? "Edited 1 file" : "Edited \(editCount) files")
        }
        let other = tools.count - exploreCount - editCount
        if other > 0 {
            if parts.isEmpty {
                parts.append(other == 1 ? (tools.first?.summary ?? "Completed 1 step") : "Ran \(other) steps")
            } else {
                parts.append(other == 1 ? "ran 1 command" : "ran \(other) commands")
            }
        }
        if parts.isEmpty && !statusNotes.isEmpty {
            parts.append(statusNotes.count == 1 ? "1 status update" : "\(statusNotes.count) status updates")
        }
        let base = parts.joined(separator: ", ")
        if let durationMs, durationMs >= 1000 {
            let secs = durationMs / 1000
            return "\(base) · \(secs)s"
        }
        return base
    }

    private struct IdentifiableStatusNote: Identifiable {
        let id: String
        let text: String
    }

    private var stableStatusNotes: [IdentifiableStatusNote] {
        var counts: [String: Int] = [:]
        return statusNotes.map { note in
            let n = counts[note, default: 0]
            counts[note] = n + 1
            return IdentifiableStatusNote(id: "\(n)|\(note)", text: note)
        }
    }

    private var isOpen: Bool {
        liveStreaming ? (expanded || tools.count <= 3) : expanded
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            Button {
                SoteriaHaptics.alignment()
                withAnimation(SoteriaMotion.resolve(SoteriaMotion.smooth, reduceMotion: reduceMotion)) {
                    expanded.toggle()
                }
            } label: {
                HStack(spacing: 7) {
                    if liveStreaming && runningStep != nil {
                        ProgressView()
                            .controlSize(.mini)
                    } else if hasErrors {
                        Circle().fill(SoteriaTheme.vermilion).frame(width: 6, height: 6)
                    } else {
                        Image(systemName: "sparkle.magnifyingglass")
                            .font(.system(size: 11, weight: .medium))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                    }

                    Text(summaryTitle)
                        .font(.system(size: 12.5, weight: .medium))
                        .foregroundStyle(hasErrors ? SoteriaTheme.vermilion : SoteriaTheme.textSecondary)
                        .contentTransition(.numericText())
                        .lineLimit(1)
                        .soteriaShimmer(active: liveStreaming && runningStep != nil, period: 1.5)

                    if !isOpen, let latestNote = statusNotes.last {
                        Text("— \(latestNote)")
                            .font(.system(size: 12))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                            .lineLimit(1)
                            .truncationMode(.tail)
                    }

                    Spacer(minLength: 4)

                    Image(systemName: "chevron.right")
                        .font(.system(size: 9.5, weight: .semibold))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                        .rotationEffect(.degrees(isOpen ? 90 : 0))
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 6)
                .contentShape(Rectangle())
            }
            .buttonStyle(TactileButtonStyle(cornerRadius: 8, hoverFill: SoteriaTheme.hoverWash, pressedScale: 0.99))
            .accessibilityLabel(summaryTitle)
            .accessibilityHint("Toggles grouped exploration and tool steps")

            if isOpen {
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(stableStatusNotes) { item in
                        HStack(alignment: .firstTextBaseline, spacing: 7) {
                            Circle()
                                .fill(SoteriaTheme.teal.opacity(0.65))
                                .frame(width: 4.5, height: 4.5)
                                .padding(.leading, 2)
                            Text(item.text)
                                .font(.system(size: 12))
                                .foregroundStyle(SoteriaTheme.textSecondary)
                                .lineLimit(2)
                        }
                    }

                    ForEach(tools) { t in
                        HStack(spacing: 7) {
                            if t.completed {
                                Image(systemName: t.isError ? "xmark" : "checkmark")
                                    .font(.system(size: 9.5, weight: .semibold))
                                    .foregroundStyle(t.isError ? SoteriaTheme.vermilion : SoteriaTheme.success)
                                    .frame(width: 11)
                            } else {
                                ProgressView()
                                    .controlSize(.mini)
                                    .frame(width: 11)
                            }
                            Text(t.summary)
                                .font(.system(size: 12))
                                .foregroundStyle(t.completed ? SoteriaTheme.textSecondary : SoteriaTheme.textPrimary)
                                .lineLimit(1)
                                .truncationMode(.middle)
                                .soteriaShimmer(active: !t.completed, period: 1.45)
                        }
                    }
                }
                .padding(.horizontal, 10)
                .padding(.bottom, 7)
                .clipped()
                .transition(.opacity.combined(with: .move(edge: .top)))
            }
        }
        .background(
            SoteriaTheme.well.opacity(0.55),
            in: RoundedRectangle(cornerRadius: 14, style: .continuous)
        )
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
        )
    }
}

private struct MessageRow: View, Equatable {
    @State private var isHoveringRow = false
    let msg: ChatMessage
    let showHeader: Bool
    let showFooterActions: Bool
    let canRegenerate: Bool
    let isSpeakingThis: Bool
    let imageBackends: [ImageBackendItem]
    let activeImageBackendID: String?
    let onRefreshRuntime: () -> Void
    let onSwitchToSuggestedModel: (String) -> Void
    let onOpenModelPicker: () -> Void
    let onEditProvider: () -> Void
    let onRegenerate: () -> Void
    let onToggleSpeak: () -> Void
    let onOpenPreview: (FullscreenImagePreviewItem) -> Void
    let onRegenerateWithBackend: (ImageBackendItem) -> Void
    let onControlInteraction: (String, String, Any, Int) -> Void
    let onInsertIntoComposer: (String) -> Void

    static func == (lhs: MessageRow, rhs: MessageRow) -> Bool {
        lhs.msg == rhs.msg
            && lhs.showHeader == rhs.showHeader
            && lhs.showFooterActions == rhs.showFooterActions
            && lhs.canRegenerate == rhs.canRegenerate
            && lhs.isSpeakingThis == rhs.isSpeakingThis
            && lhs.imageBackends == rhs.imageBackends
            && lhs.activeImageBackendID == rhs.activeImageBackendID
    }

    var body: some View {
        if msg.role == "user" {
            HStack {
                Spacer(minLength: 80)
                VStack(alignment: .trailing, spacing: 6) {
                    if !msg.attachments.isEmpty {
                        SentAttachmentsStrip(attachments: msg.attachments)
                    }
                    if !msg.content.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                        Text(msg.content)
                            .font(.system(size: 14.5))
                            .lineSpacing(4)
                            .foregroundStyle(SoteriaTheme.textPrimary)
                            .padding(.horizontal, 16)
                            .padding(.vertical, 11)
                            .background(
                                SoteriaTheme.surface,
                                in: RoundedRectangle(cornerRadius: 20, style: .continuous)
                            )
                            .overlay(
                                RoundedRectangle(cornerRadius: 20, style: .continuous)
                                    .strokeBorder(SoteriaTheme.hairline, lineWidth: 1)
                            )
                            .frame(maxWidth: SoteriaTheme.readableProseWidth * 0.72, alignment: .trailing)
                            .textSelection(.enabled)
                    }
                }
            }
        } else {
            VStack(alignment: .leading, spacing: 7) {
                if showHeader {
                    HStack(spacing: 6) {
                        SoteriaLogoView(state: msg.errorBanner != nil ? .error : .idle)
                            .frame(width: 13, height: 13)
                        Text("Soteria")
                            .font(.system(size: 12.5, weight: .semibold))
                            .foregroundStyle(SoteriaTheme.textPrimary)
                    }
                }

                if !msg.timeline.isEmpty || !msg.statusNotes.isEmpty {
                    ResponseTimelineView(
                        entries: msg.timeline,
                        statusNotes: msg.statusNotes,
                        durationMs: msg.durationMs,
                        liveStreaming: false
                    )
                }

                let hasRuntimeStatusPill = msg.timeline.contains { entry in
                    if case .action(let step) = entry {
                        return step.name.caseInsensitiveCompare("RuntimeStatus") == .orderedSame
                    }
                    return false
                }
                if let inspection = msg.runtimeInspection, !hasRuntimeStatusPill {
                    CollapsedRuntimeInspectionPill(
                        snapshot: inspection,
                        onRefresh: onRefreshRuntime
                    )
                }

                let generatedImagePaths = GeneratedImageExtractor.extractPaths(
                    from: msg.content,
                    toolSteps: msg.toolSteps,
                    timeline: msg.timeline
                )

                if !msg.content.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || (msg.runtimeInspection == nil && !msg.visualBlocks.isEmpty) {
                    MarkdownTranscriptView(
                        markdown: msg.content,
                        visualBlocks: msg.runtimeInspection == nil ? msg.visualBlocks : [],
                        cacheKey: msg.id,
                        suppressedLocalImagePaths: Set(generatedImagePaths),
                        imageBackends: imageBackends,
                        activeImageBackendID: activeImageBackendID,
                        onOpenPreview: onOpenPreview,
                        onRegenerateWithBackend: onRegenerateWithBackend,
                        onControlInteraction: onControlInteraction,
                        onInsertIntoComposer: onInsertIntoComposer
                    )
                }

                if !generatedImagePaths.isEmpty {
                    ForEach(generatedImagePaths, id: \.self) { imgPath in
                        GeneratedImageInlineCard(
                            path: imgPath,
                            imageBackends: imageBackends,
                            activeImageBackendID: activeImageBackendID,
                            onOpenPreview: onOpenPreview,
                            onRegenerateWithBackend: onRegenerateWithBackend
                        )
                    }
                }

                if let export = msg.exportAttachment {
                    ExportReadyCard(attachment: export)
                }

                if let err = msg.errorBanner {
                    ProviderErrorCard(
                        rawError: err,
                        onSwitchToSuggestedModel: onSwitchToSuggestedModel,
                        onSwitchModel: onOpenModelPicker,
                        onEditProvider: onEditProvider
                    )
                }

                if showFooterActions && !msg.content.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    let showActions = isHoveringRow || isSpeakingThis
                    AssistantResponseActionBar(
                        content: msg.content,
                        canRegenerate: canRegenerate,
                        isSpeakingThis: isSpeakingThis,
                        onRegenerate: onRegenerate,
                        onToggleSpeak: onToggleSpeak
                    )
                    .padding(.top, 2)
                    .opacity(showActions ? 1.0 : 0.0)
                    .offset(y: showActions ? 0 : 2)
                    .allowsHitTesting(showActions)
                    .animation(SoteriaMotion.snappy, value: showActions)
                }
            }
            .contentShape(Rectangle())
            .onHover { isHoveringRow = $0 }
        }
    }
}

private struct CollapsedRuntimeInspectionPill: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let snapshot: RuntimeInspectionSnapshotModel
    let onRefresh: (() -> Void)?
    @State private var expanded: Bool = false

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Button {
                SoteriaHaptics.alignment()
                withAnimation(SoteriaMotion.resolve(SoteriaMotion.smooth, reduceMotion: reduceMotion)) {
                    expanded.toggle()
                }
            } label: {
                HStack(spacing: 6) {
                    Image(systemName: "checkmark.shield")
                        .font(.system(size: 11, weight: .regular))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                        .frame(width: 13, alignment: .center)
                    Text("RuntimeStatus (\(snapshot.readiness.capitalized))")
                        .font(.system(size: 12.5, weight: .regular))
                        .foregroundStyle(SoteriaTheme.textSecondary)
                        .lineLimit(1)
                    Image(systemName: "chevron.right")
                        .font(.system(size: 9, weight: .semibold))
                        .foregroundStyle(SoteriaTheme.textTertiary.opacity(0.85))
                        .rotationEffect(.degrees(expanded ? 90 : 0))
                    Spacer(minLength: 4)
                }
                .padding(.vertical, 2)
                .contentShape(Rectangle())
            }
            .buttonStyle(TactileButtonStyle(cornerRadius: 6, hoverFill: SoteriaTheme.hoverWash, pressedScale: 0.99))

            if expanded {
                RuntimeStatusView(snapshot: snapshot, onRefresh: onRefresh)
                    .clipped()
                    .transition(.opacity.combined(with: .move(edge: .top)))
            }
        }
    }
}

private struct AssistantResponseActionBar: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let content: String
    let canRegenerate: Bool
    let isSpeakingThis: Bool
    let onRegenerate: () -> Void
    let onToggleSpeak: () -> Void

    @State private var copied: Bool = false
    @State private var copyResetTask: Task<Void, Never>?

    var body: some View {
        HStack(spacing: 4) {
            // Copy response (morphs to checkmark with haptic tick for 1.5s)
            Button {
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(content, forType: .string)
                SoteriaHaptics.alignment()
                withAnimation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion)) {
                    copied = true
                }
                copyResetTask?.cancel()
                copyResetTask = Task { @MainActor in
                    try? await Task.sleep(for: .milliseconds(1500))
                    guard !Task.isCancelled else { return }
                    withAnimation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion)) {
                        copied = false
                    }
                }
            } label: {
                Image(systemName: copied ? "checkmark" : "doc.on.doc")
                    .font(.system(size: 12, weight: copied ? .semibold : .regular))
                    .foregroundStyle(copied ? SoteriaTheme.accent : SoteriaTheme.textTertiary)
                    .contentTransition(.symbolEffect(.replace))
                    .frame(width: 26, height: 26)
            }
            .buttonStyle(TactileButtonStyle(cornerRadius: 6))
            .help(copied ? "Copied" : "Copy response")

            // Regenerate response
            Button {
                SoteriaHaptics.alignment()
                onRegenerate()
            } label: {
                Image(systemName: "arrow.clockwise")
                    .font(.system(size: 12, weight: .regular))
                    .foregroundStyle(SoteriaTheme.textTertiary)
                    .frame(width: 26, height: 26)
            }
            .buttonStyle(TactileButtonStyle(cornerRadius: 6))
            .disabled(!canRegenerate)
            .help("Regenerate response")

            // Read aloud / dictate response
            Button {
                SoteriaHaptics.alignment()
                onToggleSpeak()
            } label: {
                Image(systemName: isSpeakingThis ? "stop.circle" : "speaker.wave.2")
                    .font(.system(size: 12, weight: .regular))
                    .foregroundStyle(isSpeakingThis ? SoteriaTheme.accent : SoteriaTheme.textTertiary)
                    .contentTransition(.symbolEffect(.replace))
                    .frame(width: 26, height: 26)
            }
            .buttonStyle(TactileButtonStyle(cornerRadius: 6, isActive: isSpeakingThis, activeFill: SoteriaTheme.selectedWash))
            .help(isSpeakingThis ? "Stop reading aloud" : "Read response aloud")
        }
        .onDisappear {
            copyResetTask?.cancel()
        }
    }
}

private struct StreamingTurnView: View {
    @EnvironmentObject var state: AppState
    let text: String
    let timeline: [TimelineEntry]
    let visualBlocks: [VisualBlock]
    let runtimeInspection: RuntimeInspectionSnapshotModel?
    var onInsertIntoComposer: ((String) -> Void)? = nil

    private var activeLogoState: LogoState {
        if state.lastErrorMessage != nil { return .error }
        let hasRunningTool = timeline.contains { entry in
            if case .action(let step) = entry { return !step.completed }
            return false
        }
        if hasRunningTool || state.isWingmanStreaming {
            return .acting
        }
        return .thinking
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 7) {
            HStack(spacing: 6) {
                SoteriaLogoView(state: activeLogoState)
                    .frame(width: 14, height: 14)
                Text("Soteria")
                    .font(.system(size: 12.5, weight: .semibold))
                    .foregroundStyle(SoteriaTheme.textPrimary)
            }

            if !timeline.isEmpty {
                ResponseTimelineView(
                    entries: timeline,
                    statusNotes: [],
                    durationMs: nil,
                    liveStreaming: true
                )
            }

            let hasRuntimeStatusPill = timeline.contains { entry in
                if case .action(let step) = entry {
                    return step.name.caseInsensitiveCompare("RuntimeStatus") == .orderedSame
                }
                return false
            }
            if let runtimeInspection, !hasRuntimeStatusPill {
                CollapsedRuntimeInspectionPill(snapshot: runtimeInspection, onRefresh: nil)
            }

            let isGeneratingImage = GeneratedImageExtractor.hasActiveImageGeneration(in: timeline)
            let liveGeneratedPaths = GeneratedImageExtractor.extractPaths(
                from: text,
                toolSteps: [],
                timeline: timeline
            )

            if text.isEmpty && visualBlocks.isEmpty && runtimeInspection == nil && timeline.isEmpty {
                HStack(spacing: 6) {
                    ProgressView().controlSize(.small)
                    Text("Thinking...")
                        .font(.system(size: 13))
                        .foregroundStyle(SoteriaTheme.textSecondary)
                        .soteriaShimmer(active: true, period: 1.55)
                }
            } else {
                if !text.isEmpty || !visualBlocks.isEmpty {
                    MarkdownTranscriptView(
                        markdown: text,
                        visualBlocks: runtimeInspection == nil ? visualBlocks : [],
                        suppressedLocalImagePaths: Set(liveGeneratedPaths),
                        imageBackends: state.imageGenConfig.backends,
                        activeImageBackendID: state.imageGenConfig.activeBackendID,
                        onOpenPreview: { item in
                            state.fullscreenPreviewImage = item
                        },
                        onRegenerateWithBackend: { backend in
                            Task {
                                await state.setActiveImageBackend(id: backend.id)
                                state.draftPrompt = "Regenerate that last image using the \"\(backend.name)\" image backend."
                                state.submitChatDraftFromUI()
                            }
                        },
                        onControlInteraction: { blockID, action, value, rev in
                            Task {
                                await state.handleVisualInteraction(blockID: blockID, action: action, value: value, blockRevision: rev)
                            }
                        },
                        onInsertIntoComposer: onInsertIntoComposer
                    )
                }
                if !liveGeneratedPaths.isEmpty {
                    ForEach(liveGeneratedPaths, id: \.self) { imgPath in
                        GeneratedImageInlineCard(
                            path: imgPath,
                            imageBackends: state.imageGenConfig.backends,
                            activeImageBackendID: state.imageGenConfig.activeBackendID,
                            onOpenPreview: { item in
                                state.fullscreenPreviewImage = item
                            },
                            onRegenerateWithBackend: { backend in
                                Task {
                                    await state.setActiveImageBackend(id: backend.id)
                                    state.draftPrompt = "Regenerate that last image using the \"\(backend.name)\" image backend."
                                    state.submitChatDraftFromUI()
                                }
                            }
                        )
                    }
                }
                if isGeneratingImage {
                    ImageGeneratingPlaceholderCard(
                        label: "Creating your image…",
                        aspectRatio: GeneratedImageExtractor.activeImageAspectRatio(in: timeline)
                    )
                }
            }
        }
        .frame(maxWidth: SoteriaTheme.wideVisualWidth, alignment: .leading)
    }
}

enum GeneratedImageExtractor {
    static let defaultAspectRatio: CGFloat = 4.0 / 3.0
    static let minAspectRatio: CGFloat = 9.0 / 16.0
    static let maxAspectRatio: CGFloat = 21.0 / 9.0

    /// Returns true when the live turn timeline has an in-flight `generate_image` tool call.
    static func hasActiveImageGeneration(in timeline: [TimelineEntry]) -> Bool {
        timeline.contains { entry in
            if case .action(let step) = entry {
                return step.name == "generate_image" && !step.completed
            }
            return false
        }
    }

    /// Parses a clamped `CGFloat` aspect ratio (`width / height`) from an active `generate_image`
    /// tool call's `ratio` or `size` arguments (e.g. `"16:9"`, `"9:16"`, `"1024x576"`).
    static func activeImageAspectRatio(in timeline: [TimelineEntry]) -> CGFloat {
        guard let step = timeline.reversed().compactMap({ entry -> ToolActivity? in
            if case .action(let s) = entry, s.name == "generate_image", !s.completed {
                return s
            }
            return nil
        }).first else {
            return defaultAspectRatio
        }
        return parseAspectRatio(from: step.detailOutput ?? step.summary)
    }

    static func parseAspectRatio(from raw: String?) -> CGFloat {
        guard let raw = raw?.trimmingCharacters(in: .whitespacesAndNewlines), !raw.isEmpty else {
            return defaultAspectRatio
        }
        let clamp: (CGFloat) -> CGFloat = { min(max($0, minAspectRatio), maxAspectRatio) }

        if let data = raw.data(using: .utf8),
           let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any] {
            if let ratioStr = obj["ratio"] as? String, let parsed = parseRatioString(ratioStr) {
                return clamp(parsed)
            }
            if let sizeStr = obj["size"] as? String, let parsed = parseDimensionsString(sizeStr) {
                return clamp(parsed)
            }
        }
        if let parsed = parseRatioString(raw) {
            return clamp(parsed)
        }
        if let parsed = parseDimensionsString(raw) {
            return clamp(parsed)
        }
        return defaultAspectRatio
    }

    private static func parseRatioString(_ text: String) -> CGFloat? {
        guard let regex = try? NSRegularExpression(pattern: #"\b(\d+(?:\.\d+)?)\s*:\s*(\d+(?:\.\d+)?)\b"#) else {
            return nil
        }
        let nsRange = NSRange(text.startIndex..., in: text)
        guard let match = regex.firstMatch(in: text, range: nsRange),
              let rW = Range(match.range(at: 1), in: text),
              let rH = Range(match.range(at: 2), in: text),
              let w = Double(text[rW]),
              let h = Double(text[rH]),
              w > 0, h > 0 else {
            return nil
        }
        return CGFloat(w / h)
    }

    private static func parseDimensionsString(_ text: String) -> CGFloat? {
        guard let regex = try? NSRegularExpression(pattern: #"\b(\d{2,5})\s*[xX×]\s*(\d{2,5})\b"#) else {
            return nil
        }
        let nsRange = NSRange(text.startIndex..., in: text)
        guard let match = regex.firstMatch(in: text, range: nsRange),
              let rW = Range(match.range(at: 1), in: text),
              let rH = Range(match.range(at: 2), in: text),
              let w = Double(text[rW]),
              let h = Double(text[rH]),
              w > 0, h > 0 else {
            return nil
        }
        return CGFloat(w / h)
    }

    /// Detects PNG paths under `~/.soteria/generated/` from markdown image links, inline text,
    /// or `generate_image` tool outputs/summaries.
    static func extractPaths(
        from text: String,
        toolSteps: [ToolActivity] = [],
        timeline: [TimelineEntry] = []
    ) -> [String] {
        var sources: [String] = [text]
        for step in toolSteps {
            sources.append(step.summary)
            if let detail = step.detailOutput {
                sources.append(detail)
            }
        }
        for entry in timeline {
            if case .action(let step) = entry {
                sources.append(step.summary)
                if let detail = step.detailOutput {
                    sources.append(detail)
                }
            }
        }

        let pattern = #"(?:file://)?((?:~|/[^\s)\]"'<>]+?)/\.soteria/generated/[A-Za-z0-9_.-]+\.png)"#
        guard let regex = try? NSRegularExpression(pattern: pattern) else { return [] }

        var seen = Set<String>()
        var results: [String] = []
        for source in sources where source.contains(".soteria/generated/") {
            let nsRange = NSRange(source.startIndex..., in: source)
            for match in regex.matches(in: source, range: nsRange) {
                guard let r = Range(match.range(at: 1), in: source) else { continue }
                let raw = String(source[r])
                let expanded = (raw as NSString).expandingTildeInPath
                if seen.insert(expanded).inserted {
                    results.append(expanded)
                }
            }
        }
        return results
    }
}

private struct ExportReadyCard: View {
    @EnvironmentObject var state: AppState
    let attachment: ExportAttachment
    @State private var copied = false
    @State private var showPreview = false

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 10) {
                Image(systemName: "doc.text")
                    .font(.system(size: 14, weight: .medium))
                    .foregroundStyle(SoteriaTheme.teal)
                VStack(alignment: .leading, spacing: 1) {
                    Text(attachment.filename)
                        .font(.system(size: 12.5, weight: .semibold, design: .monospaced))
                        .foregroundStyle(SoteriaTheme.textPrimary)
                    Text("\(attachment.content.count.formatted()) characters · .\(attachment.format)")
                        .font(.system(size: 11))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                }
                Spacer()
                Button {
                    showPreview.toggle()
                } label: {
                    Text(showPreview ? "Hide" : "Preview")
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(SoteriaTheme.textSecondary)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 5)
                        .background(SoteriaTheme.well, in: Capsule())
                }
                .buttonStyle(.plain)

                Button {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(attachment.content, forType: .string)
                    copied = true
                    DispatchQueue.main.asyncAfter(deadline: .now() + 1.5) { copied = false }
                } label: {
                    Text(copied ? "Copied" : "Copy")
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(SoteriaTheme.textSecondary)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 5)
                        .background(SoteriaTheme.well, in: Capsule())
                }
                .buttonStyle(.plain)

                Button {
                    state.saveExportToFile(attachment)
                } label: {
                    Text("Save to file...")
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(SoteriaTheme.invertedInk)
                        .padding(.horizontal, 11)
                        .padding(.vertical, 5)
                        .background(SoteriaTheme.sendButton, in: Capsule())
                }
                .buttonStyle(.plain)
            }

            if showPreview {
                ScrollView(.vertical, showsIndicators: true) {
                    Text(String(attachment.content.prefix(4000)))
                        .font(.system(size: 11.5, design: .monospaced))
                        .foregroundStyle(SoteriaTheme.textSecondary)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .textSelection(.enabled)
                }
                .frame(maxHeight: 200)
                .padding(10)
                .background(SoteriaTheme.well, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
            }
        }
        .padding(12)
        .background(SoteriaTheme.floating, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
        )
    }
}

private struct ComposerDock: View {
    @EnvironmentObject var state: AppState
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.colorSchemeContrast) private var colorSchemeContrast
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    var composerFocused: FocusState<Bool>.Binding
    @State private var selectedSlashIndex: Int = 0
    @State private var hoveringComputer: Bool = false
    @State private var hoveringProject: Bool = false
    @State private var hoveringPermission: Bool = false
    @State private var isComposerDropTargeted: Bool = false
    @StateObject private var hitTracker = ComposerPopoverHitTracker()

    private var matchingSlashCommands: [SlashCommandItem] {
        AppState.filterSlashCommands(state.slashCommands, for: state.draftPrompt)
    }

    private var activeProjectDisplayName: String? {
        guard let ws = state.activeSession?.workspaceRoot,
              !ws.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        else { return nil }
        return AppState.displayFolderName(root: ws, fallback: URL(fileURLWithPath: ws).lastPathComponent)
    }

    private var permissionLabelColor: Color {
        switch state.permissionMode {
        case .fullAccess: return SoteriaTheme.danger
        case .ask: return SoteriaTheme.warning
        case .allowBasic: return SoteriaTheme.textSecondary
        case .readOnly: return SoteriaTheme.textTertiary
        }
    }

    private var permissionPillBackground: Color {
        switch state.permissionMode {
        case .fullAccess: return SoteriaTheme.dangerSoft
        case .ask: return SoteriaTheme.warningSoft
        case .allowBasic: return SoteriaTheme.surfaceHover
        case .readOnly: return Color.clear
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if let approval = state.pendingApproval {
                InlineApprovalDock(prompt: approval)
                    .transition(.move(edge: .bottom).combined(with: .opacity))
            }

            if let recovery = state.activePermissionRecovery {
                PermissionRecoveryBanner(
                    target: recovery,
                    onOpenSettings: {
                        SoteriaHaptics.alignment()
                        state.privacy.openPrivacyPane(forTarget: recovery.paneTarget)
                    },
                    onDismiss: {
                        withAnimation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion)) {
                            state.dismissPermissionRecovery()
                        }
                    }
                )
                .transition(.move(edge: .bottom).combined(with: .opacity))
            }

            if let visionBanner = state.composerSendGuard.visionBlockedBanner {
                ComposerVisionGuardBanner(
                    message: visionBanner,
                    onRemoveImages: {
                        withAnimation(.spring(response: 0.22, dampingFraction: 0.85)) {
                            state.removeAllImageAttachments()
                        }
                    },
                    onSwitchModel: {
                        withAnimation(SoteriaTheme.motionPill) {
                            state.toggleComposerPopover(.modelEffort)
                        }
                    }
                )
                .transition(.move(edge: .bottom).combined(with: .opacity))
            }

            if let notice = state.attachmentNotice {
                AttachmentNoticePill(message: notice) {
                    state.attachmentNotice = nil
                }
                .transition(.opacity)
            }

            if !matchingSlashCommands.isEmpty {
                SlashCommandAutocompleteCard(
                    commands: matchingSlashCommands,
                    selectedIndex: min(selectedSlashIndex, max(0, matchingSlashCommands.count - 1))
                ) { cmd in
                    if cmd.arguments.isEmpty {
                        Task { await state.executeSlashCommand(cmd.slash) }
                    } else {
                        state.draftPrompt = "\(cmd.slash) "
                        composerFocused.wrappedValue = true
                    }
                }
            }

            if !state.visibleQueuedPrompts.isEmpty {
                PendingQueueBar(
                    items: state.visibleQueuedPrompts,
                    onEdit: { id in
                        state.moveQueuedPromptToComposer(id: id)
                        composerFocused.wrappedValue = true
                    },
                    onRemove: { id in
                        state.removeQueuedPrompt(id: id)
                    }
                )
                .transition(.move(edge: .bottom).combined(with: .opacity))
            }

            // Single tight 2-row floating composer capsule (~20pt radius, hairline border, subtle elevation)
            let hasContextStrip = state.selectedTargetApp != nil
                || activeProjectDisplayName != nil
                || !state.pendingAttachments.isEmpty
            let isFocused = composerFocused.wrappedValue
            VStack(alignment: .leading, spacing: 6) {
                // Optional chip strip: ONLY rendered when files/images/target app (or attached project) are actually present
                if hasContextStrip {
                    VStack(alignment: .leading, spacing: 5) {
                        if state.selectedTargetApp != nil || activeProjectDisplayName != nil {
                            HStack(spacing: 6) {
                                if let app = state.selectedTargetApp {
                                    HStack(spacing: 5) {
                                        Image(systemName: "macwindow")
                                            .font(.system(size: 10, weight: .medium))
                                        Text(app.name)
                                            .font(.system(size: 11.5, weight: .medium))
                                            .lineLimit(1)
                                        Button {
                                            SoteriaHaptics.alignment()
                                            withAnimation(SoteriaMotion.resolve(SoteriaMotion.smooth, reduceMotion: reduceMotion)) {
                                                state.selectedTargetApp = nil
                                            }
                                        } label: {
                                            Image(systemName: "xmark")
                                                .font(.system(size: 8.5, weight: .bold))
                                        }
                                        .buttonStyle(TactileButtonStyle(cornerRadius: 6, hoverFill: nil, pressedScale: 0.90))
                                    }
                                    .foregroundStyle(SoteriaTheme.accent)
                                    .padding(.horizontal, 9)
                                    .padding(.vertical, 3.5)
                                    .background(SoteriaTheme.accentSoft, in: Capsule())
                                    .transition(.scale(scale: 0.90).combined(with: .opacity))
                                }

                                if let proj = activeProjectDisplayName {
                                    HStack(spacing: 5) {
                                        Image(systemName: "folder")
                                            .font(.system(size: 10, weight: .medium))
                                        Text(proj)
                                            .font(.system(size: 11.5, weight: .medium))
                                            .lineLimit(1)
                                    }
                                    .foregroundStyle(SoteriaTheme.textSecondary)
                                    .padding(.horizontal, 9)
                                    .padding(.vertical, 3.5)
                                    .background(SoteriaTheme.surfaceHover, in: Capsule())
                                    .transition(.scale(scale: 0.90).combined(with: .opacity))
                                }

                                Spacer(minLength: 4)
                            }
                        }

                        if !state.pendingAttachments.isEmpty {
                            ComposerAttachmentStrip()
                                .environmentObject(state)
                                .transition(.opacity.combined(with: .scale(scale: 0.96, anchor: .topLeading)))
                        }
                    }
                    .transition(.opacity.combined(with: .move(edge: .top)))
                }

                // Borderless growing TextEditor (1–8 lines)
                let draftLineCount = min(max(state.draftPrompt.components(separatedBy: "\n").count, 1), 8)
                ZStack(alignment: .topLeading) {
                    if state.draftPrompt.isEmpty {
                        Text("Ask anything, or type / for commands...")
                            .font(.system(size: 14))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                            .padding(.top, 2)
                            .padding(.leading, 8)
                            .allowsHitTesting(false)
                    }

                    TextEditor(text: $state.draftPrompt)
                        .font(.system(size: 14))
                        .foregroundStyle(SoteriaTheme.textPrimary)
                        .scrollContentBackground(.hidden)
                        .padding(.leading, 3)
                        .frame(minHeight: 22, maxHeight: CGFloat(draftLineCount) * 21 + 6)
                        .focused(composerFocused)
                        .onChange(of: state.draftPrompt) { _, _ in
                            selectedSlashIndex = 0
                            state.notifyUserEditedChatDraft()
                        }
                        .onKeyPress(.upArrow) {
                            guard !matchingSlashCommands.isEmpty else { return .ignored }
                            selectedSlashIndex = max(0, selectedSlashIndex - 1)
                            return .handled
                        }
                        .onKeyPress(.downArrow) {
                            guard !matchingSlashCommands.isEmpty else { return .ignored }
                            selectedSlashIndex = min(matchingSlashCommands.count - 1, selectedSlashIndex + 1)
                            return .handled
                        }
                        .onKeyPress(.tab) {
                            guard !matchingSlashCommands.isEmpty else { return .ignored }
                            let idx = min(selectedSlashIndex, matchingSlashCommands.count - 1)
                            let cmd = matchingSlashCommands[idx]
                            state.draftPrompt = cmd.arguments.isEmpty ? cmd.slash : "\(cmd.slash) "
                            return .handled
                        }
                        .onKeyPress(.escape) {
                            if state.activeComposerPopover != nil {
                                withAnimation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion)) {
                                    state.dismissComposerPopovers()
                                }
                                return .handled
                            }
                            if !matchingSlashCommands.isEmpty {
                                state.draftPrompt = ""
                                return .handled
                            }
                            if state.pendingApproval != nil {
                                Task { await state.respondToApproval(choice: "deny") }
                                return .handled
                            }
                            return .ignored
                        }
                        .onKeyPress(.return) {
                            let mods = NSEvent.modifierFlags
                            if state.pendingApproval != nil && state.draftPrompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                                Task { await state.respondToApproval(choice: "allow_once") }
                                return .handled
                            }
                            if !matchingSlashCommands.isEmpty && !state.draftPrompt.contains(" ") {
                                let idx = min(selectedSlashIndex, matchingSlashCommands.count - 1)
                                let cmd = matchingSlashCommands[idx]
                                if cmd.slash == state.draftPrompt.trimmingCharacters(in: .whitespaces) || cmd.arguments.isEmpty {
                                    Task { await state.executeSlashCommand(cmd.slash) }
                                    return .handled
                                }
                                state.draftPrompt = "\(cmd.slash) "
                                return .handled
                            }
                            if state.sendOnCommandEnter {
                                if mods.contains(.command) {
                                    state.submitChatDraftFromUI()
                                    return .handled
                                }
                                return .ignored
                            } else if mods.contains(.shift) {
                                return .ignored
                            } else {
                                state.submitChatDraftFromUI()
                                return .handled
                            }
                        }
                }
                .animation(SoteriaMotion.resolve(SoteriaMotion.smooth, reduceMotion: reduceMotion), value: draftLineCount)

                    // Bottom toolbar: Left [+ Add, Approval Policy] | Right [Model Effort, Mic, Send]
                    HStack(spacing: 8) {
                        HStack(spacing: 6) {
                            Button {
                                SoteriaHaptics.alignment()
                                withAnimation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion)) {
                                    state.toggleComposerPopover(.addMenu)
                                }
                            } label: {
                                Image(systemName: "plus")
                                    .font(.system(size: 14, weight: .medium))
                                    .foregroundStyle(SoteriaTheme.textPrimary)
                                    .frame(width: 28, height: 28)
                                    .rotationEffect(.degrees(state.activeComposerPopover == .addMenu ? 45 : 0))
                            }
                            .buttonStyle(
                                TactileButtonStyle(
                                    cornerRadius: 14,
                                    isActive: state.activeComposerPopover == .addMenu,
                                    activeFill: SoteriaTheme.selectedWash
                                )
                            )
                            .background(ComposerHitProbeView(key: "trigger-addMenu", tracker: hitTracker))
                            .help("Add files, folders, or actions")

                            // Hidden ⌘U shortcut for attaching files & folders directly
                            Button("") {
                                state.dismissComposerPopovers()
                                state.attachFilesOrFoldersToDraft()
                            }
                            .keyboardShortcut("u", modifiers: [.command])
                            .frame(width: 0, height: 0)
                            .opacity(0)
                            .accessibilityHidden(true)

                            Button {
                                SoteriaHaptics.levelChange()
                                withAnimation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion)) {
                                    state.toggleComposerPopover(.approvalPolicy)
                                }
                            } label: {
                                HStack(spacing: 4.5) {
                                    Image(systemName: state.permissionMode == .fullAccess ? "shield.fill" : "shield")
                                        .font(.system(size: 11, weight: .medium))
                                        .foregroundStyle(
                                            state.permissionMode == .fullAccess
                                                ? SoteriaTheme.danger.opacity(0.84)
                                                : (state.permissionMode == .ask
                                                    ? SoteriaTheme.warning.opacity(0.90)
                                                    : SoteriaTheme.textSecondary)
                                        )
                                    Text(state.permissionMode.shortLabel)
                                        .font(.system(size: 11.5, weight: .medium))
                                        .foregroundStyle(hoveringPermission ? SoteriaTheme.textPrimary : SoteriaTheme.textSecondary)
                                        .lineLimit(1)
                                }
                                .padding(.horizontal, 8)
                                .padding(.vertical, 4.5)
                                .transaction { $0.animation = nil }
                            }
                            .buttonStyle(
                                TactileButtonStyle(
                                    cornerRadius: 12,
                                    isActive: state.activeComposerPopover == .approvalPolicy,
                                    activeFill: SoteriaTheme.selectedWash
                                )
                            )
                            .background(ComposerHitProbeView(key: "trigger-approvalPolicy", tracker: hitTracker))
                            .onHover { hoveringPermission = $0 }
                            .help("\(state.permissionMode.title): \(state.permissionMode.subtitle)")
                        }

                        Spacer(minLength: 10)

                        // RIGHT CLUSTER: Quiet inline bold Model + muted Effort, Mic, Send/Queue/Stop
                        HStack(spacing: 7) {
                            Button {
                                SoteriaHaptics.levelChange()
                                withAnimation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion)) {
                                    state.toggleComposerPopover(.modelEffort)
                                }
                            } label: {
                                HStack(spacing: 5) {
                                    Text(state.activeModelLabel)
                                        .font(.system(size: 12, weight: .semibold))
                                        .foregroundStyle(SoteriaTheme.textPrimary)
                                        .lineLimit(1)

                                    if !state.activeSupportedEfforts.isEmpty {
                                        Text(AppState.formatEffortLabel(state.activeEffort))
                                            .font(.system(size: 12, weight: .regular))
                                            .foregroundStyle(SoteriaTheme.textTertiary)
                                            .lineLimit(1)
                                    }
                                }
                                .padding(.horizontal, 8)
                                .padding(.vertical, 4.5)
                            }
                            .buttonStyle(
                                TactileButtonStyle(
                                    cornerRadius: 12,
                                    isActive: state.activeComposerPopover == .modelEffort,
                                    activeFill: SoteriaTheme.selectedWash
                                )
                            )
                            .background(ComposerHitProbeView(key: "trigger-modelEffort", tracker: hitTracker))
                            .help("Switch model and reasoning effort (/model)")

                            Button {
                                SoteriaHaptics.alignment()
                                state.toggleVoiceDictation()
                            } label: {
                                Image(systemName: state.isDictating ? "waveform" : "mic")
                                    .font(.system(size: 13, weight: state.isDictating ? .semibold : .regular))
                                    .foregroundStyle(state.isDictating ? SoteriaTheme.danger : SoteriaTheme.textSecondary)
                                    .symbolEffect(.variableColor, isActive: state.isDictating)
                                    .contentTransition(.symbolEffect(.replace))
                                    .frame(width: 28, height: 28)
                            }
                            .buttonStyle(
                                TactileButtonStyle(
                                    cornerRadius: 14,
                                    isActive: state.isDictating,
                                    activeFill: SoteriaTheme.dangerSoft
                                )
                            )
                            .help(state.isDictating ? "Stop voice input" : "Voice input")

                            let canSend = state.composerSendGuard.canSend
                            if state.isStreaming && canSend {
                                Button {
                                    SoteriaHaptics.alignment()
                                    state.dismissComposerPopovers()
                                    state.submitChatDraftFromUI()
                                } label: {
                                    HStack(spacing: 4) {
                                        Image(systemName: "arrow.up")
                                            .font(.system(size: 11, weight: .semibold))
                                        Text("Queue")
                                            .font(.system(size: 11.5, weight: .medium))
                                    }
                                    .foregroundStyle(SoteriaTheme.onAccent)
                                    .padding(.horizontal, 10)
                                    .frame(height: 28)
                                    .background(SoteriaTheme.accent, in: Capsule())
                                }
                                .buttonStyle(TactileButtonStyle(cornerRadius: 14, hoverFill: nil))
                                .help(state.sendOnCommandEnter ? "Queue follow-up (⌘↩)" : "Queue follow-up (↩)")
                                .transition(.scale(scale: 0.90).combined(with: .opacity))
                            }

                            Button {
                                SoteriaHaptics.alignment()
                                state.dismissComposerPopovers()
                                if state.isStreaming {
                                    Task { await state.cancelActiveTurn() }
                                } else {
                                    state.submitChatDraftFromUI()
                                }
                            } label: {
                                Image(systemName: state.isStreaming ? "stop.fill" : "arrow.up")
                                    .font(.system(size: state.isStreaming ? 10.5 : 12, weight: .semibold))
                                    .foregroundStyle(
                                        (state.isStreaming || canSend) ? SoteriaTheme.onAccent : SoteriaTheme.textTertiary
                                    )
                                    .contentTransition(.symbolEffect(.replace))
                                    .frame(width: 28, height: 28)
                                    .background(
                                        state.isStreaming
                                            ? SoteriaTheme.danger
                                            : (canSend ? SoteriaTheme.accent : SoteriaTheme.surfaceHover),
                                        in: Circle()
                                    )
                                    .overlay {
                                        if !state.isStreaming && !canSend {
                                            Circle()
                                                .strokeBorder(
                                                    SoteriaTheme.hairlineColor(contrast: colorSchemeContrast, strong: colorScheme == .light),
                                                    lineWidth: 1
                                                )
                                        }
                                    }
                            }
                            .buttonStyle(TactileButtonStyle(cornerRadius: 14, hoverFill: nil, pressedScale: 0.92))
                            .disabled(!state.isStreaming && !canSend)
                            .animation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion), value: state.isStreaming)
                            .animation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion), value: canSend)
                            .help(state.isStreaming ? "Stop (⌘.)" : (state.sendOnCommandEnter ? "Send (⌘↩)" : "Send (↩)"))
                        }
                    }
                }
                .padding(.horizontal, 14)
                .padding(.top, 10)
                .padding(.bottom, 8)
                .frame(minHeight: 72, alignment: .top)
                .background(SoteriaTheme.composerBg)
                .background(
                    ComposerPasteMonitor(
                        isFocused: isFocused,
                        onInterceptPaste: { state.ingestClipboardPaste(.general) }
                    )
                )
                .overlay(
                    RoundedRectangle(cornerRadius: 24, style: .continuous)
                        .strokeBorder(
                            isComposerDropTargeted
                                ? SoteriaTheme.accent.opacity(0.85)
                                : (isFocused
                                    ? SoteriaTheme.accent.opacity(0.50)
                                    : SoteriaTheme.hairlineColor(contrast: colorSchemeContrast, strong: colorScheme == .light)),
                            lineWidth: (isComposerDropTargeted || isFocused) ? 1.25 : 1
                        )
                        .animation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion), value: isFocused)
                        .animation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion), value: isComposerDropTargeted)
                )
                .softSquircleElevation(
                    radius: 24,
                    shadowRadius: colorScheme == .dark ? 18 : 10,
                    yOffset: colorScheme == .dark ? 5 : 2
                )
                .background {
                    RoundedRectangle(cornerRadius: 26, style: .continuous)
                        .fill(Color.clear)
                        .shadow(
                            color: SoteriaTheme.accent.opacity((isFocused && !isComposerDropTargeted) ? 0.16 : 0.0),
                            radius: 10,
                            x: 0,
                            y: 0
                        )
                        .animation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion), value: isFocused)
                        .allowsHitTesting(false)
                }
                .animation(SoteriaMotion.resolve(SoteriaMotion.smooth, reduceMotion: reduceMotion), value: hasContextStrip)
                .animation(SoteriaMotion.resolve(SoteriaMotion.smooth, reduceMotion: reduceMotion), value: state.selectedTargetApp?.id)
                .animation(SoteriaMotion.resolve(SoteriaMotion.smooth, reduceMotion: reduceMotion), value: state.pendingAttachments.count)
                .onDrop(of: AttachmentDropHandler.supportedTypes, isTargeted: $isComposerDropTargeted) { providers in
                    AttachmentDropHandler.handleDrop(providers: providers, into: state)
                }
                .zIndex(10)
            .overlay(alignment: .top) {
                // Single unified popover layer at zIndex 50 so the recessed top shelf NEVER overlaps the main card
                Color.clear
                    .frame(height: 0)
                    .overlay(alignment: .bottomLeading) {
                        if state.activeComposerPopover == .computerTarget {
                            ComposerComputerTargetCard()
                                .environmentObject(state)
                                .background(ComposerHitProbeView(key: "popover", tracker: hitTracker))
                                .padding(.leading, 18)
                                .padding(.bottom, 6)
                                .transition(.opacity.combined(with: .scale(scale: 0.96, anchor: .bottomLeading)))
                        } else if state.activeComposerPopover == .projectPicker {
                            ComposerProjectPickerCard()
                                .environmentObject(state)
                                .background(ComposerHitProbeView(key: "popover", tracker: hitTracker))
                                .padding(.leading, 126)
                                .padding(.bottom, 6)
                                .transition(.opacity.combined(with: .scale(scale: 0.96, anchor: .bottomLeading)))
                        } else if state.activeComposerPopover == .addMenu {
                            ComposerAddMenuCard()
                                .environmentObject(state)
                                .background(ComposerHitProbeView(key: "popover", tracker: hitTracker))
                                .padding(.bottom, -14)
                                .transition(.opacity.combined(with: .scale(scale: 0.96, anchor: .bottomLeading)))
                        } else if state.activeComposerPopover == .approvalPolicy {
                            ComposerApprovalPolicyCard()
                                .environmentObject(state)
                                .background(ComposerHitProbeView(key: "popover", tracker: hitTracker))
                                .padding(.leading, 36)
                                .padding(.bottom, -14)
                                .transition(.opacity.combined(with: .scale(scale: 0.96, anchor: .bottomLeading)))
                        }
                    }
                    .overlay(alignment: .bottomTrailing) {
                        if state.activeComposerPopover == .modelEffort {
                            ModelPickerPopover()
                                .environmentObject(state)
                                .background(ComposerHitProbeView(key: "popover", tracker: hitTracker))
                                .padding(.trailing, 54)
                                .padding(.bottom, -14)
                                .transition(.opacity.combined(with: .scale(scale: 0.96, anchor: .bottomTrailing)))
                        }
                    }
                    .zIndex(50)
            }
            .background(
                ComposerOutsideClickMonitor(
                    activePopover: state.activeComposerPopover,
                    tracker: hitTracker
                ) {
                    withAnimation(SoteriaTheme.motionTactile) {
                        state.dismissComposerPopovers()
                    }
                }
            )
        }
        .animation(.spring(response: 0.26, dampingFraction: 0.82), value: state.activeComposerPopover)
        .animation(.spring(response: 0.28, dampingFraction: 0.78), value: state.activeSupportedEfforts)
        .animation(SoteriaTheme.motion(SoteriaTheme.motionPill, reduceMotion: reduceMotion), value: state.pendingApproval?.id)
    }
}

// MARK: - Window-Wide Click-Outside Monitor for Composer Floating Cards

@MainActor
final class ComposerPopoverHitTracker: ObservableObject {
    private var views: [String: [WeakViewBox]] = [:]

    private struct WeakViewBox {
        weak var view: NSView?
    }

    func register(_ view: NSView, for key: String) {
        var bucket = (views[key] ?? []).filter { $0.view != nil && $0.view !== view }
        bucket.append(WeakViewBox(view: view))
        views[key] = bucket
    }

    func unregister(_ view: NSView, for key: String) {
        guard var bucket = views[key] else { return }
        bucket.removeAll { $0.view == nil || $0.view === view }
        views[key] = bucket.isEmpty ? nil : bucket
    }

    func contains(windowPoint: NSPoint, for key: String) -> Bool {
        guard let bucket = views[key] else { return false }
        for box in bucket {
            guard let view = box.view,
                  view.window != nil,
                  !view.isHidden,
                  view.alphaValue > 0.01 else { continue }
            let local = view.convert(windowPoint, from: nil)
            if view.bounds.contains(local) {
                return true
            }
        }
        return false
    }

    func hostWindow() -> NSWindow? {
        for bucket in views.values {
            if let win = bucket.compactMap({ $0.view?.window }).first {
                return win
            }
        }
        return nil
    }
}

private final class NonInterceptingHitView: NSView {
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
}

private struct ComposerHitProbeView: NSViewRepresentable {
    let key: String
    let tracker: ComposerPopoverHitTracker

    final class Coordinator {
        let key: String
        let tracker: ComposerPopoverHitTracker
        init(key: String, tracker: ComposerPopoverHitTracker) {
            self.key = key
            self.tracker = tracker
        }
    }

    func makeCoordinator() -> Coordinator {
        Coordinator(key: key, tracker: tracker)
    }

    func makeNSView(context: Context) -> NSView {
        let view = NonInterceptingHitView()
        tracker.register(view, for: key)
        return view
    }

    func updateNSView(_ nsView: NSView, context: Context) {
        tracker.register(nsView, for: key)
    }

    func sizeThatFits(_ proposal: ProposedViewSize, nsView: NSView, context: Context) -> CGSize? {
        CGSize(width: proposal.width ?? 0, height: proposal.height ?? 0)
    }

    static func dismantleNSView(_ nsView: NSView, coordinator: Coordinator) {
        coordinator.tracker.unregister(nsView, for: coordinator.key)
    }
}

private struct ComposerOutsideClickMonitor: NSViewRepresentable {
    let activePopover: ComposerPopoverKind?
    let tracker: ComposerPopoverHitTracker
    let onDismiss: () -> Void

    final class Coordinator {
        var activePopover: ComposerPopoverKind?
        var tracker: ComposerPopoverHitTracker
        var onDismiss: () -> Void
        var monitor: Any?
        weak var anchorView: NSView?

        init(activePopover: ComposerPopoverKind?, tracker: ComposerPopoverHitTracker, onDismiss: @escaping () -> Void) {
            self.activePopover = activePopover
            self.tracker = tracker
            self.onDismiss = onDismiss
        }

        @MainActor
        func installIfNeeded() {
            guard monitor == nil else { return }
            monitor = NSEvent.addLocalMonitorForEvents(matching: [.leftMouseDown, .rightMouseDown]) { [weak self] event in
                let eventWindow = event.window
                let pt = event.locationInWindow
                let shouldDismiss: Bool = MainActor.assumeIsolated {
                    guard let self, let active = self.activePopover else { return false }
                    let hostWin = self.anchorView?.window ?? self.tracker.hostWindow()
                    guard let hostWin, eventWindow === hostWin else { return false }
                    if self.tracker.contains(windowPoint: pt, for: "popover") {
                        return false
                    }
                    if self.tracker.contains(windowPoint: pt, for: "trigger-\(active.rawValue)") {
                        return false
                    }
                    return true
                }
                if shouldDismiss {
                    DispatchQueue.main.async { [weak self] in
                        self?.onDismiss()
                    }
                }
                return event
            }
        }

        deinit {
            if let monitor {
                NSEvent.removeMonitor(monitor)
            }
        }
    }

    func makeCoordinator() -> Coordinator {
        Coordinator(activePopover: activePopover, tracker: tracker, onDismiss: onDismiss)
    }

    func makeNSView(context: Context) -> NSView {
        let view = NonInterceptingHitView()
        context.coordinator.anchorView = view
        context.coordinator.installIfNeeded()
        return view
    }

    func updateNSView(_ nsView: NSView, context: Context) {
        context.coordinator.anchorView = nsView
        context.coordinator.activePopover = activePopover
        context.coordinator.tracker = tracker
        context.coordinator.onDismiss = onDismiss
        context.coordinator.installIfNeeded()
    }
}

// MARK: - Codex-Style Floating Composer Cards (Soteria Tactile Ceramic & Warm Basalt)

private struct ComposerFloatingCardChrome<Content: View>: View {
    @Environment(\.colorScheme) private var colorScheme
    let width: CGFloat
    @ViewBuilder let content: Content

    var body: some View {
        content
            .frame(width: width)
            .soteriaMaterialSurface(role: .popover, in: RoundedRectangle(cornerRadius: 24, style: .continuous))
            .shadow(color: Color.black.opacity(colorScheme == .dark ? 0.36 : 0.12), radius: 22, x: 0, y: 8)
            .shadow(color: Color.black.opacity(colorScheme == .dark ? 0.20 : 0.05), radius: 3, x: 0, y: 1)
    }
}

/// Floating Approval Policy Card (Reference Image 3: "How should Soteria actions be approved?")
private struct ComposerApprovalPolicyCard: View {
    @EnvironmentObject var state: AppState
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private let orderedOptions: [PermissionModeOption] = [
        .ask,
        .allowBasic,
        .readOnly,
        .fullAccess,
    ]

    var body: some View {
        ComposerFloatingCardChrome(width: 356) {
            VStack(alignment: .leading, spacing: 2) {
                HStack {
                    Text("How should Soteria actions be approved?")
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                    Spacer()
                }
                .padding(.horizontal, 14)
                .padding(.top, 12)
                .padding(.bottom, 6)

                ForEach(orderedOptions) { option in
                    ApprovalPolicyOptionRow(
                        option: option,
                        isSelected: state.permissionMode == option
                    ) {
                        SoteriaHaptics.levelChange()
                        Task {
                            await state.setPermissionMode(option)
                        }
                        withAnimation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion)) {
                            state.dismissComposerPopovers()
                        }
                    }
                }
            }
            .padding(.bottom, 8)
        }
    }
}

private struct ApprovalPolicyOptionRow: View {
    let option: PermissionModeOption
    let isSelected: Bool
    let action: () -> Void
    @State private var hovering = false

    private var titleColor: Color {
        option == .fullAccess ? SoteriaTheme.vermilion : SoteriaTheme.textPrimary
    }

    private var subtitleColor: Color {
        option == .fullAccess ? SoteriaTheme.vermilion.opacity(0.88) : SoteriaTheme.textTertiary
    }

    var body: some View {
        Button(action: action) {
            HStack(alignment: .center, spacing: 10) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(option.title)
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(titleColor)
                    Text(option.subtitle)
                        .font(.system(size: 11.5))
                        .foregroundStyle(subtitleColor)
                        .fixedSize(horizontal: false, vertical: true)
                }

                Spacer(minLength: 6)

                if isSelected {
                    Image(systemName: "checkmark")
                        .font(.system(size: 11.5, weight: .semibold))
                        .foregroundStyle(option == .fullAccess ? SoteriaTheme.vermilion : SoteriaTheme.teal)
                }
            }
            .padding(.horizontal, 11)
            .padding(.vertical, 7.5)
            .background(
                hovering
                    ? SoteriaTheme.hoverWash
                    : (isSelected ? SoteriaTheme.selectedWash.opacity(0.55) : Color.clear),
                in: RoundedRectangle(cornerRadius: 12, style: .continuous)
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .padding(.horizontal, 6)
        .onHover { hovering = $0 }
    }
}

/// Floating Project Picker Card (Reference Image 4: "Search projects" + project list + New project + Don't work in a project)
private struct ComposerProjectPickerCard: View {
    @EnvironmentObject var state: AppState
    @State private var query: String = ""
    @FocusState private var searchFocused: Bool

    private var filteredProjects: [ProjectFolder] {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !q.isEmpty else { return state.projects }
        return state.projects.filter { proj in
            let label = AppState.displayFolderName(root: proj.root, fallback: proj.name).lowercased()
            return label.contains(q) || proj.root.lowercased().contains(q)
        }
    }

    private var isStandalone: Bool {
        state.activeSession == nil || state.activeSession?.isStandalone == true
    }

    var body: some View {
        ComposerFloatingCardChrome(width: 280) {
            VStack(alignment: .leading, spacing: 0) {
                HStack(spacing: 7) {
                    Image(systemName: "magnifyingglass")
                        .font(.system(size: 12))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                    TextField("Search projects", text: $query)
                        .textFieldStyle(.plain)
                        .font(.system(size: 12.5))
                        .foregroundStyle(SoteriaTheme.textPrimary)
                        .focused($searchFocused)
                    if !query.isEmpty {
                        Button {
                            query = ""
                        } label: {
                            Image(systemName: "xmark.circle.fill")
                                .font(.system(size: 11))
                                .foregroundStyle(SoteriaTheme.textTertiary)
                        }
                        .buttonStyle(.plain)
                    }
                }
                .padding(.horizontal, 13)
                .padding(.vertical, 10)

                Rectangle()
                    .fill(SoteriaTheme.hairlineBorder)
                    .frame(height: 1)

                let listRowCount = max(1, filteredProjects.count)
                let listHeight = min(196, CGFloat(listRowCount) * 33 + 12)
                ScrollView(.vertical, showsIndicators: filteredProjects.count > 5) {
                    VStack(alignment: .leading, spacing: 2) {
                        if filteredProjects.isEmpty {
                            Text(query.isEmpty ? "No projects open yet" : "No matching projects")
                                .font(.system(size: 12))
                                .foregroundStyle(SoteriaTheme.textTertiary)
                                .padding(.horizontal, 12)
                                .padding(.vertical, 8)
                        } else {
                            ForEach(filteredProjects) { project in
                                let label = AppState.displayFolderName(root: project.root, fallback: project.name)
                                let isCurrent = (state.activeSession?.workspaceRoot == project.root)
                                FloatingMenuRow(
                                    icon: isCurrent ? "apple.terminal" : "folder",
                                    iconTint: isCurrent ? SoteriaTheme.teal : SoteriaTheme.textSecondary,
                                    title: label,
                                    checked: isCurrent
                                ) {
                                    Task { await state.selectProjectForCurrentContext(project.root) }
                                }
                            }
                        }
                    }
                    .padding(6)
                }
                .frame(height: listHeight)

                Rectangle()
                    .fill(SoteriaTheme.hairlineBorder)
                    .frame(height: 1)

                VStack(alignment: .leading, spacing: 2) {
                    FloatingMenuRow(
                        icon: "plus",
                        iconTint: SoteriaTheme.textSecondary,
                        title: "New project"
                    ) {
                        Task { await state.chooseNewProjectFolderForCurrentContext() }
                    }

                    FloatingMenuRow(
                        icon: "xmark",
                        iconTint: SoteriaTheme.textSecondary,
                        title: "Don't work in a project",
                        checked: isStandalone
                    ) {
                        Task { await state.selectProjectForCurrentContext(nil) }
                    }
                }
                .padding(6)
            }
        }
        .onAppear {
            searchFocused = true
        }
    }
}

/// Floating `+` Add Menu Card (Reference Image 5: Add -> Files and folders ⌘U, Work in a project, Target app, Plugins)
private struct ComposerAddMenuCard: View {
    @EnvironmentObject var state: AppState

    var body: some View {
        ComposerFloatingCardChrome(width: 392) {
            VStack(alignment: .leading, spacing: 2) {
                Text("Add")
                    .font(.system(size: 11.5, weight: .medium))
                    .foregroundStyle(SoteriaTheme.textTertiary)
                    .padding(.horizontal, 14)
                    .padding(.top, 11)
                    .padding(.bottom, 3)

                FloatingMenuRow(
                    icon: "paperclip",
                    iconTint: SoteriaTheme.textSecondary,
                    title: "Files and folders",
                    shortcutBadge: "⌘U"
                ) {
                    state.dismissComposerPopovers()
                    state.attachFilesOrFoldersToDraft()
                }

                FloatingMenuRow(
                    icon: "macwindow",
                    iconTint: SoteriaTheme.teal,
                    title: "Target app window",
                    subtitle: state.selectedTargetApp?.name ?? "Choose app for Computer Use"
                ) {
                    Task { await state.refreshApps() }
                    withAnimation(SoteriaTheme.motionPill) {
                        state.toggleComposerPopover(.computerTarget)
                    }
                }

                FloatingMenuRow(
                    icon: "folder",
                    iconTint: SoteriaTheme.textSecondary,
                    title: "Work in a project",
                    subtitle: "Choose project for chats"
                ) {
                    withAnimation(SoteriaTheme.motionPill) {
                        state.toggleComposerPopover(.projectPicker)
                    }
                }

                FloatingMenuRow(
                    icon: "gearshape",
                    iconTint: SoteriaTheme.textSecondary,
                    title: "Computer Use settings",
                    subtitle: "Permissions & qualification"
                ) {
                    state.dismissComposerPopovers()
                    state.openSettings(tab: .computerUse)
                }

                if state.imageGenConfig.backends.count >= 2 {
                    Rectangle()
                        .fill(SoteriaTheme.hairlineBorder)
                        .frame(height: 1)
                        .padding(.vertical, 4)

                    Text("Image backend")
                        .font(.system(size: 11.5, weight: .medium))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                        .padding(.horizontal, 14)
                        .padding(.top, 2)
                        .padding(.bottom, 2)

                    ForEach(state.imageGenConfig.backends) { backend in
                        let isActive = (state.imageGenConfig.activeBackendID ?? state.imageGenConfig.backends.first?.id) == backend.id
                        let kindTag = (backend.kind == "local_mlx" || backend.kind == "local_http") ? "Local" : "Cloud"
                        FloatingMenuRow(
                            icon: "photo",
                            iconTint: isActive ? SoteriaTheme.accent : SoteriaTheme.textSecondary,
                            title: backend.name,
                            subtitle: "\(kindTag) · \(backend.model)",
                            checked: isActive
                        ) {
                            SoteriaHaptics.levelChange()
                            state.dismissComposerPopovers()
                            Task { await state.setActiveImageBackend(id: backend.id) }
                        }
                    }
                }

                Rectangle()
                    .fill(SoteriaTheme.hairlineBorder)
                    .frame(height: 1)
                    .padding(.vertical, 4)

                Text("Extensions")
                    .font(.system(size: 11.5, weight: .medium))
                    .foregroundStyle(SoteriaTheme.textTertiary)
                    .padding(.horizontal, 14)
                    .padding(.top, 2)
                    .padding(.bottom, 2)

                ForEach(state.plugins.filter(\.enabled).prefix(2)) { plugin in
                    FloatingMenuRow(
                        icon: "puzzlepiece.extension",
                        iconTint: SoteriaTheme.teal,
                        title: plugin.name,
                        subtitle: plugin.description.isEmpty ? "Enabled plugin" : plugin.description
                    ) {
                        state.dismissComposerPopovers()
                        state.openSettings(tab: .plugins)
                    }
                }

                FloatingMenuRow(
                    icon: "slider.horizontal.3",
                    iconTint: SoteriaTheme.textSecondary,
                    title: "Plugins & MCP",
                    subtitle: state.mcpServers.isEmpty ? "Connect MCP servers & tools" : "\(state.mcpServers.count) MCP servers configured"
                ) {
                    state.dismissComposerPopovers()
                    state.openSettings(tab: .plugins)
                }
            }
            .padding(6)
        }
    }
}

/// Floating `This computer` / App Target Picker Card
private struct ComposerComputerTargetCard: View {
    @EnvironmentObject var state: AppState

    var body: some View {
        ComposerFloatingCardChrome(width: 288) {
            VStack(alignment: .leading, spacing: 0) {
                HStack {
                    Text("Execution target")
                        .font(.system(size: 11.5, weight: .medium))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                    Spacer()
                    Button {
                        Task { await state.refreshApps() }
                    } label: {
                        Image(systemName: "arrow.clockwise")
                            .font(.system(size: 10.5, weight: .medium))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                    }
                    .buttonStyle(.plain)
                    .help("Refresh open windows")
                }
                .padding(.horizontal, 14)
                .padding(.top, 11)
                .padding(.bottom, 6)

                VStack(alignment: .leading, spacing: 2) {
                    FloatingMenuRow(
                        icon: "cursorarrow.motionlines",
                        iconTint: SoteriaTheme.accent,
                        title: "Wingman coworker",
                        subtitle: "Live 2nd cursor & voice",
                        shortcutBadge: "⌃Space",
                        checked: state.isWingmanActive
                    ) {
                        state.dismissComposerPopovers()
                        state.enterWingman()
                    }

                    FloatingMenuRow(
                        icon: "laptopcomputer",
                        iconTint: SoteriaTheme.textPrimary,
                        title: "This computer",
                        subtitle: "Desktop apps & workspace",
                        checked: state.selectedTargetApp == nil && !state.isWingmanActive
                    ) {
                        state.selectedTargetApp = nil
                        state.overlay.hideTransientOverlays(clearScreenAnnotations: false)
                        state.dismissComposerPopovers()
                    }
                }
                .padding(.horizontal, 6)
                .padding(.bottom, 4)

                if !state.runningApps.isEmpty {
                    Rectangle()
                        .fill(SoteriaTheme.hairlineBorder)
                        .frame(height: 1)

                    Text("Open windows")
                        .font(.system(size: 11, weight: .medium))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                        .padding(.horizontal, 14)
                        .padding(.top, 7)
                        .padding(.bottom, 2)

                    let appsHeight = min(168, CGFloat(state.runningApps.count) * 33 + 12)
                    ScrollView(.vertical, showsIndicators: state.runningApps.count > 5) {
                        VStack(alignment: .leading, spacing: 2) {
                            ForEach(state.runningApps) { app in
                                FloatingMenuRow(
                                    icon: "macwindow",
                                    iconTint: state.selectedTargetApp?.id == app.id ? SoteriaTheme.teal : SoteriaTheme.textSecondary,
                                    title: app.name,
                                    checked: state.selectedTargetApp?.id == app.id
                                ) {
                                    state.selectedTargetApp = app
                                    state.dismissComposerPopovers()
                                }
                            }
                        }
                        .padding(6)
                    }
                    .frame(height: appsHeight)
                }

                if state.selectedTargetApp != nil {
                    Rectangle()
                        .fill(SoteriaTheme.hairlineBorder)
                        .frame(height: 1)

                    VStack(alignment: .leading, spacing: 2) {
                        FloatingMenuRow(
                            icon: "sparkles.rectangle.stack",
                            iconTint: SoteriaTheme.teal,
                            title: "Background control",
                            checked: state.preferBackgroundControl
                        ) {
                            state.preferBackgroundControl = true
                        }
                        FloatingMenuRow(
                            icon: "cursorarrow.click",
                            iconTint: SoteriaTheme.textSecondary,
                            title: "Drive foreground",
                            checked: !state.preferBackgroundControl
                        ) {
                            state.preferBackgroundControl = false
                        }
                    }
                    .padding(6)
                }
            }
        }
    }
}

private struct FloatingMenuRow: View {
    let icon: String
    let iconTint: Color
    let title: String
    var subtitle: String? = nil
    var shortcutBadge: String? = nil
    var checked: Bool = false
    let action: () -> Void
    @State private var hovering = false

    var body: some View {
        Button(action: action) {
            HStack(spacing: 9) {
                Image(systemName: icon)
                    .font(.system(size: 12.5, weight: .medium))
                    .foregroundStyle(iconTint)
                    .frame(width: 17)

                HStack(spacing: 6) {
                    Text(title)
                        .font(.system(size: 12.5, weight: checked ? .semibold : .medium))
                        .foregroundStyle(SoteriaTheme.textPrimary)
                        .lineLimit(1)

                    if let subtitle, !subtitle.isEmpty {
                        Text(subtitle)
                            .font(.system(size: 11.5))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                            .lineLimit(1)
                            .truncationMode(.tail)
                    }
                }

                Spacer(minLength: 4)

                if let shortcutBadge {
                    Text(shortcutBadge)
                        .font(.system(size: 10.5, weight: .medium))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                        .padding(.horizontal, 6)
                        .padding(.vertical, 2)
                        .background(SoteriaTheme.well, in: Capsule())
                }

                if checked {
                    Image(systemName: "checkmark")
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(SoteriaTheme.teal)
                }
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 7)
            .background(
                hovering
                    ? SoteriaTheme.hoverWash
                    : (checked ? SoteriaTheme.selectedWash.opacity(0.6) : Color.clear),
                in: RoundedRectangle(cornerRadius: 12, style: .continuous)
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hovering = $0 }
    }
}

private struct SlashCommandAutocompleteCard: View {
    let commands: [SlashCommandItem]
    let selectedIndex: Int
    let onSelect: (SlashCommandItem) -> Void

    private func compactArgs(_ raw: String) -> String {
        guard raw.count > 22 else { return raw }
        if raw.hasPrefix("[") && raw.contains("|") {
            let parts = raw
                .trimmingCharacters(in: CharacterSet(charactersIn: "[]"))
                .split(separator: "|")
            if parts.count >= 2 {
                return "[\(parts[0])|\(parts[1])|…]"
            }
        }
        return String(raw.prefix(20)) + "…"
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            ForEach(Array(commands.enumerated()), id: \.element.id) { idx, cmd in
                Button {
                    onSelect(cmd)
                } label: {
                    HStack(spacing: 10) {
                        Text(cmd.slash)
                            .font(.system(size: 12.5, weight: .semibold, design: .monospaced))
                            .foregroundStyle(idx == selectedIndex ? SoteriaTheme.teal : SoteriaTheme.textPrimary)
                            .fixedSize()
                        if !cmd.arguments.isEmpty {
                            Text(compactArgs(cmd.arguments))
                                .font(.system(size: 11, design: .monospaced))
                                .foregroundStyle(SoteriaTheme.textTertiary)
                                .lineLimit(1)
                                .fixedSize()
                        }
                        Text(cmd.label)
                            .font(.system(size: 12))
                            .foregroundStyle(SoteriaTheme.textSecondary)
                            .lineLimit(1)
                            .truncationMode(.tail)
                        Spacer(minLength: 8)
                        Text(cmd.category)
                            .font(.system(size: 10.5))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                            .fixedSize()
                    }
                    .padding(.horizontal, 12)
                    .padding(.vertical, 7)
                    .background(
                        idx == selectedIndex ? SoteriaTheme.selectedWash : Color.clear,
                        in: RoundedRectangle(cornerRadius: 8, style: .continuous)
                    )
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
            }
        }
        .padding(6)
        .background(SoteriaTheme.floating)
        .overlay(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
        )
        .softSquircleElevation(radius: 12, shadowRadius: 16, yOffset: 4)
    }
}

private struct ProviderErrorCard: View {
    let rawError: String
    var onSwitchToSuggestedModel: ((String) -> Void)? = nil
    let onSwitchModel: () -> Void
    let onEditProvider: () -> Void
    @State private var showDetails = false

    var body: some View {
        let parsed = AppState.parseProviderError(rawError)
        let accent = parsed.isCancelled ? SoteriaTheme.textSecondary : SoteriaTheme.danger
        let bg = parsed.isCancelled ? SoteriaTheme.surface : SoteriaTheme.dangerSoft.opacity(0.55)

        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 7) {
                Image(systemName: parsed.isCancelled ? "stop.circle" : "exclamationmark.triangle.fill")
                    .font(.system(size: 12))
                    .foregroundStyle(accent)
                Text(parsed.title)
                    .font(.system(size: 12.5, weight: .semibold))
                    .foregroundStyle(accent)
            }

            Text(parsed.message)
                .font(.system(size: 12.5))
                .lineSpacing(3)
                .foregroundStyle(SoteriaTheme.textPrimary)
                .textSelection(.enabled)

            if let hint = parsed.hint, !hint.isEmpty {
                Text(hint)
                    .font(.system(size: 11.5))
                    .foregroundStyle(SoteriaTheme.textSecondary)
            }

            if !parsed.isCancelled {
                HStack(spacing: 8) {
                    if let suggested = parsed.suggestedModel, let onSwitchToSuggestedModel {
                        Button("Switch to \(suggested)") {
                            onSwitchToSuggestedModel(suggested)
                        }
                        .buttonStyle(SoteriaPrimaryButtonStyle())
                    }

                    Button("Switch model", action: onSwitchModel)
                        .buttonStyle(SoteriaSecondaryButtonStyle())

                    Button("Edit provider", action: onEditProvider)
                        .buttonStyle(SoteriaSecondaryButtonStyle())

                    if parsed.rawDetails != nil {
                        Spacer()
                        Button {
                            withAnimation(SoteriaTheme.motionTactile) {
                                showDetails.toggle()
                            }
                        } label: {
                            HStack(spacing: 3) {
                                Text(showDetails ? "Hide details" : "Details")
                                Image(systemName: showDetails ? "chevron.up" : "chevron.down")
                                    .font(.system(size: 9, weight: .semibold))
                            }
                            .font(.system(size: 11, weight: .medium))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                        }
                        .buttonStyle(.plain)
                    }
                }
            }

            if showDetails, let raw = parsed.rawDetails {
                Text(raw)
                    .font(.system(size: 10.5, design: .monospaced))
                    .foregroundStyle(SoteriaTheme.textSecondary)
                    .textSelection(.enabled)
                    .padding(8)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(SoteriaTheme.canvas.opacity(0.65), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
            }
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(bg, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
    }
}

private struct PermissionRecoveryBanner: View {
    let target: AppState.PermissionRecoveryTarget
    let onOpenSettings: () -> Void
    let onDismiss: () -> Void

    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: target.iconName)
                .font(.system(size: 13, weight: .medium))
                .foregroundStyle(SoteriaTheme.warning)
                .frame(width: 24, height: 24)
                .background(SoteriaTheme.warningSoft, in: RoundedRectangle(cornerRadius: 8, style: .continuous))

            VStack(alignment: .leading, spacing: 1) {
                Text(target.title)
                    .font(.system(size: 12.5, weight: .semibold))
                    .foregroundStyle(SoteriaTheme.textPrimary)
                Text(target.detail)
                    .font(.system(size: 11.5))
                    .foregroundStyle(SoteriaTheme.textSecondary)
                    .lineLimit(1)
            }

            Spacer(minLength: 8)

            Button("Open System Settings", action: onOpenSettings)
                .buttonStyle(SoteriaSecondaryButtonStyle())

            Button(action: onDismiss) {
                Image(systemName: "xmark")
                    .font(.system(size: 10, weight: .semibold))
                    .foregroundStyle(SoteriaTheme.textTertiary)
                    .frame(width: 22, height: 22)
                    .contentShape(Rectangle())
            }
            .buttonStyle(TactileButtonStyle(cornerRadius: 6))
            .help("Dismiss")
            .accessibilityLabel("Dismiss permission recovery notice")
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(
            SoteriaTheme.surface,
            in: RoundedRectangle(cornerRadius: 14, style: .continuous)
        )
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .strokeBorder(SoteriaTheme.borderStrong, lineWidth: 1)
        )
    }
}

private struct PlainErrorBanner: View {
    let title: String
    let detail: String
    let actionTitle: String?
    var onDismiss: (() -> Void)? = nil
    let onAction: () -> Void

    var body: some View {
        let parsed = AppState.parseProviderError(detail)
        let displayTitle = parsed.isCancelled ? parsed.title : (parsed.rawDetails != nil ? parsed.title : title)
        let displayDetail = parsed.message

        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                Image(systemName: parsed.isCancelled ? "stop.circle" : "xmark.circle.fill")
                    .font(.system(size: 13))
                    .foregroundStyle(parsed.isCancelled ? SoteriaTheme.textSecondary : SoteriaTheme.vermilion)
                Text(displayTitle)
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(parsed.isCancelled ? SoteriaTheme.textSecondary : SoteriaTheme.vermilion)
                Spacer()
                if let onDismiss {
                    Button {
                        onDismiss()
                    } label: {
                        Image(systemName: "xmark")
                            .font(.system(size: 10.5, weight: .semibold))
                    }
                    .buttonStyle(SoteriaIconButtonStyle(size: 22, cornerRadius: 6, tint: SoteriaTheme.vermilion.opacity(0.8)))
                    .help("Dismiss")
                }
            }
            Text(displayDetail)
                .font(.system(size: 13))
                .foregroundStyle(SoteriaTheme.textSecondary)
                .textSelection(.enabled)
            if let hint = parsed.hint, !hint.isEmpty {
                Text(hint)
                    .font(.system(size: 11.5))
                    .foregroundStyle(SoteriaTheme.textTertiary)
            }
            if let actionTitle {
                Button(actionTitle, action: onAction)
                    .buttonStyle(SoteriaPrimaryButtonStyle())
            }
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            SoteriaTheme.dangerSoft.opacity(0.55),
            in: RoundedRectangle(cornerRadius: 14, style: .continuous)
        )
    }
}

private struct InlineApprovalDock: View {
    @EnvironmentObject var state: AppState
    let prompt: ApprovalPrompt
    @State private var isExpanded: Bool = false

    private var toolIcon: String {
        switch prompt.toolName {
        case "Bash": return "terminal"
        case "Edit", "ApplyPatch": return "pencil.and.outline"
        case "Write": return "doc.badge.plus"
        case "ComputerUse": return "macwindow"
        default: return "lock.shield"
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                HStack(spacing: 5) {
                    Image(systemName: toolIcon)
                        .font(.system(size: 11, weight: .semibold))
                    Text(prompt.headline)
                        .font(.system(size: 12, weight: .semibold))
                }
                .foregroundStyle(SoteriaTheme.teal)
                .padding(.horizontal, 8)
                .padding(.vertical, 3)
                .background(SoteriaTheme.tealWash, in: Capsule())

                Text(prompt.explanation)
                    .font(.system(size: 12))
                    .foregroundStyle(SoteriaTheme.textSecondary)
                    .lineLimit(1)

                Spacer()

                if prompt.needsExpandToggle {
                    Button {
                        withAnimation(SoteriaTheme.motionTactile) {
                            isExpanded.toggle()
                        }
                    } label: {
                        HStack(spacing: 3) {
                            Text(isExpanded ? "Collapse" : "Expand")
                            Image(systemName: isExpanded ? "chevron.up" : "chevron.down")
                                .font(.system(size: 8.5, weight: .semibold))
                        }
                        .font(.system(size: 11, weight: .medium))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                    }
                    .buttonStyle(.plain)
                }
            }

            if !prompt.targetPreview.isEmpty {
                Text(prompt.targetPreview)
                    .font(.system(size: 12, design: .monospaced))
                    .foregroundStyle(SoteriaTheme.textPrimary)
                    .lineLimit(isExpanded ? nil : 3)
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 10)
                    .padding(.vertical, 7)
                    .background(SoteriaTheme.well, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
            }

            HStack(spacing: 8) {
                Text("Esc to deny · Return to allow once")
                    .font(.system(size: 11))
                    .foregroundStyle(SoteriaTheme.textTertiary)

                Spacer()

                Button("Deny") {
                    Task { await state.respondToApproval(choice: "deny") }
                }
                .keyboardShortcut(.cancelAction)
                .buttonStyle(SoteriaSecondaryButtonStyle())

                if prompt.allowSession {
                    Button("Allow for session") {
                        Task { await state.respondToApproval(choice: prompt.sessionChoice) }
                    }
                    .buttonStyle(.plain)
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(SoteriaTheme.teal)
                    .padding(.horizontal, 11)
                    .padding(.vertical, 5.5)
                    .background(SoteriaTheme.tealWash, in: Capsule())
                    .help(
                        prompt.commandPrefix.map { "Whitelist `\($0)` commands for this session" }
                            ?? "Whitelist \(prompt.toolName) for this session"
                    )
                }

                Button("Allow once") {
                    Task { await state.respondToApproval(choice: "allow_once") }
                }
                .keyboardShortcut(.defaultAction)
                .buttonStyle(SoteriaPrimaryButtonStyle())
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 11)
        .background(SoteriaTheme.floating)
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .strokeBorder(SoteriaTheme.teal.opacity(0.28), lineWidth: 1)
        )
        .softSquircleElevation(radius: 14, shadowRadius: 14, yOffset: 4)
    }
}

private struct CommandPaletteSheet: View {
    @EnvironmentObject var state: AppState
    @Environment(\.dismiss) private var dismiss
    @State private var query: String = ""
    @State private var selectedIndex: Int = 0
    @FocusState private var searchFocused: Bool

    private struct Entry: Identifiable {
        let id: String
        let icon: String
        let title: String
        let subtitle: String
        let shortcut: String
        let run: () -> Void
    }

    private var allEntries: [Entry] {
        var list: [Entry] = [
            Entry(id: "wingman", icon: "cursorarrow.motionlines", title: "Launch Wingman Desktop Coworker", subtitle: "Persistent 2nd cursor, live screen eye, and voice coworker", shortcut: "⌃Space") {
                dismiss(); state.enterWingman()
            },
            Entry(id: "new-proj", icon: "folder.badge.plus", title: "Open Project Folder", subtitle: "Start a chat bound to a folder", shortcut: "⌘N") {
                dismiss(); Task { await state.createProjectChatViaFolderPicker() }
            },
            Entry(id: "new-chat", icon: "square.and.pencil", title: "New Quick Chat", subtitle: "Start a fresh chat", shortcut: "⌘⇧N") {
                dismiss(); Task { await state.createStandaloneChat() }
            },
            Entry(id: "model", icon: "sparkles", title: "Switch Model", subtitle: "Search all providers and models", shortcut: "/model") {
                dismiss(); state.showModelPicker = true
            },
            Entry(id: "add-prov", icon: "key.horizontal", title: "Manage Providers & API Keys", subtitle: "Add, edit, or test endpoints", shortcut: "") {
                dismiss(); state.openSettings(tab: .accounts)
            },
            Entry(id: "changes", icon: "sidebar.right", title: "Toggle Code Changes", subtitle: "Inspect uncommitted and branch diffs", shortcut: "⌘⇧D") {
                dismiss()
                state.showChangesDrawer.toggle()
                if state.showChangesDrawer { Task { await state.refreshWorkspaceDiff() } }
            },
            Entry(id: "sidebar", icon: "sidebar.left", title: "Toggle Sidebar", subtitle: "Show or hide project rail", shortcut: "⌘\\") {
                dismiss()
                NotificationCenter.default.post(name: Notification.Name("SoteriaToggleSidebar"), object: nil)
            },
            Entry(id: "runtime", icon: "doc.on.doc", title: "Copy Diagnostics", subtitle: "Copy runtime & permissions snapshot", shortcut: "⌘⇧I") {
                dismiss(); state.copyDiagnosticsReport()
            },
            Entry(id: "plugins", icon: "puzzlepiece.extension", title: "Plugins & MCP Servers", subtitle: "Connected tools and servers", shortcut: "") {
                dismiss(); state.openSettings(tab: .plugins)
            },
            Entry(id: "settings", icon: "gearshape", title: "Open Settings", subtitle: "Appearance, privacy, shortcuts", shortcut: "⌘,") {
                dismiss(); state.openSettings(tab: .general)
            },
            Entry(id: "cursor", icon: "cursorarrow.motionlines", title: "Preview Floating Cursor", subtitle: "Test background pointer overlay", shortcut: "") {
                dismiss(); state.overlay.runCursorShowcaseOnMainWindow()
            },
        ]
        for project in state.projects.prefix(8) {
            let name = AppState.displayFolderName(root: project.root, fallback: project.name)
            list.append(Entry(
                id: "proj-\(project.root)",
                icon: "folder",
                title: "Switch to \(name)",
                subtitle: project.root,
                shortcut: ""
            ) {
                dismiss()
                state.expandedProjectRoots.insert(project.root)
                if let first = project.sessions.first {
                    Task { await state.selectSession(first.id) }
                }
            })
        }
        return list
    }

    private var filtered: [Entry] {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !q.isEmpty else { return allEntries }
        return allEntries.filter {
            $0.title.lowercased().contains(q)
                || $0.subtitle.lowercased().contains(q)
                || $0.shortcut.lowercased().contains(q)
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: 9) {
                Image(systemName: "magnifyingglass")
                    .font(.system(size: 13))
                    .foregroundStyle(SoteriaTheme.textTertiary)
                TextField("Search actions or projects...", text: $query)
                    .textFieldStyle(.plain)
                    .font(.system(size: 14))
                    .foregroundStyle(SoteriaTheme.textPrimary)
                    .focused($searchFocused)
                    .onChange(of: query) { _, _ in selectedIndex = 0 }
                    .onKeyPress(.upArrow) {
                        selectedIndex = max(0, selectedIndex - 1)
                        return .handled
                    }
                    .onKeyPress(.downArrow) {
                        selectedIndex = min(max(0, filtered.count - 1), selectedIndex + 1)
                        return .handled
                    }
                    .onSubmit {
                        let list = filtered
                        if !list.isEmpty {
                            list[min(selectedIndex, list.count - 1)].run()
                        }
                    }
                if !query.isEmpty {
                    Button {
                        query = ""
                    } label: {
                        Image(systemName: "xmark.circle.fill")
                            .font(.system(size: 12))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 12)

            Rectangle().fill(SoteriaTheme.hairlineBorder).frame(height: 1)

            ScrollView(.vertical, showsIndicators: true) {
                VStack(spacing: 3) {
                    if filtered.isEmpty {
                        Text("No matching actions")
                            .font(.system(size: 13))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                            .padding(20)
                    } else {
                        ForEach(Array(filtered.enumerated()), id: \.element.id) { idx, item in
                            PaletteRow(
                                icon: item.icon,
                                title: item.title,
                                subtitle: item.subtitle,
                                shortcut: item.shortcut,
                                selected: idx == min(selectedIndex, filtered.count - 1),
                                action: item.run
                            )
                        }
                    }
                }
                .padding(8)
            }
            .frame(maxHeight: 340)
        }
        .frame(width: 460)
        .background(SoteriaTheme.floating)
        .onAppear { searchFocused = true }
    }
}

private struct PaletteRow: View {
    let icon: String
    let title: String
    let subtitle: String
    let shortcut: String
    let selected: Bool
    let action: () -> Void
    @State private var hovering = false

    var body: some View {
        Button(action: action) {
            HStack(spacing: 10) {
                Image(systemName: icon)
                    .font(.system(size: 12.5))
                    .foregroundStyle(selected ? SoteriaTheme.teal : SoteriaTheme.textSecondary)
                    .frame(width: 18)
                VStack(alignment: .leading, spacing: 1) {
                    Text(title)
                        .font(.system(size: 13, weight: selected ? .semibold : .medium))
                        .foregroundStyle(SoteriaTheme.textPrimary)
                    if !subtitle.isEmpty {
                        Text(subtitle)
                            .font(.system(size: 11))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                            .lineLimit(1)
                            .truncationMode(.middle)
                    }
                }
                Spacer()
                if !shortcut.isEmpty {
                    Text(shortcut)
                        .font(.system(size: 11, design: .monospaced))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                        .padding(.horizontal, 6)
                        .padding(.vertical, 2)
                        .background(SoteriaTheme.chipFill, in: RoundedRectangle(cornerRadius: 5, style: .continuous))
                }
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 7)
            .background(
                selected ? SoteriaTheme.selectedWash : (hovering ? SoteriaTheme.hoverWash : Color.clear),
                in: RoundedRectangle(cornerRadius: 8, style: .continuous)
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hovering = $0 }
    }
}

public struct SoteriaBrandMark: View {
    public init() {}

    /// Soft-edge `</>` stroke width normalized to a `100×100` optical box.
    public static let baseStrokeRatio: CGFloat = 0.105
    /// Center dot diameter ratio when `/` collapses into `.` during thinking/acting.
    public static let dotStrokeRatio: CGFloat = 0.155

    private static func lerp(_ a: CGFloat, _ b: CGFloat, _ t: CGFloat) -> CGFloat {
        a + (b - a) * t
    }

    private static func lerpPt(_ a: CGPoint, _ b: CGPoint, _ t: CGFloat) -> CGPoint {
        CGPoint(x: lerp(a.x, b.x, t), y: lerp(a.y, b.y, t))
    }

    private static func mapPt(_ p: CGPoint, in rect: CGRect, flipY: Bool) -> CGPoint {
        let py = flipY ? (100.0 - p.y) : p.y
        return CGPoint(
            x: rect.minX + (p.x / 100.0) * rect.width,
            y: rect.minY + (py / 100.0) * rect.height
        )
    }

    /// Interpolates the left `<` chevron (`morph = 0`) seamlessly into the left `120°` circular arc (`morph = 1`).
    public static func leftBracketPath(in rect: CGRect, morph: CGFloat, flipY: Bool = false) -> CGPath {
        let t = min(max(morph, 0), 1)
        let p0 = lerpPt(CGPoint(x: 29, y: 34), CGPoint(x: 34.0, y: 22.29), t)
        let c1 = lerpPt(CGPoint(x: 23.0, y: 39.6), CGPoint(x: 24.10, y: 28.01), t)
        let c2 = lerpPt(CGPoint(x: 14.4, y: 47.7), CGPoint(x: 18.0, y: 38.57), t)
        let p1 = lerpPt(CGPoint(x: 12, y: 50), CGPoint(x: 18.0, y: 50.0), t)
        let c3 = lerpPt(CGPoint(x: 14.4, y: 52.3), CGPoint(x: 18.0, y: 61.43), t)
        let c4 = lerpPt(CGPoint(x: 23.0, y: 60.4), CGPoint(x: 24.10, y: 71.99), t)
        let p2 = lerpPt(CGPoint(x: 29, y: 66), CGPoint(x: 34.0, y: 77.71), t)

        let path = CGMutablePath()
        path.move(to: mapPt(p0, in: rect, flipY: flipY))
        path.addCurve(
            to: mapPt(p1, in: rect, flipY: flipY),
            control1: mapPt(c1, in: rect, flipY: flipY),
            control2: mapPt(c2, in: rect, flipY: flipY)
        )
        path.addCurve(
            to: mapPt(p2, in: rect, flipY: flipY),
            control1: mapPt(c3, in: rect, flipY: flipY),
            control2: mapPt(c4, in: rect, flipY: flipY)
        )
        return path
    }

    /// Interpolates the right `>` chevron (`morph = 0`) seamlessly into the right `120°` circular arc (`morph = 1`).
    public static func rightBracketPath(in rect: CGRect, morph: CGFloat, flipY: Bool = false) -> CGPath {
        let t = min(max(morph, 0), 1)
        func mirror(_ p: CGPoint) -> CGPoint { CGPoint(x: 100.0 - p.x, y: p.y) }
        let p0 = lerpPt(mirror(CGPoint(x: 29, y: 34)), mirror(CGPoint(x: 34.0, y: 22.29)), t)
        let c1 = lerpPt(mirror(CGPoint(x: 23.0, y: 39.6)), mirror(CGPoint(x: 24.10, y: 28.01)), t)
        let c2 = lerpPt(mirror(CGPoint(x: 14.4, y: 47.7)), mirror(CGPoint(x: 18.0, y: 38.57)), t)
        let p1 = lerpPt(mirror(CGPoint(x: 12, y: 50)), mirror(CGPoint(x: 18.0, y: 50.0)), t)
        let c3 = lerpPt(mirror(CGPoint(x: 14.4, y: 52.3)), mirror(CGPoint(x: 18.0, y: 61.43)), t)
        let c4 = lerpPt(mirror(CGPoint(x: 23.0, y: 60.4)), mirror(CGPoint(x: 24.10, y: 71.99)), t)
        let p2 = lerpPt(mirror(CGPoint(x: 29, y: 66)), mirror(CGPoint(x: 34.0, y: 77.71)), t)

        let path = CGMutablePath()
        path.move(to: mapPt(p0, in: rect, flipY: flipY))
        path.addCurve(
            to: mapPt(p1, in: rect, flipY: flipY),
            control1: mapPt(c1, in: rect, flipY: flipY),
            control2: mapPt(c2, in: rect, flipY: flipY)
        )
        path.addCurve(
            to: mapPt(p2, in: rect, flipY: flipY),
            control1: mapPt(c3, in: rect, flipY: flipY),
            control2: mapPt(c4, in: rect, flipY: flipY)
        )
        return path
    }

    /// Interpolates the center `/` slash (`morph = 0`) seamlessly into a center `.` point (`morph = 1`).
    public static func slashPath(in rect: CGRect, morph: CGFloat, flipY: Bool = false) -> CGPath {
        let t = min(max(morph, 0), 1)
        let a = lerpPt(CGPoint(x: 55.5, y: 26), CGPoint(x: 50, y: 50), t)
        let b = lerpPt(CGPoint(x: 44.5, y: 74), CGPoint(x: 50, y: 50), t)
        let path = CGMutablePath()
        path.move(to: mapPt(a, in: rect, flipY: flipY))
        path.addLine(to: mapPt(b, in: rect, flipY: flipY))
        return path
    }

    public static func makeGlyphPath(in rect: CGRect, flipY: Bool = false) -> CGPath {
        let side = min(rect.width, rect.height)
        let lw = max(1.0, side * baseStrokeRatio)
        let left = leftBracketPath(in: rect, morph: 0, flipY: flipY)
            .copy(strokingWithWidth: lw, lineCap: .round, lineJoin: .round, miterLimit: 4)
        let right = rightBracketPath(in: rect, morph: 0, flipY: flipY)
            .copy(strokingWithWidth: lw, lineCap: .round, lineJoin: .round, miterLimit: 4)
        let slash = slashPath(in: rect, morph: 0, flipY: flipY)
            .copy(strokingWithWidth: lw, lineCap: .round, lineJoin: .round, miterLimit: 4)
        return left.union(right).union(slash)
    }

    public static func menuBarTemplateImage(size: CGFloat = 17) -> NSImage {
        let image = NSImage(size: NSSize(width: size, height: size), flipped: false) { bounds in
            guard let ctx = NSGraphicsContext.current?.cgContext else { return false }
            let box = bounds.insetBy(dx: 0.4, dy: 0.4)
            let lw = max(1.3, min(box.width, box.height) * 0.115)
            ctx.setStrokeColor(NSColor.black.cgColor)
            ctx.setLineWidth(lw)
            ctx.setLineCap(.round)
            ctx.setLineJoin(.round)
            ctx.addPath(leftBracketPath(in: box, morph: 0, flipY: true))
            ctx.strokePath()
            ctx.addPath(rightBracketPath(in: box, morph: 0, flipY: true))
            ctx.strokePath()
            ctx.addPath(slashPath(in: box, morph: 0, flipY: true))
            ctx.strokePath()
            return true
        }
        image.isTemplate = true
        return image
    }

    public var body: some View {
        GeometryReader { geo in
            let side = min(geo.size.width, geo.size.height)
            let frame = CGRect(
                x: (geo.size.width - side) / 2,
                y: (geo.size.height - side) / 2,
                width: side,
                height: side
            )
            let lw = max(1.2, side * Self.baseStrokeRatio)
            let stroke = StrokeStyle(lineWidth: lw, lineCap: .round, lineJoin: .round)
            ZStack {
                Path(Self.leftBracketPath(in: frame, morph: 0))
                    .stroke(SoteriaTheme.textPrimary, style: stroke)
                Path(Self.rightBracketPath(in: frame, morph: 0))
                    .stroke(SoteriaTheme.textPrimary, style: stroke)
                Path(Self.slashPath(in: frame, morph: 0))
                    .stroke(SoteriaTheme.textPrimary, style: stroke)
            }
        }
        .accessibilityLabel("Soteria")
    }
}

private struct PendingQueueBar: View {
    let items: [AppState.QueuedPrompt]
    let onEdit: (String) -> Void
    let onRemove: (String) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(Array(items.enumerated()), id: \.element.id) { idx, item in
                if idx > 0 {
                    Rectangle()
                        .fill(SoteriaTheme.subtleDivider)
                        .frame(height: 1)
                        .padding(.horizontal, 10)
                }
                HStack(spacing: 8) {
                    Image(systemName: "clock")
                        .font(.system(size: 11, weight: .medium))
                        .foregroundStyle(SoteriaTheme.teal)

                    Text(previewText(for: item))
                        .font(.system(size: 12.5))
                        .foregroundStyle(SoteriaTheme.textPrimary)
                        .lineLimit(1)
                        .truncationMode(.tail)

                    if item.source == "control" {
                        Text("control")
                            .font(.system(size: 10, weight: .medium))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                            .padding(.horizontal, 6)
                            .padding(.vertical, 2)
                            .background(SoteriaTheme.chipFill, in: Capsule())
                    } else if items.count > 1 {
                        Text("#\(idx + 1)")
                            .font(.system(size: 10.5, weight: .medium, design: .monospaced))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                    }

                    Spacer(minLength: 8)

                    Button {
                        onEdit(item.id)
                    } label: {
                        Image(systemName: "square.and.pencil")
                            .font(.system(size: 11.5))
                            .foregroundStyle(SoteriaTheme.textSecondary)
                            .frame(width: 22, height: 22)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .help("Move to composer to edit")
                    .accessibilityLabel("Move queued prompt to composer")

                    Button {
                        onRemove(item.id)
                    } label: {
                        Image(systemName: "xmark")
                            .font(.system(size: 10.5, weight: .semibold))
                            .foregroundStyle(SoteriaTheme.textSecondary)
                            .frame(width: 22, height: 22)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .help("Remove from queue")
                    .accessibilityLabel("Remove queued prompt")
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 7)
            }
        }
        .background(
            SoteriaTheme.cardSurface,
            in: RoundedRectangle(cornerRadius: 14, style: .continuous)
        )
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
        )
    }

    private func previewText(for item: AppState.QueuedPrompt) -> String {
        if !item.text.isEmpty {
            return item.text.replacingOccurrences(of: "\n", with: " ")
        }
        let count = item.attachments.count
        return count == 1 ? "1 attachment" : "\(count) attachments"
    }
}
