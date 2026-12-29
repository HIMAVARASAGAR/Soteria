import AppKit
import Darwin
import Foundation
import WebKit

public enum EmbeddedBrowserError: Error, LocalizedError, Equatable {
    case invalidURL(String)
    case blockedBySSRF(String)
    case navigationFailed(String)
    case timeout(String)
    case extractionFailed(String)

    public var errorDescription: String? {
        switch self {
        case .invalidURL(let msg): return "Invalid URL: \(msg)"
        case .blockedBySSRF(let msg): return "URL blocked by SSRF policy: \(msg)"
        case .navigationFailed(let msg): return "Browser navigation failed: \(msg)"
        case .timeout(let msg): return "Browser request timed out: \(msg)"
        case .extractionFailed(let msg): return "Browser extraction failed: \(msg)"
        }
    }
}

public struct BrowserSearchResultItem: Equatable, Sendable {
    public let title: String
    public let url: String
    public let snippet: String

    public init(title: String, url: String, snippet: String) {
        self.title = title
        self.url = url
        self.snippet = snippet
    }

    public func toDictionary() -> [String: Any] {
        [
            "title": title,
            "url": url,
            "snippet": snippet,
        ]
    }
}

public struct BrowserSearchOutcome: Equatable, Sendable {
    public let results: [BrowserSearchResultItem]
    public let engine: String
    public let challengeRequired: Bool
    public let challengeURL: String?

    public init(
        results: [BrowserSearchResultItem],
        engine: String,
        challengeRequired: Bool = false,
        challengeURL: String? = nil
    ) {
        self.results = results
        self.engine = engine
        self.challengeRequired = challengeRequired
        self.challengeURL = challengeURL
    }

    public func toDictionary() -> [String: Any] {
        var dict: [String: Any] = [
            "results": results.map { $0.toDictionary() },
            "engine": engine,
            "challenge_required": challengeRequired,
        ]
        if let challengeURL {
            dict["challenge_url"] = challengeURL
        }
        return dict
    }
}

public struct BrowserLinkItem: Equatable, Sendable {
    public let text: String
    public let url: String

    public init(text: String, url: String) {
        self.text = text
        self.url = url
    }

    public func toDictionary() -> [String: Any] {
        [
            "text": text,
            "url": url,
        ]
    }
}

public struct BrowserFetchOutcome: Equatable, Sendable {
    public let finalURL: String
    public let title: String
    public let markdown: String
    public let links: [BrowserLinkItem]
    public let truncated: Bool
    public let totalChars: Int
    public let challengeRequired: Bool
    public let challengeURL: String?

    public init(
        finalURL: String,
        title: String,
        markdown: String,
        links: [BrowserLinkItem],
        truncated: Bool,
        totalChars: Int,
        challengeRequired: Bool = false,
        challengeURL: String? = nil
    ) {
        self.finalURL = finalURL
        self.title = title
        self.markdown = markdown
        self.links = links
        self.truncated = truncated
        self.totalChars = totalChars
        self.challengeRequired = challengeRequired
        self.challengeURL = challengeURL
    }

    public func toDictionary() -> [String: Any] {
        var dict: [String: Any] = [
            "final_url": finalURL,
            "title": title,
            "markdown": markdown,
            "links": links.map { $0.toDictionary() },
            "truncated": truncated,
            "total_chars": totalChars,
            "challenge_required": challengeRequired,
        ]
        if let challengeURL {
            dict["challenge_url"] = challengeURL
        }
        return dict
    }
}

@MainActor
public final class EmbeddedBrowserEngine: NSObject, ObservableObject, WKNavigationDelegate, WKUIDelegate {
    private static let persistentStoreIdentifier = UUID(uuidString: "5E2C3E4A-8C41-4A1E-9B72-7C8E2F41A901")!
    private static let desktopSafariUserAgent =
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.6 Safari/605.1.15"

    public let dataStore: WKWebsiteDataStore
    public let webView: WKWebView

    @Published public var currentURLString: String = ""
    @Published public var pageTitle: String = ""
    @Published public var canGoBack: Bool = false
    @Published public var canGoForward: Bool = false
    @Published public var isLoading: Bool = false
    @Published public var isAgentBrowsing: Bool = false
    @Published public var activeAgentAction: String? = nil
    @Published public var challengeRequired: Bool = false
    @Published public var challengeURL: String? = nil
    @Published public var lastError: String? = nil

    private var lastMainFrameHTTPStatus: Int?
    private var navigationContinuation: CheckedContinuation<Void, Error>?
    private var blockedNavigationError: EmbeddedBrowserError?
    private var allowLocalFixtureNavigation: Bool = false
    private var operationQueueTail: Task<Void, Never>?

