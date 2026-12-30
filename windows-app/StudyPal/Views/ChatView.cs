using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;
using Microsoft.UI.Xaml.Shapes;
using static StudyPal.Language;
using Path = Microsoft.UI.Xaml.Shapes.Path;

namespace StudyPal;

/// The open conversation, or the greeting while it is empty.
public sealed partial class ChatView : UserControl
{
    private readonly Chat chat;
    private readonly StackPanel thread = new() { Spacing = 24, MaxWidth = 740, Margin = new(24, 18, 24, 32) };
    private readonly ScrollViewer scroll = new();
    private readonly Dictionary<string, FrameworkElement> shown = [];

    public ChatView(Chat chat)
    {
        this.chat = chat;
        scroll.Content = new Grid { Children = { thread } };
        AutomationProperties.SetName(scroll, Tr("对话消息"));
        Show();
        Loaded += (_, _) =>
        {
            chat.Changed += Show;
            App.Library.Changed += GoToTarget;
            // A conversation opens at its end.
            scroll.UpdateLayout();
            scroll.ChangeView(null, scroll.ScrollableHeight, null, true);
            GoToTarget();
        };
        Unloaded += (_, _) =>
        {
            chat.Changed -= Show;
            App.Library.Changed -= GoToTarget;
        };
    }
    private void Show()
    {
        if (chat.Messages.Count == 0)
        {
            Content = Greeting();
            return;
        }
        Content = scroll;
        for (var i = 0; i < chat.Messages.Count; i++)
        {
            var message = chat.Messages[i];
            if (!shown.TryGetValue(message.Id, out var view)) shown[message.Id] = view = MessageViews.For(message);
            if (i < thread.Children.Count && ReferenceEquals(thread.Children[i], view)) continue;
            thread.Children.Remove(view);
            thread.Children.Insert(i, view);
        }
        while (thread.Children.Count > chat.Messages.Count) thread.Children.RemoveAt(thread.Children.Count - 1);
    }
    /// Brings one message to the top.
    private void GoToTarget()
    {
        if (App.Library.Target is not { } target || !shown.TryGetValue(target, out var view)) return;
        App.Library.Target = null;
        DispatcherQueue.TryEnqueue(() => scroll.ChangeView(null, view.TransformToVisual(thread).TransformPoint(default).Y, null, true));
    }

    private static StackPanel Greeting()
    {
        var page = new StackPanel { VerticalAlignment = VerticalAlignment.Center, HorizontalAlignment = HorizontalAlignment.Center, Spacing = 10, Margin = new(24, 0, 24, 48) };
        page.Children.Add(new Image { Source = new BitmapImage(new(System.IO.Path.Combine(AppContext.BaseDirectory, "Assets", "ink-loop.png"))) { DecodePixelType = DecodePixelType.Logical, DecodePixelWidth = 125 }, Width = 125, Height = 105 });
        page.Children.Add(new TextBlock { Text = Tr("今天想一起弄懂什么？"), FontSize = 32, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold, TextWrapping = TextWrapping.Wrap, TextAlignment = TextAlignment.Center });
        page.Children.Add(new TextBlock { Text = Tr("我是小派。直接问我，或打开摄像头，一起看纸上的题。"), FontSize = 15, Foreground = Palette.Secondary, TextWrapping = TextWrapping.Wrap, TextAlignment = TextAlignment.Center });
        return page;
    }
}

static class MessageViews
{
    public static FrameworkElement For(ChatMessage message) => message.Role switch
    {
        "event" => new TextBlock { Text = EventText(message.Text), FontSize = 13, Foreground = Palette.Secondary, HorizontalAlignment = HorizontalAlignment.Center, TextWrapping = TextWrapping.Wrap },
        "user" => Question(message),
        _ => Reply(message),
    };
    private static Border Question(ChatMessage message) => new()
    {
        Child = new RichTextView(message.ShownText), Background = Palette.Bubble, CornerRadius = new(12), Padding = new(16, 9, 16, 9), MaxWidth = 614, HorizontalAlignment = HorizontalAlignment.Right,
    };
    private static Grid Reply(ChatMessage message)
    {
        var row = new Grid { ColumnSpacing = 12, ColumnDefinitions = { new() { Width = GridLength.Auto }, new() } };
        var text = new RichTextView(message.ShownText) { Margin = new(0, 2, 0, 0) };
        Grid.SetColumn(text, 1);
        var mark = Mark();
        AutomationProperties.SetName(mark, Tr("小派"));
        row.Children.Add(mark);
        row.Children.Add(text);
        return row;
    }
    private static string EventText(string text)
    {
        const string prefix = "实时学习已结束 · ";
        return text.StartsWith(prefix, StringComparison.Ordinal) ? Tr("实时学习已结束 · {time}", ("time", text[prefix.Length..])) : text;
    }
    /// frontend/assets/mark.svg, sharp at any scale.
    private static Viewbox Mark()
    {
        var loop = new Path
        {
            Data = WinRT.CastExtensions.As<Geometry>(Microsoft.UI.Xaml.Markup.XamlBindingHelper.ConvertValue(typeof(Geometry),
                "M27 159C54 165 80 107 104 72C128 33 163 19 181 39C205 66 172 106 141 130C114 151 91 162 80 148C70 134 91 116 115 124C137 130 153 150 177 151")),
            Stroke = new SolidColorBrush(Windows.UI.Color.FromArgb(255, 0x39, 0x8B, 0xFF)), StrokeThickness = 18,
            StrokeStartLineCap = PenLineCap.Round, StrokeEndLineCap = PenLineCap.Round, StrokeLineJoin = PenLineJoin.Round,
        };
        var point = new Ellipse { Width = 22, Height = 22, Fill = new SolidColorBrush(Windows.UI.Color.FromArgb(255, 0xFF, 0x87, 0x3D)) };
        Canvas.SetLeft(point, 198);
        Canvas.SetTop(point, 138);
        var picture = new Canvas { Width = 240, Height = 240, Children = { loop, point } };
        picture.RenderTransform = new TranslateTransform { Y = 18 };
        return new() { Width = 28, Height = 28, VerticalAlignment = VerticalAlignment.Top, Child = picture };
    }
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
