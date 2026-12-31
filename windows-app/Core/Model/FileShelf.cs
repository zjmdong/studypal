using System.Text.Json;
using System.Text.Json.Nodes;
using static StudyPal.Language;

namespace StudyPal;

public sealed record ShelfItem(string Id, string Name, string Kind, string Chat, double? Size, int? Pages, int Count, string? Cover, long At)
{
    public bool IsCamera => Kind == "camera";
    public string Title => IsCamera ? Tr("学习时拍的画面") : Name;
}
public sealed record ShelfPhotos(string Title, IReadOnlyList<(string Id, string Name)> Items);

/// Files of every conversation, with the desk photos of one conversation as one entry.
public sealed class FileShelf(Library library, Backend backend, DiskSpace space)
{
    public static readonly (string Key, string Name)[] Kinds = [("", "全部"), ("image", "图片"), ("pdf", "PDF"), ("text", "文本"), ("camera", "学习时拍的")];
    private const int Page = 40;
    private int ticket;
    private bool reading;
    private List<Source> sources = [];
    private string query = "", project = "", kind = "";

    /// Null until they are read.
    public IReadOnlyList<ShelfItem>? Items { get; private set; }
    public bool More { get; private set; }
    public event Action? Changed;
    public Func<Choice, Task<bool>> Ask { get; set; } = _ => Task.FromResult(false);
    public Func<FileData, Task> Show { get; set; } = _ => Task.CompletedTask;
    public Func<ShelfPhotos, Task> ShowPhotos { get; set; } = _ => Task.CompletedTask;

    public string Query { get => query; set => Narrow(ref query, value, 200); }
    public string Project { get => project; set => Narrow(ref project, value); }
    public string Kind { get => kind; set => Narrow(ref kind, value); }
    public bool IsNarrowed => query.Length + project.Length + kind.Length > 0;
    private void Narrow(ref string what, string value, int after = 0)
    {
        if (what == value) return;
        what = value;
        Load(after);
    }

    /// Rows of one kind, newest first, read page by page.
    private sealed class Source(Func<int, Task<List<ShelfItem>>> read)
    {
        public Func<int, Task<List<ShelfItem>>> Read { get; } = read;
        public Queue<ShelfItem> Rows { get; set; } = [];
        public int Offset { get; set; }
        public bool Done { get; set; }
    }
    public async Task Open()
    {
        if (project.Length > 0 && library.Project(project) is null) project = "";
        await space.Load();
        Load();
    }
    public async void Load(int after = 0)
    {
        var mine = ++ticket;
        var (words, place, wanted) = (query.Trim() is { Length: > 0 } typed ? typed : null, project.Length > 0 ? project : null, kind);
        sources = [];
        if (wanted != "camera")
            sources.Add(new(async offset => [.. (await backend.Files(wanted.Length > 0 ? wanted : null, "upload", place, null, words, offset, Page)).Select(row =>
                new ShelfItem(row.At("id").Text() ?? "", row.At("name").Text() ?? "", row.At("kind").Text() ?? "", row.At("conversation_id").Text() ?? "", row.At("size").Number(), (int?)row.At("pages").Number(), 0, null, (long)(row.At("created_at").Number() ?? 0)))]));
        if (wanted is "" or "camera")
            sources.Add(new(async offset => [.. (await backend.CameraSessions(place, words, offset, Page)).Select(row =>
            {
                var chat = row.At("conversation_id").Text() ?? "";
                return new ShelfItem("camera-" + chat, "", "camera", chat, row.At("size").Number(), null, (int)(row.At("count").Number() ?? 0), row.At("cover_id").Text(), (long)(row.At("latest_at").Number() ?? 0));
            })]));
        reading = false;
        if (after > 0) await Task.Delay(after);
        if (mine == ticket) await Next(fresh: true);
    }
    /// The next entries, newest first over all sources.
    public async Task Next(bool fresh = false)
    {
        if (reading) return;
        reading = true;
        var (mine, from) = (ticket, sources);
        List<ShelfItem> added = [];
        try
        {
            while (added.Count < Page)
            {
                foreach (var source in from.Where(source => !source.Done && source.Rows.Count == 0))
                {
                    var rows = await source.Read(source.Offset);
                    if (mine != ticket) return;
                    (source.Rows, source.Done) = (new(rows), rows.Count < Page);
                    source.Offset += rows.Count;
                }
                if (from.Where(source => source.Rows.Count > 0).MaxBy(source => source.Rows.Peek().At) is not { } newest) break;
                added.Add(newest.Rows.Dequeue());
            }
        }
        catch (BackendException error)
        {
            if (mine == ticket) library.Say(error);
            return;
        }
        finally { if (mine == ticket) reading = false; }
        Items = fresh ? added : [.. Items ?? [], .. added];
        More = from.Exists(source => !source.Done || source.Rows.Count > 0);
        Changed?.Invoke();
    }

