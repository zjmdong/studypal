using System.Text.Encodings.Web;
using System.Text.Json;
using System.Text.Json.Nodes;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using static StudyPal.Language;

namespace StudyPal;

/// What was sent and what came back in recent turns.
sealed partial class DeveloperPanel : UserControl
{
    private static Developer Developer => App.Developer;
    private static readonly string[] Blocks = ["稳定前缀", "项目与档案", "召回", "检查点", "最近回合", "场景", "本轮输入"];
    private static readonly JsonSerializerOptions Pretty = new() { WriteIndented = true, Encoder = JavaScriptEncoder.UnsafeRelaxedJsonEscaping, TypeInfoResolver = Shapes.Default };
    private static readonly FontFamily Mono = new("Cascadia Mono, Consolas, Microsoft YaHei UI");
    private readonly Button demo = new(), export = new();
    private readonly TextBlock said = Parts.Line("", 13, Palette.Secondary), none = Parts.Text(Tr("暂无回合记录"), ink: Palette.Secondary);
    private readonly ListView turns = new() { SelectionMode = ListViewSelectionMode.Single };
    private readonly ScrollViewer detail = new() { Padding = new(20, 4, 16, 12) };
    private readonly Grid page;
    private List<string> listed = [];
    private JsonNode? shown;

