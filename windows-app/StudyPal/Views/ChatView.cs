using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media.Imaging;
using Windows.ApplicationModel.DataTransfer;
using static StudyPal.Language;

namespace StudyPal;

/// The open conversation with the field for the next question, or the greeting while it is empty.
public sealed partial class ChatView : UserControl
{
    private static Tutor Tutor => App.Tutor;
    private readonly Chat chat;
    private readonly Grid root = new() { Background = new Microsoft.UI.Xaml.Media.SolidColorBrush(Microsoft.UI.Colors.Transparent), AllowDrop = true };
    private readonly StackPanel thread = new() { Spacing = 24, MaxWidth = 740 };
    private readonly ScrollViewer scroll = new() { Visibility = Visibility.Collapsed };
    private readonly ScrollFollower follower;
    private readonly Composer composer = new();
    private readonly StackPanel greeting = new() { VerticalAlignment = VerticalAlignment.Center, Padding = new(0, 12, 0, 36) };
    private readonly StackPanel suggestions = new() { Orientation = Orientation.Horizontal, Spacing = 10, HorizontalAlignment = HorizontalAlignment.Center, Margin = new(24, 18, 24, 0) };
    private readonly EdgeLight light = new(Composer.Radius);
    private readonly Dictionary<string, FrameworkElement> shown = [];
    private readonly Dictionary<string, CompactionRow> notes = [];
    private readonly TextBlock state = Parts.Text("", 14, Palette.Secondary);
    private int count;
    /// The field is in the greeting.
    private bool? greets;