    public init(dataStore: WKWebsiteDataStore? = nil) {
        let store = dataStore ?? WKWebsiteDataStore(forIdentifier: Self.persistentStoreIdentifier)
        self.dataStore = store

        let config = WKWebViewConfiguration()
        config.websiteDataStore = store
        config.defaultWebpagePreferences.allowsContentJavaScript = true
        config.preferences.javaScriptCanOpenWindowsAutomatically = false

        let view = WKWebView(frame: NSRect(x: 0, y: 0, width: 1280, height: 840), configuration: config)
        view.customUserAgent = Self.desktopSafariUserAgent
        view.allowsBackForwardNavigationGestures = true
        self.webView = view

        super.init()
        self.webView.navigationDelegate = self
        self.webView.uiDelegate = self
    }

    // MARK: - Session & Manual Controls

    public func clearSession() async {
        let types = WKWebsiteDataStore.allWebsiteDataTypes()
        await dataStore.removeData(ofTypes: types, modifiedSince: .distantPast)
        challengeRequired = false
        challengeURL = nil
        lastError = nil
    }

    public func goBack() {
        if webView.canGoBack {
            webView.goBack()
        }
    }

    public func goForward() {
        if webView.canGoForward {
            webView.goForward()
        }
    }

    public func reloadOrStop() {
        if webView.isLoading {
            webView.stopLoading()
        } else {
            webView.reload()
        }
    }

    public func navigateFromUser(_ rawInput: String) {
        let trimmed = rawInput.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        let candidate: String
        if trimmed.contains("://") {
            candidate = trimmed
        } else if trimmed.contains(".") && !trimmed.contains(" ") {
            candidate = "https://\(trimmed)"
        } else {
            let encoded = trimmed.addingPercentEncoding(withAllowedCharacters: .urlQueryAllowed) ?? trimmed
            candidate = "https://html.duckduckgo.com/html/?q=\(encoded)"
        }
        guard let url = URL(string: candidate) else {
            lastError = EmbeddedBrowserError.invalidURL(trimmed).localizedDescription
            return
        }
        switch Self.validatePublicHTTPURL(url) {
        case .success(let safeURL):
            lastError = nil
            currentURLString = safeURL.absoluteString
            webView.load(URLRequest(url: safeURL))
        case .failure(let err):
            lastError = err.localizedDescription
        }
    }

    public func dismissChallengeBanner() {
        challengeRequired = false
        challengeURL = nil
    }

    // MARK: - Agent Operations (Serialized)

    private func runSerialized<T: Sendable>(_ operation: @escaping @MainActor () async throws -> T) async throws -> T {
        let previous = operationQueueTail
        var releaseGate: CheckedContinuation<Void, Never>?
        let gate = Task {
            await withCheckedContinuation { cont in
                releaseGate = cont
            }
        }
        operationQueueTail = gate
        if let previous {
            await previous.value
        }
        defer {
            releaseGate?.resume()
        }
        return try await operation()
    }

    public func browserSearch(query: String, maxResults: Int = 5) async throws -> BrowserSearchOutcome {
        let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard trimmed.count >= 2 else {
            throw EmbeddedBrowserError.invalidURL("Search query must be at least 2 characters.")
        }
        let clampedMax = max(1, min(maxResults, 12))

        return try await runSerialized { [self] in
            isAgentBrowsing = true
            activeAgentAction = "Searching: \(trimmed)"
            lastError = nil
            defer {
                isAgentBrowsing = false
                activeAgentAction = nil
            }

            let encoded = Self.encodeQueryComponent(trimmed)
            let ddgURLString = "https://html.duckduckgo.com/html/?q=\(encoded)"
            var ddgChallenge = false
            var ddgChallengeURL: String?

            if let ddgURL = URL(string: ddgURLString) {
                do {
                    try await loadAndSettle(url: ddgURL, timeoutSeconds: 15, quietMs: 350, maxSettleMs: 2000)
                    let ddgStatus = lastMainFrameHTTPStatus ?? 200
                    let ddgSnap = await extractDuckDuckGoResults(maxResults: clampedMax)
                    let isBlockedStatus = ddgStatus == 202 || ddgStatus == 429 || ddgStatus == 403
                    let isChallenge = isBlockedStatus || Self.detectChallenge(
                        statusCode: ddgStatus,
                        title: ddgSnap.title,
                        bodyText: ddgSnap.bodySnippet,
                        url: ddgSnap.finalURL
                    )
                    if !isChallenge && !ddgSnap.items.isEmpty {
                        challengeRequired = false
                        challengeURL = nil
                        return BrowserSearchOutcome(
                            results: ddgSnap.items,
                            engine: "duckduckgo",
                            challengeRequired: false,
                            challengeURL: nil
                        )
                    }
                    if isChallenge {
                        ddgChallenge = true
                        ddgChallengeURL = ddgSnap.finalURL.isEmpty ? ddgURLString : ddgSnap.finalURL
                    }
                } catch {
                    // Fall through to Brave fallback on transient DDG load errors.
                    ddgChallenge = false
                }
            }

            // Fallback to Brave Search in the same WKWebView
            let braveURLString = "https://search.brave.com/search?q=\(encoded)"
            guard let braveURL = URL(string: braveURLString) else {
                throw EmbeddedBrowserError.invalidURL(braveURLString)
            }
            try await loadAndSettle(url: braveURL, timeoutSeconds: 15, quietMs: 400, maxSettleMs: 2500)
            let braveStatus = lastMainFrameHTTPStatus ?? 200
            let braveSnap = await extractBraveResults(maxResults: clampedMax)
            let braveChallenge = Self.detectChallenge(
                statusCode: braveStatus,
                title: braveSnap.title,
                bodyText: braveSnap.bodySnippet,
                url: braveSnap.finalURL
            )

            if !braveSnap.items.isEmpty {
                challengeRequired = false
                challengeURL = nil
                return BrowserSearchOutcome(
                    results: braveSnap.items,
                    engine: "brave",
                    challengeRequired: false,
                    challengeURL: nil
                )
            }

            if braveChallenge || ddgChallenge {
                let targetURL = braveChallenge
                    ? (braveSnap.finalURL.isEmpty ? braveURLString : braveSnap.finalURL)
                    : (ddgChallengeURL ?? braveURLString)
                challengeRequired = true
                challengeURL = targetURL
                return BrowserSearchOutcome(
                    results: [],
                    engine: braveChallenge ? "brave" : "duckduckgo",
                    challengeRequired: true,
                    challengeURL: targetURL
                )
            }

            return BrowserSearchOutcome(
                results: [],
                engine: "brave",
                challengeRequired: false,
                challengeURL: nil
            )
        }
    }

