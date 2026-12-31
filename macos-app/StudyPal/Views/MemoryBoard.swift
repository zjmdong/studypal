import Charts
import SwiftUI

struct MemoryBoard: View {
    @ObservedObject private var memories = AppModel.shared.memories
    var body: some View {
        BoardFrame(title: "记忆", note: "小派从对话里记下的、关于你的事。以后讲题时会用到。") {
            Toggle(tr(memories.on ? "已开启" : "已关闭"), isOn: Binding { memories.on } set: { memories.setOn($0) })
                .toggleStyle(.switch).fixedSize().accessibilityLabel(tr("使用记忆"))
            menu
        } content: {
            if memories.loaded {
                let none = memories.notes.isEmpty
                if !memories.on {
                    Notice(text: none ? tr("记忆已关闭，小派不会记新的内容。") : tr("记忆已关闭。这 {n} 条都还在，但小派不会用它们，也不会记新的。", ["n": memories.notes.count])) {}
                }
                HStack(spacing: 16) {
                    GrowthCard(memories: memories)
                    EngineCard(memories: memories)
                }
                .frame(height: 230)
                if none {
                    EmptyBoard(symbol: "bookmark", title: "还没有记忆", note: "多聊几次，小派会记下你容易卡住的地方和喜欢的学习方式。你也可以直接告诉它：") {
                        Text(tr("记住，我喜欢先看图再看公式。")).padding(.horizontal, 16).padding(.vertical, 9)
                            .background(Color(nsColor: .studyBubble), in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                    }
                } else {
                    HStack(spacing: 12) {
                        SearchBox(label: "搜索记忆", text: $memories.query)
                        ProjectFilter(project: $memories.project)
                    }
                    list.opacity(memories.on ? 1 : 0.6)
                }
            } else { ProgressView().frame(maxWidth: .infinity).padding(.top, 80) }
        }
        .task { await memories.open() }
        .onDisappear { memories.editing = nil }
    }
    private var menu: some View {
        Menu {
            Button { memories.export("markdown") } label: { Label(tr("导出为 Markdown"), systemImage: "square.and.arrow.down") }
            Button { memories.export("json") } label: { Label(tr("导出为 JSON"), systemImage: "square.and.arrow.down") }
            Divider()
            Button(role: .destructive) { memories.clear() } label: { Label(tr("清空全部记忆…"), systemImage: "trash") }
        } label: { Image(systemName: "ellipsis") }
            .menuStyle(.button).menuIndicator(.hidden).glassButton().circular().controlSize(.large).fixedSize()
            .disabled(memories.notes.isEmpty)
            .help(tr("更多")).accessibilityLabel(tr("更多"))
    }
    @ViewBuilder private var list: some View {
        if memories.found.isEmpty {
            EmptyBoard(symbol: "magnifyingglass", title: "没有找到相关的记忆", note: "换个词试试，或者选「全部项目」。") {}
        } else {
            LazyVStack(alignment: .leading, spacing: 22) {
                ForEach(memories.groups) { group in
                    VStack(alignment: .leading, spacing: 8) {
                        HStack(alignment: .firstTextBaseline, spacing: 8) {
                            Text(tr(group.name)).font(.headline).accessibilityAddTraits(.isHeader)
                            if let note = group.note { Text(tr(note)).font(.callout).foregroundStyle(.secondary) }
                        }
                        VStack(spacing: 0) {
                            ForEach(group.items) { note in
                                if note.id != group.items.first?.id { Divider().padding(.leading, 16) }
                                if memories.editing == note.id { MemoryEditor(memories: memories, note: note) } else { MemoryRow(memories: memories, note: note) }
                            }
                        }
                        .background(Color(nsColor: .studySurface), in: RoundedRectangle(cornerRadius: 18, style: .continuous))
                    }
                }
            }
        }
    }
}

private struct MemoryRow: View {
    let memories: Memories
    let note: MemoryNote
    @EnvironmentObject private var library: Library
    @State private var sources: [Memories.Source]?
    @State private var hovering = false
    var body: some View {
        HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 5) {
                Text(note.text).textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
                HStack(spacing: 12) {
                    source
                    if let project = library.project(note.project) { Label(library.name(of: project), systemImage: "folder").labelStyle(.titleAndIcon) }
                    if note.pinned == true, let name = Memories.types.first(where: { $0.0 == note.type })?.1 { Text(tr(name)) }
                    Text(dayText(note.created_at))
                }
                .font(.callout).foregroundStyle(.secondary).lineLimit(1)
            }
            Spacer(minLength: 8)
            HStack(spacing: 2) {
                button(note.pinned == true ? "pin.fill" : "pin", note.pinned == true ? "取消置顶" : "置顶", lit: note.pinned == true) { memories.pin(note) }
                button("pencil", "修改") { memories.editing = note.id }.opacity(hovering ? 1 : 0.45)
                button("trash", "删除") { memories.remove(note) }.opacity(hovering ? 1 : 0.45)
            }
        }
        .padding(.horizontal, 16).padding(.vertical, 12)
        .contentShape(Rectangle())
        .onHover { hovering = $0 }
        .task(id: note.id) { sources = await memories.sources(note) }
    }
    @ViewBuilder private var source: some View {
        if let sources {
            if sources.isEmpty { Text(tr("来源对话已删除")) } else if sources.count == 1 {
                ChatLink(label: tr("来自「{name}」", ["name": library.title(sources[0].chat)]), help: library.title(sources[0].chat)) { memories.visit(sources[0]) }
            } else {
                Menu(tr("来自 {n} 个对话", ["n": sources.count])) {
                    ForEach(sources) { item in Button(library.title(item.chat) + " · " + dayText(item.chat.updated)) { memories.visit(item) } }
                }
                .menuStyle(.borderlessButton).tint(.brandBlue).fixedSize()
            }
        }
    }
    private func button(_ symbol: String, _ label: String, lit: Bool = false, _ action: @escaping () -> Void) -> some View {
        Button(action: action) { Image(systemName: symbol).frame(width: 28, height: 28).contentShape(Rectangle()) }
            .buttonStyle(.plain).foregroundStyle(lit ? Color.brandBlue : .secondary)
            .help(tr(label)).accessibilityLabel(tr(label))
    }
}

