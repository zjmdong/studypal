using System.Globalization;
using static StudyPal.Language;

namespace StudyPal;

public enum RowKind { Memory, Files, Start, Project, Chat, Note, Archive, Archived, NothingFound }

/// One line of the sidebar. `Key` stays the same while the line stands for the same thing.
public sealed record SidebarRow(RowKind Kind, string Key, string Text, string Detail = "", string? Project = null, string? Chat = null, bool Open = false, bool HasMenu = false, bool Nested = false);

/// The lines of the sidebar, from top to bottom.
public static class Sidebar
{
    /// These stay in their place.
    public static List<SidebarRow> Places() => [new(RowKind.Memory, "memory", Tr("记忆")), new(RowKind.Files, "files", Tr("文件"))];
    /// The heading above the lines that scroll.
    public static string Heading(string query) => Tr(string.IsNullOrWhiteSpace(query) ? "项目" : "找到的对话");
    /// The lines that scroll: the projects with their chats, or what a search has found.
    public static List<SidebarRow> Rows(Library library, string query, bool archiveOpen)
    {
        List<SidebarRow> rows = [];
        SidebarRow Line(ChatSummary chat, string detail) => new(RowKind.Chat, "chat " + chat.Id, library.Title(chat), detail, library.Owner(chat)?.Id, chat.Id, HasMenu: true);
        if (!string.IsNullOrWhiteSpace(query))
        {
            rows.AddRange(library.Search(query).Select(chat => Line(chat, library.Owner(chat) is { } owner ? library.Name(owner) : "")));
            if (rows.Count == 0) rows.Add(new(RowKind.NothingFound, "nothing", Tr("没有找到相符的对话。")));
            return rows;
        }
        if (library is { Loaded: true, Chats.Count: 0, Projects.Count: < 2 }) rows.Add(new(RowKind.Start, "start", Tr("开始对话后，会在这里找到记录。")));
        else
        {
            foreach (var project in library.Projects.Where(p => !p.Archived))
            {
                var chats = library.ChatsIn(project).ToList();
                var open = !library.IsFolded(project.Id);
                rows.Add(new(RowKind.Project, "project " + project.Id, library.Name(project), chats.Count.ToString(CultureInfo.InvariantCulture), project.Id, Open: open, HasMenu: true));
                if (!open) continue;
                if (chats.Count == 0) rows.Add(new(RowKind.Note, "note " + project.Id, Tr("还没有对话，可以把对话拖到这里。"), Project: project.Id));
                rows.AddRange(chats.Select(chat => Line(chat, DayText(chat.Updated)) with { Nested = true }));
            }
        }
        var archived = library.Projects.Where(p => p.Archived).ToList();
        if (archived.Count == 0) return rows;
        rows.Add(new(RowKind.Archive, "archive", Tr("已归档的项目"), archived.Count.ToString(CultureInfo.InvariantCulture), Open: archiveOpen));
        if (archiveOpen) rows.AddRange(archived.Select(p => new SidebarRow(RowKind.Archived, "archived " + p.Id, p.Name, Project: p.Id)));
        return rows;
    }

    public static string DayText(long time, DateTime? now = null)
    {
        var (date, today) = (DateTimeOffset.FromUnixTimeMilliseconds(time).LocalDateTime, now ?? DateTime.Now);
        var days = (today.Date - date.Date).Days;
        if (days <= 0) return Tr("今天");
        if (days == 1) return Tr("昨天");
        var format = IsEnglish ? "d MMM" : "M月d日";
        if (date.Year != today.Year) format = IsEnglish ? "d MMM yyyy" : "yyyy年M月d日";
        return date.ToString(format, CultureInfo.InvariantCulture);
    }
}

/// A chat on its way to another project: which project takes it, and which lines light up for it.
public sealed class ChatDrag(Library library, string chat)
{
    public string Chat { get; } = chat;
    /// The project under the pointer that can take the chat.
    public string? Over { get; private set; }

    /// The pointer is over the line at `index`, or over none. Every line of a project counts as the project.
    /// Returns whether a drop here would do something.
    public bool Aim(IReadOnlyList<SidebarRow> rows, int index)
    {
        var owner = library.Chats.TryGetValue(Chat, out var summary) ? library.Owner(summary)?.Id : null;
        var row = index >= 0 && index < rows.Count ? rows[index] : null;
        var project = row?.Kind is RowKind.Project or RowKind.Chat or RowKind.Note ? row.Project : null;
        // Its own project has nothing to gain from a drop.
        Over = project == owner || owner is null ? null : project;
        return Over is not null;
    }
    /// The first and the last line of the project under the pointer.
    public (int First, int Last)? Area(IReadOnlyList<SidebarRow> rows)
    {
        if (Over is null) return null;
        var lines = Enumerable.Range(0, rows.Count).Where(i => rows[i].Project == Over && rows[i].Kind is not RowKind.Archived).ToList();
        return lines.Count == 0 ? null : (lines[0], lines[^1]);
    }
}
