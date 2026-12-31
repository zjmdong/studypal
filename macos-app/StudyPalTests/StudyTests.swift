import XCTest
@testable import StudyPal

/// Plays recorded events of the v0.2.0 backend into a live session that has no devices.
@MainActor final class StudyTests: XCTestCase {
    private var app: AppModel { .shared }
    private var study: Study { app.tutor.study }
    private var messages: [ChatMessage] { app.library.current.messages }

    override func setUp() async throws {
        for _ in 0..<200 where !app.library.loaded { try await Task.sleep(nanoseconds: 50_000_000) }
        app.library.newChat()
        study.pretend(7)
    }
    override func tearDown() async throws {
        study.pretend(0)
        app.tutor.stop()
        app.library.newChat()
    }
    private func send(_ turn: Int, _ kind: String, _ data: JSON = [:], session: Int = 7) {
        study.receive(["session": .number(Double(session)), "turn": .number(Double(turn)), "kind": .string(kind), "data": data])
    }

    func testRecordedSessions() throws {
        let url = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("../../tests/fixtures/live-events-0.2.0.json")
        let cases = try XCTUnwrap(JSONDecoder().decode(JSON.self, from: Data(contentsOf: url)).object)
        XCTAssertEqual(cases.count, 7)
        for (name, recorded) in cases {
            app.library.newChat()
            study.pretend(7)
            for (i, turn) in (recorded["turns"].array ?? []).enumerated() {
                let before = messages.count
                send(i + 1, "listening", ["wake": name == "typed" ? "text" : "follow"])
                var question: String?, answer = ""
                for event in turn["events"].array ?? [] {
                    let kind = event.array?[0].string ?? "", data = event.array?[1] ?? .null
                    if kind == "transcript" { question = data["text"].string }
                    if kind == "answer" { answer += data["text"].string ?? "" }
                    if kind != "audio" { send(i + 1, kind, data) }
                }
                let end = turn["end"].string ?? ""
                if end != "complete", end != "empty", end != "cancelled" { send(i + 1, "error", ["message": .string(end)]) }
                let new = messages.dropFirst(before)
                XCTAssertEqual(new.first { $0.body["role"].string == "user" }?.text, question, name)
                if !answer.isEmpty { XCTAssertEqual(new.last { $0.body["role"].string == "assistant" }?.text, answer, name) }
                if end != "cancelled" { XCTAssertFalse(app.tutor.pending, name) }
                if end == "empty" { XCTAssertEqual(app.tutor.status, "没有听清问题，可以再叫我。", name) }
            }
        }
    }
    func testOldTurnsAndSessionsAreIgnored() {
        send(1, "listening", ["wake": "follow"])
        send(1, "transcript", ["text": "第一问", "anchor": "a1"])
        XCTAssertEqual(messages.first?.id, "a1")
        send(2, "listening", ["wake": "follow"])
        send(1, "answer", ["text": "迟到的回答"])
        send(2, "transcript", ["text": "别的会话"], session: 6)
        XCTAssertEqual(messages.count, 1)
        send(2, "transcript", ["text": "第二问"])
        app.tutor.stop()
        send(2, "answer", ["text": "停止以后"])
        XCTAssertEqual(messages.map(\.text), ["第一问", "第二问"])
        send(1, "listening", ["wake": "follow"])
        XCTAssertFalse(study.listening, "an older turn does not come back")
    }
    func testDeviceProblemsAreShownWithoutEndingTheSession() {
        send(0, "camera", ["name": "书桌"])
        XCTAssertEqual(study.camera, .on("书桌"))
        send(0, "camera_stats", ["width": 1920, "height": 1080, "fps": .number(29.7)])
        XCTAssertEqual(study.cameraMode, "1920 × 1080 · 30 fps")
        send(0, "camera_error", ["message": "摄像头已断开"])
        XCTAssertEqual(study.camera, .failed("摄像头已断开"))
        XCTAssertEqual(study.cameraMode, "")
        send(0, "ready", ["name": "麦克风"])
        send(3, "listening", ["wake": "follow"])
        send(4, "mic_error", ["message": "麦克风已断开"])
        XCTAssertEqual(study.microphone, .failed("麦克风已断开"))
        XCTAssertFalse(study.listening)
        XCTAssertTrue(study.live)
        send(0, "camera", ["name": "另一个"])
        XCTAssertTrue(study.camera.isOn, "comes back when it is plugged in again")
    }
    func testAPhotoBelongsToItsQuestion() {
        send(1, "listening", ["wake": "follow"])
        send(1, "scene", ["page": "AAAA", "roi": "", "endpoint_ms": 640])
        send(1, "transcript", ["text": "这一步", "anchor": "x"])
        send(1, "answer", ["text": "因为"])
        XCTAssertEqual(messages[0].body["attachments"].array?.map { $0["name"].string }, ["本轮纸面.jpg"])
        XCTAssertEqual(messages[1].body["timing"]["end"], 640)
        send(2, "listening", ["wake": "follow"])
        send(2, "transcript", ["text": "下一问"])
        XCTAssertEqual(messages.last?.body["attachments"].array?.count, 0)
    }
    func testNothingArrivesOnceTheSessionIsOver() {
        study.end()
        XCTAssertTrue(messages.last?.text.hasPrefix("实时学习已结束 · 00:0") == true)
        let count = messages.count
        send(1, "listening", ["wake": "zh"])
        send(1, "transcript", ["text": "晚了"])
        XCTAssertEqual(messages.count, count)
        XCTAssertFalse(study.live)
    }
}
