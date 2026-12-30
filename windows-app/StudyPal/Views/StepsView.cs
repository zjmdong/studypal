using System.Numerics;
using Microsoft.UI.Composition;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Hosting;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Shapes;
using static StudyPal.Language;

namespace StudyPal;

/// A line that folds what is below it.
sealed partial class FoldLine : Button
{
    private readonly TextBlock label = Parts.Line("", ink: Palette.Secondary);
    private readonly ContentPresenter icon = new() { Width = 18, VerticalAlignment = VerticalAlignment.Center };
    private readonly ContentPresenter meta = new() { VerticalAlignment = VerticalAlignment.Center };
    private readonly FontIcon arrow = Parts.Icon("\uE76C", 10, Palette.Secondary);
    private readonly RotateTransform turn = new();

    public FoldLine(Action toggle)
    {
        Style = Parts.Style("QuietButton");
        Padding = new(6, 4, 8, 4);
        Margin = new(-6, 0, 0, 0);
        (arrow.RenderTransform, arrow.RenderTransformOrigin, arrow.VerticalAlignment) = (turn, new(0.5, 0.5), VerticalAlignment.Center);
        Content = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 7, Children = { icon, label, meta, arrow } };
        Click += (_, _) => toggle();
    }
    public void Show(string text, bool open, UIElement? sign, UIElement? more = null, string state = "")
    {
        label.Text = text;
        if (!ReferenceEquals(icon.Content, sign)) icon.Content = sign;
        if (!ReferenceEquals(meta.Content, more)) meta.Content = more;
        meta.Visibility = more is null ? Visibility.Collapsed : Visibility.Visible;
        turn.Angle = open ? 90 : 0;
        AutomationProperties.SetName(this, state.Length == 0 ? text : text + Tr("，") + state);
        AutomationProperties.SetItemStatus(this, Tr(open ? "已展开" : "已收起"));
    }
}

/// Three dots that grow from left to right, and swell in turn while the model thinks.
sealed partial class FlowDots : Canvas
{
    private static readonly (double X, double Y, double Radius, double Still)[] Dots = [(3.6, 14, 2.1, 0.4), (10.8, 12.3, 2.8, 0.65), (19.6, 11, 3.6, 0.85)];
    public FlowDots(bool moving)
    {
        const double scale = 18 / 24.0;
        (Width, Height) = (18, 18);
        for (var i = 0; i < Dots.Length; i++)
        {
            var (x, y, radius, still) = Dots[i];
            var dot = new Ellipse { Width = 2 * radius * scale, Height = 2 * radius * scale, Fill = Palette.Secondary, Opacity = moving ? 1 : still };
            SetLeft(dot, (x - radius) * scale);
            SetTop(dot, (y - radius) * scale);
            Children.Add(dot);
            if (!moving || Motion.Calm) continue;
            ElementCompositionPreview.SetIsTranslationEnabled(dot, true);
            var visual = ElementCompositionPreview.GetElementVisual(dot);
            visual.CenterPoint = new((float)(radius * scale), (float)(radius * scale), 0);
            var ease = visual.Compositor.CreateCubicBezierEasingFunction(new(0.37f, 0), new(0.63f, 1));
            void Swell(string what, Vector3 low, Vector3 high)
            {
                var animation = visual.Compositor.CreateVector3KeyFrameAnimation();
                animation.InsertKeyFrame(0, low);
                animation.InsertKeyFrame(0.5f, high, ease);
                animation.InsertKeyFrame(1, low, ease);
                Run(what, animation);
            }
            void Run(string what, KeyFrameAnimation animation)
            {
                animation.Duration = TimeSpan.FromSeconds(1.5);
                animation.DelayTime = TimeSpan.FromSeconds(0.2 * i);
                animation.DelayBehavior = AnimationDelayBehavior.SetInitialValueBeforeDelay;
                animation.IterationBehavior = AnimationIterationBehavior.Forever;
                visual.StartAnimation(what, animation);
            }
            Swell("Scale", new(0.8f), new(1.15f));
            Swell("Translation", new(0, 1.9f, 0), new(0, -1.9f, 0));
            var light = visual.Compositor.CreateScalarKeyFrameAnimation();
            light.InsertKeyFrame(0, 0.35f);
            light.InsertKeyFrame(0.5f, 1, ease);
            light.InsertKeyFrame(1, 0.35f, ease);
            Run("Opacity", light);
        }
    }
}

/// Thinking and tool calls above a reply. Up to three are listed; more fold into one line, so a long
/// run of tool calls does not push the answer away.
sealed partial class StepsView : UserControl
{
    private readonly ChatMessage message;
    private readonly ScrollFollower follower;
    private readonly StackPanel all = new() { Spacing = 4 }, folded = new() { Spacing = 4, Margin = new(18, 0, 0, 0) };
    private readonly FoldLine head;
    private readonly Dictionary<Step, StepView> views = [];
    private bool open;
    private (int Count, bool Current, bool Open) shown;

