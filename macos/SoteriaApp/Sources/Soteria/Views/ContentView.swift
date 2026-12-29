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
                    SidebarRail(isSidebarVisible: $state.isSidebarVisible)
                        .frame(width: 248)
                        .transition(.move(edge: .leading).combined(with: .opacity))

                    Rectangle()
                        .fill(SoteriaTheme.hairlineBorder)
                        .frame(width: 1)
                }

                MainConversationPane(
                    isSidebarVisible: $state.isSidebarVisible,
                    composerFocused: $composerFocused
                )

                if state.showChangesDrawer && state.activeSession?.workspaceRoot != nil {
                    Rectangle()
                        .fill(SoteriaTheme.hairlineBorder)
                        .frame(width: 1)

                    ChangesSidebarView()
                        .frame(width: 344)
                        .transition(.move(edge: .trailing).combined(with: .opacity))
                }

                if state.showBrowserDrawer {
                    Rectangle()
                        .fill(SoteriaTheme.hairlineBorder)
                        .frame(width: 1)

                    BrowserDrawerView(engine: state.browser)
                        .frame(width: 460)
                        .transition(.move(edge: .trailing).combined(with: .opacity))
                }
            }
            .ignoresSafeArea(.container, edges: .top)
            .animation(SoteriaTheme.motion(SoteriaTheme.motionStructural, reduceMotion: reduceMotion), value: state.isSidebarVisible)
            .animation(SoteriaTheme.motion(SoteriaTheme.motionStructural, reduceMotion: reduceMotion), value: state.showChangesDrawer)
            .animation(SoteriaTheme.motion(SoteriaTheme.motionStructural, reduceMotion: reduceMotion), value: state.showBrowserDrawer)

            if let feedback = state.interactionFeedback, !feedback.isEmpty {
                VStack {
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
                    .background(SoteriaTheme.floating, in: Capsule())
                    .overlay(
                        Capsule()
                            .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
                    )
                    .shadow(color: Color.black.opacity(0.08), radius: 14, x: 0, y: 5)
                    .padding(.top, 14)
                    Spacer()
                }
                .allowsHitTesting(false)
                .transition(.move(edge: .top).combined(with: .opacity))
            }
        }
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
        .sheet(isPresented: $state.showRuntimeStatusSheet) {
            RuntimeStatusSheet()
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
            withAnimation(SoteriaTheme.motion(SoteriaTheme.motionStructural, reduceMotion: reduceMotion)) {
                state.isSidebarVisible.toggle()
            }
        }
        .frame(minWidth: 920, minHeight: 620)
    }
}

