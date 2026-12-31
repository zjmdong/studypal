import AppKit

extension NSAttributedString.Key {
    /// What copying a formula puts on the clipboard.
    static let formulaSource = NSAttributedString.Key("StudyPalFormula")
    /// "zh-Hans". Without it the system guesses, and now and then sets full stops as traditional Chinese does, in the middle of the line.
    static let language = NSAttributedString.Key(kCTLanguageAttributeName as String)
}

/// A formula inside native text. It shrinks when the line is too narrow for it.
final class FormulaCell: NSTextAttachmentCell {
    let formula: Formula
    let ink: NSColor
    private let scale: CGFloat
    init(_ formula: Formula, size: CGFloat, ink: NSColor) {
        self.formula = formula
        self.ink = ink
        scale = size / 16
        super.init()
        setAccessibilityLabel(formula.tex)
    }
    @available(*, unavailable) required init(coder: NSCoder) { fatalError() }
    override func cellFrame(for textContainer: NSTextContainer, proposedLineFragment line: NSRect, glyphPosition position: NSPoint, characterIndex: Int) -> NSRect {
        let room = max(40, line.width - 2 * textContainer.lineFragmentPadding)
        let fit = scale * min(1, max(0.5, room / (formula.size.width * scale)))
        return NSRect(x: 0, y: -formula.depth * fit, width: formula.size.width * fit, height: formula.size.height * fit)
    }
    override func cellSize() -> NSSize { NSSize(width: formula.size.width * scale, height: formula.size.height * scale) }
    override func cellBaselineOffset() -> NSPoint { NSPoint(x: 0, y: -formula.depth * scale) }
    override func draw(withFrame frame: NSRect, in view: NSView?) {
        guard let context = NSGraphicsContext.current?.cgContext else { return }
        formula.draw(in: frame, ink: ink, context)
    }
    override func draw(withFrame frame: NSRect, in view: NSView?, characterIndex: Int, layoutManager: NSLayoutManager) { draw(withFrame: frame, in: view) }
}

/// Turns parsed blocks into native text.
@MainActor struct RichBuilder {
    var size: CGFloat = 16
    var ink = NSColor.labelColor
    private let result = NSMutableAttributedString()

    init(size: CGFloat = 16, ink: NSColor = .labelColor) {
        self.size = size
        self.ink = ink
    }
    static func text(_ blocks: [RichBlock], size: CGFloat = 16, ink: NSColor = .labelColor) -> NSAttributedString {
        let builder = RichBuilder(size: size, ink: ink)
        builder.add(blocks, Place())
        // The last paragraph needs no line end of its own, except inside a table or a frame.
        let text = builder.result
        if text.length > 1, text.string.hasSuffix("\n"),
           (text.attribute(.paragraphStyle, at: text.length - 1, effectiveRange: nil) as? NSParagraphStyle)?.textBlocks.isEmpty != false {
            text.deleteCharacters(in: NSRange(location: text.length - 1, length: 1))
        }
        text.addAttribute(.language, value: "zh-Hans", range: NSRange(location: 0, length: text.length))
        return text
    }

    private struct Place {
        var indent: CGFloat = 0
        var frames: [NSTextBlock] = []
        /// A list marker waiting for the first line of its item.
        var marker: String?
        var tight = false
        var ink: NSColor?
        /// The first line of a frame needs no gap: the frame has one.
        var framed = false
    }
    /// One table cell: a plain NSTextBlock draws neither its background nor its borders.
    private static func frame() -> NSTextBlock {
        let table = NSTextTable()
        table.numberOfColumns = 1
        return NSTextTableBlock(table: table, startingRow: 0, rowSpan: 1, startingColumn: 0, columnSpan: 1)
    }
    private func style(_ place: Place, before: CGFloat) -> NSMutableParagraphStyle {
        let style = NSMutableParagraphStyle()
        style.lineSpacing = size * 0.32
        style.paragraphSpacingBefore = result.length == 0 ? 0 : before
        style.firstLineHeadIndent = place.indent
        style.headIndent = place.indent
        style.textBlocks = place.frames
        style.lineBreakStrategy = .pushOut
        return style
    }

