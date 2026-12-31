using System.Text.Json.Nodes;
using static StudyPal.Language;

namespace StudyPal;

public sealed record MemoryNote(string Id, string Text, string? Type, bool Pinned, string? Scope, long CreatedAt)
{
    public string? Project => Scope?.StartsWith("project:", StringComparison.Ordinal) == true ? Scope[8..] : null;
    public static MemoryNote Read(JsonNode? json) => new(json.At("id").Text() ?? "", json.At("text").Text() ?? "", json.At("type").Text(), json.At("pinned").Flag() ?? false,
        json.At("scope").Text(), (long)(json.At("created_at").Number() ?? 0));
}
public sealed record MemoryStats(int? Conversations, int? Week, int? Vectors, int? Today, IReadOnlyList<int> Growth, double? SearchMs, double? Bytes);
/// One stored vector, in three dimensions from -1 to 1.
public readonly record struct CloudPoint(double X, double Y, double Z, bool Fresh);
public sealed record MemoryGroup(string Name, string? Note, IReadOnlyList<MemoryNote> Items);
/// A conversation a memory comes from, at its latest turn.
public sealed record MemorySource(ChatSummary Chat, string Anchor);

/// What StudyPal remembers about the student, and the state of its memory engine.
public sealed class Memories
{
    public static readonly (string Key, string Name)[] Types =
    [
        ("weakness", "容易卡住的地方"), ("strength", "已经掌握的"), ("preference", "喜欢的学习方式"), ("habit", "学习习惯"),
        ("goal", "目标"), ("profile", "基本情况"), ("event", "最近的事"), ("note", "其他"),
    ];
    public const int Days = 30, Limit = 120;
    private readonly Library library;
    private readonly Backend backend;
    private int ticket, visit;
    private string query = "", project = "";
    private string? editing;

    public bool Loaded { get; private set; }
    public IReadOnlyList<MemoryNote> Notes { get; private set; } = [];
    public IReadOnlyList<MemoryNote> Found { get; private set; } = [];
    public bool On { get; private set; } = true;
    public MemoryStats? Stats { get; private set; }
    public IReadOnlyList<CloudPoint> Points { get; private set; } = [];
    public ModelProgress? Model { get; private set; }
    public event Action? Changed;
    public Func<Choice, Task<bool>> Ask { get; set; } = _ => Task.FromResult(false);

    public Memories(Library library, Backend backend)
    {
        (this.library, this.backend) = (library, backend);
        backend.Listen(BackendEvent.MemoryModel, async data =>
        {
            var model = new ModelProgress
            {
                State = data.At("state").Text() ?? "", Received = (long)(data.At("received").Number() ?? 0), Total = (long)(data.At("total").Number() ?? 0), Error = data.At("error").Text(),
            };
            var ready = model.State == "ready" && Model?.State != "ready";
            Model = model;
            Changed?.Invoke();
            if (!ready) return;
            // Older memories get their vectors first.
            await Task.Delay(2000);
            await Recount();
        });
    }
    /// The memory whose text is being changed.
    public string? Editing
    {
        get => editing;
        set
        {
            if (editing == value) return;
            editing = value;
            Changed?.Invoke();
        }
    }
    public string Query
    {
        get => query;
        set
        {
            if (query == value) return;
            query = value;
            Search(200);
        }
    }
    /// Empty for every project.
    public string Project
    {
        get => project;
        set
        {
            if (project == value) return;
            project = value;
            Search();
        }
    }

