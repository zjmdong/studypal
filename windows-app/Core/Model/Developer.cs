using System.Text.Json.Nodes;
using static StudyPal.Language;

namespace StudyPal;

/// Records of recent turns, for people who work on StudyPal. Off until Ctrl+Shift+D.
public sealed class Developer
{
    private readonly Library library;
    private readonly Backend backend;
    private readonly WorkQueue work = new();
    private int request;
    private bool open;
    private string? selected;

    public bool Enabled { get; private set; }
    /// Debug builds of the backend can play a turn without a service.
    public bool HasDemo { get; private set; }
    public bool Playing { get; private set; }
    public IReadOnlyList<JsonNode> Rows { get; private set; } = [];
    /// What the last action did. The panel covers the usual place for it.
    public string Said { get; private set; } = "";
    public event Action? Changed;

    public Developer(Library library, Backend backend)
    {
        (this.library, this.backend) = (library, backend);
        backend.Listen(BackendEvent.DeveloperTurn, _ => Refresh());
    }
    public void Start() => Set(library.Store["developerMode"].Flag() ?? false);
    public void Toggle() => Set(!Enabled);
    private void Set(bool on) => library.Report(work.Add(async () =>
    {
        HasDemo = await backend.SetDeveloperMode(on);
        Enabled = on;
        library.Store["developerMode"] = on;
        if (!on) Open = false;
        Changed?.Invoke();
    }));

    /// The panel is on the screen.
    public bool Open
    {
        get => open;
        set
        {
            if (open == value) return;
            open = value;
            request++;
            (Rows, selected, Said) = ([], null, "");
            if (value) Refresh();
            Changed?.Invoke();
        }
    }
    private async void Refresh()
    {
        if (!Enabled || !open) return;
        var mine = ++request;
        try
        {
            var rows = await backend.DeveloperTurns();
            if (mine != request) return;
            Rows = rows;
            Changed?.Invoke();
        }
        catch (BackendException error) { if (mine == request) Say(error.Message); }
    }
    public static string Id(JsonNode? row) => row.At("turn_id").Text() ?? "";
    public JsonNode? Current => Rows.FirstOrDefault(row => Id(row) == selected) ?? Rows.FirstOrDefault();
    public void Select(string id)
    {
        if (selected == id) return;
        selected = id;
        Changed?.Invoke();
    }
    private void Say(string text)
    {
        Said = UiError(text);
        Changed?.Invoke();
    }
    public async Task Export()
    {
        try { Say(Tr("已导出到 {path}", ("path", await backend.ExportDeveloperTurn(Id(Current))))); } catch (BackendException error) { Say(error.Message); }
    }
    public async Task Demo()
    {
        Playing = true;
        Changed?.Invoke();
        try { await backend.DeveloperDemo(); } catch (BackendException error) { Said = UiError(error.Message); }
        Playing = false;
        Changed?.Invoke();
    }
}
