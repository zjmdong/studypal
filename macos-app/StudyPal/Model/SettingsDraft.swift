import Foundation

enum SettingsPage: String, CaseIterable, Identifiable {
    case general, chat, voice, api, storage, updates, about
    var id: String { rawValue }
    var title: String {
        tr([.general: "通用", .chat: "对话", .voice: "语音和音色", .api: "API 配置", .storage: "存储", .updates: "软件更新", .about: "关于"][self]!)
    }
    var symbol: String {
        [.general: "slider.horizontal.3", .chat: "bubble.left", .voice: "waveform", .api: "key", .storage: "externaldrive",
         .updates: "arrow.triangle.2.circlepath", .about: "info.circle"][self]!
    }
}

/// Where each service can come from, and what is filled in when it is chosen.
enum Providers {
    static let chat: [(id: String, name: String, url: String, model: String)] = [
        ("deepseek", "DeepSeek", Preferences.official + "/chat/completions", "deepseek-flash"),
        ("opencode", "OpenCode Go", "https://opencode.ai/inference/go", "deepseek-v4.1-flash"),
        ("compatible", "自定义（OpenAI 兼容）", "http://127.0.0.1:8000/v1", ""),
    ]
    struct Speech {
        var id: String, name: String
        var asr: (String, String), tts: (String, String)
        var voices: [(String, String)] = []
    }
    /// Mainland endpoints.
    static let speech: [Speech] = [
        Speech(id: "deepseek", name: "DeepSeek", asr: (Preferences.official + "/v1/tools/asr", ""), tts: (Preferences.official + "/v1/tools/tts", ""),
               voices: [("stella", "Stella · 海星（女声）"), ("tide", "Tide · 暗潮（男声）")]),
        Speech(id: "zhipu", name: "智谱", asr: ("https://open.bigmodel.cn/api/paas/v4", "glm-asr-2512"), tts: ("https://open.bigmodel.cn/api/paas/v4", "glm-tts"),
               voices: ["tongtong", "chuichui", "xiaochen", "jam", "kazi", "douji", "luodo"].map { ($0, $0) }),
        Speech(id: "siliconflow", name: "硅基流动", asr: ("https://api.siliconflow.cn/v1", "FunAudioLLM/SenseVoiceSmall"),
               tts: ("https://api.siliconflow.cn/v1", "FunAudioLLM/CosyVoice2-0.5B")),
        Speech(id: "bailian", name: "阿里云百炼", asr: ("https://dashscope.aliyuncs.com/compatible-mode/v1", "qwen3-asr-flash"),
               tts: ("https://dashscope.aliyuncs.com/api/v1", "qwen3-tts-flash"), voices: ["Cherry", "Ethan", "Serena"].map { ($0, $0) }),
        Speech(id: "doubao", name: "火山引擎 / 豆包", asr: ("https://openspeech.bytedance.com", "volc.bigasr.auc_turbo"),
               tts: ("https://voice.cn-beijing.volces.com", "doubao-seed-tts-3.0"), voices: [("multi_female_tuanzi_v3_uranus_bigtts", "multi_female_tuanzi_v3_uranus_bigtts")]),
        Speech(id: "compatible", name: "自定义（OpenAI 兼容）", asr: ("http://127.0.0.1:8000/v1", ""), tts: ("http://127.0.0.1:8000/v1", "")),
    ]
    /// The chat provider follows from the address, so it is not stored.
    static func chatProvider(_ address: String) -> String {
        if Preferences.isOfficial(address) { return "deepseek" }
        guard let url = URLComponents(string: address), let host = url.host else { return "compatible" }
        let known = url.scheme == "https" && host == "opencode.ai" && url.port == nil || ["127.0.0.1", "localhost", "[::1]", "::1"].contains(host)
        return known && url.path.range(of: "^/(inference|zen)/go(/|$)", options: .regularExpression) != nil ? "opencode" : "compatible"
    }
    static func voices(_ api: ServiceEndpoint) -> [(String, String)] {
        let model = "FunAudioLLM/CosyVoice2-0.5B"
        if api.provider == "siliconflow", api.model == model { return ["alex", "anna", "bella", "benjamin"].map { (model + ":" + $0, $0) } }
        return speech.first { $0.id == api.provider }?.voices ?? []
    }
}

