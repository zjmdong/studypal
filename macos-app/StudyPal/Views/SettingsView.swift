import SwiftUI

/// The settings dialog inside the main window. Nothing changes until it is saved.
struct SettingsView: View {
    @EnvironmentObject private var draft: SettingsDraft
    var body: some View {
        HStack(spacing: 0) {
            VStack(alignment: .leading, spacing: 2) {
                Text(tr("设置")).font(.title2.weight(.semibold)).padding(.horizontal, 10).padding(.bottom, 10)
                ForEach(SettingsPage.allCases) { page in
                    Button { draft.page = page } label: {
                        Label { Text(page.title) } icon: { Image(systemName: page.symbol).frame(width: 18) }
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(.horizontal, 10).frame(height: 32)
                            .foregroundStyle(page == draft.page ? Color.brandBlue : .primary)
                            .background(page == draft.page ? Color.brandBlue.opacity(0.14) : .clear, in: Capsule())
                            .contentShape(Capsule())
                    }
                    .buttonStyle(.plain)
                    .accessibilityAddTraits(page == draft.page ? .isSelected : [])
                }
                Spacer()
            }
            .padding(12).padding(.top, 6)
            .frame(width: 184)
            .glass(cornerRadius: 20)
            .padding([.leading, .vertical], 12)
            VStack(spacing: 0) {
                HStack {
                    Text(draft.page?.title ?? "").font(.title3.weight(.semibold))
                    Spacer()
                    CloseButton(label: tr("关闭设置")) { draft.close() }
                }
                .padding(.horizontal, 20).padding(.top, 16)
                page.frame(maxWidth: .infinity, maxHeight: .infinity)
                HStack(spacing: 8) {
                    if !draft.note.isEmpty {
                        Label(draft.note, systemImage: draft.saved ? "checkmark" : "exclamationmark.circle").font(.callout)
                            .foregroundStyle(draft.saved ? Color.secondary : .red).lineLimit(2)
                    }
                    Spacer()
                    GlassGroup {
                        HStack(spacing: 8) {
                            Button(tr("取消")) { draft.close() }.glassButton()
                            Button(tr("保存设置")) { draft.save() }.keyboardShortcut(.defaultAction).disabled(draft.saving).glassButton(prominent: true)
                        }
                    }
                    .controlSize(.large)
                }
                .padding(.horizontal, 20).padding(.bottom, 16).padding(.top, 8)
            }
        }
    }
    @ViewBuilder private var page: some View {
        switch draft.page {
        case .general: GeneralPage()
        case .voice: VoicePage()
        case .api: ServicePage()
        case let page?: LaterView(title: page.title, symbol: page.symbol)
        case nil: Color.clear
        }
    }
}

private struct PageNote: View {
    let text: String
    var body: some View { Text(tr(text)).font(.callout.weight(.regular)).foregroundStyle(.secondary) }
}

private struct GeneralPage: View {
    @EnvironmentObject private var draft: SettingsDraft
    var body: some View {
        Form {
            Picker(tr("界面语言"), selection: $draft.values.language) {
                Text(verbatim: "简体中文").tag("zh-CN")
                Text(verbatim: "English").tag("en")
            }
            Picker(tr("外观"), selection: $draft.values.theme) {
                Text(tr("跟随系统")).tag("system")
                Text(tr("浅色")).tag("light")
                Text(tr("深色")).tag("dark")
            }
            Picker(tr("动态效果"), selection: $draft.values.motion) {
                Text(tr("跟随系统偏好")).tag("system")
                Text(tr("减少动效")).tag("reduce")
            }
            TextField(tr("本地昵称"), text: $draft.values.nickname, prompt: Text(tr("本地用户")))
                .onChange(of: draft.values.nickname) { if $0.count > 24 { draft.values.nickname = String($0.prefix(24)) } }
        }
        .formStyle(.grouped).scrollContentBackground(.hidden)
    }
}

