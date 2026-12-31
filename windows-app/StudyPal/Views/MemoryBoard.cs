using System.Runtime.InteropServices.WindowsRuntime;
using Microsoft.UI.Input;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;
using Microsoft.UI.Xaml.Shapes;
using Windows.System;
using Windows.UI;
using Windows.UI.Core;
using static StudyPal.Language;
using DispatcherQueueTimer = Microsoft.UI.Dispatching.DispatcherQueueTimer;

namespace StudyPal;

/// What StudyPal remembers, with what can be done about it.
sealed partial class MemoryBoard : UserControl
{
    private static Memories Memories => App.Memories;
    /// Rows are made as they come near.
    private const int Step = 40;
    private readonly BoardFrame frame;
    private readonly ToggleSwitch power = new() { OnContent = Tr("已开启"), OffContent = Tr("已关闭"), MinWidth = 0, VerticalAlignment = VerticalAlignment.Center };
    private readonly Button more;
    private readonly ContentControl notice = Slot(), list = Slot();
    private readonly Grid cards, filters;
    private readonly ProgressRing busy = BoardFrame.Busy();
    private readonly Dictionary<string, List<MemorySource>> sources = [];
    private (IReadOnlyList<MemoryNote> Found, string? Editing, bool None) shown = ([], null, false);
    private int room = Step;
    private bool built;

    public MemoryBoard()
    {
        power.Named(Tr("使用记忆"), tip: false);
        power.Toggled += (_, _) => { if (power.IsOn != Memories.On) _ = Memories.SetOn(power.IsOn); };
        var menu = new MenuFlyout { Placement = Microsoft.UI.Xaml.Controls.Primitives.FlyoutPlacementMode.BottomEdgeAlignedRight };
        menu.Items.Add(Menus.Item(Tr("导出为 Markdown"), "\uE896", () => _ = Memories.Export("markdown")));
        menu.Items.Add(Menus.Item(Tr("导出为 JSON"), "\uE896", () => _ = Memories.Export("json")));
        menu.Items.Add(new MenuFlyoutSeparator());
        menu.Items.Add(Menus.Item(Tr("清空全部记忆…"), "\uE74D", () => _ = Memories.Clear()));
        more = new Button { Style = Parts.Style("QuietButton"), Width = 36, Height = 36, Padding = new(0), Content = Parts.Icon("\uE712", 18), Flyout = menu }.Named(Tr("更多"));
        frame = new("小派从对话里记下的、关于你的事。以后讲题时会用到。", power, more);
        cards = Parts.Columns(16, Parts.Rest, Parts.Rest);
        for (var i = 0; i < 2; i++) cards.RowDefinitions.Add(new() { Height = GridLength.Auto });
        var (growth, engine) = (new GrowthCard { Height = 230 }, new EngineCard { Height = 230 }.At(1));
        cards.Children.Add(growth);
        cards.Children.Add(engine);
        cards.SizeChanged += (_, e) =>
        {
            var narrow = e.NewSize.Width < 540;
            if (narrow == (Grid.GetRow(engine) == 1)) return;
            Grid.SetColumnSpan(growth, narrow ? 2 : 1);
            Grid.SetColumnSpan(engine, narrow ? 2 : 1);
            engine.At(narrow ? 0 : 1, narrow ? 1 : 0);
            cards.RowSpacing = narrow ? 16 : 0;
        };
        filters = BoardFrame.Filters("搜索记忆", Memories.Query, words => Memories.Query = words, Memories.Project, id => Memories.Project = id);
        foreach (var part in new UIElement[] { busy, notice, cards, filters, list }) frame.Page.Children.Add(part);
        frame.NearEnd += () =>
        {
            if (!built || room >= Memories.Found.Count) return;
            room += Step;
            Fill();
        };
        Content = frame;
        Show();
        this.Lives(() =>
        {
            Memories.Changed += Show;
            _ = Memories.Open();
        }, () =>
        {
            Memories.Changed -= Show;
            Memories.Editing = null;
        });
    }
    private static ContentControl Slot() => new() { HorizontalContentAlignment = HorizontalAlignment.Stretch, IsTabStop = false, Visibility = Visibility.Collapsed };

