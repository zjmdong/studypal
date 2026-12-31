using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Windows.System;
using static StudyPal.Language;

namespace StudyPal;

/// The settings, above everything else in the main window. It is not a `ContentDialog`, because
/// questions have to open above it.
public sealed partial class SettingsView : UserControl
{
    private static SettingsDraft Draft => App.Dialog;
    private static readonly (SettingsPage Page, string Name, string Glyph)[] Pages =
    [
        (SettingsPage.General, "通用", "\uE713"), (SettingsPage.Chat, "对话", "\uE8BD"), (SettingsPage.Voice, "语音和音色", "\uE720"), (SettingsPage.Api, "API 配置", "\uE8D7"),
        (SettingsPage.Storage, "存储", "\uEDA2"), (SettingsPage.Updates, "软件更新", "\uE895"), (SettingsPage.About, "关于", "\uE946"),
    ];
    private readonly Border card = new() { CornerRadius = new(20), BorderThickness = new(1), BorderBrush = Palette.Frame, Background = Palette.Sheet, MaxWidth = 860, MaxHeight = 640, Margin = new(24, 52, 24, 24) };
    private readonly Border smoke = new() { Background = Palette.Smoke };
    private bool leaving;
    // Made again for another language.
    private Grid? sheet;
    private ListView places = new();
    private TextBlock title = new(), note = new();
    private ScrollViewer scroll = new();
    private Form form = new();
    private (SettingsPage? Page, string Language, bool Storage) shown;
    private WakeTrainingView? training;
    private object? before;
    /// Another language keeps its place on the page.
    private double at;

    public SettingsView()
    {
        Visibility = Visibility.Collapsed;
        TabFocusNavigation = Microsoft.UI.Xaml.Input.KeyboardNavigationMode.Cycle;
        AutomationProperties.SetIsDialog(this, true);
        Content = new Grid { Children = { smoke, card } };
        KeyDown += (_, e) =>
        {
            if (e.Key != VirtualKey.Escape) return;
            e.Handled = true;
            if (Draft.Training is not null) Draft.EndTraining(); else Draft.Close();
        };
        Draft.Changed += Show;
        Draft.Closed += Show;
        App.Updates.Changed += () => { if (Draft.Page == SettingsPage.Updates) form.Sync(); };
    }

