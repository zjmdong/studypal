import SwiftUI

/// Under the composer: tokens and cost of this chat, and how full its context is.
struct MeterRow: View {
    @EnvironmentObject private var usage: ChatUsage
    var body: some View {
        HStack(spacing: 4) {
            Spacer()
            let all = usage.all
            if all != nil || usage.unreported {
                Button { usage.panel = .usage } label: { Text(title(all)).monospacedDigit().padding(.horizontal, 6).frame(height: 24).contentShape(Rectangle()) }
                    .help(tr("这个对话的用量"))
                    .popover(isPresented: open(.usage), arrowEdge: .top) { UsagePanel().foregroundStyle(.primary).modifier(Shared()) }
            }
            if let context = usage.context {
                let label = tr("上下文已用 {n}%", ["n": Int((min(1, context.used / context.limit) * 100).rounded())])
                Button { usage.panel = .context } label: {
                    ZStack {
                        Circle().stroke(.quaternary, lineWidth: 3)
                        Circle().trim(from: 0, to: max(0.03, min(1, context.used / context.limit)))
                            .stroke(context.high ? Color(nsColor: .studyPoint) : .brandBlue, style: StrokeStyle(lineWidth: 3, lineCap: .round)).rotationEffect(.degrees(-90))
                    }
                    .frame(width: 14, height: 14)
                    .padding(.horizontal, 6).frame(height: 24).contentShape(Rectangle())
                }
                .help(label)
                .accessibilityLabel(label)
                .popover(isPresented: open(.context), arrowEdge: .top) { ContextPanel().foregroundStyle(.primary).modifier(Shared()) }
            }
        }
        .buttonStyle(.plain)
        .font(.system(size: 12))
        .foregroundStyle(.secondary)
        .frame(height: 24)
    }
    private func open(_ panel: ChatUsage.Panel) -> Binding<Bool> {
        Binding { usage.panel == panel } set: { if !$0, usage.panel == panel { usage.panel = nil } }
    }
    private func title(_ all: Tokens?) -> String {
        guard let all else { return tr("未提供用量") }
        return [tr("{n} token", ["n": Tokens.count(all.input + all.output)]), all.cost?.text(about: true)].compactMap { $0 }.joined(separator: " · ")
    }
}

struct UsagePanel: View {
    @EnvironmentObject private var usage: ChatUsage
    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(tr("用量")).font(.headline)
            if let all = usage.all { table(all) } else {
                Text(tr("此服务未提供用量，所以这里没有数字。想了解用了多少，请到服务商的网站查看。")).foregroundStyle(.secondary)
            }
        }
        .fixedSize(horizontal: false, vertical: true)
        .padding(18)
        .frame(width: 340)
    }
    @ViewBuilder private func table(_ all: Tokens) -> some View {
        // A reopened chat has only its total.
        let turn = usage.turn?.tokens, columns = (turn.map { [$0] } ?? []) + [all]
        let english = Language.isEnglish
        Grid(alignment: .trailing, horizontalSpacing: 16, verticalSpacing: 5) {
            GridRow {
                Color.clear.gridCellUnsizedAxes([.horizontal, .vertical])
                if turn != nil { Text(tr("这一轮")) }
                Text(tr("整个对话"))
            }
            .font(.system(size: 12)).foregroundStyle(.secondary)
            line("小派读的", columns.map { Tokens.count($0.input) })
            line("其中读过的内容（更便宜）", columns.map { Tokens.count($0.cached) }, sub: true)
            line("小派写的", columns.map { Tokens.count($0.output) })
            if all.reasoning > 0 { line("其中思考", columns.map { Tokens.count($0.reasoning) }, sub: true) }
            if let background = usage.background {
                line(english ? "Q&A" : "问答", (turn.map { [$0.brief] } ?? []) + [usage.answer?.brief ?? "—"], sub: true)
                line(english ? "Summaries and memory" : "自动整理和记忆", (turn == nil ? [] : ["—"]) + [background.brief], sub: true)
            }
            if all.cost != nil { line("估算费用", columns.map { $0.cost?.text() ?? "—" }).fontWeight(.semibold) }
        }
        .monospacedDigit()
        Text(tr("数字的单位是 token，大约 1 个汉字算 1 个。") + (all.cost == nil ? "" : tr("费用是估算，以 DeepSeek 账单为准。")))
            .font(.system(size: 12)).foregroundStyle(.secondary)
    }
    private func line(_ name: String, _ values: [String], sub: Bool = false) -> some View {
        GridRow {
            Text(tr(name)).padding(.leading, sub ? 14 : 0).frame(maxWidth: .infinity, alignment: .leading).gridColumnAlignment(.leading)
            ForEach(values.indices, id: \.self) { Text(values[$0]) }
        }
        .font(.system(size: sub ? 12 : 13)).foregroundStyle(sub ? .secondary : .primary)
    }
}

