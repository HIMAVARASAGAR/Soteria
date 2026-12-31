import AppKit
import ImageIO
import SwiftUI
import UniformTypeIdentifiers

public struct FullscreenImagePreviewItem: Identifiable, Equatable {
    public let id: String
    public let path: String
    public let image: NSImage
    public let remoteURL: URL?

    public init(path: String, image: NSImage) {
        self.id = path
        self.path = path
        self.image = image
        self.remoteURL = nil
    }

    public init(remoteURL: URL, title: String, image: NSImage) {
        self.id = remoteURL.absoluteString
        self.path = title
        self.image = image
        self.remoteURL = remoteURL
    }

    public static func == (lhs: FullscreenImagePreviewItem, rhs: FullscreenImagePreviewItem) -> Bool {
        lhs.id == rhs.id && lhs.path == rhs.path && lhs.remoteURL == rhs.remoteURL
    }
}

/// Shared, standards-compliant HTTPS image loader with explicit User-Agent (so hosts like
/// upload.wikimedia.org do not return HTTP 403), 15s timeout, 20 MB byte cap, ImageIO
/// downsampling to max 1400px longest edge, in-flight deduplication, and NSCache storage.
public actor RemoteImageLoader {
    public static let shared = RemoteImageLoader()
    public static let userAgent = "Soteria/0.19 (macOS; https://github.com/himavarasagar/soteria)"
    public static let maxBytes: Int = 20 * 1024 * 1024
    public static let maxPixelDimension: Int = 1400
    public static let timeoutSeconds: TimeInterval = 15

    public enum LoadError: Error {
        case invalidScheme
        case httpStatus(Int)
        case tooLarge
        case decodeFailed
    }

    private let session: URLSession
    private let cache: NSCache<NSURL, NSImage>
    private var inFlight: [URL: Task<NSImage, Error>] = [:]

    private init() {
        let cfg = URLSessionConfiguration.ephemeral
        cfg.timeoutIntervalForRequest = Self.timeoutSeconds
        cfg.timeoutIntervalForResource = Self.timeoutSeconds
        cfg.httpAdditionalHeaders = [
            "User-Agent": Self.userAgent,
            "Accept": "image/*,*/*;q=0.8",
        ]
        self.session = URLSession(configuration: cfg)

        let c = NSCache<NSURL, NSImage>()
        c.countLimit = 80
        c.totalCostLimit = 96 * 1024 * 1024
        self.cache = c
    }

    public func loadImage(from url: URL) async throws -> NSImage {
        guard url.scheme?.lowercased() == "https" else {
            throw LoadError.invalidScheme
        }
        let key = url as NSURL
        if let cached = cache.object(forKey: key) {
            return cached
        }
        if let existing = inFlight[url] {
            return try await existing.value
        }

        let session = self.session
        let task = Task<NSImage, Error> {
            var req = URLRequest(url: url, cachePolicy: .returnCacheDataElseLoad, timeoutInterval: Self.timeoutSeconds)
            req.setValue(Self.userAgent, forHTTPHeaderField: "User-Agent")
            req.setValue("image/*,*/*;q=0.8", forHTTPHeaderField: "Accept")

            let (bytes, response) = try await session.bytes(for: req)
            guard let http = response as? HTTPURLResponse else {
                throw LoadError.decodeFailed
            }
            guard (200...299).contains(http.statusCode) else {
                throw LoadError.httpStatus(http.statusCode)
            }
            if http.expectedContentLength > Int64(Self.maxBytes) {
                throw LoadError.tooLarge
            }

            var data = Data()
            if http.expectedContentLength > 0 {
                data.reserveCapacity(min(Int(http.expectedContentLength), Self.maxBytes))
            }
            for try await byte in bytes {
                data.append(byte)
                if data.count > Self.maxBytes {
                    throw LoadError.tooLarge
                }
            }

            guard let decoded = Self.downsampleImage(from: data, maxDimension: Self.maxPixelDimension) else {
                throw LoadError.decodeFailed
            }
            return decoded
        }

        inFlight[url] = task
        do {
            let image = try await task.value
            inFlight.removeValue(forKey: url)
            let cost = Self.estimatedByteCost(image)
            cache.setObject(image, forKey: key, cost: cost)
            return image
        } catch {
            inFlight.removeValue(forKey: url)
            throw error
        }
    }

    nonisolated private static func estimatedByteCost(_ image: NSImage) -> Int {
        if let cg = image.cgImage(forProposedRect: nil, context: nil, hints: nil) {
            return cg.bytesPerRow * cg.height
        }
        return Int(image.size.width * image.size.height * 4)
    }

    nonisolated private static func downsampleImage(from data: Data, maxDimension: Int) -> NSImage? {
        let sourceOptions = [kCGImageSourceShouldCache: false] as CFDictionary
        if let source = CGImageSourceCreateWithData(data as CFData, sourceOptions) {
            let thumbOptions: [CFString: Any] = [
                kCGImageSourceCreateThumbnailFromImageAlways: true,
                kCGImageSourceShouldCacheImmediately: true,
                kCGImageSourceCreateThumbnailWithTransform: true,
                kCGImageSourceThumbnailMaxPixelSize: maxDimension,
            ]
            if let cg = CGImageSourceCreateThumbnailAtIndex(source, 0, thumbOptions as CFDictionary) {
                return NSImage(cgImage: cg, size: NSSize(width: cg.width, height: cg.height))
            }
        }
        guard let fallback = NSImage(data: data), fallback.size.width > 0, fallback.size.height > 0 else {
            return nil
        }
        return fallback
    }
}

