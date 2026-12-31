import AppKit
import SwiftUI
import UniformTypeIdentifiers

// MARK: - Composer Staging Strip

struct ComposerAttachmentStrip: View {
    @EnvironmentObject var state: AppState
    @State private var previewImage: NSImage? = nil
    @State private var previewTitle: String = ""

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                ForEach(state.pendingAttachments) { item in
                    if item.kind == .image {
                        ImageAttachmentThumbnail(
                            image: item.thumbnailImage,
                            name: item.name,
                            size: 52,
                            onPreview: {
                                if let img = item.previewImage {
                                    previewTitle = item.name
                                    previewImage = img
                                }
                            },
                            onRemove: {
                                withAnimation(.spring(response: 0.22, dampingFraction: 0.85)) {
                                    state.removePendingAttachment(id: item.id)
                                }
                            }
                        )
                    } else {
                        FileAttachmentChip(
                            name: item.name,
                            subtitle: item.formattedSize,
                            kind: item.kind,
                            fileURL: item.fileURL,
                            onRemove: {
                                withAnimation(.spring(response: 0.22, dampingFraction: 0.85)) {
                                    state.removePendingAttachment(id: item.id)
                                }
                            }
                        )
                    }
                }
            }
            .padding(.top, 4)
            .padding(.bottom, 2)
        }
        .sheet(isPresented: Binding(
            get: { previewImage != nil },
            set: { if !$0 { previewImage = nil } }
        )) {
            if let img = previewImage {
                AttachmentImageLightbox(image: img, title: previewTitle) {
                    previewImage = nil
                }
            }
        }
    }
}

// MARK: - Sent User Message Attachments

struct SentAttachmentsStrip: View {
    let attachments: [SentAttachment]
    @State private var previewImage: NSImage? = nil
    @State private var previewTitle: String = ""

    var body: some View {
        let images = attachments.filter { $0.kind == .image }
        let files = attachments.filter { $0.kind != .image }

        VStack(alignment: .trailing, spacing: 6) {
            if !images.isEmpty {
                HStack(spacing: 6) {
                    ForEach(images) { item in
                        ImageAttachmentThumbnail(
                            image: item.thumbnailImage,
                            name: item.name,
                            size: 64,
                            onPreview: {
                                if let img = item.thumbnailImage {
                                    previewTitle = item.name
                                    previewImage = img
                                }
                            },
                            onRemove: nil
                        )
                    }
                }
            }
            if !files.isEmpty {
                HStack(spacing: 6) {
                    ForEach(files) { item in
                        FileAttachmentChip(
                            name: item.name,
                            subtitle: item.formattedSize,
                            kind: item.kind,
                            fileURL: nil,
                            onRemove: nil
                        )
                    }
                }
            }
        }
        .sheet(isPresented: Binding(
            get: { previewImage != nil },
            set: { if !$0 { previewImage = nil } }
        )) {
            if let img = previewImage {
                AttachmentImageLightbox(image: img, title: previewTitle) {
                    previewImage = nil
                }
            }
        }
    }
}

// MARK: - Thumbnail & File Chip

private struct ImageAttachmentThumbnail: View {
    let image: NSImage?
    let name: String
    let size: CGFloat
    let onPreview: () -> Void
    let onRemove: (() -> Void)?
    @State private var isHovering: Bool = false

    var body: some View {
        ZStack(alignment: .topTrailing) {
            Button(action: onPreview) {
                Group {
                    if let image {
                        Image(nsImage: image)
                            .resizable()
                            .scaledToFill()
                    } else {
                        ZStack {
                            SoteriaTheme.well
                            Image(systemName: "photo")
                                .font(.system(size: 16, weight: .regular))
                                .foregroundStyle(SoteriaTheme.textTertiary)
                        }
                    }
                }
                .frame(width: size, height: size)
                .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 10, style: .continuous)
                        .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
                )
            }
            .buttonStyle(.plain)
            .help(name)

            if let onRemove {
                Button(action: onRemove) {
                    Image(systemName: "xmark")
                        .font(.system(size: 8.5, weight: .bold))
                        .foregroundStyle(Color.white)
                        .frame(width: 16, height: 16)
                        .background(Color.black.opacity(0.68), in: Circle())
                        .overlay(Circle().strokeBorder(Color.white.opacity(0.22), lineWidth: 0.75))
                }
                .buttonStyle(.plain)
                .offset(x: 4, y: -4)
                .opacity(isHovering ? 1 : 0.86)
                .help("Remove \(name)")
            }
        }
        .padding(.top, onRemove != nil ? 4 : 0)
        .padding(.trailing, onRemove != nil ? 4 : 0)
        .onHover { isHovering = $0 }
    }
}

private struct FileAttachmentChip: View {
    let name: String
    let subtitle: String
    let kind: AttachmentKind
    let fileURL: URL?
    let onRemove: (() -> Void)?

    private var nativeIcon: NSImage? {
        guard let url = fileURL else { return nil }
        return NSWorkspace.shared.icon(forFile: url.path)
    }

