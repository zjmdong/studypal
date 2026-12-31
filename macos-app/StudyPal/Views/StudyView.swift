import SwiftUI

/// The page and the conversation side by side, or one above the other in a narrow window.
struct StudySplit<Chat: View>: View {
    @ViewBuilder let chat: () -> Chat
    @State private var share = min(0.9, max(0.1, Store.value("cameraShare", StudySplit.usual)))
    @State private var start: Double?
    @FocusState private var focused: Bool
    private static var usual: Double { 0.56 }
    private static var gap: CGFloat { 16 }

    var body: some View {
        GeometryReader { box in
            if box.size.width < 660 {
                VStack(spacing: 0) {
                    StudyPanel(small: true).frame(height: max(180, box.size.height * 0.43)).padding(.horizontal, 12)
                    chat().frame(maxHeight: .infinity)
                }
            } else {
                let width = box.size.width - Self.gap - 16, least = min(300 / width, 0.45)
                let page = min(1 - least, max(least, share))
                HStack(spacing: 0) {
                    StudyPanel(small: false).frame(width: width * page).padding(.bottom, 16).padding(.leading, 16)
                    divider(width, least)
                    chat().frame(maxWidth: .infinity, maxHeight: .infinity)
                }
                .coordinateSpace(name: "study")
            }
        }
    }
    private func divider(_ width: CGFloat, _ least: Double) -> some View {
        func set(_ value: Double) { share = min(1 - least, max(least, value)) }
        func keep() { Store.set("cameraShare", share) }
        return Capsule().fill(focused ? Color.brandBlue : Color(nsColor: .studyDivider)).frame(width: 4, height: 44)
            .frame(width: Self.gap).frame(maxHeight: .infinity)
            .contentShape(Rectangle())
            .onHover { $0 ? NSCursor.resizeLeftRight.push() : NSCursor.pop() }
            .gesture(DragGesture(minimumDistance: 1, coordinateSpace: .named("study")).onChanged { drag in
                let from = start ?? min(1 - least, max(least, share))
                start = from
                set(from + drag.translation.width / width)
            }.onEnded { _ in
                start = nil
                keep()
            })
            .simultaneousGesture(TapGesture(count: 2).onEnded {
                set(Self.usual)
                keep()
            })
            .focusable()
            .focused($focused)
            .onMoveCommand { direction in
                set(share + (direction == .left ? -0.02 : direction == .right ? 0.02 : 0))
                keep()
            }
            .accessibilityElement()
            .accessibilityLabel(tr("调整画面与对话宽度"))
            .accessibilityValue(Text(verbatim: "\(Int((share * 100).rounded()))%"))
            .accessibilityAdjustableAction { direction in
                set(share + (direction == .increment ? 0.02 : -0.02))
                keep()
            }
    }
}

/// What the camera sees, and the switches of the session.
struct StudyPanel: View {
    let small: Bool
    @EnvironmentObject private var study: Study
    var body: some View {
        VStack(alignment: .leading, spacing: small ? 6 : 12) {
            HStack(spacing: 10) {
                Label(tr("纸面画面"), systemImage: "camera").font(.headline).lineLimit(1)
                Spacer(minLength: 4)
                Text(verbatim: study.cameraMode).lineLimit(1)
                TimelineView(.periodic(from: study.started, by: 1)) { Text(verbatim: study.elapsed(at: $0.date)) }
            }
            .font(.callout.monospacedDigit()).foregroundStyle(.secondary)
            Viewfinder(preview: study.preview, small: small)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .clipShape(RoundedRectangle(cornerRadius: 18, style: .continuous))
            HStack(spacing: 10) {
                Label(microphone, systemImage: study.microphone.isOn ? "mic" : "mic.slash").lineLimit(1).truncationMode(.middle)
                    .help(uiError(study.microphone.error ?? microphone))
                if study.microphone.isOn { LevelBar(meter: study.meter) }
            }
            .font(.callout).foregroundStyle(.secondary)
            GlassGroup {
                HStack(spacing: 8) {
                    device(.camera, study.camera, "摄像头", "video")
                    device(.microphone, study.microphone, "麦克风", "mic")
                    toggle(study.gestureWake, tr(study.gestureWake ? "关闭指尖停留唤醒" : "开启指尖停留唤醒（1.5 秒）"), tr("指尖停留唤醒"),
                           "hand.point.up.left", nil) { study.toggleGesture() }
                    toggle(study.readAloud, tr(study.readAloud ? "关闭回复朗读" : "开启回复朗读"), tr("朗读回复"),
                           "speaker.wave.2", "speaker.slash") { study.toggleReadAloud() }
                    Spacer(minLength: 4)
                    Button(role: .destructive) { study.end() } label: {
                        Label(tr("结束学习"), systemImage: "phone.down.fill").lineLimit(1).fixedSize().foregroundStyle(.red)
                    }
                    .glassButton().help(tr("结束学习"))
                }
            }
            .controlSize(.large)
        }
        .padding(small ? 10 : 16)
        .background(Color(nsColor: .studySurface), in: RoundedRectangle(cornerRadius: small ? 20 : 28, style: .continuous))
        .accessibilityElement(children: .contain)
        .accessibilityLabel(tr("实时画面"))
    }
    private var microphone: String {
        switch study.microphone {
        case .on(let name): return tr("麦克风已开启 · {name}", ["name": name])
        case .failed: return tr("麦克风不可用")
        case .opening: return tr("正在打开麦克风")
        default: return tr("麦克风已关闭")
        }
    }
    private func device(_ device: Study.Device, _ slot: Study.Slot, _ name: String, _ symbol: String) -> some View {
        let label = tr(slot.isWaiting ? "正在切换" + name : (slot.isOn ? "关闭" : "开启") + name)
        return toggle(slot.isOn, label, label, slot.isWaiting ? symbol : symbol, symbol + ".slash", lit: slot.isWaiting) { study.set(device, !slot.isOn) }
            .disabled(slot.isWaiting)
    }
    private func toggle(_ on: Bool, _ help: String, _ label: String, _ symbol: String, _ off: String?, lit: Bool = false, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: on || lit ? symbol : off ?? symbol).font(.system(size: 15, weight: .medium)).frame(width: 38, height: 38)
                .overlay { if !on, !lit, off == nil { Capsule().frame(width: 1.8, height: 24).rotationEffect(.degrees(-45)) } }
                .foregroundStyle(on || lit ? Color.brandBlue : .secondary)
                .contentShape(Circle())
        }
        .buttonStyle(.plain)
        .glass(in: Circle(), interactive: true)
        .help(help).accessibilityLabel(label).accessibilityAddTraits(on ? .isSelected : [])
    }
}

