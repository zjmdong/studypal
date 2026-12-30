using System.Text.Json.Nodes;
using static StudyPal.Language;

namespace StudyPal;

/// The saved settings, in the JSON the web interface saved. Values this version does not use stay as they are.
public sealed class Settings
{
    private readonly Store store;
    private JsonObject values;
    /// Something changed, by its key.
    public event Action<string>? Changed;

    public Settings(Store store)
    {
        this.store = store;
        values = (store["prefs"] as JsonObject)?.Copy() ?? [];
        Current = Language;
    }
    private string Read(string key, string fallback) => values.At(key).Text() ?? fallback;
    private void Write(string key, string value)
    {
        if (values.At(key).Text() == value) return;
        values[key] = value;
        store["prefs"] = values;
        if (key == "language") Current = Language;
        Changed?.Invoke(key);
    }
    public string Language { get => Read("language", "zh-CN") == "en" ? "en" : "zh-CN"; set => Write("language", value); }
    /// system, light or dark
    public string Theme { get => Read("theme", "system") is ("light" or "dark") and var theme ? theme : "system"; set => Write("theme", value); }
    /// system or reduce
    public string Motion { get => Read("motion", "system") == "reduce" ? "reduce" : "system"; set => Write("motion", value); }
    public string Nickname => Read("nickname", "本地用户") is "本地用户" or "" ? Tr("本地用户") : Read("nickname", "");
}
