import Foundation

/// Recording a wake word five times. The backend listens, checks each try and says what comes next.
@MainActor final class WakeTraining: ObservableObject {
    struct Setup {
        var zh: String, en: String, custom: String, microphone: String
        var profiles: [JSON]
        /// What StudyPal listens for. A word of one's own replaces the two standard ones.
        var words: [String] { WakeTraining.words(zh: zh, en: en, custom: custom) }
    }
    nonisolated static func words(zh: String, en: String, custom: String) -> [String] { custom.isEmpty ? [zh, en].filter { !$0.isEmpty } : [custom] }
    static let guides = ["请说出这个词", "低头看着桌面，再说一次", "这次轻声一点", "说完唤醒词，接着问一个简短的问题", "最后一次，像平时一样说"]

    let words: [String]
    @Published private(set) var phrase: String
    @Published private(set) var step = 1
    @Published private(set) var guide = ""
    @Published private(set) var finished = false
    /// The new profile, and then once more when the view may close.
    var onTrained: (JSON) -> Void = { _ in }
    var onClose: () -> Void = {}

    private let setup: Setup
    private var revision = 0, job: Int?
    /// Numbers and the running worker are shared: the microphone is let go before it is opened again.
    private static var serial = 0
    private static var worker: Task<Void, Never>?

    init(_ setup: Setup) {
        self.setup = setup
        words = setup.words
        let wanted = setup.custom.isEmpty ? (Language.isEnglish ? setup.en : setup.zh) : setup.custom
        phrase = words.first { $0.lowercased() == wanted.lowercased() } ?? words.first ?? ""
    }

    private func show(_ step: Int, _ phase: String, _ message: String = "") {
        self.step = min(5, max(1, step))
        guide = !message.isEmpty ? uiError(message)
            : tr(["prepare": "正在准备麦克风…", "check": "正在确认…", "done": "录入完成"][phase] ?? Self.guides[self.step - 1])
    }
    func start(_ word: String? = nil) {
        guard !finished else { return }
        if let word { phrase = word }
        revision += 1
        let mine = revision, phrase = phrase, previous = Self.worker
        cancelWorker()
        show(1, "prepare")
        Self.worker = Task {
            await previous?.value
            guard mine == revision else { return }
            Self.serial += 1
            let id = Self.serial
            job = id
            let events = Backend.shared.openChannel { [self] packet in
                guard case .json(let event) = packet else { return }
                guard revision == mine else {
                    // Cancelled before the backend knew about it.
                    if event["phase"].string == "prepare" { Task { try? await Backend.shared.cancelWakeTraining(id) } }
                    return
                }
                show(Int(event["step"].double ?? 1), event["phase"].string ?? "", event["message"].string ?? "")
            }
            defer {
                Backend.shared.closeChannel(events)
                job = nil
            }
            do {
                let profile = try await Backend.shared.trainWakeWord(id, [
                    "zh": .string(setup.zh), "en": .string(setup.en), "custom": .string(setup.custom), "phrase": .string(phrase),
                    "microphone": .string(setup.microphone), "profiles": .array(setup.profiles),
                ], events: events)
                guard mine == revision else { return }
                finished = true
                show(5, "done")
                onTrained(profile)
                try? await Task.sleep(nanoseconds: 900_000_000)
                if mine == revision { onClose() }
            } catch {
                if mine == revision { show(1, "error", error.localizedDescription) }
            }
        }
    }
    /// The microphone is free again.
    static func idle() async { await worker?.value }
    func stop() {
        revision += 1
        cancelWorker()
    }
    private func cancelWorker() {
        guard let job else { return }
        Task { try? await Backend.shared.cancelWakeTraining(job) }
    }
}
