using System.Globalization;
using System.Text.Json.Nodes;
using static StudyPal.Language;

namespace StudyPal;

public sealed record Money(double Amount, string Currency)
{
    /// The backend estimates the cost. An amount too small to show is never rounded to zero.
    public string Text(bool about = false)
    {
        var (sign, digits) = Currency == "USD" ? ("$", 3) : ("¥", 2);
        string Shown(double n) => sign + n.ToString("F" + digits, CultureInfo.InvariantCulture);
        var least = Math.Pow(10, -digits);
        if (Amount > 0 && Amount < least) return Tr("不到 {cost}", ("cost", Shown(least)));
        return about ? Tr("约 {cost}", ("cost", Shown(Amount))) : Shown(Amount);
    }
}
public sealed record Tokens(double Input, double Cached, double Output, double Reasoning, Money? Cost)
{
    public static Tokens? Read(JsonNode? json)
    {
        if (json.At("input").Number() is not { } input) return null;
        double Part(string key) => json.At(key).Number() ?? 0;
        var cost = json.At("cost");
        return new(input, Part("cache_hit"), Part("output"), Part("reasoning"),
            cost.At("amount").Number() is { } amount && cost.At("currency").Text() is { } currency ? new(amount, currency) : null);
    }
    public static Tokens? Sum(Tokens? a, Tokens? b)
    {
        if (a is null || b is null) return a ?? b;
        // A total has a price only if every part of it has one, in the same currency.
        var cost = a.Cost is { } one && b.Cost is { } other && one.Currency == other.Currency ? one with { Amount = one.Amount + other.Amount } : null;
        return new(a.Input + b.Input, a.Cached + b.Cached, a.Output + b.Output, a.Reasoning + b.Reasoning, cost);
    }
    /// 71,200 tokens read as 7.1 万 in Chinese and 71.2K in English.
    public static string Count(double n)
    {
        if (!IsEnglish) return n >= 1e4 ? Numbers.One(n / 1e4) + " 万" : Numbers.Grouped((long)n);
        return n >= 1e6 ? Numbers.One(n / 1e6) + "M" : n >= 1e5 ? $"{Math.Round(n / 1000, MidpointRounding.AwayFromZero)}K" : n >= 1000 ? Numbers.One(n / 1000) + "K" : ((long)n).ToString(CultureInfo.InvariantCulture);
    }
    public string Brief => Count(Input + Output) + (Cost is { } cost ? " · " + cost.Text() : "");
}
public sealed record ContextUse(double Used, double Limit, double Window, double CompactAt, IReadOnlyDictionary<string, double> Parts)
{
    public static ContextUse? Read(JsonNode? json)
    {
        if (json.At("used").Number() is not { } used || json.At("limit").Number() is not { } limit || limit <= 0) return null;
        Dictionary<string, double> parts = [];
        foreach (var part in json.At("parts").Items()) parts.TryAdd(part.At("key").Text() ?? "", part.At("tokens").Number() ?? 0);
        return new(used, limit, json.At("window").Number() ?? 0, json.At("compact_at").Number() ?? limit, parts);
    }
    public static readonly (string Key, string Name)[] Names =
        [("history", "之前的问答"), ("summary", "较早内容的摘要"), ("memory", "小派记住的事"), ("scene", "当前纸面"), ("input", "这次的问题"), ("system", "辅导规则"), ("tools", "工具说明")];
    public bool High => Used >= CompactAt;
    public string Share(double n) => n / Limit * 100 is > 0 and < 0.1 ? "<0.1%" : Numbers.One(n / Limit * 100) + "%";
}
/// Older messages were summarized, or left out of one answer because the request was too long.
public sealed class Compaction(JsonObject record, string? afterTurn)
{
    public JsonObject Record { get; } = record;
    /// The turn it is shown after.
    public string? AfterTurn { get; internal set; } = afterTurn;
    public string Id => Record.At("id").Text() ?? "";
    public string State => Record.At("state").Text() ?? "finished";
    public bool Omitted => Record.At("kind").Text() == "omitted";
    public bool Running => State == "started";
    internal void Update(JsonObject row)
    {
        foreach (var (key, value) in row) Record[key] = value?.DeepClone();
    }
    public string Label => Tr((Omitted, State) switch
    {
        (true, "started") => "内容太长，正在略过较早的几轮",
        (true, "failed") => "内容太长，没能略过较早的几轮",
        (true, _) => "这次回答略过了较早的几轮",
        (_, "started") => "正在自动整理上下文",
        (_, "failed") => "这次没有整理成功",
        _ => "已自动整理上下文",
    });
    public List<(string Name, string Value)> Rows(double limit)
    {
        string Percent(double n) => Numbers.One(n / limit * 100) + "%";
        var failed = State == "failed";
        List<(string, string)> rows = [];
        if (Record.At("turns").Number() is > 0 and var turns) rows.Add((Tr(Omitted ? "略过了" : "整理了"), Tr("较早的 {n} 轮", ("n", (int)turns))));
        if (Record.At("before").Number() is > 0 and var before)
            rows.Add((Tr("占用"), Percent(before) + (Record.At("after").Number() is > 0 and var after && !Running ? " → " + Percent(after) : "")));
        rows.Add((Tr("结果"), Tr(Running ? "还没有结果"
            : Omitted ? failed ? "对话还在。可以开始新对话，或者减少附件。" : "只有这次回答没看它们，也没有写摘要。原文没有删，往上翻还能看到。"
            : failed ? "对话不受影响，之后会再试。" : "较早的内容变成了摘要。原文没有删，往上翻还能看到。")));
        if (!Running && Record.At("ms").Number() is >= 100 and var ms) rows.Add((Tr("用时"), Numbers.SecondsText(ms)));
        return rows;
    }
}

