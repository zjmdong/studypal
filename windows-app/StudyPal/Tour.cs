#if TOUR
using System.Runtime.InteropServices;
using System.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Windows.Graphics.Imaging;

namespace StudyPal;

/// Walks through the app on throwaway data, checks what should have happened and saves pictures.
/// See `build.ps1 tour`.
static partial class Tour
{
    private static string folder = "";
    private static readonly StringBuilder log = new();
    private static bool failed;
    private static Library Library => App.Library;
    private static MainWindow Window => App.Window;

    public static async void RunIfAsked()
    {
        // Only on throwaway data.
        if (Environment.GetEnvironmentVariable("STUDYPAL_TOUR") is not { Length: > 0 } asked || !Identity.Throwaway) return;
        folder = asked;
        try { await Walk(); }
        catch (Exception error) { Check(false, error.ToString()); }
        File.WriteAllText(System.IO.Path.Combine(folder, "tour.txt"), log.ToString());
        await Library.Work.Idle();
        await App.Backend.Stop();
        Environment.Exit(failed ? 1 : 0);
    }
    private static void Check(bool ok, string what)
    {
        failed |= !ok;
        log.AppendLine((ok ? "ok      " : "FAILED  ") + what);
    }
    private static async Task Until(Func<bool> done, string what)
    {
        for (var i = 0; i < 100 && !done(); i++) await Task.Delay(50);
        Check(done(), what);
    }
    private static T Find<T>(DependencyObject under, Func<T, bool>? wanted = null) where T : DependencyObject =>
        All<T>(under).First(part => wanted?.Invoke(part) ?? true);
    private static IEnumerable<T> All<T>(DependencyObject under) where T : DependencyObject
    {
        if (under is T found) yield return found;
        for (var i = 0; i < VisualTreeHelper.GetChildrenCount(under); i++)
            foreach (var part in All<T>(VisualTreeHelper.GetChild(under, i))) yield return part;
    }

    private static async Task Walk()
    {
        var root = (FrameworkElement)Window.Content;
        App.Settings.Theme = "light";
        await Until(() => Library.Loaded, "the backend answers");
        await Task.Delay(500);
        await Picture("01-home-light");

        await Samples.Load();
        await Until(() => Library.Chats.Count == 5, "the samples are saved");
        var side = Find<SidebarView>(root);
        ChatSummary Named(string title) => Library.Chats.Values.First(chat => chat.Title == title);
        var extremes = Named("二次函数在闭区间上的最值");
        Library.Open(extremes.Id);
        await Until(() => Library.Current.Id == extremes.Id, "a conversation opens");
        await Task.Delay(500);
        await Picture("02-chat-end");
        var page = Find<ChatView>(root);
        Find<ScrollViewer>(page).ChangeView(null, 0, null, true);
        await Task.Delay(300);
        await Picture("03-chat-light");

        var reply = All<RichTextView>(page).Last();
        var copied = reply.SelectAllAndCopy();
        Check(copied.Contains("$[0,3]$") && copied.Contains(@"\frac{-b\pm\sqrt{b^2-4ac}}{2a}") && copied.Contains("let a = 1\nlet b = 2"), "copying gives the source of formulas");
        log.AppendLine("--- copied\n" + copied + "\n---");
        reply.Block.Focus(FocusState.Programmatic);
        reply.Block.SelectAll();
        await Task.Delay(200);
        await Picture("04-selection");
        reply.Block.Select(reply.Block.ContentStart, reply.Block.ContentStart);

        side.TourHover("chat " + extremes.Id, true);
        await Task.Delay(100);
        var menu = side.TourMenu("chat " + extremes.Id);
        menu.ShowAt(side, new Microsoft.UI.Xaml.Controls.Primitives.FlyoutShowOptions { Position = new(150, 260) });
        await Task.Delay(500);
        await Picture("05-chat-menu");
        menu.Hide();
        side.TourHover("chat " + extremes.Id, false);
        var bar = Find<TitleBar>(root);
        var more = (Button)bar.RightHeader;
        more.Flyout.ShowAt(more);
        await Task.Delay(500);
        await Picture("06-main-menu");
        more.Flyout.Hide();

        await Drag(side, extremes);

        side.TourSearch("数列");
        await Task.Delay(400);
        Check(side.TourKeys.SequenceEqual(new[] { "found", "chat " + Named("数列求和的错位相减").Id }), "search finds a conversation");
        await Picture("10-search");
        side.TourSearch("");

        _ = Dialogs.Name(extremes);
        await Task.Delay(600);
        await Picture("11-rename");
        Dialogs.TourDialog!.Hide();
        await Task.Delay(400);
        _ = Dialogs.Move(extremes.Id);
        await Task.Delay(600);
        await Picture("12-move");
        Dialogs.TourDialog!.Hide();
        await Task.Delay(400);

        var physics = Library.Projects.First(p => p.Name == "高一物理");
        Library.Archive(physics, true);
        await Until(() => side.TourKeys.Contains("archive") && Library.Toast is not null, "a project can be archived");
        await Task.Delay(300);
        await Picture("13-archived");
        Library.Toast!.Action!();
        await Until(() => side.TourKeys.Contains("project " + physics.Id), "archiving can be undone");
        Library.Hush();

        App.Settings.Theme = "dark";
        await Task.Delay(500);
        await Picture("14-chat-dark");
        Library.Open(Named("数列求和的错位相减").Id);
        await Until(() => Library.Current.Title == "数列求和的错位相减", "another conversation opens");
        await Task.Delay(500);
        await Picture("15-chat2-dark");
        App.Settings.Language = "en";
        Library.NewChat();
        await Task.Delay(500);
        await Picture("16-home-dark-english");
        _ = Dialogs.Settings();
        await Task.Delay(600);
        await Picture("17-settings-english");
        Dialogs.TourDialog!.Hide();
        await Task.Delay(400);
        App.Settings.Language = "zh-CN";
        await Task.Delay(300);
        await Talk(root);
        Library.Open(extremes.Id);
        await Until(() => Library.Current.Id == extremes.Id, "it opens again");
        var scale = root.XamlRoot.RasterizationScale;
        Window.AppWindow.Resize(new((int)(760 * scale), (int)(520 * scale)));
        await Task.Delay(500);
        await Picture("18-smallest");
        Find<SplitView>(root).IsPaneOpen = false;
        await Task.Delay(500);
        await Picture("19-without-sidebar");
        // The colours of high contrast without touching the system's setting.
        Palette.Apply(false, true);
        await Task.Delay(200);
        Check(Palette.Ink.Color == Palette.Secondary.Color, "high contrast uses the colours of the system");
        Palette.Apply(false, false);
    }

