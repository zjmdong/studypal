#if DEBUG
import SwiftUI

/// Walks through the app on test data and saves pictures of its window:
/// STUDYPAL_TEST_DATA_DIR=… STUDYPAL_TOUR=<folder> StudyPal.app/Contents/MacOS/studypal
@MainActor enum Tour {
    static func runIfAsked() {
        guard let folder = ProcessInfo.processInfo.environment["STUDYPAL_TOUR"], Store.testFolder != nil else { return }
        // Continues after the app was opened again by an update.
        if let log = ProcessInfo.processInfo.environment["STUDYPAL_TOUR_LOG"] { freopen(log, "a", stdout) }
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
    static func until(_ what: String, _ seconds: Int = 10, _ test: () -> Bool) async throws {
        for _ in 0..<seconds * 20 where !test() { await pause(0.05) }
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
    /// VoiceOver has to have a name for every control on screen. Menus do not tell theirs in here.
    static func names(_ place: String) async throws {
        // SwiftUI builds its accessibility tree only once somebody asks for it.
        NSApp.accessibilitySetValue(true, forAttribute: .init(rawValue: "AXEnhancedUserInterface"))
        await pause(0.4)
        let roles: Set<String> = ["AXButton", "AXPopUpButton", "AXCheckBox", "AXRadioButton", "AXSlider", "AXTextField", "AXTextArea"]
        var controls = 0, nameless: [String] = []
        // SwiftUI's nodes have the methods without declaring the protocol.
        func read(_ element: NSObject, _ key: String) -> Any? { element.responds(to: Selector(key)) ? element.value(forKey: key) : nil }
        func text(_ element: NSObject, _ keys: [String]) -> String { keys.lazy.compactMap { read(element, $0) as? String }.first { !$0.isEmpty } ?? "" }
        func look(_ element: NSObject) {
            let role = read(element, "accessibilityRole") as? String ?? "", kind = read(element, "accessibilitySubrole") as? String ?? ""
            if role == "AXScrollBar" { return }
            if roles.contains(role), !["AXCloseButton", "AXMinimizeButton", "AXZoomButton", "AXFullScreenButton"].contains(kind) {
                controls += 1
                var name = text(element, ["accessibilityLabel", "accessibilityTitle", "accessibilityPlaceholderValue"])
                if name.isEmpty, let title = read(element, "accessibilityTitleUIElement") as? NSObject { name = text(title, ["accessibilityLabel", "accessibilityTitle", "accessibilityValue"]) }
                // The text of a message is its own name.
                if name.isEmpty, role == "AXTextArea" { name = text(element, ["accessibilityValue"]) }
                if name.isEmpty { nameless.append("\(role) \(type(of: element)) \(read(element, "accessibilityFrame") ?? "")") }
            }
            for child in read(element, "accessibilityChildren") as? [NSObject] ?? [] { look(child) }
        }
        if let window = NSApp.windows.first(where: { $0.isVisible && $0.sheetParent != nil }) ?? NSApp.windows.first(where: { $0.isVisible && $0.canBecomeMain }) { look(window) }
        nameless.forEach { print("no name:", $0) }
        try check(controls > 1 && nameless.isEmpty, "\(place): \(controls) controls have names")
    }
    /// Where a control is, in the coordinates of its window.
    static func frame(of role: String, in view: NSView) throws -> NSRect {
        NSApp.accessibilitySetValue(true, forAttribute: .init(rawValue: "AXEnhancedUserInterface"))
        func look(_ element: NSObject) -> NSRect? {
            if element.responds(to: Selector(("accessibilityRole"))), element.value(forKey: "accessibilityRole") as? String == role { return (element.value(forKey: "accessibilityFrame") as? NSValue)?.rectValue }
            guard element.responds(to: Selector(("accessibilityChildren"))) else { return nil }
            return (element.value(forKey: "accessibilityChildren") as? [NSObject] ?? []).lazy.compactMap(look).first
        }
        guard let window = view.window, let found = look(view) else { throw Unexpected(what: "no \(role)") }
        return window.convertFromScreen(found)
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
        if ProcessInfo.processInfo.environment["STUDYPAL_TOUR_PART"] == "update" {
            try await until("settings loaded") { !app.settings.builtin.isEmpty }
            try await update(folder)
            return print("TOUR DONE")
        }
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
        switch ProcessInfo.processInfo.environment["STUDYPAL_TOUR_PART"] {
        case "live":
            try await live(folder)
            return print("TOUR DONE")
        case "sidebar":
            try await sidebar(folder)
            return print("TOUR DONE")
        case "boards":
            try await boards(folder)
            return print("TOUR DONE")
        default: break
        }
        await picture("1-home", folder)
        try await names("home")
        app.settings.preferences.theme = "light"
        await picture("1-home-light", folder)
        for page in SettingsPage.allCases {
            app.dialog.open(page)
            await pause(0.5)
            await picture("settings-" + page.rawValue, folder)
            try await names(page.rawValue)
        }
        try check(NSApp.windows.filter { $0.isVisible && $0.sheetParent != nil }.count == 1, "settings open inside the main window")
        app.dialog.page = .general
        app.dialog.values.theme = "dark"
        try await until("a choice is applied at once", 1) { app.settings.preferences.theme == "dark" && app.dialog.saved && !app.dialog.note.isEmpty }
        app.dialog.values.theme = "light"
        app.dialog.values.nickname = "小明"
        try await until("typing is saved by itself") { app.dialog.saved && app.settings.preferences.nickname == "小明" }
        await picture("settings-saved", folder)
        try await until("the note goes away", 5) { app.dialog.note.isEmpty }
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
        library.setFolded(math.id, true)
        await picture("2-folded", folder)
        library.setFolded(math.id, false)
        await pause(0.4)
        // Rows: the three pages, the heading, the default project and its note, 高二数学 and its chat.
        let sidebar = try find(NSOutlineView.self), drag = ChatDrag.shared, home = library.defaultProject!.id
        try check(drag.chat == nil, "no chat is lifted by drawing the sidebar")
        for row in 0..<sidebar.numberOfRows { print("row", row, sidebar.rect(ofRow: row)) }
        let real = drag.held
        drag.held = { true }
        defer { drag.held = real }
        let lifted = try Drag(sidebar, row: sidebar.numberOfRows - 1)
        try check(drag.chat == first, "the drag knows its chat")
        try await until("a layer takes the drag") { drag.active }
        await pause(0.2)
        for (theme, back) in [("dark", 3), ("light", 4)] {
            app.settings.preferences.theme = theme
            await pause(0.3)
            lifted.move(to: sidebar.numberOfRows - back)
            try await until("the project under the pointer lights up") { drag.over == home }
            await picture("2-drag-" + theme, folder)
        }
        lifted.move(to: sidebar.numberOfRows - 2)
        try await until("its own project says so") { drag.over == math.id && !lifted.fits }
        await picture("2-drag-own", folder)
        for _ in 0..<40 {
            lifted.move(to: sidebar.numberOfRows - 3, quietly: true)
            guard drag.over == home else { throw Unexpected(what: "the target flickers") }
            await pause(0.01)
        }
        lifted.move(to: 1)
        try await until("nothing lights up elsewhere") { drag.over == nil }
        lifted.move(to: sidebar.numberOfRows - 3)
        try await until("back over the other project") { drag.over == home }
        try check(lifted.drop(), "the drop is taken")
        try await until("the drop moves the chat") { library.chats[first]?.project_id == home && !drag.active }
        library.move(first, to: math.id)
        try await until("moved back") { library.chats[first]?.project_id == math.id }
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
        try await until("the rest is stored") { !dialog.saving }
        try check(!dialog.saved && dialog.isProblem && app.settings.preferences.configs.last?.prompt == standard, "an empty prompt is refused")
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
        dialog.setLimit(5e9)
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

    /// A whole live session with a recorded desk and voice: the real capture process, a stand-in service.
    static func live(_ folder: URL) async throws {
        let app = AppModel.shared, library = app.library, tutor = app.tutor, study = tutor.study
        app.settings.preferences.volume = 5
        app.settings.preferences.followUp = true
        study.begin()
        try check(study.live && library.current.title == "纸上学习", "the session began")
        await picture("live-1-opening", folder)
        let watch = Stalls()
        try await until("camera and microphone are on", 30) { study.camera.isOn && study.microphone.isOn }
        try await until("the page is shown", 20) { study.preview.visible }
        try await until("heard its name") { study.listening }
        if let picture = study.preview.picture {
            print("preview \(picture.width) × \(picture.height), shown at \(study.preview.side), camera \(study.cameraMode)")
            let size = study.cameraMode.components(separatedBy: " ").compactMap(Int.init)
            try check(max(picture.width, picture.height) >= min(study.preview.side, size.prefix(2).max() ?? 0), "the picture is as fine as its place")
        }
        await picture("live-2-listening", folder)
        try await until("the question was understood", 20) { library.current.messages.first?.body["role"].string == "user" }
        let question = library.current.messages[0]
        print("question", question.text, question.body["attachments"].array?.map { $0["name"].string ?? "" } ?? [])
        try check(question.body["attachments"].array?.first?["camera"].bool == true, "the page belongs to the question")
        try await until("speaking") { tutor.speaking }
        try await until("answered") { !tutor.pending }
        await picture("live-3-answer", folder)
        try await until("listens for a follow-up", 20) { study.listening }
        try await until("the follow-up was understood", 20) { library.current.messages.count >= 3 }
        try await until("the follow-up was answered", 20) { !tutor.pending && library.current.messages.count >= 4 && !tutor.speaking }
        print("live session: longest stall \(Int(watch.stop() * 1000)) ms, over 50 ms: \(watch.slow)")
        print("timing", library.current.messages[1].body["timing"])
        try await names("live-3-answer")

        app.settings.preferences.followUp = false
        tutor.draft.text = "打字问一句"
        tutor.send()
        try await until("a typed question is asked with the page", 20) { library.current.messages.count >= 5 && library.current.messages[4].text == "打字问一句" }
        try check(tutor.draft.isEmpty, "the question field is empty again")
        try await until("the typed answer began") { tutor.reply != nil }
        tutor.stop()
        try check(!tutor.pending && tutor.status == "已停止回答，可以继续提问", "stopped")
        await pause(1)
        try check(!tutor.pending, "nothing arrives after stopping")
        let kept = library.current.messages.count

        study.listen()
        try await until("asked by hand") { study.listening }
        study.finishListening()
        try check(tutor.status == "正在转写", "stopped listening")
        try await until("settled") { !tutor.pending && !study.listening && tutor.status != "正在转写" }
        print("after silence: [\(tutor.status)], messages \(kept) → \(library.current.messages.count)")

        study.set(.camera, false)
        try await until("camera off") { study.camera == .off }
        await picture("live-4-camera-off", folder)
        study.showExample()
        try await until("example") { study.example }
        await picture("live-5-example", folder)
        try await names("live-5-example")
        study.set(.microphone, false)
        try await until("microphone off") { study.microphone == .off }
        study.set(.camera, true)
        study.set(.microphone, true)
        // Started from a terminal the app may not use the camera. The session goes on without it.
        try await until("microphone on again", 20) { study.microphone.isOn && !study.camera.isWaiting }
        print("camera", study.camera)
        await picture("live-5-no-camera", folder)
        study.toggleReadAloud()
        study.toggleGesture()
        try check(!study.readAloud && !study.gestureWake && Store.value("liveReadAloud", true) == false, "switches are remembered")

        // Saved settings reach a running session.
        app.dialog.open(.chat)
        app.dialog.values.zh = "你好小派"
        app.dialog.save()
        try await until("settings saved") { app.dialog.saved || app.dialog.choice != nil }
        print("saved, asks for training:", app.dialog.choice != nil)
        app.dialog.close()
        try await until("the session goes on", 30) { study.live && study.camera.isOn && study.microphone.isOn }
        study.toggleReadAloud()
        study.toggleGesture()

        // Training a wake word needs the microphone. Afterwards the session goes on.
        app.dialog.open(.voice)
        app.dialog.train()
        try await until("training listens", 20) { (app.dialog.training?.guide.isEmpty == false && app.dialog.training?.guide != "正在准备麦克风…") }
        app.dialog.endTraining()
        app.dialog.close()
        try await until("the session goes on after a training", 30) { study.live && study.camera.isOn && study.microphone.isOn }

        // A capture process that dies ends the session with a message.
        let killer = Process()
        killer.executableURL = URL(fileURLWithPath: "/bin/sh")
        killer.arguments = ["-c", "kill -9 $(ps -axo pid,ppid,args | awk '$2 == \(getpid()) && $4 == \"--sensors\" {print $1}')"]
        try killer.run()
        killer.waitUntilExit()
        print("kill said", killer.terminationStatus)
        try await until("a lost capture process ends the session") { !study.live }
        print("said [\(tutor.status)]")
        try check(!tutor.status.isEmpty, "says why")
        await picture("live-6-lost", folder)
        study.begin()
        try await until("a new session starts", 30) { study.camera.isOn && study.microphone.isOn }
        for theme in ["light", "dark"] {
            app.settings.preferences.theme = theme
            await picture("live-7-" + theme, folder)
        }
        app.settings.preferences.language = "en"
        let window = NSApp.windows.first { $0.canBecomeMain }!
        window.setContentSize(NSSize(width: 760, height: 570))
        await picture("live-8-small-english", folder)
        app.settings.preferences.language = "zh-CN"
        window.setContentSize(NSSize(width: 1160, height: 780))
        let chat = library.current.id
        study.end()
        try check(library.current.messages.last?.text.hasPrefix("实时学习已结束") == true, "the end is written down")
        await picture("live-9-ended", folder)
        await library.work.idle()
        library.open(nil)
        library.open(chat)
        try await until("read back") { library.current.id == chat && !library.current.messages.isEmpty }
        let ref = library.current.messages[0].body["attachments"].array?.first?["id"].string ?? ""
        let file = try await Backend.shared.attachment(chat: chat, id: ref, thumbnail: false)
        try check(file?.images.count == 1 && file?.camera == true, "the photo is stored")
        study.begin()
        try await until("a third session", 30) { study.camera.isOn }
        // Quitting ends and records it.
    }

    /// Memories, files, cleaning up and the developer panel.
    static func boards(_ folder: URL) async throws {
        let app = AppModel.shared, library = app.library, tutor = app.tutor, memories = app.memories, shelf = app.shelf, space = tutor.space
        app.settings.preferences.volume = 5
        library.board = .memory
        try await until("memories") { memories.loaded }
        await picture("memory-empty", folder)
        library.board = .files
        try await until("files") { shelf.items != nil }
        try check(shelf.items!.isEmpty, "no files yet")
        await picture("files-empty", folder)
        library.board = nil

        let refused = await library.createProject("高二数学")
        try check(refused == nil, "project")
        let math = library.projects.first { $0.name == "高二数学" }!
        library.newChat(in: math.id)
        tutor.start(.algebra)
        try await until("asked with a picture") { tutor.pending }
        try await until("answered") { !tutor.pending }
        // A long conversation, so that jumping to its first question has to scroll.
        library.current.messages += (0..<30).map { ChatMessage(body: ["role": .string($0 % 2 == 0 ? "user" : "assistant"), "text": .string($0 % 2 == 0 ? "第 \($0) 问" : sample)]) }
        library.save()
        await library.work.idle()
        let first = library.current.id
        library.newChat(in: library.defaultProject?.id)
        let page = NSMutableData()
        var box = CGRect(x: 0, y: 0, width: 300, height: 400)
        let pdf = CGContext(consumer: CGDataConsumer(data: page)!, mediaBox: &box, nil)!
        for _ in 0..<2 {
            pdf.beginPDFPage(nil)
            pdf.fillEllipse(in: CGRect(x: 80, y: 120, width: 140, height: 140))
            pdf.endPDFPage()
        }
        pdf.closePDF()
        _ = await tutor.draft.add([.init(page as Data, name: "讲义.pdf"), .init(Data("第一行\n第二行 x^2".utf8), name: "笔记.txt")])
        tutor.draft.text = "看看讲义"
        tutor.send()
        try await until("the second answer") { !tutor.pending }
        // Desk photos, as a live session stores them.
        let photo = try await Backend.shared.files(kind: "image", origin: "upload", project: nil, chat: nil, query: nil, offset: 0, limit: 1)[0]["id"].string!
        let image = try await Backend.shared.openFile(photo, preview: false).decoded(FileData.self).images[0]
        library.live = true
        let shots = (0..<3).map { _ in FileData(id: makeID(), name: "本轮纸面.jpg", images: [image], camera: true) }
        for shot in shots {
            library.files[shot.id] = shot
            library.current.messages.append(ChatMessage(body: ["role": "user", "text": "指着问", "attachments": [["id": .string(shot.id), "name": .string(shot.name), "camera": true]]]))
        }
        library.save()
        library.live = false
        await library.work.idle()
        let second = library.current.id

        library.board = .files
        try await until("all files") { shelf.items?.count == 4 }
        print("files", shelf.items!.map { "\($0.kind) \($0.title) \($0.count) \(Int($0.size ?? 0))" })
        try check(shelf.items!.map(\.at) == shelf.items!.map(\.at).sorted(by: >), "newest first")
        await pause(0.8)
        await picture("files", folder)
        try await names("files")
        shelf.kind = "camera"
        try await until("only photos") { shelf.items?.map(\.kind) == ["camera"] }
        shelf.view(shelf.items![0])
        try await until("photo sheet") { shelf.photos?.ids.count == 3 }
        await pause(0.8)
        await picture("files-photos", folder)
        try await names("files-photos")
        shelf.photos = nil
        shelf.kind = ""
        shelf.query = "笔记"
        try await until("found by name") { shelf.items?.map(\.name) == ["笔记.txt"] }
        shelf.view(shelf.items![0])
        try await until("text opens") { shelf.viewed?.text.contains("第二行") == true }
        shelf.viewed = nil
        shelf.query = "没有这个"
        try await until("nothing found") { shelf.items?.isEmpty == true }
        await picture("files-none", folder)
        shelf.query = ""
        shelf.project = math.id
        try await until("only this project") { shelf.items?.count == 1 && shelf.items?[0].chat == first }
        shelf.visit(shelf.items![0])
        try await until("jumped") { library.board == nil && library.current.id == first && library.target == nil }
        await pause(0.5)
        await picture("files-jumped", folder)
        shelf.project = ""

        // Memories come from a model, so these are written straight into the test database.
        let database = try FileManager.default.subpathsOfDirectory(atPath: Store.testFolder!).first { $0.hasSuffix("history.sqlite3") || $0.hasSuffix(".db") || $0.hasSuffix(".sqlite") }
        guard let database else { throw Unexpected(what: "no database in \(try FileManager.default.subpathsOfDirectory(atPath: Store.testFolder!))") }
        let now = nowMS(), day: Int64 = 86_400_000
        let texts = [("weakness", "解二次方程时常漏掉负根"), ("weakness", "配方时忘记两边同时加"), ("strength", "因式分解已经很熟"), ("preference", "喜欢先看图再看公式"),
                     ("habit", "晚上九点以后做数学"), ("goal", "期末数学考到 120 分"), ("profile", "高二学生"), ("event", "下周三有函数小测"), ("note", "用人教版教材")]
        var sql = ""
        for (i, item) in texts.enumerated() {
            let chat = i == 0 ? first : second, scope = i == 0 ? "project:" + math.id : "global"
            let other = i == 1 ? ",(SELECT x.id FROM turns x JOIN conversations d ON d.id=x.conversation_id WHERE d.client_id='\(first)' LIMIT 1)" : ""
            let made = now - Int64(i) * 3 * day
            sql += "INSERT INTO memory_items(id,text,type,scope,sources,valid_from,created_at,updated_at) "
            sql += "SELECT 'm\(i)','\(item.1)','\(item.0)','\(scope)',json_array(t.id\(other)),0,\(made),\(now) "
            sql += "FROM turns t JOIN conversations c ON c.id=t.conversation_id WHERE c.client_id='\(chat)' ORDER BY t.seq LIMIT 1;"
        }
        func write(_ sql: String) throws {
            let tool = Process()
            tool.executableURL = URL(fileURLWithPath: "/usr/bin/sqlite3")
            tool.arguments = [Store.testFolder! + "/" + database, "PRAGMA busy_timeout=3000;PRAGMA foreign_keys=ON;" + sql]
            tool.standardOutput = nil
            try tool.run()
            tool.waitUntilExit()
            try check(tool.terminationStatus == 0, "test data written")
        }
        try write(sql)
        library.board = .memory
        try await until("nine memories") { memories.notes.count == 9 }
        await pause(1)
        await picture("memory", folder)
        try await names("memory")
        print("model", memories.model as Any, "stats", memories.stats as Any)
        memories.pretend((0..<400).map { (i: Int) -> Memories.Point in
            let t = Double(i)
            return Memories.Point(x: sin(t), y: cos(t * 1.7), z: sin(t * 0.6), fresh: i % 60 == 0)
        })
        await pause(2)
        let watch = Stalls()
        await pause(2)
        print("cloud: longest stall \(Int(watch.stop() * 1000)) ms")
        app.settings.preferences.theme = "light"
        await picture("memory-cloud-light", folder)
        memories.query = "函数"
        try await until("found by word") { memories.found.count < 9 && !memories.found.isEmpty }
        print("found", memories.found.map(\.text))
        memories.query = ""
        memories.project = math.id
        try check(memories.found.map(\.id) == ["m0"], "only this project")
        memories.project = ""
        memories.pin(memories.notes.first { $0.id == "m3" }!)
        try await until("pinned") { memories.groups.first?.name == "置顶" }
        memories.editing = "m2"
        await picture("memory-editing", folder)
        try await names("memory-editing")
        await memories.update(memories.notes.first { $0.id == "m2" }!, "因式分解很熟了")
        try check(memories.editing == nil && memories.notes.contains { $0.text == "因式分解很熟了" }, "changed")
        memories.remove(memories.notes.first { $0.id == "m4" }!)
        await pause(0.5)
        await picture("memory-delete", folder)
        let question = library.question
        library.question = nil
        question?.action()
        try await until("deleted") { memories.notes.count == 8 }
        for format in ["markdown", "json"] {
            library.toast = nil
            memories.export(format)
            try await until("exported " + format) { library.toast != nil }
            print("said", library.toast!.text)
        }
        memories.setOn(false)
        try await until("off") { !memories.on && memories.loaded }
        await pause(0.4)
        await picture("memory-off", folder)
        memories.setOn(true)
        let sources = await memories.sources(memories.notes.first { $0.id == "m1" }!)
        try check(sources?.count == 2, "two sources")
        memories.visit(sources!.first { $0.chat.id == second }!)
        try await until("jumped to the source") { library.board == nil && library.current.id == second && library.target == nil }
        library.archive(math, true)
        try await until("archived") { library.project(math.id)?.archived == true }
        library.visit(first) { _ in true }
        try check(library.toast?.label == "恢复并打开", "an archived project is not opened by itself")
        library.toast?.action?()
        try await until("restored and opened") { library.current.id == first }
        app.settings.preferences.language = "en"
        library.board = .memory
        await pause(0.6)
        await picture("memory-english", folder)
        library.board = .files
        await pause(1)
        await picture("files-english", folder)
        app.settings.preferences.language = "zh-CN"
        library.board = .memory
        await pause(0.5)
        memories.clear()
        let all = library.question
        library.question = nil
        all?.action()
        try await until("all cleared") { memories.notes.isEmpty }

        // Deleting files, then the reminder of a full disk.
        library.board = .files
        try await until("files again") { shelf.items?.count == 4 }
        shelf.remove(shelf.items!.first { $0.name == "笔记.txt" }!)
        let gone = library.question
        library.question = nil
        gone?.action()
        try await until("one less") { shelf.items?.count == 3 }
        try await Backend.shared.setStorageLimit(2_000_000_000)
        // Only the sizes on record are this large.
        try write("UPDATE attachments SET disk_bytes=620000000 WHERE origin='camera'")
        await space.load()
        try check(space.stats?.state == "near", "nearly full")
        await pause(0.4)
        await picture("files-near", folder)
        try write("UPDATE attachments SET disk_bytes=700000000 WHERE origin='camera'")
        await space.load()
        try check(space.full, "full")
        if space.question == nil { space.askToClean() }
        try await until("asks to clean") { space.question != nil }
        await pause(0.4)
        await picture("files-clean", folder)
        try await names("files-clean")
        space.question?.answer(true)
        try await until("photos went first") { shelf.items?.contains { $0.isCamera && $0.count == 3 } == false }
        print("left", shelf.items!.map { "\($0.kind) \($0.count)" }, "state", space.stats?.state ?? "")
        library.open(second)
        try await until("the chat is still there") { library.current.id == second }
        await pause(0.5)
        await picture("files-deleted-in-chat", folder)

        let developer = app.developer
        developer.toggle()
        try await until("developer mode") { developer.enabled }
        developer.isOpen = true
        await pause(0.4)
        developer.demo()
        try await until("a demo turn") { !developer.rows.isEmpty }
        await pause(0.4)
        await picture("developer", folder)
        try await names("developer")
        library.toast = nil
        developer.export(developer.rows[0]["turn_id"].string ?? "")
        try await until("turn exported") { library.toast != nil }
        developer.toggle()
        try await until("developer mode off") { !developer.enabled && !developer.isOpen }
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
        // The knob follows the pointer between the levels and settles on the nearest one.
        if let panel = NSApp.windows.first(where: { $0.isVisible && $0.parent != nil && $0.frame.width < 400 }), let view = panel.contentView {
            func mouse(_ type: NSEvent.EventType, _ x: CGFloat) {
                let at = NSPoint(x: x, y: slider.midY)
                if let event = NSEvent.mouseEvent(with: type, location: at, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: panel.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1) { NSApp.postEvent(event, atStart: false) }
            }
            let slider = try frame(of: "AXSlider", in: view)
            let before = tutor.models.effort
            // The slider keeps the main thread while the button is down, so the hand moves by a timer.
            let knob = try find(LevelSlider.Knob.self), from = knob.doubleValue
            var beat = 0, way: [Double] = []
            let hand = Timer(timeInterval: 1 / 60, repeats: true) { _ in
                MainActor.assumeIsolated {
                    beat += 1
                    way.append(knob.doubleValue)
                    let start = slider.minX + 14 + (slider.width - 28) * from / knob.maxValue
                    if beat <= 40 { mouse(.leftMouseDragged, start + (slider.minX + 14 - start) * CGFloat(beat) / 40) }
                    if beat == 60 { mouse(.leftMouseUp, slider.minX + 14) }
                }
            }
            RunLoop.main.add(hand, forMode: .common)
            mouse(.leftMouseDown, slider.minX + 14 + (slider.width - 28) * from / knob.maxValue)
            await pause(1.6)
            hand.invalidate()
            await picture("10-slider-low", folder)
            let jump = zip(way, way.dropFirst()).map { abs($0 - $1) }.max() ?? 9
            try check(jump < 0.45 && way.last == 0, "the knob glides, largest step \(String(format: "%.2f", jump)) levels")
            print("thinking level", before, "to", tutor.models.effort)
            try check(tutor.models.effort != before, "the slider sets the level")
        }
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
        // Text and colour below the field show how clear its glass is.
        // It is frosted while another app is in front.
        func front() async {
            for _ in 0..<20 where NSApp.keyWindow == nil || !NSApp.isActive {
                NSApp.activate(ignoringOtherApps: true)
                NSApp.windows.first { $0.isVisible && $0.canBecomeMain }?.makeKeyAndOrderFront(nil)
                await pause(0.1)
            }
        }
        func scrolls(_ view: NSView) -> [NSScrollView] { (view as? NSScrollView).map { [$0] } ?? view.subviews.flatMap(scrolls) }
        let thread = NSApp.windows.compactMap(\.contentView).flatMap(scrolls).max { ($0.documentView?.frame.height ?? 0) < ($1.documentView?.frame.height ?? 0) }!
        thread.contentView.scroll(to: NSPoint(x: 0, y: thread.contentView.bounds.minY - 330))
        thread.reflectScrolledClipView(thread.contentView)
        await front()
        await picture("11-long-glass", folder)
        app.settings.preferences.theme = "dark"
        await front()
        await picture("11-long-glass-dark", folder)
        app.settings.preferences.theme = "light"

        tutor.draft.text = "停一下"
        tutor.send()
        try await until("asked again") { tutor.reply != nil }
        tutor.stop()
        try check(!tutor.pending && tutor.status == "已停止回答", "stopped")
        await library.work.idle()
    }
    // MARK: Updates

    /// Runs in the app before the update and again in the one after it.
    static func update(_ folder: URL) async throws {
        let app = AppModel.shared, updates = app.updates, library = app.library
        let service = ProcessInfo.processInfo.environment["STUDYPAL_TOUR_SERVICE"]!
        let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? ""
        func offer(_ mode: String) async throws { _ = try await URLSession.shared.data(from: URL(string: service + "/mode/" + mode)!) }
        print("version", version)
        if library.projects.contains(where: { $0.name == "更新测试" }) {
            try check(app.settings.preferences.nickname == "小明", "settings kept")
            try check(Store.value("skippedUpdate", "") == "0.1.13-test", "small values kept")
            app.dialog.open(.updates)
            await updates.check(automatic: false)
            try check(updates.result == "已是最新版本" && updates.phase == .idle, "nothing newer")
            await picture("update-after", folder)
            app.dialog.close()
            return
        }
        let refused = await library.createProject("更新测试")
        try check(refused == nil, "project")
        app.settings.preferences.nickname = "小明"
        await library.work.idle()

        app.dialog.open(.updates)
        try await offer("old")
        await updates.check(automatic: false)
        try check(updates.result == "已是最新版本", "an older release is no update")
        await picture("update-latest", folder)
        func ask(_ mode: String) async throws {
            try await offer(mode)
            await updates.check(automatic: false)
            try check(updates.phase == .offer && updates.asks, "offered: " + mode)
        }
        try await ask("damaged")
        await picture("update-offer", folder)
        updates.download()
        try await until("damaged package refused", 30) { updates.phase == .offer }
        try check(updates.failure.contains("签名"), updates.failure)
        await picture("update-damaged", folder)
        updates.dismiss()
        for mode in ["cut", "missing"] {
            try await ask(mode)
            updates.download()
            try await until("download failed: " + mode, 30) { updates.phase == .offer && !updates.failure.isEmpty }
            print("said", updates.failure)
            updates.dismiss()
        }
        try await ask("slow")
        updates.download()
        try await until("progress") { updates.received > 0 && updates.total != nil }
        await picture("update-download", folder)
        updates.dismiss()
        try check(updates.phase == .idle && updates.result == "已取消下载", "cancelled")
        await pause(0.5)
        try await ask("broken")
        updates.download()
        try await until("a signed package that is no app", 30) { updates.phase == .verified }
        updates.install()
        try await until("not installed", 30) { updates.phase == .offer }
        print("said", updates.failure)
        try check(FileManager.default.isExecutableFile(atPath: Bundle.main.executablePath!), "the app is still in place")
        updates.skip()
        try await until("skipped") { updates.phase == .idle && updates.result == "已跳过此版本" }
        Store.set("updateCheckedAt", 0)
        await updates.check(automatic: true)
        try check(updates.phase == .idle && updates.result == "已跳过此版本", "a skipped version is not offered by itself")
        Store.set("skippedUpdate", JSON.null)
        await updates.configure()
        await updates.check(automatic: true)
        try check(updates.phase == .idle && updates.result == "已跳过此版本", "only one automatic check a day")
        Store.set("updateCheckedAt", 0)
        app.settings.preferences.updateAutomatic = false
        await updates.check(automatic: true)
        try check(updates.phase == .idle, "no automatic check when it is off")
        app.settings.preferences.updateAutomatic = true
        app.dialog.close()
        await pause(0.5)
        try await offer("good")
        await updates.check(automatic: true)
        // The app's own check, ten seconds after the start, may be under way instead of this one.
        try await until("offered by itself") { updates.phase == .offer }
        app.tutor.study.pretend(1)
        try check(!updates.asks, "waits during a study session")
        app.tutor.study.pretend(0)
        try await until("asks afterwards") { updates.asks }
        app.settings.preferences.language = "en"
        app.settings.preferences.theme = "dark"
        await picture("update-offer-english", folder)
        app.settings.preferences.language = "zh-CN"
        Store.set("skippedUpdate", "0.1.13-test")
        updates.download()
        try await until("verified", 30) { updates.phase == .verified }
        await picture("update-verified", folder)
        updates.install()
        // The app now quits and the new one goes on above.
        await pause(20)
        try check(false, "restart")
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
            if gap > 0.05 { slow += 1; print("  busy for \(Int(gap * 1000)) ms") }
            last = now
        }
        func stop() -> Double {
            timer?.invalidate()
            return longest
        }
    }
}

/// A chat dragged from its row, told to the views the way AppKit tells them. A test cannot move the real pointer.
@MainActor private final class Drag: NSObject, @preconcurrency NSDraggingInfo {
    private let list: NSOutlineView
    private var under: NSView?
    private(set) var fits = false
    let draggingPasteboard = NSPasteboard(name: .init("com.studypal.tour.\(getpid())"))
    private(set) var draggingLocation = NSPoint.zero
    init(_ list: NSOutlineView, row: Int) throws {
        self.list = list
        super.init()
        guard let writer = list.dataSource?.outlineView?(list, pasteboardWriterForItem: list.item(atRow: row) as Any) else { throw Tour.Unexpected(what: "row \(row) cannot be dragged") }
        draggingPasteboard.clearContents()
        draggingPasteboard.writeObjects([writer])
    }
    func move(to row: Int, quietly: Bool = false) {
        let box = list.rect(ofRow: row)
        draggingLocation = list.convert(NSPoint(x: box.midX, y: box.midY), to: nil)
        // The innermost view that asked for drags gets it.
        fits = false
        var view = list.window?.contentView?.superview?.hitTest(draggingLocation), taken: NSView?
        while let one = view, taken == nil {
            if !one.registeredDraggedTypes.isEmpty {
                taken = one
                fits = (one === under ? one.draggingUpdated(self) : one.draggingEntered(self)) != []
            }
            view = one.superview
        }
        if under !== taken { under?.draggingExited(self) }
        under = taken
        if !quietly { print("drag over row", row, taken.map { String(describing: type(of: $0)) } ?? "nothing") }
    }
    func drop() -> Bool {
        guard let under, fits else { return false }
        let done = under.prepareForDragOperation(self) && under.performDragOperation(self)
        under.concludeDragOperation(self)
        return done
    }
    var draggingDestinationWindow: NSWindow? { list.window }
    var draggingSourceOperationMask: NSDragOperation { [.copy, .move, .generic] }
    var draggedImageLocation: NSPoint { draggingLocation }
    var draggedImage: NSImage? { nil }
    var draggingSource: Any? { list }
    var draggingSequenceNumber: Int { 7 }
    func slideDraggedImage(to screenPoint: NSPoint) {}
    var draggingFormation = NSDraggingFormation.default
    var animatesToDestination = false
    var numberOfValidItemsForDrop = 1
    var springLoadingHighlight: NSSpringLoadingHighlight { .none }
    func resetSpringLoading() {}
    func enumerateDraggingItems(options: NSDraggingItemEnumerationOptions, for view: NSView?, classes: [AnyClass], searchOptions: [NSPasteboard.ReadingOptionKey: Any], using block: (NSDraggingItem, Int, UnsafeMutablePointer<ObjCBool>) -> Void) {}
}
#endif
