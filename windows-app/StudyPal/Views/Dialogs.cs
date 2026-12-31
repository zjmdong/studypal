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
    /// Something is above the window, so its shortcuts rest.
    public static bool Open => current is not null || App.Dialog.Page is not null;

    private static async Task<ContentDialogResult> Show(ContentDialog dialog)
    {
        if (current is not null) return ContentDialogResult.None;
        current = dialog;
        var root = (FrameworkElement)App.Window.Content;
        (dialog.XamlRoot, dialog.RequestedTheme) = (root.XamlRoot, root.RequestedTheme);
        // The brand colour marks the one main action.
        dialog.Style = (Style)Application.Current.Resources["DefaultContentDialogStyle"];
        if (dialog.Title is string title)
        {
            // The dialog sets its title in semibold, which Microsoft YaHei does not have.
            dialog.Title = Parts.Text(title, 20, strong: true);
            AutomationProperties.SetName(dialog, title);
        }
        try { return await dialog.ShowAsync(); }
        finally { current = null; }
    }

    // Names

    public static Task NewProject(string? moving = null) => Name("新建项目", "", 40, name => Library.CreateProject(name, moving));
    public static Task Name(Project project) => Name("重命名项目", project.Name, 40, name => Library.RenameProject(project.Id, name));
    public static Task Name(ChatSummary chat) => Name("重命名对话", Library.Title(chat), 80, name => Library.Rename(chat.Id, name));

    /// `save` returns what went wrong, or null.
    private static async Task Name(string title, string initial, int limit, Func<string, Task<string?>> save, string done = "保存")
    {
        var name = new TextBox { Text = initial, MaxLength = limit };
        var problem = new TextBlock { Foreground = Palette.Wrong, TextWrapping = TextWrapping.Wrap, Visibility = Visibility.Collapsed };
        AutomationProperties.SetName(name, Tr(title));
        AutomationProperties.SetLiveSetting(problem, Microsoft.UI.Xaml.Automation.Peers.AutomationLiveSetting.Assertive);
        var dialog = new ContentDialog
        {
            Title = Tr(title), Content = new StackPanel { Spacing = 8, Width = 320, Children = { name, problem } },
            PrimaryButtonText = Tr(done), CloseButtonText = Tr("取消"), DefaultButton = ContentDialogButton.Primary,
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

    public static Task Show(ShelfPhotos photos) => Show(Wide(photos.Title, new PhotoPages(photos)));
    public static async Task Developer()
    {
        if (App.Developer.Enabled) await Show(Wide(Tr("开发者面板"), new DeveloperPanel()));
    }
    private static ContentDialog Wide(string title, UIElement content)
    {
        var dialog = new ContentDialog { Title = title, CloseButtonText = Tr("关闭"), Content = content };
        dialog.Resources["ContentDialogMaxWidth"] = 860.0;
        return dialog;
    }

    /// Lists what cleaning would delete, and asks.
    public static async Task<bool> Clean(CleanQuestion question)
    {
        // Another dialog may be open, such as the one that led here.
        while (current is not null) await Task.Delay(100);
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
        if (question.Bigger) dialog.SecondaryButtonText = Tr("调大上限");
        var answer = await Show(dialog);
        if (answer == ContentDialogResult.Secondary) _ = Settings(SettingsPage.Storage);
        return answer == ContentDialogResult.Primary;
    }

    // Settings

    public static Task Settings(SettingsPage page = SettingsPage.General) => App.Dialog.Open(page);
    public static async Task<bool> Ask(Choice choice)
    {
        var dialog = new ContentDialog { Title = choice.Title, Content = Parts.Text(choice.Detail), CloseButtonText = choice.Cancel ?? choice.Ok };
        if (choice.Cancel is not null) (dialog.PrimaryButtonText, dialog.DefaultButton) = (choice.Ok, choice.Danger ? ContentDialogButton.Close : ContentDialogButton.Primary);
        return await Show(dialog) == ContentDialogResult.Primary;
    }
    /// Asks about a new version, and stays until the person or the installer is done with it.
    public static async Task Update()
    {
        if (updating || !App.Updates.Asks) return;
        updating = true;
        while (current is not null) await Task.Delay(200);
        var updates = App.Updates;
        if (updates.Asks) await ShowUpdate(updates);
        updating = false;
        // It may have been put away for a study session and be due again.
        if (updates.Asks) _ = Update();
    }
    private static bool updating;
    private static async Task ShowUpdate(Updates updates)
    {
        var status = Parts.Text("", ink: Palette.Secondary);
        status.IsTextSelectionEnabled = true;
        AutomationProperties.SetLiveSetting(status, Microsoft.UI.Xaml.Automation.Peers.AutomationLiveSetting.Polite);
        var bar = new ProgressBar { Maximum = 1 };
        AutomationProperties.SetName(bar, Tr("下载进度"));
        var page = new StackPanel { Spacing = 14, Width = 420 };
        ScrollViewer? notes = null;
        if (updates.Notice!.Notes.Length > 0) page.Children.Add(notes = new() { Content = new RichTextView(updates.Notice.Notes, 14) { Margin = new(0, 0, 14, 0) }, MaxHeight = 240 });
        page.Children.Add(status);
        page.Children.Add(bar);
        var dialog = new ContentDialog { Title = Tr("发现新版本 {version}", ("version", updates.Notice.Version)), Content = page, DefaultButton = ContentDialogButton.Primary };
        var last = UpdatePhase.Idle;
        void Sync()
        {
            if (!updates.Asks)
            {
                dialog.Hide();
                return;
            }
            var phase = updates.Phase;
            static Visibility When(bool shown) => shown ? Visibility.Visible : Visibility.Collapsed;
            if (notes is not null) notes.Visibility = When(phase == UpdatePhase.Offer);
            var before = status.Text;
            status.Text = updates.Status;
            status.Visibility = When(status.Text.Length > 0);
            status.Foreground = phase == UpdatePhase.Offer ? Palette.Wrong : Palette.Secondary;
            // Not every new number of a download.
            if (status.Text != before && phase != UpdatePhase.Downloading && status.Text.Length > 0) status.Announce();
            bar.Visibility = When(phase == UpdatePhase.Downloading);
            bar.IsIndeterminate = phase == UpdatePhase.Downloading && updates.Total is null;
            bar.Value = Math.Min(1, updates.Received / Math.Max(1, updates.Total ?? 1));
            dialog.PrimaryButtonText = phase switch { UpdatePhase.Offer => Tr("立即更新"), UpdatePhase.Downloading => "", _ => Tr("安装并重启") };
            dialog.SecondaryButtonText = phase == UpdatePhase.Offer ? Tr("跳过此版本") : "";
            dialog.CloseButtonText = Tr(phase == UpdatePhase.Downloading ? "取消下载" : "稍后");
            dialog.IsPrimaryButtonEnabled = phase != UpdatePhase.Installing;
            // The focus went elsewhere while there was no main action. It is only drawn as one with the focus.
            if (phase != last && last != UpdatePhase.Idle && phase is UpdatePhase.Offer or UpdatePhase.Verified)
                dialog.DispatcherQueue.TryEnqueue(() => Parts.Inside<Button>(dialog).FirstOrDefault(button => button.Name == "PrimaryButton")?.Focus(FocusState.Programmatic));
            last = phase;
        }
        // The buttons change what the question is about. Only its end closes it.
        dialog.PrimaryButtonClick += (sender, e) =>
        {
            e.Cancel = true;
            _ = updates.Phase == UpdatePhase.Offer ? updates.Download() : updates.Install();
        };
        dialog.SecondaryButtonClick += (sender, e) =>
        {
            e.Cancel = true;
            _ = updates.Skip();
        };
        dialog.CloseButtonClick += (_, e) =>
        {
            e.Cancel = true;
            updates.Dismiss();
        };
        dialog.Closing += (_, e) =>
        {
            // The Escape key.
            if (!updates.Asks) return;
            e.Cancel = true;
            updates.Dismiss();
        };
        updates.Changed += Sync;
        Sync();
        await Show(dialog);
        updates.Changed -= Sync;
    }
    public static Task NewProfile() => Name("新增辅导配置", "", 48, name => Task.FromResult(App.Dialog.AddProfile(name)), "确定");
#if TOUR
    internal static ContentDialog? TourDialog => current;
#endif
}
