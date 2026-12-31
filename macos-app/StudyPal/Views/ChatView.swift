import SwiftUI
import UniformTypeIdentifiers

struct ChatView: View {
    @ObservedObject var chat: Chat
    @EnvironmentObject private var library: Library
    @EnvironmentObject private var tutor: Tutor
    @EnvironmentObject private var study: Study
    @EnvironmentObject private var settings: AppSettings
    @EnvironmentObject private var usage: ChatUsage
    @EnvironmentObject private var draft: Draft
    @StateObject private var follower = ScrollFollower()
    @State private var dropping = false

    var body: some View {
        Group {
            if study.live {
                StudySplit { thread }.toolbarBackground(.hidden, for: .windowToolbar)
            } else if chat.messages.isEmpty {
                VStack(spacing: 0) {
                    Spacer(minLength: 12)
                    Welcome().padding(.horizontal, 24)
                    Composer(dropping: dropping, glows: true).padding(.top, 26)
                    Suggestions().padding(.top, 18).padding(.horizontal, 24)
                    Spacer(minLength: 12)
                    Spacer(minLength: 0)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .toolbarBackground(.hidden, for: .windowToolbar)
                // The name of the app would only repeat what is below it.
                .hidesTitle()
            } else { thread }
        }
        .onDrop(of: [.fileURL, .image], isTargeted: Binding { dropping } set: { dropping = $0 && draft.acceptsFiles }) { drop($0) }
        .navigationTitle(study.live ? tr("学习对话") : chat.messages.isEmpty ? "StudyPal" : library.title(chat.summary))
        .navigationSubtitle(uiError(tutor.status))
        .environmentObject(follower)
    }
    private var thread: some View {
        messages.floatingBar(over: true) {
            Composer(dropping: dropping).padding(.top, 8).padding(.bottom, 8).background(alignment: .bottom) {
                // Below the field the messages fade out, so that they do not mix with the usage line.
                let page = Color(nsColor: .studyBackground)
                LinearGradient(stops: [.init(color: page.opacity(0), location: 0), .init(color: page, location: 0.35)], startPoint: .top, endPoint: .bottom)
                    .frame(height: 38).allowsHitTesting(false)
            }
        }
    }
    private var wakeWord: String {
        let prefs = settings.preferences
        return prefs.customWake.isEmpty ? Language.isEnglish ? prefs.en : prefs.zh : prefs.customWake
    }
    private var messages: some View {
        ScrollViewReader { reader in scroller
            .onAppear { show(library.target, reader) }
            .onChange(of: library.target) { show($0, reader) }
        }
    }
    /// Brings one message to the top, and stays there.
    private func show(_ target: String?, _ reader: ScrollViewProxy) {
        guard let target, chat.messages.contains(where: { $0.id == target }) else { return }
        follower.pause()
        DispatchQueue.main.async {
            reader.scrollTo(target, anchor: .top)
            library.target = nil
        }
    }
    private var scroller: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 24) {
                if chat.messages.isEmpty {
                    HStack(spacing: 12) {
                        Image(nsImage: Brand.mark).resizable().scaledToFit().frame(width: 28, height: 28).accessibilityHidden(true)
                        Text(tr("指着题目说「{wake}」，也可以在下方输入问题。", ["wake": wakeWord])).foregroundStyle(.secondary)
                    }
                }
                ForEach(Array(chat.messages.enumerated()), id: \.element.id) { index, message in
                    MessageView(message: message, chat: chat.id, current: message === tutor.reply)
                    ForEach(usage.rows(after: message, next: index + 1 < chat.messages.count ? chat.messages[index + 1] : nil)) { CompactionRow(compaction: $0) }
                }
                if tutor.pending, tutor.reply == nil {
                    Text(tr("小派正在想…")).font(.system(size: 14)).foregroundStyle(.secondary).padding(.leading, 38)
                }
            }
            .frame(maxWidth: 740)
            .padding(.horizontal, 24)
            .padding(.top, 14).padding(.bottom, 20)
            .frame(maxWidth: .infinity)
            .background(FollowerProbe(follower: follower))
        }
        .accessibilityLabel(tr("对话消息"))
        // A new question or reply always brings the end of the conversation into view.
        .onChange(of: chat.messages.count) { _ in follower.follow() }
    }
    private func drop(_ items: [NSItemProvider]) -> Bool {
        guard draft.acceptsFiles else { return false }
        Task {
            var sources: [Draft.Source] = []
            for item in items {
                if item.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier) {
                    let url: URL? = await withCheckedContinuation { reply in _ = item.loadObject(ofClass: URL.self) { url, _ in reply.resume(returning: url) } }
                    if let url { sources.append(.init(url)) }
                } else {
                    let data: Data? = await withCheckedContinuation { reply in
                        _ = item.loadDataRepresentation(forTypeIdentifier: UTType.image.identifier) { data, _ in reply.resume(returning: data) }
                    }
                    if let data { sources.append(.init(data, name: "image.png")) }
                }
            }
            await draft.add(sources)
        }
        return true
    }
}

