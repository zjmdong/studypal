using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Documents;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Shapes;
using Microsoft.UI.Input;
using Windows.ApplicationModel.DataTransfer;
using Windows.System;
using Windows.UI.Core;
using static StudyPal.Language;

namespace StudyPal;

/// Markdown and formulas as native text that can be selected from end to end.
/// Copying gives the source of each formula.
public sealed partial class RichTextView : Grid
{
    private static readonly FontFamily Mono = new("Cascadia Mono, Consolas, Microsoft YaHei UI");
    private const double LineOf16 = 26;

    private readonly double size;
    private readonly bool quiet;
    private readonly RichTextBlock text = new() { TextWrapping = TextWrapping.Wrap, IsTextSelectionEnabled = true };
    /// Behind the text: what stands for code, quotes and rules.
    private readonly Canvas under = new() { IsHitTestVisible = false };
    private readonly List<(Paragraph First, Paragraph Last, string Kind, double Indent, Rectangle Shape)> frames = [];
    /// What copying gives for the parts that are not text.
    private readonly Dictionary<Inline, string> sources = [];
    private readonly List<(FrameworkElement Part, Action<double> Fit)> wide = [];
    private List<RichBlock> blocks = [];
    private double scale, room;
    private string source;
    /// How much there was of everything before each block, so that text which grows keeps its beginning.
    private readonly List<(int Lines, int Frames, int Marked, int Reacting, int Wide)> starts = [];

    /// `quiet` text is in the second colour.
    public RichTextView(string source, double size = 16, bool quiet = false)
    {
        (this.size, this.quiet, this.source) = (size, quiet, source);
        Children.Add(under);
        Children.Add(text);
        text.FontSize = size;
        text.Foreground = quiet ? Palette.Secondary : Palette.Ink;
        text.LineHeight = LineOf16 / 16 * size;
        text.SelectionHighlightColor = new SolidColorBrush((Windows.UI.Color)Application.Current.Resources["SystemAccentColor"]);
        // The system's own copy command would leave the formulas out.
        text.SelectionFlyout = null;
        var menu = new MenuFlyout();
        menu.Opening += (_, _) =>
        {
            menu.Items.Clear();
            menu.Items.Add(Menus.Item(Tr("复制"), "\uE8C8", Copy, "Ctrl+C", text.SelectedText.Length > 0));
            menu.Items.Add(Menus.Item(Tr("全选"), "\uE8B3", text.SelectAll, "Ctrl+A"));
        };
        text.ContextFlyout = menu;
        text.PreviewKeyDown += (_, e) =>
        {
            if (e.Key is not (VirtualKey.C or VirtualKey.Insert) || !InputKeyboardSource.GetKeyStateForCurrentThread(VirtualKey.Control).HasFlag(CoreVirtualKeyStates.Down)) return;
            e.Handled = true;
            Copy();
        };
        text.SelectionChanged += (_, _) => Selecting();
        text.SizeChanged += (_, _) => Fit();
        SizeChanged += (_, _) => Fit();
        Loaded += (_, _) =>
        {
            XamlRoot.Changed += Rescaled;
            Rescaled(XamlRoot, null);
        };
        Unloaded += (_, _) => { if (XamlRoot is { } root) root.Changed -= Rescaled; };
        scale = App.Window?.Content?.XamlRoot?.RasterizationScale ?? 1;
        blocks = RichText.Parse(source);
        Build(0);
    }

    /// Shows another text. What it has in common with the present one at its beginning stays as it is.
    public void Show(string source, bool growing = false)
    {
        if (source == this.source) return;
        this.source = source;
        var before = blocks;
        blocks = RichText.Parse(source, !growing);
        var same = 0;
        while (same < before.Count && same < blocks.Count && RichText.Same(before[same], blocks[same])) same++;
        Build(same);
    }
    /// Formulas are drawn for the pixels of one screen.
    private void Rescaled(XamlRoot root, XamlRootChangedEventArgs? _)
    {
        if (root.RasterizationScale == scale) return;
        scale = root.RasterizationScale;
        Build(0);
    }

    // Building

