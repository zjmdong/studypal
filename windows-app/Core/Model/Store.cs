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

    public Store(string folder)
    {
        file = Path.Combine(folder, "interface.json");
        values = Read();
    }
    private JsonObject Read()
    {
        if (!File.Exists(file)) return [];
        try { return (JsonObject)JsonNode.Parse(File.ReadAllText(file))!; }
        catch (Exception e) when (e is JsonException or InvalidCastException or NullReferenceException)
        {
            // Kept for a closer look, and out of the way of the next save.
            File.Move(file, Path.ChangeExtension(file, ".broken.json"), true);
            return [];
        }
    }
    public JsonNode? this[string key]
    {
        get => values.At(key);
        set
        {
            if (Json.Same(values.At(key), value)) return;
            values[key] = value?.DeepClone();
            // Never leaves half a file behind.
            Directory.CreateDirectory(Path.GetDirectoryName(file)!);
            File.WriteAllText(file + ".new", Json.Write(values), new UTF8Encoding(false));
            File.Move(file + ".new", file, true);
        }
    }
}
