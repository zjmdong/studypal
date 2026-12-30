using System.Text.Json.Nodes;
using static StudyPal.Language;

namespace StudyPal;

/// Recording a wake word five times. The backend listens, checks each try and says what comes next.
public sealed class WakeTraining
{
    private static readonly string[] Guides = ["请说出这个词", "低头看着桌面，再说一次", "这次轻声一点", "说完唤醒词，接着问一个简短的问题", "最后一次，像平时一样说"];

    public IReadOnlyList<string> Words { get; }
    public string Phrase { get; private set; }
    public int Step { get; private set; } = 1;
    public string Guide { get; private set; } = "";
    public bool Finished { get; private set; }
    public event Action? Changed;
    /// The new profile, and then once more when the view may close.
    public event Action<JsonNode>? Trained;
    public event Action? Closed;

    private readonly Backend backend;
    private readonly Prefs setup;
    private int revision;
    private int? job;
    /// Numbers and the running worker are shared: the microphone is let go before it is opened again.
    private static int serial;
    private static Task worker = Task.CompletedTask;

    public WakeTraining(Backend backend, Prefs setup)
    {
        (this.backend, this.setup, Words) = (backend, setup, setup.WakeWords);
        var wanted = setup["customWake"].Length > 0 ? setup["customWake"] : setup[IsEnglish ? "en" : "zh"];
        Phrase = Words.Contains(wanted) ? wanted : Words.FirstOrDefault() ?? "";
    }

    private void Show(int step, string phase, string message = "")
    {
        Step = Math.Clamp(step, 1, 5);
        Guide = message.Length > 0 ? UiError(message) : Tr(phase switch { "prepare" => "正在准备麦克风…", "check" => "正在确认…", "done" => "录入完成", _ => Guides[Step - 1] });
        Changed?.Invoke();
    }
    public void Start(string? word = null)
    {
        if (Finished) return;
        if (word is not null) Phrase = word;
        revision++;
        Cancel();
        Show(1, "prepare");
        worker = Work(revision, Phrase, worker);
    }
    private async Task Work(int mine, string phrase, Task before)
    {
        await before;
        if (mine != revision) return;
        var id = ++serial;
        job = id;
        var events = backend.OpenChannel(packet =>
        {
            var phase = packet.Json.At("phase").Text() ?? "";
            if (mine == revision) Show((int)(packet.Json.At("step").Number() ?? 1), phase, packet.Json.At("message").Text() ?? "");
            // Cancelled before the backend knew about it.
            else if (phase == "prepare") Cancel(id);
        });
        try
        {
            var profile = await backend.TrainWakeWord(id, new JsonObject
            {
                ["zh"] = setup["zh"], ["en"] = setup["en"], ["custom"] = setup["customWake"], ["phrase"] = phrase,
                ["microphone"] = setup["microphone"], ["profiles"] = Json.Array(setup.WakeProfiles.Select(p => p?.DeepClone())),
            }, events);
            if (mine != revision || profile is null) return;
            Finished = true;
            Show(5, "done");
            Trained?.Invoke(profile);
            CloseSoon(mine);
        }
        catch (BackendException error)
        {
            if (mine == revision) Show(1, "error", error.Message);
        }
        finally
        {
            backend.CloseChannel(events);
            if (job == id) job = null;
        }
    }
    private async void CloseSoon(int mine)
    {
        await Task.Delay(900);
        if (mine == revision) Closed?.Invoke();
    }
    /// Done once the microphone is free again.
    public static Task Idle() => worker;
    public void Stop()
    {
        revision++;
        Cancel();
    }
    private void Cancel()
    {
        if (job is { } running) Cancel(running);
    }
    private async void Cancel(int id)
    {
        try { await backend.CancelWakeTraining(id); } catch (BackendException) { /* It is over already. */ }
    }
}
