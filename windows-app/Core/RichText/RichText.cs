using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;
using System.Text;
using System.Text.Json;
using System.Text.Json.Serialization;

namespace StudyPal;

/// A piece of a line: text with its look, or a formula. `F` is its TeX source after `D` for a formula
/// on a line of its own and `I` for one inside text.
public sealed record RichRun(string? T = null, string? F = null, bool B = false, bool I = false, bool S = false, bool C = false, bool M = false, string? A = null);
public sealed record RichCell(bool Head, string Align, List<RichRun> R);
/// `K` is p, h, math, list, code, quote, table or hr; the other parts depend on it.
public sealed record RichBlock(string K, int? N = null, List<RichRun>? R = null, string? F = null, string? T = null, List<RichBlock>? B = null, List<List<RichBlock>>? Items = null, List<List<RichCell>>? Rows = null);

/// A drawn formula. Lengths are in units of the text size; outlines in thousandths of it.
/// `H` is above the baseline, `D` below it. A colour of null is the colour of the text.
public sealed record Formula(double W, double H, double D, List<FormulaRect> Rects, List<FormulaPath> Paths, string? Error = null);
public sealed record FormulaRect(double X, double Y, double W, double H, bool Line, int[]? C);
public sealed record FormulaPath(string D, bool Stroke, int[]? C);

[JsonSourceGenerationOptions(PropertyNamingPolicy = JsonKnownNamingPolicy.CamelCase)]
[JsonSerializable(typeof(List<RichBlock>))]
[JsonSerializable(typeof(Formula))]
internal partial class RichShapes : JsonSerializerContext;

/// Markdown and formulas: parsed and drawn by richtext/ in Rust, shown as native text by the app.
public static unsafe partial class RichText
{
    private const int Kept = 600, KeptFormulas = 4000;
    private static readonly Lock Gate = new();
    private static readonly Dictionary<string, List<RichBlock>> Texts = [];
    private static readonly Dictionary<string, Formula> Formulas = [];

    /// The blocks of a text that was prepared, or null.
    public static List<RichBlock>? Blocks(string text)
    {
        lock (Gate) return Texts.GetValueOrDefault(text);
    }
    public static Formula Formula(string key)
    {
        lock (Gate) if (Formulas.TryGetValue(key, out var known)) return known;
        var drawn = Ask(key[1..], (text, length) => richtext_formula(text, length, key[0] == 'D' ? 1 : 0, &Take)).Deserialize(RichShapes.Default.Formula)!;
        lock (Gate)
        {
            if (Formulas.Count >= KeptFormulas) Formulas.Clear();
            Formulas[key] = drawn;
        }
        return drawn;
    }
    /// Parses texts and draws their formulas away from the interface thread.
    public static Task Prepare(IEnumerable<string> texts)
    {
        var fresh = texts.Distinct().Where(text => Blocks(text) is null).ToList();
        return fresh.Count == 0 ? Task.CompletedTask : Task.Run(() => fresh.ForEach(text => Parse(text)));
    }
    /// Without `keep` for a text that is still growing, which nobody asks for again.
    public static List<RichBlock> Parse(string text, bool keep = true)
    {
        if (Blocks(text) is { } known) return known;
        var blocks = Ask(text, (start, length) => richtext_markdown(start, length, &Take)).Deserialize(RichShapes.Default.ListRichBlock)!;
        foreach (var key in Keys(blocks)) Formula(key);
        if (!keep) return blocks;
        lock (Gate)
        {
            if (Texts.Count >= Kept) Texts.Clear();
            Texts[text] = blocks;
        }
        return blocks;
    }
    private static IEnumerable<string> Keys(IEnumerable<RichBlock> blocks) => blocks.SelectMany(block =>
        (block.F is null ? [] : new[] { block.F })
        .Concat((block.R ?? []).Concat((block.Rows ?? []).SelectMany(row => row).SelectMany(cell => cell.R)).Select(run => run.F).OfType<string>())
        .Concat(Keys(block.B ?? []))
        .Concat((block.Items ?? []).SelectMany(Keys)));

    /// Whether two blocks look the same.
    public static bool Same(RichBlock a, RichBlock b)
    {
        static bool All<T>(List<T>? a, List<T>? b, Func<T, T, bool> same) => (a?.Count ?? -1) == (b?.Count ?? -1) && (a is null || a.Zip(b!).All(pair => same(pair.First, pair.Second)));
        return (a.K, a.N, a.F, a.T) == (b.K, b.N, b.F, b.T) && All(a.R, b.R, (x, y) => x == y) && All(a.B, b.B, Same) && All(a.Items, b.Items, (x, y) => All(x, y, Same))
            && All(a.Rows, b.Rows, (x, y) => All(x, y, (one, other) => (one.Head, one.Align) == (other.Head, other.Align) && All(one.R, other.R, (p, q) => p == q)));
    }

    /// What copying a formula gives.
    public static string Source(string key) => key[0] == 'D' ? $"$${key[1..]}$$" : $"${key[1..]}$";
    public static string Marker(RichBlock list, int index) => list.N is { } first ? $"{first + index}." : "•";
    /// The text with each formula written out, for copying and for a screen reader.
    public static string Plain(IEnumerable<RichBlock> blocks) => string.Join("\n", blocks.Select(block => block.K switch
    {
        "math" => Source(block.F!),
        "code" => block.T ?? "",
        "quote" => Plain(block.B ?? []),
        "list" => string.Join("\n", (block.Items ?? []).Select((item, i) => Marker(block, i) + " " + Plain(item))),
        "table" => Plain(block.Rows ?? []),
        "hr" => "",
        _ => Plain(block.R ?? []),
    }));
    public static string Plain(IEnumerable<RichRun> runs) => string.Concat(runs.Select(run => run.F is { } formula ? Source(formula) : run.T));
    public static string Plain(List<List<RichCell>> rows) => string.Join("\n", rows.Select(row => string.Join("\t", row.Select(cell => Plain(cell.R)))));

    private const string Library = "studypal_richtext";
    private delegate void Work(byte* text, nuint length);
    [ThreadStatic] private static byte[]? answer;
    private static JsonElement Ask(string text, Work work)
    {
        var bytes = Encoding.UTF8.GetBytes(text);
        fixed (byte* start = bytes) work(start, (nuint)bytes.Length);
        return JsonDocument.Parse(answer!).RootElement;
    }
    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    private static void Take(byte* data, nuint length) => answer = new ReadOnlySpan<byte>(data, (int)length).ToArray();
    [LibraryImport(Library)] private static partial void richtext_formula(byte* text, nuint length, int display, delegate* unmanaged[Cdecl]<byte*, nuint, void> answer);
    [LibraryImport(Library)] private static partial void richtext_markdown(byte* text, nuint length, delegate* unmanaged[Cdecl]<byte*, nuint, void> answer);
}
