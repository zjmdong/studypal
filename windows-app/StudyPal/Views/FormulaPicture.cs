using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Markup;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Shapes;
using Path = Microsoft.UI.Xaml.Shapes.Path;

namespace StudyPal;

/// A formula as vector shapes. Inside text its box ends at the baseline, because a box in a line
/// stands on the baseline; what hangs below reaches over its edge.
sealed class FormulaPicture
{
    public required FrameworkElement Box { get; init; }
    public double Width { get; private init; }
    /// How far it reaches below the baseline.
    public double Below { get; private init; }
    private Canvas? content;
    private Brush? ink;
    private double height;

    public static FormulaPicture Draw(string key, double size, double scale, Brush ink)
    {
        var formula = RichText.Formula(key);
        if (formula.Error is not null) return Broken(key, size);
        var inline = key[0] == 'I';
        // Whole pixels above the baseline, so that it falls on the edge of a pixel.
        double Snap(double v) => Math.Round(v * scale) / scale;
        double up = Math.Ceiling(formula.H * size * scale) / scale, down = Math.Ceiling(formula.D * size * scale) / scale;
        var content = new Canvas();
        foreach (var bar in formula.Rects)
        {
            double top = up + (bar.Y - formula.H) * size, thick = bar.H * size;
            // A fraction bar is never thinner than a pixel.
            if (bar.Line) (top, thick) = (Snap(top), Math.Max(1 / scale, Snap(thick)));
            var shape = new Rectangle { Width = bar.W * size, Height = thick, Fill = Paint(bar.C, ink), UseLayoutRounding = false };
            Canvas.SetLeft(shape, bar.X * size);
            Canvas.SetTop(shape, top);
            content.Children.Add(shape);
        }
        foreach (var outline in formula.Paths)
        {
            var shape = new Path
            {
                // A plain cast fails in a compiled app.
                Data = WinRT.CastExtensions.As<Geometry>(XamlBindingHelper.ConvertValue(typeof(Geometry), "F1 " + outline.D)),
                UseLayoutRounding = false,
                RenderTransform = new CompositeTransform { ScaleX = size / 1000, ScaleY = size / 1000, TranslateY = up - formula.H * size },
            };
            if (outline.Stroke) (shape.Stroke, shape.StrokeThickness) = (Paint(outline.C, ink), 1000 / size / scale); else shape.Fill = Paint(outline.C, ink);
            content.Children.Add(shape);
        }
        var box = new Canvas { Width = formula.W * size, Height = inline ? up : up + down, Children = { content } };
        AutomationProperties.SetName(box, key[1..]);
        return new() { Box = box, Width = box.Width, Below = down, content = content, height = box.Height, ink = ink };
    }
    /// A formula that is wider than its room shrinks, down to half its size.
    public void Fit(double room)
    {
        if (content is null) return;
        var fit = Math.Clamp(room / Width, 0.5, 1);
        content.RenderTransform = fit == 1 ? null : new ScaleTransform { ScaleX = fit, ScaleY = fit };
        (Box.Width, Box.Height) = (Width * fit, height * fit);
    }
    /// Changes the colour, except where the formula has its own.
    public void Paint(Brush brush)
    {
        foreach (var shape in content?.Children.OfType<Shape>() ?? [])
        {
            if (shape.Fill == ink) shape.Fill = brush;
            if (shape.Stroke == ink) shape.Stroke = brush;
        }
        ink = brush;
    }
    /// The source, so that nothing is lost.
    private static FormulaPicture Broken(string key, double size)
    {
        var label = new TextBlock { Text = RichText.Source(key), FontSize = size - 1, Foreground = Palette.Wrong };
        label.Measure(new(double.PositiveInfinity, double.PositiveInfinity));
        return new() { Box = new Canvas { Width = label.DesiredSize.Width, Height = label.BaselineOffset, Children = { label } }, Width = label.DesiredSize.Width };
    }
    private static Brush Paint(int[]? color, Brush ink) =>
        color is [var r, var g, var b, var a] ? new SolidColorBrush(Windows.UI.Color.FromArgb((byte)a, (byte)r, (byte)g, (byte)b)) : ink;
}
