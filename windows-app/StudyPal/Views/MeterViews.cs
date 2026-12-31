using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Shapes;
using static StudyPal.Language;

namespace StudyPal;

/// A ring that shows a share at once. The one of the system goes there slowly, and starts over with every change.
sealed partial class Dial : UserControl
{
    private readonly Ellipse arc;
    private readonly double round;
    public Dial(double size, double thick)
    {
        round = Math.PI * (size - thick) / thick;
        arc = new()
        {
            Width = size, Height = size, StrokeThickness = thick, StrokeDashCap = PenLineCap.Flat, RenderTransformOrigin = new(0.5, 0.5), RenderTransform = new RotateTransform { Angle = -90 },
        };
        IsHitTestVisible = false;
        Content = new Grid { Width = size, Height = size, Children = { new Ellipse { Stroke = Palette.Divider, StrokeThickness = thick }, arc } };
    }
    public void Show(double share, Brush ink)
    {
        arc.Stroke = ink;
        arc.Visibility = share > 0 ? Visibility.Visible : Visibility.Collapsed;
        arc.StrokeDashArray = share >= 1 ? null : new() { share * round, round };
    }
}

/// Below the field: tokens and cost of this chat, and how full its context is.
sealed partial class MeterRow : UserControl
{
    private static ChatUsage Usage => App.Tutor.Usage;
    private readonly TextBlock words = Parts.Line("", 12, Palette.Secondary);
    private readonly Button total, context;
    private readonly Dial ring = new(16, 2);

    public MeterRow()
    {
        total = new() { Style = Parts.Style("QuietButton"), Height = 24, Padding = new(6, 0, 6, 0), Content = words, Flyout = Parts.Panel(350, 18, FlyoutPlacementMode.TopEdgeAlignedRight, UsagePanel) };
        context = new() { Style = Parts.Style("QuietButton"), Height = 24, Padding = new(6, 0, 6, 0), Content = ring, Flyout = Parts.Panel(350, 18, FlyoutPlacementMode.TopEdgeAlignedRight, ContextPanel) };
        Content = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 4, Height = 24, HorizontalAlignment = HorizontalAlignment.Right, Margin = new(8, 0, 8, 0), Children = { total, context } };
        Show();
        this.Lives(() =>
        {
            Usage.Changed += Show;
            Show();
        }, () => Usage.Changed -= Show);
    }
    private void Show()
    {
        var all = Usage.All;
        total.Visibility = all is not null || Usage.Unreported ? Visibility.Visible : Visibility.Collapsed;
        words.Text = all is null ? Tr("未提供用量") : Tr("{n} token", ("n", Tokens.Count(all.Input + all.Output))) + (all.Cost is { } cost ? " · " + cost.Text(about: true) : "");
        total.Named(Tr("这个对话的用量") + Tr("，") + words.Text);
        context.Visibility = Usage.Context is null ? Visibility.Collapsed : Visibility.Visible;
        if (Usage.Context is not { } use) return;
        var share = Math.Min(1, use.Used / use.Limit);
        ring.Show(Math.Max(0.03, share), use.High ? Palette.Point : Palette.Brand);
        context.Named(Tr("上下文已用 {n}%", ("n", (int)Math.Round(share * 100, MidpointRounding.AwayFromZero))));
    }
#if TOUR
    internal Button Total => total;
    internal Button Context => context;
