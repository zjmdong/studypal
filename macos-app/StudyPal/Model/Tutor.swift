import Foundation

/// Asks questions and follows the answer.
@MainActor final class Tutor: ObservableObject {
    @Published private(set) var status = ""
    /// True from sending a question until its answer is complete.
    @Published private(set) var pending = false
    @Published private(set) var reply: ChatMessage?
    @Published var draft = ""

    private let library: Library
    private let settings: AppSettings
    private let backend = Backend.shared
    private var serial = 0
    private var job = 0
    private var channel: UInt64?

    init(_ library: Library, _ settings: AppSettings) {
        self.library = library
        self.settings = settings
        library.onLeave = { [unowned self] in leave() }
    }
    var canSend: Bool { !pending && !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }

    func send() {
        let question = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard canSend else { return }
        cancel()
        serial += 1
        let id = serial, chat = library.current
        job = id
        draft = ""
        if !chat.named, !chat.hasQuestion { chat.title = String(question.prefix(24)) }
        let sent = ChatMessage(body: ["role": "user", "text": .string(question), "attachments": []])
        chat.messages.append(sent)
        pending = true
        library.save()
        status = "正在思考"
        let events = backend.openChannel { [weak self] packet in
            guard let self, self.job == id, case .json(let event) = packet else { return }
            self.receive(event["kind"].string ?? "", event["data"])
        }
        channel = events
        Task {
            await library.work.idle()
            guard job == id else { return }
            do {
                try await backend.ask([
                    "id": .int(Int64(id)), "question": .string(question), "attachments": [], "conversation_id": .string(chat.id),
                    "anchor": .string(sent.anchor ?? sent.id), "speak": false, "options": settings.preferences.options(),
                ], events: events)
            } catch {
                if job == id { finish(error.localizedDescription) }
            }
        }
    }
    private func receive(_ kind: String, _ data: JSON) {
        switch kind {
        case "stage": status = data["text"].string ?? ""
        case "answer":
            if reply == nil {
                let message = ChatMessage(body: ["role": "assistant", "text": "", "timing": [:]])
                library.current.messages.append(message)
                reply = message
            }
            reply?.text += data["text"].string ?? ""
            library.save()
        case "complete": finish("")
        default: break
        }
    }
    private func finish(_ message: String) {
        end()
        status = message
    }
    private func end() {
        job = 0
        if let channel { backend.closeChannel(channel) }
        channel = nil
        pending = false
        reply = nil
    }
    private func cancel() {
        if job != 0 { let id = job; Task { try? await backend.cancelAsk(id) } }
        end()
    }
    func stop() {
        guard pending else { return }
        cancel()
        library.save()
        status = "已停止回答"
    }
    private func leave() {
        cancel()
        status = ""
        draft = ""
    }
}
