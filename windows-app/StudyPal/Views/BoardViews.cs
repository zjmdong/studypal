using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Documents;
using Microsoft.UI.Xaml.Media;
using Windows.Foundation;
using static StudyPal.Language;

namespace StudyPal;

/// What the memory and file pages share: the way back, a note, and the reminder of a running session.
sealed partial class BoardFrame : UserControl
{
    private readonly ScrollViewer scroll = new() { HorizontalScrollMode = ScrollMode.Disabled };
    public StackPanel Page { get; } = new() { Spacing = 18, MaxWidth = 980 };
    /// Where the page begins in a window of this width.
    public static double TextLeft(double width) => Math.Max(28, (width - 980) / 2);
    /// The end of the page is nearly in view.
    public event Action? NearEnd;

    public BoardFrame(string note, params UIElement[] tools)
    {
        var back = new Button { Style = Parts.Style("QuietButton"), Width = 36, Height = 36, Padding = new(0), Content = Parts.Icon("\uE72B", 16) }.Named(Tr("回到对话"));
        back.Click += (_, _) => App.Library.Board = Board.Chat;
        var words = Parts.Text(Tr(note), ink: Palette.Secondary);
        words.VerticalAlignment = VerticalAlignment.Center;
        var live = new Button
        {
            Style = Parts.Style("QuietButton"), Padding = new(10, 6, 10, 7), VerticalAlignment = VerticalAlignment.Center,
            Content = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 7, Children = { new Border { Width = 7, Height = 7, CornerRadius = new(3.5), Background = Palette.Wrong }, Parts.Line(Tr("实时学习进行中")) } },
        }.Named(Tr("实时学习进行中"), tip: false);
        live.Click += (_, _) => App.Library.Board = Board.Chat;
        var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 10, Children = { live } };
        foreach (var tool in tools) row.Children.Add(tool);
        var head = Parts.Columns(8, GridLength.Auto, Parts.Rest, GridLength.Auto);
        head.Margin = new(-8, 0, 0, 0);
        head.Children.Add(back);
        head.Children.Add(words.At(1));
        head.Children.Add(row.At(2));
        Page.Children.Add(head);
        scroll.Content = new Grid { Padding = new(28, 14, 28, 32), Children = { Page } };
        scroll.ViewChanged += (_, _) => Look();
        Page.SizeChanged += (_, _) => Look();
        Content = scroll;
        void Show() => live.Visibility = App.Tutor.Study.Live ? Visibility.Visible : Visibility.Collapsed;
        Show();
        this.Lives(() => App.Tutor.Study.Changed += Show, () => App.Tutor.Study.Changed -= Show);
    }
    private void Look()
    {
        if (scroll.ViewportHeight > 0 && scroll.ScrollableHeight - scroll.VerticalOffset < 600) NearEnd?.Invoke();
    }

    /// A search field and the choice of a project, in one row.
    public static Grid Filters(string label, string words, Action<string> search, string project, Action<string> choose)
    {
        var box = new AutoSuggestBox { PlaceholderText = Tr(label), QueryIcon = Parts.Icon("\uE721", 14), Text = words, VerticalAlignment = VerticalAlignment.Center }.Named(Tr(label), tip: false);
        box.TextChanged += (_, _) => search(box.Text);
        var name = Parts.Line("");
        name.MaxWidth = 170;
        var button = new DropDownButton { Content = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Children = { Parts.Icon("\uE8B7", 15), name } } };
        void Show(string id)
        {
            name.Text = App.Library.Project(id) is { } known ? App.Library.Name(known) : Tr("全部项目");
            button.Named(name.Text);
        }
        Show(project);
        var menu = new MenuFlyout { Placement = FlyoutPlacementMode.BottomEdgeAlignedRight };
        menu.Opening += (_, _) =>
        {
            menu.Items.Clear();
            Add("", Tr("全部项目"));
            foreach (var known in App.Library.Projects) Add(known.Id, App.Library.Name(known) + (known.Archived ? " · " + Tr("已归档") : ""));
        };
        void Add(string id, string text)
        {
            var item = new RadioMenuFlyoutItem { Text = text, GroupName = "project", IsChecked = id == project };
            item.Click += (_, _) =>
            {
                Show(project = id);
                choose(id);
            };
            menu.Items.Add(item);
        }
        button.Flyout = menu;
        var row = Parts.Columns(12, Parts.Rest, GridLength.Auto);
        row.Children.Add(box);
        row.Children.Add(button.At(1));
        return row;
    }
    public static StackPanel Empty(string glyph, string title, string note, UIElement? more = null)
    {
        var words = Parts.Text(Tr(note), ink: Palette.Secondary);
        (words.TextAlignment, words.MaxWidth) = (TextAlignment.Center, 420);
        var name = Parts.Text(Tr(title), 18, strong: true);
        name.TextAlignment = TextAlignment.Center;
        var page = new StackPanel
        {
            Spacing = 10, HorizontalAlignment = HorizontalAlignment.Center, Padding = new(0, 48, 0, 48),
            Children = { new Border { Width = 72, Height = 72, CornerRadius = new(36), Background = Palette.Tint, Child = Center(Parts.Icon(glyph, 28, Palette.Secondary)) }, name, words },
        };
        if (more is not null) page.Children.Add(more);
        return page;
    }
    public static Border Card(UIElement content, Thickness room = default) =>
        new() { Background = Palette.Panel, BorderBrush = Palette.Frame, BorderThickness = new(1), CornerRadius = new(16), Padding = room, Child = content };
    private static FrameworkElement Center(FrameworkElement part)
    {
        (part.HorizontalAlignment, part.VerticalAlignment) = (HorizontalAlignment.Center, VerticalAlignment.Center);
        return part;
    }
    public static Border Notice(string text, params Button[] actions)
    {
        var words = Parts.Text(text);
        words.VerticalAlignment = VerticalAlignment.Center;
        var row = Parts.Columns(12, GridLength.Auto, Parts.Rest, GridLength.Auto);
        row.Children.Add(Parts.Icon("\uE946", 16, Palette.Secondary));
        row.Children.Add(words.At(1));
        var buttons = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        foreach (var action in actions) buttons.Children.Add(action);
        row.Children.Add(buttons.At(2));
        return Card(row, new(16, 11, 12, 12));
    }
    public static ProgressRing Busy() => new() { Width = 28, Height = 28, Margin = new(0, 80, 0, 0), HorizontalAlignment = HorizontalAlignment.Center };
    /// Leads to a conversation.
    public static HyperlinkButton Link(string text, string help, Action run, double size = 13)
    {
        var words = Parts.Line(text, size, Palette.Brand);
        var link = new HyperlinkButton { Padding = new(0), MinHeight = 0, Content = Mark(words), HorizontalAlignment = HorizontalAlignment.Left }.Named(text, tip: false);
        ToolTipService.SetToolTip(link, help);
        link.Click += (_, _) => run();
        return link;
        Grid Mark(TextBlock name)
        {
            var row = Parts.Columns(5, GridLength.Auto, Parts.Rest);
            row.Children.Add(Parts.Icon("\uEE09", 14, Palette.Secondary));
            row.Children.Add(name.At(1));
            return row;
        }
    }
}