    private void Show()
    {
        var (ready, none) = (Memories.Loaded, Memories.Notes.Count == 0);
        busy.Visibility = ready ? Visibility.Collapsed : Visibility.Visible;
        busy.IsActive = !ready;
        cards.Visibility = list.Visibility = ready ? Visibility.Visible : Visibility.Collapsed;
        filters.Visibility = ready && !none ? Visibility.Visible : Visibility.Collapsed;
        power.IsEnabled = ready;
        power.IsOn = Memories.On;
        more.IsEnabled = !none;
        if (!ready) return;
        var words = Memories.On ? "" : none ? Tr("记忆已关闭，小派不会记新的内容。") : Tr("记忆已关闭。这 {n} 条都还在，但小派不会用它们，也不会记新的。", ("n", Memories.Notes.Count));
        if (notice.Tag as string != words) (notice.Tag, notice.Content) = (words, words.Length > 0 ? BoardFrame.Notice(words) : null);
        notice.Visibility = words.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
        list.Opacity = Memories.On || none ? 1 : 0.6;
        // Most changes are about the numbers above.
        if (built && shown.Editing == Memories.Editing && shown.None == none && shown.Found.SequenceEqual(Memories.Found)) return;
        if (!ReferenceEquals(shown.Found, Memories.Found) && shown.Found.Count != Memories.Found.Count) room = Step;
        shown = (Memories.Found, Memories.Editing, none);
        Fill();
    }
    private void Fill()
    {
        built = true;
        var focus = (XamlRoot is null ? null : FocusManager.GetFocusedElement(XamlRoot) as FrameworkElement)?.Tag as string;
        if (shown.None)
        {
            list.Content = BoardFrame.Empty("\uEE01", "还没有记忆", "多聊几次，小派会记下你容易卡住的地方和喜欢的学习方式。你也可以直接告诉它：",
                new Border { Background = Palette.Bubble, CornerRadius = new(18, 18, 6, 18), Padding = new(16, 9, 16, 10), HorizontalAlignment = HorizontalAlignment.Center, Child = Parts.Text(Tr("记住，我喜欢先看图再看公式。")) });
            return;
        }
        if (Memories.Found.Count == 0)
        {
            list.Content = BoardFrame.Empty("\uE721", "没有找到相关的记忆", "换个词试试，或者选「全部项目」。");
            return;
        }
        var page = new StackPanel { Spacing = 20 };
        var left = room;
        FrameworkElement? again = null;
        foreach (var group in Memories.Groups)
        {
            if (left <= 0) break;
            var name = Parts.Text(Tr(group.Name), 15, strong: true);
            AutomationProperties.SetHeadingLevel(name, AutomationHeadingLevel.Level2);
            var title = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Children = { name } };
            if (group.Note is not null)
            {
                var note = Parts.Text(Tr(group.Note), 13, Palette.Secondary);
                note.VerticalAlignment = VerticalAlignment.Bottom;
                title.Children.Add(note);
            }
            var rows = new StackPanel();
            foreach (var note in group.Items.Take(left))
            {
                if (rows.Children.Count > 0)
                {
                    var rule = Parts.Rule();
                    rule.Margin = new(16, 0, 0, 0);
                    rows.Children.Add(rule);
                }
                if (Memories.Editing == note.Id) rows.Children.Add(new MemoryEditor(note));
                else
                {
                    var row = new MemoryRow(note, sources);
                    again ??= row.Buttons.FirstOrDefault(button => button.Tag as string == focus);
                    rows.Children.Add(row);
                }
            }
            left -= group.Items.Count;
            page.Children.Add(new StackPanel { Spacing = 8, Children = { title, BoardFrame.Card(rows) } });
        }
        list.Content = page;
        // The button that was pressed has been made again.
        if (again is Control same) DispatcherQueue.TryEnqueue(() => same.Focus(FocusState.Programmatic));
    }
}

