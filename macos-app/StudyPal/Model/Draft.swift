import AppKit
import ImageIO
import UniformTypeIdentifiers

/// The question being written, with its files.
@MainActor final class Draft: ObservableObject {
    @Published var text = ""
    @Published private(set) var files: [FileData] = []
    /// Files that are being read right now.
    @Published private(set) var importing = 0
    private var sizes: [String: Int] = [:]
    private var generation = 0
    private let library: Library, space: DiskSpace
    var isPending: () -> Bool = { false }

    init(_ library: Library, _ space: DiskSpace) {
        self.library = library
        self.space = space
    }
    var trimmed: String { text.trimmingCharacters(in: .whitespacesAndNewlines) }
    var isEmpty: Bool { trimmed.isEmpty && files.isEmpty }
    var acceptsFiles: Bool { !isPending() && importing == 0 }

    func clear() {
        text = ""
        files = []
        sizes = [:]
        generation += 1
        importing = 0
    }
    func remove(_ id: String) { files.removeAll { $0.id == id } }

    /// What a file, a pasted picture or an example is before it is prepared.
    struct Source: Sendable {
        var name: String
        var size: Int
        var read: @Sendable () throws -> Data
        init(_ url: URL) {
            name = url.lastPathComponent
            size = (try? url.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0
            read = { try Data(contentsOf: url) }
        }
        init(_ data: Data, name: String) {
            self.name = name
            size = data.count
            read = { data }
        }
    }
    @discardableResult
    func add(_ sources: [Source]) async -> Bool {
        guard acceptsFiles, !sources.isEmpty else { return false }
        let generation = generation, chat = library.current.id
        importing += 1
        defer { if generation == self.generation { importing -= 1 } }
        guard await space.room(sources.reduce(files.reduce(0) { $0 + (sizes[$1.id] ?? 0) }) { $0 + $1.size }) else { return false }
        do {
            for source in sources {
                guard generation == self.generation else { return false }
                if files.count >= 6 { throw Problem("每条消息最多 6 个附件") }
                let file = try await Self.prepare(source, chat: chat)
                guard generation == self.generation else { return false }
                let pages = files.flatMap(\.images) + file.images
                if pages.count > 12 || pages.reduce(0, { $0 + $1.utf8.count }) > 20 << 20 { throw Problem("请减少本轮图片或 PDF 页数") }
                sizes[file.id] = source.size
                files.append(file)
            }
            return true
        } catch {
            if generation == self.generation { library.say(error) }
            return false
        }
    }
    struct Problem: LocalizedError {
        let errorDescription: String?
        init(_ text: String) { errorDescription = text }
    }

