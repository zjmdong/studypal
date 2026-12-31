using System.Text.Json.Nodes;
using static StudyPal.Language;

namespace StudyPal;

public enum SettingsPage { General, Chat, Voice, Api, Storage, Updates, About }

/// Something to agree to before it happens. Without `Cancel` it only tells.
public sealed record Choice(string Title, string Detail, string Ok, string? Cancel = null, bool Danger = false);

public sealed record CameraMode(string Size, double? Rate)
{
    public const string Usual = "1920x1080";
    public string Label => Size.Replace("x", " × ") + (Rate is { } rate ? $" · {Math.Round(rate, MidpointRounding.AwayFromZero)} fps" : "") + (Size == Usual ? Tr("（默认）") : "");
}

/// The settings dialog. Every change is checked, saved and applied by itself. What cannot be
/// saved yet stays in its field, with a note; the setting keeps its last good value.
public sealed class SettingsDraft
{
    private readonly Settings settings;
    private readonly Backend backend;
    private readonly DiskSpace space;
    private readonly SpeechPlayer player;

    /// The page shown, or null while the dialog is closed.
    public SettingsPage? Page { get; private set; }
    public Prefs Values { get; private set; }
    /// chat, asr or tts
    public string Service { get; private set; } = "chat";
    /// What the field for the key shows. A saved key is only named by dots, in `Dots`, until it is revealed.
    public string Key { get; private set; } = "";
    public string Dots { get; private set; } = "";
    public bool Revealed { get; private set; }
    /// Says that the settings are saved, for a moment, or what is wrong, until it is right.
    public string Note { get; private set; } = "";
    public bool Wrong { get; private set; }
    /// Everything in the dialog is stored.
    public bool Saved { get; private set; }
    public bool Saving { get; private set; }
    public string ApiFeedback { get; private set; } = "";
    public string VoiceFeedback { get; private set; } = "";
    public IReadOnlyList<ChatModel> GoModels { get; private set; } = [];
    public string GoNote { get; private set; } = "";
    public bool CustomVoice { get; private set; }
    /// Names by "camera" and "microphone", kept for the next time the dialog opens.
    public IReadOnlyDictionary<string, IReadOnlyList<string>> Devices { get; private set; } = new Dictionary<string, IReadOnlyList<string>>();
    public IReadOnlyList<CameraMode> CameraModes { get; private set; } = [];
    /// What the model gets, in one piece.
    public string FullPrompt { get; private set; } = "";
    public double Limit { get; private set; }
    public WakeTraining? Training { get; private set; }
    private string trainingNote = "";
    public bool Exporting { get; private set; }

    /// Something the dialog shows is different.
    public event Action? Changed;
    /// The settings before the save, and whether a key was typed.
    public event Action<Prefs, bool>? Stored;
    public event Action? Closed;
    /// The dialog closed with something in it that cannot be saved.
    public event Action<string>? Unsaved;
    /// Shows a question. True for yes.
    public Func<Choice, Task<bool>> Ask { get; set; } = _ => Task.FromResult(false);
    /// Lets go of the devices for a training, and gives back the work that takes them again.
    public Func<Task<Action>> PauseStudy { get; set; } = () => Task.FromResult<Action>(() => { });
    private Action resume = () => { };

    /// Keys typed since the dialog opened, and those of them that are stored.
    private readonly Dictionary<string, string> keys = [], storedKeys = [];
    private sealed record Job(Prefs Next, Dictionary<string, string> Keys, string? Problem, bool Ended);
    private Job? queued;
    /// The wake word the person was already asked to train.
    private string askedWake = "";
    private int waiting, fading, request, keyRequest, goRequest, deviceRequest, modeRequest, promptRequest;

    public SettingsDraft(Settings settings, Backend backend, DiskSpace space, ISpeaker speaker)
    {
        (this.settings, this.backend, this.space, player, Values) = (settings, backend, space, new(speaker), settings.All.Copy());
        space.Changed += Tell;
    }
    private void Tell()
    {
        if (Page is not null) Changed?.Invoke();
    }