/// The settings dialog. Every change is checked, saved and applied by itself. What cannot be
/// saved yet stays in its field, with a note; the setting keeps its last good value.
@MainActor final class SettingsDraft: ObservableObject {
    /// The page shown, or nil while the dialog is closed.
    @Published var page: SettingsPage? { didSet { if let oldValue, page != oldValue { save() } } }
    @Published var values: Preferences {
        didSet {
            guard page != nil, values != oldValue else { return }
            saveSoon(typing: Self.onlyTyped(oldValue, values))
            guard (values.configName, values.preferences) != (oldValue.configName, oldValue.preferences) || values.configs != oldValue.configs else { return }
            updatePrompt()
        }
    }
    @Published var service = Service.chat { didSet { if service != oldValue { showKey() } } }
    /// The key field. A saved key shows as dots until it is revealed.
    @Published private(set) var key = ""
    @Published private(set) var revealed = false
    /// Says that the settings are saved, for a moment, or what is wrong, until it is right.
    @Published private(set) var note = ""
    @Published private(set) var isProblem = false
    /// Everything in the dialog is stored.
    @Published private(set) var saved = false
    @Published private(set) var apiFeedback = ""
    @Published private(set) var voiceFeedback = ""
    @Published private(set) var saving = false
    @Published private(set) var goModels: [ChatModel] = []
    @Published private(set) var goNote = ""
    @Published var customVoice = false
    /// Names by "camera" and "microphone", kept for the next time the dialog opens.
    @Published private(set) var devices: [String: [String]] = [:]
    @Published private(set) var cameraModes: [CameraMode] = []
    /// What the model gets, in one piece.
    @Published private(set) var fullPrompt = ""
    @Published private(set) var limit = 0.0
    @Published private(set) var training: WakeTraining?
    @Published private(set) var trainingNote = ""
    @Published var choice: Choice?
    @Published private(set) var exporting = false

    /// Something to agree to before it happens. Without `cancel` it only tells.
    struct Choice: Identifiable {
        let id = UUID()
        var title: String, detail: String, ok: String
        var cancel: String?
        var danger = false
        var action: () -> Void = {}
    }
    struct CameraMode: Hashable {
        var size: String
        var rate: Double?
        static let usual = "1920x1080"
        var label: String {
            size.replacingOccurrences(of: "x", with: " × ") + (rate.map { " · \(Int($0.rounded())) fps" } ?? "")
                + (size == Self.usual ? tr("（默认）") : "")
        }
    }
    /// Keys typed since the dialog opened, and those of them that are stored.
    private var keys: [Service: String] = [:], storedKeys: [Service: String] = [:]
    private struct Job { var next: Preferences, keys: [Service: String], problem: String?, ended: Bool }
    private var queued: Job?, waiting: Task<Void, Never>?, fading: Task<Void, Never>?
    /// The wake word the person was already asked to train.
    private var askedWake = ""
    private var request = 0, keyRequest = 0, goRequest = 0, deviceRequest = 0, modeRequest = 0, promptRequest = 0
    private let settings: AppSettings, models: ModelChoice, space: DiskSpace
    private let player = SpeechPlayer()
    /// The settings before the save, and whether a key was typed.
    var onSaved: (Preferences, Bool) -> Void = { _, _ in }
    var onClosed: () -> Void = {}
    /// The dialog closed with something in it that cannot be saved.
    var onUnsaved: (String) -> Void = { _ in }
    /// Lets go of the devices for a training, and gives back the work that takes them again.
    var pauseStudy: () async throws -> () -> Void = { {} }
    private var resumeStudy: () -> Void = {}

