using System.Text.Json.Nodes;
using System.Text.RegularExpressions;

namespace StudyPal;

public sealed record ServiceEndpoint(string Url, string Model, string? Provider = null);
public sealed record TutorProfile(string Name, string Prompt);

/// Reads saved settings of any version. Values of the wrong type fall back to the default, and
/// settings this version does not know stay as they are.
public static partial class Preferences
{
    public const string Official = "https://api.deepseek.com";
    public static readonly string[] Services = ["chat", "asr", "tts"];
    private static readonly Dictionary<string, string> OfficialPaths = new() { ["chat"] = "/chat/completions", ["asr"] = "/v1/tools/asr", ["tts"] = "/v1/tools/tts" };
    private static readonly HashSet<string> SpeechProviders = ["deepseek", "zhipu", "siliconflow", "bailian", "doubao", "compatible"];
    private static readonly (string Key, string Value)[] Texts =
    [
        ("zh", "小派"), ("en", "Hey Pal"), ("customWake", ""), ("language", "zh-CN"), ("theme", "system"), ("motion", "system"), ("camera", ""), ("viewMode", "page"),
        ("viewTurn", "0"), ("imageStyle", "original"), ("microphone", ""), ("nickname", "本地用户"), ("configName", "小派老师"), ("preferences", ""), ("voice", ""),
        ("emotion", "自然"), ("updateSource", "auto"),
    ];
    private static readonly (string Key, bool Value)[] Flags = [("autoExposure", true), ("speak", false), ("followUp", false), ("updateAutomatic", true)];

    [GeneratedRegex(@"^\d{3,5}x\d{3,5}$")] private static partial Regex Size();

    public static JsonObject Read(JsonObject stored, IReadOnlyList<TutorProfile> builtin, IReadOnlyList<string> legacyPrompts)
    {
        var next = stored.Copy();
        foreach (var (key, usual) in Texts) next[key] = stored.At(key).Text() ?? usual;
        foreach (var (key, usual) in Flags) next[key] = stored.At(key).Flag() ?? usual;
        if (next.At("language").Text() != "en") next["language"] = "zh-CN";
        next["rate"] = Math.Clamp(stored.At("rate").Number() ?? 1, 0.6, 1.6);
        next["volume"] = Math.Clamp(stored.At("volume").Number() ?? 80, 0, 100);
        next["wakeProfiles"] = Json.Array(stored.At("wakeProfiles").Items()
            .Where(p => p.At("phrase").Text() is not null && p.At("microphone").Text() is not null && p.At("level").Number() is 0 or 1 or 2).Select(p => p!.DeepClone()));
        next["resolutions"] = new JsonObject((stored.At("resolutions") as JsonObject ?? [])
            .Where(p => p.Value.Text() is { } size && Size().IsMatch(size)).Select(p => KeyValuePair.Create(p.Key, p.Value?.DeepClone())));
        next["apis"] = new JsonObject(Services.Select(service => KeyValuePair.Create(service, (JsonNode?)Write(Endpoint(service, stored.At("apis").At(service))))));
        var configs = Profiles(stored, builtin, legacyPrompts);
        next["configs"] = Json.Array(configs.Select(p => new JsonObject { ["name"] = p.Name, ["prompt"] = p.Prompt }));
        // Without a saved choice, keep a profile carried over from old settings, else the automatic one.
        if (stored.At("configName").Text() is null or "" || configs.All(p => p.Name != next.At("configName").Text()))
            next["configName"] = (configs.Find(p => builtin.All(b => b.Name != p.Name)) ?? configs.FirstOrDefault())?.Name ?? next.At("configName").Text();
        next["tutorProfiles"] = 2;
        return next;
    }
    public static JsonObject Write(ServiceEndpoint api)
    {
        var item = new JsonObject { ["url"] = api.Url, ["model"] = api.Model };
        if (api.Provider is { } provider) item["provider"] = provider;
        return item;
    }
    private static ServiceEndpoint Endpoint(string service, JsonNode? item)
    {
        var saved = item.At("url").Text() ?? "";
        var url = saved is "" or Official or Official + "/" or Official + "/v1" ? Official + OfficialPaths[service] : saved;
        var model = item.At("model").Text() ?? "";
        if (service == "chat") return new(url, model.Length == 0 ? "deepseek-flash" : model);
        return new(url, model, item.At("provider").Text() is { } known && SpeechProviders.Contains(known) ? known : IsOfficial(url) ? "deepseek" : "compatible");
    }
    public static bool IsOfficial(string address) =>
        Uri.TryCreate(address.Length == 0 ? Official : address, UriKind.Absolute, out var url) && url is { Scheme: "https", Host: "api.deepseek.com", Port: 443 };

