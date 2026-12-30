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
        if (!contrast) return;
        // The person chose these colours. Nothing here is more important.
        var system = new UISettings();
        var (text, page) = (system.UIElementColor(UIElementType.WindowText), system.UIElementColor(UIElementType.Window));
        var high = system.UIElementColor(UIElementType.Highlight);
        Ink.Color = Secondary.Color = Divider.Color = Wrong.Color = text;
        Bubble.Color = Tint.Color = Halo.Color = Marked.Color = page;
        Brand.Color = system.UIElementColor(UIElementType.Hotlight);
        Target.Color = high with { A = 90 };
    }
}
