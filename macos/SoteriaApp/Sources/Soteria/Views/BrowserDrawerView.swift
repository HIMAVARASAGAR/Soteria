import AppKit
import SwiftUI
import WebKit

struct EmbeddedWebViewRepresentable: NSViewRepresentable {
    let webView: WKWebView

    func makeNSView(context: Context) -> WKWebView {
        webView
    }

    func updateNSView(_ nsView: WKWebView, context: Context) {
        // Live WKWebView is owned and updated by EmbeddedBrowserEngine.
    }
}

struct BrowserDrawerView: View {
    @EnvironmentObject var state: AppState
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @ObservedObject var engine: EmbeddedBrowserEngine
    var embeddedInInspector: Bool = false
    @State private var urlDraft: String = ""
    @State private var isEditingURL: Bool = false

    var body: some View {
        VStack(spacing: 0) {
            // Top bar: navigation, URL field, clear cookies, agent pulse, close
            HStack(spacing: 8) {
                HStack(spacing: 4) {
                    Button {
                        SoteriaHaptics.alignment()
                        engine.goBack()
                    } label: {
                        Image(systemName: "chevron.left")
                            .font(.system(size: 11.5, weight: .semibold))
                            .foregroundStyle(engine.canGoBack ? SoteriaTheme.textPrimary : SoteriaTheme.textTertiary.opacity(0.45))
                            .frame(width: 24, height: 24)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(TactileButtonStyle(cornerRadius: 8, hoverFill: SoteriaTheme.hoverWash, pressedScale: 0.94))
                    .disabled(!engine.canGoBack)
                    .help("Back")

                    Button {
                        SoteriaHaptics.alignment()
                        engine.goForward()
                    } label: {
                        Image(systemName: "chevron.right")
                            .font(.system(size: 11.5, weight: .semibold))
                            .foregroundStyle(engine.canGoForward ? SoteriaTheme.textPrimary : SoteriaTheme.textTertiary.opacity(0.45))
                            .frame(width: 24, height: 24)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(TactileButtonStyle(cornerRadius: 8, hoverFill: SoteriaTheme.hoverWash, pressedScale: 0.94))
                    .disabled(!engine.canGoForward)
                    .help("Forward")

                    Button {
                        SoteriaHaptics.alignment()
                        engine.reloadOrStop()
                    } label: {
                        Image(systemName: engine.isLoading ? "xmark" : "arrow.clockwise")
                            .font(.system(size: 11.5, weight: .medium))
                            .foregroundStyle(SoteriaTheme.textSecondary)
                            .frame(width: 24, height: 24)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(TactileButtonStyle(cornerRadius: 8, hoverFill: SoteriaTheme.hoverWash, pressedScale: 0.94))
                    .help(engine.isLoading ? "Stop loading" : "Reload")
                }

                // URL bar
                HStack(spacing: 8) {
                    if engine.isAgentBrowsing {
                        Image(systemName: "circle.fill")
                            .font(.system(size: 6.5))
                            .foregroundStyle(SoteriaTheme.teal)
                            .symbolEffect(.pulse, options: .repeating, isActive: !reduceMotion)
                            .frame(width: 12, height: 12)
                    } else {
                        Image(systemName: "globe")
                            .font(.system(size: 10.5))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                    }

                    TextField("Enter URL or search…", text: $urlDraft, onEditingChanged: { editing in
                        isEditingURL = editing
                    }, onCommit: {
                        engine.navigateFromUser(urlDraft)
                    })
                    .textFieldStyle(.plain)
                    .font(.system(size: 11.5, design: .monospaced))
                    .foregroundStyle(SoteriaTheme.textPrimary)
                }
                .padding(.horizontal, 8)
                .padding(.vertical, 4)
                .background(SoteriaTheme.floating, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .strokeBorder(
                            engine.isAgentBrowsing ? SoteriaTheme.teal.opacity(0.45) : SoteriaTheme.hairlineBorder,
                            lineWidth: 1
                        )
                )

                Button {
                    SoteriaHaptics.alignment()
                    Task {
                        await engine.clearSession()
                        state.showToast("Cleared browser cookies & session")
                    }
                } label: {
                    Text("Clear cookies")
                        .font(.system(size: 11, weight: .medium))
                        .foregroundStyle(SoteriaTheme.textSecondary)
                        .padding(.horizontal, 8)
                        .padding(.vertical, 4)
                        .background(SoteriaTheme.chipFill, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                        .overlay(
                            RoundedRectangle(cornerRadius: 8, style: .continuous)
                                .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
                        )
                }
                .buttonStyle(TactileButtonStyle(cornerRadius: 8, hoverFill: SoteriaTheme.hoverWash, pressedScale: 0.96))
                .help("Clear embedded browser cookies and website data")

                if !embeddedInInspector {
                    Button {
                        withAnimation(SoteriaMotion.resolve(SoteriaMotion.gentle, reduceMotion: reduceMotion)) {
                            state.showBrowserDrawer = false
                        }
                    } label: {
                        Image(systemName: "xmark")
                            .font(.system(size: 11, weight: .semibold))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                            .frame(width: 24, height: 24)
                            .contentShape(Rectangle())
                    }
                    .buttonStyle(TactileButtonStyle(cornerRadius: 8, hoverFill: SoteriaTheme.hoverWash, pressedScale: 0.94))
                    .help("Close Browser Drawer")
                }
            }
            .padding(.horizontal, 12)
            .frame(height: 44)
            .background(SoteriaTheme.sidebar)

            Rectangle()
                .fill(SoteriaTheme.hairlineBorder)
                .frame(height: 1)

            // Agent activity bar when actively searching or reading
            if engine.isAgentBrowsing, let action = engine.activeAgentAction {
                HStack(spacing: 8) {
                    ProgressView()
                        .controlSize(.mini)
                    Text(action)
                        .font(.system(size: 11.5, weight: .medium))
                        .foregroundStyle(SoteriaTheme.teal)
                        .lineLimit(1)
                        .truncationMode(.tail)
                    Spacer()
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 6)
                .background(SoteriaTheme.tealWash)

                Rectangle()
                    .fill(SoteriaTheme.hairlineBorder)
                    .frame(height: 1)
            }

            // CAPTCHA / human verification takeover banner
            if engine.challengeRequired {
                HStack(alignment: .center, spacing: 8) {
                    Image(systemName: "hand.raised.fill")
                        .font(.system(size: 12))
                        .foregroundStyle(SoteriaTheme.amber)
                    VStack(alignment: .leading, spacing: 1) {
                        Text("Verification required")
                            .font(.system(size: 11.5, weight: .semibold))
                            .foregroundStyle(SoteriaTheme.textPrimary)
                        Text("Complete the CAPTCHA or sign-in below; cookies are saved automatically.")
                            .font(.system(size: 10.5))
                            .foregroundStyle(SoteriaTheme.textSecondary)
                            .lineLimit(2)
                    }
                    Spacer()
                    Button("Done") {
                        engine.dismissChallengeBanner()
                    }
                    .font(.system(size: 11, weight: .medium))
                    .foregroundStyle(SoteriaTheme.amber)
                    .padding(.horizontal, 8)
                    .padding(.vertical, 4)
                    .background(SoteriaTheme.floating, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: 8, style: .continuous)
                            .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
                    )
                    .buttonStyle(TactileButtonStyle(cornerRadius: 8, hoverFill: SoteriaTheme.hoverWash, pressedScale: 0.96))
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 8)
                .background(SoteriaTheme.amberWash)

                Rectangle()
                    .fill(SoteriaTheme.hairlineBorder)
                    .frame(height: 1)
            }

            if let err = engine.lastError, !err.isEmpty {
                HStack(spacing: 6) {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .font(.system(size: 11))
                        .foregroundStyle(SoteriaTheme.vermilion)
                    Text(err)
                        .font(.system(size: 11))
                        .foregroundStyle(SoteriaTheme.textPrimary)
                        .lineLimit(2)
                    Spacer()
                    Button {
                        engine.lastError = nil
                    } label: {
                        Image(systemName: "xmark")
                            .font(.system(size: 10, weight: .semibold))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                    }
                    .buttonStyle(.plain)
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 6)
                .background(SoteriaTheme.vermilionWash)

                Rectangle()
                    .fill(SoteriaTheme.hairlineBorder)
                    .frame(height: 1)
            }

            // Live shared WKWebView
            EmbeddedWebViewRepresentable(webView: engine.webView)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .background(SoteriaTheme.canvas)
        }
        .background(SoteriaTheme.canvas)
        .onAppear {
            if urlDraft.isEmpty {
                urlDraft = engine.currentURLString
            }
        }
        .onChange(of: engine.currentURLString) { _, newValue in
            if !isEditingURL {
                urlDraft = newValue
            }
        }
    }
}

struct BrowserToolbarToggleButton: View {
    @EnvironmentObject var state: AppState
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @ObservedObject var engine: EmbeddedBrowserEngine

    var body: some View {
        Button {
            withAnimation(SoteriaMotion.resolve(SoteriaMotion.gentle, reduceMotion: reduceMotion)) {
                state.showBrowserDrawer.toggle()
                if state.showBrowserDrawer {
                    state.showChangesDrawer = false
                }
            }
        } label: {
            HStack(spacing: 4) {
                ZStack(alignment: .topTrailing) {
                    Image(systemName: "globe")
                        .font(.system(size: 12.5))
                        .foregroundStyle(
                            state.showBrowserDrawer || engine.isAgentBrowsing
                                ? SoteriaTheme.teal
                                : (engine.challengeRequired ? SoteriaTheme.amber : SoteriaTheme.textSecondary)
                        )
                    if engine.isAgentBrowsing {
                        Image(systemName: "circle.fill")
                            .font(.system(size: 5.5))
                            .foregroundStyle(SoteriaTheme.teal)
                            .symbolEffect(.pulse, options: .repeating, isActive: !reduceMotion)
                            .offset(x: 3, y: -2)
                    } else if engine.challengeRequired {
                        Image(systemName: "circle.fill")
                            .font(.system(size: 5.5))
                            .foregroundStyle(SoteriaTheme.amber)
                            .offset(x: 3, y: -2)
                    }
                }
                Text("Browser")
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(
                        state.showBrowserDrawer
                            ? SoteriaTheme.teal
                            : (engine.challengeRequired ? SoteriaTheme.amber : SoteriaTheme.textSecondary)
                    )
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 4)
            .background(
                state.showBrowserDrawer
                    ? SoteriaTheme.tealWash
                    : (engine.challengeRequired ? SoteriaTheme.amberWash : Color.clear),
                in: RoundedRectangle(cornerRadius: 8, style: .continuous)
            )
        }
        .buttonStyle(TactileButtonStyle(cornerRadius: 8, hoverFill: SoteriaTheme.hoverWash, pressedScale: 0.96))
        .help("Toggle Embedded Browser")
    }
}

struct BrowserChallengePromptBanner: View {
    @EnvironmentObject var state: AppState
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @ObservedObject var engine: EmbeddedBrowserEngine

    var body: some View {
        if engine.challengeRequired && !state.showBrowserDrawer {
            HStack(spacing: 10) {
                Image(systemName: "hand.raised.fill")
                    .font(.system(size: 13))
                    .foregroundStyle(SoteriaTheme.amber)
                VStack(alignment: .leading, spacing: 2) {
                    Text("A website requested verification")
                        .font(.system(size: 12.5, weight: .semibold))
                        .foregroundStyle(SoteriaTheme.textPrimary)
                    Text(engine.challengeURL ?? "Open the Browser drawer to complete CAPTCHA or sign-in.")
                        .font(.system(size: 11.5))
                        .foregroundStyle(SoteriaTheme.textSecondary)
                        .lineLimit(1)
                        .truncationMode(.middle)
                }
                Spacer()
                Button("Open Browser") {
                    withAnimation(SoteriaMotion.resolve(SoteriaMotion.gentle, reduceMotion: reduceMotion)) {
                        state.showChangesDrawer = false
                        state.showBrowserDrawer = true
                    }
                }
                .font(.system(size: 12, weight: .medium))
                .foregroundStyle(SoteriaTheme.amber)
                .padding(.horizontal, 12)
                .padding(.vertical, 4)
                .background(SoteriaTheme.floating, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
                )
                .buttonStyle(TactileButtonStyle(cornerRadius: 8, hoverFill: SoteriaTheme.hoverWash, pressedScale: 0.96))
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 10)
            .background(SoteriaTheme.amberWash, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: 12, style: .continuous)
                    .strokeBorder(SoteriaTheme.amber.opacity(0.25), lineWidth: 1)
            )
            .padding(.bottom, 14)
        }
    }
}

