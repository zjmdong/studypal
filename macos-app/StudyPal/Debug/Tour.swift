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
        // The main window with its dialogs and popovers, front to back.
        let windows = NSApp.windows.filter { $0.isVisible && $0.contentView != nil && ($0.level == .normal || $0.parent != nil || $0.sheetParent != nil) }
            .sorted { ($0.parent == nil ? 1 : 0, $0.orderedIndex) < ($1.parent == nil ? 1 : 0, $1.orderedIndex) }
        guard let main = windows.first(where: { $0.parent == nil && $0.sheetParent == nil }) else { return print("no window for", name) }
        let numbers = UnsafeMutablePointer<UnsafeRawPointer?>.allocate(capacity: windows.count)
        defer { numbers.deallocate() }
        for (i, window) in windows.enumerated() { numbers[i] = UnsafeRawPointer(bitPattern: window.windowNumber) }
        // An app may always photograph its own windows, just as they look on screen.
        typealias Photograph = @convention(c) (CGRect, CFArray, UInt32) -> Unmanaged<CGImage>?
        var area = main.frame
        area.origin.y = (NSScreen.screens.first?.frame.maxY ?? 0) - main.frame.maxY
        guard let symbol = dlsym(UnsafeMutableRawPointer(bitPattern: -2), "CGWindowListCreateImageFromArray"),
              let list = CFArrayCreate(nil, numbers, windows.count, nil),
              let image = unsafeBitCast(symbol, to: Photograph.self)(area, list, 0)?.takeRetainedValue()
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
        // Shows the colours of a window in front, but takes the keyboard from whoever is typing.
        if ProcessInfo.processInfo.environment["STUDYPAL_TOUR_FRONT"] != nil { NSApp.activate(ignoringOtherApps: true) }
        app.settings.preferences.theme = "dark"
        // A question never reaches a real service from here.
        let service = ProcessInfo.processInfo.environment["STUDYPAL_TOUR_SERVICE"] ?? "http://127.0.0.1:9"
        for name in Service.allCases {
            app.settings.preferences.apis[name.rawValue] = ServiceEndpoint(url: service + "/v1", model: "tour", provider: name == .chat ? nil : "compatible")
        }
        app.tutor.models.load()
        try await until("models") { app.tutor.models.model != nil }
        await picture("1-home", folder)
        app.settings.preferences.theme = "light"
        await picture("1-home-light", folder)
        for page in SettingsPage.allCases {
            app.dialog.open(page)
            await pause(0.5)
            await picture("settings-" + page.rawValue, folder)
        }
        try check(NSApp.windows.filter { $0.isVisible && $0.sheetParent != nil }.count == 1, "settings open inside the main window")
        app.dialog.values.nickname = "小明"
        app.dialog.save()
        try await until("settings saved") { app.dialog.saved }
        try check(app.settings.preferences.nickname == "小明" && Store.json("prefs")["nickname"].string == "小明", "settings stored")
        app.dialog.close()
        await pause(0.5)
        try await settings(folder)
        app.settings.preferences.theme = "dark"
        await pause(0.5)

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
        try check(app.tutor.draft.text == "怎么解？\n第二行", "Shift-Return starts a new line")
        press("\r", 36, [], field)
        try check(app.tutor.pending && app.tutor.draft.text.isEmpty, "Return sends")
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
        try await features(folder)
        library.board = .memory
        await picture("6-later", folder)
        // Quitting works with a dialog open.
        app.dialog.open()
        await pause(0.5)
        print("TOUR DONE")
    }

    /// Tutor profiles, wake words and their training, the storage limit and devices.
    static func settings(_ folder: URL) async throws {
        let app = AppModel.shared, dialog = app.dialog
        dialog.open(.chat)
        try await until("the full prompt is shown") { !dialog.fullPrompt.isEmpty }
        let standard = dialog.prompt, count = dialog.values.configs.count
        try check(dialog.addProfile(" ") != nil && dialog.addProfile(dialog.values.configName) != nil, "empty and double names refused")
        try check(dialog.addProfile("我的老师") == nil && dialog.prompt == standard && dialog.values.configs.count == count + 1, "a new profile starts with the standard prompt")
        dialog.prompt = " "
        dialog.save()
        try check(!dialog.saved && dialog.page == .chat && !dialog.note.isEmpty, "an empty prompt is refused")
        dialog.prompt = "只用提问来引导。"
        try await until("the full prompt follows") { dialog.fullPrompt.contains("只用提问来引导。") }
        dialog.deleteProfile()
        await picture("settings-delete", folder)
        dialog.choice = nil
        await pause(0.4)
        dialog.values.camera = "某个摄像头"
        dialog.setResolution("3840x2160")
        dialog.values.viewMode = "whole"
        dialog.values.viewTurn = "90"
        dialog.limit = 5e9
        dialog.save()
        try await until("profile and limit saved") { dialog.saved }
        let kept = Store.json("prefs")
        try check(kept["configName"] == "我的老师" && kept["resolutions"]["某个摄像头"] == "3840x2160" && kept["viewTurn"] == "90", "profile, camera and view are stored")
        let limit = try await Backend.shared.storageStats()["limit"].double
        try check(limit == 5e9, "the storage limit is stored")
        dialog.page = .general
        await picture("settings-devices", folder)

        dialog.page = .voice
        dialog.setCustomWake("㐀㐁")
        dialog.save()
        try await until("an unknown word is refused") { !dialog.saving && !dialog.note.isEmpty }
        try check(!dialog.saved && app.settings.preferences.customWake.isEmpty, "nothing was saved")
        print("note", dialog.note)
        dialog.setCustomWake("小星星")
        dialog.save()
        try await until("asks to train the new word") { dialog.choice != nil }
        await picture("settings-ask-training", folder)
        dialog.choice = nil
        await pause(0.4)
        dialog.setCustomWake("")
        if ProcessInfo.processInfo.environment["STUDYPAL_TEST_WAV"] != nil {
            dialog.train()
            try check(dialog.training?.words == ["小派", "Hey Pal"], "both standard words can be trained")
            // Changing the word starts again, once the microphone is free.
            dialog.training?.start("Hey Pal")
            dialog.training?.start("小派")
            try await until("the second try") { (dialog.training?.step ?? 0) >= 2 }
            await picture("settings-training", folder)
            dialog.endTraining()
            try check(dialog.values.wakeProfiles.isEmpty, "stopping early keeps nothing")
            dialog.train()
            var heard: [String] = []
            for _ in 0..<700 where dialog.training != nil {
                if let guide = dialog.training?.guide, heard.last != guide { heard.append(guide) }
                await pause(0.05)
            }
            print("training said", heard)
            try check(dialog.training == nil && dialog.values.wakeProfiles.count == 1 && dialog.isTrained, "the word is trained")
            await picture("settings-trained", folder)
        }
        dialog.save()
        try await until("wake words saved") { dialog.saved }
        print("wake profiles", app.settings.preferences.wakeProfiles)
        dialog.close()
        await pause(0.4)
    }

    /// Attachments, thinking, tools, model and usage panels, search, and a long conversation.
    static func features(_ folder: URL) async throws {
        let app = AppModel.shared, library = app.library, tutor = app.tutor
        app.settings.preferences.theme = "light"
        library.newChat()
        tutor.start(.algebra)
        try await until("the example was sent") { tutor.pending }
        try await until("example answered") { !tutor.pending }
        await library.work.idle()
        let example = library.current.id
        let row = try await Backend.shared.conversation(example)[0]
        let ref = row.message["attachments"].array?.first?["id"].string ?? ""
        let stored = try await Backend.shared.attachment(chat: example, id: ref, thumbnail: false)
        try check(stored?.images.count == 1, "the picture is stored")

        let page = NSMutableData()
        var box = CGRect(x: 0, y: 0, width: 300, height: 400)
        let pdf = CGContext(consumer: CGDataConsumer(data: page)!, mediaBox: &box, nil)!
        for _ in 0..<2 {
            pdf.beginPDFPage(nil)
            pdf.fillEllipse(in: CGRect(x: 80, y: 120, width: 140, height: 140))
            pdf.endPDFPage()
        }
        pdf.closePDF()
        let sources: [Draft.Source] = [.init(page as Data, name: "讲义.pdf"), .init(Data("第一行\n第二行".utf8), name: "笔记.txt")]
        let added = await tutor.draft.add(sources)
        try check(added && tutor.draft.files.count == 2 && tutor.draft.files[0].pending_pdf == true, "PDF and text are ready")
        let refused = await tutor.draft.add([.init(Data([0xFF, 0xFE, 0x00]), name: "坏.txt")])
        try check(!refused && library.toast != nil, "a broken text file is refused")
        library.toast = nil
        // OpenCode's models have thinking levels. This address only looks like it.
        let service = ProcessInfo.processInfo.environment["STUDYPAL_TOUR_SERVICE"] ?? "http://127.0.0.1:9"
        app.settings.preferences.apis["chat"] = ServiceEndpoint(url: service + "/inference/go", model: "deepseek-v4.1-flash")
        tutor.models.load()
        try await until("models with levels") { tutor.models.adjustable }
        await tutor.models.save(effort: "high")
        tutor.draft.text = "认真想一想再回答"
        await picture("7-attachments", folder)
        tutor.send()
        try await until("thinking") { tutor.reply?.steps.first?.text.isEmpty == false }
        tutor.reply?.steps.first?.isOpen = true
        await picture("8-thinking", folder)
        try await until("thinking done") { tutor.reply?.steps.first?.state(current: true) == .done }
        // Tools need a real model, so their events are played here.
        tutor.receive("tool_started", ["name": "read_pdf", "call_id": "1", "args": ["pages": "2"], "file": "讲义.pdf"])
        try check(tutor.status == "正在使用工具", "tool status")
        tutor.receive("tool_finished", ["call_id": "1", "ok": true, "ms": 1200])
        tutor.receive("tool_started", ["name": "search_memory", "call_id": "2", "args": ["query": "平方根"]])
        tutor.receive("tool_finished", ["call_id": "2", "ok": false, "ms": 300, "error": ["code": "timeout"]])
        tutor.receive("usage", ["turn_id": "t", "input": 71200, "cache_hit": 52000, "output": 830, "reasoning": 400, "cost": ["amount": .number(0.034), "currency": "CNY"]])
        tutor.receive("context", ["conversation_id": .string(library.current.id), "used": 82000, "limit": 256000, "window": 1000000, "compact_at": 179200,
                                  "parts": [["key": "history", "tokens": 52000], ["key": "memory", "tokens": 3000], ["key": "input", "tokens": 9000], ["key": "system", "tokens": 18000]]])
        let reply = tutor.reply
        try await until("thoughtful answer") { !tutor.pending }
        try check(reply?.steps.map { $0.state(current: false) } == [.done, .done, .fail], "steps are settled")
        reply?.steps[2].isOpen = true
        await pause(0.4)
        await picture("9-steps", folder)
        for (panel, name) in [(ChatUsage.Panel.usage, "9-usage"), (.context, "9-context")] {
            tutor.usage.panel = panel
            await picture(name, folder)
            tutor.usage.panel = nil
            await pause(0.4)
        }
        await library.work.idle()
        library.open(nil)
        library.open(example)
        try await until("reopened example") { library.current.id == example && library.current.messages.count == 4 }
        let again = library.current.messages[3]
        await again.loadSteps()
        print("thought read back:", again.steps.first?.text.count ?? 0, "stored rows differ from the played tools")
        await pause(0.4)
        tutor.models.panelOpen = true
        await pause(0.5)
        await picture("10-model", folder)
        tutor.models.panelOpen = false
        await pause(0.4)
        app.settings.preferences.theme = "dark"
        app.dialog.open(.api)
        await picture("settings-dark", folder)
        app.dialog.page = .storage
        await picture("settings-dark-storage", folder)
        app.dialog.close()
        await pause(0.4)
        app.settings.preferences.language = "en"
        for page in [SettingsPage.voice, .chat, .storage, .about] {
            app.dialog.open(page)
            await picture("settings-english-" + page.rawValue, folder)
        }
        if let home = ProcessInfo.processInfo.environment["STUDYPAL_TOUR_DOWNLOADS"] {
            app.dialog.exportDiagnostics()
            try await until("diagnostics exported") { app.dialog.choice != nil }
            print("exported", (try? FileManager.default.contentsOfDirectory(atPath: home)) ?? [])
            await picture("settings-exported", folder)
        }
        app.dialog.close()
        app.settings.preferences.language = "zh-CN"
        app.settings.preferences.theme = "light"
        await pause(0.4)

        let found = library.search("示例"), all = library.search("展开")
        print("search", found.count, all.count)
        try check(library.search("展开 圈出").contains { $0.id == example }, "search finds every word")

        library.newChat()
        library.current.title = "长对话"
        library.current.messages = (0..<200).map { i in
            ChatMessage(body: ["role": .string(i % 2 == 0 ? "user" : "assistant"), "text": .string(i % 2 == 0 ? "第 \(i) 问：$x^\(i % 9)$ 怎么来的？" : sample)])
        }
        await pause(3)
        let watch = Stalls()
        tutor.draft.text = "认真想：长对话里流式回答"
        tutor.send()
        try await until("long chat answered") { !tutor.pending }
        await pause(0.5)
        print("long conversation: longest stall \(Int(watch.stop() * 1000)) ms, over 50 ms: \(watch.slow)")
        await picture("11-long", folder)

        tutor.draft.text = "停一下"
        tutor.send()
        try await until("asked again") { tutor.reply != nil }
        tutor.stop()
        try check(!tutor.pending && tutor.status == "已停止回答", "stopped")
        await library.work.idle()
    }
    /// How long the main thread was busy at a time.
    @MainActor final class Stalls {
        private(set) var longest = 0.0, slow = 0
        private var last = CACurrentMediaTime(), timer: Timer?
        init() {
            let timer = Timer(timeInterval: 0.005, repeats: true) { [weak self] _ in MainActor.assumeIsolated { self?.tick() } }
            RunLoop.main.add(timer, forMode: .common)
            self.timer = timer
        }
        private func tick() {
            let now = CACurrentMediaTime(), gap = now - last
            longest = max(longest, gap)
            if gap > 0.05 { slow += 1 }
            last = now
        }
        func stop() -> Double {
            timer?.invalidate()
            return longest
        }
    }
}
#endif
