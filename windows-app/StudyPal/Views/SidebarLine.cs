using System.ComponentModel;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using static StudyPal.Language;

namespace StudyPal;

/// A line of the sidebar as the list shows it. It stays the same object while its row changes, so
/// that the list keeps its place, its focus and its look.
public sealed partial class SidebarLine(SidebarRow row) : INotifyPropertyChanged
{
    private static readonly PropertyChangedEventArgs Everything = new("");
    public event PropertyChangedEventHandler? PropertyChanged;
    private bool hovered, dragged;

    public SidebarRow Row { get; private set; } = row;
    public void Show(SidebarRow row)
    {
        if (Row == row) return;
        Row = row;
        PropertyChanged?.Invoke(this, Everything);
    }
    public bool Hovered { get => hovered; set => Set(ref hovered, value); }
    /// On its way to another project. It fades where it is.
    public bool Dragged { get => dragged; set => Set(ref dragged, value); }
    private void Set(ref bool field, bool value)
    {
        if (field == value) return;
        field = value;
        PropertyChanged?.Invoke(this, Everything);
    }

    private static Visibility If(bool yes) => yes ? Visibility.Visible : Visibility.Collapsed;
    private bool IsChatFound => Row is { Kind: RowKind.Chat, Detail: var detail } && detail.Length > 0;
    public string Text => Row.Text;
    public string Detail => Row.Detail;
    public string Glyph => Row.Kind switch { RowKind.Memory => "\uE8A4", RowKind.Files => "\uE7C3", RowKind.Project or RowKind.Archived => "\uE8B7", RowKind.Archive => "\uE7B8", _ => "" };
    public string Chevron => Row.Open ? "\uE70D" : "\uE76C";
    public Visibility ShowsGlyph => If(Glyph.Length > 0);
    public Visibility ShowsChevron => If(Row.Kind is RowKind.Project or RowKind.Archive);
    /// A number right after the name, a day or a project at the end of the line.
    public Visibility ShowsCount => If(Row.Kind is RowKind.Project or RowKind.Archive);
    public Visibility ShowsDay => If(IsChatFound && !Hovered);
    public Visibility ShowsMenu => If(Row.HasMenu && Hovered);
    public Visibility ShowsAdd => If(Row.Kind == RowKind.Projects);
    public Visibility ShowsRestore => If(Row.Kind == RowKind.Archived);
    public string RestoreText => Tr("恢复");
    public string AddText => Tr("新建项目");
    public string MenuText => Tr("{name}的操作", ("name", Row.Text));
    public bool Quiet => Row.Kind is RowKind.Projects or RowKind.Found or RowKind.Start or RowKind.Note or RowKind.NothingFound;
    public bool Heading => Row.Kind is RowKind.Projects or RowKind.Found;
    public double Size => Quiet ? 12 : 14;
    public double Opacity => Dragged ? 0.35 : 1;
    public TextWrapping Wrapping => Quiet ? TextWrapping.Wrap : TextWrapping.NoWrap;
    public Microsoft.UI.Xaml.Media.Brush Ink => Quiet ? Palette.Secondary : Palette.Ink;
    public Windows.UI.Text.FontWeight Weight => Heading ? Microsoft.UI.Text.FontWeights.SemiBold : Microsoft.UI.Text.FontWeights.Normal;
    /// A number stands right after the name of a project. Other names take the whole line.
    public GridLength NameWidth => Row.Kind is RowKind.Project or RowKind.Archive ? GridLength.Auto : new(1, GridUnitType.Star);
    public double NameLimit => Row.Kind is RowKind.Project or RowKind.Archive ? 150 : double.PositiveInfinity;
    /// Chats begin below the name of their project, or at the edge among search results.
    public Thickness Inset => new(Row.Kind switch { RowKind.Chat when Row.Nested => 44, RowKind.Note => 34, RowKind.Archived => 20, _ => 0 }, 0, 0, 0);

    /// What a screen reader says for the line.
    public override string ToString() => Row.Kind switch
    {
        RowKind.Project or RowKind.Archive => $"{Row.Text}, {Row.Detail}, {Tr(Row.Open ? "已展开" : "已折叠")}",
        RowKind.Chat => $"{Row.Text}, {Row.Detail}",
        _ => Row.Text,
    };
}

/// Headings and notes are no buttons.
public sealed partial class LineStyles : StyleSelector
{
    public Style? Line { get; set; }
    public Style? Note { get; set; }
    protected override Style? SelectStyleCore(object item, DependencyObject container) => item is SidebarLine { Quiet: true } ? Note : Line;
}
