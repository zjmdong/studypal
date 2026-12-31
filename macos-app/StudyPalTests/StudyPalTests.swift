import WebKit
import XCTest
@testable import StudyPal

@MainActor final class StudyPalTests: XCTestCase {
    func testTestsNeverOpenTheRealData() {
        XCTAssertNotNil(Store.testFolder)
        XCTAssertNotNil(ProcessInfo.processInfo.environment["STUDYPAL_TEST_DATA_DIR"])
    }

    func testJSONKeepsNumbersAndUnknownFields() throws {
        let text = #"{"big":9007199254740993,"half":0.5,"list":[1,null,true],"new":{"a":"中"}}"#
        let json = try JSONDecoder().decode(JSON.self, from: Data(text.utf8))
        let again = try JSONDecoder().decode(JSON.self, from: JSONEncoder().encode(json))
        XCTAssertEqual(json, again)
        XCTAssertEqual(json["big"], .int(9_007_199_254_740_993))
        XCTAssertEqual(json["new"]["a"].string, "中")
    }

    /// An icon that lacks a size is just empty on screen.
    func testIconsHaveEverySize() throws {
        let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        let names = try String(contentsOf: root.appendingPathComponent("icons/interface.txt"), encoding: .utf8)
            .split(separator: "\n").filter { !$0.hasPrefix("#") }.map { String($0.prefix { $0 != ":" }) }
        XCTAssertGreaterThan(names.count, 60)
        for name in names {
            let icon = try XCTUnwrap(NSImage(named: name), name)
            for scale in [NSImage.SymbolScale.small, .medium, .large] {
                let image = try XCTUnwrap(icon.withSymbolConfiguration(.init(pointSize: 16, weight: .regular, scale: scale)), name)
                let bitmap = try XCTUnwrap(NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: 40, pixelsHigh: 40, bitsPerSample: 8, samplesPerPixel: 4,
                                                            hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0))
                NSGraphicsContext.saveGraphicsState()
                NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
                image.draw(in: NSRect(x: 0, y: 0, width: 40, height: 40))
                NSGraphicsContext.restoreGraphicsState()
                let drawn = (0..<1600).contains { (bitmap.colorAt(x: $0 % 40, y: $0 / 40)?.alphaComponent ?? 0) > 0.5 }
                XCTAssertTrue(drawn, "\(name) \(scale.rawValue)")
            }
        }
    }

    func testChineseTextNamesItsLanguage() async throws {
        let source = "两边**开方**。\n\n- 再看右边。"
        await RichText.shared.prepare([source])
        let text = RichBuilder.text(try XCTUnwrap(RichText.shared.blocks(source)))
        var range = NSRange()
        XCTAssertEqual(text.attribute(.language, at: 0, longestEffectiveRange: &range, in: NSRange(location: 0, length: text.length)) as? String, "zh-Hans")
        XCTAssertEqual(range.length, text.length)
    }

    func testTheBrandFontIsUsedForLatinAndTheSystemForChinese() {
        for weight in [NSFont.Weight.regular, .medium, .semibold, .bold] {
            let line = CTLineCreateWithAttributedString(NSAttributedString(string: "Study 12 中文。", attributes: [.font: NSFont.brand(13, weight)]))
            let fonts = (CTLineGetGlyphRuns(line) as? [CTRun] ?? []).compactMap { (CTRunGetAttributes($0) as? [NSAttributedString.Key: Any])?[.font] as? NSFont }
            XCTAssertEqual(fonts.first?.familyName?.contains("Bricolage"), true)
            XCTAssertEqual(fonts.last?.familyName, "PingFang SC")
        }
    }

    func testDaysInTheSidebar() {
        let now = Date(), day: Int64 = 86_400_000, time = Int64(now.timeIntervalSince1970 * 1000)
        XCTAssertEqual(dayText(time, now: now), "今天")
        XCTAssertEqual(dayText(time - day, now: now), "昨天")
        XCTAssertFalse(dayText(time - 400 * day, now: now).isEmpty)
    }

    func testAnswersBecomeBlocksWithoutEmptyParagraphs() async throws {
        let source = "一 $x^2$\n\n- 甲\n- 乙\n\n```\na\nb\n```\n\n> 引用\n\n| a | b |\n|--|:-:|\n| 1 | 2 |\n\n$$\\frac12$$\n\n### 完"
        await RichText.shared.prepare([source])
        let blocks = try XCTUnwrap(RichText.shared.blocks(source))
        XCTAssertEqual(blocks.map(\.k), ["p", "list", "code", "quote", "table", "math", "h"])
        XCTAssertEqual(blocks[2].t, "a\nb")
        XCTAssertNotNil(RichText.shared.formulas["Ix^2"])
        XCTAssertNotNil(RichText.shared.formulas["D\\frac12"])
    }

    func testCopyingGivesTheFormulaSource() async throws {
        let source = "先看 $x^2=4$。"
        await RichText.shared.prepare([source])
        let view = ReplyTextView.make()
        view.show(RichBuilder.text(try XCTUnwrap(RichText.shared.blocks(source))))
        XCTAssertEqual(view.accessibilityValue(), source)
    }

    func testABubbleIsOnlyAsWideAsItsText() async throws {
        await RichText.shared.prepare(["怎么解？"])
        let view = ReplyTextView.make()
        view.show(RichBuilder.text(try XCTUnwrap(RichText.shared.blocks("怎么解？"))))
        let size = view.measure(600)
        XCTAssertLessThan(size.width, 100)
        XCTAssertLessThan(size.height, 40)
    }

    /// A view with a layer is flipped while its matrix shows no sign of it.
    func testFormulasStandUprightInAFlippedView() async throws {
        await RichText.shared.prepare(["$$\\frac{1}{x+y+z}$$"])
        let formula = try XCTUnwrap(RichText.shared.formulas["D\\frac{1}{x+y+z}"])
        func ink(flipped: Bool) throws -> (low: Int, high: Int) {
            let side = 80
            let context = try XCTUnwrap(CGContext(data: nil, width: side, height: side, bitsPerComponent: 8, bytesPerRow: side * 4,
                                                  space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
            NSGraphicsContext.saveGraphicsState()
            defer { NSGraphicsContext.restoreGraphicsState() }
            NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: flipped)
            formula.draw(in: CGRect(x: 0, y: 0, width: side, height: side), ink: .black, context)
            let bytes = try XCTUnwrap(context.data).assumingMemoryBound(to: UInt8.self)
            func sum(_ rows: Range<Int>) -> Int { rows.reduce(0) { total, y in (0..<side).reduce(total) { $0 + Int(bytes[(y * side + $1) * 4 + 3]) } } }
            return (sum(side / 2..<side), sum(0..<side / 2))
        }
        // The denominator is the longer line: at the bottom, and in a flipped context at the other end.
        let plain = try ink(flipped: false), flipped = try ink(flipped: true)
        XCTAssertGreaterThan(plain.low, plain.high)
        XCTAssertGreaterThan(flipped.high, flipped.low)
    }

    // MARK: Steps

    func testThinkingIsCutByItsSavedLengths() {
        XCTAssertEqual(ChatMessage.cut("先想😀再写", [2, 2, 2]), ["先想", "😀", "再写"])
        XCTAssertEqual(ChatMessage.cut("先想再写", [1, 2]), ["先想再写", "先想再写"])
    }

    func testStepsKeepUnknownFieldsAndSayHowTheyEnded() {
        let thought = Step(["type": "think", "state": "run", "future": 1], live: true)
        thought.fill("想一想")
        thought.end(.stop, ms: 2400)
        XCTAssertEqual(thought.record["future"], 1)
        XCTAssertEqual(thought.size, 3)
        XCTAssertEqual(thought.label(current: false), "思考了 2 秒，已停止")
        let left = Step(["type": "think", "state": "run"])
        XCTAssertEqual(left.state(current: true), .run)
        XCTAssertEqual(left.state(current: false), .stop, "the app closed midway")
        let tool = Step(["type": "tool", "name": "read_pdf", "args": ["pages": "9"], "state": "run"])
        tool.end(.fail, ms: 10, error: ["code": "page_out_of_range", "params": ["total": 2, "page": 9], "message": "不显示"])
        XCTAssertEqual(tool.label(current: false), "读取 PDF 第 9 页")
        XCTAssertEqual(tool.reason, "这份 PDF 只有 2 页，没有第 9 页。")
        XCTAssertEqual(tool.record["error"]["message"], .null)
    }

    // MARK: Usage

    func testATotalHasAPriceOnlyIfEveryPartHasOne() throws {
        func tokens(_ input: Int64, _ amount: Double?, _ currency: String = "CNY") throws -> Tokens {
            var json: JSON = ["input": .int(input), "output": 10]
            if let amount { json["cost"] = ["amount": .number(amount), "currency": .string(currency)] }
            return try XCTUnwrap(Tokens(json))
        }
        let both = try XCTUnwrap(Tokens.sum(tokens(100, 0.02), tokens(200, 0.03)))
        XCTAssertEqual(both.input, 300)
        XCTAssertEqual(both.output, 20)
        XCTAssertEqual(try XCTUnwrap(both.cost).amount, 0.05, accuracy: 1e-9)
        XCTAssertNil(try Tokens.sum(tokens(1, 0.02), tokens(1, nil))?.cost)
        XCTAssertNil(try Tokens.sum(tokens(1, 0.02), tokens(1, 0.02, "USD"))?.cost)
        XCTAssertNil(Tokens(.null))
    }

    func testMoneyAndCounts() {
        XCTAssertEqual(Money(amount: 0.034, currency: "CNY").text(about: true), "约 ¥0.03")
        XCTAssertEqual(Money(amount: 0.0004, currency: "USD").text(), "不到 $0.001")
        XCTAssertEqual(Money(amount: 0, currency: "CNY").text(), "¥0.00")
        XCTAssertEqual(Tokens.count(9999), "9,999")
        XCTAssertEqual(Tokens.count(71_200), "7.1 万")
        XCTAssertEqual(Tokens.count(20_000), "2 万")
    }

    func testContextIsHighOnceItWouldBeSummarized() throws {
        let context = try XCTUnwrap(ContextUse(["used": 180, "limit": 256, "compact_at": 180, "parts": [["key": "history", "tokens": 100]]]))
        XCTAssertTrue(context.high)
        XCTAssertEqual(context.parts["history"], 100)
        XCTAssertEqual(context.share(0.1), "<0.1%")
        XCTAssertNil(ContextUse(["used": 1, "limit": 0]))
    }

    // MARK: Attachments

    private func picture(_ width: Int, _ height: Int) throws -> Data {
        let context = try XCTUnwrap(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
                                              space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        return try XCTUnwrap(NSBitmapImageRep(cgImage: XCTUnwrap(context.makeImage())).representation(using: .png, properties: [:]))
    }
    private func shown(_ url: String?) throws -> NSBitmapImageRep {
        let encoded = try XCTUnwrap(url?.split(separator: ",").last)
        return try XCTUnwrap(NSBitmapImageRep(data: XCTUnwrap(Data(base64Encoded: String(encoded)))))
    }

    func testSmallPicturesStayAndLargeOnesShrinkOntoWhite() throws {
        let small = try picture(40, 30)
        XCTAssertEqual(Draft.dataURL(small), "data:image/png;base64," + small.base64EncodedString())
        let url = Draft.dataURL(try picture(3000, 1500))
        XCTAssertEqual(url?.hasPrefix("data:image/jpeg;base64,"), true)
        let large = try shown(url)
        XCTAssertEqual(large.pixelsWide, 2000)
        XCTAssertEqual(large.pixelsHigh, 1000)
        XCTAssertGreaterThan(try XCTUnwrap(large.colorAt(x: 5, y: 5)?.usingColorSpace(.sRGB)).redComponent, 0.98, "clear becomes white, not black")
        XCTAssertNil(Draft.dataURL(Data("no picture".utf8)))
    }

    func testTextFilesAreCheckedBeforeTheyAreSent() async throws {
        func prepare(_ data: Data, _ name: String) async throws -> FileData { try await Draft.prepare(.init(data, name: name), chat: "test") }
        let file = try await prepare(Data("\u{FEFF}第一行".utf8), "a.TXT")
        XCTAssertEqual(file.text, "第一行")
        for (data, name) in [(Data(" \n".utf8), "blank.txt"), (Data(String(repeating: "长", count: 40_001).utf8), "long.md"),
                             (Data([0xFF, 0xFE]), "broken.csv"), (Data("x".utf8), "app.exe"), (Data(count: 10 << 20 + 1), "big.txt")] {
            do {
                _ = try await prepare(data, name)
                XCTFail("\(name) was accepted")
            } catch { XCTAssertTrue(error is Draft.Problem, name) }
        }
    }

    func testAMessageTakesSixFiles() async {
        let library = Library(), draft = Draft(library, DiskSpace(library))
        let six = (0..<6).map { Draft.Source(Data("第 \($0) 份".utf8), name: "\($0).txt") }
        let added = await draft.add(six), more = await draft.add([six[0]])
        XCTAssertTrue(added)
        XCTAssertFalse(more)
        XCTAssertEqual(draft.files.count, 6)
        XCTAssertEqual(library.toast?.text, "每条消息最多 6 个附件")
        XCTAssertTrue(draft.acceptsFiles)
        draft.clear()
        XCTAssertTrue(draft.isEmpty)
    }

    // MARK: Settings

    func testTheChatProviderFollowsFromTheAddress() {
        XCTAssertEqual(Providers.chatProvider(Preferences.official + "/chat/completions"), "deepseek")
        XCTAssertEqual(Providers.chatProvider("https://opencode.ai/inference/go"), "opencode")
        XCTAssertEqual(Providers.chatProvider("https://opencode.ai/zen/go/v1"), "opencode")
        XCTAssertEqual(Providers.chatProvider("http://opencode.ai/inference/go"), "compatible")
        XCTAssertEqual(Providers.chatProvider("https://opencode.ai/inference/gone"), "compatible")
        XCTAssertEqual(Providers.chatProvider("https://example.com/inference/go"), "compatible")
    }

    func testAddressesAreCheckedBeforeSaving() {
        func problem(_ url: String, _ model: String = "m", required: Bool = true) -> String? {
            SettingsDraft.problem(ServiceEndpoint(url: url, model: model, provider: "compatible"), typedKey: false, required: required)
        }
        for fine in ["https://example.com/v1", "http://127.0.0.1:8000/v1", "http://localhost:1", " https://example.com "] { XCTAssertNil(problem(fine), fine) }
        for bad in ["http://example.com", "https://a:b@example.com", "https://example.com?key=1", "https://example.com#x", "ftp://localhost", "example.com", ""] {
            XCTAssertNotNil(problem(bad), bad)
        }
        XCTAssertNotNil(problem("https://example.com", ""))
        XCTAssertNil(problem("", "", required: false))
    }

    /// The web interface's own code reads the same old settings, and both must agree.
    func testOldSettingsAreReadAsTheWebInterfaceReadThem() async throws {
        let web = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("../../frontend")
        let source = try ["wake-training.js", "settings.js"].map { try String(contentsOf: web.appendingPathComponent($0), encoding: .utf8) }.joined(separator: "\n")
        let answer = try await Backend.shared.tutorProfiles()
        let builtin: [TutorProfile] = try answer["profiles"].decoded(), legacy: [String] = try answer["legacy"].decoded()
        let old = try XCTUnwrap(legacy.first)
        // The old standard prompt, with an addition.
        let extended = try JSONEncoder().encode(old + "\r\n再慢一点。")
        // The stored text of "prefs".
        let cases: [String?] = [
            nil, "null", "{}",
            #"""
            {"zh": "小明", "customWake": "Hello Friend", "language": "en", "theme": "dark", "motion": "reduce", "camera": "HD Webcam", "viewMode": "whole",
             "viewTurn": "270", "imageStyle": "mono", "autoExposure": false, "microphone": "USB", "nickname": "同学", "preferences": "先举例", "voice": "tide",
             "emotion": "轻快", "rate": 1.3, "volume": 35, "speak": true, "followUp": true, "updateAutomatic": false, "updateSource": "github",
             "tutorProfiles": 2, "configName": "我的", "configs": [{"name": "我的", "prompt": "只提问"}],
             "resolutions": {"HD Webcam": "3840x2160", "坏": "4k", "数": 3},
             "wakeProfiles": [{"phrase": "Hello Friend", "microphone": "USB", "level": 2}, {"phrase": "x", "microphone": "USB", "level": 3}, {"phrase": "y", "level": 1}, "z"],
             "apis": {"chat": {"url": "https://opencode.ai/inference/go", "model": "m"}, "asr": {"url": "https://example.com/v1", "model": "a", "provider": "zhipu"},
                      "tts": {"url": "https://example.com/v1", "model": "b", "provider": "unknown"}}}
            """#,
            // Values of the wrong type, and out of range.
            #"{"zh": 3, "theme": null, "rate": 9, "volume": -4, "speak": "yes", "language": "fr", "resolutions": "x", "wakeProfiles": 1, "configs": "x", "nickname": ""}"#,
            // Before profiles.
            #"{"persona": "同桌学伴", "tone": "简洁直接", "systemPrompt": "多用图。"}"#,
            #"{"persona": "自己的", "profiles": {"persona": {"自己的": "像朋友", "严谨教练": "改过"}, "tone": {"轻松活泼": "改过"}}}"#,
            #"{"configs": [{"name": "小派老师", "prompt": "# + String(decoding: extended, as: UTF8.self)
                + #"}, {"name": "我的", "prompt": "只提问"}, {"name": " ", "prompt": "x"}, {"name": "空", "prompt": " "}], "configName": "没有了"}"#,
            #"{"apis": {"chat": {"url": "https://api.deepseek.com/v1"}, "asr": {"url": "https://api.deepseek.com/"}, "tts": {"url": "http://127.0.0.1:8000/v1", "model": "t"}}}"#,
        ]
        let view = WKWebView()
        for (i, stored) in cases.enumerated() {
            let items = stored.map { ["studypal.desktop.prefs": $0] } ?? [:]
            let script = """
            const page = {__TAURI__: {core: {}, event: {}}, builtinTutors: builtin, legacyTutorPrompts: legacy, defaultTutorPrompt: builtin[0].prompt};
            const storage = {getItem: (key) => items[key] ?? null};
            return JSON.stringify(new Function("window", "localStorage", "setTimeout", source + "; return readPrefs();")(page, storage, () => {}));
            """
            let text = try await view.callAsyncJavaScript(script, arguments: ["builtin": builtin.map { ["name": $0.name, "prompt": $0.prompt] }, "legacy": legacy, "items": items, "source": source],
                                                          contentWorld: .page) as? String
            let expected = try JSONDecoder().decode(JSON.self, from: Data(XCTUnwrap(text).utf8))
            let carried = try OldWeb.values(items)["prefs"].map { try JSONDecoder().decode(JSON.self, from: Data($0.utf8)) } ?? .null
            let read = Preferences(stored: carried, builtin: builtin, legacyPrompts: legacy)
            let actual = try JSONDecoder().decode(JSON.self, from: JSONEncoder().encode(read))
            let keys = Set((expected.object ?? [:]).keys).union((actual.object ?? [:]).keys)
            for key in keys.sorted() { XCTAssertEqual(actual[key], expected[key], "case \(i), \(key)") }
        }
    }

    func testOldStorageIsReadOnceAndLeftAlone() async throws {
        let storage = WKWebsiteDataStore.nonPersistent(), old = try await OldWeb(storage)
        _ = try await old.run("""
        localStorage.setItem("zh", "小明");
        localStorage.setItem("studypal.desktop.prefs", JSON.stringify({nickname: "同学", rate: 1.2}));
        localStorage.setItem("studypal.desktop.foldedProjects", '["p1"]');
        localStorage.setItem("studypal.desktop.broken", "{");
        localStorage.setItem("studypal.desktop.history", JSON.stringify([{id: "old-1", title: "旧对话", updated: 1700000000000, messages: [
          {role: "user", text: "怎么解？", attachments: [{id: "f1", name: "笔记.txt"}, {id: "gone", name: "x"}]}, {role: "assistant", text: "先看条件。", timing: {}}]}]));
        const db = await new Promise((done, fail) => {
          const open = indexedDB.open("studypal.files", 1);
          open.onupgradeneeded = () => open.result.createObjectStore("files", {keyPath: "id"}).createIndex("chat", "chat");
          open.onsuccess = () => done(open.result);
          open.onerror = () => fail(open.error);
        });
        await new Promise((done, fail) => {
          const change = db.transaction("files", "readwrite");
          change.objectStore("files").put({id: "f1", chat: "old-1", name: "笔记.txt", text: "第一行", images: []});
          change.oncomplete = done;
          change.onerror = () => fail(change.error);
        });
        db.close();
        """)
        let names = ["prefs", "foldedProjects", "broken", "upgrade.settings", "upgrade.history"], defaults = Store.defaults
        let before = names.map { defaults.object(forKey: $0) }
        names.forEach { defaults.removeObject(forKey: $0) }
        defer { for (name, value) in zip(names, before) { defaults.set(value, forKey: name) } }

        let first = try await Upgrade.settings(from: storage)
        let (web, items) = try XCTUnwrap(first)
        XCTAssertEqual(Store.json("prefs")["nickname"], "同学")
        XCTAssertEqual(Store.json("prefs")["zh"], "小明")
        XCTAssertEqual(Store.value("foldedProjects", [String]()), ["p1"])
        XCTAssertNil(defaults.object(forKey: "broken"))
        try await Upgrade.history(web, items)
        let rows = try await Backend.shared.conversation("old-1")
        XCTAssertEqual(rows.map { $0.message["text"].string }, ["怎么解？", "先看条件。"], "also with one of its files gone")
        let file = try await Backend.shared.attachment(chat: "old-1", id: "f1", thumbnail: false)
        XCTAssertEqual(file?.text, "第一行")
        let again = try await Upgrade.settings(from: storage)
        XCTAssertNil(again, "done once")
        let left = try await old.items()
        XCTAssertEqual(left, items, "the old data stays")
        try await Backend.shared.deleteConversation("old-1")
    }

    func testStorageWithoutAnEarlierVersion() async throws {
        let web = try await OldWeb(.nonPersistent()), items = try await web.items()
        XCTAssertTrue(items.isEmpty)
        try await web.importHistory(items)
    }

    func testDiagnosticsNameNothingPrivate() {
        let prefs = Preferences(stored: ["nickname": "王同学", "preferences": "秘密偏好", "customWake": "小星星", "configs": [["name": "私人老师", "prompt": "秘密提示"]],
                                         "apis": ["chat": ["url": "https://private.example.com/v1", "model": "m"]]], builtin: [], legacyPrompts: [])
        let text = prefs.diagnostics
        for secret in ["王同学", "秘密", "小星星", "私人", "private.example.com"] { XCTAssertFalse(text.contains(secret), secret) }
        XCTAssertTrue(text.contains("custom wake word true"))
        XCTAssertTrue(text.contains("chat: compatible, model m"))
    }

    func testOnlyTrainingForWordsInUseCounts() {
        var prefs = Preferences(stored: ["wakeProfiles": [["phrase": "小派", "microphone": "A", "level": 1], ["phrase": "小派", "microphone": "B", "level": 0], ["phrase": "hello friend", "microphone": "A", "level": 1]]],
                                builtin: [], legacyPrompts: [])
        XCTAssertEqual(prefs.trainedWords, ["小派"])
        prefs.customWake = "Hello Friend"
        XCTAssertEqual(prefs.wakeWords, ["hello friend"])
        XCTAssertEqual(prefs.trainedWords, ["hello friend"])
    }

    // MARK: Speech

    func testStoppingSpeechLeavesNothingBehind() {
        let player = SpeechPlayer()
        var ended = 0
        player.finished { ended += 1 }
        XCTAssertEqual(ended, 1, "nothing to wait for")
        XCTAssertEqual(player.play("", emotion: "自然", rate: 1, volume: 80), 0)
        player.stop(notify: true)
        XCTAssertFalse(player.active)
        XCTAssertEqual(ended, 1)
    }

    // MARK: Slider

    func testKnobGlidesFromLevelToLevel() {
        let knob = LevelSlider.Knob()
        knob.maxValue = 3
        knob.target = knob
        knob.action = #selector(LevelSlider.Knob.pointed)
        var told: [Int] = []
        knob.changed = { level, _ in told.append(level) }
        func point(_ at: Double) {
            knob.doubleValue = at
            knob.pointed()
        }
        point(0.5)
        XCTAssertEqual(knob.doubleValue, 0, "it stays on its level until the pointer is past the middle")
        point(1.2)
        XCTAssertEqual(told, [1])
        XCTAssertLessThan(knob.doubleValue, 0.1, "it does not jump")
        var way: [Double] = []
        for _ in 0..<60 {
            RunLoop.main.run(until: Date().addingTimeInterval(0.01))
            way.append(knob.doubleValue)
        }
        XCTAssertGreaterThan(way.filter { $0 > 0.1 && $0 < 0.9 }.count, 2, "it can be seen on its way")
        XCTAssertLessThan(way.max()!, 1.1)
        XCTAssertEqual(way.last!, 1, "it rests exactly on the level")
    }
}
