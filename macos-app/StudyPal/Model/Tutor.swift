import Foundation

/// Asks questions and follows the answer.
@MainActor final class Tutor: ObservableObject {
    @Published var status = ""
    /// True from sending a question until its answer is complete.
    @Published var pending = false
    /// The reply of the running turn, once it has a first step or a first sentence.
    @Published private(set) var reply: ChatMessage?
    /// True while an answer is read aloud.
    @Published private(set) var speaking = false

    let draft: Draft
    let models: ModelChoice
    let usage: ChatUsage
    let space: DiskSpace
    private let library: Library
    private let settings: AppSettings
    private let backend = Backend.shared
    let player = SpeechPlayer()
    private(set) lazy var study = Study(self, library, settings)
    private var serial = 0
    private var job = 0
    private var channel: UInt64?
    private var asked = Date(), endpoint = 0.0
    private var firstText: Double?
    private var firstAudio = true

    init(_ library: Library, _ settings: AppSettings) {
        self.library = library
        self.settings = settings
        space = DiskSpace(library)
        draft = Draft(library, space)
        models = ModelChoice(library, settings)
        usage = ChatUsage(library)
        draft.isPending = { [unowned self] in pending }
        usage.isPending = { [unowned self] in pending }
        player.onActivity = { [unowned self] in
            speaking = $0
            study.speaking($0)
        }
        library.onLeave = { [unowned self] in
            study.end()
            cancel()
            status = ""
            draft.clear()
        }
        library.onEnter = { [unowned self] in opened() }
        library.onStorageFull = { [unowned self] in space.refused() }
        space.isBusy = { [unowned self] in study.live }
        space.onCleaned = { [unowned self] in library.reload { self.reply } }
    }
    func opened() {
        models.load()
        usage.load()
    }

    func send() {
        let files = draft.files
        let question = draft.trimmed.isEmpty && !files.isEmpty ? tr("请看一下我上传的材料。") : draft.trimmed
        guard !question.isEmpty, !pending, draft.importing == 0 else { return }
        if let model = models.model, !model.image, files.contains(where: { !$0.images.isEmpty && $0.text.isEmpty }) {
            library.say("这个模型看不了图，请先换一个再发送图片。")
            models.panelOpen = true
            return
        }
        if study.live { return study.ask(question, files) }
        cancel()
        serial += 1
        let id = serial, chat = library.current
        job = id
        clock(after: 0)
        draft.clear()
        let sent = addQuestion(question, files)
        status = "正在思考"
        let events = backend.openChannel { [weak self] packet in
            guard let self, self.job == id, case .json(let event) = packet else { return }
            self.receive(event["kind"].string ?? "", event["data"])
        }
        channel = events
        Task {
            await models.settle()
            await library.work.idle()
            guard job == id else { return }
            // Files that did not fit into the storage are gone from the message by now.
            let kept = Set((sent.body["attachments"].array ?? []).compactMap { $0["id"].string })
            do {
                try await backend.ask([
                    "id": .int(Int64(id)), "question": .string(question), "conversation_id": .string(chat.id),
                    "attachments": .array(files.filter { kept.contains($0.id) }.map(Self.attachment)),
                    "anchor": .string(sent.anchor ?? sent.id), "speak": .bool(settings.preferences.speak), "options": settings.preferences.options(),
                ], events: events)
            } catch {
                if job == id { fail(error.localizedDescription) }
            }
        }
    }
    static func attachment(_ file: FileData) -> JSON {
        ["name": .string(file.name), "images": .array(file.images.map(JSON.string)), "text": .string(file.text)]
    }
    /// Adds a question to the open chat. A spoken one brings the name of its turn.
    @discardableResult
    func addQuestion(_ question: String, _ files: [FileData], anchor: String? = nil) -> ChatMessage {
        let chat = library.current
        if !chat.named, !chat.hasQuestion { chat.title = String(question.prefix(24)) }
        for file in files { library.files[file.id] = file }
        let message = ChatMessage(id: anchor ?? makeID(), anchor: anchor, body: ["role": "user", "text": .string(question), "attachments": .array(files.map {
            ["id": .string($0.id), "name": .string($0.name), "camera": .bool($0.camera ?? false)]
        })])
        pending = true
        chat.messages.append(message)
        library.save()
        return message
    }
    /// The question ended `ms` ago. Times of the reply count from there.
    func clock(after ms: Double) {
        endpoint = ms
        asked = Date(timeIntervalSinceNow: -ms / 1000)
    }
    /// Sends a worksheet that comes with the app.
    func start(_ example: StudyExample, practice: Bool = false) {
        guard !study.live, draft.isEmpty, draft.acceptsFiles, library.current.messages.isEmpty else { return }
        guard let picture = example.picture else { return library.say("示例题图未能打开，请再试一次。") }
        let chat = library.current.id
        Task {
            guard await draft.add([.init(picture, name: example.name)]), chat == library.current.id, !study.live, draft.trimmed.isEmpty else { return }
            if practice { Store.set("lastPractice", example.rawValue) }
            draft.text = example.question
            send()
        }
    }