    /// Questions to a service on this computer.
    private static async Task Talk(FrameworkElement root)
    {
        using var service = new FakeService();
        var tutor = App.Tutor;
        async Task Fold(Button button, string name)
        {
            button.Flyout.ShowAt(button);
            await Task.Delay(500);
            await Picture(name);
        }
        App.Settings.SetApi("chat", new(service.Origin + "/inference/go", "deepseek-v4.1-flash"));
        App.Settings.Theme = "light";
        Library.NewChat();
        await Until(() => tutor.Models.Models.Count == 3 && All<ModelButton>(root).Any(), "the models are listed");
        await Task.Delay(400);
        var composer = Find<ChatView>(root).Field;
        var choice = Find<ModelButton>(composer);
        await Fold(choice.Button, "20-thinking");
        var slider = All<LevelSlider>(choice.Opened.Content).First();
        List<double> path = [];
        slider.Knob.Value = slider.Knob.Maximum;
        for (var i = 0; i < 40; i++)
        {
            path.Add(slider.Shown);
            await Task.Delay(16);
        }
        Check(path.Distinct().Count() > 6 && path[^1] == slider.Knob.Maximum || Motion.Calm, $"the knob glides ({path.Distinct().Count()} places)");
        await Until(() => tutor.Models.Effort == "max", "the level is chosen");
        var choose = All<Button>(choice.Opened.Content).First(b => b.Flyout is not null);
        await Fold(choose, "21-models");
        choose.Flyout.Hide();
        choice.Opened.Hide();
        await Task.Delay(300);
        await Fold(composer.Attach, "22-attach");
        composer.Attach.Flyout.Hide();

        await tutor.Draft.Add((List<DraftSource>)[new(await File.ReadAllBytesAsync(StudyExample.Algebra.Picture), "例题.png"), new("判别式大于零时有两个实数根。"u8.ToArray(), "笔记.txt")]);
        composer.Field.Text = "认真想一想，$x^2=4$ 怎么解？\n第二行";
        await Until(() => tutor.CanSend && tutor.Draft.Text.Contains('\n'), "a question of two lines can be sent");
        await Task.Delay(300);
        await Picture("23-draft");
        tutor.Send();
        await Until(() => tutor.Reply?.Steps.Count > 0, "thinking is shown");
        await Task.Delay(500);
        await Picture("24-thinking");
        await Until(() => tutor.Reply?.Text.Length > 0 || !tutor.Pending, "the answer begins");
        await Until(() => !tutor.Pending, "the answer is complete");
        Check(!tutor.Failed && Library.Current.Messages[^1].Text.Contains("| $2$ |"), "with its table");
        await Until(() => tutor.Usage is { All: not null, Context: not null }, "the usage is known");
        await Task.Delay(400);
        await Picture("25-answer");
        foreach (var line in All<FoldLine>(Find<ChatView>(root)).ToList()) line.TourPress();
        await Task.Delay(500);
        foreach (var line in All<FoldLine>(Find<ChatView>(root)).Skip(1).ToList()) line.TourPress();
        await Task.Delay(500);
        await Picture("26-steps");
        var meter = Find<MeterRow>(Find<ChatView>(root));
        await Fold(meter.Total, "27-usage");
        meter.Total.Flyout.Hide();
        await Task.Delay(200);
        await Fold(meter.Context, "28-context");
        meter.Context.Flyout.Hide();

        composer.Field.Text = "慢慢说";
        await Until(() => tutor.CanSend, "the next question can be sent");
        tutor.Send();
        await Until(() => tutor.Reply?.Text.Length > 0, "a slow answer begins");
        await Task.Delay(300);
        await Picture("29-stop");
        tutor.Stop();
        var cut = Library.Current.Messages[^1].Text;
        await Task.Delay(500);
        Check(!tutor.Pending && cut == Library.Current.Messages[^1].Text && cut.Length > 0, "a stopped answer keeps what it said");
        composer.Field.Text = "出错";
        await Until(() => tutor.CanSend, "after stopping too");
        tutor.Send();
        await Until(() => tutor.Failed, "a failure is told");
        await Task.Delay(300);
        await Picture("30-failure");
        App.Settings.Theme = "dark";
        await Task.Delay(400);
        await Picture("31-answers-dark");
        await Fold(choice.Button, "32-thinking-dark");
        choice.Opened.Hide();
        App.Settings.Theme = "light";
        async Task Ask(Task dialog, string name)
        {
            await Task.Delay(700);
            await Picture(name);
            Dialogs.TourDialog!.Hide();
            await dialog;
            await Task.Delay(300);
        }
        await Ask(Dialogs.Settings(), "33-settings");

        // What the fake service does not do: tools, and a summary of older messages.
        var chat = Library.Current;
        System.Text.Json.Nodes.JsonNode Read(string json) => System.Text.Json.Nodes.JsonNode.Parse(json)!;
        tutor.AddQuestion("看讲义第 3 页，再查一下以前学过的判别式。", []);
        foreach (var (tool, i) in new[] { """{"name":"read_pdf","file":"讲义.pdf","args":{"pages":"3-4"},"call_id":"0"}""", """{"name":"search_memory","args":{"query":"判别式"},"call_id":"1"}""", """{"name":"read_turns","args":{},"call_id":"2"}""", """{"name":"read_pdf","file":"讲义.pdf","args":{"pages":"9"},"call_id":"3"}""" }.Select((tool, i) => (tool, i)))
        {
            tutor.Receive("tool_started", Read(tool));
            if (i < 3) tutor.Receive("tool_finished", Read($$"""{"call_id":"{{i}}","ok":true,"ms":{{420 + i * 300}}}"""));
        }
        await Task.Delay(500);
        await Picture("34-tools-running");
        tutor.Receive("tool_finished", Read("""{"call_id":"3","ok":false,"ms":90,"error":{"code":"page_out_of_range","params":{"total":8,"page":9}}}"""));
        tutor.Receive("answer", Read("""{"text":"讲义第 3 页讲的就是判别式 $\\Delta=b^2-4ac$。","ms":900}"""));
        tutor.Receive("complete", null);
        await Task.Delay(400);
        tutor.Usage.Compacted(Read($$"""{"id":"c","conversation_id":"{{chat.Id}}","state":"done","trigger":"after_reply","before":180000,"after":42000,"turns":12}"""));
        await Task.Delay(300);
        var view = Find<ChatView>(root);
        All<StepsView>(view).Last().TourOpen();
        await Task.Delay(300);
        All<StepView>(view).Last().TourOpen();
        All<CompactionRow>(view).Last().TourOpen();
        await Task.Delay(500);
        Check(All<StepView>(All<StepsView>(view).Last()).Count() == 4, "all steps can be unfolded");
        view.Scroll.ChangeView(null, view.Scroll.ScrollableHeight, null, true);
        await Task.Delay(300);
        await Picture("35-tools");

        // Again from the database, with the pictures of its files.
        await Library.Work.Idle();
        Library.NewChat();
        Library.Open(chat.Id);
        await Until(() => Library.Current.Id == chat.Id && All<FileChip>(root).Count() == 2, "files are shown again");
        view = Find<ChatView>(root);
        view.Scroll.ChangeView(null, 0, null, true);
        await Task.Delay(400);
        await Picture("36-reopened");
        var picture = Library.Current.Messages[0].Body.At("attachments").Items().First().At("id").Text()!;
        await Ask(Dialogs.Show((await App.Backend.Attachment(chat.Id, picture, thumbnail: false))!), "37-file");
        await Ask(Dialogs.Timing(Library.Current.Messages[1].Body.At("timing")), "38-timing");
        await Ask(Dialogs.Clean(new((List<CleanGroup>)[new("camera", 1240, 5.2e8), new("unused", 6, 3.1e7)], 5.51e8, 1.5e9, true, false, true, true, "")), "39-clean");

        Library.NewChat();
        await Task.Delay(300);
        All<Button>(Find<ChatView>(root)).First(b => Microsoft.UI.Xaml.Automation.AutomationProperties.GetName(b) == "看一道例题").TourPress();
        await Until(() => Library.Current.Messages.Count > 1 && !tutor.Pending, "an example is asked and answered");
        await Task.Delay(400);
        await Picture("40-example");
    }
    private static void TourPress(this Button button) => new Microsoft.UI.Xaml.Automation.Peers.ButtonAutomationPeer(button).Invoke();
    private static void TourOpen(this DependencyObject part) => Find<FoldLine>(part).TourPress();