#endif

    private static StackPanel UsagePanel()
    {
        var panel = new StackPanel { Spacing = 10, Children = { Parts.Text(Tr("用量"), 16, strong: true) } };
        if (Usage.All is not { } all)
        {
            panel.Children.Add(Parts.Text(Tr("此服务未提供用量，所以这里没有数字。想了解用了多少，请到服务商的网站查看。"), ink: Palette.Secondary));
            return panel;
        }
        // A reopened chat has only its total.
        List<Tokens> columns = Usage.Turn is { } turn ? [turn.Tokens, all] : [all];
        var both = columns.Count == 2;
        var table = Parts.Columns(16, both ? [Parts.Rest, GridLength.Auto, GridLength.Auto] : [Parts.Rest, GridLength.Auto]);
        table.RowSpacing = 5;
        void Line(string name, IEnumerable<string> values, bool sub = false, bool strong = false)
        {
            var row = table.RowDefinitions.Count;
            table.RowDefinitions.Add(new() { Height = GridLength.Auto });
            var (size, ink) = (sub ? 12 : 14, sub ? Palette.Secondary : Palette.Ink);
            var label = Parts.Text(name, size, ink, strong).At(0, row);
            label.Margin = new(sub ? 14 : 0, 0, 0, 0);
            table.Children.Add(label);
            foreach (var (value, i) in values.Select((value, i) => (value, i)))
            {
                var part = Parts.Line(value, size, ink, strong).At(i + 1, row);
                part.HorizontalAlignment = HorizontalAlignment.Right;
                table.Children.Add(part);
            }
        }
        // Where there is a column for the last turn, `first` is what it says.
        string[] With(string first, string rest) => both ? [first, rest] : [rest];
        Line("", With(Tr("这一轮"), Tr("整个对话")), sub: true);
        Line(Tr("小派读的"), columns.Select(c => Tokens.Count(c.Input)));
        Line(Tr("其中读过的内容（更便宜）"), columns.Select(c => Tokens.Count(c.Cached)), sub: true);
        Line(Tr("小派写的"), columns.Select(c => Tokens.Count(c.Output)));
        if (all.Reasoning > 0) Line(Tr("其中思考"), columns.Select(c => Tokens.Count(c.Reasoning)), sub: true);
        if (Usage.Background is { } background)
        {
            Line(Tr("问答"), With(columns[0].Brief, Usage.Answer?.Brief ?? "—"), sub: true);
            Line(Tr("自动整理和记忆"), With("—", background.Brief), sub: true);
        }
        if (all.Cost is not null) Line(Tr("估算费用"), columns.Select(c => c.Cost?.Text() ?? "—"), strong: true);
        panel.Children.Add(table);
        panel.Children.Add(Parts.Text(Tr("数字的单位是 token，大约 1 个汉字算 1 个。") + (all.Cost is null ? "" : Tr("费用是估算，以 DeepSeek 账单为准。")), 12, Palette.Secondary));
        return panel;
    }

    private static StackPanel ContextPanel()
    {
        var panel = new StackPanel { Spacing = 10, Children = { Parts.Text(Tr("上下文"), 16, strong: true) } };
        if (Usage.Context is not { } use) return panel;
        var parts = ContextUse.Names.Where(p => use.Parts.GetValueOrDefault(p.Key) > 0).Select(p => (Ink: Palette.Part(p.Key), Name: Tr(p.Name), Tokens: use.Parts[p.Key])).ToList();
        panel.Children.Add(Parts.Text(Tr("小派每次回答，都会把这个对话从头看一遍。"), 12, Palette.Secondary));
        var head = Parts.Columns(8, Parts.Rest, GridLength.Auto);
        head.Children.Add(Parts.Text(Tr("已用 {share}", ("share", use.Share(use.Used))), 20, strong: true));
        var sum = Parts.Text(Tokens.Count(use.Used) + " / " + Tokens.Count(use.Limit), ink: Palette.Secondary).At(1);
        sum.VerticalAlignment = VerticalAlignment.Bottom;
        head.Children.Add(sum);
        panel.Children.Add(head);

        // The panel is 350 wide with 18 around it and a line of 1.
        const double width = 312;
        var stripes = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 1 };
        foreach (var part in parts)
        {
            var piece = new Rectangle { Fill = part.Ink, Width = Math.Max(2, width * part.Tokens / use.Limit - 1) };
            ToolTipService.SetToolTip(piece, $"{part.Name} · {Tokens.Count(part.Tokens)} · {use.Share(part.Tokens)}");
            stripes.Children.Add(piece);
        }
        var at = use.CompactAt / use.Limit;
        var bar = new Canvas { Width = width, Height = 34 };
        var track = new Border { Width = width, Height = 10, CornerRadius = new(5), Background = Palette.Divider, Child = stripes };
        var mark = new Rectangle { Width = 2, Height = 16, Fill = Palette.Ink };
        var note = Parts.Line(Tr("{n}% 自动整理", ("n", (int)Math.Round(at * 100, MidpointRounding.AwayFromZero))), 11, Palette.Secondary);
        note.Measure(new(double.PositiveInfinity, double.PositiveInfinity));
        Canvas.SetTop(track, 3);
        Canvas.SetLeft(mark, width * at - 1);
        Canvas.SetLeft(note, Math.Clamp(width * at - note.DesiredSize.Width / 2, 0, width - note.DesiredSize.Width));
        Canvas.SetTop(note, 18);
        foreach (var piece in new UIElement[] { track, mark, note }) bar.Children.Add(piece);
        panel.Children.Add(bar);

        var table = Parts.Columns(14, Parts.Rest, GridLength.Auto, GridLength.Auto);
        table.RowSpacing = 5;
        void Row(Brush? ink, string name, double tokens)
        {
            var row = table.RowDefinitions.Count;
            table.RowDefinitions.Add(new() { Height = GridLength.Auto });
            var square = new Border { Width = 11, Height = 11, CornerRadius = new(3), Background = ink, BorderBrush = Palette.Secondary, BorderThickness = new(ink is null ? 1 : 0) };
            table.Children.Add(new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Children = { square, Parts.Line(name) } }.At(0, row));
            var (count, share) = (Parts.Line(Tokens.Count(tokens), ink: Palette.Secondary).At(1, row), Parts.Line(use.Share(tokens), strong: true).At(2, row));
            count.HorizontalAlignment = share.HorizontalAlignment = HorizontalAlignment.Right;
            table.Children.Add(count);
            table.Children.Add(share);
        }
        foreach (var part in parts) Row(part.Ink, part.Name, part.Tokens);
        Row(null, Tr("剩余空间"), Math.Max(0, use.Limit - use.Used));
        panel.Children.Add(table);
        var left = use.CompactAt - use.Used;
        if (Usage.Summarizing || left > 0)
            panel.Children.Add(Parts.Text(Usage.Summarizing ? Tr("正在自动整理，你可以继续提问。") : Tr("再用 {n} 就会自动整理，对话可以一直继续。", ("n", Tokens.Count(left))), 12, Palette.Secondary));
        if (use.Window > 0 && App.Tutor.Models.Model is { } model)
        {
            var row = Parts.Columns(8, Parts.Rest, GridLength.Auto);
            row.Children.Add(Parts.Text(Tr("{name} 一次最多能看", ("name", model.Label)), 12, Palette.Secondary));
            row.Children.Add(Parts.Text(Tokens.Count(use.Window), 12, Palette.Secondary).At(1));
            panel.Children.Add(row);
        }
        return panel;
    }
}