    public ChatView(Chat chat)
    {
        this.chat = chat;
        var room = new Grid { Children = { thread } };
        scroll.Content = room;
        follower = new(scroll, room);
        AutomationProperties.SetName(scroll, Tr("对话消息"));
        state.Margin = new(40, 0, 0, 0);
        AutomationProperties.SetLiveSetting(state, AutomationLiveSetting.Polite);
        greeting.Children.Add(Greeting());
        greeting.Children.Add(suggestions);
        Suggest("看一道例题", "\uE82D", () => Tutor.Start(StudyExample.Algebra));
        Suggest("理清解题思路", "\uE945", () => Tutor.Start(StudyExample.Motion));
        Suggest("换一道练习", "\uE70F", () => Tutor.Practice(App.Store));
        root.Children.Add(scroll);
        root.Children.Add(greeting);
        Content = root;
        composer.SizeChanged += (_, _) => Fit();
        root.DragOver += (_, e) =>
        {
            if (!Pictures.Has(e.DataView) || !Tutor.Draft.AcceptsFiles) return;
            e.AcceptedOperation = DataPackageOperation.Copy;
            e.DragUIOverride.IsCaptionVisible = false;
            e.Handled = true;
            composer.Dropping = true;
        };
        root.DragLeave += (_, _) => composer.Dropping = false;
        root.Drop += async (_, e) =>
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
        Loaded += (_, _) =>
        {
            chat.Changed += Show;
            Tutor.Changed += Show;
            Tutor.Usage.Changed += Show;
            App.Library.Changed += GoToTarget;
            Show();
            // A conversation opens at its end.
            follower.Follow();
            GoToTarget();
        };
        Unloaded += (_, _) =>
        {
            chat.Changed -= Show;
            Tutor.Changed -= Show;
            Tutor.Usage.Changed -= Show;
            App.Library.Changed -= GoToTarget;
        };
    }
    private void Suggest(string name, string glyph, Action run)
    {
        var button = new Button { CornerRadius = new(17), Padding = new(16, 6, 16, 7), Content = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Children = { Parts.Icon(glyph, 15), Parts.Line(Tr(name)) } } }.Named(Tr(name), tip: false);
        button.Click += (_, _) => run();
        suggestions.Children.Add(button);
    }

    private void Show()
    {
        var empty = chat.Messages.Count == 0;
        Place(empty);
        foreach (var button in suggestions.Children.OfType<Button>()) button.IsEnabled = Tutor.Draft.IsEmpty && !Tutor.Draft.Importing;
        if (empty) return;
        List<FrameworkElement> wanted = [];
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
        var told = chat.Messages[^1] is { Role: "assistant" } last && last.Text.Contains(Tutor.Status);
        var words = Tutor.Pending ? Tutor.Reply is null ? Tr("小派正在想…") : "" : Tutor.Failed && !told ? UiError(Tutor.Status) : "";
        if (words.Length > 0)
        {
            if (state.Text != words)
            {
                (state.Text, state.Foreground) = (words, Tutor.Pending ? Palette.Secondary : Palette.Wrong);
                FrameworkElementAutomationPeer.CreatePeerForElement(state).RaiseAutomationEvent(AutomationEvents.LiveRegionChanged);
            }
            wanted.Add(state);
        }
        else state.Text = "";
        for (var i = 0; i < wanted.Count; i++)
        {
            if (i < thread.Children.Count && ReferenceEquals(thread.Children[i], wanted[i])) continue;
            thread.Children.Remove(wanted[i]);
            thread.Children.Insert(i, wanted[i]);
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
        if (greets is { } before) (before ? greeting : (Panel)root).Children.Remove(composer);
        greets = empty;
        scroll.Visibility = empty ? Visibility.Collapsed : Visibility.Visible;
        greeting.Visibility = empty ? Visibility.Visible : Visibility.Collapsed;
        composer.VerticalAlignment = empty ? VerticalAlignment.Center : VerticalAlignment.Bottom;
        composer.Margin = empty ? new(24, 26, 24, 0) : new(24, 0, 24, 6);
        // Light around the field invites the first question. Later it would only distract.
        composer.Light = empty ? light : null;
        if (empty) greeting.Children.Insert(1, composer); else root.Children.Add(composer);
        if (typing) composer.FocusLater();
        Fit();
    }
    /// The conversation ends behind the field, which hides what passes below it.
    private void Fit()
    {
        if (chat.Messages.Count == 0) return;
        scroll.Margin = new(0, 0, 0, Composer.Below + Composer.Radius);
        thread.Margin = new(24, 18, 24, Math.Max(24, composer.ActualHeight - Composer.Below - Composer.Radius + 28));
    }
    /// Brings one message to the top.
    private void GoToTarget()
    {
        if (App.Library.Target is not { } target || !shown.TryGetValue(target, out var view)) return;
        App.Library.Target = null;
        follower.Pause();
        DispatcherQueue.TryEnqueue(() => scroll.ChangeView(null, view.TransformToVisual(thread).TransformPoint(default).Y, null, true));
    }

    private static StackPanel Greeting() => new()
    {
        HorizontalAlignment = HorizontalAlignment.Center, Spacing = 10, Margin = new(24, 0, 24, 0),
        Children =
        {
            new Image { Source = new BitmapImage(new(System.IO.Path.Combine(AppContext.BaseDirectory, "Assets", "ink-loop.png"))) { DecodePixelType = DecodePixelType.Logical, DecodePixelWidth = 125 }, Width = 125, Height = 105 },
            new TextBlock { Text = Tr("今天想一起弄懂什么？"), FontSize = 32, FontWeight = FontWeights.SemiBold, TextWrapping = TextWrapping.Wrap, TextAlignment = TextAlignment.Center },
            new TextBlock { Text = Tr("我是小派。直接问我，或打开摄像头，一起看纸上的题。"), FontSize = 15, Foreground = Palette.Secondary, TextWrapping = TextWrapping.Wrap, TextAlignment = TextAlignment.Center },
        },
    };
#if TOUR
    internal Composer Field => composer;
    internal ScrollViewer Scroll => scroll;
#endif
}

/// A page that a later stage of this app brings.
public sealed partial class LaterView : UserControl
{
    public LaterView(Board board) => Content = new StackPanel
    {
        VerticalAlignment = VerticalAlignment.Center, HorizontalAlignment = HorizontalAlignment.Center, Spacing = 10,
        Children =
        {
            new FontIcon { Glyph = board == Board.Memory ? "\uE8A4" : "\uE7C3", FontSize = 36, Foreground = Palette.Secondary },
            new TextBlock { Text = Tr("这一页还在制作中。"), Foreground = Palette.Secondary },
        },
    };
}