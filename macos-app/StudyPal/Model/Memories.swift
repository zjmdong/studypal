import Foundation

struct MemoryNote: Codable, Identifiable, Equatable {
    var id: String
    var text: String
    var type: String?
    var pinned: Bool? = false
    var scope: String?
    var created_at: Int64
    var project: String? { scope.flatMap { $0.hasPrefix("project:") ? String($0.dropFirst(8)) : nil } }
}

/// What StudyPal remembers about the student, and the state of its memory engine.
@MainActor final class Memories: ObservableObject {
    static let types = [("weakness", "容易卡住的地方"), ("strength", "已经掌握的"), ("preference", "喜欢的学习方式"), ("habit", "学习习惯"),
                        ("goal", "目标"), ("profile", "基本情况"), ("event", "最近的事"), ("note", "其他")]
    static let days = 30, limit = 120
    struct Stats: Codable, Equatable {
        var conversations: Int?, week: Int?, vectors: Int?, today: Int?
        var growth: [Int]?
        var search_ms: Double?, db_bytes: Double?
    }
    struct Point: Equatable { var x: Double, y: Double, z: Double, fresh: Bool }
    struct Group: Identifiable {
        let name: String, note: String?, items: [MemoryNote]
        var id: String { name }
    }
    @Published private(set) var loaded = false
    @Published private(set) var notes: [MemoryNote] = []
    @Published private(set) var found: [MemoryNote] = []
    @Published private(set) var on = true
    @Published private(set) var stats: Stats?
    @Published private(set) var points: [Point] = []
    @Published private(set) var model: ModelProgress?
    @Published var editing: String?
    @Published var query = "" { didSet { if query != oldValue { search(after: 0.2) } } }
    /// Empty for every project.
    @Published var project = "" { didSet { if project != oldValue { search() } } }
    private let library: Library
    private var ticket = 0, visit = 0
    private var backend: Backend { .shared }

    init(_ library: Library) {
        self.library = library
        backend.listen(.memoryModel) { [unowned self] data in
            guard let model = try? data.decoded(ModelProgress.self) else { return }
            let ready = model.state == "ready" && self.model?.state != "ready"
            self.model = model
            // Older memories get their vectors first.
            if ready { DispatchQueue.main.asyncAfter(deadline: .now() + 2) { Task { await self.recount() } } }
        }
    }
    func open() async {
        visit += 1
        let mine = visit
        async let stats = try? backend.memoryStats().decoded(Stats.self)
        async let points = try? backend.memoryPoints()
        async let model = try? backend.memoryModel()
        do {
            let list = try await backend.memories(type: nil, query: nil, project: nil).map { try $0.decoded(MemoryNote.self) }
            let on = try await backend.memoryEnabled()
            let (newStats, newPoints, newModel) = await (stats, points, model)
            guard mine == visit else { return }
            notes = list
            self.on = on
            self.stats = newStats
            self.points = Self.points(newPoints)
            self.model = newModel
        } catch {
            guard mine == visit else { return }
            library.say(error)
        }
        if !project.isEmpty, library.project(project) == nil { project = "" }
        loaded = true
        search()
    }
    #if DEBUG
    /// Vectors need the downloaded model. Tests draw some of their own.
    func pretend(_ points: [Point]) { self.points = points }
    #endif
    private static func points(_ data: JSON?) -> [Point] {
        (data?["points"].array ?? []).compactMap { point in
            guard let p = point.array, p.count >= 4, let x = p[0].double, let y = p[1].double, let z = p[2].double else { return nil }
            return Point(x: x, y: y, z: z, fresh: p[3].bool ?? false)
        }
    }
    private func recount() async {
        guard library.board == .memory, let stats = try? await backend.memoryStats().decoded(Stats.self), let points = try? await backend.memoryPoints() else { return }
        self.stats = stats
        self.points = Self.points(points)
    }
    private func search(after delay: Double = 0) {
        ticket += 1
        let mine = ticket, words = query.trimmingCharacters(in: .whitespaces)
        if words.isEmpty {
            found = project.isEmpty ? notes : notes.filter { $0.project == project }
            return
        }
        Task {
            try? await Task.sleep(nanoseconds: UInt64(delay * 1e9))
            guard mine == ticket else { return }
            do {
                let rows = try await backend.memories(type: nil, query: words, project: project.isEmpty ? nil : project).map { try $0.decoded(MemoryNote.self) }
                if mine == ticket { found = rows }
            } catch { if mine == ticket { library.say(error) } }
        }
    }
    var groups: [Group] {
        let known = Set(Self.types.map(\.0))
        let groups = [Group(name: "置顶", note: "讲题时一定会用到", items: found.filter { $0.pinned == true })]
            + Self.types.map { key, name in
                Group(name: name, note: nil, items: found.filter { $0.pinned != true && ($0.type == key || key == "note" && !known.contains($0.type ?? "")) })
            }
        return groups.filter { !$0.items.isEmpty }
    }
    /// How many memories there were on each of the last 30 days.
    var growth: [Int] {
        if let known = stats?.growth, known.count == Self.days { return known }
        let calendar = Calendar.current, today = calendar.startOfDay(for: Date())
        return (0..<Self.days).map { i in
            let end = calendar.date(byAdding: .day, value: i - (Self.days - 2), to: today)!.timeIntervalSince1970 * 1000
            return notes.filter { Double($0.created_at) < end }.count
        }
    }
    var week: Int { stats?.week ?? notes.filter { $0.created_at > nowMS() - 7 * 86_400_000 }.count }