    init(_ settings: AppSettings, _ models: ModelChoice, _ space: DiskSpace) {
        self.settings = settings
        self.models = models
        self.space = space
        values = settings.preferences
    }
    func open(_ target: SettingsPage = .general) {
        guard page == nil else { page = target; return }
        values = settings.preferences
        if values.nickname == "本地用户" { values.nickname = "" }
        keys = [:]
        storedKeys = [:]
        askedWake = values.customWake
        note = ""
        apiFeedback = ""
        voiceFeedback = ""
        customVoice = !values.voice.isEmpty && !Providers.voices(api(.tts)).contains { $0.0 == values.voice }
        service = .chat
        trainingNote = ""
        limit = space.stats?.limit ?? 0
        page = target
        showKey()
        loadDevices()
        loadCameraModes()
        updatePrompt()
        Task {
            await space.load()
            if limit == 0 { limit = space.stats?.limit ?? 0 }
        }
    }
    func close() {
        guard page != nil else { return }
        page = nil
        if isProblem, !note.isEmpty { onUnsaved(note) }
        choice = nil
        endTraining()
        request += 1
        keyRequest += 1
        goRequest += 1
        deviceRequest += 1
        modeRequest += 1
        promptRequest += 1
        keys = [:]
        storedKeys = [:]
        key = ""
        player.stop()
        onClosed()
    }

    // MARK: Devices

    private func loadDevices() {
        deviceRequest += 1
        let tag = deviceRequest
        Task {
            do {
                let found: [String: [String]] = try await Backend.shared.devices().decoded()
                if tag == deviceRequest { devices = found }
            } catch {
                if tag == deviceRequest { note = tr("未能更新设备列表，重新打开设置可重试。"); isProblem = false }
            }
        }
    }
    var resolution: String { values.resolutions[values.camera] ?? CameraMode.usual }
    func setResolution(_ size: String) { values.resolutions[values.camera] = size == CameraMode.usual ? nil : size }
    func setCamera(_ camera: String) {
        guard camera != values.camera else { return }
        values.camera = camera
        loadCameraModes()
    }
    private func loadCameraModes() {
        modeRequest += 1
        let tag = modeRequest
        cameraModes = []
        Task {
            let found = (try? await Backend.shared.cameraModes(values.camera))?.array ?? []
            guard tag == modeRequest, !found.isEmpty else { return }
            cameraModes = found.compactMap { mode in
                guard let row = mode.array, row.count >= 2, let width = row[0].double, let height = row[1].double else { return nil }
                return CameraMode(size: "\(Int(width))x\(Int(height))", rate: row.count > 2 ? row[2].double : nil)
            }
            if !cameraModes.contains(where: { $0.size == resolution }), let first = cameraModes.first { setResolution(first.size) }
        }
    }

    // MARK: Tutor profiles

    func shownName(_ profile: String) -> String { settings.builtin.contains { $0.name == profile } ? tr(profile) : profile }
    var prompt: String {
        get { values.configs.first { $0.name == values.configName }?.prompt ?? "" }
        set {
            guard let i = values.configs.firstIndex(where: { $0.name == values.configName }) else { return }
            values.configs[i].prompt = newValue
        }
    }
    /// What is wrong with the name, or nil once the profile is there.
    func addProfile(_ name: String) -> String? {
        let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        if name.isEmpty { return "请输入名称。" }
        if values.configs.contains(where: { $0.name == name }) { return "已有同名配置。" }
        values.configs.append(TutorProfile(name: name, prompt: settings.builtin.first?.prompt ?? ""))
        values.configName = name
        return nil
    }
    func deleteProfile() {
        let name = values.configName
        // At least one profile stays.
        guard values.configs.count > 1 else { return }
        choice = Choice(title: tr("删除「{name}」？", ["name": shownName(name)]), detail: tr("删除后无法恢复。"), ok: tr("删除"), cancel: tr("取消"), danger: true) { [self] in
            values.configs.removeAll { $0.name == name }
            values.configName = values.configs[0].name
        }
    }
    private func updatePrompt() {
        promptRequest += 1
        let tag = promptRequest, options = trimmed.options()
        Task {
            let text = (try? await Backend.shared.previewInstruction(options)) ?? tr("无法读取系统提示词")
            if tag == promptRequest { fullPrompt = text }
        }
    }