/// Shared local file image loader with synchronous in-memory `NSCache` lookup and off-main
/// `CGImageSourceCreateThumbnailAtIndex` downsampling so scrolling back over generated PNGs
/// never hits disk or decodes full-resolution images inside SwiftUI `body`.
public actor LocalImageLoader {
    public static let shared = LocalImageLoader()
    public static let maxPixelDimension: Int = 1400

    private static let cache: NSCache<NSString, NSImage> = {
        let c = NSCache<NSString, NSImage>()
        c.countLimit = 80
        c.totalCostLimit = 96 * 1024 * 1024
        return c
    }()

    private var inFlight: [String: Task<NSImage?, Never>] = [:]

    public static func cachedImage(forPath path: String) -> NSImage? {
        cache.object(forKey: path as NSString)
    }

    public func loadImage(forPath path: String) async -> NSImage? {
        if let cached = Self.cachedImage(forPath: path) {
            return cached
        }
        if let existing = inFlight[path] {
            return await existing.value
        }
        let task = Task.detached(priority: .userInitiated) { () -> NSImage? in
            let url = URL(fileURLWithPath: path)
            guard let source = CGImageSourceCreateWithURL(url as CFURL, [kCGImageSourceShouldCache: false] as CFDictionary) else {
                return NSImage(contentsOfFile: path)
            }
            let opts: [CFString: Any] = [
                kCGImageSourceCreateThumbnailFromImageAlways: true,
                kCGImageSourceShouldCacheImmediately: true,
                kCGImageSourceCreateThumbnailWithTransform: true,
                kCGImageSourceThumbnailMaxPixelSize: LocalImageLoader.maxPixelDimension,
            ]
            if let cg = CGImageSourceCreateThumbnailAtIndex(source, 0, opts as CFDictionary) {
                return NSImage(cgImage: cg, size: NSSize(width: cg.width, height: cg.height))
            }
            return NSImage(contentsOfFile: path)
        }
        inFlight[path] = task
        let decoded = await task.value
        inFlight.removeValue(forKey: path)
        if let decoded {
            let cost: Int = {
                if let cg = decoded.cgImage(forProposedRect: nil, context: nil, hints: nil) {
                    return cg.bytesPerRow * cg.height
                }
                return Int(decoded.size.width * decoded.size.height * 4)
            }()
            Self.cache.setObject(decoded, forKey: path as NSString, cost: cost)
        }
        return decoded
    }
}

/// Renders one standalone Markdown image or a horizontal pass-through strip when multiple images appear consecutively.
struct MarkdownImageGalleryView: View {
    let items: [MarkdownImageItem]
    var imageBackends: [ImageBackendItem] = []
    var activeImageBackendID: String? = nil
    var onOpenPreview: ((FullscreenImagePreviewItem) -> Void)? = nil
    var onRegenerateWithBackend: ((ImageBackendItem) -> Void)? = nil

    var body: some View {
        if items.count == 1, let item = items.first {
            if item.isRemoteHTTPS {
                RemoteMarkdownImageCard(
                    urlString: item.url,
                    alt: item.alt,
                    maxWidth: 480,
                    maxHeight: 360,
                    onOpenPreview: onOpenPreview
                )
            } else {
                GeneratedImageInlineCard(
                    path: item.url,
                    imageBackends: imageBackends,
                    activeImageBackendID: activeImageBackendID,
                    onOpenPreview: onOpenPreview,
                    onRegenerateWithBackend: onRegenerateWithBackend
                )
            }
        } else {
            HorizontalPassThroughScrollView(showsIndicators: false) {
                HStack(alignment: .top, spacing: 10) {
                    ForEach(items) { item in
                        if item.isRemoteHTTPS {
                            RemoteMarkdownImageCard(
                                urlString: item.url,
                                alt: item.alt,
                                maxWidth: 280,
                                maxHeight: 210,
                                onOpenPreview: onOpenPreview
                            )
                        } else {
                            GeneratedImageInlineCard(
                                path: item.url,
                                imageBackends: imageBackends,
                                activeImageBackendID: activeImageBackendID,
                                onOpenPreview: onOpenPreview,
                                onRegenerateWithBackend: onRegenerateWithBackend
                            )
                            .frame(maxWidth: 280, maxHeight: 210, alignment: .leading)
                        }
                    }
                }
                .padding(.vertical, 2)
            }
        }
    }
}

