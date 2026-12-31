using System.Text.Json;
using System.Text.Json.Nodes;
using static StudyPal.Language;

namespace StudyPal;

/// Asks questions and follows the answer.
public sealed class Tutor
{
    private readonly Library library;
    private readonly Backend backend;
    private readonly Settings settings;
    private readonly SpeechPlayer player;
    /// The number of the last question, and of the one that is being answered, or 0. Whatever belongs
    /// to another one came too late.
    private int serial, job;
    private ulong? channel;
    private DateTime asked;
    private double endpoint;
    private double? firstText;
    private bool firstAudio = true;

    public string Status { get; private set; } = "";
    /// `Status` says why there is no answer.
    public bool Failed { get; private set; }
    /// True from sending a question until its answer is complete.
    public bool Pending { get; private set; }
    /// The reply of the running turn, once it has a first step or a first sentence.
    public ChatMessage? Reply { get; private set; }
    /// An answer is read aloud.
    public bool Speaking => player.Active;
    public event Action? Changed;

    public DiskSpace Space { get; }
    public Draft Draft { get; }
    public ModelChoice Models { get; }
    public ChatUsage Usage { get; }
    public Study Study { get; }
    internal SpeechPlayer Player => player;

    public Tutor(Library library, Backend backend, Settings settings, ISpeaker speaker)
    {
        (this.library, this.backend, this.settings) = (library, backend, settings);
        player = new(speaker);
        Space = new(library, backend);
        Draft = new(library, backend, Space, () => Pending);
        Models = new(library, backend, settings);
        Usage = new(library, backend, () => Pending);
        Study = new(this, library, backend, settings);
        player.Changed += () =>
        {
            Study.Speaking(player.Active);
            Notify();
        };
        Draft.Changed += Notify;
        library.Leaving += () =>
        {
            Study.End();
            Cancel();
            (Status, Failed) = ("", false);
            Draft.Clear();
        };
        library.Entered += Opened;
        library.StorageFull += Space.Refused;
        Space.Cleaned += () => library.Reload(() => Reply);
        settings.Changed += key => { if (key == "language") Usage.Load(keep: true); };
    }
    private void Notify() => Changed?.Invoke();
    public void Opened()
    {
        Models.Load();
        Usage.Load();
    }
    /// The send button stops the answer instead, unless there is something new to send.
    public bool Stops => Pending || Speaking && Draft.IsEmpty;
    public bool CanSend => !Pending && !Draft.Importing && !Draft.IsEmpty;

    public async void Send()
    {
        if (!CanSend) return;
        var files = Draft.Files.ToList();
        var question = Draft.Trimmed.Length == 0 ? Tr("请看一下我上传的材料。") : Draft.Trimmed;
        if (Models.Model is { Image: false } && files.Any(f => f.Images.Count > 0 && f.Text.Length == 0))
        {
            library.Say("这个模型看不了图，请先换一个再发送图片。");
            Models.Ask();
            return;
        }
        if (Study.Live)
        {
            Study.Ask(question, files);
            return;
        }
        Cancel();
        var (id, chat) = (++serial, library.Current);
        job = id;
        Clock(0);
        Draft.Clear();
        var sent = AddQuestion(question, files);
        SetStatus("正在思考");
        var events = backend.OpenChannel(packet => { if (job == id && packet.Json is { } e) Receive(e.At("kind").Text() ?? "", e.At("data")); });
        channel = events;
        try
        {
            await settings.Ready;
            await Models.Settle();
            await library.Work.Idle();
            if (job != id) return;
            // Files that did not fit into the storage are gone from the message by now.
            var kept = sent.Body.At("attachments").Items().Select(a => a.At("id").Text()).ToHashSet();
            await backend.Ask(new()
            {
                ["id"] = id, ["question"] = question, ["conversation_id"] = chat.Id, ["anchor"] = sent.Anchor ?? sent.Id, ["speak"] = settings.Speak,
                ["attachments"] = Json.Array(files.Where(f => kept.Contains(f.Id)).Select(Attachment)), ["options"] = settings.Options(),
            }, events);
        }
        catch (BackendException error) { if (job == id) Fail(error.Message); }
    }
    internal static JsonNode Attachment(FileData file) => new JsonObject { ["name"] = file.Name, ["images"] = Json.Array(file.Images.Select(i => (JsonNode?)i)), ["text"] = file.Text };
    /// Adds a question to the open chat. A spoken one brings the name of its turn.
    public ChatMessage AddQuestion(string question, IReadOnlyList<FileData> files, string? anchor = null)
    {
        var chat = library.Current;
        if (!chat.Named && !chat.Summary.HasUser) chat.Title = string.Concat(question.EnumerateRunes().Take(24));
        foreach (var file in files) library.Files[file.Id] = file;
        var message = new ChatMessage(new()
        {
            ["role"] = "user", ["text"] = question,
            ["attachments"] = Json.Array(files.Select(f => new JsonObject { ["id"] = f.Id, ["name"] = f.Name, ["camera"] = f.Camera ?? false })),
        }, anchor, anchor);
        Pending = true;
        chat.Add(message);
        library.Save();
        Notify();
        return message;
    }
    /// The question ended `ms` ago. Times of the reply count from there.
    internal void Clock(double ms) => (endpoint, asked) = (ms, DateTime.UtcNow.AddMilliseconds(-ms));
    private double Elapsed => (DateTime.UtcNow - asked).TotalMilliseconds;

