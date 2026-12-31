import SwiftUI

/// A chat on its way to another project. While it is dragged, one view above the list takes the drag
/// and draws the target. The list's own drop marks come and go with every redraw of its rows.
@MainActor final class ChatDrag: ObservableObject {
    static let shared = ChatDrag()
    /// The project under the pointer.
    @Published fileprivate(set) var over: String?
    private var layer: DropLayer?
    var active: Bool { layer != nil }
    private(set) var chat: String?
    /// Where the rows of the projects were when they last said so, and how far the list was scrolled then.
    fileprivate var rows: [RowPlace: (box: CGRect, scrolled: CGFloat, view: UUID)] = [:]
    fileprivate weak var list: NSOutlineView?
    /// A test has no real button to hold.
    var held: () -> Bool = { NSEvent.pressedMouseButtons & 1 == 1 || CGEventSource.buttonState(.hidSystemState, button: .left) }

    func lift(_ id: String) -> String {
        chat = id
        DispatchQueue.main.async { self.start() }
        return id
    }
    fileprivate func findList() {
        guard list?.window == nil else { return }
        func search(_ view: NSView) -> NSOutlineView? { view as? NSOutlineView ?? view.subviews.lazy.compactMap(search).first }
        list = NSApp.windows.lazy.filter(\.isVisible).compactMap { $0.contentView.flatMap(search) }.first
    }
    private func start() {
        findList()
        guard !active, held(), let list, list.window != nil, let page = list.enclosingScrollView else { return }
        layer = DropLayer(over: page, list)
        // The open chat keeps one quiet colour instead of the bright one of a list in use.
        if let window = NSApp.keyWindow, window.firstResponder is NSOutlineView { window.makeFirstResponder(nil) }
        Task {
            // AppKit tells the target about the drop shortly after the button is up.
            var up = 0
            while active, up < 4 {
                try? await Task.sleep(nanoseconds: 80_000_000)
                up = held() ? 0 : up + 1
            }
            end()
        }
    }
    func end() {
        if over != nil { over = nil }
        layer?.removeFromSuperview()
        layer = nil
    }
}
/// Tells where a row of a project is.
private struct RowPlace: Hashable {
    let project: String
    /// None for the line of the project itself, "" for the note in an empty one.
    var chat: String?
}
private struct RowMark: ViewModifier {
    let row: RowPlace
    @State private var view = UUID()
    init(project: String, chat: String? = nil) { row = RowPlace(project: project, chat: chat) }
    func body(content: Content) -> some View {
        content.background(GeometryReader { place in
            let box = place.frame(in: .global)
            Color.clear.onAppear { note(box) }.onChange(of: box, perform: note).onChange(of: row) { _ in note(box) }.onDisappear {
                // The list may have drawn the row anew before it takes the old one away.
                if ChatDrag.shared.rows[row]?.view == view { ChatDrag.shared.rows[row] = nil }
            }
        })
    }
    private func note(_ box: CGRect) {
        let drag = ChatDrag.shared
        drag.findList()
        drag.rows[row] = (box, drag.list?.enclosingScrollView?.contentView.bounds.minY ?? 0, view)
    }
}
/// Lies over the list while a chat is dragged. It is no SwiftUI view: whatever the list redraws, this stays.
private final class DropLayer: NSView {
    private let library = AppModel.shared.library
    private let source = CALayer(), target = CALayer()
    private var opening: Task<Void, Never>?
    private var drag: ChatDrag { .shared }
    override var isFlipped: Bool { true }

    /// The project of the dragged chat, which has nothing to gain from a drop.
    private var owner: String? { drag.chat.flatMap { library.chats[$0] }.flatMap(library.owner)?.id }

    private let list: NSOutlineView
    init(over page: NSScrollView, _ list: NSOutlineView) {
        self.list = list
        super.init(frame: page.bounds)
        autoresizingMask = [.width, .height]
        wantsLayer = true
        for part in [source, target] {
            part.cornerRadius = 9
            part.cornerCurve = .continuous
            part.opacity = 0
            layer?.addSublayer(part)
        }
        target.borderWidth = 2
        registerForDraggedTypes([.string, .init("public.text"), .init("public.data"), .init("public.item")])
        page.addSubview(self)
        paint()
        lay(source, rows().first { $0.row.chat != nil && $0.row.chat == drag.chat }?.box)
    }
    required init?(coder: NSCoder) { nil }