    public async Task Open(SettingsPage page = SettingsPage.General)
    {
        await settings.Ready;
        if (Page is not null)
        {
            Show(page);
            return;
        }
        Values = settings.All.Copy();
        if (Values["nickname"] == "本地用户") Values["nickname"] = "";
        keys.Clear();
        storedKeys.Clear();
        askedWake = Values["customWake"];
        (Note, Wrong, Saved, ApiFeedback, VoiceFeedback, trainingNote, Service) = ("", false, false, "", "", "", "chat");
        CustomVoice = Values["voice"].Length > 0 && Providers.Voices(Values.Api("tts")).All(voice => voice.Id != Values["voice"]);
        Limit = space.Stats?.Limit ?? 0;
        Page = page;
        ShowKey();
        LoadDevices();
        LoadCameraModes();
        UpdatePrompt();
        Tell();
        await space.Load();
        if (Limit == 0) Limit = space.Stats?.Limit ?? 0;
        Tell();
    }
    public void Show(SettingsPage page)
    {
        if (Page is null || Page == page) return;
        Page = page;
        Save();
        Tell();
    }
    public void Close()
    {
        if (Page is null) return;
        Page = null;
        Save();
        if (Wrong && Note.Length > 0) Unsaved?.Invoke(Note);
        EndTraining();
        request++; keyRequest++; goRequest++; deviceRequest++; modeRequest++; promptRequest++;
        keys.Clear();
        storedKeys.Clear();
        (Key, Dots) = ("", "");
        player.Stop();
        Closed?.Invoke();
    }

    // Changing

    /// `typing` is for what arrives bit by bit, from the keyboard or a slider.
    public void Change(Action<Prefs> change, bool typing = false)
    {
        if (Page is null) return;
        var before = Values;
        Values = Values.Copy();
        change(Values);
        if (Values.Same(before)) return;
        SaveSoon(typing);
        if (new[] { "configName", "preferences", "configs" }.Any(key => !Json.Same(before.Json.At(key), Values.Json.At(key)))) UpdatePrompt();
        Tell();
    }
    public void Set(string key, string value, bool typing = false) => Change(values => values[key] = value, typing);
    public void Set(string key, bool on) => Change(values => values.Json[key] = on);
    public void Set(string key, double value) => Change(values => values.Json[key] = value, typing: true);

    // Devices

    private async void LoadDevices()
    {
        var tag = ++deviceRequest;
        try
        {
            var found = await backend.Devices();
            if (tag != deviceRequest) return;
            Devices = (found as JsonObject ?? []).ToDictionary(p => p.Key, p => (IReadOnlyList<string>)[.. p.Value.Items().Select(name => name.Text()).OfType<string>()]);
        }
        catch (BackendException)
        {
            if (tag != deviceRequest) return;
            (Note, Wrong) = (Tr("未能更新设备列表，重新打开设置可重试。"), false);
        }
        Tell();
    }
    public string Resolution => Values.Resolution(Values["camera"]) ?? CameraMode.Usual;
    public void SetResolution(string size) => Change(values => values.SetResolution(values["camera"], size == CameraMode.Usual ? null : size));
    public void SetCamera(string camera)
    {
        if (camera == Values["camera"]) return;
        Set("camera", camera);
        LoadCameraModes();
    }
    private async void LoadCameraModes()
    {
        var tag = ++modeRequest;
        CameraModes = [];
        List<CameraMode> found = [];
        try
        {
            foreach (var row in (await backend.CameraModes(Values["camera"])).Items().Select(mode => mode.Items().Select(part => part.Number()).ToList()))
                if (row is [{ } width, { } height, ..]) found.Add(new($"{(int)width}x{(int)height}", row.Count > 2 ? row[2] : null));
        }
        catch (BackendException) { /* The saved size stays the only choice. */ }
        if (tag != modeRequest || found.Count == 0) return;
        CameraModes = found;
        if (found.All(mode => mode.Size != Resolution)) SetResolution(found[0].Size);
        Tell();
    }

    // Tutor profiles

