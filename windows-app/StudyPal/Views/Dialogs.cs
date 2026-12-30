using System.Text.Json.Nodes;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using static StudyPal.Language;

namespace StudyPal;

/// Every dialog opens inside the main window, one at a time.
static class Dialogs
{
    private static Library Library => App.Library;
    private static ContentDialog? current;
    public static bool Open => current is not null;

    private static async Task<ContentDialogResult> Show(ContentDialog dialog)
    {
        if (Open) return ContentDialogResult.None;
        current = dialog;
        var root = (FrameworkElement)App.Window.Content;
        (dialog.XamlRoot, dialog.RequestedTheme) = (root.XamlRoot, root.RequestedTheme);
        // The brand colour marks the one main action.
        dialog.Style = (Style)Application.Current.Resources["DefaultContentDialogStyle"];
        try { return await dialog.ShowAsync(); }
        finally { current = null; }
    }

    // Names

    public static Task NewProject(string? moving = null) => Name("新建项目", "", 40, name => Library.CreateProject(name, moving));
    public static Task Name(Project project) => Name("重命名项目", project.Name, 40, name => Library.RenameProject(project.Id, name));
    public static Task Name(ChatSummary chat) => Name("重命名对话", Library.Title(chat), 80, name => Library.Rename(chat.Id, name));

    /// `save` returns what went wrong, or null.
    private static async Task Name(string title, string initial, int limit, Func<string, Task<string?>> save)
    {
        var name = new TextBox { Text = initial, MaxLength = limit };
        var problem = new TextBlock { Foreground = Palette.Wrong, TextWrapping = TextWrapping.Wrap, Visibility = Visibility.Collapsed };
        AutomationProperties.SetName(name, Tr(title));
        AutomationProperties.SetLiveSetting(problem, Microsoft.UI.Xaml.Automation.Peers.AutomationLiveSetting.Assertive);
        var dialog = new ContentDialog
        {
            Title = Tr(title), Content = new StackPanel { Spacing = 8, Width = 320, Children = { name, problem } },
            PrimaryButtonText = Tr("保存"), CloseButtonText = Tr("取消"), DefaultButton = ContentDialogButton.Primary,
        };
        dialog.Opened += (_, _) => name.SelectAll();
        dialog.PrimaryButtonClick += async (_, e) =>
        {
            var wait = e.GetDeferral();
            dialog.IsPrimaryButtonEnabled = false;
            var value = name.Text.Trim();
            var error = value.Length == 0 ? "请输入名称。" : await save(value);
            e.Cancel = error is not null;
            problem.Text = error is null ? "" : UiError(error);
            problem.Visibility = error is null ? Visibility.Collapsed : Visibility.Visible;
            dialog.IsPrimaryButtonEnabled = true;
            wait.Complete();
        };
        await Show(dialog);
    }

    public static async Task Move(string chat)
    {
        if (!Library.Chats.TryGetValue(chat, out var summary)) return;
        var from = Library.Owner(summary)?.Id;
        var projects = Library.Projects.Where(p => !p.Archived).ToList();
        var choices = new RadioButtons { SelectedIndex = projects.FindIndex(p => p.Id == from) };
        foreach (var project in projects) choices.Items.Add(Library.Name(project) + (project.Id == from ? "  ·  " + Tr("现在在这里") : ""));
        choices.SelectedIndex = projects.FindIndex(p => p.Id == from);
        var dialog = new ContentDialog
        {
            Title = Tr("移到哪个项目？"), Content = new ScrollViewer { Content = choices, MaxHeight = 280, MinWidth = 320 },
            PrimaryButtonText = Tr("移动"), SecondaryButtonText = Tr("新建项目"), CloseButtonText = Tr("取消"), DefaultButton = ContentDialogButton.Primary,
        };
        switch (await Show(dialog))
        {
            case ContentDialogResult.Primary when choices.SelectedIndex >= 0: await Library.Move(chat, projects[choices.SelectedIndex].Id); break;
            case ContentDialogResult.Secondary: await NewProject(chat); break;
        }
    }

    // About a conversation

