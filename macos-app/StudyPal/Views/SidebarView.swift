import SwiftUI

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
                Button { library.newChat() } label: { Label(tr("新对话"), systemImage: "square.and.pencil") }
                    .help(tr("新对话"))
            }
        }
        .sheet(item: $naming) { NameSheet(naming: $0) }
        .sheet(item: $moving) { chat in MoveSheet(chat: chat) { naming = .newProject(chat.id) } }
    }
    @ViewBuilder private var found: some View {
        let chats = library.search(query)
        Section(tr("找到的对话")) {
            if chats.isEmpty { Text(tr("没有找到相符的对话。")).font(.callout).foregroundStyle(.secondary) }
            ForEach(chats) { ChatRow(chat: $0, naming: $naming, moving: $moving, showsProject: true).tag(Place.conversation($0.id)) }
        }
    }
    @ViewBuilder private var places: some View {
        Section {
            Label(tr("对话"), systemImage: "bubble.left").tag(Place.chat)
            Label(tr("记忆"), systemImage: "bookmark").tag(Place.memory)
            Label(tr("文件"), systemImage: "doc").tag(Place.files)
        }
        Section {
            if library.loaded, library.chats.isEmpty, library.projects.count < 2 {
                Text(tr("开始对话后，会在这里找到记录。")).font(.callout).foregroundStyle(.secondary)
            } else {
                ForEach(shown) { ProjectGroup(project: $0, naming: $naming, moving: $moving) }
            }
        } header: {
            HStack {
                Text(tr("项目"))
                Spacer()
                Button { naming = .newProject(nil) } label: { Image(systemName: "plus") }
                    .buttonStyle(.borderless)
                    .help(tr("新建项目"))
                    .accessibilityLabel(tr("新建项目"))
            }
            .padding(.trailing, 8)
        }
        if !archived.isEmpty {
            DisclosureGroup(isExpanded: $archiveOpen) {
                ForEach(archived) { project in
                    HStack {
                        Text(project.name).lineLimit(1)
                        Spacer()
                        Button(tr("恢复")) { library.archive(project, false) }.buttonStyle(.borderless).tint(.brandBlue)
                    }
                }
            } label: {
                Label(tr("已归档的项目"), systemImage: "archivebox").badge(archived.count)
            }
        }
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
                .font(.system(size: 13, weight: .semibold))
                .foregroundStyle(Color.brandBlue)
                .frame(width: 28, height: 28)
                .background(Color.brandBlue.opacity(0.16), in: Circle())
            Text(settings.nickname).fontWeight(.medium).lineLimit(1)
            Spacer()
            Image(systemName: "gearshape").foregroundStyle(.secondary)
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
    @State private var targeted = false
    @State private var hovering = false

    private var open: Binding<Bool> {
        Binding { !library.folded.contains(project.id) } set: { library.setFolded(project.id, !$0) }
    }
    var body: some View {
        let chats = library.chats(in: project)
        DisclosureGroup(isExpanded: open) {
            if chats.isEmpty {
                Text(tr("还没有对话，可以把对话拖到这里。")).font(.callout).foregroundStyle(.secondary)
                    .dropDestination(for: String.self) { ids, _ in drop(ids) }
            }
            ForEach(chats) { chat in
                ChatRow(chat: chat, naming: $naming, moving: $moving)
                    .tag(Place.conversation(chat.id))
                    .dropDestination(for: String.self) { ids, _ in drop(ids) }
            }
        } label: {
            HStack(spacing: 6) {
                Label(library.name(of: project), systemImage: targeted ? "folder.fill" : "folder").lineLimit(1)
                Text(String(chats.count)).font(.caption).foregroundStyle(.secondary)
                Spacer(minLength: 0)
                Menu { actions } label: { Image(systemName: "ellipsis") }
                    .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
                    .opacity(hovering ? 1 : 0)
                    .accessibilityLabel(tr("{name}的操作", ["name": library.name(of: project)]))
            }
            .contentShape(Rectangle())
            .onHover { hovering = $0 }
            .contextMenu { actions }
            .dropDestination(for: String.self) { ids, _ in drop(ids) } isTargeted: { over in
                targeted = over
                // Waiting over a folded project opens it.
                if over, library.folded.contains(project.id) {
                    Task {
                        try? await Task.sleep(nanoseconds: 600_000_000)
                        if targeted { library.setFolded(project.id, false) }
                    }
                }
            }
        }
    }
    private func drop(_ ids: [String]) -> Bool {
        guard let id = ids.first, library.chats[id] != nil else { return false }
        library.move(id, to: project.id)
        return true
    }
    @ViewBuilder private var actions: some View {
        Button { library.newChat(in: project.id) } label: { Label(tr("在这里新建对话"), systemImage: "square.and.pencil") }
        if !project.is_default {
            Button { naming = .project(project) } label: { Label(tr("重命名"), systemImage: "pencil") }
            Button { library.archive(project, true) } label: { Label(tr("归档"), systemImage: "archivebox") }
        }
    }
}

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
                Text(library.title(chat)).lineLimit(1).truncationMode(.tail).help(library.title(chat))
                if showsProject, let project = library.owner(of: chat) {
                    Text(library.name(of: project)).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                }
            }
            Spacer(minLength: 4)
            ZStack(alignment: .trailing) {
                Text(dayText(chat.updated)).font(.caption).foregroundStyle(.secondary).opacity(hovering ? 0 : 1)
                Menu { actions } label: { Image(systemName: "ellipsis") }
                    .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
                    .opacity(hovering ? 1 : 0)
                    .accessibilityLabel(tr("{name}的操作", ["name": library.title(chat)]))
            }
        }
        .contentShape(Rectangle())
        .onHover { hovering = $0 }
        .contextMenu { actions }
        .draggable(chat.id) { Label(library.title(chat), systemImage: "bubble.left").padding(8) }
    }
    @ViewBuilder private var actions: some View {
        Button { naming = .chat(chat, library.title(chat)) } label: { Label(tr("重命名"), systemImage: "pencil") }
        Button { moving = chat } label: { Label(tr("移到别的项目…"), systemImage: "folder") }
        if let project = library.owner(of: chat), !project.is_default, let home = library.defaultProject {
            Button { library.move(chat.id, to: home.id) } label: { Label(tr("移出项目"), systemImage: "arrow.uturn.backward") }
        }
        Divider()
        Button(role: .destructive) { library.delete(chat.id) } label: { Label(tr("删除对话"), systemImage: "trash") }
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
            if !problem.isEmpty { Text(uiError(problem)).font(.callout).foregroundStyle(.red) }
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