private struct MemoryEditor: View {
    @ObservedObject var memories: Memories
    let note: MemoryNote
    @State private var text = ""
    @FocusState private var focused: Bool
    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            TextField("", text: $text, axis: .vertical).textFieldStyle(.plain).lineLimit(2...6)
                .focused($focused)
                .padding(10)
                .background(Color(nsColor: .studyBackground), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                .onSubmit(save)
                .onExitCommand { memories.editing = nil }
                .onChange(of: text) { if $0.count > Memories.limit { text = String($0.prefix(Memories.limit)) } }
                .accessibilityLabel(tr("修改这条记忆"))
            HStack {
                Text(verbatim: "\(text.count) / \(Memories.limit)").font(.callout.monospacedDigit()).foregroundStyle(.secondary)
                Spacer()
                Button(tr("取消")) { memories.editing = nil }.glassButton()
                Button(tr("保存"), action: save).glassButton(prominent: true)
            }
        }
        .padding(14)
        .onAppear {
            text = note.text
            focused = true
        }
    }
    private func save() { Task { await memories.update(note, text) } }
}

private struct Card<Back: View>: ViewModifier {
    @ViewBuilder let back: () -> Back
    func body(content: Content) -> some View {
        content.padding(18).frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .background { back().clipShape(RoundedRectangle(cornerRadius: 24, style: .continuous)) }
            .background(Color(nsColor: .studySurface), in: RoundedRectangle(cornerRadius: 24, style: .continuous))
            .accessibilityElement(children: .contain)
    }
}