    private struct Place
    {
        public double Indent;
        /// A list marker waiting for the first line of its item.
        public string? Marker;
        public bool Tight, Quoted;
        public readonly Brush Ink => Quoted ? Palette.Secondary : Palette.Ink;
    }
    /// Builds everything from one block on.
    private void Build(int from)
    {
        if (from == 0) sources.Clear();
        if (from < starts.Count)
        {
            var start = starts[from];
            static void Cut<T>(List<T> list, int count) => list.RemoveRange(count, list.Count - count);
            while (text.Blocks.Count > start.Lines) text.Blocks.RemoveAt(text.Blocks.Count - 1);
            while (under.Children.Count > start.Frames) under.Children.RemoveAt(under.Children.Count - 1);
            foreach (var (part, _) in reacting.Skip(start.Reacting)) chosen.Remove(part);
            Cut(frames, start.Frames);
            Cut(marked, start.Marked);
            Cut(reacting, start.Reacting);
            Cut(wide, start.Wide);
            Cut(starts, from);
        }
        // Colours behind words come after the frames, and are drawn again.
        while (under.Children.Count > frames.Count) under.Children.RemoveAt(under.Children.Count - 1);
        var fitted = wide.Count;
        Add(blocks, new Place { Quoted = quiet }, from, true);
        if (room > 0) foreach (var (_, fit) in wide.Skip(fitted)) fit(room);
        AutomationProperties.SetName(text, RichText.Plain(blocks));
        Fit();
        Selecting();
    }
    private void Add(List<RichBlock> some, Place place, int from = 0, bool top = false)
    {
        for (var i = from; i < some.Count; i++)
        {
            if (top) starts.Add((text.Blocks.Count, frames.Count, marked.Count, reacting.Count, wide.Count));
            var block = some[i];
            var gap = i > 0 ? size * 0.6 : place.Tight ? size * 0.25 : size * 0.6;
            switch (block.K)
            {
                case "h":
                    var heading = Line(place, size * 0.9);
                    heading.FontWeight = FontWeights.SemiBold;
                    heading.FontSize = block.N <= 2 ? size + 2 : size;
                    Fill(heading, block.R!, heading.FontSize, place.Ink);
                    break;
                case "math":
                    var formula = Line(place, gap);
                    formula.TextAlignment = TextAlignment.Center;
                    Fill(formula, [new RichRun(F: block.F)], size, place.Ink);
                    break;
                case "list":
                    for (var n = 0; n < block.Items!.Count; n++)
                    {
                        var inner = place with { Marker = RichText.Marker(block, n), Indent = place.Indent + size * 1.55, Tight = n > 0 || place.Tight };
                        var item = block.Items[n];
                        // An item that starts with something else than text needs a line for its marker.
                        if (item.Count == 0 || item[0].K is not ("p" or "h")) item = [new("p", R: []), .. item];
                        Add(item, inner);
                    }
                    break;
                case "code":
                    var code = Line(place, gap + 8, right: 10, bottom: 8 + size * 0.6, inset: 10);
                    code.FontFamily = Mono;
                    code.FontSize = size - 2;
                    code.LineHeight = size * 1.35;
                    Lines(code, block.T!, piece => new Run { Text = piece });
                    Frame(code, code, "code", place.Indent);
                    break;
                case "quote":
                    var before = text.Blocks.Count;
                    Add(block.B!, place with { Indent = place.Indent + 13, Quoted = true, Tight = false, Marker = null });
                    if (text.Blocks.Count > before) Frame((Paragraph)text.Blocks[before], (Paragraph)text.Blocks[^1], "quote", place.Indent);
                    break;
                case "table":
                    var holder = Line(place, gap);
                    List<Action<bool>> painted = [];
                    var table = Keep(new InlineUIContainer { Child = Table(block.Rows!, place, painted) }, RichText.Plain(block.Rows!));
                    holder.Inlines.Add(table);
                    reacting.Add((table, on => painted.ForEach(paint => paint(on))));
                    break;
                case "hr":
                    var rule = Line(place, gap);
                    rule.LineHeight = 8;
                    rule.FontSize = 4;
                    rule.Inlines.Add(new Run { Text = " " });
                    Frame(rule, rule, "hr", place.Indent);
                    break;
                default:
                    Fill(Line(place, gap), block.R!, size, place.Ink);
                    break;
            }
            // Only the first line of an item carries its marker.
            place.Marker = null;
            place.Tight = false;
        }
    }
    private Paragraph Line(Place place, double before, double right = 0, double bottom = 0, double inset = 0)
    {
        var line = new Paragraph { Margin = new(place.Indent + inset, text.Blocks.Count == 0 ? before - size * 0.6 : before, right, bottom), Foreground = place.Ink };
        if (line.Margin.Top < 0) line.Margin = line.Margin with { Top = 0 };
        if (place.Marker is { } marker)
        {
            // It hangs before the text, ending at the same place for every number.
            var label = new TextBlock { Text = marker, FontSize = size, Foreground = place.Ink };
            var width = size * 1.55;
            line.TextIndent = -width;
            var part = Keep(new InlineUIContainer { Child = OnBaseline(label, width, size * 0.45) }, marker + " ");
            line.Inlines.Add(part);
            var ink = place.Ink;
            reacting.Add((part, on => label.Foreground = on ? White : ink));
        }
        text.Blocks.Add(line);
        return line;
    }
    private Inline Keep(Inline part, string source)
    {
        sources[part] = source;
        return part;
    }
    /// Text in a box that ends at its baseline, because a box inside a line stands on the baseline.
    private static Canvas OnBaseline(TextBlock label, double width, double gap)
    {
        label.Measure(new(double.PositiveInfinity, double.PositiveInfinity));
        Canvas.SetLeft(label, width - gap - label.DesiredSize.Width);
        return new() { Width = width, Height = label.BaselineOffset, Children = { label } };
    }
    private void Frame(Paragraph first, Paragraph last, string kind, double indent)
    {
        var shape = new Rectangle { Fill = kind == "code" ? Palette.Tint : Palette.Divider };
        if (kind == "code") (shape.RadiusX, shape.RadiusY) = (6, 6);
        under.Children.Add(shape);
        frames.Add((first, last, kind, indent, shape));
    }
    private static void Lines(Paragraph line, string piece, Func<string, Inline> make)
    {
        var parts = piece.Split('\n');
        for (var i = 0; i < parts.Length; i++)
        {
            if (i > 0) line.Inlines.Add(new LineBreak());
            if (parts[i].Length > 0) line.Inlines.Add(make(parts[i]));
        }
    }
    private void Fill(Paragraph line, List<RichRun> runs, double size, Brush ink)
    {
        // A line without any letter has no baseline of its own.
        if (runs.Any(run => run.F is ['I', ..]) && !runs.Any(run => run.T is { Length: > 0 })) line.Inlines.Add(Keep(new Run { Text = "\u00A0", CharacterSpacing = -400 }, ""));
        foreach (var run in runs)
        {
            if (run.F is { } key)
            {
                var picture = FormulaPicture.Draw(key, size, scale, ink);
                var part = Keep(new InlineUIContainer { Child = picture.Box }, RichText.Source(key));
                line.Inlines.Add(part);
                reacting.Add((part, on => picture.Paint(on ? White : ink)));
                if (picture.Width > 200) wide.Add((picture.Box, room => picture.Fit(room - line.Margin.Left)));
                // What hangs far below the line must not touch the next one.
                if (key[0] == 'I' && picture.Below > size * 0.8) line.LineHeight = Math.Max(line.LineHeight, text.LineHeight + 2 * (picture.Below - size * 0.8));
                continue;
            }
            Lines(line, run.T ?? "", piece =>
            {
                var part = new Run { Text = piece };
                if (run.B) part.FontWeight = FontWeights.SemiBold;
                if (run.I) part.FontStyle = Windows.UI.Text.FontStyle.Italic;
                if (run.S) part.TextDecorations = Windows.UI.Text.TextDecorations.Strikethrough;
                if (run.C) (part.FontFamily, part.FontSize) = (Mono, size - 1.5);
                if (run.C || run.M) marked.Add((part, run.C ? Palette.Tint : Palette.Marked));
                if (run.A is not { } address) return part;
                var link = new Hyperlink { Inlines = { part }, Foreground = Palette.Brand, UnderlineStyle = UnderlineStyle.None };
                link.Click += (_, _) => App.Library.Report(App.Backend.OpenLink(address));
                return link;
            });
        }
    }
    /// Short code and marked text, which have a colour behind them wherever they stand in the lines.
    private readonly List<(Run Part, Brush Brush)> marked = [];
    private static void Highlight(IEnumerable<(Run Part, Brush Brush)> some, Canvas under)
    {
        foreach (var (part, brush) in some)
        {
            var (at, end) = (part.ContentStart, part.ContentEnd);
            double left = 0, right = 0, top = double.NaN, bottom = 0;
            for (var i = 0; at.Offset + i <= end.Offset; i++)
            {
                var place = at.GetPositionAtOffset(i, LogicalDirection.Forward).GetCharacterRect(i > 0 ? LogicalDirection.Backward : LogicalDirection.Forward);
                // The next line begins further to the left.
                if (place.Left < right - 0.5) Close();
                if (double.IsNaN(top)) (left, top) = (place.Left, place.Top);
                (right, bottom) = (place.Right, place.Bottom);
            }
            Close();

            void Close()
            {
                if (right > left)
                {
                    var shape = new Rectangle { Fill = brush, Width = right - left + 4, Height = Math.Max(0, bottom - top - 2), RadiusX = 4, RadiusY = 4 };
                    Canvas.SetLeft(shape, left - 2);
                    Canvas.SetTop(shape, top + 1);
                    under.Children.Add(shape);
                }
                top = double.NaN;
            }
        }
    }
    /// Formulas and tables do not turn white by themselves when they are selected.
    private readonly List<(Inline Part, Action<bool> Choose)> reacting = [];
    private readonly HashSet<Inline> chosen = [];
    private void Selecting()
    {
        var (from, to) = text.SelectedText.Length > 0 ? (text.SelectionStart.Offset, text.SelectionEnd.Offset) : (0, 0);
        foreach (var (part, choose) in reacting)
        {
            var now = part.ElementEnd.Offset > from && part.ElementStart.Offset < to;
            if (now ? chosen.Add(part) : chosen.Remove(part)) choose(now);
        }
    }
    private static readonly SolidColorBrush White = new(Microsoft.UI.Colors.White);