/// Tokens and cost of the open chat, and how full its context is.
public sealed class ChatUsage
{
    private readonly Library library;
    private readonly Backend backend;
    private readonly Func<bool> pending;
    private JsonNode? total;
    private bool running, reported;
    private int request;
    /// The running or last turn, by its id. The saved total does not include a running one.
    public (string Id, Tokens Tokens)? Turn { get; private set; }
    public ContextUse? Context { get; private set; }
    private readonly List<Compaction> compactions = [];
    /// A whole turn went by and the service never said what it used.
    public bool Unreported { get; private set; }
    public event Action? Changed;

    public ChatUsage(Library library, Backend backend, Func<bool> pending)
    {
        (this.library, this.backend, this.pending) = (library, backend, pending);
        backend.Listen(BackendEvent.BackgroundUsage, data => { if (data.At("conversation_id").Text() == library.Current.Id) Load(keep: true); });
        backend.Listen(BackendEvent.Compaction, Compacted);
    }
    public async void Load(bool keep = false)
    {
        if (!keep)
        {
            (total, Turn, Context) = (null, null, null);
            compactions.Clear();
            running = reported = Unreported = false;
            Changed?.Invoke();
        }
        var (tag, chat, language) = (++request, library.Current.Id, Current);
        var usage = library.Work.Add(() => backend.ChatUsage(chat, language));
        var fill = library.Work.Add(() => backend.ChatContext(chat));
        var rows = library.Work.Add(() => backend.Compactions(chat));
        async Task<T?> Try<T>(Task<T> task) { try { return await task; } catch (BackendException) { return default; } }
        var (all, context, list) = (await Try(usage), await Try(fill), await Try(rows));
        if (tag != request || chat != library.Current.Id) return;
        total = all;
        if (!pending())
        {
            running = total is null && Turn is not null; // The saved total has the last turn in it.
            if (ContextUse.Read(context) is { Used: > 0 } use) Context = use;
        }
        foreach (var row in (list ?? []).OfType<JsonObject>())
        {
            if (compactions.Find(c => c.Id == row.At("id").Text()) is { } known) known.AfterTurn = row.At("after_turn").Text();
            else
            {
                var mine = row.Copy();
                if (mine.At("state") is null) mine["state"] = "finished";
                compactions.Add(new(mine, row.At("after_turn").Text()));
            }
        }
        Changed?.Invoke();
    }
    /// One request of the running turn.
    public void Add(JsonNode? data)
    {
        if (Tokens.Read(data) is not { } tokens) return;
        var id = data.At("turn_id").Text() ?? "";
        Turn = (id, Turn is { } turn && turn.Id == id ? Tokens.Sum(turn.Tokens, tokens)! : tokens);
        running = reported = true;
        Changed?.Invoke();
    }
    public void SetContext(JsonNode? data)
    {
        if (data.At("conversation_id").Text() != library.Current.Id) return;
        Context = ContextUse.Read(data);
        Changed?.Invoke();
    }
    /// The turn is in the database before the reply completes. A stopped one follows shortly.
    public async void Finish(bool stopped = false)
    {
        var chat = library.Current.Id;
        if (!reported && !stopped) (Unreported, Turn) = (true, null);
        reported = false;
        Changed?.Invoke();
        if (stopped) await Task.Delay(1500);
        if (chat == library.Current.Id && !pending()) Load(keep: true);
    }
    public Tokens? Background => Tokens.Read(total.At("background"));
    /// A background receipt may refresh the total after this answer was stored but before its
    /// completion arrives. It is never counted twice.
    private bool Ahead => running && Turn is { } turn && total.At("last_turn_id").Text() != turn.Id;
    public Tokens? Answer => Ahead ? Tokens.Sum(Tokens.Read(total.At("answer")), Turn?.Tokens) : Tokens.Read(total.At("answer"));
    public Tokens? All => Ahead ? Tokens.Sum(Answer, Background) : Tokens.Read(total);

    internal void Compacted(JsonNode? data)
    {
        if (data is not JsonObject row || row.At("conversation_id").Text() != library.Current.Id) return;
        if (compactions.Find(c => c.Id == row.At("id").Text()) is { } known) known.Update(row);
        else
        {
            // Summarizing before a question is sent belongs to the turn before it.
            var anchors = library.Current.Messages.Select(m => m.Anchor).OfType<string>().ToList();
            var last = anchors.LastOrDefault();
            compactions.Add(new(row.Copy(), (row.At("trigger").Text() == "before_send" ? anchors.FindLast(a => a != last) : null) ?? last));
        }
        Changed?.Invoke();
        if (row.At("state").Text() == "finished") Load(keep: true);
    }
    /// The lines that belong after the last message of a turn.
    public IEnumerable<Compaction> RowsAfter(ChatMessage message, ChatMessage? next) =>
        message.Anchor is not { } anchor || next?.Anchor == anchor ? [] : compactions.Where(c => c.AfterTurn == anchor);
    public bool Summarizing => compactions.Any(c => c.Running && !c.Omitted);
}