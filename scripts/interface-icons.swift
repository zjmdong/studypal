// Makes the icons of the interface from icons/interface.txt:
//   icons/interface-outlines.txt                one filled outline for each icon, for any platform
//   macos-app/StudyPal/Icons.xcassets           symbols that follow the size of the text around them
// Run it with `xcrun swift scripts/interface-icons.swift` after a change. An argument is a folder for plain SVG files.
import CoreGraphics
import Foundation

let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()

/// The path of an SVG `d` attribute, with the commands the icons use.
func path(_ text: String) -> CGPath {
    let path = CGMutablePath()
    let scanner = Array(text)
    var i = 0, command: Character = "M", first = CGPoint.zero
    func skip() { while i < scanner.count, " ,".contains(scanner[i]) { i += 1 } }
    func number() -> CGFloat {
        skip()
        var word = ""
        while i < scanner.count, scanner[i].isNumber || (scanner[i] == "-" && word.isEmpty) || (scanner[i] == "." && !word.contains(".")) {
            word.append(scanner[i])
            i += 1
        }
        guard let value = Double(word) else { fatalError("no number at \(i) in \(text)") }
        return value
    }
    func flag() -> Bool { skip(); i += 1; return scanner[i - 1] == "1" }
    while true {
        skip()
        guard i < scanner.count else { return path }
        if scanner[i].isLetter { command = scanner[i]; i += 1 }
        let at = path.isEmpty ? .zero : path.currentPoint
        let relative = command.isLowercase
        func point() -> CGPoint {
            let x = number(), y = number()
            return relative ? CGPoint(x: at.x + x, y: at.y + y) : CGPoint(x: x, y: y)
        }
        switch command.lowercased() {
        case "m":
            first = point()
            path.move(to: first)
            command = relative ? "l" : "L"
        case "l": path.addLine(to: point())
        case "h": path.addLine(to: CGPoint(x: number() + (relative ? at.x : 0), y: at.y))
        case "v": path.addLine(to: CGPoint(x: at.x, y: number() + (relative ? at.y : 0)))
        case "c": let a = point(), b = point(), c = point(); path.addCurve(to: c, control1: a, control2: b)
        case "s":
            var mirror = at
            path.applyWithBlock { if $0.pointee.type == .addCurveToPoint { let c = $0.pointee.points; mirror = CGPoint(x: 2 * c[2].x - c[1].x, y: 2 * c[2].y - c[1].y) } }
            let b = point(), c = point()
            path.addCurve(to: c, control1: mirror, control2: b)
        case "a":
            let radius = number()
            _ = (number(), number())
            let large = flag(), sweep = flag(), end = point()
            arc(path, from: at, to: end, radius, large, sweep)
        case "z": path.closeSubpath(); path.move(to: first)
        default: fatalError("unknown command \(command) in \(text)")
        }
    }
}
func arc(_ path: CGMutablePath, from a: CGPoint, to b: CGPoint, _ wanted: CGFloat, _ large: Bool, _ sweep: Bool) {
    let half = CGPoint(x: (b.x - a.x) / 2, y: (b.y - a.y) / 2), length = hypot(half.x, half.y)
    guard length > 0 else { return }
    let radius = max(wanted, length), height = sqrt(max(0, radius * radius - length * length)) * (large == sweep ? -1 : 1)
    let center = CGPoint(x: (a.x + b.x) / 2 - half.y / length * height, y: (a.y + b.y) / 2 + half.x / length * height)
    path.addArc(center: center, radius: radius, startAngle: atan2(a.y - center.y, a.x - center.x),
                endAngle: atan2(b.y - center.y, b.x - center.x), clockwise: !sweep)
}
func line(_ text: String, _ width: CGFloat = 2) -> CGPath {
    path(text).copy(strokingWithWidth: width, lineCap: .round, lineJoin: .round, miterLimit: 4).normalized(using: .winding)
}
func outline(_ parts: String) -> CGPath {
    var whole = CGPath(rect: .null, transform: nil)
    for part in parts.components(separatedBy: " | ") {
        let words = part.split(separator: " ", maxSplits: 1).map(String.init)
        switch words[0] {
        case "line": whole = whole.union(line(words[1]), using: .winding)
        case "solid": whole = whole.union(line(words[1]), using: .winding).union(path(words[1]), using: .winding)
        case "dot":
            let n = words[1].split(separator: " ").map { Double($0)! }
            whole = whole.union(CGPath(ellipseIn: CGRect(x: n[0] - n[2], y: n[1] - n[2], width: 2 * n[2], height: 2 * n[2]), transform: nil), using: .winding)
        case "cut":
            let cut = words[1].split(separator: " ", maxSplits: 1).map(String.init)
            whole = whole.subtracting(line(cut[1], Double(cut[0])!), using: .winding)
        default: fatalError("unknown part \(part)")
        }
    }
    return whole
}
func svg(_ path: CGPath, _ digits: Int = 2) -> String {
    func n(_ p: CGPoint) -> String {
        [p.x, p.y].map { value in
            var text = String(format: "%.\(digits)f", value)
            while text.hasSuffix("0") { text.removeLast() }
            if text.hasSuffix(".") { text.removeLast() }
            return text == "-0" ? "0" : text
        }.joined(separator: " ")
    }
    var text = ""
    path.applyWithBlock { element in
        let p = element.pointee.points
        switch element.pointee.type {
        case .moveToPoint: text += "M" + n(p[0])
        case .addLineToPoint: text += "L" + n(p[0])
        case .addQuadCurveToPoint: text += "Q" + n(p[0]) + " " + n(p[1])
        case .addCurveToPoint: text += "C" + n(p[0]) + " " + n(p[1]) + " " + n(p[2])
        case .closeSubpath: text += "Z"
        @unknown default: fatalError()
        }
    }
    return text
}
/// Apple's template for a symbol of one weight, in the three sizes the system asks for: links use the small one,
/// sidebars and toolbars the large one, and a size that is missing stays empty.
func symbol(_ path: CGPath) -> String {
    let left: CGFloat = 1400, gap: CGFloat = 7, box = path.boundingBoxOfPath
    func rule(_ id: String, _ y: CGFloat) -> String { "<line id=\"\(id)\" x1=\"263\" x2=\"3036\" y1=\"\(y)\" y2=\"\(y)\" style=\"fill:none;stroke:#27AAE1;stroke-width:0.5\"/>" }
    func side(_ id: String, _ x: CGFloat, _ y: CGFloat) -> String {
        String(format: "<line id=\"%@\" x1=\"%.2f\" x2=\"%.2f\" y1=\"%.2f\" y2=\"%.2f\" style=\"fill:none;stroke:#00AEEF;stroke-width:0.5\"/>", id, x, x, y - 95, y + 24)
    }
    var guides = "", shapes = ""
    // A field of 24 is as high as the system's symbols of that size are.
    for (size, scale, baseline) in [("S", 4.3, 696.0), ("M", 5.5, 1126), ("L", 6.5, 1556)] {
        let top = baseline - 70.46
        var place = CGAffineTransform(a: scale, b: 0, c: 0, d: scale, tx: left + gap - box.minX * scale, ty: (baseline + top) / 2 - 12 * scale)
        guides += [rule("Baseline-" + size, baseline), rule("Capline-" + size, top), side("left-margin-Regular-" + size, left, baseline),
                   side("right-margin-Regular-" + size, left + 2 * gap + box.width * scale, baseline)].joined(separator: "\n") + "\n"
        shapes += "<g id=\"Regular-\(size)\"><path d=\"\(svg(path.copy(using: &place)!))\"/></g>\n"
    }
    return """
    <?xml version="1.0" encoding="UTF-8"?>
    <svg version="1.1" xmlns="http://www.w3.org/2000/svg" width="3300" height="2200">
    <g id="Notes"><text id="template-version" x="3036" y="1933" style="font-family:sans-serif;font-size:13px;text-anchor:end">Template v.3.0</text></g>
    <g id="Guides">
    \(guides)</g>
    <g id="Symbols">
    \(shapes)</g>
    </svg>

    """
}

