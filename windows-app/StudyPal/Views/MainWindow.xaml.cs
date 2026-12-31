using System.Text.Json.Nodes;
using Microsoft.UI.Composition.SystemBackdrops;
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
        // Windows 10 has no Mica. There the window has the plain colour of a page.
        if (MicaController.IsSupported()) SystemBackdrop = new MicaBackdrop(); else Root.Background = (Brush)Application.Current.Resources["ApplicationPageBackgroundThemeBrush"];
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
        More.Flyout = MainMenu();
        Translate();
        Place();
        Rest();
        // The buttons of the window and the menu are to the right of the title.
        Root.SizeChanged += (_, e) => Heading.MaxWidth = Math.Max(80, e.NewSize.Width - SideWidth - 16 - 210);
        Activated += (_, e) => Heading.Opacity = e.WindowActivationState == WindowActivationState.Deactivated ? 0.6 : 1;

        Library.Changed += Show;
        Library.Toasted += ShowToast;
        App.Tutor.Changed += ShowStatus;
        App.Tutor.Study.Changed += Show;
        VisibilityChanged += (_, e) => App.Tutor.Study.Hidden = !e.Visible;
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
        shown = (chat, Library.Board);
        Detail.Content = Library.Board == Board.Chat ? new ChatView(chat) : new LaterView(Library.Board);
    }
    private void Translate()
    {
        More.Named(Tr("更多"));
        NewChat.Named(Tr("新对话"));
        Side.Translate();
        shown = default;
        if (Library.Loaded) Show();
    }
    private void StartChat(object sender, RoutedEventArgs e) => Library.NewChat();

    // The sidebar

    private const double SideWidth = 290;
    /// Where the title begins, after the buttons, while there is no sidebar.
    private const double AfterButtons = 100;
    private bool paneOpen = true;
    private Storyboard? sliding;
    private EventHandler<object>? following;
    private void TogglePane(TitleBar sender, object args) => PaneOpen = !PaneOpen;
    /// Laying out a conversation takes too long for every step of a movement. So the page has its full
    /// width while it moves, reaching past the edge of the window, and is laid out once: at the start when
    /// the sidebar goes, at the end when it comes.
    internal bool PaneOpen
    {
        get => paneOpen;
        set
        {
            if (paneOpen == value) return;
            paneOpen = value;
            // It may still be on its way.
            var from = sliding is not null ? PageShift.X : following is not null ? Page.Margin.Left : value ? 0 : SideWidth;
            sliding?.Stop();
            sliding = null;
            CompositionTarget.Rendering -= following;
            following = null;
            if (Motion.Calm)
            {
                Rest();
                return;
            }
            Side.Visibility = Visibility.Visible;
            if (App.Tutor.Study.Live)
            {
                Squeeze(from, value ? SideWidth : 0);
                return;
            }
            Page.Margin = default;
            Page.CornerRadius = new(8, 0, 0, 0);
            // The left edge of the text stays where it is when the page gets another width.
            var width = Below.ActualWidth;
            var inner = TextLeft(width) - TextLeft(width - SideWidth);
            var to = value ? SideWidth : 0;
            var moves = sliding = new Storyboard();
            void Move(TranslateTransform part, double start, double end)
            {
                part.X = start;
                var step = new DoubleAnimation { From = start, To = end, Duration = TimeSpan.FromMilliseconds(260), EasingFunction = new CubicEase { EasingMode = EasingMode.EaseInOut } };
                Storyboard.SetTarget(step, part);
                Storyboard.SetTargetProperty(step, "X");
                moves.Children.Add(step);
            }
            Move(PageShift, from, to);
            Move(SideShift, from - SideWidth, to - SideWidth);
            Move(InnerShift, -inner * from / SideWidth, -inner * to / SideWidth);
            Move(HeadingShift, HeadingAt(from), HeadingAt(to));
            moves.Completed += (_, _) =>
            {
                if (sliding != moves) return;
                moves.Stop();
                sliding = null;
                Rest();
            };
            moves.Begin();
        }
    }
    /// The camera and the conversation beside it share the page. They get their new room step by step.
    private void Squeeze(double from, double to)
    {
        var began = System.Diagnostics.Stopwatch.GetTimestamp();
        CompositionTarget.Rendering += following = (_, _) =>
        {
            var t = Math.Min(1, System.Diagnostics.Stopwatch.GetElapsedTime(began).TotalMilliseconds / 260);
            var x = from + (to - from) * (t < 0.5 ? 4 * t * t * t : 1 - Math.Pow(2 - 2 * t, 3) / 2);
            Page.Margin = new(x, 0, 0, 0);
            (SideShift.X, HeadingShift.X) = (x - SideWidth, HeadingAt(x));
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
    internal bool TourSliding => sliding is not null || following is not null;
#endif
    private static double TextLeft(double width) => Math.Max(24, (width - ChatView.TextWidth) / 2);
    private static double HeadingAt(double shift) => AfterButtons + (SideWidth + 16 - AfterButtons) * shift / SideWidth;
    private void Rest()
    {
        (PageShift.X, SideShift.X, InnerShift.X, HeadingShift.X) = (0, 0, 0, HeadingAt(paneOpen ? SideWidth : 0));
        Page.Margin = new(paneOpen ? SideWidth : 0, 0, 0, 0);
        Side.Visibility = paneOpen ? Visibility.Visible : Visibility.Collapsed;
    }

    private void ShowToast()
    {
        toastTimer.Stop();
        ToastBox.Visibility = Library.Toast is null ? Visibility.Collapsed : Visibility.Visible;
        if (Library.Toast is not { } toast) return;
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
    private void ApplyColours() => Palette.Apply(Root.ActualTheme == ElementTheme.Dark, contrast.HighContrast);

    // Menu and shortcuts

    private sealed record Command(string Name, string Glyph, VirtualKey Key, VirtualKeyModifiers With, string Shortcut, Action Run, Func<bool>? Enabled = null);
    private const VirtualKeyModifiers Ctrl = VirtualKeyModifiers.Control;
    /// The key left of the full stop, which has no name of its own.
    private const VirtualKey Comma = (VirtualKey)188;
    private static readonly Func<bool> NotYet = () => false;
    private static readonly Command?[] Commands =
    [
        new("新对话", "\uE70F", VirtualKey.N, Ctrl, "Ctrl+N", () => Library.NewChat()),
        new("开始学习", "\uE722", VirtualKey.None, 0, "", () => { if (App.Tutor.Study.Live) App.Tutor.Study.End(); else App.Tutor.Study.Begin(); }),
        new("停止回答", "\uE71A", (VirtualKey)190, Ctrl, "Ctrl+.", () => App.Tutor.Stop(), () => App.Tutor.Pending || App.Tutor.Speaking),
        null,
        new("当前对话", "\uE8BD", VirtualKey.Number1, Ctrl, "Ctrl+1", () => Library.Board = Board.Chat),
        new("记忆", "\uE8A4", VirtualKey.Number2, Ctrl, "Ctrl+2", () => Library.Board = Board.Memory),
        new("文件", "\uE8B7", VirtualKey.Number3, Ctrl, "Ctrl+3", () => Library.Board = Board.Files),
        new("搜索对话", "\uE721", VirtualKey.F, Ctrl, "Ctrl+F", () => App.Window.Search()),
        null,
        new("开发者面板", "\uEC7A", VirtualKey.D, Ctrl | VirtualKeyModifiers.Shift, "Ctrl+Shift+D", () => { }, NotYet),
        new("检查更新", "\uE895", VirtualKey.None, 0, "", () => { }, NotYet),
        new("设置", "\uE713", Comma, Ctrl, "Ctrl+,", () => _ = Dialogs.Settings()),
    ];
    private static MenuFlyout MainMenu()
    {
        var menu = new MenuFlyout { Placement = Microsoft.UI.Xaml.Controls.Primitives.FlyoutPlacementMode.BottomEdgeAlignedRight };
        // Filled when it opens, so that it is in the present language and state.
        menu.Opening += (_, _) =>
        {
            menu.Items.Clear();
            foreach (var command in Commands)
            {
                if (command is null) menu.Items.Add(new MenuFlyoutSeparator());
                else menu.Items.Add(Menus.Item(Tr(command.Name == "开始学习" && App.Tutor.Study.Live ? "结束学习" : command.Name), command.Glyph, command.Run, command.Shortcut, command.Enabled?.Invoke() ?? true));
            }
            if (Identity.Official) return;
            menu.Items.Add(new MenuFlyoutSeparator());
            menu.Items.Add(Menus.Item(Tr("载入示例对话"), "\uE82D", () => Library.Report(Samples.Load())));
        };
        return menu;
    }
    private void AddShortcuts()
    {
        Root.KeyboardAcceleratorPlacementMode = KeyboardAcceleratorPlacementMode.Hidden;
        foreach (var command in Commands.OfType<Command>().Where(c => c.Key != VirtualKey.None))
        {
            var key = new KeyboardAccelerator { Key = command.Key, Modifiers = command.With };
            key.Invoked += (_, e) =>
            {
                e.Handled = true;
                // A dialog is about something else.
                if (!Dialogs.Open && (command.Enabled?.Invoke() ?? true)) command.Run();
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
        var least = Real(760, 520);
        (presenter.PreferredMinimumWidth, presenter.PreferredMinimumHeight) = (least.Width, least.Height);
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
    [System.Runtime.InteropServices.LibraryImport("user32.dll")] private static partial uint GetDpiForWindow(nint window);
}
