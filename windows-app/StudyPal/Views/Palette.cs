using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Media;
using Windows.UI;
using Windows.UI.ViewManagement;

namespace StudyPal;

/// The colours of StudyPal. Everything else uses the system's own. There is one brush for each, and a
/// new theme changes its colour, so that drawn formulas follow without being drawn again.
static class Palette
{
    public static SolidColorBrush Ink { get; } = new();
    public static SolidColorBrush Secondary { get; } = new();
    public static SolidColorBrush Bubble { get; } = new();
    /// Behind code and the head of a table.
    public static SolidColorBrush Tint { get; } = new();
    public static SolidColorBrush Divider { get; } = new();
    public static SolidColorBrush Brand { get; } = new();
    /// Behind marked text.
    public static SolidColorBrush Marked { get; } = new();
    /// The project that takes a dragged chat.
    public static SolidColorBrush Target { get; } = new();
    public static SolidColorBrush Halo { get; } = new();
    public static SolidColorBrush Wrong { get; } = new();
    /// The settings: what is below them, the sheet itself, its list of pages, and a row.
    public static SolidColorBrush Smoke { get; } = new();
    public static SolidColorBrush Sheet { get; } = new();
    public static SolidColorBrush Side { get; } = new();
    public static SolidColorBrush Card { get; } = new();
    /// Around the picture of a live session.
    public static SolidColorBrush Panel { get; } = new();
    /// The orange dot of the mark.
    public static SolidColorBrush Point { get; } = new();
    /// Around the field for a question.
    public static SolidColorBrush Edge { get; } = new();
    /// Behind that field: what passes below it does not mix with the text in it.
    public static AcrylicBrush Glass { get; } = new() { TintOpacity = 0.6 };
    /// The colours of the parts of the context.
    private static readonly Dictionary<string, (uint Light, uint Dark, SolidColorBrush Brush)> parts = new()
    {
        ["history"] = (0x257DE0, 0x338CED, new()), ["summary"] = (0xF47230, 0xE76624, new()), ["memory"] = (0x00B894, 0x00A888, new()), ["scene"] = (0xF2A600, 0xD28E05, new()),
        ["input"] = (0xEE7FAC, 0xE24D8B, new()), ["system"] = (0x008A17, 0x0AAC23, new()), ["tools"] = (0x6A4CE2, 0x9887EF, new()),
    };
    public static SolidColorBrush Part(string name) => parts[name].Brush;

    public static void Register(ResourceDictionary resources)
    {
        foreach (var (name, brush) in new[] { ("Ink", Ink), ("Secondary", Secondary), ("Bubble", Bubble), ("Tint", Tint), ("Divider", Divider), ("Brand", Brand), ("Halo", Halo), ("Wrong", Wrong) })
            resources["Study" + name] = brush;
    }

    public static void Apply(bool dark, bool contrast)
    {
        static Color Rgb(uint v, byte alpha = 255) => Color.FromArgb(alpha, (byte)(v >> 16), (byte)(v >> 8), (byte)v);
        Color Pair(uint light, uint night) => Rgb(dark ? night : light);
        Ink.Color = Rgb(dark ? 0xFFFFFFu : 0, (byte)(dark ? 255 : 228));
        Secondary.Color = Rgb(dark ? 0xFFFFFFu : 0, (byte)(dark ? 197 : 158));
        Bubble.Color = Pair(0xE9F0F8, 0x2B3240);
        Tint.Color = Pair(0xECEEF0, 0x323236);
        Divider.Color = Pair(0xDEE0E3, 0x45454A);
        Brand.Color = Pair(0x155ED0, 0x85B9FF);
        Marked.Color = Rgb(0xF6C445, 97);
        Target.Color = Brand.Color with { A = 56 };
        Halo.Color = Brand.Color with { A = 41 };
        Wrong.Color = Pair(0xC42B1C, 0xFF99A4);
        Smoke.Color = Rgb(0, (byte)(dark ? 110 : 77));
        (Sheet.Color, Side.Color, Card.Color) = (Pair(0xF9F9F9, 0x262629), Pair(0xF1F2F4, 0x202023), Pair(0xFFFFFF, 0x2F2F33));
        Panel.Color = Pair(0xF1F2F4, 0x262629);
        Point.Color = Pair(0xFF873D, 0xFF9957);
        Edge.Color = Pair(0xC9CCD1, 0x4A4A50);
        (Glass.TintColor, Glass.FallbackColor, Glass.TintLuminosityOpacity) = (Pair(0xFFFFFF, 0x2A2A2E), Pair(0xFDFDFD, 0x2A2A2E), 0.9);
        Glass.AlwaysUseFallback = contrast;
        foreach (var (light, night, brush) in parts.Values) brush.Color = Pair(light, night);
        if (!contrast) return;
        // The person chose these colours. Nothing here is more important.
        var system = new UISettings();
        var (text, page) = (system.UIElementColor(UIElementType.WindowText), system.UIElementColor(UIElementType.Window));
        var high = system.UIElementColor(UIElementType.Highlight);
        Ink.Color = Secondary.Color = Divider.Color = Wrong.Color = Edge.Color = Point.Color = text;
        Glass.FallbackColor = page;
        Bubble.Color = Tint.Color = Halo.Color = Marked.Color = Sheet.Color = Side.Color = Card.Color = Panel.Color = page;
        Brand.Color = system.UIElementColor(UIElementType.Hotlight);
        Target.Color = high with { A = 90 };
    }
}