    public string ShownName(string profile) => settings.Builtin.Any(p => p.Name == profile) ? Tr(profile) : profile;
    public string Prompt => Values.Profiles.Find(p => p.Name == Values["configName"])?.Prompt ?? "";
    public void SetPrompt(string text) => Change(values => values.Profiles = [.. values.Profiles.Select(p => p.Name == values["configName"] ? p with { Prompt = text } : p)], typing: true);
    /// What is wrong with the name, or null once the profile is there.
    public string? AddProfile(string name)
    {
        name = name.Trim();
        if (name.Length == 0) return "请输入名称。";
        if (Values.Profiles.Any(p => p.Name == name)) return "已有同名配置。";
        Change(values =>
        {
            values.Profiles = [.. values.Profiles, new(name, settings.Builtin.FirstOrDefault()?.Prompt ?? "")];
            values["configName"] = name;
        });
        return null;
    }
    public async Task DeleteProfile()
    {
        var name = Values["configName"];
        // At least one profile stays.
        if (Values.Profiles.Count < 2 || !await Ask(new(Tr("删除「{name}」？", ("name", ShownName(name))), Tr("删除后无法恢复。"), Tr("删除"), Tr("取消"), Danger: true))) return;
        Change(values =>
        {
            values.Profiles = [.. values.Profiles.Where(p => p.Name != name)];
            values["configName"] = values.Profiles[0].Name;
        });
    }
    private async void UpdatePrompt()
    {
        var tag = ++promptRequest;
        string text;
        try { text = await backend.PreviewInstruction(Values.Trimmed().Options()); } catch (BackendException) { text = Tr("无法读取系统提示词"); }
        if (tag != promptRequest) return;
        FullPrompt = text;
        Tell();
    }

    // Wake words

    public string WakeNote => trainingNote.Length > 0 ? trainingNote
        : Values.Trimmed().TrainedWords is { Count: > 0 } phrases ? Tr("已训练的唤醒词：{phrases}", ("phrases", string.Join(IsEnglish ? ", " : "，", phrases))) : "";
    public bool IsTrained => Values.Trimmed().TrainedWords.Count > 0;
    public void SetCustomWake(string word)
    {
        if (word == Values["customWake"]) return;
        trainingNote = "";
        Set("customWake", word, typing: true);
    }
    public async Task AskToTrain()
    {
        if (Values.Trimmed().WakeProfiles.Any())
        {
            if (!await Ask(new(Tr("重新训练唤醒词？"), Tr("这会清除所有已训练的唤醒词数据，恢复默认状态，然后重新开始训练。"), Tr("重新训练"), Tr("取消"), Danger: true))) return;
            trainingNote = Tr("训练数据已清除。");
            Change(values => values.WakeProfiles = []);
        }
        await Train();
    }
    public async Task Train()
    {
        if (Training is not null || Page is null) return;
        request++;
        player.Stop();
        VoiceFeedback = "";
        var training = Training = new(backend, Values.Trimmed());
        training.Changed += Tell;
        training.Trained += profile =>
        {
            var phrase = profile.At("phrase").Text() ?? "";
            trainingNote = Tr("「{phrase}」已训练。", ("phrase", phrase));
            Change(values => values.WakeProfiles =
                [.. values.WakeProfiles.Where(p => !(string.Equals(p.At("phrase").Text(), phrase, StringComparison.OrdinalIgnoreCase) && p.At("microphone").Text() == profile.At("microphone").Text())), profile]);
        };
        training.Closed += EndTraining;
        Tell();
        try
        {
            var again = await PauseStudy();
            if (Training != training)
            {
                again();
                return;
            }
            resume = again;
            training.Start();
        }
        catch (BackendException error)
        {
            if (Training != training) return;
            EndTraining();
            trainingNote = UiError(error);
            Tell();
        }
    }
    public async void EndTraining()
    {
        if (Training is not { } training) return;
        Training = null;
        var again = resume;
        resume = () => { };
        training.Stop();
        Tell();
        await WakeTraining.Idle();
        again();
    }

    // Diagnostics

