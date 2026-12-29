import AppKit
import Foundation
import ImageIO
import PDFKit
import UniformTypeIdentifiers

public enum AttachmentKind: String, Codable, Equatable, Sendable {
    case image
    case text
    case pdf
}

public struct SentAttachment: Identifiable, Equatable, Codable, Sendable {
    public let id: String
    public let kind: AttachmentKind
    public let name: String
    public let mimeType: String
    public let sizeBytes: Int
    public let thumbnailBase64: String?
    public let truncated: Bool

    public init(
        id: String,
        kind: AttachmentKind,
        name: String,
        mimeType: String,
        sizeBytes: Int,
        thumbnailBase64: String? = nil,
        truncated: Bool = false
    ) {
        self.id = id
        self.kind = kind
        self.name = name
        self.mimeType = mimeType
        self.sizeBytes = sizeBytes
        self.thumbnailBase64 = thumbnailBase64
        self.truncated = truncated
    }

    public var formattedSize: String {
        AttachmentPipeline.formatByteCount(sizeBytes)
    }

    public var thumbnailImage: NSImage? {
        guard let b64 = thumbnailBase64,
              let data = Data(base64Encoded: b64)
        else { return nil }
        return NSImage(data: data)
    }

    public static func decode(from raw: [String: Any]) -> SentAttachment? {
        guard let name = raw["name"] as? String, !name.isEmpty else { return nil }
        let id = (raw["id"] as? String) ?? UUID().uuidString
        let kindRaw = (raw["kind"] as? String) ?? "text"
        let kind = AttachmentKind(rawValue: kindRaw) ?? .text
        let mime = (raw["mime_type"] as? String) ?? "application/octet-stream"
        let size = (raw["size_bytes"] as? Int) ?? (raw["size_bytes"] as? NSNumber)?.intValue ?? 0
        let thumb = raw["thumbnail_base64"] as? String
        let truncated = (raw["truncated"] as? Bool) ?? false
        return SentAttachment(
            id: id,
            kind: kind,
            name: name,
            mimeType: mime,
            sizeBytes: size,
            thumbnailBase64: thumb,
            truncated: truncated
        )
    }
}

public struct PendingAttachment: Identifiable, Equatable {
    public let id: String
    public let kind: AttachmentKind
    public let name: String
    public let mimeType: String
    public let sizeBytes: Int
    public let fileURL: URL?
    public let base64Data: String?
    public let thumbnailData: Data?
    public let textContent: String?
    public let truncated: Bool

    public init(
        id: String = UUID().uuidString,
        kind: AttachmentKind,
        name: String,
        mimeType: String,
        sizeBytes: Int,
        fileURL: URL? = nil,
        base64Data: String? = nil,
        thumbnailData: Data? = nil,
        textContent: String? = nil,
        truncated: Bool = false
    ) {
        self.id = id
        self.kind = kind
        self.name = name
        self.mimeType = mimeType
        self.sizeBytes = sizeBytes
        self.fileURL = fileURL
        self.base64Data = base64Data
        self.thumbnailData = thumbnailData
        self.textContent = textContent
        self.truncated = truncated
    }

    public var formattedSize: String {
        AttachmentPipeline.formatByteCount(sizeBytes)
    }

    public var thumbnailImage: NSImage? {
        if let data = thumbnailData, let img = NSImage(data: data) {
            return img
        }
        if kind == .image, let b64 = base64Data, let data = Data(base64Encoded: b64) {
            return NSImage(data: data)
        }
        return nil
    }

    public var previewImage: NSImage? {
        guard kind == .image else { return nil }
        if let b64 = base64Data, let data = Data(base64Encoded: b64), let img = NSImage(data: data) {
            return img
        }
        return thumbnailImage
    }

