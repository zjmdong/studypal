import SwiftUI

/// A picture of a file, or a badge with its format.
struct FileChip: View {
    let file: FileData
    let open: () -> Void
    var body: some View {
        Button(action: open) {
            Group {
                if file.format != "pdf", let picture = file.pictures.first {
                    Image(nsImage: picture).resizable().scaledToFill()
                } else {
                    VStack(spacing: 3) {
                        Image(systemName: "doc.text").font(.system(size: 20, weight: .light))
                        Text(verbatim: ["pdf": "PDF", "txt": "TXT", "md": "MD", "csv": "CSV"][file.format] ?? "FILE").font(.system(size: 10, weight: .bold))
                    }
                    .foregroundStyle(file.format == "pdf" ? Color(nsColor: .systemRed) : .brandBlue)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .background(Color(nsColor: .studyTint))
                }
            }
            .frame(width: 64, height: 64)
            .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 14, style: .continuous).strokeBorder(Color(nsColor: .studyDivider)))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(file.name)
        .accessibilityLabel(tr("查看附件 {name}", ["name": file.name]))
    }
}

/// Files of the question that is being written.
struct DraftFiles: View {
    @EnvironmentObject private var draft: Draft
    @State private var viewed: FileData?
    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 10) {
                ForEach(draft.files) { file in
                    FileChip(file: file) { viewed = file }
                        .overlay(alignment: .topTrailing) {
                            Button { draft.remove(file.id) } label: {
                                Image(systemName: "xmark").font(.system(size: 9, weight: .bold)).frame(width: 20, height: 20).contentShape(Circle())
                            }
                            .buttonStyle(.plain)
                            .glass(in: Circle(), interactive: true)
                            .offset(x: 6, y: -6)
                            .accessibilityLabel(tr("移除{name}", ["name": file.name]))
                        }
                }
                if draft.importing > 0 { ProgressView().controlSize(.small).frame(width: 40, height: 64) }
            }
            .padding(.top, 7).padding(.trailing, 7)
        }
        .sheet(item: $viewed) { FileSheet(file: $0) }
    }
}

/// Files that were sent with a message.
struct MessageFiles: View {
    let refs: [JSON]
    let chat: String
    @EnvironmentObject private var library: Library
    @State private var files: [String: FileData] = [:]
    @State private var missing = Set<String>()
    @State private var viewed: FileData?
    var body: some View {
        HStack(spacing: 8) {
            ForEach(refs, id: \.self) { ref in
                let id = ref["id"].string ?? "", name = ref["name"].string ?? ""
                if let file = files[id] { FileChip(file: file) { open(id) } } else {
                    RoundedRectangle(cornerRadius: 14, style: .continuous).fill(Color(nsColor: .studyTint)).frame(width: 64, height: 64)
                        .overlay { if missing.contains(id) { Image(systemName: "questionmark").foregroundStyle(.secondary) } }
                        .help(missing.contains(id) ? tr("本机附件暂不可用") : name)
                        .accessibilityLabel(name)
                }
            }
        }
        .task(id: refs) {
            for id in refs.compactMap({ $0["id"].string }) where files[id] == nil {
                if let file = await load(id, thumbnail: true) { files[id] = file } else { missing.insert(id) }
            }
        }
        .sheet(item: $viewed) { FileSheet(file: $0) }
    }
    private func load(_ id: String, thumbnail: Bool) async -> FileData? {
        if let file = library.files[id] { return file }
        return (try? await Backend.shared.attachment(chat: chat, id: id, thumbnail: thumbnail)) ?? nil
    }
    private func open(_ id: String) {
        Task {
            if let file = await load(id, thumbnail: false) { viewed = file } else { library.say("本机附件暂不可用") }
        }
    }
}

struct FileSheet: View {
    let file: FileData
    @Environment(\.dismiss) private var dismiss
    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Text(file.name).font(.title3.weight(.semibold)).lineLimit(1).truncationMode(.middle)
                Spacer()
                CloseButton(label: tr("关闭附件")) { dismiss() }
            }
            .padding(.horizontal, 20).padding(.vertical, 14)
            ScrollView {
                VStack(spacing: 12) {
                    ForEach(Array(file.pictures.enumerated()), id: \.offset) { index, picture in
                        Image(nsImage: picture).resizable().scaledToFit().clipShape(RoundedRectangle(cornerRadius: 10))
                            .accessibilityLabel(file.name + " \(index + 1)")
                    }
                    if !note.isEmpty {
                        Text(note).font(file.text.isEmpty || file.pending_pdf == true ? .body : .system(size: 13, design: .monospaced))
                            .textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading)
                    }
                }
                .padding([.horizontal, .bottom], 20)
            }
        }
        .frame(width: 720, height: 560)
    }
    private var note: String {
        if file.pending_pdf == true { return tr("PDF 已就绪，发送后可预览") }
        if let preview = file.preview { return tr("第 {page} 页预览，共 {total} 页", ["page": preview.page, "total": preview.total]) }
        return file.text
    }
}

struct CloseButton: View {
    var label = tr("关闭")
    var symbol = "xmark"
    let action: () -> Void
    var body: some View {
        Button(action: action) { Image(systemName: symbol).font(.system(size: 12, weight: .semibold)).frame(width: 28, height: 28).contentShape(Circle()) }
            .buttonStyle(.plain)
            .glass(in: Circle(), interactive: true)
            .keyboardShortcut(.cancelAction)
            .help(label)
            .accessibilityLabel(label)
    }
}