    nonisolated static func prepare(_ source: Source, chat: String) async throws -> FileData {
        let kind = (source.name as NSString).pathExtension.lowercased()
        if kind == "pdf" {
            if source.size > 20 << 20 { throw Problem("PDF 最大为 20 MB") }
            let data = try load(source)
            return try await Backend.shared.preparePDF(chat: chat, name: source.name, data: data)
        }
        if source.size > 10 << 20 { throw Problem("单个附件最大为 10 MB") }
        var file = FileData(id: makeID(), name: source.name)
        if ["md", "txt", "csv"].contains(kind) {
            guard let text = String(data: try load(source), encoding: .utf8) else { throw Problem("支持 JPG、PNG、WebP、PDF 和 UTF-8 文本文件") }
            file.text = text.hasPrefix("\u{FEFF}") ? String(text.dropFirst()) : text
            if file.text.utf16.count > 40_000 || file.text.allSatisfy(\.isWhitespace) { throw Problem("文本附件需要 1–40000 字") }
        } else if UTType(filenameExtension: kind)?.conforms(to: .image) == true, let picture = dataURL(try load(source)) {
            file.images = [picture]
        } else { throw Problem("支持 JPG、PNG、WebP、PDF 和 UTF-8 文本文件") }
        return file
    }
    private nonisolated static func load(_ source: Source) throws -> Data {
        do { return try source.read() } catch { throw Problem("无法读取文件") }
    }
    /// Small pictures stay as they are. Others become at most 2000 points wide or high, on white.
    nonisolated static func dataURL(_ data: Data) -> String? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil),
              let info = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
              let width = info[kCGImagePropertyPixelWidth] as? Int, let height = info[kCGImagePropertyPixelHeight] as? Int else { return nil }
        let type = (CGImageSourceGetType(source) as String?).flatMap(UTType.init)?.preferredMIMEType ?? ""
        if max(width, height) <= 2000, data.count < 1_500_000, ["image/png", "image/jpeg", "image/webp"].contains(type) {
            return "data:\(type);base64," + data.base64EncodedString()
        }
        let options: [CFString: Any] = [kCGImageSourceCreateThumbnailFromImageAlways: true, kCGImageSourceCreateThumbnailWithTransform: true,
                                        kCGImageSourceThumbnailMaxPixelSize: min(2000, max(width, height))]
        guard let picture = CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary),
              let page = CGContext(data: nil, width: picture.width, height: picture.height, bitsPerComponent: 8, bytesPerRow: 0,
                                   space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue) else { return nil }
        let area = CGRect(x: 0, y: 0, width: picture.width, height: picture.height)
        page.setFillColor(.white)
        page.fill(area)
        page.draw(picture, in: area)
        let result = NSMutableData()
        guard let flat = page.makeImage(), let out = CGImageDestinationCreateWithData(result, UTType.jpeg.identifier as CFString, 1, nil) else { return nil }
        CGImageDestinationAddImage(out, flat, [kCGImageDestinationLossyCompressionQuality: 0.9] as CFDictionary)
        return CGImageDestinationFinalize(out) ? "data:image/jpeg;base64," + (result as Data).base64EncodedString() : nil
    }

    /// Files or a picture from the clipboard or a drag. Text is left to the text field.
    static func sources(on board: NSPasteboard) -> [Source] {
        if let urls = board.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL], !urls.isEmpty { return urls.map(Source.init) }
        guard board.string(forType: .string) == nil else { return [] }
        if let data = board.data(forType: .png) { return [Source(data, name: "image.png")] }
        if let data = board.data(forType: .tiff), let png = NSBitmapImageRep(data: data)?.representation(using: .png, properties: [:]) {
            return [Source(png, name: "image.png")]
        }
        return []
    }
    func pick(images: Bool) {
        if space.full { space.askToClean(); return }
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = true
        panel.canChooseDirectories = false
        panel.allowedContentTypes = images ? [.png, .jpeg, .webP, .heic]
            : [.pdf] + ["txt", "md", "csv"].compactMap { UTType(filenameExtension: $0) }
        let done: (NSApplication.ModalResponse) -> Void = { [weak self] answer in
            guard answer == .OK, let self else { return }
            let sources = panel.urls.map(Source.init)
            Task { await self.add(sources) }
        }
        if let window = NSApp.mainWindow { panel.beginSheetModal(for: window, completionHandler: done) } else { done(panel.runModal()) }
    }
}

extension FileData {
    var format: String { (name as NSString).pathExtension.lowercased() }
    var pictures: [NSImage] {
        images.compactMap { url in
            url.firstIndex(of: ",").flatMap { Data(base64Encoded: String(url[url.index(after: $0)...])) }.flatMap(NSImage.init(data:))
        }
    }
}

/// Worksheets that go through the same steps as a student's own.
enum StudyExample: String {
    case algebra, motion, triangle, slope
    private var texts: (name: (String, String), question: (String, String)) {
        switch self {
        case .algebra: return (("展开草稿", "Algebra working"),
            ("我把第一行展开成了第二行。圈出的这一项写对了吗？", "I expanded the first line into the second. Is the circled term correct?"))
        case .motion: return (("速度时间图", "Velocity–time graph"),
            ("想求前 5 秒运动的路程。图中涂色的部分可以拆成哪两个图形？先帮我理清思路。",
             "I want the distance travelled in the first 5 seconds. Which two shapes make up the shaded region? Help me get started."))
        case .triangle: return (("直角三角形练习", "Right triangle practice"),
            ("我想自己求图中的高 h。先提示我应该比较哪两个三角形，留给我来列比例式。",
             "I want to find the height h myself. Which two triangles should I compare? Let me set up the proportion."))
        case .slope: return (("直线斜率练习", "Slope practice"),
            ("我想用图上的 A、B 两点求斜率。图中的两段虚线，哪一段表示横坐标的变化？先别算结果。",
             "I want to find the slope using A and B. Which dashed segment shows the change in x? Leave the calculation to me."))
        }
    }
    var name: String { (Language.isEnglish ? texts.name.1 : texts.name.0) + ".png" }
    var question: String { Language.isEnglish ? texts.question.1 : texts.question.0 }
    var picture: Data? { Bundle.main.resourceURL.flatMap { try? Data(contentsOf: $0.appendingPathComponent("brand/examples/\(rawValue).png")) } }
    /// Another practice each time.
    static var practice: StudyExample { Store.value("lastPractice", "") == "triangle" ? .slope : .triangle }
}