    // One entry

    private static FileData Read(JsonNode? json) => json.Deserialize(Shapes.Default.FileData) ?? new();
    public async Task View(ShelfItem item)
    {
        try
        {
            if (item.IsCamera)
            {
                var photos = await Photos(item.Chat);
                await ShowPhotos(new(Tr("{name}（{n} 张）", ("name", item.Title), ("n", photos.Count)), photos));
            }
            else if (item.Kind == "pdf")
            {
                try { await backend.OpenInSystem(item.Id); }
                catch (BackendException)
                {
                    // PDFs of older versions were kept only as pictures of their pages.
                    FileData file;
                    try { file = Read(await backend.OpenFile(item.Id, preview: false)); } catch (BackendException) { file = new(); }
                    if (file.Images.Count == 0) throw;
                    await Show(file);
                }
            }
            else await Show(Read(await backend.OpenFile(item.Id, preview: false)));
        }
        catch (BackendException error) { library.Say(error); }
    }
    /// Every desk photo of one conversation. The filter is checked here too: these rows may be deleted.
    private async Task<List<(string Id, string Name)>> Photos(string chat)
    {
        List<(string, string)> result = [];
        for (var offset = 0; ; offset += 100)
        {
            var rows = await backend.Files(null, "camera", null, chat, null, offset, 100);
            result.AddRange(rows.Where(row => row.At("origin").Text() == "camera" && row.At("conversation_id").Text() == chat).Select(row => (row.At("id").Text() ?? "", row.At("name").Text() ?? "")));
            if (rows.Count < 100) return result;
        }
    }
    public async Task Remove(ShelfItem item)
    {
        Choice choice = new(item.IsCamera ? Tr("删除这 {n} 张照片？", ("n", item.Count)) : Tr("删除「{name}」？", ("name", item.Title)),
            Tr("删除后无法恢复。对话还在，原来的位置会显示「附件已删除」，小派以后也读不到它。"), Tr("删除"), Tr("取消"), Danger: true);
        if (!await Ask(choice)) return;
        try
        {
            if (item.IsCamera) await backend.DeleteFiles((await Photos(item.Chat)).Select(photo => photo.Id)); else await backend.DeleteFile(item.Id);
        }
        catch (BackendException error) { library.Say(error); }
        if (item.Chat == library.Current.Id) space.Tidied();
        await space.Load();
        Load();
    }
    public void Visit(ShelfItem item) => library.Visit(item.Chat, message =>
        message.Body.At("attachments").Items().Any(file => item.IsCamera ? file.At("camera").Flag() == true : file.At("name").Text() == item.Name));
    /// A small picture, as an address. Null if there is none.
    public async Task<string?> Thumbnail(string id)
    {
        try { return (await backend.Thumbnail(id)).Text(); } catch (BackendException) { return null; }
    }
    /// The beginning of a text file. Null if it cannot be read.
    public async Task<string?> Beginning(string id)
    {
        try { return Read(await backend.OpenFile(id, preview: true)).Text is var text && text.Length > 400 ? text[..400] : text; } catch (BackendException) { return null; }
    }
    /// The picture in its full size, as an address.
    public async Task<string?> Large(string id)
    {
        try { return Read(await backend.OpenFile(id, preview: false)).Images.FirstOrDefault(); } catch (BackendException) { return null; }
    }
}