/// Inline remote HTTPS Markdown image card using `RemoteImageLoader`, aspect-ratio hugging,
/// theme-matched loading placeholder, subtle domain caption, click-to-preview lightbox, and
/// graceful clickable-link fallback on HTTP 403/404/timeout errors.
struct RemoteMarkdownImageCard: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    let urlString: String
    let alt: String
    var maxWidth: CGFloat = 480
    var maxHeight: CGFloat = 360
    var onOpenPreview: ((FullscreenImagePreviewItem) -> Void)? = nil

    @State private var loadedImage: NSImage?
    @State private var didFail: Bool = false
    @State private var isHovering: Bool = false
    @State private var copied: Bool = false

    private var remoteURL: URL? { URL(string: urlString) }

    private var domainLabel: String {
        guard let host = remoteURL?.host?.lowercased() else { return "source" }
        return host.hasPrefix("www.") ? String(host.dropFirst(4)) : host
    }

    private func renderedAspectRatio(for image: NSImage) -> CGFloat {
        if let cg = image.cgImage(forProposedRect: nil, context: nil, hints: nil), cg.height > 0 {
            return CGFloat(cg.width) / CGFloat(cg.height)
        }
        guard image.size.height > 0 else { return 4.0 / 3.0 }
        return image.size.width / image.size.height
    }

    private func openPreview(_ image: NSImage) {
        guard let url = remoteURL else { return }
        onOpenPreview?(FullscreenImagePreviewItem(
            remoteURL: url,
            title: alt.isEmpty ? domainLabel : alt,
            image: image
        ))
    }

    private func copyImage(_ image: NSImage) {
        let pb = NSPasteboard.general
        pb.clearContents()
        pb.writeObjects([image])
        copied = true
        Task { @MainActor in
            try? await Task.sleep(for: .seconds(1.5))
            copied = false
        }
    }

    var body: some View {
        Group {
            if let image = loadedImage {
                let aspect = renderedAspectRatio(for: image)
                let shape = RoundedRectangle(cornerRadius: 12, style: .continuous)

                VStack(alignment: .leading, spacing: 5) {
                    Image(nsImage: image)
                        .resizable()
                        .aspectRatio(aspect, contentMode: .fit)
                        .scaleEffect(!reduceMotion && isHovering ? 1.012 : 1.0)
                        .clipShape(shape)
                        .overlay(alignment: .topTrailing) {
                            if isHovering {
                                HStack(spacing: 3) {
                                    Button {
                                        copyImage(image)
                                    } label: {
                                        Image(systemName: copied ? "checkmark" : "doc.on.doc")
                                            .font(.system(size: 11, weight: .semibold))
                                            .foregroundStyle(copied ? Color(red: 0.35, green: 0.90, blue: 0.75) : .white)
                                            .frame(width: 26, height: 24)
                                            .contentShape(Circle())
                                    }
                                    .buttonStyle(.plain)
                                    .help(copied ? "Copied" : "Copy image")

                                    if let url = remoteURL {
                                        Button {
                                            NSWorkspace.shared.open(url)
                                        } label: {
                                            Image(systemName: "arrow.up.right.square")
                                                .font(.system(size: 11, weight: .semibold))
                                                .foregroundStyle(Color.white.opacity(0.95))
                                                .frame(width: 26, height: 24)
                                                .contentShape(Circle())
                                        }
                                        .buttonStyle(.plain)
                                        .help("Open source image in browser")
                                    }

                                    Button {
                                        openPreview(image)
                                    } label: {
                                        Image(systemName: "arrow.up.left.and.arrow.down.right")
                                            .font(.system(size: 11, weight: .semibold))
                                            .foregroundStyle(Color.white.opacity(0.95))
                                            .frame(width: 26, height: 24)
                                            .contentShape(Circle())
                                    }
                                    .buttonStyle(.plain)
                                    .help("Expand full screen")
                                }
                                .padding(.horizontal, 5)
                                .padding(.vertical, 4)
                                .background(Color.black.opacity(0.62), in: Capsule())
                                .overlay(Capsule().strokeBorder(Color.white.opacity(0.20), lineWidth: 0.7))
                                .padding(8)
                                .transition(.opacity.combined(with: .scale(scale: 0.96, anchor: .topTrailing)))
                            }
                        }
                        .clipShape(shape)
                        .overlay(
                            shape.strokeBorder(
                                isHovering ? Color.primary.opacity(0.18) : SoteriaTheme.hairlineBorder,
                                lineWidth: isHovering ? 1.0 : 0.8
                            )
                        )
                        .shadow(color: isHovering ? Color.black.opacity(0.12) : .clear, radius: isHovering ? 12 : 0, x: 0, y: 3)
                        .contentShape(shape)
                        .onTapGesture { openPreview(image) }
                        .accessibilityAddTraits(.isButton)
                        .accessibilityLabel(alt.isEmpty ? "Remote image from \(domainLabel)" : alt)
                        .help("Click to view full screen")
                        .onHover { hovering in
                            guard hovering != isHovering else { return }
                            withAnimation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion)) {
                                isHovering = hovering
                            }
                        }
                        .frame(maxWidth: maxWidth, maxHeight: maxHeight, alignment: .leading)

                    HStack(spacing: 5) {
                        if !alt.isEmpty {
                            Text(alt)
                                .font(.system(size: 11.5))
                                .foregroundStyle(SoteriaTheme.textSecondary)
                                .lineLimit(1)
                                .truncationMode(.tail)
                        }
                        if let url = remoteURL {
                            Button {
                                NSWorkspace.shared.open(url)
                            } label: {
                                Text(alt.isEmpty ? domainLabel : "· \(domainLabel)")
                                    .font(.system(size: 11, design: .monospaced))
                                    .foregroundStyle(SoteriaTheme.teal)
                                    .lineLimit(1)
                            }
                            .buttonStyle(.plain)
                            .help("Open \(urlString)")
                        }
                    }
                    .frame(maxWidth: maxWidth, alignment: .leading)
                }
            } else if didFail {
                Button {
                    if let url = remoteURL {
                        NSWorkspace.shared.open(url)
                    }
                } label: {
                    HStack(spacing: 6) {
                        Image(systemName: "photo")
                            .font(.system(size: 11.5, weight: .medium))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                        Text(alt.isEmpty ? domainLabel : alt)
                            .font(.system(size: 12, weight: .medium))
                            .foregroundStyle(SoteriaTheme.textPrimary)
                            .lineLimit(1)
                            .truncationMode(.tail)
                        Text(domainLabel)
                            .font(.system(size: 10.5, design: .monospaced))
                            .foregroundStyle(SoteriaTheme.textTertiary)
                            .lineLimit(1)
                        Image(systemName: "arrow.up.right")
                            .font(.system(size: 9.5, weight: .semibold))
                            .foregroundStyle(SoteriaTheme.teal)
                    }
                    .padding(.horizontal, 10)
                    .padding(.vertical, 6)
                    .background(SoteriaTheme.well, in: Capsule())
                    .overlay(Capsule().strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 0.8))
                }
                .buttonStyle(.plain)
                .help("Open image at \(urlString)")
            } else {
                let shape = RoundedRectangle(cornerRadius: 12, style: .continuous)
                VStack(spacing: 8) {
                    ProgressView()
                        .controlSize(.small)
                    Text(alt.isEmpty ? "Loading image…" : alt)
                        .font(.system(size: 11.5))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                        .lineLimit(1)
                        .truncationMode(.middle)
                        .padding(.horizontal, 16)
                }
                .frame(maxWidth: maxWidth)
                .aspectRatio(4.0 / 3.0, contentMode: .fit)
                .frame(maxHeight: maxHeight)
                .background(SoteriaTheme.well, in: shape)
                .overlay(shape.strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 0.8))
            }
        }
        .padding(.vertical, 2)
        .task(id: urlString) {
            guard let url = remoteURL, url.scheme?.lowercased() == "https" else {
                didFail = true
                return
            }
            didFail = false
            do {
                loadedImage = try await RemoteImageLoader.shared.loadImage(from: url)
            } catch {
                if !Task.isCancelled {
                    didFail = true
                }
            }
        }
    }
}

