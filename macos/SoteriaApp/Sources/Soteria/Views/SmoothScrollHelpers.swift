import AppKit
import SwiftUI

/// AppKit-backed horizontal scroll container that forwards vertical trackpad/mouse-wheel
/// gestures straight to the enclosing vertical `NSScrollView` whenever `abs(deltaY) > abs(deltaX)`,
/// preventing code blocks, wide tables, diagrams, and image strips from snagging vertical scrolling.
struct HorizontalPassThroughScrollView<Content: View>: NSViewRepresentable {
    var showsIndicators: Bool = false
    let content: Content

    init(showsIndicators: Bool = false, @ViewBuilder content: () -> Content) {
        self.showsIndicators = showsIndicators
        self.content = content()
    }

    func makeNSView(context: Context) -> PassThroughNSScrollView<Content> {
        let sv = PassThroughNSScrollView(rootView: content)
        sv.hasHorizontalScroller = showsIndicators
        sv.hasVerticalScroller = false
        sv.autohidesScrollers = true
        sv.drawsBackground = false
        sv.horizontalScrollElasticity = .allowed
        sv.verticalScrollElasticity = .none
        sv.scrollerStyle = .overlay
        sv.borderType = .noBorder
        return sv
    }

    func updateNSView(_ nsView: PassThroughNSScrollView<Content>, context: Context) {
        nsView.hasHorizontalScroller = showsIndicators
        nsView.updateRootView(content)
    }

    func sizeThatFits(_ proposal: ProposedViewSize, nsView: PassThroughNSScrollView<Content>, context: Context) -> CGSize? {
        let height = nsView.measureNaturalHeight()
        let width = proposal.width ?? nsView.measureNaturalWidth()
        return CGSize(width: max(0, width), height: max(0, height))
    }
}

final class LeadingDocumentContainerView: NSView {
    override var isFlipped: Bool { true }
}

final class PassThroughNSScrollView<Content: View>: NSScrollView {
    private struct MeasuredContent: View {
        let content: Content
        var body: some View {
            content.fixedSize(horizontal: true, vertical: false)
        }
    }

    private let documentContainer = LeadingDocumentContainerView(frame: .zero)
    private let hostingController: NSHostingController<MeasuredContent>
    private var cachedNaturalSize: CGSize = .zero
    private var didSetInitialScrollOrigin = false

    var hostedDocumentFrame: NSRect { hostingController.view.frame }
    var containerDocumentFrame: NSRect { documentContainer.frame }

