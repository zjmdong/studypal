import AppKit

/// The saved settings, and applying the ones that change the interface.
@MainActor final class AppSettings: ObservableObject {
    @Published var preferences = Preferences(stored: Store.json("prefs"), builtin: [], legacyPrompts: []) {
        didSet {
            if ready { Store.set("prefs", preferences) }
            apply()
        }
    }
    private var ready = false

    init() { apply() }
    /// The built-in tutor profiles come from the backend. Until then nothing is written.
    func load() async throws {
        let answer = try await Backend.shared.tutorProfiles()
        let builtin: [TutorProfile] = try answer["profiles"].decoded(), legacy: [String] = try answer["legacy"].decoded()
        preferences = Preferences(stored: Store.json("prefs"), builtin: builtin, legacyPrompts: legacy)
        ready = true
    }
    var nickname: String { preferences.nickname == "本地用户" ? tr("本地用户") : preferences.nickname }

    private func apply() {
        Language.current = preferences.language
        let name: NSAppearance.Name? = ["light": .aqua, "dark": .darkAqua][preferences.theme]
        NSApplication.shared.appearance = name.flatMap(NSAppearance.init(named:))
        // The menus macOS adds itself follow this at the next launch.
        Store.defaults.set([preferences.language == "en" ? "en" : "zh-Hans"], forKey: "AppleLanguages")
    }
}
