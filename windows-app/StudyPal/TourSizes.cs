#if TOUR
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Media;
using Windows.Foundation;

namespace StudyPal;

static partial class Tour
{
    private static readonly (double Width, double Height)[] Windows = [(760, 520), (899, 600), (900, 640), (1180, 780), (1600, 960)];

    /// Every page in every size of the window. Nothing may be cut off or lie over something else.
    private static async Task Sizes(FrameworkElement root)
    {
        await Samples.Load();
        await Until(() => Library.Chats.Count == 5, "the samples are saved");
        using var service = new FakeService();
        App.Settings.SetApi("chat", new(service.Origin + "/inference/go", "deepseek-v4.1-flash"));
        await Until(() => App.Tutor.Models.Models.Count == 3, "the models are listed");
        var chat = Library.Chats.Values.First(chat => chat.Title == "二次函数在闭区间上的最值").Id;
        var english = Environment.GetEnvironmentVariable("STUDYPAL_TOUR_ENGLISH") == "1";
        if (english) App.Settings.Language = "en";
        if (Environment.GetEnvironmentVariable("STUDYPAL_TOUR_DARK") == "1") App.Settings.Theme = "dark";
        async Task Look(string page)
        {
            foreach (var (width, height) in Windows)
            {
                await Fit(root, width, height);
                await Picture($"{page}-{width}x{height}");
                Faults(root, $"{page} {width}x{height}");
            }
        }
        await Look("home");
        await App.Tutor.Draft.Add((List<DraftSource>)[new(await File.ReadAllBytesAsync(StudyExample.Algebra.Picture), "例题.png"), new("判别式"u8.ToArray(), "笔记.txt")]);
        App.Tutor.Draft.Text = "第一行\n第二行\n第三行\n第四行\n第五行";
        await Until(() => App.Tutor.Draft.Files.Any(), "files are added");
        await Look("draft");
        App.Tutor.Draft.Text = "";
        foreach (var file in App.Tutor.Draft.Files.ToList()) App.Tutor.Draft.Remove(file.Id);
        Library.Open(chat);
        await Until(() => Library.Current.Id == chat, "a conversation opens");
        Library.Say("已移到「高二数学」", "撤销", () => { });
        await Look("chat");
        // Over the page, where there is no room beside it.
        await Fit(root, 760, 520);
        Window.PaneOpen = true;
        if (!Motion.Calm)
        {
            Window.TourHold(0);
            await Task.Delay(100);
            Check(Window.TourShade < 0.01, $"the shade begins clear ({Window.TourShade:0.00})");
            Window.TourGo();
        }
        await Task.Delay(500);
        Check(Math.Abs(Window.TourShade - 0.6) < 0.01, $"and lies over the page ({Window.TourShade:0.00})");
        await Picture("pane-760x520");
        Check(Window.PaneOpen, "the sidebar can lie over the page");
        Library.Board = Board.Memory;
        await Task.Delay(500);
        Check(!Window.PaneOpen, "and leaves when something is chosen");
        await Look("memory");
        Library.Board = Board.Files;
        await Look("files");
        foreach (var page in new[] { SettingsPage.General, SettingsPage.Chat, SettingsPage.Voice, SettingsPage.Api, SettingsPage.Storage, SettingsPage.Updates, SettingsPage.About })
        {
            await App.Dialog.Open(page);
            await Look("settings-" + page);
        }
        App.Dialog.Close();
    }
    private static async Task Fit(FrameworkElement root, double width, double height)
    {
        var scale = root.XamlRoot.RasterizationScale;
        Window.AppWindow.Resize(new((int)Math.Ceiling(width * scale), (int)Math.Ceiling(height * scale)));
        await Task.Delay(120);
        await Until2(() => !Window.TourSliding);
        await Task.Delay(250);
    }
    private static async Task Until2(Func<bool> done)
    {
        for (var i = 0; i < 60 && !done(); i++) await Task.Delay(20);
    }