    private func rows() -> [(row: RowPlace, box: CGRect)] {
        guard let page = window?.contentView else { return [] }
        let scrolled = list.enclosingScrollView?.contentView.bounds.minY ?? 0
        return drag.rows.compactMap { row, at in
            let folded = library.folded.contains(row.project)
            if let chat = row.chat, folded || !chat.isEmpty && library.chats[chat].flatMap(library.owner)?.id != row.project { return nil }
            // SwiftUI counts from the top of the window. The list knows the whole height of the row,
            // so that no gap between rows belongs to nobody.
            let y = at.box.midY + at.scrolled - scrolled, middle = NSPoint(x: at.box.midX, y: page.isFlipped ? y : page.bounds.height - y)
            let index = list.row(at: list.convert(middle, from: page))
            guard index >= 0 else { return nil }
            let box = convert(list.rect(ofRow: index), from: list)
            return (row, CGRect(x: 10, y: box.minY, width: bounds.width - 20, height: box.height))
        }
    }
    private func paint() {
        effectiveAppearance.performAsCurrentDrawingAppearance {
            source.backgroundColor = NSColor.windowBackgroundColor.withAlphaComponent(0.55).cgColor
            target.backgroundColor = NSColor.studyBrand.withAlphaComponent(0.28).cgColor
            target.borderColor = NSColor.studyBrand.cgColor
        }
    }
    override func viewDidChangeEffectiveAppearance() { paint() }
    private func lay(_ part: CALayer, _ box: CGRect?) {
        CATransaction.begin()
        CATransaction.setAnimationDuration(0.14)
        if let box, part.frame != box {
            // It fades in where it belongs, and only slides from one place to the next.
            CATransaction.setDisableActions(part.opacity == 0)
            part.frame = box
            CATransaction.setDisableActions(false)
        }
        part.opacity = box == nil ? 0 : 1
        CATransaction.commit()
    }
    private func aim(_ info: NSDraggingInfo) -> NSDragOperation {
        let at = convert(info.draggingLocation, from: nil)
        scrollAtEdge(at)
        let rows = rows()
        let over = bounds.contains(at) ? rows.first { $0.box.minY <= at.y && at.y < $0.box.maxY }?.row.project : nil
        let fits = over != nil && over != owner
        lay(source, rows.first { $0.row.chat != nil && $0.row.chat == drag.chat }?.box)
        lay(target, !fits ? nil : rows.filter { $0.row.project == over }.map(\.box).reduce(CGRect?.none) { $0?.union($1) ?? $1 })
        if drag.over != over {
            drag.over = over
            opening?.cancel()
            // Waiting over a folded project opens it.
            if fits, let over, library.folded.contains(over) {
                opening = Task { [library] in
                    try? await Task.sleep(nanoseconds: 600_000_000)
                    if !Task.isCancelled, ChatDrag.shared.over == over { library.setFolded(over, false) }
                }
            }
        }
        // "Move" shows no plus sign at the pointer: nothing is copied.
        return fits ? [.move, .generic, .copy].first { info.draggingSourceOperationMask.contains($0) } ?? [] : []
    }
    /// The list scrolls when the pointer waits at its upper or lower edge.
    private func scrollAtEdge(_ at: CGPoint) {
        guard let list = superview as? NSScrollView, let page = list.documentView else { return }
        let clip = list.contentView, inset = list.contentInsets
        let step: CGFloat = at.y < inset.top + 20 ? -8 : at.y > bounds.height - inset.bottom - 20 ? 8 : 0
        var to = clip.bounds.origin
        to.y = min(max(to.y + step, -inset.top), max(-inset.top, page.frame.height + inset.bottom - clip.bounds.height))
        guard step != 0, to != clip.bounds.origin else { return }
        clip.scroll(to: to)
        list.reflectScrolledClipView(clip)
    }
    override func draggingEntered(_ info: NSDraggingInfo) -> NSDragOperation { aim(info) }
    override func draggingUpdated(_ info: NSDraggingInfo) -> NSDragOperation { aim(info) }
    override func draggingExited(_ info: NSDraggingInfo?) {
        opening?.cancel()
        if drag.over != nil { drag.over = nil }
        lay(target, nil)
    }
    override func performDragOperation(_ info: NSDraggingInfo) -> Bool {
        guard aim(info) != [], let chat = drag.chat, let project = drag.over else { return false }
        opening?.cancel()
        library.move(chat, to: project)
        return true
    }
    override func concludeDragOperation(_ info: NSDraggingInfo?) { drag.end() }
    override func draggingEnded(_ info: NSDraggingInfo) { drag.end() }
}