    public static Task Timing(JsonNode? timing)
    {
        var rows = new[] { ("end", "句尾判定"), ("caption", "首条字幕"), ("voice", "预计起声"), ("total", "生成完成") }
            .Where(p => timing.At(p.Item1).Number() is not null).Select(p => (Tr(p.Item2), Math.Round(timing.At(p.Item1).Number()!.Value) + " ms")).ToList();
        return Show(new ContentDialog { Title = Tr("回复耗时"), CloseButtonText = Tr("关闭"), Content = rows.Count == 0 ? Parts.Text(Tr("此回复没有耗时记录"), ink: Palette.Secondary) : Parts.Facts(rows) });
    }
    public static Task Show(FileData file)
    {
        var page = new StackPanel { Spacing = 12, Padding = new(0, 0, 14, 0) };
        foreach (var (address, i) in file.Images.Select((address, i) => (address, i)))
            if (Pictures.Show(address) is { } picture) page.Children.Add(new Border { CornerRadius = new(6), Child = new Image { Source = picture, Stretch = Stretch.Uniform }.Named($"{file.Name} {i + 1}", tip: false) });
        var note = file.PendingPdf == true ? Tr("PDF 已就绪，发送后可预览") : file.Preview is { } preview ? Tr("第 {page} 页预览，共 {total} 页", ("page", preview.Page), ("total", preview.Total)) : file.Text;
        if (note.Length > 0)
        {
            var text = Parts.Text(note, 13);
            text.IsTextSelectionEnabled = true;
            if (file.Text.Length > 0 && file.PendingPdf != true) text.FontFamily = new("Cascadia Mono, Consolas, Microsoft YaHei UI");
            page.Children.Add(text);
        }
        var dialog = new ContentDialog { Title = Parts.Line(file.Name, 20, strong: true), CloseButtonText = Tr("关闭"), Content = new ScrollViewer { Content = page, Width = 660, MaxHeight = 480 } };
        dialog.Resources["ContentDialogMaxWidth"] = 760.0;
        return Show(dialog);
    }

    /// Lists what cleaning would delete, and asks.
    public static async Task<bool> Clean(CleanQuestion question)
    {
        // Another dialog may be open, such as the one that led here.
        while (Open) await Task.Delay(100);
        var page = new StackPanel { Spacing = 12, Width = 400 };
        if (question.Note.Length > 0) page.Children.Add(Parts.Text(Tr(question.Note), ink: Palette.Wrong));
        page.Children.Add(Parts.Text(Tr(question.Bytes > 0 ? "会按下面的顺序删，腾出空间就停。" : "没有可以清理的旧文件。")));
        foreach (var group in question.Groups.Where(group => group.Count > 0))
        {
            var (name, note) = group.Reason switch { "camera" => ("学习时拍的画面", "最早的 {n} 张"), "unused" => ("7 天没用过的文件", "{n} 个，最久没用的先删"), _ => (group.Reason, "{n}") };
            var row = Parts.Columns(12, Parts.Rest, GridLength.Auto);
            row.Children.Add(new StackPanel { Children = { Parts.Text(Tr(name), strong: true), Parts.Text(Tr(note, ("n", Numbers.Grouped(group.Count))), 12, Palette.Secondary) } });
            row.Children.Add(Parts.Line(Numbers.Bytes(group.Bytes)).At(1));
            page.Children.Add(row);
        }
        if (question.Bytes > 0) page.Children.Add(Parts.Text(Tr("你自己发的文件，最近 7 天用过的都会留下。对话文字和记忆也不会删。删掉的文件无法恢复。"), ink: Palette.Secondary));
        if (!question.Enough)
            page.Children.Add(Parts.Text(question.Smaller ? Tr("清理后还有 {size}，对这个上限来说还是太满。可以先自己删一些文件，或者选大一点的上限。", ("size", Numbers.Bytes(question.Remaining))) : Tr("清理后空间还是不够。可以自己再删一些文件，或者调大上限。")));
        if (!question.Smaller && question.Needed) page.Children.Add(Parts.Text(Tr("不清理也不调大上限的话，就不能再添加附件。")));
        var dialog = new ContentDialog { Title = Tr(question.Smaller ? "新的上限放不下，要清理吗？" : question.Needed ? "空间满了，要清理吗？" : "清理旧文件？"), Content = page, CloseButtonText = Tr("以后再说") };
        if (question.Bytes > 0 && (question.Enough || !question.Smaller)) dialog.PrimaryButtonText = Tr("清理 {size}", ("size", Numbers.Bytes(question.Bytes)));
        return await Show(dialog) == ContentDialogResult.Primary;
    }

    // Settings. The other pages come with the next stage. These are what a conversation needs.