    public func browserFetch(url rawURL: String, offset: Int = 0, maxChars: Int = 12_000) async throws -> BrowserFetchOutcome {
        let trimmed = rawURL.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let parsed = URL(string: trimmed) else {
            throw EmbeddedBrowserError.invalidURL(trimmed)
        }
        let safeURL = try Self.validatePublicHTTPURL(parsed).get()
        let clampedOffset = max(0, offset)
        let clampedMax = max(200, min(maxChars, 50_000))

        return try await runSerialized { [self] in
            isAgentBrowsing = true
            activeAgentAction = "Reading \(safeURL.host ?? safeURL.absoluteString)"
            lastError = nil
            defer {
                isAgentBrowsing = false
                activeAgentAction = nil
            }

            try await loadAndSettle(url: safeURL, timeoutSeconds: 20, quietMs: 400, maxSettleMs: 2500)
            let outcome = try await extractFromLoadedPage(
                offset: clampedOffset,
                maxChars: clampedMax,
                statusCode: lastMainFrameHTTPStatus ?? 200
            )
            if outcome.challengeRequired {
                challengeRequired = true
                challengeURL = outcome.challengeURL ?? outcome.finalURL
            } else {
                challengeRequired = false
                challengeURL = nil
            }
            return outcome
        }
    }

    // MARK: - Testable Local Fixture Entry Points

    /// Loads an HTML string directly into the WKWebView (for deterministic unit testing without network access).
    public func loadLocalHTMLForTesting(_ html: String, baseURL: URL? = URL(string: "https://fixture.example.com/docs/guide")) async throws {
        allowLocalFixtureNavigation = true
        defer { allowLocalFixtureNavigation = false }
        lastMainFrameHTTPStatus = 200
        blockedNavigationError = nil

        try await withCheckedThrowingContinuation { (cont: CheckedContinuation<Void, Error>) in
            self.navigationContinuation = cont
            self.webView.loadHTMLString(html, baseURL: baseURL)
        }
        await waitForSPASettle(quietMs: 400, maxWaitMs: 2500)
    }

