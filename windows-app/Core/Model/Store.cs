using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace StudyPal;

/// Small values kept between launches, in one JSON file. They use the names and the JSON the web
/// interface kept in localStorage, so an upgrade can carry them over as they are.
public sealed class Store
{
    private readonly string file;
    private readonly JsonObject values;
    /// The file is there and could not be opened. It is never written over: it holds the real settings.
    private bool unread;

    /// The newest values are only in memory. The next change tries to save all of them again.
    public bool Unsaved { get; private set; }
    /// Saving began to fail.
    public event Action? Failed;

    public Store(string folder)
    {
        file = Path.Combine(folder, "interface.json");
        values = Read();
    }
    private JsonObject Read()
    {
        JsonObject found = [];
        unread = Unsaved = !Try(() =>
        {
            if (!File.Exists(file)) return;
            try { found = (JsonObject)JsonNode.Parse(File.ReadAllText(file))!; }
            catch (Exception e) when (e is JsonException or InvalidCastException or NullReferenceException)
            {
                // Kept for a closer look, and out of the way of the next save.
                File.Move(file, Path.ChangeExtension(file, ".broken.json"), true);
            }
        });
        return found;
    }
    private void Save()
    {
        var saved = !unread && Try(() =>
        {
            // Never leaves half a file behind.
            Directory.CreateDirectory(Path.GetDirectoryName(file)!);
            File.WriteAllText(file + ".new", Json.Write(values), new UTF8Encoding(false));
            File.Move(file + ".new", file, true);
        });
        var before = Unsaved;
        Unsaved = !saved;
        if (Unsaved && !before) Failed?.Invoke();
    }
    /// A virus scanner may hold a file for a moment. False when it still does not work, such as on a full disk.
    private static bool Try(Action work)
    {
        for (var left = 3; ; left--)
        {
            try
            {
                work();
                return true;
            }
            catch (Exception e) when (e is IOException or UnauthorizedAccessException)
            {
                if (left == 0) return false;
                Thread.Sleep(30);
            }
        }
    }
    public JsonNode? this[string key]
    {
        get => values.At(key);
        set
        {
            if (!Unsaved && Json.Same(values.At(key), value)) return;
            values[key] = value?.DeepClone();
            Save();
        }
    }
}
