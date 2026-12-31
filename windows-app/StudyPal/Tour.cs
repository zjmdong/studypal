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
        // A crash in the interface framework hides what went wrong.
        AppDomain.CurrentDomain.FirstChanceException += (_, e) => { if (e.Exception is not (BackendException or OperationCanceledException or IOException or System.Net.Sockets.SocketException)) Console.Error.WriteLine(e.Exception.GetType() + " " + e.Exception.Message + "\n" + new System.Diagnostics.StackTrace(1)); };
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
        // Also what came before a crash.
        Console.Error.WriteLine(what);
    }
    private static async Task Until(Func<bool> done, string what, int seconds = 5)
    {
        for (var i = 0; i < seconds * 20 && !done(); i++) await Task.Delay(50);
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
        // The folder has storage of the web interface in it.
        if (Environment.GetEnvironmentVariable("STUDYPAL_TOUR_PART") == "import")
        {
            await Until(() => Library.Loaded && Library.Chats.ContainsKey("old-1"), "old conversations are taken over");
            Check(App.Settings.Theme == "dark" && App.Settings.Nickname == "同学299", "old settings are taken over");
            Library.Open("old-1");
            await Until(() => Library.Current.Id == "old-1", "an old conversation opens");
            await Task.Delay(700);
            await Picture("60-imported");
            await App.Dialog.Open(SettingsPage.Chat);
            await Task.Delay(700);
            await Picture("61-imported-settings");
            return;
        }
        App.Settings.Theme = "light";
        await Until(() => Library.Loaded, "the backend answers");
        await Task.Delay(500);
        await Picture("01-home-light");
        if (Environment.GetEnvironmentVariable("STUDYPAL_TOUR_PART") == "settings")
        {
            using var service = new FakeService();
            App.Settings.SetApi("chat", new(service.Origin + "/inference/go", "deepseek-v4.1-flash"));
            await Settings(root, service);
            return;
        }

        if (Environment.GetEnvironmentVariable("STUDYPAL_TOUR_PART") == "sizes")
        {
            await Sizes(root);
            return;
        }
        if (Environment.GetEnvironmentVariable("STUDYPAL_TOUR_PART") == "update")
        {
            await Update(root);
            return;
        }
        if (Environment.GetEnvironmentVariable("STUDYPAL_TOUR_PART") == "speed")
        {
            await Speed(root);
            return;
        }
        if (Environment.GetEnvironmentVariable("STUDYPAL_TOUR_PART") == "wave")
        {
            await Waves(root);
            return;
        }
        if (Environment.GetEnvironmentVariable("STUDYPAL_TOUR_PART") == "boards")
        {
            await Boards(root);
            return;
        }
        if (Environment.GetEnvironmentVariable("STUDYPAL_TOUR_PART") == "live")
        {
            await Live(root);
            return;
        }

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

        await Slide(root);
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

        await Drag(side, extremes);

        side.TourSearch("数列");
        await Task.Delay(400);
        Check(side.TourKeys.SequenceEqual(new[] { "chat " + Named("数列求和的错位相减").Id }), "search finds a conversation");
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
        _ = Dialogs.Settings(SettingsPage.Voice);
        await Task.Delay(600);
        await Picture("17-settings-english");
        App.Dialog.Close();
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
        await App.Dialog.Open(SettingsPage.Api);
        await Task.Delay(600);
        await Picture("62-settings-smallest");
        App.Dialog.Close();
        await Task.Delay(200);
        Window.PaneOpen = false;
        await Until(() => !Window.TourSliding, "the sidebar goes");
        await Task.Delay(200);
        await Picture("19-without-sidebar");
        // The colours of high contrast without touching the system's setting.
        Palette.Apply(false, true);
        await Task.Delay(200);
        Check(Palette.Ink.Color == Palette.Secondary.Color, "high contrast uses the colours of the system");
        Palette.Apply(false, false);
    }

    /// The sidebar goes and comes. Nothing may jump when the movement begins or ends.
    private static async Task Slide(FrameworkElement root)
    {
        if (Motion.Calm) return;
        var text = Find<MessageView>(root);
        double Left() => text.TransformToVisual(root).TransformPoint(new(0, 0)).X;
        foreach (var open in new[] { false, true })
        {
            var (before, name) = (Left(), open ? "comes" : "goes");
            Window.PaneOpen = open;
            foreach (var at in new[] { 0, 90, 130, 259 })
            {
                Window.TourHold(at);
                await Task.Delay(150);
                if (at == 0) Check(Math.Abs(Left() - before) < 1.5, $"nothing jumps when the sidebar {name} ({before:0.0}, {Left():0.0})");
                Check(Window.TourShade == 0, $"the page stays as light as it is ({Window.TourShade:0.00})");
                before = Left();
                await Picture($"70-sidebar-{name}-{at}");
            }
            Window.TourGo();
            await Until(() => !Window.TourSliding, "the movement ends");
            await Task.Delay(100);
            Check(Math.Abs(Left() - before) < 1.5, $"nothing jumps when it is there ({before:0.0}, {Left():0.0})");
        }
        // Turned round on the way.
        Window.PaneOpen = false;
        await Task.Delay(120);
        var middle = Left();
        Window.PaneOpen = true;
        Check(Math.Abs(Left() - middle) < 40, $"it can turn round ({middle:0.0}, {Left():0.0})");
        await Until(() => !Window.TourSliding, "and ends open");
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
        // Where the knob really is, while the pointer goes slowly from one end to the other.
        var thumb = All<Microsoft.UI.Xaml.Controls.Primitives.Thumb>(slider).First(part => part.ActualWidth > 0);
        slider.TourPress(0.02);
        for (var i = 0; i < 70; i++)
        {
            slider.TourMove(Math.Min(1, 0.02 + i / 50.0));
            path.Add(thumb.TransformToVisual(slider).TransformPoint(new(0, 0)).X);
            await Task.Delay(16);
        }
        slider.TourRelease();
        // A spring may pass its level by a hair.
        var back = path.Zip(path.Skip(1), (one, next) => one - next).Max();
        Check(path.Distinct().Count() > 12 && back < 2 && slider.Knob.Value == slider.Knob.Maximum || Motion.Calm, $"the knob glides and never jumps back ({path.Distinct().Count()} places, back {back:0.0})");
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
        await Settings(root, service);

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
    /// Every page, and what saves itself there.
    private static async Task Settings(FrameworkElement root, FakeService service)
    {
        var dialog = App.Dialog;
        var view = Find<SettingsView>(root);
        T Named<T>(string name) where T : DependencyObject => Find<T>(view, part => Microsoft.UI.Xaml.Automation.AutomationProperties.GetName(part) == name
            || Microsoft.UI.Xaml.Automation.AutomationProperties.GetLabeledBy(part) is TextBlock label && label.Text == name);
        await dialog.Open();
        await Task.Delay(700);
        await Picture("33-settings-general");
        Named<ComboBox>("外观").SelectedIndex = 2;
        await Until(() => App.Settings.Theme == "dark" && dialog.Saved && dialog.Note.Length > 0, "a choice is applied at once");
        await Task.Delay(300);
        await Picture("41-settings-dark");
        Named<ComboBox>("外观").SelectedIndex = 1;
        Named<TextBox>("本地昵称").Text = "小明";
        await Until(() => App.Settings.Nickname == "小明" && dialog.Saved && All<TextBlock>(Find<SidebarView>(root)).Any(text => text.Text == "小明"), "typing is saved by itself");
        Named<ComboBox>("画面范围").SelectedIndex = 1;
        await Until(() => App.Settings.All["viewMode"] == "whole" && dialog.Saved, "the view is saved");
        view.Scroll.ChangeView(null, 10_000, null, true);
        await Task.Delay(300);
        await Picture("42-settings-devices");

        dialog.Show(SettingsPage.Chat);
        await Until(() => dialog.FullPrompt.Length > 0, "the full prompt is shown");
        await Task.Delay(300);
        await Picture("43-settings-chat");
        var naming = Dialogs.NewProfile();
        await Task.Delay(600);
        await Picture("44-settings-new-profile");
        Dialogs.TourDialog!.Hide();
        await naming;
        dialog.AddProfile("我的老师");
        Named<TextBox>("系统提示词").Text = "只用提问\n来引导。";
        await Until(() => dialog.FullPrompt.Contains("只用提问\n来引导。") && App.Settings.All.Profiles[^1].Prompt == "只用提问\n来引导。", "a new profile is used and saved");
        Named<TextBox>("系统提示词").Text = "";
        await Until(() => dialog.Wrong, "an empty prompt is refused");
        await Task.Delay(400);
        await Picture("45-settings-wrong");
        Named<TextBox>("系统提示词").Text = "只提问";
        await Until(() => dialog.Saved && !dialog.Wrong, "until it is right");
        var deleting = dialog.DeleteProfile();
        await Task.Delay(600);
        await Picture("46-settings-delete");
        Dialogs.TourDialog!.Hide();
        await deleting;
        Check(dialog.Values.Profiles.Count == App.Settings.Builtin.Count + 1, "a profile is only deleted after a yes");

        dialog.Show(SettingsPage.Voice);
        await Task.Delay(300);
        await Picture("47-settings-voice");
        Named<Slider>("语速").Value = 1.3;
        await Until(() => App.Settings.Rate == 1.3, "the speed is saved");
        Named<TextBox>("自定义唤醒词").Text = "㐀㐁";
        await Until(() => dialog.Wrong, "an unknown wake word is refused");
        Named<TextBox>("自定义唤醒词").Text = "小星星";
        await Until(() => dialog.Values["customWake"] == "小星星", "a wake word can be typed");
        dialog.Save();
        await Until(() => Dialogs.TourDialog is not null, "a new wake word asks for training");
        await Task.Delay(500);
        await Picture("48-settings-ask-training");
        Dialogs.TourDialog!.Hide();
        await Task.Delay(400);
        dialog.SetCustomWake("");
        // Never the microphone of this computer.
        if (Identity.TestFolder is not null && Environment.GetEnvironmentVariable("STUDYPAL_TEST_WAV") is { Length: > 0 }) await Train(dialog);

        dialog.Show(SettingsPage.Api);
        await Until(() => dialog.GoModels.Count == 3, "the models of the service are listed");
        await Task.Delay(300);
        await Picture("49-settings-api");
        await dialog.Test();
        Check(dialog.ApiFeedback == "服务已响应，连接成功。", "the service can be tested");
        dialog.SetService("tts");
        await Task.Delay(300);
        await Picture("50-settings-speech");
        dialog.SetProvider("compatible");
        await Task.Delay(300);
        await Picture("51-settings-speech-own");
        dialog.SetProvider("deepseek");
        dialog.Show(SettingsPage.Storage);
        await Task.Delay(300);
        await Picture("52-settings-storage");
        Named<ComboBox>("最多占用").SelectedIndex = 1;
        await Until(() => App.Tutor.Space.Stats?.Limit == 5e9, "the limit is saved");
        dialog.Show(SettingsPage.Updates);
        await Task.Delay(300);
        await Picture("53-settings-updates");
        dialog.Show(SettingsPage.About);
        await Task.Delay(300);
        await Picture("54-settings-about");
        dialog.Set("language", "en");
        await Task.Delay(500);
        await Picture("55-settings-about-english");
        dialog.Set("language", "zh-CN");
        await Until(() => dialog.Saved, "everything is saved");
        dialog.Close();
        await Task.Delay(300);
        Check(!Dialogs.Open && view.Visibility == Visibility.Collapsed, "the settings close");
        App.Settings.SetApi("chat", new(service.Origin + "/inference/go", "deepseek-v4.1-flash"));
    }
    private static async Task Train(SettingsDraft dialog)
    {
        await dialog.Train();
        // The recording plays as fast as a person speaks.
        await Until(() => dialog.Training?.Step >= 2, "a training hears the word", 12);
        await Task.Delay(200);
        await Picture("56-training");
        var heard = "";
        for (var i = 0; i < 1200 && dialog.Training is { } now; i++)
        {
            if (heard != now.Step + now.Guide) Console.Error.WriteLine(heard = now.Step + now.Guide);
            await Task.Delay(50);
        }
        Console.Error.WriteLine("training closed");
        Check(dialog.Training is null && dialog.IsTrained, "the word is trained: " + dialog.WakeNote);
        await Task.Delay(300);
        await Picture("57-trained");
    }
    /// A whole live session with a recorded desk and voice: the real capture process, a service on this
    /// computer. Never the camera and microphone of this computer.
    private static async Task Live(FrameworkElement root)
    {
        if (new[] { "STUDYPAL_TEST_WAV", "STUDYPAL_TEST_FOLLOW_WAV", "STUDYPAL_TEST_VIDEO" }.Any(name => !File.Exists(Environment.GetEnvironmentVariable(name))))
        {
            Check(false, "a live session needs recorded material");
            return;
        }
        using var service = new FakeService();
        var (tutor, study) = (App.Tutor, App.Tutor.Study);
        void EndFits(string where)
        {
            var panel = Find<StudyPanel>(root);
            var end = Find<Button>(panel, button => Microsoft.UI.Xaml.Automation.AutomationProperties.GetName(button) == Language.Tr("结束学习"));
            var right = end.TransformToVisual(panel).TransformPoint(new(end.ActualWidth, 0)).X;
            Check(right <= panel.ActualWidth - 8, $"the button that ends is whole {where}: {right:0} of {panel.ActualWidth:0}");
        }
        async Task Long(Func<bool> done, string what)
        {
            for (var i = 0; i < 600 && !done(); i++) await Task.Delay(50);
            Check(done(), what);
        }
        void Happen(string json) => study.Receive(System.Text.Json.Nodes.JsonNode.Parse($$"""{"session":{{study.Session}},"turn":0,{{json}}}"""));
        App.Settings.SetApi("chat", new(service.Origin + "/inference/go", "deepseek-v4.1-flash"));
        App.Settings.SetApi("asr", new(service.Origin + "/v1", "ears", "compatible"));
        App.Settings.SetApi("tts", new(service.Origin + "/v1", "voice", "compatible"));
        var prefs = App.Settings.All.Copy();
        (prefs.Json["volume"], prefs.Json["followUp"]) = (0, true);
        App.Settings.Replace(prefs);
        await Until(() => tutor.Models.Models.Count == 3, "the models are listed");
        All<Button>(Find<ChatView>(root)).First(b => Microsoft.UI.Xaml.Automation.AutomationProperties.GetName(b) == "开始学习").TourPress();
        Check(study.Live && Library.Current.Title == "纸上学习", "the session begins");
        await Task.Delay(150);
        await Picture("80-opening");
        var view = Find<ChatView>(root);
        await Long(() => study.Camera.IsOn && study.Microphone.IsOn, "camera and microphone are on");
        await Long(() => view.Panel!.Finder.Shown.Width > 0, "the page is shown");
        await Long(() => study.Listening, "it hears its name");
        await Task.Delay(700);
        await Picture("81-listening");
        await Long(() => Library.Current.Messages.Count > 0, "the question is understood");
        var question = Library.Current.Messages[0];
        Check(question.Text == "这一步怎么来的" && question.Body.At("attachments").Items().First().At("camera").Flag() == true, "the page belongs to the question");
        await Long(() => tutor.Speaking, "the answer is read aloud");
        var (shown, place) = (view.Panel!.Finder.Shown, view.Panel.Finder.ActualWidth * root.XamlRoot.RasterizationScale);
        Check(shown.Width >= Math.Min(place, 800) - 1, $"the picture is as fine as its place ({shown} for {place}, camera {study.Mode})");
        await Long(() => !tutor.Pending, "the answer is complete");
        await Task.Delay(300);
        await Picture("82-answer");
        await Long(() => study.Listening, "it listens for a follow-up");
        await Long(() => Library.Current.Messages.Count >= 4 && !tutor.Pending && !tutor.Speaking, "the follow-up is answered");
        log.AppendLine("timing " + Json.Write(Library.Current.Messages[1].Body.At("timing")));

        prefs = App.Settings.All.Copy();
        prefs.Json["followUp"] = false;
        App.Settings.Replace(prefs);
        view.Field.Field.Text = "慢慢说一遍";
        await Until(() => tutor.CanSend, "a question can be typed");
        tutor.Send();
        await Long(() => tutor.Reply?.Text.Length > 0, "a typed question is answered");
        Check(Library.Current.Messages[4].Body.At("attachments").Items().Any(), "with the page");
        Check(tutor.Draft.IsEmpty, "the field is empty again");
        tutor.Stop();
        await Task.Delay(800);
        Check(!tutor.Pending && tutor.Status == "已停止回答，可以继续提问", "nothing arrives after stopping");
        study.Listen();
        await Long(() => study.Listening, "asked by hand");
        Check(All<ListenLayer>(root).Any(), "the field shows that it listens");
        study.FinishListening();
        Check(tutor.Status == "正在转写", "it can be told to stop listening");
        // The service on this computer hears the same words in everything.
        await Long(() => !tutor.Pending && !tutor.Speaking && tutor.Status != "正在转写", "and goes on");
        log.AppendLine("after listening by hand: " + tutor.Status);

        // The divider, and the place it is kept at.
        var before = view.Panel!.ActualWidth;
        view.Divider!.TourDrag(-120);
        await Task.Delay(300);
        Check(Math.Abs(before - 120 - view.Panel.ActualWidth) < 2 && App.Store["cameraShare"].Number() < 0.56, $"the divider moves ({before} to {view.Panel.ActualWidth})");
        Window.PaneOpen = false;
        await Task.Delay(130);
        Check(Window.TourSliding && view.ActualWidth > 0 || Motion.Calm, "the sidebar is on its way");
        await Until(() => !Window.TourSliding, "the sidebar goes");
        await Task.Delay(400);
        await Picture("83-wide");
        Window.PaneOpen = true;
        await Until(() => !Window.TourSliding, "the sidebar comes");

        // Another page of the app: the session goes on, without a picture.
        Library.Board = Board.Memory;
        await Task.Delay(400);
        Check(study.Live && study.Camera.IsOn, "looking elsewhere does not end the session");
        Library.Board = Board.Chat;
        await Until(() => All<ChatView>(root).Any(v => v != view), "the conversation is back");
        view = Find<ChatView>(root);
        await Long(() => view.Panel?.Finder.Shown.Width > 0, "the page is shown again");

        // What showing the picture costs, without the capture process.
        using (var self = System.Diagnostics.Process.GetCurrentProcess())
        {
            var used = self.TotalProcessorTime;
            await Task.Delay(3000);
            self.Refresh();
            log.AppendLine($"while live: {(self.TotalProcessorTime - used).TotalMilliseconds / 30:0.0} % of one core, {self.PrivateMemorySize64 >> 20} MB private bytes");
        }
        study.Set(Device.Camera, false);
        await Until(() => study.Camera.State == SlotState.Off, "the camera can be switched off");
        await Task.Delay(300);
        await Picture("84-camera-off");
        study.ShowExample();
        await Until(() => study.Example, "the example is shown");
        await Task.Delay(300);
        await Picture("85-example");
        study.Set(Device.Microphone, false);
        await Until(() => study.Microphone.State == SlotState.Off, "the microphone can be switched off");
        await Task.Delay(200);
        study.ToggleReadAloud();
        study.TogglePointing();
        await Task.Delay(300);
        await Picture("86-all-off");
        study.ToggleReadAloud();
        study.TogglePointing();
        // What went wrong with a device, as if it did.
        study.Denied = _ => true;
        Happen("""
            "kind":"camera_error","data":{"message":"x"}
            """);
        Happen("""
            "kind":"mic_error","data":{"message":"x"}
            """);
        await Task.Delay(400);
        await Picture("87-denied");
        study.Denied = _ => false;
        App.Settings.Theme = "dark";
        await Task.Delay(300);
        await Picture("88-denied-dark");
        study.Set(Device.Camera, true);
        study.Set(Device.Microphone, true);
        await Long(() => study.Camera.IsOn && study.Microphone.IsOn, "both come back");

        // Saved settings reach the session once the settings are closed.
        var session = study.Session;
        await App.Dialog.Open(SettingsPage.Voice);
        App.Dialog.Set("preferences", "简短一点");
        await Until(() => App.Dialog.Saved, "a setting is saved");
        Check(study.Session == session, "the session waits for the settings to close");
        App.Dialog.Close();
        await Long(() => study.Session != session && study.Camera.IsOn && study.Microphone.IsOn, "then it starts again");
        var back = await study.Pause();
        Check(study.Live && study.Camera.IsWaiting, "a training gets the microphone");
        back();
        await Long(() => study.Camera.IsOn && study.Microphone.IsOn && view.Panel!.Finder.Shown.Width > 0, "and gives it back");

        // Thinking slows it down.
        await tutor.Models.Save(effort: "high");
        view.Field.Field.Text = "认真想一想";
        await Until(() => tutor.CanSend, "the next question");
        tutor.Send();
        await Long(() => tutor.Models.ShowsSlow, "it warns about thinking");
        await Task.Delay(400);
        await Picture("89-slow-dark");
        tutor.Models.AnswerSlow(mute: false);
        await tutor.Models.Save(effort: "none");
        tutor.Stop();

        App.Settings.Theme = "light";
        var scale = root.XamlRoot.RasterizationScale;
        var usual = Window.AppWindow.Size;
        Window.AppWindow.Resize(new((int)(760 * scale), (int)(560 * scale)));
        await Task.Delay(900);
        await Picture("90-small");
        EndFits("in a small window");
        study.Denied = _ => true;
        Happen("""
            "kind":"camera_error","data":{"message":"x"}
            """);
        await Task.Delay(400);
        await Picture("91-small-denied");
        study.Denied = _ => false;
        App.Settings.Language = "en";
        await Task.Delay(900);
        Check(study.Live && All<StudyPanel>(root).Count() == 1, "another language does not end the session");
        await Picture("91b-small-english");
        Window.AppWindow.Resize(usual);
        await Task.Delay(700);
        await Picture("91c-english");
        EndFits("in English");
        App.Settings.Language = "zh-CN";
        await Task.Delay(500);
        study.Set(Device.Camera, true);
        await Long(() => study.Camera.IsOn, "the camera is on again");

        // A capture process that dies ends the session with a message.
        foreach (var process in System.Diagnostics.Process.GetProcessesByName("studypal").Where(p => Parent(p) == Environment.ProcessId)) process.Kill();
        await Long(() => !study.Live, "a lost capture process ends the session");
        Check(tutor.Failed && tutor.Status.Length > 0, "and says why: " + tutor.Status);
        await Task.Delay(400);
        await Picture("92-lost");
        study.Begin();
        await Long(() => study.Camera.IsOn && study.Microphone.IsOn, "a new session starts");
        study.End();
        Check(Library.Current.Messages[^1].Text.StartsWith("实时学习已结束"), "the end is written down");
        await Task.Delay(400);
        await Picture("93-ended");
        var chat = Library.Current.Id;
        await Library.Work.Idle();
        Library.NewChat();
        Library.Open(chat);
        await Until(() => Library.Current.Id == chat && Library.Current.Messages.Count > 4, "it is read back");
        var photo = await App.Backend.Attachment(chat, Library.Current.Messages[0].Body.At("attachments").Items().First().At("id").Text()!, thumbnail: false);
        Check(photo is { Images.Count: 1, Camera: true }, "the photo is stored");
    }
    /// The field turns into a waveform however the session was reached.
    private static async Task Waves(FrameworkElement root)
    {
        using var service = new FakeService();
        var (tutor, study) = (App.Tutor, App.Tutor.Study);
        App.Settings.SetApi("chat", new(service.Origin + "/inference/go", "deepseek-v4.1-flash"));
        App.Settings.SetApi("asr", new(service.Origin + "/v1", "ears", "compatible"));
        App.Settings.SetApi("tts", new(service.Origin + "/v1", "voice", "compatible"));
        await Until(() => tutor.Models.Models.Count == 3, "the models are listed");
        var turn = 1000;
        async Task Wave(string how, string wake = "zh")
        {
            study.Receive(System.Text.Json.Nodes.JsonNode.Parse($$"""{"session":{{study.Session}},"turn":{{++turn}},"kind":"listening","data":{"wake":"{{wake}}"} }"""));
            await Task.Delay(250);
            var layers = All<ListenLayer>(root).ToList();
            Check(study.Listening && layers.Count == 1 && layers[0].ActualHeight > 0, $"a wave {how} (listening {study.Listening}, layers {layers.Count})");
            study.Receive(System.Text.Json.Nodes.JsonNode.Parse($$"""{"session":{{study.Session}},"turn":{{turn}},"kind":"empty","data":{} }"""));
            await Task.Delay(150);
            Check(!All<ListenLayer>(root).Any(), "and it goes again");
        }
        async Task Begin()
        {
            study.Begin();
            for (var i = 0; i < 300 && !(study.Camera.IsOn && study.Microphone.IsOn); i++) await Task.Delay(50);
            study.Set(Device.Microphone, false);
            for (var i = 0; i < 100 && study.Microphone.State != SlotState.Off; i++) await Task.Delay(50);
        }
        await Begin();
        await Wave("from the greeting");
        await Wave("after pointing", "gesture");
        await Wave("asked by hand", "manual");
        Library.Board = Board.Memory;
        await Task.Delay(300);
        Library.Board = Board.Chat;
        await Task.Delay(300);
        await Wave("after another page");
        await App.Dialog.Open(SettingsPage.General);
        await Task.Delay(400);
        App.Dialog.Close();
        await Task.Delay(400);
        await Wave("after the settings");
        study.End();
        await Task.Delay(300);
        await Begin();
        await Wave("in a second session");
        study.End();
        Library.NewChat();
        await Task.Delay(400);
        // Typed first, then the camera.
        tutor.Draft.Text = "先打字问";
        tutor.Send();
        for (var i = 0; i < 300 && (tutor.Pending || tutor.Speaking || Library.Current.Messages.Count < 2); i++) await Task.Delay(50);
        await Begin();
        await Wave("in a conversation that was typed");
        study.End();
        var chat = Library.Current.Id;
        Library.NewChat();
        await Task.Delay(300);
        Library.Open(chat);
        await Task.Delay(500);
        await Begin();
        await Wave("in a conversation that was opened");
        study.End();
    }
    private static int Parent(System.Diagnostics.Process process)
    {
        var facts = new nint[6];
        try { return NtQueryInformationProcess(process.Handle, 0, facts, facts.Length * nint.Size, 0) == 0 ? (int)facts[5] : 0; }
        catch (Exception) { return 0; }
    }
    [LibraryImport("ntdll.dll")] private static partial int NtQueryInformationProcess(nint process, int kind, [Out] nint[] facts, int size, nint used);
    private static void TourPress(this Button button) => new Microsoft.UI.Xaml.Automation.Peers.ButtonAutomationPeer(button).Invoke();
    private static void TourOpen(this DependencyObject part) => Find<FoldLine>(part).TourPress();

    private static async Task Drag(SidebarView side, ChatSummary chat)
    {
        var physics = Library.Projects.First(p => p.Name == "高一物理");
        var own = "project " + chat.ProjectId;
        side.TourLift(chat.Id);
        Check(!side.TourAim(own), "a chat cannot be dropped on its own project");
        Check(!side.TourAimBelow() && side.TourLight == 0, "nothing lights up where a chat cannot go");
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
