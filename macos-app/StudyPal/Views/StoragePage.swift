import SwiftUI

/// How much room attachments take, and the most they may take.
struct StoragePage: View {
    @EnvironmentObject private var draft: SettingsDraft
    @ObservedObject var space: DiskSpace
    private static let kinds = [("camera", "学习时拍的", "history"), ("pdf", "PDF", "summary"), ("image", "图片", "memory"), ("text", "文本", "scene")]
    var body: some View {
        if let stats = space.stats {
            let limit = draft.limit > 0 ? draft.limit : stats.limit, ratio = stats.used / limit
            Form {
                Section {
                    HStack(spacing: 24) {
                        ZStack {
                            Circle().stroke(.quaternary, lineWidth: 9)
                            Circle().trim(from: 0, to: min(1, ratio))
                                .stroke(ratio >= 0.9 ? Color(nsColor: .studyPoint) : .brandBlue, style: StrokeStyle(lineWidth: 9, lineCap: .round))
                                .rotationEffect(.degrees(-90))
                            Text(verbatim: "\(Int((ratio * 100).rounded()))%").font(.title3.weight(.semibold)).monospacedDigit()
                        }
                        .frame(width: 96, height: 96)
                        VStack(alignment: .leading, spacing: 7) {
                            (Text(verbatim: bytesText(stats.used)).fontWeight(.semibold) + Text(verbatim: " / " + bytesText(limit)).foregroundColor(.secondary))
                                .font(.title3)
                            ForEach(Self.kinds, id: \.0) { kind, name, colour in
                                HStack(spacing: 8) {
                                    Circle().fill(Color(nsColor: NSColor.studyParts[colour] ?? .gray)).frame(width: 8, height: 8)
                                    Text(tr(name))
                                    Spacer()
                                    Text(verbatim: bytesText(stats.by_kind[kind] ?? 0)).foregroundStyle(.secondary).monospacedDigit()
                                }
                                .accessibilityElement(children: .combine)
                            }
                        }
                    }
                    .padding(.vertical, 6)
                } header: { PageNote(text: "对话里的图片、PDF、文本和学习时拍的画面，都存在这台电脑上。") }
                Section {
                    Picker(tr("最多占用"), selection: Binding { limit } set: { draft.limit = $0 }) {
                        ForEach(DiskSpace.limits, id: \.self) { Text(verbatim: "\(Int($0)) GB").tag($0 * 1e9) }
                        if !DiskSpace.limits.contains(limit / 1e9) { Text(verbatim: bytesText(limit)).tag(limit) }
                    }
                    if stats.used > limit {
                        Label(tr("现在用了 {size}，这个上限放不下。保存时会列出要清理什么，你确认后才会删。", ["size": bytesText(stats.used)]), systemImage: "exclamationmark.circle")
                            .foregroundStyle(Color(nsColor: .studyPoint))
                    }
                } footer: {
                    PageNote(text: "用到 90% 会提醒你。满了会请你确认清理：先删学习时拍的画面，再删 7 天没用过的文件。不清理就不能再添加附件，也可以调大上限。对话文字和记忆不会删。")
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
            .formStyle(.grouped).scrollContentBackground(.hidden)
        }
    }
}

/// Lists what cleaning would delete, and asks.
struct CleanDialog: View {
    let question: DiskSpace.Question
    @EnvironmentObject private var dialog: SettingsDraft
    private static let names = ["camera": ("学习时拍的画面", "最早的 {n} 张"), "unused": ("7 天没用过的文件", "{n} 个，最久没用的先删")]
    var body: some View {
        let plan = question.plan
        DialogBox(title: tr(question.smaller ? "新的上限放不下，要清理吗？" : question.needed ? "空间满了，要清理吗？" : "清理旧文件？"), width: 440) {
            Group {
                if !question.note.isEmpty { Text(tr(question.note)).foregroundStyle(.red) }
                Text(tr(plan.bytes > 0 ? "会按下面的顺序删，腾出空间就停。" : "没有可以清理的旧文件。"))
                ForEach(plan.groups.filter { $0.count > 0 }, id: \.reason) { group in
                    let (name, note) = Self.names[group.reason] ?? (group.reason, "{n}")
                    HStack {
                        VStack(alignment: .leading) {
                            Text(tr(name)).fontWeight(.semibold)
                            Text(tr(note, ["n": group.count.formatted()])).font(.callout).foregroundStyle(.secondary)
                        }
                        Spacer()
                        Text(bytesText(group.bytes))
                    }
                }
                if plan.bytes > 0 { Text(tr("你自己发的文件，最近 7 天用过的都会留下。对话文字和记忆也不会删。删掉的文件无法恢复。")).foregroundStyle(.secondary) }
                if !plan.enough {
                    Text(question.smaller ? tr("清理后还有 {size}，对这个上限来说还是太满。可以先自己删一些文件，或者选大一点的上限。", ["size": bytesText(plan.remaining)])
                        : tr("清理后空间还是不够。可以自己再删一些文件，或者调大上限。"))
                }
                if !question.smaller, question.needed { Text(tr("不清理也不调大上限的话，就不能再添加附件。")) }
            }
            .fixedSize(horizontal: false, vertical: true)
        } buttons: {
            Spacer()
            Button(tr("以后再说")) { question.answer(false) }.keyboardShortcut(.cancelAction).glassButton()
            if question.bigger {
                Button(tr("调大上限")) {
                    question.answer(false)
                    DispatchQueue.main.asyncAfter(deadline: .now() + 0.4) { dialog.open(.storage) }
                }
                .glassButton()
            }
            if plan.bytes > 0, plan.enough || !question.smaller {
                Button(tr("清理 {size}", ["size": bytesText(plan.bytes)]), role: .destructive) { question.answer(true) }.glassButton()
            }
        }
        .interactiveDismissDisabled()
    }
}
