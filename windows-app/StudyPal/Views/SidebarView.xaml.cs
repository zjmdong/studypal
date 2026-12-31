using System.Collections.ObjectModel;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Windows.ApplicationModel.DataTransfer;
using Windows.Foundation;
using Windows.System;
using static StudyPal.Language;
using DispatcherQueueTimer = Microsoft.UI.Dispatching.DispatcherQueueTimer;

namespace StudyPal;

/// Search, and everything that can be opened. The rows come from `Sidebar`.
public sealed partial class SidebarView : UserControl
{
    private static Library Library => App.Library;
    private readonly ObservableCollection<SidebarLine> places = [], lines = [];
    private bool archiveOpen, waiting;

    public SidebarView()
    {
        InitializeComponent();
        (Light.BorderBrush, Light.Background) = (Palette.Brand, Palette.Target);
        opening = DispatcherQueue.CreateTimer();
        opening.Interval = TimeSpan.FromMilliseconds(600);
        opening.IsRepeating = false;
        opening.Tick += (_, _) => { if (drag?.Over is { } over) Library.SetFolded(over, false); };
        edge = DispatcherQueue.CreateTimer();
        edge.Interval = TimeSpan.FromMilliseconds(16);
        edge.Tick += (_, _) => ScrollAtEdge();
        // One by one: only then does the compiler prepare the collections for the list.
        Places.ItemsSource = places;
        List.ItemsSource = lines;
        Library.Changed += Later;
        App.Settings.Changed += key => { if (key == "nickname") ShowName(); };
    }
    public void Translate()
    {
        Query.PlaceholderText = Tr("搜索对话");
        NewProject.Named(Tr("新建项目"));
        AutomationProperties.SetName(Places, Tr("记忆") + Tr("，") + Tr("文件"));
        AutomationProperties.SetName(Query, Tr("搜索对话"));
        AutomationProperties.SetName(List, Tr("对话"));
        AutomationProperties.SetName(Profile, Tr("设置"));
        ToolTipService.SetToolTip(Profile, Tr("设置"));
        ShowName();
        Refresh();
    }
    private void ShowName()
    {
        Nickname.Text = App.Settings.Nickname;
        Initial.Text = System.Globalization.StringInfo.GetNextTextElement(App.Settings.Nickname);
    }
    public void FocusSearch() => Query.Focus(FocusState.Keyboard);

    // Rows

    /// Several changes in a row are shown at once.
    private void Later()
    {
        if (waiting) return;
        waiting = true;
        DispatcherQueue.TryEnqueue(() =>
        {
            waiting = false;
            Refresh();
        });
    }
    private void Refresh()
    {
        Heading.Text = Sidebar.Heading(Query.Text);
        NewProject.Visibility = string.IsNullOrWhiteSpace(Query.Text) ? Visibility.Visible : Visibility.Collapsed;
        Fill(places, Sidebar.Places());
        Fill(lines, Sidebar.Rows(Library, Query.Text, archiveOpen));
        Mark();
    }
    private static void Fill(ObservableCollection<SidebarLine> lines, List<SidebarRow> rows)
    {
        for (var i = 0; i < rows.Count; i++)
        {
            var at = i;
            while (at < lines.Count && lines[at].Row.Key != rows[i].Key) at++;
            if (at == lines.Count) lines.Insert(i, new(rows[i]));
            else if (at != i) lines.Move(at, i);
            lines[i].Show(rows[i]);
        }
        while (lines.Count > rows.Count) lines.RemoveAt(lines.Count - 1);
    }
    /// The lists mark what the window shows, not what was clicked last.
    private void Mark()
    {
        var key = Library.Board switch { Board.Memory => "memory", Board.Files => "files", _ => "chat " + Library.ShownChat };
        foreach (var (list, all) in new[] { (Places, places), (List, lines) })
        {
            var line = all.FirstOrDefault(line => line.Row.Key == key);
            if (!ReferenceEquals(list.SelectedItem, line)) list.SelectedItem = line;
        }
    }
    private void Selected(object sender, SelectionChangedEventArgs e) => Mark();

    private void Clicked(object sender, ItemClickEventArgs e)
    {
        var row = ((SidebarLine)e.ClickedItem).Row;
        switch (row.Kind)
        {
            case RowKind.Memory: Library.Board = Board.Memory; break;
            case RowKind.Files: Library.Board = Board.Files; break;
            case RowKind.Chat: Library.Open(row.Chat); break;
            case RowKind.Project: Library.SetFolded(row.Project!, row.Open); break;
            case RowKind.Archive:
                archiveOpen = !archiveOpen;
                Refresh();
                break;
        }
    }
    private void KeyPressed(object sender, KeyRoutedEventArgs e)
    {
        if ((FocusManager.GetFocusedElement(XamlRoot) as ListViewItem)?.Content is not SidebarLine { Row: var row }) return;
        switch (e.Key)
        {
            case VirtualKey.Left or VirtualKey.Right when row.Kind == RowKind.Project: Library.SetFolded(row.Project!, e.Key == VirtualKey.Left); break;
            case VirtualKey.F2 when row.Kind == RowKind.Chat: Rename(row); break;
            case VirtualKey.F2 when Library.Project(row.Project) is { IsDefault: false } project: _ = Dialogs.Name(project); break;
            default: return;
        }
        e.Handled = true;
    }