    // MARK: Wake words

    var wakeNote: String {
        if !trainingNote.isEmpty { return trainingNote }
        let phrases = trimmed.trainedWords
        return phrases.isEmpty ? "" : tr("已训练的唤醒词：{phrases}", ["phrases": phrases.joined(separator: Language.isEnglish ? ", " : "，")])
    }
    var isTrained: Bool { !trimmed.trainedWords.isEmpty }
    func setCustomWake(_ word: String) {
        guard word != values.customWake else { return }
        values.customWake = String(word.prefix(48))
        trainingNote = ""
    }
    func askToTrain() {
        guard !trimmed.wakeProfiles.isEmpty else { return train() }
        choice = Choice(title: tr("重新训练唤醒词？"), detail: tr("这会清除所有已训练的唤醒词数据，恢复默认状态，然后重新开始训练。"), ok: tr("重新训练"), cancel: tr("取消"), danger: true) { [self] in
            values.wakeProfiles = []
            trainingNote = tr("训练数据已清除。")
            train()
        }
    }
    func train() {
        guard training == nil else { return }
        request += 1
        player.stop()
        voiceFeedback = ""
        let now = trimmed
        let training = WakeTraining(.init(zh: now.zh, en: now.en, custom: now.customWake, microphone: now.microphone, profiles: values.wakeProfiles))
        training.onTrained = { [unowned self] profile in
            let phrase = profile["phrase"].string ?? ""
            values.wakeProfiles.removeAll { $0["phrase"].string?.lowercased() == phrase.lowercased() && $0["microphone"] == profile["microphone"] }
            values.wakeProfiles.append(profile)
            trainingNote = tr("「{phrase}」已训练。", ["phrase": phrase])
        }
        training.onClose = { [unowned self] in endTraining() }
        self.training = training
        Task {
            do {
                let resume = try await pauseStudy()
                guard self.training === training else { return resume() }
                resumeStudy = resume
                training.start()
            } catch {
                guard self.training === training else { return }
                endTraining()
                trainingNote = uiError(error)
            }
        }
    }
    func endTraining() {
        guard let training else { return }
        self.training = nil
        let resume = resumeStudy
        resumeStudy = {}
        training.stop()
        Task {
            await WakeTraining.idle()
            resume()
        }
    }

    // MARK: Diagnostics

    func exportDiagnostics() {
        guard !exporting else { return }
        exporting = true
        Task {
            defer { exporting = false }
            do {
                _ = try await Backend.shared.exportDiagnostics(settings.preferences.diagnostics)
                choice = Choice(title: tr("诊断日志已导出"), detail: tr("文件已保存到“下载”文件夹并为你选中。遇到问题时，可以把这个 zip 文件发给开发者帮助排查。"), ok: tr("知道了"))
            } catch {
                choice = Choice(title: tr("无法导出诊断日志"), detail: uiError(error), ok: tr("知道了"))
            }
        }
    }

    // MARK: Services

    func api(_ service: Service) -> ServiceEndpoint { values.apis[service.rawValue] ?? ServiceEndpoint(url: "", model: "") }
    var provider: String { service == .chat ? Providers.chatProvider(api(.chat).url) : api(service).provider ?? "compatible" }
    /// DeepSeek's own speech services have no model to name.
    var builtIn: Bool { service != .chat && api(service).provider == "deepseek" }

