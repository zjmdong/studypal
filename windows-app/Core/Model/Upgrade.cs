using System.Text.Json;
using System.Text.Json.Nodes;

namespace StudyPal;

/// The first launch after an update from the web interface. Settings and conversations are taken
/// over once each; what fails is tried again at the next launch.
public sealed class Upgrade
{
    private const string Prefix = "studypal.desktop.", SettingsDone = "upgrade.settings", HistoryDone = "upgrade.history";
    private readonly Store store;
    private readonly WebStorage storage;
    private readonly Dictionary<string, string>? items;
    /// The old settings are there and could not be read.
    public bool Failed { get; }

    /// `browser` is the folder of the old interface's browser. Call before the settings are read:
    /// this fills `store`. What was saved here already wins.
    public Upgrade(Store store, string browser)
    {
        this.store = store;
        storage = new(Path.Combine(browser, "Default"));
        if (Done(SettingsDone) && Done(HistoryDone)) return;
        try
        {
            items = storage.Items();
            if (Done(SettingsDone)) return;
            foreach (var (key, value) in Values(items)) store[key] ??= value;
            store[SettingsDone] = true;
        }
        catch (Exception e) when (e is UnreadableException or IOException or UnauthorizedAccessException)
        {
            items = null;
            Failed = true;
        }
    }
    private bool Done(string part) => store[part].Flag() == true;

    /// The settings and small values among `items`, by the name they have in `Store`.
    public static Dictionary<string, JsonNode> Values(Dictionary<string, string> items)
    {
        Dictionary<string, JsonNode> values = [];
        foreach (var (key, text) in items)
        {
            if (!key.StartsWith(Prefix, StringComparison.Ordinal) || key.StartsWith(Prefix + "history", StringComparison.Ordinal)) continue;
            try { if (JsonNode.Parse(text) is { } value) values[key[Prefix.Length..]] = value; } catch (JsonException) { /* As good as not there. */ }
        }
        // The first versions kept the wake words by themselves.
        foreach (var key in new[] { "zh", "en" })
        {
            if (items.GetValueOrDefault(key) is not { Length: > 0 } word) continue;
            if (values.GetValueOrDefault("prefs") is not JsonObject prefs) values["prefs"] = prefs = [];
            if (prefs.At(key).Text() is null) prefs[key] = word;
        }
        return values;
    }

    /// Versions before 0.3.0 kept conversations in the browser too. Hands them to the backend, which
    /// adds each one only once. Throws what a file or the backend may throw.
    public async Task History(Backend backend)
    {
        if (items is null || Done(HistoryDone)) return;
        if (!items.ContainsKey(Prefix + "history.sqlite") && items.TryGetValue(Prefix + "history", out var text))
        {
            JsonArray chats;
            try { chats = JsonNode.Parse(text) as JsonArray ?? throw new UnreadableException("no list of conversations"); }
            catch (JsonException e) { throw new UnreadableException("no list of conversations", e); }
            JsonArray files = [];
            HashSet<string> seen = [];
            foreach (var chat in chats)
            {
                if (chat.At("id").Text() is not { } id) continue;
                // One file at a time: together they can be very large.
                foreach (var name in chat.At("messages").Items().SelectMany(message => message.At("attachments").Items()).Select(file => file.At("id").Text()).OfType<string>())
                {
                    if (!seen.Add(name)) continue;
                    var file = await Task.Run(() => storage.File(name));
                    if (file.At("chat").Text() == id && file.At("name").Text() is not null && file.At("text").Text() is not null && file.At("images") is JsonArray images && images.All(image => image.Text() is not null))
                        files.Add(await backend.StageLegacyFile(id, file!));
                    else backend.Log("history", "missing or malformed legacy attachment");
                }
            }
            await backend.ImportLegacyHistory(chats, files);
        }
        store[HistoryDone] = true;
    }
}