private struct LevelBar: View {
    @ObservedObject var meter: Study.Meter
    var body: some View {
        Capsule().fill(.quaternary).frame(width: 60, height: 5)
            .overlay(alignment: .leading) { Capsule().fill(Color.green).frame(width: 60 * meter.level) }
            .animation(.linear(duration: 0.1), value: meter.level)
            .accessibilityElement()
            .accessibilityLabel(tr("麦克风输入电平"))
            .accessibilityValue(Text(verbatim: "\(Int(meter.level * 100))%"))
    }
}

private struct Viewfinder: View {
    @EnvironmentObject private var study: Study
    @ObservedObject var preview: Study.Preview
    let small: Bool
    var body: some View {
        ZStack {
            Color(red: 0.09, green: 0.098, blue: 0.114)
            if study.example { PaperExample() } else if !(study.camera.isOn && preview.visible) { empty }
            PreviewPicture(preview: preview)
                .opacity(study.camera.isOn && preview.visible ? 1 : 0)
                .accessibilityLabel(tr("实时纸面和指尖定位"))
                .accessibilityHidden(!preview.visible)
        }
        .environment(\.colorScheme, .dark)
    }
    private var empty: some View {
        let message = study.camera.error != nil ? "摄像头暂不可用" : study.camera == .off ? "摄像头已关闭" : "正在准备纸面画面…"
        return VStack(spacing: small ? 4 : 10) {
            if !small { Image(systemName: "camera").font(.system(size: 22)).frame(width: 53, height: 53).background(.white.opacity(0.09), in: Circle()) }
            Text(tr(message)).font(.title3.weight(.semibold))
            Text(uiError(study.camera.error ?? "可以开启摄像头，或使用示例题面。")).font(.callout).foregroundStyle(.secondary)
                .multilineTextAlignment(.center).frame(maxWidth: 340)
            Button(tr("查看示例题面")) { study.showExample() }.glassButton()
        }
        .foregroundStyle(.white)
        .padding(small ? 6 : 20)
    }
}

/// Shows the newest camera picture without a view update for each one.
private struct PreviewPicture: NSViewRepresentable {
    let preview: Study.Preview
    final class Screen: NSView {
        override init(frame: NSRect) {
            super.init(frame: frame)
            wantsLayer = true
            layer?.contentsGravity = .resizeAspect
        }
        required init?(coder: NSCoder) { nil }
        var onSide: (Int) -> Void = { _ in }
        override func layout() {
            super.layout()
            measure()
        }
        override func viewDidChangeBackingProperties() {
            super.viewDidChangeBackingProperties()
            measure()
        }
        private func measure() {
            guard let scale = window?.backingScaleFactor, bounds.width > 0 else { return }
            onSide(Int((max(bounds.width, bounds.height) * scale / 64).rounded(.up)) * 64)
        }
        func show(_ picture: CGImage?) {
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            layer?.contents = picture
            CATransaction.commit()
        }
    }
    func makeNSView(context: Context) -> Screen {
        let screen = Screen()
        screen.setAccessibilityRole(.image)
        screen.show(preview.picture)
        screen.onSide = { [weak preview] in preview?.side = $0 }
        preview.onPicture = { [weak screen] in screen?.show($0) }
        return screen
    }
    func updateNSView(_ view: Screen, context: Context) {}
}