    /// Extracts clean Markdown, links, pagination metadata, and challenge flags from the currently loaded document.
    public func extractFromLoadedPage(
        offset: Int = 0,
        maxChars: Int = 12_000,
        statusCode: Int = 200
    ) async throws -> BrowserFetchOutcome {
        let js = Self.readabilityMarkdownJS
        let raw = try await webView.evaluateJavaScript(js)
        guard let dict = raw as? [String: Any] else {
            throw EmbeddedBrowserError.extractionFailed("Extractor did not return a dictionary.")
        }

        let finalURL = (dict["final_url"] as? String) ?? webView.url?.absoluteString ?? ""
        let title = ((dict["title"] as? String) ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        let fullMarkdown = (dict["markdown"] as? String) ?? ""
        let bodySnippet = (dict["body_snippet"] as? String) ?? String(fullMarkdown.prefix(1200))
        let rawLinks = (dict["links"] as? [[String: Any]]) ?? []
        let links: [BrowserLinkItem] = rawLinks.compactMap { item in
            guard let url = item["url"] as? String, !url.isEmpty else { return nil }
            let text = ((item["text"] as? String) ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            return BrowserLinkItem(text: text.isEmpty ? url : text, url: url)
        }

        let isChallenge = Self.detectChallenge(
            statusCode: statusCode,
            title: title,
            bodyText: bodySnippet,
            url: finalURL
        )

        let (slice, truncated, totalChars) = Self.paginateText(
            fullMarkdown,
            offset: offset,
            maxChars: maxChars
        )

        return BrowserFetchOutcome(
            finalURL: finalURL,
            title: title,
            markdown: slice,
            links: links,
            truncated: truncated,
            totalChars: totalChars,
            challengeRequired: isChallenge,
            challengeURL: isChallenge ? (finalURL.isEmpty ? nil : finalURL) : nil
        )
    }

    // MARK: - Navigation & SPA Settle Helpers

    private func loadAndSettle(
        url: URL,
        timeoutSeconds: Double,
        quietMs: Int,
        maxSettleMs: Int
    ) async throws {
        lastMainFrameHTTPStatus = nil
        blockedNavigationError = nil
        currentURLString = url.absoluteString

        try await withThrowingTaskGroup(of: Void.self) { group in
            group.addTask { @MainActor in
                try await withCheckedThrowingContinuation { (cont: CheckedContinuation<Void, Error>) in
                    self.navigationContinuation = cont
                    var req = URLRequest(url: url)
                    req.timeoutInterval = timeoutSeconds
                    self.webView.load(req)
                }
            }
            group.addTask {
                try await Task.sleep(nanoseconds: UInt64(timeoutSeconds * 1_000_000_000))
                throw EmbeddedBrowserError.timeout("Timed out loading \(url.absoluteString)")
            }
            defer { group.cancelAll() }
            do {
                _ = try await group.next()
            } catch {
                if let pending = self.navigationContinuation {
                    self.navigationContinuation = nil
                    pending.resume(throwing: error)
                }
                self.webView.stopLoading()
                throw error
            }
        }

        await waitForSPASettle(quietMs: quietMs, maxWaitMs: maxSettleMs)
        syncWebViewMetadata()
    }

    public func waitForSPASettle(quietMs: Int = 400, maxWaitMs: Int = 2500) async {
        let script = """
        return await new Promise((resolve) => {
            const target = document.body || document.documentElement;
            if (!target) {
                resolve(true);
                return;
            }
            let settled = false;
            let quietTimer = null;
            let hardTimer = null;
            let observer = null;
            const finish = () => {
                if (settled) return;
                settled = true;
                if (quietTimer) clearTimeout(quietTimer);
                if (hardTimer) clearTimeout(hardTimer);
                if (observer) observer.disconnect();
                resolve(true);
            };
            const bump = () => {
                if (quietTimer) clearTimeout(quietTimer);
                quietTimer = setTimeout(finish, quietMs);
            };
            observer = new MutationObserver(() => bump());
            observer.observe(target, { childList: true, subtree: true, characterData: true });
            bump();
            hardTimer = setTimeout(finish, maxWaitMs);
        });
        """
        _ = try? await webView.callAsyncJavaScript(
            script,
            arguments: ["quietMs": quietMs, "maxWaitMs": maxWaitMs],
            in: nil,
            contentWorld: .page
        )
    }

    // MARK: - Search Extractors

    private struct RawSearchSnapshot {
        let items: [BrowserSearchResultItem]
        let title: String
        let bodySnippet: String
        let finalURL: String
    }

    private func extractDuckDuckGoResults(maxResults: Int) async -> RawSearchSnapshot {
        let js = """
        (() => {
            const results = [];
            const nodes = document.querySelectorAll('.result, .web-result, article[data-testid="result"]');
            for (const node of nodes) {
                const a = node.querySelector('a.result__a, h2 a, a[data-testid="result-title-a"]');
                if (!a) continue;
                const title = (a.innerText || a.textContent || '').replace(/\\s+/g, ' ').trim();
                const href = a.getAttribute('href') || a.href || '';
                const snipEl = node.querySelector('.result__snippet, [data-result="snippet"]');
                const snippet = snipEl ? (snipEl.innerText || snipEl.textContent || '').replace(/\\s+/g, ' ').trim() : '';
                if (title && href) {
                    results.push({ title, url: href, snippet });
                }
            }
            return {
                title: document.title || '',
                final_url: window.location.href || '',
                body_snippet: ((document.body && document.body.innerText) || '').slice(0, 1500),
                items: results
            };
        })();
        """
        guard let dict = (try? await webView.evaluateJavaScript(js)) as? [String: Any] else {
            return RawSearchSnapshot(items: [], title: pageTitle, bodySnippet: "", finalURL: currentURLString)
        }
        let rawItems = (dict["items"] as? [[String: Any]]) ?? []
        var seen = Set<String>()
        var parsed: [BrowserSearchResultItem] = []
        for row in rawItems {
            guard let title = row["title"] as? String,
                  let rawHref = row["url"] as? String else { continue }
            let unwrapped = Self.unwrapDuckDuckGoURL(rawHref)
            guard let parsedURL = URL(string: unwrapped),
                  case .success(let safe) = Self.validatePublicHTTPURL(parsedURL) else {
                continue
            }
            let normalized = safe.absoluteString
            if seen.insert(normalized).inserted {
                let snippet = (row["snippet"] as? String) ?? ""
                parsed.append(BrowserSearchResultItem(title: title, url: normalized, snippet: snippet))
                if parsed.count >= maxResults { break }
            }
        }
        return RawSearchSnapshot(
            items: parsed,
            title: (dict["title"] as? String) ?? "",
            bodySnippet: (dict["body_snippet"] as? String) ?? "",
            finalURL: (dict["final_url"] as? String) ?? ""
        )
    }

    private func extractBraveResults(maxResults: Int) async -> RawSearchSnapshot {
        let js = """
        (() => {
            const results = [];
            const cards = document.querySelectorAll('#results .snippet, [data-type="web"], .result-wrapper');
            for (const card of cards) {
                const a = card.querySelector('a[href^="http"]');
                if (!a) continue;
                const href = a.href || '';
                if (!href || href.includes('search.brave.com')) continue;
                const titleEl = card.querySelector('.title, .snippet-title, h2, h3') || a;
                const title = (titleEl.innerText || titleEl.textContent || '').replace(/\\s+/g, ' ').trim();
                const snipEl = card.querySelector('.snippet-description, .snippet-content, p');
                const snippet = snipEl ? (snipEl.innerText || snipEl.textContent || '').replace(/\\s+/g, ' ').trim() : '';
                if (title && href) {
                    results.push({ title, url: href, snippet });
                }
            }
            return {
                title: document.title || '',
                final_url: window.location.href || '',
                body_snippet: ((document.body && document.body.innerText) || '').slice(0, 1500),
                items: results
            };
        })();
        """
        guard let dict = (try? await webView.evaluateJavaScript(js)) as? [String: Any] else {
            return RawSearchSnapshot(items: [], title: pageTitle, bodySnippet: "", finalURL: currentURLString)
        }
        let rawItems = (dict["items"] as? [[String: Any]]) ?? []
        var seen = Set<String>()
        var parsed: [BrowserSearchResultItem] = []
        for row in rawItems {
            guard let title = row["title"] as? String,
                  let rawHref = row["url"] as? String,
                  let parsedURL = URL(string: rawHref),
                  case .success(let safe) = Self.validatePublicHTTPURL(parsedURL) else {
                continue
            }
            let normalized = safe.absoluteString
            if seen.insert(normalized).inserted {
                let snippet = (row["snippet"] as? String) ?? ""
                parsed.append(BrowserSearchResultItem(title: title, url: normalized, snippet: snippet))
                if parsed.count >= maxResults { break }
            }
        }
        return RawSearchSnapshot(
            items: parsed,
            title: (dict["title"] as? String) ?? "",
            bodySnippet: (dict["body_snippet"] as? String) ?? "",
            finalURL: (dict["final_url"] as? String) ?? ""
        )
    }

    // MARK: - WKUIDelegate

    public func webView(
        _ webView: WKWebView,
        createWebViewWith configuration: WKWebViewConfiguration,
        for navigationAction: WKNavigationAction,
        windowFeatures: WKWindowFeatures
    ) -> WKWebView? {
        // Handle target="_blank" / window.open() links inside the same WKWebView after SSRF validation.
        if navigationAction.targetFrame == nil, let url = navigationAction.request.url {
            switch Self.validatePublicHTTPURL(url) {
            case .success(let safeURL):
                lastError = nil
                currentURLString = safeURL.absoluteString
                webView.load(URLRequest(url: safeURL))
            case .failure(let err):
                lastError = err.localizedDescription
            }
        }
        return nil
    }

    // MARK: - WKNavigationDelegate

    public func webView(
        _ webView: WKWebView,
        decidePolicyFor navigationAction: WKNavigationAction,
        decisionHandler: @escaping (WKNavigationActionPolicy) -> Void
    ) {
        guard let url = navigationAction.request.url else {
            decisionHandler(.cancel)
            return
        }
        let isMainFrame = navigationAction.targetFrame?.isMainFrame ?? true
        if !isMainFrame {
            let abs = url.absoluteString.lowercased()
            if abs == "about:blank" || abs == "about:srcdoc" {
                decisionHandler(.allow)
                return
            }
            // Enforce SSRF on subframes too, but never poison the main-frame error banner.
            switch Self.validatePublicHTTPURL(url) {
            case .success:
                decisionHandler(.allow)
            case .failure:
                decisionHandler(.cancel)
            }
            return
        }
        if allowLocalFixtureNavigation && (url.absoluteString == "about:blank" || url.host == "fixture.example.com") {
            decisionHandler(.allow)
            return
        }
        switch Self.validatePublicHTTPURL(url) {
        case .success:
            decisionHandler(.allow)
        case .failure(let err):
            blockedNavigationError = err
            lastError = err.localizedDescription
            decisionHandler(.cancel)
        }
    }

    public func webView(
        _ webView: WKWebView,
        decidePolicyFor navigationResponse: WKNavigationResponse,
        decisionHandler: @escaping (WKNavigationResponsePolicy) -> Void
    ) {
        if navigationResponse.isForMainFrame,
           let http = navigationResponse.response as? HTTPURLResponse {
            lastMainFrameHTTPStatus = http.statusCode
        }
        decisionHandler(.allow)
    }

    public func webView(_ webView: WKWebView, didStartProvisionalNavigation navigation: WKNavigation!) {
        syncWebViewMetadata()
    }

    public func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        syncWebViewMetadata()
        if let cont = navigationContinuation {
            navigationContinuation = nil
            cont.resume(returning: ())
        }
    }

    public func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
        syncWebViewMetadata()
        failNavigation(with: error)
    }

