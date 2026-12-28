#if DEBUG
import SwiftUI

/// Walks through the app on test data and saves pictures of its window:
/// STUDYPAL_TEST_DATA_DIR=… STUDYPAL_TOUR=<folder> StudyPal.app/Contents/MacOS/studypal
@MainActor enum Tour {
    static func runIfAsked() {
        guard let folder = ProcessInfo.processInfo.environment["STUDYPAL_TOUR"], Store.testFolder != nil else { return }
        setvbuf(stdout, nil, _IOLBF, 0)
        Task {
            do { try await walk(URL(fileURLWithPath: folder)) } catch { print("TOUR FAILED", error) }
            // From a run loop timer: quitting waits for work that needs the main queue.
            NSApp.perform(#selector(NSApplication.terminate), with: nil, afterDelay: 0)
        }
    }
    struct Unexpected: Error { let what: String }
    static func check(_ fine: Bool, _ what: String) throws {
        guard fine else { throw Unexpected(what: what) }
        print("ok", what)
    }
    static func pause(_ seconds: Double) async { try? await Task.sleep(nanoseconds: UInt64(seconds * 1e9)) }
    static func until(_ what: String, _ test: () -> Bool) async throws {
        for _ in 0..<200 where !test() { await pause(0.05) }
        try check(test(), what)
    }
    static func picture(_ name: String, _ folder: URL) async {
        await pause(0.6)
        guard let window = NSApp.windows.first(where: { $0.isVisible && $0.level == .normal && $0.contentView != nil }) else { return print("no window for", name) }
        // An app may always photograph its own windows, just as they look on screen.
        typealias Photograph = @convention(c) (CGRect, UInt32, UInt32, UInt32) -> Unmanaged<CGImage>?
        guard let symbol = dlsym(UnsafeMutableRawPointer(bitPattern: -2), "CGWindowListCreateImage"),
              let image = unsafeBitCast(symbol, to: Photograph.self)(.null, 1 << 3, UInt32(window.windowNumber), 1)?.takeRetainedValue()
        else { return print("no picture of", name) }
        try? NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:])?.write(to: folder.appendingPathComponent(name + ".png"))
        print("picture", name)
    }

    static func find<V: NSView>(_ type: V.Type) throws -> V {
        func search(_ view: NSView) -> V? { view as? V ?? view.subviews.lazy.compactMap(search).first }
        guard let view = NSApp.windows.lazy.compactMap({ $0.isVisible ? $0.contentView.flatMap(search) : nil }).first else { throw Unexpected(what: "no \(type)") }
        return view
    }
    static func press(_ text: String, _ code: UInt16, _ flags: NSEvent.ModifierFlags, _ view: NSView) {
        guard let event = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: flags, timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: view.window?.windowNumber ?? 0,
                                           context: nil, characters: text, charactersIgnoringModifiers: text, isARepeat: false, keyCode: code) else { return }
        // Through the queue, so that it is the app's current event like a real key press.
        NSApp.postEvent(event, atStart: true)
        if let next = NSApp.nextEvent(matching: .keyDown, until: .distantPast, inMode: .default, dequeue: true) { NSApp.sendEvent(next) }
    }

    static let sample = """
    在 $[0,3]$ 上，$f(x)=x^2-2x$ 开口向上，顶点在 $x=1$。

    1. **先算顶点**：$f(1)=-1$，这是最小值。
    2. **别漏端点**：$f(0)=0$，$f(3)=3$。
       - 嵌套一层，==重点==在这里
       - `code` 和 *强调* 与 [链接](https://example.com)

    $$x=\\frac{-b\\pm\\sqrt{b^2-4ac}}{2a}$$

    > 引用：反应是 $\\ce{2H2 + O2 -> 2H2O}$。

    | 点 | 值 | 说明 |
    |:--|--:|:-:|
    | $x=0$ | 0 | 端点 |
    | $x=1$ | $-1$ | 顶点 |

    ```
    let a = 1
    let b = 2
    ```

    $$\\begin{cases}x+y=3\\\\x-y=1\\end{cases}$$

    ### 小结
    最大值是 $3$，最小值是 $-1$。\\frac 没有美元号时保持原样。
    """

    static func walk(_ folder: URL) async throws {
        let app = AppModel.shared, library = app.library, backend = Backend.shared
        try await until("loaded") { library.loaded }
        app.settings.preferences.theme = "dark"
        // A question never reaches a real service from here.
        let service = ProcessInfo.processInfo.environment["STUDYPAL_TOUR_SERVICE"] ?? "http://127.0.0.1:9"
        for name in Service.allCases {
            app.settings.preferences.apis[name.rawValue] = ServiceEndpoint(url: service + "/v1", model: "tour", provider: name == .chat ? nil : "compatible")
        }
        await picture("1-home", folder)

        let problem = await library.createProject("高二数学")
        try check(problem == nil, "project created")
        let same = await library.createProject("高二数学")
        try check(same == "已有同名项目。", "same name refused")
        let math = library.projects.first { $0.name == "高二数学" }!
        library.current.messages = [
            ChatMessage(body: ["role": "user", "text": "第 57 页第 2 题，f(x) = x² − 2x 在 [0, 3] 上的最大值和最小值怎么求？", "attachments": []]),
            ChatMessage(body: ["role": "assistant", "text": .string(sample), "timing": [:], "future": "kept"]),
        ]
        library.current.title = "二次函数在闭区间上的最值"
        let first = library.current.id
        library.save()
        await library.work.idle()
        let rows = try await backend.conversation(first)
        try check(rows.count == 2 && rows[1].anchor == rows[0].id && rows[1].message["future"].string == "kept", "conversation stored")
        library.move(first, to: math.id)
        try await until("moved") { library.chats[first]?.project_id == math.id }
        await picture("2-chat-dark", folder)
        app.settings.preferences.theme = "light"
        await picture("3-chat-light", folder)

        library.newChat()
        try check(library.current.id != first && library.current.projectID == math.id, "new chat in the same project")
        await pause(0.3)
        let field = try find(ComposerField.Field.self)
        try check(field.window?.firstResponder === field, "the question field has the keyboard")
        field.setMarkedText("zenme", selectedRange: NSRange(location: 5, length: 0), replacementRange: NSRange(location: NSNotFound, length: 0))
        press("\r", 36, [], field)
        try check(!app.tutor.pending && library.current.messages.isEmpty, "Return does not send while an input method is composing")
        field.insertText("怎么解？", replacementRange: NSRange(location: 0, length: (field.string as NSString).length))
        press("\r", 36, .shift, field)
        field.insertText("第二行", replacementRange: field.selectedRange())
        await pause(0.2)
        try check(app.tutor.draft == "怎么解？\n第二行", "Shift-Return starts a new line")
        press("\r", 36, [], field)
        try check(app.tutor.pending && app.tutor.draft.isEmpty, "Return sends")
        try await until("answer complete") { !app.tutor.pending }
        print("status [\(app.tutor.status)] answer [\(library.current.messages.last?.text ?? "")]")
        await library.work.idle()
        let second = library.current.id
        let stored = try await backend.conversation(second)
        print("stored roles", stored.map { $0.message["role"].string ?? "" })
        await picture("4-asked", folder)

        let list = try find(NSOutlineView.self)
        // Rows: three pages, the heading, the default project with its hint, the project, then its chats, newest first.
        list.selectRowIndexes([list.numberOfRows - 1], byExtendingSelection: false)
        try await until("reopened") { library.current.id == first && library.current.messages.count == 2 }
        app.settings.preferences.language = "en"
        await picture("5-english", folder)
        app.settings.preferences.language = "zh-CN"
        let renamed = await library.rename(first, to: "最值问题")
        try check(renamed == nil && library.current.title == "最值问题", "renamed")
        library.archive(math, true)
        try await until("archived") { library.project(math.id)?.archived == true }
        library.archive(math, false)
        try await until("restored") { library.project(math.id)?.archived == false }
        library.delete(second)
        try await until("deleted") { library.chats[second] == nil }
        library.board = .memory
        await picture("6-later", folder)
        print("TOUR DONE")
    }
}
#endif
