using System.Text.Json.Nodes;
using Microsoft.UI.System;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Animation;
using Windows.Graphics;
using Windows.System;
using static StudyPal.Language;
using DispatcherQueueTimer = Microsoft.UI.Dispatching.DispatcherQueueTimer;

namespace StudyPal;

public sealed partial class MainWindow : Window
{
    private static Library Library => App.Library;
    private readonly ThemeSettings contrast;
    private readonly DispatcherQueueTimer toastTimer;
    private (Chat? Chat, Board Board) shown;
    private bool closing;

    public MainWindow()
    {
        InitializeComponent();
        ExtendsContentIntoTitleBar = true;
        SetTitleBar(Bar);
        // As tall as the bar, which holds a button.
        AppWindow.TitleBar.PreferredHeightOption = TitleBarHeightOption.Tall;
        AppWindow.SetIcon(System.IO.Path.Combine(AppContext.BaseDirectory, "Assets", "studypal.ico"));
        // Chinese characters keep their Chinese shapes in the English interface too.
        Root.Language = "zh-CN";

        toastTimer = DispatcherQueue.CreateTimer();
        toastTimer.IsRepeating = false;
        toastTimer.Tick += (_, _) => Library.Hush();
        contrast = ThemeSettings.CreateForWindowId(AppWindow.Id);
        contrast.Changed += (_, _) => ApplyTheme();
        Root.ActualThemeChanged += (_, _) => ApplyColours();
        ApplyTheme();
        AddShortcuts();
        Translate();
        Place();
        Attention.Watch(this);
        Rest();
        Root.SizeChanged += (_, e) => Resized(e.NewSize.Width);
        Root.KeyDown += (_, e) =>
        {
            if (e.Key != VirtualKey.Escape || !floats || !above) return;
            e.Handled = true;
            PaneOpen = false;
        };
        Activated += (_, e) => Heading.Opacity = e.WindowActivationState == WindowActivationState.Deactivated ? 0.6 : 1;

        Library.Changed += Show;
        Library.Toasted += ShowToast;
        App.Tutor.Changed += ShowStatus;
        App.Tutor.Study.Changed += Show;
        VisibilityChanged += (_, e) => App.Tutor.Study.Hidden = !e.Visible;
        App.Developer.Changed += () => Tools.Visibility = App.Developer.Enabled ? Visibility.Visible : Visibility.Collapsed;
        App.Settings.Changed += key =>
        {
            if (key == "theme") ApplyTheme();
            if (key == "language") Translate();
        };
        AppWindow.Closing += (_, e) =>
        {
            e.Cancel = true;
            Quit();
        };
        Show();
    }

    // What is shown

    /// What StudyPal is doing. Failures are written in the conversation instead.
    private void ShowStatus() => HeadingNote.Text = Library.Board == Board.Chat && !App.Tutor.Failed ? UiError(App.Tutor.Status) : "";
    private void Show()
    {
        var chat = Library.Current;
        ShowStatus();
        HeadingText.Text = Library.Board switch
        {
            Board.Memory => Tr("记忆"),
            Board.Files => Tr("文件"),
            _ when App.Tutor.Study.Live => Tr("学习对话"),
            // The name of the app above its own greeting would only repeat it.
            _ => chat.Messages.Count == 0 ? "" : Library.Title(chat.Summary),
        };
        if (shown == (chat, Library.Board)) return;
        var first = shown == default;
        shown = (chat, Library.Board);
        if (floats) PaneOpen = false;
        var page = Library.Board == Board.Chat ? (UserControl)new ChatView(chat) : Library.Board == Board.Memory ? new MemoryBoard() : new FileBoard();
        Detail.Content = page;
        if (first) return;
        Motion.Enter(page, 10);
        // Without this the focus falls to the search field, the first thing in the window.
        if (Library.Board != Board.Chat) page.Loaded += (_, _) => page.Focus(FocusState.Programmatic);
    }
    private void Translate()
    {
        Tools.Named(Tr("开发者面板"));
        NewChat.Named(Tr("新对话"));
        NamePane();
        Side.Translate();
        shown = default;
        if (Library.Loaded) Show();
    }
    private void OpenDeveloper(object sender, RoutedEventArgs e) => _ = Dialogs.Developer();
    private void StartChat(object sender, RoutedEventArgs e) => Library.NewChat();

    // The sidebar

