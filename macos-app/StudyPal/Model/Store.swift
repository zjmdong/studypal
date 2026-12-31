import Foundation

/// Small values kept between launches. They use the names and the JSON the web interface
/// kept in localStorage, so an upgrade can carry them over as they are.
enum Store {
    /// A test run keeps its data in this folder, away from the person's own.
    /// Release builds have no such runs, and neither has their backend.
    #if DEBUG
    static let testFolder = ProcessInfo.processInfo.environment["STUDYPAL_TEST_DATA_DIR"]
    /// An update test names the suite below, which then lives through the restart.
    static let namedSuite = ProcessInfo.processInfo.environment["STUDYPAL_TEST_SUITE"]
    #else
    static let testFolder: String? = nil
    static let namedSuite: String? = nil
    #endif
    static let testSuite = namedSuite ?? "com.studypal.mac.test.\(ProcessInfo.processInfo.processIdentifier)"
    static let defaults = testFolder == nil ? UserDefaults.standard : UserDefaults(suiteName: testSuite)!

    static func json(_ key: String) -> JSON {
        guard let text = defaults.string(forKey: key) else { return .null }
        return (try? JSONDecoder().decode(JSON.self, from: Data(text.utf8))) ?? .null
    }
    static func value<T: Decodable>(_ key: String, _ fallback: T) -> T { (try? json(key).decoded(T.self)) ?? fallback }
    static func set<T: Encodable>(_ key: String, _ value: T) {
        guard let data = try? JSONEncoder().encode(value) else { return }
        defaults.set(String(decoding: data, as: UTF8.self), forKey: key)
    }
}
