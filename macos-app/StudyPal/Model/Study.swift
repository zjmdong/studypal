import AppKit
import ImageIO

/// A live session: the camera and microphone, what they hear and see, and the turns they start.
@MainActor final class Study: ObservableObject {
    enum Device: String { case camera, microphone }
    enum Slot: Equatable {
        case off, opening, closing, on(String), failed(String)
        var isOn: Bool { if case .on = self { return true } else { return false } }
        var isWaiting: Bool { self == .opening || self == .closing }
        var error: String? { if case .failed(let text) = self { return text } else { return nil } }
    }
    @Published private(set) var live = false
    @Published private(set) var camera = Slot.off
    @Published private(set) var microphone = Slot.off
    /// The printed exercise is shown instead of the camera.
    @Published private(set) var example = false
    @Published private(set) var cameraMode = ""
    @Published private(set) var readAloud = Store.value("liveReadAloud", true)
    @Published private(set) var gestureWake = Store.value("gestureWake", true)
    private(set) var started = Date()
    let preview = Preview()
    let meter = Meter()
    /// After a session began or ended, once the devices are free.
    var onChange: () -> Void = {}

    /// 0 while no session runs. Events and answers for an older one are dropped.
    private var session = 0, serial = 0, turn = 0
    private var mutedTurn = -1, stoppedTurn = -1
    private var saveCamera = true
    private var sceneFiles: [FileData] = [], typedFiles: [FileData] = []
    private var typedQueue: [(id: UUID, files: [FileData])] = []
    private var frames: UInt64?
    /// The settings a running session still works with, and whether a key is new.
    private var held: (from: Preferences, newKeys: Bool)?
    private var hidden = false, resizing: Task<Void, Never>?
    private var follow: Task<Void, Never>?
    private let work = WorkQueue()
    private let library: Library, settings: AppSettings
    private unowned let tutor: Tutor
    private var backend: Backend { .shared }

    init(_ tutor: Tutor, _ library: Library, _ settings: AppSettings) {
        self.tutor = tutor
        self.library = library
        self.settings = settings
        backend.listen(.tutor) { [unowned self] in receive($0) }
        // A hidden window needs no picture. Looking at the page goes on.
        NotificationCenter.default.addObserver(forName: NSWindow.didChangeOcclusionStateNotification, object: nil, queue: .main) { [weak self] note in
            MainActor.assumeIsolated {
                guard let self, self.live, let window = note.object as? NSWindow, window === NSApp.windows.first(where: { $0.canBecomeMain && $0.sheetParent == nil }) else { return }
                self.hidden = !window.occlusionState.contains(.visible)
                self.sendPreview()
            }
        }
        preview.onSide = { [unowned self] in
            resizing?.cancel()
            resizing = Task {
                try? await Task.sleep(nanoseconds: 150_000_000)
                if !Task.isCancelled { sendPreview() }
            }
        }
    }

    // MARK: The session

    func begin() {
        guard !live else { return }
        if let model = tutor.models.model, !model.image {
            library.say("这个模型看不了图，请先换一个再开始学习。")
            tutor.models.panelOpen = true
            return
        }
        saveCamera = true
        live = true
        library.live = true
        started = Date()
        if library.current.title == "新对话" { library.current.title = "纸上学习" }
        library.save()
        onChange()
        restart()
    }
    func end(record: Bool = true) {
        guard live else { return }
        live = false
        library.live = false
        session = 0
        follow?.cancel()
        tutor.cancel()
        forget()
        camera = .off
        microphone = .off
        closeFrames()
        work.add { try await self.backend.stopSession() }.report(to: library) { self.onChange() }
        if record {
            library.current.messages.append(ChatMessage(body: ["role": "event", "text": .string("实时学习已结束 · " + elapsed())]))
            library.save()
        }
        tutor.status = ""
    }
    func elapsed(at now: Date = Date()) -> String {
        let seconds = max(0, Int(now.timeIntervalSince(started)))
        return String(format: "%02d:%02d", seconds / 60, seconds % 60)
    }
    /// The stop of the last session has reached the backend.
    func idle() async { await work.idle() }