    private static async Task Drag(SidebarView side, ChatSummary chat)
    {
        var physics = Library.Projects.First(p => p.Name == "高一物理");
        var own = "project " + chat.ProjectId;
        side.TourLift(chat.Id);
        Check(!side.TourAim(own), "a chat cannot be dropped on its own project");
        Check(!side.TourAim("memory") && side.TourLight == 0, "nothing lights up where a chat cannot go");
        var lit = true;
        foreach (var key in new[] { "project " + physics.Id, "chat " + Library.ChatsIn(physics).First().Id })
        {
            side.TourAim(key);
            lit &= side.TourOver == physics.Id && side.TourLight == 1;
            await Task.Delay(30);
        }
        Check(lit, "every line of a project counts as the project");
        await Task.Delay(300);
        await Picture("07-drag");
        side.TourLay();

        Library.SetFolded(physics.Id, true);
        await Task.Delay(200);
        side.TourLift(chat.Id);
        side.TourAim("project " + physics.Id);
        await Until(() => !Library.IsFolded(physics.Id), "waiting over a folded project opens it");
        await Task.Delay(200);
        Check(side.TourDrop("project " + physics.Id), "a project takes a chat");
        await Until(() => Library.Chats[chat.Id].ProjectId == physics.Id && Library.Toast is not null, "the chat moves");
        await Task.Delay(300);
        await Picture("08-moved");
        Library.Toast!.Action!();
        await Until(() => Library.Chats[chat.Id].ProjectId == chat.ProjectId, "moving can be undone");
        Library.Hush();
        await Task.Delay(300);
        await Picture("09-undone");
    }