sealed partial class MemoryRow : UserControl
{
    private readonly MemoryNote note;
    private readonly StackPanel facts = new() { Orientation = Orientation.Horizontal, Spacing = 12 };
    private readonly Dictionary<string, List<MemorySource>> known;
    public List<Button> Buttons { get; } = [];

    public MemoryRow(MemoryNote note, Dictionary<string, List<MemorySource>> known)
    {
        (this.note, this.known) = (note, known);
        var text = Parts.Text(note.Text);
        text.IsTextSelectionEnabled = true;
        var tools = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 2, VerticalAlignment = VerticalAlignment.Center };
        Add(note.Pinned ? "\uE841" : "\uE718", note.Pinned ? "取消置顶" : "置顶", "pin", () => _ = App.Memories.Pin(note), note.Pinned);
        Add("\uE8AC", "修改", "edit", () => App.Memories.Editing = note.Id);
        Add("\uE74D", "删除", "delete", () => _ = App.Memories.Remove(note));
        void Add(string glyph, string name, string tag, Action run, bool lit = false)
        {
            var button = new Button { Style = Parts.Style("QuietButton"), Width = 32, Height = 32, Padding = new(0), Tag = tag + " " + note.Id, Content = Parts.Icon(glyph, 16, lit ? Palette.Ink : Palette.Secondary) }.Named(Tr(name));
            AutomationProperties.SetHelpText(button, note.Text);
            button.Click += (_, _) => run();
            Buttons.Add(button);
            tools.Children.Add(button);
        }
        var row = Parts.Columns(12, Parts.Rest, GridLength.Auto);
        row.Children.Add(new StackPanel { Spacing = 4, Children = { text, facts } });
        row.Children.Add(tools.At(1));
        // Nothing to click, but the pointer over it is noticed everywhere.
        Content = new Grid { Padding = new(16, 11, 10, 12), Background = new SolidColorBrush(Microsoft.UI.Colors.Transparent), Children = { row } };
        void Light(bool on) { foreach (var button in Buttons.Skip(1)) button.Opacity = on ? 1 : 0.6; }
        Light(false);
        PointerEntered += (_, _) => Light(true);
        PointerExited += (_, _) => Light(false);
        Show(known.GetValueOrDefault(note.Id));
        SizeChanged += (_, _) => Fit();
        this.Lives(Load, () => { });
    }
    private async void Load()
    {
        if (await App.Memories.Sources(note) is not { } found) return;
        if (known.TryGetValue(note.Id, out var before) && before.SequenceEqual(found)) return;
        known[note.Id] = found;
        Show(found);
    }
    private void Show(List<MemorySource>? sources)
    {
        var library = App.Library;
        facts.Children.Clear();
        if (sources is { Count: 0 }) Fact(Tr("来源对话已删除"));
        else if (sources is [var only])
        {
            var link = BoardFrame.Link(Tr("来自「{name}」", ("name", library.Title(only.Chat))), library.Title(only.Chat), () => App.Memories.Visit(only));
            facts.Children.Add(link);
        }
        else if (sources is not null)
        {
            var menu = new MenuFlyout();
            foreach (var source in sources) menu.Items.Add(Menus.Item(library.Title(source.Chat) + " · " + Sidebar.DayText(source.Chat.Updated), "\uE8BD", () => App.Memories.Visit(source)));
            var words = Tr("来自 {n} 个对话", ("n", sources.Count));
            var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 5, Children = { Parts.Line(words, 13, Palette.Brand), Parts.Icon("\uE70D", 11, Palette.Secondary) } };
            var link = new HyperlinkButton { Padding = new(0), MinHeight = 0, Content = row }.Named(words, tip: false);
            link.Click += (_, _) => menu.ShowAt(link);
            facts.Children.Add(link);
        }
        if (library.Project(note.Project) is { } project) Fact(library.Name(project), "\uE8B7");
        if (note.Pinned && Memories.Types.FirstOrDefault(type => type.Key == note.Type).Name is { } kind) Fact(Tr(kind));
        Fact(Sidebar.DayText(note.CreatedAt));
        Fit();
    }
    /// The first part is as long as the others allow.
    private void Fit()
    {
        if (ActualWidth <= 0 || facts.Children.Count < 2) return;
        var others = 0.0;
        foreach (var part in facts.Children.Skip(1))
        {
            part.Measure(new(double.PositiveInfinity, double.PositiveInfinity));
            others += part.DesiredSize.Width + facts.Spacing;
        }
        ((FrameworkElement)facts.Children[0]).MaxWidth = Math.Clamp(ActualWidth - 144 - others, 60, 360);
    }
    private void Fact(string text, string? glyph = null)
    {
        var words = Parts.Line(text, 13, Palette.Secondary);
        words.MaxWidth = 200;
        if (glyph is null) facts.Children.Add(words);
        else facts.Children.Add(new StackPanel { Orientation = Orientation.Horizontal, Spacing = 5, Children = { Parts.Icon(glyph, 12, Palette.Secondary), words } });
    }
}

