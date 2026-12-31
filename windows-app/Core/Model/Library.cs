using System.Globalization;
using System.Text.Json;
using System.Text.Json.Nodes;
using static StudyPal.Language;

namespace StudyPal;

public sealed record Toast(string Text, string Label, Action? Action);

/// What the detail side of the window shows.
public enum Board { Chat, Memory, Files }

/// Projects and conversations, and the one that is open.
public sealed class Library
{
    private readonly Backend backend;
    private readonly Store store;
    private readonly HashSet<string> folded;
    private int visit;
    private Board board;

    public IReadOnlyList<Project> Projects { get; private set; } = [];
    private Dictionary<string, ChatSummary> chats = [];
    public IReadOnlyDictionary<string, ChatSummary> Chats => chats;
    public Chat Current { get; private set; } = new(null);
    public bool Loaded { get; private set; }
    public Toast? Toast { get; private set; }
    /// The message to bring into view.
    public string? Target { get; set; }
    public Board Board
    {
        get => board;
        set
        {
            if (board == value) return;
            board = value;
            Changed?.Invoke();
        }
    }
    public WorkQueue Work { get; } = new();
    /// Files of messages that are not saved yet, by id.
    public Dictionary<string, FileData> Files { get; } = [];
    /// Small values kept between launches.
    public Store Store => store;
    /// A live session writes into the open conversation.
    public bool Live { get; set; }

    /// Stops whatever runs for the open conversation before another one opens.
    public event Action? Leaving;
    public event Action? Entered;
    public event Action? StorageFull;
    /// Projects, conversations, folding, or what is shown.
    public event Action? Changed;
    public event Action? Toasted;

    /// Draws the formulas of a conversation before it appears, so that nothing jumps.
    public Func<IEnumerable<string>, Task> Prepare { get; set; } = _ => Task.CompletedTask;

    public Library(Backend backend, Store store)
    {
        this.backend = backend;
        this.store = store;
        folded = [.. store["foldedProjects"].Items().Select(id => id.Text()).OfType<string>()];
    }

    public Project? DefaultProject => Projects.FirstOrDefault(p => p.IsDefault);
    public Project? Project(string? id) => Projects.FirstOrDefault(p => p.Id == id);
    /// A chat that is not saved yet belongs to the project it was started in.
    public Project? Owner(ChatSummary chat) => Project(chat.ProjectId) ?? DefaultProject;
    public string Name(Project project) => project.IsDefault ? Tr("默认项目") : project.Name;
    public string Title(ChatSummary chat) => !chat.Named && !chat.HasUser && chat.Title is "新对话" or "纸上学习" ? Tr(chat.Title) : chat.Title.ReplaceLineEndings(" ");
    public IEnumerable<ChatSummary> ChatsIn(Project project) => Newest(chats.Values.Where(chat => Owner(chat)?.Id == project.Id));
    private static IEnumerable<ChatSummary> Newest(IEnumerable<ChatSummary> some) => some.OrderByDescending(c => c.Updated).ThenByDescending(c => c.Id, StringComparer.Ordinal);
    /// Conversations whose title has every word of `query`, newest first.
    public IEnumerable<ChatSummary> Search(string query)
    {
        var words = query.Split((char[]?)null, StringSplitOptions.RemoveEmptyEntries);
        const CompareOptions loose = CompareOptions.IgnoreCase | CompareOptions.IgnoreNonSpace | CompareOptions.IgnoreWidth | CompareOptions.IgnoreKanaType;
        return Newest(chats.Values.Where(chat => words.All(word => CultureInfo.CurrentCulture.CompareInfo.IndexOf(Title(chat), word, loose) >= 0)));
    }
    /// The open conversation, when it is what the window shows and the sidebar has it.
    public string? ShownChat => Board == Board.Chat && chats.ContainsKey(Current.Id) ? Current.Id : null;

    public void Say(string text, string label = "撤销", Action? action = null)
    {
        Toast = new(text, label, action);
        Toasted?.Invoke();
    }
    public void Say(Exception error) => Say(UiError(error));
    public void Hush()
    {
        Toast = null;
        Toasted?.Invoke();
    }
    /// Shows a failure of `task` as a toast.
    public async void Report(Task task, Action? done = null)
    {
        try { await task; } catch (Exception error) { Say(error); }
        done?.Invoke();
    }

