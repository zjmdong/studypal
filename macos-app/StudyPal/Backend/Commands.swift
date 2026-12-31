import Foundation

struct Project: Codable, Identifiable, Hashable {
    var id: String
    var name: String
    var archived = false
    var is_default = false
    var count = 0
}
struct ChatSummary: Codable, Identifiable, Hashable {
    var id: String
    var project_id: String?
    var title: String
    var updated: Int64
    var named = false
    var hasUser = false
}
struct MessageRow: Codable {
    var id: String
    var anchor: String
    var message: JSON
}
struct FileData: Codable, Hashable, Identifiable {
    var id: String
    var name: String
    var images: [String] = []
    var text = ""
    var camera: Bool? = false
    /// A PDF that is ready but not sent yet.
    var pending_pdf: Bool?
    /// Which page of a PDF `images` shows.
    var preview: PagePreview?
    struct PagePreview: Codable, Hashable { var page: Int, total: Int }
}
struct ModelProgress: Codable, Equatable {
    var state: String
    var received: Int64 = 0
    var total: Int64 = 0
    var error: String?
}

/// Every backend command. Argument names are the ones the backend expects.
extension Backend {
    // Projects
    func projects() async throws -> [Project] { try await fetch("projects_list") }
    func createProject(_ name: String) async throws -> String { try await fetch("project_create", ["name": name]) }
    func renameProject(_ id: String, _ name: String) async throws { try await call("project_rename", ["id": id, "name": name]) }
    func archiveProject(_ id: String, _ archived: Bool) async throws { try await call("project_archive", ["id": id, "archived": archived]) }
    func moveConversation(_ id: String, to project: String) async throws { try await call("conversation_move", ["id": id, "project_id": project]) }

    // Conversations
    func conversations() async throws -> [ChatSummary] { try await fetch("list_conversations") }
    func conversation(_ id: String) async throws -> [MessageRow] { try await fetch("read_conversation", ["id": id]) }
    func saveConversation(_ data: JSON) async throws { try await call("save_conversation", ["data": data]) }
    func renameConversation(_ id: String, _ title: String, _ updated: Int64) async throws {
        try await call("rename_conversation", ["id": id, "title": title, "updated": updated])
    }
    func deleteConversation(_ id: String) async throws { try await call("delete_conversation", ["id": id]) }
    func finishMemory(_ id: String) async throws { try await call("memory_finish", ["id": id]) }
    func attachment(chat: String, id: String, thumbnail: Bool) async throws -> FileData? {
        try await fetch("read_attachment", ["chat": chat, "id": id, "thumbnail": thumbnail])
    }
    func preparePDF(chat: String, name: String, data: Data) async throws -> FileData {
        try await fetch("prepare_pdf", ["chat": chat, "name": name, "data": data.base64EncodedString()])
    }
    func stageLegacyFile(chat: String, _ file: JSON) async throws -> JSON { try await call("stage_legacy_file", ["chat": chat, "file": file]) }
    func importLegacyHistory(_ chats: [JSON], files: [JSON]) async throws { try await call("import_legacy_history", ["chats": chats, "files": files]) }

    // One conversation's settings, usage and steps
    func chatSettings(_ id: String) async throws -> JSON { try await call("conversation_settings", ["id": id]) }
    func setChatSettings(_ id: String, _ settings: JSON) async throws { try await call("set_conversation_settings", ["id": id, "settings": settings]) }
    func chatContext(_ id: String) async throws -> JSON { try await call("conversation_context", ["id": id]) }
    func chatUsage(_ id: String, language: String) async throws -> JSON { try await call("conversation_usage", ["id": id, "language": language]) }
    func compactions(_ id: String) async throws -> [JSON] { try await fetch("conversation_compactions", ["id": id]) }
    func turnSteps(_ turn: String) async throws -> [JSON] { try await fetch("turn_steps", ["turnId": turn]) }
    func turnReasoning(_ turn: String) async throws -> JSON { try await call("turn_reasoning", ["turnId": turn]) }
    func muteThinkingWarning(_ muted: Bool) async throws { try await call("mute_thinking_warning", ["muted": muted]) }

    // Asking and services
    func ask(_ request: JSON, events: UInt64) async throws { try await call("ask_text", ["request": request, "events": Int64(events)]) }
    func cancelAsk(_ id: Int) async throws { try await call("cancel_text", ["id": id]) }
    func tutorProfiles() async throws -> JSON { try await call("tutor_profiles") }
    func previewVoice(_ options: JSON, language: String) async throws -> String { try await fetch("preview_voice", ["options": options, "language": language]) }
    func previewInstruction(_ options: JSON) async throws -> String { try await fetch("preview_instruction", ["options": options]) }
    func checkService(_ options: JSON, _ service: String) async throws { try await call("check_service", ["options": options, "service": service]) }
    func serviceKey(_ service: String, url: String, reveal: Bool) async throws -> String {
        try await fetch("project_key", ["service": service, "url": url, "reveal": reveal])
    }
    func saveServiceKey(_ service: String, url: String, key: String) async throws { try await call("save_service_key", ["service": service, "url": url, "key": key]) }
    func openLink(_ address: String) async throws { try await call("open_chat_link", ["href": address]) }
    func chatModels(url: String?, model: String?) async throws -> [JSON] { try await fetch("chat_models", ["url": url, "model": model]) }
    func openCodeModels(url: String, force: Bool) async throws -> JSON { try await call("opencode_models", ["url": url, "force": force]) }

