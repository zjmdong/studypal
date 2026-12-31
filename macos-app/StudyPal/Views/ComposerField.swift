import SwiftUI

/// The question field: Return sends, Shift-Return starts a new line, and Return while an
/// input method is composing only confirms its text.
struct ComposerField: NSViewRepresentable {
    @Binding var text: String
    let placeholder: String
    let send: () -> Void
    /// Files or a picture that were pasted.
    let paste: ([Draft.Source]) -> Void
    static let limit = 5000
    private static let font = NSFont.brand(16)

    final class Coordinator: NSObject, NSTextViewDelegate {
        var parent: ComposerField
        init(_ parent: ComposerField) { self.parent = parent }
        func textDidChange(_ notification: Notification) {
            guard let view = notification.object as? Field else { return }
            view.needsDisplay = true
            // Unconfirmed input is not part of the question yet.
            guard !view.hasMarkedText() else { return }
            view.nameLanguage()
            if view.string.count > ComposerField.limit { view.string = String(view.string.prefix(ComposerField.limit)) }
            parent.text = view.string
        }
        func textView(_ view: NSTextView, doCommandBy selector: Selector) -> Bool {
            guard selector == #selector(NSResponder.insertNewline(_:)) else { return false }
            if view.hasMarkedText() {
                view.unmarkText()
                parent.text = view.string
                return true
            }
            if NSApp.currentEvent?.modifierFlags.contains(.shift) == true { view.insertNewlineIgnoringFieldEditor(nil) } else { parent.send() }
            return true
        }
    }
    final class Field: NSTextView {
        var placeholder = ""
        var takeFiles: ([Draft.Source]) -> Void = { _ in }
        // Files dropped here belong to the composer around it.
        override var acceptableDragTypes: [NSPasteboard.PasteboardType] { [.string] }
        override var readablePasteboardTypes: [NSPasteboard.PasteboardType] { super.readablePasteboardTypes + [.fileURL, .png, .tiff] }
        override func paste(_ sender: Any?) {
            let sources = Draft.sources(on: .general)
            if sources.isEmpty { pasteAsPlainText(sender) } else { takeFiles(sources) }
        }
        func nameLanguage() {
            if let textStorage { textStorage.addAttribute(.language, value: "zh-Hans", range: NSRange(location: 0, length: textStorage.length)) }
        }
        override func draw(_ rect: NSRect) {
            super.draw(rect)
            guard string.isEmpty else { return }
            placeholder.draw(at: NSPoint(x: textContainerInset.width, y: textContainerInset.height),
                             withAttributes: [.font: ComposerField.font, .language: "zh-Hans", .foregroundColor: NSColor.secondaryLabelColor])
        }
        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            DispatchQueue.main.async { [weak self] in _ = self.map { $0.window?.makeFirstResponder($0) } }
        }
    }
    func makeCoordinator() -> Coordinator { Coordinator(self) }
    func makeNSView(context: Context) -> NSScrollView {
        let field = Field(usingTextLayoutManager: false)
        field.delegate = context.coordinator
        field.font = Self.font
        field.isRichText = false
        field.allowsUndo = true
        field.drawsBackground = false
        field.isAutomaticQuoteSubstitutionEnabled = false
        field.isAutomaticDashSubstitutionEnabled = false
        field.isAutomaticTextReplacementEnabled = false
        field.textContainerInset = NSSize(width: 4, height: 2)
        field.textContainer?.lineFragmentPadding = 0
        field.textContainer?.widthTracksTextView = true
        field.isVerticallyResizable = true
        field.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: .greatestFiniteMagnitude)
        field.autoresizingMask = [.width]
        let scroll = NSScrollView()
        scroll.drawsBackground = false
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.documentView = field
        return scroll
    }
    func updateNSView(_ scroll: NSScrollView, context: Context) {
        context.coordinator.parent = self
        guard let field = scroll.documentView as? Field else { return }
        field.placeholder = placeholder
        field.takeFiles = paste
        field.setAccessibilityLabel(tr("给小派发消息"))
        if field.string != text, !field.hasMarkedText() {
            field.string = text
            field.nameLanguage()
        }
        field.needsDisplay = true
    }
    func sizeThatFits(_ proposal: ProposedViewSize, nsView scroll: NSScrollView, context: Context) -> CGSize? {
        let width = proposal.width.map { $0.isFinite ? $0 : 600 } ?? 600
        let string = NSAttributedString(string: text.isEmpty || text.hasSuffix("\n") ? text + " " : text, attributes: [.font: Self.font])
        let box = string.boundingRect(with: NSSize(width: max(20, width - 8), height: .greatestFiniteMagnitude), options: [.usesLineFragmentOrigin, .usesFontLeading])
        return CGSize(width: width, height: min(116, max(46, ceil(box.height) + 6)))
    }
}
