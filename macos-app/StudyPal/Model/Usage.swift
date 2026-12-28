import Foundation

struct Money: Codable, Equatable {
    var amount: Double
    var currency: String
    /// The backend estimates the cost. An amount too small to show is never rounded to zero.
    func text(about: Bool = false) -> String {
        let (sign, digits) = currency == "USD" ? ("$", 3) : ("¥", 2)
        let least = pow(10, -Double(digits))
        func shown(_ n: Double) -> String { sign + String(format: "%.\(digits)f", n) }
        if amount > 0, amount < least { return tr("不到 {cost}", ["cost": shown(least)]) }
        return about ? tr("约 {cost}", ["cost": shown(amount)]) : shown(amount)
    }
}
struct Tokens: Equatable {
    var input = 0.0, cached = 0.0, output = 0.0, reasoning = 0.0
    var cost: Money?
    init?(_ json: JSON) {
        guard let input = json["input"].double else { return nil }
        self.input = input
        cached = json["cache_hit"].double ?? 0
        output = json["output"].double ?? 0
        reasoning = json["reasoning"].double ?? 0
        cost = try? json["cost"].decoded(Money.self)
    }
    static func sum(_ a: Tokens?, _ b: Tokens?) -> Tokens? {
        guard var total = a, let b else { return a ?? b }
        total.input += b.input
        total.cached += b.cached
        total.output += b.output
        total.reasoning += b.reasoning
        // A total is shown only if every part of it has a price, in the same currency.
        if let one = total.cost, let other = b.cost, one.currency == other.currency { total.cost?.amount += other.amount } else { total.cost = nil }
        return total
    }
    /// 71,200 tokens read as 7.1 万 in Chinese and 71.2K in English.
    static func count(_ n: Double) -> String {
        if Language.isEnglish {
            return n >= 1e6 ? oneDecimal(n / 1e6) + "M" : n >= 1e5 ? "\(Int((n / 1000).rounded()))K" : n >= 1000 ? oneDecimal(n / 1000) + "K" : String(Int(n))
        }
        return n >= 1e4 ? oneDecimal(n / 1e4) + " 万" : Int(n).formatted(.number.locale(Locale(identifier: "en_US")))
    }
    var brief: String { [Self.count(input + output), cost?.text()].compactMap { $0 }.joined(separator: " · ") }
}
struct ContextUse: Equatable {
    var used: Double, limit: Double, window: Double, compactAt: Double
    var parts: [String: Double]
    init?(_ json: JSON) {
        guard let used = json["used"].double, let limit = json["limit"].double, limit > 0 else { return nil }
        self.used = used
        self.limit = limit
        window = json["window"].double ?? 0
        compactAt = json["compact_at"].double ?? limit
        parts = Dictionary((json["parts"].array ?? []).map { ($0["key"].string ?? "", $0["tokens"].double ?? 0) }) { a, _ in a }
    }
    static let names = [("history", "之前的问答"), ("summary", "较早内容的摘要"), ("memory", "小派记住的事"), ("scene", "当前纸面"),
                        ("input", "这次的问题"), ("system", "辅导规则"), ("tools", "工具说明")]
    var high: Bool { used >= compactAt }
    func share(_ n: Double) -> String {
        let percent = n / limit * 100
        return percent > 0 && percent < 0.1 ? "<0.1%" : oneDecimal(percent) + "%"
    }
}
/// Older messages were summarized, or left out of one answer because the request was too long.
struct Compaction: Identifiable, Equatable {
    var record: JSON
    /// The turn it is shown after.
    var afterTurn: String?
    var id: String { record["id"].string ?? "" }
    var state: String { record["state"].string ?? "finished" }
    var omitted: Bool { record["kind"].string == "omitted" }
    mutating func update(_ row: JSON) { for (key, value) in row.object ?? [:] { record[key] = value } }

    var label: String {
        switch (omitted, state) {
        case (true, "started"): return tr("内容太长，正在略过较早的几轮")
        case (true, "failed"): return tr("内容太长，没能略过较早的几轮")
        case (true, _): return tr("这次回答略过了较早的几轮")
        case (_, "started"): return tr("正在自动整理上下文")
        case (_, "failed"): return tr("这次没有整理成功")
        default: return tr("已自动整理上下文")
        }
    }
    func rows(limit: Double) -> [(String, String)] {
        func percent(_ n: Double) -> String { oneDecimal(n / limit * 100) + "%" }
        let running = state == "started", failed = state == "failed"
        var rows: [(String, String)] = []
        if let turns = record["turns"].double, turns > 0 { rows.append((tr(omitted ? "略过了" : "整理了"), tr("较早的 {n} 轮", ["n": Int(turns)]))) }
        if let before = record["before"].double, before > 0 {
            let after = record["after"].double ?? 0
            rows.append((tr("占用"), percent(before) + (after > 0 && !running ? " → " + percent(after) : "")))
        }
        rows.append((tr("结果"), tr(running ? "还没有结果"
            : omitted ? failed ? "对话还在。可以开始新对话，或者减少附件。" : "只有这次回答没看它们，也没有写摘要。原文没有删，往上翻还能看到。"
            : failed ? "对话不受影响，之后会再试。" : "较早的内容变成了摘要。原文没有删，往上翻还能看到。")))
        if !running, let ms = record["ms"].double, ms >= 100 { rows.append((tr("用时"), secondsText(ms))) }
        return rows
    }
}