    /// What is wrong with a service, or null.
    public static string? Problem(ServiceEndpoint api)
    {
        const string invalid = "请输入有效的 HTTPS Base URL。本机服务也可使用 HTTP。";
        if (!Uri.TryCreate(api.Url.Trim(), UriKind.Absolute, out var url)) return invalid;
        var local = url.Host is "localhost" or "127.0.0.1" or "[::1]";
        if (url.Host.Length == 0 || url.Scheme != "https" && !(local && url.Scheme == "http") || url.UserInfo.Length + url.Query.Length + url.Fragment.Length > 0) return invalid;
        return api.Model.Trim().Length == 0 && api.Provider != "deepseek" ? "请填写模型名称。" : null;
    }

    /// Where `prompt` starts with `old`, ignoring spaces and line endings, what follows it.
    public static string? Remainder(string prompt, string old)
    {
        var at = 0;
        foreach (var expected in old.Where(c => !char.IsWhiteSpace(c)))
        {
            while (at < prompt.Length && char.IsWhiteSpace(prompt[at])) at++;
            if (at == prompt.Length || prompt[at++] != expected) return null;
        }
        return prompt[at..];
    }

    private static List<TutorProfile> Profiles(JsonObject stored, IReadOnlyList<TutorProfile> builtin, IReadOnlyList<string> legacyPrompts)
    {
        var standard = builtin.FirstOrDefault()?.Prompt ?? "";
        List<TutorProfile> saved = [];
        foreach (var item in stored.At("configs").Items())
            if (item.At("name").Text() is { } name && !string.IsNullOrWhiteSpace(name) && item.At("prompt").Text() is { } prompt && !string.IsNullOrWhiteSpace(prompt)) saved.Add(new(name, prompt));
        if (saved.Count > 0)
        {
            // The old default prompt becomes the automatic one on every launch.
            for (var i = 0; i < saved.Count; i++)
                if (legacyPrompts.Select(old => Remainder(saved[i].Prompt, old)).FirstOrDefault(rest => rest is not null)?.Trim() is { } extra)
                    saved[i] = saved[i] with { Prompt = standard + (extra.Length == 0 ? "" : "\n" + extra) };
            // The built-in profiles are added once, so deleting one sticks.
            if ((stored.At("tutorProfiles").Number() ?? 0) < 2) saved.AddRange(builtin.Where(p => saved.All(mine => mine.Name != p.Name)).ToList());
            return saved;
        }
        List<TutorProfile> result = builtin.Count == 0 ? [new("小派老师", standard)] : [.. builtin];
        // Settings from before profiles: a persona, a tone and an extra prompt.
        string Old(string key) => stored.At(key).Text() ?? "";
        var (persona, tone, more) = (Old("persona"), Old("tone"), Old("systemPrompt"));
        if (persona.Length + tone.Length + more.Length == 0 && stored.At("profiles") is not JsonObject) return result;
        List<(string Name, string Text)> Merged(string kind, (string Name, string Text)[] usual)
        {
            var own = (stored.At("profiles").At(kind) as JsonObject ?? []).Where(p => p.Value.Text() is not null).ToDictionary(p => p.Key, p => p.Value.Text()!);
            return [.. usual.Select(p => (p.Name, own.GetValueOrDefault(p.Name) ?? p.Text)), .. own.Where(p => usual.All(u => u.Name != p.Key)).OrderBy(p => p.Key, StringComparer.Ordinal).Select(p => (p.Key, p.Value))];
        }
        var (personas, tones) = (Merged("persona", OldPersonas), Merged("tone", OldTones));
        var (activePersona, activeTone) = (persona.Length == 0 ? "启发式老师" : persona, tone.Length == 0 ? "耐心温和" : tone);
        void Add(string persona, string tone)
        {
            var name = persona + " · " + tone;
            if (result.Any(p => p.Name == name)) return;
            string?[] parts = [standard, personas.Find(p => p.Name == persona).Text, tones.Find(p => p.Name == tone).Text, more];
            result.Add(new(name, string.Join("\n", parts.Where(part => !string.IsNullOrEmpty(part)))));
        }
        Add(activePersona, activeTone);
        foreach (var (name, text) in personas) if (!OldPersonas.Contains((name, text))) Add(name, activeTone);
        foreach (var (name, text) in tones) if (!OldTones.Contains((name, text))) Add(activePersona, name);
        return result;
    }
    private static readonly (string Name, string Text)[] OldPersonas =
    [
        ("启发式老师", "先找出学生正在使用的概念，用一个引导问题帮助学生推导当前步骤。"),
        ("同桌学伴", "以同桌的口吻一起检查草稿，用学生自己的记号讨论一步。"),
        ("严谨教练", "先核对运算前提、定义域与符号，指出当前推导所依据的规则。"),
    ];
    private static readonly (string Name, string Text)[] OldTones =
    [
        ("耐心温和", "用温和短句，给学生留出思考的空间。"),
        ("轻松活泼", "用自然、轻快的课堂口语，必要时给一个具体类比。"),
        ("简洁直接", "开头直接说出要点，省去铺垫，用最短的表述说明理由。"),
    ];
}