    private Border Table(List<List<RichCell>> rows, Place place, List<Action<bool>> painted)
    {
        var grid = new Grid();
        List<(int Column, double Natural)> cells = [];
        for (var column = 0; column < rows.Max(row => row.Count); column++) grid.ColumnDefinitions.Add(new() { Width = GridLength.Auto });
        for (var y = 0; y < rows.Count; y++)
        {
            grid.RowDefinitions.Add(new() { Height = GridLength.Auto });
            for (var x = 0; x < rows[y].Count; x++)
            {
                var cell = rows[y][x];
                var behind = new Canvas();
                var words = new RichTextBlock { FontSize = size, LineHeight = text.LineHeight, IsTextSelectionEnabled = false, TextWrapping = TextWrapping.Wrap, Foreground = place.Ink };
                var line = new Paragraph { TextAlignment = cell.Align switch { "center" => TextAlignment.Center, "right" => TextAlignment.Right, _ => TextAlignment.Left } };
                if (cell.Head) line.FontWeight = FontWeights.SemiBold;
                words.Blocks.Add(line);
                var (before, formulas) = (marked.Count, reacting.Count);
                Fill(line, cell.R, size, place.Ink);
                List<(Run, Brush)> own = [.. marked.Skip(before)];
                marked.RemoveRange(before, own.Count);
                words.SizeChanged += (_, _) =>
                {
                    behind.Children.Clear();
                    Highlight(own, behind);
                };
                var box = new Border { Child = new Grid { Children = { behind, words } }, Padding = new(10, 5, 10, 5), BorderBrush = Palette.Divider, BorderThickness = new(x > 0 ? 1 : 0, y > 0 ? 1 : 0, 0, 0) };
                if (cell.Head) box.Background = Palette.Tint;
                SetColumn(box, x);
                SetRow(box, y);
                grid.Children.Add(box);
                painted.Add(on =>
                {
                    words.Foreground = line.Foreground = on ? White : place.Ink;
                    behind.Visibility = on ? Visibility.Collapsed : Visibility.Visible;
                    if (cell.Head) box.Background = on ? null : Palette.Tint;
                });
                foreach (var (_, choose) in reacting.Skip(formulas)) painted.Add(choose);
                reacting.RemoveRange(formulas, reacting.Count - formulas);
                words.Measure(new(double.PositiveInfinity, double.PositiveInfinity));
                cells.Add((x, words.DesiredSize.Width + 21));
            }
        }
        var outer = new Border { Child = grid, BorderBrush = Palette.Divider, BorderThickness = new(1), CornerRadius = new(6), HorizontalAlignment = HorizontalAlignment.Left };
        AutomationProperties.SetName(outer, RichText.Plain(rows));
        // As wide as its content, unless that is wider than the reply.
        var widths = cells.GroupBy(cell => cell.Column).OrderBy(c => c.Key).Select(column => column.Max(cell => cell.Natural)).ToList();
        wide.Add((outer, room =>
        {
            room -= place.Indent + 2;
            var narrow = Math.Min(room / widths.Count, 70);
            var share = widths.Sum() <= room ? 1 : (room - narrow * widths.Count) / Math.Max(1, widths.Sum(w => Math.Max(0, w - narrow)));
            for (var i = 0; i < widths.Count; i++) grid.ColumnDefinitions[i].Width = share >= 1 ? GridLength.Auto : new(Math.Min(widths[i], narrow) + Math.Max(0, widths[i] - narrow) * share);
        }));
        return outer;
    }

