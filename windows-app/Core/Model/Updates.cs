using static StudyPal.Language;

namespace StudyPal;

public enum UpdatePhase { Idle, Offer, Downloading, Verified, Installing }
public sealed record UpdateNotice(string Version, string Notes, string Source, bool Skipped);

/// Software updates: the check, the question, the download and the change to the new version. The backend
/// fetches, verifies and starts the installer; this keeps what the person sees.
public sealed class Updates
{
    private readonly Settings settings;
    private readonly Store store;
    private readonly Backend backend;
    private readonly Study study;
    /// The line below the button in the settings, in Chinese. The part of `failure` is already translated.
    private string result = "", failure = "";

    public UpdatePhase Phase { get; private set; }
    public bool Checking { get; private set; }
    public UpdateNotice? Notice { get; private set; }
    public double Received { get; private set; }
    public double? Total { get; private set; }
    /// The source the download comes from.
    public string From { get; private set; } = "";
    public event Action? Changed;
    /// Ends the app, so that the installer can replace it. The installer opens it again.
    public Action Leave { get; init; } = () => { };

    /// Development builds never look for updates, except in a test with a source on this computer.
    public static bool Possible => Identity.Official
#if DEBUG || STUDYPAL_TRIAL
        || Environment.GetEnvironmentVariable("STUDYPAL_UPDATE_ENDPOINT") is { Length: > 0 }
#endif
        ;

    public Updates(Settings settings, Store store, Backend backend, Study study)
    {
        (this.settings, this.store, this.backend, this.study) = (settings, store, backend, study);
        backend.Listen(BackendEvent.UpdateProgress, news =>
        {
            if (Phase != UpdatePhase.Downloading) return;
            (From, Received, Total) = (news.At("source").Text() ?? "", news.At("received").Number() ?? 0, news.At("total").Number());
            Changed?.Invoke();
        });
        settings.Changed += key =>
        {
            if (key is "updateAutomatic" or "updateSource") _ = Configure();
        };
        // The question waits for the end of a study session.
        var live = false;
        study.Changed += () =>
        {
            if (live == study.Live) return;
            live = study.Live;
            if (Phase != UpdatePhase.Idle) Changed?.Invoke();
        };
    }
    /// Once at the start of the app.
    public async void Start(TimeSpan later)
    {
        if (!Possible) return;
        await settings.Ready;
        await Configure();
        await Task.Delay(later);
        await Check(automatic: true);
    }
    private async Task Configure()
    {
        try { await backend.SetUpdateSettings(settings.All.On("updateAutomatic"), settings.All["updateSource"], store["skippedUpdate"].Text()); }
        catch (BackendException error) { Fail(error); }
    }

    /// Whether the question may be on the screen.
    public bool Asks => Phase != UpdatePhase.Idle && !study.Live;

    public async Task Check(bool automatic, string? source = null)
    {
        if (!Possible || Phase != UpdatePhase.Idle || Checking) return;
        var now = Ids.Now();
        // Once a day by itself.
        if (automatic && (!settings.All.On("updateAutomatic") || now - (store["updateCheckedAt"].Number() ?? 0) < 86_400_000)) return;
        (Checking, result) = (true, "正在检查更新");
        store["updateCheckedAt"] = now;
        Changed?.Invoke();
        try
        {
            var answer = await backend.CheckUpdate(source);
            failure = "";
            Notice = answer.At("version").Text() is { } version ? new(version, answer.At("notes").Text() ?? "", answer.At("source").Text() ?? "", answer.At("skipped").Flag() ?? false) : null;
            if (Notice is null) result = "已是最新版本";
            else if (automatic && Notice.Skipped) result = "已跳过此版本";
            else (result, Phase) = ("发现新版本 {version}", UpdatePhase.Offer);
        }
        catch (BackendException error) { Fail(error); }
        Checking = false;
        Changed?.Invoke();
    }
    public async Task Download()
    {
        if (Phase != UpdatePhase.Offer || study.Live || Notice is not { } notice) return;
        (Phase, failure, From, Received, Total) = (UpdatePhase.Downloading, "", notice.Source, 0, null);
        Changed?.Invoke();
        try
        {
            await backend.DownloadUpdate(notice.Version);
            if (Phase == UpdatePhase.Downloading) Phase = UpdatePhase.Verified;
        }
        catch (BackendException error)
        {
            // Stopped by the person.
            if (Phase != UpdatePhase.Downloading) return;
            Phase = UpdatePhase.Offer;
            Fail(error);
        }
        Changed?.Invoke();
    }
    public async Task Install()
    {
        if (Phase != UpdatePhase.Verified || study.Live) return;
        Phase = UpdatePhase.Installing;
        Changed?.Invoke();
        try
        {
            await backend.InstallUpdate();
            Leave();
        }
        catch (BackendException error)
        {
            // For example a "no" to the question of Windows. Nothing has changed.
            try { await backend.CancelUpdate(); } catch (BackendException) { }
            Phase = UpdatePhase.Offer;
            Fail(error);
        }
    }
    public void Dismiss()
    {
        if (Phase is UpdatePhase.Idle or UpdatePhase.Installing) return;
        var stop = Phase is UpdatePhase.Downloading or UpdatePhase.Verified;
        Phase = UpdatePhase.Idle;
        if (stop)
        {
            result = "已取消下载";
            _ = Cancel();
        }
        Changed?.Invoke();
    }
    private async Task Cancel()
    {
        try { await backend.CancelUpdate(); } catch (BackendException error) { Fail(error); }
    }
    public async Task Skip()
    {
        if (Phase != UpdatePhase.Offer || Notice is not { } notice) return;
        try
        {
            await backend.SkipUpdate(notice.Version);
            store["skippedUpdate"] = notice.Version;
            (Phase, result) = (UpdatePhase.Idle, "已跳过此版本");
            Changed?.Invoke();
        }
        catch (BackendException error) { Fail(error); }
    }
    private void Fail(BackendException error)
    {
        result = "更新失败 · {detail}";
        // One part for each source: "github: …".
        failure = string.Join(" · ", error.Message.Split(" · ").Select(part =>
        {
            var gap = part.IndexOf(": ", StringComparison.Ordinal);
            // The connection was lost in the middle of the download.
            static string Say(string error) => error.Contains("error decoding response body") ? Tr("网络连接失败，请检查网络后重试。") : UiError(error);
            return gap > 0 && part[..gap].All(char.IsAsciiLetter) ? part[..(gap + 2)] + Say(part[(gap + 2)..]) : Say(part);
        }));
        Changed?.Invoke();
    }

    public string Result => result.Length == 0 ? "" : Tr(result, ("version", Notice?.Version ?? ""), ("detail", failure));
    /// What the question says about the state of the update.
    public string Status => Phase switch
    {
        UpdatePhase.Downloading => Tr("正在从 {source} 下载 · {size} MB", ("source", From switch { "github" => "GitHub", "cloudflare" => "Cloudflare", _ => From }), ("size", (Received / 1_048_576).ToString("0.0", System.Globalization.CultureInfo.InvariantCulture))),
        UpdatePhase.Verified or UpdatePhase.Installing => Tr("安装包已验证。Windows 将请求管理员权限，安装后会重新打开 StudyPal。"),
        _ => failure.Length == 0 ? "" : Tr("更新失败 · {detail}", ("detail", failure)),
    };
}