    public StepsView(ChatMessage message, ScrollFollower follower)
    {
        (this.message, this.follower) = (message, follower);
        head = new(() =>
        {
            open = !open;
            if (open && App.Tutor.Reply != message) follower.Pause();
            Show();
        });
        Content = all;
        Show();
        // The title of a PDF step needs its file name, which is not saved with the message.
        if (message.Steps.Any(step => step.Name == "read_pdf" && !step.Live)) _ = App.Tutor.LoadSteps(message);
    }
    public void Show()
    {
        var (steps, current) = (message.Steps, App.Tutor.Reply == message);
        if (steps.Count > 3)
        {
            var hidden = current ? steps.Count - 2 : steps.Count;
            var failed = steps.Any(step => step.State(current) == StepState.Fail);
            head.Show(Summary(steps, hidden, current), open, steps.Any(step => step.IsThought) ? new FlowDots(false) : Parts.Icon("\uE9E9", 14, Palette.Secondary),
                failed ? Parts.Icon("\uE711", 11, Palette.Wrong) : null, failed ? Tr("有工具没有成功") : "");
        }
        if (shown == (steps.Count, current, open)) return;
        shown = (steps.Count, current, open);
        all.Children.Clear();
        folded.Children.Clear();
        foreach (var step in steps) if (!views.ContainsKey(step)) views[step] = new(step, message, follower);
        foreach (var view in views.Values) view.Show(current);
        if (steps.Count <= 3)
        {
            foreach (var step in steps) all.Children.Add(views[step]);
            return;
        }
        all.Children.Add(head);
        var visible = current ? 2 : 0;
        if (open)
        {
            foreach (var step in steps.SkipLast(visible)) folded.Children.Add(views[step]);
            all.Children.Add(folded);
        }
        foreach (var step in steps.TakeLast(visible)) all.Children.Add(views[step]);
    }
    private static string Summary(IReadOnlyList<Step> steps, int hidden, bool current)
    {
        if (current) return Tr("前面 {n} 步已完成", ("n", hidden));
        var (thought, tools) = (steps.Where(s => s.IsThought).Sum(s => s.Ms), steps.Count(s => !s.IsThought));
        List<string> parts = [];
        if (thought > 0) parts.Add(Tr("已思考 {n} 秒", ("n", Numbers.Seconds(thought))));
        if (tools > 0) parts.Add(Tr("用了 {n} 次工具", ("n", tools)));
        return string.Join(Tr("，"), parts);
    }
}

sealed partial class StepView : UserControl
{
    private static readonly Dictionary<string, string> Glyphs = new()
    {
        ["read_pdf"] = "\uE8A5", ["read_turns"] = "\uE8BD", ["read_aloud"] = "\uE767", ["search_memory"] = "\uE8A4", ["remember"] = "\uE8A4", ["forget"] = "\uE8A4",
    };
    private readonly Step step;
    private readonly ChatMessage message;
    private readonly FoldLine head;
    private readonly Grid body = Parts.Columns(10, new(2), Parts.Rest);
    private readonly ContentPresenter inside = new() { HorizontalContentAlignment = HorizontalAlignment.Stretch };
    private readonly TextBlock seconds = Parts.Line("", 12, Palette.Secondary);
    private readonly DispatcherTimer clock = new() { Interval = TimeSpan.FromSeconds(1) };
    private (ScrollViewer Box, RichTextView Text)? thought;
    private bool current;
    private StepState? drawn;
    private UIElement? sign, mark;