    private const double SideWidth = 280;
    /// The desk around the page, and how far the page moves for the sidebar.
    private const double Rim = 8, Span = SideWidth - Rim;
    /// Where the title begins, after the buttons, while there is no sidebar.
    private const double AfterButtons = 104;
    /// Below this width there is no room for both. The sidebar then lies over the page, and leaves again
    /// once something has been chosen.
    private const double Both = 900;
    private bool floats, beside = true, above;
    private Storyboard? sliding;
    private EventHandler<object>? following;
    private void NamePane() => Pane.Named(Tr(PaneOpen ? "收起侧边栏" : "打开侧边栏"));
    private void TogglePane(object sender, RoutedEventArgs e) => PaneOpen = !PaneOpen;
    private void ScrimPressed(object sender, PointerRoutedEventArgs e) => PaneOpen = false;
    internal bool PaneOpen
    {
        get => floats ? above : beside;
        set
        {
            if (PaneOpen == value) return;
            if (floats) above = value; else beside = value;
            Slide();
            if (value && floats) Side.FocusSearch();
        }
    }
    private void Resized(double width)
    {
        // The buttons of the window are to the right of the title.
        Heading.MaxWidth = Math.Max(80, width - HeadingAt(floats || !beside ? 0 : Span) - 200);
        if (floats == width < Both) return;
        var wasOpen = PaneOpen;
        (floats, above) = (!floats, false);
        SideFrame.Background = floats ? Palette.Chrome : null;
        Resized(width);
        if (wasOpen != PaneOpen) Slide(); else Rest();
    }
    /// Laying out a conversation takes too long for every step of a movement. So the page has its full
    /// width while it moves, reaching past the edge of the window, and is laid out once: at the start when
    /// the sidebar goes, at the end when it comes.
    private void Slide()
    {
        var open = PaneOpen;
        // It may still be on its way.
        var page = sliding is not null ? PageShift.X : Page.Margin.Left - Rim;
        var side = SideFrame.Visibility == Visibility.Visible ? SideShift.X : -SideWidth;
        var shade = Scrim.Opacity;
        sliding?.Stop();
        sliding = null;
        CompositionTarget.Rendering -= following;
        following = null;
        if (Motion.Calm || Below.ActualWidth <= 0)
        {
            Rest();
            return;
        }
        SideFrame.Visibility = Visibility.Visible;
        var to = open && !floats ? Span : 0;
        if (App.Tutor.Study.Live && page != to)
        {
            Squeeze(page, to);
            return;
        }
        var moves = sliding = new Storyboard();
        void Move(DependencyObject part, string what, double start, double end)
        {
            var step = new DoubleAnimation { From = start, To = end, Duration = TimeSpan.FromMilliseconds(280), EasingFunction = new CubicEase { EasingMode = EasingMode.EaseInOut } };
            Storyboard.SetTarget(step, part);
            Storyboard.SetTargetProperty(step, what);
            moves.Children.Add(step);
        }
        SideShift.X = side;
        Move(SideShift, "X", side, open ? 0 : -SideWidth);
        if (page != to)
        {
            Page.Margin = new(Rim, 0, 0, Rim);
            // The left edge of the text stays where it is when the page gets another width.
            var width = Below.ActualWidth - 2 * Rim;
            var inner = TextLeft(width) - TextLeft(width - Span);
            (PageShift.X, InnerShift.X, HeadingShift.X) = (page, -inner * page / Span, HeadingAt(page));
            Move(PageShift, "X", page, to);
            Move(InnerShift, "X", -inner * page / Span, -inner * to / Span);
            Move(HeadingShift, "X", HeadingAt(page), HeadingAt(to));
        }
        if (floats || shade > 0)
        {
            (Scrim.Opacity, Scrim.Visibility) = (shade, Visibility.Visible);
            Move(Scrim, "Opacity", shade, open && floats ? 0.6 : 0);
        }
        moves.Completed += (_, _) =>
        {
            if (sliding != moves) return;
            moves.Stop();
            sliding = null;
            Rest();
        };
        moves.Begin();
    }
    /// The camera and the conversation beside it share the page. They get their new room step by step.
    private void Squeeze(double from, double to)
    {
        var began = System.Diagnostics.Stopwatch.GetTimestamp();
        CompositionTarget.Rendering += following = (_, _) =>
        {
            var t = Math.Min(1, System.Diagnostics.Stopwatch.GetElapsedTime(began).TotalMilliseconds / 280);
            var x = from + (to - from) * (t < 0.5 ? 4 * t * t * t : 1 - Math.Pow(2 - 2 * t, 3) / 2);
            Page.Margin = new(Rim + x, 0, 0, Rim);
            (SideShift.X, HeadingShift.X) = ((x / Span - 1) * SideWidth, HeadingAt(x));
            if (t < 1) return;
            CompositionTarget.Rendering -= following;
            following = null;
            Rest();
        };
    }
#if TOUR
    /// Holds the movement of the sidebar still, some milliseconds from its start.
    internal void TourHold(double at)
    {
        sliding!.Pause();
        sliding.Seek(TimeSpan.FromMilliseconds(at));
    }
    internal void TourGo() => sliding?.Resume();
    internal double TourShade => Scrim.Visibility == Visibility.Visible ? Scrim.Opacity : 0;
    internal bool TourSliding => sliding is not null || following is not null;
#endif
    private static double TextLeft(double width) => Library.Board == Board.Chat ? Math.Max(24, (width - ChatView.TextWidth) / 2) : BoardFrame.TextLeft(width);
    private static double HeadingAt(double shift) => AfterButtons + (SideWidth + 18 - AfterButtons) * shift / Span;
    private void Rest()
    {
        var open = PaneOpen;
        NamePane();
        var shift = open && !floats ? Span : 0;
        (PageShift.X, SideShift.X, InnerShift.X, HeadingShift.X) = (0, 0, 0, HeadingAt(shift));
        Page.Margin = new(Rim + shift, 0, 0, Rim);
        // Above the middle of the page, not of the window.
        ToastBox.Margin = new(shift + 24, 14, 24, 0);
        SideFrame.Visibility = open ? Visibility.Visible : Visibility.Collapsed;
        // Without its shade it is clear, or the next movement would begin in the dark.
        (Scrim.Opacity, Scrim.Visibility) = open && floats ? (0.6, Visibility.Visible) : (0, Visibility.Collapsed);
        Resized(Below.ActualWidth);
    }

