import Foundation

/// Thinking or one tool call, shown above a reply. States, times and page numbers are saved with
/// the message; thinking text and file names are only here, and a reopened chat asks for them.
@MainActor final class Step: ObservableObject, Identifiable {
    enum State: String { case run, done, fail, stop }
    nonisolated let id = UUID()
    /// What is saved. Fields this version does not know stay in it.
    @Published private(set) var record: JSON
    @Published var isOpen = false
    @Published private(set) var text = ""
    @Published var file: String?
    @Published var query: String?
    @Published var loaded = false
    @Published var failed = false
    /// True for a step of the running turn, whose text arrived here.
    let live: Bool
    var call: String?
    let began = Date()
    private var buffer = ""
    private var painting = false

    init(_ record: JSON, live: Bool = false) {
        self.record = record
        self.live = live
    }
    var isThought: Bool { record["type"].string != "tool" }
    var name: String { record["name"].string ?? "" }
    var pages: String? { record["args"]["pages"].string }
    var ms: Double { record["ms"].double ?? 0 }
    var size: Int { Int(record["size"].double ?? 0) }
    /// A saved step can still say "run" if the app closed midway. Only the current reply runs.
    func state(current: Bool) -> State {
        let state = State(rawValue: record["state"].string ?? "") ?? .done
        return state == .run && !current ? .stop : state
    }
    /// Thinking arrives a few letters at a time. The view follows several times a second.
    func append(_ delta: String) {
        buffer += delta
        guard !painting else { return }
        painting = true
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.08) { [weak self] in
            guard let self else { return }
            painting = false
            text = buffer
        }
    }
    func fill(_ text: String) {
        buffer = text
        self.text = text
    }
    func end(_ state: State, ms: Double? = nil, error: JSON = .null) {
        var next = record
        next["ms"] = .int(Int64((ms ?? Date().timeIntervalSince(began) * 1000).rounded()))
        next["state"] = .string(state.rawValue)
        if isThought { next["size"] = .int(Int64(buffer.utf16.count)) }
        if error != .null { next["error"] = ["code": error["code"], "params": error["params"]] }
        record = next
    }

    static let titles = ["read_turns": "翻看之前的对话", "read_aloud": "朗读课文", "search_memory": "查找记忆",
                         "remember": "记下一件事", "forget": "忘掉一件事"]
    /// The backend sends a code and, for its own records, a Chinese sentence. Only these show.
    static let reasons = [
        "page_out_of_range": "这份 PDF 只有 {total} 页，没有第 {page} 页。", "too_many_pages": "一次最多读 {max} 页。",
        "bad_pages": "页码写得不对。", "file_missing": "附件已删除或找不到。", "timeout": "用时太久，已经停下。",
        "cancelled": "已停止。", "denied": "这一轮不能用这个工具。", "failed": "没能完成，可以再问一次。",
    ]
    func label(current: Bool) -> String {
        guard isThought else {
            guard name == "read_pdf" else { return tr(Self.titles[name] ?? "使用工具") }
            let file = file ?? "PDF"
            return pages.map { tr("读取 {file} 第 {pages} 页", ["file": file, "pages": $0]) } ?? tr("读取 {file}", ["file": file])
        }
        switch state(current: current) {
        case .run: return tr("正在思考")
        case .stop: return ms > 0 ? tr("思考了 {n} 秒，已停止", ["n": wholeSeconds(ms)]) : tr("思考已停止")
        default: return tr("已思考 {n} 秒", ["n": wholeSeconds(ms)])
        }
    }
    var reason: String {
        let error = record["error"]
        let values = (error["params"].object ?? [:]).compactMapValues { $0.string ?? $0.double.map { String(Int($0)) } }
        return tr(Self.reasons[error["code"].string ?? ""] ?? Self.reasons["failed"]!, values)
    }
}

func wholeSeconds(_ ms: Double) -> Int { max(1, Int((ms / 1000).rounded())) }
func secondsText(_ ms: Double) -> String {
    let s = ms / 1000
    return tr("{n} 秒", ["n": s < 1 ? String(format: "%.1f", s) : s < 10 ? oneDecimal(s) : String(Int(s.rounded()))])
}
func oneDecimal(_ n: Double) -> String {
    let text = String(format: "%.1f", n)
    return text.hasSuffix(".0") ? String(text.dropLast(2)) : text
}

extension ChatMessage {
    func storeSteps() { body["steps"] = .array(steps.map(\.record)) }
    /// The turn ended. Whatever still runs was cut off, unless the answer already started.
    func settleSteps(_ state: Step.State = .stop) {
        let open = steps.filter { $0.record["state"].string == "run" }
        guard !open.isEmpty else { return }
        for step in open { step.end(state) }
        storeSteps()
    }
    /// Reads the thinking text and file names of a reopened reply. If the database has the thinking
    /// of a turn only in one piece, the saved length of each part cuts it up again. When reading
    /// fails, the next time a step is opened tries again.
    func loadSteps() async {
        guard let anchor, !loadingSteps, steps.contains(where: { !$0.live && !$0.loaded }) else { return }
        loadingSteps = true
        defer { loadingSteps = false }
        do {
            let rows = try await Backend.shared.turnSteps(anchor)
            if rows.count == steps.count {
                for (step, row) in zip(steps, rows) where !step.live {
                    step.fill(row["text"].string ?? "")
                    step.file = row["file"].string
                    step.query = row["args"]["query"].string
                }
            } else {
                let thoughts = steps.filter(\.isThought)
                if !thoughts.isEmpty {
                    let text = try await Backend.shared.turnReasoning(anchor)["text"].string ?? ""
                    for (step, part) in zip(thoughts, Self.cut(text, thoughts.map(\.size))) where !step.live { step.fill(part) }
                }
            }
            for step in steps { step.loaded = true }
        } catch {
            for step in steps { step.failed = true }
        }
    }
    /// Lengths count UTF-16 units, as the web interface saved them. If they do not add up, every part gets the whole text.
    static func cut(_ text: String, _ sizes: [Int]) -> [String] {
        let whole = text as NSString
        guard sizes.reduce(0, +) == whole.length else { return sizes.map { _ in text } }
        var at = 0
        return sizes.map { size in
            defer { at += size }
            return whole.substring(with: NSRange(location: at, length: size))
        }
    }
}