sealed partial class MemoryEditor : UserControl
{
    public MemoryEditor(MemoryNote note)
    {
        var box = new TextBox { Text = note.Text, MaxLength = Memories.Limit, TextWrapping = TextWrapping.Wrap, MinHeight = 62 }.Named(Tr("修改这条记忆"), tip: false);
        var count = Parts.Line("", 13, Palette.Secondary);
        void Count() => count.Text = $"{box.Text.Length} / {Memories.Limit}";
        Count();
        box.TextChanged += (_, _) => Count();
        void Save() => _ = App.Memories.Update(note, box.Text);
        var composing = false;
        box.TextCompositionStarted += (_, _) => composing = true;
        box.TextCompositionEnded += (_, _) => composing = false;
        box.PreviewKeyDown += (_, e) =>
        {
            // While an input method is composing, the keys belong to it.
            if (composing || e.Key is not (VirtualKey.Enter or VirtualKey.Escape) || InputKeyboardSource.GetKeyStateForCurrentThread(VirtualKey.Shift).HasFlag(CoreVirtualKeyStates.Down)) return;
            e.Handled = true;
            if (e.Key == VirtualKey.Enter) Save(); else App.Memories.Editing = null;
        };
        var cancel = new Button { Content = Tr("取消") };
        cancel.Click += (_, _) => App.Memories.Editing = null;
        var save = new Button { Style = Parts.Style("AccentButtonStyle"), Content = Tr("保存") };
        save.Click += (_, _) => Save();
        var row = Parts.Columns(8, Parts.Rest, GridLength.Auto, GridLength.Auto);
        row.Children.Add(count);
        row.Children.Add(cancel.At(1));
        row.Children.Add(save.At(2));
        Content = new StackPanel { Padding = new(14), Spacing = 10, Children = { box, row } };
        this.Lives(() =>
        {
            box.Focus(FocusState.Programmatic);
            box.SelectAll();
        }, () => { });
    }
}

/// How many memories there are, and how they grew over 30 days.
sealed partial class GrowthCard : UserControl
{
    private static Memories Memories => App.Memories;
    private readonly TextBlock week = Parts.Line("", 13, Palette.Brand), total = Parts.Line("", 32, strong: true), from = Parts.Line("", 13, Palette.Secondary), first = Parts.Line("", 13, Palette.Secondary), day = Parts.Line("", 13);
    private readonly Canvas chart = new() { Background = new SolidColorBrush(Microsoft.UI.Colors.Transparent) };
    private readonly Polygon area = new() { Opacity = 0.16, Fill = Palette.Brand };
    private readonly Polyline line = new() { Stroke = Palette.Brand, StrokeThickness = 2, StrokeLineJoin = PenLineJoin.Round };
    private readonly Rectangle rule = new() { Width = 1, Fill = Palette.Edge, Visibility = Visibility.Collapsed };
    private readonly Ellipse dot = new() { Width = 8, Height = 8, Fill = Palette.Brand };
    private IReadOnlyList<int> series = [];
    private int? hovered;

