using System.Text.Json.Nodes;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Shapes;
using Windows.ApplicationModel.DataTransfer;
using static StudyPal.Language;
using Path = Microsoft.UI.Xaml.Shapes.Path;

namespace StudyPal;

/// A question, a reply, or a note about what happened.
sealed partial class MessageView : UserControl
{
    private readonly ChatMessage message;
    private readonly string chat;
    private readonly ScrollFollower follower;
    private readonly StackPanel body = new() { Spacing = 8 };
    private RichTextView? text;
    private Border? bubble;
    private StepsView? steps;
    private MessageFiles? files;
    private Button? more;

    public MessageView(ChatMessage message, string chat, ScrollFollower follower)
    {
        (this.message, this.chat, this.follower) = (message, chat, follower);
        switch (message.Role)
        {
            case "event":
                var note = Parts.Text(EventText(message.Text), 13, Palette.Secondary);
                note.HorizontalAlignment = HorizontalAlignment.Center;
                Content = note;
                return;
            case "user":
                (body.HorizontalAlignment, body.MaxWidth) = (HorizontalAlignment.Right, 614);
                Content = body;
                break;
            default:
                var row = Parts.Columns(12, GridLength.Auto, Parts.Rest);
                row.Children.Add(Mark().Named(Tr("小派"), tip: false));
                row.Children.Add(body.At(1));
                Content = row;
                break;
        }
        Show();
        Loaded += (_, _) =>
        {
            message.Changed += Show;
            Show();
        };
        Unloaded += (_, _) => message.Changed -= Show;
    }
    private void Show()
    {
        var current = App.Tutor.Reply == message;
        var refs = message.Body.At("attachments").Items().ToList();
        if (refs.Count > 0 && files is null) body.Children.Insert(0, files = new(chat) { HorizontalAlignment = message.Role == "user" ? HorizontalAlignment.Right : HorizontalAlignment.Left });
        if (files is not null)
        {
            files.Visibility = refs.Count > 0 ? Visibility.Visible : Visibility.Collapsed;
            files.Show(refs);
        }
        if (message.Steps.Count > 0)
        {
            if (steps is null) body.Children.Insert(files is null ? 0 : 1, steps = new(message, follower));
            steps.Show();
        }
        var words = message.ShownText;
        if (words.Length > 0)
        {
            if (text is null)
            {
                text = new(words);
                if (message.Role == "user") body.Children.Add(bubble = new() { Child = text, Background = Palette.Bubble, CornerRadius = new(12), Padding = new(16, 9, 16, 9), HorizontalAlignment = HorizontalAlignment.Right });
                else
                {
                    text.Margin = new(0, 2, 0, 0);
                    body.Children.Add(text);
                }
            }
            else text.Show(words, current);
        }
        if (message.Role == "user") return;
        if (more is null)
        {
            more = Options();
            body.Children.Add(more);
        }
        else if (body.Children[^1] != more)
        {
            body.Children.Remove(more);
            body.Children.Add(more);
        }
        // The room for it is there from the start, so that nothing moves at the end.
        (more.Opacity, more.IsEnabled) = current ? (0, false) : (1, true);
    }
    private Button Options()
    {
        var menu = new MenuFlyout();
        menu.Opening += (_, _) =>
        {
            menu.Items.Clear();
            menu.Items.Add(Menus.Item(Tr("复制"), "\uE8C8", () =>
            {
                var data = new DataPackage();
                data.SetText(message.ShownText);
                Clipboard.SetContent(data);
            }, enabled: message.ShownText.Length > 0));
            menu.Items.Add(Menus.Item(Tr("查看耗时"), "\uE916", () => _ = Dialogs.Timing(message.Body.At("timing"))));
        };
        return new Button { Style = Parts.Style("QuietButton"), Width = 32, Height = 26, Margin = new(-8, -4, 0, 0), Flyout = menu, Content = Parts.Icon("\uE712", 16) }.Named(Tr("回复选项"));
    }
#if TOUR
    internal ChatMessage Message => message;
    internal RichTextView? Words => text;
#endif

