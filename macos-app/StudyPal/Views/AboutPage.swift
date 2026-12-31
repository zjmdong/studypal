import SwiftUI

private let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? ""

struct UpdatePage: View {
    @EnvironmentObject private var draft: SettingsDraft
    @ObservedObject private var updates = AppModel.shared.updates
    var body: some View {
        Form {
            Section {
                LabeledContent(tr("当前版本")) { Text(verbatim: version) }
                Toggle(tr("自动检查更新"), isOn: $draft.values.updateAutomatic)
                Picker(tr("更新源"), selection: $draft.values.updateSource) {
                    Text(tr("自动选择")).tag("auto")
                    Text(verbatim: "GitHub").tag("github")
                    Text(verbatim: "Cloudflare").tag("cloudflare")
                }
            } footer: {
                HStack(alignment: .firstTextBaseline) {
                    if updates.checking { ProgressView().controlSize(.small) }
                    Text(updates.resultText).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                    Spacer()
                    Button(tr("检查更新")) { Task { await updates.check(automatic: false, source: draft.values.updateSource) } }
                        .disabled(updates.checking || updates.phase != .idle).glassButton()
                }
            }
        }
        .formStyle(.grouped).scrollContentBackground(.hidden)
    }
}

struct AboutPage: View {
    @EnvironmentObject private var draft: SettingsDraft
    var body: some View {
        Form {
            Section {
                VStack(spacing: 6) {
                    Image(nsImage: Brand.loop).resizable().scaledToFit().frame(height: 84).accessibilityHidden(true)
                    Text(verbatim: "StudyPal").font(.brand(.title2, .semibold))
                    Text(tr("指着那一步，开口问，就讲这一步。"))
                    Text(tr("会看纸面的无感多模态 AI 学习伙伴，陪你在纸上做题。")).font(.brand(.callout)).foregroundStyle(.secondary)
                }
                .multilineTextAlignment(.center)
                .frame(maxWidth: .infinity).padding(.vertical, 8)
            }
            Section {
                LabeledContent(tr("版本")) { Text(verbatim: tr("macOS 桌面版") + " " + version).textSelection(.enabled) }
                LabeledContent("GitHub") {
                    Link("github.com/zjmdong/studypal", destination: URL(string: "https://github.com/zjmdong/studypal")!).foregroundStyle(Color.brandBlue)
                }
            }
            Section {
                LabeledContent {
                    Button(tr("导出诊断日志")) { draft.exportDiagnostics() }.disabled(draft.exporting).glassButton()
                } label: {
                    Text(tr("诊断日志"))
                    Text(tr("只记录各模块的运行情况与 CPU、内存占用，不含对话内容、照片、录音和密钥。"))
                }
            }
        }
        .formStyle(.grouped).scrollContentBackground(.hidden)
    }
}