    func setProvider(_ id: String) {
        guard id != provider else { return }
        if service == .chat {
            guard let choice = Providers.chat.first(where: { $0.id == id }) else { return }
            values.apis[service.rawValue] = ServiceEndpoint(url: choice.url, model: choice.model)
        } else {
            guard let choice = Providers.speech.first(where: { $0.id == id }) else { return }
            let (url, model) = service == .asr ? choice.asr : choice.tts
            values.apis[service.rawValue] = ServiceEndpoint(url: url, model: model, provider: id)
            if service == .tts { setVoice("") }
        }
        keys[service] = nil
        storedKeys[service] = nil
        request += 1
        player.stop()
        showKey()
    }
    func setURL(_ url: String) {
        guard url != api(service).url else { return }
        let before = provider
        values.apis[service.rawValue]?.url = url
        if builtIn, !Preferences.isOfficial(url.trimmingCharacters(in: .whitespaces)) { values.apis[service.rawValue]?.provider = "compatible" }
        // A key belongs to its address.
        keys[service] = nil
        storedKeys[service] = nil
        showKey()
        if provider == "opencode", before != "opencode" { loadGoModels() }
    }
    func setModel(_ model: String) { values.apis[service.rawValue]?.model = model }
    func setKey(_ text: String) {
        guard text != key else { return }
        key = text
        keys[service] = text
        keyRequest += 1
        saveSoon(typing: true)
    }
    /// `reveal` reads the saved key itself; otherwise only dots come back.
    func showKey(reveal: Bool = false) {
        revealed = reveal
        apiFeedback = ""
        keyRequest += 1
        if let typed = keys[service] { key = typed } else {
            key = ""
            let tag = keyRequest, service = service, url = api(service).url
            Task {
                let found = (try? await Backend.shared.serviceKey(service.rawValue, url: url, reveal: reveal)) ?? ""
                if tag == keyRequest { key = found }
            }
        }
        if service == .chat, provider == "opencode", !reveal { loadGoModels() }
    }
    func loadGoModels(force: Bool = false) {
        goRequest += 1
        let tag = goRequest, url = api(.chat).url.trimmingCharacters(in: .whitespaces)
        if api(.chat).model.isEmpty { values.apis["chat"]?.model = "deepseek-v4.1-flash" }
        goNote = tr("正在获取模型列表…")
        Task {
            struct Row: Codable { var id: String, name: String, image: Bool }
            let found = try? await Backend.shared.openCodeModels(url: url, force: force)
            guard tag == goRequest else { return }
            let rows = (try? found?["models"].decoded([Row].self)) ?? []
            if !rows.isEmpty { goModels = rows.map { ChatModel(id: $0.id, name: $0.name, image: $0.image, thinking: [], always: false) } }
            let live = found?["live"].bool == true
            // A model left over from another provider is not in the list.
            if live, !rows.contains(where: { $0.id == api(.chat).model }) { values.apis["chat"]?.model = "deepseek-v4.1-flash" }
            goNote = live ? tr("已获取 {n} 个可用模型。", ["n": rows.count]) : tr("暂时获取不到最新列表，可以先用这里列出的模型。")
        }
    }
    static func problem(_ api: ServiceEndpoint, typedKey: Bool, required: Bool) -> String? {
        let address = api.url.trimmingCharacters(in: .whitespaces), model = api.model.trimmingCharacters(in: .whitespaces)
        if address.isEmpty, model.isEmpty, !typedKey, !required { return nil }
        let url = URLComponents(string: address), host = url?.host ?? ""
        let local = ["localhost", "127.0.0.1", "[::1]", "::1"].contains(host)
        guard let url, !host.isEmpty, url.scheme == "https" || local && url.scheme == "http",
              url.user == nil, url.password == nil, url.query == nil, url.fragment == nil else {
            return tr("请输入有效的 HTTPS Base URL。本机服务也可使用 HTTP。")
        }
        return model.isEmpty && api.provider != "deepseek" ? tr("请填写模型名称。") : nil
    }
    private var trimmed: Preferences { Self.trimmed(values) }
    private static func trimmed(_ values: Preferences) -> Preferences {
        var next = values
        for (name, api) in next.apis {
            next.apis[name]?.url = api.url.trimmingCharacters(in: .whitespacesAndNewlines)
            next.apis[name]?.model = api.provider == "deepseek" ? "" : api.model.trimmingCharacters(in: .whitespacesAndNewlines)
        }
        next.nickname = next.nickname.trimmingCharacters(in: .whitespacesAndNewlines)
        if next.nickname.isEmpty { next.nickname = "本地用户" }
        next.voice = next.voice.trimmingCharacters(in: .whitespacesAndNewlines)
        next.customWake = next.customWake.trimmingCharacters(in: .whitespacesAndNewlines)
        next.preferences = next.preferences.trimmingCharacters(in: .whitespacesAndNewlines)
        // Training for a word that is no longer used goes with it.
        let words = Set([next.zh, next.en, next.customWake].map { $0.lowercased() })
        next.wakeProfiles.removeAll { !words.contains($0["phrase"].string?.lowercased() ?? "") }
        return next
    }
    private var typedKeys: [Service: String] { keys.mapValues { $0.trimmingCharacters(in: .whitespacesAndNewlines) } }

