import Foundation

/// The interface language is a setting of the app and changes at once, so text is looked up
/// here instead of through the system's own localization.
enum Language {
    static var current = "zh-CN"
    private static let english = Bundle.main.path(forResource: "en", ofType: "lproj").flatMap(Bundle.init(path:))
    static var isEnglish: Bool { current == "en" }
    /// The English text, or nil when there is none.
    static func english(_ key: String) -> String? {
        let text = english?.localizedString(forKey: key, value: "\u{0}", table: "Localizable")
        return text == "\u{0}" ? nil : text
    }
}

/// Interface copy. The key is the Chinese text; `{name}` marks a value.
func tr(_ key: String, _ values: [String: CustomStringConvertible] = [:]) -> String {
    let text = Language.isEnglish ? Language.english(key) ?? key : key
    guard !values.isEmpty else { return text }
    // One pass, so that a value containing braces is left alone.
    var result = "", rest = Substring(text)
    while let open = rest.firstIndex(of: "{") {
        result += rest[..<open]
        let tail = rest[open...]
        guard let close = tail.firstIndex(of: "}") else { rest = tail; break }
        let name = String(tail[tail.index(after: open)..<close])
        result += values[name]?.description ?? String(tail[...close])
        rest = tail[tail.index(after: close)...]
    }
    return result + rest
}

/// Backend errors are Chinese sentences, some with a detail after them.
func uiError(_ text: String) -> String {
    guard Language.isEnglish else { return text }
    func parts(_ pattern: String) -> [String]? {
        guard let match = try? NSRegularExpression(pattern: pattern, options: .dotMatchesLineSeparators)
            .firstMatch(in: text, range: NSRange(text.startIndex..., in: text)) else { return nil }
        return (0..<match.numberOfRanges).map { Range(match.range(at: $0), in: text).map { String(text[$0]) } ?? "" }
    }
    if let p = parts("^豆包语音(识别|合成)失败（(.+)）$") {
        return "Doubao \(p[1] == "识别" ? "recognition" : "synthesis") failed (\(p[2]))."
    }
    if let p = parts("^(语音识别|语音合成|看题答疑|对话模型)(连接失败|返回 HTTP \\d+)(.*)$") {
        return tr(p[1]) + (p[2] == "连接失败" ? " connection failed" : " returned " + p[2].dropFirst(3)) + p[3]
    }
    if let p = parts("^唤醒模型词典中没有 (.+)$") { return tr("唤醒模型词典中没有 {word}", ["word": p[1]]) }
    if let p = parts("^唤醒模型缺少 (.+)$") { return tr("唤醒模型缺少 {name}", ["name": p[1]]) }
    if let p = parts("^(.+?)[：:]\\s*(.+)$"), Language.english(p[1]) != nil { return tr(p[1]) + " — " + p[2] }
    return tr(text)
}
func uiError(_ error: Error) -> String { uiError(error.localizedDescription) }
