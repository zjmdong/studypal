import AppKit
import WebKit

struct RichBlock: Decodable, Equatable {
    struct Run: Decodable, Equatable {
        var t: String?
        /// A formula, by its key.
        var f: String?
        var b, i, c, s, m, x: Bool?
        var a: String?
    }
    struct Cell: Decodable, Equatable {
        var head: Bool
        var align: String
        var r: [Run]
    }
    var k: String
    var n: Int?
    var r: [Run]?
    var t: String?
    var f: String?
    var b: [RichBlock]?
    var items: [[RichBlock]]?
    var rows: [[Cell]]?

    var formulas: [String] {
        (f.map { [$0] } ?? []) + (r ?? []).compactMap(\.f) + (b ?? []).flatMap(\.formulas)
            + (items ?? []).joined().flatMap(\.formulas) + (rows ?? []).joined().flatMap { $0.r.compactMap(\.f) }
    }
}

/// A drawn formula. Sizes are for text of 16 points.
final class Formula {
    let tex: String
    let size: CGSize
    let depth: CGFloat
    private let picture: CGImage
    private let coloured: Bool
    init(_ key: String, _ picture: CGImage, _ size: CGSize, _ depth: CGFloat) {
        tex = String(key.dropFirst())
        self.picture = picture
        self.size = size
        self.depth = depth
        coloured = tex.contains("color")
    }
    /// Draws in the text's own colour, so one picture serves light and dark.
    func draw(in rect: CGRect, ink: NSColor, _ context: CGContext) {
        context.saveGState()
        defer { context.restoreGState() }
        context.interpolationQuality = .high
        // The matrix does not tell: a view with a layer is flipped without a sign of it there.
        if NSGraphicsContext.current?.isFlipped == true {
            context.translateBy(x: 0, y: rect.minY + rect.maxY)
            context.scaleBy(x: 1, y: -1)
        }
        if coloured, ink.brightness < 0.5 { return context.draw(picture, in: rect) }
        context.beginTransparencyLayer(in: rect, auxiliaryInfo: nil)
        context.draw(picture, in: rect)
        // A formula with its own colours keeps them; only its black parts are lightened.
        context.setBlendMode(coloured ? .lighten : .sourceIn)
        context.setFillColor(ink.cgColor)
        context.fill(rect)
        if coloured {
            context.setBlendMode(.destinationIn)
            context.draw(picture, in: rect)
        }
        context.endTransparencyLayer()
    }
}
extension NSColor {
    var brightness: CGFloat { usingColorSpace(.deviceRGB)?.brightnessComponent ?? 0 }
}

/// Parses replies and draws their formulas in one hidden web page, without any network.
@MainActor final class RichText: NSObject, WKNavigationDelegate, WKURLSchemeHandler {
    static let shared = RichText()
    private(set) var parsed: [String: [RichBlock]] = [:]
    private var used: [String] = []
    private(set) var formulas: [String: Formula] = [:]
    private var page: WKWebView?
    private var loading: Task<WKWebView?, Never>?
    private var loaded: CheckedContinuation<Bool, Never>?
    private let work = WorkQueue()
    private static let width: CGFloat = 2400

    /// Parsed text whose formulas are all drawn.
    func blocks(_ text: String) -> [RichBlock]? { parsed[text] }

