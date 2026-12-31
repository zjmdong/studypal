import SwiftUI

/// Thinking and tool calls above a reply. Up to three are listed; more fold into one line, so a
/// long run of tool calls does not push the answer away.
struct StepsView: View {
    @ObservedObject var message: ChatMessage
    let current: Bool
    @EnvironmentObject private var follower: ScrollFollower
    @State private var openAll = false

    var body: some View {
        let steps = message.steps
        VStack(alignment: .leading, spacing: 4) {
            if steps.count <= 3 { list(steps) } else {
                let folded = current ? steps.dropLast(2) : steps[...]
                StepHead(open: openAll, thought: steps.contains(where: \.isThought), symbol: "slider.horizontal.3", label: summary(steps, folded.count)) {
                    if steps.contains(where: { $0.record["state"].string == "fail" }) {
                        Image(systemName: "xmark").foregroundStyle(.red).accessibilityLabel(tr("有工具没有成功"))
                    }
                } action: {
                    openAll.toggle()
                    if openAll, !current { follower.pause() }
                }
                if openAll { VStack(alignment: .leading, spacing: 4) { list(Array(folded)) }.padding(.leading, 18) }
                if current { list(steps.suffix(2)) }
            }
        }
        .task {
            // The title of a PDF step needs its file name, which is not saved with the message.
            if steps.contains(where: { $0.name == "read_pdf" && !$0.live }) { await message.loadSteps() }
        }
    }
    private func list(_ steps: [Step]) -> some View {
        ForEach(steps) { StepView(step: $0, message: message, current: current) }
    }
    private func summary(_ steps: [Step], _ folded: Int) -> String {
        if current { return tr("前面 {n} 步已完成", ["n": folded]) }
        let thought = steps.reduce(0) { $0 + ($1.isThought ? $1.ms : 0) }, tools = steps.filter { !$0.isThought }.count
        return [thought > 0 ? tr("已思考 {n} 秒", ["n": wholeSeconds(thought)]) : nil, tools > 0 ? tr("用了 {n} 次工具", ["n": tools]) : nil]
            .compactMap { $0 }.joined(separator: tr("，"))
    }
}

struct StepHead<Meta: View>: View {
    let open: Bool
    var thought = false
    /// The model is thinking right now.
    var running = false
    let symbol: String
    let label: String
    @ViewBuilder let meta: () -> Meta
    let action: () -> Void
    @State private var hovering = false
    var body: some View {
        Button(action: action) {
            HStack(spacing: 7) {
                Group { if thought { FlowDots(moving: running) } else { Image(systemName: symbol) } }.frame(width: 18)
                Text(label).lineLimit(1)
                meta().font(.system(size: 12))
                Image(systemName: "chevron.right").font(.system(size: 10, weight: .semibold)).rotationEffect(.degrees(open ? 90 : 0))
            }
            .font(.system(size: 14))
            .foregroundStyle(hovering || open ? .primary : .secondary)
            .padding(.vertical, 4)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .onHover { hovering = $0 }
        .accessibilityValue(tr(open ? "已展开" : "已收起"))
    }
}

/// Three dots that grow from left to right, and swell in turn while the model thinks.
struct FlowDots: View {
    let moving: Bool
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @EnvironmentObject private var settings: AppSettings
    private static let dots: [(x: Double, y: Double, radius: Double, rest: Double)] = [(3.6, 14, 2.1, 0.4), (10.8, 12.3, 2.8, 0.65), (19.6, 11, 3.6, 0.85)]
    var body: some View {
        let still = !moving || reduceMotion || settings.preferences.motion == "reduce"
        TimelineView(.animation(minimumInterval: 1 / 30, paused: still)) { time in
            Canvas { page, size in
                page.scaleBy(x: size.width / 24, y: size.height / 24)
                for (i, dot) in Self.dots.enumerated() {
                    let turn = time.date.timeIntervalSinceReferenceDate / 1.5 - Double(i) * 0.2 / 1.5
                    let swell = still ? 0 : (1 - cos(2 * .pi * turn)) / 2
                    let radius = dot.radius * (still ? 1 : 0.8 + 0.35 * swell), y = dot.y + (still ? 0 : 2.5 - 5 * swell)
                    page.opacity = still ? dot.rest : 0.35 + 0.65 * swell
                    page.fill(Path(ellipseIn: CGRect(x: dot.x - radius, y: y - radius, width: 2 * radius, height: 2 * radius)), with: .foreground)
                }
            }
        }
        .frame(width: 18, height: 18)
        .accessibilityHidden(true)
    }
}

private struct StepView: View {
    @ObservedObject var step: Step
    let message: ChatMessage
    let current: Bool
    @EnvironmentObject private var follower: ScrollFollower
    private static let symbols = ["read_pdf": "doc", "read_turns": "bubble.left", "read_aloud": "speaker.wave.2", "search_memory": "bookmark",
                                  "remember": "bookmark", "forget": "bookmark"]

