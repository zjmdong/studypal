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
}