    func prepare(_ texts: [String]) async {
        let missing = texts.filter { !$0.isEmpty && parsed[$0] == nil }
        guard !missing.isEmpty else { return }
        _ = try? await work.add {
            for text in missing where self.parsed[text] == nil { await self.parse(text) }
        }.value
    }
    /// `streaming` text is replaced within moments, so it is not kept.
    private func parse(_ text: String) async {
        guard let page = await open(),
              let json = try? await page.callAsyncJavaScript("return parse(text)", arguments: ["text": text], contentWorld: .page) as? String,
              let blocks = try? JSONDecoder().decode([RichBlock].self, from: Data(json.utf8))
        else { return keep(text, [RichBlock(k: "p", r: [.init(t: text)])]) }
        var seen = Set<String>()
        let keys = blocks.flatMap(\.formulas).filter { formulas[$0] == nil && seen.insert($0).inserted }
        for start in stride(from: 0, to: keys.count, by: 12) { await draw(Array(keys[start..<min(start + 12, keys.count)]), page) }
        keep(text, blocks)
    }
    private func keep(_ text: String, _ blocks: [RichBlock]) {
        parsed[text] = blocks
        used.append(text)
        // A long answer passes through hundreds of versions while it streams in.
        if used.count > 1200 {
            for old in used.prefix(600) { parsed[old] = nil }
            used.removeFirst(600)
        }
    }
    private struct Box: Decodable { var x, y, w, h, depth: CGFloat }
    private func draw(_ keys: [String], _ page: WKWebView) async {
        guard let json = try? await page.callAsyncJavaScript("return draw(keys)", arguments: ["keys": keys], contentWorld: .page) as? String,
              let boxes = try? JSONDecoder().decode([Box].self, from: Data(json.utf8)), boxes.count == keys.count else { return }
        let height = ceil((boxes.map { $0.y + $0.h }.max() ?? 0) + 16), width = min(8000, ceil((boxes.map { $0.x + $0.w }.max() ?? 0) + 16))
        page.setFrameSize(CGSize(width: max(Self.width, width), height: max(400, height)))
        let part = WKSnapshotConfiguration()
        part.rect = CGRect(x: 0, y: 0, width: width, height: height)
        part.afterScreenUpdates = true
        guard let image = try? await page.takeSnapshot(configuration: part),
              let sheet = image.cgImage(forProposedRect: nil, context: nil, hints: nil) else { return }
        let scale = CGFloat(sheet.width) / width, margin: CGFloat = 2
        for (key, box) in zip(keys, boxes) where box.w > 0 && box.h > 0 {
            let area = CGRect(x: box.x - margin, y: box.y - margin, width: box.w + 2 * margin, height: box.h + 2 * margin)
            let pixels = area.applying(CGAffineTransform(scaleX: scale, y: scale)).integral
            // A copy, so that the whole sheet is not kept for one formula.
            guard let cut = sheet.cropping(to: pixels), let own = cut.copied else { continue }
            formulas[key] = Formula(key, own, CGSize(width: pixels.width / scale / 2, height: pixels.height / scale / 2), (box.depth + margin) / 2)
        }
    }

    // MARK: The page

    private func open() async -> WKWebView? {
        if let page { return page }
        if let loading { return await loading.value }
        let task = Task { @MainActor () -> WKWebView? in
            let setup = WKWebViewConfiguration()
            setup.websiteDataStore = .nonPersistent()
            setup.setURLSchemeHandler(self, forURLScheme: "studypal")
            let view = WKWebView(frame: CGRect(x: 0, y: 0, width: Self.width, height: 400), configuration: setup)
            view.setValue(false, forKey: "drawsBackground")
            view.appearance = NSAppearance(named: .aqua)
            view.navigationDelegate = self
            let fine = await withCheckedContinuation {
                loaded = $0
                view.load(URLRequest(url: URL(string: "studypal://app/rich.html")!))
            }
            guard fine, (try? await view.callAsyncJavaScript("return await ready()", contentWorld: .page)) != nil else { return nil }
            page = view
            return view
        }
        loading = task
        let view = await task.value
        loading = nil
        return view
    }
    private func finish(_ fine: Bool) {
        loaded?.resume(returning: fine)
        loaded = nil
    }
    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) { finish(true) }
    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) { finish(false) }
    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) { finish(false) }
    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        page = nil
        finish(false)
    }
    func webView(_ webView: WKWebView, start task: WKURLSchemeTask) {
        guard let url = task.request.url, let folder = Bundle.main.resourceURL?.appendingPathComponent("web"),
              !url.path.contains(".."), let data = try? Data(contentsOf: folder.appendingPathComponent(url.path))
        else { return task.didFailWithError(URLError(.fileDoesNotExist)) }
        let type = ["html": "text/html", "js": "text/javascript", "css": "text/css"][url.pathExtension] ?? "font/woff2"
        task.didReceive(HTTPURLResponse(url: url, statusCode: 200, httpVersion: nil, headerFields: ["Content-Type": type + "; charset=utf-8"])!)
        task.didReceive(data)
        task.didFinish()
    }
    func webView(_ webView: WKWebView, stop task: WKURLSchemeTask) {}
}
private extension CGImage {
    var copied: CGImage? {
        let space = CGColorSpace(name: CGColorSpace.sRGB)!
        guard let context = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0, space: space,
                                      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return nil }
        context.draw(self, in: CGRect(x: 0, y: 0, width: width, height: height))
        return context.makeImage()
    }
}
