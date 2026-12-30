using System.Text.Json.Nodes;
using System.Text.Json.Serialization;

namespace StudyPal;

public sealed record Project
{
    public string Id { get; init; } = "";
    public string Name { get; init; } = "";
    public bool Archived { get; init; }
    public bool IsDefault { get; init; }
    public int Count { get; init; }
}
public sealed record ChatSummary
{
    public string Id { get; init; } = "";
    public string? ProjectId { get; init; }
    public string Title { get; init; } = "";
    public long Updated { get; init; }
    public bool Named { get; init; }
    [JsonPropertyName("hasUser")] public bool HasUser { get; init; }
}
public sealed record MessageRow
{
    public string Id { get; init; } = "";
    public string Anchor { get; init; } = "";
    public JsonObject Message { get; init; } = [];
}
public sealed record FileData
{
    public string Id { get; init; } = "";
    public string Name { get; init; } = "";
    public List<string> Images { get; init; } = [];
    public string Text { get; init; } = "";
    public bool? Camera { get; init; } = false;
    /// A PDF that is ready but not sent yet.
    public bool? PendingPdf { get; init; }
    /// Which page of a PDF `Images` shows.
    public PagePreview? Preview { get; init; }
}
public sealed record PagePreview(int Page, int Total);
public sealed record ModelProgress
{
    public string State { get; init; } = "";
    public long Received { get; init; }
    public long Total { get; init; }
    public string? Error { get; init; }
}

/// Every backend command. Argument names are the ones the backend expects.
public sealed partial class Backend
{
    // Projects
    public Task<List<Project>> Projects() => Fetch("projects_list", Shapes.Default.ListProject);
    public Task<string> CreateProject(string name) => Fetch("project_create", Shapes.Default.String, new() { ["name"] = name });
    public Task RenameProject(string id, string name) => Call("project_rename", new() { ["id"] = id, ["name"] = name });
    public Task ArchiveProject(string id, bool archived) => Call("project_archive", new() { ["id"] = id, ["archived"] = archived });
    public Task MoveConversation(string id, string project) => Call("conversation_move", new() { ["id"] = id, ["project_id"] = project });

    // Conversations
    public Task<List<ChatSummary>> Conversations() => Fetch("list_conversations", Shapes.Default.ListChatSummary);
    public Task<List<MessageRow>> Conversation(string id) => Fetch("read_conversation", Shapes.Default.ListMessageRow, new() { ["id"] = id });
    public Task SaveConversation(JsonObject data) => Call("save_conversation", new() { ["data"] = data });
    public Task RenameConversation(string id, string title, long updated) => Call("rename_conversation", new() { ["id"] = id, ["title"] = title, ["updated"] = updated });
    public Task DeleteConversation(string id) => Call("delete_conversation", new() { ["id"] = id });
    public Task FinishMemory(string id) => Call("memory_finish", new() { ["id"] = id });
    public Task<FileData?> Attachment(string chat, string id, bool thumbnail) =>
        Fetch("read_attachment", Shapes.Default.FileData, new() { ["chat"] = chat, ["id"] = id, ["thumbnail"] = thumbnail })!;
    public Task<FileData> PreparePdf(string chat, string name, byte[] data) =>
        Fetch("prepare_pdf", Shapes.Default.FileData, new() { ["chat"] = chat, ["name"] = name, ["data"] = Convert.ToBase64String(data) });
    public Task<JsonNode?> StageLegacyFile(string chat, JsonNode file) => Call("stage_legacy_file", new() { ["chat"] = chat, ["file"] = file });
    public Task ImportLegacyHistory(JsonArray chats, JsonArray files) => Call("import_legacy_history", new() { ["chats"] = chats, ["files"] = files });

