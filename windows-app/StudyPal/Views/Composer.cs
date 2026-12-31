using Microsoft.UI.Input;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Media;
using Windows.ApplicationModel.DataTransfer;
using Windows.System;
using Windows.UI.Core;
using static StudyPal.Language;

namespace StudyPal;

/// The field for the next question, its files, and the buttons below it.
sealed partial class Composer : UserControl
{
    public const double Radius = 16;
    /// How much of it is below the entry.
    public const double Below = 30;
    private static Tutor Tutor => App.Tutor;
    private static Draft Draft => App.Tutor.Draft;
    private readonly Grid stack = new() { MaxWidth = 740 };
    private readonly Grid inside = new() { RowSpacing = 8, Padding = new(12, 10, 10, 10) };
    private readonly Border box;
    private readonly TextBox entry;
    private readonly ScrollViewer strip = new() { HorizontalScrollMode = ScrollMode.Auto, HorizontalScrollBarVisibility = ScrollBarVisibility.Hidden, VerticalScrollMode = ScrollMode.Disabled, VerticalScrollBarVisibility = ScrollBarVisibility.Disabled };
    private readonly StackPanel files = new() { Orientation = Orientation.Horizontal, Spacing = 10, Padding = new(0, 7, 7, 0) };
    private readonly ProgressRing reading = new() { Width = 20, Height = 20, Margin = new(10, 0, 10, 0) };
    private readonly Button attach, begin, listen, send;
    /// Rests while StudyPal listens.
    private readonly ContentControl desk;
    private readonly Grid layers;
    private ListenLayer? listening;
    private SlowNote? slow;
    private readonly FontIcon sign = new() { FontSize = 15 };
    private readonly StackPanel drop;
    private readonly Dictionary<string, FrameworkElement> chips = [];
    private bool composing;

