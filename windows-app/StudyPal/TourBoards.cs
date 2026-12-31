#if TOUR
using System.Runtime.InteropServices;
using System.Text;
using System.Text.Json.Nodes;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;

namespace StudyPal;

/// Memories, files, cleaning up and the developer panel.
static partial class Tour
{
    private static async Task Boards(FrameworkElement root)
    {
        using var service = new FakeService();
        var (tutor, memories, shelf, space, developer) = (App.Tutor, App.Memories, App.Shelf, App.Tutor.Space, App.Developer);
        App.Settings.SetApi("chat", new(service.Origin + "/inference/go", "deepseek-v4.1-flash"));
        await Until(() => tutor.Models.Models.Count == 3, "the models are listed");
        Library.Board = Board.Memory;
        await Until(() => memories.Loaded, "memories are read");
        await Task.Delay(400);
        await Picture("90-memory-empty");
        Library.Board = Board.Files;
        await Until(() => shelf.Items is { Count: 0 }, "no files yet");
        await Task.Delay(400);
        await Picture("91-files-empty");
        Library.Board = Board.Chat;

        Check(await Library.CreateProject("高二数学") is null, "a project");
        var math = Library.Projects.First(p => p.Name == "高二数学");
        Library.NewChat(math.Id);
        tutor.Start(StudyExample.Algebra);
        await Until(() => tutor.Pending, "asked with a picture");
        await Answered();
        // A long conversation, so that jumping to its first question has to scroll.
        for (var i = 0; i < 30; i++) Library.Current.Add(new[] { new ChatMessage(new() { ["role"] = i % 2 == 0 ? "user" : "assistant", ["text"] = i % 2 == 0 ? $"第 {i} 问" : "先看 $x^2$ 的系数，再配方。\n\n然后把常数移到另一边。" }) });
        Library.Save();
        await Library.Work.Idle();
        var first = Library.Current.Id;
        Library.NewChat(Library.DefaultProject?.Id);
        await tutor.Draft.Add((List<DraftSource>)[new(Pdf(), "讲义.pdf"), new("第一行\n第二行 x^2"u8.ToArray(), "笔记.txt")]);
        tutor.Draft.Text = "看看讲义";
        tutor.Send();
        await Answered();
        // Desk photos, as a live session stores them.
        var picture = "data:image/png;base64," + Convert.ToBase64String(await File.ReadAllBytesAsync(StudyExample.Algebra.Picture));
        Library.Live = true;
        for (var i = 0; i < 3; i++)
        {
            FileData photo = new() { Id = Ids.New(), Name = "本轮纸面.jpg", Images = [picture], Camera = true };
            Library.Files[photo.Id] = photo;
            var files = new JsonArray(new JsonObject { ["id"] = photo.Id, ["name"] = photo.Name, ["camera"] = true });
            Library.Current.Add(new[] { new ChatMessage(new() { ["role"] = "user", ["text"] = "指着问", ["attachments"] = files }) });
        }
        Library.Save();
        Library.Live = false;
        await Library.Work.Idle();
        var second = Library.Current.Id;

        // Files
        App.Settings.Theme = "dark";
        Library.Board = Board.Files;
        await Until(() => shelf.Items?.Count == 4, "four entries");
        Check(shelf.Items!.Zip(shelf.Items!.Skip(1)).All(pair => pair.First.At >= pair.Second.At), "newest first");
        await Task.Delay(900);
        Check(All<FileCard>(root).Count() == 4, "a card for each");
        await Picture("92-files-dark");
        App.Settings.Theme = "light";
        await Task.Delay(500);
        await Picture("93-files");
        Find<SelectorBar>(root).SelectedItem = Find<SelectorBar>(root).Items[4];
        await Until(() => shelf.Items is [{ Kind: "camera", Count: 3 }], "only the desk photos");
        _ = shelf.View(shelf.Items![0]);
        await Until(() => Dialogs.TourDialog?.Content is PhotoPages, "all photos of the conversation");
        await Task.Delay(700);
        await Picture("94-photos");
        Find<PhotoPages>(Dialogs.TourDialog!).TourChoose(1);
        await Task.Delay(500);
        await Picture("95-photo-large");
        await Shut();
        Find<SelectorBar>(root).SelectedItem = Find<SelectorBar>(root).Items[0];
        Find<AutoSuggestBox>(Find<FileBoard>(root)).Text = "笔记";
        await Until(() => shelf.Items is [{ Name: "笔记.txt" }], "found by its name");
        _ = shelf.View(shelf.Items![0]);
        await Until(() => Dialogs.TourDialog is not null, "a text opens");
        await Task.Delay(500);
        await Picture("96-text");
        await Shut();
        shelf.Query = "没有这个";
        await Until(() => shelf.Items is { Count: 0 }, "nothing found");
        await Task.Delay(200);
        await Picture("97-files-none");
        shelf.Query = "";
        shelf.Project = math.Id;
        await Until(() => shelf.Items is [var only] && only.Chat == first, "only this project");
        shelf.Visit(shelf.Items![0]);
        await Until(() => Library.Board == Board.Chat && Library.Current.Id == first && Library.Target is null, "from a file to its question");
        await Task.Delay(600);
        await Picture("98-jumped");
        shelf.Project = "";

        // Memories come from a model, so these are written straight into the test database.
        var now = Ids.Now();
        const long Day = 86_400_000;
        (string Type, string Text)[] texts =
        [
            ("weakness", "解二次方程时常漏掉负根"), ("weakness", "配方时忘记两边同时加"), ("strength", "因式分解已经很熟"), ("preference", "喜欢先看图再看公式"),
            ("habit", "晚上九点以后做数学"), ("goal", "期末数学考到 120 分"), ("profile", "高二学生"), ("event", "下周三有函数小测"), ("note", "用人教版教材"),
        ];
        var sql = new StringBuilder();
        for (var i = 0; i < texts.Length; i++)
        {
            var (chat, scope) = i == 0 ? (first, "project:" + math.Id) : (second, "global");
            var other = i == 1 ? $",(SELECT x.id FROM turns x JOIN conversations d ON d.id=x.conversation_id WHERE d.client_id='{first}' LIMIT 1)" : "";
            sql.Append($"INSERT INTO memory_items(id,text,type,scope,sources,valid_from,created_at,updated_at) SELECT 'm{i}','{texts[i].Text}','{texts[i].Type}','{scope}',json_array(t.id{other}),0,{now - i * 3 * Day},{now} ")
                .Append($"FROM turns t JOIN conversations c ON c.id=t.conversation_id WHERE c.client_id='{chat}' ORDER BY t.seq LIMIT 1;");
        }
        Write(sql.ToString());
        Library.Board = Board.Memory;
        await Until(() => memories.Notes.Count == 9, "nine memories");
        await Until(() => All<MemoryRow>(root).Count() == 9, "a row for each");
        await Task.Delay(700);
        await Picture("100-memory");
        Find<GrowthCard>(root).TourHover(20);
        await Task.Delay(200);
        await Picture("101-memory-day");
        Find<GrowthCard>(root).TourHover(null);
        memories.Pretend((List<CloudPoint>)[.. Enumerable.Range(0, 400).Select(i => new CloudPoint(Math.Sin(i), Math.Cos(i * 1.7), Math.Sin(i * 0.6), i % 60 == 0))]);
        App.Settings.Theme = "dark";
        await Task.Delay(1500);
        await Picture("102-cloud-dark");
        App.Settings.Theme = "light";
        using (var self = System.Diagnostics.Process.GetCurrentProcess())
        {
            await Task.Delay(500);
            self.Refresh();
            var used = self.TotalProcessorTime;
            await Task.Delay(3000);
            self.Refresh();
            log.AppendLine($"turning cloud: {(self.TotalProcessorTime - used).TotalMilliseconds / 30:0.0} % of one core");
        }
        await Picture("103-cloud");
        memories.Query = "函数";
        await Until(() => memories.Found.Count is > 0 and < 9, "found by a word");
        memories.Query = "";
        memories.Project = math.Id;
        Check(memories.Found is [{ Id: "m0" }], "only this project");
        memories.Project = "";
        await memories.Pin(memories.Notes.First(note => note.Id == "m3"));
        Check(memories.Groups[0].Name == "置顶", "pinned first");
        memories.Editing = "m2";
        await Task.Delay(400);
        Check(All<MemoryEditor>(root).Count() == 1, "a memory can be changed where it is");
        Find<MemoryEditor>(root).StartBringIntoView(new() { AnimationDesired = false });
        await Task.Delay(400);
        await Picture("104-memory-editing");
        await memories.Update(memories.Notes.First(note => note.Id == "m2"), "因式分解很熟了");
        Check(memories.Editing is null && memories.Notes.Any(note => note.Text == "因式分解很熟了"), "changed");
        _ = memories.Remove(memories.Notes.First(note => note.Id == "m4"));
        await Until(() => Dialogs.TourDialog is not null, "asks before deleting");
        await Task.Delay(500);
        await Picture("105-memory-delete");
        Agree();
        await Until(() => memories.Notes.Count == 8, "deleted");
#if DEBUG
        // Release builds would write into the real folder for downloads.
        foreach (var format in new[] { "markdown", "json" })
        {
            Library.Hush();
            await memories.Export(format);
            Check(Library.Toast?.Text.Contains(format == "json" ? ".json" : ".md") == true, "exported as " + format);
        }
#endif
        Library.Hush();
        await memories.SetOn(false);
        await Task.Delay(400);
        Check(!memories.On, "switched off");
        await Picture("106-memory-off");
        await memories.SetOn(true);
        var sources = await memories.Sources(memories.Notes.First(note => note.Id == "m1"));
        Check(sources?.Count == 2, "two sources");
        memories.Visit(sources!.First(source => source.Chat.Id == second));
        await Until(() => Library.Board == Board.Chat && Library.Current.Id == second && Library.Target is null, "from a memory to its question");

        App.Settings.Language = "en";
        Library.Board = Board.Memory;
        await Task.Delay(800);
        await Picture("107-memory-english");
        Library.Board = Board.Files;
        await Task.Delay(1000);
        await Picture("108-files-english");
        var size = Window.AppWindow.Size;
        Window.AppWindow.Resize(new(800, 600));
        await Task.Delay(700);
        await Picture("109-files-small");
        Library.Board = Board.Memory;
        await Task.Delay(700);
        await Picture("110-memory-small");
        Window.AppWindow.Resize(size);
        App.Settings.Language = "zh-CN";
        await Task.Delay(300);
        _ = memories.Clear();
        await Until(() => Dialogs.TourDialog is not null, "asks before clearing");
        await Task.Delay(400);
        Agree();
        await Until(() => memories.Notes.Count == 0, "all cleared");

        // Deleting files, then a disk that fills up.
        Library.Board = Board.Files;
        await Until(() => shelf.Items?.Count == 4, "the files again");
        await Task.Delay(300);
        _ = shelf.Remove(shelf.Items!.First(item => item.Name == "笔记.txt"));
        await Until(() => Dialogs.TourDialog is not null, "asks before deleting a file");
        await Task.Delay(400);
        Agree();
        await Until(() => shelf.Items?.Count == 3 && Dialogs.TourDialog is null, "one less");
        await App.Backend.SetStorageLimit(2_000_000_000);
        // Only the sizes on record are this large.
        Write("UPDATE attachments SET disk_bytes=620000000 WHERE origin='camera'");
        await space.Load();
        Check(space.Stats?.State == "near", "nearly full");
        await Task.Delay(1200);
        await Picture("111-files-near");
        Write("UPDATE attachments SET disk_bytes=700000000 WHERE origin='camera'");
        await space.Load();
        Check(space.Full, "full");
        await Task.Delay(400);
        if (Dialogs.TourDialog is null) space.AskToClean();
        await Until(() => Dialogs.TourDialog is not null, "asks what to clean");
        await Task.Delay(500);
        await Picture("112-clean");
        Agree();
        await Until(() => shelf.Items is not null && !shelf.Items.Any(item => item.IsCamera && item.Count == 3), "photos went first");
        Library.Hush();
        Library.Open(second);
        await Until(() => Library.Current.Id == second && Library.Board == Board.Chat, "their conversation is still there");
        await Task.Delay(600);
        await Picture("113-deleted-in-chat");

        // Developer panel
        var tools = (Button)Find<TitleBar>(root).RightHeader;
        Check(tools.Visibility == Visibility.Collapsed, "nothing at the right of the title");
        developer.Toggle();
        await Until(() => developer.Enabled && tools.Visibility == Visibility.Visible, "developer mode");
        tutor.Draft.Text = "这一步怎么来的";
        tutor.Send();
        await Answered();
        _ = Dialogs.Developer();
        await Until(() => Dialogs.TourDialog?.Content is DeveloperPanel && developer.Open, "its panel");
        await Until(() => developer.Rows.Count == 1, "it has the question that was just asked");
        if (developer.HasDemo)
        {
            await developer.Demo();
            await Until(() => developer.Rows.Count == 2, "a demo turn");
        }
        else log.AppendLine("this build has no demo turn");
        await Task.Delay(700);
        await Picture("114-developer");
        if (developer.Rows.Count > 0)
        {
            foreach (var part in All<Expander>(Dialogs.TourDialog!).Skip(1)) part.IsExpanded = true;
#if DEBUG
            await developer.Export();
            Check(developer.Said.Contains(".json"), "a turn can be exported");
#endif
            Find<ScrollViewer>(Dialogs.TourDialog!, view => view.Content is StackPanel).ChangeView(null, 260, null, true);
            await Task.Delay(600);
            await Picture("115-developer-open");
        }
        await Shut();
        Check(!developer.Open, "the panel is closed");
        developer.Toggle();
        await Until(() => !developer.Enabled && tools.Visibility == Visibility.Collapsed, "developer mode off");

        async Task Answered()
        {
            await Until(() => !tutor.Pending, "answered");
            await Library.Work.Idle();
        }
        static async Task Shut()
        {
            Dialogs.TourDialog?.Hide();
            await Until(() => Dialogs.TourDialog is null, "closed");
        }
        static void Agree() => All<Button>(Dialogs.TourDialog!).First(button => button.Name == "PrimaryButton").TourPress();
    }

