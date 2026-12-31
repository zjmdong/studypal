import Foundation

struct ChatModel: Codable, Identifiable, Hashable {
    var id: String
    var name: String
    var image: Bool
    /// The levels the student can choose from, "none" first. Empty when there is no choice.
    var thinking: [String]
    /// This model always thinks a little.
    var always: Bool

    var label: String {
        guard name.hasPrefix("deepseek-") else { return name }
        return (["DeepSeek"] + name.split(separator: "-").dropFirst().map { $0.prefix(1).uppercased() + $0.dropFirst() }).joined(separator: " ")
    }
}

/// Model and thinking level of the open chat.
@MainActor final class ModelChoice: ObservableObject {
    @Published private(set) var models: [ChatModel] = []
    @Published private(set) var saved: JSON = ["model": "", "effort": "none"]
    @Published var panelOpen = false
    /// The backend found that thinking slows a live session down, and wants it said.
    @Published private var slowed = false
    private let library: Library, settings: AppSettings
    private var request = 0

    init(_ library: Library, _ settings: AppSettings) {
        self.library = library
        self.settings = settings
        Backend.shared.listen(.thinkingWarning) { [unowned self] data in
            if library.live, data["conversation_id"].string == library.current.id, effort != "none" { slowed = true }
        }
    }
    var showsSlow: Bool { slowed && library.live && effort != "none" }
    func answerSlow(mute: Bool) {
        slowed = false
        if mute { Task { do { try await Backend.shared.muteThinkingWarning(true) } catch { library.say(error) } } }
    }
    /// A live session needs a model that can look at the page.
    func isBlind(_ model: ChatModel) -> Bool { library.live && !model.image }
    static let levels = ["none", "low", "high", "max"]
    static let names = ["low": "低", "high": "高", "max": "最高"]
    static let hints = ["none": "直接回答，最快", "low": "先想一小会儿再回答", "high": "想得更仔细，适合难题", "max": "想得最久，留给特别难的题"]

    var model: ChatModel? { models.first { $0.id == saved["model"].string } ?? models.first }
    var adjustable: Bool { model?.thinking.isEmpty == false }
    var effort: String {
        let level = saved["effort"].string ?? "none"
        return model?.thinking.contains(level) == true ? level : "none"
    }
    func levelName(_ level: String) -> String {
        level == "none" ? tr(model?.always == true ? "思考最少" : "思考关闭") : tr("思考强度 {level}", ["level": tr(Self.names[level] ?? level)])
    }
    func hint(_ level: String) -> String {
        if !adjustable { return tr("这个模型会按它自己的方式回答") }
        return tr(level == "none" && model?.always == true ? "这个模型总会先想一下，这里让它想得最少" : Self.hints[level] ?? "")
    }

    /// Reads the models of the configured service and this chat's choice.
    func load() {
        request += 1
        let tag = request, chat = library.current.id
        guard let api = settings.preferences.apis[Service.chat.rawValue] else { return }
        Task {
            let backend = Backend.shared
            do {
                async let list = backend.chatModels(url: api.url, model: api.model)
                let saved = try await library.work.add { try await backend.chatSettings(chat) }.value
                let models: [ChatModel] = try JSON.array(await list).decoded()
                guard tag == request, chat == library.current.id else { return }
                self.models = models
                self.saved = saved
            } catch {
                if tag == request { models = [] }
            }
        }
    }
    /// Queued with the other database work, so the next question already uses it.
    func save(model: String? = nil, effort: String? = nil) async {
        let previous = saved, chat = library.current.id
        if let model { saved["model"] = .string(model) }
        if let effort { saved["effort"] = .string(effort) }
        let next = saved
        guard next != previous else { return }
        do { try await library.work.add { try await Backend.shared.setChatSettings(chat, next) }.value } catch {
            guard chat == library.current.id else { return }
            saved = previous
            library.say(error)
        }
    }
    func choose(_ model: ChatModel) {
        // The configured model is saved as empty, so it follows later changes in Settings.
        let id = model.id == models.first?.id ? "" : model.id
        let keeps = model.thinking.contains(effort)
        Task { await save(model: id, effort: keeps ? nil : "none") }
    }
    /// The chat may name a model that the service configured now does not have.
    func settle() async {
        guard let id = saved["model"].string, !id.isEmpty, !models.isEmpty, !models.contains(where: { $0.id == id }) else { return }
        await save(model: "", effort: effort)
    }
}