    private void OpenSettings(object sender, RoutedEventArgs e) => _ = Dialogs.Settings();
    private void AddProject(object sender, RoutedEventArgs e) => _ = Dialogs.NewProject();
    private void QueryChanged(AutoSuggestBox sender, AutoSuggestBoxTextChangedEventArgs args) => Refresh();
    private static SidebarLine Line(object part) => (SidebarLine)((FrameworkElement)part).DataContext;
    private void Restore(object sender, RoutedEventArgs e) { if (Library.Project(Line(sender).Row.Project) is { } project) Library.Archive(project, false); }

    // Menus

    private SidebarLine? hovered;
    private void LineEntered(object sender, PointerRoutedEventArgs e)
    {
        if (hovered is not null) hovered.Hovered = false;
        hovered = Line(sender);
        hovered.Hovered = true;
    }
    private void LineLeft(object sender, PointerRoutedEventArgs e) => Line(sender).Hovered = false;

    private void OpenMenu(object sender, RoutedEventArgs e) => MenuFor(Line(sender).Row).ShowAt((FrameworkElement)sender);
    private void ContextWanted(UIElement sender, ContextRequestedEventArgs e)
    {
        // By the pointer it comes from inside the line, by the keyboard from its container.
        var line = e.OriginalSource is ListViewItem item ? item.Content as SidebarLine : (e.OriginalSource as FrameworkElement)?.DataContext as SidebarLine;
        if (line is not { Row.HasMenu: true }) return;
        e.Handled = true;
        var menu = MenuFor(line.Row);
        if (e.TryGetPosition(sender, out var at)) menu.ShowAt(sender, new Microsoft.UI.Xaml.Controls.Primitives.FlyoutShowOptions { Position = at }); else menu.ShowAt((FrameworkElement)e.OriginalSource);
    }
    private static MenuFlyout MenuFor(SidebarRow row)
    {
        var menu = new MenuFlyout();
        void Add(string text, string glyph, Action run) => menu.Items.Add(Menus.Item(text, glyph, run));
        if (row is { Kind: RowKind.Chat, Chat: { } chat })
        {
            Add(Tr("重命名"), "\uE8AC", () => Rename(row));
            Add(Tr("移到别的项目…"), "\uE8DE", () => _ = Dialogs.Move(chat));
            if (Library.Project(row.Project) is { IsDefault: false } && Library.DefaultProject is { } home) Add(Tr("移出项目"), "\uE838", () => _ = Library.Move(chat, home.Id));
            menu.Items.Add(new MenuFlyoutSeparator());
            Add(Tr("删除对话"), "\uE74D", () => _ = Library.Delete(chat));
        }
        else if (Library.Project(row.Project) is { } project)
        {
            Add(Tr("在这里新建对话"), "\uE70F", () => Library.NewChat(project.Id));
            if (project.IsDefault) return menu;
            Add(Tr("重命名"), "\uE8AC", () => _ = Dialogs.Name(project));
            Add(Tr("归档"), "\uE7B8", () => Library.Archive(project, true));
        }
        return menu;
    }
    private static void Rename(SidebarRow row) => _ = Dialogs.Name(Library.Chats[row.Chat!]);

    // Dragging a chat to another project

    private const string Format = "StudyPal.Chat";
    private readonly DispatcherQueueTimer opening, edge;
    private ChatDrag? drag;
    private SidebarLine? lifted;
    private Point pointer;