    public func toRPCParam() -> [String: Any] {
        var obj: [String: Any] = [
            "id": id,
            "kind": kind.rawValue,
            "name": name,
            "mime_type": mimeType,
            "size_bytes": sizeBytes,
            "truncated": truncated,
        ]
        if let base64Data {
            obj["base64_data"] = base64Data
        }
        if let thumbnailData {
            obj["thumbnail_base64"] = thumbnailData.base64EncodedString()
        }
        if let textContent {
            obj["text_content"] = textContent
        }
        return obj
    }

    public func toSentAttachment() -> SentAttachment {
        SentAttachment(
            id: id,
            kind: kind,
            name: name,
            mimeType: mimeType,
            sizeBytes: sizeBytes,
            thumbnailBase64: thumbnailData?.base64EncodedString(),
            truncated: truncated
        )
    }
}

public enum AttachmentIngestionOutcome: Equatable {
    case attached(PendingAttachment)
    case unsupported(message: String)
    case failed(message: String)
}

public struct ComposerSendGuardResult: Equatable {
    public let canSend: Bool
    public let visionBlockedBanner: String?

    public init(canSend: Bool, visionBlockedBanner: String?) {
        self.canSend = canSend
        self.visionBlockedBanner = visionBlockedBanner
    }
}

public enum AttachmentPipeline {
    public static let maxImageDimension: CGFloat = 2048
    public static let maxImageBytes: Int = 4 * 1024 * 1024
    public static let maxPDFBytes: Int = 15 * 1024 * 1024
    public static let maxTextChars: Int = 160_000
    public static let thumbnailMaxDimension: CGFloat = 160

    public static let imageExtensions: Set<String> = [
        "png", "jpg", "jpeg", "webp", "gif", "heic", "heif", "tiff", "tif", "bmp",
    ]

    public static let textExtensions: Set<String> = [
        "rs", "swift", "py", "ts", "tsx", "js", "jsx", "mjs", "cjs",
        "md", "markdown", "txt", "json", "jsonl", "toml", "yaml", "yml",
        "csv", "tsv", "log", "xml", "html", "htm", "css", "scss", "less",
        "sql", "sh", "zsh", "bash", "fish", "c", "h", "cpp", "hpp", "cc",
        "m", "mm", "go", "java", "kt", "kts", "rb", "php", "r", "tex",
        "ini", "cfg", "conf", "plist", "svg", "env", "gitignore",
        "dockerfile", "makefile", "gradle", "lock", "diff", "patch",
    ]

    public static let rejectedBinaryExtensions: Set<String> = [
        "dmg", "zip", "tar", "gz", "tgz", "bz2", "xz", "7z", "rar",
        "app", "pkg", "mp4", "mov", "avi", "mkv", "webm", "m4v",
        "mp3", "wav", "m4a", "flac", "aac", "ogg",
        "exe", "dll", "dylib", "so", "a", "o", "bin", "iso", "wasm",
        "class", "jar", "pyc", "pyo", "sqlite", "db", "psd", "ai", "sketch",
    ]

    public static func formatByteCount(_ bytes: Int) -> String {
        if bytes < 1024 {
            return "\(max(0, bytes)) B"
        }
        let kb = Double(bytes) / 1024.0
        if kb < 1024.0 {
            return String(format: "%.0f KB", kb)
        }
        let mb = kb / 1024.0
        return String(format: "%.1f MB", mb)
    }

    public static func composerSendGuard(
        draftText: String,
        attachments: [PendingAttachment],
        activeModelSupportsVision: Bool,
        activeModelName: String
    ) -> ComposerSendGuardResult {
        let hasImage = attachments.contains { $0.kind == .image }
        if hasImage && !activeModelSupportsVision {
            let label = activeModelName.trimmingCharacters(in: .whitespacesAndNewlines)
            let display = label.isEmpty ? "The selected model" : label
            return ComposerSendGuardResult(
                canSend: false,
                visionBlockedBanner: "\(display) doesn't support image input"
            )
        }
        let hasPrompt = !draftText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        return ComposerSendGuardResult(
            canSend: hasPrompt || !attachments.isEmpty,
            visionBlockedBanner: nil
        )
    }