    private bool toasted;
    private void ShowToast()
    {
        toastTimer.Stop();
        if (Library.Toast is not { } toast)
        {
            if (toasted) Motion.Leave(ToastBox, -14, () => { if (!toasted) ToastBox.Visibility = Visibility.Collapsed; });
            toasted = false;
            return;
        }
        ToastBox.Visibility = Visibility.Visible;
        if (!toasted) Motion.Enter(ToastBox, -14);
        toasted = true;
        ToastText.Text = UiError(toast.Text);
        ToastButton.Content = Tr(toast.Label);
        ToastButton.Visibility = toast.Action is null ? Visibility.Collapsed : Visibility.Visible;
        ToastText.Announce();
        toastTimer.Interval = TimeSpan.FromSeconds(toast.Action is null ? 2.6 : 6);
        toastTimer.Start();
    }
    private void ToastClicked(object sender, RoutedEventArgs e)
    {
        var action = Library.Toast?.Action;
        Library.Hush();
        action?.Invoke();
    }

    // Theme

    private void ApplyTheme()
    {
        Root.RequestedTheme = App.Settings.Theme switch { "dark" => ElementTheme.Dark, "light" => ElementTheme.Light, _ => ElementTheme.Default };
        AppWindow.TitleBar.PreferredTheme = App.Settings.Theme switch { "dark" => TitleBarTheme.Dark, "light" => TitleBarTheme.Light, _ => TitleBarTheme.UseDefaultAppMode };
        ApplyColours();
    }
    private void ApplyColours()
    {
        Palette.Apply(Root.ActualTheme == ElementTheme.Dark, contrast.HighContrast);
        ThemeScale.Paint(AppWindow, Palette.Chrome.Color);
    }

    // Shortcuts

    private const VirtualKeyModifiers Ctrl = VirtualKeyModifiers.Control;
    /// The keys left of and on the full stop have no names of their own.
    private const VirtualKey Comma = (VirtualKey)188, Stop = (VirtualKey)190;
    private static readonly (VirtualKey Key, VirtualKeyModifiers With, Action Run)[] Shortcuts =
    [
        (VirtualKey.N, Ctrl, () => Library.NewChat()),
        (Stop, Ctrl, () => App.Tutor.Stop()),
        (VirtualKey.Number1, Ctrl, () => Library.Board = Board.Chat),
        (VirtualKey.Number2, Ctrl, () => Library.Board = Board.Memory),
        (VirtualKey.Number3, Ctrl, () => Library.Board = Board.Files),
        (VirtualKey.F, Ctrl, () => App.Window.Search()),
        (VirtualKey.D, Ctrl | VirtualKeyModifiers.Shift, () => App.Developer.Toggle()),
        (Comma, Ctrl, () => _ = Dialogs.Settings()),
    ];
    private void AddShortcuts()
    {
        Root.KeyboardAcceleratorPlacementMode = KeyboardAcceleratorPlacementMode.Hidden;
        foreach (var command in Shortcuts)
        {
            var key = new KeyboardAccelerator { Key = command.Key, Modifiers = command.With };
            key.Invoked += (_, e) =>
            {
                e.Handled = true;
                // A dialog is about something else.
                if (!Dialogs.Open) command.Run();
            };
            Root.KeyboardAccelerators.Add(key);
        }
    }
    private void Search()
    {
        PaneOpen = true;
        Side.FocusSearch();
    }

    // Size, place and end