/// How many memories there are, and how they grew over 30 days.
private struct GrowthCard: View {
    @ObservedObject var memories: Memories
    @State private var hovered: Int?
    var body: some View {
        let series = memories.growth, last = Memories.days - 1, shown = min(last, max(0, hovered ?? last))
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text(tr("小派记住了")).font(.headline)
                Spacer()
                if memories.week > 0 { Text(tr("近 7 天 +{n}", ["n": memories.week])).font(.callout).foregroundStyle(Color.brandBlue) }
            }
            HStack(alignment: .firstTextBaseline, spacing: 6) {
                Text(memories.notes.count.formatted()).font(.system(size: 34, weight: .semibold)).monospacedDigit()
                Text(tr("条关于你的事"))
                Spacer()
                if let from = memories.stats?.conversations, from > 0 { Text(tr("来自 {n} 个对话", ["n": from])).font(.callout).foregroundStyle(.secondary) }
            }
            Chart {
                ForEach(Array(series.enumerated()), id: \.offset) { day, count in
                    AreaMark(x: .value("day", day), y: .value("count", count))
                        .foregroundStyle(LinearGradient(colors: [.brandBlue.opacity(0.28), .brandBlue.opacity(0.02)], startPoint: .top, endPoint: .bottom))
                    LineMark(x: .value("day", day), y: .value("count", count)).foregroundStyle(Color.brandBlue).lineStyle(StrokeStyle(lineWidth: 2, lineCap: .round))
                }
                if hovered != nil { RuleMark(x: .value("day", shown)).foregroundStyle(.quaternary) }
                PointMark(x: .value("day", shown), y: .value("count", series[shown])).foregroundStyle(Color.brandBlue).symbolSize(44)
            }
            .chartXAxis(.hidden).chartYAxis(.hidden).chartLegend(.hidden)
            .chartXScale(domain: 0...last)
            .chartYScale(domain: 0...Double(max(4, series.max() ?? 0)) * 1.12)
            .chartOverlay { _ in
                GeometryReader { box in
                    Color.clear.contentShape(Rectangle()).onContinuousHover { phase in
                        if case .active(let at) = phase { hovered = Int((at.x / box.size.width * Double(last)).rounded()) } else { hovered = nil }
                    }
                }
            }
            .accessibilityElement()
            .accessibilityLabel(tr("近 30 天，记忆从 {from} 条增加到 {to} 条", ["from": series[0], "to": series[last]]))
            HStack {
                Text(day(0))
                Spacer()
                if hovered != nil { Text(day(shown) + " · " + tr("{n} 条", ["n": series[shown]])).foregroundStyle(.primary) }
                Spacer()
                Text(tr("今天"))
            }
            .font(.callout).foregroundStyle(.secondary)
        }
        .modifier(Card {})
        .accessibilityLabel(tr("小派记住了"))
    }
    private func day(_ i: Int) -> String {
        dayText(Int64((Calendar.current.date(byAdding: .day, value: i - (Memories.days - 1), to: Date()) ?? Date()).timeIntervalSince1970 * 1000))
    }
}

private struct EngineCard: View {
    @ObservedObject var memories: Memories
    var body: some View {
        let stats = memories.stats
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text(tr("记忆库")).font(.headline)
                Spacer()
                if memories.on, let model = memories.model { progress(model) }
            }
            Spacer(minLength: 0)
            Grid(alignment: .leading, horizontalSpacing: 28, verticalSpacing: 10) {
                GridRow {
                    cell("向量条目", stats?.vectors.map { $0.formatted() })
                    cell("今日入库", stats?.today.map { ($0 > 0 ? "+" : "") + $0.formatted() }, lit: (stats?.today ?? 0) > 0)
                }
                GridRow {
                    cell("检索耗时", stats?.search_ms.map { tr("{n} 毫秒", ["n": max(1, Int($0.rounded()))]) })
                    cell("数据库", stats?.db_bytes.map(bytesText))
                }
            }
        }
        .modifier(Card { VectorCloud(points: memories.points, active: memories.on) })
        .accessibilityLabel(tr("记忆库"))
    }
    private func cell(_ name: String, _ value: String?, lit: Bool = false) -> some View {
        VStack(alignment: .leading, spacing: 1) {
            Text(tr(name)).font(.callout).foregroundStyle(.secondary)
            Text(value ?? "—").font(.title3.weight(.semibold)).monospacedDigit().foregroundStyle(lit ? Color(nsColor: .studyPoint) : .primary)
        }
        .accessibilityElement(children: .combine)
    }
    /// Nothing is shown once the model is there.
    @ViewBuilder private func progress(_ model: ModelProgress) -> some View {
        if model.state == "downloading" {
            Text(tr("正在准备 {n}%", ["n": model.total > 0 ? Int(Double(model.received) / Double(model.total) * 100) : 0])).font(.callout.monospacedDigit()).foregroundStyle(.secondary)
                .help(tr("正在下载记忆模型（{got} / {all}）。下好之前也能用，只是找得没那么准。", ["got": bytesText(Double(model.received)), "all": bytesText(Double(model.total))]))
        } else if model.state == "failed" {
            Button { memories.retryModel() } label: { Label(tr("没有下载成功，重试"), systemImage: "exclamationmark.triangle") }
                .buttonStyle(.plain).font(.callout).foregroundStyle(Color(nsColor: .studyPoint))
                .help(tr("记忆模型未能下载或校验，请检查网络和磁盘空间后重试。"))
        }
    }
}

