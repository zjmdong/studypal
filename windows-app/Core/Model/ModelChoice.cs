using System.Text.Json.Nodes;
using static StudyPal.Language;

namespace StudyPal;

/// `Thinking` has the levels the student can choose from, "none" first, and is empty when there is
/// no choice. `Always` means that this model always thinks a little.
public sealed record ChatModel(string Id, string Name, bool Image, IReadOnlyList<string> Thinking, bool Always)
{
    public string Label => Name.StartsWith("deepseek-", StringComparison.Ordinal)
        ? string.Join(' ', Name.Split('-', StringSplitOptions.RemoveEmptyEntries).Skip(1).Select(part => char.ToUpperInvariant(part[0]) + part[1..]).Prepend("DeepSeek")) : Name;
    public bool Thinks => Thinking.Count > 0 || Always;
    public static ChatModel Read(JsonNode? json) => new(json.At("id").Text() ?? "", json.At("name").Text() ?? "", json.At("image").Flag() ?? false,
        [.. json.At("thinking").Items().Select(level => level.Text()).OfType<string>()], json.At("always").Flag() ?? false);
}

/// Model and thinking level of the open chat.
public sealed class ModelChoice
{
    private readonly Library library;
    private readonly Backend backend;
    private readonly Settings settings;
    private JsonObject saved = new() { ["model"] = "", ["effort"] = "none" };
    /// The backend found that thinking slows a live session down, and wants it said.
    private bool slowed;
    private int request;
    public IReadOnlyList<ChatModel> Models { get; private set; } = [];
    public event Action? Changed;
    /// Another model has to be chosen first.
    public event Action? Wanted;

    public ModelChoice(Library library, Backend backend, Settings settings)
    {
        (this.library, this.backend, this.settings) = (library, backend, settings);
        settings.Changed += key => { if (key == "apis") Load(); };
        backend.Listen(BackendEvent.ThinkingWarning, data =>
        {
            if (!library.Live || data.At("conversation_id").Text() != library.Current.Id || Effort == "none") return;
            slowed = true;
            Changed?.Invoke();
        });
    }
    public bool ShowsSlow => slowed && library.Live && Effort != "none";
    public void AnswerSlow(bool mute)
    {
        slowed = false;
        Changed?.Invoke();
        if (mute) library.Report(backend.MuteThinkingWarning(true));
    }
    public void Ask() => Wanted?.Invoke();
    /// A live session needs a model that can look at the page.
    public bool IsBlind(ChatModel model) => library.Live && !model.Image;

    public static readonly string[] Levels = ["none", "low", "high", "max"];
    private static readonly Dictionary<string, string> Names = new() { ["low"] = "低", ["high"] = "高", ["max"] = "最高" };
    private static readonly Dictionary<string, string> Hints = new() { ["none"] = "直接回答，最快", ["low"] = "先想一小会儿再回答", ["high"] = "想得更仔细，适合难题", ["max"] = "想得最久，留给特别难的题" };

    public ChatModel? Model => Models.FirstOrDefault(m => m.Id == saved.At("model").Text()) ?? Models.FirstOrDefault();
    public bool Adjustable => Model is { Thinking.Count: > 0 };
    public string Effort => saved.At("effort").Text() is { } level && Model?.Thinking.Contains(level) == true ? level : "none";
    /// The levels of the slider. Without a choice it shows the usual ones, switched off.
    public IReadOnlyList<string> Shown => Adjustable ? Model!.Thinking : Levels;
    public static string Short(string level) => Tr(Names.GetValueOrDefault(level) ?? level);
    public string LevelName(string level) => level == "none" ? Tr(Model?.Always == true ? "思考最少" : "思考关闭") : Tr("思考强度 {level}", ("level", Short(level)));
    public string Hint(string level) => Tr(!Adjustable ? "这个模型会按它自己的方式回答" : level == "none" && Model!.Always ? "这个模型总会先想一下，这里让它想得最少" : Hints.GetValueOrDefault(level) ?? "");

    /// Reads the models of the configured service and this chat's choice.
    public async void Load()
    {
        var (tag, chat) = (++request, library.Current.Id);
        await settings.Ready;
        var api = settings.Api("chat");
        try
        {
            var list = backend.ChatModels(api.Url, api.Model);
            var choice = library.Work.Add(() => backend.ChatSettings(chat));
            await Task.WhenAll(list, choice);
            if (tag != request || chat != library.Current.Id) return;
            Models = [.. list.Result.Select(ChatModel.Read)];
            saved = (choice.Result as JsonObject)?.Copy() ?? saved;
        }
        catch (BackendException)
        {
            if (tag != request) return;
            Models = [];
        }
        Changed?.Invoke();
    }
    /// Queued with the other database work, so the next question already uses it.
    public async Task Save(string? model = null, string? effort = null)
    {
        var (previous, chat) = (saved, library.Current.Id);
        var next = saved.Copy();
        if (model is not null) next["model"] = model;
        if (effort is not null) next["effort"] = effort;
        if (Json.Same(next, previous)) return;
        saved = next;
        Changed?.Invoke();
        try { await library.Work.Add(() => backend.SetChatSettings(chat, next.Copy())); }
        catch (BackendException error)
        {
            if (chat != library.Current.Id) return;
            saved = previous;
            Changed?.Invoke();
            library.Say(error);
        }
    }
    public void Choose(ChatModel model)
    {
        // The configured model is saved as empty, so it follows later changes in Settings.
        _ = Save(model.Id == Models.FirstOrDefault()?.Id ? "" : model.Id, model.Thinking.Contains(Effort) ? null : "none");
    }
    /// The chat may name a model that the service configured now does not have.
    public Task Settle() => saved.At("model").Text() is { Length: > 0 } id && Models.Count > 0 && Models.All(m => m.Id != id) ? Save("", Effort) : Task.CompletedTask;
}