    public StepView(Step step, ChatMessage message, ScrollFollower follower)
    {
        (this.step, this.message) = (step, message);
        head = new(() =>
        {
            step.IsOpen = !step.IsOpen;
            if (!step.IsOpen) return;
            if (!current) follower.Pause();
            if (!step.Loaded && !step.Live) _ = App.Tutor.LoadSteps(message);
        });
        body.Margin = new(8, 4, 0, 4);
        body.Children.Add(new Rectangle { Fill = Palette.Divider, RadiusX = 1, RadiusY = 1 });
        body.Children.Add(inside.At(1));
        Content = new StackPanel { Spacing = 2, Children = { head, body } };
        clock.Tick += (_, _) => Tick();
        Loaded += (_, _) =>
        {
            step.Changed += Paint;
            step.Grew += Grow;
            Paint();
        };
        Unloaded += (_, _) =>
        {
            step.Changed -= Paint;
            step.Grew -= Grow;
            clock.Stop();
        };
    }
    public void Show(bool current)
    {
        this.current = current;
        Paint();
    }
    private void Tick() => seconds.Text = Tr("{n} 秒", ("n", Numbers.Seconds((DateTime.UtcNow - step.Began).TotalMilliseconds)));
    private void Paint()
    {
        var state = step.State(current);
        var runs = state == StepState.Run;
        if (drawn != state)
        {
            drawn = state;
            sign = step.IsThought ? new FlowDots(runs) : Parts.Icon(Glyphs.GetValueOrDefault(step.Name) ?? "\uE9E9", 14, Palette.Secondary);
            mark = step.IsThought ? runs ? seconds : null : state switch
            {
                StepState.Run => new ProgressRing { Width = 12, Height = 12, IsActive = true },
                StepState.Done => Parts.Icon("\uE73E", 11, Palette.Secondary),
                StepState.Fail => Parts.Icon("\uE711", 11, Palette.Wrong),
                _ => Parts.Icon("\uE738", 11, Palette.Secondary),
            };
            if (step.IsThought && runs) clock.Start(); else clock.Stop();
        }
        if (runs) Tick();
        head.Show(step.Label(current), step.IsOpen, sign, mark, step.IsThought ? "" : Tr(state switch { StepState.Run => "进行中", StepState.Done => "已完成", StepState.Fail => "没有成功", _ => "已停止" }));
        body.Visibility = step.IsOpen ? Visibility.Visible : Visibility.Collapsed;
        if (step.IsOpen) inside.Content = step.IsThought ? Thought(state) : Details(state);
    }
    private void Grow()
    {
        if (step.IsOpen && step.IsThought) inside.Content = Thought(step.State(current));
    }
    private UIElement? Thought(StepState state)
    {
        var text = step.Text.Trim();
        if (text.Length == 0)
            return state == StepState.Run ? null : Parts.Text(Tr(step.Live || step.Loaded ? "这段思考没有保存下来。" : step.Failed ? "暂时读不到。收起后再点开，会重新读取。" : "正在读取…"), ink: Palette.Secondary);
        if (thought is { } known)
        {
            known.Text.Show(text, state == StepState.Run);
            return known.Box;
        }
        var view = new RichTextView(text, 14, quiet: true) { Margin = new(0, 0, 14, 0) };
        var box = new ScrollViewer { Content = view, MaxHeight = 260 };
        // While thinking, the last line stays in view until the student scrolls up.
        if (state == StepState.Run) _ = new ScrollFollower(box, view);
        thought = (box, view);
        return box;
    }
    private Grid Details(StepState state)
    {
        List<(string, string)> rows = [];
        if (step.Name == "read_pdf" && step.File is { } file) rows.Add((Tr("文件"), file));
        if (step.Pages is { } pages) rows.Add((Tr("页码"), pages));
        if (step.Query is { } query) rows.Add((Tr("找什么"), query));
        rows.Add(state == StepState.Fail ? (Tr("原因"), step.Reason) : (Tr("结果"), Tr(state switch { StepState.Run => "还没有结果", StepState.Stop => "已停止", _ => "已完成" })));
        if (state is StepState.Done or StepState.Fail) rows.Add((Tr("用时"), Numbers.SecondsText(step.Ms)));
        return Parts.Facts(rows);
    }
}

/// One line across the chat: older messages were summarized, or left out of one answer.
sealed partial class CompactionRow : UserControl
{
    public CompactionRow(Compaction compaction, ScrollFollower follower)
    {
        var open = false;
        FoldLine head = null!;
        var facts = new ContentPresenter { MaxWidth = 460, HorizontalAlignment = HorizontalAlignment.Center };
        void Show()
        {
            head.Show(compaction.Label, open, Parts.Icon("\uE82D", 14, Palette.Secondary), compaction.Running ? new ProgressRing { Width = 12, Height = 12, IsActive = true } : null);
            facts.Content = open ? Parts.Facts(compaction.Rows(App.Tutor.Usage.Context?.Limit ?? 256_000)) : null;
        }
        head = new(() =>
        {
            open = !open;
            if (open) follower.Pause();
            Show();
        });
        var line = Parts.Columns(12, Parts.Rest, GridLength.Auto, Parts.Rest);
        var (left, right) = (Parts.Rule(), Parts.Rule());
        left.VerticalAlignment = right.VerticalAlignment = VerticalAlignment.Center;
        line.Children.Add(left);
        line.Children.Add(head.At(1));
        line.Children.Add(right.At(2));
        Content = new StackPanel { Spacing = 8, Children = { line, facts } };
        Loaded += (_, _) => App.Tutor.Usage.Changed += Show;
        Unloaded += (_, _) => App.Tutor.Usage.Changed -= Show;
        Show();
    }
}