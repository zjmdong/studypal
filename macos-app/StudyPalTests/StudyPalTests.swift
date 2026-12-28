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
}