private struct VoicePage: View {
    @EnvironmentObject private var draft: SettingsDraft
    var body: some View {
        let voices = Providers.voices(draft.api(.tts))
        Form {
            Section {
                Picker(tr("音色"), selection: Binding { draft.customVoice ? "custom" : draft.values.voice } set: { draft.setVoice($0) }) {
                    Text(tr("服务默认")).tag("")
                    ForEach(voices, id: \.0) { Text(tr($0.1)).tag($0.0) }
                    if !draft.customVoice, !draft.values.voice.isEmpty, !voices.contains(where: { $0.0 == draft.values.voice }) {
                        Text(tr("{name}（已选）", ["name": draft.values.voice])).tag(draft.values.voice)
                    }
                    Text(tr("自定义音色…")).tag("custom")
                }
                if draft.customVoice { TextField(tr("兼容服务音色 ID"), text: $draft.values.voice) }
                Picker(tr("朗读语调"), selection: $draft.values.emotion) {
                    ForEach(["自然", "轻快", "沉稳"], id: \.self) { Text(tr($0)).tag($0) }
                }
                LabeledContent(tr("语速")) {
                    Slider(value: Binding { draft.values.rate } set: { draft.values.rate = ($0 * 10).rounded() / 10 }, in: 0.6...1.6).labelsHidden().accessibilityLabel(tr("语速"))
                    Text(verbatim: String(format: "%.1f×", draft.values.rate)).monospacedDigit().frame(width: 44, alignment: .trailing)
                }
                LabeledContent(tr("音量")) {
                    Slider(value: Binding { draft.values.volume } set: { draft.values.volume = ($0 / 5).rounded() * 5 }, in: 0...100).labelsHidden().accessibilityLabel(tr("音量"))
                    Text(verbatim: "\(Int(draft.values.volume))%").monospacedDigit().frame(width: 44, alignment: .trailing)
                }
                Toggle(tr("朗读文字聊天回复"), isOn: $draft.values.speak)
            } header: { PageNote(text: "选择小派的声音，试听当前的语速和音量。") } footer: {
                HStack {
                    Text(draft.voiceFeedback).foregroundStyle(.secondary)
                    Spacer()
                    Button { draft.preview() } label: { Label(tr("试听音色"), systemImage: "speaker.wave.2") }.glassButton()
                }
            }
        }
        .formStyle(.grouped).scrollContentBackground(.hidden)
    }
}

private struct ServicePage: View {
    @EnvironmentObject private var draft: SettingsDraft
    var body: some View {
        let api = draft.api(draft.service)
        Form {
            Section {
                Picker(tr("服务"), selection: $draft.service) {
                    Text(tr("对话模型")).tag(Service.chat)
                    Text(tr("语音识别")).tag(Service.asr)
                    Text(tr("语音合成")).tag(Service.tts)
                }
                Picker(tr(draft.service == .chat ? "模型服务提供商" : "语音服务提供商"), selection: Binding { draft.provider } set: { draft.setProvider($0) }) {
                    if draft.service == .chat { ForEach(Providers.chat, id: \.id) { Text(tr($0.name)).tag($0.id) } }
                    else { ForEach(Providers.speech, id: \.id) { Text(tr($0.name)).tag($0.id) } }
                }
                TextField(tr("请求地址（也可填写 Base URL）"), text: Binding { api.url } set: { draft.setURL($0) }, prompt: Text(verbatim: Preferences.official))
                model(api)
                HStack {
                    let key = Binding { draft.key } set: { draft.setKey($0) }
                    if draft.revealed { TextField(tr("API Key"), text: key, prompt: Text(tr("输入 API Key"))) }
                    else { SecureField(tr("API Key"), text: key, prompt: Text(tr("输入 API Key"))) }
                    let label = tr(draft.revealed ? "隐藏密钥" : "显示密钥")
                    Button { draft.showKey(reveal: !draft.revealed) } label: { Image(systemName: draft.revealed ? "eye.slash" : "eye") }
                        .buttonStyle(.borderless).help(label).accessibilityLabel(label)
                }
            } header: { PageNote(text: "默认使用 DeepSeek。保存设置后，密钥将按服务保存在 macOS 钥匙串中。") } footer: {
                HStack {
                    Text(draft.apiFeedback).foregroundStyle(.secondary).textSelection(.enabled)
                    Spacer()
                    Button { draft.test() } label: { Label(tr("测试连接"), systemImage: "checkmark") }.glassButton()
                }
            }
        }
        .formStyle(.grouped).scrollContentBackground(.hidden)
    }
    @ViewBuilder private func model(_ api: ServiceEndpoint) -> some View {
        let binding = Binding { draft.api(draft.service).model } set: { draft.setModel($0) }
        if draft.service == .chat, draft.provider == "opencode" {
            HStack {
                Picker(tr("模型"), selection: binding) {
                    if !draft.goModels.contains(where: { $0.id == api.model }) { Text(tr("{name}（已选）", ["name": api.model])).tag(api.model) }
                    ForEach(draft.goModels) { Text($0.image ? $0.name : $0.name + " · " + tr("只能看文字")).tag($0.id) }
                }
                Button { draft.loadGoModels(force: true) } label: { Image(systemName: "arrow.clockwise") }
                    .buttonStyle(.borderless).help(tr("刷新模型列表")).accessibilityLabel(tr("刷新模型列表"))
            }
            Text(draft.goNote).font(.callout).foregroundStyle(.secondary)
        } else if draft.builtIn {
            LabeledContent(tr("模型名称")) { Text(verbatim: "DeepSeek " + draft.service.rawValue.uppercased()) + Text(tr("（服务内置）")) }
        } else {
            TextField(tr(draft.service == .asr && api.provider == "doubao" ? "资源 ID" : "模型名称"), text: binding, prompt: Text(tr("服务的模型标识")))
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
