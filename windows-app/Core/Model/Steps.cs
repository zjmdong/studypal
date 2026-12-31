using System.Globalization;
using System.Text.Json.Nodes;
using static StudyPal.Language;

namespace StudyPal;

public enum StepState { Run, Done, Fail, Stop }

/// Thinking or one tool call, shown above a reply. States, times and page numbers are saved with
/// the message; thinking text and file names are only here, and a reopened chat asks for them.
public sealed class Step(JsonObject record, bool live = false)
{
    /// What is saved. Fields this version does not know stay in it.
    public JsonObject Record { get; private set; } = record;
    /// True for a step of the running turn, whose text arrived here.
    public bool Live { get; } = live;
    public string Text { get; private set; } = "";
    public string? File { get; set; }
    public string? Query { get; set; }
    public string? Call { get; set; }
    public bool Loaded { get; internal set; }
    public bool Failed { get; private set; }
    private bool open;
    public bool IsOpen
    {
        get => open;
        set
        {
            open = value;
            if (value) Failed = false;
            Changed?.Invoke();
        }
    }
    public DateTime Began { get; } = DateTime.UtcNow;
    public event Action? Changed;
    /// More thinking arrived.
    public event Action? Grew;
    private readonly System.Text.StringBuilder buffer = new();
    private bool painting;

    public bool IsThought => Record.At("type").Text() != "tool";
    public string Name => Record.At("name").Text() ?? "";
    public string? Pages => Record.At("args").At("pages").Text();
    public double Ms => Record.At("ms").Number() ?? 0;
    public int Size => (int)(Record.At("size").Number() ?? 0);
    public bool Runs => Record.At("state").Text() == "run";
    /// A saved step can still say "run" if the app closed midway. Only the current reply runs.
    public StepState State(bool current) => Record.At("state").Text() switch
    {
        "run" => current ? StepState.Run : StepState.Stop,
        "fail" => StepState.Fail,
        "stop" => StepState.Stop,
        _ => StepState.Done,
    };
    /// Thinking arrives a few letters at a time. The view follows several times a second.
    public async void Append(string delta)
    {
        buffer.Append(delta);
        if (painting) return;
        painting = true;
        await Task.Delay(80);
        painting = false;
        Text = buffer.ToString();
        Grew?.Invoke();
    }
    public void Fill(string text)
    {
        buffer.Clear().Append(text);
        Text = text;
        Grew?.Invoke();
    }
    public void End(StepState state, double? ms = null, JsonNode? error = null)
    {
        var next = Record.Copy();
        next["ms"] = (long)Math.Round(ms ?? (DateTime.UtcNow - Began).TotalMilliseconds, MidpointRounding.AwayFromZero);
        next["state"] = state.ToString().ToLowerInvariant();
        if (IsThought) next["size"] = buffer.Length;
        if (error is not null) next["error"] = new JsonObject { ["code"] = error.At("code")?.DeepClone(), ["params"] = error.At("params")?.DeepClone() };
        Record = next;
        Changed?.Invoke();
    }
    internal void Settled(bool failed)
    {
        (Loaded, Failed) = (!failed, failed);
        Changed?.Invoke();
    }

    private static readonly Dictionary<string, string> Titles = new()
    {
        ["read_turns"] = "翻看之前的对话", ["read_aloud"] = "朗读课文", ["search_memory"] = "查找记忆", ["remember"] = "记下一件事", ["forget"] = "忘掉一件事",
    };
    /// The backend sends a code and, for its own records, a Chinese sentence. Only these show.
    private static readonly Dictionary<string, string> Reasons = new()
    {
        ["page_out_of_range"] = "这份 PDF 只有 {total} 页，没有第 {page} 页。", ["too_many_pages"] = "一次最多读 {max} 页。",
        ["bad_pages"] = "页码写得不对。", ["file_missing"] = "附件已删除或找不到。", ["timeout"] = "用时太久，已经停下。",
        ["cancelled"] = "已停止。", ["denied"] = "这一轮不能用这个工具。", ["failed"] = "没能完成，可以再问一次。",
    };
    public string Label(bool current)
    {
        if (!IsThought)
        {
            if (Name != "read_pdf") return Tr(Titles.GetValueOrDefault(Name) ?? "使用工具");
            var file = File ?? "PDF";
            return Pages is { } pages ? Tr("读取 {file} 第 {pages} 页", ("file", file), ("pages", pages)) : Tr("读取 {file}", ("file", file));
        }
        return State(current) switch
        {
            StepState.Run => Tr("正在思考"),
            StepState.Stop => Ms > 0 ? Tr("思考了 {n} 秒，已停止", ("n", Numbers.Seconds(Ms))) : Tr("思考已停止"),
            _ => Tr("已思考 {n} 秒", ("n", Numbers.Seconds(Ms))),
        };
    }
    public string Reason
    {
        get
        {
            var error = Record.At("error");
            var known = (error.At("params") as JsonObject ?? []).Select(p => (p.Key, Value: (object?)p.Value.Text() ?? (p.Value.Number() is { } n ? (long)n : null))).Where(p => p.Value is not null);
            return Tr(Reasons.GetValueOrDefault(error.At("code").Text() ?? "") ?? Reasons["failed"], [.. known.Select(p => (p.Key, p.Value!))]);
        }
    }
    /// The thinking of a turn in one piece, cut up again by the saved lengths. Lengths count UTF-16
    /// units, as the web interface saved them. If they do not add up, every part gets the whole text.
    public static string[] Cut(string text, IReadOnlyList<int> sizes)
    {
        if (sizes.Sum() != text.Length) return [.. sizes.Select(_ => text)];
        var at = 0;
        return [.. sizes.Select(size => text.Substring((at += size) - size, size))];
    }
}

/// Numbers as the interface writes them.
public static class Numbers
{
    public static int Seconds(double ms) => Math.Max(1, (int)Math.Round(ms / 1000, MidpointRounding.AwayFromZero));
    public static string SecondsText(double ms)
    {
        var s = ms / 1000;
        return Tr("{n} 秒", ("n", s < 1 ? s.ToString("0.0", CultureInfo.InvariantCulture) : s < 10 ? One(s) : ((int)Math.Round(s, MidpointRounding.AwayFromZero)).ToString(CultureInfo.InvariantCulture)));
    }
    /// At most one decimal, and none when it is zero.
    public static string One(double n) => n.ToString("0.#", CultureInfo.InvariantCulture);
    public static string Bytes(double n) =>
        n >= 1e9 ? One(n / 1e9) + " GB" : n >= 1e6 ? One(n / 1e6) + " MB" : n > 0 ? $"{Math.Max(1, (int)Math.Round(n / 1000, MidpointRounding.AwayFromZero))} KB" : "0 MB";
    public static string Grouped(long n) => n.ToString("#,0", CultureInfo.InvariantCulture);
}