    func test() {
        save()
        let service = service
        request += 1
        let tag = request
        if let problem = Self.problem(api(service), typedKey: keys[service]?.isEmpty == false, required: true) { apiFeedback = problem; return }
        apiFeedback = tr("正在连接…")
        Task {
            var answer = tr("服务已响应，连接成功。")
            do { try await Backend.shared.checkService(trimmed.options(keys: typedKeys), service.rawValue) } catch { answer = uiError(error) }
            if tag == request, service == self.service { apiFeedback = answer }
        }
    }

    // MARK: Voice

    func setVoice(_ voice: String) {
        customVoice = voice == "custom"
        values.voice = customVoice ? "" : voice
    }
    func preview() {
        save()
        request += 1
        let tag = request, prefs = trimmed
        player.stop()
        voiceFeedback = tr("正在合成试听…")
        Task {
            do {
                let speech = try await Backend.shared.previewVoice(prefs.options(keys: typedKeys), language: Language.current)
                guard tag == request else { return }
                voiceFeedback = tr("正在试听")
                player.play(speech, emotion: prefs.emotion, rate: prefs.rate, volume: prefs.volume)
                player.finished { self.voiceFeedback = tr("试听结束") }
            } catch {
                if tag == request { voiceFeedback = uiError(error) }
            }
        }
    }

    // MARK: Saving