    /// Runs a command, then shows what is stored now, also after a failure.
    @discardableResult
    private func change(_ command: () async throws -> Void) async -> Bool {
        var fine = true
        do { try await command() } catch {
            fine = false
            library.say(error)
        }
        await open()
        return fine
    }
    func setOn(_ on: Bool) {
        self.on = on
        Task { await change { try await backend.setMemoryEnabled(on) } }
    }
    func pin(_ note: MemoryNote) { Task { await change { try await backend.pinMemory(note.id, note.pinned != true) } } }
    /// The editor stays open if the change could not be saved.
    func update(_ note: MemoryNote, _ text: String) async {
        let text = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        guard text != note.text else { return editing = nil }
        do {
            try await backend.updateMemory(note.id, text)
            editing = nil
            await open()
        } catch { library.say(error) }
    }
    func remove(_ note: MemoryNote) {
        library.question = .init(title: tr("删除这条记忆？"), detail: tr("“{text}”删除后无法恢复，小派也不会再自动记下它。", ["text": note.text]),
                                 ok: tr("删除"), cancel: tr("取消"), danger: true) {
            Task { await self.change { try await self.backend.deleteMemory(note.id) } }
        }
    }
    func clear() {
        library.question = .init(title: tr("清空全部 {n} 条记忆？", ["n": notes.count]), detail: tr("清空后无法恢复，对话和文件不受影响。想留一份的话，先导出再清空。"),
                                 ok: tr("全部清空"), cancel: tr("取消"), danger: true) {
            Task { await self.change { try await self.backend.clearMemory() } }
        }
    }
    func export(_ format: String) {
        Task {
            do { library.say(tr("已保存到“下载”文件夹：{name}", ["name": try await backend.saveMemory(format)])) } catch { library.say(error) }
        }
    }
    func retryModel() { Task { _ = try? await backend.prepareMemoryModel() } }
    struct Source: Identifiable {
        let chat: ChatSummary, anchor: String
        var id: String { chat.id }
    }
    /// One entry per chat, at its latest turn. Nil if they could not be read.
    func sources(_ note: MemoryNote) async -> [Source]? {
        guard let rows = try? await backend.memorySources(note.id) else { return nil }
        var order: [String] = [], anchors: [String: String] = [:]
        for row in rows {
            guard let id = row["conversation_id"].string, library.chats[id] != nil else { continue }
            if anchors[id] == nil { order.append(id) }
            anchors[id] = row["anchor"].string ?? ""
        }
        return order.compactMap { id in library.chats[id].map { Source(chat: $0, anchor: anchors[id] ?? "") } }
    }
    func visit(_ source: Source) { library.visit(source.chat.id) { $0.id == source.anchor || $0.anchor == source.anchor } }
}