    private var fallbackSymbol: String {
        switch kind {
        case .pdf: return "doc.richtext"
        case .image: return "photo"
        case .text: return "doc.text"
        }
    }

    var body: some View {
        HStack(spacing: 7) {
            if let icon = nativeIcon {
                Image(nsImage: icon)
                    .resizable()
                    .scaledToFit()
                    .frame(width: 18, height: 18)
            } else {
                Image(systemName: fallbackSymbol)
                    .font(.system(size: 13.5, weight: .medium))
                    .foregroundStyle(SoteriaTheme.textSecondary)
                    .frame(width: 18, height: 18)
            }

            VStack(alignment: .leading, spacing: 1) {
                Text(name)
                    .font(.system(size: 12, weight: .medium))
                    .foregroundStyle(SoteriaTheme.textPrimary)
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .frame(maxWidth: 160, alignment: .leading)
                Text(subtitle)
                    .font(.system(size: 10.5))
                    .foregroundStyle(SoteriaTheme.textTertiary)
                    .lineLimit(1)
            }

            if let onRemove {
                Button(action: onRemove) {
                    Image(systemName: "xmark")
                        .font(.system(size: 9, weight: .semibold))
                        .foregroundStyle(SoteriaTheme.textTertiary)
                        .frame(width: 18, height: 18)
                        .contentShape(Circle())
                }
                .buttonStyle(.plain)
                .help("Remove \(name)")
            }
        }
        .padding(.horizontal, 9)
        .padding(.vertical, 6)
        .background(SoteriaTheme.well, in: RoundedRectangle(cornerRadius: 9, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 9, style: .continuous)
                .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
        )
    }
}

// MARK: - Vision Guard Banner & Notice Pill

struct ComposerVisionGuardBanner: View {
    let message: String
    let onRemoveImages: () -> Void
    let onSwitchModel: () -> Void

    var body: some View {
        HStack(spacing: 10) {
            Image(systemName: "exclamationmark.triangle.fill")
                .font(.system(size: 12.5))
                .foregroundStyle(SoteriaTheme.amber)

            Text(message)
                .font(.system(size: 12.5, weight: .medium))
                .foregroundStyle(SoteriaTheme.textPrimary)
                .lineLimit(1)
                .truncationMode(.tail)

            Spacer(minLength: 8)

            Button("Remove images", action: onRemoveImages)
                .buttonStyle(.plain)
                .font(.system(size: 12, weight: .medium))
                .foregroundStyle(SoteriaTheme.textSecondary)
                .padding(.horizontal, 8)
                .padding(.vertical, 3.5)
                .background(SoteriaTheme.well, in: Capsule())

            Button("Switch model", action: onSwitchModel)
                .buttonStyle(.plain)
                .font(.system(size: 12, weight: .medium))
                .foregroundStyle(SoteriaTheme.amber)
                .padding(.horizontal, 8)
                .padding(.vertical, 3.5)
                .background(SoteriaTheme.amber.opacity(0.14), in: Capsule())
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(
            SoteriaTheme.amber.opacity(0.08),
            in: RoundedRectangle(cornerRadius: 11, style: .continuous)
        )
        .overlay(
            RoundedRectangle(cornerRadius: 11, style: .continuous)
                .strokeBorder(SoteriaTheme.amber.opacity(0.28), lineWidth: 1)
        )
    }
}

struct AttachmentNoticePill: View {
    let message: String
    let onDismiss: () -> Void

    var body: some View {
        HStack(spacing: 8) {
            Image(systemName: "info.circle")
                .font(.system(size: 12))
                .foregroundStyle(SoteriaTheme.textSecondary)
            Text(message)
                .font(.system(size: 12))
                .foregroundStyle(SoteriaTheme.textSecondary)
                .lineLimit(1)
            Spacer(minLength: 4)
            Button(action: onDismiss) {
                Image(systemName: "xmark")
                    .font(.system(size: 9.5, weight: .semibold))
                    .foregroundStyle(SoteriaTheme.textTertiary)
            }
            .buttonStyle(.plain)
        }
        .padding(.horizontal, 11)
        .padding(.vertical, 6)
        .background(SoteriaTheme.well, in: RoundedRectangle(cornerRadius: 9, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 9, style: .continuous)
                .strokeBorder(SoteriaTheme.hairlineBorder, lineWidth: 1)
        )
    }
}

// MARK: - Image Lightbox Sheet

private struct AttachmentImageLightbox: View {
    let image: NSImage
    let title: String
    let onClose: () -> Void

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Text(title)
                    .font(.system(size: 13, weight: .medium))
                    .foregroundStyle(SoteriaTheme.textPrimary)
                    .lineLimit(1)
                    .truncationMode(.middle)
                Spacer()
                Button("Done", action: onClose)
                    .keyboardShortcut(.cancelAction)
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 12)

            Divider()