/// Smooth concave four-pointed star/diamond echoing Soteria's brand diamond mark.
struct FourPointSparkleShape: Shape {
    func path(in rect: CGRect) -> Path {
        let w = rect.width
        let h = rect.height
        let cx = rect.midX
        let cy = rect.midY
        let waist = min(w, h) * 0.11
        var p = Path()
        p.move(to: CGPoint(x: cx, y: rect.minY))
        p.addQuadCurve(to: CGPoint(x: rect.maxX, y: cy), control: CGPoint(x: cx + waist, y: cy - waist))
        p.addQuadCurve(to: CGPoint(x: cx, y: rect.maxY), control: CGPoint(x: cx + waist, y: cy + waist))
        p.addQuadCurve(to: CGPoint(x: rect.minX, y: cy), control: CGPoint(x: cx - waist, y: cy + waist))
        p.addQuadCurve(to: CGPoint(x: cx, y: rect.minY), control: CGPoint(x: cx - waist, y: cy - waist))
        p.closeSubpath()
        return p
    }
}

/// Preset-adaptive Soteria image generation placeholder using smooth drifting tonal mesh
/// motion, sweeping diagonal light veil, breathing brand diamond mark, and matching aspect ratio.
struct ImageGeneratingPlaceholderCard: View {
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.colorSchemeContrast) private var contrast

    var label: String = "Creating your image…"
    var aspectRatio: CGFloat = 4.0 / 3.0
    @State private var startedAt: Date = Date()

    private var clampedAspect: CGFloat {
        min(max(aspectRatio, 9.0 / 16.0), 21.0 / 9.0)
    }

    private var baseSurface: Color {
        SoteriaTheme.well
    }

    private var primaryMist: Color {
        SoteriaTheme.elevated
    }

    private var secondaryMist: Color {
        SoteriaTheme.borderStrong.opacity(colorScheme == .dark ? 0.42 : 0.30)
    }

    private var accentMist: Color {
        SoteriaTheme.accentSoft.opacity(colorScheme == .dark ? 1.0 : 0.95)
    }

    var body: some View {
        let isDark = colorScheme == .dark
        TimelineView(.animation(minimumInterval: 1.0 / 60.0, paused: reduceMotion)) { context in
            let t = reduceMotion ? 0.0 : context.date.timeIntervalSince(startedAt)
            let elapsedSeconds = max(0, Int(context.date.timeIntervalSince(startedAt)))
            let shimmerProgress = reduceMotion ? 0.35 : (t * 0.38).truncatingRemainder(dividingBy: 1.0)
            let pulse = reduceMotion ? 1.0 : (0.95 + 0.075 * sin(t * 2.0))
            let sparkleAngle = reduceMotion ? 0.0 : sin(t * 1.05) * 9.0
            let rimAngle = reduceMotion ? 40.0 : (t * 36.0).truncatingRemainder(dividingBy: 360.0)
            let textOpacity = reduceMotion ? 0.88 : (0.64 + 0.32 * (0.5 + 0.5 * sin(t * 2.1)))

            ZStack {
                baseSurface

                // Drifting preset-aligned tonal light blobs
                GeometryReader { geo in
                    let w = geo.size.width
                    let h = geo.size.height

                    ZStack {
                        Circle()
                            .fill(primaryMist.opacity(isDark ? 0.65 : 0.85))
                            .frame(width: max(w, h) * 0.78, height: max(w, h) * 0.78)
                            .position(
                                x: w * (0.28 + 0.22 * sin(t * 0.52)),
                                y: h * (0.30 + 0.20 * cos(t * 0.44))
                            )

                        Circle()
                            .fill(secondaryMist.opacity(isDark ? 0.55 : 0.65))
                            .frame(width: max(w, h) * 0.72, height: max(w, h) * 0.72)
                            .position(
                                x: w * (0.74 + 0.16 * cos(t * 0.58 + 1.1)),
                                y: h * (0.68 + 0.18 * sin(t * 0.48 + 0.9))
                            )

                        Circle()
                            .fill(accentMist.opacity(isDark ? 0.75 : 0.68))
                            .frame(width: max(w, h) * 0.62, height: max(w, h) * 0.62)
                            .position(
                                x: w * (0.66 + 0.20 * sin(t * 0.46 + 2.2)),
                                y: h * (0.34 + 0.22 * cos(t * 0.54 + 1.7))
                            )

                        Circle()
                            .fill(SoteriaTheme.accent.opacity(isDark ? 0.18 : 0.12))
                            .frame(width: max(w, h) * 0.52, height: max(w, h) * 0.52)
                            .position(
                                x: w * (0.26 + 0.18 * cos(t * 0.49 + 3.0)),
                                y: h * (0.70 + 0.15 * sin(t * 0.43 + 2.4))
                            )
                    }
                    .blur(radius: 42)
                }

                // Soft diagonal sweeping sheen
                GeometryReader { geo in
                    let w = geo.size.width
                    let offset = (shimmerProgress * 2.4 - 0.7) * w
                    LinearGradient(
                        stops: [
                            .init(color: .clear, location: 0.0),
                            .init(color: SoteriaTheme.innerHighlight.opacity(isDark ? 0.95 : 0.65), location: 0.5),
                            .init(color: .clear, location: 1.0),
                        ],
                        startPoint: .topLeading,
                        endPoint: .bottomTrailing
                    )
                    .frame(width: w * 0.62)
                    .offset(x: offset)
                    .blur(radius: 12)
                }

                // Calm centered Soteria diamond/sparkle mark + status label
                VStack(spacing: 11) {
                    ZStack {
                        FourPointSparkleShape()
                            .fill(SoteriaTheme.accent.opacity(isDark ? 0.34 : 0.24))
                            .frame(width: 34, height: 34)
                            .blur(radius: 9)
                            .scaleEffect(pulse * 1.15)

                        FourPointSparkleShape()
                            .fill(
                                LinearGradient(
                                    colors: [SoteriaTheme.accent, SoteriaTheme.secondarySeries],
                                    startPoint: .topLeading,
                                    endPoint: .bottomTrailing
                                )
                            )
                            .frame(width: 24, height: 24)
                            .rotationEffect(.degrees(sparkleAngle))
                            .scaleEffect(pulse)
                    }

                    VStack(spacing: 3) {
                        Text(label)
                            .font(.system(size: 13, weight: .medium))
                            .foregroundStyle(SoteriaTheme.textPrimary.opacity(0.88))
                            .opacity(textOpacity)

                        if elapsedSeconds >= 1 {
                            Text("\(elapsedSeconds)s")
                                .font(.system(size: 10.5, weight: .medium, design: .monospaced))
                                .foregroundStyle(SoteriaTheme.textTertiary)
                        }
                    }
                }
            }
            .aspectRatio(clampedAspect, contentMode: .fit)
            .frame(maxWidth: 480, maxHeight: 420, alignment: .leading)
            .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
            .overlay(
                ZStack {
                    RoundedRectangle(cornerRadius: 14, style: .continuous)
                        .strokeBorder(
                            SoteriaTheme.hairlineColor(contrast: contrast, strong: contrast == .increased),
                            lineWidth: contrast == .increased ? 1.1 : 1.0
                        )

                    RoundedRectangle(cornerRadius: 14, style: .continuous)
                        .strokeBorder(
                            AngularGradient(
                                colors: [
                                    .clear,
                                    SoteriaTheme.accent.opacity(isDark ? 0.34 : 0.28),
                                    .clear,
                                    .clear,
                                ],
                                center: .center,
                                angle: .degrees(rimAngle)
                            ),
                            lineWidth: 1
                        )
                }
            )
            .shadow(color: SoteriaTheme.ambientShadowColor(isDark: isDark), radius: 12, x: 0, y: 4)
        }
        .padding(.vertical, 4)
        .accessibilityElement(children: .combine)
        .accessibilityLabel(label)
    }
}

