using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;
using Windows.ApplicationModel.DataTransfer;
using static StudyPal.Language;

namespace StudyPal;

/// The open conversation with the field for the next question, or the greeting while it is empty.
public sealed partial class ChatView : UserControl
{
    public const double TextWidth = 740;
    private static Tutor Tutor => App.Tutor;
    private readonly Chat chat;
    private readonly Grid root = new(), talk = new() { Background = new Microsoft.UI.Xaml.Media.SolidColorBrush(Microsoft.UI.Colors.Transparent), AllowDrop = true };
    private readonly Thread thread;
    private readonly ScrollViewer scroll = new() { Visibility = Visibility.Collapsed };
    private readonly ScrollFollower follower;
    private readonly Composer composer = new();
    private readonly StackPanel greeting = new() { VerticalAlignment = VerticalAlignment.Center, Padding = new(0, 12, 0, 36) };
    private readonly StackPanel suggestions = new() { Orientation = Orientation.Horizontal, Spacing = 10, HorizontalAlignment = HorizontalAlignment.Center, Margin = new(24, 18, 24, 0) };
    private readonly EdgeLight light = new(Composer.Radius);
    private readonly Dictionary<string, FrameworkElement> shown = [];
    private readonly Dictionary<string, CompactionRow> notes = [];
    private readonly TextBlock state = Parts.Text("", 14, Palette.Secondary);
    /// Only while a live session runs.
    private StudyPanel? panel;
    private StudyDivider? divider;
    private FrameworkElement? hint;
    private int count;
    /// The field is in the greeting.
    private bool? greets;