    private void Show()
    {
        if (Draft.Page is not { } page)
        {
            if (Visibility == Visibility.Collapsed || leaving) return;
            // What lies below takes the pointer and the keys at once.
            (leaving, IsHitTestVisible) = (true, false);
            (before as Control)?.Focus(FocusState.Programmatic);
            Motion.Leave(this, 0, () =>
            {
                if (!leaving) return;
                leaving = false;
                Visibility = Visibility.Collapsed;
                (card.Child, sheet, form, training, shown) = (null, null, new(), null, default);
            });
            return;
        }
        if (leaving)
        {
            // Opened again on its way out.
            (leaving, shown) = (false, default);
            Visibility = Visibility.Collapsed;
        }
        IsHitTestVisible = true;
        if (Visibility == Visibility.Collapsed)
        {
            before = Microsoft.UI.Xaml.Input.FocusManager.GetFocusedElement(XamlRoot);
            Visibility = Visibility.Visible;
            Motion.Enter(smoke, 0);
            Motion.Enter(card, 18, 320, 0.97f);
        }
        if (Draft.Training is { } running)
        {
            if (training?.Training == running) return;
            card.Child = training = new(running);
            return;
        }
        var opening = shown.Page is null;
        var state = ((SettingsPage?)page, Current, App.Tutor.Space.Stats is not null);
        if (sheet is null || shown.Language != state.Current || shown.Storage != state.Item3)
        {
            Frame(state.Item3);
            shown.Language = "";
        }
        training = null;
        if (card.Child != sheet) card.Child = sheet;
        if (shown != state)
        {
            shown = state;
            title.Text = Tr(Pages[(int)page].Name);
            places.SelectedItem = places.Items.OfType<FrameworkElement>().FirstOrDefault(item => item.Tag is SettingsPage p && p == page);
            form = new();
            switch (page)
            {
                case SettingsPage.General: General(form); break;
                case SettingsPage.Chat: Chat(form); break;
                case SettingsPage.Voice: Voice(form); break;
                case SettingsPage.Api: Services(form); break;
                case SettingsPage.Storage: Storage(form); break;
                case SettingsPage.Updates: Updates(form); break;
                default: About(form); break;
            }
            form.Sync();
            scroll.Content = form.Body;
            scroll.UpdateLayout();
            scroll.ChangeView(null, at, null, true);
            at = 0;
            if (opening) DispatcherQueue.TryEnqueue(() => (places.SelectedItem as Control)?.Focus(FocusState.Programmatic));
        }
        else form.Sync();
        // The words stay while they fade.
        if (Draft.Note.Length > 0 && note.Text != Draft.Note)
        {
            note.Text = Draft.Note;
            note.Announce();
        }
        note.Foreground = Draft.Wrong ? Palette.Wrong : Palette.Secondary;
        note.Opacity = Draft.Note.Length > 0 ? 1 : 0;
    }
    /// The list of pages and the head, in the present language.
    private void Frame(bool storage)
    {
        at = scroll.VerticalOffset;
        AutomationProperties.SetName(this, Tr("设置"));
        var list = places = new() { SelectionMode = ListViewSelectionMode.Single };
        (title, note, scroll) = (Parts.Line("", 20, strong: true), Parts.Text("", 13), new());
        AutomationProperties.SetLiveSetting(note, AutomationLiveSetting.Polite);
        (note.Opacity, note.OpacityTransition) = (0, new() { Duration = TimeSpan.FromMilliseconds(400) });
        (note.MaxLines, note.TextTrimming, note.TextAlignment, note.VerticalAlignment) = (2, TextTrimming.CharacterEllipsis, TextAlignment.Right, VerticalAlignment.Center);
        foreach (var (page, name, glyph) in Pages)
        {
            if (page == SettingsPage.Storage && !storage) continue;
            var item = new ListViewItem { Tag = page, MinHeight = 38, Content = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 12, Children = { Parts.Icon(glyph), Parts.Line(Tr(name)) } } };
            AutomationProperties.SetName(item, Tr(name));
            places.Items.Add(item);
        }
        list.SelectionChanged += (_, _) =>
        {
            if (list == places && (list.SelectedItem as FrameworkElement)?.Tag is SettingsPage page) Draft.Show(page);
        };
        var close = Close("关闭设置", "\uE711", Draft.Close);
        var head = Parts.Columns(12, GridLength.Auto, Parts.Rest, GridLength.Auto);
        head.Margin = new(24, 14, 14, 10);
        head.Children.Add(title);
        head.Children.Add(note.At(1));
        head.Children.Add(close.At(2));
        var body = new Grid { RowDefinitions = { new() { Height = GridLength.Auto }, new() }, Children = { head, scroll.At(0, 1) } };
        var side = new Grid
        {
            RowDefinitions = { new() { Height = GridLength.Auto }, new() }, Background = Palette.Side, Padding = new(6, 20, 4, 8),
            Children = { new TextBlock { Text = Tr("设置"), FontSize = 20, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold, Margin = new(12, 0, 0, 12) }, places.At(0, 1) },
        };
        var all = Parts.Columns(0, new(200), Parts.Rest);
        all.Children.Add(side);
        all.Children.Add(body.At(1));
        sheet = all;
    }
    internal static Button Close(string name, string glyph, Action run)
    {
        var button = new Button { Style = Parts.Style("QuietButton"), Width = 36, Height = 36, Content = Parts.Icon(glyph, 14) }.Named(Tr(name));
        button.Click += (_, _) => run();
        return button;
    }

    // The pages

    private static void General(Form form)
    {
        form.Section("选择学习时使用的设备和界面外观。");
        form.Row("界面语言", form.Choose(() => [("zh-CN", "简体中文"), ("en", "English")], () => Draft.Values["language"], value => Draft.Set("language", value)));
        form.Row("外观", form.Choose(() => [("system", Tr("跟随系统")), ("light", Tr("浅色")), ("dark", Tr("深色"))], () => Draft.Values["theme"], value => Draft.Set("theme", value)));
        form.Row("动态效果", form.Choose(() => [("system", Tr("跟随系统偏好")), ("reduce", Tr("减少动效"))], () => Draft.Values["motion"], value => Draft.Set("motion", value)));
        form.Row("本地昵称", form.Text(() => Draft.Values["nickname"], text => Draft.Set("nickname", text, typing: true), "本地用户", 24));
        form.Section("学习设备", strong: true);
        ComboBox Device(string kind, string usual) => form.Choose(() =>
        {
            var (names, chosen) = (Draft.Devices.GetValueOrDefault(kind) ?? [], Draft.Values[kind]);
            return [("", Tr(usual)), .. names.Distinct().Select(name => (name, name)), .. chosen.Length > 0 && !names.Contains(chosen) ? new[] { (chosen, Tr("{name}（已选）", ("name", chosen))) } : []];
        }, () => Draft.Values[kind], value =>
        {
            if (kind == "camera") Draft.SetCamera(value); else Draft.Set(kind, value);
        });
        form.Row("默认摄像头", Device("camera", "系统默认摄像头"));
        form.Row("分辨率", form.Choose(() =>
        {
            var (modes, now) = (Draft.CameraModes.DistinctBy(mode => mode.Size).ToList(), Draft.Resolution);
            if (modes.All(mode => mode.Size != now)) modes.Insert(0, new(now, null));
            return [.. modes.Select(mode => (mode.Size, mode.Label))];
        }, () => Draft.Resolution, Draft.SetResolution));
        form.Row("画面范围", form.Choose(() => [("page", Tr("自动识别纸张")), ("whole", Tr("整个画面"))], () => Draft.Values["viewMode"], value => Draft.Set("viewMode", value)));
        // Detected pages turn upright by themselves.
        form.Row("画面旋转", form.Choose(() => [("0", Tr("不旋转")), ("90", Tr("顺时针 90°")), ("180", "180°"), ("270", Tr("逆时针 90°"))], () => Draft.Values["viewTurn"], value => Draft.Set("viewTurn", value)), when: () => Draft.Values["viewMode"] == "whole");
        form.Row("图像处理", form.Choose(() => [("original", Tr("原图")), ("enhanced", Tr("增强")), ("mono", Tr("黑白"))], () => Draft.Values["imageStyle"], value => Draft.Set("imageStyle", value)));
        form.Row("自动曝光", form.Switch(() => Draft.Values.On("autoExposure"), on => Draft.Set("autoExposure", on)));
        form.Row("默认麦克风", Device("microphone", "系统默认麦克风"));
    }

    private static void Chat(Form form)
    {
        form.Section("我的学习偏好", strong: true);
        form.Wide(form.Lines("我的学习偏好", () => Draft.Values["preferences"], text => Draft.Set("preferences", text, typing: true), 1600, 72, "例如：先举例，再给公式。所有配置共用。"));
        form.Section("辅导配置", strong: true);
        form.Row("辅导配置", form.Choose(() => [.. Draft.Values.Profiles.Select(p => (p.Name, Draft.ShownName(p.Name)))], () => Draft.Values["configName"], value => Draft.Set("configName", value)));
        var remove = Button("删除配置", "\uE74D", () => _ = Draft.DeleteProfile());
        form.Each(() => remove.IsEnabled = Draft.Values.Profiles.Count > 1);
        form.Wide(new StackPanel
        {
            Spacing = 10,
            Children =
            {
                Parts.Text(Tr("系统提示词")), form.Lines("系统提示词", () => Draft.Prompt, Draft.SetPrompt, 12_000, 190),
                new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, HorizontalAlignment = HorizontalAlignment.Right, Children = { remove, Button("新增配置", "\uE710", () => _ = Dialogs.NewProfile()) } },
            },
        });
        var full = Parts.Text("", 13);
        full.IsTextSelectionEnabled = true;
        form.Each(() => { if (full.Text != Draft.FullPrompt) full.Text = Draft.FullPrompt; });
        form.Gap();
        form.Body.Children.Add(new Expander { Header = Tr("查看发送给模型的完整提示词"), HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch, Content = new ScrollViewer { Content = full, MaxHeight = 240, Padding = new(0, 0, 14, 0) } });
    }

    private static void Voice(Form form)
    {
        form.Section("说出唤醒词就能提问。训练后更容易听出你的声音。");
        // A word of one's own replaces the standard ones, which stay visible for reference.
        foreach (var (name, key) in new[] { ("中文唤醒词", "zh"), ("英文唤醒词", "en") })
        {
            var word = Parts.Line("", ink: Palette.Secondary);
            var row = form.Row(name, word);
            form.Each(() =>
            {
                word.Text = Draft.Values[key];
                row.Opacity = Draft.Values["customWake"].Trim().Length > 0 ? 0.5 : 1;
            });
        }
        form.Row("自定义唤醒词", form.Text(() => Draft.Values["customWake"], Draft.SetCustomWake, "可选，中文或英文", 48));
        var train = Button("开始训练", null, () => _ = Draft.AskToTrain());
        form.Each(() => train.Content = Tr(Draft.IsTrained ? "重新训练唤醒词" : "开始训练"));
        form.Row("训练唤醒词", train, () => Draft.WakeNote);
        form.Row("回答后自动聆听追问", form.Switch(() => Draft.Values.On("followUp"), on => Draft.Set("followUp", on)));

        form.Section("选择小派的声音，试听当前的语速和音量。");
        form.Row("音色", form.Choose(() =>
        {
            var (voices, chosen) = (Providers.Voices(Draft.Values.Api("tts")), Draft.Values["voice"]);
            return [("", Tr("服务默认")), .. voices.Select(voice => (voice.Id, Tr(voice.Name))),
                .. !Draft.CustomVoice && chosen.Length > 0 && voices.All(voice => voice.Id != chosen) ? new[] { (chosen, Tr("{name}（已选）", ("name", chosen))) } : [], ("custom", Tr("自定义音色…"))];
        }, () => Draft.CustomVoice ? "custom" : Draft.Values["voice"], Draft.SetVoice));
        form.Row("兼容服务音色 ID", form.Text(() => Draft.Values["voice"], text => Draft.Set("voice", text, typing: true)), when: () => Draft.CustomVoice);
        form.Row("朗读语调", form.Choose(() => [.. new[] { "自然", "轻快", "沉稳" }.Select(name => (name, Tr(name)))], () => Draft.Values["emotion"], value => Draft.Set("emotion", value)));
        form.Row("语速", form.Slide("语速", 0.6, 1.6, 0.1, () => Draft.Values.Number("rate"), value => Draft.Set("rate", Math.Round(value, 1)), value => value.ToString("0.0", System.Globalization.CultureInfo.InvariantCulture) + "×"));
        form.Row("音量", form.Slide("音量", 0, 100, 5, () => Draft.Values.Number("volume"), value => Draft.Set("volume", Math.Round(value / 5) * 5), value => (int)value + "%"));
        form.Row("朗读文字聊天回复", form.Switch(() => Draft.Values.On("speak"), on => Draft.Set("speak", on)));
        form.Foot(Button("试听音色", "\uE767", () => _ = Draft.Preview()), () => Draft.VoiceFeedback);
    }

    private static void Services(Form form)
    {
        form.Section("默认使用 DeepSeek。保存设置后，密钥将按服务保存在 Windows 凭据管理器中。");
        bool Chatting() => Draft.Service == "chat";
        bool Going() => Chatting() && Draft.Provider == "opencode";
        form.Row("服务", form.Choose(() => [("chat", Tr("对话模型")), ("asr", Tr("语音识别")), ("tts", Tr("语音合成"))], () => Draft.Service, Draft.SetService));
        ComboBox Provider() => form.Choose(() => [.. Chatting() ? Providers.Chats.Select(p => (p.Id, Tr(p.Name))) : Providers.Speeches.Select(p => (p.Id, Tr(p.Name)))], () => Draft.Provider, Draft.SetProvider);
        form.Row("模型服务提供商", Provider(), when: Chatting);
        form.Row("语音服务提供商", Provider(), when: () => !Chatting());
        form.Row("请求地址（也可填写 Base URL）", form.Text(() => Draft.Api.Url, Draft.SetUrl, Preferences.Official, wide: true));
        var models = form.Choose(() => [.. Draft.GoModels.Any(m => m.Id == Draft.Api.Model) ? [] : new[] { (Draft.Api.Model, Tr("{name}（已选）", ("name", Draft.Api.Model))) },
            .. Draft.GoModels.Select(m => (m.Id, m.Image ? m.Name : m.Name + " · " + Tr("只能看文字")))], () => Draft.Api.Model, id => { if (Going()) Draft.SetModel(id, typing: false); });
        AutomationProperties.SetName(models, Tr("模型"));
        var again = Close("刷新模型列表", "\uE72C", () => Draft.LoadGoModels(force: true));
        form.Row("模型", new StackPanel { Orientation = Orientation.Horizontal, Spacing = 4, Children = { again, models } }, () => Draft.GoNote, Going);
        var fixedName = Parts.Line("", ink: Palette.Secondary);
        form.Each(() => fixedName.Text = "DeepSeek " + Draft.Service.ToUpperInvariant() + Tr("（服务内置）"));
        form.Row("模型名称", fixedName, when: () => Draft.BuiltIn);
        TextBox Model() => form.Text(() => Draft.Api.Model, text => Draft.SetModel(text), "服务的模型标识", wide: true);
        bool Resource() => Draft.Service == "asr" && Draft.Provider == "doubao";
        form.Row("模型名称", Model(), when: () => !Going() && !Draft.BuiltIn && !Resource());
        form.Row("资源 ID", Model(), when: Resource);

        var key = new PasswordBox { Width = 260, PasswordRevealMode = PasswordRevealMode.Hidden };
        AutomationProperties.SetName(key, "API Key");
        key.PasswordChanging += (_, _) => Draft.SetKey(key.Password);
        key.KeyDown += Form.SaveOnEnter;
        var eye = new Button { Style = Parts.Style("QuietButton"), Width = 36, Height = 32 };
        eye.Click += (_, _) => Draft.ShowKey(reveal: !Draft.Revealed);
        form.Each(() =>
        {
            if (key.Password != Draft.Key) key.Password = Draft.Key;
            key.PlaceholderText = Draft.Dots.Length > 0 ? Draft.Dots : Tr("输入 API Key");
            key.PasswordRevealMode = Draft.Revealed ? PasswordRevealMode.Visible : PasswordRevealMode.Hidden;
            eye.Content = Parts.Icon(Draft.Revealed ? "\uED1A" : "\uE7B3");
            eye.Named(Tr(Draft.Revealed ? "隐藏密钥" : "显示密钥"));
        });
        form.Row("API Key", new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Children = { eye, key } });
        form.Foot(Button("测试连接", "\uE8FB", () => _ = Draft.Test()), () => Draft.ApiFeedback);
    }

    private static void Storage(Form form)
    {
        var space = App.Tutor.Space;
        if (space.Stats is null) return;
        form.Section("对话里的图片、PDF、文本和学习时拍的画面，都存在这台电脑上。");
        double Limit() => Draft.Limit > 0 ? Draft.Limit : space.Stats?.Limit ?? 1;
        double Used(string kind) => space.Stats?.ByKind.GetValueOrDefault(kind) ?? 0;
        var ring = new ProgressRing { IsIndeterminate = false, Width = 104, Height = 104, Background = Palette.Divider };
        var (part, all) = (Parts.Line("", 18, strong: true), Parts.Line("", 17, strong: true));
        part.HorizontalAlignment = HorizontalAlignment.Center;
        var facts = new StackPanel { Spacing = 7, VerticalAlignment = VerticalAlignment.Center, Children = { all } };
        foreach (var (kind, name, colour) in new[] { ("camera", "学习时拍的", "history"), ("pdf", "PDF", "summary"), ("image", "图片", "memory"), ("text", "文本", "scene") })
        {
            var size = Parts.Line("", ink: Palette.Secondary);
            var line = Parts.Columns(10, GridLength.Auto, Parts.Rest, GridLength.Auto);
            line.Children.Add(new Microsoft.UI.Xaml.Shapes.Ellipse { Width = 8, Height = 8, Fill = Palette.Part(colour), VerticalAlignment = VerticalAlignment.Center });
            line.Children.Add(Parts.Line(Tr(name)).At(1));
            line.Children.Add(size.At(2));
            facts.Children.Add(line);
            form.Each(() => size.Text = Numbers.Bytes(Used(kind)));
        }
        form.Each(() =>
        {
            var used = space.Stats?.Used ?? 0;
            var ratio = used / Limit();
            ring.Value = Math.Min(100, ratio * 100);
            ring.Foreground = ratio >= 0.9 ? Palette.Point : Palette.Brand;
            part.Text = (int)Math.Round(ratio * 100, MidpointRounding.AwayFromZero) + "%";
            all.Text = Numbers.Bytes(used) + " / " + Numbers.Bytes(Limit());
        });
        AutomationProperties.SetAccessibilityView(ring, AccessibilityView.Raw);
        var row = Parts.Columns(28, GridLength.Auto, Parts.Rest);
        row.Padding = new(8);
        row.Children.Add(new Grid { Children = { ring, part } });
        row.Children.Add(facts.At(1));
        form.Wide(row);
        form.Gap();
        form.Row("最多占用", form.Choose(() =>
        {
            List<(string, string)> sizes = [.. DiskSpace.Limits.Select(size => (Id(size * 1e9), size + " GB"))];
            if (sizes.All(size => size.Item1 != Id(Limit()))) sizes.Add((Id(Limit()), Numbers.Bytes(Limit())));
            return sizes.ToArray();
        }, () => Id(Limit()), value => _ = Draft.SetLimit(double.Parse(value, System.Globalization.CultureInfo.InvariantCulture))));
        form.Section("用到 90% 会提醒你。满了会请你确认清理：先删学习时拍的画面，再删 7 天没用过的文件。不清理就不能再添加附件，也可以调大上限。对话文字和记忆不会删。", below: true);
        static string Id(double size) => size.ToString("0", System.Globalization.CultureInfo.InvariantCulture);
    }

    private static void Updates(Form form)
    {
        form.Section("");
        form.Row("当前版本", Fact(Identity.Version));
        form.Row("自动检查更新", form.Switch(() => Draft.Values.On("updateAutomatic"), on => Draft.Set("updateAutomatic", on)));
        form.Row("更新源", form.Choose(() => [("auto", Tr("自动选择")), ("github", "GitHub"), ("cloudflare", "Cloudflare")], () => Draft.Values["updateSource"], value => Draft.Set("updateSource", value)));
        // With the source that is chosen here, which may not be saved yet.
        var check = Button("检查更新", "\uE895", () => _ = App.Updates.Check(automatic: false, Draft.Values["updateSource"]));
        form.Each(() => check.IsEnabled = StudyPal.Updates.Possible && !App.Updates.Checking && App.Updates.Phase == UpdatePhase.Idle);
        form.Foot(check, () => StudyPal.Updates.Possible ? App.Updates.Result : Tr("开发版不检查更新。"));
    }

    private static void About(Form form)
    {
        form.Section("");
        form.Wide(new StackPanel
        {
            Spacing = 6, HorizontalAlignment = HorizontalAlignment.Center, Padding = new(0, 8, 0, 8),
            Children =
            {
                Pictures.Loop(100), Center(Parts.Text("StudyPal", 20, strong: true)), Center(Parts.Text(Tr("指着那一步，开口问，就讲这一步。"))),
                Center(Parts.Text(Tr("会看纸面的无感多模态 AI 学习伙伴，陪你在纸上做题。"), 13, Palette.Secondary)),
            },
        });
        form.Gap();
        form.Row("版本", Fact(Tr("Windows 桌面版") + " " + Identity.Version));
        form.Row("GitHub", new HyperlinkButton { Content = "github.com/zjmdong/studypal", NavigateUri = new("https://github.com/zjmdong/studypal"), Foreground = Palette.Brand });
        form.Gap();
        var export = Button("导出诊断日志", null, () => _ = Draft.ExportDiagnostics());
        form.Each(() => export.IsEnabled = !Draft.Exporting);
        form.Row("诊断日志", export, () => Tr("只记录各模块的运行情况与 CPU、内存占用，不含对话内容、照片、录音和密钥。"));
        static TextBlock Center(TextBlock text)
        {
            text.TextAlignment = TextAlignment.Center;
            return text;
        }
    }
    private static TextBlock Fact(string text)
    {
        var line = Parts.Line(text, ink: Palette.Secondary);
        line.IsTextSelectionEnabled = true;
        return line;
    }
    private static Button Button(string name, string? glyph, Action run)
    {
        var button = new Button { Content = glyph is null ? Tr(name) : new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Children = { new FontIcon { Glyph = glyph, FontSize = 16 }, new TextBlock { Text = Tr(name) } } } };
        if (glyph is not null) AutomationProperties.SetName(button, Tr(name));
        button.Click += (_, _) => run();
        return button;
    }
