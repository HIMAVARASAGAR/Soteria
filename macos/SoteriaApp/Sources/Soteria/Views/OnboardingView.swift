import AVFoundation
import Speech
import SwiftUI

public struct OnboardingProfileInput: Equatable, Sendable {
    public var preferredName: String
    public var role: String
    public var workspaceFocuses: [String]
    public var stackNote: String

    public init(
        preferredName: String = "",
        role: String = "",
        workspaceFocuses: [String] = [],
        stackNote: String = ""
    ) {
        self.preferredName = preferredName
        self.role = role
        self.workspaceFocuses = workspaceFocuses
        self.stackNote = stackNote
    }

    /// Produces structured `(category, fact)` pairs to seed `~/.soteria/memories/MEMORY.md`.
    public func memorySeedEntries() -> [(category: String, fact: String)] {
        var entries: [(String, String)] = []
        let name = preferredName.trimmingCharacters(in: .whitespacesAndNewlines)
        if !name.isEmpty {
            entries.append(("identity_preferences", "Name: \(name)"))
        }
        let trimmedRole = role.trimmingCharacters(in: .whitespacesAndNewlines)
        if !trimmedRole.isEmpty {
            entries.append(("identity_preferences", "Role: \(trimmedRole)"))
        }
        let focuses = workspaceFocuses
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            .filter { !$0.isEmpty }
        if !focuses.isEmpty {
            entries.append(("working_style", "Primary focus: \(focuses.joined(separator: ", "))"))
        }
        let stack = stackNote.trimmingCharacters(in: .whitespacesAndNewlines)
        if !stack.isEmpty {
            entries.append(("environment_tools", "Primary stack & tools: \(stack)"))
        }
        return entries
    }
}

/// Calm, native macOS 3-step first-run onboarding sheet (~540×460).
/// Seeds `~/.soteria/memories/MEMORY.md` on completion and polls live macOS permissions
/// without nagging or trapping the user.
struct OnboardingView: View {
    @EnvironmentObject var state: AppState
    @Environment(\.dismiss) private var dismiss

    @State private var step: Int = 0
    @State private var preferredName: String = ""
    @State private var selectedRole: String = "Developer"
    @State private var selectedFocuses: Set<String> = ["Code & Repositories"]
    @State private var stackNote: String = ""
    @State private var isFinishing: Bool = false
    @FocusState private var nameFieldFocused: Bool
    @FocusState private var stackFieldFocused: Bool

    private static let roles = ["Developer", "Student", "Researcher", "Designer", "Other"]
    private static let focuses = [
        "Code & Repositories",
        "Terminal & Systems",
        "Research & Writing",
        "Desktop Workflows",
    ]

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            headerBar

            Rectangle()
                .fill(SoteriaTheme.hairlineBorder)
                .frame(height: 1)