    // Pictures: the window itself and the menus above it, never anything else on the screen.

    private static async Task Picture(string name)
    {
        var main = Microsoft.UI.Win32Interop.GetWindowFromWindowId(Window.AppWindow.Id);
        GetWindowRect(main, out var outer);
        // Without the invisible border for resizing.
        _ = DwmGetWindowAttribute(main, 9, out var frame, Marshal.SizeOf<Frame>());
        var (width, height) = (frame.Right - frame.Left, frame.Bottom - frame.Top);
        var whole = Grab(main, outer.Right - outer.Left, outer.Bottom - outer.Top);
        var picture = new byte[width * height * 4];
        for (var y = 0; y < height; y++)
            Array.Copy(whole, ((y + frame.Top - outer.Top) * (outer.Right - outer.Left) + frame.Left - outer.Left) * 4, picture, y * width * 4, width * 4);
        List<nint> above = [];
        for (var window = GetTopWindow(0); window != 0; window = GetWindow(window, 2))
        {
            GetWindowThreadProcessId(window, out var process);
            if (process == Environment.ProcessId && window != main && IsWindowVisible(window)) above.Add(window);
        }
        above.Reverse();
        foreach (var window in above)
        {
            GetWindowRect(window, out var place);
            var (w, h) = (place.Right - place.Left, place.Bottom - place.Top);
            if (w < 40 || h < 20 || w > 3000) continue;
            var part = Grab(window, w, h);
            for (var y = 0; y < h; y++)
            {
                // Around a menu lies room for its shadow, which comes out black.
                bool Dark(int x) => part[(y * w + x) * 4] + part[(y * w + x) * 4 + 1] + part[(y * w + x) * 4 + 2] < 90;
                var (first, last) = (0, w - 1);
                while (first < w && Dark(first)) first++;
                while (last > first && Dark(last)) last--;
                for (var x = first; x <= last; x++)
                {
                    var (left, top) = (place.Left - frame.Left + x, place.Top - frame.Top + y);
                    if (left < 0 || top < 0 || left >= width || top >= height) continue;
                    var (from, to) = ((y * w + x) * 4, (top * width + left) * 4);
                    Array.Copy(part, from, picture, to, 3);
                }
            }

        }
        for (var i = 3; i < picture.Length; i += 4) picture[i] = 255;
        using var file = File.Create(System.IO.Path.Combine(folder, name + ".png"));
        var encoder = await BitmapEncoder.CreateAsync(BitmapEncoder.PngEncoderId, file.AsRandomAccessStream());
        encoder.SetPixelData(BitmapPixelFormat.Bgra8, BitmapAlphaMode.Ignore, (uint)width, (uint)height, 96, 96, picture);
        await encoder.FlushAsync();
    }
    private static unsafe byte[] Grab(nint window, int width, int height)
    {
        var screen = GetDC(0);
        var memory = CreateCompatibleDC(screen);
        var info = new BitmapInfo { Size = 40, Width = width, Height = -height, Planes = 1, Bits = 32 };
        var bitmap = CreateDIBSection(memory, info, 0, out var bits, 0, 0);
        var before = SelectObject(memory, bitmap);
        PrintWindow(window, memory, 2);
        var pixels = new Span<byte>((void*)bits, width * height * 4).ToArray();
        SelectObject(memory, before);
        DeleteObject(bitmap);
        DeleteDC(memory);
        _ = ReleaseDC(0, screen);
        return pixels;
    }