    private func restart(cameraOff: Bool = false, micOff: Bool = false) {
        follow?.cancel()
        tutor.cancel()
        forget()
        held = nil
        serial += 1
        let tag = serial, prefs = settings.preferences
        session = tag
        turn = 0
        mutedTurn = -1
        stoppedTurn = -1
        camera = cameraOff ? .off : .opening
        microphone = micOff ? .off : .opening
        closeFrames()
        // Pictures arrive as JPEG bytes.
        let frames = backend.openChannel { [weak self] packet in
            guard let self, self.session == tag, self.camera.isOn, case .bytes(let data) = packet else { return }
            self.preview.show(data)
        }
        self.frames = frames
        var config = Self.cameraOptions(prefs).object ?? [:]
        config.merge([
            "options": prefs.options(), "conversation_id": .string(library.current.id), "microphone": .string(prefs.microphone),
            "camera_off": .bool(cameraOff), "mic_off": .bool(micOff), "tts_off": .bool(!readAloud), "gesture_wake": .bool(gestureWake),
            "custom_wake": .string(prefs.customWake), "wake_profiles": .array(prefs.wakeProfiles),
        ]) { _, new in new }
        tutor.status = "正在连接学习设备…"
        work.add { [self] in
            guard session == tag else { return }
            await tutor.models.settle()
            await library.work.idle()
            guard session == tag else { return }
            do {
                let answer = try await backend.startSession(tag, zh: prefs.zh, en: prefs.en, config: .object(config), frames: frames)
                guard session == tag else { return }
                // Full before it starts: the photos are still looked at, but not kept.
                let kept = saveCamera
                saveCamera = answer["save_camera"].bool != false
                if kept, !saveCamera { library.say("空间满了，这次学习的画面不会保存。") }
            } catch {
                guard session == tag else { return }
                end(record: false)
                tutor.status = error.localizedDescription
            }
        }
    }
    /// Lets go of the devices while a wake word is trained. The returned work brings them back.
    func pause() async throws -> () -> Void {
        guard live else { return {} }
        let cameraOff = camera == .off, micOff = microphone == .off
        serial += 1
        let paused = serial
        session = paused
        follow?.cancel()
        tutor.cancel()
        forget()
        camera = cameraOff ? .off : .opening
        microphone = micOff ? .off : .opening
        let resume = { [self] in if live, session == paused { restart(cameraOff: cameraOff, micOff: micOff) } }
        do { try await work.add { try await self.backend.stopSession() }.value } catch {
            resume()
            throw error
        }
        return resume
    }
    /// Files and pictures of the turn that is over.
    private func forget() {
        sceneFiles = []
        typedFiles = []
        typedQueue = []
        example = false
        cameraMode = ""
        preview.show(nil)
        meter.level = 0
    }
    private func closeFrames() {
        if let frames { backend.closeChannel(frames) }
        frames = nil
    }

    // MARK: Devices and switches

    #if DEBUG
    /// A session without a capture process, for tests. 0 ends it.
    func pretend(_ session: Int) {
        forget()
        self.session = session
        live = session != 0
        library.live = live
        turn = 0
        mutedTurn = -1
        stoppedTurn = -1
        started = Date()
    }
    #endif

    /// Everything that needs the camera to open again when it changes.
    static func cameraOptions(_ p: Preferences) -> JSON {
        ["camera": .string(p.camera), "resolution": .string(p.resolutions[p.camera] ?? ""),
         // Degrees to turn the whole picture, or empty to look for the page in it.
         "whole_view": .string(p.viewMode == "whole" ? p.viewTurn : ""),
         "image_style": .string(p.imageStyle), "auto_exposure": p.autoExposure ? "on" : "off"]
    }
    private static func cameraValue(_ p: Preferences) -> String {
        let options = cameraOptions(p)
        return ["camera", "resolution", "whole_view", "image_style", "auto_exposure"].map { options[$0].string ?? "" }.joined(separator: "\n")
    }
    func set(_ device: Device, _ on: Bool) {
        guard live else { return }
        let tag = session, prefs = settings.preferences
        if device == .camera {
            camera = on ? .opening : .closing
            example = false
            cameraMode = ""
            preview.show(nil)
        } else { microphone = on ? .opening : .closing }
        let action = (device == .camera ? "camera" : "mic") + (on ? "_on" : "_off")
        Task {
            do { try await control(action, device == .camera ? Self.cameraValue(prefs) : prefs.microphone) } catch {
                guard session == tag else { return }
                if device == .camera { camera = .failed(error.localizedDescription) } else { microphone = .failed(error.localizedDescription) }
            }
        }
    }
    func toggleReadAloud() {
        guard live else { return }
        readAloud.toggle()
        Store.set("liveReadAloud", readAloud)
        if !readAloud {
            mutedTurn = turn
            tutor.player.stop(notify: true)
            if tutor.status == "小派正在讲解" { tutor.status = "" }
        }
        queued(readAloud ? "tts_on" : "tts_off")
    }
    func toggleGesture() {
        guard live else { return }
        gestureWake.toggle()
        Store.set("gestureWake", gestureWake)
        queued(gestureWake ? "gesture_on" : "gesture_off")
    }
    func showExample() { send("example", reports: true) }
    func listen() { send("ask", reports: true) }
    var listening: Bool { live && tutor.status == "聆听中" }
    /// Turns what was said so far into text. The reply follows as usual.
    func finishListening() {
        guard listening else { return }
        tutor.status = "正在转写"
        send("finish", reports: true)
    }
    /// StudyPal's own voice must not wake it.
    func speaking(_ on: Bool) { if live { send(on ? "speaking" : "quiet") } }

