// Makes Core/Strings/en.json from the Mac app's catalogue: dotnet run strings.cs <catalogue> <en.json>
using System.Text.Encodings.Web;
using System.Text.Json;

var texts = new SortedDictionary<string, string>(StringComparer.Ordinal);
foreach (var entry in JsonDocument.Parse(File.ReadAllText(args[0])).RootElement.GetProperty("strings").EnumerateObject())
{
    if (!entry.Value.TryGetProperty("localizations", out var languages) || !languages.TryGetProperty("en", out var english))
        throw new InvalidDataException($"no English text: {entry.Name}");
    texts[entry.Name] = english.GetProperty("stringUnit").GetProperty("value").GetString()!;
}
using var file = File.Create(args[1]);
using (var json = new Utf8JsonWriter(file, new() { Indented = true, NewLine = "\n", Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping }))
{
    json.WriteStartObject();
    foreach (var (key, text) in texts) json.WriteString(key, text);
    json.WriteEndObject();
}
file.WriteByte((byte)'\n');
Console.WriteLine($"{texts.Count} texts");
