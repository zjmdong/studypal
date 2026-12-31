using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Media;
using static StudyPal.Language;

namespace StudyPal;

/// Every file of every conversation.
sealed partial class FileBoard : UserControl
{
    private static FileShelf Shelf => App.Shelf;
    private static DiskSpace Space => App.Tutor.Space;
    private readonly BoardFrame frame;
    private readonly Button meter;
    private readonly Dial ring = new(26, 3) { VerticalAlignment = VerticalAlignment.Center };
    private readonly TextBlock percent = Parts.Line("", 13, strong: true), used = Parts.Line("", 12, Palette.Secondary);
    private readonly ContentControl notice = new() { HorizontalContentAlignment = HorizontalAlignment.Stretch, IsTabStop = false }, empty = new() { HorizontalAlignment = HorizontalAlignment.Center, IsTabStop = false };
    private readonly StackPanel filters = new() { Spacing = 10 };
    private readonly Tiles tiles = new();
    private readonly ProgressRing busy = BoardFrame.Busy();
    private readonly Dictionary<(ShelfItem Item, string? Chat), FileCard> cards = [];

    public FileBoard()
    {
        meter = new() { Style = Parts.Style("QuietButton"), Padding = new(9, 4, 14, 5), Content = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 10, Children = { ring, new StackPanel { Children = { percent, used } } } } };
        meter.Click += (_, _) => _ = Dialogs.Settings(SettingsPage.Storage);
        frame = new("对话里的图片、PDF、文本和学习时拍的画面，都在这里。", meter);
        filters.Children.Add(BoardFrame.Filters("搜索文件名", Shelf.Query, words => Shelf.Query = words, Shelf.Project, id => Shelf.Project = id));
        var kinds = new SelectorBar { Margin = new(-10, 0, 0, 0) }.Named(Tr("按类型筛选"), tip: false);
        foreach (var (key, name) in FileShelf.Kinds)
        {
            var item = new SelectorBarItem { Text = Tr(name), Tag = key };
            kinds.Items.Add(item);
            if (key == Shelf.Kind) kinds.SelectedItem = item;
        }
        kinds.SelectionChanged += (_, _) => Shelf.Kind = kinds.SelectedItem?.Tag as string ?? "";
        filters.Children.Add(kinds);
        foreach (var part in new UIElement[] { notice, filters, busy, empty, tiles }) frame.Page.Children.Add(part);
        frame.NearEnd += () => { if (Shelf.More) _ = Shelf.Next(); };
        Content = frame;
        Show();
        this.Lives(() =>
        {
            Shelf.Changed += Show;
            Space.Changed += Show;
            Space.Cleaned += Reload;
            App.Library.Changed += Show;
            _ = Shelf.Open();
        }, () =>
        {
            Shelf.Changed -= Show;
            Space.Changed -= Show;
            Space.Cleaned -= Reload;
            App.Library.Changed -= Show;
        });
    }
    private static void Reload() => Shelf.Load();
    private static Button Button(string name, Action run)
    {
        var button = new Button { Content = Tr(name) };
        button.Click += (_, _) => run();
        return button;
    }

    private void Show()
    {
        meter.Visibility = Space.Stats is null ? Visibility.Collapsed : Visibility.Visible;
        if (Space.Stats is { } stats)
        {
            var (ratio, taken) = (Space.Ratio, Numbers.Bytes(stats.Used) + " / " + Numbers.Bytes(stats.Limit));
            ring.Show(ratio, ratio >= 0.9 ? Palette.Point : Palette.Brand);
            (percent.Text, used.Text) = ($"{Math.Round(ratio * 100, MidpointRounding.AwayFromZero)}%", taken);
            meter.Named(Tr("已用 {used}，共 {limit}。打开存储设置", ("used", Numbers.Bytes(stats.Used)), ("limit", Numbers.Bytes(stats.Limit))));
        }
        var state = Space.Stats?.State ?? "ok";
        if (notice.Tag as string != state)
        {
            notice.Tag = state;
            var clean = Button("清理旧文件", () => Space.AskToClean());
            notice.Content = state switch
            {
                "ok" => null,
                "full" => BoardFrame.Notice(Tr("空间满了，现在不能添加附件。清理旧文件或调大上限后就能继续。"), Button("调大上限", () => _ = Dialogs.Settings(SettingsPage.Storage)), clean),
                _ => BoardFrame.Notice(Tr("空间快满了。可以自己删掉不用的文件，也可以一次清理旧文件。"), clean),
            };
            notice.Visibility = state == "ok" ? Visibility.Collapsed : Visibility.Visible;
        }

        var items = Shelf.Items;
        busy.IsActive = items is null;
        busy.Visibility = items is null ? Visibility.Visible : Visibility.Collapsed;
        filters.Visibility = items is { Count: > 0 } || items is not null && Shelf.IsNarrowed ? Visibility.Visible : Visibility.Collapsed;
        var missing = items is { Count: 0 } ? Shelf.IsNarrowed ? "found" : "any" : "";
        if (empty.Tag as string != missing)
        {
            empty.Tag = missing;
            var add = Button("去对话里添加", () => App.Library.Board = Board.Chat);
            (add.Style, add.HorizontalAlignment) = (Parts.Style("AccentButtonStyle"), HorizontalAlignment.Center);
            empty.Content = missing switch
            {
                "found" => BoardFrame.Empty("\uE721", "没有找到文件", "换个名字试试，或者放宽筛选条件。"),
                "any" => BoardFrame.Empty("\uE8A5", "还没有文件", "在对话里点输入框左边的 ＋，添加图片、PDF 或文本，之后都能在这里找到。", add),
                _ => null,
            };
        }
        List<(ShelfItem, string?)> wanted = [.. (items ?? []).Select(item => (item, App.Library.Chats.TryGetValue(item.Chat, out var chat) ? App.Library.Title(chat) : null))];
        foreach (var gone in cards.Keys.Except(wanted).ToList())
        {
            tiles.Children.Remove(cards[gone]);
            cards.Remove(gone);
        }
        for (var i = 0; i < wanted.Count; i++)
        {
            if (!cards.TryGetValue(wanted[i], out var card)) cards[wanted[i]] = card = new(wanted[i].Item1, wanted[i].Item2);
            if (i < tiles.Children.Count && ReferenceEquals(tiles.Children[i], card)) continue;
            tiles.Children.Remove(card);
            tiles.Children.Insert(i, card);
        }
    }
}

