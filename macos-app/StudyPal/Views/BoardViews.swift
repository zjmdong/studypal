import SwiftUI

/// What the memory and file pages share: a note, the way back, and the reminder of a running session.
struct BoardFrame<Head: View, Content: View>: View {
    let title: String, note: String
    @ViewBuilder let head: () -> Head
    @ViewBuilder let content: () -> Content
    @EnvironmentObject private var library: Library
    @EnvironmentObject private var study: Study
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                HStack(alignment: .center, spacing: 16) {
                    Text(tr(note)).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: 0)
                    head()
                }
                content()
            }
            .frame(maxWidth: 980)
            .padding(.horizontal, 28).padding(.top, 6).padding(.bottom, 32)
            .frame(maxWidth: .infinity)
        }
        .softEdges()
        .navigationTitle(tr(title))
        .navigationSubtitle("")
        .toolbar {
            ToolbarItem(placement: .navigation) {
                Button { library.board = nil } label: { Label(tr("回到对话"), systemImage: "chevron.left") }.help(tr("回到对话"))
            }
            ToolbarItem {
                if study.live {
                    Button { library.board = nil } label: {
                        HStack(spacing: 7) {
                            Circle().fill(.red).frame(width: 7, height: 7)
                            Text(tr("实时学习进行中"))
                        }
                        .padding(.horizontal, 6)
                    }
                }
            }
        }
    }
}

struct SearchBox: View {
    let label: String
    @Binding var text: String
    var body: some View {
        HStack(spacing: 7) {
            Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
            TextField(tr(label), text: $text).textFieldStyle(.plain).accessibilityLabel(tr(label))
            if !text.isEmpty {
                Button { text = "" } label: { Image(systemName: "xmark.circle.fill").foregroundStyle(.secondary) }
                    .buttonStyle(.plain).accessibilityLabel(tr("清除"))
            }
        }
        .padding(.horizontal, 12).frame(height: 34)
        .glass(in: Capsule())
    }
}

struct ProjectFilter: View {
    @Binding var project: String
    @EnvironmentObject private var library: Library
    var body: some View {
        Menu {
            Picker("", selection: $project) {
                Text(tr("全部项目")).tag("")
                ForEach(library.projects) { Text(library.name(of: $0) + ($0.archived ? " · " + tr("已归档") : "")).tag($0.id) }
            }
            .pickerStyle(.inline).labelsHidden()
        } label: {
            Label(library.project(project).map(library.name) ?? tr("全部项目"), systemImage: "folder").lineLimit(1)
        }
        .menuStyle(.button).glassButton().controlSize(.large)
        .frame(maxWidth: 220).fixedSize(horizontal: true, vertical: false)
    }
}

struct EmptyBoard<More: View>: View {
    let symbol: String, title: String, note: String
    @ViewBuilder let more: () -> More
    var body: some View {
        VStack(spacing: 10) {
            Image(systemName: symbol).font(.system(size: 30, weight: .light)).foregroundStyle(Color.brandBlue)
                .frame(width: 72, height: 72).background(Color(nsColor: .studyBubble), in: Circle())
            Text(tr(title)).font(.title3.weight(.semibold))
            Text(tr(note)).foregroundStyle(.secondary).multilineTextAlignment(.center).frame(maxWidth: 420)
            more()
        }
        .frame(maxWidth: .infinity).padding(.vertical, 56)
    }
}

struct Notice<Actions: View>: View {
    let text: String
    @ViewBuilder let actions: () -> Actions
    var body: some View {
        HStack(spacing: 12) {
            Image(systemName: "info.circle").foregroundStyle(Color(nsColor: .studyPoint))
            Text(text).fixedSize(horizontal: false, vertical: true)
            Spacer(minLength: 0)
            actions()
        }
        .padding(.horizontal, 16).padding(.vertical, 12)
        .background(Color(nsColor: .studySurface), in: RoundedRectangle(cornerRadius: 16, style: .continuous))
        .accessibilityElement(children: .contain)
    }
}

struct ChatLink: View {
    let label: String
    var help = ""
    let action: () -> Void
    var body: some View {
        Button(action: action) {
            HStack(spacing: 4) {
                Image(systemName: "arrow.turn.down.right").imageScale(.small)
                Text(label).lineLimit(1)
            }
        }
        .buttonStyle(.plain).foregroundStyle(Color.brandBlue).help(help)
    }
}
