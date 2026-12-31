import SwiftUI

@main enum Main {
    static func main() {
        let arguments = CommandLine.arguments.dropFirst()
        switch arguments.first {
        // The capture process is this same program.
        case "--sensors": exit(studypal_sensors())
        case "--version":
            print("StudyPal", Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "")
            return
        default: break
        }
        // macOS may still hold the window of the web version. It cannot be restored here, and while
        // it waits for that, SwiftUI opens no window at all. SwiftUI keeps the size by itself.
        UserDefaults.standard.register(defaults: ["ApplePersistenceIgnoreState": true])
        // Tests and SwiftUI previews never open the person's own data.
        let environment = ProcessInfo.processInfo.environment
        if environment["STUDYPAL_TEST_DATA_DIR"] == nil,
           environment["XCTestConfigurationFilePath"] != nil || environment["XCODE_RUNNING_FOR_PREVIEWS"] == "1" {
            let folder = FileManager.default.temporaryDirectory.appendingPathComponent("studypal-test-\(getpid())")
            try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            setenv("STUDYPAL_TEST_DATA_DIR", folder.path, 1)
        }
        StudyPalApp.main()
    }
}

/// Everything that lives as long as the app.
@MainActor final class AppModel {
    static let shared = AppModel()
    let settings = AppSettings()
    let library = Library()
    let tutor: Tutor
    let dialog: SettingsDraft
    let memories: Memories
    let shelf: FileShelf
    let developer: Developer
    let updates: Updates
    private init() {
        tutor = Tutor(library, settings)
        dialog = SettingsDraft(settings, tutor.models, tutor.space)
        let study = tutor.study, space = tutor.space
        memories = Memories(library)
        shelf = FileShelf(library, space)
        developer = Developer(library)
        updates = Updates(settings, study)
        let updates = updates
        let reload = space.onCleaned, library = library, shelf = shelf, dialog = dialog
        space.onCleaned = {
            reload()
            if library.board == .files { shelf.load() }
        }
        dialog.onSaved = {
            study.settingsChanged(from: $0, newKeys: $1, open: dialog.page != nil)
            Task { await updates.configure() }
        }
        dialog.onClosed = { study.settingsClosed() }
        dialog.onUnsaved = { library.say(tr("有一项设置没有保存：{reason}", ["reason": $0])) }
        dialog.pauseStudy = { try await study.pause() }
        study.onChange = {
            if !study.live { space.tell() }
            updates.studyChanged()
        }
    }

    func start() {
        Backend.shared.start()
        Task {
            // A test run has no earlier version.
            var old: (OldWeb, [String: String])?
            if Store.testFolder == nil || Store.namedSuite != nil {
                do { old = try await Upgrade.settings() } catch { library.say("没能读取旧版的设置，先用默认设置。旧数据还在，下次打开时会再试。") }
            }
            if let (web, items) = old {
                library.folded = Set(Store.value("foldedProjects", [String]()))
                library.work.add { try await Upgrade.history(web, items) }.report(to: library)
            }
            library.load()
            do { try await settings.load() } catch { library.say(tr("初始化失败，请重新打开 StudyPal。")) }
            tutor.opened()
            updates.start()
            await tutor.space.load()
            await RichText.shared.prepare([" "])
        }
        developer.start()
        guard Store.testFolder == nil else { return }
        // Everything StudyPal needs is asked for while it opens, one prompt after another.
        Thread.detachNewThread { studypal_ask_permissions() }
    }
}

final class AppDelegate: NSObject, NSApplicationDelegate {
    private var stopping = false
    func applicationDidFinishLaunching(_ notification: Notification) {
        NSWindow.allowsAutomaticWindowTabbing = false
        AppModel.shared.start()
        #if DEBUG
        Tour.runIfAsked()
        #endif
    }
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }
    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        guard !stopping else { return .terminateLater }
        stopping = true
        Task { @MainActor in
            AppModel.shared.dialog.close()
            await AppModel.shared.dialog.idle()
            AppModel.shared.tutor.study.end()
            AppModel.shared.tutor.stop()
            await AppModel.shared.library.work.idle()
            // Closes the capture process and finishes memory work.
            DispatchQueue.global().async {
                studypal_stop()
                DispatchQueue.main.async {
                    if Store.testFolder != nil, Store.namedSuite == nil { Store.defaults.removePersistentDomain(forName: Store.testSuite) }
                    if AppModel.shared.updates.restarting { Updates.reopen() }
                    sender.reply(toApplicationShouldTerminate: true)
                }
            }
        }
        return .terminateLater
    }
}

struct StudyPalApp: App {
    @NSApplicationDelegateAdaptor private var delegate: AppDelegate
    @ObservedObject private var settings = AppModel.shared.settings

    var body: some Scene {
        Window("StudyPal", id: "main") {
            MainView()
                .modifier(Shared())
                .modifier(Dialogs())
                .frame(minWidth: 760, minHeight: 520)
        }
        .defaultSize(width: 1180, height: 780)
        .commands { MenuCommands(library: AppModel.shared.library, tutor: AppModel.shared.tutor, study: AppModel.shared.tutor.study, language: settings.preferences.language) }
    }
}

/// What every window needs. A new language rebuilds the views; their state lives in the models.
struct Shared: ViewModifier {
    @ObservedObject private var settings = AppModel.shared.settings
    func body(content: Content) -> some View {
        content
            .id(settings.preferences.language)
            .font(.brand(.body))
            .background(QuitsWhileOpen())
            .environmentObject(settings)
            .environmentObject(AppModel.shared.library)
            .environmentObject(AppModel.shared.tutor)
            .environmentObject(AppModel.shared.tutor.study)
            .environmentObject(AppModel.shared.tutor.draft)
            .environmentObject(AppModel.shared.tutor.models)
            .environmentObject(AppModel.shared.tutor.usage)
            .environmentObject(AppModel.shared.dialog)
            .environment(\.locale, Locale(identifier: settings.preferences.language == "en" ? "en-GB" : "zh-CN"))
            .transaction { if settings.preferences.motion == "reduce" { $0.animation = nil } }
    }
}

struct MenuCommands: Commands {
    @ObservedObject var library: Library
    @ObservedObject var tutor: Tutor
    @ObservedObject var study: Study
    let language: String
    var body: some Commands {
        CommandGroup(after: .appInfo) {
            Button(tr("检查更新") + "…") {
                AppModel.shared.dialog.open(.updates)
                Task { await AppModel.shared.updates.check(automatic: false) }
            }
        }
        CommandGroup(replacing: .appSettings) {
            Button(tr("设置") + "…") { AppModel.shared.dialog.open() }.keyboardShortcut(",")
        }
        CommandGroup(replacing: .newItem) {
            Button(tr("新对话")) { library.newChat() }.keyboardShortcut("n")
            Button(tr(study.live ? "结束学习" : "开始学习")) { study.live ? study.end() : study.begin() }
            Button(tr("停止回答")) { tutor.stop() }.keyboardShortcut(".").disabled(!tutor.pending && !tutor.speaking)
        }
        CommandGroup(after: .toolbar) {
            Button(tr("当前对话")) { library.board = nil }.keyboardShortcut("1")
            Button(tr("记忆")) { library.board = .memory }.keyboardShortcut("2")
            Button(tr("文件")) { library.board = .files }.keyboardShortcut("3")
            Button(tr("开发者面板")) { AppModel.shared.developer.toggle() }.keyboardShortcut("d", modifiers: [.command, .shift])
        }
        SidebarCommands()
    }
}
