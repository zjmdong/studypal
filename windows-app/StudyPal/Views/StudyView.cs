using System.Runtime.InteropServices.WindowsRuntime;
using Microsoft.UI.Input;
using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Documents;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;
using Microsoft.UI.Xaml.Shapes;
using Windows.Graphics.Imaging;
using Windows.System;
using Windows.UI;
using static StudyPal.Language;
using DispatcherQueueTimer = Microsoft.UI.Dispatching.DispatcherQueueTimer;

namespace StudyPal;

/// What the camera sees, and the switches of the session.
sealed partial class StudyPanel : UserControl
{
    private static Study Study => App.Tutor.Study;
    private readonly Grid page = new();
    private readonly Border frame;
    private readonly TextBlock mode = Parts.Line("", 13, Palette.Secondary), time = Parts.Line("", 13, Palette.Secondary), microphone = Parts.Text("", 13, Palette.Secondary);
    private readonly FontIcon sign = Parts.Icon("\uE720", 14, Palette.Secondary);
    private readonly LevelBar level = new();
    private readonly HyperlinkButton allow = new() { Padding = new(4, 0, 4, 1), VerticalAlignment = VerticalAlignment.Center };
    private readonly Grid sound = Parts.Columns(8, GridLength.Auto, GridLength.Auto, GridLength.Auto, Parts.Rest);
    private readonly Viewfinder finder = new();
    private readonly SwitchButton camera = new("\uE714"), voice = new("\uE720"), point = new(Drawn.Finger), speaker = new("\uE767");
    private readonly DispatcherQueueTimer clock;
    private bool small;

    public StudyPanel()
    {
        var head = Parts.Columns(8, GridLength.Auto, Parts.Rest, GridLength.Auto, GridLength.Auto);
        head.Children.Add(Parts.Icon("\uE722", 16, Palette.Secondary));
        head.Children.Add(Parts.Line(Tr("纸面画面"), 14, strong: true).At(1));
        head.Children.Add(mode.At(2));
        time.Margin = new(8, 0, 0, 0);
        head.Children.Add(time.At(3));

        microphone.VerticalAlignment = VerticalAlignment.Center;
        microphone.TextTrimming = TextTrimming.CharacterEllipsis;
        sound.Children.Add(sign);
        sound.Children.Add(microphone.At(1));
        sound.Children.Add(allow.At(2));
        sound.Children.Add(level.At(2));
        allow.Content = Tr("打开 Windows 设置");
        allow.Click += (_, _) => _ = Launcher.LaunchUriAsync(Privacy.Page(Device.Microphone));

        var row = Parts.Columns(8, GridLength.Auto, GridLength.Auto, GridLength.Auto, GridLength.Auto, Parts.Rest, GridLength.Auto);
        camera.Click += (_, _) => Study.Set(Device.Camera, !Study.Camera.IsOn);
        voice.Click += (_, _) => Study.Set(Device.Microphone, !Study.Microphone.IsOn);
        point.Click += (_, _) => Study.TogglePointing();
        speaker.Click += (_, _) => Study.ToggleReadAloud();
        foreach (var (button, i) in new[] { camera, voice, point, speaker }.Select((button, i) => (button, i))) row.Children.Add(button.At(i));
        var end = new Button
        {
            Height = 38, CornerRadius = new(19), Padding = new(12, 0, 13, 1),
            Content = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 7, Children = { new Drawn(Drawn.HangUp, 18, Palette.Wrong), Parts.Line(Tr("结束学习"), 14, Palette.Wrong) } },
        }.Named(Tr("结束学习"));
        end.Click += (_, _) => Study.End();
        row.Children.Add(end.At(5));