/// The stored vectors in three dimensions, slowly turning. Every few seconds one lights up with
/// its neighbours. Without vectors, a still grey field.
struct VectorCloud: View {
    let points: [Memories.Point]
    let active: Bool
    @EnvironmentObject private var settings: AppSettings
    @Environment(\.accessibilityReduceMotion) private var calm
    private static let field: [Memories.Point] = {
        var seed = 11
        func random() -> Double {
            seed = seed * 16807 % 2_147_483_647
            return Double(seed) / 2_147_483_647 * 2 - 1
        }
        return (0..<90).map { _ in .init(x: random(), y: random(), z: random(), fresh: false) }
    }()
    var body: some View {
        let blank = points.isEmpty, still = blank || !active || calm || settings.preferences.motion == "reduce"
        TimelineView(.animation(minimumInterval: 1 / 30, paused: still)) { time in
            Canvas { page, size in
                Self.draw(blank ? Self.field : points, blank, still ? 6 : time.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy: 86_400), page, size)
            }
        }
        .opacity(active ? 1 : 0.4)
        .accessibilityHidden(true)
    }
    private static func draw(_ points: [Memories.Point], _ blank: Bool, _ s: Double, _ page: GraphicsContext, _ size: CGSize) {
        let turn = s * 0.22, tilt = 0.35 + sin(s * 0.17) * 0.3, zoom = 1 + sin(s * 0.31) * 0.3
        let radius = min(size.width * 0.42, size.height * 0.52) * zoom
        let (ct, st, cl, sl) = (cos(turn), sin(turn), cos(tilt), sin(tilt))
        let at = points.map { p -> (CGPoint, Double) in
            let a = p.x * ct + p.z * st, b = p.z * ct - p.x * st, v = p.y * cl - b * sl, scale = 2.6 / (2.6 + p.y * sl + b * cl)
            return (CGPoint(x: size.width * 0.66 + a * scale * radius, y: size.height / 2 + v * scale * radius), scale)
        }
        let beat = s / 4.2, part = beat - floor(beat), glow = blank ? 0 : max(0, min(1, part * 5, (0.85 - part) * 5))
        let picked = Int(beat) * 37 % points.count
        var near = Set<Int>()
        if glow > 0 {
            let p = points[picked]
            func far(_ q: Memories.Point) -> Double { (q.x - p.x) * (q.x - p.x) + (q.y - p.y) * (q.y - p.y) + (q.z - p.z) * (q.z - p.z) }
            near = Set(points.indices.filter { $0 != picked }.map { (far(points[$0]), $0) }.sorted { $0.0 < $1.0 }.prefix(6).map(\.1))
            var lines = Path()
            for j in near {
                lines.move(to: at[picked].0)
                lines.addLine(to: at[j].0)
            }
            page.stroke(lines, with: .color(.brandBlue.opacity(glow * 0.55)), lineWidth: 1)
        }
        for (i, (centre, scale)) in at.enumerated() {
            let fresh = points[i].fresh, hot = glow > 0 && (i == picked || near.contains(i))
            let r = (fresh ? 1.9 : 1.25) * scale * scale * (0.8 + zoom * 0.2) + (i == picked ? glow * 2.2 : hot ? glow * 0.7 : 0)
            let ink = blank ? Color.gray.opacity(0.22) : (fresh ? Color(nsColor: .studyPoint) : .brandBlue).opacity(fresh || hot ? 1 : max(0.14, min(0.85, (scale - 0.66) * 1.25)))
            page.fill(Path(ellipseIn: CGRect(x: centre.x - r, y: centre.y - r, width: 2 * r, height: 2 * r)), with: .color(ink))
        }
    }
}
