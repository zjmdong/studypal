import SwiftUI

struct MainView: View {
    @EnvironmentObject private var library: Library
    var body: some View {
        NavigationSplitView {
            SidebarView().navigationSplitViewColumnWidth(min: 220, ideal: 270, max: 380)
        } detail: {
            Group {
                switch library.board {
                case .memory: LaterView(title: tr("记忆"), symbol: "bookmark")
                case .files: LaterView(title: tr("文件"), symbol: "doc")
                default: ChatView(chat: library.current).id(library.current.id)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Color(nsColor: .studyBackground))
        }
        .overlay(alignment: .bottom) { ToastView() }
    }
}

/// Stands in for a page that is still to be built.
private struct LaterView: View {
    let title: String, symbol: String
    var body: some View {
        VStack(spacing: 10) {
            Image(systemName: symbol).font(.system(size: 34)).foregroundStyle(.tertiary)
            Text(title).font(.title2.weight(.semibold))
            Text(verbatim: Language.isEnglish ? "Not built yet in this preview." : "这个预览版还没有做到这一页。").foregroundStyle(.secondary)
        }
        .navigationTitle(title)
    }
}

private struct ToastView: View {
    @EnvironmentObject private var library: Library
    var body: some View {
        ZStack {
            if let toast = library.toast {
                HStack(spacing: 14) {
                    Text(uiError(toast.text)).lineLimit(3)
                    if let action = toast.action {
                        Button(tr(toast.label)) {
                            library.toast = nil
                            action()
                        }
                        .buttonStyle(.borderless)
                        .tint(.brandBlue)
                    }
                }
                .padding(.horizontal, 18).padding(.vertical, 11)
                .glass(cornerRadius: 20)
                .padding(.bottom, 26)
                .transition(.move(edge: .bottom).combined(with: .opacity))
                .task(id: toast.id) {
                    try? await Task.sleep(nanoseconds: toast.action == nil ? 2_600_000_000 : 6_000_000_000)
                    if !Task.isCancelled { library.toast = nil }
                }
                .accessibilityElement(children: .contain)
            }
        }
        .animation(.easeOut(duration: 0.2), value: library.toast?.id)
    }
}