    private func add(_ blocks: [RichBlock], _ start: Place) {
        var place = start
        for (index, block) in blocks.enumerated() {
            let gap = index > 0 ? size * 0.6 : start.framed ? 0 : start.tight ? size * 0.25 : size * 0.6
            switch block.k {
            case "h":
                paragraph(block.r ?? [], place, before: size * 0.9, size: (block.n ?? 3) <= 2 ? size : size - 1, bold: true)
            case "math":
                let style = style(place, before: gap)
                style.alignment = .center
                append(formula(block.f ?? "", size, place.ink ?? ink, display: true), style)
            case "list":
                for (number, item) in (block.items ?? []).enumerated() {
                    var inner = place
                    inner.marker = block.n.map { "\($0 + number)." } ?? "•"
                    inner.indent = place.indent + size * 1.55
                    inner.tight = number > 0 || place.tight
                    add(item.isEmpty ? [RichBlock(k: "p", r: [])] : item, inner)
                }
            case "code":
                let frame = Self.frame()
                frame.backgroundColor = .studyTint
                frame.setWidth(8, type: .absoluteValueType, for: .padding)
                frame.setWidth(gap, type: .absoluteValueType, for: .margin, edge: .minY)
                frame.setWidth(place.indent, type: .absoluteValueType, for: .margin, edge: .minX)
                var inner = place
                inner.indent = 0
                inner.frames.append(frame)
                let style = style(inner, before: 0)
                append(NSAttributedString(string: (block.t ?? "").replacingOccurrences(of: "\n", with: "\u{2028}"), attributes: [
                    .font: NSFont.monospacedSystemFont(ofSize: size - 2, weight: .regular), .foregroundColor: place.ink ?? ink,
                ]), style)
            case "quote":
                let frame = Self.frame()
                frame.setWidth(gap, type: .absoluteValueType, for: .margin, edge: .minY)
                frame.setWidth(3, type: .absoluteValueType, for: .border, edge: .minX)
                frame.setBorderColor(.studyDivider, for: .minX)
                frame.setWidth(10, type: .absoluteValueType, for: .padding, edge: .minX)
                frame.setWidth(place.indent, type: .absoluteValueType, for: .margin, edge: .minX)
                var inner = place
                inner.indent = 0
                inner.ink = .secondaryLabelColor
                inner.framed = true
                inner.frames.append(frame)
                add(block.b ?? [], inner)
            case "table": table(block.rows ?? [], place, before: gap)
            case "hr":
                let frame = Self.frame()
                frame.setWidth(1, type: .absoluteValueType, for: .border, edge: .maxY)
                frame.setBorderColor(.studyDivider)
                var inner = place
                inner.frames.append(frame)
                append(NSAttributedString(string: " ", attributes: [.font: NSFont.systemFont(ofSize: 4)]), style(inner, before: gap))
            default: paragraph(block.r ?? [], place, before: gap, size: size, bold: false)
            }
            // Only the first line of an item carries its marker.
            place.marker = nil
            place.tight = false
            place.framed = false
        }
    }
    private func append(_ text: NSAttributedString, _ style: NSParagraphStyle) {
        let line = NSMutableAttributedString(attributedString: text)
        let end = line.length > 0 ? line.attributes(at: line.length - 1, effectiveRange: nil).filter { $0.key == .font } : [.font: NSFont.brand(size)]
        line.append(NSAttributedString(string: "\n", attributes: end))
        line.addAttribute(.paragraphStyle, value: style, range: NSRange(location: 0, length: line.length))
        result.append(line)
    }
    private func paragraph(_ runs: [RichBlock.Run], _ place: Place, before: CGFloat, size: CGFloat, bold: Bool) {
        let style = style(place, before: before)
        let line = NSMutableAttributedString()
        if let marker = place.marker {
            let font = NSFont.brand(self.size, digits: true)
            let width = (marker as NSString).size(withAttributes: [.font: font]).width
            style.firstLineHeadIndent = max(0, place.indent - width - self.size * 0.4)
            style.tabStops = [NSTextTab(textAlignment: .left, location: place.indent)]
            line.append(NSAttributedString(string: marker + "\t", attributes: [.font: font, .foregroundColor: place.ink ?? ink]))
        }
        line.append(inline(runs, size: size, bold: bold, ink: place.ink ?? ink))
        append(line, style)
    }
    private func inline(_ runs: [RichBlock.Run], size: CGFloat, bold: Bool, ink: NSColor) -> NSAttributedString {
        let line = NSMutableAttributedString()
        for run in runs {
            if let key = run.f {
                line.append(formula(key, size, ink, display: false))
                continue
            }
            let font = run.c == true ? NSFont.monospacedSystemFont(ofSize: size - 1, weight: bold || run.b == true ? .semibold : .regular)
                : NSFont.brand(size, bold || run.b == true ? .semibold : .regular)
            var look: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: ink]
            // Neither the brand font nor Chinese faces have an italic.
            if run.i == true { look[.obliqueness] = 0.18 }
            if run.c == true { look[.backgroundColor] = NSColor.studyTint }
            if run.m == true { look[.backgroundColor] = NSColor(red: 0.965, green: 0.769, blue: 0.271, alpha: 0.38) }
            if run.s == true { look[.strikethroughStyle] = NSUnderlineStyle.single.rawValue }
            if run.x == true { look[.foregroundColor] = NSColor.systemRed }
            if let link = run.a { look[.link] = link }
            line.append(NSAttributedString(string: (run.t ?? "").replacingOccurrences(of: "\n", with: "\u{2028}"), attributes: look))
        }
        return line
    }
    private func formula(_ key: String, _ size: CGFloat, _ ink: NSColor, display: Bool) -> NSAttributedString {
        let tex = String(key.dropFirst())
        guard let formula = RichText.shared.formulas[key] else {
            return NSAttributedString(string: tex, attributes: [.font: NSFont.monospacedSystemFont(ofSize: size - 1, weight: .regular), .foregroundColor: ink])
        }
        let attachment = NSTextAttachment()
        attachment.attachmentCell = FormulaCell(formula, size: size, ink: ink)
        let text = NSMutableAttributedString(attachment: attachment)
        let mark = display ? "$$" : "$"
        text.addAttributes([.formulaSource: mark + tex + mark, .font: NSFont.brand(size), .foregroundColor: ink],
                           range: NSRange(location: 0, length: text.length))
        return text
    }
    private func table(_ rows: [[RichBlock.Cell]], _ place: Place, before: CGFloat) {
        // Tables with joined borders ignore their own margins, so a frame holds them.
        let outer = Self.frame()
        outer.setWidth(before, type: .absoluteValueType, for: .margin, edge: .minY)
        outer.setWidth(place.indent, type: .absoluteValueType, for: .margin, edge: .minX)
        let table = NSTextTable()
        table.numberOfColumns = rows.map(\.count).max() ?? 1
        table.layoutAlgorithm = .automaticLayoutAlgorithm
        table.collapsesBorders = true
        table.hidesEmptyCells = false
        let lines = rows.map { $0.map { inline($0.r, size: size, bold: $0.head, ink: place.ink ?? ink) } }
        // As wide as its content, unless that is wider than a reply.
        let widths = (0..<table.numberOfColumns).map { column in
            (lines.compactMap { column < $0.count ? ceil($0[column].size().width) : nil }.max() ?? 0) + 2
        }
        let fits = widths.reduce(0) { $0 + $1 + 18 } < 420
        for (y, row) in rows.enumerated() {
            for (x, cell) in row.enumerated() {
                let block = NSTextTableBlock(table: table, startingRow: y, rowSpan: 1, startingColumn: x, columnSpan: 1)
                block.setWidth(1, type: .absoluteValueType, for: .border)
                block.setBorderColor(.studyDivider)
                block.setWidth(8, type: .absoluteValueType, for: .padding, edge: .minX)
                block.setWidth(8, type: .absoluteValueType, for: .padding, edge: .maxX)
                block.setWidth(4, type: .absoluteValueType, for: .padding, edge: .minY)
                block.setWidth(4, type: .absoluteValueType, for: .padding, edge: .maxY)
                if fits { block.setContentWidth(widths[x], type: .absoluteValueType) }
                if cell.head { block.backgroundColor = NSColor.studyTint }
                var inner = Place()
                inner.frames = place.frames + [outer, block]
                let style = style(inner, before: 0)
                style.alignment = ["center": .center, "right": .right][cell.align] ?? .left
                append(lines[y][x], style)
            }
        }
    }
}
