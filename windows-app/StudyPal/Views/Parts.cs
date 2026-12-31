using System.Numerics;
using Microsoft.UI.Composition;
using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Hosting;
using Microsoft.UI.Xaml.Media;
using static StudyPal.Language;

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
    /// Everything of one kind in a part that is on the screen.
    public static IEnumerable<T> Inside<T>(DependencyObject part) where T : DependencyObject
    {
        if (part is T found) yield return found;
        for (var i = 0; i < VisualTreeHelper.GetChildrenCount(part); i++)
            foreach (var inner in Inside<T>(VisualTreeHelper.GetChild(part, i))) yield return inner;
    }
    /// One of several, side by side.
    public static ListView Capsules(IEnumerable<(string Key, string Name)> choices, string chosen, Action<string> choose)
    {
        var list = new ListView { SelectionMode = ListViewSelectionMode.Single, Margin = new(-4, 0, 0, 0), ItemsPanel = WinRT.CastExtensions.As<ItemsPanelTemplate>(Application.Current.Resources["StudyRow"]), ItemContainerStyle = Style("StudyCapsule") };
        foreach (var state in new[] { "", "PointerOver", "Pressed" }) list.Resources["ListViewItemBackgroundSelected" + state] = Palette.Halo;
        ScrollViewer.SetHorizontalScrollMode(list, ScrollMode.Auto);
        ScrollViewer.SetVerticalScrollMode(list, ScrollMode.Disabled);
        ScrollViewer.SetHorizontalScrollBarVisibility(list, ScrollBarVisibility.Hidden);
        ScrollViewer.SetVerticalScrollBarVisibility(list, ScrollBarVisibility.Disabled);
        foreach (var (key, name) in choices)
        {
            var item = new ListViewItem { Content = Line(Tr(name)), Tag = key };
            AutomationProperties.SetName(item, Tr(name));
            list.Items.Add(item);
            if (key == chosen) list.SelectedItem = item;
        }
        list.SelectionChanged += (_, _) => { if ((list.SelectedItem as FrameworkElement)?.Tag is string key) choose(key); };
        return list;
    }
    /// A panel of its own above the window, filled each time it opens.
    public static Flyout Panel(double width, double padding, FlyoutPlacementMode place, Func<UIElement> content)
    {
        var look = new Style(typeof(FlyoutPresenter));
        foreach (var (what, value) in new (DependencyProperty, object)[]
        {
            (Control.CornerRadiusProperty, new CornerRadius(18)), (FrameworkElement.MinWidthProperty, width), (FrameworkElement.MaxWidthProperty, width), (Control.PaddingProperty, new Thickness(padding)),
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

    /// Something new comes from `from` below its place. Only the compositor works on it, so it is smooth
    /// whatever else happens.
    public static void Enter(UIElement part, float from, int time = 280, float scale = 1) => Move(part, new(0, from, 0), scale, 0, time);
    /// From another place, in full view.
    public static void Glide(UIElement part, float x, float y, int time = 380) => Move(part, new(x, y, 0), 1, 1, time);
    private static void Move(UIElement part, Vector3 from, float scale, float opacity, int time)
    {
        if (Calm) return;
        var visual = Ready(part);
        var ease = visual.Compositor.CreateCubicBezierEasingFunction(new(0.2f, 0), new(0, 1));
        var shift = visual.Compositor.CreateVector3KeyFrameAnimation();
        shift.InsertKeyFrame(0, from + part.Translation);
        shift.InsertKeyFrame(1, part.Translation, ease);
        shift.Duration = TimeSpan.FromMilliseconds(time);
        visual.StartAnimation("Translation", shift);
        if (opacity < 1) Fade(visual, opacity, 1, time * 2 / 3);
        if (scale == 1) return;
        visual.CenterPoint = new((float)part.ActualSize.X / 2, (float)part.ActualSize.Y / 2, 0);
        var grow = visual.Compositor.CreateVector3KeyFrameAnimation();
        grow.InsertKeyFrame(0, new(scale, scale, 1));
        grow.InsertKeyFrame(1, Vector3.One, ease);
        grow.Duration = TimeSpan.FromMilliseconds(time);
        visual.StartAnimation("Scale", grow);
    }
    /// Something goes to `to` below its place and is then taken away.
    public static void Leave(UIElement part, float to, Action done, int time = 140)
    {
        if (Calm)
        {
            done();
            return;
        }
        var visual = Ready(part);
        var batch = visual.Compositor.CreateScopedBatch(CompositionBatchTypes.Animation);
        var shift = visual.Compositor.CreateVector3KeyFrameAnimation();
        shift.InsertKeyFrame(1, part.Translation + new Vector3(0, to, 0), visual.Compositor.CreateCubicBezierEasingFunction(new(0.4f, 0), new(1, 1)));
        shift.Duration = TimeSpan.FromMilliseconds(time);
        visual.StartAnimation("Translation", shift);
        Fade(visual, null, 0, time);
        batch.End();
        batch.Completed += (_, _) =>
        {
            done();
            // It may come again.
            visual.StopAnimation("Opacity");
            visual.Opacity = 1;
        };
    }
    private static Visual Ready(UIElement part)
    {
        ElementCompositionPreview.SetIsTranslationEnabled(part, true);
        return ElementCompositionPreview.GetElementVisual(part);
    }
    private static void Fade(Visual visual, float? from, float to, int time)
    {
        var fade = visual.Compositor.CreateScalarKeyFrameAnimation();
        if (from is { } start) fade.InsertKeyFrame(0, start);
        fade.InsertKeyFrame(1, to);
        fade.Duration = TimeSpan.FromMilliseconds(time);
        visual.StartAnimation("Opacity", fade);
    }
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