/// Minimal inline generated image card backed by off-main `LocalImageLoader` + `NSCache`
/// with hover overlay actions and click-to-preview lightbox (zero `AppState` subscription).
struct GeneratedImageInlineCard: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let path: String
    var imageBackends: [ImageBackendItem] = []
    var activeImageBackendID: String? = nil
    var onOpenPreview: ((FullscreenImagePreviewItem) -> Void)? = nil
    var onRegenerateWithBackend: ((ImageBackendItem) -> Void)? = nil

    @State private var loadedImage: NSImage?
    @State private var loadAttempted: Bool = false
    @State private var copied: Bool = false
    @State private var isHovering: Bool = false

    init(
        path: String,
        imageBackends: [ImageBackendItem] = [],
        activeImageBackendID: String? = nil,
        onOpenPreview: ((FullscreenImagePreviewItem) -> Void)? = nil,
        onRegenerateWithBackend: ((ImageBackendItem) -> Void)? = nil
    ) {
        self.path = path
        self.imageBackends = imageBackends
        self.activeImageBackendID = activeImageBackendID
        self.onOpenPreview = onOpenPreview
        self.onRegenerateWithBackend = onRegenerateWithBackend
        _loadedImage = State(initialValue: LocalImageLoader.cachedImage(forPath: path))
    }

    private var fileName: String {
        URL(fileURLWithPath: path).lastPathComponent
    }

    private func openPreview(_ image: NSImage) {
        onOpenPreview?(FullscreenImagePreviewItem(path: path, image: image))
    }

    private func copyImage(_ image: NSImage) {
        let pb = NSPasteboard.general
        pb.clearContents()
        pb.writeObjects([image])
        copied = true
        Task { @MainActor in
            try? await Task.sleep(for: .seconds(1.5))
            copied = false
        }
    }

    private func saveImageAs(_ image: NSImage) {
        let panel = NSSavePanel()
        panel.allowedContentTypes = [.png]
        panel.nameFieldStringValue = fileName.isEmpty ? "generated-image.png" : fileName
        panel.canCreateDirectories = true
        guard panel.runModal() == .OK, let dest = panel.url else { return }
        if FileManager.default.fileExists(atPath: path) {
            try? FileManager.default.removeItem(at: dest)
            try? FileManager.default.copyItem(at: URL(fileURLWithPath: path), to: dest)
        } else if let tiff = image.tiffRepresentation,
                  let rep = NSBitmapImageRep(data: tiff),
                  let png = rep.representation(using: .png, properties: [:]) {
            try? png.write(to: dest)
        }
    }

    private func renderedAspectRatio(for image: NSImage) -> CGFloat {
        if let cg = image.cgImage(forProposedRect: nil, context: nil, hints: nil), cg.height > 0 {
            return CGFloat(cg.width) / CGFloat(cg.height)
        }
        guard image.size.height > 0 else { return 1.0 }
        return image.size.width / image.size.height
    }

    var body: some View {
        Group {
            if let image = loadedImage {
                let aspect = renderedAspectRatio(for: image)
                let showRegenerate = imageBackends.count >= 2 && onRegenerateWithBackend != nil
                let shape = RoundedRectangle(cornerRadius: 14, style: .continuous)

                Image(nsImage: image)
                    .resizable()
                    .aspectRatio(aspect, contentMode: .fit)
                    .scaleEffect(!reduceMotion && isHovering ? 1.012 : 1.0)
                    .clipShape(shape)
                    .overlay(alignment: .topTrailing) {
                        if isHovering {
                            HStack(spacing: 3) {
                                hoverIconButton(
                                    systemName: copied ? "checkmark" : "doc.on.doc",
                                    tint: copied ? Color(red: 0.35, green: 0.90, blue: 0.75) : .white,
                                    help: copied ? "Copied" : "Copy image"
                                ) { copyImage(image) }

                                hoverIconButton(
                                    systemName: "square.and.arrow.down",
                                    help: "Save image…"
                                ) { saveImageAs(image) }

                                hoverIconButton(
                                    systemName: "arrow.up.left.and.arrow.down.right",
                                    help: "Expand full screen"
                                ) { openPreview(image) }
                            }
                            .padding(.horizontal, 5)
                            .padding(.vertical, 4)
                            .background(Color.black.opacity(0.62), in: Capsule())
                            .overlay(Capsule().strokeBorder(Color.white.opacity(0.20), lineWidth: 0.7))
                            .padding(10)
                            .transition(.opacity.combined(with: .scale(scale: 0.96, anchor: .topTrailing)))
                        }
                    }
                    .overlay(alignment: .bottom) {
                        if isHovering && showRegenerate {
                            LinearGradient(
                                colors: [.clear, Color.black.opacity(0.42)],
                                startPoint: .top,
                                endPoint: .bottom
                            )
                            .frame(height: 52)
                            .overlay(alignment: .bottomLeading) {
                                Menu {
                                    ForEach(imageBackends) { backend in
                                        let isActive = activeImageBackendID == backend.id
                                        Button {
                                            onRegenerateWithBackend?(backend)
                                        } label: {
                                            HStack {
                                                Text(backend.name)
                                                if isActive {
                                                    Image(systemName: "checkmark")
                                                }
                                            }
                                        }
                                    }
                                } label: {
                                    HStack(spacing: 4) {
                                        Image(systemName: "arrow.clockwise")
                                            .font(.system(size: 10.5, weight: .semibold))
                                        Text("Regenerate with…")
                                            .font(.system(size: 11, weight: .medium))
                                    }
                                    .foregroundStyle(Color.white.opacity(0.95))
                                    .padding(.horizontal, 9)
                                    .padding(.vertical, 5)
                                    .background(Color.black.opacity(0.58), in: Capsule())
                                    .overlay(Capsule().strokeBorder(Color.white.opacity(0.18), lineWidth: 0.7))
                                }
                                .menuStyle(.borderlessButton)
                                .menuIndicator(.hidden)
                                .fixedSize()
                                .padding(10)
                            }
                            .transition(.opacity)
                        }
                    }
                    .clipShape(shape)
                    .overlay(
                        shape.strokeBorder(
                            isHovering
                                ? Color.primary.opacity(0.18)
                                : SoteriaTheme.hairlineBorder,
                            lineWidth: isHovering ? 1.0 : 0.8
                        )
                    )
                    .shadow(color: isHovering ? Color.black.opacity(0.12) : .clear, radius: isHovering ? 14 : 0, x: 0, y: 3)
                    .contentShape(shape)
                    .onTapGesture { openPreview(image) }
                    .accessibilityAddTraits(.isButton)
                    .accessibilityLabel("Generated image. Click to view full screen.")
                    .help("Click to view full screen")
                    .onHover { hovering in
                        guard hovering != isHovering else { return }
                        withAnimation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion)) {
                            isHovering = hovering
                        }
                        if hovering {
                            NSCursor.pointingHand.push()
                        } else {
                            NSCursor.pop()
                        }
                    }
                    .frame(maxWidth: 480, maxHeight: 420, alignment: .leading)
                    .padding(.vertical, 4)
                    .onDisappear {
                        if isHovering {
                            isHovering = false
                            NSCursor.pop()
                        }
                    }
            } else if !loadAttempted {
                RoundedRectangle(cornerRadius: 14, style: .continuous)
                    .fill(SoteriaTheme.well)
                    .overlay(
                        RoundedRectangle(cornerRadius: 14, style: .continuous)
                            .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 0.8)
                    )
                    .frame(width: 240, height: 180)
                    .padding(.vertical, 4)
            }
        }
        .task(id: path) {
            if let cached = LocalImageLoader.cachedImage(forPath: path) {
                loadedImage = cached
                loadAttempted = true
                return
            }
            let decoded = await LocalImageLoader.shared.loadImage(forPath: path)
            if !Task.isCancelled {
                loadedImage = decoded
                loadAttempted = true
            }
        }
    }

    private func hoverIconButton(
        systemName: String,
        tint: Color = .white,
        help: String,
        action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            Image(systemName: systemName)
                .font(.system(size: 11, weight: .semibold))
                .foregroundStyle(tint.opacity(0.95))
                .frame(width: 26, height: 24)
                .contentShape(Circle())
        }
        .buttonStyle(.plain)
        .help(help)
    }
}