    // Layout

    protected override Windows.Foundation.Size MeasureOverride(Windows.Foundation.Size available)
    {
        // Wide formulas and tables have to know the room before the text is laid out.
        if (!double.IsInfinity(available.Width) && Math.Abs(available.Width - room) > 0.5)
        {
            room = available.Width;
            foreach (var (_, fit) in wide) fit(room);
        }
        return base.MeasureOverride(available);
    }
    private void Fit()
    {
        if (text.ActualWidth <= 0) return;
        while (under.Children.Count > frames.Count) under.Children.RemoveAt(under.Children.Count - 1);
        Highlight(marked, under);
        foreach (var (first, last, kind, indent, shape) in frames)
        {
            var top = first.ContentStart.GetCharacterRect(LogicalDirection.Forward);
            var end = last.ContentEnd.GetCharacterRect(LogicalDirection.Backward);
            var (from, to) = (top.Top, end.Bottom);
            shape.Width = kind == "quote" ? 3 : Math.Max(0, ActualWidth - indent);
            Canvas.SetLeft(shape, indent);
            if (kind == "code") (from, to) = (from - 8, to + 8);
            if (kind == "hr") (from, to) = ((from + to) / 2, (from + to) / 2 + 1);
            Canvas.SetTop(shape, from);
            shape.Height = Math.Max(0, to - from);
        }
    }

