import SwiftUI

/// Markdown and formulas as selectable native text.
struct RichTextView: View {
    let text: String
    var size: CGFloat = 16
    var secondary = false
    /// Only as wide as the text, for a question's bubble.
    var hugging = false
    @StateObject private var renderer = Renderer()
    @EnvironmentObject private var library: Library

    /// Follows text that grows: while one version is parsed, only the newest of the next ones waits.
    @MainActor private final class Renderer: ObservableObject {
        @Published private(set) var shown: [RichBlock]?
        private var wanted: String?
        private var busy = false
        func show(_ text: String) {
            wanted = text
            guard !busy else { return }
            busy = true
            Task {
                while let next = wanted {
                    wanted = nil
                    await RichText.shared.prepare([next])
                    shown = RichText.shared.blocks(next)
                }
                busy = false
            }
        }
    }

    var body: some View {
        // Until a new version is parsed the previous one stays, so streaming does not flicker.
        NativeText(blocks: RichText.shared.blocks(text) ?? renderer.shown ?? [], size: size, secondary: secondary, hugging: hugging) { address in
            Task { do { try await Backend.shared.openLink(address) } catch { library.say(error) } }
        }
        .onAppear { if RichText.shared.blocks(text) == nil { renderer.show(text) } }
        .onChange(of: text) { renderer.show($0) }
    }
}

private struct NativeText: NSViewRepresentable {
    let blocks: [RichBlock]
    let size: CGFloat
    let secondary: Bool
    let hugging: Bool
    let open: (String) -> Void

    final class Coordinator: NSObject, NSTextViewDelegate {
        var blocks: [RichBlock]?
        var open: (String) -> Void = { _ in }
        func textView(_ textView: NSTextView, clickedOnLink link: Any, at charIndex: Int) -> Bool {
            open((link as? URL)?.absoluteString ?? link as? String ?? "")
            return true
        }
    }
    func makeCoordinator() -> Coordinator { Coordinator() }
    func makeNSView(context: Context) -> ReplyTextView {
        let view = ReplyTextView.make()
        view.delegate = context.coordinator
        return view
    }
    func updateNSView(_ view: ReplyTextView, context: Context) {
        context.coordinator.open = open
        guard context.coordinator.blocks != blocks else { return }
        context.coordinator.blocks = blocks
        view.show(RichBuilder.text(blocks, size: size, ink: secondary ? .secondaryLabelColor : .labelColor))
    }
    func sizeThatFits(_ proposal: ProposedViewSize, nsView view: ReplyTextView, context: Context) -> CGSize? {
        let room = proposal.width.map { $0.isFinite ? max(1, $0) : 10_000 } ?? 10_000
        let used = view.measure(room)
        return CGSize(width: hugging ? min(room, used.width) : proposal.width == nil ? used.width : room, height: used.height)
    }
}

final class ReplyTextView: NSTextView {
    static func make() -> ReplyTextView {
        // Tables and frames in text need the older text system.
        let storage = NSTextStorage(), manager = NSLayoutManager(), container = NSTextContainer(size: CGSize(width: 100, height: CGFloat.greatestFiniteMagnitude))
        storage.addLayoutManager(manager)
        manager.addTextContainer(container)
        container.lineFragmentPadding = 0
        container.widthTracksTextView = false
        let view = ReplyTextView(frame: .zero, textContainer: container)
        view.isEditable = false
        view.isSelectable = true
        view.drawsBackground = false
        view.textContainerInset = .zero
        view.isVerticallyResizable = false
        view.isHorizontallyResizable = false
        view.linkTextAttributes = [.foregroundColor: NSColor.controlAccentColor, .cursor: NSCursor.pointingHand]
        view.setContentHuggingPriority(.defaultLow, for: .horizontal)
        view.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        return view
    }
    /// Sizes by width: SwiftUI asks for several widths before it settles on one.
    private var measured: [CGFloat: CGSize] = [:]

    func show(_ text: NSAttributedString) {
        let selection = selectedRange()
        textStorage?.setAttributedString(text)
        // A selection survives while the answer grows below it.
        if NSMaxRange(selection) <= text.length { setSelectedRange(selection) }
        measured = [:]
        invalidateIntrinsicContentSize()
        needsDisplay = true
    }
    func measure(_ width: CGFloat) -> CGSize {
        if let size = measured[width] { return size }
        guard let textContainer, let layoutManager, let textStorage, textStorage.length > 0 else { return .zero }
        // Only a probe for the smallest size. Laying out one character per line is slow.
        if width < 40 { return CGSize(width: width, height: 20) }
        setWidth(width)
        layoutManager.ensureLayout(for: textContainer)
        let used = layoutManager.usedRect(for: textContainer)
        // The used area of the whole container can be wider than any of its lines.
        var right: CGFloat = 0
        layoutManager.enumerateLineFragments(forGlyphRange: layoutManager.glyphRange(for: textContainer)) { _, line, _, _, _ in right = max(right, line.maxX) }
        let size = CGSize(width: ceil(right) + 1, height: ceil(used.maxY))
        measured[width] = size
        return size
    }
    private func setWidth(_ width: CGFloat) {
        guard let textContainer, textContainer.size.width != width, width > 0 else { return }
        textContainer.size = CGSize(width: width, height: .greatestFiniteMagnitude)
    }
    // Measuring leaves the text laid out for some other width.
    override func setFrameSize(_ size: NSSize) {
        super.setFrameSize(size)
        setWidth(size.width)
    }
    override func viewWillDraw() {
        setWidth(bounds.width)
        super.viewWillDraw()
    }
    override var intrinsicContentSize: NSSize { NSSize(width: NSView.noIntrinsicMetric, height: NSView.noIntrinsicMetric) }

    /// Text with each formula written out, for copying and for VoiceOver.
    func plainText(_ range: NSRange) -> String {
        guard let part = textStorage?.attributedSubstring(from: range) else { return "" }
        var text = ""
        part.enumerateAttribute(.formulaSource, in: NSRange(location: 0, length: part.length)) { source, piece, _ in
            text += source as? String ?? (part.string as NSString).substring(with: piece)
        }
        return text.replacingOccurrences(of: "\u{2028}", with: "\n")
    }
    override func writeSelection(to pasteboard: NSPasteboard, types: [NSPasteboard.PasteboardType]) -> Bool {
        pasteboard.clearContents()
        return pasteboard.setString(selectedRanges.map { plainText($0.rangeValue) }.joined(separator: "\n"), forType: .string)
    }
    override func accessibilityValue() -> String? { plainText(NSRange(location: 0, length: textStorage?.length ?? 0)) }
}