/// Compact inline backend switcher rendered in the chat composer only when 2+ image backends are configured.
struct ComposerImageBackendChip: View {
    @EnvironmentObject var state: AppState
    @State private var isHovering: Bool = false

    private var activeBackend: ImageBackendItem? {
        if let id = state.imageGenConfig.activeBackendID,
           let match = state.imageGenConfig.backends.first(where: { $0.id == id }) {
            return match
        }
        return state.imageGenConfig.backends.first
    }

    var body: some View {
        Menu {
            ForEach(state.imageGenConfig.backends) { backend in
                let isActive = activeBackend?.id == backend.id
                let tag = (backend.kind == "local_mlx" || backend.kind == "local_http") ? "Local" : "Cloud"
                Button {
                    Task { await state.setActiveImageBackend(id: backend.id) }
                } label: {
                    HStack {
                        Text("\(backend.name) · \(tag)")
                        if isActive {
                            Image(systemName: "checkmark")
                        }
                    }
                }
            }
        } label: {
            HStack(spacing: 4.5) {
                Image(systemName: "photo")
                    .font(.system(size: 11, weight: .medium))
                    .foregroundStyle(SoteriaTheme.textSecondary)
                Text(activeBackend?.name ?? "Image")
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(SoteriaTheme.textSecondary)
                    .lineLimit(1)
                    .frame(maxWidth: 118, alignment: .leading)
                Image(systemName: "chevron.down")
                    .font(.system(size: 8.5, weight: .semibold))
                    .foregroundStyle(SoteriaTheme.textTertiary)
            }
            .padding(.horizontal, 9)
            .padding(.vertical, 5)
            .background(isHovering ? SoteriaTheme.hoverWash : Color.clear, in: Capsule())
        }
        .menuStyle(.borderlessButton)
        .menuIndicator(.hidden)
        .fixedSize()
        .onHover { isHovering = $0 }
        .help("Select active image generation backend")
    }
}