    private struct Frame { public int Left, Top, Right, Bottom; }
    private struct BitmapInfo { public int Size, Width, Height; public short Planes, Bits; public int Compression, Bytes, X, Y, Used, Important, Colours; }
    [LibraryImport("dwmapi.dll")] private static partial int DwmGetWindowAttribute(nint window, int what, out Frame value, int size);
    [LibraryImport("user32.dll")] private static partial int GetWindowRect(nint window, out Frame frame);
    [LibraryImport("user32.dll")] private static partial int PrintWindow(nint window, nint target, uint flags);
    [LibraryImport("user32.dll")] private static partial nint GetTopWindow(nint window);
    [LibraryImport("user32.dll")] private static partial nint GetWindow(nint window, uint which);
    [LibraryImport("user32.dll")] private static partial uint GetWindowThreadProcessId(nint window, out int process);
    [LibraryImport("user32.dll")][return: MarshalAs(UnmanagedType.Bool)] private static partial bool IsWindowVisible(nint window);
    [LibraryImport("user32.dll")] private static partial nint GetDC(nint window);
    [LibraryImport("user32.dll")] private static partial int ReleaseDC(nint window, nint dc);
    [LibraryImport("gdi32.dll")] private static partial nint CreateCompatibleDC(nint dc);
    [LibraryImport("gdi32.dll")] private static partial nint CreateDIBSection(nint dc, in BitmapInfo info, uint usage, out nint bits, nint section, uint offset);
    [LibraryImport("gdi32.dll")] private static partial nint SelectObject(nint dc, nint thing);
    [LibraryImport("gdi32.dll")] private static partial int DeleteObject(nint thing);
    [LibraryImport("gdi32.dll")] private static partial int DeleteDC(nint dc);
}
#endif