/// One file, or the desk photos of one conversation.
sealed partial class FileCard : UserControl
{
    private readonly ShelfItem item;
    private readonly Grid look = new() { Background = Palette.Tint };

    public FileCard(ShelfItem item, string? chat)
    {
        this.item = item;
        var frame = new Grid { Height = 140, Children = { look } };
        if ((item.Kind == "pdf" ? "PDF" : item.IsCamera ? Tr("{n} 张", ("n", item.Count)) : null) is { } badge)
            frame.Children.Add(new Border
            {
                Background = new SolidColorBrush(Windows.UI.Color.FromArgb(165, 0, 0, 0)), CornerRadius = new(4), Padding = new(7, 2, 7, 3), Margin = new(8), HorizontalAlignment = HorizontalAlignment.Left, VerticalAlignment = VerticalAlignment.Bottom,
                Child = Parts.Text(badge, 12, new SolidColorBrush(Microsoft.UI.Colors.White), strong: true),
            });
        var open = new Button
        {
            Style = Parts.Style("QuietButton"), Padding = new(0), CornerRadius = new(8), HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch,
            Content = new Border { Child = frame, CornerRadius = new(8), BorderThickness = new(1), BorderBrush = Palette.Divider },
        }.Named(Tr("打开 {name}", ("name", item.Title)), tip: false);
        open.Click += (_, _) => _ = App.Shelf.View(item);
        var name = Parts.Line(item.Title, strong: true);
        ToolTipService.SetToolTip(name, item.Title);
        var more = new Button { Style = Parts.Style("QuietButton"), Width = 28, Height = 28, Padding = new(0), Content = Parts.Icon("\uE712", 14, Palette.Secondary), Flyout = Actions(chat) }.Named(Tr("{name}的操作", ("name", item.Title)));
        var row = Parts.Columns(4, Parts.Rest, GridLength.Auto);
        row.Children.Add(name);
        row.Children.Add(more.At(1));
        var facts = new[] { item.Size is { } size ? Numbers.Bytes(size) : null, item.Pages is { } pages ? Tr("{n} 页", ("n", pages)) : null, Sidebar.DayText(item.At) };
        var page = new StackPanel { Spacing = 2, Children = { open, row, Parts.Line(string.Join(" · ", facts.OfType<string>()), 13, Palette.Secondary) } };
        row.Margin = new(2, 5, 0, 0);
        if (chat is not null) page.Children.Add(BoardFrame.Link(Tr("来自「{name}」", ("name", chat)), chat, () => App.Shelf.Visit(item)));
        foreach (var line in page.Children.Skip(2)) ((FrameworkElement)line).Margin = new(2, 0, 0, 0);
        Content = page;
        ContextFlyout = Actions(chat);
        Load();
    }
    private MenuFlyout Actions(string? chat)
    {
        var menu = new MenuFlyout { Placement = FlyoutPlacementMode.BottomEdgeAlignedRight };
        menu.Items.Add(Menus.Item(Tr("打开"), "\uE8A7", () => _ = App.Shelf.View(item)));
        menu.Items.Add(Menus.Item(Tr("跳到对话"), "\uE8BD", () => App.Shelf.Visit(item), enabled: chat is not null));
        menu.Items.Add(new MenuFlyoutSeparator());
        menu.Items.Add(Menus.Item(Tr("删除"), "\uE74D", () => _ = App.Shelf.Remove(item)));
        return menu;
    }
    private async void Load()
    {
        if (item.Kind == "text")
        {
            if (await App.Shelf.Beginning(item.Id) is { } text)
            {
                var words = Parts.Text(text, 9, Palette.Secondary);
                (words.FontFamily, words.Margin) = (new("Cascadia Mono, Consolas, Microsoft YaHei UI"), new(12));
                look.Children.Add(words);
                return;
            }
        }
        else if (await App.Shelf.Thumbnail(item.Cover ?? item.Id) is { } address && Pictures.Show(address, 300) is { } picture)
        {
            look.Children.Add(new Image { Source = picture, Stretch = Stretch.UniformToFill, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center });
            return;
        }
        look.Children.Add(Parts.Icon(item.IsCamera || item.Kind == "image" ? "\uEB9F" : "\uE8A5", 28, Palette.Secondary));
    }
}