    public GrowthCard()
    {
        var head = Parts.Columns(8, Parts.Rest, GridLength.Auto);
        head.Children.Add(Parts.Line(Tr("小派记住了"), 15, strong: true));
        head.Children.Add(week.At(1));
        var count = Parts.Columns(6, GridLength.Auto, Parts.Rest, GridLength.Auto);
        var words = Parts.Line(Tr("条关于你的事"));
        words.VerticalAlignment = from.VerticalAlignment = VerticalAlignment.Bottom;
        words.Margin = from.Margin = new(0, 0, 0, 7);
        count.Children.Add(total);
        count.Children.Add(words.At(1));
        count.Children.Add(from.At(2));
        var foot = Parts.Columns(8, Parts.Rest, GridLength.Auto, Parts.Rest);
        var today = Parts.Line(Tr("今天"), 13, Palette.Secondary);
        today.HorizontalAlignment = HorizontalAlignment.Right;
        foot.Children.Add(first);
        foot.Children.Add(day.At(1));
        foot.Children.Add(today.At(2));
        foreach (var part in new UIElement[] { area, rule, line, dot }) chart.Children.Add(part);
        var page = new Grid { RowSpacing = 6 };
        foreach (var height in new[] { GridLength.Auto, GridLength.Auto, Parts.Rest, GridLength.Auto }) page.RowDefinitions.Add(new() { Height = height });
        page.Children.Add(head);
        page.Children.Add(count.At(0, 1));
        page.Children.Add(chart.At(0, 2));
        page.Children.Add(foot.At(0, 3));
        Content = BoardFrame.Card(page, new(18, 15, 18, 14));
        chart.SizeChanged += (_, _) => Draw();
        chart.PointerMoved += (_, e) => Hover((int)Math.Round(e.GetCurrentPoint(chart).Position.X / chart.ActualWidth * (Memories.Days - 1)));
        chart.PointerExited += (_, _) => Hover(null);
        Show();
        this.Lives(() =>
        {
            Memories.Changed += Show;
            Show();
        }, () => Memories.Changed -= Show);
    }
    private void Show()
    {
        week.Text = Memories.Week > 0 ? Tr("近 7 天 +{n}", ("n", Memories.Week)) : "";
        total.Text = Numbers.Grouped(Memories.Notes.Count);
        from.Text = Memories.Stats?.Conversations is > 0 and var chats ? Tr("来自 {n} 个对话", ("n", chats)) : "";
        first.Text = Day(0);
        var growth = Memories.Growth;
        if (series.SequenceEqual(growth)) return;
        series = growth;
        chart.Named(Tr("近 30 天，记忆从 {from} 条增加到 {to} 条", ("from", series[0]), ("to", series[^1])), tip: false);
        Draw();
    }
    private static string Day(int i) => Sidebar.DayText(new DateTimeOffset(DateTime.Today.AddDays(i - (Memories.Days - 1))).ToUnixTimeMilliseconds());
    private void Hover(int? at)
    {
        if (at is { } i) at = Math.Clamp(i, 0, Memories.Days - 1);
        if (hovered == at) return;
        hovered = at;
        Mark();
    }
    private Windows.Foundation.Point At(int i) => new(i * chart.ActualWidth / (Memories.Days - 1), chart.ActualHeight * (1 - series[i] / (Math.Max(4, series.Max()) * 1.12)));
    private void Draw()
    {
        if (chart.ActualWidth <= 0 || series.Count == 0) return;
        var (top, below) = (new PointCollection(), new PointCollection());
        for (var i = 0; i < series.Count; i++)
        {
            top.Add(At(i));
            below.Add(At(i));
        }
        below.Add(new(chart.ActualWidth, chart.ActualHeight));
        below.Add(new(0, chart.ActualHeight));
        (line.Points, area.Points) = (top, below);
        Mark();
    }
    private void Mark()
    {
        if (chart.ActualWidth <= 0 || series.Count == 0) return;
        var shown = hovered ?? series.Count - 1;
        var point = At(shown);
        Canvas.SetLeft(dot, point.X - 4);
        Canvas.SetTop(dot, point.Y - 4);
        Canvas.SetLeft(rule, point.X - 0.5);
        rule.Height = chart.ActualHeight;
        rule.Visibility = hovered is null ? Visibility.Collapsed : Visibility.Visible;
        day.Text = hovered is null ? "" : Day(shown) + " · " + Tr("{n} 条", ("n", series[shown]));
    }
#if TOUR
    internal void TourHover(int? day) => Hover(day);
#endif
}