    // Copying

    private void Copy()
    {
        if (Selected() is not { Length: > 0 } words) return;
        var data = new DataPackage();
        data.SetText(words);
        Clipboard.SetContent(data);
    }
    private string Selected()
    {
        if (text.SelectionStart is not { } start || text.SelectionEnd is not { } end) return "";
        var (from, to) = (start.Offset, end.Offset);
        List<string> lines = [];
        foreach (var block in text.Blocks.OfType<Paragraph>())
        {
            if (block.ElementEnd.Offset <= from || block.ElementStart.Offset >= to) continue;
            lines.Add(string.Concat(block.Inlines.Select(Piece)));
        }
        return string.Join("\n", lines);

        string Piece(Inline part)
        {
            if (part is Hyperlink link) return string.Concat(link.Inlines.Select(Piece));
            var (first, last) = (part.ElementStart.Offset, part.ElementEnd.Offset);
            if (last <= from || first >= to) return "";
            if (sources.TryGetValue(part, out var source)) return source;
            if (part is LineBreak) return "\n";
            if (part is not Run run) return "";
            var begin = Math.Clamp(from - run.ContentStart.Offset, 0, run.Text.Length);
            return run.Text[begin..Math.Clamp(to - run.ContentStart.Offset, begin, run.Text.Length)];
        }
    }
#if TOUR
    internal string SelectAllAndCopy()
    {
        text.SelectAll();
        return Selected();
    }
    internal RichTextBlock Block => text;
    internal string Selection => Selected();
#endif
}