    public async Task ExportDiagnostics()
    {
        if (Exporting) return;
        Exporting = true;
        Tell();
        Choice told;
        try
        {
            await backend.ExportDiagnostics(settings.All.Diagnostics);
            told = new(Tr("诊断日志已导出"), Tr("文件已保存到“下载”文件夹并为你选中。遇到问题时，可以把这个 zip 文件发给开发者帮助排查。"), Tr("知道了"));
        }
        catch (BackendException error) { told = new(Tr("无法导出诊断日志"), UiError(error), Tr("知道了")); }
        Exporting = false;
        Tell();
        await Ask(told);
    }

    // Services

    public ServiceEndpoint Api => Values.Api(Service);
    public string Provider => Service == "chat" ? Providers.Chat(Api.Url) : Api.Provider ?? "compatible";
    /// DeepSeek's own speech services have no model to name.
    public bool BuiltIn => Service != "chat" && Api.Provider == "deepseek";

    public void SetService(string service)
    {
        if (service == Service) return;
        Save();
        Service = service;
        ShowKey();
        Tell();
    }
    private void SetApi(ServiceEndpoint api, bool typing = false) => Change(values => values.SetApi(Service, api), typing);
    /// A key belongs to its address.
    private void Forget()
    {
        keys.Remove(Service);
        storedKeys.Remove(Service);
    }
    public void SetProvider(string id)
    {
        if (id == Provider) return;
        // Before the save that follows.
        Forget();
        if (Service == "chat")
        {
            var (_, _, url, model) = Array.Find(Providers.Chats, p => p.Id == id);
            SetApi(new(url, model));
        }
        else
        {
            var choice = Array.Find(Providers.Speeches, p => p.Id == id)!;
            var (url, model) = Service == "asr" ? choice.Asr : choice.Tts;
            if (Service == "tts") CustomVoice = false;
            Change(values =>
            {
                values.SetApi(Service, new(url, model, id));
                if (Service == "tts") values["voice"] = "";
            });
        }
        request++;
        player.Stop();
        ShowKey();
        Tell();
    }
    public void SetUrl(string url)
    {
        if (url == Api.Url) return;
        var before = Provider;
        Forget();
        SetApi(Api with { Url = url, Provider = BuiltIn && !Preferences.IsOfficial(url.Trim()) ? "compatible" : Api.Provider }, typing: true);
        ShowKey();
        if (Provider == "opencode" && before != "opencode") LoadGoModels();
        Tell();
    }
    public void SetModel(string model, bool typing = true) => SetApi(Api with { Model = model }, typing);
    public void SetKey(string text)
    {
        if (text == Key) return;
        Key = text;
        keyRequest++;
        // An empty field with dots means the saved key, so emptying it again changes nothing.
        if (text.Length == 0 && !Revealed && !storedKeys.ContainsKey(Service)) keys.Remove(Service); else keys[Service] = text;
        SaveSoon(typing: true);
    }
    /// `reveal` reads the saved key itself; otherwise only dots come back.
    public async void ShowKey(bool reveal = false)
    {
        Revealed = reveal;
        ApiFeedback = "";
        var tag = ++keyRequest;
        Dots = "";
        var typed = keys.TryGetValue(Service, out var key);
        Key = key ?? "";
        if (Service == "chat" && Provider == "opencode" && !reveal) LoadGoModels();
        Tell();
        if (typed) return;
        string found;
        try { found = await backend.ServiceKey(Service, Api.Url.Trim(), reveal); } catch (BackendException) { return; }
        if (tag != keyRequest) return;
        if (reveal) Key = found; else Dots = found;
        Tell();
    }
    public async void LoadGoModels(bool force = false)
    {
        var (tag, url) = (++goRequest, Values.Api("chat").Url.Trim());
        void Usual() => Change(values => values.SetApi("chat", values.Api("chat") with { Model = Providers.GoModel }));
        if (Values.Api("chat").Model.Length == 0) Usual();
        GoNote = Tr("正在获取模型列表…");
        Tell();
        JsonNode? found = null;
        try { found = await backend.OpenCodeModels(url, force); } catch (BackendException) { /* The note says it. */ }
        if (tag != goRequest) return;
        var rows = found.At("models").Items().Select(ChatModel.Read).ToList();
        if (rows.Count > 0) GoModels = rows;
        var live = found.At("live").Flag() == true;
        // A model left over from another provider is not in the list.
        if (live && rows.All(row => row.Id != Values.Api("chat").Model)) Usual();
        GoNote = live ? Tr("已获取 {n} 个可用模型。", ("n", rows.Count)) : Tr("暂时获取不到最新列表，可以先用这里列出的模型。");
        Tell();
    }
    private static string? Problem(ServiceEndpoint api, bool typedKey, bool required) =>
        api.Url.Trim().Length == 0 && api.Model.Trim().Length == 0 && !typedKey && !required ? null : Preferences.Problem(api) is { } wrong ? Tr(wrong) : null;
    private bool Typed(string service) => keys.GetValueOrDefault(service) is { Length: > 0 };
    private Dictionary<string, string> TypedKeys => keys.ToDictionary(p => p.Key, p => p.Value.Trim());