    /// New settings, saved while a session runs. Only what changed starts again. What needs the
    /// whole session to start again waits until the settings are closed.
    func settingsChanged(from old: Preferences, newKeys: Bool, open: Bool) {
        guard live else { return }
        let new = settings.preferences, cameraOff = camera == .off, micOff = microphone == .off
        func service(_ p: Preferences) -> JSON {
            var options = p.options()
            options["language"] = .null
            return options
        }
        if newKeys || service(old) != service(new) || (old.zh, old.en, old.customWake) != (new.zh, new.en, new.customWake) || old.wakeProfiles != new.wakeProfiles {
            guard open else { return restart(cameraOff: cameraOff, micOff: micOff) }
            held = (held?.from ?? old, held?.newKeys == true || newKeys)
        }
        if !cameraOff, Self.cameraValue(old) != Self.cameraValue(new) { set(.camera, true) }
        if !micOff, old.microphone != new.microphone { set(.microphone, true) }
    }

    func settingsClosed() {
        guard let last = held else { return }
        held = nil
        settingsChanged(from: last.from, newKeys: last.newKeys, open: false)
    }

    private func control(_ action: String, _ value: String = "", _ attachments: [JSON] = []) async throws {
        try await backend.control(session, turn: turn, action, value, attachments)
    }
    /// The capture process makes the pictures as large as they are shown.
    private func sendPreview() {
        if hidden { send("preview_off") } else { send("preview_on", preview.side > 0 ? String(preview.side) : "") }
    }
    private func send(_ action: String, _ value: String = "", reports: Bool = false) {
        guard session != 0 else { return }
        let tag = session
        Task {
            do { try await control(action, value) } catch { if reports, session == tag { tutor.status = error.localizedDescription } }
        }
    }
    /// After the session has really started, so that a switch flipped before that is not lost.
    private func queued(_ action: String) {
        let tag = session
        work.add { [self] in
            guard session == tag else { return }
            do { try await control(action) } catch { if session == tag { tutor.status = error.localizedDescription } }
        }
    }

    // MARK: Questions

    /// A typed question goes to the capture process, which adds what the camera sees.
    func ask(_ question: String, _ files: [FileData]) {
        let tag = session, id = UUID(), typed = tutor.draft.trimmed
        tutor.pending = true
        typedQueue.append((id, files))
        Task {
            await library.work.idle()
            guard session == tag else { return }
            do {
                try await control("text", question, files.map(Tutor.attachment))
                if session == tag, tutor.draft.trimmed == typed { tutor.draft.clear() }
            } catch {
                guard session == tag else { return }
                typedQueue.removeAll { $0.id == id }
                tutor.fail(error.localizedDescription)
            }
        }
    }
    func stopAnswer() {
        stoppedTurn = turn
        mutedTurn = turn
        send("stop", reports: true)
    }
    /// False while the answer is not to be heard.
    var isHeard: Bool { !live || readAloud && mutedTurn != turn }

    /// The answer was heard to its end. Listens for a follow-up if the person wants that.
    func answered() {
        let tag = session, turn = turn
        guard microphone.isOn, settings.preferences.followUp else {
            tutor.status = "可以继续输入问题"
            return
        }
        func current() -> Bool { !Task.isCancelled && session == tag && self.turn == turn }
        follow = Task {
            try? await Task.sleep(nanoseconds: 350_000_000)
            guard current(), (try? await control("follow")) != nil, current() else { return }
            tutor.status = "可以直接追问，或继续做题。"
            try? await Task.sleep(nanoseconds: 7_000_000_000)
            if current() { tutor.status = "" }
        }
    }
    private func newTurn(_ number: Int) {
        turn = number
        follow?.cancel()
        tutor.cancel()
        sceneFiles = []
    }

    // MARK: Events

