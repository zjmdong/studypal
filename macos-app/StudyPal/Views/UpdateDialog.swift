import SwiftUI

struct UpdateDialog: View {
    @ObservedObject private var updates = AppModel.shared.updates
    var body: some View {
        DialogBox(title: tr("发现新版本 {version}", ["version": updates.notice?.version ?? ""]), width: 460) {
            if updates.phase == .offer, let notes = updates.notice?.notes, !notes.isEmpty {
                ScrollView { RichTextView(text: notes, size: 14).frame(maxWidth: .infinity, alignment: .leading) }
                    .frame(height: 240)
            }
            if !status.isEmpty {
                Text(status).foregroundStyle(updates.phase == .offer ? Color.red : .secondary)
                    .fixedSize(horizontal: false, vertical: true).textSelection(.enabled)
            }
            if updates.phase == .downloading {
                ProgressView(value: updates.total.map { min(1, updates.received / max(1, $0)) })
                    .id(updates.total == nil).progressViewStyle(.linear).accessibilityLabel(tr("下载进度"))
            }
        } buttons: {
            if updates.phase == .offer {
                Button(tr("跳过此版本")) { updates.skip() }.glassButton()
            }
            Spacer()
            if updates.phase == .downloading {
                Button(tr("取消下载")) { updates.dismiss() }.keyboardShortcut(.cancelAction).glassButton()
            } else {
                Button(tr("稍后")) { updates.dismiss() }.keyboardShortcut(.cancelAction).glassButton().disabled(updates.phase == .installing)
            }
            if updates.phase == .offer {
                Button(tr("立即更新")) { updates.download() }.keyboardShortcut(.defaultAction).glassButton(prominent: true)
            }
            if updates.phase == .verified || updates.phase == .installing {
                Button(tr("安装并重启")) { updates.install() }.keyboardShortcut(.defaultAction).glassButton(prominent: true).disabled(updates.phase == .installing)
            }
        }
        .interactiveDismissDisabled()
    }
    private var status: String {
        switch updates.phase {
        case .downloading:
            return tr("正在从 {source} 下载 · {size} MB", ["source": Updates.name(of: updates.from), "size": String(format: "%.1f", updates.received / 1_048_576)])
        case .verified, .installing: return tr("安装包已验证。安装后会重新打开 StudyPal。")
        default: return updates.failure.isEmpty ? "" : tr("更新失败 · {detail}", ["detail": updates.failure])
        }
    }
}
