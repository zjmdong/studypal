using System.Text.Json.Nodes;
using static StudyPal.Language;

namespace StudyPal;

/// The saved settings, in the JSON the web interface saved. Values this version does not use stay as they are.
public sealed class Settings
{
    private readonly Store store;
    private JsonObject values;
    /// The newest settings are not in the file.
    public bool Unsaved => store.Unsaved;
    /// Something changed, by its key.
    public event Action<string>? Changed;
    /// The tutor profiles that come with the app, the standard one first.
    public IReadOnlyList<TutorProfile> Builtin { get; private set; } = [];

    public Settings(Store store)
    {
        this.store = store;
        values = (store["prefs"] as JsonObject)?.Copy() ?? [];
        Current = Language;
    }
    /// Done once the saved settings are complete.
    public Task Ready { get; private set; } = Task.CompletedTask;
    public void Load(Backend backend) => Ready = Read(backend);
    /// The built-in tutor profiles come from the backend. Nothing is written before something changes.
    private async Task Read(Backend backend)
    {
        JsonNode? answer = null;
        try { answer = await backend.TutorProfiles(); } catch (BackendException) { /* The saved ones remain. */ }
        Builtin = [.. answer.At("profiles").Items().Select(p => new TutorProfile(p.At("name").Text() ?? "", p.At("prompt").Text() ?? ""))];
        values = Preferences.Read(values, Builtin, [.. answer.At("legacy").Items().Select(text => text.Text()).OfType<string>()]);
        Changed?.Invoke("loaded");
    }
    /// All of them, to look at. Change a copy and hand it to `Replace`.
    public Prefs All => new(values);
    /// New settings, saved together. The same ones again are another try when the file does not have them yet.
    public void Replace(Prefs next)
    {
        var keys = next.Json.Select(p => p.Key).Union(values.Select(p => p.Key)).Where(key => !Json.Same(values.At(key), next.Json.At(key))).ToList();
        if (keys.Count == 0 && !Unsaved) return;
        values = next.Copy().Json;
        store["prefs"] = values;
        Current = Language;
        foreach (var key in keys) Changed?.Invoke(key);
    }
    private string Read(string key, string fallback) => values.At(key).Text() ?? fallback;
    private void Write(string key, JsonNode? value)
    {
        var next = All.Copy();
        next.Json[key] = value;
        Replace(next);
    }
    public string Language { get => Read("language", "zh-CN") == "en" ? "en" : "zh-CN"; set => Write("language", value); }
    /// system, light or dark
    public string Theme { get => Read("theme", "system") is ("light" or "dark") and var theme ? theme : "system"; set => Write("theme", value); }
    /// system or reduce
    public string Motion { get => Read("motion", "system") == "reduce" ? "reduce" : "system"; set => Write("motion", value); }
    public string Nickname => Read("nickname", "本地用户") is "本地用户" or "" ? Tr("本地用户") : Read("nickname", "");

    /// Replies to typed questions are read aloud.
    public bool Speak { get => values.At("speak").Flag() ?? false; set => Write("speak", value); }
    public string Emotion => Read("emotion", "自然");
    public double Rate => values.At("rate").Number() ?? 1;
    public double Volume => values.At("volume").Number() ?? 80;

    public ServiceEndpoint Api(string service) => All.Api(service);
    public void SetApi(string service, ServiceEndpoint api)
    {
        var next = All.Copy();
        next.SetApi(service, api);
        Replace(next);
    }
    /// What the backend needs for a question. An empty key means the saved one.
    public JsonObject Options(IReadOnlyDictionary<string, string>? keys = null) => All.Options(keys);
}