    /// Sends a worksheet that comes with the app.
    public async void Start(StudyExample example) => await Begin(example, false);
    /// Another practice each time.
    public async void Practice(Store store) => await Begin(store["lastPractice"].Text() == "triangle" ? StudyExample.Slope : StudyExample.Triangle, true, store);
    private async Task Begin(StudyExample example, bool practice, Store? store = null)
    {
        if (Study.Live || !Draft.IsEmpty || !Draft.AcceptsFiles || library.Current.Messages.Count > 0) return;
        if (!File.Exists(example.Picture))
        {
            library.Say("示例题图未能打开，请再试一次。");
            return;
        }
        var chat = library.Current.Id;
        if (!await Draft.Add([new(await File.ReadAllBytesAsync(example.Picture), example.Name)]) || chat != library.Current.Id || Study.Live || Draft.Trimmed.Length > 0) return;
        if (practice) store!["lastPractice"] = example.Id;
        Draft.Text = example.Question;
        Send();
    }

    // The running turn

    /// Added with its first step or its first sentence.
    private ChatMessage Message()
    {
        if (Reply is { } known) return known;
        var message = new ChatMessage(new() { ["role"] = "assistant", ["text"] = "", ["timing"] = endpoint > 0 ? new JsonObject { ["end"] = (long)Math.Round(endpoint) } : new JsonObject() });
        (Pending, Reply) = (true, message);
        library.Current.Add(message);
        return message;
    }
    private void SetTiming(string key, double ms)
    {
        if (Reply?.Body.At("timing") is JsonObject timing) timing[key] = (long)Math.Round(ms, MidpointRounding.AwayFromZero);
    }
    private void SetStatus(string text, bool failed = false)
    {
        (Status, Failed) = (text, failed);
        Notify();
    }
    /// What a live session says about itself.
    internal void Say(string text, bool failed = false) => SetStatus(text, failed);
    /// A question is on its way.
    internal void Await()
    {
        Pending = true;
        Notify();
    }