    public static async Task Settings()
    {
        var settings = App.Settings;
        var saved = new TextBlock { Text = Tr("已保存"), Foreground = Palette.Secondary, Opacity = 0, OpacityTransition = new() { Duration = TimeSpan.FromMilliseconds(250) } };
        var fade = App.Window.DispatcherQueue.CreateTimer();
        (fade.Interval, fade.IsRepeating) = (TimeSpan.FromSeconds(1.6), false);
        fade.Tick += (_, _) => saved.Opacity = 0;
        var dialog = new ContentDialog();
        var page = new StackPanel { Spacing = 14, MinWidth = 360 };
        Fill();
        dialog.Content = new ScrollViewer { Content = page, Padding = new(0, 0, 16, 0), MaxHeight = 520 };
        await Show(dialog);

        // The language changes the dialog itself too.
        void Fill()
        {
            (dialog.Title, dialog.CloseButtonText) = (Tr("设置"), Tr("关闭"));
            saved.Text = Tr("已保存");
            page.Children.Clear();
            Choice("界面语言", settings.Language, [("zh-CN", "简体中文"), ("en", "English")], value => settings.Language = value);
            Choice("外观", settings.Theme, [("system", Tr("跟随系统")), ("light", Tr("浅色")), ("dark", Tr("深色"))], value =>
            {
                settings.Theme = value;
                dialog.RequestedTheme = ((FrameworkElement)App.Window.Content).RequestedTheme;
            });
            Service();
            page.Children.Add(saved);
        }
        void Saved()
        {
            saved.Opacity = 1;
            fade.Start();
        }
        void Service()
        {
            page.Children.Add(Parts.Text(Tr("对话模型"), 15, strong: true));
            var api = settings.Api("chat");
            var url = new TextBox { Header = Tr("请求地址（也可填写 Base URL）"), Text = api.Url, PlaceholderText = Preferences.Official };
            var model = new TextBox { Header = Tr("模型名称"), Text = api.Model, PlaceholderText = Tr("服务的模型标识") };
            var key = new PasswordBox { Header = "API Key", PlaceholderText = Tr("输入 API Key") };
            var answer = Parts.Text("", 13, Palette.Secondary);
            AutomationProperties.SetLiveSetting(answer, Microsoft.UI.Xaml.Automation.Peers.AutomationLiveSetting.Polite);
            var test = new Button { Content = Tr("测试连接") };
            var speak = new ToggleSwitch { Header = Tr("朗读文字聊天回复"), IsOn = settings.Speak, OnContent = "", OffContent = "" };
            speak.Toggled += (_, _) =>
            {
                settings.Speak = speak.IsOn;
                Saved();
            };
            var typing = App.Window.DispatcherQueue.CreateTimer();
            (typing.Interval, typing.IsRepeating) = (TimeSpan.FromSeconds(0.9), false);
            var stored = "";
            ShowKey();
            url.TextChanged += (_, _) =>
            {
                if (url.Text.Trim() == settings.Api("chat").Url) return;
                // A key belongs to its address.
                (key.Password, stored) = ("", "");
                typing.Start();
            };
            url.LostFocus += (_, _) => ShowKey();
            model.TextChanged += (_, _) => typing.Start();
            key.PasswordChanged += (_, _) => typing.Start();
            typing.Tick += async (_, _) => await Save();
            dialog.Closing += async (_, _) => await Save();
            test.Click += async (_, _) =>
            {
                answer.Text = Tr("正在连接…");
                if (await Save() is { } problem)
                {
                    answer.Text = problem;
                    return;
                }
                try
                {
                    await App.Backend.CheckService(settings.Options(new Dictionary<string, string> { ["chat"] = key.Password.Trim() }), "chat");
                    answer.Text = Tr("服务已响应，连接成功。");
                }
                catch (BackendException error) { answer.Text = UiError(error); }
            };
            foreach (var part in new UIElement[] { url, model, key }) page.Children.Add(part);
            page.Children.Add(new StackPanel { Orientation = Orientation.Horizontal, Spacing = 12, Children = { test, answer } });
            page.Children.Add(speak);

            async void ShowKey()
            {
                try { key.PlaceholderText = await App.Backend.ServiceKey("chat", url.Text.Trim(), reveal: false) is { Length: > 0 } dots ? dots : Tr("输入 API Key"); }
                catch (BackendException) { /* It looks empty. */ }
            }
            async Task<string?> Save()
            {
                typing.Stop();
                var (next, typed) = (new ServiceEndpoint(url.Text.Trim(), model.Text.Trim()), key.Password.Trim());
                if (Preferences.Problem(next) is { } problem) return answer.Text = Tr(problem);
                answer.Text = "";
                try
                {
                    if (typed != stored) await App.Backend.SaveServiceKey("chat", next.Url, typed);
                }
                catch (BackendException error) { return answer.Text = UiError(error); }
                var changed = typed != stored || next != settings.Api("chat");
                stored = typed;
                settings.SetApi("chat", next);
                if (changed) Saved();
                return null;
            }
        }
        void Choice(string label, string value, (string Value, string Name)[] options, Action<string> choose)
        {
            var box = new ComboBox { Header = Tr(label), HorizontalAlignment = HorizontalAlignment.Stretch };
            foreach (var (_, name) in options) box.Items.Add(name);
            box.SelectedIndex = Array.FindIndex(options, option => option.Value == value);
            box.SelectionChanged += (_, _) =>
            {
                if (box.SelectedIndex < 0) return;
                var language = settings.Language;
                choose(options[box.SelectedIndex].Value);
                if (settings.Language != language) Fill();
                Saved();
            };
            page.Children.Add(box);
        }
    }
#if TOUR
    internal static ContentDialog? TourDialog => current;
#endif
}