    public async Task Test()
    {
        Save();
        var (service, tag) = (Service, ++request);
        ApiFeedback = Problem(Api, Typed(service), required: true) ?? Tr("正在连接…");
        Tell();
        if (Problem(Api, Typed(service), required: true) is not null) return;
        string answer;
        try
        {
            await backend.CheckService(Values.Trimmed().Options(TypedKeys), service);
            answer = Tr("服务已响应，连接成功。");
        }
        catch (BackendException error) { answer = UiError(error); }
        if (tag != request || service != Service) return;
        ApiFeedback = answer;
        Tell();
    }

    // Voice

    public void SetVoice(string voice)
    {
        CustomVoice = voice == "custom";
        Set("voice", CustomVoice ? "" : voice);
        Tell();
    }
    public async Task Preview()
    {
        Save();
        var (tag, prefs) = (++request, Values.Trimmed());
        player.Stop();
        VoiceFeedback = Tr("正在合成试听…");
        Tell();
        try
        {
            var speech = await backend.PreviewVoice(prefs.Options(TypedKeys), Current);
            if (tag != request) return;
            VoiceFeedback = Tr("正在试听");
            player.Play(speech, prefs["emotion"], prefs.Number("rate"), prefs.Number("volume"));
            player.Finished(() =>
            {
                VoiceFeedback = Tr("试听结束");
                Tell();
            });
        }
        catch (BackendException error)
        {
            if (tag != request) return;
            VoiceFeedback = UiError(error);
        }
        Tell();
    }

    // Saving