    // One conversation's settings, usage and steps
    public Task<JsonNode?> ChatSettings(string id) => Call("conversation_settings", new() { ["id"] = id });
    public Task SetChatSettings(string id, JsonNode settings) => Call("set_conversation_settings", new() { ["id"] = id, ["settings"] = settings });
    public Task<JsonNode?> ChatContext(string id) => Call("conversation_context", new() { ["id"] = id });
    public Task<JsonNode?> ChatUsage(string id, string language) => Call("conversation_usage", new() { ["id"] = id, ["language"] = language });
    public Task<List<JsonNode>> Compactions(string id) => List("conversation_compactions", new() { ["id"] = id });
    public Task<List<JsonNode>> TurnSteps(string turn) => List("turn_steps", new() { ["turnId"] = turn });
    public Task<JsonNode?> TurnReasoning(string turn) => Call("turn_reasoning", new() { ["turnId"] = turn });
    public Task MuteThinkingWarning(bool muted) => Call("mute_thinking_warning", new() { ["muted"] = muted });

    // Asking and services
    public Task Ask(JsonObject request, ulong events) => Call("ask_text", new() { ["request"] = request, ["events"] = events });
    public Task CancelAsk(int id) => Call("cancel_text", new() { ["id"] = id });
    public Task<JsonNode?> TutorProfiles() => Call("tutor_profiles");
    public Task<string> PreviewVoice(JsonNode options, string language) => Fetch("preview_voice", Shapes.Default.String, new() { ["options"] = options, ["language"] = language });
    public Task<string> PreviewInstruction(JsonNode options) => Fetch("preview_instruction", Shapes.Default.String, new() { ["options"] = options });
    public Task CheckService(JsonNode options, string service) => Call("check_service", new() { ["options"] = options, ["service"] = service });
    public Task<string> ServiceKey(string service, string url, bool reveal) =>
        Fetch("project_key", Shapes.Default.String, new() { ["service"] = service, ["url"] = url, ["reveal"] = reveal });
    public Task SaveServiceKey(string service, string url, string key) => Call("save_service_key", new() { ["service"] = service, ["url"] = url, ["key"] = key });
    public Task OpenLink(string address) => Call("open_chat_link", new() { ["href"] = address });
    public Task<List<JsonNode>> ChatModels(string? url, string? model) => List("chat_models", new() { ["url"] = url, ["model"] = model });
    public Task<JsonNode?> OpenCodeModels(string url, bool force) => Call("opencode_models", new() { ["url"] = url, ["force"] = force });

    // Live study
    public Task<JsonNode?> StartSession(int id, string zh, string en, JsonNode config, ulong frames) =>
        Call("start_session", new() { ["id"] = id, ["zh"] = zh, ["en"] = en, ["config"] = config, ["frames"] = frames });
    public Task StopSession() => Call("stop_session");
    public Task Control(int id, int turn, string action, string value = "", JsonArray? attachments = null) =>
        Call("sensor_command", new() { ["id"] = id, ["turn"] = turn, ["action"] = action, ["value"] = value, ["attachments"] = attachments ?? [] });
    public Task<JsonNode?> Devices() => Call("list_devices");
    public Task<JsonNode?> CameraModes(string camera) => Call("list_camera_modes", new() { ["camera"] = camera });
    public Task ValidateWakeWords(string zh, string en, string custom) => Call("validate_wake_words", new() { ["zh"] = zh, ["en"] = en, ["custom"] = custom });
    public Task<JsonNode?> TrainWakeWord(int id, JsonNode request, ulong events) => Call("train_wake_word", new() { ["id"] = id, ["request"] = request, ["events"] = events });
    public Task CancelWakeTraining(int id) => Call("cancel_wake_training", new() { ["id"] = id });

    // Memory
    public Task<List<JsonNode>> Memories(string? type, string? query, string? project) => List("memory_list", new() { ["type"] = type, ["query"] = query, ["project_id"] = project });
    public Task UpdateMemory(string id, string text) => Call("memory_update", new() { ["id"] = id, ["text"] = text });
    public Task PinMemory(string id, bool pinned) => Call("memory_pin", new() { ["id"] = id, ["pinned"] = pinned });
    public Task DeleteMemory(string id) => Call("memory_delete", new() { ["id"] = id });
    public Task<bool> MemoryEnabled() => Fetch("memory_enabled", Shapes.Default.Boolean);
    public Task SetMemoryEnabled(bool enabled) => Call("set_memory_enabled", new() { ["enabled"] = enabled });
    public Task ClearMemory() => Call("memory_clear");
    public Task<string> ExportMemory(string format) => Fetch("memory_export", Shapes.Default.String, new() { ["format"] = format });
    public Task<string> SaveMemory(string format) => Fetch("memory_save", Shapes.Default.String, new() { ["format"] = format });
    public Task<List<JsonNode>> MemorySources(string id) => List("memory_sources", new() { ["id"] = id });
    public Task<JsonNode?> MemoryStats() => Call("memory_stats");
    public Task<JsonNode?> MemoryPoints() => Call("memory_points");
    public Task<ModelProgress> MemoryModel() => Fetch("memory_model_state", Shapes.Default.ModelProgress);
    public Task<string> PrepareMemoryModel() => Fetch("prepare_memory_model", Shapes.Default.String);