    public ChatView(Chat chat)
    {
        this.chat = chat;
        var room = new Grid();
        scroll.Content = room;
        follower = new(scroll, room);
        room.Children.Add(thread = new(scroll, follower) { MaxWidth = TextWidth });
        AutomationProperties.SetName(scroll, Tr("对话消息"));
        state.Margin = new(40, 0, 0, 0);
        AutomationProperties.SetLiveSetting(state, AutomationLiveSetting.Polite);
        greeting.Children.Add(welcome);
        greeting.Children.Add(suggestions);
        Suggest("看一道例题", "\uE82D", () => Tutor.Start(StudyExample.Algebra));
        Suggest("理清解题思路", "\uE945", () => Tutor.Start(StudyExample.Motion));
        Suggest("换一道练习", "\uE8AC", () => Tutor.Practice(App.Store));
        talk.Children.Add(scroll);
        talk.Children.Add(greeting);
        root.Children.Add(talk);
        Content = root;
        root.SizeChanged += (_, _) => Split();
        talk.SizeChanged += (_, _) => Shrink();
        composer.SizeChanged += (_, _) =>
        {
            Fit();
            Shrink();
        };
        talk.DragOver += (_, e) =>
        {
            if (!Pictures.Has(e.DataView) || !Tutor.Draft.AcceptsFiles) return;
            e.AcceptedOperation = DataPackageOperation.Copy;
            e.DragUIOverride.IsCaptionVisible = false;
            e.Handled = true;
            composer.Dropping = true;
        };
        talk.DragLeave += (_, _) => composer.Dropping = false;
        talk.Drop += async (_, e) =>
        {
            composer.Dropping = false;
            if (!Pictures.Has(e.DataView)) return;
            e.Handled = true;
            var wait = e.GetDeferral();
            try { await Tutor.Draft.Add(await Pictures.Sources(e.DataView)); }
            catch (Exception) { App.Library.Say("无法读取文件"); }
            finally { wait.Complete(); }
        };
        count = chat.Messages.Count;
        Show();
        this.Lives(() =>
        {
            chat.Changed += Show;
            Tutor.Changed += Show;
            Tutor.Study.Changed += Show;
            Tutor.Usage.Changed += Show;
            App.Library.Changed += GoToTarget;
            Show();
            // A conversation opens at its end.
            follower.Follow();
            GoToTarget();
        }, () =>
        {
            chat.Changed -= Show;
            Tutor.Changed -= Show;
            Tutor.Study.Changed -= Show;
            Tutor.Usage.Changed -= Show;
            App.Library.Changed -= GoToTarget;
        });
    }
    private void Suggest(string name, string glyph, Action run)
    {
        var button = new Button { CornerRadius = new(17), Padding = new(16, 6, 16, 7), Content = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Children = { Parts.Icon(glyph, 16, Palette.Brand), Parts.Line(Tr(name)) } } }.Named(Tr(name), tip: false);
        button.Click += (_, _) => run();
        suggestions.Children.Add(button);
    }

    private void Show()
    {
        var live = Tutor.Study.Live;
        if (live == panel is null) Seat(live);
        var empty = chat.Messages.Count == 0 && !live;
        Place(empty);
        foreach (var button in suggestions.Children.OfType<Button>()) button.IsEnabled = Tutor.Draft.IsEmpty && !Tutor.Draft.Importing;
        if (empty) return;
        List<FrameworkElement> wanted = [];
        if (chat.Messages.Count == 0) wanted.Add(hint ??= Hint());
        for (var i = 0; i < chat.Messages.Count; i++)
        {
            var message = chat.Messages[i];
            if (!shown.TryGetValue(message.Id, out var view)) shown[message.Id] = view = new MessageView(message, chat.Id, follower);
            wanted.Add(view);
            foreach (var row in Tutor.Usage.RowsAfter(message, i + 1 < chat.Messages.Count ? chat.Messages[i + 1] : null))
            {
                if (!notes.TryGetValue(row.Id, out var note)) notes[row.Id] = note = new(row, follower);
                wanted.Add(note);
            }
        }
        // What went wrong is written where the answer would be, unless the backend has put it into the answer.
        var told = chat.Messages.LastOrDefault() is { Role: "assistant" } last && last.Text.Contains(Tutor.Status);
        var words = Tutor.Pending ? Tutor.Reply is null ? Tr("小派正在想…") : "" : Tutor.Failed && !told ? UiError(Tutor.Status) : "";
        if (words.Length > 0)
        {
            if (state.Text != words)
            {
                (state.Text, state.Foreground) = (words, Tutor.Pending ? Palette.Secondary : Palette.Wrong);
                state.Announce();
            }
            wanted.Add(state);
        }
        else state.Text = "";
        for (var i = 0; i < wanted.Count; i++)
        {
            if (i < thread.Children.Count && ReferenceEquals(thread.Children[i], wanted[i])) continue;
            var known = thread.Children.Remove(wanted[i]);
            thread.Children.Insert(i, wanted[i]);
            if (!known && IsLoaded) Motion.Enter(wanted[i], 12);
        }
        while (thread.Children.Count > wanted.Count) thread.Children.RemoveAt(thread.Children.Count - 1);
        // A new question or reply always brings the end of the conversation into view.
        if (count != chat.Messages.Count) follower.Follow();
        count = chat.Messages.Count;
    }
    /// The field is in the middle of the greeting, and below a conversation.
    private void Place(bool empty)
    {
        // Before it is on the screen, an element does not tell its parent.
        if (greets == empty) return;
        var typing = composer.HasFocus;
        var moves = greets is not null && IsLoaded;
        var from = moves ? composer.TransformToVisual(root).TransformPoint(default) : default;
        if (greets is { } before) (before ? greeting : (Panel)talk).Children.Remove(composer);
        greets = empty;
        scroll.Visibility = empty ? Visibility.Collapsed : Visibility.Visible;
        greeting.Visibility = empty ? Visibility.Visible : Visibility.Collapsed;
        composer.VerticalAlignment = empty ? VerticalAlignment.Center : VerticalAlignment.Bottom;
        // Light around the field invites the first question. Later it would only distract.
        composer.Light = empty ? light : null;
        if (empty) greeting.Children.Insert(1, composer); else talk.Children.Add(composer);
        if (typing) composer.FocusLater();
        Fit();
        if (!moves || Motion.Calm) return;
        // With the first question the field goes down to its place.
        root.UpdateLayout();
        var to = composer.TransformToVisual(root).TransformPoint(default);
        Motion.Glide(composer, (float)(from.X - to.X), (float)(from.Y - to.Y));
    }
    /// The camera beside the conversation comes or goes.
    private void Seat(bool live)
    {
        if (live)
        {
            root.Children.Add(panel = new());
            root.Children.Add(divider = new() { Width = StudyDivider.Gap });
            divider.Moved += Split;
        }
        else
        {
            root.Children.Remove(panel);
            root.Children.Remove(divider);
            (panel, divider) = (null, null);
        }
        Split();
        Fit();
    }
    private const double Side = 16;
    private void Split()
    {
        if (panel is null || divider is null)
        {
            talk.Margin = default;
            return;
        }
        var (width, height) = (root.ActualWidth, root.ActualHeight);
        if (width <= 0) return;
        var narrow = width < 660;
        panel.Small = narrow;
        divider.Visibility = narrow ? Visibility.Collapsed : Visibility.Visible;
        if (narrow)
        {
            var part = Math.Max(200, Math.Round(height * 0.45));
            (panel.Width, panel.Height) = (width - 24, part);
            (panel.HorizontalAlignment, panel.VerticalAlignment, panel.Margin) = (HorizontalAlignment.Left, VerticalAlignment.Top, new(12, 10, 0, 0));
            talk.Margin = new(0, part + 10, 0, 0);
            return;
        }
        divider.Room = width - StudyDivider.Gap - Side;
        var page = Math.Round(divider.Room * divider.Share);
        (panel.Width, panel.Height) = (page, double.NaN);
        (panel.HorizontalAlignment, panel.VerticalAlignment, panel.Margin) = (HorizontalAlignment.Left, VerticalAlignment.Stretch, new(Side, Side, 0, Side));
        divider.HorizontalAlignment = HorizontalAlignment.Left;
        divider.Margin = new(Side + page, 0, 0, 0);
        talk.Margin = new(Side + page + StudyDivider.Gap, 0, 0, 0);
    }
    private static StackPanel Hint()
    {
        var words = Parts.Text(Tr("指着题目说「{wake}」，也可以在下方输入问题。", ("wake", Wake)), 14, Palette.Secondary);
        words.VerticalAlignment = VerticalAlignment.Center;
        var line = Parts.Columns(12, GridLength.Auto, Parts.Rest);
        line.Children.Add(MessageView.Mark());
        line.Children.Add(words.At(1));
        return new() { Children = { line } };
    }
    private static string Wake => App.Settings.All is var prefs && prefs["customWake"] is { Length: > 0 } own ? own : prefs[IsEnglish ? "en" : "zh"];
    /// The conversation ends behind the field, which hides what passes below it.
    private void Fit()
    {
        var side = panel is null ? 24 : 12;
        composer.Margin = greets == true ? new(24, 26, 24, 0) : new(side, 0, side, 6);
        if (greets == true) return;
        scroll.Margin = new(0, 0, 0, Composer.Below + Composer.Radius);
        thread.Margin = new(side, 18, side, Math.Max(24, composer.ActualHeight - Composer.Below - Composer.Radius + 28));
    }
    /// Brings one message to the top.
    private void GoToTarget()
    {
        if (App.Library.Target is not { } target || !shown.TryGetValue(target, out var view)) return;
        App.Library.Target = null;
        follower.Pause();
        DispatcherQueue.TryEnqueue(() =>
        {
            thread.Settle();
            scroll.ChangeView(null, view.TransformToVisual(thread).TransformPoint(default).Y, null, true);
        });
    }

    /// In a low window the mark gives way first, then the words.
    private void Shrink()
    {
        if (greets != true || talk.ActualHeight <= 0) return;
        var room = talk.ActualHeight - composer.ActualHeight - 26 - 12 - (suggestions.ActualHeight + 18) - 20;
        // Mark, title and note with the gaps between them.
        var words = welcome.Children.Skip(1).Sum(part => part.DesiredSize.Height) + 10;
        var mark = (FrameworkElement)welcome.Children[0];
        var size = Math.Min(125, (room - words - 20) / Pictures.LoopShape);
        mark.Visibility = size >= 56 ? Visibility.Visible : Visibility.Collapsed;
        if (size >= 56) (mark.Width, mark.Height) = (size, size * Pictures.LoopShape);
        welcome.Visibility = room >= words ? Visibility.Visible : Visibility.Collapsed;
        // Not in the middle of the paper but a little above it, as far as there is room.
        greeting.Padding = new(0, 12, 0, Math.Clamp(room - words - 100, 8, 36));
    }
    private readonly StackPanel welcome = new()
    {
        HorizontalAlignment = HorizontalAlignment.Center, Spacing = 10, Margin = new(24, 0, 24, 0),
        Children =
        {
            Pictures.Loop(125),
            new TextBlock { Text = Tr("今天想一起弄懂什么？"), FontSize = 32, FontWeight = FontWeights.SemiBold, TextWrapping = TextWrapping.Wrap, TextAlignment = TextAlignment.Center },
            new TextBlock { Text = Tr("我是小派。直接问我，或打开摄像头，一起看纸上的题。"), FontSize = 15, Foreground = Palette.Secondary, TextWrapping = TextWrapping.Wrap, TextAlignment = TextAlignment.Center },
        },
    };
#if TOUR
    internal Composer Field => composer;
    internal ScrollViewer Scroll => scroll;
    internal StudyPanel? Panel => panel;
    internal StudyDivider? Divider => divider;
#endif
}
