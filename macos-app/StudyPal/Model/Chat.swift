import Foundation

func makeID() -> String { UUID().uuidString.lowercased() }
func nowMS() -> Int64 { Int64(Date().timeIntervalSince1970 * 1000) }

/// One stored message. `body` keeps every saved field, also ones this version does not show.
@MainActor final class ChatMessage: ObservableObject, Identifiable {
    nonisolated let id: String
    var anchor: String?
    @Published var body: JSON
    /// What the database already has, or will have once the queued save is done.
    var saved: JSON?

    init(id: String = makeID(), anchor: String? = nil, body: JSON, saved: Bool = false) {
        self.id = id
        self.anchor = anchor
        self.body = body
        self.saved = saved ? body : nil
    }
    /// Thinking and tool calls of a reply, in the order they happened.
    lazy var steps = (body["steps"].array ?? []).map { Step($0) }
    var loadingSteps = false
    var role: String { body["role"].string ?? "" }
    var text: String {
        get { body["text"].string ?? "" }
        set { body["text"] = .string(newValue) }
    }
    var shownText: String {
        guard body["attachment_deleted"].bool == true else { return text }
        return (text.isEmpty ? "" : text + "\n") + tr("附件已删除")
    }
}

/// A conversation that is open, saved or not.
@MainActor final class Chat: ObservableObject, Identifiable {
    nonisolated let id: String
    @Published var title: String
    @Published var messages: [ChatMessage] = []
    @Published var projectID: String?
    var named = false
    var updated = nowMS()
    /// True once the conversation exists in the database.
    var isSaved = false
    /// Deleted while it was open. Nothing may save it again.
    var isGone = false
    fileprivate var counted = 0
    fileprivate var dirty: [String: MessageRow] = [:]
    fileprivate var order: [String] = []

    init(project: String?) {
        id = makeID()
        title = "新对话"
        projectID = project
    }
    init(_ summary: ChatSummary, _ rows: [MessageRow]) {
        id = summary.id
        title = summary.title
        named = summary.named
        updated = summary.updated
        projectID = summary.project_id
        messages = rows.map { ChatMessage(id: $0.id, anchor: $0.anchor, body: $0.message, saved: true) }
        counted = messages.count
        isSaved = true
    }
    var hasQuestion: Bool { messages.contains { $0.role == "user" } }
    var summary: ChatSummary {
        ChatSummary(id: id, project_id: projectID, title: title, updated: updated, named: named, hasUser: hasQuestion)
    }

    /// Collects what changed since the last save: new messages, and the last reply as it grows.
    func collect() {
        for i in max(0, counted - 1)..<max(messages.count, max(0, counted - 1)) {
            let message = messages[i]
            if message.saved == message.body { continue }
            let previous = i > 0 ? messages[i - 1].anchor : nil
            let anchor = message.anchor ?? (message.role == "user" ? message.id : previous ?? message.id)
            message.anchor = anchor
            message.saved = message.body
            if dirty[message.id] == nil { order.append(message.id) }
            dirty[message.id] = MessageRow(id: message.id, anchor: anchor, message: message.body)
        }
        counted = messages.count
    }
    var changes: [MessageRow] { order.compactMap { dirty[$0] } }
    /// Forgets saved rows, except those that changed again meanwhile.
    func settle(_ rows: [MessageRow]) {
        for row in rows where dirty[row.id]?.message == row.message { dirty[row.id] = nil }
        order.removeAll { dirty[$0] == nil }
    }
    /// Takes over what the database has now, after files were deleted there. A reply that is still
    /// growing and changes that are not saved yet stay.
    func merge(_ rows: [MessageRow], keeping reply: ChatMessage?) {
        var known = Dictionary(messages.map { ($0.id, $0) }) { a, _ in a }
        messages = rows.map { row in
            guard let mine = known.removeValue(forKey: row.id), mine === reply || dirty[row.id] != nil || mine.body == row.message else {
                return ChatMessage(id: row.id, anchor: row.anchor, body: row.message, saved: true)
            }
            return mine
        } + messages.filter { known[$0.id] != nil }
        counted = messages.count
    }
    /// Takes files that could not be stored out of the messages.
    func leaveOut(_ files: Set<String>) {
        func strip(_ body: JSON) -> JSON {
            guard let list = body["attachments"].array else { return body }
            var next = body
            next["attachments"] = .array(list.filter { !files.contains($0["id"].string ?? "") })
            return next
        }
        for (id, row) in dirty { dirty[id]?.message = strip(row.message) }
        for message in messages {
            let next = strip(message.body)
            guard next != message.body else { continue }
            message.body = next
            message.saved = next
        }
    }
}

/// Runs work one after another, in the order it was queued.
@MainActor final class WorkQueue {
    private var tail: Task<Void, Never>?
    @discardableResult
    func add<T: Sendable>(_ work: @escaping @MainActor () async throws -> T) -> Task<T, Error> {
        let previous = tail
        let task = Task { @MainActor in
            await previous?.value
            return try await work()
        }
        tail = Task { _ = try? await task.value }
        return task
    }
    func idle() async { await tail?.value }
}