/// Every desk photo of one conversation. A click makes one large.
sealed partial class PhotoPages : UserControl
{
    private readonly Border large = new() { CornerRadius = new(6), Visibility = Visibility.Collapsed };
    private ToggleButton? chosen;
    private int request;

    public PhotoPages(ShelfPhotos photos)
    {
        var tiles = new Tiles { Least = 150, Most = 320, Gap = 12 };
        foreach (var (id, name) in photos.Items)
        {
            var look = new Grid { Height = 110, Background = Palette.Tint };
            var button = new ToggleButton
            {
                Padding = new(2), CornerRadius = new(8), HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch, Content = new Border { CornerRadius = new(6), Child = look },
            }.Named(Tr("放大 {name}", ("name", name)));
            button.Click += (_, _) => Choose(button, id);
            tiles.Children.Add(button);
            Load(look, id);
        }
        Content = new ScrollViewer { Width = 660, Height = 460, Content = new StackPanel { Spacing = 12, Padding = new(0, 0, 14, 0), Children = { large, tiles } } };
    }
#if TOUR
    internal void TourChoose(int at)
    {
        var button = ((Tiles)((StackPanel)((ScrollViewer)Content).Content).Children[1]).Children.OfType<ToggleButton>().ElementAt(at);
        new Microsoft.UI.Xaml.Automation.Peers.ToggleButtonAutomationPeer(button).Toggle();
    }
#endif
    private static async void Load(Grid look, string id)
    {
        if (await App.Shelf.Thumbnail(id) is { } address && Pictures.Show(address, 300) is { } picture)
            look.Children.Add(new Image { Source = picture, Stretch = Stretch.UniformToFill, HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center });
    }
    private async void Choose(ToggleButton button, string id)
    {
        if (chosen is not null && chosen != button) chosen.IsChecked = false;
        chosen = button.IsChecked == true ? button : null;
        var mine = ++request;
        if (chosen is null)
        {
            large.Visibility = Visibility.Collapsed;
            return;
        }
        if (await App.Shelf.Large(id) is not { } address || mine != request || Pictures.Show(address) is not { } picture) return;
        (large.Child, large.Visibility) = (new Image { Source = picture, Stretch = Stretch.Uniform }, Visibility.Visible);
        ((ScrollViewer)Content).ChangeView(null, 0, null);
    }
}