        foreach (var height in new[] { GridLength.Auto, Parts.Rest, GridLength.Auto, GridLength.Auto }) page.RowDefinitions.Add(new() { Height = height });
        page.Children.Add(head);
        page.Children.Add(finder.At(0, 1));
        page.Children.Add(sound.At(0, 2));
        page.Children.Add(row.At(0, 3));
        Content = frame = new Border { Child = page, Background = Palette.Panel, BorderBrush = Palette.Divider, BorderThickness = new(1), CornerRadius = new(12) };
        AutomationProperties.SetName(this, Tr("实时画面"));
        clock = DispatcherQueue.CreateTimer();
        clock.Interval = TimeSpan.FromSeconds(1);
        clock.Tick += (_, _) => time.Text = Study.Elapsed;
        Shape();
        Show();
        this.Lives(() =>
        {
            Study.Changed += Show;
            Show();
            clock.Start();
        }, () =>
        {
            Study.Changed -= Show;
            clock.Stop();
        });
    }
    /// Above the conversation, in a narrow window.
    public bool Small
    {
        set
        {
            if (small == value) return;
            small = value;
            Shape();
            Show();
        }
    }
    private void Shape()
    {
        page.RowSpacing = small ? 6 : 12;
        frame.Padding = new(small ? 10 : 16);
        finder.Small = small;
    }
    private void Show()
    {
        time.Text = Study.Elapsed;
        mode.Text = Study.Mode;
        var mic = Study.Microphone;
        // In a small window the switch itself says enough while it works.
        sound.Visibility = small && mic.State != SlotState.Failed ? Visibility.Collapsed : Visibility.Visible;
        sign.Glyph = mic.IsOn ? "\uE720" : "\uE7BA";
        sign.Visibility = mic.IsOn || mic.State == SlotState.Failed ? Visibility.Visible : Visibility.Collapsed;
        var words = mic.State switch
        {
            SlotState.On => Tr("麦克风已开启 · {name}", ("name", mic.Text)),
            SlotState.Failed => mic.Text.Length > 0 ? UiError(mic.Text) : Tr("麦克风不可用"),
            SlotState.Opening => Tr("正在打开麦克风"),
            _ => Tr("麦克风已关闭"),
        };
        if (microphone.Text != words)
        {
            microphone.Text = words;
            ToolTipService.SetToolTip(microphone, words);
        }
        microphone.MaxLines = mic.State == SlotState.Failed ? 4 : 1;
        // The reason may take some lines. The name of a device is cut off in one, and leaves room for the level.
        var failed = mic.State == SlotState.Failed;
        microphone.TextWrapping = failed ? TextWrapping.Wrap : TextWrapping.NoWrap;
        sound.ColumnDefinitions[1].Width = failed ? Parts.Rest : GridLength.Auto;
        sound.ColumnDefinitions[3].Width = failed ? GridLength.Auto : Parts.Rest;
        Measure();
        level.Visibility = mic.IsOn ? Visibility.Visible : Visibility.Collapsed;
        allow.Visibility = mic.Denied ? Visibility.Visible : Visibility.Collapsed;
        Switch(camera, Study.Camera, "摄像头", "开启摄像头", "关闭摄像头", "正在切换摄像头");
        Switch(voice, mic, "麦克风", "开启麦克风", "关闭麦克风", "正在切换麦克风");
        point.Show(Study.Points, Tr("指尖停留唤醒"), Tr(Study.Points ? "关闭指尖停留唤醒" : "开启指尖停留唤醒（1.5 秒）"));
        speaker.Show(Study.ReadAloud, Tr("朗读回复"), Tr(Study.ReadAloud ? "关闭回复朗读" : "开启回复朗读"));
    }
    private void Measure() => microphone.MaxWidth = Study.Microphone.State == SlotState.Failed ? double.PositiveInfinity : Math.Max(60, ActualWidth - 140);
    protected override Windows.Foundation.Size ArrangeOverride(Windows.Foundation.Size size)
    {
        var done = base.ArrangeOverride(size);
        Measure();
        return done;
    }
    private static void Switch(SwitchButton button, Slot slot, string name, string open, string close, string busy)
    {
        button.Show(slot.IsOn || slot.IsWaiting, Tr(name), Tr(slot.IsWaiting ? busy : slot.IsOn ? close : open));
        button.IsEnabled = !slot.IsWaiting;
    }
#if TOUR
    internal Viewfinder Finder => finder;
#endif
}