    /// A plain cast fails in a compiled app.
    private OverlappedPresenter Presenter => WinRT.CastExtensions.As<OverlappedPresenter>(AppWindow.Presenter);
    private double Scale => ThemeScale.For(AppWindow);
    private void Place()
    {
        var scale = Scale;
        SizeInt32 Real(double width, double height) => new((int)(width * scale), (int)(height * scale));
        var presenter = Presenter;
        var least = Least();
        // Each screen may have a scale of its own.
        Root.Loaded += (_, _) => Root.XamlRoot.Changed += (_, _) =>
        {
            if (Scale != scale) (scale, _) = (Scale, Least());
        };
        int Saved(string key) => (int)(App.Store["window"].At(key).Number() ?? 0);
        var place = new RectInt32(Saved("x"), Saved("y"), Saved("width"), Saved("height"));
        // Only where a screen still is.
        var screen = DisplayArea.GetFromRect(place, DisplayAreaFallback.None);
        if (place.Width >= least.Width && place.Height >= least.Height && screen is not null) AppWindow.MoveAndResize(place);
        else
        {
            var area = DisplayArea.GetFromWindowId(AppWindow.Id, DisplayAreaFallback.Primary).WorkArea;
            var size = Real(1180, 780);
            size = new(Math.Min(size.Width, area.Width - 40), Math.Min(size.Height, area.Height - 40));
            AppWindow.MoveAndResize(new(area.X + (area.Width - size.Width) / 2, area.Y + (area.Height - size.Height) / 2, size.Width, size.Height));
        }
        if (App.Store["window"].At("maximized").Flag() == true) presenter.Maximize();
        AppWindow.Changed += (_, e) =>
        {
            if (!e.DidPositionChange && !e.DidSizeChange) return;
            if (presenter.State == OverlappedPresenterState.Restored) last = new(AppWindow.Position.X, AppWindow.Position.Y, AppWindow.Size.Width, AppWindow.Size.Height);
        };
        last = new(AppWindow.Position.X, AppWindow.Position.Y, AppWindow.Size.Width, AppWindow.Size.Height);
    }
    private RectInt32 last;
    /// The smallest window, in real pixels. On a small screen with a large scale it is not larger than the screen.
    private SizeInt32 Least()
    {
        var (scale, area) = (Scale, DisplayArea.GetFromWindowId(AppWindow.Id, DisplayAreaFallback.Nearest).WorkArea);
        var least = new SizeInt32(Math.Min((int)(760 * scale), area.Width), Math.Min((int)(520 * scale), area.Height));
        (Presenter.PreferredMinimumWidth, Presenter.PreferredMinimumHeight) = (least.Width, least.Height);
        return least;
    }

    /// Everything that is queued is saved, and the backend closes its own work, before the program ends.
    public async void Quit()
    {
        if (closing) return;
        closing = true;
        App.Store["window"] = new JsonObject
        {
            ["x"] = last.X, ["y"] = last.Y, ["width"] = last.Width, ["height"] = last.Height,
            ["maximized"] = Presenter.State == OverlappedPresenterState.Maximized,
        };
        AppWindow.Hide();
        App.Dialog.Close();
        await App.Dialog.Idle();
        await WakeTraining.Idle();
        App.Tutor.Study.End();
        App.Tutor.Cancel();
        await Library.Work.Idle();
        await App.Backend.Stop();
        Environment.Exit(0);
    }
}

static partial class ThemeScale
{
    /// How many real pixels a unit has on the screen of the window. XAML knows only once it is shown.
    public static double For(AppWindow window) => GetDpiForWindow(Microsoft.UI.Win32Interop.GetWindowFromWindowId(window.Id)) / 96.0;
    /// While the window grows, Windows fills the new part before the interface is drawn there. It takes this colour instead of black.
    public static void Paint(AppWindow window, Windows.UI.Color colour)
    {
        var old = SetClassLongPtrW(Microsoft.UI.Win32Interop.GetWindowFromWindowId(window.Id), -10, CreateSolidBrush(colour.R | (uint)colour.G << 8 | (uint)colour.B << 16));
        // The first one was not ours.
        if (painted) DeleteObject(old);
        painted = true;
    }
    private static bool painted;
    [System.Runtime.InteropServices.LibraryImport("user32.dll")] private static partial uint GetDpiForWindow(nint window);
    [System.Runtime.InteropServices.LibraryImport("user32.dll")] private static partial nint SetClassLongPtrW(nint window, int what, nint value);
    [System.Runtime.InteropServices.LibraryImport("gdi32.dll")] private static partial nint CreateSolidBrush(uint colour);
    [System.Runtime.InteropServices.LibraryImport("gdi32.dll")] [return: System.Runtime.InteropServices.MarshalAs(System.Runtime.InteropServices.UnmanagedType.Bool)] private static partial bool DeleteObject(nint thing);
}