struct ContextPanel: View {
    @EnvironmentObject private var usage: ChatUsage
    @EnvironmentObject private var models: ModelChoice
    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(tr("上下文")).font(.headline)
            if let context = usage.context { content(context) }
        }
        .fixedSize(horizontal: false, vertical: true)
        .padding(18)
        .frame(width: 340)
    }
    @ViewBuilder private func content(_ context: ContextUse) -> some View {
        let parts = ContextUse.names.compactMap { key, name in context.parts[key].flatMap { $0 > 0 ? (key: key, name: tr(name), tokens: $0) : nil } }
        let left = context.compactAt - context.used
        Text(tr("小派每次回答，都会把这个对话从头看一遍。")).font(.system(size: 12)).foregroundStyle(.secondary)
        HStack(alignment: .firstTextBaseline) {
            Text(tr("已用 {share}", ["share": context.share(context.used)])).font(.system(size: 20, weight: .semibold))
            Spacer()
            Text(Tokens.count(context.used) + " / " + Tokens.count(context.limit)).foregroundStyle(.secondary)
        }
        GeometryReader { box in
            HStack(spacing: 1) {
                ForEach(parts, id: \.key) { part in
                    Rectangle().fill(colour(part.key)).frame(width: max(2, box.size.width * part.tokens / context.limit - 1))
                        .help([part.name, Tokens.count(part.tokens), context.share(part.tokens)].joined(separator: " · "))
                }
                Spacer(minLength: 0)
            }
            .frame(height: 10).background(.quaternary).clipShape(Capsule())
            let at = context.compactAt / context.limit
            Rectangle().fill(.primary).frame(width: 2, height: 16).offset(x: box.size.width * at - 1, y: -3)
            Text(tr("{n}% 自动整理", ["n": Int((at * 100).rounded())])).font(.system(size: 11)).foregroundStyle(.secondary).fixedSize()
                .position(x: box.size.width * at, y: 23)
        }
        .frame(height: 30)
        Grid(alignment: .trailing, horizontalSpacing: 14, verticalSpacing: 5) {
            ForEach(parts, id: \.key) { row(colour($0.key), $0.name, $0.tokens, context) }
            row(nil, tr("剩余空间"), max(0, context.limit - context.used), context)
        }
        .monospacedDigit()
        if usage.summarizing || left > 0 {
            Text(usage.summarizing ? tr("正在自动整理，你可以继续提问。") : tr("再用 {n} 就会自动整理，对话可以一直继续。", ["n": Tokens.count(left)]))
                .font(.system(size: 12)).foregroundStyle(.secondary)
        }
        if context.window > 0, let model = models.model {
            HStack {
                Text(tr("{name} 一次最多能看", ["name": model.label]))
                Spacer()
                Text(Tokens.count(context.window))
            }
            .font(.system(size: 12)).foregroundStyle(.secondary)
        }
    }
    private func colour(_ key: String) -> Color { Color(nsColor: NSColor.studyParts[key] ?? .gray) }
    private func row(_ colour: Color?, _ name: String, _ tokens: Double, _ context: ContextUse) -> some View {
        GridRow {
            HStack(spacing: 8) {
                RoundedRectangle(cornerRadius: 3).fill(colour ?? .clear).overlay { if colour == nil { RoundedRectangle(cornerRadius: 3).strokeBorder(.secondary) } }
                    .frame(width: 11, height: 11)
                Text(name)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            Text(Tokens.count(tokens)).foregroundStyle(.secondary)
            Text(context.share(tokens)).fontWeight(.semibold)
        }
    }
}