/// Outlines of the released app that the icons of Windows lack, or have only with something else beside them.
sealed partial class Drawn : UserControl
{
    public const string
        Finger = "M9 13V4.5a1.5 1.5 0 0 1 3 0V11l1-1 2 .6 1.2-.5 3.2 1.5c.9 .4 1.4 1.4 1.2 2.4l-1 6a2 2 0 0 1-2 1.5h-5a4 4 0 0 1-3.2-1.6l-5-6a1.5 1.5 0 0 1 2.2-2Z",
        HangUp = "M3 12q9-8 18 0l-2 4-4-1v-3q-3-1-6 0v3l-4 1Z",
        Bookmark = "M6 3h12v18l-6-4.5L6 21Z";
    /// A glyph of the system, or one of these.
    public static FrameworkElement Any(string look, double size, Brush ink) => look.Length == 1 ? Parts.Icon(look, size, ink) : new Drawn(look, size + 1, ink);
    private readonly Microsoft.UI.Xaml.Shapes.Path path;
    public Drawn(string outline, double size, Brush ink)
    {
        path = new()
        {
            Data = (Geometry)Microsoft.UI.Xaml.Markup.XamlBindingHelper.ConvertValue(typeof(Geometry), outline), Stroke = ink, StrokeThickness = 1.7,
            StrokeLineJoin = PenLineJoin.Round, StrokeStartLineCap = PenLineCap.Round, StrokeEndLineCap = PenLineCap.Round,
        };
        VerticalAlignment = VerticalAlignment.Center;
        Content = new Viewbox { Width = size, Height = size, Child = new Canvas { Width = 24, Height = 24, Children = { path } } };
    }
    public Brush Ink { set => path.Stroke = value; }
}

/// A round button that is blue while something is on, and crossed out while it is off.
sealed partial class SwitchButton : UserControl
{
    private readonly ToggleButton button;
    private readonly IconElement? icon;
    private readonly Drawn? drawn;
    private readonly Line slash = new() { X1 = 3, Y1 = 3, X2 = 21, Y2 = 21, StrokeThickness = 1.6, Stroke = Palette.Secondary, StrokeStartLineCap = PenLineCap.Round, StrokeEndLineCap = PenLineCap.Round };
    public event RoutedEventHandler? Click;

    /// A glyph of the system, or the outline of a drawing.
    public SwitchButton(string look)
    {
        if (look.Length == 1) icon = Parts.Icon(look, 17); else drawn = new(look, 20, Palette.Brand);
        button = new()
        {
            Width = 38, Height = 38, CornerRadius = new(19), Padding = new(0), Content = new Grid { Width = 24, Height = 24, Children = { icon as UIElement ?? drawn, slash } },
        };
        // The filled blue of the system is for one thing in a window, not for four.
        foreach (var state in new[] { "", "PointerOver", "Pressed", "Disabled" })
        {
            button.Resources["ToggleButtonBackgroundChecked" + state] = Palette.Halo;
            button.Resources["ToggleButtonBorderBrushChecked" + state] = Palette.Halo;
        }
        button.Click += (sender, e) => Click?.Invoke(sender, e);
        Content = button;
    }
    public void Show(bool on, string name, string help)
    {
        button.IsChecked = on;
        var ink = on ? Palette.Brand : Palette.Secondary;
        if (icon is not null) icon.Foreground = ink;
        if (drawn is not null) drawn.Ink = ink;
        slash.Visibility = on ? Visibility.Collapsed : Visibility.Visible;
        button.Named(name, tip: false);
        AutomationProperties.SetHelpText(button, help);
        ToolTipService.SetToolTip(button, help);
    }
}

/// How loud the microphone is.
sealed partial class LevelBar : UserControl
{
    private const double Full = 60;
    private readonly Rectangle bar = new() { Height = 5, Width = 0, RadiusX = 2.5, RadiusY = 2.5, HorizontalAlignment = HorizontalAlignment.Left, Fill = new SolidColorBrush(Color.FromArgb(255, 0x34, 0xB8, 0x5C)) };
    public LevelBar()
    {
        VerticalAlignment = VerticalAlignment.Center;
        Content = new Grid { Width = Full, Height = 5, Children = { new Rectangle { RadiusX = 2.5, RadiusY = 2.5, Fill = Palette.Divider }, bar } };
        this.Named(Tr("麦克风输入电平"), tip: false);
        void Show() => bar.Width = Full * App.Tutor.Study.Level;
        this.Lives(() => App.Tutor.Study.Heard += Show, () => App.Tutor.Study.Heard -= Show);
    }
}