    init(rootView: Content) {
        self.hostingController = NSHostingController(rootView: MeasuredContent(content: rootView))
        super.init(frame: .zero)
        let hv = hostingController.view
        hv.translatesAutoresizingMaskIntoConstraints = true
        if let hosting = hv as? NSHostingView<MeasuredContent> {
            hosting.sizingOptions = []
        }
        documentContainer.translatesAutoresizingMaskIntoConstraints = true
        documentContainer.addSubview(hv)
        self.documentView = documentContainer
        syncDocumentFrame()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func updateRootView(_ rootView: Content) {
        hostingController.rootView = MeasuredContent(content: rootView)
        syncDocumentFrame()
    }

    func measureNaturalHeight() -> CGFloat {
        let size = computeNaturalSize()
        return ceil(size.height)
    }

    func measureNaturalWidth() -> CGFloat {
        let size = computeNaturalSize()
        return ceil(size.width)
    }

    private func computeNaturalSize() -> CGSize {
        let size = hostingController.sizeThatFits(
            in: CGSize(width: 1_000_000, height: 1_000_000)
        )
        let clamped = CGSize(
            width: size.width.isFinite ? max(0, size.width) : 0,
            height: size.height.isFinite ? max(0, size.height) : 0
        )
        cachedNaturalSize = clamped
        return clamped
    }

    private func applyDocumentFrames() {
        let natW = ceil(cachedNaturalSize.width)
        let natH = ceil(cachedNaturalSize.height)
        let visibleW = ceil(contentView.bounds.width)
        let containerW = max(natW, visibleW)
        let hv = hostingController.view
        let targetHost = NSRect(x: 0, y: 0, width: natW, height: natH)
        let targetContainer = NSRect(x: 0, y: 0, width: containerW, height: natH)
        if abs(documentContainer.frame.origin.x) > 0.5
            || abs(documentContainer.frame.origin.y) > 0.5
            || abs(documentContainer.frame.width - targetContainer.width) > 0.5
            || abs(documentContainer.frame.height - targetContainer.height) > 0.5 {
            documentContainer.frame = targetContainer
        }
        if abs(hv.frame.origin.x) > 0.5
            || abs(hv.frame.origin.y) > 0.5
            || abs(hv.frame.width - targetHost.width) > 0.5
            || abs(hv.frame.height - targetHost.height) > 0.5 {
            hv.frame = targetHost
        }
    }

    private func resetScrollToLeadingEdgeIfNeeded() {
        guard !didSetInitialScrollOrigin, cachedNaturalSize.width > 0 else { return }
        didSetInitialScrollOrigin = true
        if abs(contentView.bounds.origin.x) > 0.5 || abs(contentView.bounds.origin.y) > 0.5 {
            contentView.scroll(to: .zero)
            reflectScrolledClipView(contentView)
        }
    }

    private func syncDocumentFrame() {
        _ = computeNaturalSize()
        applyDocumentFrames()
        resetScrollToLeadingEdgeIfNeeded()
    }

    override func viewDidMoveToSuperview() {
        super.viewDidMoveToSuperview()
        if superview != nil {
            applyDocumentFrames()
            resetScrollToLeadingEdgeIfNeeded()
        }
    }

    override func layout() {
        super.layout()
        if cachedNaturalSize == .zero {
            _ = computeNaturalSize()
        }
        applyDocumentFrames()
        resetScrollToLeadingEdgeIfNeeded()
    }

    override func scrollWheel(with event: NSEvent) {
        let dx = abs(event.scrollingDeltaX)
        let dy = abs(event.scrollingDeltaY)
        if dy > dx, let outer = enclosingVerticalScrollView() {
            outer.scrollWheel(with: event)
            return
        }
        // Also pass horizontal gesture up if the content already fits horizontally.
        if let doc = documentView, doc.frame.width <= contentView.bounds.width + 1,
           let outer = enclosingVerticalScrollView() {
            outer.scrollWheel(with: event)
            return
        }
        super.scrollWheel(with: event)
    }

    private func enclosingVerticalScrollView() -> NSScrollView? {
        var cur = superview
        while let view = cur {
            if let sv = view as? NSScrollView, sv !== self {
                if sv.hasVerticalScroller || (sv.documentView?.frame.height ?? 0) > sv.contentView.bounds.height + 1 {
                    return sv
                }
            }
            cur = view.superview
        }
        return nil
    }
}

/// Smart stick-to-bottom state machine:
/// - Stays pinned while streaming grows content height beneath the viewport.
/// - Disengages immediately the moment the user scrolls upward away from the bottom.
/// - Re-engages when returning within `threshold` (48pt) of the bottom or clicking Jump to bottom.
public struct AutoScrollTracker: Equatable {
    public static let defaultBottomThreshold: CGFloat = 48

    public var isPinnedToBottom: Bool
    public var hasUnreadWhileUnpinned: Bool
    public var lastViewportOriginY: CGFloat?
    public var lastContentHeight: CGFloat?

    public init(isPinnedToBottom: Bool = true, hasUnreadWhileUnpinned: Bool = false) {
        self.isPinnedToBottom = isPinnedToBottom
        self.hasUnreadWhileUnpinned = hasUnreadWhileUnpinned
        self.lastViewportOriginY = nil
        self.lastContentHeight = nil
    }

