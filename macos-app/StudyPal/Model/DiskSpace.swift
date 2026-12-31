import Foundation

func bytesText(_ n: Double) -> String {
    if n >= 1e9 { return oneDecimal(n / 1e9) + " GB" }
    return n >= 1e6 ? oneDecimal(n / 1e6) + " MB" : n > 0 ? "\(max(1, Int((n / 1000).rounded()))) KB" : "0 MB"
}

/// How much room attachments take, its limit, and cleaning up. Nothing is deleted until the
/// person has seen what would go and said yes.
@MainActor final class DiskSpace: ObservableObject {
    struct Stats: Codable, Equatable {
        var limit: Double, used: Double
        var by_kind: [String: Double]
        var state: String
    }
    struct Plan: Codable {
        struct Group: Codable { var reason: String, count: Int, bytes: Double }
        var token: String
        var groups: [Group]
        var bytes: Double
        var remaining: Double
        var enough: Bool
    }
    /// A list to agree to. `answer` is called once, with true to clean.
    struct Question: Identifiable {
        let id = UUID()
        let plan: Plan, smaller: Bool, needed: Bool, bigger: Bool
        let note: String
        let answer: (Bool) -> Void
    }
    /// Nil when the backend cannot measure storage.
    @Published private(set) var stats: Stats?
    @Published var question: Question?
    static let limits: [Double] = [2, 5, 10, 20, 50]
    private static let states = ["ok", "near", "full"]
    private let library: Library
    private var notice = "", told = "ok"
    private var asking = false
    var onCleaned: () -> Void = {}
    /// A reminder never interrupts a live session.
    var isBusy: () -> Bool = { false }

    init(_ library: Library) {
        self.library = library
        Backend.shared.listen(.storageState) { [unowned self] data in
            let state = data["state"].string ?? ""
            notice = state == told ? "" : state
            Task { await load() }
        }
    }
    var full: Bool { stats?.state == "full" }
    var ratio: Double { stats.map { $0.used / $0.limit } ?? 0 }

    func load() async {
        let first = stats == nil
        stats = try? await Backend.shared.storageStats().decoded(Stats.self)
        guard let stats else { return }
        // The event of startup may come before anyone listens.
        if first, notice.isEmpty { notice = stats.state }
        if let now = Self.states.firstIndex(of: stats.state), let before = Self.states.firstIndex(of: told), now < before { told = stats.state }
        tell()
    }
    func tell() {
        guard !notice.isEmpty, !isBusy(), let stats else { return }
        let news = notice
        notice = ""
        guard news != "ok", news != told else { return }
        told = stats.state
        if full { askToClean() } else if stats.state == "near" {
            library.say(tr("存储空间用了 {n}%", ["n": Int((ratio * 100).rounded())]), label: "去清理") { self.library.board = .files }
        }
    }
    /// Is there room for new attachments? If not, offers to clean up.
    func room(_ bytes: Int) async -> Bool {
        guard stats != nil else { return true }
        let answer = try? await Backend.shared.checkStorage(Int64(bytes))
        let fine = answer?["ok"].bool ?? !full
        if !fine {
            await load()
            askToClean(needed: true)
        }
        return fine
    }
    /// A message was stored without its attachments, because there was no room for them.
    func refused() {
        Task {
            await load()
            library.say("空间不够，附件没有存下，文字已经保存。")
            if !isBusy() { askToClean(needed: true) }
        }
    }
    func askToClean(needed: Bool? = nil) {
        guard let limit = stats?.limit else { return }
        Task { await clean(limit: limit, needed: needed ?? full) }
    }
    /// False when the person chose not to clean up for a limit that is too small.
    func setLimit(_ limit: Double) async throws -> Bool {
        guard let stats, limit != stats.limit else { return true }
        if stats.used > limit, !(await clean(limit: limit, needed: full)) { return false }
        try await Backend.shared.setStorageLimit(Int64(limit))
        await load()
        return true
    }
    /// Shows what would go, for the current limit or a smaller one. True once cleaned.
    @discardableResult
    func clean(limit: Double, needed: Bool) async -> Bool {
        guard !asking, let stats else { return false }
        asking = true
        defer { asking = false }
        var note = ""
        do {
            while true {
                let plan: Plan = try await Backend.shared.storagePlan(limit: Int64(limit)).decoded()
                let smaller = limit != stats.limit
                let agreed = await withCheckedContinuation { reply in
                    question = Question(plan: plan, smaller: smaller, needed: needed,
                                        bigger: !smaller && needed && stats.limit < Self.limits.last! * 1e9, note: note) { reply.resume(returning: $0) }
                }
                question = nil
                guard agreed else { return false }
                do {
                    let done = try await Backend.shared.cleanStorage(plan.token)
                    library.say(tr("已清理 {size}", ["size": bytesText(done["bytes"].double ?? 0)]))
                    await load()
                    onCleaned()
                    return true
                } catch let error as BackendError {
                    // Nothing was deleted: show a new list and ask again.
                    switch error.code {
                    case "plan_expired": note = "清单已过期，请重新确认。"
                    case "clean_failed": note = "刚才没有清理成功，请重新确认。"
                    default: throw error
                    }
                }
            }
        } catch {
            library.say(error)
            return false
        }
    }
}