/// The newest picture of the camera, the printed exercise, or why there is neither.
sealed partial class Viewfinder : UserControl
{
    private static Study Study => App.Tutor.Study;
    private readonly Image screen = new() { Stretch = Stretch.Uniform, Visibility = Visibility.Collapsed };
    private readonly Grid room = new() { Background = new SolidColorBrush(Color.FromArgb(255, 23, 25, 29)), CornerRadius = new(8), RequestedTheme = ElementTheme.Dark };
    /// Side by side where there is little height.
    private readonly StackPanel choices;
    private readonly StackPanel empty = new() { VerticalAlignment = VerticalAlignment.Center, HorizontalAlignment = HorizontalAlignment.Center };
    private readonly Border lens;
    private readonly TextBlock title, detail;
    private readonly HyperlinkButton allow;
    private readonly Button sheet;
    private PaperExample? paper;
    private static readonly SolidColorBrush White = new(Microsoft.UI.Colors.White), Soft = new(Color.FromArgb(200, 255, 255, 255));

    private WriteableBitmap? picture;
    private byte[]? next;
    private bool busy;
    /// Pictures of a camera that was switched off are dropped.
    private int generation;

    public Viewfinder()
    {
        lens = new() { Width = 52, Height = 52, CornerRadius = new(26), Background = new SolidColorBrush(Color.FromArgb(26, 255, 255, 255)), HorizontalAlignment = HorizontalAlignment.Center, Child = Parts.Icon("\uE722", 22, White) };
        title = Parts.Text("", 18, White, strong: true);
        detail = Parts.Text("", 14, Soft);
        (title.TextAlignment, detail.TextAlignment, detail.MaxWidth) = (TextAlignment.Center, TextAlignment.Center, 360);
        AutomationProperties.SetLiveSetting(title, Microsoft.UI.Xaml.Automation.Peers.AutomationLiveSetting.Polite);
        allow = new() { Content = Tr("打开 Windows 设置"), HorizontalAlignment = HorizontalAlignment.Center };
        allow.Click += (_, _) => _ = Launcher.LaunchUriAsync(Privacy.Page(Device.Camera));
        sheet = new() { Content = Tr("查看示例题面"), HorizontalAlignment = HorizontalAlignment.Center, CornerRadius = new(16), Padding = new(16, 5, 16, 6) };
        sheet.Click += (_, _) => Study.ShowExample();
        choices = new() { HorizontalAlignment = HorizontalAlignment.Center, Children = { allow, sheet } };
        foreach (var part in new UIElement[] { lens, title, detail, choices }) empty.Children.Add(part);
        room.Children.Add(empty);
        room.Children.Add(screen.Named(Tr("实时纸面和指尖定位"), tip: false));
        Content = room;
        SizeChanged += (_, _) => Measure();
        this.Lives(() =>
        {
            Study.Changed += Show;
            Study.Pictured += Take;
            Study.Watch(this);
            XamlRoot.Changed += Rescaled;
            Measure();
            Show();
        }, () =>
        {
            Study.Changed -= Show;
            Study.Pictured -= Take;
            Study.Unwatch(this);
            if (XamlRoot is { } root) root.Changed -= Rescaled;
            Take(null);
        });
    }
    public bool Small
    {
        set
        {
            lens.Visibility = value ? Visibility.Collapsed : Visibility.Visible;
            choices.Orientation = value ? Orientation.Horizontal : Orientation.Vertical;
            choices.Spacing = empty.Spacing = value ? 4 : 10;
            empty.Padding = new(value ? 6 : 20);
            (title.FontSize, detail.FontSize) = value ? (15, 12) : (18, 14);
        }
    }
    private void Rescaled(XamlRoot root, XamlRootChangedEventArgs e)
    {
        if (IsLoaded) Measure(); else root.Changed -= Rescaled;
    }
    /// In steps of 64 pixels, so that dragging the divider does not ask for a new size all the time.
    private void Measure()
    {
        if (XamlRoot is null || ActualWidth <= 0) return;
        Study.Side = (int)Math.Ceiling(Math.Max(ActualWidth, ActualHeight) * XamlRoot.RasterizationScale / 64) * 64;
    }

