import SwiftUI

struct FileBoard: View {
    @ObservedObject private var shelf = AppModel.shared.shelf
    @ObservedObject private var space = AppModel.shared.tutor.space
    @EnvironmentObject private var library: Library
    @EnvironmentObject private var dialog: SettingsDraft
    var body: some View {
        BoardFrame(title: "文件", note: "对话里的图片、PDF、文本和学习时拍的画面，都在这里。") { meter } content: {
            if let stats = space.stats, stats.state != "ok" {
                Notice(text: tr(space.full ? "空间满了，现在不能添加附件。清理旧文件或调大上限后就能继续。" : "空间快满了。可以自己删掉不用的文件，也可以一次清理旧文件。")) {
                    if space.full { Button(tr("调大上限")) { dialog.open(.storage) }.glassButton() }
                    Button(tr("清理旧文件")) { space.askToClean() }.glassButton()
                }
            }
            if let items = shelf.items {
                if !items.isEmpty || shelf.isNarrowed {
                    HStack(spacing: 12) {
                        SearchBox(label: "搜索文件名", text: $shelf.query)
                        ProjectFilter(project: $shelf.project)
                    }
                    Picker("", selection: $shelf.kind) { ForEach(FileShelf.kinds, id: \.0) { Text(tr($0.1)).tag($0.0) } }
                        .pickerStyle(.segmented).labelsHidden().fixedSize().controlSize(.large).accessibilityLabel(tr("按类型筛选"))
                }
                if !items.isEmpty {
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: 190, maximum: 300), spacing: 18, alignment: .top)], spacing: 22) {
                        ForEach(items) { FileCard(shelf: shelf, item: $0) }
                        if shelf.more { ProgressView().controlSize(.small).frame(height: 120).task(id: items.count) { await shelf.next() } }
                    }
                } else if shelf.isNarrowed {
                    EmptyBoard(symbol: "magnifyingglass", title: "没有找到文件", note: "换个名字试试，或者放宽筛选条件。") {}
                } else {
                    EmptyBoard(symbol: "doc", title: "还没有文件", note: "在对话里点输入框左边的 ＋，添加图片、PDF 或文本，之后都能在这里找到。") {
                        Button(tr("去对话里添加")) { library.board = nil }.glassButton(prominent: true).controlSize(.large)
                    }
                }
            } else { ProgressView().frame(maxWidth: .infinity).padding(.top, 80) }
        }
        .task { await shelf.open() }
        .sheet(item: $shelf.viewed) { FileSheet(file: $0) }
        .sheet(item: $shelf.photos) { PhotoSheet(photos: $0) }
    }
    @ViewBuilder private var meter: some View {
        if let stats = space.stats {
            let label = tr("已用 {used}，共 {limit}。打开存储设置", ["used": bytesText(stats.used), "limit": bytesText(stats.limit)])
            Button { dialog.open(.storage) } label: {
                HStack(spacing: 10) {
                    ZStack {
                        Circle().stroke(.quaternary, lineWidth: 4)
                        Circle().trim(from: 0, to: min(1, space.ratio)).stroke(space.ratio >= 0.9 ? Color(nsColor: .studyPoint) : .brandBlue, style: StrokeStyle(lineWidth: 4, lineCap: .round))
                            .rotationEffect(.degrees(-90))
                    }
                    .frame(width: 26, height: 26)
                    VStack(alignment: .leading, spacing: 0) {
                        Text(verbatim: "\(Int((space.ratio * 100).rounded()))%").fontWeight(.semibold)
                        Text(verbatim: bytesText(stats.used) + " / " + bytesText(stats.limit)).font(.caption).foregroundStyle(.secondary)
                    }
                    .monospacedDigit().fixedSize()
                }
                .padding(.leading, 9).padding(.trailing, 16).padding(.vertical, 6).contentShape(Capsule())
            }
            .buttonStyle(.plain).glass(in: Capsule(), interactive: true).help(label).accessibilityLabel(label)
        }
    }
}

