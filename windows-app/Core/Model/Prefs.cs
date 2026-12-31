using System.Text.Json.Nodes;
using static StudyPal.Language;

namespace StudyPal;

/// One set of the person's settings, in the JSON the web interface saved.
public sealed class Prefs(JsonObject json)
{
    public JsonObject Json { get; } = json;
    public Prefs Copy() => new(Json.Copy());
    public bool Same(Prefs other) => StudyPal.Json.Same(Json, other.Json);
    /// A setting that is text.
    public string this[string key]
    {
        get => Json.At(key).Text() ?? "";
        set => Json[key] = value;
    }
    public bool On(string key) => Json.At(key).Flag() ?? false;
    public double Number(string key) => Json.At(key).Number() ?? 0;

    public ServiceEndpoint Api(string service) =>
        Json.At("apis").At(service) is { } api ? new(api.At("url").Text() ?? "", api.At("model").Text() ?? "", api.At("provider").Text()) : new("", "");
    public void SetApi(string service, ServiceEndpoint api)
    {
        if (Json.At("apis") is not JsonObject apis) Json["apis"] = apis = [];
        apis[service] = Preferences.Write(api);
    }

    public List<TutorProfile> Profiles
    {
        get => [.. Json.At("configs").Items().Select(p => new TutorProfile(p.At("name").Text() ?? "", p.At("prompt").Text() ?? ""))];
        set => Json["configs"] = StudyPal.Json.Array(value.Select(p => new JsonObject { ["name"] = p.Name, ["prompt"] = p.Prompt }));
    }

    public string? Resolution(string camera) => Json.At("resolutions").At(camera).Text();
    public void SetResolution(string camera, string? size)
    {
        if (Json.At("resolutions") is not JsonObject sizes) Json["resolutions"] = sizes = [];
        if (size is null) sizes.Remove(camera); else sizes[camera] = size;
    }

    // Wake words

    /// What StudyPal listens for. A word of one's own replaces the two standard ones.
    public IReadOnlyList<string> WakeWords => this["customWake"] is { Length: > 0 } own ? [own] : [.. new[] { this["zh"], this["en"] }.Where(word => word.Length > 0)];
    public IEnumerable<JsonNode?> WakeProfiles
    {
        get => Json.At("wakeProfiles").Items();
        set => Json["wakeProfiles"] = StudyPal.Json.Array([.. value.Select(p => p?.DeepClone())]);
    }
    /// The words in use that were trained, each once.
    public IReadOnlyList<string> TrainedWords => [.. WakeProfiles.Select(p => p.At("phrase").Text()).OfType<string>().Where(phrase => WakeWords.Contains(phrase, StringComparer.OrdinalIgnoreCase)).Distinct()];

    /// Without the spaces around what was typed.
    public Prefs Trimmed()
    {
        var next = Copy();
        foreach (var service in Preferences.Services)
        {
            var api = next.Api(service);
            next.SetApi(service, api with { Url = api.Url.Trim(), Model = api.Provider == "deepseek" ? "" : api.Model.Trim() });
        }
        foreach (var key in new[] { "nickname", "voice", "customWake", "preferences" }) next[key] = next[key].Trim();
        if (next["nickname"].Length == 0) next["nickname"] = "本地用户";
        // Training for a word that is no longer used goes with it.
        var words = new[] { next["zh"], next["en"], next["customWake"] };
        next.WakeProfiles = next.WakeProfiles.Where(p => words.Contains(p.At("phrase").Text() ?? "", StringComparer.OrdinalIgnoreCase));
        return next;
    }

    /// What the backend needs for a question. An empty key means the saved one.
    public JsonObject Options(IReadOnlyDictionary<string, string>? keys = null)
    {
        JsonObject services = [];
        foreach (var service in Preferences.Services)
        {
            var item = Preferences.Write(Api(service));
            item["key"] = keys?.GetValueOrDefault(service) ?? "";
            services[service] = item;
        }
        var profiles = Profiles;
        return new()
        {
            ["systemPrompt"] = (profiles.Find(p => p.Name == this["configName"]) ?? profiles.FirstOrDefault())?.Prompt ?? "", ["preferences"] = this["preferences"], ["voice"] = this["voice"],
            ["apis"] = services, ["language"] = Json.At("language").Text() == "en" ? "en" : "zh-CN",
        };
    }

