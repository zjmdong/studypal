import AppKit

/// Software updates: the check, the question, the download and the change to the new version.
/// The backend fetches, verifies and replaces; this keeps what the person sees.
@MainActor final class Updates: ObservableObject {
    enum Phase { case idle, offer, downloading, verified, installing }
    struct Notice: Equatable { let version, notes, source: String, skipped: Bool }
    @Published private(set) var phase = Phase.idle
    @Published private(set) var checking = false
    /// The line below the button in the settings, in Chinese; `failure` is already translated.
    @Published private(set) var result = ""
    @Published private(set) var failure = ""
    @Published private(set) var received = 0.0
    @Published private(set) var total: Double?
    @Published private(set) var from = ""
    private(set) var notice: Notice?

    private let settings: AppSettings, study: Study
    /// The interface quits and opens the new version.
    private(set) var restarting = false

    init(_ settings: AppSettings, _ study: Study) {
        self.settings = settings
        self.study = study
    }

    /// Call once the settings are loaded.
    func start() {
        Backend.shared.listen(.updateProgress) { [weak self] news in
            guard let self, phase == .downloading else { return }
            from = news["source"].string ?? ""
            received = news["received"].double ?? 0
            total = news["total"].double
        }
        Backend.shared.listen(.restart) { [weak self] _ in
            self?.restarting = true
            // From a run loop timer: quitting waits for work that needs the main queue.
            NSApp.perform(#selector(NSApplication.terminate), with: nil, afterDelay: 0)
        }
        Task {
            await configure()
            try? await Task.sleep(nanoseconds: 10_000_000_000)
            await check(automatic: true)
        }
    }
    func configure() async {
        let prefs = settings.preferences
        do {
            try await Backend.shared.setUpdateSettings(automatic: prefs.updateAutomatic, source: prefs.updateSource, skipped: Store.json("skippedUpdate").string)
        } catch { fail(error) }
    }

    /// Whether the question may be on screen. It waits for the end of a study session.
    var asks: Bool { phase != .idle && !study.live }
    /// A study session began or ended.
    func studyChanged() { if phase != .idle { objectWillChange.send() } }

    func check(automatic: Bool, source: String? = nil) async {
        guard phase == .idle, !checking else { return }
        let now = Date().timeIntervalSince1970 * 1000
        if automatic, !settings.preferences.updateAutomatic || now - Store.value("updateCheckedAt", 0.0) < 86_400_000 { return }
        checking = true
        defer { checking = false }
        Store.set("updateCheckedAt", now.rounded())
        result = "正在检查更新"
        do {
            let answer = try await Backend.shared.checkUpdate(preferred: source)
            failure = ""
            guard let version = answer["version"].string else {
                notice = nil
                result = "已是最新版本"
                return
            }
            let found = Notice(version: version, notes: answer["notes"].string ?? "", source: answer["source"].string ?? "", skipped: answer["skipped"].bool ?? false)
            notice = found
            if automatic, found.skipped {
                result = "已跳过此版本"
            } else {
                result = "发现新版本 {version}"
                phase = .offer
            }
        } catch { fail(error) }
    }
    func download() {
        guard phase == .offer, !study.live, let notice else { return }
        phase = .downloading
        (failure, from, received, total) = ("", notice.source, 0, nil)
        Task {
            do {
                try await Backend.shared.downloadUpdate(notice.version)
                if phase == .downloading { phase = .verified }
            } catch {
                guard phase == .downloading else { return }
                phase = .offer
                fail(error)
            }
        }
    }
    func install() {
        guard phase == .verified, !study.live else { return }
        phase = .installing
        Task {
            // A successful call has no answer: the app quits.
            do { try await Backend.shared.installUpdate() } catch {
                try? await Backend.shared.cancelUpdate()
                phase = .offer
                fail(error)
            }
        }
    }
    func dismiss() {
        guard phase != .installing else { return }
        let cancel = phase == .downloading || phase == .verified
        phase = .idle
        guard cancel else { return }
        result = "已取消下载"
        Task { try? await Backend.shared.cancelUpdate() }
    }
    func skip() {
        guard phase == .offer, let notice else { return }
        Task {
            do {
                try await Backend.shared.skipUpdate(notice.version)
                Store.set("skippedUpdate", notice.version)
                dismiss()
                result = "已跳过此版本"
            } catch { fail(error) }
        }
    }
    private func fail(_ error: Error) {
        result = "更新失败 · {detail}"
        // One part for each source: "github: …".
        failure = error.localizedDescription.components(separatedBy: " · ").map { part in
            guard let gap = part.range(of: ": "), part[..<gap.lowerBound].allSatisfy({ $0.isASCII && $0.isLetter }) else { return uiError(part) }
            return part[..<gap.upperBound] + uiError(String(part[gap.upperBound...]))
        }.joined(separator: " · ")
    }

    var resultText: String { tr(result, ["version": notice?.version ?? "", "detail": failure]) }
    static func name(of source: String) -> String { ["github": "GitHub", "cloudflare": "Cloudflare"][source] ?? source }

    /// The last thing before the program ends: opens the app that now stands in its place.
    static func reopen() {
        let open = Process()
        open.executableURL = URL(fileURLWithPath: "/usr/bin/open")
        open.arguments = ["-n"]
        #if DEBUG
        for (key, value) in ProcessInfo.processInfo.environment where key.hasPrefix("STUDYPAL_") || key == "CFFIXED_USER_HOME" {
            open.arguments! += ["--env", key + "=" + value]
        }
        #endif
        open.arguments!.append(Bundle.main.bundlePath)
        try? open.run()
        open.waitUntilExit()
    }
}