    private async void SaveSoon(bool typing)
    {
        Saved = false;
        var tag = ++waiting;
        // Changes made together are saved together.
        await Task.Delay(typing ? 900 : 1);
        if (tag == waiting) Save(ended: !typing);
    }
    /// Saves now. `ended` is false while the person may still be typing.
    public void Save(bool ended = true)
    {
        waiting++;
        var (old, next) = (settings.All, Values.Copy());
        string? problem = null;
        if (next.Profiles.Any(p => string.IsNullOrWhiteSpace(p.Prompt)))
        {
            next.Profiles = [.. next.Profiles.Select(p => string.IsNullOrWhiteSpace(p.Prompt) ? p with { Prompt = old.Profiles.Find(o => o.Name == p.Name)?.Prompt ?? settings.Builtin.FirstOrDefault()?.Prompt ?? "" } : p)];
            problem = Tr("请填写系统提示词。");
        }
        if (CustomVoice && string.IsNullOrWhiteSpace(next["voice"]))
        {
            next["voice"] = old["voice"];
            problem ??= Tr("请填写音色 ID。");
        }
        var typed = TypedKeys.Where(p => storedKeys.GetValueOrDefault(p.Key) != p.Value).ToDictionary();
        foreach (var service in Preferences.Services)
        {
            if (Problem(next.Api(service), Typed(service), required: false) is not { } wrong) continue;
            next.SetApi(service, old.Api(service));
            // A voice belongs to its service.
            if (service == "tts") next["voice"] = old["voice"];
            typed.Remove(service);
            problem ??= wrong;
        }
        next = next.Trimmed();
        if (!Saving && typed.Count == 0 && next.Same(old) && !settings.Unsaved)
        {
            Saved = problem is null;
            if (problem is not null) Say(problem, wrong: true);
            else
            {
                if (Wrong) (Note, Wrong) = ("", false);
                Tell();
                if (ended) OfferTraining();
            }
            return;
        }
        // An earlier one that has not started yet is part of this one, except for its keys.
        foreach (var (service, key) in queued?.Keys ?? []) typed.TryAdd(service, key);
        queued = new(next, typed, problem, ended);
        if (problem is not null) Say(problem, wrong: true);
        if (!Saving) Work();
    }
    private async void Work()
    {
        Saving = true;
        while (queued is { } job)
        {
            queued = null;
            await Keep(job);
        }
        Saving = false;
        Tell();
    }
    private async Task Keep(Job job)
    {
        var (before, next, problem) = (settings.All.Copy(), job.Next, job.Problem);
        if (new[] { "zh", "en", "customWake" } is var words && words.Any(key => next[key] != before[key]))
        {
            try { await backend.ValidateWakeWords(next["zh"], next["en"], next["customWake"]); }
            catch (BackendException error)
            {
                foreach (var key in words) next[key] = before[key];
                next.WakeProfiles = before.WakeProfiles;
                problem = UiError(error);
            }
        }
        var newKeys = false;
        foreach (var (service, key) in job.Keys)
        {
            try
            {
                await backend.SaveServiceKey(service, next.Api(service).Url, key);
                // Unless the field belongs to another address by now.
                if (Page is not null && Values.Api(service).Url.Trim() == next.Api(service).Url) storedKeys[service] = key;
                newKeys = true;
            }
            catch (BackendException error) { problem = UiError(error); }
        }
        if (newKeys || !next.Same(before) || settings.Unsaved)
        {
            settings.Replace(next);
            Stored?.Invoke(before, newKeys);
        }
        if (settings.Unsaved) problem ??= Tr("无法读写设置文件，请检查磁盘空间。");
        if (Page is null)
        {
            // Closed while it was saving.
            if (problem is not null && problem != job.Problem) Unsaved?.Invoke(problem);
            return;
        }
        if (queued is not null) return;
        Saved = problem is null;
        Say(problem ?? Tr("设置已保存"), problem is not null);
        if (Saved && job.Ended) OfferTraining();
    }
    private async void Say(string text, bool wrong)
    {
        (Note, Wrong) = (text, wrong);
        var tag = ++fading;
        Tell();
        if (wrong) return;
        await Task.Delay(3000);
        if (tag != fading || Wrong) return;
        Note = "";
        Tell();
    }
    private async void OfferTraining()
    {
        var now = settings.All;
        var word = now["customWake"];
        if (Page is null || Training is not null || word == askedWake) return;
        askedWake = word;
        if (word.Length == 0 || now.TrainedWords.Count > 0) return;
        if (!await Ask(new(Tr("要训练新的唤醒词吗？"), Tr("训练「{phrase}」后，小派能更可靠地听出你的声音。", ("phrase", word)), Tr("去训练"), Tr("稍后"))) || Page is null) return;
        Show(SettingsPage.Voice);
        await Train();
    }
    /// Smaller than what is used now asks what to delete first.
    public async Task SetLimit(double value)
    {
        if (value == Limit) return;
        Limit = value;
        try
        {
            if (await space.SetLimit(value)) Say(Tr("设置已保存"), wrong: false); else Limit = space.Stats?.Limit ?? 0;
        }
        catch (BackendException error)
        {
            Limit = space.Stats?.Limit ?? 0;
            Say(UiError(error), wrong: true);
        }
        Tell();
    }
    /// Done once everything that was changed is stored.
    public async Task Idle()
    {
        while (Saving) await Task.Delay(20);
    }
}