    private void Show()
    {
        var slot = Study.Camera;
        var visible = slot.IsOn && picture is not null;
        screen.Visibility = visible ? Visibility.Visible : Visibility.Collapsed;
        if (Study.Example && paper is null) room.Children.Insert(0, paper = new());
        else if (!Study.Example && paper is not null)
        {
            room.Children.Remove(paper);
            paper = null;
        }
        empty.Visibility = visible || Study.Example ? Visibility.Collapsed : Visibility.Visible;
        var words = Tr(slot.State switch { SlotState.Failed => "摄像头暂不可用", SlotState.Off => "摄像头已关闭", _ => "正在准备纸面画面…" });
        detail.Text = slot.State switch { SlotState.Failed => UiError(slot.Text), SlotState.Off => Tr("可以开启摄像头，或使用示例题面。"), _ => "" };
        detail.Visibility = detail.Text.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
        allow.Visibility = slot.Denied ? Visibility.Visible : Visibility.Collapsed;
        // While the camera opens there is nothing to choose.
        sheet.Visibility = slot.State is SlotState.Failed or SlotState.Off ? Visibility.Visible : Visibility.Collapsed;
        if (title.Text == words) return;
        title.Text = words;
        if (slot.State == SlotState.Failed) title.Announce();
    }

    /// Pictures that arrive while one is decoded replace each other.
    private void Take(byte[]? data)
    {
        next = data;
        if (data is null)
        {
            generation++;
            (picture, screen.Source) = (null, null);
            Show();
        }
        else if (!busy) Decode();
    }
    private async void Decode()
    {
        busy = true;
        while (next is { } data)
        {
            next = null;
            var mine = generation;
            using var pixels = await Task.Run(() => Read(data));
            // A damaged picture is skipped; the next one follows at once.
            if (mine != generation || pixels is null) continue;
            var first = picture is null;
            // The same surface is painted again: a new one each time would flicker.
            if (first || picture!.PixelWidth != pixels.PixelWidth || picture.PixelHeight != pixels.PixelHeight) picture = new(pixels.PixelWidth, pixels.PixelHeight);
            pixels.CopyToBuffer(picture.PixelBuffer);
            picture.Invalidate();
            if (screen.Source != picture) screen.Source = picture;
            if (first) Show();
        }
        busy = false;
    }
    private static async Task<SoftwareBitmap?> Read(byte[] data)
    {
        try
        {
            using var stream = new MemoryStream(data);
            var decoder = await BitmapDecoder.CreateAsync(BitmapDecoder.JpegDecoderId, stream.AsRandomAccessStream());
            return await decoder.GetSoftwareBitmapAsync(BitmapPixelFormat.Bgra8, BitmapAlphaMode.Premultiplied);
        }
        catch (Exception) { return null; }
    }
#if TOUR
    internal (int Width, int Height) Shown => (picture?.PixelWidth ?? 0, picture?.PixelHeight ?? 0);
#endif
}

/// A printed exercise to try the session without a camera.
sealed partial class PaperExample : UserControl
{
    private static SolidColorBrush Rgb(byte red, byte green, byte blue) => new(Color.FromArgb(255, red, green, blue));
    private readonly StackPanel paper;
    private readonly TextBlock[] formulas;
    private readonly Border mark;

