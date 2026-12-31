import Foundation

/// Files of every chat, with a chat's desk photos as one entry.
@MainActor final class FileShelf: ObservableObject {
    struct Item: Identifiable, Hashable {
        var id: String, name: String, kind: String, chat: String
        var size: Double?, pages: Int? = nil, count = 0, cover: String? = nil, at: Int64
        var isCamera: Bool { kind == "camera" }
        @MainActor var title: String { isCamera ? tr("学习时拍的画面") : name }
    }
    static let kinds = [("", "全部"), ("image", "图片"), ("pdf", "PDF"), ("text", "文本"), ("camera", "学习时拍的")]
    @Published private(set) var items: [Item]?
    @Published private(set) var more = false
    @Published var query = "" { didSet { if query != oldValue { load(after: 0.2) } } }
    @Published var project = "" { didSet { if project != oldValue { load() } } }
    @Published var kind = "" { didSet { if kind != oldValue { load() } } }
    @Published var viewed: FileData?
    @Published var photos: Photos?
    struct Photos: Identifiable { let id: String, title: String, ids: [(id: String, name: String)] }
    private let library: Library, space: DiskSpace
    private var ticket = 0, sources: [Source] = [], reading = false
    private var backend: Backend { .shared }
    var isNarrowed: Bool { !query.isEmpty || !project.isEmpty || !kind.isEmpty }

    init(_ library: Library, _ space: DiskSpace) {
        self.library = library
        self.space = space
    }
    private final class Source {
        let read: (Int, Int) async throws -> [Item]
        var rows: [Item] = [], offset = 0, done = false
        init(_ read: @escaping (Int, Int) async throws -> [Item]) { self.read = read }
    }
    func open() async {
        if !project.isEmpty, library.project(project) == nil { project = "" }
        await space.load()
        load()
    }
    func load(after delay: Double = 0) {
        ticket += 1
        let mine = ticket, query = query.trimmingCharacters(in: .whitespaces), words = query.isEmpty ? nil : query
        let project = project.isEmpty ? nil : project, kind = kind
        sources = []
        if kind != "camera" {
            sources.append(Source { [backend] offset, limit in
                try await backend.files(kind: kind.isEmpty ? nil : kind, origin: "upload", project: project, chat: nil, query: words, offset: offset, limit: limit).map {
                    Item(id: $0["id"].string ?? "", name: $0["name"].string ?? "", kind: $0["kind"].string ?? "", chat: $0["conversation_id"].string ?? "",
                         size: $0["size"].double, pages: $0["pages"].double.map { Int($0) }, at: Int64($0["created_at"].double ?? 0))
                }
            })
        }
        if kind.isEmpty || kind == "camera" {
            sources.append(Source { [backend] offset, limit in
                try await backend.cameraSessions(project: project, query: words, offset: offset, limit: limit).map {
                    let chat = $0["conversation_id"].string ?? ""
                    return Item(id: "camera-" + chat, name: "", kind: "camera", chat: chat, size: $0["size"].double, count: Int($0["count"].double ?? 0),
                                cover: $0["cover_id"].string, at: Int64($0["latest_at"].double ?? 0))
                }
            })
        }
        reading = false
        Task {
            if delay > 0 { try? await Task.sleep(nanoseconds: UInt64(delay * 1e9)) }
            if mine == ticket { await next(fresh: true) }
        }
    }
    /// The next 40 entries, newest first over all sources.
    func next(fresh: Bool = false) async {
        guard !reading else { return }
        reading = true
        let mine = ticket, sources = sources, page = 40
        defer { if mine == ticket { reading = false } }
        var new: [Item] = []
        do {
            while new.count < page {
                for source in sources where !source.done && source.rows.isEmpty {
                    let rows = try await source.read(source.offset, page)
                    guard mine == ticket else { return }
                    source.offset += rows.count
                    source.done = rows.count < page
                    source.rows = rows
                }
                guard let newest = sources.filter({ !$0.rows.isEmpty }).max(by: { $0.rows[0].at < $1.rows[0].at }) else { break }
                new.append(newest.rows.removeFirst())
            }
        } catch {
            if mine == ticket { library.say(error) }
            return
        }
        items = fresh ? new : (items ?? []) + new
        more = sources.contains { !$0.done || !$0.rows.isEmpty }
    }

    // MARK: One entry

    func view(_ item: Item) {
        Task {
            do {
                if item.isCamera {
                    let list = try await photos(of: item.chat)
                    photos = Photos(id: item.id, title: tr("{name}（{n} 张）", ["name": item.title, "n": list.count]), ids: list)
                } else if item.kind == "pdf" {
                    do { try await backend.openInSystem(item.id) } catch {
                        // PDFs of older versions were kept only as pictures of their pages.
                        guard let file = try? await backend.openFile(item.id, preview: false).decoded(FileData.self), !file.images.isEmpty else { throw error }
                        viewed = file
                    }
                } else { viewed = try await backend.openFile(item.id, preview: false).decoded(FileData.self) }
            } catch { library.say(error) }
        }
    }
    /// Every desk photo of one chat. The filter is checked here too: these rows may be deleted.
    private func photos(of chat: String) async throws -> [(id: String, name: String)] {
        var result: [(id: String, name: String)] = [], offset = 0
        while true {
            let rows = try await backend.files(kind: nil, origin: "camera", project: nil, chat: chat, query: nil, offset: offset, limit: 100)
            result += rows.filter { $0["origin"].string == "camera" && $0["conversation_id"].string == chat }.map { ($0["id"].string ?? "", $0["name"].string ?? "") }
            if rows.count < 100 { return result }
            offset += 100
        }
    }
    func remove(_ item: Item) {
        library.question = .init(title: item.isCamera ? tr("删除这 {n} 张照片？", ["n": item.count]) : tr("删除「{name}」？", ["name": item.title]),
                                 detail: tr("删除后无法恢复。对话还在，原来的位置会显示「附件已删除」，小派以后也读不到它。"), ok: tr("删除"), cancel: tr("取消"), danger: true) {
            Task {
                do {
                    if item.isCamera { try await self.backend.deleteFiles(self.photos(of: item.chat).map(\.id)) } else { try await self.backend.deleteFile(item.id) }
                } catch { self.library.say(error) }
                if item.chat == self.library.current.id { self.space.onCleaned() }
                await self.space.load()
                self.load()
            }
        }
    }
    func visit(_ item: Item) {
        library.visit(item.chat) { message in
            message.body["attachments"].array?.contains { item.isCamera ? $0["camera"].bool == true : $0["name"].string == item.name } == true
        }
    }
}
