using System.Text;
using System.Text.Json;
using System.Text.RegularExpressions;

namespace StudyPal;

/// The interface language is a setting of the app and changes at once, so text is looked up here
/// instead of through the system's own localization. `using static StudyPal.Language` brings `Tr`.
public static partial class Language
{
    public static string Current { get; set; } = "zh-CN";
    public static bool IsEnglish => Current == "en";

    // en.json is made from the Mac app's catalogue by `build.ps1 strings`. en.windows.json has what only this app says.
    private static readonly Lazy<Dictionary<string, string>> Texts = new(() =>
    {
        var all = Read("en.json");
        foreach (var (key, text) in Read("en.windows.json")) all[key] = text;
        return all;
    });
    internal static Dictionary<string, string> Read(string name)
    {
        using var file = typeof(Language).Assembly.GetManifestResourceStream(name)!;
        return JsonSerializer.Deserialize(file, Shapes.Default.DictionaryStringString)!;
    }
    /// The English text, or null when there is none.
    public static string? English(string key) => Texts.Value.GetValueOrDefault(key);

    /// Interface copy. The key is the Chinese text; `{name}` marks a value.
    public static string Tr(string key, params ReadOnlySpan<(string Name, object Value)> values)
    {
        var text = IsEnglish ? English(key) ?? key : key;
        if (values.IsEmpty) return text;
        // One pass, so that a value containing braces is left alone.
        var result = new StringBuilder();
        var rest = text.AsSpan();
        while (rest.IndexOf('{') is >= 0 and var open)
        {
            result.Append(rest[..open]);
            rest = rest[open..];
            var close = rest.IndexOf('}');
            if (close < 0) break;
            var name = rest[1..close];
            object? found = null;
            foreach (var (known, value) in values) if (name.SequenceEqual(known)) found = value;
            if (found is null) result.Append(rest[..(close + 1)]); else result.Append(found);
            rest = rest[(close + 1)..];
        }
        return result.Append(rest).ToString();
    }

    [GeneratedRegex("^豆包语音(识别|合成)失败（(.+)）$", RegexOptions.Singleline)] private static partial Regex Doubao();
    [GeneratedRegex("^(语音识别|语音合成|看题答疑|对话模型)(连接失败|返回 HTTP \\d+)(.*)$", RegexOptions.Singleline)] private static partial Regex Connection();
    [GeneratedRegex("^唤醒模型词典中没有 (.+)$", RegexOptions.Singleline)] private static partial Regex UnknownWord();
    [GeneratedRegex("^唤醒模型缺少 (.+)$", RegexOptions.Singleline)] private static partial Regex MissingPart();
    [GeneratedRegex("^(.+?)[：:]\\s*(.+)$", RegexOptions.Singleline)] private static partial Regex Detailed();

    /// Backend errors are Chinese sentences, some with a detail after them.
    public static string UiError(string text)
    {
        if (!IsEnglish) return text;
        if (Doubao().Match(text) is { Success: true } d)
            return $"Doubao {(d.Groups[1].Value == "识别" ? "recognition" : "synthesis")} failed ({d.Groups[2].Value}).";
        if (Connection().Match(text) is { Success: true } c)
            return Tr(c.Groups[1].Value) + (c.Groups[2].Value == "连接失败" ? " connection failed" : " returned " + c.Groups[2].Value[3..]) + c.Groups[3].Value;
        if (UnknownWord().Match(text) is { Success: true } w) return Tr("唤醒模型词典中没有 {word}", ("word", w.Groups[1].Value));
        if (MissingPart().Match(text) is { Success: true } p) return Tr("唤醒模型缺少 {name}", ("name", p.Groups[1].Value));
        if (Detailed().Match(text) is { Success: true } e && English(e.Groups[1].Value) is { } said) return said + " — " + e.Groups[2].Value;
        return Tr(text);
    }
    public static string UiError(Exception error) => UiError(error.Message);
}