    public func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) {
        syncWebViewMetadata()
        failNavigation(with: error)
    }

    private func failNavigation(with error: Error) {
        let nsErr = error as NSError
        if blockedNavigationError == nil,
           navigationContinuation == nil,
           nsErr.domain == NSURLErrorDomain,
           nsErr.code == NSURLErrorCancelled {
            return
        }
        let resolvedError: Error = blockedNavigationError ?? EmbeddedBrowserError.navigationFailed(error.localizedDescription)
        lastError = resolvedError.localizedDescription
        if let cont = navigationContinuation {
            navigationContinuation = nil
            cont.resume(throwing: resolvedError)
        }
    }

    private func syncWebViewMetadata() {
        currentURLString = webView.url?.absoluteString ?? currentURLString
        pageTitle = webView.title ?? pageTitle
        canGoBack = webView.canGoBack
        canGoForward = webView.canGoForward
        isLoading = webView.isLoading
    }

    // MARK: - Pure Static Helpers (Unit-Tested)

    public static func encodeQueryComponent(_ query: String) -> String {
        var allowed = CharacterSet.urlQueryAllowed
        allowed.remove(charactersIn: "+&=?/#")
        return query.addingPercentEncoding(withAllowedCharacters: allowed) ?? query
    }

    /// Unwraps DuckDuckGo redirect links (`//duckduckgo.com/l/?uddg=...` or `/l/?uddg=...`) into real target URLs.
    public static func unwrapDuckDuckGoURL(_ raw: String) -> String {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return trimmed }

        let normalized: String
        if trimmed.hasPrefix("//") {
            normalized = "https:\(trimmed)"
        } else if trimmed.hasPrefix("/l/?") || trimmed.hasPrefix("/l?") {
            normalized = "https://duckduckgo.com\(trimmed)"
        } else {
            normalized = trimmed
        }

        guard let components = URLComponents(string: normalized) else {
            return normalized
        }
        let host = (components.host ?? "").lowercased()
        let isDDGRedirect = (host == "duckduckgo.com" || host.hasSuffix(".duckduckgo.com"))
            && (components.path == "/l/" || components.path == "/l")
        if isDDGRedirect,
           let uddg = components.queryItems?.first(where: { $0.name == "uddg" })?.value,
           !uddg.isEmpty {
            return uddg.removingPercentEncoding ?? uddg
        }
        return normalized
    }

    /// Validates a URL against SSRF rules matching `crates/soteria-security/src/ssrf.rs`.
    public static func validatePublicHTTPURL(_ url: URL) -> Result<URL, EmbeddedBrowserError> {
        guard let scheme = url.scheme?.lowercased(), scheme == "http" || scheme == "https" else {
            return .failure(.blockedBySSRF("Unsupported URL scheme: \(url.scheme ?? "none")"))
        }
        if let user = url.user, !user.isEmpty {
            return .failure(.blockedBySSRF("Remove username and password from URL."))
        }
        if let password = url.password, !password.isEmpty {
            return .failure(.blockedBySSRF("Remove username and password from URL."))
        }
        guard let rawHost = url.host?.trimmingCharacters(in: CharacterSet(charactersIn: "[]")).lowercased(),
              !rawHost.isEmpty else {
            return .failure(.blockedBySSRF("Missing hostname"))
        }

        if rawHost == "localhost"
            || rawHost.hasSuffix(".local")
            || rawHost.hasSuffix(".internal")
            || rawHost.hasSuffix(".localhost") {
            return .failure(.blockedBySSRF("Local/internal hostname \"\(rawHost)\" blocked"))
        }

        if let isBlockedIP = checkStrictBlockedIP(rawHost) {
            if isBlockedIP {
                return .failure(.blockedBySSRF("Private, loopback, CGNAT, or link-local IP \"\(rawHost)\" blocked"))
            }
            return .success(url)
        }

        if !rawHost.contains(".") {
            return .failure(.blockedBySSRF("Single-label hostname \"\(rawHost)\" blocked"))
        }
        return .success(url)
    }

    /// Returns `true` if `host` is an IPv4/IPv6 literal in a blocked range, `false` if it is a public IP literal, or `nil` if not an IP literal.
    private static func checkStrictBlockedIP(_ host: String) -> Bool? {
        var v4 = in_addr()
        if inet_pton(AF_INET, host, &v4) == 1 {
            let addr = UInt32(bigEndian: v4.s_addr)
            let a = UInt8((addr >> 24) & 0xFF)
            let b = UInt8((addr >> 16) & 0xFF)
            return isBlockedIPv4Octets(a: a, b: b)
        }

        var v6 = in6_addr()
        if inet_pton(AF_INET6, host, &v6) == 1 {
            let bytes = withUnsafeBytes(of: &v6) { Array($0) }
            guard bytes.count == 16 else { return true }
            // Unspecified ::
            if bytes.allSatisfy({ $0 == 0 }) { return true }
            // Loopback ::1
            if bytes[0..<15].allSatisfy({ $0 == 0 }) && bytes[15] == 1 { return true }
            // Multicast ff00::/8
            if bytes[0] == 0xFF { return true }
            // ULA fc00::/7
            if (bytes[0] & 0xFE) == 0xFC { return true }
            // Link-local fe80::/10
            if bytes[0] == 0xFE && (bytes[1] & 0xC0) == 0x80 { return true }
            // IPv4-mapped ::ffff:a.b.c.d
            let isV4Mapped = bytes[0..<10].allSatisfy({ $0 == 0 }) && bytes[10] == 0xFF && bytes[11] == 0xFF
            if isV4Mapped {
                return isBlockedIPv4Octets(a: bytes[12], b: bytes[13])
            }
            return false
        }

        return nil
    }

    private static func isBlockedIPv4Octets(a: UInt8, b: UInt8) -> Bool {
        a == 0
            || a == 10
            || (a == 100 && (64...127).contains(b))
            || a == 127
            || (a == 169 && b == 254)
            || (a == 172 && (16...31).contains(b))
            || (a == 192 && b == 168)
            || a >= 224
    }

    /// Detects CAPTCHA, Cloudflare, or anti-bot challenge pages.
    public static func detectChallenge(
        statusCode: Int,
        title: String,
        bodyText: String,
        url: String
    ) -> Bool {
        if statusCode == 202 || statusCode == 429 {
            return true
        }
        let haystack = "\(title)\n\(bodyText)\n\(url)".lowercased()
        let markers = [
            "verify you are human",
            "are you a robot",
            "complete the captcha",
            "please solve the captcha",
            "just a moment...",
            "attention required! | cloudflare",
            "checking your browser before accessing",
            "unusual traffic from your computer",
            "bot verification",
            "anomaly-modal",
            "cf-turnstile",
            "g-recaptcha",
            "hcaptcha",
            "enable javascript and cookies to continue",
        ]
        if markers.contains(where: { haystack.contains($0) }) {
            return true
        }
        if statusCode == 403 && (haystack.contains("cloudflare") || haystack.contains("captcha") || haystack.contains("access denied")) {
            return true
        }
        return false
    }

    public static func paginateText(_ full: String, offset: Int, maxChars: Int) -> (String, Bool, Int) {
        let total = full.count
        guard offset < total else {
            return ("", false, total)
        }
        let startIdx = full.index(full.startIndex, offsetBy: offset)
        let endOffset = min(total, offset + maxChars)
        let endIdx = full.index(full.startIndex, offsetBy: endOffset)
        let slice = String(full[startIdx..<endIdx])
        let truncated = endOffset < total
        return (slice, truncated, total)
    }

    // MARK: - Compact Readability-Style Markdown Extractor JS

    private static let readabilityMarkdownJS: String = """
    (() => {
        const docTitle = document.title || '';
        const finalUrl = window.location.href || '';
        if (!document.body) {
            return { final_url: finalUrl, title: docTitle, markdown: '', body_snippet: '', links: [] };
        }
        const rawSnippet = (document.body.innerText || '').slice(0, 1500);
        const clone = document.body.cloneNode(true);
        const removeSel = 'script, style, noscript, svg, nav, footer, aside, iframe, [aria-hidden="true"]';
        clone.querySelectorAll(removeSel).forEach((el) => el.remove());

        let root = clone;
        const mainCandidate = clone.querySelector('main, article, [role="main"]');
        if (mainCandidate && (mainCandidate.textContent || '').trim().length >= 120) {
            root = mainCandidate;
        }

        const links = [];
        const seenLinks = new Set();
        const addLink = (text, href) => {
            if (!href) return '';
            let abs = href;
            try { abs = new URL(href, finalUrl).href; } catch (_) {}
            if (!/^https?:/i.test(abs)) return '';
            const cleanText = (text || '').replace(/\\s+/g, ' ').trim();
            if (links.length < 40 && !seenLinks.has(abs)) {
                seenLinks.add(abs);
                links.push({ text: cleanText || abs, url: abs });
            }
            return abs;
        };

        const extractCodeBlock = (preEl) => {
            const codeEl = preEl.querySelector('code');
            const target = codeEl || preEl;
            const cls = (target.className || '') + ' ' + (preEl.className || '');
            const langMatch = cls.match(/language-([a-zA-Z0-9_+-]+)/);
            const lang = langMatch ? langMatch[1] : '';
            const raw = (target.textContent || '').replace(/^\\n+|\\n+$/g, '');
            if (!raw) return '';
            return '\\n\\n```' + lang + '\\n' + raw + '\\n```\\n\\n';
        };

        const walk = (node, listDepth = 0) => {
            if (!node) return '';
            if (node.nodeType === Node.TEXT_NODE) {
                return (node.nodeValue || '').replace(/\\s+/g, ' ');
            }
            if (node.nodeType !== Node.ELEMENT_NODE) return '';
            const tag = node.tagName.toLowerCase();
            if (tag === 'pre') {
                return extractCodeBlock(node);
            }
            if (tag === 'code') {
                const txt = (node.textContent || '').trim();
                return txt ? '`' + txt.replace(/`/g, '\\\\`') + '`' : '';
            }
            if (tag === 'br') return '\\n';
            if (tag === 'hr') return '\\n\\n---\\n\\n';
            if (tag === 'a') {
                const href = node.getAttribute('href') || '';
                const inner = Array.from(node.childNodes).map((c) => walk(c, listDepth)).join('').trim();
                const abs = addLink(inner, href);
                if (!inner) return '';
                return abs ? '[' + inner + '](' + abs + ')' : inner;
            }
            if (/^h[1-6]$/.test(tag)) {
                const level = Number(tag[1]);
                const inner = Array.from(node.childNodes).map((c) => walk(c, listDepth)).join('').replace(/\\s+/g, ' ').trim();
                return inner ? '\\n\\n' + '#'.repeat(level) + ' ' + inner + '\\n\\n' : '';
            }
            if (tag === 'ul' || tag === 'ol') {
                let idx = 1;
                const rows = [];
                for (const child of Array.from(node.children)) {
                    if (child.tagName && child.tagName.toLowerCase() === 'li') {
                        const prefix = '  '.repeat(listDepth) + (tag === 'ol' ? (idx++) + '. ' : '- ');
                        const inner = Array.from(child.childNodes).map((c) => walk(c, listDepth + 1)).join('').trim();
                        if (inner) rows.push(prefix + inner);
                    }
                }
                return rows.length ? '\\n\\n' + rows.join('\\n') + '\\n\\n' : '';
            }
            if (tag === 'blockquote') {
                const inner = Array.from(node.childNodes).map((c) => walk(c, listDepth)).join('').trim();
                if (!inner) return '';
                return '\\n\\n' + inner.split('\\n').map((l) => '> ' + l).join('\\n') + '\\n\\n';
            }
            if (tag === 'tr') {
                const cells = Array.from(node.children).map((c) => walk(c, listDepth).replace(/\\s+/g, ' ').trim());
                return cells.length ? '| ' + cells.join(' | ') + ' |\\n' : '';
            }
            const inner = Array.from(node.childNodes).map((c) => walk(c, listDepth)).join('');
            if (['p', 'div', 'section', 'article', 'main', 'header', 'table'].includes(tag)) {
                const trimmed = inner.trim();
                return trimmed ? '\\n\\n' + trimmed + '\\n\\n' : '';
            }
            return inner;
        };

        let md = walk(root, 0);
        // Normalize excessive blank lines and ensure inline link spacing outside fenced code blocks
        const parts = md.split(/(```[\\s\\S]*?```)/g);
        md = parts.map((part, i) => {
            if (i % 2 === 1) return part;
            return part
                .replace(/([^\\s(\\[{<`'"\\/])(\\[[^\\]\\n]+\\]\\(https?:\\/\\/[^\\s)]+\\))/g, '$1 $2')
                .replace(/[ \\t]+\\n/g, '\\n')
                .replace(/\\n{3,}/g, '\\n\\n');
        }).join('').trim();

        return {
            final_url: finalUrl,
            title: docTitle,
            markdown: md,
            body_snippet: rawSnippet,
            links: links
        };
    })();
    """
}
