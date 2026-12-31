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
    /// The level under the slider while it moves. The choice is saved once it is released.
    @State private var moving: Int?
    @State private var listOpen = false
    var body: some View {
        let levels = models.adjustable ? models.model!.thinking : ModelChoice.levels
        let at = min(moving ?? levels.firstIndex(of: models.effort) ?? 0, levels.count - 1), level = levels[at]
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
            LevelSlider(count: levels.count, value: at, name: models.levelName(level), moving: $moving) { await models.save(effort: levels[$0]) }
                .disabled(!models.adjustable)
            Text(models.hint(level)).font(.system(size: 12)).foregroundStyle(.secondary)
            Divider()
            PanelRow { listOpen.toggle() } label: {
                HStack {
                    VStack(alignment: .leading, spacing: 5) {
                        Text(models.model?.label ?? "").lineLimit(1)
                        if let model = models.model { ModelTags(model: model) }
                    }
                    Spacer(minLength: 8)
                    Image(systemName: "chevron.right").font(.system(size: 11, weight: .semibold)).foregroundStyle(.secondary)
                }
            }
            .padding(.horizontal, -10).padding(.vertical, -5)
            .accessibilityLabel(tr("选择模型")).accessibilityValue(models.model?.label ?? "")
            .popover(isPresented: $listOpen, arrowEdge: .trailing) { ModelList { listOpen = false }.modifier(Shared()) }
        }
        .padding(18)
        .frame(width: 300)
    }
}

/// What a model can do, as small labels.
private struct ModelTags: View {
    let model: ChatModel
    var body: some View {
        let thinks = !model.thinking.isEmpty || model.always
        if model.image || thinks {
            HStack(spacing: 5) {
                if model.image { tag("Vision", .studyBrand).accessibilityLabel(tr("能看图")) }
                if thinks { tag("Thinking", NSColor.studyParts["tools"] ?? .studyBrand).accessibilityLabel(tr("能思考")) }
            }
        }
    }
    private func tag(_ name: String, _ colour: NSColor) -> some View {
        Text(verbatim: name).font(.system(size: 10, weight: .semibold)).foregroundStyle(Color(nsColor: colour))
            .padding(.horizontal, 7).padding(.vertical, 2)
            .background(Color(nsColor: colour).opacity(0.14), in: Capsule())
    }
}

private struct ModelList: View {
    let close: () -> Void
    @EnvironmentObject private var models: ModelChoice
    @EnvironmentObject private var dialog: SettingsDraft
    @State private var height: CGFloat = 60
    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            ScrollView {
                VStack(spacing: 2) { ForEach(models.models) { row($0) } }
                    .background(GeometryReader { box in Color.clear.onAppear { height = box.size.height }.onChange(of: box.size.height) { height = $0 } })
            }
            .frame(height: min(340, height))
            Divider().padding(.horizontal, 10)
            PanelRow {
                close()
                models.panelOpen = false
                // A sheet cannot open while the popover is still closing.
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) { dialog.open(.api) }
            } label: { Label(tr("前往配置页"), systemImage: "gearshape") }
        }
        .padding(8)
        .frame(width: 250)
    }
    private func row(_ model: ChatModel) -> some View {
        let chosen = model.id == models.model?.id, blind = models.isBlind(model)
        return PanelRow {
            models.choose(model)
            close()
        } label: {
            HStack(spacing: 8) {
                VStack(alignment: .leading, spacing: 5) {
                    Text(model.label).lineLimit(1)
                    ModelTags(model: model)
                    if blind { Text(tr("看不了图，实时学习时不能用")).font(.caption).foregroundStyle(.secondary) }
                }
                Spacer(minLength: 0)
                if chosen { Image(systemName: "checkmark").font(.system(size: 12, weight: .semibold)).foregroundStyle(Color.brandBlue) }
            }
        }
        .disabled(blind)
        .accessibilityAddTraits(chosen ? .isSelected : [])
    }
}

/// The system's slider with a few levels. The knob rests only on a level, and glides to the next one
/// once the pointer is past the middle between them.
struct LevelSlider: NSViewRepresentable {
    let count: Int, value: Int, name: String
    @Binding var moving: Int?
    let choose: (Int) async -> Void
    @Environment(\.isEnabled) private var enabled
    @Environment(\.accessibilityReduceMotion) private var calm
    @EnvironmentObject private var settings: AppSettings