/// Model and thinking level of this chat: a button in the composer and its panel.
sealed partial class ModelButton : UserControl
{
    private static ModelChoice Models => App.Tutor.Models;
    private readonly Button button;
    private readonly TextBlock name = Parts.Line("", 13), level = Parts.Line("", 13, Palette.Secondary);
    private readonly Flyout panel;
    private Flyout? list;
    private Action? refresh;

    public ModelButton()
    {
        name.MaxWidth = 220;
        panel = Parts.Panel(300, 18, FlyoutPlacementMode.TopEdgeAlignedLeft, Panel);
        button = new()
        {
            Height = 34, CornerRadius = new(17), Padding = new(13, 0, 12, 0), Flyout = panel, HorizontalAlignment = HorizontalAlignment.Left,
            Content = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 7, Children = { name, level, Parts.Icon("\uE70D", 11, Palette.Secondary) } },
        };
        Content = button;
        Show();
        // Beside the camera there is little room: the name of the model gives way, not the buttons after it.
        SizeChanged += (_, _) => Fit();
        level.SizeChanged += (_, _) => Fit();
        void Fit() => name.MaxWidth = Math.Clamp(ActualWidth - level.ActualWidth - 52, 24, 220);
        this.Lives(() =>
        {
            Models.Changed += Show;
            Models.Wanted += Open;
            Show();
        }, () =>
        {
            Models.Changed -= Show;
            Models.Wanted -= Open;
        });
    }
    private void Open() => panel.ShowAt(button);
    private void Show()
    {
        Visibility = Models.Model is null ? Visibility.Collapsed : Visibility.Visible;
        if (Models.Model is not { } model) return;
        name.Text = model.Label;
        level.Text = Models.Effort == "none" ? Models.LevelName("none") : ModelChoice.Short(Models.Effort);
        level.Visibility = Models.Adjustable ? Visibility.Visible : Visibility.Collapsed;
        button.Named(Models.Adjustable ? Tr("模型 {name}，{level}", ("name", model.Label), ("level", Models.LevelName(Models.Effort))) : Tr("模型 {name}", ("name", model.Label)));
    }

    private StackPanel Panel()
    {
        var page = new StackPanel { Spacing = 12 };
        var chosen = Fill(page);
        void Update()
        {
            // Another model may have other levels.
            if (Models.Model?.Id != chosen) chosen = Fill(page); else refresh?.Invoke();
        }
        page.Lives(() => Models.Changed += Update, () => Models.Changed -= Update);
        return page;
    }
    private string? Fill(StackPanel page)
    {
        page.Children.Clear();
        var levels = Models.Shown;
        // The choice is saved once the knob is released.
        int? moving = null;
        int Place() => Math.Max(0, levels.ToList().IndexOf(Models.Effort));
        var title = Parts.Line("", 15, strong: true);
        var reset = new Button { Style = Parts.Style("QuietButton"), Width = 28, Height = 24, Content = Parts.Icon("\uE7A7", 15) }.Named(Tr(Models.Model?.Always == true ? "恢复默认：最少" : "恢复默认：关闭"));
        reset.Click += (_, _) => _ = Models.Save(effort: "none");
        var hint = Parts.Text("", 12, Palette.Secondary);
        var slider = new LevelSlider(levels.Count, Place()) { IsEnabled = Models.Adjustable };
        var head = Parts.Columns(8, Parts.Rest, GridLength.Auto);
        head.Height = 24;
        head.Children.Add(title);
        head.Children.Add(reset.At(1));
        void Show()
        {
            var now = levels[Math.Min(moving ?? Place(), levels.Count - 1)];
            title.Text = Models.Adjustable ? Models.LevelName(now) : Tr("不能调节思考");
            reset.Visibility = Models.Adjustable && now != "none" ? Visibility.Visible : Visibility.Collapsed;
            hint.Text = Models.Hint(now);
            slider.Describe(title.Text);
        }
        refresh = () =>
        {
            Show();
            if (moving is null) slider.Set(Place());
        };
        slider.Changed += (level, done) =>
        {
            moving = done ? null : level;
            if (done) _ = Models.Save(effort: levels[level]);
            Show();
        };
        Show();
        foreach (var part in new UIElement[] { head, slider, hint, Parts.Rule() }) page.Children.Add(part);
        var row = Parts.Columns(8, Parts.Rest, GridLength.Auto);
        row.Children.Add(About(Models.Model));
        row.Children.Add(Parts.Icon("\uE76C", 12, Palette.Secondary).At(1));
        var choose = Parts.Row(row, () => { }).Named(Tr("选择模型") + Tr("，") + Models.Model?.Label, tip: false);
        choose.Margin = new(-10, -5, -10, -5);
        choose.Flyout = list = Parts.Panel(270, 8, FlyoutPlacementMode.RightEdgeAlignedBottom, List);
        page.Children.Add(choose);
        return Models.Model?.Id;
    }
    /// A model with what it can do, as small labels.
    private static StackPanel About(ChatModel? model)
    {
        var column = new StackPanel { Spacing = 5, Children = { Parts.Line(model?.Label ?? "") } };
        if (model is null || !model.Image && !model.Thinks) return column;
        var tags = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 5 };
        void Tag(string text, SolidColorBrush ink, string meaning)
        {
            var words = new TextBlock { Text = text, FontSize = 10, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold, Foreground = ink, Margin = new(7, 1, 7, 2) };
            tags.Children.Add(new Grid { Children = { new Rectangle { Fill = ink, Opacity = 0.14, RadiusX = 8, RadiusY = 8 }, words } }.Named(meaning));
        }
        if (model.Image) Tag("Vision", Palette.Brand, Tr("能看图"));
        if (model.Thinks) Tag("Thinking", Palette.Part("tools"), Tr("能思考"));
        column.Children.Add(tags);
        return column;
    }
    private StackPanel List()
    {
        var rows = new StackPanel { Spacing = 2 };
        foreach (var model in Models.Models)
        {
            var (chosen, blind) = (model.Id == Models.Model?.Id, Models.IsBlind(model));
            var row = Parts.Columns(8, Parts.Rest, GridLength.Auto);
            var about = About(model);
            if (blind) about.Children.Add(Parts.Text(Tr("看不了图，实时学习时不能用"), 12, Palette.Secondary));
            row.Children.Add(about);
            if (chosen) row.Children.Add(Parts.Icon("\uE73E", 16, Palette.Brand).At(1));
            var line = Parts.Row(row, () =>
            {
                list?.Hide();
                Models.Choose(model);
            }).Named(model.Label, tip: false);
            if (chosen) Microsoft.UI.Xaml.Automation.AutomationProperties.SetItemStatus(line, "✓");
            line.IsEnabled = !blind;
            rows.Children.Add(line);
        }
        var gear = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 10, Children = { Parts.Icon("\uE713", 16), Parts.Line(Tr("前往配置页")) } };
        var settings = Parts.Row(gear, () =>
        {
            list?.Hide();
            panel.Hide();
            _ = Dialogs.Settings(SettingsPage.Api);
        }).Named(Tr("前往配置页"), tip: false);
        return new() { Spacing = 4, Children = { new ScrollViewer { Content = rows, MaxHeight = 340 }, Parts.Rule(), settings } };
    }
#if TOUR
    internal Button Button => button;
    internal Flyout Opened => panel;
#endif
}