let lines = try String(contentsOf: root.appendingPathComponent("icons/interface.txt"), encoding: .utf8).split(separator: "\n").filter { !$0.hasPrefix("#") }
let catalog = root.appendingPathComponent("macos-app/StudyPal/Icons.xcassets")
let info = "\"info\" : {\n    \"author\" : \"xcode\",\n    \"version\" : 1\n  }"
try? FileManager.default.removeItem(at: catalog)
try FileManager.default.createDirectory(at: catalog, withIntermediateDirectories: true)
try "{\n  \(info)\n}\n".write(to: catalog.appendingPathComponent("Contents.json"), atomically: false, encoding: .utf8)
var outlines = "# Made from interface.txt by scripts/interface-icons.swift. Each outline is filled (nonzero) on a field of 24 by 24.\n"
for entry in lines {
    let split = entry.range(of: ": ")!, name = String(entry[..<split.lowerBound]), shape = outline(String(entry[split.upperBound...]))
    outlines += name + " " + svg(shape, 3) + "\n"
    let folder = catalog.appendingPathComponent(name + ".symbolset")
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    try "{\n  \(info),\n  \"symbols\" : [\n    {\n      \"filename\" : \"\(name).svg\",\n      \"idiom\" : \"universal\"\n    }\n  ]\n}\n"
        .write(to: folder.appendingPathComponent("Contents.json"), atomically: false, encoding: .utf8)
    try symbol(shape).write(to: folder.appendingPathComponent(name + ".svg"), atomically: false, encoding: .utf8)
    if CommandLine.arguments.count > 1 {
        try "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" viewBox=\"0 0 24 24\"><path fill=\"currentColor\" d=\"\(svg(shape, 3))\"/></svg>\n"
            .write(toFile: CommandLine.arguments[1] + "/" + name + ".svg", atomically: false, encoding: .utf8)
    }
}
try outlines.write(to: root.appendingPathComponent("icons/interface-outlines.txt"), atomically: false, encoding: .utf8)
print(lines.count, "icons")