    final class Knob: NSSlider {
        private(set) var level = 0
        var still = false
        var changed: (_ level: Int, _ done: Bool) -> Void = { _, _ in }
        private var shown = 0.0, speed = 0.0, last = 0.0
        private var glide: Timer?
        private var tracking = false

        func set(_ to: Int, at once: Bool = false) {
            guard !tracking, once || to != level else { return }
            level = to
            if once { settle() } else { start() }
        }
        @objc func pointed() {
            // The slider has gone to the pointer already. Before it is drawn, the knob goes back to its own place.
            let wanted = doubleValue
            doubleValue = shown
            // A little past the middle, so that a trembling hand does not send it to and fro.
            guard abs(wanted - Double(level)) > 0.55 else { return }
            level = Int(wanted.rounded())
            NSHapticFeedbackManager.defaultPerformer.perform(.alignment, performanceTime: .now)
            changed(level, !tracking)
            start()
        }
        override func mouseDown(with event: NSEvent) {
            let before = level
            tracking = true
            super.mouseDown(with: event)
            tracking = false
            if level != before { changed(level, true) }
        }
        override func keyDown(with event: NSEvent) {
            switch event.specialKey {
            case .leftArrow, .downArrow: step(-1)
            case .rightArrow, .upArrow: step(1)
            default: super.keyDown(with: event)
            }
        }
        override func accessibilityPerformIncrement() -> Bool { step(1) }
        override func accessibilityPerformDecrement() -> Bool { step(-1) }
        @discardableResult private func step(_ by: Int) -> Bool {
            let next = min(max(0, level + by), Int(maxValue))
            guard next != level else { return false }
            level = next
            start()
            changed(level, true)
            return true
        }
        private func start() {
            if still { return settle() }
            guard glide == nil else { return }
            last = CACurrentMediaTime()
            let timer = Timer(timeInterval: 1 / 120, repeats: true) { [weak self] timer in
                guard let self else { return timer.invalidate() }
                MainActor.assumeIsolated { self.move() }
            }
            // Also while the mouse button is down.
            RunLoop.main.add(timer, forMode: .common)
            glide = timer
        }
        private func move() {
            // A spring: quick away from the old level, then drawn onto the new one.
            let now = CACurrentMediaTime(), away = Double(level) - shown
            var left = min(now - last, 0.05)
            last = now
            while left > 0 {
                let dt = min(left, 0.004)
                speed += ((Double(level) - shown) * 420 - speed * 33) * dt
                shown += speed * dt
                left -= dt
            }
            if abs(away) < 0.002, abs(speed) < 0.02 { settle() } else { doubleValue = shown }
        }
        private func settle() {
            glide?.invalidate()
            glide = nil
            (shown, speed) = (Double(level), 0)
            doubleValue = shown
        }
    }
    func makeNSView(context: Context) -> Knob {
        let knob = Knob()
        knob.sliderType = .linear
        knob.isContinuous = true
        knob.target = knob
        knob.action = #selector(Knob.pointed)
        knob.trackFillColor = .studyBrand
        knob.setAccessibilityLabel(tr("思考强度"))
        knob.setContentHuggingPriority(.defaultLow, for: .horizontal)
        fill(knob)
        knob.set(value, at: true)
        return knob
    }
    func updateNSView(_ knob: Knob, context: Context) {
        fill(knob)
        knob.set(value)
    }
    private func fill(_ knob: Knob) {
        if knob.numberOfTickMarks != count {
            knob.numberOfTickMarks = count
            knob.allowsTickMarkValuesOnly = false
            (knob.minValue, knob.maxValue) = (0, Double(max(1, count - 1)))
        }
        knob.isEnabled = enabled
        knob.still = calm || settings.preferences.motion == "reduce"
        knob.setAccessibilityValueDescription(name)
        knob.changed = { level, done in
            moving = level
            guard done else { return }
            Task {
                await choose(level)
                moving = nil
            }
        }
    }
}