    /// Whether the two differ only in what is typed or dragged, which arrives bit by bit.
    private static func onlyTyped(_ old: Preferences, _ new: Preferences) -> Bool {
        var old = old
        (old.nickname, old.preferences, old.customWake, old.voice, old.apis) = (new.nickname, new.preferences, new.customWake, new.voice, new.apis)
        (old.rate, old.volume) = (new.rate, new.volume)
        if old.configs.map(\.name) == new.configs.map(\.name) { old.configs = new.configs }
        return old == new
    }
    private func saveSoon(typing: Bool) {
        saved = false
        waiting?.cancel()
        waiting = Task {
            // Changes made together are saved together.
            try? await Task.sleep(nanoseconds: typing ? 900_000_000 : 1_000_000)
            if !Task.isCancelled { save(ended: !typing) }
        }
    }
    /// Saves now. `ended` is false while the person may still be typing.
    func save(ended: Bool = true) {
        waiting?.cancel()
        let old = settings.preferences
        var next = values, problem: String?
        for i in next.configs.indices where next.configs[i].prompt.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            next.configs[i].prompt = old.configs.first { $0.name == next.configs[i].name }?.prompt ?? settings.builtin.first?.prompt ?? ""
            problem = tr("请填写系统提示词。")
        }
        if customVoice, values.voice.trimmingCharacters(in: .whitespaces).isEmpty {
            next.voice = old.voice
            problem = problem ?? tr("请填写音色 ID。")
        }
        var typed = typedKeys.filter { $0.value != storedKeys[$0.key] }
        for service in Service.allCases {
            guard let wrong = Self.problem(api(service), typedKey: keys[service]?.isEmpty == false, required: false) else { continue }
            next.apis[service.rawValue] = old.apis[service.rawValue]
            // A voice belongs to its service.
            if service == .tts { next.voice = old.voice }
            typed[service] = nil
            problem = problem ?? wrong
        }
        next = Self.trimmed(next)
        if !saving, typed.isEmpty, next == old {
            saved = problem == nil
            if let problem { say(problem, wrong: true) } else {
                if isProblem { note = "" }
                if ended { offerTraining() }
            }
            return
        }
        // An earlier one that has not started yet is part of this one, except for its keys.
        queued = Job(next: next, keys: (queued?.keys ?? [:]).merging(typed) { $1 }, problem: problem, ended: ended)
        if let problem { say(problem, wrong: true) }
        guard !saving else { return }
        saving = true
        Task {
            while let job = queued {
                queued = nil
                await store(job)
            }
            saving = false
        }
    }
    private func store(_ job: Job) async {
        let before = settings.preferences
        var next = job.next, problem = job.problem
        if (next.zh, next.en, next.customWake) != (before.zh, before.en, before.customWake) {
            do { try await Backend.shared.validateWakeWords(zh: next.zh, en: next.en, custom: next.customWake) } catch {
                (next.zh, next.en, next.customWake, next.wakeProfiles) = (before.zh, before.en, before.customWake, before.wakeProfiles)
                problem = uiError(error)
            }
        }
        var newKeys = false
        for (service, key) in job.keys {
            do {
                try await Backend.shared.saveServiceKey(service.rawValue, url: next.apis[service.rawValue]?.url ?? "", key: key)
                if page != nil { storedKeys[service] = key }
                newKeys = true
            } catch { problem = uiError(error) }
        }
        if newKeys || next != before {
            settings.preferences = next
            onSaved(before, newKeys)
            if newKeys || next.apis != before.apis { models.load() }
        }
        guard page != nil else {
            // Closed while it was saving.
            if let problem, problem != job.problem { onUnsaved(problem) }
            return
        }
        guard queued == nil else { return }
        saved = problem == nil
        if let problem { return say(problem, wrong: true) }
        say(tr("设置已保存"), wrong: false)
        if job.ended { offerTraining() }
    }
    private func say(_ text: String, wrong: Bool) {
        note = text
        isProblem = wrong
        fading?.cancel()
        guard !wrong else { return }
        fading = Task {
            try? await Task.sleep(nanoseconds: 3_000_000_000)
            if !Task.isCancelled, !isProblem { note = "" }
        }
    }
    private func offerTraining() {
        let now = settings.preferences
        guard page != nil, training == nil, now.customWake != askedWake else { return }
        askedWake = now.customWake
        guard !now.customWake.isEmpty, now.trainedWords.isEmpty else { return }
        choice = Choice(title: tr("要训练新的唤醒词吗？"), detail: tr("训练「{phrase}」后，小派能更可靠地听出你的声音。", ["phrase": now.customWake]), ok: tr("去训练"), cancel: tr("稍后")) { [self] in
            page = .voice
            train()
        }
    }
    /// Smaller than what is used now asks what to delete first.
    func setLimit(_ value: Double) {
        guard value != limit else { return }
        limit = value
        Task {
            do {
                if try await space.setLimit(value) { say(tr("设置已保存"), wrong: false) } else { limit = space.stats?.limit ?? 0 }
            } catch {
                limit = space.stats?.limit ?? 0
                say(uiError(error), wrong: true)
            }
        }
    }
    /// Everything that was changed is stored.
    func idle() async { while saving { try? await Task.sleep(nanoseconds: 20_000_000) } }
}