    /// Controls that reach past what contains them, or lie over each other.
    private static void Faults(FrameworkElement root, string where)
    {
        var over = Dialogs.Open ? Find<SettingsView>(root) : (DependencyObject)Find<ContentControl>(root, part => part.Name == "Detail");
        List<(FrameworkElement Part, Rect Place)> parts = [];
        List<string> wrong = [];
        void Walk(DependencyObject part, Rect room)
        {
            if (part is UIElement { Visibility: Visibility.Collapsed } or UIElement { Opacity: 0 }) return;
            if (part is FrameworkElement { ActualWidth: > 0, ActualHeight: > 0 } shown and (ButtonBase or ToggleSwitch or ComboBox or TextBox or Slider or TextBlock or RichTextBlock))
            {
                var place = shown.TransformToVisual(root).TransformBounds(new(0, 0, shown.ActualWidth, shown.ActualHeight));
                var name = $"{shown.GetType().Name} '{(shown as TextBlock)?.Text ?? Microsoft.UI.Xaml.Automation.AutomationProperties.GetName(shown)}'";
                if (place.Left < room.Left - 1.5 || place.Right > room.Right + 1.5) wrong.Add($"{name} reaches out: {place.Left:0}..{place.Right:0} of {room.Left:0}..{room.Right:0}");
                parts.Add((shown, place));
                // Narrator has to say what it is.
                if (part is Control { IsEnabled: true, IsTabStop: true } && string.IsNullOrWhiteSpace(Microsoft.UI.Xaml.Automation.Peers.FrameworkElementAutomationPeer.CreatePeerForElement(shown)?.GetName() ?? "?"))
                    wrong.Add($"{shown.GetType().Name} at {place.Left:0},{place.Top:0} has no name");
                if (part is not ButtonBase and not TextBlock) return;
            }
            if (part is ScrollViewer or SettingsView or ContentControl { Name: "Detail" })
            {
                var frame = (FrameworkElement)part;
                room = frame.TransformToVisual(root).TransformBounds(new(0, 0, frame.ActualWidth, frame.ActualHeight));
            }
            // The chips of the draft and the filters may be scrolled sideways.
            if (part is ScrollViewer { HorizontalScrollMode: not ScrollMode.Disabled, ScrollableWidth: > 0 }) return;
            for (var i = 0; i < VisualTreeHelper.GetChildrenCount(part); i++) Walk(VisualTreeHelper.GetChild(part, i), room);
        }
        Walk(over, new(0, 0, root.ActualWidth, root.ActualHeight));
        bool Holds(DependencyObject outer, DependencyObject? inner)
        {
            for (; inner is not null; inner = VisualTreeHelper.GetParent(inner)) if (inner == outer) return true;
            return false;
        }
        // The question field lies over the end of the conversation on purpose.
        bool Typing(FrameworkElement part)
        {
            for (DependencyObject? up = part; up is not null; up = VisualTreeHelper.GetParent(up)) if (up is Composer) return true;
            return false;
        }
        for (var i = 0; i < parts.Count; i++)
            for (var j = i + 1; j < parts.Count; j++)
            {
                var (one, other) = (parts[i], parts[j]);
                var (wide, high) = (Math.Min(one.Place.Right, other.Place.Right) - Math.Max(one.Place.Left, other.Place.Left), Math.Min(one.Place.Bottom, other.Place.Bottom) - Math.Max(one.Place.Top, other.Place.Top));
                // The cross of an attachment sits on its corner.
                if (one.Part is FileChip || other.Part is FileChip) continue;
                if (wide < 3 || high < 5 || Holds(one.Part, other.Part) || Holds(other.Part, one.Part) || Typing(one.Part) != Typing(other.Part)) continue;
                string Name(FrameworkElement part) => $"{part.GetType().Name} '{(part as TextBlock)?.Text ?? Microsoft.UI.Xaml.Automation.AutomationProperties.GetName(part)}'";
                wrong.Add($"{Name(one.Part)} and {Name(other.Part)} overlap by {wide:0}x{high:0}");
            }
        Check(wrong.Count == 0, $"{where}: everything has its place" + string.Concat(wrong.Distinct().Take(8).Select(text => "\n           " + text.ReplaceLineEndings(" "))));
    }

