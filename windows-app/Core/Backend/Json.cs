using System.Text.Json;
using System.Text.Json.Nodes;
using System.Text.Json.Serialization;

namespace StudyPal;

/// Reading JSON whose shape is not certain: a missing or different value is null, never an error.
/// Messages stay `JsonObject`s, so they keep fields this version does not know about.
public static class Json
{
    public static JsonNode? At(this JsonNode? node, string key) => node is JsonObject o && o.TryGetPropertyValue(key, out var value) ? value : null;
    public static string? Text(this JsonNode? node) => node is JsonValue v && v.TryGetValue(out string? text) ? text : null;
    public static bool? Flag(this JsonNode? node) => node is JsonValue v && v.TryGetValue(out bool flag) ? flag : null;
    /// A value made here knows only its own type, unlike one that was read.
    public static double? Number(this JsonNode? node) => node is not JsonValue v || v.GetValueKind() != JsonValueKind.Number ? null
        : v.TryGetValue(out double number) ? number : v.TryGetValue(out long whole) ? whole : v.TryGetValue(out int small) ? small : double.Parse(v.ToJsonString(), System.Globalization.CultureInfo.InvariantCulture);
    public static IEnumerable<JsonNode?> Items(this JsonNode? node) => node as JsonArray ?? [];
    public static bool Same(JsonNode? a, JsonNode? b) => JsonNode.DeepEquals(a, b);
    public static JsonObject Copy(this JsonObject o) => (JsonObject)o.DeepClone();
    public static JsonArray Array(IEnumerable<JsonNode?> items) => new([.. items]);

    /// Text for the backend. Chinese stays readable.
    public static string Write(JsonNode? node) => node?.ToJsonString(Plain) ?? "null";
    private static readonly JsonSerializerOptions Plain = new() { Encoder = System.Text.Encodings.Web.JavaScriptEncoder.UnsafeRelaxedJsonEscaping, TypeInfoResolver = Shapes.Default };
}

/// The types that come out of JSON. Generated code reads them, because a compiled app has no reflection.
[JsonSourceGenerationOptions(PropertyNamingPolicy = JsonKnownNamingPolicy.SnakeCaseLower)]
[JsonSerializable(typeof(List<Project>))]
[JsonSerializable(typeof(List<ChatSummary>))]
[JsonSerializable(typeof(List<MessageRow>))]
[JsonSerializable(typeof(FileData))]
[JsonSerializable(typeof(ModelProgress))]
[JsonSerializable(typeof(List<JsonNode>))]
[JsonSerializable(typeof(List<string>))]
[JsonSerializable(typeof(JsonNode))]
[JsonSerializable(typeof(bool))]
[JsonSerializable(typeof(string))]
[JsonSerializable(typeof(Dictionary<string, string>))]
internal partial class Shapes : JsonSerializerContext;