/// Edge-to-edge full-screen lightbox viewer with zoom, pan, copy, save-as, reveal, and keyboard shortcuts.
struct FullscreenImagePreviewOverlay: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    let item: FullscreenImagePreviewItem
    let onDismiss: () -> Void

    @State private var scale: CGFloat = 1.0
    @State private var lastScale: CGFloat = 1.0
    @State private var offset: CGSize = .zero
    @State private var lastOffset: CGSize = .zero
    @State private var copied: Bool = false

    private var fileName: String {
        URL(fileURLWithPath: item.path).lastPathComponent
    }

    private var dimensionLabel: String {
        if let cg = item.image.cgImage(forProposedRect: nil, context: nil, hints: nil) {
            return "\(cg.width) × \(cg.height)"
        }
        let w = Int(item.image.size.width.rounded())
        let h = Int(item.image.size.height.rounded())
        return "\(w) × \(h)"
    }

    private func clampScale(_ value: CGFloat) -> CGFloat {
        min(max(value, 0.5), 4.0)
    }

    private func resetZoom() {
        withAnimation(SoteriaMotion.resolve(SoteriaMotion.smooth, reduceMotion: reduceMotion)) {
            scale = 1.0
            lastScale = 1.0
            offset = .zero
            lastOffset = .zero
        }
    }

    private func setZoom(_ next: CGFloat) {
        let clamped = clampScale(next)
        withAnimation(SoteriaMotion.resolve(SoteriaMotion.snappy, reduceMotion: reduceMotion)) {
            scale = clamped
            lastScale = clamped
            if clamped <= 1.01 {
                offset = .zero
                lastOffset = .zero
            }
        }
    }

    private func copyImage() {
        let pb = NSPasteboard.general
        pb.clearContents()
        pb.writeObjects([item.image])
        copied = true
        Task { @MainActor in
            try? await Task.sleep(for: .seconds(1.5))
            copied = false
        }
    }

    private func saveImageAs() {
        let panel = NSSavePanel()
        panel.allowedContentTypes = [.png]
        panel.nameFieldStringValue = fileName.isEmpty ? "generated-image.png" : fileName
        panel.canCreateDirectories = true
        guard panel.runModal() == .OK, let dest = panel.url else { return }
        if FileManager.default.fileExists(atPath: item.path) {
            try? FileManager.default.removeItem(at: dest)
            try? FileManager.default.copyItem(at: URL(fileURLWithPath: item.path), to: dest)
        } else if let tiff = item.image.tiffRepresentation,
                  let rep = NSBitmapImageRep(data: tiff),
                  let png = rep.representation(using: .png, properties: [:]) {
            try? png.write(to: dest)
        }
    }

    var body: some View {
        ZStack {
            Rectangle()
                .fill(Color.black.opacity(reduceTransparency ? 0.94 : 0.86))
                .background {
                    if !reduceTransparency {
                        Rectangle().fill(.ultraThinMaterial.opacity(0.5))
                    }
                }
                .ignoresSafeArea()
                .onTapGesture { onDismiss() }

            Image(nsImage: item.image)
                .resizable()
                .scaledToFit()
                .padding(.horizontal, 48)
                .padding(.top, 76)
                .padding(.bottom, 54)
                .shadow(color: Color.black.opacity(0.55), radius: 36, x: 0, y: 12)
                .scaleEffect(scale)
                .offset(offset)
                .gesture(
                    MagnificationGesture()
                        .onChanged { value in
                            scale = clampScale(lastScale * value)
                        }
                        .onEnded { _ in
                            lastScale = scale
                            if scale <= 1.01 {
                                resetZoom()
                            }
                        }
                )
                .simultaneousGesture(
                    DragGesture(minimumDistance: 2)
                        .onChanged { value in
                            guard scale > 1.01 else { return }
                            offset = CGSize(
                                width: lastOffset.width + value.translation.width,
                                height: lastOffset.height + value.translation.height
                            )
                        }
                        .onEnded { _ in
                            lastOffset = offset
                        }
                )
                .onTapGesture(count: 2) {
                    if scale > 1.05 {
                        resetZoom()
                    } else {
                        setZoom(2.0)
                    }
                }

            VStack {
                HStack(spacing: 10) {
                    HStack(spacing: 8) {
                        Image(systemName: "photo")
                            .font(.system(size: 11.5, weight: .medium))
                            .foregroundStyle(Color.white.opacity(0.75))
                        Text(dimensionLabel)
                            .font(.system(size: 11.5, weight: .medium, design: .monospaced))
                            .foregroundStyle(Color.white.opacity(0.9))
                    }
                    .padding(.horizontal, 12)
                    .padding(.vertical, 7)
                    .background(Color.white.opacity(0.11), in: Capsule())
                    .overlay(Capsule().strokeBorder(Color.white.opacity(0.16), lineWidth: 0.75))

                    Spacer()

                    HStack(spacing: 4) {
                        overlayIconButton(systemName: "minus.magnifyingglass", help: "Zoom out (⌘-)") {
                            setZoom(scale - 0.25)
                        }
                        Button {
                            resetZoom()
                        } label: {
                            Text("\(Int((scale * 100).rounded()))%")
                                .font(.system(size: 11.5, weight: .medium, design: .monospaced))
                                .foregroundStyle(Color.white.opacity(0.92))
                                .frame(minWidth: 46)
                                .padding(.vertical, 5)
                                .contentShape(Capsule())
                        }
                        .buttonStyle(.plain)
                        .help("Reset zoom (⌘0)")
                        overlayIconButton(systemName: "plus.magnifyingglass", help: "Zoom in (⌘+)") {
                            setZoom(scale + 0.25)
                        }

                        Divider()
                            .frame(height: 16)
                            .background(Color.white.opacity(0.2))
                            .padding(.horizontal, 4)

                        overlayIconButton(
                            systemName: copied ? "checkmark" : "doc.on.doc",
                            tint: copied ? Color(red: 0.35, green: 0.90, blue: 0.75) : .white,
                            help: copied ? "Copied" : "Copy image (⌘C)",
                            action: copyImage
                        )
                        overlayIconButton(systemName: "square.and.arrow.down", help: "Save As…", action: saveImageAs)
                        if let remoteURL = item.remoteURL {
                            overlayIconButton(systemName: "arrow.up.right.square", help: "Open source in browser") {
                                NSWorkspace.shared.open(remoteURL)
                            }
                        } else {
                            overlayIconButton(systemName: "folder", help: "Reveal in Finder") {
                                NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: item.path)])
                            }
                        }
                    }
                    .padding(.horizontal, 6)
                    .padding(.vertical, 4)
                    .background(Color.white.opacity(0.11), in: Capsule())
                    .overlay(Capsule().strokeBorder(Color.white.opacity(0.16), lineWidth: 0.75))

                    Button(action: onDismiss) {
                        Image(systemName: "xmark")
                            .font(.system(size: 12, weight: .semibold))
                            .foregroundStyle(Color.white.opacity(0.95))
                            .frame(width: 30, height: 30)
                            .background(Color.white.opacity(0.14), in: Circle())
                            .overlay(Circle().strokeBorder(Color.white.opacity(0.18), lineWidth: 0.75))
                    }
                    .buttonStyle(.plain)
                    .keyboardShortcut(.cancelAction)
                    .help("Close (Esc)")
                }
                .padding(.horizontal, 22)
                .padding(.top, 20)

                Spacer()

                Text("Esc to close · Double-click to zoom")
                    .font(.system(size: 11, weight: .medium))
                    .foregroundStyle(Color.white.opacity(0.48))
                    .padding(.bottom, 18)
                    .allowsHitTesting(false)
            }

            Group {
                Button("") { copyImage() }.keyboardShortcut("c", modifiers: .command)
                Button("") { setZoom(scale + 0.25) }.keyboardShortcut("=", modifiers: .command)
                Button("") { setZoom(scale + 0.25) }.keyboardShortcut("+", modifiers: .command)
                Button("") { setZoom(scale - 0.25) }.keyboardShortcut("-", modifiers: .command)
                Button("") { resetZoom() }.keyboardShortcut("0", modifiers: .command)
            }
            .opacity(0)
            .frame(width: 0, height: 0)
            .allowsHitTesting(false)
        }
        .transition(
            reduceMotion
                ? .opacity
                : .opacity.combined(with: .scale(scale: 0.96))
        )
        .zIndex(50)
    }

    private func overlayIconButton(
        systemName: String,
        tint: Color = .white,
        help: String,
        action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            Image(systemName: systemName)
                .font(.system(size: 12, weight: .medium))
                .foregroundStyle(tint.opacity(0.92))
                .frame(width: 28, height: 26)
                .contentShape(Circle())
        }
        .buttonStyle(.plain)
        .help(help)
    }
}
