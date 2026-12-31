import SwiftUI

struct MainView: View {
    @EnvironmentObject private var library: Library
    @ObservedObject private var developer = AppModel.shared.developer
    var body: some View {
        NavigationSplitView {
            SidebarView().navigationSplitViewColumnWidth(min: 220, ideal: 270, max: 380)
        } detail: {
            Group {
                switch library.board {
                case .memory: MemoryBoard()
                case .files: FileBoard()
                default: ChatView(chat: library.current).id(library.current.id)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Color(nsColor: .studyBackground))
            .background(SteadySidebar())
            .toolbar {
                ToolbarItem {
                    if developer.enabled {
                        Button { developer.isOpen = true } label: { Label(tr("开发者面板"), image: "tool") }.help(tr("开发者面板"))
                    }
                }
            }
        }
        .overlay(alignment: .top) { ToastView() }
        .background(PlainTitlebar())
        .background(BrandedSearch())
    }
}

/// The conversation makes room while the sidebar opens. By default macOS keeps its width and wants a wider window
/// instead, which SwiftUI does not allow: everything slid out at the right and jumped back at the end, and the toolbar
/// put its buttons away meanwhile.
private struct SteadySidebar: NSViewRepresentable {
    final class Probe: NSView {
        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            var view: NSView? = self
            while let next = view, !(next is NSSplitView) { view = next.superview }
            ((view as? NSSplitView)?.delegate as? NSSplitViewController)?.splitViewItems.first?.collapseBehavior = .useConstraints
        }
    }
    func makeNSView(context: Context) -> Probe { Probe() }
    func updateNSView(_ view: Probe, context: Context) {}
}

/// The search field comes from the system. It gets our icon and font.
private struct BrandedSearch: NSViewRepresentable {
    final class Probe: NSView {
        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            DispatchQueue.main.async { [weak self] in self?.dress() }
        }
        func dress() {
            guard let window else { return }
            func fields(_ view: NSView) -> [NSSearchField] { (view as? NSSearchField).map { [$0] } ?? view.subviews.flatMap(fields) }
            for field in window.contentView?.superview.map(fields) ?? [] {
                field.font = .brand(field.font?.pointSize ?? 13)
                (field.cell as? NSSearchFieldCell)?.searchButtonCell?.image = NSImage(named: "search")
            }
        }
    }
    func makeNSView(context: Context) -> Probe { Probe() }
    func updateNSView(_ view: Probe, context: Context) { view.dress() }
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

extension View {
    /// Hides the title on screen. The window keeps its name for the Window menu and VoiceOver.
    @ViewBuilder func hidesTitle() -> some View {
        if #available(macOS 15, *) { toolbar(removing: .title) } else { background(TitleHider()) }
    }
}
private struct TitleHider: NSViewRepresentable {
    final class Probe: NSView {
        override func viewWillMove(toWindow new: NSWindow?) {
            window?.titleVisibility = .visible
            new?.titleVisibility = .hidden
        }
    }
    func makeNSView(context: Context) -> Probe { Probe() }
    func updateNSView(_ view: Probe, context: Context) {}
}

/// Every dialog opens inside the main window.
struct Dialogs: ViewModifier {
    @ObservedObject private var settings = AppModel.shared.dialog
    @ObservedObject private var space = AppModel.shared.tutor.space
    @ObservedObject private var library = AppModel.shared.library
    @ObservedObject private var developer = AppModel.shared.developer
    @ObservedObject private var updates = AppModel.shared.updates
    @State private var room = CGSize(width: 820, height: 600)
    func body(content: Content) -> some View {
        content
            .background(GeometryReader { box in Color.clear.onAppear { room = box.size }.onChange(of: box.size) { room = $0 } })
            .sheet(isPresented: Binding { settings.page != nil } set: { if !$0 { settings.close() } }) {
                SettingsView().frame(width: min(820, room.width - 40), height: min(600, room.height - 24)).modifier(Shared())
            }
            // The settings show it themselves while they are open.
            .sheet(item: Binding { settings.page == nil ? space.question : nil } set: { space.question = $0 }) { CleanDialog(question: $0).modifier(Shared()) }
            .sheet(isPresented: Binding { settings.page == nil && !developer.isOpen && updates.asks } set: { _ in }) { UpdateDialog().modifier(Shared()) }
            .sheet(isPresented: $developer.isOpen) { DeveloperPanel(developer: developer).modifier(Shared()) }
            .alert(library.question?.title ?? "", isPresented: Binding { library.question != nil } set: { if !$0 { library.question = nil } }, presenting: library.question) { question in
                Button(question.ok, role: question.danger ? .destructive : nil, action: question.action)
                if let cancel = question.cancel { Button(cancel, role: .cancel) {} }
            } message: { Text($0.detail) }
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
