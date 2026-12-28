import Foundation

enum Service: String, CaseIterable { case chat, asr, tts }

struct ServiceEndpoint: Codable, Equatable {
    var url: String
    var model: String
    var provider: String?
}
struct TutorProfile: Codable, Equatable {
    var name: String
    var prompt: String
}

/// The person's settings, in the JSON the web interface saved.
struct Preferences: Codable, Equatable {
    static let official = "https://api.deepseek.com"
    static let officialPaths: [Service: String] = [.chat: "/chat/completions", .asr: "/v1/tools/asr", .tts: "/v1/tools/tts"]
    static let speechProviders: Set = ["deepseek", "zhipu", "siliconflow", "bailian", "doubao", "compatible"]

    var zh = "小派"
    var en = "Hey Pal"
    var customWake = ""
    var language = "zh-CN"
    var theme = "system"
    var motion = "system"
    var camera = ""
    var viewMode = "page"
    var viewTurn = "0"
    var imageStyle = "original"
    var autoExposure = true
    var microphone = ""
    var nickname = "本地用户"
    var configName = "小派老师"
    var preferences = ""
    var voice = ""
    var emotion = "自然"
    var rate = 1.0
    var volume = 80.0
    var speak = false
    var followUp = false
    var updateAutomatic = true
    var updateSource = "auto"
    var wakeProfiles: [JSON] = []
    var resolutions: [String: String] = [:]
    var apis: [String: ServiceEndpoint] = [:]
    var configs: [TutorProfile] = []
    var tutorProfiles = 2

    /// Reads saved settings of any version. Values of the wrong type fall back to the default.
    init(stored: JSON, builtin: [TutorProfile], legacyPrompts: [String]) {
        func text(_ key: String, _ value: inout String) { if let v = stored[key].string { value = v } }
        func flag(_ key: String, _ value: inout Bool) { if let v = stored[key].bool { value = v } }
        text("zh", &zh); text("en", &en); text("customWake", &customWake); text("language", &language)
        text("theme", &theme); text("motion", &motion); text("camera", &camera); text("viewMode", &viewMode)
        text("viewTurn", &viewTurn); text("imageStyle", &imageStyle); text("microphone", &microphone)
        text("nickname", &nickname); text("configName", &configName); text("preferences", &preferences)
        text("voice", &voice); text("emotion", &emotion); text("updateSource", &updateSource)
        flag("autoExposure", &autoExposure); flag("speak", &speak); flag("followUp", &followUp)
        flag("updateAutomatic", &updateAutomatic)
        language = language == "en" ? "en" : "zh-CN"
        rate = min(1.6, max(0.6, stored["rate"].double ?? rate))
        volume = min(100, max(0, stored["volume"].double ?? volume))
        wakeProfiles = (stored["wakeProfiles"].array ?? []).filter {
            $0["phrase"].string != nil && $0["microphone"].string != nil && [0, 1, 2].contains($0["level"].double)
        }
        resolutions = (stored["resolutions"].object ?? [:]).compactMapValues(\.string)
            .filter { $0.value.range(of: "^\\d{3,5}x\\d{3,5}$", options: .regularExpression) != nil }
        for service in Service.allCases {
            let item = stored["apis"][service.rawValue], base = Self.official
            let saved = item["url"].string ?? ""
            let url = ["", base, base + "/", base + "/v1"].contains(saved) ? base + Self.officialPaths[service]! : saved
            let model = item["model"].string ?? ""
            var endpoint = ServiceEndpoint(url: url, model: model.isEmpty && service == .chat ? "deepseek-flash" : model)
            if service != .chat {
                endpoint.provider = item["provider"].string.flatMap { Self.speechProviders.contains($0) ? $0 : nil }
                    ?? (Self.isOfficial(url) ? "deepseek" : "compatible")
            }
            apis[service.rawValue] = endpoint
        }
        configs = Self.profiles(stored, builtin, legacyPrompts)
        // Without a saved choice, keep a profile carried over from old settings, else the automatic one.
        if (stored["configName"].string ?? "").isEmpty || !configs.contains(where: { $0.name == configName }) {
            let known = Set(builtin.map(\.name))
            configName = (configs.first { !known.contains($0.name) } ?? configs.first)?.name ?? configName
        }
    }

    static func isOfficial(_ address: String) -> Bool {
        guard let url = URLComponents(string: address.isEmpty ? official : address) else { return false }
        return url.scheme == "https" && url.host == "api.deepseek.com" && (url.port ?? 443) == 443
    }

    /// Where `prompt` starts with `old`, ignoring spaces and line endings, what follows it.
    static func remainder(_ prompt: String, after old: String) -> String? {
        var want = old.unicodeScalars.filter { !$0.properties.isWhitespace }[...]
        var rest = prompt.unicodeScalars[...]
        while let expected = want.first {
            guard let next = rest.popFirst() else { return nil }
            if next.properties.isWhitespace { continue }
            guard next == expected else { return nil }
            want.removeFirst()
        }
        return String(rest)
    }