    // MARK: The running turn

    /// Added with its first step or its first sentence.
    private func message() -> ChatMessage {
        if let reply { return reply }
        let message = ChatMessage(body: ["role": "assistant", "text": "", "timing": endpoint > 0 ? ["end": .int(Int64(endpoint.rounded()))] : [:]])
        pending = true
        reply = message
        library.current.messages.append(message)
        return message
    }
    private func setTiming(_ key: String, _ ms: Double) { reply?.body["timing"][key] = .int(Int64(ms.rounded())) }

    func receive(_ kind: String, _ data: JSON) {
        switch kind {
        case "stage": status = data["text"].string ?? ""
        case "usage": usage.add(data)
        case "context": usage.setContext(data)
        case "reasoning", "reasoning_done", "tool_started", "tool_finished": step(kind, data)
        case "answer":
            let message = message()
            message.settleSteps(.done)
            var body = message.body
            firstText = firstText ?? data["ms"].double ?? 0
            body["text"] = .string(message.text + (data["text"].string ?? ""))
            body["timing"]["caption"] = .int(Int64(firstText!.rounded()))
            message.body = body
            library.save()
        case "audio":
            guard study.isHeard else { return }
            let prefs = settings.preferences
            let delay = player.play(data["data"].string ?? "", emotion: prefs.emotion, rate: prefs.rate, volume: prefs.volume)
            guard firstAudio else { return }
            firstAudio = false
            status = "小派正在讲解"
            setTiming("voice", max(data["ms"].double ?? 0, Date().timeIntervalSince(asked) * 1000) + delay)
        case "complete":
            reply?.settleSteps()
            setTiming("total", Date().timeIntervalSince(asked) * 1000)
            if reply != nil { library.save() }
            end()
            usage.finish()
            player.finished { [weak self] in
                guard let self, !self.pending else { return }
                if self.study.live { self.study.answered() } else { self.status = "" }
            }
        default: break
        }
    }
    private func step(_ kind: String, _ data: JSON) {
        let last = reply?.steps.last
        let thinking = last?.isThought == true && last?.record["state"].string == "run" ? last : nil
        func add(_ step: Step) {
            let message = message()
            message.steps.append(step)
            message.storeSteps()
            library.save()
        }
        func changed() {
            reply?.storeSteps()
            library.save()
        }
        switch kind {
        case "reasoning":
            guard let delta = data["delta"].string, !delta.isEmpty else { return }
            if let thinking { return thinking.append(delta) }
            let step = Step(["type": "think", "state": "run"], live: true)
            add(step)
            step.append(delta)
        case "reasoning_done":
            guard let thinking else { return }
            thinking.end(.done, ms: data["ms"].double)
            thinking.isOpen = false
            changed()
        case "tool_started":
            thinking?.end(.done)
            var args = data["args"]
            if args == .null, let text = data["args_preview"].string { args = (try? JSONDecoder().decode(JSON.self, from: Data(text.utf8))) ?? .null }
            var record: JSON = ["type": "tool", "name": data["name"], "state": "run"]
            if let pages = args["pages"].string ?? args["pages"].double.map({ String(Int($0)) }), !pages.isEmpty { record["args"] = ["pages": .string(pages)] }
            let step = Step(record, live: true)
            step.call = data["call_id"].string
            step.file = data["file"].string
            step.query = args["query"].string
            status = "正在使用工具"
            add(step)
        default:
            guard let step = reply?.steps.first(where: { !$0.isThought && $0.call == data["call_id"].string && $0.record["state"].string == "run" }) else { return }
            let error = data["error"]
            step.end(data["ok"].bool == true ? .done : error["code"].string == "cancelled" ? .stop : .fail, ms: data["ms"].double, error: error)
            status = "正在思考"
            changed()
        }
    }
    func fail(_ message: String) {
        player.stop()
        if reply?.steps.isEmpty == false {
            reply?.settleSteps()
            library.save()
        }
        end()
        status = message
    }
    private func end() {
        job = 0
        if let channel { backend.closeChannel(channel) }
        channel = nil
        firstText = nil
        firstAudio = true
        endpoint = 0
        reply = nil
        pending = false
    }
    /// Drops the running turn. What it has said so far stays.
    func cancel() {
        if job != 0 { let id = job; Task { try? await backend.cancelAsk(id) } }
        player.stop()
        let cut = reply
        cut?.settleSteps()
        if cut != nil { library.save() }
        end()
    }
    /// Stops the answer, or reading it aloud.
    func stop() {
        guard pending || speaking else { return }
        if study.live { study.stopAnswer() }
        cancel()
        usage.finish(stopped: true)
        library.save()
        status = study.live ? "已停止回答，可以继续提问" : "已停止回答"
    }
}
