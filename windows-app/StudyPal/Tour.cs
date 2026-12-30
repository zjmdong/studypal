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
        App.Settings.Theme = "light";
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
