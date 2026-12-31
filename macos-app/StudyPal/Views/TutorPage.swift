import SwiftUI

/// How StudyPal teaches: the student's own wishes, and profiles with a system prompt each.
struct TutorPage: View {
    @EnvironmentObject private var draft: SettingsDraft
    @State private var naming = false
    @State private var showsAll = false
    var body: some View {
        Form {
            Section(tr("我的学习偏好")) {
                editor($draft.values.preferences, "我的学习偏好", limit: 1600, height: 52, prompt: "例如：先举例，再给公式。所有配置共用。")
            }
            Section {
                Picker(tr("辅导配置"), selection: $draft.values.configName) {
                    ForEach(draft.values.configs, id: \.name) { Text(draft.shownName($0.name)).tag($0.name) }
                }
                VStack(alignment: .leading, spacing: 6) {
                    Text(tr("系统提示词"))
                    editor($draft.prompt, "系统提示词", limit: 12_000, height: 170)
                }
            } footer: {
                GlassGroup {
                    HStack(spacing: 8) {
                        Spacer()
                        Button { draft.deleteProfile() } label: { Label(tr("删除配置"), image: "trash") }.disabled(draft.values.configs.count < 2).glassButton()
                        Button { naming = true } label: { Label(tr("新增配置"), image: "plus") }.glassButton()
                    }
                }
            }
            Section {
                DisclosureGroup(tr("查看发送给模型的完整提示词"), isExpanded: $showsAll) {
                    ScrollView {
                        Text(verbatim: draft.fullPrompt).font(.brand(.callout)).textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading)
                    }
                    .frame(height: 150)
                }
            }
        }
        .formStyle(.grouped).scrollContentBackground(.hidden)
        .sheet(isPresented: $naming) { ProfileNameDialog().modifier(Shared()) }
    }
    private func editor(_ text: Binding<String>, _ label: String, limit: Int, height: CGFloat, prompt: String = "") -> some View {
        TextEditor(text: Binding { text.wrappedValue } set: { text.wrappedValue = $0.count > limit ? String($0.prefix(limit)) : $0 })
            .font(.brand(.body)).scrollContentBackground(.hidden)
            .frame(height: height)
            .overlay(alignment: .topLeading) {
                if text.wrappedValue.isEmpty, !prompt.isEmpty { Text(tr(prompt)).foregroundStyle(.tertiary).padding(.leading, 5).allowsHitTesting(false) }
            }
            .accessibilityLabel(tr(label))
    }
}

private struct ProfileNameDialog: View {
    @EnvironmentObject private var draft: SettingsDraft
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var problem = ""
    @FocusState private var focused: Bool
    var body: some View {
        DialogBox(title: tr("新增辅导配置"), width: 360) {
            TextField("", text: $name)
                .textFieldStyle(.roundedBorder).focused($focused)
                .onChange(of: name) { if $0.count > 48 { name = String($0.prefix(48)) } }
                .accessibilityLabel(tr("新增辅导配置"))
            if !problem.isEmpty { Text(tr(problem)).font(.brand(.callout)).foregroundStyle(.red) }
        } buttons: {
            Spacer()
            Button(tr("取消")) { dismiss() }.keyboardShortcut(.cancelAction).glassButton()
            Button(tr("确定")) {
                if let wrong = draft.addProfile(name) { problem = wrong } else { dismiss() }
            }
            .keyboardShortcut(.defaultAction).glassButton(prominent: true)
        }
        .onAppear { focused = true }
    }
}