private struct Welcome: View {
    var body: some View {
        VStack(spacing: 10) {
            Image(nsImage: Brand.loop).resizable().scaledToFit().frame(width: 125, height: 105)
                .shadow(color: Color(red: 0.22, green: 0.55, blue: 1).opacity(0.13), radius: 13, y: 12)
                .accessibilityHidden(true)
            Text(tr("今天想一起弄懂什么？")).font(.system(size: 34, weight: .semibold)).multilineTextAlignment(.center)
            Text(tr("我是小派。直接问我，或打开摄像头，一起看纸上的题。")).font(.system(size: 15)).foregroundStyle(.secondary).multilineTextAlignment(.center)
        }
    }
}

private struct Suggestions: View {
    @EnvironmentObject private var tutor: Tutor
    @EnvironmentObject private var draft: Draft
    var body: some View {
        GlassGroup {
            HStack(spacing: 10) {
                button("看一道例题", "book") { tutor.start(.algebra) }
                button("理清解题思路", "point.topleft.down.to.point.bottomright.curvepath") { tutor.start(.motion) }
                button("换一道练习", "pencil.line") { tutor.start(.practice, practice: true) }
            }
        }
        .controlSize(.large)
        .disabled(!draft.isEmpty || draft.importing > 0)
    }
    private func button(_ title: String, _ symbol: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) { Label(tr(title), systemImage: symbol) }.glassButton()
    }
}

private struct MessageView: View {
    @ObservedObject var message: ChatMessage
    let chat: String
    /// The reply of the running turn.
    let current: Bool
    @State private var timing = false
    var body: some View {
        switch message.role {
        case "event":
            Text(eventText).font(.system(size: 13)).foregroundStyle(.secondary).frame(maxWidth: .infinity)
        case "user":
            VStack(alignment: .trailing, spacing: 8) {
                files
                RichTextView(text: message.shownText, hugging: true)
                    .padding(.horizontal, 16).padding(.vertical, 10)
                    .background(Color(nsColor: .studyBubble), in: RoundedRectangle(cornerRadius: 20, style: .continuous))
            }
            .frame(maxWidth: 614, alignment: .trailing)
            .frame(maxWidth: .infinity, alignment: .trailing)
        default:
            HStack(alignment: .top, spacing: 10) {
                Image(nsImage: Brand.mark).resizable().scaledToFit().frame(width: 28, height: 28).accessibilityLabel(tr("小派"))
                VStack(alignment: .leading, spacing: 6) {
                    files
                    if !message.steps.isEmpty { StepsView(message: message, current: current) }
                    if !message.shownText.isEmpty { RichTextView(text: message.shownText).padding(.top, 3) }
                    MoreMenu(label: tr("回复选项")) {
                        Button { timing = true } label: { Label(tr("查看耗时"), systemImage: "clock") }
                    }
                    .opacity(current ? 0 : 1)
                }
            }
            .sheet(isPresented: $timing) { TimingSheet(timing: message.body["timing"]) }
        }
    }
    @ViewBuilder private var files: some View {
        if let refs = message.body["attachments"].array, !refs.isEmpty { MessageFiles(refs: refs, chat: chat) }
    }
    private var eventText: String {
        let prefix = "实时学习已结束 · "
        return message.text.hasPrefix(prefix) ? tr("实时学习已结束 · {time}", ["time": String(message.text.dropFirst(prefix.count))]) : message.text
    }
}

private struct TimingSheet: View {
    let timing: JSON
    @Environment(\.dismiss) private var dismiss
    var body: some View {
        let rows = [("end", "句尾判定"), ("caption", "首条字幕"), ("voice", "预计起声"), ("total", "生成完成")].compactMap { key, name in
            timing[key].double.map { (tr(name), "\(Int($0.rounded())) ms") }
        }
        DialogBox(title: tr("回复耗时"), width: 320) {
            if rows.isEmpty { Text(tr("此回复没有耗时记录")).foregroundStyle(.secondary) } else { FactRows(rows: rows) }
        } buttons: {
            Spacer()
            Button(tr("关闭")) { dismiss() }.keyboardShortcut(.cancelAction).glassButton()
        }
    }
}