private struct SidebarRail: View {
    @EnvironmentObject var state: AppState
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Binding var isSidebarVisible: Bool
    @State private var showSearchField: Bool = false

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
                sessions: matchingSessions
            )
        }
    }

    private var filteredChats: [SessionItem] {
        let q = state.sidebarSearchQuery.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !q.isEmpty else { return state.standaloneChats }
        return state.standaloneChats.filter { $0.title.lowercased().contains(q) }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            // Flush titlebar strip hosting macOS traffic lights + sidebar toggle (Codex-style)
            HStack(spacing: 8) {
                Spacer().frame(width: 68)
                Button {
                    withAnimation(SoteriaTheme.motion(SoteriaTheme.motionStructural, reduceMotion: reduceMotion)) {
                        isSidebarVisible.toggle()
                    }
                } label: {
                    Image(systemName: "sidebar.left")
                        .font(.system(size: 13))
                        .foregroundStyle(SoteriaTheme.textSecondary)
                        .frame(width: 26, height: 26)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .help("Toggle Sidebar")
                .offset(y: -4)
                Spacer()
            }
            .frame(height: 44)
            .padding(.horizontal, 8)

            // Calm Codex-style heading row + search trigger
            HStack(spacing: 8) {
                SoteriaBrandMark()
                    .frame(width: 17, height: 17)
                Text("Soteria")
                    .font(.system(size: 16.5, weight: .semibold))
                    .foregroundStyle(SoteriaTheme.textPrimary)

                Spacer()

                Button {
                    state.showCommandPalette = true
                } label: {
                    Text("⌘K")
                        .font(.system(size: 10.5, weight: .medium, design: .monospaced))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                        .padding(.horizontal, 6)
                        .padding(.vertical, 2.5)
                        .background(SoteriaTheme.chipFill.opacity(0.75), in: RoundedRectangle(cornerRadius: 5, style: .continuous))
                }
                .buttonStyle(.plain)
                .help("Command palette (⌘K)")

                Button {
                    withAnimation(SoteriaTheme.motion(SoteriaTheme.motionTactile, reduceMotion: reduceMotion)) {
                        showSearchField.toggle()
                        if !showSearchField { state.sidebarSearchQuery = "" }
                    }
                } label: {
                    Image(systemName: "magnifyingglass")
                        .font(.system(size: 12.5, weight: .medium))
                        .foregroundStyle(showSearchField ? SoteriaTheme.teal : SoteriaTheme.textSecondary)
                        .frame(width: 26, height: 26)
                        .background(showSearchField ? SoteriaTheme.tealWash : Color.clear, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .help("Filter chats")
            }
            .padding(.horizontal, 14)
            .padding(.top, 2)
            .padding(.bottom, 8)

            if showSearchField {
                HStack(spacing: 6) {
                    Image(systemName: "magnifyingglass")
                        .font(.system(size: 11))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                    TextField("Filter chats...", text: $state.sidebarSearchQuery)
                        .textFieldStyle(.plain)
                        .font(.system(size: 12.5))
                        .foregroundStyle(SoteriaTheme.textPrimary)
                    if !state.sidebarSearchQuery.isEmpty {
                        Button {
                            state.sidebarSearchQuery = ""
                        } label: {
                            Image(systemName: "xmark.circle.fill")
                                .font(.system(size: 11))
                                .foregroundStyle(SoteriaTheme.textTertiary)
                        }
                        .buttonStyle(.plain)
                    }
                }
                .padding(.horizontal, 9)
                .padding(.vertical, 6)
                .background(SoteriaTheme.floating, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
                )
                .padding(.horizontal, 12)
                .padding(.bottom, 8)
            }

            // Clean top navigation rows (ZERO `+` wall!)
            VStack(alignment: .leading, spacing: 2) {
                SidebarNavRow(
                    icon: "square.and.pencil",
                    title: "New chat",
                    isActive: state.activeSession == nil && state.messages.isEmpty && !state.isWingmanActive
                ) {
                    Task { await state.createStandaloneChat() }
                }
                SidebarNavRow(icon: "folder.badge.plus", title: "Open project") {
                    Task { await state.createProjectChatViaFolderPicker() }
                }
                SidebarNavRow(icon: "gauge.with.dots.needle.33percent", title: "Runtime status") {
                    state.showRuntimeStatusSheet = true
                }
                SidebarNavRow(icon: "puzzlepiece.extension", title: "Plugins & MCP") {
                    state.openSettings(tab: .plugins)
                }
            }
            .padding(.horizontal, 8)
            .padding(.bottom, 12)

            ScrollView(.vertical, showsIndicators: false) {
                VStack(alignment: .leading, spacing: 18) {
                    // ── PROJECTS (Strictly workspace-bound folders, zero `+` buttons at rest) ──
                    VStack(alignment: .leading, spacing: 4) {
                        Text("Projects")
                            .font(.system(size: 11.5, weight: .semibold))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                            .padding(.horizontal, 14)
                            .padding(.bottom, 2)

                        if filteredProjects.isEmpty {
                            Text(state.sidebarSearchQuery.isEmpty ? "No projects open yet" : "No matching projects")
                                .font(.system(size: 12))
                                .foregroundStyle(SoteriaTheme.textTertiary)
                                .padding(.horizontal, 14)
                                .padding(.vertical, 4)
                        } else {
                            ForEach(filteredProjects) { project in
                                ProjectFolderRow(project: project)
                            }
                        }
                    }

                    // ── CHATS (Standalone chats without a project folder) ──
                    VStack(alignment: .leading, spacing: 4) {
                        Text("Chats")
                            .font(.system(size: 11.5, weight: .semibold))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                            .padding(.horizontal, 14)
                            .padding(.bottom, 2)

                        if filteredChats.isEmpty {
                            Text(state.sidebarSearchQuery.isEmpty ? "Quick chats without a project" : "No matching chats")
                                .font(.system(size: 12))
                                .foregroundStyle(SoteriaTheme.textTertiary)
                                .padding(.horizontal, 14)
                                .padding(.vertical, 4)
                        } else {
                            ForEach(filteredChats) { chat in
                                SidebarChatRow(
                                    session: chat,
                                    timestamp: AppState.relativeTimestamp(for: chat.updatedAt),
                                    isSelected: state.activeSession?.id == chat.id,
                                    indented: false
                                ) {
                                    Task { await state.selectSession(chat.id) }
                                }
                            }
                        }
                    }
                }
                .padding(.bottom, 16)
            }

            Spacer(minLength: 0)

            Rectangle()
                .fill(SoteriaTheme.hairlineBorder)
                .frame(height: 1)

            // Single clean footer matching official desktop layout: Settings on the left, scalloped Wingman launcher on the right
            HStack(spacing: 8) {
                Button {
                    state.openSettings(tab: .general)
                } label: {
                    HStack(spacing: 7) {
                        Image(systemName: "gearshape")
                            .font(.system(size: 13))
                        Text("Settings")
                            .font(.system(size: 13, weight: .medium))
                    }
                    .foregroundStyle(SoteriaTheme.textSecondary)
                    .padding(.horizontal, 8)
                    .padding(.vertical, 6)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)

                Spacer()

                SidebarFooterWingmanButton(isActive: state.isWingmanActive) {
                    state.toggleWingman()
                }
            }
            .padding(.leading, 10)
            .padding(.trailing, 18)
            .padding(.vertical, 8)
            .zIndex(25)
        }
        .background(SoteriaTheme.sidebar.opacity(0.75))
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
                    ? Color(hex: 0x248BFF)
                    : (hovering ? SoteriaTheme.textPrimary : Color(hex: 0x7D818A))
            )
            .frame(width: 30, height: 28)
            .background(
                hovering ? SoteriaTheme.hoverWash : Color.clear,
                in: RoundedRectangle(cornerRadius: 7, style: .continuous)
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { inside in
            withAnimation(.easeOut(duration: 0.14)) {
                hovering = inside
            }
        }
        .overlay(alignment: .topTrailing) {
            if hovering {
                Text(isActive ? "Close Wingman" : "Open Wingman")
                    .font(.system(size: 12.5, weight: .medium))
                    .foregroundStyle(Color.white)
                    .fixedSize()
                    .padding(.horizontal, 14)
                    .padding(.vertical, 7)
                    .background(Color(hex: 0x16171B), in: Capsule())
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
    @State private var hovering = false

    var body: some View {
        Button(action: action) {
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
            .padding(.vertical, 6)
            .background(
                isActive ? SoteriaTheme.selectedWash : (hovering ? SoteriaTheme.hoverWash : Color.clear),
                in: RoundedRectangle(cornerRadius: 8, style: .continuous)
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hovering = $0 }
    }
}

private struct ProjectFolderRow: View {
    @EnvironmentObject var state: AppState
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let project: ProjectFolder
    @State private var showAllSessions = false
    @State private var hoveringHeader = false

    private var isExpanded: Bool {
        state.expandedProjectRoots.contains(project.root)
    }

    private var displayName: String {
        AppState.displayFolderName(root: project.root, fallback: project.name)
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
                Image(systemName: isExpanded ? "chevron.down" : "chevron.right")
                    .font(.system(size: 9, weight: .semibold))
                    .foregroundStyle(SoteriaTheme.textTertiary)
                    .frame(width: 10)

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
                        Task { await state.createSession(workspaceRoot: project.root) }
                    } label: {
                        Image(systemName: "square.and.pencil")
                            .font(.system(size: 11.5, weight: .medium))
                            .foregroundStyle(SoteriaTheme.textSecondary)
                            .frame(width: 22, height: 22)
                            .background(SoteriaTheme.selectedWash, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
                    }
                    .buttonStyle(.plain)
                    .help("New chat in \(displayName)")
                } else if project.diffAdded > 0 || project.diffRemoved > 0 {
                    HStack(spacing: 3) {
                        if project.diffAdded > 0 {
                            Text("+\(project.diffAdded)")
                                .foregroundStyle(SoteriaTheme.diffAddInk)
                        }
                        if project.diffRemoved > 0 {
                            Text("-\(project.diffRemoved)")
                                .foregroundStyle(SoteriaTheme.diffDelInk)
                        }
                    }
                    .font(.system(size: 10.5, weight: .semibold, design: .monospaced))
                }
            }
            .padding(.horizontal, 9)
            .padding(.vertical, 6)
            .background(
                hoveringHeader ? SoteriaTheme.hoverWash : Color.clear,
                in: RoundedRectangle(cornerRadius: 8, style: .continuous)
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
                        indented: true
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
    let session: SessionItem
    let timestamp: String
    let isSelected: Bool
    let indented: Bool
    let action: () -> Void
    @State private var hovering = false

    private var otherProjects: [ProjectFolder] {
        state.projects.filter { $0.root != session.workspaceRoot }
    }

    var body: some View {
        Button(action: action) {
            HStack(spacing: 6) {
                Text(session.title)
                    .font(.system(size: 12.5, weight: isSelected ? .medium : .regular))
                    .foregroundStyle(isSelected ? SoteriaTheme.textPrimary : SoteriaTheme.textSecondary)
                    .lineLimit(1)
                    .truncationMode(.tail)
                Spacer(minLength: 4)
                if state.approvalSessionIDs.contains(session.id) {
                    Circle()
                        .fill(SoteriaTheme.amber)
                        .frame(width: 6.5, height: 6.5)
                        .help("Waiting for approval")
                } else if state.streamingSessionIDs.contains(session.id) {
                    ProgressView()
                        .controlSize(.mini)
                        .scaleEffect(0.72)
                        .frame(width: 12, height: 12)
                        .help("Soteria is working in this chat")
                } else if !timestamp.isEmpty {
                    Text(timestamp)
                        .font(.system(size: 10.5))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                }
            }
            .padding(.leading, indented ? 28 : 12)
            .padding(.trailing, 10)
            .padding(.vertical, 6)
            .background(
                isSelected ? SoteriaTheme.selectedWash : (hovering ? SoteriaTheme.hoverWash : .clear),
                in: RoundedRectangle(cornerRadius: 8, style: .continuous)
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hovering = $0 }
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
    @Binding var isSidebarVisible: Bool
    var composerFocused: FocusState<Bool>.Binding
    @State private var isCanvasDropTargeted: Bool = false

    var body: some View {
        VStack(spacing: 0) {
            // Minimal unified flush header (44pt height aligned with sidebar and changes pane)
            HStack(spacing: 9) {
                if !isSidebarVisible {
                    Spacer().frame(width: 68)
                    Button {
                        withAnimation(SoteriaTheme.motionStructural) {
                            isSidebarVisible.toggle()
                        }
                    } label: {
                        Image(systemName: "sidebar.left")
                            .font(.system(size: 13))
                            .foregroundStyle(SoteriaTheme.textSecondary)
                            .frame(width: 26, height: 26)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .offset(y: -4)
                }

                if let active = state.activeSession {
                    if let ws = active.workspaceRoot {
                        Image(systemName: "folder")
                            .font(.system(size: 12.5))
                            .foregroundStyle(SoteriaTheme.textSecondary)
                        Text(AppState.displayFolderName(root: ws, fallback: URL(fileURLWithPath: ws).lastPathComponent))
                            .font(.system(size: 13, weight: .medium))
                            .foregroundStyle(SoteriaTheme.textSecondary)
                        Text("/")
                            .foregroundStyle(SoteriaTheme.textTertiary)
                        Text(active.title)
                            .font(.system(size: 13, weight: .semibold))
                            .foregroundStyle(SoteriaTheme.textPrimary)
                            .lineLimit(1)
                        if let branch = state.activeBranch {
                            Text(branch)
                                .font(.system(size: 11, weight: .medium, design: .monospaced))
                                .foregroundStyle(SoteriaTheme.textSecondary)
                                .padding(.horizontal, 8)
                                .padding(.vertical, 2)
                                .background(SoteriaTheme.chipFill, in: Capsule())
                        }
                    } else {
                        Text(active.title)
                            .font(.system(size: 13, weight: .semibold))
                            .foregroundStyle(SoteriaTheme.textPrimary)
                            .lineLimit(1)

                        Button {
                            Task { await state.attachFolderToCurrentChat() }
                        } label: {
                            Text("Add to project")
                                .font(.system(size: 11, weight: .medium))
                                .foregroundStyle(SoteriaTheme.textSecondary)
                                .padding(.horizontal, 8)
                                .padding(.vertical, 3)
                                .background(SoteriaTheme.chipFill, in: Capsule())
                        }
                        .buttonStyle(.plain)
                    }
                } else {
                    Text("New chat")
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(SoteriaTheme.textPrimary)
                }

                Spacer()

                if !state.isStreaming, let app = state.selectedTargetApp {
                    HStack(spacing: 6) {
                        Circle().fill(SoteriaTheme.teal).frame(width: 6, height: 6)
                        Text(app.name)
                            .font(.system(size: 11.5, weight: .medium))
                            .foregroundStyle(SoteriaTheme.teal)
                    }
                    .padding(.horizontal, 9)
                    .padding(.vertical, 4)
                    .background(SoteriaTheme.tealWash, in: Capsule())
                }

                BrowserToolbarToggleButton(engine: state.browser)

                if state.activeSession?.workspaceRoot != nil {
                    Button {
                        withAnimation(SoteriaTheme.motionStructural) {
                            state.showChangesDrawer.toggle()
                            if state.showChangesDrawer {
                                state.showBrowserDrawer = false
                            }
                        }
                        if state.showChangesDrawer {
                            Task { await state.refreshWorkspaceDiff() }
                        }
                    } label: {
                        HStack(spacing: 6) {
                            if let diff = state.workspaceDiff, diff.isGit, (diff.totalAdded > 0 || diff.totalRemoved > 0) {
                                DiffStatBadge(added: diff.totalAdded, removed: diff.totalRemoved)
                            } else {
                                Text("Changes")
                                    .font(.system(size: 12, weight: .medium))
                                    .foregroundStyle(SoteriaTheme.textSecondary)
                            }
                            Image(systemName: "sidebar.right")
                                .font(.system(size: 12.5))
                                .foregroundStyle(state.showChangesDrawer ? SoteriaTheme.teal : SoteriaTheme.textSecondary)
                        }
                        .padding(.horizontal, 8)
                        .padding(.vertical, 4)
                        .background(
                            state.showChangesDrawer ? SoteriaTheme.tealWash : Color.clear,
                            in: RoundedRectangle(cornerRadius: 7, style: .continuous)
                        )
                    }
                    .buttonStyle(.plain)
                    .help("Toggle Project Changes (⌘⇧D)")
                }
            }
            .padding(.horizontal, 16)
            .frame(height: 44)

            Rectangle()
                .fill(SoteriaTheme.hairlineBorder)
                .frame(height: 1)

            // Conversation stream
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
                                EmptyWorkspacePrompt()
                                    .padding(.top, 96)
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
                                        showFooterActions: isEndOfAssistantTurn
                                    )
                                    .padding(.top, idx == 0 ? 0 : (consecutiveAssistant ? 5 : 18))
                                }

                                if state.isStreaming {
                                    let prevWasAssistant = state.messages.last?.role == "assistant"
                                    StreamingTurnView(
                                        text: state.streamingAssistantText,
                                        timeline: state.liveTimeline,
                                        visualBlocks: state.liveVisualBlocks,
                                        runtimeInspection: state.liveRuntimeInspection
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
                        }
                        .frame(maxWidth: SoteriaTheme.readableProseWidth, alignment: .leading)
                        .padding(.horizontal, 28)
                        .padding(.top, 20)
                        .padding(.bottom, 12)
                        .frame(maxWidth: .infinity)
                    }
                    .clipped()
                    .onChange(of: state.messages.count) { _, _ in
                        withAnimation(SoteriaTheme.motionDisclosure) {
                            proxy.scrollTo("bottom-anchor", anchor: .bottom)
                        }
                    }
                    .onChange(of: state.streamingAssistantText) { _, _ in
                        proxy.scrollTo("bottom-anchor", anchor: .bottom)
                    }
                }

            // Short & wide Codex-proportioned floating composer + inline approval dock & floating cards
            ComposerDock(composerFocused: composerFocused)
                .frame(maxWidth: 816)
                .padding(.horizontal, 24)
                .padding(.top, 4)
                .padding(.bottom, 14)
                .zIndex(25)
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
        VStack(spacing: 10) {
            SoteriaBrandMark()
                .frame(width: 40, height: 40)
                .padding(.bottom, 4)

            Text(Self.greetingHeadline(fullName: state.effectiveUserFirstName))
                .font(.system(size: 23, weight: .semibold))
                .foregroundStyle(SoteriaTheme.textPrimary)

            if let ws = state.activeSession?.workspaceRoot {
                Text(AppState.displayFolderName(root: ws, fallback: URL(fileURLWithPath: ws).lastPathComponent))
                    .font(.system(size: 13))
                    .foregroundStyle(SoteriaTheme.textTertiary)
            }
        }
        .frame(maxWidth: .infinity, alignment: .center)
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

    private var isOpen: Bool {
        liveStreaming ? (expanded || tools.count <= 3) : expanded
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 5) {
            Button {
                withAnimation(SoteriaTheme.motion(SoteriaTheme.motionDisclosure, reduceMotion: reduceMotion)) {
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
                        .lineLimit(1)

                    if !isOpen, let latestNote = statusNotes.last {
                        Text("— \(latestNote)")
                            .font(.system(size: 12))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                            .lineLimit(1)
                            .truncationMode(.tail)
                    }

                    Spacer(minLength: 4)

                    Image(systemName: isOpen ? "chevron.down" : "chevron.right")
                        .font(.system(size: 9.5, weight: .semibold))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 6)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(summaryTitle)
            .accessibilityHint("Toggles grouped exploration and tool steps")

            if isOpen {
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(Array(statusNotes.enumerated()), id: \.offset) { _, note in
                        HStack(alignment: .firstTextBaseline, spacing: 7) {
                            Circle()
                                .fill(SoteriaTheme.teal.opacity(0.65))
                                .frame(width: 4.5, height: 4.5)
                                .padding(.leading, 2)
                            Text(note)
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
                        }
                    }
                }
                .padding(.horizontal, 10)
                .padding(.bottom, 7)
            }
        }
        .background(
            SoteriaTheme.well.opacity(0.55),
            in: RoundedRectangle(cornerRadius: 10, style: .continuous)
        )
        .overlay(
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
        )
    }
}

private struct MessageRow: View {
    @EnvironmentObject var state: AppState
    let msg: ChatMessage
    var showHeader: Bool = true
    var showFooterActions: Bool = false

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
                                SoteriaTheme.well,
                                in: RoundedRectangle(cornerRadius: SoteriaTheme.radiusWell, style: .continuous)
                            )
                            .textSelection(.enabled)
                    }
                }
            }
        } else {
            VStack(alignment: .leading, spacing: 7) {
                if showHeader {
                    HStack(spacing: 6) {
                        Image(systemName: "diamond.fill")
                            .font(.system(size: 8.5))
                            .foregroundStyle(SoteriaTheme.teal)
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

                if let inspection = msg.runtimeInspection {
                    RuntimeStatusView(snapshot: state.runtimeInspection ?? inspection, onRefresh: {
                        Task { await state.refreshRuntimeInspection() }
                    })
                }

                if !msg.content.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || (msg.runtimeInspection == nil && !msg.visualBlocks.isEmpty) {
                    MarkdownTranscriptView(
                        markdown: msg.content,
                        visualBlocks: msg.runtimeInspection == nil ? msg.visualBlocks : []
                    )
                }

                if let export = msg.exportAttachment {
                    ExportReadyCard(attachment: export)
                }

                if let err = msg.errorBanner {
                    ProviderErrorCard(
                        rawError: err,
                        onSwitchToSuggestedModel: { suggested in
                            Task { await state.switchToSuggestedModel(suggested) }
                        },
                        onSwitchModel: { state.showModelPicker = true },
                        onEditProvider: { state.openSettings(tab: .accounts) }
                    )
                }

                if showFooterActions && !msg.content.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    AssistantResponseActionBar(
                        messageID: msg.id,
                        content: msg.content,
                        canRegenerate: !state.isStreaming,
                        speech: state.speech,
                        onRegenerate: {
                            Task { await state.regenerateResponse(forMessageID: msg.id) }
                        }
                    )
                    .padding(.top, 2)
                }
            }
        }
    }
}

private struct AssistantResponseActionBar: View {
    let messageID: String
    let content: String
    let canRegenerate: Bool
    @ObservedObject var speech: ResponseSpeechManager
    let onRegenerate: () -> Void

    @State private var copied: Bool = false
    @State private var hoveringCopy: Bool = false
    @State private var hoveringRegenerate: Bool = false
    @State private var hoveringSpeak: Bool = false

    private var isSpeakingThis: Bool {
        speech.speakingMessageID == messageID
    }

    var body: some View {
        HStack(spacing: 4) {
            // Copy response
            Button {
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(content, forType: .string)
                copied = true
                Task { @MainActor in
                    try? await Task.sleep(nanoseconds: 1_600_000_000)
                    copied = false
                }
            } label: {
                Image(systemName: copied ? "checkmark" : "doc.on.doc")
                    .font(.system(size: 12, weight: .regular))
                    .foregroundStyle(copied ? SoteriaTheme.teal : (hoveringCopy ? SoteriaTheme.textPrimary : SoteriaTheme.textTertiary))
                    .frame(width: 26, height: 26)
                    .background(hoveringCopy ? SoteriaTheme.hoverWash : Color.clear, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
            }
            .buttonStyle(.plain)
            .onHover { hoveringCopy = $0 }
            .help(copied ? "Copied" : "Copy response")

            // Regenerate response
            Button(action: onRegenerate) {
                Image(systemName: "arrow.clockwise")
                    .font(.system(size: 12, weight: .regular))
                    .foregroundStyle(hoveringRegenerate ? SoteriaTheme.textPrimary : SoteriaTheme.textTertiary)
                    .frame(width: 26, height: 26)
                    .background(hoveringRegenerate ? SoteriaTheme.hoverWash : Color.clear, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
            }
            .buttonStyle(.plain)
            .disabled(!canRegenerate)
            .opacity(canRegenerate ? 1 : 0.45)
            .onHover { hoveringRegenerate = $0 }
            .help("Regenerate response")

            // Read aloud / dictate response
            Button {
                speech.toggleSpeak(messageID: messageID, markdown: content)
            } label: {
                Image(systemName: isSpeakingThis ? "stop.circle" : "speaker.wave.2")
                    .font(.system(size: 12, weight: .regular))
                    .foregroundStyle(isSpeakingThis ? SoteriaTheme.teal : (hoveringSpeak ? SoteriaTheme.textPrimary : SoteriaTheme.textTertiary))
                    .frame(width: 26, height: 26)
                    .background(
                        (isSpeakingThis ? SoteriaTheme.selectedWash : (hoveringSpeak ? SoteriaTheme.hoverWash : Color.clear)),
                        in: RoundedRectangle(cornerRadius: 6, style: .continuous)
                    )
            }
            .buttonStyle(.plain)
            .onHover { hoveringSpeak = $0 }
            .help(isSpeakingThis ? "Stop reading aloud" : "Read response aloud")
        }
    }
}

private struct StreamingTurnView: View {
    @EnvironmentObject var state: AppState
    let text: String
    let timeline: [TimelineEntry]
    let visualBlocks: [VisualBlock]
    let runtimeInspection: RuntimeInspectionSnapshotModel?

    var body: some View {
        VStack(alignment: .leading, spacing: 7) {
            HStack(spacing: 6) {
                Image(systemName: "diamond.fill")
                    .font(.system(size: 8.5))
                    .foregroundStyle(SoteriaTheme.teal)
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

            if let runtimeInspection {
                RuntimeStatusView(snapshot: runtimeInspection, onRefresh: nil)
            }

            if text.isEmpty && visualBlocks.isEmpty && runtimeInspection == nil && timeline.isEmpty {
                HStack(spacing: 6) {
                    ProgressView().controlSize(.small)
                    Text("Thinking...")
                        .font(.system(size: 13))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                }
            } else if !text.isEmpty || !visualBlocks.isEmpty {
                MarkdownTranscriptView(
                    markdown: text,
                    visualBlocks: runtimeInspection == nil ? visualBlocks : []
                )
            }
        }
        .frame(maxWidth: SoteriaTheme.readableProseWidth, alignment: .leading)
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
        .background(SoteriaTheme.floating, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
        )
    }
}

private struct ComposerDock: View {
    @EnvironmentObject var state: AppState
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    var composerFocused: FocusState<Bool>.Binding
    @State private var selectedSlashIndex: Int = 0
    @State private var hoveringComputer: Bool = false
    @State private var hoveringProject: Bool = false
    @State private var hoveringPlus: Bool = false
    @State private var hoveringPermission: Bool = false
    @State private var hoveringModelPill: Bool = false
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
        case .fullAccess: return SoteriaTheme.vermilion
        case .ask: return SoteriaTheme.amber
        case .allowBasic: return SoteriaTheme.textSecondary
        case .readOnly: return SoteriaTheme.textTertiary
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if let approval = state.pendingApproval {
                InlineApprovalDock(prompt: approval)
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

            // Two-tier short & wide Codex composer: recessed top context shelf + floating input card
            VStack(spacing: 0) {
                // 1. Recessed Top Context Shelf (`This computer` + `Choose project`)
                HStack(spacing: 8) {
                    Button {
                        Task { await state.refreshApps() }
                        withAnimation(SoteriaTheme.motionPill) {
                            state.toggleComposerPopover(.computerTarget)
                        }
                    } label: {
                        HStack(spacing: 5.5) {
                            Image(systemName: state.selectedTargetApp != nil ? "macwindow" : "laptopcomputer")
                                .font(.system(size: 11.5, weight: .medium))
                            Text(state.selectedTargetApp?.name ?? "This computer")
                                .font(.system(size: 12, weight: .medium))
                                .lineLimit(1)
                        }
                        .foregroundStyle(
                            state.selectedTargetApp != nil
                                ? SoteriaTheme.teal
                                : SoteriaTheme.textPrimary
                        )
                        .padding(.horizontal, 9)
                        .padding(.vertical, 4)
                        .background(
                            state.activeComposerPopover == .computerTarget
                                ? SoteriaTheme.selectedWash
                                : (hoveringComputer ? SoteriaTheme.hoverWash : Color.clear),
                            in: Capsule()
                        )
                    }
                    .buttonStyle(.plain)
                    .background(ComposerHitProbeView(key: "trigger-computerTarget", tracker: hitTracker))
                    .onHover { hoveringComputer = $0 }
                    .help("Choose target computer or app window for Computer Use")

                    Button {
                        withAnimation(SoteriaTheme.motionPill) {
                            state.toggleComposerPopover(.projectPicker)
                        }
                    } label: {
                        HStack(spacing: 5.5) {
                            Image(systemName: "folder")
                                .font(.system(size: 11.5, weight: .medium))
                            Text(activeProjectDisplayName ?? "Choose project")
                                .font(.system(size: 12, weight: activeProjectDisplayName != nil ? .medium : .regular))
                                .lineLimit(1)
                        }
                        .foregroundStyle(
                            activeProjectDisplayName != nil
                                ? SoteriaTheme.textPrimary
                                : SoteriaTheme.textTertiary
                        )
                        .padding(.horizontal, 9)
                        .padding(.vertical, 4)
                        .background(
                            state.activeComposerPopover == .projectPicker
                                ? SoteriaTheme.selectedWash
                                : (hoveringProject ? SoteriaTheme.hoverWash : Color.clear),
                            in: Capsule()
                        )
                    }
                    .buttonStyle(.plain)
                    .background(ComposerHitProbeView(key: "trigger-projectPicker", tracker: hitTracker))
                    .onHover { hoveringProject = $0 }
                    .help("Choose or switch project workspace")

                    Spacer(minLength: 8)
                }
                .padding(.horizontal, 12)
                .padding(.top, 5.5)
                .padding(.bottom, 15.5)
                .background(
                    UnevenRoundedRectangle(
                        topLeadingRadius: 15,
                        bottomLeadingRadius: 0,
                        bottomTrailingRadius: 0,
                        topTrailingRadius: 15,
                        style: .continuous
                    )
                    .fill(SoteriaTheme.well)
                )
                .overlay(
                    UnevenRoundedRectangle(
                        topLeadingRadius: 15,
                        bottomLeadingRadius: 0,
                        bottomTrailingRadius: 0,
                        topTrailingRadius: 15,
                        style: .continuous
                    )
                    .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
                )
                .padding(.horizontal, 18)
                .padding(.bottom, -10)
                .zIndex(1)

                // 2. Main Short & Wide Composer Card
                VStack(alignment: .leading, spacing: 10) {
                    if !state.pendingAttachments.isEmpty {
                        ComposerAttachmentStrip()
                            .environmentObject(state)
                            .transition(.opacity.combined(with: .move(edge: .top)))
                    }

                    TextField("Ask anything, or type / for commands...", text: $state.draftPrompt, axis: .vertical)
                        .textFieldStyle(.plain)
                        .font(.system(size: 14.5))
                        .foregroundStyle(SoteriaTheme.textPrimary)
                        .lineLimit(1...7)
                        .frame(minHeight: 24, alignment: .topLeading)
                        .focused(composerFocused)
                        .onChange(of: state.draftPrompt) { _, _ in
                            selectedSlashIndex = 0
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
                                withAnimation(SoteriaTheme.motionTactile) {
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
                        .onSubmit {
                            if state.pendingApproval != nil && state.draftPrompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                                Task { await state.respondToApproval(choice: "allow_once") }
                                return
                            }
                            if !matchingSlashCommands.isEmpty && !state.draftPrompt.contains(" ") {
                                let idx = min(selectedSlashIndex, matchingSlashCommands.count - 1)
                                let cmd = matchingSlashCommands[idx]
                                if cmd.slash == state.draftPrompt.trimmingCharacters(in: .whitespaces) || cmd.arguments.isEmpty {
                                    Task { await state.executeSlashCommand(cmd.slash) }
                                    return
                                }
                                state.draftPrompt = "\(cmd.slash) "
                                return
                            }
                            let mods = NSEvent.modifierFlags
                            if state.sendOnCommandEnter {
                                if mods.contains(.command) {
                                    Task { await state.sendDraft() }
                                }
                            } else if !mods.contains(.shift) {
                                Task { await state.sendDraft() }
                            }
                        }

                    // Bottom toolbar: Left [+ Add, Approval Policy] | Right [Model Effort, Mic, Send]
                    HStack(spacing: 8) {
                        HStack(spacing: 6) {
                            Button {
                                withAnimation(SoteriaTheme.motionPill) {
                                    state.toggleComposerPopover(.addMenu)
                                }
                            } label: {
                                Image(systemName: "plus")
                                    .font(.system(size: 14, weight: .medium))
                                    .foregroundStyle(SoteriaTheme.textPrimary)
                                    .frame(width: 28, height: 28)
                                    .background(
                                        state.activeComposerPopover == .addMenu
                                            ? SoteriaTheme.selectedWash
                                            : (hoveringPlus ? SoteriaTheme.hoverWash : Color.clear),
                                        in: Circle()
                                    )
                            }
                            .buttonStyle(.plain)
                            .background(ComposerHitProbeView(key: "trigger-addMenu", tracker: hitTracker))
                            .onHover { hoveringPlus = $0 }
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
                                withAnimation(SoteriaTheme.motionPill) {
                                    state.toggleComposerPopover(.approvalPolicy)
                                }
                            } label: {
                                Text(state.permissionMode.shortLabel)
                                    .font(.system(size: 12.5, weight: .medium))
                                    .foregroundStyle(permissionLabelColor)
                                    .lineLimit(1)
                                    .padding(.horizontal, 10)
                                    .padding(.vertical, 5)
                                    .background(
                                        state.activeComposerPopover == .approvalPolicy
                                            ? (state.permissionMode == .fullAccess ? SoteriaTheme.vermilionWash : SoteriaTheme.selectedWash)
                                            : (hoveringPermission ? SoteriaTheme.hoverWash : Color.clear),
                                        in: Capsule()
                                    )
                            }
                            .buttonStyle(.plain)
                            .background(ComposerHitProbeView(key: "trigger-approvalPolicy", tracker: hitTracker))
                            .onHover { hoveringPermission = $0 }
                            .help("\(state.permissionMode.title): \(state.permissionMode.subtitle)")
                        }

                        Spacer(minLength: 10)

                        // RIGHT CLUSTER: Clean `[ Model  Effort ]` pill, Mic, Circular Send
                        HStack(spacing: 7) {
                            Button {
                                withAnimation(SoteriaTheme.motionPill) {
                                    state.toggleComposerPopover(.modelEffort)
                                }
                            } label: {
                                HStack(spacing: 5.5) {
                                    Text(state.activeModelLabel)
                                        .font(.system(size: 12.5, weight: .medium))
                                        .foregroundStyle(SoteriaTheme.textPrimary)
                                        .lineLimit(1)

                                    if !state.activeSupportedEfforts.isEmpty {
                                        let isOff = AppState.isOffEffort(state.activeEffort)
                                        let fraction = EffortColorRamp.normalizedFraction(
                                            for: state.activeEffort,
                                            in: state.activeSupportedEfforts
                                        )
                                        Text(AppState.formatEffortLabel(state.activeEffort))
                                            .font(.system(size: 12.5, weight: .medium))
                                            .foregroundStyle(
                                                isOff
                                                    ? SoteriaTheme.textTertiary
                                                    : EffortColorRamp.labelColor(fraction: fraction, isOff: false)
                                            )
                                            .lineLimit(1)
                                    }
                                }
                                .padding(.horizontal, 11)
                                .padding(.vertical, 5.5)
                                .background(
                                    state.activeComposerPopover == .modelEffort
                                        ? SoteriaTheme.selectedWash
                                        : (hoveringModelPill ? SoteriaTheme.hoverWash : SoteriaTheme.well.opacity(0.65)),
                                    in: Capsule()
                                )
                            }
                            .buttonStyle(.plain)
                            .background(ComposerHitProbeView(key: "trigger-modelEffort", tracker: hitTracker))
                            .onHover { hoveringModelPill = $0 }
                            .help("Switch model and reasoning effort (/model)")

                            Button {
                                state.toggleVoiceDictation()
                            } label: {
                                Image(systemName: state.isDictating ? "waveform" : "mic")
                                    .font(.system(size: 13.5, weight: state.isDictating ? .semibold : .regular))
                                    .foregroundStyle(state.isDictating ? SoteriaTheme.vermilion : SoteriaTheme.textSecondary)
                                    .frame(width: 28, height: 28)
                                    .background(
                                        state.isDictating ? SoteriaTheme.vermilionWash : Color.clear,
                                        in: Circle()
                                    )
                            }
                            .buttonStyle(.plain)
                            .soteriaInteractiveHover(cornerRadius: 14)
                            .help(state.isDictating ? "Stop voice input" : "Voice input")

                            let canSend = state.composerSendGuard.canSend
                            Button {
                                state.dismissComposerPopovers()
                                if state.isStreaming {
                                    Task { await state.cancelActiveTurn() }
                                } else {
                                    Task { await state.sendDraft() }
                                }
                            } label: {
                                Image(systemName: state.isStreaming ? "stop.fill" : "arrow.up")
                                    .font(.system(size: 12.5, weight: .semibold))
                                    .foregroundStyle(
                                        (state.isStreaming || canSend) ? SoteriaTheme.invertedInk : SoteriaTheme.textTertiary
                                    )
                                    .frame(width: 30, height: 30)
                                    .background(
                                        state.isStreaming
                                            ? SoteriaTheme.vermilion
                                            : (canSend ? SoteriaTheme.teal : SoteriaTheme.chipFill),
                                        in: Circle()
                                    )
                            }
                            .buttonStyle(.plain)
                            .disabled(!state.isStreaming && !canSend)
                            .help(state.isStreaming ? "Stop (⌘.)" : (state.sendOnCommandEnter ? "Send (⌘↩)" : "Send (↩)"))
                        }
                    }
                }
                .padding(.horizontal, 16)
                .padding(.top, 12)
                .padding(.bottom, 10)
                .frame(minHeight: 82, alignment: .top)
                .background(SoteriaTheme.floating)
                .background(
                    ComposerPasteMonitor(
                        isFocused: composerFocused.wrappedValue,
                        onInterceptPaste: { state.ingestClipboardPaste(.general) }
                    )
                )
                .overlay(
                    RoundedRectangle(cornerRadius: SoteriaTheme.radiusComposer, style: .continuous)
                        .strokeBorder(
                            isComposerDropTargeted
                                ? Color(nsColor: .controlAccentColor).opacity(0.75)
                                : SoteriaTheme.hairlineBorder,
                            lineWidth: isComposerDropTargeted ? 1.5 : 1
                        )
                )
                .softSquircleElevation(radius: SoteriaTheme.radiusComposer, shadowRadius: 20, yOffset: 6)
                .onDrop(of: AttachmentDropHandler.supportedTypes, isTargeted: $isComposerDropTargeted) { providers in
                    AttachmentDropHandler.handleDrop(providers: providers, into: state)
                }
                .zIndex(10)
            }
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
            .background(SoteriaTheme.floating)
            .overlay(
                RoundedRectangle(cornerRadius: 18, style: .continuous)
                    .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
            )
            .clipShape(RoundedRectangle(cornerRadius: 18, style: .continuous))
            .shadow(color: Color.black.opacity(colorScheme == .dark ? 0.36 : 0.12), radius: 22, x: 0, y: 8)
            .shadow(color: Color.black.opacity(colorScheme == .dark ? 0.20 : 0.05), radius: 3, x: 0, y: 1)
    }
}

/// Floating Approval Policy Card (Reference Image 3: "How should Soteria actions be approved?")
private struct ComposerApprovalPolicyCard: View {
    @EnvironmentObject var state: AppState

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
                        NSHapticFeedbackManager.defaultPerformer.perform(.alignment, performanceTime: .default)
                        Task {
                            await state.setPermissionMode(option)
                        }
                        withAnimation(SoteriaTheme.motionTactile) {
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
                in: RoundedRectangle(cornerRadius: 10, style: .continuous)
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
                    icon: "stethoscope",
                    iconTint: SoteriaTheme.textSecondary,
                    title: "Runtime status",
                    subtitle: "Permissions & readiness"
                ) {
                    state.dismissComposerPopovers()
                    state.showRuntimeStatusSheet = true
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
                        iconTint: Color(hex: 0x0EAFA2),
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
                in: RoundedRectangle(cornerRadius: 9, style: .continuous)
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
        let accent = parsed.isCancelled ? SoteriaTheme.textSecondary : SoteriaTheme.vermilion
        let bg = parsed.isCancelled ? SoteriaTheme.well : SoteriaTheme.vermilionWash
        let border = parsed.isCancelled ? SoteriaTheme.hairlineBorder : SoteriaTheme.vermilion.opacity(0.22)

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
        .background(bg, in: RoundedRectangle(cornerRadius: SoteriaTheme.radiusWell, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: SoteriaTheme.radiusWell, style: .continuous)
                .strokeBorder(border, lineWidth: 1)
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
            SoteriaTheme.vermilionWash,
            in: RoundedRectangle(cornerRadius: SoteriaTheme.radiusWell, style: .continuous)
        )
        .overlay(
            RoundedRectangle(cornerRadius: SoteriaTheme.radiusWell, style: .continuous)
                .strokeBorder(SoteriaTheme.vermilion.opacity(0.18), lineWidth: 1)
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
            Entry(id: "runtime", icon: "gauge.with.dots.needle.33percent", title: "Inspect Runtime Status", subtitle: "Permissions and capabilities", shortcut: "⌘⇧I") {
                dismiss(); state.showRuntimeStatusSheet = true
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

    public static func makeGlyphPath(in rect: CGRect, flipY: Bool = false) -> CGPath {
        let sx = rect.width / 100.0
        let sy = rect.height / 100.0
        func pt(_ x: CGFloat, _ y: CGFloat) -> CGPoint {
            let py = flipY ? (100.0 - y) : y
            return CGPoint(x: rect.minX + x * sx, y: rect.minY + py * sy)
        }

        // Upper interlocked isometric hex prism blade
        let upper = CGMutablePath()
        upper.move(to: pt(50, 6))
        upper.addLine(to: pt(88, 28))
        upper.addLine(to: pt(88, 48))
        upper.addLine(to: pt(72, 39))
        upper.addLine(to: pt(72, 35))
        upper.addLine(to: pt(50, 22))
        upper.addLine(to: pt(28, 35))
        upper.addLine(to: pt(56, 51))
        upper.addLine(to: pt(40, 60))
        upper.addLine(to: pt(12, 44))
        upper.addLine(to: pt(12, 28))
        upper.closeSubpath()

        // Lower 180°-symmetric isometric hex prism blade
        let lower = CGMutablePath()
        lower.move(to: pt(50, 94))
        lower.addLine(to: pt(12, 72))
        lower.addLine(to: pt(12, 52))
        lower.addLine(to: pt(28, 61))
        lower.addLine(to: pt(28, 65))
        lower.addLine(to: pt(50, 78))
        lower.addLine(to: pt(72, 65))
        lower.addLine(to: pt(44, 49))
        lower.addLine(to: pt(60, 40))
        lower.addLine(to: pt(88, 56))
        lower.addLine(to: pt(88, 72))
        lower.closeSubpath()

        return upper.union(lower)
    }

    public static func menuBarTemplateImage(size: CGFloat = 17) -> NSImage {
        let image = NSImage(size: NSSize(width: size, height: size), flipped: false) { bounds in
            guard let ctx = NSGraphicsContext.current?.cgContext else { return false }
            ctx.addPath(makeGlyphPath(in: bounds.insetBy(dx: 0.5, dy: 0.5), flipY: true))
            ctx.setFillColor(NSColor.black.cgColor)
            ctx.fillPath()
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
            Path(Self.makeGlyphPath(in: frame, flipY: false))
                .fill(SoteriaTheme.textPrimary)
        }
        .accessibilityLabel("Soteria")
    }
}