private struct FileCard: View {
    let shelf: FileShelf
    let item: FileShelf.Item
    @EnvironmentObject private var library: Library
    @State private var picture: NSImage?
    @State private var text: String?
    @State private var failed = false
    var body: some View {
        let chat = library.chats[item.chat]
        VStack(alignment: .leading, spacing: 6) {
            Button { shelf.view(item) } label: {
                thumbnail.frame(maxWidth: .infinity).frame(height: 140)
                    .background(Color(nsColor: .studyTint))
                    .clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
                    .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous).strokeBorder(Color(nsColor: .studyDivider)))
                    .overlay(alignment: .bottomLeading) {
                        if let badge = item.kind == "pdf" ? "PDF" : item.isCamera ? tr("{n} 张", ["n": item.count]) : nil {
                            Text(badge).font(.caption.weight(.semibold)).foregroundStyle(.white).padding(.horizontal, 8).padding(.vertical, 3)
                                .background(.black.opacity(0.6), in: Capsule()).padding(8)
                        }
                    }
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain).accessibilityLabel(tr("打开 {name}", ["name": item.title]))
            HStack(spacing: 4) {
                Text(item.title).fontWeight(.semibold).lineLimit(1).truncationMode(.middle).help(item.title)
                Spacer(minLength: 0)
                MoreMenu(label: tr("{name}的操作", ["name": item.title])) { actions(chat) }
            }
            Text([item.size.map(bytesText), item.pages.map { tr("{n} 页", ["n": $0]) }, dayText(item.at)].compactMap { $0 }.joined(separator: " · "))
                .font(.callout).foregroundStyle(.secondary).lineLimit(1)
            if let chat { ChatLink(label: tr("来自「{name}」", ["name": library.title(chat)]), help: library.title(chat)) { shelf.visit(item) }.font(.callout) }
        }
        .contextMenu { actions(chat) }
        .task(id: item) { await load() }
    }
    @ViewBuilder private func actions(_ chat: ChatSummary?) -> some View {
        Button { shelf.view(item) } label: { Label(tr("打开"), systemImage: "eye") }
        Button { shelf.visit(item) } label: { Label(tr("跳到对话"), systemImage: "arrow.turn.down.right") }.disabled(chat == nil)
        Divider()
        Button(role: .destructive) { shelf.remove(item) } label: { Label(tr("删除"), systemImage: "trash") }
    }
    @ViewBuilder private var thumbnail: some View {
        if let picture {
            Color.clear.overlay { Image(nsImage: picture).resizable().scaledToFill() }
        } else if let text {
            Text(text).font(.system(size: 9, design: .monospaced)).foregroundStyle(.secondary)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading).padding(12)
        } else if failed {
            Image(systemName: item.isCamera || item.kind == "image" ? "photo" : "doc.text").font(.system(size: 28, weight: .light)).foregroundStyle(.secondary)
        } else { Color.clear }
    }
    private func load() async {
        if item.kind == "text" {
            if let file = try? await Backend.shared.openFile(item.id, preview: true) { text = String((file["text"].string ?? "").prefix(400)) } else { failed = true }
            return
        }
        picture = await thumbnailImage(item.cover ?? item.id)
        failed = picture == nil
    }
}

@MainActor private func thumbnailImage(_ id: String) async -> NSImage? {
    guard let url = try? await Backend.shared.thumbnail(id).string else { return nil }
    return FileData(id: id, name: "", images: [url]).pictures.first
}

/// Every desk photo of one conversation. A click makes one large.
private struct PhotoSheet: View {
    let photos: FileShelf.Photos
    @State private var large: String?
    @Environment(\.dismiss) private var dismiss
    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Text(photos.title).font(.title3.weight(.semibold)).lineLimit(1)
                Spacer()
                CloseButton(label: tr("关闭附件")) { dismiss() }
            }
            .padding(.horizontal, 20).padding(.vertical, 14)
            ScrollView {
                VStack(spacing: 12) {
                    if let id = large { Shot(id: id, full: true).onTapGesture { large = nil } }
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: 150), spacing: 12)], spacing: 12) {
                        ForEach(photos.ids, id: \.id) { photo in
                            Button { large = large == photo.id ? nil : photo.id } label: {
                                Shot(id: photo.id, full: false).frame(height: 110)
                                    .overlay(RoundedRectangle(cornerRadius: 12).strokeBorder(large == photo.id ? Color.brandBlue : .clear, lineWidth: 3))
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel(tr("放大 {name}", ["name": photo.name]))
                            .accessibilityAddTraits(large == photo.id ? .isSelected : [])
                        }
                    }
                }
                .padding([.horizontal, .bottom], 20)
            }
        }
        .frame(width: 720, height: 560)
        .background(QuitsWhileOpen())
    }
    private struct Shot: View {
        let id: String, full: Bool
        @State private var picture: NSImage?
        var body: some View {
            Group {
                if let picture {
                    if full { Image(nsImage: picture).resizable().scaledToFit() } else { Color.clear.overlay { Image(nsImage: picture).resizable().scaledToFill() } }
                } else { Color(nsColor: .studyTint).frame(minHeight: full ? 300 : 0) }
            }
            .clipShape(RoundedRectangle(cornerRadius: 12))
            .contentShape(Rectangle())
            .task(id: id) {
                if picture == nil || full { picture = await thumbnailImage(id) ?? picture }
                if full, let file = try? await Backend.shared.openFile(id, preview: false).decoded(FileData.self), let large = file.pictures.first { picture = large }
            }
        }
    }
}