    /// Two pages with a black square on each.
    private static byte[] Pdf()
    {
        const string Drawing = "80 120 140 140 re f";
        var text = new StringBuilder("%PDF-1.4\n");
        List<int> places = [];
        string[] parts =
        [
            "<</Type/Catalog/Pages 2 0 R>>", "<</Type/Pages/Kids[3 0 R 4 0 R]/Count 2>>",
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 300 400]/Contents 5 0 R>>", "<</Type/Page/Parent 2 0 R/MediaBox[0 0 300 400]/Contents 5 0 R>>",
            $"<</Length {Drawing.Length}>>stream\n{Drawing}\nendstream",
        ];
        for (var i = 0; i < parts.Length; i++)
        {
            places.Add(text.Length);
            text.Append($"{i + 1} 0 obj{parts[i]}endobj\n");
        }
        var table = text.Length;
        text.Append($"xref\n0 {parts.Length + 1}\n0000000000 65535 f \n");
        foreach (var place in places) text.Append($"{place:0000000000} 00000 n \n");
        text.Append($"trailer<</Size {parts.Length + 1}/Root 1 0 R>>\nstartxref\n{table}\n%%EOF");
        return Encoding.ASCII.GetBytes(text.ToString());
    }

    /// Changes the throwaway database behind the back of the app.
    private static void Write(string sql)
    {
        var file = Directory.EnumerateFiles(Identity.DataFolder, "*", SearchOption.AllDirectories).First(path => System.IO.Path.GetExtension(path) is ".sqlite3" or ".sqlite" or ".db");
        var code = Open(file, out var database);
        if (code == 0) code = Execute(database, "PRAGMA busy_timeout=3000;PRAGMA foreign_keys=ON;" + sql, 0, 0, out _);
        if (code != 0) log.AppendLine($"sqlite {code}: {Marshal.PtrToStringUTF8(Message(database))}");
        _ = Close(database);
        Check(code == 0, "test data written");
    }
    [LibraryImport("winsqlite3.dll", EntryPoint = "sqlite3_open", StringMarshalling = StringMarshalling.Utf8)] private static partial int Open(string file, out nint database);
    [LibraryImport("winsqlite3.dll", EntryPoint = "sqlite3_exec", StringMarshalling = StringMarshalling.Utf8)] private static partial int Execute(nint database, string sql, nint row, nint context, out nint error);
    [LibraryImport("winsqlite3.dll", EntryPoint = "sqlite3_errmsg")] private static partial nint Message(nint database);
    [LibraryImport("winsqlite3.dll", EntryPoint = "sqlite3_close")] private static partial int Close(nint database);
}
#endif
