import Foundation

struct Toast: Identifiable {
    let id = UUID()
    let text: String
    var label = "撤销"
    var action: (() -> Void)?
}

/// What the detail side of the window shows.
enum Place: Hashable { case chat, memory, files, conversation(String) }

/// Projects and conversations, and the one that is open.
@MainActor final class Library: ObservableObject {
    @Published private(set) var projects: [Project] = []
    @Published private(set) var chats: [String: ChatSummary] = [:]
    @Published private(set) var current = Chat(project: nil)
    @Published var board: Place?
    @Published var folded = Set(Store.value("foldedProjects", [String]()))
    @Published var toast: Toast?
    @Published private(set) var loaded = false
    /// Something to agree to before it happens.
    @Published var question: SettingsDraft.Choice?
    /// The message to bring into view.
    @Published var target: String?

    let work = WorkQueue()
    /// Files of messages that are not saved yet, by id.
    var files: [String: FileData] = [:]
    /// Stops whatever runs for the open conversation before another one opens.
    var onLeave: () -> Void = {}
    var onEnter: () -> Void = {}
    var onStorageFull: () -> Void = {}
    /// A live session writes into the open conversation.
    var live = false
    private let backend = Backend.shared
    private var visit = 0

    var defaultProject: Project? { projects.first(where: \.is_default) }
    func project(_ id: String?) -> Project? { projects.first { $0.id == id } }
    /// A chat that is not saved yet belongs to the project it was started in.
    func owner(of chat: ChatSummary) -> Project? { project(chat.project_id) ?? defaultProject }
    func name(of project: Project) -> String { project.is_default ? tr("默认项目") : project.name }
    func title(_ chat: ChatSummary) -> String {
        !chat.named && !chat.hasUser && ["新对话", "纸上学习"].contains(chat.title) ? tr(chat.title) : chat.title
    }
    func chats(in project: Project) -> [ChatSummary] {
        chats.values.filter { owner(of: $0)?.id == project.id }.sorted { ($0.updated, $0.id) > ($1.updated, $1.id) }
    }
    /// Conversations whose title has every word of `query`, newest first.
    func search(_ query: String) -> [ChatSummary] {
        let words = query.split(whereSeparator: \.isWhitespace)
        return chats.values.filter { chat in words.allSatisfy { title(chat).localizedStandardContains($0) } }
            .sorted { ($0.updated, $0.id) > ($1.updated, $1.id) }
    }
    var place: Place { board ?? (chats[current.id] == nil ? .chat : .conversation(current.id)) }

    func say(_ text: String, label: String = "撤销", action: (() -> Void)? = nil) { toast = Toast(text: text, label: label, action: action) }
    func say(_ error: Error) { say(uiError(error)) }

    func load() {
        work.add { try await self.refresh() }.report(to: self) { self.loaded = true }
    }
    private func refresh() async throws {
        async let list = backend.conversations()
        async let owners = backend.projects()
        let (summaries, projects) = try await (list, owners)
        self.projects = projects
        chats = Dictionary(summaries.map { ($0.id, $0) }) { a, _ in a }
        if !current.isSaved, !current.messages.isEmpty { chats[current.id] = current.summary }
        if let mine = chats[current.id] { current.projectID = mine.project_id }
    }

    // MARK: Conversations

    /// Saves the open conversation: only new messages and the reply that is still growing.
    func save() {
        let chat = current, live = live
        guard !chat.isGone else { return }
        chat.updated = nowMS()
        chat.collect()
        // An answer is saved with every sentence. The sidebar only needs to know about real changes.
        var known = chats[chat.id]
        if let last = known?.updated, chat.updated - last < 60_000 { known?.updated = chat.updated }
        if known != chat.summary { chats[chat.id] = chat.summary }
        work.add { try await self.write(chat, live: live) }.report(to: self)
    }
    /// Reads the open conversation again after files were deleted from it.
    func reload(keeping reply: @escaping () -> ChatMessage?) {
        let chat = current
        guard chat.isSaved else { return }
        work.add {
            let rows = try await self.backend.conversation(chat.id)
            chat.merge(rows, keeping: reply())
        }.report(to: self)
    }
    private func write(_ chat: Chat, live: Bool) async throws {
        let rows = chat.changes
        let ids = rows.flatMap { ($0.message["attachments"].array ?? []).compactMap { $0["id"].string } }
        let sent = ids.compactMap { files[$0] }
        var data: JSON = [
            "id": .string(chat.id), "title": .string(chat.title), "named": .bool(chat.named), "updated": .int(chat.updated),
            "live": .bool(live), "create": .bool(!chat.isSaved),
            "changes": .array(rows.map { ["id": .string($0.id), "anchor": .string($0.anchor), "message": $0.message] }),
            "files": try JSON.array(sent.map { try JSONDecoder().decode(JSON.self, from: JSONEncoder().encode($0)) }),
        ]
        if !chat.isSaved, let project = chat.projectID { data["project_id"] = .string(project) }
        var refused = false
        do {
            try await backend.saveConversation(data)
        } catch let error as BackendError where error.code == "storage_full" {
            // The text is stored, and so are the photos of a running session. Drop only what the
            // database did not take, so that a later save does not bring it back.
            let kept = Set(try await backend.conversation(chat.id).flatMap { ($0.message["attachments"].array ?? []).compactMap { $0["id"].string } })
            chat.leaveOut(Set(sent.map(\.id)).subtracting(kept))
            refused = true
        }
        chat.isSaved = true
        chat.settle(rows)
        for file in sent { files[file.id] = nil }
        if refused { onStorageFull() }
    }