    public void Load() => Report(Work.Add(Refresh), () =>
    {
        Loaded = true;
        Changed?.Invoke();
    });
    private async Task Refresh()
    {
        var (list, owners) = (backend.Conversations(), backend.Projects());
        await Task.WhenAll(list, owners);
        Projects = owners.Result;
        chats = list.Result.ToDictionary(chat => chat.Id);
        if (!Current.IsSaved && Current.Messages.Count > 0) chats[Current.Id] = Current.Summary;
        if (chats.TryGetValue(Current.Id, out var mine)) Current.ProjectId = mine.ProjectId;
        Changed?.Invoke();
    }

    // Conversations

    /// Saves the open conversation: only new messages and the reply that is still growing.
    public void Save()
    {
        var (chat, live) = (Current, Live);
        if (chat.IsGone) return;
        chat.Updated = Ids.Now();
        chat.Collect();
        // An answer is saved with every sentence. The sidebar only needs to know about real changes.
        var known = chats.GetValueOrDefault(chat.Id);
        if (known is not null && chat.Updated - known.Updated < 60_000) known = known with { Updated = chat.Updated };
        if (known != chat.Summary)
        {
            chats[chat.Id] = chat.Summary;
            Changed?.Invoke();
        }
        Report(Work.Add(() => Write(chat, live)));
    }
    /// Reads the open conversation again after files were deleted from it.
    public void Reload(Func<ChatMessage?> reply)
    {
        var chat = Current;
        if (chat.IsSaved) Report(Work.Add(async () => chat.Merge(await backend.Conversation(chat.Id), reply())));
    }
    private static IEnumerable<string> Attached(MessageRow row) => row.Message.At("attachments").Items().Select(file => file.At("id").Text()).OfType<string>();
    private async Task Write(Chat chat, bool live)
    {
        var rows = chat.Changes;
        var sent = rows.SelectMany(Attached).Where(Files.ContainsKey).Select(id => Files[id]).ToList();
        JsonObject data = new()
        {
            ["id"] = chat.Id, ["title"] = chat.Title, ["named"] = chat.Named, ["updated"] = chat.Updated, ["live"] = live, ["create"] = !chat.IsSaved,
            ["changes"] = Json.Array(rows.Select(row => new JsonObject { ["id"] = row.Id, ["anchor"] = row.Anchor, ["message"] = row.Message.Copy() })),
            ["files"] = Json.Array(sent.Select(file => JsonSerializer.SerializeToNode(file, Shapes.Default.FileData))),
        };
        if (!chat.IsSaved && chat.ProjectId is { } project) data["project_id"] = project;
        var refused = false;
        try { await backend.SaveConversation(data); }
        catch (BackendException error) when (error.Code == "storage_full")
        {
            // The text is stored, and so are the photos of a running session. Drop only what the
            // database did not take, so that a later save does not bring it back.
            var kept = (await backend.Conversation(chat.Id)).SelectMany(Attached).ToHashSet();
            chat.LeaveOut(sent.Select(file => file.Id).Where(id => !kept.Contains(id)).ToHashSet());
            refused = true;
        }
        chat.IsSaved = true;
        chat.Settle(rows);
        foreach (var file in sent) Files.Remove(file.Id);
        if (refused) StorageFull?.Invoke();
    }

    public void NewChat(string? project = null) => Open(null, project ?? Current.ProjectId);
    public void Open(string? id, string? project = null)
    {
        var mine = ++visit;
        if (id == Current.Id)
        {
            Board = Board.Chat;
            return;
        }
        if (id is null)
        {
            Show(new Chat(Project(project)?.Archived == true ? null : project));
            return;
        }
        Report(Work.Add(async () =>
        {
            if (!chats.TryGetValue(id, out var summary)) return;
            var chat = new Chat(summary, await backend.Conversation(id));
            await Prepare(chat.Messages.Where(m => m.Role != "event").Select(m => m.ShownText));
            // Another conversation was asked for meanwhile, or this one was deleted.
            if (mine == visit && chats.ContainsKey(id)) Show(chat);
        }));
    }
    /// Opens a conversation at the first message that `find` accepts.
    public void Visit(string id, Func<ChatMessage, bool> find)
    {
        if (!chats.TryGetValue(id, out var chat))
        {
            Say(Tr("这个对话已经删除了"));
            return;
        }
        if (Owner(chat) is { Archived: true } project)
        {
            Say(Tr("这个对话在已归档的「{name}」里", ("name", project.Name)), "恢复并打开", () => Archive(project, false, () => Visit(id, find)));
            return;
        }
        Open(id);
        var mine = visit;
        Work.Add(() =>
        {
            if (mine != visit || Current.Id != id) return Task.CompletedTask;
            Target = Current.Messages.FirstOrDefault(find)?.Id;
            Changed?.Invoke();
            return Task.CompletedTask;
        });
    }
    private void Show(Chat chat)
    {
        var finished = Current;
        Leaving?.Invoke();
        // Queued after the last save of the conversation that closes.
        if (finished.IsSaved) Work.Add(() => backend.FinishMemory(finished.Id));
        Current = chat;
        board = Board.Chat;
        Entered?.Invoke();
        Changed?.Invoke();
    }

