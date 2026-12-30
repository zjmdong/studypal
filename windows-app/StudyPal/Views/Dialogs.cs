using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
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

    // Settings. The other pages come later; these two change how everything else looks.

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
        dialog.Content = page;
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
            page.Children.Add(saved);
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
                saved.Opacity = 1;
                fade.Start();
            };
            page.Children.Add(box);
        }
    }
#if TOUR
    internal static ContentDialog? TourDialog => current;
#endif
}
