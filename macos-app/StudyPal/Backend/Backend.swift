import Foundation

/// An error from a command: the backend's own Chinese sentence, and a code for a few of them.
struct BackendError: LocalizedError, Equatable {
    let message: String
    var code: String?
    var errorDescription: String? { message }
    init(_ value: JSON) {
        message = value.string ?? value["message"].string ?? "操作失败，请重试。"
        code = value["code"].string
    }
}

/// The Rust backend inside this process. Replies, events and channel data all pass through the
/// main queue, so they arrive in the order the backend sent them.
@MainActor final class Backend {
    static let shared = Backend()
    enum Packet { case json(JSON), bytes(Data) }

    private var next: UInt64 = 0
    private var replies: [UInt64: CheckedContinuation<JSON, Error>] = [:]
    private var channels: [UInt64: (Packet) -> Void] = [:]
    private var listeners: [Event: [(JSON) -> Void]] = [:]

    func start() {
        let identifier = Bundle.main.bundleIdentifier ?? "com.studypal.mac"
        let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0.0.0"
        studypal_start(identifier, version) { kind, id, bytes, count in
            let data = bytes.map { Data(bytes: $0, count: count) } ?? Data()
            let packet = kind == 4 ? Packet.bytes(data) : .json((try? JSONDecoder().decode(JSON.self, from: data)) ?? .null)
            DispatchQueue.main.async {
                MainActor.assumeIsolated { Backend.shared.receive(kind, id, packet) }
            }
        }
    }

    private func receive(_ kind: UInt32, _ id: UInt64, _ packet: Packet) {
        switch (kind, packet) {
        case (0, .json(let value)): replies.removeValue(forKey: id)?.resume(returning: value)
        case (1, .json(let value)): replies.removeValue(forKey: id)?.resume(throwing: BackendError(value))
        case (2, .json(let value)):
            guard let event = value["event"].string.flatMap(Event.init) else { return }
            for listener in listeners[event] ?? [] { listener(value["payload"]) }
        default: channels[id]?(packet)
        }
    }

    func listen(_ event: Event, _ work: @escaping (JSON) -> Void) { listeners[event, default: []].append(work) }

    /// A one-way stream from a running command. Close it when the command's work is over.
    func openChannel(_ work: @escaping (Packet) -> Void) -> UInt64 {
        next += 1
        channels[next] = work
        return next
    }
    func closeChannel(_ id: UInt64) { channels[id] = nil }

    @discardableResult
    func call(_ command: String, _ arguments: [String: JSONConvertible] = [:]) async throws -> JSON {
        let text = String(decoding: try JSONEncoder().encode(arguments.mapValues(\.json)), as: UTF8.self)
        next += 1
        let id = next
        return try await withCheckedThrowingContinuation { reply in
            replies[id] = reply
            studypal_invoke(id, command, text)
        }
    }
    func fetch<T: Decodable>(_ command: String, _ arguments: [String: JSONConvertible] = [:]) async throws -> T {
        try await call(command, arguments).decoded()
    }
}

/// Everything the backend reports on its own.
enum Event: String {
    case tutor
    case conversationChanged = "conversation-changed"
    case memoryModel = "memory_model"
    case storageState = "storage_state"
    case backgroundUsage = "background_usage"
    case compaction
    case thinkingWarning = "thinking_warning"
    case developerTurn = "developer-turn"
    case updateProgress = "update-progress"
    case restart
}
