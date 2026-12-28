import WebKit

/// What the web interface kept in this app's browser storage. It is only read: the old data
/// stays where it is.
@MainActor final class OldWeb: NSObject, WKNavigationDelegate, WKURLSchemeHandler {
    struct Unreadable: Error {}
    private var page: WKWebView?
    private var loaded: CheckedContinuation<Bool, Never>?

    /// Opens an empty page at the address the web interface had, which is what its storage belongs to.
    init(_ storage: WKWebsiteDataStore? = nil) async throws {
        super.init()
        let setup = WKWebViewConfiguration()
        setup.websiteDataStore = storage ?? .default()
        setup.setURLSchemeHandler(self, forURLScheme: "tauri")
        let view = WKWebView(frame: .zero, configuration: setup)
        view.navigationDelegate = self
        page = view
        let limit = Task {
            try await Task.sleep(nanoseconds: 10_000_000_000)
            finish(false)
        }
        let fine = await withCheckedContinuation {
            loaded = $0
            view.load(URLRequest(url: URL(string: "tauri://localhost/index.html")!))
        }
        limit.cancel()
        guard fine else { throw Unreadable() }
    }
    func run(_ script: String, _ arguments: [String: Any] = [:]) async throws -> Any? {
        guard let page else { throw Unreadable() }
        return try await page.callAsyncJavaScript(script, arguments: arguments, contentWorld: .page)
    }
    func items() async throws -> [String: String] {
        guard let items = try await run("return Object.fromEntries(Object.entries(localStorage))") as? [String: String] else { throw Unreadable() }
        return items
    }

    // MARK: Settings

    /// The settings and small values among `items`, by the name they have in `Store`.
    static func values(_ items: [String: String]) -> [String: String] {
        let prefix = "studypal.desktop."
        func parsed(_ text: String) -> JSON? { try? JSONDecoder().decode(JSON.self, from: Data(text.utf8)) }
        var values: [String: String] = [:]
        for (key, text) in items where key.hasPrefix(prefix) && !key.hasPrefix(prefix + "history") && parsed(text) != nil {
            values[String(key.dropFirst(prefix.count))] = text
        }
        // The first versions kept the wake words by themselves.
        var prefs = values["prefs"].flatMap(parsed) ?? [:]
        for key in ["zh", "en"] where prefs[key].string == nil {
            guard let word = items[key], !word.isEmpty else { continue }
            prefs[key] = .string(word)
            if let data = try? JSONEncoder().encode(prefs) { values["prefs"] = String(decoding: data, as: UTF8.self) }
        }
        return values
    }

    // MARK: Conversations

    /// Versions before 0.3.0 kept conversations here too. Hands them to the backend, which adds
    /// each one only once.
    func importHistory(_ items: [String: String]) async throws {
        guard items["studypal.desktop.history.sqlite"] == nil, let text = items["studypal.desktop.history"] else { return }
        guard let chats = (try JSONDecoder().decode(JSON.self, from: Data(text.utf8))).array else { throw Unreadable() }
        var files: [JSON] = [], seen = Set<String>()
        for chat in chats {
            guard let id = chat["id"].string, let messages = chat["messages"].array else { continue }
            // One file at a time: together they can be very large.
            for ref in messages.flatMap({ $0["attachments"].array ?? [] }) {
                guard let name = ref["id"].string, seen.insert(name).inserted else { continue }
                if let file = try await file(name), file["chat"].string == id, file["name"].string != nil, file["text"].string != nil,
                   let images = file["images"].array, images.allSatisfy({ $0.string != nil }) {
                    files.append(try await Backend.shared.stageLegacyFile(chat: id, file))
                } else {
                    Backend.shared.log("history", "missing or malformed legacy attachment")
                }
            }
        }
        try await Backend.shared.importLegacyHistory(chats, files: files)
    }
    private func file(_ id: String) async throws -> JSON? {
        let script = """
        const db = await new Promise((done, fail) => {
          const open = indexedDB.open("studypal.files");
          open.onupgradeneeded = () => open.transaction.abort();
          open.onsuccess = () => done(open.result);
          open.onerror = () => open.error?.name === "AbortError" ? done(null) : fail(open.error);
        });
        if (!db) return null;
        try {
          return await new Promise((done, fail) => {
            const get = db.transaction("files").objectStore("files").get(id);
            get.onsuccess = () => done(get.result ? JSON.stringify(get.result) : null);
            get.onerror = () => fail(get.error);
          });
        } finally { db.close(); }
        """
        guard let text = try await run(script, ["id": id]) as? String else { return nil }
        return try JSONDecoder().decode(JSON.self, from: Data(text.utf8))
    }

    // MARK: The page

    private func finish(_ fine: Bool) {
        loaded?.resume(returning: fine)
        loaded = nil
    }
    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) { finish(true) }
    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: Error) { finish(false) }
    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) { finish(false) }
    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        page = nil
        finish(false)
    }
    func webView(_ webView: WKWebView, start task: WKURLSchemeTask) {
        task.didReceive(HTTPURLResponse(url: task.request.url!, statusCode: 200, httpVersion: nil, headerFields: ["Content-Type": "text/html; charset=utf-8"])!)
        task.didReceive(Data("<!doctype html>".utf8))
        task.didFinish()
    }
    func webView(_ webView: WKWebView, stop task: WKURLSchemeTask) {}
}

/// The first launch after an update from the web interface. Each half is done once; one that
/// fails is tried again at the next launch.
@MainActor enum Upgrade {
    private static let settingsDone = "upgrade.settings", historyDone = "upgrade.history"

    /// Fills `Store` and returns what is needed for the conversations. Settings saved here already win.
    static func settings(from storage: WKWebsiteDataStore? = nil) async throws -> (OldWeb, [String: String])? {
        let defaults = Store.defaults
        guard !defaults.bool(forKey: settingsDone) || !defaults.bool(forKey: historyDone) else { return nil }
        let web = try await OldWeb(storage), items = try await web.items()
        if !defaults.bool(forKey: settingsDone) {
            for (key, text) in OldWeb.values(items) where defaults.object(forKey: key) == nil { defaults.set(text, forKey: key) }
            defaults.set(true, forKey: settingsDone)
        }
        return (web, items)
    }
    static func history(_ web: OldWeb, _ items: [String: String]) async throws {
        guard !Store.defaults.bool(forKey: historyDone) else { return }
        try await web.importHistory(items)
        Store.defaults.set(true, forKey: historyDone)
    }
}