struct Composer: View {
    let dropping: Bool
    /// Light around the field invites the first question. Later it would only distract.
    var glows = false
    @State private var attaching = false
    @EnvironmentObject private var tutor: Tutor
    @EnvironmentObject private var study: Study
    @EnvironmentObject private var models: ModelChoice
    @EnvironmentObject private var draft: Draft
    @EnvironmentObject private var settings: AppSettings
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        VStack(spacing: 6) {
            if models.showsSlow { SlowNote() }
            VStack(alignment: .leading, spacing: 8) {
                ComposerField(text: $draft.text, placeholder: tr("把你卡住的那一步告诉我…"), send: tutor.send) { sources in Task { await draft.add(sources) } }
                    .fixedSize(horizontal: false, vertical: true)
                if !draft.files.isEmpty || draft.importing > 0 { DraftFiles() }
                GlassGroup {
                    HStack(spacing: 8) {
                        attach
                        ModelButton()
                        Spacer(minLength: 8)
                        if study.live {
                            round("mic", tr("直接提问")) { study.listen() }.disabled(!study.microphone.isOn)
                        } else {
                            round("camera", tr("开始学习")) { study.begin() }
                        }
                        sendButton
                    }
                }
            }
            .padding(.horizontal, 14).padding(.top, 14).padding(.bottom, 10)
            .opacity(study.listening ? 0 : dropping ? 0.15 : 1)
            .disabled(study.listening)
            .accessibilityHidden(study.listening)
            .overlay {
                if dropping { Label(tr("松开以添加附件"), systemImage: "plus").font(.system(size: 16, weight: .medium)).foregroundStyle(Color.brandBlue) }
                if study.listening { ListenLayer() }
            }
            .glass(cornerRadius: 28)
            .background {
                if glows { EdgeLight(radius: 28, still: reduceMotion || settings.preferences.motion == "reduce").padding(-EdgeLight.reach) }
            }
            MeterRow().padding(.horizontal, 8)
        }
        .frame(maxWidth: 740)
        .padding(.horizontal, study.live ? 12 : 24)
    }
    private func round(_ symbol: String, _ label: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) { Image(systemName: symbol).font(.system(size: 14, weight: .medium)).frame(width: 32, height: 32).contentShape(Circle()) }
            .buttonStyle(.plain)
            .glass(in: Circle(), interactive: true)
            .help(label).accessibilityLabel(label)
    }
    private var attach: some View {
        Button { attaching.toggle() } label: { Image(systemName: "plus").font(.system(size: 15, weight: .medium)).frame(width: 32, height: 32).contentShape(Circle()) }
            .buttonStyle(.plain)
            .glass(in: Circle(), interactive: true)
            .disabled(!draft.acceptsFiles)
            .help(tr("添加图片、PDF 或文本文件"))
            .accessibilityLabel(tr("添加图片或文件"))
            .popover(isPresented: $attaching, arrowEdge: .top) {
                VStack(spacing: 2) {
                    source("图片", "photo", images: true)
                    source("文件", "doc", images: false)
                }
                .padding(8).frame(width: 150)
                .modifier(Shared())
            }
    }
    private func source(_ name: String, _ symbol: String, images: Bool) -> some View {
        PanelRow {
            attaching = false
            // The file dialog cannot open while the popover is still closing.
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) { draft.pick(images: images) }
        } label: { Label { Text(tr(name)) } icon: { Image(systemName: symbol).frame(width: 20) } }
    }
    private var sendButton: some View {
        // While StudyPal answers, or reads aloud with nothing new to send, this button stops it.
        let stopping = tutor.pending || tutor.speaking && draft.isEmpty
        let label = tr(stopping ? "停止回答" : "发送消息")
        return Button { stopping ? tutor.stop() : tutor.send() } label: {
            Image(systemName: stopping ? "stop.fill" : "arrow.up").font(.system(size: 14, weight: .bold)).frame(width: 20, height: 20)
        }
        .circular()
        .controlSize(.large)
        .glassButton(prominent: true)
        .disabled(!stopping && (draft.isEmpty || draft.importing > 0))
        .help(label)
        .accessibilityLabel(label)
    }
}

#if DEBUG
struct ChatView_Previews: PreviewProvider {
    static var previews: some View {
        let chat = Chat(project: nil)
        chat.messages = [
            ChatMessage(body: ["role": "user", "text": "f(x) = x² − 2x 在 [0, 3] 上的最大值和最小值怎么求？"]),
            ChatMessage(body: ["role": "assistant", "text": "在 $[0,3]$ 上，$f(x)=x^2-2x$ 开口向上。\n\n1. **先算顶点**：$f(1)=-1$\n2. **别漏端点**：$f(0)=0$"]),
        ]
        return ChatView(chat: chat).modifier(Shared()).frame(width: 760, height: 560)
    }
}
#endif