/// Tokens and cost of the open chat, and how full its context is.
@MainActor final class ChatUsage: ObservableObject {
    @Published private(set) var total: JSON = .null
    /// The running or last turn, by its id. The saved total does not include a running one.
    @Published private(set) var turn: (id: String, tokens: Tokens)?
    @Published private(set) var context: ContextUse?
    @Published private(set) var compactions: [Compaction] = []
    enum Panel { case usage, context }
    @Published var panel: Panel?
    /// A whole turn went by and the service never said what it used.
    @Published private(set) var unreported = false
    private var running = false, reported = false
    private var request = 0
    private let library: Library
    var isPending: () -> Bool = { false }

    init(_ library: Library) {
        self.library = library
        let backend = Backend.shared
        backend.listen(.backgroundUsage) { [unowned self] data in if data["conversation_id"].string == library.current.id { load(keep: true) } }
        backend.listen(.compaction) { [unowned self] in compacted($0) }
    }
    func load(keep: Bool = false) {
        if !keep {
            total = .null
            turn = nil
            context = nil
            compactions = []
            running = false
            reported = false
            unreported = false
        }
        request += 1
        let tag = request, chat = library.current.id, language = Language.current
        Task {
            let usage = library.work.add { try await Backend.shared.chatUsage(chat, language: language) }
            let fill = library.work.add { try await Backend.shared.chatContext(chat) }
            let rows = library.work.add { try await Backend.shared.compactions(chat) }
            let (total, context, compactions) = (try? await usage.value, try? await fill.value, try? await rows.value)
            guard tag == request, chat == library.current.id else { return }
            self.total = total ?? .null
            if !isPending() {
                running = self.total == .null && turn != nil // The saved total has the last turn in it.
                if let context = context.flatMap(ContextUse.init), context.used > 0 { self.context = context }
            }
            for row in compactions ?? [] {
                if let i = self.compactions.firstIndex(where: { $0.id == row["id"].string }) { self.compactions[i].afterTurn = row["after_turn"].string } else {
                    var row = row
                    if row["state"] == .null { row["state"] = "finished" }
                    self.compactions.append(Compaction(record: row, afterTurn: row["after_turn"].string))
                }
            }
        }
    }
    /// One request of the running turn.
    func add(_ data: JSON) {
        guard let tokens = Tokens(data) else { return }
        let id = data["turn_id"].string ?? ""
        turn = (id, turn?.id == id ? Tokens.sum(turn?.tokens, tokens) ?? tokens : tokens)
        running = true
        reported = true
    }
    func setContext(_ data: JSON) {
        if data["conversation_id"].string == library.current.id { context = ContextUse(data) }
    }
    /// The turn is in the database before the reply completes. A stopped one follows shortly.
    func finish(stopped: Bool = false) {
        let chat = library.current.id
        if !reported, !stopped {
            unreported = true
            turn = nil
        }
        reported = false
        Task {
            if stopped { try? await Task.sleep(nanoseconds: 1_500_000_000) }
            if chat == library.current.id, !isPending() { load(keep: true) }
        }
    }
    var saved: Tokens? { Tokens(total) }
    var background: Tokens? { Tokens(total["background"]) }
    /// A background receipt may refresh the total after this answer was stored but before its
    /// completion arrives. It is never counted twice.
    private var ahead: Bool { running && turn != nil && total["last_turn_id"].string != turn?.id }
    var answer: Tokens? { ahead ? Tokens.sum(Tokens(total["answer"]), turn?.tokens) : Tokens(total["answer"]) }
    var all: Tokens? { ahead ? Tokens.sum(answer, background) : saved }

    private func compacted(_ data: JSON) {
        guard data["conversation_id"].string == library.current.id else { return }
        if let i = compactions.firstIndex(where: { $0.id == data["id"].string }) { compactions[i].update(data) } else {
            // Summarizing before a question is sent belongs to the turn before it.
            let anchors = library.current.messages.compactMap(\.anchor), last = anchors.last
            let earlier = data["trigger"].string == "before_send" ? anchors.last { $0 != last } : nil
            compactions.append(Compaction(record: data, afterTurn: earlier ?? last))
        }
        if data["state"].string == "finished" { load(keep: true) }
    }
    /// The lines that belong after the last message of a turn.
    func rows(after message: ChatMessage, next: ChatMessage?) -> [Compaction] {
        guard !compactions.isEmpty, let anchor = message.anchor, next?.anchor != anchor else { return [] }
        return compactions.filter { $0.afterTurn == anchor }
    }
    var summarizing: Bool { compactions.contains { $0.state == "started" && !$0.omitted } }
}