    /// Returns what went wrong, or null.
    public async Task<string?> Rename(string id, string title)
    {
        var updated = Ids.Now();
        try { await Work.Add(() => backend.RenameConversation(id, title, updated)); } catch (Exception) { return "保存失败，请重试。"; }
        if (chats.TryGetValue(id, out var chat)) chats[id] = chat with { Title = title, Named = true, Updated = updated };
        if (Current.Id == id) (Current.Title, Current.Named, Current.Updated) = (title, true, updated);
        Changed?.Invoke();
        return null;
    }
    public async Task Delete(string id)
    {
        try { await Work.Add(() => backend.DeleteConversation(id)); }
        catch (Exception)
        {
            Say(Tr("删除失败，请重试。"));
            return;
        }
        chats.Remove(id);
        if (Current.Id == id)
        {
            Current.IsGone = true;
            Leaving?.Invoke();
            visit++;
            Current = new Chat(Current.ProjectId);
            Entered?.Invoke();
        }
        Changed?.Invoke();
    }
    public async Task Move(string id, string target, bool undoing = false)
    {
        if (!chats.TryGetValue(id, out var chat) || Owner(chat) is not { } from || Project(target) is not { } to || from.Id == target) return;
        try { await Work.Add(() => backend.MoveConversation(id, target)); }
        catch (Exception error)
        {
            Say(error);
            return;
        }
        if (chats.TryGetValue(id, out chat)) chats[id] = chat with { ProjectId = target };
        if (Current.Id == id) Current.ProjectId = target;
        SetFolded(target, false);
        Changed?.Invoke();
        if (undoing) return;
        Say(to.IsDefault ? Tr("已移出「{name}」", ("name", Name(from))) : Tr("已移到「{name}」", ("name", to.Name)), action: () => _ = Move(id, from.Id, undoing: true));
    }

    // Projects

    public bool IsFolded(string id) => folded.Contains(id);
    public void SetFolded(string id, bool fold)
    {
        if (!(fold ? folded.Add(id) : folded.Remove(id))) return;
        store["foldedProjects"] = Json.Array(folded.Where(known => Project(known) is not null).Order(StringComparer.Ordinal).Select(known => (JsonNode?)known));
        Changed?.Invoke();
    }
    private bool Taken(string text, string? except = null) => Projects.Any(p => p.Id != except && (p.Name == text || Name(p) == text));
    /// `moving`, if given, moves into the new project. Returns what went wrong, or null.
    public async Task<string?> CreateProject(string name, string? moving = null)
    {
        if (Taken(name)) return "已有同名项目。";
        try
        {
            var id = await Work.Add(() => backend.CreateProject(name));
            await Work.Add(Refresh);
            if (moving is not null) _ = Move(moving, id);
            return null;
        }
        catch (Exception error) { return error.Message; }
    }
    public async Task<string?> RenameProject(string id, string name)
    {
        if (Taken(name, id)) return "已有同名项目。";
        try
        {
            await Work.Add(() => backend.RenameProject(id, name));
            await Work.Add(Refresh);
            return null;
        }
        catch (Exception error) { return error.Message; }
    }
    public async void Archive(Project project, bool archived, Action? done = null)
    {
        // An unsaved chat cannot start in an archived project.
        if (archived && Current.ProjectId == project.Id && !chats.ContainsKey(Current.Id)) Current.ProjectId = null;
        try
        {
            await Work.Add(() => backend.ArchiveProject(project.Id, archived));
            await Work.Add(Refresh);
        }
        catch (Exception error)
        {
            Say(error);
            return;
        }
        if (archived) Say(Tr("「{name}」已归档，里面的对话还在", ("name", project.Name)), action: () => Archive(project, false));
        else Say(Tr("「{name}」已恢复", ("name", project.Name)));
        done?.Invoke();
    }
}