    // Files and storage
    public Task<List<JsonNode>> Files(string? kind, string? origin, string? project, string? chat, string? query, int offset, int limit) => List("list_files", new()
    {
        ["kind"] = kind, ["origin"] = origin, ["project_id"] = project, ["conversation_id"] = chat, ["query"] = query, ["offset"] = offset, ["limit"] = limit,
    });
    public Task<JsonNode?> OpenFile(string id, bool preview) => Call("open_file", new() { ["id"] = id, ["preview"] = preview });
    public Task<JsonNode?> Thumbnail(string id) => Call("file_thumbnail", new() { ["id"] = id });
    public Task OpenInSystem(string id) => Call("open_in_system", new() { ["id"] = id });
    public Task DeleteFile(string id) => Call("delete_file", new() { ["id"] = id });
    public Task DeleteFiles(IEnumerable<string> ids) => Call("delete_files", new() { ["ids"] = Json.Array(ids.Select(id => (JsonNode?)id)) });
    public Task<List<JsonNode>> CameraSessions(string? project, string? query, int offset, int limit) =>
        List("camera_sessions", new() { ["project_id"] = project, ["query"] = query, ["offset"] = offset, ["limit"] = limit });
    public Task<JsonNode?> StorageStats() => Call("storage_stats");
    public Task<JsonNode?> CheckStorage(long bytes) => Call("storage_check", new() { ["bytes"] = bytes });
    public Task SetStorageLimit(long bytes) => Call("set_storage_limit", new() { ["bytes"] = bytes });
    public Task<JsonNode?> StoragePlan(long? limit) => Call("storage_plan", new() { ["limit"] = limit });
    public Task<JsonNode?> CleanStorage(string token) => Call("storage_clean", new() { ["token"] = token });

    // Software updates
    public Task SetUpdateSettings(bool automatic, string source, string? skipped) =>
        Call("set_update_settings", new() { ["settings"] = new JsonObject { ["automatic"] = automatic, ["source"] = source, ["skipped"] = skipped } });
    public Task SkipUpdate(string version) => Call("skip_update_version", new() { ["version"] = version });
    public Task<JsonNode?> CheckUpdate(string? preferred) => Call("check_update", new() { ["preferred"] = preferred });
    public Task DownloadUpdate(string version) => Call("download_and_install_update", new() { ["version"] = version });
    public Task InstallUpdate() => Call("install_verified_update");
    public Task CancelUpdate() => Call("cancel_update");

    // Developer panel and diagnostics
    public Task<bool> SetDeveloperMode(bool enabled) => Fetch("set_developer_mode", Shapes.Default.Boolean, new() { ["enabled"] = enabled });
    public Task<List<JsonNode>> DeveloperTurns() => List("developer_turns");
    public Task DeveloperDemo() => Call("developer_demo");
    public Task<string> ExportDeveloperTurn(string turn) => Fetch("export_developer_turn", Shapes.Default.String, new() { ["turnId"] = turn });
    public Task<string> ExportDiagnostics(string settings) => Fetch("export_diagnostics", Shapes.Default.String, new() { ["settings"] = settings });
    public async void Log(string module, string message)
    {
        try { await Call("diag_log", new() { ["module"] = module, ["message"] = message }); } catch (BackendException) { }
    }

    private Task<List<JsonNode>> List(string command, JsonObject? arguments = null) => Fetch(command, Shapes.Default.ListJsonNode, arguments);
}