/// A printed exercise to try the session without a camera.
private struct PaperExample: View {
    var body: some View {
        GeometryReader { box in
            let size = min(37, max(16, box.size.width * 0.055))
            VStack(alignment: .leading, spacing: 0) {
                HStack {
                    Text(tr("数学练习")).fontWeight(.semibold)
                    Spacer()
                    Text(tr("代数")).font(.caption).foregroundColor(.gray)
                }
                Divider().padding(.vertical, 8)
                Text(tr("解方程")).font(.caption).foregroundColor(.gray).padding(.bottom, 6)
                formula(["3(", "x", " + 2) = 15"], size)
                formula(["3", "x", " + 6 = 15"], size).padding(.leading, 6)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(Color(red: 1, green: 0.94, blue: 0.9))
                    .overlay(alignment: .leading) { Color(red: 0.63, green: 0.25, blue: 0.04).frame(width: 3) }
                Divider().padding(.top, size)
            }
            .foregroundColor(Color(red: 0.145, green: 0.16, blue: 0.184))
            .padding(box.size.width * 0.05)
            .frame(width: box.size.width * 0.78)
            .background(Color.white)
            .shadow(color: .black.opacity(0.13), radius: 11, x: 3, y: 7)
            .rotationEffect(.degrees(-3))
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .background(Color(red: 0.847, green: 0.859, blue: 0.867))
        .environment(\.colorScheme, .light)
        .overlay(alignment: .topLeading) {
            Text(tr("示例题面")).font(.caption).foregroundColor(.white).padding(.horizontal, 10).padding(.vertical, 4)
                .background(Color.black.opacity(0.75), in: Capsule()).padding(12)
        }
        .accessibilityElement(children: .combine)
    }
    private func formula(_ parts: [String], _ size: CGFloat) -> some View {
        parts.reduce(Text(verbatim: "")) { $0 + ($1 == "x" ? Text(verbatim: $1).italic() : Text(verbatim: $1)) }
            .font(.system(size: size, design: .serif)).padding(.vertical, size * 0.22)
    }
}

/// Covers the question field while StudyPal listens.
struct ListenLayer: View {
    @EnvironmentObject private var study: Study
    var body: some View {
        HStack(spacing: 18) {
            Waveform(meter: study.meter)
            Button { study.finishListening() } label: {
                Image(systemName: "xmark").font(.system(size: 13, weight: .semibold)).frame(width: 32, height: 32).contentShape(Circle())
            }
            .buttonStyle(.plain)
            .glass(in: Circle(), interactive: true)
            .help(tr("停止聆听并识别")).accessibilityLabel(tr("停止聆听并识别"))
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
    private struct Waveform: View {
        @ObservedObject var meter: Study.Meter
        var body: some View {
            Canvas { page, size in
                let count = meter.history.count
                var path = Path()
                for (i, level) in meter.history.enumerated() {
                    let taper = sin(.pi * (Double(i) + 0.5) / Double(count)), reach = 0.3 + level * (5 + 10 * taper)
                    let x = 4 + Double(i) * (size.width - 8) / Double(count - 1)
                    path.move(to: CGPoint(x: x, y: size.height / 2 - reach))
                    path.addLine(to: CGPoint(x: x, y: size.height / 2 + reach))
                }
                let blue = Color(red: 0.224, green: 0.545, blue: 1), ice = Color(red: 0.455, green: 0.847, blue: 1)
                page.stroke(path, with: .linearGradient(Gradient(colors: [blue, ice, blue]), startPoint: .zero, endPoint: CGPoint(x: size.width, y: 0)),
                            style: StrokeStyle(lineWidth: 3, lineCap: .round))
            }
            .frame(width: 196, height: 36)
            .accessibilityElement().accessibilityLabel(tr("聆听中"))
        }
    }
}

/// Thinking slows a live session down. Shown once, above the question field.
struct SlowNote: View {
    @EnvironmentObject private var models: ModelChoice
    @State private var never = false
    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Label(tr("开启思考后，实时学习的回答会明显变慢。"), systemImage: "clock").fixedSize(horizontal: false, vertical: true)
            HStack {
                Toggle(tr("不再提示"), isOn: $never).toggleStyle(.checkbox)
                Spacer()
                Button(tr("继续使用")) { models.answerSlow(mute: never) }.buttonStyle(.borderless)
                Button(tr("关闭思考")) {
                    models.answerSlow(mute: never)
                    Task { await models.save(effort: "none") }
                }
                .glassButton()
            }
        }
        .font(.callout)
        .padding(14)
        .glass(cornerRadius: 20)
    }
}
