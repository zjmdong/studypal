import SwiftUI

struct ChatView: View {
    @ObservedObject var chat: Chat
    @EnvironmentObject private var library: Library
    @EnvironmentObject private var tutor: Tutor
    @StateObject private var follower = ScrollFollower()

    var body: some View {
        VStack(spacing: 0) {
            if chat.messages.isEmpty {
                Spacer(minLength: 20)
                Welcome().padding(.horizontal, 24)
                Composer().padding(.top, 26)
                Spacer(minLength: 20)
                Spacer(minLength: 0)
            } else {
                messages
                Composer().padding(.bottom, 18)
            }
        }
        .navigationTitle(chat.messages.isEmpty ? "StudyPal" : library.title(chat.summary))
        .navigationSubtitle(uiError(tutor.status))
    }
    private var messages: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 24) {
                ForEach(chat.messages) { MessageView(message: $0) }
                if tutor.pending, tutor.reply == nil {
                    Text(tr("小派正在想…")).font(.system(size: 14)).foregroundStyle(.secondary).padding(.leading, 38)
                }
            }
            .frame(maxWidth: 740)
            .padding(.horizontal, 24)
            .padding(.top, 14).padding(.bottom, 24)
            .frame(maxWidth: .infinity)
            .background(FollowerProbe(follower: follower))
        }
        .accessibilityLabel(tr("对话消息"))
        // A new question or reply always brings the end of the conversation into view.
        .onChange(of: chat.messages.count) { _ in follower.follow() }
    }
}

private struct Welcome: View {
    var body: some View {
        VStack(spacing: 10) {
            Image(nsImage: Brand.loop).resizable().scaledToFit().frame(width: 125, height: 105)
                .shadow(color: Color(red: 0.22, green: 0.55, blue: 1).opacity(0.13), radius: 13, y: 12)
                .accessibilityHidden(true)
            Text(tr("今天想一起弄懂什么？")).font(.system(size: 34, weight: .semibold)).multilineTextAlignment(.center)
            Text(tr("我是小派。直接问我，或打开摄像头，一起看纸上的题。")).font(.system(size: 15)).foregroundStyle(.secondary).multilineTextAlignment(.center)
        }
    }
}

private struct MessageView: View {
    @ObservedObject var message: ChatMessage
    var body: some View {
        switch message.role {
        case "event":
            Text(eventText).font(.system(size: 13)).foregroundStyle(.secondary).frame(maxWidth: .infinity)
        case "user":
            RichTextView(text: message.shownText, hugging: true)
                .padding(.horizontal, 16).padding(.vertical, 10)
                .background(Color(nsColor: .studyBubble), in: RoundedRectangle(cornerRadius: 20, style: .continuous))
                .frame(maxWidth: 614, alignment: .trailing)
                .frame(maxWidth: .infinity, alignment: .trailing)
        default:
            HStack(alignment: .top, spacing: 10) {
                Image(nsImage: Brand.mark).resizable().scaledToFit().frame(width: 28, height: 28).accessibilityLabel(tr("小派"))
                RichTextView(text: message.shownText).padding(.top, 3)
            }
        }
    }
    private var eventText: String {
        let prefix = "实时学习已结束 · "
        return message.text.hasPrefix(prefix) ? tr("实时学习已结束 · {time}", ["time": String(message.text.dropFirst(prefix.count))]) : message.text
    }
}

private struct Composer: View {
    @EnvironmentObject private var tutor: Tutor
    @FocusState private var focused: Bool

    var body: some View {
        VStack(spacing: 8) {
            ComposerField(text: $tutor.draft, placeholder: tr("把你卡住的那一步告诉我…"), send: tutor.send)
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityLabel(tr("给小派发消息"))
            HStack {
                Spacer()
                Button { tutor.pending ? tutor.stop() : tutor.send() } label: {
                    Image(systemName: tutor.pending ? "stop.fill" : "arrow.up")
                        .font(.system(size: 15, weight: .semibold))
                        .foregroundStyle(enabled ? Color(nsColor: .studyBackground) : .secondary)
                        .frame(width: 36, height: 36)
                        .background(enabled ? Color.brandBlue : Color(nsColor: .studyTint), in: Circle())
                }
                .buttonStyle(.plain)
                .disabled(!enabled)
                .help(tr(tutor.pending ? "停止回答" : "发送消息"))
                .accessibilityLabel(tr(tutor.pending ? "停止回答" : "发送消息"))
            }
        }
        .padding(.horizontal, 14).padding(.top, 14).padding(.bottom, 10)
        .background(Color(nsColor: .studyComposer), in: RoundedRectangle(cornerRadius: 28, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 28, style: .continuous).strokeBorder(Color(nsColor: .studyDivider)))
        .frame(maxWidth: 740)
        .padding(.horizontal, 24)
    }
    private var enabled: Bool { tutor.pending || tutor.canSend }
}

#if DEBUG
struct ChatView_Previews: PreviewProvider {
    static var previews: some View {
        let chat = Chat(project: nil)
        chat.messages = [
            ChatMessage(body: ["role": "user", "text": "f(x) = x² − 2x 在 [0, 3] 上的最大值和最小值怎么求？"]),
            ChatMessage(body: ["role": "assistant", "text": "在 $[0,3]$ 上，$f(x)=x^2-2x$ 开口向上。\n\n1. **先算顶点**：$f(1)=-1$\n2. **别漏端点**：$f(0)=0$"]),
        ]
        return ChatView(chat: chat).modifier(Shared()).frame(width: 760, height: 560)
    }
}
#endif