#if TOUR
    internal ScrollViewer Scroll => scroll;
#endif
}

/// Rows of names and controls. The controls follow the draft: `Sync` brings each of them to the
/// present value, and a control tells only what differs from it.
sealed class Form
{
    public StackPanel Body { get; } = new() { Spacing = 6, Margin = new(24, 4, 24, 24) };
    private readonly List<Action> parts = [];

    public void Each(Action sync) => parts.Add(sync);
    public void Sync()
    {
        foreach (var part in parts) part();
    }

    /// A heading, or a sentence about the rows that follow.
    public void Section(string text, bool strong = false, bool below = false)
    {
        if (text.Length == 0) return;
        var line = Parts.Text(Tr(text), strong ? 14 : 13, strong ? null : Palette.Secondary, strong);
        line.Margin = new(1, below ? 6 : Body.Children.Count == 0 ? 0 : 22, 1, 6);
        if (strong) AutomationProperties.SetHeadingLevel(line, AutomationHeadingLevel.Level2);
        Body.Children.Add(line);
    }
    public void Gap() => Body.Children.Add(new Border { Height = 10 });
    private static Border Card(UIElement content) => new() { CornerRadius = new(12), BorderThickness = new(1), BorderBrush = Palette.Frame, Background = Palette.Card, Padding = new(16, 11, 14, 11), Child = content };
    public void Wide(UIElement content) => Body.Children.Add(Card(content));
    public Border Row(string name, FrameworkElement control, Func<string>? note = null, Func<bool>? when = null)
    {
        var row = Parts.Columns(20, Parts.Rest, GridLength.Auto);
        // A long field gives way in a small window.
        if (control is TextBox && double.IsNaN(control.Width)) (row.ColumnDefinitions[1].Width, row.ColumnDefinitions[1].MaxWidth) = (new(1.6, GridUnitType.Star), 340);
        var label = Parts.Text(Tr(name));
        var words = new StackPanel { VerticalAlignment = VerticalAlignment.Center, Children = { label } };
        if (note is not null)
        {
            var more = Parts.Text("", 12, Palette.Secondary);
            more.IsTextSelectionEnabled = true;
            AutomationProperties.SetLiveSetting(more, AutomationLiveSetting.Polite);
            words.Children.Add(more);
            Each(() =>
            {
                Say(more, note());
                more.Visibility = more.Text.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
            });
        }
        control.VerticalAlignment = VerticalAlignment.Center;
        // The control carries the name of its row, unless it has one of its own.
        if (control is Control one && AutomationProperties.GetName(one).Length == 0 && one is not Microsoft.UI.Xaml.Controls.Primitives.ButtonBase) AutomationProperties.SetLabeledBy(one, label);
        row.Children.Add(words);
        row.Children.Add(control.At(1));
        var card = Card(row);
        (card.MinHeight, card.Padding) = (54, new(16, 8, 14, 8));
        Body.Children.Add(card);
        if (when is not null) Each(() => card.Visibility = when() ? Visibility.Visible : Visibility.Collapsed);
        return card;
    }
    /// A button for the rows above it, and what came of it.
    public void Foot(Button button, Func<string> answer)
    {
        var said = Parts.Text("", 13, Palette.Secondary);
        (said.IsTextSelectionEnabled, said.VerticalAlignment) = (true, VerticalAlignment.Center);
        AutomationProperties.SetLiveSetting(said, AutomationLiveSetting.Polite);
        Each(() => Say(said, answer()));
        var row = Parts.Columns(14, Parts.Rest, GridLength.Auto);
        row.Margin = new(1, 10, 0, 0);
        row.Children.Add(said);
        row.Children.Add(button.At(1));
        Body.Children.Add(row);
    }
    private static void Say(TextBlock line, string text)
    {
        if (line.Text == text) return;
        line.Text = text;
        if (text.Length > 0 && line.IsLoaded) line.Announce();
    }