    public PaperExample()
    {
        var (ink, gray, line) = (Rgb(37, 41, 47), Rgb(128, 128, 128), Rgb(215, 217, 220));
        TextBlock Formula(string before, string after) => new()
        {
            FontFamily = new("Cambria, Times New Roman"), Foreground = ink,
            Inlines = { new Run { Text = before }, new Run { Text = "x", FontStyle = Windows.UI.Text.FontStyle.Italic }, new Run { Text = after } },
        };
        formulas = [Formula("3(", " + 2) = 15"), Formula("3", " + 6 = 15")];
        var head = Parts.Columns(8, Parts.Rest, GridLength.Auto);
        head.Children.Add(new TextBlock { Text = Tr("数学练习"), Foreground = ink, FontWeight = FontWeights.SemiBold });
        head.Children.Add(new TextBlock { Text = Tr("代数"), Foreground = gray, FontSize = 12, VerticalAlignment = VerticalAlignment.Center }.At(1));
        mark = new() { Child = formulas[1], Background = Rgb(255, 240, 230), BorderBrush = Rgb(161, 64, 10), BorderThickness = new(3, 0, 0, 0) };
        paper = new()
        {
            Background = White, VerticalAlignment = VerticalAlignment.Center, HorizontalAlignment = HorizontalAlignment.Center,
            RenderTransformOrigin = new(0.5, 0.5), RenderTransform = new RotateTransform { Angle = -3 }, Translation = new(0, 0, 24), Shadow = new ThemeShadow(),
            Children =
            {
                head, new Border { Height = 1, Background = line, Margin = new(0, 8, 0, 8) }, new TextBlock { Text = Tr("解方程"), Foreground = gray, FontSize = 12, Margin = new(0, 0, 0, 6) },
                formulas[0], mark, new Border { Height = 1, Background = line, Margin = new(0, 24, 0, 0) },
            },
        };
        var label = new Border
        {
            Background = new SolidColorBrush(Color.FromArgb(191, 0, 0, 0)), CornerRadius = new(11), Padding = new(10, 3, 10, 4), Margin = new(12), HorizontalAlignment = HorizontalAlignment.Left, VerticalAlignment = VerticalAlignment.Top,
            Child = new TextBlock { Text = Tr("示例题面"), Foreground = White, FontSize = 12 },
        };
        Content = new Grid { Background = Rgb(216, 219, 221), Children = { paper, label } };
        this.Named(Tr("示例题面") + ": 3(x + 2) = 15, 3x + 6 = 15", tip: false);
        SizeChanged += (_, e) => Fit(e.NewSize.Width, e.NewSize.Height);
    }
    private static SolidColorBrush White => new(Microsoft.UI.Colors.White);
    private void Fit(double width, double height)
    {
        // Also inside a low and wide place.
        width = Math.Min(width, height * 1.7);
        var size = Math.Clamp(width * 0.055, 12, 37);
        paper.Width = width * 0.78;
        paper.Padding = new(width * 0.05, width * 0.04, width * 0.05, width * 0.04);
        foreach (var formula in formulas) formula.FontSize = size;
        formulas[0].Margin = new(0, size * 0.22, 0, size * 0.22);
        mark.Padding = new(6, size * 0.22, 0, size * 0.22);
    }
}

/// The page and the conversation side by side, or one above the other in a narrow window.
sealed partial class StudyDivider : UserControl
{
    public const double Gap = 16, Usual = 0.56;
    private readonly Rectangle grip = new() { Width = 4, Height = 44, RadiusX = 2, RadiusY = 2, Fill = Palette.Edge };
    private double share, start, from;
    private bool dragging;
    /// What part of the width the page gets.
    public event Action? Moved;

    public StudyDivider()
    {
        share = Math.Clamp(App.Store["cameraShare"].Number() ?? Usual, 0.1, 0.9);
        ProtectedCursor = InputSystemCursor.Create(InputSystemCursorShape.SizeWestEast);
        IsTabStop = true;
        UseSystemFocusVisuals = true;
        Content = new Grid { Background = new SolidColorBrush(Microsoft.UI.Colors.Transparent), Children = { grip } };
        PointerEntered += (_, _) => grip.Fill = Palette.Brand;
        PointerExited += (_, _) => { if (!dragging) grip.Fill = Palette.Edge; };
        PointerPressed += (_, e) =>
        {
            var at = e.GetCurrentPoint((UIElement)Parent);
            if (!at.Properties.IsLeftButtonPressed || !CapturePointer(e.Pointer)) return;
            e.Handled = dragging = true;
            Focus(FocusState.Pointer);
            Press(at.Position.X);
        };
        PointerMoved += (_, e) => { if (dragging) Drag(e.GetCurrentPoint((UIElement)Parent).Position.X); };
        PointerReleased += (_, e) => ReleasePointerCapture(e.Pointer);
        PointerCaptureLost += (_, _) =>
        {
            dragging = false;
            grip.Fill = Palette.Edge;
            Keep();
        };
        DoubleTapped += (_, _) =>
        {
            Set(Usual);
            Keep();
        };
        KeyDown += (_, e) =>
        {
            var step = e.Key switch { VirtualKey.Left => -0.02, VirtualKey.Right => 0.02, _ => 0 };
            if (step == 0) return;
            e.Handled = true;
            Set(Share + step);
            Keep();
        };
        Describe();
    }
    /// The room for both, without the gap.
    public double Room { get; set; } = 1000;
    private double Least => Math.Min(300 / Room, 0.45);
    public double Share => Math.Clamp(share, Least, 1 - Least);
    private void Press(double x) => (start, from) = (x, Share);
    private void Drag(double x) => Set(from + (x - start) / Room);
    private void Set(double value)
    {
        share = Math.Clamp(value, Least, 1 - Least);
        Moved?.Invoke();
    }
    private void Keep()
    {
        App.Store["cameraShare"] = share;
        Describe();
    }
    private void Describe() => this.Named($"{Tr("调整画面与对话宽度")} {Math.Round(Share * 100)}%", tip: false);
#if TOUR
    internal void TourDrag(double by)
    {
        Press(0);
        Drag(by);
        Keep();
    }
#endif
}