    /// Settings that explain behaviour, never names, prompts, addresses or keys.
    public string Diagnostics
    {
        get
        {
            static string Or(string text, string other) => text.Length == 0 ? other : text;
            static string Flag(bool on) => on ? "true" : "false";
            var sizes = string.Join(", ", (Json.At("resolutions") as JsonObject ?? []).OrderBy(p => p.Key, StringComparer.Ordinal).Select(p => p.Key + " " + p.Value.Text()));
            List<string> lines =
            [
                $"interface native, language {this["language"]}, theme {this["theme"]}, motion {this["motion"]}",
                $"camera {Or(this["camera"], "default")}, view {this["viewMode"]}, turn {this["viewTurn"]}, image {this["imageStyle"]}, auto exposure {Flag(On("autoExposure"))}",
                $"resolutions {Or(sizes, "default")}",
                $"microphone {Or(this["microphone"], "default")}",
                FormattableString.Invariant($"speak {Flag(On("speak"))}, follow-up {Flag(On("followUp"))}, rate {Number("rate")}, volume {Number("volume")}"),
                $"custom wake word {Flag(this["customWake"].Length > 0)}, trained wake profiles {WakeProfiles.Count()}",
                $"tutor profiles {Profiles.Count}",
                $"updates automatic {Flag(On("updateAutomatic"))}, source {this["updateSource"]}",
            ];
            foreach (var service in Preferences.Services)
            {
                var api = Api(service);
                lines.Add($"{service}: {(Preferences.IsOfficial(api.Url) ? "official" : api.Provider ?? Providers.Chat(api.Url))}, model {Or(api.Model, "default")}");
            }
            return string.Join("\n", lines);
        }
    }
}

/// Where each service can come from, and what is filled in when it is chosen.
public static partial class Providers
{
    public static readonly (string Id, string Name, string Url, string Model)[] Chats =
    [
        ("deepseek", "DeepSeek", Preferences.Official + "/chat/completions", "deepseek-flash"),
        ("opencode", "OpenCode Go", "https://opencode.ai/inference/go", GoModel),
        ("compatible", "自定义（OpenAI 兼容）", "http://127.0.0.1:8000/v1", ""),
    ];
    public const string GoModel = "deepseek-v4.1-flash";
    public sealed record Speech(string Id, string Name, (string Url, string Model) Asr, (string Url, string Model) Tts, params (string Id, string Name)[] Voices);
    private static (string, string)[] Same(params string[] names) => [.. names.Select(name => (name, name))];
    /// Mainland endpoints.
    public static readonly Speech[] Speeches =
    [
        new("deepseek", "DeepSeek", (Preferences.Official + "/v1/tools/asr", ""), (Preferences.Official + "/v1/tools/tts", ""), ("stella", "Stella · 海星（女声）"), ("tide", "Tide · 暗潮（男声）")),
        new("zhipu", "智谱", ("https://open.bigmodel.cn/api/paas/v4", "glm-asr-2512"), ("https://open.bigmodel.cn/api/paas/v4", "glm-tts"), Same("tongtong", "chuichui", "xiaochen", "jam", "kazi", "douji", "luodo")),
        new("siliconflow", "硅基流动", ("https://api.siliconflow.cn/v1", "FunAudioLLM/SenseVoiceSmall"), ("https://api.siliconflow.cn/v1", Cosy)),
        new("bailian", "阿里云百炼", ("https://dashscope.aliyuncs.com/compatible-mode/v1", "qwen3-asr-flash"), ("https://dashscope.aliyuncs.com/api/v1", "qwen3-tts-flash"), Same("Cherry", "Ethan", "Serena")),
        new("doubao", "火山引擎 / 豆包", ("https://openspeech.bytedance.com", "volc.bigasr.auc_turbo"), ("https://voice.cn-beijing.volces.com", "doubao-seed-tts-3.0"), Same("multi_female_tuanzi_v3_uranus_bigtts")),
        new("compatible", "自定义（OpenAI 兼容）", ("http://127.0.0.1:8000/v1", ""), ("http://127.0.0.1:8000/v1", "")),
    ];
    private const string Cosy = "FunAudioLLM/CosyVoice2-0.5B";

    [System.Text.RegularExpressions.GeneratedRegex("^/(inference|zen)/go(/|$)")] private static partial System.Text.RegularExpressions.Regex GoPath();
    /// The chat provider follows from the address, so it is not stored.
    public static string Chat(string address)
    {
        if (Preferences.IsOfficial(address)) return "deepseek";
        if (!Uri.TryCreate(address, UriKind.Absolute, out var url)) return "compatible";
        var known = url is { Scheme: "https", Host: "opencode.ai", IsDefaultPort: true } || url.Host is "127.0.0.1" or "localhost" or "[::1]";
        return known && GoPath().IsMatch(url.AbsolutePath) ? "opencode" : "compatible";
    }
    public static IReadOnlyList<(string Id, string Name)> Voices(ServiceEndpoint api) =>
        api is { Provider: "siliconflow", Model: Cosy } ? [.. new[] { "alex", "anna", "bella", "benjamin" }.Select(name => (Cosy + ":" + name, name))]
            : Array.Find(Speeches, speech => speech.Id == api.Provider)?.Voices ?? [];
}