struct SidebarView: View {
    @EnvironmentObject private var library: Library
    @EnvironmentObject private var settings: AppSettings
    @State private var naming: Naming?
    @State private var moving: ChatSummary?
    @State private var archiveOpen = false
    @State private var query = ""

    private var selection: Binding<Place?> {
        Binding { library.place } set: { place in
            // After the list has finished with the click, which it is still handling here.
            DispatchQueue.main.async {
                switch place {
                case .conversation(let id): library.open(id)
                case .chat: library.board = nil
                case .memory, .files: library.board = place
                case nil: break
                }
            }
        }
    }
    private var shown: [Project] { library.projects.filter { !$0.archived } }
    private var archived: [Project] { library.projects.filter(\.archived) }

    var body: some View {
        List(selection: selection) {
            if query.trimmingCharacters(in: .whitespaces).isEmpty { places } else { found }
        }
        .listStyle(.sidebar)
        .searchable(text: $query, placement: .sidebar, prompt: Text(tr("搜索对话")))
        .floatingBar { ProfileRow() }
        .toolbar {
            ToolbarItem {
                Button { library.newChat() } label: { Label(tr("新对话"), image: "new") }
                    .help(tr("新对话"))
            }
        }
        .sheet(item: $naming) { NameSheet(naming: $0) }
        .sheet(item: $moving) { chat in MoveSheet(chat: chat) { naming = .newProject(chat.id) } }
    }
    @ViewBuilder private var found: some View {
        let chats = library.search(query)
        Section(tr("找到的对话")) {
            if chats.isEmpty { Text(tr("没有找到相符的对话。")).font(.brand(.callout)).foregroundStyle(.secondary) }
            ForEach(chats) { ChatRow(chat: $0, naming: $naming, moving: $moving, showsProject: true).tag(Place.conversation($0.id)) }
        }
    }
    @ViewBuilder private var places: some View {
        Section {
            SideLabel(tr("记忆"), "bookmark").listItemTint(.fixed(.secondary)).tag(Place.memory)
            SideLabel(tr("文件"), "file").listItemTint(.fixed(.secondary)).tag(Place.files)
        }
        Section {
            // Not a section header: macOS folds a section away when its header is clicked.
            HStack {
                Text(tr("项目")).font(.brand(11, .semibold)).foregroundStyle(.secondary).accessibilityAddTraits(.isHeader)
                Spacer()
                Button { naming = .newProject(nil) } label: { Image("plus").frame(width: 24, height: 20).contentShape(Rectangle()) }
                    .buttonStyle(.borderless)
                    .help(tr("新建项目"))
                    .accessibilityLabel(tr("新建项目"))
            }
            .padding(.trailing, -4)
            if library.loaded, library.chats.isEmpty, library.projects.count < 2 {
                Text(tr("开始对话后，会在这里找到记录。")).font(.brand(.callout)).foregroundStyle(.secondary)
            } else {
                ForEach(shown) { ProjectGroup(project: $0, naming: $naming, moving: $moving) }
            }
        }
        if !archived.isEmpty {
            DisclosureGroup(isExpanded: $archiveOpen) {
                ForEach(archived) { project in
                    HStack {
                        Text(project.name).font(.brand(.body)).lineLimit(1)
                        Spacer()
                        Button(tr("恢复")) { library.archive(project, false) }.buttonStyle(.borderless).tint(.brandBlue)
                    }
                }
            } label: {
                SideLabel(tr("已归档的项目"), "archive").badge(archived.count)
            }
            .listItemTint(.fixed(.secondary))
        }
    }
}

/// macOS sets the font of a whole label in a sidebar, so the text has its own.
private struct SideLabel: View {
    let text: String, icon: String
    init(_ text: String, _ icon: String) { (self.text, self.icon) = (text, icon) }
    var body: some View {
        Label { Text(text).font(.brand(.body)) } icon: { Image(icon) }
    }
}