/// The state of the memory engine before its stored vectors.
sealed partial class EngineCard : UserControl
{
    private static Memories Memories => App.Memories;
    private readonly ContentControl progress = new() { IsTabStop = false, VerticalAlignment = VerticalAlignment.Center };
    private readonly TextBlock vectors = Value(), today = Value(), search = Value(), size = Value();
    private string shown = "";

    public EngineCard()
    {
        var head = Parts.Columns(8, Parts.Rest, GridLength.Auto);
        head.VerticalAlignment = VerticalAlignment.Top;
        head.Children.Add(Parts.Line(Tr("记忆库"), 15, strong: true));
        head.Children.Add(progress.At(1));
        var facts = Parts.Columns(28, GridLength.Auto, GridLength.Auto);
        (facts.RowSpacing, facts.VerticalAlignment, facts.HorizontalAlignment) = (8, VerticalAlignment.Bottom, HorizontalAlignment.Left);
        facts.RowDefinitions.Add(new() { Height = GridLength.Auto });
        facts.RowDefinitions.Add(new() { Height = GridLength.Auto });
        facts.Children.Add(Cell("向量条目", vectors));
        facts.Children.Add(Cell("今日入库", today).At(1));
        facts.Children.Add(Cell("检索耗时", search).At(0, 1));
        facts.Children.Add(Cell("数据库", size).At(1, 1));
        Content = BoardFrame.Card(new Grid { Children = { new VectorCloud(), new Grid { Padding = new(18, 15, 18, 14), Children = { head, facts } } } });
        Show();
        this.Lives(() =>
        {
            Memories.Changed += Show;
            Show();
        }, () => Memories.Changed -= Show);
    }
    private static TextBlock Value() => Parts.Line("—", 18, strong: true);
    private static StackPanel Cell(string name, TextBlock value) => new() { Children = { Parts.Line(Tr(name), 13, Palette.Secondary), value } };
    private void Show()
    {
        var stats = Memories.Stats;
        vectors.Text = stats?.Vectors is { } n ? Numbers.Grouped(n) : "—";
        today.Text = stats?.Today is { } added ? (added > 0 ? "+" : "") + Numbers.Grouped(added) : "—";
        today.Foreground = stats?.Today > 0 ? Palette.Point : Palette.Ink;
        search.Text = stats?.SearchMs is { } ms ? Tr("{n} 毫秒", ("n", Math.Max(1, (int)Math.Round(ms)))) : "—";
        size.Text = stats?.Bytes is { } bytes ? Numbers.Bytes(bytes) : "—";
        // Nothing is said once the model is there.
        var model = Memories.On ? Memories.Model : null;
        if (model?.State == "downloading")
        {
            var words = progress.Content as TextBlock ?? Parts.Line("", 13, Palette.Secondary);
            words.Text = Tr("正在准备 {n}%", ("n", model.Total > 0 ? (int)(100.0 * model.Received / model.Total) : 0));
            ToolTipService.SetToolTip(words, Tr("正在下载记忆模型（{got} / {all}）。下好之前也能用，只是找得没那么准。", ("got", Numbers.Bytes(model.Received)), ("all", Numbers.Bytes(model.Total))));
            progress.Content = words;
        }
        else if (model?.State == "failed" && shown != "failed")
        {
            var retry = new HyperlinkButton { Padding = new(0), MinHeight = 0, Content = Parts.Line(Tr("没有下载成功，重试"), 13, Palette.Point) }.Named(Tr("没有下载成功，重试"), tip: false);
            ToolTipService.SetToolTip(retry, Tr("记忆模型未能下载或校验，请检查网络和磁盘空间后重试。"));
            retry.Click += (_, _) => Memories.RetryModel();
            progress.Content = retry;
        }
        else if (model?.State != "failed") progress.Content = null;
        shown = model?.State ?? "";
    }
}