    private void DragStarts(object sender, DragItemsStartingEventArgs e)
    {
        if (e.Items is not [SidebarLine { Row.Kind: RowKind.Chat } line])
        {
            e.Cancel = true;
            return;
        }
        e.Data.SetData(Format, line.Row.Chat);
        e.Data.RequestedOperation = DataPackageOperation.Move;
        Lift(line);
    }
    private void Lift(SidebarLine line)
    {
        lifted = line;
        lifted.Dragged = true;
        drag = new(Library, line.Row.Chat!);
        Layer.Visibility = Visibility.Visible;
    }
    private void DragEnds(ListViewBase sender, DragItemsCompletedEventArgs e) => Lay();
    /// The drag is over, wherever it ended.
    private void Lay()
    {
        opening.Stop();
        edge.Stop();
        if (lifted is not null) lifted.Dragged = false;
        (drag, lifted) = (null, null);
        Light.Opacity = 0;
        Layer.Visibility = Visibility.Collapsed;
    }
    private void DragMoves(object sender, DragEventArgs e)
    {
        if (drag is null) return;
        e.Handled = true;
        e.AcceptedOperation = Aim(e.GetPosition(Layer)) ? DataPackageOperation.Move : DataPackageOperation.None;
        // The area that lights up says it all.
        (e.DragUIOverride.IsCaptionVisible, e.DragUIOverride.IsGlyphVisible) = (false, false);
    }
    private bool Aim(Point at)
    {
        pointer = at;
        edge.Start();
        var before = drag!.Over;
        var rows = lines.Select(line => line.Row).ToList();
        var fits = drag.Aim(rows, IndexAt(at.Y));
        LightUp(drag.Area(rows));
        if (drag.Over == before) return fits;
        opening.Stop();
        // Waiting over a folded project opens it.
        if (drag.Over is { } over && Library.IsFolded(over)) opening.Start();
        return fits;
    }
    private Rect? Place(int index) => List.ContainerFromIndex(index) is ListViewItem { ActualHeight: > 0 } item
        ? item.TransformToVisual(Layer).TransformBounds(new(0, 0, item.ActualWidth, item.ActualHeight)) : null;
    private int IndexAt(double y)
    {
        for (var i = 0; i < lines.Count; i++) if (Place(i) is { } place && place.Top <= y && y < place.Bottom) return i;
        return -1;
    }
    private void LightUp((int First, int Last)? area)
    {
        // Lines far outside the view have no place. The area then reaches past the edge.
        double top = double.PositiveInfinity, bottom = double.NegativeInfinity;
        for (var i = area?.First ?? 0; i <= (area?.Last ?? -1); i++)
        {
            if (Place(i) is not { } place) continue;
            top = Math.Min(top, place.Top);
            bottom = Math.Max(bottom, place.Bottom);
        }
        (top, bottom) = (Math.Max(top, 0), Math.Min(bottom, List.ActualHeight));
        if (bottom - top < 1)
        {
            Light.Opacity = 0;
            return;
        }
        Canvas.SetLeft(Light, 4);
        Canvas.SetTop(Light, top);
        (Light.Width, Light.Height, Light.Opacity) = (Math.Max(0, List.ActualWidth - 8), bottom - top, 1);
    }
    private void DragLeaves(object sender, DragEventArgs e) => Leave();
    private void Leave()
    {
        opening.Stop();
        edge.Stop();
        drag?.Aim([], -1);
        Light.Opacity = 0;
    }
    private void Dropped(object sender, DragEventArgs e)
    {
        e.Handled = true;
        Release(e.GetPosition(Layer));
    }
    private bool Release(Point at)
    {
        if (drag is null) return false;
        var (chat, fits) = (drag.Chat, Aim(at));
        var target = drag.Over;
        Lay();
        if (fits) _ = Library.Move(chat, target!);
        return fits;
    }
    /// The list scrolls while the pointer waits at its upper or lower edge.
    private void ScrollAtEdge()
    {
        if (drag is null || Scroller(List) is not { } scroll) return;
        var step = pointer.Y < 24 ? -6 : pointer.Y > List.ActualHeight - 24 ? 6 : 0;
        if (step == 0 || !scroll.ChangeView(null, scroll.VerticalOffset + step, null, true)) return;
        Aim(pointer);
    }
    private static ScrollViewer? Scroller(DependencyObject part)
    {
        if (part is ScrollViewer found) return found;
        for (var i = 0; i < VisualTreeHelper.GetChildrenCount(part); i++) if (Scroller(VisualTreeHelper.GetChild(part, i)) is { } inner) return inner;
        return null;
    }

#if TOUR
    // The tour drags without a mouse, through the same code.
    internal void TourLift(string chat) => Lift(lines.First(line => line.Row.Chat == chat));
    internal bool TourAim(string key) => Aim(new(60, Middle_(key)));
    internal bool TourAimBelow() => Aim(new(60, List.ActualHeight - 30));
    internal bool TourDrop(string key) => Release(new(60, Middle_(key)));
    internal void TourLay() => Lay();
    internal string? TourOver => drag?.Over;
    internal double TourLight => Light.Opacity;
    internal IEnumerable<string> TourKeys => lines.Select(line => line.Row.Key);
    internal void TourSearch(string text) => Query.Text = text;
    internal MenuFlyout TourMenu(string key) => MenuFor(lines.First(line => line.Row.Key == key).Row);
    internal void TourHover(string key, bool on) => lines.First(line => line.Row.Key == key).Hovered = on;
    private double Middle_(string key) => Place(lines.IndexOf(lines.First(line => line.Row.Key == key))) is { } place ? place.Top + place.Height / 2 : throw new InvalidOperationException("no place for " + key);
#endif
}