    public mutating func update(
        distanceFromBottom: CGFloat,
        contentHeight: CGFloat,
        viewportOriginY: CGFloat,
        threshold: CGFloat = Self.defaultBottomThreshold
    ) {
        let clampedDist = max(0, distanceFromBottom)
        if clampedDist <= threshold {
            isPinnedToBottom = true
            hasUnreadWhileUnpinned = false
        } else if let prevY = lastViewportOriginY, viewportOriginY < prevY - 1.5 {
            // User explicitly scrolled upward away from bottom.
            isPinnedToBottom = false
        } else if let prevH = lastContentHeight, abs(contentHeight - prevH) <= 1.0 {
            // Viewport moved away without content growing (manual scrollbar drag / jump / wheel).
            isPinnedToBottom = false
        }
        lastViewportOriginY = viewportOriginY
        lastContentHeight = contentHeight
    }

    public mutating func didReceiveNewContent() -> Bool {
        if isPinnedToBottom {
            return true
        }
        hasUnreadWhileUnpinned = true
        return false
    }

    public mutating func jumpToBottom() {
        isPinnedToBottom = true
        hasUnreadWhileUnpinned = false
    }
}

/// Zero-size AppKit observer that attaches to the enclosing vertical `NSScrollView` and
/// reports exact bottom distance, content height, and viewport origin Y on bounds changes.
struct VerticalScrollObserver: NSViewRepresentable {
    let onMetrics: (CGFloat, CGFloat, CGFloat) -> Void

    func makeCoordinator() -> Coordinator {
        Coordinator(onMetrics: onMetrics)
    }

    func makeNSView(context: Context) -> NSView {
        let v = NSView(frame: .zero)
        DispatchQueue.main.async {
            context.coordinator.attach(from: v)
        }
        return v
    }

    func updateNSView(_ nsView: NSView, context: Context) {
        context.coordinator.onMetrics = onMetrics
        if context.coordinator.observedClipView == nil {
            DispatchQueue.main.async {
                context.coordinator.attach(from: nsView)
            }
        }
    }

    static func dismantleNSView(_ nsView: NSView, coordinator: Coordinator) {
        coordinator.detach()
    }

    final class Coordinator: NSObject {
        var onMetrics: (CGFloat, CGFloat, CGFloat) -> Void
        weak var observedClipView: NSClipView?
        weak var observedScrollView: NSScrollView?

        init(onMetrics: @escaping (CGFloat, CGFloat, CGFloat) -> Void) {
            self.onMetrics = onMetrics
        }

        func attach(from view: NSView) {
            var cur = view.superview
            while let v = cur {
                if let sv = v as? NSScrollView {
                    guard sv !== observedScrollView else { return }
                    detach()
                    observedScrollView = sv
                    let clip = sv.contentView
                    observedClipView = clip
                    clip.postsBoundsChangedNotifications = true
                    NotificationCenter.default.addObserver(
                        self,
                        selector: #selector(handleBoundsChange),
                        name: NSView.boundsDidChangeNotification,
                        object: clip
                    )
                    handleBoundsChange()
                    return
                }
                cur = v.superview
            }
        }

        func detach() {
            if let clip = observedClipView {
                NotificationCenter.default.removeObserver(self, name: NSView.boundsDidChangeNotification, object: clip)
            }
            observedClipView = nil
            observedScrollView = nil
        }

        @objc private func handleBoundsChange() {
            guard let sv = observedScrollView, let doc = sv.documentView else { return }
            let clip = sv.contentView
            let docH = doc.frame.height
            let visibleH = clip.bounds.height
            let originY: CGFloat
            let distanceFromBottom: CGFloat
            if doc.isFlipped {
                originY = clip.bounds.origin.y
                distanceFromBottom = max(0, docH - (originY + visibleH))
            } else {
                // Convert non-flipped coordinate system so increasing originY means scrolling down.
                distanceFromBottom = max(0, clip.bounds.origin.y)
                originY = max(0, docH - visibleH - distanceFromBottom)
            }
            DispatchQueue.main.async { [weak self] in
                self?.onMetrics(distanceFromBottom, docH, originY)
            }
        }

        deinit {
            detach()
        }
    }
}