    // Live study
    func startSession(_ id: Int, zh: String, en: String, config: JSON, frames: UInt64) async throws -> JSON {
        try await call("start_session", ["id": id, "zh": zh, "en": en, "config": config, "frames": Int64(frames)])
    }
    func stopSession() async throws { try await call("stop_session") }
    func control(_ id: Int, turn: Int, _ action: String, _ value: String = "", _ attachments: [JSON] = []) async throws {
        try await call("sensor_command", ["id": id, "turn": turn, "action": action, "value": value, "attachments": attachments])
    }
    func devices() async throws -> JSON { try await call("list_devices") }
    func cameraModes(_ camera: String) async throws -> JSON { try await call("list_camera_modes", ["camera": camera]) }
    func validateWakeWords(zh: String, en: String, custom: String) async throws { try await call("validate_wake_words", ["zh": zh, "en": en, "custom": custom]) }
    func trainWakeWord(_ id: Int, _ request: JSON, events: UInt64) async throws -> JSON {
        try await call("train_wake_word", ["id": id, "request": request, "events": Int64(events)])
    }
    func cancelWakeTraining(_ id: Int) async throws { try await call("cancel_wake_training", ["id": id]) }

    // Memory
    func memories(type: String?, query: String?, project: String?) async throws -> [JSON] {
        try await fetch("memory_list", ["type": type, "query": query, "project_id": project])
    }
    func updateMemory(_ id: String, _ text: String) async throws { try await call("memory_update", ["id": id, "text": text]) }
    func pinMemory(_ id: String, _ pinned: Bool) async throws { try await call("memory_pin", ["id": id, "pinned": pinned]) }
    func deleteMemory(_ id: String) async throws { try await call("memory_delete", ["id": id]) }
    func memoryEnabled() async throws -> Bool { try await fetch("memory_enabled") }
    func setMemoryEnabled(_ enabled: Bool) async throws { try await call("set_memory_enabled", ["enabled": enabled]) }
    func clearMemory() async throws { try await call("memory_clear") }
    func exportMemory(_ format: String) async throws -> String { try await fetch("memory_export", ["format": format]) }
    func saveMemory(_ format: String) async throws -> String { try await fetch("memory_save", ["format": format]) }
    func memorySources(_ id: String) async throws -> [JSON] { try await fetch("memory_sources", ["id": id]) }
    func memoryStats() async throws -> JSON { try await call("memory_stats") }
    func memoryPoints() async throws -> JSON { try await call("memory_points") }
    func memoryModel() async throws -> ModelProgress { try await fetch("memory_model_state") }
    func prepareMemoryModel() async throws -> String { try await fetch("prepare_memory_model") }

    // Files and storage
    func files(kind: String?, origin: String?, project: String?, chat: String?, query: String?, offset: Int, limit: Int) async throws -> [JSON] {
        try await fetch("list_files", ["kind": kind, "origin": origin, "project_id": project, "conversation_id": chat,
                                       "query": query, "offset": offset, "limit": limit])
    }
    func openFile(_ id: String, preview: Bool) async throws -> JSON { try await call("open_file", ["id": id, "preview": preview]) }
    func thumbnail(_ id: String) async throws -> JSON { try await call("file_thumbnail", ["id": id]) }
    func openInSystem(_ id: String) async throws { try await call("open_in_system", ["id": id]) }
    func deleteFile(_ id: String) async throws { try await call("delete_file", ["id": id]) }
    func deleteFiles(_ ids: [String]) async throws { try await call("delete_files", ["ids": ids]) }
    func cameraSessions(project: String?, query: String?, offset: Int, limit: Int) async throws -> [JSON] {
        try await fetch("camera_sessions", ["project_id": project, "query": query, "offset": offset, "limit": limit])
    }
    func storageStats() async throws -> JSON { try await call("storage_stats") }
    func checkStorage(_ bytes: Int64) async throws -> JSON { try await call("storage_check", ["bytes": bytes]) }
    func setStorageLimit(_ bytes: Int64) async throws { try await call("set_storage_limit", ["bytes": bytes]) }
    func storagePlan(limit: Int64?) async throws -> JSON { try await call("storage_plan", ["limit": limit]) }
    func cleanStorage(_ token: String) async throws -> JSON { try await call("storage_clean", ["token": token]) }

    // Software updates
    func setUpdateSettings(automatic: Bool, source: String, skipped: String?) async throws {
        try await call("set_update_settings", ["settings": JSON.object(["automatic": .bool(automatic), "source": .string(source), "skipped": skipped.map(JSON.string) ?? .null])])
    }
    func skipUpdate(_ version: String) async throws { try await call("skip_update_version", ["version": version]) }
    func checkUpdate(preferred: String?) async throws -> JSON { try await call("check_update", ["preferred": preferred]) }
    func downloadUpdate(_ version: String) async throws { try await call("download_and_install_update", ["version": version]) }
    func installUpdate() async throws { try await call("install_verified_update") }
    func cancelUpdate() async throws { try await call("cancel_update") }

    // Developer panel and diagnostics
    func setDeveloperMode(_ enabled: Bool) async throws -> Bool { try await fetch("set_developer_mode", ["enabled": enabled]) }
    func developerTurns() async throws -> [JSON] { try await fetch("developer_turns") }
    func developerDemo() async throws { try await call("developer_demo") }
    func exportDeveloperTurn(_ turn: String) async throws -> String { try await fetch("export_developer_turn", ["turnId": turn]) }
    func exportDiagnostics(_ settings: String) async throws -> String { try await fetch("export_diagnostics", ["settings": settings]) }
    func log(_ module: String, _ message: String) { Task { try? await call("diag_log", ["module": module, "message": message]) } }
}
