using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Media;
using Windows.UI;
using Windows.UI.ViewManagement;

namespace StudyPal;

/// The colours of StudyPal, from the brand book. App.xaml has those of the controls. There is one brush for each, and a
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
    /// Around cards. Only high contrast needs a line there.
    public static SolidColorBrush Frame { get; } = new();
    /// The orange dot of the mark.
    public static SolidColorBrush Point { get; } = new();
    /// Around the field for a question.
    public static SolidColorBrush Edge { get; } = new();
    /// Behind that field: what passes below it does not mix with the text in it.
    public static SolidColorBrush Field { get; } = new();
    /// The desk around the page, and the page itself.
    public static SolidColorBrush Chrome { get; } = new();
    public static SolidColorBrush Paper { get; } = new();
    /// The colours of the parts of the context.
    private static readonly Dictionary<string, (uint Light, uint Dark, SolidColorBrush Brush)> parts = new()
    {
        ["history"] = (0x257DE0, 0x338CED, new()), ["summary"] = (0xF47230, 0xE76624, new()), ["memory"] = (0x00B894, 0x00A888, new()), ["scene"] = (0xF2A600, 0xD28E05, new()),
        ["input"] = (0xEE7FAC, 0xE24D8B, new()), ["system"] = (0x008A17, 0x0AAC23, new()), ["tools"] = (0x6A4CE2, 0x9887EF, new()),
    };
    public static SolidColorBrush Part(string name) => parts[name].Brush;

    public static void Register(ResourceDictionary resources)
    {
        foreach (var (name, brush) in new[] { ("Ink", Ink), ("Secondary", Secondary), ("Bubble", Bubble), ("Tint", Tint), ("Divider", Divider), ("Brand", Brand), ("Halo", Halo), ("Chrome", Chrome), ("Paper", Paper), ("Wrong", Wrong) })
            resources["Study" + name] = brush;
    }

    public static void Apply(bool dark, bool contrast)
    {
        static Color Rgb(uint v, byte alpha = 255) => Color.FromArgb(alpha, (byte)(v >> 16), (byte)(v >> 8), (byte)v);
        Color Pair(uint light, uint night) => Rgb(dark ? night : light);
        Ink.Color = Pair(0x191A1C, 0xF6F6F7);
        Secondary.Color = Pair(0x5A5E66, 0xB9BBC0);
        Chrome.Color = Pair(0xEBF1F8, 0x212226);
        Paper.Color = Pair(0xFFFFFF, 0x171719);
        Bubble.Color = Pair(0xE6EFFC, 0x263347);
        Tint.Color = Pair(0xF1F4F8, 0x26272B);
        Divider.Color = Pair(0xE2E6EB, 0x393A3F);
        Brand.Color = Pair(0x155ED0, 0x85B9FF);
        Marked.Color = Rgb(0xF6C445, 97);
        Target.Color = Brand.Color with { A = 56 };
        Halo.Color = Brand.Color with { A = 41 };
        Wrong.Color = Pair(0xA92F44, 0xFFA4AC);
        Smoke.Color = Rgb(dark ? 0u : 0x10203A, (byte)(dark ? 153 : 77));
        (Sheet.Color, Side.Color, Card.Color) = (Pair(0xFFFFFF, 0x1C1D20), Pair(0xEBF1F8, 0x26272B), Pair(0xF4F7FA, 0x28292D));
        Panel.Color = Pair(0xF4F7FA, 0x212226);
        Frame.Color = Rgb(0, 0);
        Point.Color = Pair(0xFF873D, 0xFF9957);
        Edge.Color = Pair(0xD5DBE3, 0x46474D);
        Field.Color = Pair(0xFFFFFF, 0x242529);
        foreach (var (light, night, brush) in parts.Values) brush.Color = Pair(light, night);
        if (!contrast) return;
        // The person chose these colours. Nothing here is more important.
        var system = new UISettings();
        var (text, page) = (system.UIElementColor(UIElementType.WindowText), system.UIElementColor(UIElementType.Window));
        var high = system.UIElementColor(UIElementType.Highlight);
        Ink.Color = Secondary.Color = Divider.Color = Wrong.Color = Edge.Color = Frame.Color = Point.Color = text;
        Chrome.Color = Paper.Color = Field.Color = page;
        Bubble.Color = Tint.Color = Halo.Color = Marked.Color = Sheet.Color = Side.Color = Card.Color = Panel.Color = page;
        Brand.Color = system.UIElementColor(UIElementType.Hotlight);
        Target.Color = high with { A = 90 };
    }
}