            ZStack {
                switch step {
                case 0:
                    aboutYouStep
                        .transition(.asymmetric(
                            insertion: .move(edge: .trailing).combined(with: .opacity),
                            removal: .move(edge: .leading).combined(with: .opacity)
                        ))
                case 1:
                    howYouWorkStep
                        .transition(.asymmetric(
                            insertion: .move(edge: .trailing).combined(with: .opacity),
                            removal: .move(edge: .leading).combined(with: .opacity)
                        ))
                default:
                    permissionsStep
                        .transition(.asymmetric(
                            insertion: .move(edge: .trailing).combined(with: .opacity),
                            removal: .move(edge: .leading).combined(with: .opacity)
                        ))
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .padding(.horizontal, 32)
            .padding(.vertical, 26)
            .animation(.spring(response: 0.28, dampingFraction: 0.86), value: step)

            Rectangle()
                .fill(SoteriaTheme.hairlineBorder)
                .frame(height: 1)

            footerBar
        }
        .frame(width: 540, height: 460)
        .background(SoteriaTheme.canvas)
        .onAppear {
            if preferredName.isEmpty {
                let existing = state.preferredUserName.trimmingCharacters(in: .whitespacesAndNewlines)
                if !existing.isEmpty {
                    preferredName = existing
                } else {
                    let first = NSFullUserName()
                        .trimmingCharacters(in: .whitespacesAndNewlines)
                        .split(separator: " ")
                        .first
                        .map(String.init) ?? ""
                    if !first.isEmpty && first.count <= 20 && first.allSatisfy({ $0.isLetter || $0 == "-" }) {
                        preferredName = first
                    }
                }
            }
            state.privacy.refresh()
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.1) {
                nameFieldFocused = true
            }
        }
        .onChange(of: step) { _, next in
            if next == 0 {
                nameFieldFocused = true
            } else if next == 1 {
                stackFieldFocused = true
            } else if next == 2 {
                state.privacy.startPolling()
            }
        }
        .onDisappear {
            state.privacy.stopPolling()
        }
    }

    // MARK: - Header & Footer

    private var headerBar: some View {
        HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 2) {
                Text(stepTitle)
                    .font(.system(size: 16, weight: .semibold))
                    .foregroundStyle(SoteriaTheme.textPrimary)
                Text(stepSubtitle)
                    .font(.system(size: 12))
                    .foregroundStyle(SoteriaTheme.textTertiary)
            }
            Spacer()
            HStack(spacing: 6) {
                ForEach(0..<3, id: \.self) { idx in
                    Circle()
                        .fill(idx == step ? SoteriaTheme.textPrimary : SoteriaTheme.hairlineBorder)
                        .frame(width: 6, height: 6)
                }
            }
            .accessibilityLabel("Step \(step + 1) of 3")
        }
        .padding(.horizontal, 32)
        .frame(height: 62)
    }

    private var footerBar: some View {
        HStack(spacing: 10) {
            if step > 0 {
                Button("Back") {
                    withAnimation(.spring(response: 0.28, dampingFraction: 0.86)) {
                        step -= 1
                    }
                }
                .buttonStyle(SoteriaSecondaryButtonStyle())
            } else {
                Button("Skip") {
                    Task { await finishOnboarding(seedProfile: false) }
                }
                .buttonStyle(.plain)
                .font(.system(size: 12.5, weight: .medium))
                .foregroundStyle(SoteriaTheme.textTertiary)
                .keyboardShortcut(.cancelAction)
            }

            Spacer()

            if step < 2 {
                Button("Continue") {
                    withAnimation(.spring(response: 0.28, dampingFraction: 0.86)) {
                        step += 1
                    }
                }
                .buttonStyle(SoteriaPrimaryButtonStyle())
                .keyboardShortcut(.defaultAction)
            } else {
                Button(isFinishing ? "Finishing…" : "Finish") {
                    Task { await finishOnboarding(seedProfile: true) }
                }
                .buttonStyle(SoteriaPrimaryButtonStyle())
                .keyboardShortcut(.defaultAction)
                .disabled(isFinishing)
            }
        }
        .padding(.horizontal, 32)
        .frame(height: 58)
    }

    private var stepTitle: String {
        switch step {
        case 0: return "About You"
        case 1: return "How You Work"
        default: return "macOS Permissions"
        }
    }

    private var stepSubtitle: String {
        switch step {
        case 0: return "Personalizes greetings and seeds your local memory profile."
        case 1: return "Saved locally to ~/.soteria/memories/MEMORY.md. Editable anytime."
        default: return "Optional system access for desktop control and voice dictation."
        }
    }

    // MARK: - Step 1: About You

    private var aboutYouStep: some View {
        VStack(alignment: .leading, spacing: 24) {
            VStack(alignment: .leading, spacing: 8) {
                Text("Preferred name")
                    .font(.system(size: 12.5, weight: .medium))
                    .foregroundStyle(SoteriaTheme.textSecondary)

                TextField("Your name", text: $preferredName)
                    .textFieldStyle(.plain)
                    .font(.system(size: 14))
                    .foregroundStyle(SoteriaTheme.textPrimary)
                    .focused($nameFieldFocused)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 9)
                    .background(SoteriaTheme.floating, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: 8, style: .continuous)
                            .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
                    )
            }

            VStack(alignment: .leading, spacing: 10) {
                Text("Role")
                    .font(.system(size: 12.5, weight: .medium))
                    .foregroundStyle(SoteriaTheme.textSecondary)

                HStack(spacing: 8) {
                    ForEach(Self.roles, id: \.self) { role in
                        let selected = selectedRole == role
                        Button {
                            selectedRole = role
                        } label: {
                            Text(role)
                                .font(.system(size: 12.5, weight: selected ? .semibold : .medium))
                                .foregroundStyle(selected ? SoteriaTheme.textPrimary : SoteriaTheme.textSecondary)
                                .padding(.horizontal, 12)
                                .padding(.vertical, 7)
                                .background(
                                    selected ? SoteriaTheme.selectedWash : SoteriaTheme.floating,
                                    in: RoundedRectangle(cornerRadius: 7, style: .continuous)
                                )
                                .overlay(
                                    RoundedRectangle(cornerRadius: 7, style: .continuous)
                                        .strokeBorder(
                                            selected ? SoteriaTheme.textPrimary.opacity(0.28) : SoteriaTheme.hairlineBorder,
                                            lineWidth: 1
                                        )
                                )
                        }
                        .buttonStyle(.plain)
                    }
                }
            }

            Spacer(minLength: 0)
        }
    }

    // MARK: - Step 2: How You Work

    private var howYouWorkStep: some View {
        VStack(alignment: .leading, spacing: 24) {
            VStack(alignment: .leading, spacing: 10) {
                Text("Primary workspace focus")
                    .font(.system(size: 12.5, weight: .medium))
                    .foregroundStyle(SoteriaTheme.textSecondary)

                LazyVGrid(
                    columns: [GridItem(.flexible(), spacing: 10), GridItem(.flexible(), spacing: 10)],
                    spacing: 10
                ) {
                    ForEach(Self.focuses, id: \.self) { focus in
                        let selected = selectedFocuses.contains(focus)
                        Button {
                            if selected {
                                selectedFocuses.remove(focus)
                            } else {
                                selectedFocuses.insert(focus)
                            }
                        } label: {
                            HStack(spacing: 8) {
                                Image(systemName: selected ? "checkmark" : "plus")
                                    .font(.system(size: 10.5, weight: .semibold))
                                    .foregroundStyle(selected ? SoteriaTheme.textPrimary : SoteriaTheme.textTertiary)
                                    .frame(width: 14)
                                Text(focus)
                                    .font(.system(size: 12.5, weight: selected ? .semibold : .medium))
                                    .foregroundStyle(selected ? SoteriaTheme.textPrimary : SoteriaTheme.textSecondary)
                                    .lineLimit(1)
                                Spacer(minLength: 0)
                            }
                            .padding(.horizontal, 12)
                            .padding(.vertical, 10)
                            .background(
                                selected ? SoteriaTheme.selectedWash : SoteriaTheme.floating,
                                in: RoundedRectangle(cornerRadius: 8, style: .continuous)
                            )
                            .overlay(
                                RoundedRectangle(cornerRadius: 8, style: .continuous)
                                    .strokeBorder(
                                        selected ? SoteriaTheme.textPrimary.opacity(0.28) : SoteriaTheme.hairlineBorder,
                                        lineWidth: 1
                                    )
                            )
                        }
                        .buttonStyle(.plain)
                    }
                }
            }

            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 6) {
                    Text("Primary stack or tools")
                        .font(.system(size: 12.5, weight: .medium))
                        .foregroundStyle(SoteriaTheme.textSecondary)
                    Text("Optional")
                        .font(.system(size: 11))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                }

                TextField("Rust, Swift, Python", text: $stackNote)
                    .textFieldStyle(.plain)
                    .font(.system(size: 13.5))
                    .foregroundStyle(SoteriaTheme.textPrimary)
                    .focused($stackFieldFocused)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 9)
                    .background(SoteriaTheme.floating, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: 8, style: .continuous)
                            .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
                    )
            }

            Spacer(minLength: 0)
        }
    }

    // MARK: - Step 3: macOS Permissions

    private var permissionsStep: some View {
        VStack(alignment: .leading, spacing: 16) {
            VStack(spacing: 0) {
                onboardingPermissionRow(
                    icon: "hand.point.up.left",
                    title: "Accessibility",
                    detail: "Allows Wingman to click and type in macOS apps.",
                    granted: state.privacy.accessibilityGranted,
                    onGrant: { state.privacy.requestAccessibility() }
                )

                Rectangle()
                    .fill(SoteriaTheme.hairlineBorder)
                    .frame(height: 1)

                onboardingPermissionRow(
                    icon: "rectangle.dashed.badge.record",
                    title: "Screen Recording",
                    detail: "Allows Wingman to inspect active app windows.",
                    granted: state.privacy.screenRecordingGranted,
                    onGrant: { state.privacy.requestScreenRecording() }
                )

                Rectangle()
                    .fill(SoteriaTheme.hairlineBorder)
                    .frame(height: 1)

                onboardingPermissionRow(
                    icon: "mic",
                    title: "Microphone & Speech",
                    detail: micSpeechDetail,
                    granted: state.privacy.microphoneAndSpeechGranted,
                    onGrant: { state.privacy.requestMicrophoneAndSpeech() }
                )
            }
            .background(SoteriaTheme.floating, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: 10, style: .continuous)
                    .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
            )

            Text("You can skip any permission now and grant it later in Settings → Apps & Privacy.")
                .font(.system(size: 11.5))
                .foregroundStyle(SoteriaTheme.textTertiary)

            Spacer(minLength: 0)
        }
    }

    private var micSpeechDetail: String {
        let micOK = state.privacy.microphoneStatus == .authorized
        let speechOK = state.privacy.speechRecognitionStatus == .authorized
        if micOK && !speechOK {
            return "Microphone granted — grant Speech Recognition for dictation."
        }
        if !micOK && speechOK {
            return "Speech Recognition granted — grant Microphone for voice input."
        }
        return "Used only when you trigger voice dictation or the Wingman orb."
    }

    private func onboardingPermissionRow(
        icon: String,
        title: String,
        detail: String,
        granted: Bool,
        onGrant: @escaping () -> Void
    ) -> some View {
        HStack(spacing: 12) {
            Image(systemName: icon)
                .font(.system(size: 14, weight: .medium))
                .foregroundStyle(SoteriaTheme.textSecondary)
                .frame(width: 22)

            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                    .font(.system(size: 13.5, weight: .medium))
                    .foregroundStyle(SoteriaTheme.textPrimary)
                Text(detail)
                    .font(.system(size: 11.5))
                    .foregroundStyle(SoteriaTheme.textTertiary)
                    .lineLimit(2)
            }

            Spacer(minLength: 10)

            if granted {
                HStack(spacing: 4) {
                    Image(systemName: "checkmark.circle.fill")
                        .font(.system(size: 12, weight: .semibold))
                    Text("Granted")
                        .font(.system(size: 12, weight: .medium))
                }
                .foregroundStyle(SoteriaTheme.success)
                .accessibilityLabel("\(title) granted")
            } else {
                Button("Grant", action: onGrant)
                    .buttonStyle(SoteriaSecondaryButtonStyle())
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 13)
    }

    private func finishOnboarding(seedProfile: Bool) async {
        isFinishing = true
        defer { isFinishing = false }
        if seedProfile {
            let orderedFocuses = Self.focuses.filter { selectedFocuses.contains($0) }
            let profile = OnboardingProfileInput(
                preferredName: preferredName,
                role: selectedRole,
                workspaceFocuses: orderedFocuses,
                stackNote: stackNote
            )
            await state.completeOnboarding(profile: profile)
        } else {
            await state.completeOnboarding(profile: nil)
        }
        dismiss()
    }
}