    public static func ingestFile(url: URL) -> AttachmentIngestionOutcome {
        let name = url.lastPathComponent
        let ext = url.pathExtension.lowercased()

        var isDir: ObjCBool = false
        if FileManager.default.fileExists(atPath: url.path, isDirectory: &isDir), isDir.boolValue {
            if ext == "app" {
                return .unsupported(message: "Unsupported file type: .app")
            }
            return .unsupported(message: "Folders cannot be attached as files")
        }

        if rejectedBinaryExtensions.contains(ext) {
            return .unsupported(message: "Unsupported file type: .\(ext)")
        }

        if imageExtensions.contains(ext) {
            return ingestImageFile(url: url, name: name)
        }

        if ext == "pdf" {
            return ingestPDFFile(url: url, name: name)
        }

        if textExtensions.contains(ext) || isKnownTextFilename(name) {
            return ingestTextFile(url: url, name: name, ext: ext)
        }

        // Unknown extension: probe small files for valid UTF-8 text without NUL bytes.
        guard let data = try? Data(contentsOf: url, options: .mappedIfSafe) else {
            return .failed(message: "Could not read \(name)")
        }
        if data.count <= 2 * 1024 * 1024,
           !data.contains(0),
           let text = String(data: data, encoding: .utf8)
        {
            return buildTextAttachment(name: name, ext: ext, url: url, rawBytes: data.count, text: text)
        }

        let label = ext.isEmpty ? name : ".\(ext)"
        return .unsupported(message: "Unsupported file type: \(label)")
    }