private struct ProfileRow: View {
    @EnvironmentObject private var settings: AppSettings
    @EnvironmentObject private var dialog: SettingsDraft
    var body: some View {
        Button { dialog.open() } label: { row }
            .buttonStyle(.plain)
            .glass(in: Capsule(), interactive: true)
            .help(tr("设置"))
            .padding(.horizontal, 10).padding(.vertical, 10)
    }
    private var row: some View {
        HStack(spacing: 10) {
            Text(settings.nickname.first.map(String.init) ?? tr("我"))
                .font(.brand(13, .semibold))
                .foregroundStyle(Color.brandBlue)
                .frame(width: 28, height: 28)
                .background(Color.brandBlue.opacity(0.16), in: Circle())
            Text(settings.nickname).font(.brand(.body, .medium)).lineLimit(1)
            Spacer()
            Image("settings").foregroundStyle(.secondary)
        }
        .padding(.leading, 6).padding(.trailing, 12).padding(.vertical, 6)
        .contentShape(Capsule())
    }
}

private struct ProjectGroup: View {
    let project: Project
    @Binding var naming: Naming?
    @Binding var moving: ChatSummary?
    @EnvironmentObject private var library: Library
    @State private var hovering = false

    private var open: Binding<Bool> {
        Binding { !library.folded.contains(project.id) } set: { library.setFolded(project.id, !$0) }
    }
    var body: some View {
        let chats = library.chats(in: project)
        DisclosureGroup(isExpanded: open) {
            Group {
                if chats.isEmpty {
                    Text(tr("还没有对话，可以把对话拖到这里。")).font(.brand(.callout)).foregroundStyle(.secondary).frame(maxWidth: .infinity, alignment: .leading)
                        .modifier(RowMark(project: project.id, chat: ""))
                }
                ForEach(chats) { chat in
                    ChatRow(chat: chat, naming: $naming, moving: $moving)
                        .modifier(RowMark(project: project.id, chat: chat.id))
                        .tag(Place.conversation(chat.id))
                }
            }
        } label: {
            HStack(spacing: 6) {
                SideLabel(library.name(of: project), "folder").lineLimit(1)
                Text(String(chats.count)).font(.brand(.caption1)).foregroundStyle(.secondary)
                Spacer(minLength: 0)
                MoreMenu(label: tr("{name}的操作", ["name": library.name(of: project)])) { actions }.opacity(hovering ? 1 : 0)
            }
            .contentShape(Rectangle())
            .onHover { hovering = $0 }
            .contextMenu { actions }
            .modifier(RowMark(project: project.id))
        }
        .listItemTint(.fixed(.secondary))
    }
    @ViewBuilder private var actions: some View {
        Button { library.newChat(in: project.id) } label: { Label(tr("在这里新建对话"), image: "new") }
        if !project.is_default {
            Button { naming = .project(project) } label: { Label(tr("重命名"), image: "pen") }
            Button { library.archive(project, true) } label: { Label(tr("归档"), image: "archive") }
        }
    }
}

/// A row that takes a dragged chat for its project. All rows of the project light up together,
/// and its chats step back, so that the project reads as one place.
private struct ChatRow: View {
    let chat: ChatSummary
    @Binding var naming: Naming?
    @Binding var moving: ChatSummary?
    var showsProject = false
    @EnvironmentObject private var library: Library
    @State private var hovering = false

    var body: some View {
        HStack(spacing: 6) {
            VStack(alignment: .leading, spacing: 1) {
                Text(library.title(chat)).font(.brand(.body)).lineLimit(1).truncationMode(.tail).help(library.title(chat))
                if showsProject, let project = library.owner(of: chat) {
                    Text(library.name(of: project)).font(.brand(.caption1)).foregroundStyle(.secondary).lineLimit(1)
                }
            }
            Spacer(minLength: 4)
            ZStack(alignment: .trailing) {
                Text(dayText(chat.updated)).font(.brand(.caption1)).foregroundStyle(.secondary).opacity(hovering ? 0 : 1)
                MoreMenu(label: tr("{name}的操作", ["name": library.title(chat)])) { actions }.opacity(hovering ? 1 : 0)
            }
        }
        .contentShape(Rectangle())
        .onHover { hovering = $0 }
        .contextMenu { actions }
        .draggable(ChatDrag.shared.lift(chat.id)) { Label(library.title(chat), image: "chat").padding(8) }
    }
    @ViewBuilder private var actions: some View {
        Button { naming = .chat(chat, library.title(chat)) } label: { Label(tr("重命名"), image: "pen") }
        Button { moving = chat } label: { Label(tr("移到别的项目…"), image: "folder") }
        if let project = library.owner(of: chat), !project.is_default, let home = library.defaultProject {
            Button { library.move(chat.id, to: home.id) } label: { Label(tr("移出项目"), image: "undo") }
        }
        Divider()
        Button(role: .destructive) { library.delete(chat.id) } label: { Label(tr("删除对话"), image: "trash") }
    }
}