    func receive(_ event: JSON) {
        guard live, event["session"].double == Double(session) else { return }
        let kind = event["kind"].string ?? "", data = event["data"], number = Int(event["turn"].double ?? 0)
        let message = data["message"].string ?? ""
        switch kind {
        case "fatal":
            end(record: false)
            tutor.status = message
        case "camera":
            camera = .on(data["name"].string ?? "")
            example = false
            sendPreview()
        case "ready":
            microphone = .on(data["name"].string ?? "")
            tutor.status = ""
        case "camera_stats":
            if camera.isOn, let width = data["width"].double, let height = data["height"].double {
                cameraMode = "\(Int(width)) × \(Int(height)) · \(Int((data["fps"].double ?? 0).rounded())) fps"
            }
        case "meter": meter.hear(data["level"].double ?? 0, listening)
        case "camera_error", "camera_off", "example":
            camera = message.isEmpty ? .off : .failed(message)
            example = kind == "example"
            cameraMode = ""
            preview.show(nil)
        case "mic_error", "mic_off":
            microphone = message.isEmpty ? .off : .failed(message)
            meter.level = 0
            if number > turn { newTurn(number) }
            tutor.status = message.isEmpty ? "麦克风已关闭" : message
        case "listening":
            guard number >= turn else { return }
            newTurn(number)
            let wake = data["wake"].string ?? ""
            typedFiles = wake == "text" && !typedQueue.isEmpty ? typedQueue.removeFirst().files : []
            if ["zh", "en", "custom", "gesture"].contains(wake) { tutor.player.chime(settings.preferences.volume) }
            meter.clear()
            tutor.status = wake == "text" ? "正在看题" : "聆听中"
        case "stopped": turn = max(turn, number)
        default:
            guard number == turn, number != stoppedTurn else { return }
            answer(kind, data, message)
        }
    }
    private func answer(_ kind: String, _ data: JSON, _ message: String) {
        switch kind {
        case "scene":
            sceneFiles = !saveCamera ? [] : [("page", "本轮纸面.jpg"), ("roi", "指尖局部.jpg")].compactMap { key, name in
                data[key].string.flatMap { $0.isEmpty ? nil : FileData(id: makeID(), name: tr(name), images: [$0], camera: true) }
            }
            tutor.clock(after: data["endpoint_ms"].double ?? 0)
        case "transcript":
            if let text = data["text"].string, !text.isEmpty { tutor.addQuestion(text, sceneFiles + typedFiles, anchor: data["anchor"].string) }
            sceneFiles = []
            typedFiles = []
        case "empty": tutor.fail("没有听清问题，可以再叫我。")
        case "error": tutor.fail(message)
        default: tutor.receive(kind, data)
        }
    }

    // MARK: What changes many times a second

    /// The newest picture of the page. Pictures that arrive while one is decoded replace each other.
    @MainActor final class Preview: ObservableObject {
        @Published private(set) var visible = false
        private(set) var picture: CGImage?
        var onPicture: (CGImage?) -> Void = { _ in }
        /// The long side of the place it is shown at, in pixels of the screen.
        var side = 0 { didSet { if side != oldValue { onSide() } } }
        var onSide: () -> Void = {}
        private var next: Data?, busy = false, generation = 0
        private static let queue = DispatchQueue(label: "preview", qos: .userInitiated)

        func show(_ data: Data?) {
            next = data
            guard data != nil else {
                generation += 1
                set(nil)
                return
            }
            if !busy { decode() }
        }
        private func decode() {
            guard let data = next else { return }
            next = nil
            busy = true
            let generation = generation
            Self.queue.async {
                let source = CGImageSourceCreateWithData(data as CFData, nil)
                let picture = source.flatMap { CGImageSourceCreateImageAtIndex($0, 0, [kCGImageSourceShouldCacheImmediately: true] as CFDictionary) }
                DispatchQueue.main.async {
                    self.busy = false
                    // A damaged picture is skipped; the next one follows at once.
                    if generation == self.generation, let picture { self.set(picture) }
                    self.decode()
                }
            }
        }
        private func set(_ picture: CGImage?) {
            self.picture = picture
            onPicture(picture)
            if visible != (picture != nil) { visible = picture != nil }
        }
    }
    @MainActor final class Meter: ObservableObject {
        static let bars = 35
        @Published var level = 0.0
        @Published private(set) var history = [Double](repeating: 0, count: bars)
        func clear() { history = [Double](repeating: 0, count: Self.bars) }
        func hear(_ level: Double, _ listening: Bool) {
            self.level = min(1, max(0, level))
            if listening { history = history.dropFirst() + [min(1, self.level.squareRoot() * 1.65)] }
        }
    }
}