    private static string EventText(string text)
    {
        const string prefix = "实时学习已结束 · ";
        return text.StartsWith(prefix, StringComparison.Ordinal) ? Tr("实时学习已结束 · {time}", ("time", text[prefix.Length..])) : text;
    }
    /// frontend/assets/mark.svg, sharp at any scale.
    public static Viewbox Mark()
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

/// A picture of a file, or a badge with its format.
sealed partial class FileChip : Button
{
    public const double Side = 64;
    public FileChip(FileData file, Action open)
    {
        Style = Parts.Style("QuietButton");
        (Width, Height, CornerRadius) = (Side, Side, new(8));
        var kind = System.IO.Path.GetExtension(file.Name).TrimStart('.').ToLowerInvariant();
        var inside = new Grid { Width = Side, Height = Side };
        if (kind != "pdf" && file.Images.FirstOrDefault() is { } address && Pictures.Show(address, 128) is { } picture)
            inside.Children.Add(new Image { Source = picture, Stretch = Stretch.UniformToFill, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center });
        else
        {
            var ink = kind == "pdf" ? Palette.Wrong : Palette.Brand;
            var name = Parts.Text(kind switch { "pdf" => "PDF", "txt" => "TXT", "md" => "MD", "csv" => "CSV", _ => "FILE" }, 10, ink, strong: true);
            name.HorizontalAlignment = HorizontalAlignment.Center;
            inside.Background = Palette.Tint;
            inside.Children.Add(new StackPanel { Spacing = 3, VerticalAlignment = VerticalAlignment.Center, Children = { Parts.Icon("\uE8A5", 20, ink), name } });
        }
        Content = new Border { Child = inside, CornerRadius = new(8), BorderBrush = Palette.Divider, BorderThickness = new(1) };
        this.Named(Tr("查看附件 {name}", ("name", file.Name)));
        ToolTipService.SetToolTip(this, file.Name);
        Click += (_, _) => open();
    }
}

/// Files that were sent with a message.
sealed partial class MessageFiles(string chat) : StackPanel
{
    private List<string> shown = [];
    public async void Show(IReadOnlyList<JsonNode?> refs)
    {
        var ids = refs.Select(item => item.At("id").Text() ?? "").ToList();
        if (ids.SequenceEqual(shown)) return;
        shown = ids;
        (Orientation, Spacing) = (Orientation.Horizontal, 8);
        Children.Clear();
        var places = refs.Select(item => new Border { Width = FileChip.Side, Height = FileChip.Side, CornerRadius = new(8), Background = Palette.Tint }.Named(item.At("name").Text() ?? "")).ToList();
        foreach (var place in places) Children.Add(place);
        foreach (var (id, place) in ids.Zip(places))
        {
            var file = await Load(id, true);
            if (!ReferenceEquals(shown, ids)) return;
            if (file is not null)
            {
                (place.Background, place.Child) = (null, new FileChip(file, () => Open(id)));
                ToolTipService.SetToolTip(place, null);
                continue;
            }
            var unknown = Parts.Text("?", 18, Palette.Secondary);
            (unknown.HorizontalAlignment, unknown.VerticalAlignment) = (HorizontalAlignment.Center, VerticalAlignment.Center);
            place.Child = unknown;
            ToolTipService.SetToolTip(place, Tr("本机附件暂不可用"));
        }
    }
    private async Task<FileData?> Load(string id, bool thumbnail)
    {
        if (App.Library.Files.TryGetValue(id, out var file)) return file;
        // It may still be on its way into the database.
        try { return await App.Library.Work.Add(() => App.Backend.Attachment(chat, id, thumbnail)); } catch (BackendException) { return null; }
    }
    private async void Open(string id)
    {
        if (await Load(id, false) is { } file) await Dialogs.Show(file);
        else App.Library.Say("本机附件暂不可用");
    }
}