/// The stored vectors in three dimensions, slowly turning. Every few seconds one lights up with its
/// neighbours. Without vectors, a still grey field. Drawn into one picture: hundreds of moving elements
/// would keep the interface busy.
sealed partial class VectorCloud : UserControl
{
    private static Memories Memories => App.Memories;
    private static readonly CloudPoint[] Field = Scatter();
    private readonly Image screen = new() { Stretch = Stretch.Fill };
    private readonly DispatcherQueueTimer clock;
    private WriteableBitmap? picture;
    private byte[] pixels = [];
    private int width, height;
    private double scale = 1, time = 6;

    public VectorCloud()
    {
        Content = new Border { CornerRadius = new(8), Child = screen };
        IsHitTestVisible = false;
        AutomationProperties.SetAccessibilityView(screen, AccessibilityView.Raw);
        clock = DispatcherQueue.CreateTimer();
        clock.Interval = TimeSpan.FromMilliseconds(33);
        clock.Tick += (_, _) =>
        {
            time += clock.Interval.TotalSeconds;
            if (App.Window.Visible) Draw();
        };
        SizeChanged += (_, _) => Draw();
        ActualThemeChanged += (_, _) => DispatcherQueue.TryEnqueue(Draw);
        this.Lives(() =>
        {
            Memories.Changed += Show;
            Attention.Changed += Show;
            Show();
        }, () =>
        {
            Memories.Changed -= Show;
            Attention.Changed -= Show;
            clock.Stop();
        });
    }
    private static CloudPoint[] Scatter()
    {
        var seed = 11L;
        double Next() => (seed = seed * 16807 % 2147483647) / 2147483647.0 * 2 - 1;
        var points = new CloudPoint[90];
        for (var i = 0; i < points.Length; i++) points[i] = new(Next(), Next(), Next(), false);
        return points;
    }
    private static bool Still => Memories.Points.Count == 0 || !Memories.On || Motion.Calm;
    private void Show()
    {
        Opacity = Memories.On ? 1 : 0.4;
        if (Still || !Attention.Here) clock.Stop(); else if (!clock.IsRunning) clock.Start();
        Draw();
    }
    private void Draw()
    {
        if (XamlRoot is null || ActualWidth < 1 || ActualHeight < 1) return;
        scale = XamlRoot.RasterizationScale;
        var (w, h) = ((int)Math.Round(ActualWidth * scale), (int)Math.Round(ActualHeight * scale));
        if (picture is null || (w, h) != (width, height))
        {
            (width, height, pixels, picture) = (w, h, new byte[w * h * 4], new(w, h));
            screen.Source = picture;
        }
        else Array.Clear(pixels);
        var blank = Memories.Points.Count == 0;
        Paint(blank ? Field : Memories.Points, blank, Still ? 6 : time);
        pixels.CopyTo(picture.PixelBuffer);
        picture.Invalidate();
    }
    private void Paint(IReadOnlyList<CloudPoint> points, bool blank, double s)
    {
        var (turn, tilt, zoom) = (s * 0.22, 0.35 + Math.Sin(s * 0.17) * 0.3, 1 + Math.Sin(s * 0.31) * 0.3);
        var radius = Math.Min(width * 0.42, height * 0.52) * zoom;
        var (ct, st, cl, sl) = (Math.Cos(turn), Math.Sin(turn), Math.Cos(tilt), Math.Sin(tilt));
        var at = new (double X, double Y, double Scale)[points.Count];
        for (var i = 0; i < at.Length; i++)
        {
            var p = points[i];
            var (a, b) = (p.X * ct + p.Z * st, p.Z * ct - p.X * st);
            var near = 2.6 / (2.6 + p.Y * sl + b * cl);
            at[i] = (width * 0.66 + a * near * radius, height / 2.0 + (p.Y * cl - b * sl) * near * radius, near);
        }
        var beat = s / 4.2;
        var part = beat - Math.Floor(beat);
        var glow = blank ? 0 : Math.Clamp(Math.Min(part * 5, (0.85 - part) * 5), 0, 1);
        var picked = (int)((long)beat * 37 % points.Count);
        HashSet<int> around = [];
        if (glow > 0)
        {
            var p = points[picked];
            double Far(CloudPoint q) => (q.X - p.X) * (q.X - p.X) + (q.Y - p.Y) * (q.Y - p.Y) + (q.Z - p.Z) * (q.Z - p.Z);
            around = [.. Enumerable.Range(0, points.Count).Where(i => i != picked).OrderBy(i => Far(points[i])).Take(6)];
            foreach (var i in around) Line(at[picked].X, at[picked].Y, at[i].X, at[i].Y, Palette.Brand.Color, glow * 0.55);
        }
        for (var i = 0; i < at.Length; i++)
        {
            var (fresh, hot, near) = (points[i].Fresh, glow > 0 && (i == picked || around.Contains(i)), at[i].Scale);
            var r = (fresh ? 1.9 : 1.25) * near * near * (0.8 + zoom * 0.2) + (i == picked ? glow * 2.2 : hot ? glow * 0.7 : 0);
            var ink = blank ? Color.FromArgb(255, 128, 128, 128) : fresh ? Palette.Point.Color : Palette.Brand.Color;
            Dot(at[i].X, at[i].Y, r * scale, ink, blank ? 0.3 : fresh || hot ? 1 : Math.Clamp((near - 0.66) * 1.25, 0.14, 0.85));
        }
    }
    private void Dot(double x, double y, double r, Color ink, double strength)
    {
        for (var py = Math.Max(0, (int)(y - r - 1)); py <= Math.Min(height - 1, (int)(y + r + 1)); py++)
            for (var px = Math.Max(0, (int)(x - r - 1)); px <= Math.Min(width - 1, (int)(x + r + 1)); px++)
                Blend(px, py, ink, strength * Math.Clamp(r + 0.5 - Math.Sqrt((px + 0.5 - x) * (px + 0.5 - x) + (py + 0.5 - y) * (py + 0.5 - y)), 0, 1));
    }
    private void Line(double x0, double y0, double x1, double y1, Color ink, double strength)
    {
        // One step for each pixel of the longer side, shared by the two pixels it lies between.
        var (dx, dy) = (x1 - x0, y1 - y0);
        var flat = Math.Abs(dx) >= Math.Abs(dy);
        var steps = (int)Math.Ceiling(Math.Max(Math.Abs(dx), Math.Abs(dy)));
        for (var i = 0; i <= steps; i++)
        {
            var (x, y) = (x0 + dx * i / Math.Max(1, steps) - 0.5, y0 + dy * i / Math.Max(1, steps) - 0.5);
            var (px, py) = ((int)Math.Floor(x), (int)Math.Floor(y));
            var share = flat ? y - py : x - px;
            if (flat) px = (int)Math.Round(x); else py = (int)Math.Round(y);
            Blend(px, py, ink, strength * (1 - share));
            Blend(flat ? px : px + 1, flat ? py + 1 : py, ink, strength * share);
        }
    }
    /// The picture keeps its colours multiplied by how opaque they are.
    private void Blend(int x, int y, Color ink, double strength)
    {
        if (strength <= 0 || x < 0 || y < 0 || x >= width || y >= height) return;
        var i = (y * width + x) * 4;
        void Mix(int at, byte value) => pixels[at] = (byte)Math.Min(255, value * strength + pixels[at] * (1 - strength) + 0.5);
        Mix(i, ink.B);
        Mix(i + 1, ink.G);
        Mix(i + 2, ink.R);
        Mix(i + 3, 255);
    }
}