    public DeveloperPanel()
    {
        demo.Content = Tr("运行演示回合");
        demo.Click += (_, _) => _ = Developer.Demo();
        export.Content = Tr("导出本轮");
        export.Click += (_, _) => _ = Developer.Export();
        said.IsTextSelectionEnabled = true;
        var head = Parts.Columns(10, Parts.Rest, GridLength.Auto, GridLength.Auto);
        head.Children.Add(said);
        head.Children.Add(demo.At(1));
        head.Children.Add(export.At(2));
        turns.Named(Tr("开发者面板"), tip: false);
        turns.SelectionChanged += (_, _) => { if (turns.SelectedIndex >= 0 && turns.SelectedIndex < listed.Count) Developer.Select(listed[turns.SelectedIndex]); };
        page = Parts.Columns(0, new(210), new(1), Parts.Rest);
        page.Children.Add(turns);
        page.Children.Add(new Border { Background = Palette.Divider }.At(1));
        page.Children.Add(detail.At(2));
        (none.HorizontalAlignment, none.VerticalAlignment) = (HorizontalAlignment.Center, VerticalAlignment.Center);
        Content = new Grid { Width = 780, Height = 440, RowSpacing = 12, RowDefinitions = { new() { Height = GridLength.Auto }, new() }, Children = { head, page.At(0, 1), none.At(0, 1) } };
        Show();
        this.Lives(() =>
        {
            Developer.Changed += Show;
            Developer.Open = true;
        }, () =>
        {
            Developer.Changed -= Show;
            Developer.Open = false;
        });
    }
    private void Show()
    {
        demo.Visibility = Developer.HasDemo ? Visibility.Visible : Visibility.Collapsed;
        demo.IsEnabled = !Developer.Playing;
        if (said.Text != Developer.Said)
        {
            said.Text = Developer.Said;
            ToolTipService.SetToolTip(said, Developer.Said);
            said.Announce();
        }
        var current = Developer.Current;
        export.IsEnabled = current is not null;
        page.Visibility = current is null ? Visibility.Collapsed : Visibility.Visible;
        none.Visibility = current is null ? Visibility.Visible : Visibility.Collapsed;
        List<string> ids = [.. Developer.Rows.Select(Developer.Id)];
        if (!ids.SequenceEqual(listed))
        {
            listed = [];
            turns.Items.Clear();
            foreach (var row in Developer.Rows)
            {
                var id = Developer.Id(row);
                var short_ = Parts.Line(id.Length > 8 ? id[^8..] : id, 12, Palette.Secondary);
                short_.FontFamily = Mono;
                turns.Items.Add(new ListViewItem { Padding = new(12, 7, 8, 8), Content = new StackPanel { Children = { Parts.Line(row.At("capability").Text() ?? "", strong: true), Parts.Line(row.At("model").Text() ?? "", 13, Palette.Secondary), short_ } } });
            }
            listed = ids;
        }
        if (current is null) return;
        turns.SelectedIndex = listed.IndexOf(Developer.Id(current));
        if (Json.Same(shown, current)) return;
        // The same turn may have grown. Another one starts at its top.
        var same = Developer.Id(shown) == Developer.Id(current);
        shown = current;
        detail.Content = Detail(current);
        if (!same) detail.ChangeView(null, 0, null, true);
    }
    private static StackPanel Detail(JsonNode record)
    {
        var (id, usage) = (Developer.Id(record), record.At("usage"));
        var state = record.At("status").Text() switch { "completed" => "已完成", "cancelled" => "已取消", "failed" => "失败", _ => "进行中" };
        var status = Parts.Text(Tr(state) + " · " + id, 13, Palette.Secondary);
        status.IsTextSelectionEnabled = true;
        string? Time(string key) => record.At(key).Number() is { } ms ? $"{(long)ms} ms" : null;
        var page = new StackPanel
        {
            Spacing = 10,
            Children =
            {
                new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Children = { Parts.Line(record.At("capability").Text() ?? "", 15, strong: true), Parts.Line(record.At("model").Text() ?? "", ink: Palette.Secondary) } },
                status,
                new StackPanel
                {
                    Orientation = Orientation.Horizontal, Spacing = 28,
                    Children =
                    {
                        Metric("首字", Time("first_ms")), Metric("总耗时", Time("total_ms")),
                        Metric("输入 / 缓存 / 输出", usage is JsonObject ? string.Join(" / ", new[] { "input", "cached", "output" }.Select(key => ((long)(usage.At(key).Number() ?? 0)).ToString())) : null),
                    },
                },
                Section("上下文账本", [.. record.At("ledgers").Items()], Ledger, open: true),
            },
        };
        foreach (var (title, key) in new[] { ("已发送的消息", "requests"), ("工具调用和结果", "tools"), ("压缩记录", "compactions"), ("错误", "errors") }) page.Children.Add(Section(title, [.. record.At(key).Items()], Raw));
        return page;
    }
    private static StackPanel Metric(string name, string? value) => new() { Children = { Parts.Text(Tr(name), 13, Palette.Secondary), Parts.Text(value ?? "—", strong: true) } };
    private static Expander Section(string title, List<JsonNode?> items, Func<JsonNode?, UIElement> row, bool open = false)
    {
        var part = new Expander { Header = Parts.Line(Tr(title), strong: true), HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch };
        // Long records are only drawn for someone who looks.
        void Fill()
        {
            if (part.Content is not null) return;
            var rows = new StackPanel { Spacing = 8 };
            if (items.Count == 0) rows.Children.Add(Parts.Text(Tr("无记录"), ink: Palette.Secondary));
            foreach (var item in items) rows.Children.Add(row(item));
            part.Content = rows;
        }
        part.Expanding += (_, _) => Fill();
        if (open)
        {
            Fill();
            part.IsExpanded = true;
        }
        return part;
    }
    private static Border Raw(JsonNode? value)
    {
        var text = Parts.Text(value?.ToJsonString(Pretty) ?? "null", 12);
        (text.FontFamily, text.IsTextSelectionEnabled) = (Mono, true);
        return new() { Background = Palette.Tint, CornerRadius = new(6), Padding = new(10), Child = text };
    }
    private static Grid Ledger(JsonNode? ledger)
    {
        var grid = Parts.Columns(20, GridLength.Auto, GridLength.Auto, Parts.Rest);
        grid.RowSpacing = 5;
        void Row(int at, Brush ink, params string[] cells)
        {
            grid.RowDefinitions.Add(new() { Height = GridLength.Auto });
            for (var i = 0; i < cells.Length; i++)
            {
                var cell = Parts.Text(cells[i], 13, ink).At(i, at);
                cell.IsTextSelectionEnabled = true;
                grid.Children.Add(cell);
            }
        }
        Row(0, Palette.Secondary, Tr("上下文块"), "Token", Tr("条目"));
        var blocks = ledger.At("blocks").Items().ToList();
        for (var i = 0; i < blocks.Count; i++)
        {
            var entries = string.Join(", ", blocks[i].At("entries").Items().Select(entry => entry.Text() ?? entry?.ToJsonString(Pretty) ?? "null"));
            Row(i + 1, Palette.Ink, i < Blocks.Length ? Tr(Blocks[i]) : "", ((long)(blocks[i].At("tokens").Number() ?? 0)).ToString(), entries.Length > 0 ? entries : "—");
        }
        return grid;
    }
}