    /// How long the window takes for each new size, with a long conversation open.
    private static async Task Speed(FrameworkElement root)
    {
        await Sweep("an empty page", [("wide", 1300, 1160)]);
        var chat = Library.Current;
        var text = "先看 $f(x)=x^2-2x$，**顶点**在 $x=1$。\n\n| 点 | 值 |\n|---|---|\n| $x=0$ | $0$ |\n\n$$x=\\frac{-b\\pm\\sqrt{b^2-4ac}}{2a}$$\n\n再代入两个端点比较大小，注意区间是闭的，端点能取到。";
        var clock = System.Diagnostics.Stopwatch.StartNew();
        chat.Add(Enumerable.Range(0, 200).Select(i => new ChatMessage(new() { ["role"] = i % 2 == 0 ? "user" : "assistant", ["text"] = i % 2 == 0 ? "第 " + i + " 问：这一步怎么来的？" : text })));
        root.UpdateLayout();
        log.AppendLine($"        200 messages laid out in {clock.ElapsedMilliseconds} ms");
        await Task.Delay(1500);
        await Sweep("200 messages", [("wide", 1300, 1160), ("narrow", 1150, 910), ("small", 890, 760)]);
        Check(true, "the speed is measured");
        async Task Sweep(string what, (string, double, double)[] ways)
        {
        var clock = System.Diagnostics.Stopwatch.StartNew();
        var scale = root.XamlRoot.RasterizationScale;
        foreach (var (name, from, to) in ways)
        {
            await Fit(root, from, 780);
            await Task.Delay(300);
            List<double> times = [], frames = [];
            for (var step = 0; step < 60; step++)
            {
                var width = from + (to - from) * (step < 30 ? step / 30.0 : (60 - step) / 30.0);
                var drawn = new TaskCompletionSource();
                clock.Restart();
                Window.AppWindow.Resize(new((int)(width * scale), (int)(780 * scale)));
                root.UpdateLayout();
                times.Add(clock.Elapsed.TotalMilliseconds);
                void Frame(object? sender, object e) => drawn.TrySetResult();
                CompositionTarget.Rendering += Frame;
                await drawn.Task;
                CompositionTarget.Rendering -= Frame;
                frames.Add(clock.Elapsed.TotalMilliseconds);
            }
            times.Sort();
            frames.Sort();
            log.AppendLine($"        {what}, {name} {from}..{to}: layout median {times[30]:0.0} ms, slowest {times[^1]:0.0} ms; frame median {frames[30]:0.0} ms, 95 % {frames[57]:0.0} ms");
        }
        }
    }

    /// A new version from a source on this computer. The package is signed but is no program, so nothing is installed.
    private static async Task Update(FrameworkElement root)
    {
        using var service = new FakeService();
        var updates = App.Updates;
        // The first source is down.
        Environment.SetEnvironmentVariable("STUDYPAL_UPDATE_ENDPOINT", $"http://127.0.0.1:9/latest.json,{service.Origin}/update/latest.json");
        await App.Dialog.Open(SettingsPage.Updates);
        await Task.Delay(500);
        Find<Button>(Find<SettingsView>(root), b => Microsoft.UI.Xaml.Automation.AutomationProperties.GetName(b) == "检查更新").TourPress();
        await Until(() => updates.Phase == UpdatePhase.Offer && Dialogs.TourDialog is not null, "a new version is offered");
        await Task.Delay(700);
        await Picture("120-offer");
        void Press(string name) => VisualTreeHelper.GetOpenPopupsForXamlRoot(root.XamlRoot).SelectMany(popup => All<Button>(popup.Child)).First(b => b.Content as string == name).TourPress();
        Press("立即更新");
        await Until(() => updates.Phase == UpdatePhase.Downloading && updates.Received > 0, "it is downloaded");
        await Task.Delay(300);
        await Picture("121-download");
        Press("取消下载");
        await Until(() => updates.Phase == UpdatePhase.Idle && Dialogs.TourDialog is null, "a download can be stopped");
        await Task.Delay(400);
        await Picture("122-stopped");
        await updates.Check(automatic: false);
        await Until(() => Dialogs.TourDialog is not null, "it is offered again");
        await Task.Delay(400);
        Press("立即更新");
        await Until(() => updates.Phase == UpdatePhase.Verified, "and verified");
        await Task.Delay(300);
        await Picture("123-verified");
        Press("安装并重启");
        await Until(() => updates.Phase == UpdatePhase.Offer && updates.Status.Length > 0, "what cannot be started is reported, and the app goes on");
        await Task.Delay(300);
        await Picture("124-failed");
        Press("跳过此版本");
        await Until(() => updates.Phase == UpdatePhase.Idle && Dialogs.TourDialog is null, "a version can be skipped");
        App.Store["updateCheckedAt"] = 0;
        await updates.Check(automatic: true);
        Check(updates.Phase == UpdatePhase.Idle && updates.Notice!.Skipped, "and is not offered by itself any more");
        App.Dialog.Close();
        await Task.Delay(300);
        App.Settings.Language = "en";
        await updates.Check(automatic: false);
        await Task.Delay(700);
        await Picture("125-offer-english");
        updates.Dismiss();
    }
}
#endif
