using System.Text.Json.Nodes;
using static StudyPal.Language;

namespace StudyPal;

/// One stored message. `Body` keeps every saved field, also ones this version does not show.
public sealed class ChatMessage
{
    public string Id { get; }
    public string? Anchor { get; set; }
    public JsonObject Body { get; private set; }
    /// What the database already has, or will have once the queued save is done.
    internal JsonObject? Saved { get; set; }
    public event Action? Changed;

    public ChatMessage(JsonObject body, string? id = null, string? anchor = null, bool saved = false)
    {
        Id = id ?? Ids.New();
        Anchor = anchor;
        Body = body;
        Saved = saved ? body.Copy() : null;
        steps = [.. body.At("steps").Items().OfType<JsonObject>().Select(record => new Step(record.Copy()))];
    }
    /// Thinking and tool calls of a reply, in the order they happened.
    private readonly List<Step> steps;
    public IReadOnlyList<Step> Steps => steps;
    internal bool LoadingSteps { get; set; }
    internal void AddStep(Step step)
    {
        steps.Add(step);
        StoreSteps();
    }
    internal void StoreSteps() => Set("steps", Json.Array(steps.Select(step => step.Record.Copy())));
    /// The turn ended. Whatever still runs was cut off, unless the answer already started.
    internal void SettleSteps(StepState state = StepState.Stop)
    {
        var open = steps.Where(step => step.Runs).ToList();
        if (open.Count == 0) return;
        foreach (var step in open) step.End(state);
        StoreSteps();
    }
    /// It is not the running reply any more.
    internal void Refresh() => Changed?.Invoke();
    public string Role => Body.At("role").Text() ?? "";
    public string Text
    {
        get => Body.At("text").Text() ?? "";
        set => Set("text", value);
    }
    public string ShownText => Body.At("attachment_deleted").Flag() == true ? (Text.Length == 0 ? "" : Text + "\n") + Tr("附件已删除") : Text;

    public void Set(string key, JsonNode? value)
    {
        Body[key] = value;
        Changed?.Invoke();
    }
    internal void Replace(JsonObject body)
    {
        Body = body;
        Changed?.Invoke();
    }
}

public static class Ids
{
    public static string New() => Guid.NewGuid().ToString();
    public static long Now() => DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
}

/// A conversation that is open, saved or not.
public sealed class Chat
{
    public string Id { get; }
    public string Title { get; set; }
    public string? ProjectId { get; set; }
    public bool Named { get; set; }
    public long Updated { get; set; } = Ids.Now();
    /// True once the conversation exists in the database.
    public bool IsSaved { get; internal set; }
    /// Deleted while it was open. Nothing may save it again.
    public bool IsGone { get; internal set; }
    public IReadOnlyList<ChatMessage> Messages => messages;
    /// The list of messages changed. Each message tells about its own text.
    public event Action? Changed;

    private List<ChatMessage> messages = [];
    private int counted;
    private readonly Dictionary<string, MessageRow> dirty = [];
    private readonly List<string> order = [];

    public Chat(string? project)
    {
        Id = Ids.New();
        Title = "新对话";
        ProjectId = project;
    }
    public Chat(ChatSummary summary, IEnumerable<MessageRow> rows)
    {
        Id = summary.Id;
        Title = summary.Title;
        Named = summary.Named;
        Updated = summary.Updated;
        ProjectId = summary.ProjectId;
        messages = [.. rows.Select(Stored)];
        counted = messages.Count;
        IsSaved = true;
    }
    private static ChatMessage Stored(MessageRow row) => new(row.Message, row.Id, row.Anchor, saved: true);

    public void Add(params IEnumerable<ChatMessage> more)
    {
        messages.AddRange(more);
        Changed?.Invoke();
    }
    public ChatSummary Summary => new() { Id = Id, ProjectId = ProjectId, Title = Title, Updated = Updated, Named = Named, HasUser = messages.Any(m => m.Role == "user") };

    /// Collects what changed since the last save: new messages, and the last reply as it grows.
    public void Collect()
    {
        for (var i = Math.Max(0, counted - 1); i < messages.Count; i++)
        {
            var message = messages[i];
            if (message.Saved is not null && Json.Same(message.Saved, message.Body)) continue;
            var previous = i > 0 ? messages[i - 1].Anchor : null;
            message.Anchor ??= message.Role == "user" ? message.Id : previous ?? message.Id;
            message.Saved = message.Body.Copy();
            if (!dirty.ContainsKey(message.Id)) order.Add(message.Id);
            dirty[message.Id] = new() { Id = message.Id, Anchor = message.Anchor, Message = message.Saved };
        }
        counted = messages.Count;
    }
    public List<MessageRow> Changes => [.. order.Where(dirty.ContainsKey).Select(id => dirty[id])];
    /// Forgets saved rows, except those that changed again meanwhile.
    public void Settle(IEnumerable<MessageRow> rows)
    {
        foreach (var row in rows)
            if (dirty.TryGetValue(row.Id, out var mine) && Json.Same(mine.Message, row.Message)) dirty.Remove(row.Id);
        order.RemoveAll(id => !dirty.ContainsKey(id));
    }
    /// Takes over what the database has now, after files were deleted there. A reply that is still
    /// growing and changes that are not saved yet stay.
    public void Merge(IEnumerable<MessageRow> rows, ChatMessage? reply)
    {
        var known = messages.ToDictionary(m => m.Id);
        List<ChatMessage> next = [];
        foreach (var row in rows)
            next.Add(known.Remove(row.Id, out var mine) && (mine == reply || dirty.ContainsKey(row.Id) || Json.Same(mine.Body, row.Message)) ? mine : Stored(row));
        next.AddRange(messages.Where(m => known.ContainsKey(m.Id)));
        messages = next;
        counted = messages.Count;
        Changed?.Invoke();
    }
    /// Takes files that could not be stored out of the messages.
    public void LeaveOut(IReadOnlySet<string> files)
    {
        JsonObject? Strip(JsonObject body)
        {
            if (body.At("attachments") is not JsonArray list || !list.Any(Refused)) return null;
            var next = body.Copy();
            next["attachments"] = Json.Array(list.Where(file => !Refused(file)).Select(file => file?.DeepClone()));
            return next;
        }
        bool Refused(JsonNode? file) => files.Contains(file.At("id").Text() ?? "");
        foreach (var (id, row) in dirty.ToArray())
            if (Strip(row.Message) is { } rest) dirty[id] = row with { Message = rest };
        foreach (var message in messages)
        {
            if (Strip(message.Body) is not { } rest) continue;
            message.Saved = rest.Copy();
            message.Replace(rest);
        }
    }
}
