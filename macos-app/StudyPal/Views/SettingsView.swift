import SwiftUI

/// The first few settings. The other pages follow.
struct SettingsView: View {
    @EnvironmentObject private var settings: AppSettings
    var body: some View {
        Form {
            Picker(tr("界面语言"), selection: $settings.preferences.language) {
                Text(verbatim: "简体中文").tag("zh-CN")
                Text(verbatim: "English").tag("en")
            }
            Picker(tr("外观"), selection: $settings.preferences.theme) {
                Text(tr("跟随系统")).tag("system")
                Text(tr("浅色")).tag("light")
                Text(tr("深色")).tag("dark")
            }
            Picker(tr("动态效果"), selection: $settings.preferences.motion) {
                Text(tr("跟随系统")).tag("system")
                Text(tr("减少动态效果")).tag("reduce")
            }
        }
        .formStyle(.grouped)
        .frame(width: 460, height: 220)
    }
}
