using System.Text.Json;
using System.Text.Json.Nodes;
using System.Text.Json.Serialization.Metadata;

namespace StudyPal;

/// An error from a command: the backend's own Chinese sentence, and a code for a few of them.
public sealed class BackendException(JsonNode? value)
    : Exception(value.Text() ?? value.At("message").Text() ?? "操作失败，请重试。")
{
    public string? Code { get; } = value.At("code").Text();
}

/// Everything the backend reports on its own.
public enum BackendEvent
{
    Tutor, ConversationChanged, MemoryModel, StorageState, BackgroundUsage, Compaction, ThinkingWarning, DeveloperTurn, UpdateProgress, Restart,
}

/// One message of a channel: JSON, or the bytes of a picture.
public readonly record struct Packet(JsonNode? Json, byte[]? Bytes);

/// Calls into the backend. Replies, events and channel data all pass through the queue of the
/// thread that called `Start`, so they arrive in the order the backend sent them.
public sealed partial class Backend(ITransport transport)
{
    private static readonly Dictionary<string, BackendEvent> Names = new()
    {
        ["tutor"] = BackendEvent.Tutor, ["conversation-changed"] = BackendEvent.ConversationChanged, ["memory_model"] = BackendEvent.MemoryModel,
        ["storage_state"] = BackendEvent.StorageState, ["background_usage"] = BackendEvent.BackgroundUsage, ["compaction"] = BackendEvent.Compaction,
        ["thinking_warning"] = BackendEvent.ThinkingWarning, ["developer-turn"] = BackendEvent.DeveloperTurn,
        ["update-progress"] = BackendEvent.UpdateProgress, ["restart"] = BackendEvent.Restart,
    };
    private ulong next;
    private readonly Dictionary<ulong, TaskCompletionSource<JsonNode?>> replies = [];
    private readonly Dictionary<ulong, Action<Packet>> channels = [];
    private readonly Dictionary<BackendEvent, List<Action<JsonNode?>>> listeners = [];

    public void Start(string identifier, string version)
    {
        var queue = SynchronizationContext.Current ?? throw new InvalidOperationException("The backend needs a thread with a queue.");
        transport.Start(identifier, version, (kind, id, bytes) => queue.Post(_ => Receive(kind, id, bytes), null));
    }
    public Task Stop() => Task.Run(transport.Stop);

    private void Receive(PacketKind kind, ulong id, byte[] bytes)
    {
        if (kind == PacketKind.Bytes)
        {
            if (channels.TryGetValue(id, out var raw)) raw(new(null, bytes));
            return;
        }
        var value = JsonNode.Parse(bytes);
        switch (kind)
        {
            case PacketKind.Reply:
                if (replies.Remove(id, out var reply)) reply.SetResult(value);
                break;
            case PacketKind.Failed:
                if (replies.Remove(id, out var failed)) failed.SetException(new BackendException(value));
                break;
            case PacketKind.Event:
                if (value.At("event").Text() is { } name && Names.TryGetValue(name, out var known) && listeners.TryGetValue(known, out var list))
                    foreach (var listener in list.ToArray()) listener(value.At("payload"));
                break;
            default:
                if (channels.TryGetValue(id, out var channel)) channel(new(value, null));
                break;
        }
    }

    public void Listen(BackendEvent kind, Action<JsonNode?> work)
    {
        if (!listeners.TryGetValue(kind, out var list)) listeners[kind] = list = [];
        list.Add(work);
    }

    /// A one-way stream from a running command. Close it when the command's work is over.
    public ulong OpenChannel(Action<Packet> work)
    {
        channels[++next] = work;
        return next;
    }
    public void CloseChannel(ulong id) => channels.Remove(id);

    public Task<JsonNode?> Call(string command, JsonObject? arguments = null)
    {
        var reply = new TaskCompletionSource<JsonNode?>();
        var id = ++next;
        replies[id] = reply;
        transport.Invoke(id, command, Json.Write(arguments ?? []));
        return reply.Task;
    }
    private async Task<T> Fetch<T>(string command, JsonTypeInfo<T> shape, JsonObject? arguments = null) => (await Call(command, arguments)).Deserialize(shape)!;
}