    private static async Task<T?> Try<T>(Task<T> task) where T : class?
    {
        try { return await task; } catch (BackendException) { return null; }
    }
    public async Task Open()
    {
        var mine = ++visit;
        var (stats, points, model) = (Try(backend.MemoryStats()!), Try(backend.MemoryPoints()!), Try(backend.MemoryModel()));
        try
        {
            var list = await backend.Memories(null, null, null);
            var on = await backend.MemoryEnabled();
            await Task.WhenAll(stats, points, model);
            if (mine != visit) return;
            (Notes, On, Stats, Points, Model) = ([.. list.Select(MemoryNote.Read)], on, Read(stats.Result), Cloud(points.Result), model.Result);
        }
        catch (BackendException error)
        {
            if (mine != visit) return;
            library.Say(error);
        }
        if (project.Length > 0 && library.Project(project) is null) project = "";
        Loaded = true;
        Search();
    }
    private static MemoryStats? Read(JsonNode? json)
    {
        int? Whole(string key) => (int?)json.At(key).Number();
        return json is null ? null : new(Whole("conversations"), Whole("week"), Whole("vectors"), Whole("today"), [.. json.At("growth").Items().Select(n => (int)(n.Number() ?? 0))],
            json.At("search_ms").Number(), json.At("db_bytes").Number());
    }
    private static List<CloudPoint> Cloud(JsonNode? json)
    {
        List<CloudPoint> points = [];
        foreach (var point in json.At("points").Items())
        {
            if (point is JsonArray { Count: >= 4 } p && p[0].Number() is { } x && p[1].Number() is { } y && p[2].Number() is { } z) points.Add(new(x, y, z, p[3].Flag() ?? false));
        }
        return points;
    }
    /// Vectors need the downloaded model. The tour draws some of its own.
    internal void Pretend(IReadOnlyList<CloudPoint> points)
    {
        Points = points;
        Changed?.Invoke();
    }
    private async Task Recount()
    {
        if (library.Board != Board.Memory) return;
        var (stats, points) = (Try(backend.MemoryStats()!), Try(backend.MemoryPoints()!));
        await Task.WhenAll(stats, points);
        if (stats.Result is null || points.Result is null) return;
        (Stats, Points) = (Read(stats.Result), Cloud(points.Result));
        Changed?.Invoke();
    }
    private async void Search(int after = 0)
    {
        var (mine, words, place) = (++ticket, query.Trim(), project);
        if (words.Length == 0)
        {
            Found = place.Length == 0 ? Notes : [.. Notes.Where(note => note.Project == place)];
            Changed?.Invoke();
            return;
        }
        Changed?.Invoke();
        try
        {
            if (after > 0) await Task.Delay(after);
            if (mine != ticket) return;
            var rows = await backend.Memories(null, words, place.Length == 0 ? null : place);
            if (mine != ticket) return;
            Found = [.. rows.Select(MemoryNote.Read)];
            Changed?.Invoke();
        }
        catch (BackendException error) { if (mine == ticket) library.Say(error); }
    }
    /// The found memories by kind, those that are always used first.
    public IReadOnlyList<MemoryGroup> Groups
    {
        get
        {
            var known = Types.Select(type => type.Key).ToHashSet();
            List<MemoryGroup> groups = [new("置顶", "讲题时一定会用到", [.. Found.Where(note => note.Pinned)])];
            groups.AddRange(Types.Select(type => new MemoryGroup(type.Name, null, [.. Found.Where(note => !note.Pinned && (note.Type == type.Key || type.Key == "note" && !known.Contains(note.Type ?? "")))])));
            return [.. groups.Where(group => group.Items.Count > 0)];
        }
    }
    /// How many memories there were on each of the last 30 days.
    public IReadOnlyList<int> Growth
    {
        get
        {
            if (Stats?.Growth is { Count: Days } known) return known;
            var tomorrow = DateTime.Today.AddDays(1);
            return [.. Enumerable.Range(0, Days).Select(i =>
            {
                var end = new DateTimeOffset(tomorrow.AddDays(i - (Days - 1))).ToUnixTimeMilliseconds();
                return Notes.Count(note => note.CreatedAt < end);
            })];
        }
    }
    public int Week => Stats?.Week ?? Notes.Count(note => note.CreatedAt > Ids.Now() - 7 * 86_400_000L);

    /// Runs a command, then shows what is stored now, also after a failure.
    private async Task Change(Task command)
    {
        try { await command; } catch (BackendException error) { library.Say(error); }
        await Open();
    }
    public Task SetOn(bool on)
    {
        On = on;
        Changed?.Invoke();
        return Change(backend.SetMemoryEnabled(on));
    }
    public Task Pin(MemoryNote note) => Change(backend.PinMemory(note.Id, !note.Pinned));
    /// The editor stays open if the change could not be saved.
    public async Task Update(MemoryNote note, string text)
    {
        text = text.Trim();
        if (text.Length == 0) return;
        if (text != note.Text)
        {
            try { await backend.UpdateMemory(note.Id, text); }
            catch (BackendException error)
            {
                library.Say(error);
                return;
            }
        }
        var changed = text != note.Text;
        Editing = null;
        if (changed) await Open();
    }
    public async Task Remove(MemoryNote note)
    {
        if (await Ask(new(Tr("删除这条记忆？"), Tr("“{text}”删除后无法恢复，小派也不会再自动记下它。", ("text", note.Text)), Tr("删除"), Tr("取消"), Danger: true))) await Change(backend.DeleteMemory(note.Id));
    }
    public async Task Clear()
    {
        if (await Ask(new(Tr("清空全部 {n} 条记忆？", ("n", Notes.Count)), Tr("清空后无法恢复，对话和文件不受影响。想留一份的话，先导出再清空。"), Tr("全部清空"), Tr("取消"), Danger: true))) await Change(backend.ClearMemory());
    }
    public async Task Export(string format)
    {
        try { library.Say(Tr("已保存到“下载”文件夹：{name}", ("name", await backend.SaveMemory(format)))); } catch (BackendException error) { library.Say(error); }
    }
    public async void RetryModel()
    {
        try { await backend.PrepareMemoryModel(); } catch (BackendException) { /* The state of the model says it. */ }
    }

    /// One entry for each conversation. Null if they could not be read.
    public async Task<List<MemorySource>?> Sources(MemoryNote note)
    {
        List<JsonNode> rows;
        try { rows = await backend.MemorySources(note.Id); } catch (BackendException) { return null; }
        List<string> order = [];
        Dictionary<string, string> anchors = [];
        foreach (var row in rows)
        {
            if (row.At("conversation_id").Text() is not { } id || !library.Chats.ContainsKey(id)) continue;
            if (!anchors.ContainsKey(id)) order.Add(id);
            anchors[id] = row.At("anchor").Text() ?? "";
        }
        return [.. order.Select(id => new MemorySource(library.Chats[id], anchors[id]))];
    }
    public void Visit(MemorySource source) => library.Visit(source.Chat.Id, message => message.Id == source.Anchor || message.Anchor == source.Anchor);
}