    var body: some View {
        let state = step.state(current: current)
        VStack(alignment: .leading, spacing: 2) {
            StepHead(open: step.isOpen, thought: step.isThought, running: step.isThought && state == .run, symbol: Self.symbols[step.name] ?? "slider.horizontal.3", label: step.label(current: current)) {
                if step.isThought {
                    if state == .run {
                        TimelineView(.periodic(from: step.began, by: 1)) { time in
                            Text(tr("{n} 秒", ["n": wholeSeconds(time.date.timeIntervalSince(step.began) * 1000)])).monospacedDigit()
                        }
                    }
                } else { mark(state) }
            } action: { toggle() }
            if step.isOpen {
                Group { if step.isThought { thought(state) } else { details(state) } }
                    .padding(.leading, 12)
                    .overlay(alignment: .leading) { Capsule().fill(Color(nsColor: .studyDivider)).frame(width: 2) }
                    .padding(.leading, 8).padding(.vertical, 4)
            }
        }
    }
    private func toggle() {
        step.isOpen.toggle()
        step.failed = false
        guard step.isOpen else { return }
        if !current { follower.pause() }
        if !step.loaded, !step.live { Task { await message.loadSteps() } }
    }
    @ViewBuilder private func mark(_ state: Step.State) -> some View {
        switch state {
        case .run: ProgressView().controlSize(.mini).accessibilityLabel(tr("进行中"))
        case .done: Image(systemName: "checkmark").accessibilityLabel(tr("已完成"))
        case .fail: Image(systemName: "xmark").foregroundStyle(.red).accessibilityLabel(tr("没有成功"))
        case .stop: Image(systemName: "minus").accessibilityLabel(tr("已停止"))
        }
    }
    @ViewBuilder private func thought(_ state: Step.State) -> some View {
        let text = step.text.trimmingCharacters(in: .whitespacesAndNewlines)
        if text.isEmpty {
            if state != .run {
                Text(tr(step.live || step.loaded ? "这段思考没有保存下来。" : step.failed ? "暂时读不到。收起后再点开，会重新读取。" : "正在读取…"))
                    .font(.system(size: 14)).foregroundStyle(.secondary)
            }
        } else { ThoughtText(text: text, running: state == .run) }
    }
    private func details(_ state: Step.State) -> some View {
        var rows: [(String, String)] = []
        if step.name == "read_pdf", let file = step.file { rows.append((tr("文件"), file)) }
        if let pages = step.pages { rows.append((tr("页码"), pages)) }
        if let query = step.query { rows.append((tr("找什么"), query)) }
        rows.append(state == .fail ? (tr("原因"), step.reason) : (tr("结果"), tr(state == .run ? "还没有结果" : state == .stop ? "已停止" : "已完成")))
        if state == .done || state == .fail { rows.append((tr("用时"), secondsText(step.ms))) }
        return FactRows(rows: rows)
    }
}

struct FactRows: View {
    let rows: [(String, String)]
    var body: some View {
        Grid(alignment: .leadingFirstTextBaseline, horizontalSpacing: 14, verticalSpacing: 4) {
            ForEach(rows.indices, id: \.self) { i in
                GridRow {
                    Text(rows[i].0).foregroundStyle(.secondary)
                    Text(rows[i].1).textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
                }
            }
        }
        .font(.system(size: 14))
    }
}

/// While thinking, the last line stays in view until the student scrolls up.
private struct ThoughtText: View {
    let text: String
    let running: Bool
    @StateObject private var follower = ScrollFollower()
    @State private var height: CGFloat = 40
    var body: some View {
        ScrollView {
            RichTextView(text: text, size: 14, secondary: true)
                .background(GeometryReader { box in Color.clear.preference(key: HeightKey.self, value: box.size.height) })
                .background { if running { FollowerProbe(follower: follower) } }
        }
        .onPreferenceChange(HeightKey.self) { height = $0 }
        .frame(height: min(260, height))
    }
    private struct HeightKey: PreferenceKey {
        static var defaultValue: CGFloat = 0
        static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) { value = max(value, nextValue()) }
    }
}

/// One line across the chat: older messages were summarized, or left out of one answer.
struct CompactionRow: View {
    let compaction: Compaction
    @EnvironmentObject private var usage: ChatUsage
    @EnvironmentObject private var follower: ScrollFollower
    @State private var open = false
    var body: some View {
        VStack(spacing: 8) {
            HStack(spacing: 12) {
                line
                StepHead(open: open, symbol: "book", label: compaction.label) {
                    if compaction.state == "started" { ProgressView().controlSize(.mini) }
                } action: {
                    open.toggle()
                    if open { follower.pause() }
                }
                .fixedSize()
                line
            }
            if open { FactRows(rows: compaction.rows(limit: usage.context?.limit ?? 256_000)).frame(maxWidth: 460) }
        }
    }
    private var line: some View { Rectangle().fill(Color(nsColor: .studyDivider)).frame(height: 1) }
}