    public void Receive(string kind, JsonNode? data)
    {
        switch (kind)
        {
            case "stage": SetStatus(data.At("text").Text() ?? ""); break;
            case "usage": Usage.Add(data); break;
            case "context": Usage.SetContext(data); break;
            case "reasoning" or "reasoning_done" or "tool_started" or "tool_finished": Note(kind, data); break;
            case "answer":
                var message = Message();
                message.SettleSteps(StepState.Done);
                firstText ??= data.At("ms").Number() ?? 0;
                SetTiming("caption", firstText.Value);
                message.Text += data.At("text").Text() ?? "";
                library.Save();
                Notify();
                break;
            case "audio":
                if (!Study.IsHeard) return;
                var delay = player.Play(data.At("data").Text() ?? "", settings.Emotion, settings.Rate, settings.Volume);
                if (!firstAudio) return;
                firstAudio = false;
                SetTiming("voice", Math.Max(data.At("ms").Number() ?? 0, Elapsed) + delay);
                SetStatus("小派正在讲解");
                break;
            case "complete":
                Reply?.SettleSteps();
                SetTiming("total", Elapsed);
                if (Reply is not null) library.Save();
                End();
                Usage.Finish();
                player.Finished(() =>
                {
                    if (Pending) return;
                    if (Study.Live) Study.Answered(); else SetStatus("");
                });
                break;
        }
    }
    private void Note(string kind, JsonNode? data)
    {
        var last = Reply?.Steps.LastOrDefault();
        var thinking = last is { IsThought: true, Runs: true } ? last : null;
        void Add(Step step)
        {
            var message = Message();
            message.AddStep(step);
            library.Save();
            Notify();
        }
        void Stored()
        {
            Reply?.StoreSteps();
            library.Save();
        }
        switch (kind)
        {
            case "reasoning":
                if (data.At("delta").Text() is not { Length: > 0 } delta) return;
                if (thinking is null)
                {
                    thinking = new(new() { ["type"] = "think", ["state"] = "run" }, live: true);
                    Add(thinking);
                }
                thinking.Append(delta);
                break;
            case "reasoning_done":
                if (thinking is null) return;
                thinking.End(StepState.Done, data.At("ms").Number());
                thinking.IsOpen = false;
                Stored();
                break;
            case "tool_started":
                thinking?.End(StepState.Done);
                var args = data.At("args");
                if (args is null && data.At("args_preview").Text() is { } preview) try { args = JsonNode.Parse(preview); } catch (JsonException) { }
                JsonObject record = new() { ["type"] = "tool", ["name"] = data.At("name")?.DeepClone(), ["state"] = "run" };
                if ((args.At("pages").Text() ?? (args.At("pages").Number() is { } page ? ((long)page).ToString() : null)) is { Length: > 0 } pages) record["args"] = new JsonObject { ["pages"] = pages };
                SetStatus("正在使用工具");
                Add(new(record, live: true) { Call = data.At("call_id").Text(), File = data.At("file").Text(), Query = args.At("query").Text() });
                break;
            default:
                if (Reply?.Steps.FirstOrDefault(s => !s.IsThought && s.Runs && s.Call == data.At("call_id").Text()) is not { } step) return;
                var error = data.At("error");
                step.End(data.At("ok").Flag() == true ? StepState.Done : error.At("code").Text() == "cancelled" ? StepState.Stop : StepState.Fail, data.At("ms").Number(), error);
                Stored();
                SetStatus("正在思考");
                break;
        }
    }
    /// `quiet` for what is no failure of StudyPal.
    internal void Fail(string message, bool quiet = false)
    {
        player.Stop();
        if (Reply is { Steps.Count: > 0 } reply)
        {
            reply.SettleSteps();
            library.Save();
        }
        End();
        SetStatus(message, failed: !quiet);
    }
    private void End()
    {
        if (channel is { } open) backend.CloseChannel(open);
        (job, channel, firstText, firstAudio, endpoint) = (0, null, null, true, 0);
        var reply = Reply;
        (Reply, Pending) = (null, false);
        reply?.Refresh();
        Notify();
    }
    /// Drops the running turn. What it has said so far stays.
    public void Cancel()
    {
        if (job != 0) _ = Quiet(backend.CancelAsk(job));
        player.Stop();
        if (Reply is { } cut)
        {
            cut.SettleSteps();
            library.Save();
        }
        End();
    }
    private static async Task Quiet(Task task)
    {
        try { await task; } catch (BackendException) { }
    }
    /// Stops the answer, or reading it aloud.
    public void Stop()
    {
        if (!Pending && !Speaking) return;
        if (Study.Live) Study.StopAnswer();
        Cancel();
        Usage.Finish(stopped: true);
        library.Save();
        SetStatus(Study.Live ? "已停止回答，可以继续提问" : "已停止回答");
    }
    /// Reads the thinking text and file names of a reopened reply. If the database has the thinking of
    /// a turn only in one piece, it is cut up. When reading fails, opening a step tries again.
    public async Task LoadSteps(ChatMessage message)
    {
        if (message.Anchor is not { } anchor || message.LoadingSteps || message.Steps.All(s => s.Live || s.Loaded)) return;
        message.LoadingSteps = true;
        var (steps, failed) = (message.Steps, false);
        try
        {
            var rows = await backend.TurnSteps(anchor);
            if (rows.Count == steps.Count)
            {
                foreach (var (step, row) in steps.Zip(rows).Where(p => !p.First.Live))
                {
                    step.Fill(row.At("text").Text() ?? "");
                    (step.File, step.Query) = (row.At("file").Text(), row.At("args").At("query").Text());
                }
            }
            else if (steps.Where(s => s.IsThought).ToList() is { Count: > 0 } thoughts)
            {
                var text = (await backend.TurnReasoning(anchor)).At("text").Text() ?? "";
                foreach (var (step, part) in thoughts.Zip(Step.Cut(text, [.. thoughts.Select(t => t.Size)]))) if (!step.Live) step.Fill(part);
            }
        }
        catch (BackendException) { failed = true; }
        finally { message.LoadingSteps = false; }
        foreach (var step in steps) step.Settled(failed);
    }
}