using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Media;

namespace StudyPal;

/// Small pieces that several views are made of.
static class Parts
{
    public static Style Style(string name) => (Style)Application.Current.Resources[name];
    public static TextBlock Text(string text, double size = 14, Brush? ink = null, bool strong = false) => new()
    {
        Text = text, FontSize = size, Foreground = ink ?? Palette.Ink, FontWeight = strong ? FontWeights.SemiBold : FontWeights.Normal, TextWrapping = TextWrapping.Wrap,
    };
    /// One line, cut off where the room ends.
    public static TextBlock Line(string text, double size = 14, Brush? ink = null, bool strong = false)
    {
        var line = Text(text, size, ink, strong);
        (line.TextWrapping, line.TextTrimming, line.VerticalAlignment) = (TextWrapping.NoWrap, TextTrimming.CharacterEllipsis, VerticalAlignment.Center);
        return line;
    }
    public static FontIcon Icon(string glyph, double size = 16, Brush? ink = null) => new() { Glyph = glyph, FontSize = size, Foreground = ink ?? Palette.Ink };
    public static T Named<T>(this T part, string name, bool tip = true) where T : FrameworkElement
    {
        AutomationProperties.SetName(part, name);
        if (tip) ToolTipService.SetToolTip(part, name);
        return part;
    }
    /// Tells a screen reader that a text says something new. An element that is only just appearing
    /// or going away has nobody to tell.
    public static void Announce(this TextBlock text) => Microsoft.UI.Xaml.Automation.Peers.FrameworkElementAutomationPeer.CreatePeerForElement(text)?.RaiseAutomationEvent(Microsoft.UI.Xaml.Automation.Peers.AutomationEvents.LiveRegionChanged);
    /// `come` when an element gets on the screen and `go` when it leaves. An element that moves to another
    /// place at once may hear of its arrival first and of leaving the old place afterwards.
    public static void Lives(this FrameworkElement part, Action come, Action go)
    {
        var here = false;
        part.Loaded += (_, _) =>
        {
            if (here) return;
            here = true;
            come();
        };
        part.Unloaded += (_, _) =>
        {
            if (!here || part.IsLoaded) return;
            here = false;
            go();
        };
    }
    public static T At<T>(this T part, int column, int row = 0) where T : FrameworkElement
    {
        Grid.SetColumn(part, column);
        Grid.SetRow(part, row);
        return part;
    }
    public static Grid Columns(double gap, params GridLength[] widths)
    {
        var grid = new Grid { ColumnSpacing = gap };
        foreach (var width in widths) grid.ColumnDefinitions.Add(new() { Width = width });
        return grid;
    }
    public static readonly GridLength Rest = new(1, GridUnitType.Star);
    /// Names on the left, what they are on the right.
    public static Grid Facts(IReadOnlyList<(string Name, string Value)> rows)
    {
        var grid = Columns(14, GridLength.Auto, Rest);
        grid.RowSpacing = 4;
        for (var i = 0; i < rows.Count; i++)
        {
            grid.RowDefinitions.Add(new() { Height = GridLength.Auto });
            var value = Text(rows[i].Value).At(1, i);
            value.IsTextSelectionEnabled = true;
            grid.Children.Add(Text(rows[i].Name, ink: Palette.Secondary).At(0, i));
            grid.Children.Add(value);
        }
        return grid;
    }
    public static Border Rule() => new() { Height = 1, Background = Palette.Divider };
    /// A line of a panel that opens from a button.
    public static Button Row(UIElement content, Action run)
    {
        var row = new Button { Style = Style("QuietButton"), Content = content, HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch, Padding = new(10, 7, 10, 7) };
        row.Click += (_, _) => run();
        return row;
    }
    /// A panel of its own above the window, filled each time it opens.
    public static Flyout Panel(double width, double padding, FlyoutPlacementMode place, Func<UIElement> content)
    {
        var look = new Style(typeof(FlyoutPresenter));
        foreach (var (what, value) in new (DependencyProperty, object)[]
        {
            (FrameworkElement.MinWidthProperty, width), (FrameworkElement.MaxWidthProperty, width), (Control.PaddingProperty, new Thickness(padding)),
            (Control.HorizontalContentAlignmentProperty, HorizontalAlignment.Stretch), (ScrollViewer.HorizontalScrollModeProperty, ScrollMode.Disabled), (ScrollViewer.HorizontalScrollBarVisibilityProperty, ScrollBarVisibility.Disabled),
        }) look.Setters.Add(new Setter(what, value));
        var panel = new Flyout { Placement = place, FlyoutPresenterStyle = look };
        panel.Opening += (_, _) => panel.Content = content();
        panel.Closed += (_, _) => panel.Content = null;
        return panel;
    }
}

/// Less movement, as the person set it here or in Windows.
static class Motion
{
    private static readonly Windows.UI.ViewManagement.UISettings System = new();
    public static bool Calm => App.Settings.Motion == "reduce" || !System.AnimationsEnabled;
}

/// Keeps the end of growing content in view until the person scrolls up.
sealed class ScrollFollower
{
    private readonly ScrollViewer scroll;
    private double last, height;
    public bool Follows { get; private set; } = true;
    public ScrollFollower(ScrollViewer scroll, FrameworkElement content)
    {
        this.scroll = scroll;
        scroll.ViewChanged += (_, _) =>
        {
            var away = scroll.ScrollableHeight - scroll.VerticalOffset;
            // Content that became shorter also moves the view up.
            if (away < 40) Follows = true;
            else if (scroll.VerticalOffset < last - 0.5 && scroll.ExtentHeight >= height) Follows = false;
            (last, height) = (scroll.VerticalOffset, scroll.ExtentHeight);
        };
        content.SizeChanged += (_, _) => { if (Follows) ToEnd(); };
    }
    public void Pause() => Follows = false;
    /// From now on the end is in view again.
    public void Follow()
    {
        Follows = true;
        ToEnd();
    }
    private void ToEnd()
    {
        scroll.UpdateLayout();
        scroll.ChangeView(null, scroll.ScrollableHeight, null, true);
        (last, height) = (scroll.VerticalOffset, scroll.ExtentHeight);
    }
}