/// Cards in columns of the same width, as many as there is room for.
sealed partial class Tiles : Panel
{
    public double Least { get; init; } = 190;
    public double Most { get; init; } = 300;
    public double Gap { get; init; } = 18;
    private (int Columns, double Width) Plan(double room)
    {
        var columns = Math.Max(1, (int)((room + Gap) / (Least + Gap)));
        return (columns, Math.Min(Most, (room - Gap * (columns - 1)) / columns));
    }
    private double Row(int from, int columns)
    {
        var height = 0.0;
        for (var i = from; i < Math.Min(from + columns, Children.Count); i++) height = Math.Max(height, Children[i].DesiredSize.Height);
        return height;
    }
    protected override Size MeasureOverride(Size room)
    {
        var (columns, width) = Plan(room.Width);
        foreach (var child in Children) child.Measure(new(width, double.PositiveInfinity));
        var height = 0.0;
        for (var i = 0; i < Children.Count; i += columns) height += Row(i, columns) + (i > 0 ? Gap : 0);
        return new(room.Width, height);
    }
    protected override Size ArrangeOverride(Size room)
    {
        var (columns, width) = Plan(room.Width);
        var top = 0.0;
        for (var i = 0; i < Children.Count; i += columns)
        {
            var height = Row(i, columns);
            for (var c = 0; c < columns && i + c < Children.Count; c++) Children[i + c].Arrange(new(c * (width + Gap), top, width, height));
            top += height + Gap;
        }
        return room;
    }
}