    private static func profiles(_ stored: JSON, _ builtin: [TutorProfile], _ legacyPrompts: [String]) -> [TutorProfile] {
        let standard = builtin.first?.prompt ?? ""
        func full(_ text: String) -> Bool { !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
        var saved = (stored["configs"].array ?? []).compactMap { item -> TutorProfile? in
            guard let name = item["name"].string, full(name), let prompt = item["prompt"].string, full(prompt) else { return nil }
            return TutorProfile(name: name, prompt: prompt)
        }
        if !saved.isEmpty {
            // The old default prompt becomes the automatic one on every launch.
            for i in saved.indices {
                guard let rest = legacyPrompts.lazy.compactMap({ remainder(saved[i].prompt, after: $0) }).first else { continue }
                let extra = rest.trimmingCharacters(in: .whitespacesAndNewlines)
                saved[i].prompt = standard + (extra.isEmpty ? "" : "\n" + extra)
            }
            // The built-in profiles are added once, so deleting one sticks.
            if (stored["tutorProfiles"].double ?? 0) < 2 {
                for profile in builtin where !saved.contains(where: { $0.name == profile.name }) { saved.append(profile) }
            }
            return saved
        }
        var result = builtin.isEmpty ? [TutorProfile(name: "小派老师", prompt: standard)] : builtin
        // Settings from before profiles: a persona, a tone and an extra prompt.
        let persona = stored["persona"].string ?? "", tone = stored["tone"].string ?? "", extra = stored["systemPrompt"].string ?? ""
        guard !persona.isEmpty || !tone.isEmpty || !extra.isEmpty || stored["profiles"].object != nil else { return result }
        func merged(_ kind: String, _ base: [(String, String)]) -> [(String, String)] {
            let own = (stored["profiles"][kind].object ?? [:]).compactMapValues(\.string)
            return base.map { ($0.0, own[$0.0] ?? $0.1) }
                + own.filter { item in !base.contains { $0.0 == item.key } }.sorted { $0.key < $1.key }.map { ($0.key, $0.value) }
        }
        let personas = merged("persona", oldPersonas), tones = merged("tone", oldTones)
        let activePersona = persona.isEmpty ? "启发式老师" : persona, activeTone = tone.isEmpty ? "耐心温和" : tone
        func add(_ persona: String, _ tone: String) {
            let name = persona + " · " + tone
            guard !result.contains(where: { $0.name == name }) else { return }
            let parts = [standard, personas.first { $0.0 == persona }?.1 ?? "", tones.first { $0.0 == tone }?.1 ?? "", extra]
            result.append(TutorProfile(name: name, prompt: parts.filter { !$0.isEmpty }.joined(separator: "\n")))
        }
        add(activePersona, activeTone)
        for (name, text) in personas where text != oldPersonas.first(where: { $0.0 == name })?.1 { add(name, activeTone) }
        for (name, text) in tones where text != oldTones.first(where: { $0.0 == name })?.1 { add(activePersona, name) }
        return result
    }
    private static let oldPersonas = [
        ("启发式老师", "先找出学生正在使用的概念，用一个引导问题帮助学生推导当前步骤。"),
        ("同桌学伴", "以同桌的口吻一起检查草稿，用学生自己的记号讨论一步。"),
        ("严谨教练", "先核对运算前提、定义域与符号，指出当前推导所依据的规则。"),
    ]
    private static let oldTones = [
        ("耐心温和", "用温和短句，给学生留出思考的空间。"),
        ("轻松活泼", "用自然、轻快的课堂口语，必要时给一个具体类比。"),
        ("简洁直接", "开头直接说出要点，省去铺垫，用最短的表述说明理由。"),
    ]

    /// What StudyPal listens for, in small letters.
    var wakeWords: [String] { WakeTraining.words(zh: zh, en: en, custom: customWake).map { $0.lowercased() } }
    /// The words in use that were trained, each once.
    var trainedWords: [String] {
        var seen = Set<String>()
        return wakeProfiles.compactMap { $0["phrase"].string }.filter { wakeWords.contains($0.lowercased()) && seen.insert($0).inserted }
    }

    /// Settings that explain behaviour, never names, prompts, addresses or keys.
    var diagnostics: String {
        func or(_ text: String, _ other: String) -> String { text.isEmpty ? other : text }
        let sizes = resolutions.sorted { $0.key < $1.key }.map { $0.key + " " + $0.value }.joined(separator: ", ")
        var lines = [
            "interface native, language \(language), theme \(theme), motion \(motion)",
            "camera \(or(camera, "default")), view \(viewMode), turn \(viewTurn), image \(imageStyle), auto exposure \(autoExposure)",
            "resolutions \(or(sizes, "default"))",
            "microphone \(or(microphone, "default"))",
            "speak \(speak), follow-up \(followUp), rate \(rate), volume \(volume)",
            "custom wake word \(!customWake.isEmpty), trained wake profiles \(wakeProfiles.count)",
            "tutor profiles \(configs.count)",
            "updates automatic \(updateAutomatic), source \(updateSource)",
        ]
        for service in Service.allCases {
            guard let api = apis[service.rawValue] else { continue }
            let from = Self.isOfficial(api.url) ? "official" : api.provider ?? Providers.chatProvider(api.url)
            lines.append("\(service.rawValue): \(from), model \(or(api.model, "default"))")
        }
        return lines.joined(separator: "\n")
    }

    /// What the backend needs for a question. An empty key means the saved one.
    func options(keys: [Service: String] = [:]) -> JSON {
        var services: [String: JSON] = [:]
        for service in Service.allCases {
            guard let api = apis[service.rawValue] else { continue }
            var item: JSON = ["url": .string(api.url), "model": .string(api.model), "key": .string(keys[service] ?? "")]
            if let provider = api.provider { item["provider"] = .string(provider) }
            services[service.rawValue] = item
        }
        let prompt = configs.first { $0.name == configName }?.prompt ?? configs.first?.prompt ?? ""
        return ["systemPrompt": .string(prompt), "preferences": .string(preferences), "voice": .string(voice),
                "apis": .object(services), "language": .string(language)]
    }
}
