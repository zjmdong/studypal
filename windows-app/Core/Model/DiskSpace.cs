using System.Text.Json.Nodes;
using static StudyPal.Language;

namespace StudyPal;

public sealed record SpaceStats(double Limit, double Used, IReadOnlyDictionary<string, double> ByKind, string State);
public sealed record CleanGroup(string Reason, long Count, double Bytes);
/// What cleaning would delete, to be agreed to.
public sealed record CleanQuestion(IReadOnlyList<CleanGroup> Groups, double Bytes, double Remaining, bool Enough, bool Smaller, bool Needed, bool Bigger, string Note);

/// How much room attachments take, its limit, and cleaning up. Nothing is deleted until the
/// person has seen what would go and said yes.
public sealed class DiskSpace
{
    /// Null when the backend cannot measure storage.
    public SpaceStats? Stats { get; private set; }
    public static readonly double[] Limits = [2, 5, 10, 20, 50];
    private static readonly string[] States = ["ok", "near", "full"];
    private readonly Library library;
    private readonly Backend backend;
    private string notice = "", told = "ok";
    private bool asking;
    public event Action? Changed;
    public event Action? Cleaned;
    /// Shows the question. True to clean.
    public Func<CleanQuestion, Task<bool>> Ask { get; set; } = _ => Task.FromResult(false);

    public DiskSpace(Library library, Backend backend)
    {
        (this.library, this.backend) = (library, backend);
        backend.Listen(BackendEvent.StorageState, data =>
        {
            var state = data.At("state").Text() ?? "";
            notice = state == told ? "" : state;
            _ = Load();
        });
    }
    public bool Full => Stats?.State == "full";
    public double Ratio => Stats is { } stats ? stats.Used / stats.Limit : 0;

    public async Task Load()
    {
        var first = Stats is null;
        try
        {
            var found = await backend.StorageStats();
            Stats = new(found.At("limit").Number()!.Value, found.At("used").Number()!.Value,
                (found.At("by_kind") as JsonObject ?? []).ToDictionary(p => p.Key, p => p.Value.Number() ?? 0), found.At("state").Text() ?? "ok");
        }
        catch (Exception e) when (e is BackendException or InvalidOperationException) { Stats = null; }
        Changed?.Invoke();
        if (Stats is null) return;
        // The event of startup may come before anyone listens.
        if (first && notice.Length == 0) notice = Stats.State;
        if (Array.IndexOf(States, Stats.State) is >= 0 and var now && now < Array.IndexOf(States, told)) told = Stats.State;
        Tell();
    }
    /// A reminder never interrupts a live session.
    public void Tell()
    {
        if (notice.Length == 0 || library.Live || Stats is null) return;
        var news = notice;
        notice = "";
        if (news == "ok" || news == told) return;
        told = Stats.State;
        if (Full) AskToClean();
        else if (Stats.State == "near") library.Say(Tr("存储空间用了 {n}%", ("n", (int)Math.Round(Ratio * 100, MidpointRounding.AwayFromZero))), "去清理", () => library.Board = Board.Files);
    }
    /// Files were deleted some other way than by cleaning.
    public void Tidied() => Cleaned?.Invoke();
    /// Is there room for new attachments? If not, offers to clean up.
    public async Task<bool> Room(long bytes)
    {
        if (Stats is null) return true;
        var fine = !Full;
        try { fine = (await backend.CheckStorage(bytes)).At("ok").Flag() ?? fine; } catch (BackendException) { }
        if (fine) return true;
        await Load();
        AskToClean(needed: true);
        return false;
    }
    /// A message was stored without its attachments, because there was no room for them.
    public async void Refused()
    {
        await Load();
        library.Say("空间不够，附件没有存下，文字已经保存。");
        if (!library.Live) AskToClean(needed: true);
    }
    public void AskToClean(bool? needed = null)
    {
        if (Stats is { } stats) _ = Clean(stats.Limit, needed ?? Full);
    }
    /// False when the person chose not to clean up for a limit that is too small.
    public async Task<bool> SetLimit(double limit)
    {
        if (Stats is not { } stats || limit == stats.Limit) return true;
        if (stats.Used > limit && !await Clean(limit, Full)) return false;
        await backend.SetStorageLimit((long)limit);
        await Load();
        return true;
    }
    /// Shows what would go, for the current limit or a smaller one. True once cleaned.
    public async Task<bool> Clean(double limit, bool needed)
    {
        if (asking || Stats is not { } stats) return false;
        asking = true;
        try
        {
            for (var note = "";;)
            {
                var plan = await backend.StoragePlan((long)limit);
                var smaller = limit != stats.Limit;
                CleanQuestion question = new([.. plan.At("groups").Items().Select(g => new CleanGroup(g.At("reason").Text() ?? "", (long)(g.At("count").Number() ?? 0), g.At("bytes").Number() ?? 0))],
                    plan.At("bytes").Number() ?? 0, plan.At("remaining").Number() ?? 0, plan.At("enough").Flag() ?? false,
                    smaller, needed, !smaller && needed && stats.Limit < Limits[^1] * 1e9, note);
                if (!await Ask(question)) return false;
                try
                {
                    var done = await backend.CleanStorage(plan.At("token").Text() ?? "");
                    library.Say(Tr("已清理 {size}", ("size", Numbers.Bytes(done.At("bytes").Number() ?? 0))));
                    await Load();
                    Cleaned?.Invoke();
                    return true;
                }
                // Nothing was deleted: show a new list and ask again.
                catch (BackendException error) when (error.Code == "plan_expired") { note = "清单已过期，请重新确认。"; }
                catch (BackendException error) when (error.Code == "clean_failed") { note = "刚才没有清理成功，请重新确认。"; }
            }
        }
        catch (BackendException error)
        {
            library.Say(error);
            return false;
        }
        finally { asking = false; }
    }
}