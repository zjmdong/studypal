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
        .overlay(alignment: .top) { ToastView() }
        .background(PlainTitlebar())
    }
}

/// Content softens below the toolbar instead of ending at a line.
private struct PlainTitlebar: NSViewRepresentable {
    final class Probe: NSView {
        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            window?.titlebarSeparatorStyle = .none
        }
    }
    func makeNSView(context: Context) -> Probe { Probe() }
    func updateNSView(_ view: Probe, context: Context) {}
}

/// Every dialog opens inside the main window.
struct Dialogs: ViewModifier {
    @ObservedObject private var settings = AppModel.shared.dialog
    @ObservedObject private var space = AppModel.shared.tutor.space
    @State private var room = CGSize(width: 820, height: 600)
    func body(content: Content) -> some View {
        content
            .background(GeometryReader { box in Color.clear.onAppear { room = box.size }.onChange(of: box.size) { room = $0 } })
            .sheet(isPresented: Binding { settings.page != nil } set: { if !$0 { settings.close() } }) {
                SettingsView().frame(width: min(820, room.width - 40), height: min(600, room.height - 24)).modifier(Shared())
            }
            // The settings show it themselves while they are open.
            .sheet(item: Binding { settings.page == nil ? space.question : nil } set: { space.question = $0 }) { CleanDialog(question: $0).modifier(Shared()) }
    }
}

/// Stands in for a page that is still to be built.
struct LaterView: View {
    let title: String, symbol: String
    var body: some View {
        VStack(spacing: 10) {
            Image(systemName: symbol).font(.system(size: 34)).foregroundStyle(.tertiary)
            Text(title).font(.title2.weight(.semibold))
            Text(verbatim: Language.isEnglish ? "Not built yet in this preview." : "这个预览版还没有做到这一页。").foregroundStyle(.secondary)
        }
        .toolbarBackground(.hidden, for: .windowToolbar)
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
                .glass(in: Capsule())
                .padding(.top, 14)
                .transition(.move(edge: .top).combined(with: .opacity))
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