    public static func ingestClipboardImage(
        _ image: NSImage,
        filename: String? = nil
    ) -> AttachmentIngestionOutcome {
        guard let normalized = normalizeImage(image) else {
            return .failed(message: "Could not process clipboard image")
        }
        let resolvedName: String
        if let filename, !filename.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            resolvedName = filename
        } else {
            let formatter = DateFormatter()
            formatter.dateFormat = "yyyyMMdd-HHmmss"
            let ext = normalized.mimeType == "image/jpeg" ? "jpg" : "png"
            resolvedName = "clipboard-image-\(formatter.string(from: Date())).\(ext)"
        }
        return .attached(PendingAttachment(
            kind: .image,
            name: resolvedName,
            mimeType: normalized.mimeType,
            sizeBytes: normalized.data.count,
            fileURL: nil,
            base64Data: normalized.data.base64EncodedString(),
            thumbnailData: normalized.thumbnailData,
            textContent: nil,
            truncated: false
        ))
    }

    /// Inspects `NSPasteboard` for file URLs or raw images (PNG/TIFF/NSImage).
    /// Returns `handled: false` for plain text so standard text pasting proceeds untouched.
    public static func ingestPasteboard(
        _ pasteboard: NSPasteboard
    ) -> (handled: Bool, outcomes: [AttachmentIngestionOutcome]) {
        // 1. Finder file URLs
        if let urls = pasteboard.readObjects(
            forClasses: [NSURL.self],
            options: [.urlReadingFileURLsOnly: true]
        ) as? [URL], !urls.isEmpty {
            let outcomes = urls.map { ingestFile(url: $0) }
            return (true, outcomes)
        }

        // 2. Raw clipboard image (e.g. macOS ⌘⌃⇧4 TIFF screenshot or copied PNG)
        // Only intercept if image data is present on the pasteboard and not a pure text copy.
        let types = pasteboard.types ?? []
        let hasDirectImageType = types.contains(.png)
            || types.contains(.tiff)
            || types.contains(NSPasteboard.PasteboardType(UTType.jpeg.identifier))
            || types.contains(NSPasteboard.PasteboardType(UTType.heic.identifier))
        let hasPlainText = (pasteboard.string(forType: .string)?.isEmpty == false)

        if hasDirectImageType && !hasPlainText {
            if let pngData = pasteboard.data(forType: .png), let img = NSImage(data: pngData) {
                return (true, [ingestClipboardImage(img)])
            }
            if let tiffData = pasteboard.data(forType: .tiff), let img = NSImage(data: tiffData) {
                return (true, [ingestClipboardImage(img)])
            }
            if let img = NSImage(pasteboard: pasteboard) {
                return (true, [ingestClipboardImage(img)])
            }
        }

        // 3. Plain text: fall through to native text pasting
        return (false, [])
    }

    // MARK: - Private helpers

    private static func isKnownTextFilename(_ name: String) -> Bool {
        let lower = name.lowercased()
        return lower == "makefile" || lower == "dockerfile" || lower == "readme"
            || lower == "license" || lower == "gemfile" || lower == "podfile"
            || lower == "procfile" || lower == "cmakelists.txt"
    }

    private static func ingestImageFile(url: URL, name: String) -> AttachmentIngestionOutcome {
        guard let rawData = try? Data(contentsOf: url),
              let image = NSImage(data: rawData)
        else {
            return .failed(message: "Could not decode image: \(name)")
        }
        guard let normalized = normalizeImage(image) else {
            return .failed(message: "Could not normalize image: \(name)")
        }
        return .attached(PendingAttachment(
            kind: .image,
            name: name,
            mimeType: normalized.mimeType,
            sizeBytes: normalized.data.count,
            fileURL: url,
            base64Data: normalized.data.base64EncodedString(),
            thumbnailData: normalized.thumbnailData,
            textContent: nil,
            truncated: false
        ))
    }

    private static func ingestTextFile(url: URL, name: String, ext: String) -> AttachmentIngestionOutcome {
        guard let data = try? Data(contentsOf: url) else {
            return .failed(message: "Could not read \(name)")
        }
        guard let text = String(data: data, encoding: .utf8) ?? String(data: data, encoding: .isoLatin1) else {
            return .unsupported(message: "Unsupported file type: .\(ext)")
        }
        return buildTextAttachment(name: name, ext: ext, url: url, rawBytes: data.count, text: text)
    }

    private static func buildTextAttachment(
        name: String,
        ext: String,
        url: URL,
        rawBytes: Int,
        text: String
    ) -> AttachmentIngestionOutcome {
        let truncated = text.count > maxTextChars
        let finalText: String
        if truncated {
            finalText = String(text.prefix(maxTextChars)) + "\n\n[Truncated at \(maxTextChars) characters]"
        } else {
            finalText = text
        }
        let mime = mimeType(forTextExtension: ext)
        return .attached(PendingAttachment(
            kind: .text,
            name: name,
            mimeType: mime,
            sizeBytes: rawBytes,
            fileURL: url,
            base64Data: nil,
            thumbnailData: nil,
            textContent: finalText,
            truncated: truncated
        ))
    }

    private static func ingestPDFFile(url: URL, name: String) -> AttachmentIngestionOutcome {
        guard let rawData = try? Data(contentsOf: url) else {
            return .failed(message: "Could not read PDF: \(name)")
        }
        var pages: [String] = []
        if let doc = PDFDocument(data: rawData) {
            for idx in 0..<doc.pageCount {
                if let pageText = doc.page(at: idx)?.string?.trimmingCharacters(in: .whitespacesAndNewlines),
                   !pageText.isEmpty
                {
                    pages.append("--- Page \(idx + 1) ---\n\(pageText)")
                }
            }
        }
        let combined = pages.joined(separator: "\n\n")
        let truncated = combined.count > maxTextChars
        let finalText: String?
        if combined.isEmpty {
            finalText = nil
        } else if truncated {
            finalText = String(combined.prefix(maxTextChars)) + "\n\n[Truncated at \(maxTextChars) characters]"
        } else {
            finalText = combined
        }
        let b64: String? = rawData.count <= maxPDFBytes ? rawData.base64EncodedString() : nil
        return .attached(PendingAttachment(
            kind: .pdf,
            name: name,
            mimeType: "application/pdf",
            sizeBytes: rawData.count,
            fileURL: url,
            base64Data: b64,
            thumbnailData: nil,
            textContent: finalText,
            truncated: truncated
        ))
    }

    private static func mimeType(forTextExtension ext: String) -> String {
        switch ext {
        case "json", "jsonl": return "application/json"
        case "md", "markdown": return "text/markdown"
        case "csv": return "text/csv"
        case "html", "htm": return "text/html"
        case "xml": return "application/xml"
        case "yaml", "yml": return "text/yaml"
        case "toml": return "application/toml"
        case "swift": return "text/x-swift"
        case "rs": return "text/x-rust"
        case "py": return "text/x-python"
        case "ts", "tsx": return "text/typescript"
        case "js", "jsx": return "text/javascript"
        default: return "text/plain"
        }
    }

    private struct NormalizedImage {
        let data: Data
        let mimeType: String
        let thumbnailData: Data?
    }

    private static func normalizeImage(_ image: NSImage) -> NormalizedImage? {
        guard let cgImage = cgImage(from: image) else { return nil }
        let width = CGFloat(cgImage.width)
        let height = CGFloat(cgImage.height)
        guard width > 0, height > 0 else { return nil }

        let targetCG: CGImage
        let longest = max(width, height)
        if longest > maxImageDimension {
            let scale = maxImageDimension / longest
            targetCG = resizeCGImage(cgImage, to: CGSize(width: round(width * scale), height: round(height * scale))) ?? cgImage
        } else {
            targetCG = cgImage
        }

        let thumbCG: CGImage = {
            let tLongest = max(CGFloat(targetCG.width), CGFloat(targetCG.height))
            if tLongest > thumbnailMaxDimension {
                let scale = thumbnailMaxDimension / tLongest
                return resizeCGImage(
                    targetCG,
                    to: CGSize(width: max(1, round(CGFloat(targetCG.width) * scale)), height: max(1, round(CGFloat(targetCG.height) * scale)))
                ) ?? targetCG
            }
            return targetCG
        }()
        let thumbData = encodeJPEG(thumbCG, quality: 0.72) ?? encodePNG(thumbCG)

        if let png = encodePNG(targetCG), png.count <= maxImageBytes {
            return NormalizedImage(data: png, mimeType: "image/png", thumbnailData: thumbData)
        }
        for quality in [0.85, 0.72, 0.58, 0.42] {
            if let jpg = encodeJPEG(targetCG, quality: quality), jpg.count <= maxImageBytes {
                return NormalizedImage(data: jpg, mimeType: "image/jpeg", thumbnailData: thumbData)
            }
        }
        if let jpg = encodeJPEG(targetCG, quality: 0.35) {
            return NormalizedImage(data: jpg, mimeType: "image/jpeg", thumbnailData: thumbData)
        }
        return nil
    }

    private static func cgImage(from image: NSImage) -> CGImage? {
        var rect = CGRect(origin: .zero, size: image.size)
        if let cg = image.cgImage(forProposedRect: &rect, context: nil, hints: nil) {
            return cg
        }
        guard let tiff = image.tiffRepresentation,
              let src = CGImageSourceCreateWithData(tiff as CFData, nil)
        else { return nil }
        return CGImageSourceCreateImageAtIndex(src, 0, nil)
    }

    private static func resizeCGImage(_ image: CGImage, to size: CGSize) -> CGImage? {
        let w = max(1, Int(size.width))
        let h = max(1, Int(size.height))
        guard let ctx = CGContext(
            data: nil,
            width: w,
            height: h,
            bitsPerComponent: 8,
            bytesPerRow: 0,
            space: CGColorSpaceCreateDeviceRGB(),
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
        ) else { return nil }
        ctx.interpolationQuality = .high
        ctx.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
        return ctx.makeImage()
    }

    private static func encodePNG(_ image: CGImage) -> Data? {
        let rep = NSBitmapImageRep(cgImage: image)
        return rep.representation(using: .png, properties: [:])
    }

    private static func encodeJPEG(_ image: CGImage, quality: Double) -> Data? {
        let rep = NSBitmapImageRep(cgImage: image)
        return rep.representation(using: .jpeg, properties: [.compressionFactor: quality])
    }
}