func dayText(_ time: Int64, now: Date = Date()) -> String {
    let date = Date(timeIntervalSince1970: Double(time) / 1000), calendar = Calendar.current
    let days = calendar.dateComponents([.day], from: calendar.startOfDay(for: date), to: calendar.startOfDay(for: now)).day ?? 0
    if days <= 0 { return tr("今天") }
    if days == 1 { return tr("昨天") }
    let sameYear = calendar.isDate(date, equalTo: now, toGranularity: .year)
    let style = Date.FormatStyle(locale: Locale(identifier: Language.isEnglish ? "en-GB" : "zh-CN")).day().month(Language.isEnglish ? .abbreviated : .wide)
    return date.formatted(sameYear ? style : style.year())
}

/// What the name sheet names.
enum Naming: Identifiable {
    case newProject(String?), project(Project), chat(ChatSummary, String)
    var id: String {
        switch self {
        case .newProject: return "new"
        case .project(let p): return p.id
        case .chat(let c, _): return c.id
        }
    }
}

private struct NameSheet: View {
    let naming: Naming
    @EnvironmentObject private var library: Library
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var problem = ""
    @State private var busy = false
    @FocusState private var focused: Bool

    private var setup: (title: String, initial: String, limit: Int) {
        switch naming {
        case .newProject: return ("新建项目", "", 40)
        case .project(let project): return ("重命名项目", project.name, 40)
        case .chat(_, let title): return ("重命名对话", title, 80)
        }
    }
    var body: some View {
        DialogBox(title: tr(setup.title), width: 360) {
            TextField("", text: $name)
                .textFieldStyle(.roundedBorder)
                .focused($focused)
                .onSubmit(save)
                .onChange(of: name) { if $0.count > setup.limit { name = String($0.prefix(setup.limit)) } }
                .accessibilityLabel(tr(setup.title))
            if !problem.isEmpty { Text(uiError(problem)).font(.brand(.callout)).foregroundStyle(.red) }
        } buttons: {
            Spacer()
            Button(tr("取消")) { dismiss() }.keyboardShortcut(.cancelAction).glassButton()
            Button(tr("保存"), action: save).keyboardShortcut(.defaultAction).disabled(busy).glassButton(prominent: true)
        }
        .onAppear {
            name = setup.initial
            focused = true
        }
    }
    private func save() {
        let value = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !value.isEmpty else { problem = "请输入名称。"; return }
        guard !busy else { return }
        busy = true
        Task {
            let error: String?
            switch naming {
            case .newProject(let chat): error = await library.createProject(value, moving: chat)
            case .project(let project): error = await library.renameProject(project.id, to: value)
            case .chat(let chat, _): error = await library.rename(chat.id, to: value)
            }
            busy = false
            if let error { problem = error } else { dismiss() }
        }
    }
}

private struct MoveSheet: View {
    let chat: ChatSummary
    let createProject: () -> Void
    @EnvironmentObject private var library: Library
    @Environment(\.dismiss) private var dismiss
    @State private var target = ""

    var body: some View {
        let from = library.owner(of: chat)?.id
        DialogBox(title: tr("移到哪个项目？")) {
            ScrollView {
                Picker("", selection: $target) {
                    ForEach(library.projects.filter { !$0.archived }) { project in
                        Text(library.name(of: project) + (project.id == from ? "  ·  " + tr("现在在这里") : "")).tag(project.id)
                    }
                }
                .pickerStyle(.radioGroup).labelsHidden().frame(maxWidth: .infinity, alignment: .leading)
            }
            .frame(maxHeight: 260).fixedSize(horizontal: false, vertical: true)
        } buttons: {
            Button(tr("新建项目")) {
                dismiss()
                createProject()
            }
            .glassButton()
            Spacer()
            Button(tr("取消")) { dismiss() }.keyboardShortcut(.cancelAction).glassButton()
            Button(tr("移动")) {
                dismiss()
                library.move(chat.id, to: target)
            }
            .keyboardShortcut(.defaultAction).glassButton(prominent: true)
        }
        .onAppear { target = from ?? "" }
    }
}