/// Model and thinking level of this chat: a button in the composer and its panel.
struct ModelButton: View {
    @EnvironmentObject private var models: ModelChoice
    var body: some View {
        if let model = models.model {
            let level = models.levelName(models.effort)
            let label = models.adjustable ? tr("模型 {name}，{level}", ["name": model.label, "level": level]) : tr("模型 {name}", ["name": model.label])
            Button { models.panelOpen.toggle() } label: {
                HStack(spacing: 6) {
                    Text(model.label).lineLimit(1)
                    if models.adjustable {
                        Text(models.effort == "none" ? level : tr(ModelChoice.names[models.effort] ?? "")).foregroundStyle(.secondary).lineLimit(1)
                    }
                    Image(systemName: "chevron.down").font(.system(size: 9, weight: .semibold)).foregroundStyle(.secondary)
                }
                .font(.system(size: 13))
                .padding(.horizontal, 12).frame(height: 32)
                .contentShape(Capsule())
            }
            .buttonStyle(.plain)
            .glass(in: Capsule(), interactive: true)
            .help(label)
            .accessibilityLabel(label)
            .popover(isPresented: $models.panelOpen, arrowEdge: .top) { ModelPanel().modifier(Shared()) }
        }
    }
}

struct ModelPanel: View {
    @EnvironmentObject private var models: ModelChoice
    @EnvironmentObject private var dialog: SettingsDraft
    /// While the slider moves. The choice is saved once it is released.
    @State private var moving: Double?
    var body: some View {
        let levels = models.adjustable ? models.model!.thinking : ModelChoice.levels
        let at = moving.map { Int($0.rounded()) } ?? levels.firstIndex(of: models.effort) ?? 0
        let level = levels[min(at, levels.count - 1)]
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text(models.adjustable ? models.levelName(level) : tr("不能调节思考")).font(.headline)
                Spacer()
                if models.adjustable, level != "none" {
                    let reset = tr(models.model?.always == true ? "恢复默认：最少" : "恢复默认：关闭")
                    Button { Task { await models.save(effort: "none") } } label: { Image(systemName: "arrow.counterclockwise") }
                        .buttonStyle(.borderless).help(reset).accessibilityLabel(reset)
                }
            }
            .frame(height: 20)
            Slider(value: Binding { moving ?? Double(at) } set: { moving = $0 }, in: 0...Double(max(1, levels.count - 1)), step: 1) { editing in
                guard !editing, let end = moving else { return }
                let choice = levels[Int(end.rounded())]
                Task {
                    await models.save(effort: choice)
                    moving = nil
                }
            }
            .labelsHidden()
            .tint(.brandBlue)
            .disabled(!models.adjustable)
            .accessibilityLabel(tr("思考强度"))
            .accessibilityValue(models.levelName(level))
            Text(models.hint(level)).font(.system(size: 12)).foregroundStyle(.secondary)
            Divider()
            Menu {
                ForEach(models.models) { model in
                    Toggle(isOn: Binding { model.id == models.model?.id } set: { _ in models.choose(model) }) {
                        Text(model.label)
                        Text([tr(model.image ? "能看图" : "只能看文字"), tr(model.thinking.isEmpty ? "不能调节思考" : "能调节思考")].joined(separator: " · "))
                    }
                }
                Divider()
                Button(tr("前往配置页")) {
                    models.panelOpen = false
                    // A sheet cannot open while the popover is still closing.
                    DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) { dialog.open(.api) }
                }
            } label: { Text(models.model?.label ?? "") }
                .accessibilityLabel(tr("选择模型"))
        }
        .padding(18)
        .frame(width: 300)
    }
}