/// Covers the question field while StudyPal listens.
sealed partial class ListenLayer : UserControl
{
    private const double Wide = 196, High = 36;
    private readonly Rectangle[] bars = new Rectangle[Study.Bars];

    public ListenLayer()
    {
        var wave = new Canvas { Width = Wide, Height = High };
        for (var i = 0; i < bars.Length; i++)
        {
            // Ice-blue in the middle.
            var ice = 1 - Math.Abs(2.0 * i / (bars.Length - 1) - 1);
            bars[i] = new() { Width = 3, RadiusX = 1.5, RadiusY = 1.5, Fill = new SolidColorBrush(Color.FromArgb(255, (byte)(57 + 59 * ice), (byte)(139 + 77 * ice), 255)) };
            Canvas.SetLeft(bars[i], 4 + i * (Wide - 8) / (bars.Length - 1) - 1.5);
            wave.Children.Add(bars[i]);
        }
        var stop = new Button { Width = 34, Height = 34, CornerRadius = new(17), Padding = new(0), Content = Parts.Icon("\uE711", 13) }.Named(Tr("停止聆听并识别"));
        stop.Click += (_, _) => App.Tutor.Study.FinishListening();
        Content = new StackPanel
        {
            Orientation = Orientation.Horizontal, Spacing = 18, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center, Children = { wave.Named(Tr("聆听中"), tip: false), stop },
        };
        Show();
        this.Lives(() => App.Tutor.Study.Heard += Show, () => App.Tutor.Study.Heard -= Show);
    }
    private void Show()
    {
        var history = App.Tutor.Study.History;
        for (var i = 0; i < bars.Length; i++)
        {
            var reach = 1.8 + history[i] * (5 + 10 * Math.Sin(Math.PI * (i + 0.5) / bars.Length));
            bars[i].Height = 2 * reach;
            Canvas.SetTop(bars[i], High / 2 - reach);
        }
    }
}

/// Thinking slows a live session down. Shown once, above the question field.
sealed partial class SlowNote : UserControl
{
    public SlowNote()
    {
        var models = App.Tutor.Models;
        var never = new CheckBox { Content = Tr("不再提示"), MinWidth = 0, VerticalAlignment = VerticalAlignment.Center };
        var keep = new Button { Style = Parts.Style("QuietButton"), Content = Tr("继续使用"), Padding = new(12, 6, 12, 7) };
        keep.Click += (_, _) => models.AnswerSlow(never.IsChecked == true);
        var off = new Button { Content = Tr("关闭思考") };
        off.Click += (_, _) =>
        {
            models.AnswerSlow(never.IsChecked == true);
            _ = models.Save(effort: "none");
        };
        var row = Parts.Columns(8, Parts.Rest, GridLength.Auto, GridLength.Auto);
        row.Children.Add(never);
        row.Children.Add(keep.At(1));
        row.Children.Add(off.At(2));
        var words = Parts.Columns(10, GridLength.Auto, Parts.Rest);
        words.Children.Add(Parts.Icon("\uE916", 16, Palette.Brand));
        words.Children.Add(Parts.Text(Tr("开启思考后，实时学习的回答会明显变慢。")).At(1));
        Content = new Border
        {
            Background = Palette.Glass, BorderBrush = Palette.Edge, BorderThickness = new(1), CornerRadius = new(12), Padding = new(16, 12, 14, 10), Margin = new(0, 0, 0, 8),
            Child = new StackPanel { Spacing = 6, Children = { words, row } },
        };
    }
}