    public ComboBox Choose(Func<(string Id, string Name)[]> options, Func<string> value, Action<string> choose)
    {
        var box = new ComboBox { Width = 260 };
        (string Id, string Name)[] now = [];
        box.SelectionChanged += (_, _) =>
        {
            if (box.SelectedIndex >= 0 && box.SelectedIndex < now.Length && now[box.SelectedIndex].Id is var id && id != value()) choose(id);
        };
        Each(() =>
        {
            var next = options();
            if (!next.SequenceEqual(now))
            {
                // Nothing is chosen while the list is empty.
                now = [];
                box.Items.Clear();
                foreach (var (_, name) in next) box.Items.Add(name);
                now = next;
            }
            var at = 0;
            while (at < now.Length && now[at].Id != value()) at++;
            at = at < now.Length ? at : -1;
            if (box.SelectedIndex != at) box.SelectedIndex = at;
        });
        return box;
    }
    public ToggleSwitch Switch(Func<bool> value, Action<bool> set)
    {
        var part = new ToggleSwitch { OnContent = "", OffContent = "", MinWidth = 0, Margin = new(0, 0, -6, 0) };
        part.Toggled += (_, _) => { if (part.IsOn != value()) set(part.IsOn); };
        Each(() => { if (part.IsOn != value()) part.IsOn = value(); });
        return part;
    }
    /// A text box has line ends of its own.
    private static string Lines(string text) => text.Replace("\r\n", "\n").Replace('\r', '\n');
    private void Bind(TextBox box, Func<string> value, Action<string> set)
    {
        // Told at once. `TextChanged` comes later, when a `Sync` may already have taken the text back.
        box.TextChanging += (_, _) => { if (Lines(box.Text) != Lines(value())) set(Lines(box.Text)); };
        Each(() => { if (Lines(box.Text) != Lines(value())) box.Text = value(); });
    }
    public TextBox Text(Func<string> value, Action<string> set, string hint = "", int limit = 0, bool wide = false)
    {
        var box = new TextBox { Width = wide ? double.NaN : 260, MinWidth = 260, MaxLength = limit, PlaceholderText = Tr(hint) };
        box.KeyDown += SaveOnEnter;
        // Done with this field. Only now is a new wake word worth a question.
        box.LostFocus += (_, _) => App.Dialog.Save();
        Bind(box, value, set);
        return box;
    }
    public static void SaveOnEnter(object sender, Microsoft.UI.Xaml.Input.KeyRoutedEventArgs e)
    {
        if (e.Key == VirtualKey.Enter) App.Dialog.Save();
    }
    public TextBox Lines(string name, Func<string> value, Action<string> set, int limit, double height, string hint = "")
    {
        var box = new TextBox { AcceptsReturn = true, TextWrapping = TextWrapping.Wrap, MaxLength = limit, Height = height, PlaceholderText = Tr(hint) };
        ScrollViewer.SetVerticalScrollBarVisibility(box, ScrollBarVisibility.Auto);
        AutomationProperties.SetName(box, Tr(name));
        Bind(box, value, set);
        return box;
    }
    public StackPanel Slide(string name, double least, double most, double step, Func<double> value, Action<double> set, Func<double, string> show)
    {
        var slider = new Slider { Minimum = least, Maximum = most, StepFrequency = step, SmallChange = step, LargeChange = step * 2, Width = 210, VerticalAlignment = VerticalAlignment.Center, IsThumbToolTipEnabled = false };
        AutomationProperties.SetName(slider, Tr(name));
        var number = Parts.Line("", ink: Palette.Secondary);
        (number.Width, number.TextAlignment) = (48, TextAlignment.Right);
        slider.ValueChanged += (_, _) => { if (Math.Abs(slider.Value - value()) > step / 4) set(slider.Value); };
        Each(() =>
        {
            if (Math.Abs(slider.Value - value()) > step / 4) slider.Value = value();
            number.Text = show(value());
        });
        return new() { Orientation = Orientation.Horizontal, Spacing = 8, Children = { slider, number } };
    }
}