    public Composer()
    {
        entry = new()
        {
            AcceptsReturn = true, TextWrapping = TextWrapping.Wrap, MaxLength = Draft.Limit, FontSize = 16, MinHeight = 46, MaxHeight = 122, PlaceholderText = Tr("把你卡住的那一步告诉我…"),
            BorderThickness = new(0), Padding = new(4, 6, 4, 4), Text = Draft.Text,
        };
        // The box around it is its frame.
        foreach (var name in new[] { "TextControlBackground", "TextControlBackgroundPointerOver", "TextControlBackgroundFocused", "TextControlBackgroundDisabled", "TextControlBorderBrush", "TextControlBorderBrushPointerOver", "TextControlBorderBrushFocused" })
            entry.Resources[name] = new SolidColorBrush(Microsoft.UI.Colors.Transparent);
        entry.Resources["TextControlBorderThemeThicknessFocused"] = new Thickness(0);
        entry.Named(Tr("给小派发消息"), tip: false);
        entry.TextCompositionStarted += (_, _) => composing = true;
        entry.TextCompositionEnded += (_, _) =>
        {
            composing = false;
            Take();
        };
        entry.TextChanged += (_, _) => Take();
        entry.PreviewKeyDown += (_, e) =>
        {
            // While an input method is composing, the key belongs to it.
            if (e.Key != VirtualKey.Enter || composing || InputKeyboardSource.GetKeyStateForCurrentThread(VirtualKey.Shift).HasFlag(CoreVirtualKeyStates.Down)) return;
            e.Handled = true;
            Take();
            Tutor.Send();
        };
        entry.Paste += (_, e) =>
        {
            var data = Clipboard.GetContent();
            if (!Pictures.Has(data)) return;
            e.Handled = true;
            Add(() => Pictures.Sources(data));
        };

        var menu = new MenuFlyout { Placement = FlyoutPlacementMode.TopEdgeAlignedLeft };
        menu.Opening += (_, _) =>
        {
            menu.Items.Clear();
            menu.Items.Add(Menus.Item(Tr("图片"), "\uEB9F", () => Pick(".png", ".jpg", ".jpeg", ".webp")));
            menu.Items.Add(Menus.Item(Tr("文件"), "\uE8A5", () => Pick(".pdf", ".txt", ".md", ".csv")));
        };
        attach = Round(Parts.Icon("\uE710", 15), Tr("添加图片或文件"));
        ToolTipService.SetToolTip(attach, Tr("添加图片、PDF 或文本文件"));
        attach.Flyout = menu;
        begin = Round(Parts.Icon("\uE722", 16), Tr("开始学习"));
        begin.Click += (_, _) => Tutor.Study.Begin();
        listen = Round(Parts.Icon("\uE720", 16), Tr("直接提问"));
        listen.Click += (_, _) => Tutor.Study.Listen();
        send = Round(sign, Tr("发送消息"));
        send.Style = Parts.Style("AccentButtonStyle");
        send.Click += (_, _) => { if (Tutor.Stops) Tutor.Stop(); else Tutor.Send(); };

        var row = Parts.Columns(8, GridLength.Auto, Parts.Rest, GridLength.Auto, GridLength.Auto);
        row.Children.Add(attach);
        row.Children.Add(new ModelButton().At(1));
        row.Children.Add(begin.At(2));
        row.Children.Add(listen.At(2));
        row.Children.Add(send.At(3));
        strip.Content = files;
        for (var i = 0; i < 3; i++) inside.RowDefinitions.Add(new() { Height = GridLength.Auto });
        inside.Children.Add(entry);
        inside.Children.Add(strip.At(0, 1));
        inside.Children.Add(row.At(0, 2));
        drop = new() { Orientation = Orientation.Horizontal, Spacing = 8, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center, IsHitTestVisible = false, Visibility = Visibility.Collapsed };
        drop.Children.Add(Parts.Icon("\uE710", 16, Palette.Brand));
        drop.Children.Add(Parts.Line(Tr("松开以添加附件"), 16, Palette.Brand, strong: true));
        desk = new() { Content = inside, HorizontalContentAlignment = HorizontalAlignment.Stretch, VerticalContentAlignment = VerticalAlignment.Stretch, IsTabStop = false };
        layers = new() { Children = { desk, drop } };
        box = new() { Child = layers, CornerRadius = new(Radius), BorderThickness = new(1), BorderBrush = Palette.Edge, Background = Palette.Glass };
        entry.GotFocus += (_, _) => box.BorderBrush = Palette.Brand;
        entry.LostFocus += (_, _) => box.BorderBrush = Palette.Edge;
        foreach (var height in new[] { GridLength.Auto, GridLength.Auto, new(Below) }) stack.RowDefinitions.Add(new() { Height = height });
        stack.Children.Add(box.At(0, 1));
        stack.Children.Add(new MeterRow { VerticalAlignment = VerticalAlignment.Bottom }.At(0, 2));
        Content = stack;
        Show();
        Loaded += (_, _) =>
        {
            Tutor.Changed += Show;
            Tutor.Study.Changed += Show;
            Tutor.Models.Changed += Warn;
            Show();
            Warn();
            FocusLater();
        };
        Unloaded += (_, _) =>
        {
            Tutor.Changed -= Show;
            Tutor.Study.Changed -= Show;
            Tutor.Models.Changed -= Warn;
        };
    }
    private static Button Round(UIElement content, string name) => new Button { Width = 34, Height = 34, CornerRadius = new(17), Padding = new(0), Content = content }.Named(name);

    /// Moves around the entry while it is set.
    public EdgeLight? Light
    {
        set
        {
            if (stack.Children[0] is EdgeLight old && old != value) stack.Children.RemoveAt(0);
            if (value is not null && value != stack.Children[0]) stack.Children.Insert(0, value.At(0, 1));
        }
    }
    public bool Dropping
    {
        set
        {
            inside.Opacity = value ? 0.15 : 1;
            drop.Visibility = value ? Visibility.Visible : Visibility.Collapsed;
        }
    }
    public bool HasFocus => entry.FocusState != FocusState.Unfocused;
    public void FocusLater() => DispatcherQueue.TryEnqueue(() => { if (!Dialogs.Open) entry.Focus(FocusState.Programmatic); });

