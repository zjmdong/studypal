import SwiftUI

/// Records of recent turns, for people who work on StudyPal. Off until ⇧⌘D.
@MainActor final class Developer: ObservableObject {
    @Published private(set) var enabled = false
    /// Debug builds can play a turn without a service.
    @Published private(set) var hasDemo = false
    @Published private(set) var rows: [JSON] = []
    @Published private(set) var playing = false
    @Published var selected: String?
    @Published var isOpen = false {
        didSet {
            request += 1
            if isOpen { refresh() } else { rows = []; selected = nil }
        }
    }
    private let library: Library
    private let work = WorkQueue()
    private var request = 0
    init(_ library: Library) {
        self.library = library
        Backend.shared.listen(.developerTurn) { [unowned self] _ in refresh() }
    }
    func start() { set(Store.value("developerMode", false)) }
    func toggle() { set(!enabled) }
    private func set(_ on: Bool) {
        work.add { [self] in
            hasDemo = try await Backend.shared.setDeveloperMode(on)
            enabled = on
            Store.set("developerMode", on)
            if !on { isOpen = false }
        }.report(to: library)
    }
    func refresh() {
        guard enabled, isOpen else { return }
        request += 1
        let mine = request
        Task {
            do {
                let result = try await Backend.shared.developerTurns()
                if mine == request { rows = result }
            } catch { library.say(error) }
        }
    }
    var current: JSON? { rows.first { $0["turn_id"].string == selected } ?? rows.first }
    func export(_ turn: String) {
        Task { do { library.say(tr("已导出到 {path}", ["path": try await Backend.shared.exportDeveloperTurn(turn)])) } catch { library.say(error) } }
    }
    func demo() {
        playing = true
        Task {
            do { try await Backend.shared.developerDemo() } catch { if isOpen { library.say(error) } }
            playing = false
        }
    }
}

struct DeveloperPanel: View {
    @ObservedObject var developer: Developer
    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Text(tr("开发者面板")).font(.brand(.title3, .semibold))
                Spacer()
                if developer.hasDemo { Button(tr("运行演示回合")) { developer.demo() }.disabled(developer.playing).glassButton() }
                CloseButton { developer.isOpen = false }
            }
            .padding(.horizontal, 20).padding(.vertical, 14)
            Divider()
            if let current = developer.current {
                HStack(spacing: 0) {
                    List(developer.rows, id: \.self, selection: Binding { current } set: { developer.selected = $0?["turn_id"].string }) { row in
                        VStack(alignment: .leading, spacing: 2) {
                            Text(verbatim: row["capability"].string ?? "").font(.brand(.body, .semibold))
                            Text(verbatim: row["model"].string ?? "").font(.brand(.callout)).foregroundStyle(.secondary)
                            Text(verbatim: String((row["turn_id"].string ?? "").suffix(8))).font(.caption.monospaced()).foregroundStyle(.secondary)
                        }
                        .padding(.vertical, 3)
                    }
                    .scrollContentBackground(.hidden).frame(width: 210)
                    Divider()
                    ScrollView { detail(current).padding(20) }.id(current["turn_id"].string)
                }
            } else { Text(tr("暂无回合记录")).foregroundStyle(.secondary).frame(maxWidth: .infinity, maxHeight: .infinity) }
        }
        .frame(width: 820, height: 580)
        .background(QuitsWhileOpen())
    }
    private func detail(_ record: JSON) -> some View {
        let id = record["turn_id"].string ?? "", usage = record["usage"]
        let state = ["completed": "已完成", "cancelled": "已取消", "failed": "失败"][record["status"].string ?? ""] ?? "进行中"
        return VStack(alignment: .leading, spacing: 14) {
            HStack {
                Text(verbatim: record["capability"].string ?? "").font(.brand(.headline))
                Text(verbatim: record["model"].string ?? "").foregroundStyle(.secondary)
                Spacer()
                Button(tr("导出本轮")) { developer.export(id) }.glassButton()
            }
            Text(verbatim: tr(state) + " · " + id).font(.brand(.callout)).foregroundStyle(.secondary).textSelection(.enabled)
            HStack(spacing: 28) {
                metric("首字", record["first_ms"].double.map { "\(Int($0)) ms" })
                metric("总耗时", record["total_ms"].double.map { "\(Int($0)) ms" })
                metric("输入 / 缓存 / 输出", usage.object == nil ? nil : ["input", "cached", "output"].map { String(Int(usage[$0].double ?? 0)) }.joined(separator: " / "))
            }
            Section_(title: "上下文账本", items: record["ledgers"].array ?? [], open: true) { Ledger(blocks: $0["blocks"].array ?? []) }
            ForEach([("已发送的消息", "requests"), ("工具调用和结果", "tools"), ("压缩记录", "compactions"), ("错误", "errors")], id: \.1) { title, key in
                Section_(title: title, items: record[key].array ?? []) { value in
                    Text(verbatim: value.pretty).font(.system(size: 11, design: .monospaced)).textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading).padding(10)
                        .background(Color(nsColor: .studySurface), in: RoundedRectangle(cornerRadius: 10))
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
    private func metric(_ name: String, _ value: String?) -> some View {
        VStack(alignment: .leading, spacing: 1) {
            Text(tr(name)).font(.brand(.callout)).foregroundStyle(.secondary)
            Text(verbatim: value ?? "—").font(.brand(.body, .semibold)).monospacedDigit()
        }
    }
    private struct Section_<Row: View>: View {
        let title: String, items: [JSON]
        @State var open = false
        @ViewBuilder let row: (JSON) -> Row
        var body: some View {
            DisclosureGroup(isExpanded: $open) {
                VStack(alignment: .leading, spacing: 8) {
                    if items.isEmpty { Text(tr("无记录")).foregroundStyle(.secondary) }
                    ForEach(Array(items.enumerated()), id: \.offset) { row($0.element) }
                }
                .frame(maxWidth: .infinity, alignment: .leading).padding(.top, 6)
            } label: { Text(tr(title)).font(.brand(.body, .semibold)) }
        }
    }
    private struct Ledger: View {
        let blocks: [JSON]
        private static let names = ["稳定前缀", "项目与档案", "召回", "检查点", "最近回合", "场景", "本轮输入"]
        var body: some View {
            Grid(alignment: .topLeading, horizontalSpacing: 20, verticalSpacing: 6) {
                GridRow { ForEach(["上下文块", "Token", "条目"], id: \.self) { Text(tr($0)).foregroundStyle(.secondary) } }
                ForEach(Array(blocks.enumerated()), id: \.offset) { i, block in
                    GridRow {
                        Text(i < Self.names.count ? tr(Self.names[i]) : "")
                        Text(verbatim: String(Int(block["tokens"].double ?? 0))).monospacedDigit()
                        Text(verbatim: (block["entries"].array ?? []).map { $0.string ?? $0.pretty }.joined(separator: ", ").nonEmpty ?? "—").textSelection(.enabled)
                    }
                }
            }
            .font(.brand(.callout))
        }
    }
}
private extension String { var nonEmpty: String? { isEmpty ? nil : self } }
private extension JSON {
    var pretty: String {
        let coder = JSONEncoder()
        coder.outputFormatting = [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes]
        return (try? coder.encode(self)).map { String(decoding: $0, as: UTF8.self) } ?? ""
    }
}