    func newChat(in project: String? = nil) { open(nil, project: project ?? current.projectID) }
    func open(_ id: String?, project: String? = nil) {
        visit += 1
        let mine = visit
        guard id != current.id else { board = nil; return }
        guard let id else {
            show(Chat(project: self.project(project)?.archived == true ? nil : project))
            return
        }
        work.add {
            guard let summary = self.chats[id] else { return }
            let chat = Chat(summary, try await self.backend.conversation(id))
            // Formulas are drawn before the conversation appears, so nothing jumps.
            await RichText.shared.prepare(chat.messages.filter { $0.role != "event" }.map(\.shownText))
            guard mine == self.visit, self.chats[id] != nil else { return }
            self.show(chat)
        }.report(to: self)
    }
    /// Opens a conversation at the first message that `find` accepts.
    func visit(_ id: String, _ find: @escaping (ChatMessage) -> Bool) {
        guard let chat = chats[id] else { return say(tr("这个对话已经删除了")) }
        if let project = owner(of: chat), project.archived {
            return say(tr("这个对话在已归档的「{name}」里", ["name": project.name]), label: "恢复并打开") {
                self.archive(project, false) { self.visit(id, find) }
            }
        }
        open(id)
        let mine = visit
        work.add { if mine == self.visit, self.current.id == id { self.target = self.current.messages.first(where: find)?.id } }
    }
    private func show(_ chat: Chat) {
        let finished = current
        onLeave()
        // Queued after the last save of the conversation that closes.
        if finished.isSaved { work.add { try await self.backend.finishMemory(finished.id) } }
        current = chat
        board = nil
        onEnter()
    }

    func rename(_ id: String, to title: String) async -> String? {
        let updated = nowMS()
        do { try await work.add { try await self.backend.renameConversation(id, title, updated) }.value } catch { return "保存失败，请重试。" }
        chats[id]?.title = title
        chats[id]?.named = true
        chats[id]?.updated = updated
        if current.id == id {
            current.title = title
            current.named = true
            current.updated = updated
        }
        return nil
    }
    func delete(_ id: String) {
        Task {
            do { try await work.add { try await self.backend.deleteConversation(id) }.value } catch { return say(tr("删除失败，请重试。")) }
            if current.id == id {
                current.isGone = true
                onLeave()
                visit += 1
                current = Chat(project: current.projectID)
                onEnter()
            }
            chats[id] = nil
        }
    }
    func move(_ id: String, to target: String, undoing: Bool = false) {
        guard let chat = chats[id], let from = owner(of: chat), let to = project(target), from.id != target else { return }
        Task {
            do { try await work.add { try await self.backend.moveConversation(id, to: target) }.value } catch { return say(error) }
            chats[id]?.project_id = target
            if current.id == id { current.projectID = target }
            setFolded(target, false)
            if undoing { return }
            say(to.is_default ? tr("已移出「{name}」", ["name": name(of: from)]) : tr("已移到「{name}」", ["name": to.name])) {
                self.move(id, to: from.id, undoing: true)
            }
        }
    }

    // MARK: Projects

    func setFolded(_ id: String, _ fold: Bool) {
        if fold { folded.insert(id) } else { folded.remove(id) }
        Store.set("foldedProjects", folded.filter { project($0) != nil }.sorted())
    }
    private func taken(_ text: String, except id: String? = nil) -> Bool {
        projects.contains { $0.id != id && ($0.name == text || name(of: $0) == text) }
    }
    /// `chat`, if given, moves into the new project. Returns an error text, or nil.
    func createProject(_ name: String, moving chat: String? = nil) async -> String? {
        if taken(name) { return "已有同名项目。" }
        do {
            let id = try await work.add { try await self.backend.createProject(name) }.value
            try await work.add { try await self.refresh() }.value
            if let chat { move(chat, to: id) }
            return nil
        } catch { return error.localizedDescription }
    }
    func renameProject(_ id: String, to name: String) async -> String? {
        if taken(name, except: id) { return "已有同名项目。" }
        do {
            try await work.add { try await self.backend.renameProject(id, name) }.value
            try await work.add { try await self.refresh() }.value
            return nil
        } catch { return error.localizedDescription }
    }
    func archive(_ project: Project, _ archived: Bool, then done: @escaping () -> Void = {}) {
        Task {
            // An unsaved chat cannot start in an archived project.
            if archived, current.projectID == project.id, chats[current.id] == nil { current.projectID = nil }
            do {
                try await work.add { try await self.backend.archiveProject(project.id, archived) }.value
                try await work.add { try await self.refresh() }.value
            } catch { return say(error) }
            if archived {
                say(tr("「{name}」已归档，里面的对话还在", ["name": project.name])) { self.archive(project, false) }
            } else { say(tr("「{name}」已恢复", ["name": project.name])) }
            done()
        }
    }
}

extension Task where Failure == Error, Success: Sendable {
    /// Shows a failure as a toast.
    @MainActor func report(to library: Library, then done: @escaping @MainActor () -> Void = {}) {
        Task<Void, Never> { @MainActor in
            do { _ = try await value } catch { library.say(error) }
            done()
        }
    }
}