            Image(nsImage: image)
                .resizable()
                .scaledToFit()
                .frame(maxWidth: 760, maxHeight: 560)
                .padding(16)
        }
        .frame(minWidth: 420, minHeight: 320)
    }
}

// MARK: - ⌘V Clipboard Paste Interceptor (Files & Images Only)

struct ComposerPasteMonitor: NSViewRepresentable {
    let isFocused: Bool
    let onInterceptPaste: () -> Bool

    func makeCoordinator() -> Coordinator {
        Coordinator(isFocused: isFocused, onInterceptPaste: onInterceptPaste)
    }

    func makeNSView(context: Context) -> NSView {
        let view = NSView(frame: .zero)
        context.coordinator.hostView = view
        context.coordinator.install()
        return view
    }

    func updateNSView(_ nsView: NSView, context: Context) {
        context.coordinator.hostView = nsView
        context.coordinator.isFocused = isFocused
        context.coordinator.onInterceptPaste = onInterceptPaste
    }

    static func dismantleNSView(_ nsView: NSView, coordinator: Coordinator) {
        coordinator.uninstall()
    }

    final class Coordinator {
        weak var hostView: NSView?
        var isFocused: Bool
        var onInterceptPaste: () -> Bool
        private var monitor: Any?

        init(isFocused: Bool, onInterceptPaste: @escaping () -> Bool) {
            self.isFocused = isFocused
            self.onInterceptPaste = onInterceptPaste
        }

        func install() {
            guard monitor == nil else { return }
            monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
                guard let self, self.isFocused else { return event }
                guard let hostWindow = self.hostView?.window,
                      hostWindow.isKeyWindow,
                      hostWindow.attachedSheet == nil,
                      event.window == hostWindow
                else {
                    return event
                }
                let mods = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
                guard mods == .command,
                      event.charactersIgnoringModifiers?.lowercased() == "v"
                else {
                    return event
                }
                let handled = self.onInterceptPaste()
                return handled ? nil : event
            }
        }

        func uninstall() {
            if let monitor {
                NSEvent.removeMonitor(monitor)
                self.monitor = nil
            }
        }

        deinit {
            uninstall()
        }
    }
}

// MARK: - Drag-and-Drop Handler

enum AttachmentDropHandler {
    static let supportedTypes: [UTType] = [
        .fileURL, .image, .png, .jpeg, .tiff, .pdf, .plainText,
    ]

    @MainActor
    static func handleDrop(providers: [NSItemProvider], into state: AppState) -> Bool {
        guard !providers.isEmpty else { return false }
        var acceptedAny = false

        for provider in providers {
            if provider.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier) {
                acceptedAny = true
                provider.loadItem(forTypeIdentifier: UTType.fileURL.identifier, options: nil) { item, _ in
                    let resolvedURL: URL?
                    if let data = item as? Data {
                        resolvedURL = URL(dataRepresentation: data, relativeTo: nil)
                    } else if let url = item as? URL {
                        resolvedURL = url
                    } else if let str = item as? String {
                        resolvedURL = URL(string: str)
                    } else {
                        resolvedURL = nil
                    }
                    guard let url = resolvedURL else { return }
                    Task { @MainActor in
                        state.ingestAttachmentURLs([url])
                    }
                }
                continue
            }

            let imageTypes: [UTType] = [.png, .jpeg, .tiff, .image]
            if let matchedImageType = imageTypes.first(where: {
                provider.hasItemConformingToTypeIdentifier($0.identifier)
            }) {
                acceptedAny = true
                provider.loadDataRepresentation(forTypeIdentifier: matchedImageType.identifier) { data, _ in
                    guard let data, let img = NSImage(data: data) else { return }
                    Task { @MainActor in
                        let outcome = AttachmentPipeline.ingestClipboardImage(img)
                        state.ingestAttachmentOutcomes([outcome])
                    }
                }
                continue
            }

            if provider.hasItemConformingToTypeIdentifier(UTType.pdf.identifier) {
                acceptedAny = true
                provider.loadFileRepresentation(forTypeIdentifier: UTType.pdf.identifier) { url, _ in
                    guard let url else { return }
                    let outcome = AttachmentPipeline.ingestFile(url: url)
                    Task { @MainActor in
                        state.ingestAttachmentOutcomes([outcome])
                    }
                }
                continue
            }

            if provider.hasItemConformingToTypeIdentifier(UTType.plainText.identifier) {
                acceptedAny = true
                provider.loadItem(forTypeIdentifier: UTType.plainText.identifier, options: nil) { item, _ in
                    let text: String?
                    if let s = item as? String {
                        text = s
                    } else if let data = item as? Data {
                        text = String(data: data, encoding: .utf8)
                    } else {
                        text = nil
                    }
                    guard let text, !text.isEmpty else { return }
                    Task { @MainActor in
                        if state.draftPrompt.isEmpty {
                            state.draftPrompt = text
                        } else {
                            state.draftPrompt += "\n" + text
                        }
                    }
                }
            }
        }
        return acceptedAny
    }
}