/// Takes the place of the settings while a wake word is recorded.
sealed partial class WakeTrainingView : UserControl
{
    public WakeTraining Training { get; }
    private readonly TextBlock guide = Parts.Text("", 18, Palette.Secondary), count = Parts.Line("", ink: Palette.Secondary);
    private readonly TextBlock word = Parts.Line("", 44, strong: true);
    /// What is still to be said, fading out.
    private readonly StackPanel later = new() { Spacing = 6, Height = 150, HorizontalAlignment = HorizontalAlignment.Center };
    private readonly StackPanel bars = new() { Orientation = Orientation.Horizontal, Spacing = 6, HorizontalAlignment = HorizontalAlignment.Center, Margin = new(0, 0, 0, 26) };
    private readonly ComboBox words = new() { MinWidth = 150 };

    public WakeTrainingView(WakeTraining training)
    {
        Training = training;
        foreach (var one in training.Words) words.Items.Add(one);
        words.SelectedIndex = training.Words.ToList().IndexOf(training.Phrase);
        AutomationProperties.SetName(words, Tr("要训练的唤醒词"));
        words.SelectionChanged += (_, _) => { if (words.SelectedItem is string next && next != training.Phrase) training.Start(next); };
        var head = Parts.Columns(10, GridLength.Auto, Parts.Rest, GridLength.Auto);
        head.Margin = new(14, 12, 18, 0);
        head.Children.Add(SettingsView.Close("返回语音设置", "\uE72B", App.Dialog.EndTraining));
        head.Children.Add(Parts.Line(Tr("录入唤醒词"), 20, strong: true).At(1));
        head.Children.Add(words.At(2));
        (guide.TextAlignment, guide.MinHeight) = (TextAlignment.Center, 28);
        AutomationProperties.SetLiveSetting(guide, AutomationLiveSetting.Assertive);
        word.HorizontalAlignment = HorizontalAlignment.Center;
        AutomationProperties.SetAccessibilityView(later, AccessibilityView.Raw);
        for (var i = 0; i < 5; i++) bars.Children.Add(new Border { Width = 34, Height = 5, CornerRadius = new(2.5), VerticalAlignment = VerticalAlignment.Center });
        count.Margin = new(8, 0, 0, 0);
        bars.Children.Add(count);
        var middle = new StackPanel { Spacing = 14, VerticalAlignment = VerticalAlignment.Center, Margin = new(40, 0, 40, 0), Children = { guide, word, later } };
        Content = new Grid { MinWidth = 640, MinHeight = 420, RowDefinitions = { new() { Height = GridLength.Auto }, new(), new() { Height = GridLength.Auto } }, Children = { head, middle.At(0, 1), bars.At(0, 2) } };
        this.Lives(() =>
        {
            training.Changed += Show;
            Show();
            words.Focus(FocusState.Programmatic);
        }, () => training.Changed -= Show);
    }
    private void Show()
    {
        words.IsEnabled = !Training.Finished;
        word.Text = Training.Phrase;
        if (guide.Text != Training.Guide)
        {
            guide.Text = Training.Guide;
            guide.Announce();
        }
        later.Children.Clear();
        for (var turn = Training.Step; turn < 5; turn++)
        {
            var line = Parts.Line(Training.Phrase, 22);
            (line.Opacity, line.HorizontalAlignment) = (0.42 - (turn - Training.Step) * 0.1, HorizontalAlignment.Center);
            later.Children.Add(line);
        }
        for (var turn = 1; turn <= 5; turn++)
        {
            var bar = (Border)bars.Children[turn - 1];
            var now = turn == Training.Step && !Training.Finished;
            (bar.Background, bar.Opacity) = (now || turn <= Training.Step ? Palette.Brand : Palette.Divider, now ? 0.5 : 1);
        }
        count.Text = $"{Training.Step} / 5";
        AutomationProperties.SetName(count, Tr("第 {n} / 5 次", ("n", Training.Step)));
    }
}