    private string Typed => entry.Text.Replace("\r\n", "\n").Replace('\r', '\n');
    /// Text that the input method has not confirmed is not part of the question yet.
    private void Take()
    {
        if (!composing) Draft.Text = Typed;
    }
    /// Thinking makes the answers of a live session slow.
    private void Warn()
    {
        if (Tutor.Models.ShowsSlow == slow is not null) return;
        if (slow is null) stack.Children.Add(slow = new());
        else
        {
            stack.Children.Remove(slow);
            slow = null;
        }
    }
    private void Listen()
    {
        var on = Tutor.Study.Listening;
        if (on == listening is not null) return;
        if (on)
        {
            var typing = HasFocus;
            desk.IsEnabled = false;
            desk.Opacity = 0;
            layers.Children.Add(listening = new() { Tag = typing });
            return;
        }
        var again = listening!.Tag is true;
        layers.Children.Remove(listening);
        listening = null;
        desk.IsEnabled = true;
        desk.Opacity = 1;
        if (again) FocusLater();
    }
    private void Show()
    {
        Listen();
        var live = Tutor.Study.Live;
        begin.Visibility = live ? Visibility.Collapsed : Visibility.Visible;
        listen.Visibility = live ? Visibility.Visible : Visibility.Collapsed;
        listen.IsEnabled = Tutor.Study.Microphone.IsOn;
        if (!composing && Typed != Draft.Text)
        {
            entry.Text = Draft.Text;
            entry.Select(entry.Text.Length, 0);
        }
        attach.IsEnabled = Draft.AcceptsFiles;
        var stops = Tutor.Stops;
        // A full square, or an arrow.
        (sign.Glyph, sign.FontSize) = stops ? ("\uE73B", 12) : ("\uE74A", 15);
        send.IsEnabled = stops || Tutor.CanSend;
        send.Named(Tr(stops ? "停止回答" : "发送消息"));

        var present = Draft.Files.ToList();
        foreach (var id in chips.Keys.Except(present.Select(f => f.Id)).ToList())
        {
            files.Children.Remove(chips[id]);
            chips.Remove(id);
        }
        files.Children.Remove(reading);
        foreach (var file in present)
        {
            if (chips.ContainsKey(file.Id)) continue;
            files.Children.Add(chips[file.Id] = Chip(file));
        }
        if (Draft.Importing) files.Children.Add(reading);
        reading.IsActive = Draft.Importing;
        strip.Visibility = files.Children.Count > 0 ? Visibility.Visible : Visibility.Collapsed;
    }
    private static Grid Chip(FileData file)
    {
        var remove = new Button
        {
            Width = 20, Height = 20, CornerRadius = new(10), Padding = new(0), BorderBrush = Palette.Edge, Background = Palette.Glass, Content = Parts.Icon("\uE711", 9),
            HorizontalAlignment = HorizontalAlignment.Right, VerticalAlignment = VerticalAlignment.Top, Margin = new(0, -6, -6, 0),
        }.Named(Tr("移除{name}", ("name", file.Name)));
        remove.Click += (_, _) => Draft.Remove(file.Id);
        return new() { Children = { new FileChip(file, () => _ = Dialogs.Show(file)), remove } };
    }
    private static async void Add(Func<Task<List<DraftSource>>> read)
    {
        try { await Draft.Add(await read()); }
        catch (Exception) { App.Library.Say("无法读取文件"); }
    }
    private static void Pick(params string[] kinds)
    {
        if (Draft.HasRoom) Add(() => Pictures.Pick(kinds));
    }
#if TOUR
    internal TextBox Field => entry;
    internal Button Attach => attach;
    internal Button SendButton => send;
#endif
}
